//! CPU/f64 contour editing. A grip gesture changes the existing authoritative
//! geometry ID, never its semantic object or a duplicated/rendered polygon.
use geometry::{Point2, Shape};
use project::{Artifact, Command, Delta, EntityId, Project};
use terrain::{PathDesign, Tin};

fn geometry_reason(error: geometry::GeometryError) -> &'static str {
    use geometry::GeometryError::*;
    match error {
        NonFinite => "некорректные координаты",
        TooFewVertices => "недостаточно вершин",
        ShortEdge => "слишком короткое ребро",
        SelfIntersection => "рёбра пересекаются",
        Degenerate => "нулевая площадь или длина",
        InvalidArc => "некорректная дуга",
        InvalidTransform => "некорректное преобразование",
        TooManySegments => "слишком много сегментов",
        Triangulation => "не удалось разбить контур на треугольники",
    }
}
pub(super) fn terrain_reason(error: terrain::TerrainError) -> &'static str {
    use terrain::TerrainError::*;
    match error {
        TooFewSamples => "недостаточно отметок высот",
        NonFinite => "некорректные координаты",
        Duplicate => "повторяющиеся точки",
        InvalidBreakline => "некорректная бровка",
        CrossingBreakline => "бровки пересекаются",
        Triangulation => "не удалось построить треугольники",
        Degenerate => "вырожденная геометрия",
        InvalidSample => "некорректная отметка",
        InvalidPath => "некорректная ось или ширина",
        OutsideSurface => "вне поверхности рельефа",
        TooManySections => "слишком много сечений",
    }
}
fn project_reason(error: project::ProjectError) -> String {
    match error {
        project::ProjectError::InvalidGeometry(err) => geometry_reason(err).to_owned(),
        project::ProjectError::InvalidSite(reason)
            if reason.chars().any(|ch| ('А'..='я').contains(&ch)) =>
        {
            reason
        }
        other => {
            eprintln!("Contour edit rejected: {other}");
            "проверьте геометрию и связанные объекты".into()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GripKind {
    Vertex,
    Edge,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Grip {
    pub kind: GripKind,
    pub index: usize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Edit {
    MoveVertex { index: usize, at: Point2 },
    InsertAfter { edge: usize, at: Point2 },
    DeleteVertex { index: usize },
    MoveEdge { edge: usize, delta: Point2 },
    Translate { delta: Point2 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Polygon,
    OpenAxis,
    ClosedAxis,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Contour {
    /// The caller's selected record or geometry ID. Re-resolved at Apply to
    /// prevent a stale drag replacing geometry belonging to another object.
    pub record_id: EntityId,
    pub geometry_id: EntityId,
    pub closed: bool,
    /// Actual authored path width, not an arbitrary grip/preview width.
    pub width_m: Option<f64>,
    native_path: bool,
    kind: Kind,
    source: Shape,
    points: Vec<Point2>,
}
fn translated(p: Point2, delta: Point2) -> Point2 {
    p.offset(delta.x, delta.y)
}
impl Contour {
    /// Semantic native paths and surfaces, independent detail outlines,
    /// legacy site paths, and plain authored polygon/polyline geometry.
    pub fn from_record(project: &Project, id: EntityId) -> Option<Self> {
        let (geometry_id, width_m, native_path) = if let Some((_, path)) = project.concept_path(id)
        {
            (path.axis, Some(path.width_m), true)
        } else if let Some(path) = project
            .site()
            .and_then(|site| site.paths.iter().find(|p| p.entity == id))
        {
            (path.entity, Some(path.width), false)
        } else {
            let geometry_id = match project.record(id) {
                Some(Artifact::Surface { surface }) => surface.boundary,
                Some(Artifact::Paving { paving }) => paving.boundary,
                Some(Artifact::GroundCover { cover }) => cover.boundary,
                Some(Artifact::Concept { geometry, .. }) => *geometry,
                _ => id,
            };
            // A semantic legacy drawing may refer to a path axis. Preserve
            // width semantics for that alias, too.
            if let Some((_, path)) = project.concept_path(geometry_id) {
                (path.axis, Some(path.width_m), true)
            } else if let Some(path) = project
                .site()
                .and_then(|site| site.paths.iter().find(|p| p.entity == geometry_id))
            {
                (path.entity, Some(path.width), false)
            } else {
                (geometry_id, None, false)
            }
        };
        let source = project.get(geometry_id)?.shape.clone();
        let (kind, mut points) = match &source {
            Shape::Polygon { vertices } => (Kind::Polygon, vertices.clone()),
            Shape::Polyline { vertices } => {
                let closed = vertices.len() >= 3 && vertices.first() == vertices.last();
                (
                    if closed {
                        Kind::ClosedAxis
                    } else {
                        Kind::OpenAxis
                    },
                    vertices.clone(),
                )
            }
            _ => return None,
        };
        // Closed native paths store the repeated first point explicitly. The
        // user edits that vertex once (not two coincident grips), and we always
        // reconstruct the original explicit closure. Interior crossings or
        // revisited points of a legitimate road network are not deduplicated.
        if kind == Kind::ClosedAxis {
            points.pop();
        }
        if points.len() < 2 || (kind == Kind::Polygon && points.len() < 3) {
            return None;
        }
        Some(Self {
            record_id: id,
            geometry_id,
            closed: kind != Kind::OpenAxis,
            width_m,
            native_path,
            kind,
            source,
            points,
        })
    }
    /// Canonical ordered vertices, without the repeated endpoint of a closed
    /// polyline. Indices remain stable for an active gesture.
    pub fn points(&self) -> &[Point2] {
        &self.points
    }
    pub fn edge_count(&self) -> usize {
        self.points.len().saturating_sub(usize::from(!self.closed))
    }
    pub fn edge_indices(&self, edge: usize) -> Option<(usize, usize)> {
        (edge < self.edge_count()).then(|| (edge, (edge + 1) % self.points.len()))
    }
    pub fn edge_midpoint(&self, edge: usize) -> Option<Point2> {
        let (a, b) = self.edge_indices(edge)?;
        let a = self.points[a];
        let b = self.points[b];
        // Local delta midpoint avoids adding two very large world coordinates.
        Some(a.offset((b.x - a.x) * 0.5, (b.y - a.y) * 0.5))
    }
    pub fn grip_position(&self, grip: Grip) -> Option<Point2> {
        match grip.kind {
            GripKind::Vertex => self.points.get(grip.index).copied(),
            GripKind::Edge => self.edge_midpoint(grip.index),
        }
    }
    pub fn grips(&self) -> Vec<(Grip, Point2)> {
        let vertices = (0..self.points.len()).map(|index| Grip {
            kind: GripKind::Vertex,
            index,
        });
        let edges = (0..self.edge_count()).map(|index| Grip {
            kind: GripKind::Edge,
            index,
        });
        vertices
            .chain(edges)
            .filter_map(|grip| self.grip_position(grip).map(|at| (grip, at)))
            .collect()
    }
    fn shape(&self, mut points: Vec<Point2>) -> Result<Shape, String> {
        let min = if self.closed { 3 } else { 2 };
        if points.len() < min {
            return Err(format!("Оставьте не менее {min} вершин"));
        }
        if points.iter().any(|p| !p.finite())
            || points
                .windows(2)
                .any(|edge| !edge[0].distance(edge[1]).is_finite())
            || (self.closed && !points[0].distance(*points.last().unwrap()).is_finite())
        {
            return Err("Неконечные координаты или длина ребра".into());
        }
        let shape = match self.kind {
            Kind::Polygon => {
                let area = geometry::polygon_area(&points);
                if !area.is_finite() || area.abs() < geometry::TOLERANCE_M * geometry::TOLERANCE_M {
                    return Err("Контур вырожден или имеет некорректную площадь".into());
                }
                Shape::Polygon { vertices: points }
            }
            Kind::ClosedAxis => {
                points.push(points[0]);
                Shape::Polyline { vertices: points }
            }
            Kind::OpenAxis => Shape::Polyline { vertices: points },
        };
        // Only true polygon surfaces reject self intersections. Axes may cross
        // or revisit points: native path offset union handles road networks.
        shape
            .validate()
            .map_err(|err| format!("Некорректная геометрия: {}", geometry_reason(err)))?;
        if self.native_path {
            let Shape::Polyline { vertices } = &shape else {
                return Err("Ожидается ось дорожки".into());
            };
            let width = self.width_m.ok_or("Не задана ширина дорожки")?;
            terrain::native_path_triangles(&PathDesign {
                axis: vertices.clone(),
                width,
            })
            .map_err(|err| {
                format!(
                    "Не удалось построить полосу дорожки: {}",
                    terrain_reason(err)
                )
            })?;
        }
        Ok(shape)
    }
    /// Raw edited vertices for the red invalid-geometry overlay. This is not
    /// a validated shape and must never be persisted by the caller.
    pub fn candidate_points(&self, edit: Edit) -> Result<Vec<Point2>, String> {
        let mut points = self.points.clone();
        match edit {
            Edit::MoveVertex { index, at } => {
                *points.get_mut(index).ok_or("Нет вершины")? = at;
            }
            Edit::InsertAfter { edge, at } => {
                self.edge_indices(edge).ok_or("Нет ребра")?;
                // Inserting after the closing edge appends the new unique
                // vertex just before the reconstructed close point.
                points.insert(edge + 1, at);
            }
            Edit::DeleteVertex { index } => {
                if index >= points.len() {
                    return Err("Нет вершины".into());
                }
                points.remove(index);
            }
            Edit::MoveEdge { edge, delta } => {
                let (a, b) = self.edge_indices(edge).ok_or("Нет ребра")?;
                points[a] = translated(points[a], delta);
                points[b] = translated(points[b], delta);
            }
            Edit::Translate { delta } => {
                for p in &mut points {
                    *p = translated(*p, delta);
                }
            }
        }
        Ok(points)
    }
    /// Preview pure exact geometry. Invalid candidates never alter the document.
    pub fn candidate(&self, edit: Edit) -> Result<Shape, String> {
        let points = self.candidate_points(edit)?;
        if points == self.points {
            return Ok(self.source.clone());
        }
        self.shape(points)
    }
    /// Optional strict 3D edit guard against the actual surveyed/project TIN.
    /// A native TIN covers its real triangulated convex hull. For real width
    /// paths test footprint triangle vertices, not just the centreline. For a
    /// legacy station ribbon use its authoritative drape validation. No new
    /// elevations are estimated and no fake surface is created.
    pub fn validate_tin(&self, candidate: &Shape, tin: &Tin) -> Result<(), String> {
        let vertices = match candidate {
            Shape::Polygon { vertices } | Shape::Polyline { vertices } => vertices,
            _ => return Err("Ожидается контур или ось".into()),
        };
        if vertices.iter().any(|&at| tin.sample(at).is_none()) {
            return Err("Геометрия выходит за границу реального рельефа".into());
        }
        if let Some(width) = self.width_m {
            let Shape::Polyline { vertices } = candidate else {
                return Err("Ожидается ось дорожки".into());
            };
            let path = PathDesign {
                axis: vertices.clone(),
                width,
            };
            if self.native_path {
                let tris = terrain::native_path_triangles(&path).map_err(|err| {
                    format!("Некорректная полоса дорожки: {}", terrain_reason(err))
                })?;
                if tris.iter().flatten().any(|&at| tin.sample(at).is_none()) {
                    return Err("Полоса дорожки выходит за границу реального рельефа".into());
                }
            } else {
                terrain::drape_path(tin, &path, 0.75).map_err(|err| {
                    format!("Полоса дорожки вне рельефа: {}", terrain_reason(err))
                })?;
            }
        }
        Ok(())
    }
    fn current(&self, project: &Project) -> Result<(), String> {
        // Compare the actual source and referenced dimensions, rather than a
        // global revision number: unrelated inspector actions are harmless,
        // but replacing or changing this contour during a gesture is stale.
        if Self::from_record(project, self.record_id).as_ref() != Some(self) {
            return Err("Контур изменился. Выберите вершину заново".into());
        }
        Ok(())
    }
    fn commit_shape(&self, project: &mut Project, shape: Shape) -> Result<Delta, String> {
        self.current(project)?;
        if self.source == shape {
            return Ok(Delta {
                revision: project.revision(),
                id: self.geometry_id,
                entity: project.get(self.geometry_id).cloned(),
                site_changed: false,
            });
        }
        // Project::execute validates all semantic/site references before any
        // change. One Replace keeps the geometry and semantic record IDs,
        // generated ownership and catalog provenance in the same document.
        project
            .execute(Command::Replace {
                id: self.geometry_id,
                shape,
            })
            .map_err(|err| format!("Изменение контура отменено: {}", project_reason(err)))
    }
    pub fn commit(&self, project: &mut Project, edit: Edit) -> Result<Delta, String> {
        self.current(project)?;
        self.commit_shape(project, self.candidate(edit)?)
    }
    pub fn commit_on_tin(
        &self,
        project: &mut Project,
        edit: Edit,
        tin: &Tin,
    ) -> Result<Delta, String> {
        self.current(project)?;
        let shape = self.candidate(edit)?;
        if shape != self.source {
            self.validate_tin(&shape, tin)?;
        }
        self.commit_shape(project, shape)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(x: f64, y: f64) -> Point2 {
        Point2::new(500_000. + x, 6_000_000. + y)
    }
    fn project() -> Project {
        Project::new(
            project::Crs::Projected {
                authority: "EPSG".into(),
                code: "32632".into(),
            },
            p(0., 0.),
        )
        .unwrap()
    }
    fn square(project: &mut Project) -> EntityId {
        project
            .execute(Command::CreateConceptSurface(project::SurfaceDraft {
                vertices: vec![p(0., 0.), p(12., 0.), p(12., 12.), p(0., 12.)],
                label: "Граница".into(),
                note: None,
                tint: [122; 3],
                texture_ref: None,
            }))
            .unwrap();
        project.records().last().unwrap().0
    }
    fn path(project: &mut Project, points: Vec<Point2>, width_m: f64) -> EntityId {
        project
            .add_concept_path(project::ConceptPathDraft {
                points,
                width_m,
                label: "Ось".into(),
            })
            .unwrap()
            .id
    }
    #[test]
    fn closed_native_axis_grips_and_closing_edge_remain_exact_at_far_origin() {
        let mut project = project();
        let a = p(0., 0.);
        let b = p(12., 0.);
        let c = p(12., 12.);
        let d = p(0., 12.);
        let id = path(&mut project, vec![a, b, c, d, a], 2.);
        let original = project.to_json().unwrap();
        let q = Contour::from_record(&project, id).unwrap();
        let axis = project.concept_path(id).unwrap().1.axis;
        assert_eq!(q.geometry_id, axis);
        assert_eq!(q.width_m, Some(2.));
        assert!(q.closed);
        assert_eq!(q.points(), &[a, b, c, d]);
        assert_eq!(q.edge_count(), 4);
        assert_eq!(q.edge_indices(3), Some((3, 0)));
        assert_eq!(q.edge_indices(4), None);
        assert_eq!(q.grips().len(), 8);
        assert_eq!(q.edge_midpoint(3), Some(p(0., 6.)));
        assert_eq!(
            q.grip_position(Grip {
                kind: GripKind::Vertex,
                index: 0
            }),
            Some(a)
        );
        assert_eq!(
            q.grip_position(Grip {
                kind: GripKind::Vertex,
                index: 4
            }),
            None
        );
        assert_eq!(
            Contour::from_record(&project, axis).unwrap().points(),
            q.points()
        );
        let moved = p(0.001, 0.003);
        assert_eq!(
            q.candidate(Edit::MoveVertex {
                index: 0,
                at: moved
            })
            .unwrap(),
            Shape::Polyline {
                vertices: vec![moved, b, c, d, moved]
            }
        );
        assert_eq!(
            q.candidate(Edit::MoveEdge {
                edge: 3,
                delta: Point2::new(1., 0.)
            })
            .unwrap(),
            Shape::Polyline {
                vertices: vec![p(1., 0.), b, c, p(1., 12.), p(1., 0.)]
            }
        );
        let mid = p(0., 6.);
        let inserted = q.candidate(Edit::InsertAfter { edge: 3, at: mid }).unwrap();
        assert_eq!(
            inserted,
            Shape::Polyline {
                vertices: vec![a, b, c, d, mid, a]
            }
        );
        let rev = project.revision();
        let token = project.history_token();
        assert_eq!(project.to_json().unwrap(), original); // preview did not write
        let same = q
            .commit(&mut project, Edit::MoveVertex { index: 0, at: a })
            .unwrap();
        assert_eq!(same.revision, rev);
        assert_eq!(project.history_token(), token);
        q.commit(&mut project, Edit::InsertAfter { edge: 3, at: mid })
            .unwrap();
        assert_eq!(project.revision(), rev + 1);
        assert_eq!(project.get(axis).unwrap().shape, inserted);
        let after = project.to_json().unwrap();
        assert!(
            q.commit(
                &mut project,
                Edit::MoveVertex {
                    index: 0,
                    at: moved
                }
            )
            .is_err()
        );
        assert_eq!(project.to_json().unwrap(), after); // stale grip cannot overwrite
        project.undo().unwrap();
        assert_eq!(project.to_json().unwrap(), original);
        assert_eq!(project.history_token(), token);
        project.redo().unwrap();
        assert_eq!(project.to_json().unwrap(), after);
        let current = Contour::from_record(&project, id).unwrap();
        let removed = current.candidate(Edit::DeleteVertex { index: 0 }).unwrap();
        assert_eq!(
            removed,
            Shape::Polyline {
                vertices: vec![b, c, d, mid, b]
            }
        );
        current
            .commit(&mut project, Edit::DeleteVertex { index: 0 })
            .unwrap();
        let current = Contour::from_record(&project, id).unwrap();
        current
            .commit(&mut project, Edit::DeleteVertex { index: 3 })
            .unwrap();
        let triangle = Contour::from_record(&project, id).unwrap();
        assert_eq!(triangle.points().len(), 3);
        assert!(triangle.candidate(Edit::DeleteVertex { index: 1 }).is_err());
        let reopened = Project::from_json(&project.to_json().unwrap()).unwrap();
        assert_eq!(
            Contour::from_record(&reopened, id),
            Contour::from_record(&project, id)
        );
    }
    #[test]
    fn polygon_rejects_invalid_candidates_but_native_open_crossing_is_legitimate() {
        let mut project = project();
        let surface = square(&mut project);
        let q = Contour::from_record(&project, surface).unwrap();
        assert!(q.closed);
        assert_eq!(q.width_m, None);
        let original = project.to_json().unwrap();
        let rev = project.revision();
        for edit in [
            Edit::MoveVertex {
                index: 1,
                at: p(5., 15.),
            }, // intersects opposite edge
            Edit::MoveVertex {
                index: 1,
                at: p(0., 0.),
            }, // short edge
            Edit::MoveVertex {
                index: 3,
                at: Point2::new(f64::NAN, 0.),
            },
            Edit::MoveEdge {
                edge: 99,
                delta: Point2::new(1., 0.),
            },
            Edit::InsertAfter {
                edge: 0,
                at: p(0., 0.),
            },
        ] {
            assert!(q.candidate(edit).is_err(), "{edit:?}");
            assert!(q.commit(&mut project, edit).is_err());
        }
        assert_eq!(project.to_json().unwrap(), original);
        assert_eq!(project.revision(), rev);
        let open = path(
            &mut project,
            vec![p(0., 0.), p(12., 12.), p(0., 12.), p(12., 14.)],
            1.,
        );
        let axis = Contour::from_record(&project, open).unwrap();
        assert!(!axis.closed);
        assert_eq!(axis.edge_count(), 3);
        // Cross the first diagonal with the final diagonal: valid native union
        // ribbon, but would be rejected if it were treated as a polygon.
        let crossing = Edit::MoveVertex {
            index: 3,
            at: p(12., 0.),
        };
        assert!(axis.candidate(crossing).is_ok());
        axis.commit(&mut project, crossing).unwrap();
        assert_eq!(
            project.path_design(open).unwrap().axis,
            vec![p(0., 0.), p(12., 12.), p(0., 12.), p(12., 0.)]
        );
        let plain = project
            .execute(Command::Add(Shape::Polyline {
                vertices: vec![p(20., 0.), p(21., 1.)],
            }))
            .unwrap()
            .id;
        let q = Contour::from_record(&project, plain).unwrap();
        assert_eq!(q.width_m, None);
        assert_eq!(q.grips().len(), 3);
        assert!(q.candidate(Edit::DeleteVertex { index: 0 }).is_err());
        let translated = Edit::Translate {
            delta: Point2::new(0.001, 0.002),
        };
        assert_eq!(
            q.candidate(translated).unwrap(),
            Shape::Polyline {
                vertices: vec![
                    p(20., 0.).offset(0.001, 0.002),
                    p(21., 1.).offset(0.001, 0.002)
                ]
            }
        );
    }
    #[test]
    fn independent_paving_and_cover_edit_keeps_source_catalog_and_semantic_ids() {
        let mut project = project();
        let surface = square(&mut project);
        let source = Contour::from_record(&project, surface).unwrap();
        let catalog = project
            .execute(Command::Append(Artifact::PavingCatalog {
                entry: project::PavingCatalogEntry::default(),
            }))
            .unwrap()
            .id;
        let paving = project.detail_from_catalog(surface, catalog).unwrap().id;
        project
            .execute(Command::CreateGroundCover(
                project::planting::GroundCoverDraft {
                    source_surface: surface,
                    kind: project::planting::GroundCoverKind::Grass,
                    density: 0.8,
                    height_m: 0.1,
                    seed: 42,
                    spacing_m: 0.5,
                },
            ))
            .unwrap();
        let cover = project.records().last().unwrap().0;
        let q = Contour::from_record(&project, paving).unwrap();
        let g = Contour::from_record(&project, cover).unwrap();
        assert_ne!(source.geometry_id, q.geometry_id);
        assert_ne!(g.geometry_id, q.geometry_id);
        assert_ne!(source.geometry_id, g.geometry_id);
        let paving_record = project.record(paving).unwrap().clone();
        let cover_record = project.record(cover).unwrap().clone();
        let binding = project.catalog_binding(paving).unwrap().clone();
        let original = project.to_json().unwrap();
        let rev = project.revision();
        q.commit(
            &mut project,
            Edit::MoveEdge {
                edge: 0,
                delta: Point2::new(0., -2.),
            },
        )
        .unwrap();
        assert_eq!(project.revision(), rev + 1);
        assert_eq!(project.record(paving), Some(&paving_record));
        assert_eq!(project.catalog_binding(paving), Some(&binding));
        assert_eq!(
            Contour::from_record(&project, surface),
            Some(source.clone())
        );
        assert_eq!(project.paving_quantities(paving).unwrap().area_m2, 168.);
        let paved = project.to_json().unwrap();
        project.undo().unwrap();
        assert_eq!(project.to_json().unwrap(), original);
        project.redo().unwrap();
        assert_eq!(project.to_json().unwrap(), paved);
        g.commit(
            &mut project,
            Edit::InsertAfter {
                edge: 3,
                at: p(-2., 6.),
            },
        )
        .unwrap();
        assert_eq!(project.record(cover), Some(&cover_record));
        assert_eq!(project.catalog_binding(paving), Some(&binding));
        assert_eq!(Contour::from_record(&project, surface), Some(source));
        let bytes = project.to_json().unwrap();
        assert_eq!(
            Project::from_json(&bytes).unwrap().to_json().unwrap(),
            bytes
        );
    }
    #[test]
    fn real_tin_width_and_legacy_site_constraints_reject_atomic_outside_edit() {
        let mut project = project();
        let id = path(&mut project, vec![p(3., 2.), p(8., 2.)], 2.);
        let q = Contour::from_record(&project, id).unwrap();
        let tin = terrain::TerrainSource {
            samples: vec![
                (p(0., 0.), 10.),
                (p(12., 0.), 11.),
                (p(12., 12.), 12.),
                (p(0., 12.), 10.),
            ]
            .into_iter()
            .map(|(at, elevation)| terrain::Sample { at, elevation })
            .collect(),
            breaklines: vec![],
        }
        .build()
        .unwrap();
        let edit = Edit::Translate {
            delta: Point2::new(0., -1.5),
        };
        let shape = q.candidate(edit).unwrap();
        let Shape::Polyline { vertices } = shape.clone() else {
            panic!()
        };
        assert!(vertices.iter().all(|&v| tin.sample(v).is_some()));
        assert!(q.validate_tin(&shape, &tin).is_err()); // axis inside, ribbon outside
        let original = project.to_json().unwrap();
        let rev = project.revision();
        assert!(q.commit_on_tin(&mut project, edit, &tin).is_err());
        assert_eq!(project.to_json().unwrap(), original);
        assert_eq!(project.revision(), rev);
        q.commit_on_tin(
            &mut project,
            Edit::Translate {
                delta: Point2::new(0., 1.),
            },
            &tin,
        )
        .unwrap();
        assert_eq!(project.revision(), rev + 1);
        let mut legacy = project::site::reference_project().unwrap();
        let path = legacy.site().unwrap().paths[0].clone();
        let q = Contour::from_record(&legacy, path.entity).unwrap();
        assert_eq!(q.width_m, Some(path.width));
        let before = legacy.to_json().unwrap();
        let rev = legacy.revision();
        // Authoritative site validation rejects moving a legacy path outside
        // terrain, even without asking the optional 3D guard.
        assert!(
            q.commit(
                &mut legacy,
                Edit::Translate {
                    delta: Point2::new(5000., 0.)
                }
            )
            .is_err()
        );
        assert_eq!(legacy.to_json().unwrap(), before);
        assert_eq!(legacy.revision(), rev);
        let boundary = legacy.site().unwrap().boundary;
        let q = Contour::from_record(&legacy, boundary).unwrap();
        assert!(q.closed);
        assert!(
            q.commit(
                &mut legacy,
                Edit::Translate {
                    delta: Point2::new(5000., 0.)
                }
            )
            .is_err()
        );
        assert_eq!(legacy.to_json().unwrap(), before);
    }
}
