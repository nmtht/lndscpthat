//! L3 reusable project-local catalogs. Catalog edits are versioned; explicit
//! assignments freeze a passport and copy editable parameters to actual objects.
//! A passport or visual asset is not a certification of nursery/material data.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogSource {
    pub reference: String,
    /// User-entered ISO date, if known; empty means not recorded.
    pub date: String,
}

impl CatalogSource {
    fn valid(&self) -> bool {
        !self.reference.trim().is_empty() && (self.date.is_empty() || valid_date(&self.date))
    }
}

fn valid_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes
            .iter()
            .enumerate()
            .any(|(i, b)| i != 4 && i != 7 && !b.is_ascii_digit())
    {
        return false;
    }
    let year = s[..4].parse::<u32>().unwrap_or(0);
    let month = s[5..7].parse::<u32>().unwrap_or(0);
    let day = s[8..].parse::<u32>().unwrap_or(0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(400) || (year.is_multiple_of(4) && !year.is_multiple_of(100)) => {
            29
        }
        2 => 28,
        _ => 0,
    };
    year > 0 && day > 0 && day <= days
}

fn nonempty(s: &str) -> bool {
    !s.trim().is_empty()
}

// Authoring guardrails protect f32 rendering and quantity arithmetic;
// they are not horticultural or construction design recommendations.
fn bounded_positive(n: f64, max: f64) -> bool {
    n.is_finite() && n > 0. && n <= max
}

