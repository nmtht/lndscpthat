//! P5 real construction specifications, immutable reference grade and atomic
//! native asset array. GeometryV2 remains the sole authored plan authority.
use super::*;
use asset_format::{AssetKind, AssetVersionIdentity, PackageManifestV1, ValidatedPackage};
use geometry::v2::{self as kernel, MultiRegion2, Region2};
use hardscape::{
    Bounds2, CancelToken, LayPattern, LayoutInput, LayoutKind, LayoutRecipe, LayoutResult,
    WorkLimits,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use terrain::TerrainSource;

mod array;
mod grade;
pub use array::*;
pub use grade::*;

const MAX_ASSIGNMENTS: usize = 10_000;
const MAX_LAYERS: usize = 13;
const MAX_MATERIAL_PINS: usize = 4096;
const MAX_DETAIL_METADATA_BYTES: usize = 32 * 1024 * 1024;
const MAX_GRADE_CONTROLS: usize = 2048;
fn fail(message: impl Into<String>) -> ProjectError {
    ProjectError::Detail(message.into())
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest<T: Serialize>(x: &T) -> Result<String, ProjectError> {
    Ok(sha(&serde_json::to_vec(x)?))
}
fn checkpoint(cancel: &CancelToken) -> Result<(), ProjectError> {
    if cancel.is_cancelled() {
        Err(fail("Отменено"))
    } else {
        Ok(())
    }
}
fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.contains('\0')
}
fn valid_sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn world_rotation(n: f64) -> bool {
    n.is_finite() && (-360. ..=360.).contains(&n)
}
fn identity_version(a: &AssetVersionIdentity, b: &AssetVersionIdentity) -> bool {
    a.asset_id == b.asset_id && a.variant_id == b.variant_id && a.version == b.version
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailMigrationReceipt {
    pub source_schema: u32,
    pub source_size_bytes: u64,
    pub source_sha256: String,
}
impl DetailMigrationReceipt {
    pub fn valid(&self) -> bool {
        self.source_schema == ASSET_CATALOG_SCHEMA
            && self.source_size_bytes > 0
            && valid_sha(&self.source_sha256)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailMigrationReport {
    pub from_schema: u32,
    pub to_schema: u32,
    pub preserved_records: usize,
    pub preserved_paths: usize,
    pub preserved_regions: usize,
    pub preserved_compositions: usize,
    pub preserved_asset_versions: usize,
    pub preserved_asset_bindings: usize,
    pub warnings: Vec<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LayerId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerRole {
    Finish,
    Bedding,
    Base,
    Subbase,
    Custom,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElevationReference {
    #[default]
    FinishedGrade,
    BaseAtGrade,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "reference",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ScaleProvenance {
    UserAssumption,
    DeclaredSource(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialMapping {
    pub repeat_m: [f64; 2],
    pub origin_xy: Point2,
    pub rotation_deg: f64,
    pub scale_provenance: ScaleProvenance,
}
impl MaterialMapping {
    fn valid(&self) -> bool {
        self.repeat_m
            .into_iter()
            .all(|m| (0.001..=10_000.).contains(&m))
            && self.origin_xy.finite()
            && world_rotation(self.rotation_deg)
            && match &self.scale_provenance {
                ScaleProvenance::UserAssumption => true,
                ScaleProvenance::DeclaredSource(s) => text(s, 4096),
            }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConstructionMaterial {
    Legacy {
        name: String,
        specification: Option<String>,
    },
    Package {
        identity: AssetVersionIdentity,
        mapping: MaterialMapping,
    },
}
impl ConstructionMaterial {
    fn valid(&self, state: &DetailStateV1) -> bool {
        match self {
            Self::Legacy {
                name,
                specification,
            } => text(name, 1024) && specification.as_ref().is_none_or(|s| text(s, 16_384)),
            Self::Package { identity, mapping } => {
                mapping.valid() && state.material_pin(identity).is_some()
            }
        }
    }
    pub fn package_identity(&self) -> Option<&AssetVersionIdentity> {
        match self {
            Self::Package { identity, .. } => Some(identity),
            _ => None,
        }
    }
    pub(super) fn legacy_name(&self) -> String {
        match self {
            Self::Legacy { name, .. } => name.clone(),
            Self::Package { identity, .. } => format!("package/{}", identity.package_sha256),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstructionLayer {
    pub id: LayerId,
    pub role: LayerRole,
    pub thickness_mm: f64,
    pub material: ConstructionMaterial,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstructionAssignment {
    pub owner_id: EntityId,
    pub source_id: EntityId,
    pub layout: LayoutRecipe,
    pub layers: Vec<ConstructionLayer>,
    pub edge_material: Option<ConstructionMaterial>,
    pub elevation_reference: ElevationReference,
    pub spare_percent: Option<f64>,
}
impl ConstructionAssignment {
    pub fn to_draft(&self) -> ConstructionDraft {
        ConstructionDraft {
            layout: self.layout.clone(),
            layers: self.layers.clone(),
            edge_material: self.edge_material.clone(),
            elevation_reference: self.elevation_reference,
            spare_percent: self.spare_percent,
            material_packages: vec![],
        }
    }
    fn materials(&self) -> impl Iterator<Item = &ConstructionMaterial> {
        self.layers
            .iter()
            .map(|l| &l.material)
            .chain(self.edge_material.iter())
    }
}
#[derive(Clone, Debug)]
pub struct ConstructionDraft {
    pub layout: LayoutRecipe,
    pub layers: Vec<ConstructionLayer>,
    pub edge_material: Option<ConstructionMaterial>,
    pub elevation_reference: ElevationReference,
    pub spare_percent: Option<f64>,
    pub material_packages: Vec<ValidatedPackage>,
}
fn legacy_material(name: impl Into<String>) -> ConstructionMaterial {
    ConstructionMaterial::Legacy {
        name: name.into(),
        specification: None,
    }
}
impl Default for ConstructionDraft {
    fn default() -> Self {
        Self {
            layout: LayoutRecipe {
                kind: LayoutKind::Unit,
                pattern: Some(LayPattern::Stack),
                format_mm: Some([200., 100.]),
                joint_mm: Some(3.),
                origin: Point2::default(),
                rotation_deg: 0.,
                bond_fraction: 0.5,
                edging: None,
            },
            layers: vec![
                ConstructionLayer {
                    id: LayerId(0),
                    role: LayerRole::Finish,
                    thickness_mm: 60.,
                    material: legacy_material("Условное покрытие"),
                },
                ConstructionLayer {
                    id: LayerId(0),
                    role: LayerRole::Custom,
                    thickness_mm: 150.,
                    material: legacy_material("Условное основание"),
                },
            ],
            edge_material: None,
            elevation_reference: ElevationReference::FinishedGrade,
            spare_percent: None,
            material_packages: vec![],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialPin {
    pub identity: AssetVersionIdentity,
    pub manifest: PackageManifestV1,
    pub manifest_sha256: String,
}
#[derive(Clone, Copy, Debug)]
pub struct PackageDependencyRef<'a> {
    pub identity: &'a AssetVersionIdentity,
    pub manifest: &'a PackageManifestV1,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailStateV1 {
    pub migration_receipt: Option<DetailMigrationReceipt>,
    pub assignments: Vec<ConstructionAssignment>,
    pub material_pins: Vec<MaterialPin>,
    pub next_layer_id: u64,
    pub baseline: Option<GradeBaseline>,
    pub grade_controls: Vec<GradeControl>,
    pub next_grade_control_id: u64,
}
impl Default for DetailStateV1 {
    fn default() -> Self {
        Self {
            migration_receipt: None,
            assignments: vec![],
            material_pins: vec![],
            next_layer_id: 1,
            baseline: None,
            grade_controls: vec![],
            next_grade_control_id: 1,
        }
    }
}
impl DetailStateV1 {
    pub fn assignment(&self, id: EntityId) -> Option<&ConstructionAssignment> {
        self.assignments
            .binary_search_by_key(&id, |a| a.owner_id)
            .ok()
            .map(|i| &self.assignments[i])
    }
    pub fn material_pin(&self, identity: &AssetVersionIdentity) -> Option<&MaterialPin> {
        self.material_pins
            .binary_search_by(|p| p.identity.package_sha256.cmp(&identity.package_sha256))
            .ok()
            .map(|i| &self.material_pins[i])
            .filter(|p| &p.identity == identity)
    }
    fn material_by_digest(&self, d: &str) -> Option<&MaterialPin> {
        self.material_pins
            .binary_search_by(|p| p.identity.package_sha256.as_str().cmp(d))
            .ok()
            .map(|i| &self.material_pins[i])
    }
    pub(super) fn validate_in(&self, file: &ProjectFile) -> Result<(), ProjectError> {
        if self.next_layer_id == 0
            || self.next_grade_control_id == 0
            || self.assignments.len() > MAX_ASSIGNMENTS
            || self.material_pins.len() > MAX_MATERIAL_PINS
            || self.grade_controls.len() > MAX_GRADE_CONTROLS
            || self.migration_receipt.as_ref().is_some_and(|r| !r.valid())
        {
            return Err(fail("Неверное состояние детальной концепции"));
        }
        let mut seen_pins = BTreeSet::new();
        let mut versions = BTreeSet::new();
        let mut last = "";
        let mut bytes = 0usize;
        if let Some(s) = &file.asset_catalog_v1 {
            for v in &s.versions {
                seen_pins.insert(v.identity.package_sha256.as_str());
                versions.insert((
                    &v.identity.asset_id,
                    &v.identity.variant_id,
                    v.identity.version,
                ));
            }
        }
        for p in &self.material_pins {
            let d = &p.identity.package_sha256;
            if d.as_str() <= last
                || !seen_pins.insert(d.as_str())
                || !versions.insert((
                    &p.identity.asset_id,
                    &p.identity.variant_id,
                    p.identity.version,
                ))
                || !p.identity.valid()
                || p.identity.asset_id != p.manifest.asset_id
                || p.identity.variant_id != p.manifest.variant_id
                || p.identity.version != p.manifest.version
                || p.manifest.kind != AssetKind::Material
                || p.manifest.material.is_none()
            {
                return Err(fail("Некорректная или повторная версия материала"));
            }
            p.manifest
                .validate_metadata()
                .map_err(|e| fail(e.to_string()))?;
            let m = serde_json::to_vec(&p.manifest)?;
            if m.len() > asset_format::MAX_MANIFEST_BYTES || sha(&m) != p.manifest_sha256 {
                return Err(fail("SHA-256 паспорта материала не совпадает"));
            }
            bytes = bytes
                .checked_add(m.len())
                .ok_or_else(|| fail("Превышен бюджет материалов"))?;
            if bytes > MAX_DETAIL_METADATA_BYTES {
                return Err(fail("Превышен бюджет материалов"));
            }
            last = d;
        }
        let mut owner = 0;
        let mut ids = BTreeSet::new();
        for a in &self.assignments {
            if a.owner_id <= owner
                || a.layers.is_empty()
                || a.layers.len() > MAX_LAYERS
                || a.layers[0].role != LayerRole::Finish
                || a.layers.iter().skip(1).any(|l| l.role == LayerRole::Finish)
                || a.spare_percent.is_some_and(|x| !(0. ..=100.).contains(&x))
                || a.layout.edging.is_some() != a.edge_material.is_some()
                || a.materials().any(|m| !m.valid(self))
            {
                return Err(fail("Неверная конструкция покрытия"));
            }
            owner = a.owner_id;
            a.layout.validate().map_err(|e| fail(e.to_string()))?;
            for layer in &a.layers {
                if layer.id.0 == 0
                    || layer.id.0 >= self.next_layer_id
                    || !ids.insert(layer.id)
                    || !(0.01..=10_000.).contains(&layer.thickness_mm)
                {
                    return Err(fail("Неверный слой конструкции"));
                }
            }
            let site_path = a.owner_id == a.source_id
                && file.entities.contains_key(&a.owner_id)
                && file
                    .site
                    .as_ref()
                    .is_some_and(|s| s.paths.iter().any(|p| p.entity == a.owner_id));
            match file.record(a.owner_id) {
                Some(Artifact::Paving { paving }) if paving.source_surface == a.source_id => {}
                Some(Artifact::ConceptPath { .. }) if a.owner_id == a.source_id => {}
                None if site_path => {}
                _ => return Err(fail("У конструкции нет действительного автора")),
            }
            if let Some(g) = &file.geometry_v2
                && g.path(a.owner_id).is_none()
                && g.region(a.owner_id).is_none()
            {
                return Err(fail("Каноническая геометрия покрытия отсутствует"));
            }
        }
        self.validate_grade(file)?;
        Ok(())
    }
}
/// History delta stores changed passports/layers only; baseline terrain not
/// copied on each material edit. High-water IDs survive undo/branch.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DetailPatch {
    assignments: Vec<(EntityId, Option<Box<ConstructionAssignment>>)>,
    material_pins: Vec<(String, Option<Box<MaterialPin>>)>,
    baseline: Option<Option<Box<GradeBaseline>>>,
    controls: Option<Vec<GradeControl>>,
    next_layer_id: u64,
    next_grade_control_id: u64,
}
impl DetailPatch {
    fn between(before: &DetailStateV1, after: &DetailStateV1) -> (Self, Self) {
        let owners = before
            .assignments
            .iter()
            .chain(&after.assignments)
            .map(|a| a.owner_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|id| before.assignment(*id) != after.assignment(*id))
            .collect::<Vec<_>>();
        let pins = before
            .material_pins
            .iter()
            .chain(&after.material_pins)
            .map(|p| p.identity.package_sha256.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|d| before.material_by_digest(d) != after.material_by_digest(d))
            .collect::<Vec<_>>();
        let patch = |s: &DetailStateV1| Self {
            assignments: owners
                .iter()
                .map(|id| (*id, s.assignment(*id).cloned().map(Box::new)))
                .collect(),
            material_pins: pins
                .iter()
                .map(|d| {
                    (
                        (*d).to_owned(),
                        s.material_by_digest(d).cloned().map(Box::new),
                    )
                })
                .collect(),
            baseline: (before.baseline != after.baseline).then(|| s.baseline.clone().map(Box::new)),
            controls: (before.grade_controls != after.grade_controls)
                .then(|| s.grade_controls.clone()),
            next_layer_id: s.next_layer_id,
            next_grade_control_id: s.next_grade_control_id,
        };
        (patch(before), patch(after))
    }
    pub(super) fn apply(&self, s: &mut DetailStateV1) {
        for (id, a) in &self.assignments {
            match (s.assignments.binary_search_by_key(id, |v| v.owner_id), a) {
                (Ok(i), Some(v)) => s.assignments[i] = v.as_ref().clone(),
                (Err(i), Some(v)) => s.assignments.insert(i, v.as_ref().clone()),
                (Ok(i), None) => {
                    s.assignments.remove(i);
                }
                (Err(_), None) => {}
            }
        }
        for (d, p) in &self.material_pins {
            match (
                s.material_pins
                    .binary_search_by(|v| v.identity.package_sha256.cmp(d)),
                p,
            ) {
                (Ok(i), Some(v)) => s.material_pins[i] = v.as_ref().clone(),
                (Err(i), Some(v)) => s.material_pins.insert(i, v.as_ref().clone()),
                (Ok(i), None) => {
                    s.material_pins.remove(i);
                }
                (Err(_), None) => {}
            }
        }
        if let Some(b) = &self.baseline {
            s.baseline = b.as_deref().cloned();
        }
        if let Some(c) = &self.controls {
            s.grade_controls = c.clone();
        }
        s.next_layer_id = s.next_layer_id.max(self.next_layer_id);
        s.next_grade_control_id = s.next_grade_control_id.max(self.next_grade_control_id);
    }
}
#[derive(Clone, Debug)]
pub struct PreparedConstruction {
    base_revision: u64,
    base_sha256: String,
    staged: Project,
    owner_id: EntityId,
    layout: LayoutResult,
    conceptual_path_overlap_m2: f64,
}
impl PreparedConstruction {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn preview_project(&self) -> &Project {
        &self.staged
    }
    pub fn owner_id(&self) -> EntityId {
        self.owner_id
    }
    pub fn layout(&self) -> &LayoutResult {
        &self.layout
    }
    /// Area of unassigned conceptual path faces beneath the actual new
    /// finished construction. Detail render can hide the conceptual part,
    /// but the authoritative P2 path remains and later conflicting finish is
    /// refused. Never counted as an additional finished area.
    pub fn conceptual_path_overlap_m2(&self) -> f64 {
        self.conceptual_path_overlap_m2
    }
}
impl Project {
    pub fn new_v5(crs: Crs, origin: Point2) -> Result<Self, ProjectError> {
        let mut p = Self::new_v4(crs, origin)?;
        p.file.detail_v1 = Some(DetailStateV1::default());
        p.file.sync_schema();
        Ok(p)
    }
    pub fn migrate_detail_copy_with_receipt(
        &self,
        receipt: DetailMigrationReceipt,
    ) -> Result<(Project, DetailMigrationReport), ProjectError> {
        if self.schema_version() != ASSET_CATALOG_SCHEMA
            || !receipt.valid()
            || self.file.detail_v1.is_some()
        {
            return Err(fail("Нужна отдельная копия формата 18 с точной квитанцией"));
        }
        let mut p = self.composition_worker_snapshot();
        p.revision = 0;
        p.file.detail_v1 = Some(DetailStateV1 {
            migration_receipt: Some(receipt),
            ..Default::default()
        });
        p.file.sync_schema();
        let g = p.geometry_v2_view().expect("P4 geometry");
        let assets = p.asset_catalog_view().expect("P4 assets");
        let report=DetailMigrationReport{from_schema:ASSET_CATALOG_SCHEMA,to_schema:DETAIL_SCHEMA,preserved_records:p.records().len(),preserved_paths:g.paths.len(),preserved_regions:g.regions.len(),preserved_compositions:p.composition_view().expect("P4").compositions.len(),preserved_asset_versions:assets.versions.len(),preserved_asset_bindings:assets.bindings.len(),warnings:vec!["Старые конструкции и исходные поверхности сохранены; неподтверждённые данные не выдумываются".into()]};
        p.file.validate_records()?;
        Ok((p, report))
    }
    pub fn detail_view(&self) -> Option<&DetailStateV1> {
        self.file.detail_v1.as_ref()
    }
    fn detail_state(&self) -> Result<&DetailStateV1, ProjectError> {
        self.detail_view()
            .ok_or_else(|| fail("Создайте отдельную копию проекта формата 19"))
    }
    pub fn construction_assignment(&self, owner: EntityId) -> Option<&ConstructionAssignment> {
        let owner = self
            .geometry_v2_view()
            .and_then(|g| g.path(owner))
            .map_or(owner, |p| p.object_id);
        self.detail_view()?.assignment(owner)
    }
    pub fn detail_construction_for_source(
        &self,
        source: EntityId,
    ) -> Option<&ConstructionAssignment> {
        let mut it = self
            .detail_view()?
            .assignments
            .iter()
            .filter(|a| a.source_id == source);
        let a = it.next()?;
        if it.next().is_none() { Some(a) } else { None }
    }
    pub fn pinned_material(&self, id: &AssetVersionIdentity) -> Option<&MaterialPin> {
        self.detail_view()?.material_pin(id)
    }
    pub fn package_dependency_refs(&self) -> Vec<PackageDependencyRef<'_>> {
        let mut refs = self
            .package_dependencies()
            .map(|p| PackageDependencyRef {
                identity: &p.identity,
                manifest: &p.manifest,
            })
            .collect::<Vec<_>>();
        if let Some(s) = self.detail_view() {
            refs.extend(s.material_pins.iter().map(|p| PackageDependencyRef {
                identity: &p.identity,
                manifest: &p.manifest,
            }));
        }
        if let Some(s) = self.living_view() {
            refs.extend(s.plant_pins.iter().map(|p| PackageDependencyRef {
                identity: &p.identity,
                manifest: &p.manifest,
            }));
        }
        refs.sort_by(|a, b| a.identity.package_sha256.cmp(&b.identity.package_sha256));
        refs
    }
    pub(super) fn guard_detail_legacy_command(&self, cmd: &Command) -> Result<(), ProjectError> {
        let Some(s) = self.detail_view() else {
            return Ok(());
        };
        match cmd {
            Command::ReplaceRecord {
                id,
                item: Artifact::Paving { .. },
            } if s.assignment(*id).is_some() => {
                Err(fail("Изменяйте закреплённую конструкцию в инструментах P5"))
            }
            Command::Delete(id) if s.assignment(*id).is_some() => {
                Err(fail("Сначала удалите детальную конструкцию"))
            }
            Command::SetSite(next)
                if s.baseline.is_some()
                    && self.site().map(|s| &s.terrain) != next.as_deref().map(|s| &s.terrain) =>
            {
                Err(fail(
                    "Изменяйте проектный рельеф через P5; исходная поверхность защищена",
                ))
            }
            _ => Ok(()),
        }
    }
    fn stage_detail_update(&mut self, state: DetailStateV1) -> Result<(), ProjectError> {
        let before = self.detail_state()?.clone();
        state.validate_in(&self.file)?;
        if state == before {
            return Ok(());
        }
        let (b, a) = DetailPatch::between(&before, &state);
        let r = self.next_revision()?;
        self.commit_edit(
            Edit::DetailState {
                before: Box::new(b),
                after: Box::new(a),
            },
            r,
        );
        Ok(())
    }
    fn prepared_base(&self) -> Result<(u64, String), ProjectError> {
        self.detail_state()?;
        Ok((self.revision(), sha(self.to_json()?.as_bytes())))
    }
    fn apply_detail_prepared(
        &mut self,
        staged: Project,
        base_revision: u64,
        base_sha256: &str,
        owner: EntityId,
    ) -> Result<Delta, ProjectError> {
        if self.revision() != base_revision || sha(self.to_json()?.as_bytes()) != base_sha256 {
            return Err(fail("Проект изменился; подготовьте новый предпросмотр"));
        }
        staged.file.validate_records()?;
        let edits = staged.undo.into_iter().map(|e| e.edit).collect::<Vec<_>>();
        if edits.is_empty() {
            return Ok(Delta {
                revision: self.revision(),
                id: owner,
                entity: None,
                site_changed: false,
            });
        }
        let rev = self.next_revision()?;
        self.file.next_id = staged.file.next_id;
        let mut d = self.commit_edit(Edit::Batch(edits), rev);
        d.id = owner;
        d.entity = self.get(owner).cloned();
        Ok(d)
    }
    fn selected_construction_owner(
        &self,
        selected: EntityId,
    ) -> Result<Option<EntityId>, ProjectError> {
        if let Some(path) = self.geometry_v2_view().and_then(|g| g.path(selected)) {
            return Ok(Some(path.object_id));
        }
        match self.record(selected) {
            Some(Artifact::Paving { .. } | Artifact::ConceptPath { .. }) => Ok(Some(selected)),
            Some(Artifact::Surface { .. }) => {
                let mut details = self.records().iter().filter_map(|(id, a)| match a {
                    Artifact::Paving { paving } if paving.source_surface == selected => Some(*id),
                    _ => None,
                });
                let first = details.next();
                if details.next().is_some() {
                    Err(fail(
                        "У эскиза несколько детальных объектов; выберите нужное покрытие",
                    ))
                } else {
                    Ok(first)
                }
            }
            _ => Err(fail("Выберите авторскую дорожку или поверхность")),
        }
    }
    pub fn construction_draft(
        &self,
        selected: EntityId,
    ) -> Result<ConstructionDraft, ProjectError> {
        self.detail_state()?;
        let Some(owner) = self.selected_construction_owner(selected)? else {
            return Ok(ConstructionDraft::default());
        };
        if let Some(a) = self.construction_assignment(owner) {
            return Ok(a.to_draft());
        }
        let Some(Artifact::Paving { paving }) = self.record(owner) else {
            return Ok(ConstructionDraft::default());
        };
        let kind = match paving.kind {
            PavingKind::UnitPaving => LayoutKind::Unit,
            PavingKind::Slab => LayoutKind::Slab,
            PavingKind::LooseAggregate => LayoutKind::Loose,
            PavingKind::Deck => LayoutKind::Deck,
        };
        let modular = matches!(kind, LayoutKind::Unit | LayoutKind::Slab);
        let pattern = if modular {
            match paving.pattern.to_ascii_lowercase().as_str() {
                "stack" | "stack bond" => Some(LayPattern::Stack),
                "running bond" => Some(LayPattern::RunningBond),
                "herringbone" => Some(LayPattern::Herringbone),
                _ => None,
            }
        } else {
            None
        };
        let joint = if modular {
            self.paving_quantities(owner).and_then(|q| q.joint_mm)
        } else {
            None
        };
        let layers = std::iter::once(ConstructionLayer {
            id: LayerId(0),
            role: LayerRole::Finish,
            thickness_mm: paving.thickness_mm,
            material: ConstructionMaterial::Legacy {
                name: paving.material.clone(),
                specification: Some(paving.specification.clone()),
            },
        })
        .chain(paving.layers.iter().map(|l| ConstructionLayer {
            id: LayerId(0),
            role: LayerRole::Custom,
            thickness_mm: l.thickness_mm,
            material: legacy_material(&l.material),
        }))
        .collect();
        Ok(ConstructionDraft {
            layout: LayoutRecipe {
                kind,
                pattern,
                format_mm: modular.then_some(paving.format_mm),
                joint_mm: joint,
                origin: self.frame().origin,
                rotation_deg: 0.,
                bond_fraction: 0.5,
                edging: None,
            },
            layers,
            edge_material: None,
            elevation_reference: ElevationReference::BaseAtGrade,
            spare_percent: None,
            material_packages: vec![],
        })
    }
    pub fn construction_domain(&self, owner: EntityId) -> Result<MultiRegion2, ProjectError> {
        let g = self
            .geometry_v2_view()
            .ok_or_else(|| fail("Нет Geometry 2.0"))?;
        if let Some(path) = g.path(owner) {
            let owner = path.object_id;
            let faces = g
                .network
                .faces
                .iter()
                .filter(|f| f.owner_object_id == owner)
                .map(|f| MultiRegion2 {
                    regions: vec![f.region.clone()],
                })
                .collect::<Vec<_>>();
            if faces.is_empty() {
                return Err(fail("У дорожки нет принадлежащей ей площади"));
            }
            return kernel::union(&faces).map_err(|e| fail(e.to_string()));
        }
        let r = g
            .region(owner)
            .ok_or_else(|| fail("Авторская область отсутствует"))?;
        Ok(MultiRegion2 {
            regions: vec![r.region.clone()],
        })
    }
    fn require_no_finish_overlap(
        &self,
        owner: EntityId,
        domain: &MultiRegion2,
        cancel: &CancelToken,
    ) -> Result<(), ProjectError> {
        for a in &self.detail_state()?.assignments {
            checkpoint(cancel)?;
            if a.owner_id == owner {
                continue;
            }
            // Path/path are disjoint by authoritative P2 owner partition.
            let g = self.geometry_v2_view().expect("canonical");
            if g.path(owner).is_some() && g.path(a.owner_id).is_some() {
                continue;
            }
            let other = self.construction_domain(a.owner_id)?;
            let overlap = composition::overlap_area(domain, &other)?;
            if overlap > 1e-7 {
                return Err(fail(format!(
                    "Конструкции {} и {} перекрываются на {:.6} м²",
                    owner, a.owner_id, overlap
                )));
            }
        }
        Ok(())
    }
    /// Resolve the current exact footprint and re-check its legal masks and
    /// TIN after native edits. No stale complete render/quantity for an
    /// invalidated authored finish, and no silent clipping.
    pub(super) fn construction_domain_checked(
        &self,
        owner: EntityId,
        cancel: &CancelToken,
    ) -> Result<MultiRegion2, ProjectError> {
        let domain = self.construction_domain(owner)?;
        self.require_no_finish_overlap(owner, &domain, cancel)?;
        self.require_finish_coverage(owner, &domain, cancel)?;
        Ok(domain)
    }
    fn require_finish_coverage(
        &self,
        owner: EntityId,
        domain: &MultiRegion2,
        cancel: &CancelToken,
    ) -> Result<(), ProjectError> {
        let g = self.geometry_v2_view().expect("canonical");
        if g.path(owner).is_none() {
            // A region remains independently authored, so do not silently
            // crop it to the path-only P2 mask. Explicitly refuse a new
            // finish outside the declared site or through a no-go region.
            if let Some(site_owner) = g.site_region {
                let outside = kernel::difference(domain, &self.construction_domain(site_owner)?)
                    .map_err(|e| fail(e.to_string()))?
                    .area_m2();
                if outside > 1e-7 {
                    return Err(fail(format!(
                        "Покрытие за границей участка: {:.6} м²",
                        outside
                    )));
                }
            }
            for exclusion in &g.exclusions {
                checkpoint(cancel)?;
                let overlap = kernel::intersection(domain, &self.construction_domain(*exclusion)?)
                    .map_err(|e| fail(e.to_string()))?
                    .area_m2();
                if overlap > 1e-7 {
                    return Err(fail(format!(
                        "Покрытие пересекает запретную область {}: {:.6} м²",
                        exclusion, overlap
                    )));
                }
            }
        }
        if let Some(site) = self.site() {
            use geo::{ConvexHull, Intersects, MultiPoint, Point};
            // Site open/SetSite already verifies the actual constrained
            // Delaunay TIN. That TIN has no removed inner faces, so its
            // coverage is exactly its sample hull. Use the same local
            // coordinate origin and inclusive robust hull membership,
            // avoiding a full CDT rebuild for every visible assignment.
            let origin = site
                .terrain
                .samples
                .first()
                .ok_or_else(|| fail("Нет отметок TIN"))?
                .at;
            let local = |p: Point2| Point::new(p.x - origin.x, p.y - origin.y);
            let hull = MultiPoint::new(site.terrain.samples.iter().map(|s| local(s.at)).collect())
                .convex_hull();
            for region in &domain.regions {
                checkpoint(cancel)?;
                if region.outer.iter().any(|p| !hull.intersects(&local(*p))) {
                    return Err(fail(
                        "Детальная конструкция выходит за пределы реального TIN",
                    ));
                }
            }
        }
        Ok(())
    }
    fn evaluate_assignment(
        &self,
        a: &ConstructionAssignment,
        preview: Option<Bounds2>,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<LayoutResult, ProjectError> {
        let domain = self.construction_domain_checked(a.owner_id, cancel)?;
        let input = LayoutInput {
            domain,
            recipe: a.layout.clone(),
            top_thickness_mm: a.layers[0].thickness_mm,
            layer_thicknesses_mm: a.layers.iter().skip(1).map(|l| l.thickness_mm).collect(),
            spare_percent: a.spare_percent,
            preview,
        };
        hardscape::evaluate_layout(&input, limits, cancel).map_err(|e| fail(e.to_string()))
    }
    pub fn evaluate_construction(
        &self,
        owner: EntityId,
        preview: Option<Bounds2>,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<LayoutResult, ProjectError> {
        let a = self
            .construction_assignment(owner)
            .ok_or_else(|| fail("Нет детальной конструкции"))?;
        self.evaluate_assignment(a, preview, limits, cancel)
    }
    pub fn prepare_construction(
        &self,
        selected: EntityId,
        draft: ConstructionDraft,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedConstruction, ProjectError> {
        let (base_revision, base_sha256) = self.prepared_base()?;
        checkpoint(cancel)?;
        draft.layout.validate().map_err(|e| fail(e.to_string()))?;
        if draft.layers.is_empty() || draft.layers.len() > MAX_LAYERS {
            return Err(fail("Допустимо от 1 до 13 слоёв, включая верхний"));
        }
        let mut staged = self.composition_worker_snapshot();
        let owner = if let Some(owner) = self.selected_construction_owner(selected)? {
            owner
        } else {
            let top = &draft.layers[0];
            // Compatibility record is a real native Detail author with its own P2
            // outline; the typed P5 assignment is authoritative for layout.
            let layers = draft
                .layers
                .iter()
                .skip(1)
                .map(|l| AssemblyLayer {
                    material: l.material.legacy_name(),
                    thickness_mm: l.thickness_mm,
                })
                .collect::<Vec<_>>();
            let kind = match draft.layout.kind {
                LayoutKind::Unit => PavingKind::UnitPaving,
                LayoutKind::Slab => PavingKind::Slab,
                LayoutKind::Loose => PavingKind::LooseAggregate,
                LayoutKind::Deck => return Err(fail("Раскладка настила пока недоступна")),
            };
            staged
                .execute(Command::CreateDetailedPaving(PavingDraft {
                    source_surface: selected,
                    kind,
                    material: top.material.legacy_name(),
                    format_mm: draft.layout.format_mm.unwrap_or([1., 1.]),
                    pattern: "Конструкция P5".into(),
                    thickness_mm: top.thickness_mm,
                    layers,
                    specification: "Совместимое представление; точная конструкция в P5".into(),
                }))?
                .id
        };
        checkpoint(cancel)?;
        let mut state = staged.detail_state()?.clone();
        let old_ids = state
            .assignment(owner)
            .map(|a| a.layers.iter().map(|l| l.id).collect::<BTreeSet<_>>())
            .unwrap_or_default();
        let mut layers = draft.layers;
        for l in &mut layers {
            if l.id.0 == 0 {
                l.id = LayerId(state.next_layer_id);
                state.next_layer_id = state
                    .next_layer_id
                    .checked_add(1)
                    .ok_or(ProjectError::IdExhausted)?;
            } else if !old_ids.contains(&l.id) {
                return Err(fail("Идентификатор слоя принадлежит другой конструкции"));
            }
        }
        let source_id = if staged
            .geometry_v2_view()
            .and_then(|g| g.path(owner))
            .is_some()
        {
            owner
        } else {
            match staged.record(owner) {
                Some(Artifact::Paving { paving }) => paving.source_surface,
                _ => return Err(fail("Нет автора покрытия")),
            }
        };
        let a = ConstructionAssignment {
            owner_id: owner,
            source_id,
            layout: draft.layout,
            layers,
            edge_material: draft.edge_material,
            elevation_reference: draft.elevation_reference,
            spare_percent: draft.spare_percent,
        };
        for package in draft.material_packages {
            checkpoint(cancel)?;
            let id = package.identity();
            if !a.materials().any(|m| m.package_identity() == Some(id)) {
                return Err(fail("Паспорт не используется в конструкции"));
            }
            if package.manifest().kind != AssetKind::Material || package.material().is_none() {
                return Err(fail("Выберите валидированный пакет материала"));
            }
            if let Some(old) = state.material_pin(id) {
                if &old.manifest != package.manifest() {
                    return Err(fail("Паспорт материала изменён"));
                }
            } else {
                if state
                    .material_pins
                    .iter()
                    .any(|p| identity_version(&p.identity, id))
                    || staged
                        .package_dependencies()
                        .any(|p| identity_version(&p.identity, id))
                {
                    return Err(fail("Та же версия пакета уже закреплена с другим SHA-256"));
                }
                let pin = MaterialPin {
                    identity: id.clone(),
                    manifest: package.manifest().clone(),
                    manifest_sha256: digest(package.manifest())?,
                };
                let i = state
                    .material_pins
                    .binary_search_by(|p| p.identity.package_sha256.cmp(&id.package_sha256))
                    .unwrap_err();
                state.material_pins.insert(i, pin);
            }
        }
        match state
            .assignments
            .binary_search_by_key(&owner, |a| a.owner_id)
        {
            Ok(i) => state.assignments[i] = a.clone(),
            Err(i) => state.assignments.insert(i, a.clone()),
        }
        staged.stage_detail_update(state)?;
        let layout = staged.evaluate_assignment(&a, None, limits, cancel)?;
        let mut conceptual_path_overlap_m2 = 0.;
        let g = staged.geometry_v2_view().expect("canonical");
        if g.path(owner).is_none() {
            let domain = staged.construction_domain(owner)?;
            for face in &g.network.faces {
                checkpoint(cancel)?;
                if staged
                    .construction_assignment(face.owner_object_id)
                    .is_none()
                {
                    conceptual_path_overlap_m2 += composition::overlap_area(
                        &domain,
                        &MultiRegion2 {
                            regions: vec![face.region.clone()],
                        },
                    )?;
                }
            }
        }
        checkpoint(cancel)?;
        Ok(PreparedConstruction {
            base_revision,
            base_sha256,
            staged,
            owner_id: owner,
            layout,
            conceptual_path_overlap_m2,
        })
    }
    pub fn apply_construction(
        &mut self,
        prepared: PreparedConstruction,
    ) -> Result<Delta, ProjectError> {
        self.apply_detail_prepared(
            prepared.staged,
            prepared.base_revision,
            &prepared.base_sha256,
            prepared.owner_id,
        )
    }
    pub fn remove_construction(&mut self, owner: EntityId) -> Result<Delta, ProjectError> {
        let mut s = self.detail_state()?.clone();
        let i = s
            .assignments
            .binary_search_by_key(&owner, |a| a.owner_id)
            .map_err(|_| fail("Конструкция отсутствует"))?;
        s.assignments.remove(i);
        self.stage_detail_update(s)?;
        Ok(Delta {
            revision: self.revision(),
            id: owner,
            entity: self.get(owner).cloned(),
            site_changed: false,
        })
    }
    pub fn remove_unused_material_pin(
        &mut self,
        id: &AssetVersionIdentity,
    ) -> Result<Delta, ProjectError> {
        let mut s = self.detail_state()?.clone();
        if s.assignments
            .iter()
            .any(|a| a.materials().any(|m| m.package_identity() == Some(id)))
        {
            return Err(fail("Материал ещё используется"));
        }
        let i = s
            .material_pins
            .binary_search_by(|p| p.identity.package_sha256.cmp(&id.package_sha256))
            .map_err(|_| fail("Паспорт отсутствует"))?;
        if &s.material_pins[i].identity != id {
            return Err(fail("Неверная версия материала"));
        }
        s.material_pins.remove(i);
        self.stage_detail_update(s)?;
        Ok(Delta {
            revision: self.revision(),
            id: 0,
            entity: None,
            site_changed: false,
        })
    }
}

#[cfg(test)]
mod tests;
