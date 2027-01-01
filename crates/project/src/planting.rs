//! A deterministic planting proposal is not an authoritative plant.
//! Only a reviewed explicit batch creates real project IDs.
use crate::{
    Artifact, Command, ConceptKind, ConceptSymbol, DetailedPlant, EntityId, Project, ProjectError,
    ProjectFile,
};
use geometry::{Point2, Shape, closest_on_segment};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use vegetation::{PlantId, PlantKind, ScatterSettings, scatter};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlantType {
    #[default]
    Birch,
    Spruce,
    Shrub,
    Fern,
}
impl PlantType {
    pub const ALL: [Self; 4] = [Self::Birch, Self::Spruce, Self::Shrub, Self::Fern];
    pub fn label(self) -> &'static str {
        match self {
            Self::Birch => "Берёза",
            Self::Spruce => "Хвойное",
            Self::Shrub => "Куст",
            Self::Fern => "Папоротник",
        }
    }
    pub fn model(self) -> &'static str {
        match self {
            Self::Birch => "grove/birch/procedural",
            Self::Spruce => "grove/spruce/procedural",
            Self::Shrub => "grove/shrub/procedural",
            Self::Fern => "grove/fern/scanned",
        }
    }
    pub fn dimensions(self) -> [f64; 4] {
        match self {
            Self::Birch => [2.5, 1.3, 13., 5.],
            Self::Spruce => [1.8, 1.0, 12., 4.],
            Self::Shrub => [0.5, 0.5, 1.8, 2.],
            Self::Fern => [0.3, 0.4, 0.7, 0.8],
        }
    }
    pub fn kind(self) -> ConceptKind {
        match self {
            Self::Birch | Self::Spruce => ConceptKind::Tree,
            Self::Shrub | Self::Fern => ConceptKind::Shrub,
        }
    }
    pub fn detail(self, source: EntityId, at: Point2) -> DetailedPlant {
        let [ph, pc, mh, mc] = self.dimensions();
        DetailedPlant {
            source_concept: source,
            position: at,
            species: self.label().into(),
            cultivar: None,
            model_key: self.model().into(),
            planting_height_m: ph,
            planting_crown_m: pc,
            mature_height_m: mh,
            mature_crown_m: mc,
            growth_years: if self == Self::Fern {
                3
            } else if self == Self::Shrub {
                5
            } else {
                20
            },
            specification:
                "Типовой визуальный экземпляр; параметры уточняются по посадочному материалу".into(),
            associated_material: None,
        }
    }
}
/// A real area-based ground cover specification, not individual decorative blades.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundCoverKind {
    #[default]
    Grass,
    Meadow,
}
impl GroundCoverKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Grass => "Газон",
            Self::Meadow => "Луг",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundCover {
    pub source_surface: EntityId,
    pub boundary: EntityId,
    pub kind: GroundCoverKind,
    pub density: f64,
    pub height_m: f64,
    pub seed: u64,
    pub spacing_m: f64,
    pub visible: bool,
}
#[derive(Clone, Debug)]
pub struct GroundCoverDraft {
    pub source_surface: EntityId,
    pub kind: GroundCoverKind,
    pub density: f64,
    pub height_m: f64,
    pub seed: u64,
    pub spacing_m: f64,
}
impl GroundCover {
    pub(super) fn valid_fields(&self, file: &ProjectFile) -> bool {
        matches!(file.record(self.source_surface),Some(Artifact::Surface{surface}) if surface.boundary!=self.boundary)
            && self.density.is_finite()
            && (0. ..=1.).contains(&self.density)
            && self.height_m.is_finite()
            && (0.02..=1.2).contains(&self.height_m)
            && self.spacing_m.is_finite()
            && (0.08..=2.).contains(&self.spacing_m)
    }
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        file.polygon(self.boundary) && self.valid_fields(file)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalSettings {
    pub plant: PlantType,
    pub seed: u64,
    pub spacing_m: f64,
    pub density: f64,
}
impl Default for ProposalSettings {
    fn default() -> Self {
        Self {
            plant: PlantType::Birch,
            seed: 42,
            spacing_m: 6.,
            density: 0.7,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedOrigin {
    pub mask: EntityId,
    pub plant: PlantType,
    pub seed: u64,
    pub spacing_m: f64,
    pub cell: PlantId,
}
impl GeneratedOrigin {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        matches!(file.record(self.mask), Some(Artifact::Surface { .. }))
            && self.spacing_m.is_finite()
            && (1. ..=30.).contains(&self.spacing_m)
            && self.cell.kind == PlantKind::Tree
    }
    pub(super) fn key(&self) -> (EntityId, PlantType, u64, u64, PlantId) {
        (
            self.mask,
            self.plant,
            self.seed,
            self.spacing_m.to_bits(),
            self.cell,
        )
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProposedPlant {
    pub origin: GeneratedOrigin,
    pub at: Point2,
    pub elevation: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PlantingProposal {
    pub revision: u64,
    pub mask: EntityId,
    pub settings: ProposalSettings,
    pub plants: Vec<ProposedPlant>,
}
/// Sample an editable stroke at equal world-space intervals, independent of event rate
/// for the same polyline. The final short remainder does not produce a duplicate.
pub fn brush_points(stroke: &[Point2], spacing_m: f64) -> Result<Vec<Point2>, String> {
    if stroke.is_empty()
        || stroke.len() > 4096
        || stroke.iter().any(|p| !p.finite())
        || !spacing_m.is_finite()
        || !(0.5..=30.).contains(&spacing_m)
    {
        return Err("Неверный штрих или шаг кисти".into());
    }
    let mut points = vec![stroke[0]];
    let mut remainder = spacing_m;
    for segment in stroke.windows(2) {
        let [a, b] = [segment[0], segment[1]];
        let length = a.distance(b);
        if !length.is_finite() {
            return Err("Слишком длинный штрих".into());
        }
        if length < 1e-10 {
            continue;
        }
        let mut along = remainder;
        while along <= length + 1e-9 {
            if points.len() >= 256 {
                return Err("Не более 256 условных объектов за один штрих".into());
            }
            let t = (along / length).clamp(0., 1.);
            points.push(Point2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
            along += spacing_m;
        }
        remainder = along - length;
    }
    Ok(points)
}
impl Project {
    /// The brush creates only Concept records, in one history revision.
    pub fn apply_symbol_brush(
        &mut self,
        points: &[Point2],
        kind: ConceptKind,
        note: Option<EntityId>,
    ) -> Result<Vec<EntityId>, ProjectError> {
        if points.is_empty()
            || points.len() > 256
            || points.iter().any(|p| !p.finite())
            || points
                .iter()
                .enumerate()
                .any(|(i, p)| points[..i].iter().any(|q| p.distance(*q) < 0.001))
        {
            return Err(ProjectError::InvalidMetadata);
        }
        let (label, diameter_m) = match kind {
            ConceptKind::Tree => ("Дерево", 5.),
            ConceptKind::Shrub => ("Куст", 2.),
            ConceptKind::PlantingMass => ("Посадочная масса", 4.),
        };
        let start = self.file.next_id;
        let ids = (0..points.len())
            .map(|i| start.checked_add(i as u64).ok_or(ProjectError::IdExhausted))
            .collect::<Result<Vec<_>, _>>()?;
        let commands = points
            .iter()
            .map(|&position| {
                Command::Append(Artifact::Symbol {
                    symbol: ConceptSymbol {
                        generation: None,
                        kind,
                        label: label.into(),
                        position,
                        diameter_m,
                        note,
                    },
                })
            })
            .collect();
        self.execute(Command::Batch(commands))?;
        Ok(ids)
    }
    /// Explicit stage transition: exactly one new independent Detail per selected symbol.
    pub fn detail_symbol_group(
        &mut self,
        ids: &[EntityId],
        typology: PlantType,
    ) -> Result<Vec<EntityId>, ProjectError> {
        let distinct = ids.iter().copied().collect::<BTreeSet<_>>();
        if ids.is_empty() || ids.len() > 256 || distinct.len() != ids.len() {
            return Err(ProjectError::InvalidMetadata);
        }
        let terrain = self
            .site()
            .map(|s| s.terrain.build())
            .transpose()
            .map_err(|e| ProjectError::InvalidSite(e.to_string()))?;
        let mut commands = vec![];
        let mut created = vec![];
        let start = self.file.next_id;
        for (i, &id) in ids.iter().enumerate() {
            let Some(Artifact::Symbol { symbol }) = self.record(id) else {
                return Err(ProjectError::InvalidMetadata);
            };
            if symbol.kind != typology.kind() && symbol.kind != ConceptKind::PlantingMass {
                return Err(ProjectError::InvalidSite(
                    "Тип модели не совпадает с условным объектом".into(),
                ));
            }
            if self
                .records()
                .iter()
                .any(|(_, a)| matches!(a,Artifact::Plant{plant} if plant.source_concept==id))
            {
                return Err(ProjectError::InvalidSite(
                    "В группе уже есть детальные экземпляры; выберите только новые замыслы".into(),
                ));
            }
            if terrain
                .as_ref()
                .is_some_and(|t| t.sample(symbol.position).is_none())
            {
                return Err(ProjectError::InvalidSite(
                    "Растение находится вне обследованной поверхности".into(),
                ));
            }
            created.push(
                start
                    .checked_add(i as u64)
                    .ok_or(ProjectError::IdExhausted)?,
            );
            commands.push(Command::Append(Artifact::Plant {
                plant: typology.detail(id, symbol.position),
            }));
        }
        self.execute(Command::Batch(commands))?;
        Ok(created)
    }
}
fn within_clearance(poly: &[Point2], p: Point2, clearance: f64) -> bool {
    spatial::contains_polygon(poly, p)
        && poly
            .iter()
            .zip(poly.iter().cycle().skip(1))
            .take(poly.len())
            .all(|(&a, &b)| closest_on_segment(p, a, b).distance(p) >= clearance)
}
fn outside_clearance(poly: &[Point2], p: Point2, clearance: f64) -> bool {
    !spatial::contains_polygon(poly, p)
        && poly
            .iter()
            .zip(poly.iter().cycle().skip(1))
            .take(poly.len())
            .all(|(&a, &b)| closest_on_segment(p, a, b).distance(p) >= clearance)
}
impl Project {
    pub fn offset_design_height(
        &mut self,
        delta: f64,
        reset: bool,
    ) -> Result<crate::Delta, ProjectError> {
        let mut site = self
            .site()
            .cloned()
            .ok_or_else(|| ProjectError::InvalidSite("Сначала создайте участок".into()))?;
        let survey = site
            .survey
            .as_ref()
            .ok_or_else(|| ProjectError::InvalidSite("Нет исходной топосъёмки".into()))?;
        if reset {
            site.terrain = survey.original.clone();
        } else {
            if !delta.is_finite() || delta.abs() > 10. {
                return Err(ProjectError::InvalidSite(
                    "Неверное изменение высоты".into(),
                ));
            }
            for sample in &mut site.terrain.samples {
                sample.elevation += delta;
            }
        }
        self.execute(Command::SetSite(Some(Box::new(site))))
    }
    pub fn add_site_path(
        &mut self,
        axis: Vec<Point2>,
        width: f64,
    ) -> Result<crate::Delta, ProjectError> {
        let mut site = self
            .site()
            .cloned()
            .ok_or_else(|| ProjectError::InvalidSite("Сначала создайте участок".into()))?;
        if site.graph.is_some() {
            return Err(ProjectError::InvalidSite(
                "Участок с явным графом: изменяйте пути в существующем графе".into(),
            ));
        }
        let entity = self.file.next_id;
        site.paths.push(crate::site::PathRef { entity, width });
        self.execute(Command::Batch(vec![
            Command::Add(Shape::Polyline { vertices: axis }),
            Command::SetSite(Some(Box::new(site))),
        ]))
    }
    pub fn set_site_path_width(
        &mut self,
        entity: EntityId,
        width: f64,
    ) -> Result<crate::Delta, ProjectError> {
        let mut site = self
            .site()
            .cloned()
            .ok_or_else(|| ProjectError::InvalidSite("Сначала создайте участок".into()))?;
        let path = site
            .paths
            .iter_mut()
            .find(|p| p.entity == entity)
            .ok_or(ProjectError::Missing(entity))?;
        path.width = width;
        self.execute(Command::SetSite(Some(Box::new(site))))
    }
    pub fn propose_planting(
        &self,
        mask: EntityId,
        settings: ProposalSettings,
    ) -> Result<PlantingProposal, String> {
        if self.geometry_v2_view().is_some() {
            return Err("Предпросмотр старого генератора посадок недоступен для Geometry 2.0 до P3; ручные растения сохранены".into());
        }
        if !settings.spacing_m.is_finite()
            || !(1. ..=30.).contains(&settings.spacing_m)
            || !(0. ..=1.).contains(&settings.density)
        {
            return Err("Проверьте шаг 1–30 м и плотность 0–100%".into());
        }
        let Some(Artifact::Surface { surface }) = self.record(mask) else {
            return Err("Выберите замкнутую концептуальную область".into());
        };
        let Some(Shape::Polygon { vertices }) = self.get(surface.boundary).map(|e| &e.shape) else {
            return Err("Нет контура области".into());
        };
        let site = self.site().ok_or("Сначала создайте участок с рельефом")?;
        let geo = site.geometry(|id| self.get(id).map(|e| &e.shape))?;
        let bounds = vertices.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |[lx, ly, hx, hy], p| [lx.min(p.x), ly.min(p.y), hx.max(p.x), hy.max(p.y)],
        );
        if ((bounds[2] - bounds[0]) / settings.spacing_m + 2.).ceil()
            * ((bounds[3] - bounds[1]) / settings.spacing_m + 2.).ceil()
            > 50_000.
        {
            return Err("Разбейте слишком большую область: предел 50 000 ячеек".into());
        }
        let cfg = ScatterSettings {
            seed: settings.seed,
            kind: PlantKind::Tree,
            spacing: settings.spacing_m,
            density: settings.density,
            max_slope: 45.,
            patches: vec![],
        };
        let anchor = self.frame().origin;
        let all_paths = self
            .all_path_designs()
            .into_iter()
            .map(|(_, p)| p)
            .collect::<Vec<_>>();
        let desired = scatter(&geo.tin, vertices, anchor, &all_paths, &cfg)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|p| p.id)
            .collect::<BTreeSet<_>>();
        let full = scatter(
            &geo.tin,
            vertices,
            anchor,
            &all_paths,
            &ScatterSettings { density: 1., ..cfg },
        )
        .map_err(|e| e.to_string())?;
        if full.len() > 5000 {
            return Err("Слишком большая область: не более 5000 кандидатов за один проход".into());
        }
        let radius = settings.plant.dimensions()[3] / 2.;
        let existing = self
            .records()
            .iter()
            .filter_map(|(_, a)| match a {
                Artifact::Plant { plant } => Some((plant.position, plant.mature_crown_m / 2.)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let paving = self
            .records()
            .iter()
            .filter_map(|(_, a)| match a {
                Artifact::Paving { paving } => match self.get(paving.boundary).map(|e| &e.shape) {
                    Some(Shape::Polygon { vertices }) => Some(vertices.as_slice()),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        let seen = self
            .records()
            .iter()
            .filter_map(|(_, a)| match a {
                Artifact::Symbol { symbol } => symbol.generation.as_ref().map(GeneratedOrigin::key),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        // Exclude overlaps on the density=1 candidate stream first. Reducing density thus
        // removes candidates but never relocates or invents a retained candidate.
        let mut accepted: Vec<Point2> = vec![];
        let mut plants = vec![];
        for p in full {
            let origin = GeneratedOrigin {
                mask,
                plant: settings.plant,
                seed: settings.seed,
                spacing_m: settings.spacing_m,
                cell: p.id,
            };
            if seen.contains(&origin.key())
                || !within_clearance(vertices, p.at, radius)
                || !within_clearance(&geo.boundary, p.at, radius)
                || all_paths.iter().any(|a| a.excludes(p.at, radius))
                || paving
                    .iter()
                    .any(|poly| !outside_clearance(poly, p.at, radius))
                || existing.iter().any(|(q, r)| q.distance(p.at) < radius + r)
                || accepted.iter().any(|q| q.distance(p.at) < radius * 2.)
            {
                continue;
            }
            accepted.push(p.at);
            if desired.contains(&p.id) {
                plants.push(ProposedPlant {
                    origin,
                    at: p.at,
                    elevation: p.elevation,
                });
            }
        }
        Ok(PlantingProposal {
            revision: self.revision(),
            mask,
            settings,
            plants,
        })
    }
    pub fn bake_planting(
        &mut self,
        proposal: &PlantingProposal,
    ) -> Result<crate::Delta, ProjectError> {
        if self.geometry_v2_view().is_some() {
            return Err(ProjectError::GeometryV2(
                "Применение старой генерации посадок Geometry 2.0 ожидает P3".into(),
            ));
        }
        if proposal.revision != self.revision()
            || self
                .propose_planting(proposal.mask, proposal.settings)
                .map_err(ProjectError::InvalidSite)?
                != *proposal
        {
            return Err(ProjectError::InvalidSite(
                "Предпросмотр устарел. Постройте его заново.".into(),
            ));
        }
        if proposal.plants.is_empty() {
            return Err(ProjectError::InvalidSite(
                "Нет новых растений для применения".into(),
            ));
        }
        let mut id = self.file.next_id;
        let mut commands = vec![];
        for p in &proposal.plants {
            let plant = proposal.settings.plant;
            commands.push(Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: Some(p.origin.clone()),
                    kind: plant.kind(),
                    label: plant.label().into(),
                    position: p.at,
                    diameter_m: plant.dimensions()[3],
                    note: None,
                },
            }));
            commands.push(Command::Append(Artifact::Plant {
                plant: plant.detail(id, p.at),
            }));
            id = id.checked_add(2).ok_or(ProjectError::IdExhausted)?;
        }
        self.execute(Command::Batch(commands))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SurfaceDraft, site::reference_project};
    #[test]
    fn brush_sampling_and_group_transition_are_atomic() {
        let a = Point2::new(0., 0.);
        let b = Point2::new(10., 0.);
        let coarse = brush_points(&[a, b], 2.).unwrap();
        assert_eq!(
            coarse,
            brush_points(&[a, Point2::new(3., 0.), Point2::new(7., 0.), b], 2.).unwrap()
        );
        let mut p = Project::new(
            crate::Crs::Local {
                name: "test".into(),
            },
            a,
        )
        .unwrap();
        let ids = p
            .apply_symbol_brush(&coarse, ConceptKind::Tree, None)
            .unwrap();
        assert_eq!(ids.len(), 6);
        assert!(
            p.records()
                .iter()
                .all(|(_, a)| matches!(a, Artifact::Symbol { .. }))
        );
        let after_brush = p.to_json().unwrap();
        assert!(p.detail_symbol_group(&ids, PlantType::Fern).is_err());
        assert_eq!(p.to_json().unwrap(), after_brush);
        let plants = p.detail_symbol_group(&ids, PlantType::Birch).unwrap();
        assert_eq!(plants.len(), 6);
        assert!(p.detail_symbol_group(&ids, PlantType::Birch).is_err());
        let complete = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&complete).unwrap().to_json().unwrap(),
            complete
        );
        p.undo().unwrap();
        assert_eq!(p.records().len(), 6);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), complete);
        p.undo().unwrap();
        p.undo().unwrap();
        assert!(p.records().is_empty());
    }
    #[test]
    fn ground_cover_owns_boundary_and_schema10_only_when_needed() {
        let mut p = Project::new(
            crate::Crs::Local {
                name: "test".into(),
            },
            Point2::default(),
        )
        .unwrap();
        p.execute(Command::CreateConceptSurface(crate::SurfaceDraft {
            vertices: vec![
                Point2::new(0., 0.),
                Point2::new(10., 0.),
                Point2::new(10., 5.),
                Point2::new(0., 5.),
            ],
            label: "Область".into(),
            note: None,
            tint: [95, 135, 75],
            texture_ref: None,
        }))
        .unwrap();
        let source = p.records().last().unwrap().0;
        let legacy = p.to_json().unwrap();
        assert!(legacy.contains("\"schema_version\": 6"));
        let draft = GroundCoverDraft {
            source_surface: source,
            kind: GroundCoverKind::Meadow,
            density: 0.8,
            height_m: 0.3,
            seed: 42,
            spacing_m: 0.15,
        };
        p.execute(Command::CreateGroundCover(draft.clone()))
            .unwrap();
        let (id, artifact) = p.records().last().unwrap().clone();
        let Artifact::GroundCover { mut cover } = artifact else {
            panic!()
        };
        let Artifact::Surface { surface } = p.record(source).unwrap() else {
            panic!()
        };
        assert_ne!(cover.boundary, surface.boundary);
        assert_eq!(p.get(cover.boundary).unwrap().shape.area(), Some(50.));
        let json = p.to_json().unwrap();
        assert!(json.contains("\"schema_version\": 10"));
        assert!(
            Project::from_json(&json.replace("\"schema_version\": 10", "\"schema_version\": 9"))
                .is_err()
        );
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
        cover.density = 2.;
        assert!(
            p.execute(Command::ReplaceRecord {
                id,
                item: Artifact::GroundCover {
                    cover: cover.clone()
                }
            })
            .is_err()
        );
        cover.density = 0.5;
        cover.visible = false;
        p.execute(Command::ReplaceRecord {
            id,
            item: Artifact::GroundCover { cover },
        })
        .unwrap();
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), json);
        p.undo().unwrap();
        assert_eq!(p.records().len(), 1);
        assert!(p.to_json().unwrap().contains("\"schema_version\": 6"));
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), json);
    }
    #[test]
    fn stable_mask_proposal_bake_one_undo_no_duplicate() {
        let mut project = reference_project().unwrap();
        let _ = project
            .execute(Command::CreateConceptSurface(SurfaceDraft {
                vertices: vec![
                    Point2::new(-48., -48.),
                    Point2::new(48., -48.),
                    Point2::new(48., 48.),
                    Point2::new(-48., 48.),
                ],
                label: "Маска".into(),
                note: None,
                tint: [70, 120, 70],
                texture_ref: None,
            }))
            .unwrap();
        let mask = project.records().last().unwrap().0;
        let cfg = ProposalSettings {
            density: 1.,
            ..Default::default()
        };
        let full = project.propose_planting(mask, cfg).unwrap();
        let half = project
            .propose_planting(
                mask,
                ProposalSettings {
                    density: 0.5,
                    ..cfg
                },
            )
            .unwrap();
        assert!(!half.plants.is_empty() && half.plants.len() < full.plants.len());
        assert!(half.plants.iter().all(|p| full.plants.contains(p)));
        let area = project
            .site()
            .unwrap()
            .geometry(|id| project.get(id).map(|e| &e.shape))
            .unwrap();
        for (i, p) in full.plants.iter().enumerate() {
            assert!(area.paths.iter().all(|a| !a.excludes(p.at, 2.5)));
            assert!(full.plants[..i].iter().all(|q| q.at.distance(p.at) >= 5.));
        }
        assert_eq!(project.propose_planting(mask, cfg).unwrap(), full);
        let before = project.records().len();
        project.bake_planting(&half).unwrap();
        assert_eq!(project.records().len(), before + 2 * half.plants.len());
        assert!(project.bake_planting(&half).is_err());
        let saved = project.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        project.undo().unwrap();
        assert_eq!(project.records().len(), before);
        project.redo().unwrap();
        assert_eq!(project.to_json().unwrap(), saved);
        assert!(
            project
                .propose_planting(
                    mask,
                    ProposalSettings {
                        density: 0.5,
                        ..cfg
                    }
                )
                .unwrap()
                .plants
                .is_empty()
        );
        let (id, mut moved) = project
            .records()
            .iter()
            .find_map(|(id, a)| match a {
                Artifact::Plant { plant } => Some((*id, plant.clone())),
                _ => None,
            })
            .unwrap();
        let symbol_id = moved.source_concept;
        let origin = match project.record(symbol_id).unwrap() {
            Artifact::Symbol { symbol } => symbol.generation.clone().unwrap(),
            _ => unreachable!(),
        };
        moved.position = moved.position.offset(0.1, 0.);
        project
            .execute(Command::ReplaceRecord {
                id,
                item: Artifact::Plant {
                    plant: moved.clone(),
                },
            })
            .unwrap();
        let next = project.propose_planting(mask, cfg).unwrap();
        assert!(next.plants.iter().all(|p| p.origin.key() != origin.key()));
        if !next.plants.is_empty() {
            project.bake_planting(&next).unwrap();
        }
        assert_eq!(project.record(id), Some(&Artifact::Plant { plant: moved }));
    }
}
