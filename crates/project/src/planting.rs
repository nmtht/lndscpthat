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
        let desired = scatter(&geo.tin, vertices, anchor, &geo.paths, &cfg)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|p| p.id)
            .collect::<BTreeSet<_>>();
        let full = scatter(
            &geo.tin,
            vertices,
            anchor,
            &geo.paths,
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
                || geo.paths.iter().any(|a| a.excludes(p.at, radius))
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
