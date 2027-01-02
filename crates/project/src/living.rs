//! P6 native planting/lighting. Native Detail IDs and effective plant fields,
//! Concept sources and P5 geometry remain the actual project authority.
use super::*;
use asset_format::{AssetKind, AssetVersionIdentity, PackageManifestV1, ValidatedPackage};
use hardscape::CancelToken;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use vegetation::{
    ArchitectureInput, ArchitectureRecipe, GrowthSpec, LivingLimits, PhenologyRecipe,
};
mod groups;
mod lighting;
pub use groups::*;
pub use lighting::*;
const MAX_PLANTS: usize = 100_000;
const MAX_GROUPS: usize = 4096;
const MAX_PINS: usize = 4096;
const MAX_LIGHTS: usize = 20_000;
const MAX_STUDIES: usize = 64;
fn fail(s: impl Into<String>) -> ProjectError {
    ProjectError::Living(s.into())
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest<T: Serialize>(value: &T) -> Result<String, ProjectError> {
    Ok(sha(&serde_json::to_vec(value)?))
}
fn valid_sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn checkpoint(cancel: &CancelToken) -> Result<(), ProjectError> {
    if cancel.is_cancelled() {
        Err(fail("Отменено"))
    } else {
        Ok(())
    }
}
fn same_version(a: &AssetVersionIdentity, b: &AssetVersionIdentity) -> bool {
    a.asset_id == b.asset_id && a.variant_id == b.variant_id && a.version == b.version
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LivingMigrationReceipt {
    pub source_schema: u32,
    pub source_size_bytes: u64,
    pub source_sha256: String,
}
impl LivingMigrationReceipt {
    pub fn valid(&self) -> bool {
        self.source_schema == DETAIL_SCHEMA
            && self.source_size_bytes > 0
            && valid_sha(&self.source_sha256)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LivingMigrationReport {
    pub from_schema: u32,
    pub to_schema: u32,
    pub preserved_records: usize,
    pub preserved_paths: usize,
    pub preserved_regions: usize,
    pub preserved_compositions: usize,
    pub preserved_asset_versions: usize,
    pub preserved_asset_bindings: usize,
    pub preserved_detail_assignments: usize,
    pub preserved_grade_controls: usize,
    pub preserved_material_pins: usize,
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PassportSource {
    UserAssumption,
    LocalCatalog {
        catalog_id: EntityId,
        revision: u32,
    },
    Package {
        identity: AssetVersionIdentity,
        user_supplemented: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantPassport {
    pub profile: PlantProfile,
    pub source: PassportSource,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlantVisual {
    Procedural { recipe: ArchitectureRecipe },
    StaticPackage { identity: AssetVersionIdentity },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantPackagePin {
    pub identity: AssetVersionIdentity,
    pub manifest: PackageManifestV1,
    pub manifest_sha256: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantInstanceSpec {
    pub object_id: EntityId,
    pub source_concept: EntityId,
    pub passport: PlantPassport,
    pub visual: PlantVisual,
    pub age_at_reference_years: f64,
    pub yaw_deg: f64,
    pub phenology: PhenologyRecipe,
}
#[derive(Clone, Debug)]
pub struct PlantSpecDraft {
    pub plant: DetailedPlant,
    pub passport: PlantPassport,
    pub visual: PlantVisual,
    pub age_at_reference_years: f64,
    pub yaw_deg: f64,
    pub phenology: PhenologyRecipe,
    pub packages: Vec<ValidatedPackage>,
}
fn visual_key(v: &PlantVisual) -> String {
    match v {
        PlantVisual::Procedural { .. } => "p6/procedural".into(),
        PlantVisual::StaticPackage { identity } => format!("package/{}", identity.package_sha256),
    }
}
fn passport_from_plant(p: &DetailedPlant) -> PlantPassport {
    PlantPassport {
        profile: PlantProfile {
            name: p.species.clone(),
            species: p.species.clone(),
            cultivar: p.cultivar.clone(),
            model_key: p.model_key.clone(),
            planting_height_m: p.planting_height_m,
            planting_crown_m: p.planting_crown_m,
            mature_height_m: p.mature_height_m,
            mature_crown_m: p.mature_crown_m,
            growth_years: p.growth_years,
            root_ball_diameter_cm: None,
            container_litres: None,
            spacing_m: None,
            specification: p.specification.clone(),
            source: None,
        },
        source: PassportSource::UserAssumption,
    }
}
impl PlantSpecDraft {
    pub fn new_local(point: Point2) -> Self {
        let plant = planting::PlantType::Birch.detail(0, point);
        Self {
            passport: passport_from_plant(&plant),
            plant,
            visual: PlantVisual::Procedural {
                recipe: ArchitectureRecipe::preset(vegetation::ArchitectureForm::Broadleaf),
            },
            age_at_reference_years: 0.,
            yaw_deg: 0.,
            phenology: PhenologyRecipe::default(),
            packages: vec![],
        }
    }
}
fn actual_plant_spec(
    plant: &DetailedPlant,
    spec: &PlantInstanceSpec,
    year_offset: f64,
    day: u16,
) -> Option<ArchitectureInput> {
    let PlantVisual::Procedural { recipe } = &spec.visual else {
        return None;
    };
    let age = spec.age_at_reference_years + year_offset;
    if !age.is_finite() || age < 0. || day >= 365 {
        return None;
    }
    Some(ArchitectureInput {
        recipe: recipe.clone(),
        growth: GrowthSpec {
            planting_height_m: plant.planting_height_m,
            planting_crown_m: plant.planting_crown_m,
            mature_height_m: plant.mature_height_m,
            mature_crown_m: plant.mature_crown_m,
            growth_years: plant.growth_years,
            age_years: age,
        },
        phenology: spec.phenology.clone(),
        day_of_year: day,
    })
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LivingStateV1 {
    pub migration_receipt: Option<LivingMigrationReceipt>,
    pub plant_specs: Vec<PlantInstanceSpec>,
    pub plant_pins: Vec<PlantPackagePin>,
    pub groups: Vec<PlantGroup>,
    pub next_group_id: u64,
    pub lights: Vec<LightSpec>,
    pub studies: Vec<LightingStudy>,
    pub next_study_id: u64,
}
impl Default for LivingStateV1 {
    fn default() -> Self {
        Self {
            migration_receipt: None,
            plant_specs: vec![],
            plant_pins: vec![],
            groups: vec![],
            next_group_id: 1,
            lights: vec![],
            studies: vec![],
            next_study_id: 1,
        }
    }
}
impl LivingStateV1 {
    pub fn plant_spec(&self, id: EntityId) -> Option<&PlantInstanceSpec> {
        self.plant_specs
            .binary_search_by_key(&id, |s| s.object_id)
            .ok()
            .map(|i| &self.plant_specs[i])
    }
    fn pin_digest(&self, d: &str) -> Option<&PlantPackagePin> {
        self.plant_pins
            .binary_search_by(|p| p.identity.package_sha256.as_str().cmp(d))
            .ok()
            .map(|i| &self.plant_pins[i])
    }
    pub fn plant_pin(&self, id: &AssetVersionIdentity) -> Option<&PlantPackagePin> {
        self.pin_digest(&id.package_sha256)
            .filter(|p| &p.identity == id)
    }
    pub fn light_spec(&self, id: EntityId) -> Option<&LightSpec> {
        self.lights
            .binary_search_by_key(&id, |s| s.object_id)
            .ok()
            .map(|i| &self.lights[i])
    }
    pub fn group(&self, id: PlantGroupId) -> Option<&PlantGroup> {
        self.groups
            .binary_search_by_key(&id, |g| g.id)
            .ok()
            .map(|i| &self.groups[i])
    }
    pub fn study(&self, id: LightingStudyId) -> Option<&LightingStudy> {
        self.studies
            .binary_search_by_key(&id, |s| s.id)
            .ok()
            .map(|i| &self.studies[i])
    }
    fn valid_passport(&self, p: &PlantPassport, file: &ProjectFile) -> bool {
        if !p.profile.valid() {
            return false;
        }
        match &p.source {
            PassportSource::UserAssumption => true,
            PassportSource::LocalCatalog {
                catalog_id,
                revision,
            } => {
                matches!(file.record(*catalog_id),Some(Artifact::PlantCatalog{entry})if *revision>0&&*revision<=entry.revision&&(*revision!=entry.revision||p.profile==entry.profile))
            }
            PassportSource::Package {
                identity,
                user_supplemented,
            } => {
                let Some(pin) = self.plant_pin(identity) else {
                    return false;
                };
                let Some(declared) = &pin.manifest.plant else {
                    return *user_supplemented;
                };
                *user_supplemented
                    && declared
                        .species
                        .as_ref()
                        .is_none_or(|x| x == &p.profile.species)
                    && declared
                        .planting_height_m
                        .is_none_or(|x| x == p.profile.planting_height_m)
                    && declared
                        .mature_height_m
                        .is_none_or(|x| x == p.profile.mature_height_m)
                    && declared
                        .mature_crown_width_m
                        .is_none_or(|x| x == p.profile.mature_crown_m)
            }
        }
    }
    pub(super) fn validate_in(&self, file: &ProjectFile) -> Result<(), ProjectError> {
        if self.next_group_id == 0
            || self.next_study_id == 0
            || self.plant_specs.len() > MAX_PLANTS
            || self.plant_pins.len() > MAX_PINS
            || self.groups.len() > MAX_GROUPS
            || self.lights.len() > MAX_LIGHTS
            || self.studies.len() > MAX_STUDIES
            || self.migration_receipt.as_ref().is_some_and(|r| !r.valid())
        {
            return Err(fail("Неверное состояние озеленения и света"));
        }
        let mut digests = BTreeSet::new();
        let mut versions = BTreeSet::new();
        if let Some(s) = &file.asset_catalog_v1 {
            for v in &s.versions {
                digests.insert(v.identity.package_sha256.as_str());
                versions.insert((
                    &v.identity.asset_id,
                    &v.identity.variant_id,
                    v.identity.version,
                ));
            }
        }
        if let Some(s) = &file.detail_v1 {
            for v in &s.material_pins {
                digests.insert(v.identity.package_sha256.as_str());
                versions.insert((
                    &v.identity.asset_id,
                    &v.identity.variant_id,
                    v.identity.version,
                ));
            }
        }
        let mut last = "";
        let mut bytes = 0usize;
        for pin in &self.plant_pins {
            let d = pin.identity.package_sha256.as_str();
            if d <= last
                || !digests.insert(d)
                || !versions.insert((
                    &pin.identity.asset_id,
                    &pin.identity.variant_id,
                    pin.identity.version,
                ))
                || !pin.identity.valid()
                || pin.identity.asset_id != pin.manifest.asset_id
                || pin.identity.variant_id != pin.manifest.variant_id
                || pin.identity.version != pin.manifest.version
                || pin.manifest.kind != AssetKind::Plant
            {
                return Err(fail("Неверная или повторная версия растения"));
            }
            pin.manifest
                .validate_metadata()
                .map_err(|e| fail(e.to_string()))?;
            let b = serde_json::to_vec(&pin.manifest)?;
            if b.len() > asset_format::MAX_MANIFEST_BYTES || sha(&b) != pin.manifest_sha256 {
                return Err(fail("SHA-256 паспорта растения не совпадает"));
            }
            bytes = bytes
                .checked_add(b.len())
                .ok_or_else(|| fail("Превышен размер паспортов"))?;
            if bytes > 32 * 1024 * 1024 {
                return Err(fail("Превышен размер паспортов"));
            }
            last = d;
        }
        let mut last_id = 0;
        for spec in &self.plant_specs {
            if spec.object_id <= last_id
                || !(-200. ..=1000.).contains(&spec.age_at_reference_years)
                || !(0. ..360.).contains(&spec.yaw_deg)
                || !self.valid_passport(&spec.passport, file)
            {
                return Err(fail("Неверные параметры экземпляра растения"));
            }
            let Some(Artifact::Plant { plant }) = file.record(spec.object_id) else {
                return Err(fail("Фактическое растение отсутствует"));
            };
            if plant.source_concept != spec.source_concept
                || plant.model_key != visual_key(&spec.visual)
            {
                return Err(fail("Нарушена связь или модель растения"));
            }
            match &spec.visual {
                PlantVisual::Procedural { recipe } => {
                    recipe.validate().map_err(|e| fail(e.to_string()))?;
                    spec.phenology.validate().map_err(|e| fail(e.to_string()))?;
                }
                PlantVisual::StaticPackage { identity }
                    if self
                        .plant_pin(identity)
                        .is_some_and(|p| p.manifest.model.is_some()) => {}
                _ => return Err(fail("Нет точной статической модели растения")),
            }
            last_id = spec.object_id;
        }
        self.validate_groups(file)?;
        self.validate_lighting(file)?;
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LivingPatch {
    plants: Vec<(EntityId, Option<Box<PlantInstanceSpec>>)>,
    pins: Vec<(String, Option<Box<PlantPackagePin>>)>,
    groups: Vec<(PlantGroupId, Option<Box<PlantGroup>>)>,
    lights: Vec<(EntityId, Option<Box<LightSpec>>)>,
    studies: Vec<(LightingStudyId, Option<Box<LightingStudy>>)>,
    next_group_id: u64,
    next_study_id: u64,
}
macro_rules! changed_keys {
    ($a:expr,$b:expr,$key:expr,$changed:expr) => {{
        $a.iter()
            .chain(&$b)
            .map($key)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter($changed)
            .collect::<Vec<_>>()
    }};
}
macro_rules! apply_changes {
    ($items:expr,$patch:expr,$cmp:expr) => {{
        for (key, value) in $patch {
            match ($items.binary_search_by(|item| ($cmp)(item, key)), value) {
                (Ok(i), Some(v)) => $items[i] = v.as_ref().clone(),
                (Err(i), Some(v)) => $items.insert(i, v.as_ref().clone()),
                (Ok(i), None) => {
                    $items.remove(i);
                }
                (Err(_), None) => {}
            }
        }
    }};
}
impl LivingPatch {
    fn between(before: &LivingStateV1, after: &LivingStateV1) -> (Self, Self) {
        let plants = changed_keys!(
            before.plant_specs,
            after.plant_specs,
            |x| x.object_id,
            |k: &EntityId| before.plant_spec(*k) != after.plant_spec(*k)
        );
        let pins = changed_keys!(
            before.plant_pins,
            after.plant_pins,
            |x| x.identity.package_sha256.clone(),
            |k: &String| before.pin_digest(k) != after.pin_digest(k)
        );
        let groups = changed_keys!(
            before.groups,
            after.groups,
            |x| x.id,
            |k: &PlantGroupId| before.group(*k) != after.group(*k)
        );
        let lights = changed_keys!(
            before.lights,
            after.lights,
            |x| x.object_id,
            |k: &EntityId| before.light_spec(*k) != after.light_spec(*k)
        );
        let studies = changed_keys!(
            before.studies,
            after.studies,
            |x| x.id,
            |k: &LightingStudyId| before.study(*k) != after.study(*k)
        );
        let patch = |s: &LivingStateV1| Self {
            plants: plants
                .iter()
                .map(|k| (*k, s.plant_spec(*k).cloned().map(Box::new)))
                .collect(),
            pins: pins
                .iter()
                .map(|k| (k.clone(), s.pin_digest(k).cloned().map(Box::new)))
                .collect(),
            groups: groups
                .iter()
                .map(|k| (*k, s.group(*k).cloned().map(Box::new)))
                .collect(),
            lights: lights
                .iter()
                .map(|k| (*k, s.light_spec(*k).cloned().map(Box::new)))
                .collect(),
            studies: studies
                .iter()
                .map(|k| (*k, s.study(*k).cloned().map(Box::new)))
                .collect(),
            next_group_id: s.next_group_id,
            next_study_id: s.next_study_id,
        };
        (patch(before), patch(after))
    }
    pub(super) fn apply(&self, s: &mut LivingStateV1) {
        apply_changes!(
            s.plant_specs,
            &self.plants,
            |v: &PlantInstanceSpec, k: &EntityId| v.object_id.cmp(k)
        );
        apply_changes!(
            s.plant_pins,
            &self.pins,
            |v: &PlantPackagePin, k: &String| v.identity.package_sha256.cmp(k)
        );
        apply_changes!(
            s.groups,
            &self.groups,
            |v: &PlantGroup, k: &PlantGroupId| v.id.cmp(k)
        );
        apply_changes!(s.lights, &self.lights, |v: &LightSpec, k: &EntityId| v
            .object_id
            .cmp(k));
        apply_changes!(
            s.studies,
            &self.studies,
            |v: &LightingStudy, k: &LightingStudyId| v.id.cmp(k)
        );
        s.next_group_id = s.next_group_id.max(self.next_group_id);
        s.next_study_id = s.next_study_id.max(self.next_study_id);
    }
}
#[derive(Clone, Debug)]
pub struct PreparedPlantEdit {
    base_revision: u64,
    base_sha256: String,
    staged: Project,
    object_id: EntityId,
}
impl PreparedPlantEdit {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn preview_project(&self) -> &Project {
        &self.staged
    }
    pub fn object_id(&self) -> EntityId {
        self.object_id
    }
}
impl Project {
    pub fn new_v6(crs: Crs, origin: Point2) -> Result<Self, ProjectError> {
        let mut p = Self::new_v5(crs, origin)?;
        p.file.living_v1 = Some(LivingStateV1::default());
        p.file.sync_schema();
        Ok(p)
    }
    pub fn migrate_living_copy_with_receipt(
        &self,
        receipt: LivingMigrationReceipt,
    ) -> Result<(Project, LivingMigrationReport), ProjectError> {
        if self.schema_version() != DETAIL_SCHEMA
            || !receipt.valid()
            || self.file.living_v1.is_some()
        {
            return Err(fail("Нужна отдельная копия формата 19 с точной квитанцией"));
        }
        let mut p = self.composition_worker_snapshot();
        p.revision = 0;
        p.file.living_v1 = Some(LivingStateV1 {
            migration_receipt: Some(receipt),
            ..Default::default()
        });
        p.file.sync_schema();
        let g = p.geometry_v2_view().expect("P5 geometry");
        let a = p.asset_catalog_view().expect("P5 assets");
        let d = p.detail_view().expect("P5 detail");
        let report = LivingMigrationReport {
            from_schema: DETAIL_SCHEMA,
            to_schema: LIVING_SCHEMA,
            preserved_records: p.records().len(),
            preserved_paths: g.paths.len(),
            preserved_regions: g.regions.len(),
            preserved_compositions: p.composition_view().unwrap().compositions.len(),
            preserved_asset_versions: a.versions.len(),
            preserved_asset_bindings: a.bindings.len(),
            preserved_detail_assignments: d.assignments.len(),
            preserved_grade_controls: d.grade_controls.len(),
            preserved_material_pins: d.material_pins.len(),
            warnings: vec![
                "Старые растения и светильники сохранены; неподтверждённые паспорта не создаются"
                    .into(),
            ],
        };
        p.file.validate_records()?;
        Ok((p, report))
    }
    pub fn living_view(&self) -> Option<&LivingStateV1> {
        self.file.living_v1.as_ref()
    }
    fn living_state(&self) -> Result<&LivingStateV1, ProjectError> {
        self.living_view()
            .ok_or_else(|| fail("Создайте отдельную копию проекта формата 20"))
    }
    pub fn plant_spec(&self, id: EntityId) -> Option<&PlantInstanceSpec> {
        self.living_view()?.plant_spec(id)
    }
    pub fn pinned_plant(&self, id: &AssetVersionIdentity) -> Option<&PlantPackagePin> {
        self.living_view()?.plant_pin(id)
    }
    pub fn effective_architecture(
        &self,
        id: EntityId,
        year_offset: f64,
        day_of_year: u16,
    ) -> Option<ArchitectureInput> {
        let spec = self.plant_spec(id)?;
        let Artifact::Plant { plant } = self.record(id)? else {
            return None;
        };
        actual_plant_spec(plant, spec, year_offset, day_of_year)
    }
    pub fn plant_present(&self, id: EntityId, year_offset: f64) -> bool {
        self.plant_spec(id)
            .is_none_or(|s| year_offset.is_finite() && s.age_at_reference_years + year_offset >= 0.)
    }
    pub(super) fn guard_living_legacy_command(&self, cmd: &Command) -> Result<(), ProjectError> {
        let Some(state) = self.living_view() else {
            return Ok(());
        };
        if let Command::ReplaceRecord {
            id,
            item: Artifact::Plant { plant },
        } = cmd
            && state.plant_spec(*id).is_some()
        {
            let Some(Artifact::Plant { plant: old }) = self.record(*id) else {
                return Err(fail("Растение отсутствует"));
            };
            let moved = old.position != plant.position;
            let mut old = old.clone();
            old.position = plant.position;
            if &old != plant {
                return Err(fail("Редактируйте закреплённый паспорт растения через P6"));
            }
            if moved {
                self.validate_single_plant_placement(
                    plant,
                    Some(*id),
                    plant.source_concept,
                    LivingLimits::default(),
                    &CancelToken::default(),
                )?;
            }
        }
        if let Command::Delete(id) = cmd
            && state.plant_spec(*id).is_some()
        {
            return Err(fail("Сначала устраните связь P6"));
        }
        Ok(())
    }
    fn stage_living_update(&mut self, state: LivingStateV1) -> Result<(), ProjectError> {
        let old = self.living_state()?.clone();
        state.validate_in(&self.file)?;
        if old == state {
            return Ok(());
        }
        let (b, a) = LivingPatch::between(&old, &state);
        let r = self.next_revision()?;
        self.commit_edit(
            Edit::LivingState {
                before: Box::new(b),
                after: Box::new(a),
            },
            r,
        );
        Ok(())
    }
    fn living_base(&self) -> Result<(u64, String), ProjectError> {
        self.living_state()?;
        Ok((self.revision(), sha(self.to_json()?.as_bytes())))
    }
    fn apply_living_prepared(
        &mut self,
        staged: Project,
        base_revision: u64,
        base_sha256: &str,
        id: EntityId,
    ) -> Result<Delta, ProjectError> {
        if self.revision() != base_revision || sha(self.to_json()?.as_bytes()) != base_sha256 {
            return Err(fail("Проект изменился; подготовьте новый предпросмотр"));
        }
        staged.file.validate_records()?;
        let edits = staged.undo.into_iter().map(|e| e.edit).collect::<Vec<_>>();
        if edits.is_empty() {
            return Ok(Delta {
                revision: self.revision(),
                id,
                entity: None,
                site_changed: false,
            });
        }
        let r = self.next_revision()?;
        self.file.next_id = staged.file.next_id;
        let mut d = self.commit_edit(Edit::Batch(edits), r);
        d.id = id;
        d.entity = None;
        Ok(d)
    }
    fn install_plant_pin(
        &self,
        state: &mut LivingStateV1,
        package: &ValidatedPackage,
    ) -> Result<(), ProjectError> {
        let id = package.identity();
        if package.manifest().kind != AssetKind::Plant {
            return Err(fail("Выберите пакет растения"));
        }
        if let Some(pin) = state.plant_pin(id) {
            if &pin.manifest != package.manifest() {
                return Err(fail("Паспорт растения не совпадает"));
            }
            return Ok(());
        }
        if state
            .plant_pins
            .iter()
            .any(|p| same_version(&p.identity, id))
            || self
                .package_dependency_refs()
                .iter()
                .any(|p| same_version(p.identity, id))
        {
            return Err(fail("Та же версия имеет другой SHA-256"));
        }
        let pin = PlantPackagePin {
            identity: id.clone(),
            manifest: package.manifest().clone(),
            manifest_sha256: digest(package.manifest())?,
        };
        let i = state
            .plant_pins
            .binary_search_by(|p| p.identity.package_sha256.cmp(&id.package_sha256))
            .unwrap_err();
        state.plant_pins.insert(i, pin);
        Ok(())
    }
    fn selected_actual_plant(&self, selected: EntityId) -> Result<Option<EntityId>, ProjectError> {
        match self.record(selected) {
            Some(Artifact::Plant { .. }) => Ok(Some(selected)),
            Some(Artifact::Symbol { .. }) => {
                let mut it = self.records().iter().filter_map(|(id, r)| match r {
                    Artifact::Plant { plant } if plant.source_concept == selected => Some(*id),
                    _ => None,
                });
                let first = it.next();
                if it.next().is_some() {
                    Err(fail("Выберите фактический экземпляр растения"))
                } else {
                    Ok(first)
                }
            }
            _ => Err(fail("Выберите растение или условный символ")),
        }
    }
    pub fn plant_spec_draft(&self, selected: EntityId) -> Result<PlantSpecDraft, ProjectError> {
        self.living_state()?;
        let id = self.selected_actual_plant(selected)?;
        let plant = if let Some(id) = id {
            let Some(Artifact::Plant { plant }) = self.record(id) else {
                unreachable!()
            };
            plant.clone()
        } else {
            let Some(Artifact::Symbol { symbol }) = self.record(selected) else {
                unreachable!()
            };
            let kind = match symbol.kind {
                ConceptKind::Tree => planting::PlantType::Birch,
                _ => planting::PlantType::Shrub,
            };
            kind.detail(selected, symbol.position)
        };
        if let Some(s) = id.and_then(|id| self.plant_spec(id)) {
            return Ok(PlantSpecDraft {
                plant,
                passport: s.passport.clone(),
                visual: s.visual.clone(),
                age_at_reference_years: s.age_at_reference_years,
                yaw_deg: s.yaw_deg,
                phenology: s.phenology.clone(),
                packages: vec![],
            });
        }
        let passport = if let Some(binding) = id.and_then(|id| self.catalog_binding(id))
            && let CatalogSnapshot::Plant { entry } = &binding.snapshot
        {
            PlantPassport {
                profile: entry.profile.clone(),
                source: PassportSource::LocalCatalog {
                    catalog_id: binding.catalog_id,
                    revision: entry.revision,
                },
            }
        } else {
            passport_from_plant(&plant)
        };
        let form = match plant.model_key.as_str() {
            "grove/spruce/procedural" => vegetation::ArchitectureForm::Conifer,
            "grove/shrub/procedural" => vegetation::ArchitectureForm::Shrub,
            "grove/fern/scanned" => vegetation::ArchitectureForm::Herbaceous,
            _ => vegetation::ArchitectureForm::Broadleaf,
        };
        let mut phenology = PhenologyRecipe::default();
        if form == vegetation::ArchitectureForm::Conifer {
            phenology.kind = vegetation::PhenologyKind::Evergreen
        }
        Ok(PlantSpecDraft {
            plant,
            passport,
            visual: PlantVisual::Procedural {
                recipe: ArchitectureRecipe::preset(form),
            },
            age_at_reference_years: 0.,
            yaw_deg: 0.,
            phenology,
            packages: vec![],
        })
    }
    fn install_draft_pins(
        &self,
        state: &mut LivingStateV1,
        draft: &PlantSpecDraft,
    ) -> Result<(), ProjectError> {
        for package in &draft.packages {
            let id = package.identity();
            let used = matches!(&draft.passport.source,PassportSource::Package{identity,..}if identity==id)
                || matches!(&draft.visual,PlantVisual::StaticPackage{identity}if identity==id);
            if !used {
                return Err(fail("Паспорт пакета не используется"));
            }
            if matches!(&draft.visual,PlantVisual::StaticPackage{identity}if identity==id)
                && package.models().is_empty()
            {
                return Err(fail("В пакете нет действительной статической модели"));
            }
            self.install_plant_pin(state, package)?;
        }
        Ok(())
    }
    fn spec_for(
        &self,
        object_id: EntityId,
        source: EntityId,
        draft: &PlantSpecDraft,
    ) -> Result<PlantInstanceSpec, ProjectError> {
        if !draft.yaw_deg.is_finite() {
            return Err(fail("Неверный угол растения"));
        }
        Ok(PlantInstanceSpec {
            object_id,
            source_concept: source,
            passport: draft.passport.clone(),
            visual: draft.visual.clone(),
            age_at_reference_years: draft.age_at_reference_years,
            yaw_deg: draft.yaw_deg.rem_euclid(360.),
            phenology: draft.phenology.clone(),
        })
    }
    fn append_plant_symbol(
        &mut self,
        draft: &PlantSpecDraft,
        point: Point2,
    ) -> Result<EntityId, ProjectError> {
        let kind = match &draft.visual {
            PlantVisual::Procedural { recipe }
                if matches!(
                    recipe.form,
                    vegetation::ArchitectureForm::Shrub | vegetation::ArchitectureForm::Herbaceous
                ) =>
            {
                ConceptKind::Shrub
            }
            _ => ConceptKind::Tree,
        };
        Ok(self
            .execute(Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind,
                    label: draft.plant.species.clone(),
                    position: point,
                    diameter_m: draft.plant.planting_crown_m,
                    note: None,
                },
            }))?
            .id)
    }
    fn prepare_plant_inner(
        &self,
        selected: Option<EntityId>,
        mut draft: PlantSpecDraft,
        limits: LivingLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedPlantEdit, ProjectError> {
        let (base_revision, base_sha256) = self.living_base()?;
        checkpoint(cancel)?;
        let current = selected
            .map(|id| self.selected_actual_plant(id))
            .transpose()?
            .flatten();
        let source = if let Some(id) = current {
            let Some(Artifact::Plant { plant }) = self.record(id) else {
                unreachable!()
            };
            plant.source_concept
        } else {
            selected.unwrap_or(0)
        };
        if selected.is_some() && draft.plant.source_concept != source {
            return Err(fail("Исходный символ нельзя заменить при редактировании"));
        }
        let mut state = self.living_state()?.clone();
        self.install_draft_pins(&mut state, &draft)?;
        // Historical author geometry is not invalidated retroactively by a
        // passport-only edit. New or changed physical envelopes must pass the
        // same actual planted-circle constraints as group placement.
        let changed = current
            .and_then(|id| self.record(id))
            .is_none_or(|old| match old {
                Artifact::Plant { plant } => {
                    plant.position != draft.plant.position
                        || plant.planting_crown_m != draft.plant.planting_crown_m
                }
                _ => true,
            });
        if changed {
            self.validate_single_plant_placement(&draft.plant, current, source, limits, cancel)?;
        }
        let mut staged = self.composition_worker_snapshot();
        let old_state = staged.file.living_v1.take();
        let source = if source == 0 {
            staged.append_plant_symbol(&draft, draft.plant.position)?
        } else {
            source
        };
        draft.plant.source_concept = source;
        draft.plant.model_key = visual_key(&draft.visual);
        let id = if let Some(id) = current {
            if staged.record(id)
                != Some(&Artifact::Plant {
                    plant: draft.plant.clone(),
                })
            {
                staged.execute(Command::ReplaceRecord {
                    id,
                    item: Artifact::Plant {
                        plant: draft.plant.clone(),
                    },
                })?;
            }
            id
        } else {
            staged
                .execute(Command::Append(Artifact::Plant {
                    plant: draft.plant.clone(),
                }))?
                .id
        };
        staged.file.living_v1 = old_state;
        staged.file.sync_schema();
        let spec = self.spec_for(id, source, &draft)?;
        if let Some(input) = actual_plant_spec(&draft.plant, &spec, 0., 175) {
            vegetation::generate_architecture(&input, limits, cancel)
                .map_err(|e| fail(e.to_string()))?;
        }
        match state.plant_specs.binary_search_by_key(&id, |v| v.object_id) {
            Ok(i) => state.plant_specs[i] = spec,
            Err(i) => state.plant_specs.insert(i, spec),
        }
        staged.stage_living_update(state)?;
        checkpoint(cancel)?;
        Ok(PreparedPlantEdit {
            base_revision,
            base_sha256,
            staged,
            object_id: id,
        })
    }
    pub fn prepare_plant_spec(
        &self,
        selected: EntityId,
        draft: PlantSpecDraft,
        limits: LivingLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedPlantEdit, ProjectError> {
        self.prepare_plant_inner(Some(selected), draft, limits, cancel)
    }
    pub fn prepare_plant_at(
        &self,
        point: Point2,
        mut draft: PlantSpecDraft,
        limits: LivingLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedPlantEdit, ProjectError> {
        draft.plant.position = point;
        draft.plant.source_concept = 0;
        self.prepare_plant_inner(None, draft, limits, cancel)
    }
    pub fn apply_plant_spec(&mut self, prepared: PreparedPlantEdit) -> Result<Delta, ProjectError> {
        self.apply_living_prepared(
            prepared.staged,
            prepared.base_revision,
            &prepared.base_sha256,
            prepared.object_id,
        )
    }
}

#[cfg(test)]
mod tests;
