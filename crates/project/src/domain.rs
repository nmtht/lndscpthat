//! Semantic landscape objects, deliberately separate from freeform drawings and CAD geometry.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasPoint {
    pub x: f64,
    pub y: f64,
}
impl CanvasPoint {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    fn valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.x.abs() <= 1_000_000.
            && self.y.abs() <= 1_000_000.
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisionLink {
    pub from: EntityId,
    pub to: EntityId,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisionLayout {
    pub positions: BTreeMap<EntityId, CanvasPoint>,
    pub links: Vec<VisionLink>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_notes: BTreeMap<EntityId, EntityId>,
}
impl VisionLayout {
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.links.is_empty() && self.source_notes.is_empty()
    }
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        let note = |id| matches!(file.record(id), Some(Artifact::Note { .. }));
        let mut unique = std::collections::BTreeSet::new();
        self.source_notes.iter().all(|(&source, &n)| {
            matches!(file.record(source), Some(Artifact::SourceLayer { .. })) && note(n)
        }) && self.positions.iter().all(|(&id, p)| {
            p.valid()
                && matches!(
                    file.record(id),
                    Some(Artifact::Note { .. } | Artifact::Sheet { .. })
                )
        }) && self
            .links
            .iter()
            .all(|l| l.from != l.to && note(l.from) && note(l.to) && unique.insert(*l))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConceptKind {
    Tree,
    Shrub,
    PlantingMass,
}
/// A design intention, not a half-populated nursery/model specification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptSymbol {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<crate::planting::GeneratedOrigin>,
    pub kind: ConceptKind,
    pub label: String,
    pub position: Point2,
    pub diameter_m: f64,
    pub note: Option<EntityId>,
}
impl ConceptSymbol {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        self.generation.as_ref().is_none_or(|g| g.valid(file))
            && self.position.finite()
            && positive(self.diameter_m)
            && !self.label.trim().is_empty()
            && self
                .note
                .is_none_or(|id| matches!(file.record(id), Some(Artifact::Note { .. })))
    }
}
/// A separate designed planting instance. Several can intentionally reference the same symbol.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailedPlant {
    pub source_concept: EntityId,
    pub position: Point2,
    pub species: String,
    pub cultivar: Option<String>,
    pub model_key: String,
    pub planting_height_m: f64,
    pub planting_crown_m: f64,
    pub mature_height_m: f64,
    pub mature_crown_m: f64,
    pub growth_years: u16,
    pub specification: String,
    pub associated_material: Option<String>,
}
impl DetailedPlant {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        matches!(
            file.record(self.source_concept),
            Some(Artifact::Symbol { .. })
        ) && self.position.finite()
            && !self.species.trim().is_empty()
            && !self.model_key.trim().is_empty()
            && !self.specification.trim().is_empty()
            && self.cultivar.as_ref().is_none_or(|s| !s.trim().is_empty())
            && self
                .associated_material
                .as_ref()
                .is_none_or(|s| !s.trim().is_empty())
            && positive(self.planting_height_m)
            && positive(self.planting_crown_m)
            && positive(self.mature_height_m)
            && positive(self.mature_crown_m)
            && self.mature_height_m >= self.planting_height_m
            && self.mature_crown_m >= self.planting_crown_m
            && (1..=500).contains(&self.growth_years)
    }
}
/// A sketch surface only has visual treatment. Its exact source polygon is a stable geometry ID.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptSurface {
    pub boundary: EntityId,
    pub label: String,
    pub note: Option<EntityId>,
    pub tint: [u8; 3],
    pub texture_ref: Option<String>,
}
impl ConceptSurface {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        file.polygon(self.boundary) && self.valid_fields(file)
    }
    pub(super) fn valid_fields(&self, file: &ProjectFile) -> bool {
        !self.label.trim().is_empty()
            && self
                .note
                .is_none_or(|id| matches!(file.record(id), Some(Artifact::Note { .. })))
            && self
                .texture_ref
                .as_ref()
                .is_none_or(|s| !s.trim().is_empty())
    }
}
/// A drawing gesture becomes a polygon and its conceptual surface record in one undoable command.
#[derive(Clone, Debug)]
pub struct SurfaceDraft {
    pub vertices: Vec<Point2>,
    pub label: String,
    pub note: Option<EntityId>,
    pub tint: [u8; 3],
    pub texture_ref: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PavingKind {
    UnitPaving,
    Slab,
    LooseAggregate,
    Deck,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssemblyLayer {
    pub material: String,
    pub thickness_mm: f64,
}
/// A detailed construction object owns a different outline; the sketch is not overwritten.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailedPaving {
    pub source_surface: EntityId,
    pub boundary: EntityId,
    pub kind: PavingKind,
    pub material: String,
    pub format_mm: [f64; 2],
    pub pattern: String,
    pub thickness_mm: f64,
    pub layers: Vec<AssemblyLayer>,
    pub specification: String,
}
impl DetailedPaving {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        file.polygon(self.boundary) && self.valid_fields(file)
    }
    pub(super) fn valid_fields(&self, file: &ProjectFile) -> bool {
        matches!(file.record(self.source_surface),Some(Artifact::Surface{surface}) if surface.boundary!=self.boundary)
            && !self.material.trim().is_empty()
            && !self.pattern.trim().is_empty()
            && !self.specification.trim().is_empty()
            && self.format_mm.into_iter().all(positive)
            && positive(self.thickness_mm)
            && !self.layers.is_empty()
            && self
                .layers
                .iter()
                .all(|l| !l.material.trim().is_empty() && positive(l.thickness_mm))
    }
}
/// Explicit detailing copies a source outline to a new geometry ID, with design assumptions.
#[derive(Clone, Debug)]
pub struct PavingDraft {
    pub source_surface: EntityId,
    pub kind: PavingKind,
    pub material: String,
    pub format_mm: [f64; 2],
    pub pattern: String,
    pub thickness_mm: f64,
    pub layers: Vec<AssemblyLayer>,
    pub specification: String,
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        Project::new(
            Crs::Local {
                name: "garden".into(),
            },
            Point2::default(),
        )
        .unwrap()
    }
    fn add(p: &mut Project, item: Artifact) -> EntityId {
        p.execute(Command::Append(item)).unwrap().id
    }
    fn note(p: &mut Project, text: &str) -> EntityId {
        add(p, Artifact::Note { text: text.into() })
    }
    fn polygon(x: f64) -> Shape {
        Shape::Polygon {
            vertices: vec![
                Point2::new(x, 0.),
                Point2::new(x + 10., 0.),
                Point2::new(x + 10., 10.),
                Point2::new(x, 10.),
            ],
        }
    }
    #[test]
    fn layout_and_text_preserve_identity_history_and_legacy() {
        let mut p = project();
        let a = note(&mut p, "Shade");
        let b = note(&mut p, "Rain");
        let old = p.to_json().unwrap();
        assert!(old.contains("\"schema_version\": 5"));
        assert_eq!(Project::from_json(&old).unwrap().to_json().unwrap(), old);
        let mut layout = VisionLayout::default();
        layout.positions.insert(a, CanvasPoint::new(40., 90.));
        layout.positions.insert(b, CanvasPoint::new(330., 180.));
        layout.links.push(VisionLink { from: a, to: b });
        p.execute(Command::SetVision(Box::new(layout.clone())))
            .unwrap();
        p.execute(Command::ReplaceRecord {
            id: a,
            item: Artifact::Note {
                text: "Shade\nAt noon".into(),
            },
        })
        .unwrap();
        let saved = p.to_json().unwrap();
        assert!(saved.contains("\"schema_version\": 6"));
        let q = Project::from_json(&saved).unwrap();
        assert_eq!(q.vision(), &layout);
        assert_eq!(q.record(a), p.record(a));
        assert!(
            Project::from_json(&saved.replace("\"schema_version\": 6", "\"schema_version\": 5"))
                .is_err()
        );
        let rev = p.revision();
        let mut invalid = layout.clone();
        invalid.links.push(VisionLink { from: a, to: a });
        assert!(p.execute(Command::SetVision(Box::new(invalid))).is_err());
        let mut invalid = layout.clone();
        invalid.positions.insert(a, CanvasPoint::new(f64::NAN, 0.));
        assert!(p.execute(Command::SetVision(Box::new(invalid))).is_err());
        assert_eq!(p.revision(), rev);
        p.undo().unwrap();
        assert_eq!(
            p.record(a),
            Some(&Artifact::Note {
                text: "Shade".into()
            })
        );
        assert_eq!(p.vision(), &layout);
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), old);
        p.redo().unwrap();
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
    }
    fn detailed(source: EntityId, position: Point2) -> DetailedPlant {
        DetailedPlant {
            source_concept: source,
            position,
            species: "Betula pendula".into(),
            cultivar: None,
            model_key: "grove/birch/procedural".into(),
            planting_height_m: 2.5,
            planting_crown_m: 1.2,
            mature_height_m: 12.,
            mature_crown_m: 5.,
            growth_years: 15,
            specification: "Editable design placeholder".into(),
            associated_material: Some("Mulch".into()),
        }
    }
    #[test]
    fn explicit_plant_instances_keep_source_and_independent_geometry() {
        let mut p = project();
        let idea = note(&mut p, "Grove");
        let concept = add(
            &mut p,
            Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind: ConceptKind::Tree,
                    label: "Accent tree".into(),
                    position: Point2::new(10., 10.),
                    diameter_m: 5.,
                    note: Some(idea),
                },
            },
        );
        let initial = p.record(concept).cloned().unwrap();
        assert!(
            p.records()
                .iter()
                .all(|(_, a)| !matches!(a, Artifact::Plant { .. }))
        );
        let a = add(
            &mut p,
            Artifact::Plant {
                plant: detailed(concept, Point2::new(10., 10.)),
            },
        );
        let b = add(
            &mut p,
            Artifact::Plant {
                plant: detailed(concept, Point2::new(16., 10.)),
            },
        );
        assert_ne!(a, b);
        let moved = detailed(concept, Point2::new(18., 12.));
        p.execute(Command::ReplaceRecord {
            id: b,
            item: Artifact::Plant {
                plant: moved.clone(),
            },
        })
        .unwrap();
        assert_eq!(p.record(concept), Some(&initial));
        assert_eq!(
            p.record(a),
            Some(&Artifact::Plant {
                plant: detailed(concept, Point2::new(10., 10.))
            })
        );
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        let rev = p.revision();
        let mut bad = moved.clone();
        bad.mature_height_m = 0.;
        assert!(
            p.execute(Command::ReplaceRecord {
                id: b,
                item: Artifact::Plant { plant: bad }
            })
            .is_err()
        );
        assert!(
            p.execute(Command::Append(Artifact::Plant {
                plant: detailed(idea, Point2::default())
            }))
            .is_err()
        );
        assert_eq!(p.revision(), rev);
        p.undo().unwrap();
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
    }
    #[test]
    fn surfaces_keep_distinct_source_and_construction_outlines() {
        let mut p = project();
        let source_shape = p.execute(Command::Add(polygon(0.))).unwrap().id;
        let surface = add(
            &mut p,
            Artifact::Surface {
                surface: ConceptSurface {
                    boundary: source_shape,
                    label: "Terrace sketch".into(),
                    note: None,
                    tint: [190, 160, 110],
                    texture_ref: None,
                },
            },
        );
        let detail_shape = p.execute(Command::Add(polygon(0.))).unwrap().id;
        let paving = DetailedPaving {
            source_surface: surface,
            boundary: detail_shape,
            kind: PavingKind::UnitPaving,
            material: "Stone".into(),
            format_mm: [200., 100.],
            pattern: "Running bond".into(),
            thickness_mm: 60.,
            layers: vec![
                AssemblyLayer {
                    material: "Bedding".into(),
                    thickness_mm: 30.,
                },
                AssemblyLayer {
                    material: "Base".into(),
                    thickness_mm: 150.,
                },
            ],
            specification: "Design assumptions, verify structure".into(),
        };
        let id = add(
            &mut p,
            Artifact::Paving {
                paving: paving.clone(),
            },
        );
        let rev = p.revision();
        let mut bad = paving.clone();
        bad.boundary = source_shape;
        assert!(
            p.execute(Command::Append(Artifact::Paving { paving: bad }))
                .is_err()
        );
        assert!(
            p.execute(Command::Replace {
                id: source_shape,
                shape: Shape::Point {
                    at: Point2::default()
                }
            })
            .is_err()
        );
        assert!(p.execute(Command::Delete(detail_shape)).is_err());
        assert_eq!(p.revision(), rev);
        let source = p.get(source_shape).cloned();
        p.execute(Command::Transform {
            id: detail_shape,
            transform: Similarity2::translation(1., 0.),
        })
        .unwrap();
        assert_eq!(p.get(source_shape).cloned(), source);
        assert_eq!(p.record(id), Some(&Artifact::Paving { paving }));
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
    }
    #[test]
    fn direct_surface_and_detail_are_each_one_undo() {
        let mut p = project();
        let Shape::Polygon { vertices } = polygon(0.) else {
            unreachable!()
        };
        let delta = p
            .execute(Command::CreateConceptSurface(SurfaceDraft {
                vertices,
                label: "Walk".into(),
                note: None,
                tint: [170, 155, 130],
                texture_ref: None,
            }))
            .unwrap();
        let contour = delta.id;
        let id = p.records()[0].0;
        let source = p.get(contour).cloned().unwrap();
        let before = p.to_json().unwrap();
        let detail = p
            .execute(Command::CreateDetailedPaving(PavingDraft {
                source_surface: id,
                kind: PavingKind::UnitPaving,
                material: "Stone".into(),
                format_mm: [200., 100.],
                pattern: "Running bond".into(),
                thickness_mm: 60.,
                layers: vec![AssemblyLayer {
                    material: "Bedding".into(),
                    thickness_mm: 30.,
                }],
                specification: "Illustrative specification".into(),
            }))
            .unwrap();
        assert_ne!(detail.id, contour);
        assert_eq!(p.get(detail.id), Some(&source));
        p.undo().unwrap();
        assert_eq!(p.records().len(), 1);
        assert!(p.get(detail.id).is_none());
        assert_eq!(p.get(contour), Some(&source));
        p.redo().unwrap();
        assert_eq!(p.get(detail.id), Some(&source));
        p.undo().unwrap();
        p.undo().unwrap();
        assert!(p.records().is_empty());
        assert_eq!(p.entities().count(), 0);
        assert!(!before.is_empty());
    }
}