fn source_valid(source: &Option<CatalogSource>) -> bool {
    source.as_ref().is_none_or(CatalogSource::valid)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantProfile {
    pub name: String,
    pub species: String,
    pub cultivar: Option<String>,
    pub model_key: String,
    pub planting_height_m: f64,
    pub planting_crown_m: f64,
    pub mature_height_m: f64,
    pub mature_crown_m: f64,
    pub growth_years: u16,
    pub root_ball_diameter_cm: Option<f64>,
    pub container_litres: Option<f64>,
    pub spacing_m: Option<f64>,
    pub specification: String,
    pub source: Option<CatalogSource>,
}

impl Default for PlantProfile {
    fn default() -> Self {
        Self {
            name: "Пример · берёза".into(),
            species: "Betula pendula".into(),
            cultivar: None,
            model_key: "grove/birch/procedural".into(),
            planting_height_m: 2.5,
            planting_crown_m: 1.2,
            mature_height_m: 12.,
            mature_crown_m: 5.,
            growth_years: 15,
            root_ball_diameter_cm: None,
            container_litres: None,
            spacing_m: None,
            specification: "Иллюстративные проектные параметры; не паспорт питомника".into(),
            source: None,
        }
    }
}

impl PlantProfile {
    pub fn valid(&self) -> bool {
        nonempty(&self.name)
            && nonempty(&self.species)
            && self.cultivar.as_ref().is_none_or(|v| nonempty(v))
            && nonempty(&self.model_key)
            && nonempty(&self.specification)
            && bounded_positive(self.planting_height_m, 500.)
            && bounded_positive(self.planting_crown_m, 500.)
            && bounded_positive(self.mature_height_m, 500.)
            && bounded_positive(self.mature_crown_m, 500.)
            && self.mature_height_m >= self.planting_height_m
            && self.mature_crown_m >= self.planting_crown_m
            && (1..=500).contains(&self.growth_years)
            && self
                .root_ball_diameter_cm
                .is_none_or(|v| bounded_positive(v, 10_000.))
            && self
                .container_litres
                .is_none_or(|v| bounded_positive(v, 1_000_000.))
            && self.spacing_m.is_none_or(|v| bounded_positive(v, 100_000.))
            && source_valid(&self.source)
    }

    fn copy_to(&self, plant: &mut DetailedPlant) {
        plant.species.clone_from(&self.species);
        plant.cultivar.clone_from(&self.cultivar);
        plant.model_key.clone_from(&self.model_key);
        plant.planting_height_m = self.planting_height_m;
        plant.planting_crown_m = self.planting_crown_m;
        plant.mature_height_m = self.mature_height_m;
        plant.mature_crown_m = self.mature_crown_m;
        plant.growth_years = self.growth_years;
        plant.specification.clone_from(&self.specification);
    }

    pub(super) fn detail(&self, source_concept: EntityId, position: Point2) -> DetailedPlant {
        DetailedPlant {
            source_concept,
            position,
            species: self.species.clone(),
            cultivar: self.cultivar.clone(),
            model_key: self.model_key.clone(),
            planting_height_m: self.planting_height_m,
            planting_crown_m: self.planting_crown_m,
            mature_height_m: self.mature_height_m,
            mature_crown_m: self.mature_crown_m,
            growth_years: self.growth_years,
            specification: self.specification.clone(),
            associated_material: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialProfile {
    pub name: String,
    /// Explicit legacy visual-family key; not a physical material passport.
    pub renderer_key: String,
    pub specification: String,
    pub source: Option<CatalogSource>,
}

impl Default for MaterialProfile {
    fn default() -> Self {
        Self {
            name: "Пример · камень".into(),
            renderer_key: "Stone pavers".into(),
            specification: "Пример материала, характеристики не подтверждены".into(),
            source: None,
        }
    }
}

impl MaterialProfile {
    pub fn valid(&self) -> bool {
        nonempty(&self.name)
            && nonempty(&self.renderer_key)
            && nonempty(&self.specification)
            && source_valid(&self.source)
    }
}

/// A frozen material name and visual key; optional provenance references a
/// reusable material record. Later edits to that record do not change this use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialSelection {
    pub catalog_id: Option<EntityId>,
    pub catalog_revision: Option<u32>,
    pub name: String,
    pub renderer_key: String,
    pub specification: Option<String>,
    pub source: Option<CatalogSource>,
}

impl Default for MaterialSelection {
    fn default() -> Self {
        let profile = MaterialProfile::default();
        Self {
            catalog_id: None,
            catalog_revision: None,
            name: profile.name,
            renderer_key: profile.renderer_key,
            specification: Some(profile.specification),
            source: profile.source,
        }
    }
}

impl MaterialSelection {
    fn valid(&self) -> bool {
        nonempty(&self.name)
            && nonempty(&self.renderer_key)
            && self.specification.as_ref().is_none_or(|v| nonempty(v))
            && source_valid(&self.source)
    }
    fn valid_in(&self, file: &ProjectFile) -> bool {
        self.valid()
            && match (self.catalog_id, self.catalog_revision) {
                (None, None) => true,
                (Some(id), Some(revision)) => match file.record(id) {
                    Some(Artifact::MaterialCatalog { entry }) => {
                        revision > 0
                            && revision <= entry.revision
                            && self.specification.is_some()
                            && (revision != entry.revision
                                || (self.name == entry.profile.name
                                    && self.renderer_key == entry.profile.renderer_key
                                    && self.specification.as_deref()
                                        == Some(entry.profile.specification.as_str())
                                    && self.source == entry.profile.source))
                    }
                    _ => false,
                },
                _ => false,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogLayer {
    pub material: MaterialSelection,
    pub thickness_mm: f64,
}

impl Default for CatalogLayer {
    fn default() -> Self {
        Self {
            material: MaterialSelection {
                catalog_id: None,
                catalog_revision: None,
                name: "Пример · основание".into(),
                renderer_key: "Gravel base".into(),
                specification: None,
                source: None,
            },
            thickness_mm: 150.,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PavingProfile {
    pub name: String,
    pub kind: PavingKind,
    pub material: MaterialSelection,
    pub format_mm: [f64; 2],
    /// Design joint width. Gross assembly volumes do not subtract joints.
    pub joint_mm: f64,
    pub pattern: String,
    pub thickness_mm: f64,
    pub layers: Vec<CatalogLayer>,
    pub specification: String,
    pub source: Option<CatalogSource>,
}

impl Default for PavingProfile {
    fn default() -> Self {
        Self {
            name: "Пример · мощение".into(),
            kind: PavingKind::UnitPaving,
            material: MaterialSelection::default(),
            format_mm: [200., 100.],
            joint_mm: 3.,
            pattern: "Running bond".into(),
            thickness_mm: 60.,
            layers: vec![
                CatalogLayer {
                    material: MaterialSelection {
                        catalog_id: None,
                        catalog_revision: None,
                        name: "Пример · постель".into(),
                        renderer_key: "Bedding".into(),
                        specification: None,
                        source: None,
                    },
                    thickness_mm: 30.,
                },
                CatalogLayer::default(),
            ],
            specification: "Иллюстративная конструкция; не инженерная рекомендация".into(),
            source: None,
        }
    }
}

impl PavingProfile {
    pub fn valid(&self) -> bool {
        nonempty(&self.name)
            && self.material.valid()
            && self
                .format_mm
                .into_iter()
                .all(|v| bounded_positive(v, 100_000.))
            && self.joint_mm.is_finite()
            && self.joint_mm >= 0.
            && self.joint_mm < self.format_mm[0].min(self.format_mm[1])
            && nonempty(&self.pattern)
            && bounded_positive(self.thickness_mm, 10_000.)
            && !self.layers.is_empty()
            && self.layers.len() <= 12
            && self
                .layers
                .iter()
                .all(|l| l.material.valid() && bounded_positive(l.thickness_mm, 10_000.))
            && (self.thickness_mm + self.layers.iter().map(|l| l.thickness_mm).sum::<f64>())
                .is_finite()
            && nonempty(&self.specification)
            && source_valid(&self.source)
    }

    pub(super) fn valid_in(&self, file: &ProjectFile) -> bool {
        self.valid()
            && self.material.valid_in(file)
            && self.layers.iter().all(|l| l.material.valid_in(file))
    }

    fn actual_layers(&self) -> Vec<AssemblyLayer> {
        self.layers
            .iter()
            .map(|l| AssemblyLayer {
                material: l.material.renderer_key.clone(),
                thickness_mm: l.thickness_mm,
            })
            .collect()
    }

    fn copy_to(&self, paving: &mut DetailedPaving) {
        paving.kind = self.kind;
        paving.material.clone_from(&self.material.renderer_key);
        paving.format_mm = self.format_mm;
        paving.pattern.clone_from(&self.pattern);
        paving.thickness_mm = self.thickness_mm;
        paving.layers = self.actual_layers();
        paving.specification.clone_from(&self.specification);
    }

    pub(super) fn draft(&self, source_surface: EntityId) -> PavingDraft {
        PavingDraft {
            source_surface,
            kind: self.kind,
            material: self.material.renderer_key.clone(),
            format_mm: self.format_mm,
            pattern: self.pattern.clone(),
            thickness_mm: self.thickness_mm,
            layers: self.actual_layers(),
            specification: self.specification.clone(),
        }
    }
}

macro_rules! entry {
    ($entry:ident, $profile:ident) => {
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $entry {
            pub revision: u32,
            pub profile: $profile,
        }
        impl Default for $entry {
            fn default() -> Self {
                Self {
                    revision: 1,
                    profile: $profile::default(),
                }
            }
        }
    };
}
entry!(PlantCatalogEntry, PlantProfile);
entry!(MaterialCatalogEntry, MaterialProfile);
entry!(PavingCatalogEntry, PavingProfile);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CatalogSnapshot {
    Plant { entry: PlantCatalogEntry },
    Paving { entry: PavingCatalogEntry },
}

/// A typed binding to one actual object, containing the applied catalog
/// revision. Instance edits are allowed, and may differ from the passport.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogBinding {
    pub object_id: EntityId,
    pub catalog_id: EntityId,
    pub snapshot: CatalogSnapshot,
}

impl CatalogBinding {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        match (
            &self.snapshot,
            file.record(self.object_id),
            file.record(self.catalog_id),
        ) {
            (
                CatalogSnapshot::Plant { entry },
                Some(Artifact::Plant { .. }),
                Some(Artifact::PlantCatalog { entry: current }),
            ) => {
                entry.revision > 0
                    && entry.revision <= current.revision
                    && entry.profile.valid()
                    && (entry.revision != current.revision || entry == current)
            }
            (
                CatalogSnapshot::Paving { entry },
                Some(Artifact::Paving { .. }),
                Some(Artifact::PavingCatalog { entry: current }),
            ) => {
                entry.revision > 0
                    && entry.revision <= current.revision
                    && entry.profile.valid_in(file)
                    && (entry.revision != current.revision || entry == current)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PavingQuantityLayer {
    /// Frozen display name when the actual material still matches the passport.
    pub material: String,
    pub renderer_key: String,
    pub thickness_mm: f64,
    pub volume_m3: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PavingQuantities {
    pub area_m2: f64,
    pub total_thickness_mm: f64,
    pub total_volume_m3: f64,
    pub joint_mm: Option<f64>,
    /// Top finish first; each ordered construction layer follows.
    pub layers: Vec<PavingQuantityLayer>,
}

impl Project {
    fn catalog_binding_record(&self, object_id: EntityId) -> Option<(EntityId, &CatalogBinding)> {
        self.records().iter().find_map(|(id, a)| match a {
            Artifact::CatalogBinding { binding } if binding.object_id == object_id => {
                Some((*id, binding))
            }
            _ => None,
        })
    }

    pub fn catalog_binding(&self, object_id: EntityId) -> Option<&CatalogBinding> {
        self.catalog_binding_record(object_id)
            .map(|(_, binding)| binding)
    }

    pub fn material_selection(&self, material_catalog_id: EntityId) -> Option<MaterialSelection> {
        let Artifact::MaterialCatalog { entry } = self.record(material_catalog_id)? else {
            return None;
        };
        Some(MaterialSelection {
            catalog_id: Some(material_catalog_id),
            catalog_revision: Some(entry.revision),
            name: entry.profile.name.clone(),
            renderer_key: entry.profile.renderer_key.clone(),
            specification: Some(entry.profile.specification.clone()),
            source: entry.profile.source.clone(),
        })
    }

    /// True when editable instance fields have been changed independently of
    /// the frozen applied catalog. Geometry and position do not count.
    pub fn catalog_overridden(&self, object_id: EntityId) -> Option<bool> {
        let binding = self.catalog_binding(object_id)?;
        match (&binding.snapshot, self.record(object_id)?) {
            (CatalogSnapshot::Plant { entry }, Artifact::Plant { plant }) => {
                let mut candidate = plant.clone();
                entry.profile.copy_to(&mut candidate);
                Some(&candidate != plant)
            }
            (CatalogSnapshot::Paving { entry }, Artifact::Paving { paving }) => {
                let mut candidate = paving.clone();
                entry.profile.copy_to(&mut candidate);
                Some(&candidate != paving)
            }
            _ => None,
        }
    }

    /// Explicitly copy this catalog revision into the existing real object,
    /// preserving its identity, source, position and independently drawn outline.
    pub fn apply_catalog(
        &mut self,
        object_id: EntityId,
        catalog_id: EntityId,
    ) -> Result<Delta, ProjectError> {
        let existing = self
            .record(object_id)
            .ok_or(ProjectError::Missing(object_id))?
            .clone();
        let passport = self
            .record(catalog_id)
            .ok_or(ProjectError::Missing(catalog_id))?
            .clone();
        let (item, snapshot) = match (existing, passport) {
            (Artifact::Plant { mut plant }, Artifact::PlantCatalog { entry }) => {
                entry.profile.copy_to(&mut plant);
                (Artifact::Plant { plant }, CatalogSnapshot::Plant { entry })
            }
            (Artifact::Paving { mut paving }, Artifact::PavingCatalog { entry }) => {
                entry.profile.copy_to(&mut paving);
                (
                    Artifact::Paving { paving },
                    CatalogSnapshot::Paving { entry },
                )
            }
            _ => return Err(ProjectError::InvalidMetadata),
        };
        let record = Artifact::CatalogBinding {
            binding: CatalogBinding {
                object_id,
                catalog_id,
                snapshot,
            },
        };
        let bind = if let Some((id, _)) = self.catalog_binding_record(object_id) {
            Command::ReplaceRecord { id, item: record }
        } else {
            Command::Append(record)
        };
        let mut delta = self.execute(Command::Batch(vec![
            Command::ReplaceRecord {
                id: object_id,
                item,
            },
            bind,
        ]))?;
        delta.id = object_id;
        delta.entity = None;
        Ok(delta)
    }

    /// One atomic creation of actual object plus frozen catalog binding from
    /// a concept symbol or surface. The concept geometry/record isn't changed.
    pub fn detail_from_catalog(
        &mut self,
        source_id: EntityId,
        catalog_id: EntityId,
    ) -> Result<Delta, ProjectError> {
        let source = self
            .record(source_id)
            .ok_or(ProjectError::Missing(source_id))?;
        let passport = self
            .record(catalog_id)
            .ok_or(ProjectError::Missing(catalog_id))?
            .clone();
        let (object_id, create, snapshot) = match (source, passport) {
            (Artifact::Symbol { symbol }, Artifact::PlantCatalog { entry }) => (
                self.file.next_id,
                Command::Append(Artifact::Plant {
                    plant: entry.profile.detail(source_id, symbol.position),
                }),
                CatalogSnapshot::Plant { entry },
            ),
            (Artifact::Surface { .. }, Artifact::PavingCatalog { entry }) => (
                self.file
                    .next_id
                    .checked_add(1)
                    .ok_or(ProjectError::IdExhausted)?,
                Command::CreateDetailedPaving(entry.profile.draft(source_id)),
                CatalogSnapshot::Paving { entry },
            ),
            _ => return Err(ProjectError::InvalidMetadata),
        };
        let mut delta = self.execute(Command::Batch(vec![
            create,
            Command::Append(Artifact::CatalogBinding {
                binding: CatalogBinding {
                    object_id,
                    catalog_id,
                    snapshot,
                },
            }),
        ]))?;
        delta.id = object_id;
        delta.entity = None;
        Ok(delta)
    }

    /// Gross planar design quantities from the actual outline, not concept,
    /// sloped surface, net paver solids, or specified waste/compaction.
    pub fn paving_quantities(&self, id: EntityId) -> Option<PavingQuantities> {
        // P5 is the authority for an explicitly assigned construction;
        // legacy gross compatibility quantities must never show the old
        // P4 snapshot after a P5 layer/material edit.
        if let Some(a) = self.construction_assignment(id) {
            let area_m2 = self
                .construction_domain_checked(a.owner_id, &hardscape::CancelToken::default())
                .ok()?
                .area_m2();
            let layers = a
                .layers
                .iter()
                .map(|l| {
                    let renderer_key = l.material.legacy_name();
                    let material = l
                        .material
                        .package_identity()
                        .and_then(|r| self.pinned_material(r))
                        .map_or_else(|| renderer_key.clone(), |p| p.manifest.name.clone());
                    PavingQuantityLayer {
                        material,
                        renderer_key,
                        thickness_mm: l.thickness_mm,
                        volume_m3: area_m2 * l.thickness_mm / 1000.,
                    }
                })
                .collect::<Vec<_>>();
            let total_thickness_mm = layers.iter().map(|l| l.thickness_mm).sum::<f64>();
            let total_volume_m3 = layers.iter().map(|l| l.volume_m3).sum::<f64>();
            if !area_m2.is_finite()
                || !total_thickness_mm.is_finite()
                || !total_volume_m3.is_finite()
            {
                return None;
            }
            return Some(PavingQuantities {
                area_m2,
                total_thickness_mm,
                total_volume_m3,
                joint_mm: a.layout.joint_mm,
                layers,
            });
        }
        let Artifact::Paving { paving } = self.record(id)? else {
            return None;
        };
        let area_m2 = if let Some(region) = self.geometry_v2_view().and_then(|g| g.region(id)) {
            region.area_m2
        } else {
            self.get(paving.boundary)?.shape.area()?
        };
        let profile = self.catalog_binding(id).and_then(|b| match &b.snapshot {
            CatalogSnapshot::Paving { entry } => Some(&entry.profile),
            _ => None,
        });
        let layers: Vec<_> = std::iter::once((&paving.material, paving.thickness_mm))
            .chain(paving.layers.iter().map(|l| (&l.material, l.thickness_mm)))
            .enumerate()
            .map(|(index, (material, thickness_mm))| {
                let frozen = profile
                    .and_then(|p| {
                        if index == 0 {
                            Some(&p.material)
                        } else if paving.layers.len() == p.layers.len() {
                            p.layers.get(index - 1).map(|l| &l.material)
                        } else {
                            // Insertion/removal shifts layer indices; don't assign
                            // old names to a potentially different material.
                            None
                        }
                    })
                    .filter(|m| &m.renderer_key == material);
                PavingQuantityLayer {
                    material: frozen.map_or_else(|| material.clone(), |m| m.name.clone()),
                    renderer_key: material.clone(),
                    thickness_mm,
                    volume_m3: area_m2 * thickness_mm / 1000.,
                }
            })
            .collect();
        let total_thickness_mm = layers.iter().map(|l| l.thickness_mm).sum::<f64>();
        let total_volume_m3 = layers.iter().map(|l| l.volume_m3).sum::<f64>();
        if !area_m2.is_finite() || !total_volume_m3.is_finite() || !total_thickness_mm.is_finite() {
            return None;
        }
        let joint_mm = profile.map(|p| p.joint_mm);
        Some(PavingQuantities {
            area_m2,
            total_thickness_mm,
            total_volume_m3,
            joint_mm,
            layers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        Project::new(
            Crs::Local {
                name: "test".into(),
            },
            Point2::default(),
        )
        .unwrap()
    }

    fn symbol(p: &mut Project) -> EntityId {
        p.execute(Command::Append(Artifact::Symbol {
            symbol: ConceptSymbol {
                generation: None,
                kind: ConceptKind::Tree,
                label: "Concept".into(),
                position: Point2::new(20., 30.),
                diameter_m: 5.,
                note: None,
            },
        }))
        .unwrap()
        .id
    }

    fn surface(p: &mut Project) -> EntityId {
        p.execute(Command::CreateConceptSurface(SurfaceDraft {
            vertices: vec![
                Point2::new(0., 0.),
                Point2::new(10., 0.),
                Point2::new(10., 10.),
                Point2::new(0., 10.),
            ],
            label: "Concept paving".into(),
            note: None,
            tint: [100; 3],
            texture_ref: None,
        }))
        .unwrap();
        p.records().last().unwrap().0
    }

    fn plant_entry(p: &mut Project) -> EntityId {
        p.execute(Command::Append(Artifact::PlantCatalog {
            entry: PlantCatalogEntry::default(),
        }))
        .unwrap()
        .id
    }

    fn assembly_entry(p: &mut Project) -> EntityId {
        let material = p
            .execute(Command::Append(Artifact::MaterialCatalog {
                entry: MaterialCatalogEntry::default(),
            }))
            .unwrap()
            .id;
        let entry = PavingCatalogEntry {
            profile: PavingProfile {
                material: p.material_selection(material).unwrap(),
                ..PavingProfile::default()
            },
            ..PavingCatalogEntry::default()
        };
        p.execute(Command::Append(Artifact::PavingCatalog { entry }))
            .unwrap()
            .id
    }

    fn version(s: &str) -> u64 {
        serde_json::from_str::<serde_json::Value>(s).unwrap()["schema_version"]
            .as_u64()
            .unwrap()
    }

    #[test]
    fn old_wire_and_catalog_revision_binding_migration() {
        let mut p = project();
        let source = symbol(&mut p);
        let legacy = p.to_json().unwrap();
        assert_eq!(version(&legacy), 6);
        assert_eq!(
            Project::from_json(&legacy).unwrap().to_json().unwrap(),
            legacy
        );
        let catalog = plant_entry(&mut p);
        let source_before = p.record(source).unwrap().clone();
        let old_catalog_only = p.to_json().unwrap();
        let before_revision = p.revision();
        let id = p.detail_from_catalog(source, catalog).unwrap().id;
        assert_eq!(p.revision(), before_revision + 1);
        assert_eq!(p.record(source), Some(&source_before));
        let Some(Artifact::Plant { plant }) = p.record(id) else {
            panic!()
        };
        assert_eq!(plant.position, Point2::new(20., 30.));
        assert_eq!(plant.source_concept, source);
        assert_eq!(p.catalog_overridden(id), Some(false));
        let bound = p.catalog_binding(id).unwrap().clone();
        let saved = p.to_json().unwrap();
        assert_eq!(version(&saved), 11);
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        assert!(
            Project::from_json(&saved.replace("\"schema_version\": 11", "\"schema_version\": 10"))
                .is_err()
        );
        p.undo().unwrap();
        assert!(p.record(id).is_none());
        assert!(p.catalog_binding(id).is_none());
        // Allocation IDs are monotonic; previous semantic contents unchanged.
        assert_eq!(p.records().len(), 2);
        assert_eq!(version(&p.to_json().unwrap()), version(&old_catalog_only));
        p.redo().unwrap();
        assert_eq!(p.catalog_binding(id), Some(&bound));
        assert_eq!(p.to_json().unwrap(), saved);

        let mut revised = PlantCatalogEntry {
            revision: 2,
            ..PlantCatalogEntry::default()
        };
        revised.profile.cultivar = Some("Example cultivar".into());
        revised.profile.planting_height_m = 3.;
        revised.profile.root_ball_diameter_cm = Some(60.);
        revised.profile.container_litres = Some(50.);
        revised.profile.spacing_m = Some(4.);
        revised.profile.source = Some(CatalogSource {
            reference: "User notes".into(),
            date: "2028-02-29".into(),
        });
        p.execute(Command::ReplaceRecord {
            id: catalog,
            item: Artifact::PlantCatalog {
                entry: revised.clone(),
            },
        })
        .unwrap();
        assert_eq!(p.catalog_binding(id), Some(&bound));
        let Some(Artifact::Plant { plant }) = p.record(id) else {
            panic!()
        };
        assert_eq!(plant.planting_height_m, 2.5);
        let old = p.to_json().unwrap();
        assert_eq!(p.apply_catalog(id, catalog).unwrap().id, id);
        let Some(Artifact::Plant { plant }) = p.record(id) else {
            panic!()
        };
        assert_eq!(plant.planting_height_m, 3.);
        assert_eq!(
            p.catalog_binding(id).unwrap().snapshot,
            CatalogSnapshot::Plant { entry: revised }
        );
        let new = p.to_json().unwrap();
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), old);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), new);
        let Some(Artifact::Plant { plant }) = p.record(id) else {
            panic!()
        };
        let mut plant = plant.clone();
        plant.planting_height_m = 4.;
        p.execute(Command::ReplaceRecord {
            id,
            item: Artifact::Plant { plant },
        })
        .unwrap();
        assert_eq!(p.catalog_overridden(id), Some(true));
        assert_eq!(
            Project::from_json(&p.to_json().unwrap())
                .unwrap()
                .catalog_overridden(id),
            Some(true)
        );
    }

    #[test]
    fn assembly_quantities_are_real_gross_planar_layer_volumes() {
        let mut p = project();
        let source = surface(&mut p);
        let concept = p.record(source).unwrap().clone();
        let catalog = assembly_entry(&mut p);
        let id = p.detail_from_catalog(source, catalog).unwrap().id;
        assert_eq!(p.record(source), Some(&concept));
        let Some(Artifact::Paving { paving }) = p.record(id) else {
            panic!()
        };
        let boundary = paving.boundary;
        let Artifact::Surface { surface } = concept else {
            panic!()
        };
        assert_ne!(surface.boundary, boundary);
        let q = p.paving_quantities(id).unwrap();
        assert_eq!(q.area_m2, 100.);
        assert_eq!(q.joint_mm, Some(3.));
        assert_eq!(q.total_thickness_mm, 240.);
        assert_eq!(q.total_volume_m3, 24.);
        assert_eq!(
            q.layers.iter().map(|x| x.volume_m3).collect::<Vec<_>>(),
            vec![6., 3., 15.]
        );
        assert_eq!(q.layers[0].material, "Пример · камень");
        assert_eq!(q.layers[0].renderer_key, "Stone pavers");
        let mut updated = paving.clone();
        updated.thickness_mm = 70.;
        p.execute(Command::ReplaceRecord {
            id,
            item: Artifact::Paving { paving: updated },
        })
        .unwrap();
        assert_eq!(p.catalog_overridden(id), Some(true));
        assert_eq!(p.paving_quantities(id).unwrap().total_volume_m3, 25.);
        // The authored detailed outline is independently replaceable.
        p.execute(Command::Replace {
            id: boundary,
            shape: Shape::Polygon {
                vertices: vec![
                    Point2::new(0., 0.),
                    Point2::new(5., 0.),
                    Point2::new(5., 10.),
                    Point2::new(0., 10.),
                ],
            },
        })
        .unwrap();
        assert_eq!(p.paving_quantities(id).unwrap().area_m2, 50.);
        assert_eq!(p.paving_quantities(id).unwrap().total_volume_m3, 12.5);
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().paving_quantities(id),
            p.paving_quantities(id)
        );
        p.undo().unwrap();
        assert_eq!(p.paving_quantities(id).unwrap().area_m2, 100.);
        p.undo().unwrap();
        assert_eq!(p.catalog_overridden(id), Some(false));
        p.undo().unwrap();
        assert!(p.paving_quantities(id).is_none());
        assert!(p.get(boundary).is_none());
        p.redo().unwrap();
        assert_eq!(p.paving_quantities(id).unwrap(), q);
    }

    #[test]
    fn assembly_apply_preserves_outline_and_restores_versions_with_history() {
        let mut p = project();
        let source = surface(&mut p);
        let catalog = assembly_entry(&mut p);
        let id = p.detail_from_catalog(source, catalog).unwrap().id;
        let Some(Artifact::Paving { paving }) = p.record(id) else {
            panic!()
        };
        let boundary = paving.boundary;
        p.execute(Command::Replace {
            id: boundary,
            shape: Shape::Polygon {
                vertices: vec![
                    Point2::new(0., 0.),
                    Point2::new(5., 0.),
                    Point2::new(5., 10.),
                    Point2::new(0., 10.),
                ],
            },
        })
        .unwrap();
        let original = p.get(boundary).unwrap().clone();
        let Some(Artifact::PavingCatalog { entry }) = p.record(catalog) else {
            panic!()
        };
        let mut new = entry.clone();
        new.revision += 1;
        new.profile.thickness_mm = 80.;
        new.profile.joint_mm = 4.;
        new.profile.layers[0].thickness_mm = 40.;
        p.execute(Command::ReplaceRecord {
            id: catalog,
            item: Artifact::PavingCatalog { entry: new.clone() },
        })
        .unwrap();
        assert_eq!(p.paving_quantities(id).unwrap().total_volume_m3, 12.);
        let previous = p.to_json().unwrap();
        assert_eq!(p.apply_catalog(id, catalog).unwrap().id, id);
        assert_eq!(p.get(boundary), Some(&original));
        let q = p.paving_quantities(id).unwrap();
        assert_eq!(q.total_volume_m3, 13.5);
        assert_eq!(q.joint_mm, Some(4.));
        assert_eq!(
            p.catalog_binding(id).unwrap().snapshot,
            CatalogSnapshot::Paving { entry: new }
        );
        let applied = p.to_json().unwrap();
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), previous);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), applied);
    }

    #[test]
    fn ground_cover_without_catalog_retains_v10() {
        let mut p = project();
        let source = surface(&mut p);
        p.execute(Command::CreateGroundCover(planting::GroundCoverDraft {
            source_surface: source,
            kind: planting::GroundCoverKind::Grass,
            density: 0.8,
            height_m: 0.3,
            seed: 42,
            spacing_m: 0.2,
        }))
        .unwrap();
        let legacy = p.to_json().unwrap();
        assert_eq!(version(&legacy), 10);
        assert_eq!(
            Project::from_json(&legacy).unwrap().to_json().unwrap(),
            legacy
        );
        let catalog = plant_entry(&mut p);
        assert_eq!(version(&p.to_json().unwrap()), 11);
        p.undo().unwrap();
        assert!(p.record(catalog).is_none());
        assert_eq!(version(&p.to_json().unwrap()), 10);
        p.redo().unwrap();
        assert_eq!(version(&p.to_json().unwrap()), 11);
    }

    #[test]
    fn material_selection_freezes_its_own_revision() {
        let mut p = project();
        let source = surface(&mut p);
        let declared = CatalogSource {
            reference: "Паспорт пользователя".into(),
            date: "2026-12-31".into(),
        };
        let material = p
            .execute(Command::Append(Artifact::MaterialCatalog {
                entry: MaterialCatalogEntry {
                    profile: MaterialProfile {
                        name: "Мой камень".into(),
                        renderer_key: "Stone pavers".into(),
                        specification: "Исходная спецификация".into(),
                        source: Some(declared.clone()),
                    },
                    ..MaterialCatalogEntry::default()
                },
            }))
            .unwrap()
            .id;
        let selection = p.material_selection(material).unwrap();
        assert_eq!(selection.catalog_revision, Some(1));
        assert_eq!(
            selection.specification.as_deref(),
            Some("Исходная спецификация")
        );
        assert_eq!(selection.source, Some(declared.clone()));
        let assembly = p
            .execute(Command::Append(Artifact::PavingCatalog {
                entry: PavingCatalogEntry {
                    profile: PavingProfile {
                        material: selection,
                        ..PavingProfile::default()
                    },
                    ..PavingCatalogEntry::default()
                },
            }))
            .unwrap()
            .id;
        let id = p.detail_from_catalog(source, assembly).unwrap().id;
        let original_binding = p.catalog_binding(id).unwrap().clone();
        let mut changed = MaterialCatalogEntry {
            revision: 2,
            ..MaterialCatalogEntry::default()
        };
        changed.profile.name = "Новая карточка".into();
        changed.profile.renderer_key = "Granite pavers".into();
        changed.profile.specification = "Новая спецификация".into();
        changed.profile.source = None;
        p.execute(Command::ReplaceRecord {
            id: material,
            item: Artifact::MaterialCatalog { entry: changed },
        })
        .unwrap();
        assert_eq!(
            p.material_selection(material).unwrap().catalog_revision,
            Some(2)
        );
        assert_eq!(p.catalog_binding(id), Some(&original_binding));
        let CatalogSnapshot::Paving { entry } = &p.catalog_binding(id).unwrap().snapshot else {
            panic!()
        };
        assert_eq!(
            entry.profile.material.specification.as_deref(),
            Some("Исходная спецификация")
        );
        assert_eq!(entry.profile.material.source, Some(declared));
        assert_eq!(
            p.paving_quantities(id).unwrap().layers[0].material,
            "Мой камень"
        );
        assert_eq!(
            p.paving_quantities(id).unwrap().layers[0].renderer_key,
            "Stone pavers"
        );
        let Some(Artifact::Paving { paving }) = p.record(id) else {
            panic!()
        };
        let mut paving = paving.clone();
        paving.material = "Granite pavers".into();
        p.execute(Command::ReplaceRecord {
            id,
            item: Artifact::Paving { paving },
        })
        .unwrap();
        assert_eq!(
            p.paving_quantities(id).unwrap().layers[0].material,
            "Granite pavers"
        );
        assert_eq!(
            p.paving_quantities(id).unwrap().layers[0].renderer_key,
            "Granite pavers"
        );
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
    }

    #[test]
    fn reject_bad_profiles_versions_and_bindings_without_history_mutation() {
        let mut p = project();
        let source = symbol(&mut p);
        let catalog = plant_entry(&mut p);
        let id = p.detail_from_catalog(source, catalog).unwrap().id;
        let saved = p.to_json().unwrap();
        let rev = p.revision();
        let mut entry = PlantCatalogEntry {
            revision: 2,
            ..PlantCatalogEntry::default()
        };
        entry.profile.root_ball_diameter_cm = Some(f64::NAN);
        assert!(
            p.execute(Command::ReplaceRecord {
                id: catalog,
                item: Artifact::PlantCatalog { entry }
            })
            .is_err()
        );
        let entry = PlantCatalogEntry {
            revision: 3,
            ..PlantCatalogEntry::default()
        };
        assert!(
            p.execute(Command::ReplaceRecord {
                id: catalog,
                item: Artifact::PlantCatalog { entry }
            })
            .is_err()
        );
        let mut entry = PlantCatalogEntry::default();
        entry.profile.source = Some(CatalogSource {
            reference: "Example".into(),
            date: "2027-02-29".into(),
        });
        assert!(
            p.execute(Command::Append(Artifact::PlantCatalog { entry }))
                .is_err()
        );
        let duplicate = p.catalog_binding(id).unwrap().clone();
        assert!(
            p.execute(Command::Append(Artifact::CatalogBinding {
                binding: duplicate
            }))
            .is_err()
        );
        assert!(p.apply_catalog(source, catalog).is_err());
        assert!(p.detail_from_catalog(id, catalog).is_err());
        let mut entry = PavingCatalogEntry::default();
        entry.profile.joint_mm = 101.;
        assert!(
            p.execute(Command::Append(Artifact::PavingCatalog { entry }))
                .is_err()
        );
        let mut entry = PavingCatalogEntry::default();
        entry.profile.material.catalog_id = Some(catalog);
        assert!(
            p.execute(Command::Append(Artifact::PavingCatalog { entry }))
                .is_err()
        );
        assert_eq!(p.revision(), rev);
        assert_eq!(p.to_json().unwrap(), saved);
    }
}
