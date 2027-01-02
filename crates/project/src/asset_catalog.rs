//! P4 immutable external package references, portable dependency closure and
//! explicit instance upgrades. The legacy project records remain the native
//! geometry/pose authority; the package passport is not editable instance data.
use super::*;
use asset_format::{AssetKind, AssetVersionIdentity, PackageManifestV1, ValidatedPackage};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

mod store;
pub use store::*;

pub const MAX_PINNED_PACKAGES: usize = 4096;
pub const MAX_PACKAGE_BINDINGS: usize = 100_000;
const MAX_PIN_METADATA_BYTES: usize = 32 * 1024 * 1024;

fn fail(message: impl Into<String>) -> ProjectError {
    ProjectError::AssetCatalog(message.into())
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn valid_sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetCatalogMigrationReceipt {
    pub source_schema: u32,
    pub source_size_bytes: u64,
    pub source_sha256: String,
}
impl AssetCatalogMigrationReceipt {
    pub fn valid(&self) -> bool {
        self.source_schema == COMPOSITION_SCHEMA
            && self.source_size_bytes > 0
            && valid_sha(&self.source_sha256)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetCatalogMigrationReport {
    pub from_schema: u32,
    pub to_schema: u32,
    pub preserved_records: usize,
    pub preserved_paths: usize,
    pub preserved_regions: usize,
    pub preserved_compositions: usize,
    pub warnings: Vec<String>,
}

/// One frozen, verified-on-import passport shared by all instances of this
/// exact package. The blob itself is in the local library/portable bundle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedAssetVersion {
    pub identity: AssetVersionIdentity,
    pub manifest: PackageManifestV1,
    pub manifest_sha256: String,
    pub proxy_catalog_id: EntityId,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageBinding {
    pub object_id: EntityId,
    pub identity: AssetVersionIdentity,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetCatalogStateV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_receipt: Option<AssetCatalogMigrationReceipt>,
    // Strict sorted vectors reject duplicate keys on deserialization and
    // retain deterministic wire order.
    pub versions: Vec<PinnedAssetVersion>,
    pub bindings: Vec<PackageBinding>,
}
impl AssetCatalogStateV1 {
    pub fn version(&self, digest: &str) -> Option<&PinnedAssetVersion> {
        self.versions
            .binary_search_by(|v| v.identity.package_sha256.as_str().cmp(digest))
            .ok()
            .map(|i| &self.versions[i])
    }
    pub fn binding(&self, object_id: EntityId) -> Option<&PackageBinding> {
        self.bindings
            .binary_search_by_key(&object_id, |b| b.object_id)
            .ok()
            .map(|i| &self.bindings[i])
    }
    pub(super) fn validate_in(&self, file: &ProjectFile) -> Result<(), ProjectError> {
        if self.migration_receipt.as_ref().is_some_and(|r| !r.valid())
            || self.versions.len() > MAX_PINNED_PACKAGES
            || self.bindings.len() > MAX_PACKAGE_BINDINGS
        {
            return Err(fail("Недопустимый каталог проекта"));
        }
        let mut prev = "";
        let mut keys = BTreeSet::new();
        let mut proxies = BTreeSet::new();
        let mut meta_bytes = 0usize;
        for v in &self.versions {
            let d = &v.identity.package_sha256;
            if d.as_str() <= prev
                || !identity_matches_manifest(&v.identity, &v.manifest)
                || !keys.insert((
                    &v.identity.asset_id,
                    &v.identity.variant_id,
                    v.identity.version,
                ))
                || !proxies.insert(v.proxy_catalog_id)
            {
                return Err(fail("Коллизия или неверная версия ассета"));
            }
            prev = d;
            v.manifest
                .validate_metadata()
                .map_err(|e| fail(e.to_string()))?;
            let manifest_bytes = serde_json::to_vec(&v.manifest)?;
            if manifest_bytes.len() > asset_format::MAX_MANIFEST_BYTES
                || sha(&manifest_bytes) != v.manifest_sha256
            {
                return Err(fail("SHA-256 паспорта не совпадает"));
            }
            meta_bytes = meta_bytes
                .checked_add(manifest_bytes.len())
                .ok_or_else(|| fail("Слишком большой каталог"))?;
            if meta_bytes > MAX_PIN_METADATA_BYTES {
                return Err(fail("Слишком большой каталог"));
            }
            if file.record(v.proxy_catalog_id) != Some(&proxy_record(&v.identity, &v.manifest)?) {
                return Err(fail("Повреждён паспорт совместимого каталога"));
            }
        }
        let mut last = 0;
        for b in &self.bindings {
            if b.object_id <= last {
                return Err(fail("Повтор привязки ассета"));
            }
            last = b.object_id;
            let v = self
                .version(&b.identity.package_sha256)
                .ok_or_else(|| fail("Паспорт ассета отсутствует"))?;
            let Some(Artifact::DetailedAsset { asset }) = file.record(b.object_id) else {
                return Err(fail("Привязанный объект отсутствует"));
            };
            if b.identity != v.identity
                || asset.catalog_id != v.proxy_catalog_id
                || asset.catalog_revision != 1
                || asset.snapshot != proxy_profile(&v.identity, &v.manifest)?
            {
                return Err(fail("Привязка не соответствует замороженному паспорту"));
            }
        }
        // A proxy must never silently acquire a detailed instance without
        // the pin. Legacy conceptual proxies remain valid symbolic forms.
        for (id, item) in &file.records {
            if let Artifact::DetailedAsset { asset } = item
                && proxies.contains(&asset.catalog_id)
                && self.binding(*id).is_none()
            {
                return Err(fail("Не закреплена точная версия ассета"));
            }
        }
        Ok(())
    }
}

/// Record only changed pins and bindings in history, not another copy of every
/// frozen passport on every instance placement or manual geometry edit.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct AssetCatalogPatch {
    versions: Vec<(String, Option<Box<PinnedAssetVersion>>)>,
    bindings: Vec<(EntityId, Option<PackageBinding>)>,
}
impl AssetCatalogPatch {
    fn between(before: &AssetCatalogStateV1, after: &AssetCatalogStateV1) -> (Self, Self) {
        let digests = before
            .versions
            .iter()
            .chain(&after.versions)
            .map(|v| &v.identity.package_sha256)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|d| before.version(d) != after.version(d))
            .collect::<Vec<_>>();
        let objects = before
            .bindings
            .iter()
            .chain(&after.bindings)
            .map(|b| b.object_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|id| before.binding(*id) != after.binding(*id))
            .collect::<Vec<_>>();
        let patch = |state: &AssetCatalogStateV1| Self {
            versions: digests
                .iter()
                .map(|d| ((*d).clone(), state.version(d).cloned().map(Box::new)))
                .collect(),
            bindings: objects
                .iter()
                .map(|id| (*id, state.binding(*id).cloned()))
                .collect(),
        };
        (patch(before), patch(after))
    }
    pub(super) fn apply(&self, s: &mut AssetCatalogStateV1) {
        for (d, v) in &self.versions {
            match (
                s.versions
                    .binary_search_by(|p| p.identity.package_sha256.cmp(d)),
                v,
            ) {
                (Ok(i), Some(v)) => s.versions[i] = v.as_ref().clone(),
                (Err(i), Some(v)) => s.versions.insert(i, v.as_ref().clone()),
                (Ok(i), None) => {
                    s.versions.remove(i);
                }
                (Err(_), None) => {}
            }
        }
        for (id, b) in &self.bindings {
            match (s.bindings.binary_search_by_key(id, |b| b.object_id), b) {
                (Ok(i), Some(b)) => s.bindings[i] = b.clone(),
                (Err(i), Some(b)) => s.bindings.insert(i, b.clone()),
                (Ok(i), None) => {
                    s.bindings.remove(i);
                }
                (Err(_), None) => {}
            }
        }
    }
}

fn identity_matches_manifest(id: &AssetVersionIdentity, man: &PackageManifestV1) -> bool {
    id.valid()
        && id.asset_id == man.asset_id
        && id.variant_id == man.variant_id
        && id.version == man.version
}
fn proxy_profile(
    id: &AssetVersionIdentity,
    man: &PackageManifestV1,
) -> Result<AssetProfile, ProjectError> {
    let category = match man.kind {
        AssetKind::Maf => AssetCategory::Other,
        AssetKind::Lamp => AssetCategory::Lighting,
        _ => {
            return Err(fail(
                "Этот тип пакета ещё нельзя размещать как детальный объект",
            ));
        }
    };
    let m = man
        .model
        .as_ref()
        .ok_or_else(|| fail("В пакете нет реальной модели"))?;
    let [width_m, depth_m, height_m] = m.dimensions_m;
    let profile = AssetProfile {
        category,
        name: man.name.clone(),
        model_key: format!("package/{}", id.package_sha256),
        width_m,
        depth_m,
        height_m,
        description: if man.description.trim().is_empty() {
            "Независимый ассет".into()
        } else {
            man.description.clone()
        },
        specification:
            "Паспорт ассета сохранён отдельно. Не является подтверждением производителя.".into(),
        manufacturer: man.manufacturer.clone(),
        product_sku: man.sku.clone(),
        source_url: man.source_url.clone(),
        license: man.license.as_ref().map(|l| l.name.clone()),
        version: Some(format!(
            "{}.{}.{}",
            id.version.major, id.version.minor, id.version.patch
        )),
        asset_reference: Some(id.package_sha256.clone()),
    };
    if !profile.valid() {
        return Err(fail("Паспорт несовместим с габаритами объекта"));
    }
    Ok(profile)
}
fn proxy_record(
    id: &AssetVersionIdentity,
    man: &PackageManifestV1,
) -> Result<Artifact, ProjectError> {
    Ok(Artifact::AssetCatalog {
        entry: AssetCatalogEntry {
            revision: 1,
            profile: proxy_profile(id, man)?,
        },
    })
}

fn dims(asset: &DetailedAsset) -> [f64; 3] {
    [asset.width_m, asset.depth_m, asset.height_m]
}
fn terrain_supports(file: &ProjectFile, asset: &DetailedAsset) -> Result<bool, ProjectError> {
    let Some(site) = &file.site else {
        return Ok(true);
    };
    let tin = site.terrain.build().map_err(|e| fail(e.to_string()))?;
    // CDT covers the convex hull of its samples (no excluded faces).
    // All corners of our convex rectangular footprint inside that hull
    // imply full footprint coverage; center sampled too for actual pivot.
    Ok(tin.sample(asset.position).is_some()
        && asset.footprint().iter().all(|p| tin.sample(*p).is_some()))
}
fn require_terrain_support(file: &ProjectFile, asset: &DetailedAsset) -> Result<(), ProjectError> {
    if terrain_supports(file, asset)? {
        Ok(())
    } else {
        Err(fail("Габариты объекта выходят за пределы поверхности TIN"))
    }
}
fn profile_dims(profile: &AssetProfile) -> [f64; 3] {
    [profile.width_m, profile.depth_m, profile.height_m]
}
fn set_dims(asset: &mut DetailedAsset, [w, d, h]: [f64; 3]) {
    asset.width_m = w;
    asset.depth_m = d;
    asset.height_m = h;
}
#[derive(Clone, Debug, PartialEq)]
pub struct PackageAssetQuantities {
    pub object_id: EntityId,
    pub identity: AssetVersionIdentity,
    pub dimensions_m: [f64; 3],
    pub footprint_area_m2: f64,
    pub count: u32,
    /// Declared source price and unit; no implied currency conversion, tax,
    /// total or validity beyond the recorded supplier date.
    pub declared_price: Option<asset_format::Price>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverrideChoice {
    KeepMine,
    UseCatalog,
}
#[derive(Clone, Debug, PartialEq)]
pub struct AssetUpgradeDiff {
    pub object_id: EntityId,
    pub old_identity: AssetVersionIdentity,
    pub new_identity: AssetVersionIdentity,
    pub old_defaults: [f64; 3],
    pub actual_dims: [f64; 3],
    pub new_defaults: [f64; 3],
    pub merged_dims: [f64; 3],
    pub has_conflict: bool,
    /// Both candidate dimension groups checked against the actual current TIN.
    pub merged_terrain_supported: bool,
    pub new_defaults_terrain_supported: bool,
    /// Resource names added, removed, or whose exact byte digest changed.
    pub changed_resources: Vec<String>,
    pub metadata_changed: bool,
}
/// Private immutable worker candidate. Applying checks both current session
/// revision and exact serialized project digest; no reevaluation/re-resolution.
#[derive(Clone, Debug)]
pub struct PreparedAssetUpgrade {
    base_revision: u64,
    base_sha256: String,
    package: PinnedAssetVersion,
    diff: AssetUpgradeDiff,
}
impl PreparedAssetUpgrade {
    pub fn diff(&self) -> &AssetUpgradeDiff {
        &self.diff
    }
    pub fn manifest(&self) -> &PackageManifestV1 {
        &self.package.manifest
    }
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
}
impl Project {
    pub fn new_v4(crs: Crs, origin: Point2) -> Result<Self, ProjectError> {
        let mut p = Self::new_v3(crs, origin)?;
        p.file.asset_catalog_v1 = Some(AssetCatalogStateV1::default());
        p.file.sync_schema();
        Ok(p)
    }
    pub fn migrate_asset_catalog_copy_with_receipt(
        &self,
        receipt: AssetCatalogMigrationReceipt,
    ) -> Result<(Project, AssetCatalogMigrationReport), ProjectError> {
        if self.schema_version() != COMPOSITION_SCHEMA
            || !receipt.valid()
            || self.file.asset_catalog_v1.is_some()
        {
            return Err(fail(
                "Для перехода P4 нужна отдельная копия формата 17 и точная квитанция",
            ));
        }
        let mut copy = self.composition_worker_snapshot();
        copy.revision = 0;
        copy.file.asset_catalog_v1 = Some(AssetCatalogStateV1 {
            migration_receipt: Some(receipt),
            ..Default::default()
        });
        copy.file.sync_schema();
        let g = copy.geometry_v2_view().expect("P3 geometry");
        let report = AssetCatalogMigrationReport {
            from_schema: COMPOSITION_SCHEMA,
            to_schema: ASSET_CATALOG_SCHEMA,
            preserved_records: copy.records().len(),
            preserved_paths: g.paths.len(),
            preserved_regions: g.regions.len(),
            preserved_compositions: copy.composition_view().expect("P3").compositions.len(),
            warnings: vec!["Локальные каталоги сохранены; внешние версии не выдумываются".into()],
        };
        copy.file.validate_records()?;
        Ok((copy, report))
    }
    pub fn asset_catalog_view(&self) -> Option<&AssetCatalogStateV1> {
        self.file.asset_catalog_v1.as_ref()
    }
    pub fn asset_binding(&self, id: EntityId) -> Option<&PackageBinding> {
        self.asset_catalog_view()?.binding(id)
    }
    pub fn pinned_asset(&self, id: EntityId) -> Option<&PinnedAssetVersion> {
        self.asset_catalog_view()?
            .version(&self.asset_binding(id)?.identity.package_sha256)
    }
    /// Quantity is one actual object, never a catalog default dimension.
    pub fn package_asset_quantities(&self, id: EntityId) -> Option<PackageAssetQuantities> {
        let pin = self.pinned_asset(id)?;
        let a = self.detailed_asset(id)?;
        let size = dims(a);
        Some(PackageAssetQuantities {
            object_id: id,
            identity: pin.identity.clone(),
            dimensions_m: size,
            footprint_area_m2: size[0] * size[1],
            count: 1,
            declared_price: pin.manifest.price.clone(),
        })
    }
    pub fn package_dependencies(&self) -> impl Iterator<Item = &PinnedAssetVersion> {
        // Even a historic proxy can be referenced by a still-live concept.
        // Preserve exact passports by retaining every saved version in closure.
        self.asset_catalog_view()
            .into_iter()
            .flat_map(|s| &s.versions)
    }
    fn package_state(&self) -> Result<&AssetCatalogStateV1, ProjectError> {
        self.asset_catalog_view()
            .ok_or_else(|| fail("Создайте отдельную копию проекта формата 18"))
    }
    pub(super) fn guard_package_legacy_command(&self, cmd: &Command) -> Result<(), ProjectError> {
        let Some(s) = self.asset_catalog_view() else {
            return Ok(());
        };
        let proxy = |id| s.versions.iter().any(|v| v.proxy_catalog_id == id);
        let blocked = match cmd {
            Command::ReplaceRecord { id, .. } if proxy(*id) => true,
            Command::Delete(id) => proxy(*id) || s.binding(*id).is_some(),
            Command::Append(Artifact::DetailedAsset { asset }) => proxy(asset.catalog_id),
            Command::ReplaceRecord {
                id,
                item: Artifact::DetailedAsset { asset },
            } => {
                if let Some(v) = self.pinned_asset(*id) {
                    asset.catalog_id != v.proxy_catalog_id
                        || asset.catalog_revision != 1
                        || proxy_profile(&v.identity, &v.manifest).ok().as_ref()
                            != Some(&asset.snapshot)
                } else {
                    proxy(asset.catalog_id)
                }
            }
            Command::ReplaceRecord { id, .. } => s.binding(*id).is_some(),
            _ => false,
        };
        if blocked {
            Err(fail(
                "Закреплённый паспорт изменяется только явной операцией ассета",
            ))
        } else {
            if let Command::ReplaceRecord {
                id,
                item: Artifact::DetailedAsset { asset },
            } = cmd
                && s.binding(*id).is_some()
                && self.detailed_asset(*id).is_some_and(|old| {
                    old.position != asset.position
                        || old.yaw_deg != asset.yaw_deg
                        || dims(old) != dims(asset)
                })
            {
                require_terrain_support(&self.file, asset)?;
            }
            Ok(())
        }
    }
    fn candidate_pin(
        &self,
        package: &ValidatedPackage,
    ) -> Result<PinnedAssetVersion, ProjectError> {
        self.package_state()?;
        let id = package.identity();
        let man = package.manifest();
        if package.models().is_empty() {
            return Err(fail("Нет валидированной модели"));
        }
        proxy_profile(id, man)?;
        if let Some(v) = self
            .asset_catalog_view()
            .and_then(|s| s.version(&id.package_sha256))
        {
            if &v.identity != id || &v.manifest != man {
                return Err(fail("Несовпадение паспорта пакета"));
            }
            return Ok(v.clone());
        }
        Ok(PinnedAssetVersion {
            identity: id.clone(),
            manifest: man.clone(),
            manifest_sha256: sha(&serde_json::to_vec(man)?),
            proxy_catalog_id: 0,
        })
    }
    pub(super) fn stage_package(&self) -> Result<(Project, AssetCatalogStateV1), ProjectError> {
        let state = self.package_state()?.clone();
        let mut staged = self.composition_worker_snapshot();
        // Internal controlled staging may make a proxy and an object in one
        // transaction. The public guard remains active on the base model.
        staged.file.asset_catalog_v1 = None;
        Ok((staged, state))
    }
    fn add_pin(
        staged: &mut Project,
        state: &mut AssetCatalogStateV1,
        mut pin: PinnedAssetVersion,
    ) -> Result<PinnedAssetVersion, ProjectError> {
        if let Some(existing) = state.version(&pin.identity.package_sha256) {
            return Ok(existing.clone());
        }
        if state
            .versions
            .iter()
            .any(|v| same_version(&v.identity, &pin.identity))
        {
            return Err(fail("Та же версия уже имеет другой SHA-256"));
        }
        pin.proxy_catalog_id = staged
            .execute(Command::Append(proxy_record(&pin.identity, &pin.manifest)?))?
            .id;
        let i = state
            .versions
            .binary_search_by(|v| v.identity.package_sha256.cmp(&pin.identity.package_sha256))
            .unwrap_err();
        state.versions.insert(i, pin.clone());
        Ok(pin)
    }
    pub(super) fn finish_package(
        &mut self,
        mut staged: Project,
        state: AssetCatalogStateV1,
        object: EntityId,
    ) -> Result<Delta, ProjectError> {
        let before = self.package_state()?.clone();
        staged.file.asset_catalog_v1 = Some(state.clone());
        staged.file.sync_schema();
        staged.file.validate_records()?;
        if state.binding(object).is_some()
            && let Some(asset) = staged.detailed_asset(object)
        {
            require_terrain_support(&staged.file, asset)?;
        }
        if !staged.file.design_graph.valid_in(&staged.file) {
            return Err(fail("Операция нарушит связи графа"));
        }
        if let Some(composition) = &staged.file.composition_v1 {
            composition.validate_in(&staged.file)?;
        }
        // Native geometry and composition are unchanged by these record-only
        // operations; no topology rebuild or copied unrelated geometry history.
        let revision = self.next_revision()?;
        let mut edits = staged.undo.into_iter().map(|e| e.edit).collect::<Vec<_>>();
        if before != state {
            let (before, after) = AssetCatalogPatch::between(&before, &state);
            edits.push(Edit::AssetPackageState {
                before: Box::new(before),
                after: Box::new(after),
            });
        }
        if edits.is_empty() {
            return Ok(Delta {
                revision: self.revision(),
                id: object,
                entity: None,
                site_changed: false,
            });
        }
        self.file.next_id = staged.file.next_id;
        let mut delta = self.commit_edit(Edit::Batch(edits), revision);
        delta.id = object;
        delta.entity = None;
        Ok(delta)
    }
    pub fn place_package_asset(
        &mut self,
        package: &ValidatedPackage,
        position: Point2,
        yaw_deg: f64,
        note: Option<EntityId>,
        zone: Option<EntityId>,
    ) -> Result<Delta, ProjectError> {
        let pin = self.candidate_pin(package)?;
        let (mut staged, mut s) = self.stage_package()?;
        let pin = Self::add_pin(&mut staged, &mut s, pin)?;
        let concept = staged
            .place_concept_asset(pin.proxy_catalog_id, position, yaw_deg, note, zone)?
            .id;
        let detail = staged.detail_asset(concept)?.id;
        insert_binding(&mut s, detail, pin.identity);
        self.finish_package(staged, s, detail)
    }
    /// Attach exact package to an existing symbolic Concept or previously
    /// unpinned Detail instance. Existing Detail dimensions are manual data,
    /// including its original dimensions; moving/scaling is always explicit.
    pub fn attach_package_asset(
        &mut self,
        object: EntityId,
        package: &ValidatedPackage,
    ) -> Result<Delta, ProjectError> {
        if self.asset_binding(object).is_some() {
            return Err(fail(
                "Используйте предпросмотр обновления закреплённой версии",
            ));
        }
        let pin = self.candidate_pin(package)?;
        let (mut staged, mut s) = self.stage_package()?;
        let pin = Self::add_pin(&mut staged, &mut s, pin)?;
        let detail = if let Some(asset) = staged.detailed_asset(object).cloned() {
            let mut asset = asset;
            asset.catalog_id = pin.proxy_catalog_id;
            asset.catalog_revision = 1;
            asset.snapshot = proxy_profile(&pin.identity, &pin.manifest)?;
            staged.execute(Command::ReplaceRecord {
                id: object,
                item: Artifact::DetailedAsset { asset },
            })?;
            object
        } else if let Some(source) = staged.concept_asset(object).cloned() {
            if staged.asset_detail_for_concept(object).is_some() {
                return Err(fail("У этого эскиза уже есть детальный объект"));
            }
            let snapshot = proxy_profile(&pin.identity, &pin.manifest)?;
            let size = profile_dims(&snapshot);
            staged
                .execute(Command::Append(Artifact::DetailedAsset {
                    asset: DetailedAsset {
                        source_concept: object,
                        catalog_id: pin.proxy_catalog_id,
                        catalog_revision: 1,
                        snapshot,
                        position: source.position,
                        yaw_deg: source.yaw_deg,
                        width_m: size[0],
                        depth_m: size[1],
                        height_m: size[2],
                    },
                }))?
                .id
        } else {
            return Err(fail("Выберите условный или детальный объект"));
        };
        insert_binding(&mut s, detail, pin.identity);
        self.finish_package(staged, s, detail)
    }
    /// Explicitly remove only the actual package instance, leaving its
    /// conceptual source, independent library bytes and any other instances.
    pub fn remove_package_asset(&mut self, object: EntityId) -> Result<Delta, ProjectError> {
        self.asset_binding(object)
            .ok_or_else(|| fail("Нет закреплённого объекта"))?;
        let (mut staged, mut s) = self.stage_package()?;
        let item = staged
            .record(object)
            .ok_or_else(|| fail("Объект отсутствует"))?
            .clone();
        let revision = staged.next_revision()?;
        staged.commit_edit(Edit::RecordRemove(object, Box::new(item)), revision);
        let i = s
            .bindings
            .binary_search_by_key(&object, |b| b.object_id)
            .expect("existing pin");
        s.bindings.remove(i);
        self.finish_package(staged, s, object)
    }
    /// Explicitly release an unreferenced passport/proxy. A concept using a
    /// proxy is still a live reference, so removal must be refused. Never
    /// removes bytes from the independent library or any other project.
    pub fn remove_unused_package_version(
        &mut self,
        identity: &AssetVersionIdentity,
    ) -> Result<Delta, ProjectError> {
        let (mut staged, mut s) = self.stage_package()?;
        let idx = s
            .versions
            .binary_search_by(|v| v.identity.package_sha256.cmp(&identity.package_sha256))
            .map_err(|_| fail("Версия не найдена"))?;
        let v = &s.versions[idx];
        if &v.identity != identity
            || s.bindings.iter().any(|b| &b.identity == identity)
            || staged.records().iter().any(|(_, r)| match r {
                Artifact::ConceptAsset { asset } => asset.catalog_id == v.proxy_catalog_id,
                Artifact::DetailedAsset { asset } => asset.catalog_id == v.proxy_catalog_id,
                _ => false,
            })
        {
            return Err(fail("Версия ещё используется"));
        }
        let proxy = v.proxy_catalog_id;
        let item = staged
            .record(proxy)
            .ok_or_else(|| fail("Паспорт отсутствует"))?
            .clone();
        let rev = staged.next_revision()?;
        staged.commit_edit(Edit::RecordRemove(proxy, Box::new(item)), rev);
        s.versions.remove(idx);
        self.finish_package(staged, s, proxy)
    }
    pub fn prepare_asset_upgrade(
        &self,
        object: EntityId,
        package: &ValidatedPackage,
    ) -> Result<PreparedAssetUpgrade, ProjectError> {
        let old = self
            .pinned_asset(object)
            .ok_or_else(|| fail("Нет закреплённой версии объекта"))?;
        let asset = self
            .detailed_asset(object)
            .ok_or_else(|| fail("Объект отсутствует"))?;
        let new = self.candidate_pin(package)?;
        if old.manifest.kind != new.manifest.kind {
            return Err(fail("Нельзя менять класс объекта при обновлении"));
        }
        if self
            .package_state()?
            .versions
            .iter()
            .any(|v| same_version(&v.identity, &new.identity) && v.identity != new.identity)
        {
            return Err(fail("Та же версия уже имеет другой SHA-256"));
        }
        let defaults = profile_dims(&asset.snapshot);
        let actual = dims(asset);
        let new_defaults = profile_dims(&proxy_profile(&new.identity, &new.manifest)?);
        let changed = actual != defaults;
        let conflict = changed && defaults != new_defaults && actual != new_defaults;
        let merged = if changed { actual } else { new_defaults };
        let old_resources = old
            .manifest
            .resources
            .iter()
            .map(|r| (&r.name, &r.sha256))
            .collect::<BTreeMap<_, _>>();
        let new_resources = new
            .manifest
            .resources
            .iter()
            .map(|r| (&r.name, &r.sha256))
            .collect::<BTreeMap<_, _>>();
        let changed_resources = old_resources
            .keys()
            .chain(new_resources.keys())
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|n| old_resources.get(n) != new_resources.get(n))
            .cloned()
            .collect();
        let mut candidate = asset.clone();
        set_dims(&mut candidate, merged);
        let merged_terrain_supported = terrain_supports(&self.file, &candidate)?;
        set_dims(&mut candidate, new_defaults);
        let new_defaults_terrain_supported = if merged == new_defaults {
            merged_terrain_supported
        } else {
            terrain_supports(&self.file, &candidate)?
        };
        let diff = AssetUpgradeDiff {
            object_id: object,
            old_identity: old.identity.clone(),
            new_identity: new.identity.clone(),
            old_defaults: defaults,
            actual_dims: actual,
            new_defaults,
            merged_dims: merged,
            has_conflict: conflict,
            merged_terrain_supported,
            new_defaults_terrain_supported,
            changed_resources,
            metadata_changed: old.manifest != new.manifest,
        };
        Ok(PreparedAssetUpgrade {
            base_revision: self.revision(),
            base_sha256: sha(self.to_json()?.as_bytes()),
            package: new,
            diff,
        })
    }
    pub fn apply_asset_upgrade(
        &mut self,
        prepared: PreparedAssetUpgrade,
        choice: Option<OverrideChoice>,
    ) -> Result<Delta, ProjectError> {
        if self.revision() != prepared.base_revision
            || sha(self.to_json()?.as_bytes()) != prepared.base_sha256
        {
            return Err(fail("Проект изменился; обновите предпросмотр"));
        }
        let d = prepared.diff;
        if d.has_conflict && choice.is_none() {
            return Err(fail("Выберите, как сохранить ручные габариты"));
        }
        if (choice == Some(OverrideChoice::UseCatalog) && !d.new_defaults_terrain_supported)
            || (choice != Some(OverrideChoice::UseCatalog) && !d.merged_terrain_supported)
        {
            return Err(fail("Выбранные габариты выходят за пределы TIN"));
        }
        let (mut staged, mut s) = self.stage_package()?;
        let pin = Self::add_pin(&mut staged, &mut s, prepared.package)?;
        let mut asset = staged
            .detailed_asset(d.object_id)
            .ok_or_else(|| fail("Объект отсутствует"))?
            .clone();
        asset.catalog_id = pin.proxy_catalog_id;
        asset.catalog_revision = 1;
        asset.snapshot = proxy_profile(&pin.identity, &pin.manifest)?;
        set_dims(
            &mut asset,
            if choice == Some(OverrideChoice::UseCatalog) {
                d.new_defaults
            } else {
                d.merged_dims
            },
        );
        if staged.detailed_asset(d.object_id) != Some(&asset) {
            staged.execute(Command::ReplaceRecord {
                id: d.object_id,
                item: Artifact::DetailedAsset { asset },
            })?;
        }
        insert_binding(&mut s, d.object_id, pin.identity);
        self.finish_package(staged, s, d.object_id)
    }
}
fn same_version(a: &AssetVersionIdentity, b: &AssetVersionIdentity) -> bool {
    a.asset_id == b.asset_id && a.variant_id == b.variant_id && a.version == b.version
}
pub(super) fn insert_binding(
    s: &mut AssetCatalogStateV1,
    object_id: EntityId,
    identity: AssetVersionIdentity,
) {
    let b = PackageBinding {
        object_id,
        identity,
    };
    match s.bindings.binary_search_by_key(&object_id, |b| b.object_id) {
        Ok(i) => s.bindings[i] = b,
        Err(i) => s.bindings.insert(i, b),
    }
}

#[cfg(test)]
mod tests;
