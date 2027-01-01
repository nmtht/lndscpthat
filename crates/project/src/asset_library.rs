//! Project-local small-form assets. Built-in procedural profiles are generic
//! illustrative design assets, never manufacturer passports or certifications.
//! User-entered manufacturer, reference and license metadata is stored only;
//! this module performs no network fetch, asset loading or code execution.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetCategory {
    Bench,
    Lighting,
    Planter,
    Furniture,
    Other,
}
impl AssetCategory {
    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Bench => "Скамейки",
            Self::Lighting => "Освещение",
            Self::Planter => "Кашпо",
            Self::Furniture => "Мебель",
            Self::Other => "Прочее",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetProfile {
    pub category: AssetCategory,
    pub name: String,
    /// Opaque renderer reference. Unknown model keys are legal and must use an
    /// explicit unresolved placeholder; never interpret a key as executable code.
    pub model_key: String,
    pub width_m: f64,
    pub depth_m: f64,
    pub height_m: f64,
    pub description: String,
    pub specification: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_sku: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// User-supplied source asset version, independent of catalog revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Optional external asset identifier/path, kept as opaque provenance. No
    /// automatic imports, downloads, URL loading or licensing claims.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_reference: Option<String>,
}
fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.contains('\0')
}
fn optional_text(s: &Option<String>) -> bool {
    s.as_ref().is_none_or(|s| text(s, 4096))
}
fn source_url(s: &str) -> bool {
    if !text(s, 4096) || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && !authority.is_empty()
        && !authority.contains('@')
}
// Authoring guardrails for small-form render geometry, not product standards.
fn dimension(value: f64) -> bool {
    (0.01..=100.).contains(&value)
}
fn canonical_yaw(value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    let rounded = value.rem_euclid(360.);
    // Guard both negative zero and the rare floating-point 360 result from
    // rem_euclid of a tiny negative value.
    Some(if rounded == 0. || rounded >= 360. {
        0.
    } else {
        rounded
    })
}
fn footprint(position: Point2, yaw_deg: f64, width: f64, depth: f64) -> [Point2; 4] {
    let (sin, cos) = yaw_deg.to_radians().sin_cos();
    let (w, d) = (width * 0.5, depth * 0.5);
    [(-w, -d), (w, -d), (w, d), (-w, d)]
        .map(|(x, y)| position.offset(x * cos - y * sin, x * sin + y * cos))
}
fn valid_pose(position: Point2, yaw_deg: f64, width: f64, depth: f64) -> bool {
    if !position.finite()
        || !(0. ..360.).contains(&yaw_deg)
        || !dimension(width)
        || !dimension(depth)
    {
        return false;
    }
    let corners = footprint(position, yaw_deg, width, depth);
    let area = geometry::polygon_area(&corners);
    area.is_finite()
        && area >= geometry::TOLERANCE_M * geometry::TOLERANCE_M
        && Shape::Polygon {
            vertices: corners.to_vec(),
        }
        .validate()
        .is_ok()
}
impl AssetProfile {
    pub fn valid(&self) -> bool {
        text(&self.name, 256)
            && text(&self.model_key, 256)
            && dimension(self.width_m)
            && dimension(self.depth_m)
            && dimension(self.height_m)
            && text(&self.description, 16_384)
            && text(&self.specification, 16_384)
            && optional_text(&self.manufacturer)
            && optional_text(&self.product_sku)
            && self.source_url.as_ref().is_none_or(|v| source_url(v))
            && optional_text(&self.license)
            && optional_text(&self.version)
            && optional_text(&self.asset_reference)
    }
    fn generic(
        category: AssetCategory,
        name: &str,
        key: &str,
        dimensions: [f64; 3],
        description: &str,
    ) -> Self {
        Self {
            category,
            name: name.into(),
            model_key: key.into(),
            width_m: dimensions[0],
            depth_m: dimensions[1],
            height_m: dimensions[2],
            description: description.into(),
            specification:
                "Условная процедурная модель; размеры иллюстративные, не паспорт производителя"
                    .into(),
            manufacturer: None,
            product_sku: None,
            source_url: None,
            license: None,
            version: None,
            asset_reference: None,
        }
    }
    pub fn bench() -> Self {
        Self::generic(
            AssetCategory::Bench,
            "Пример · скамейка",
            "generic/bench",
            [1.8, 0.65, 0.85],
            "Условная парковая скамейка для эскиза и визуализации",
        )
    }
    pub fn lighting() -> Self {
        Self::generic(
            AssetCategory::Lighting,
            "Пример · светильник",
            "generic/lighting",
            [0.45, 0.45, 3.2],
            "Условный парковый светильник; светотехнические параметры не заданы",
        )
    }
    pub fn planter() -> Self {
        Self::generic(
            AssetCategory::Planter,
            "Пример · кашпо",
            "generic/planter",
            [0.8, 0.8, 0.65],
            "Условное объёмное кашпо для расстановки в композиции",
        )
    }
    pub fn builtins() -> [Self; 3] {
        [Self::bench(), Self::lighting(), Self::planter()]
    }
}
impl Default for AssetProfile {
    fn default() -> Self {
        Self::bench()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetCatalogEntry {
    pub revision: u32,
    pub profile: AssetProfile,
}
impl AssetCatalogEntry {
    pub fn valid(&self) -> bool {
        self.revision > 0 && self.profile.valid()
    }
}
impl Default for AssetCatalogEntry {
    fn default() -> Self {
        Self {
            revision: 1,
            profile: AssetProfile::default(),
        }
    }
}

/// Conditional placement in Concept. Its footprint is independently editable,
/// and catalog changes do not move or resize placed concepts implicitly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptAsset {
    pub catalog_id: EntityId,
    pub position: Point2,
    /// Plan degrees, positive counter-clockwise; canonical [0,360).
    pub yaw_deg: f64,
    pub width_m: f64,
    pub depth_m: f64,
    /// Optional relation to a real Vision note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<EntityId>,
    /// Optional semantic relation to a real Concept surface/functional zone,
    /// not its geometry ID. This is an association, not a geometric clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<EntityId>,
}
impl ConceptAsset {
    pub fn footprint(&self) -> [Point2; 4] {
        footprint(self.position, self.yaw_deg, self.width_m, self.depth_m)
    }
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        matches!(
            file.record(self.catalog_id),
            Some(Artifact::AssetCatalog { .. })
        ) && valid_pose(self.position, self.yaw_deg, self.width_m, self.depth_m)
            && self
                .note
                .is_none_or(|id| matches!(file.record(id), Some(Artifact::Note { .. })))
            && self
                .zone
                .is_none_or(|id| matches!(file.record(id), Some(Artifact::Surface { .. })))
    }
}

/// A separate actual Detail instance, linked to one conceptual placement. The
/// applied catalog snapshot is frozen; dimensions may be overridden explicitly.
/// Reassignment copies another catalog's snapshot and dimensions, never its
/// pose, source concept, or existing Vision/functional-zone associations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailedAsset {
    pub source_concept: EntityId,
    pub catalog_id: EntityId,
    pub catalog_revision: u32,
    pub snapshot: AssetProfile,
    pub position: Point2,
    pub yaw_deg: f64,
    pub width_m: f64,
    pub depth_m: f64,
    pub height_m: f64,
}
impl DetailedAsset {
    pub fn footprint(&self) -> [Point2; 4] {
        footprint(self.position, self.yaw_deg, self.width_m, self.depth_m)
    }
    pub fn model_key(&self) -> &str {
        &self.snapshot.model_key
    }
    pub fn dimensions_overridden(&self) -> bool {
        self.width_m != self.snapshot.width_m
            || self.depth_m != self.snapshot.depth_m
            || self.height_m != self.snapshot.height_m
    }
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        let Some(Artifact::AssetCatalog { entry }) = file.record(self.catalog_id) else {
            return false;
        };
        matches!(
            file.record(self.source_concept),
            Some(Artifact::ConceptAsset { .. })
        ) && self.catalog_revision > 0
            && self.catalog_revision <= entry.revision
            && self.snapshot.valid()
            && (self.catalog_revision != entry.revision || self.snapshot == entry.profile)
            && valid_pose(self.position, self.yaw_deg, self.width_m, self.depth_m)
            && dimension(self.height_m)
    }
    fn assign(&mut self, catalog_id: EntityId, entry: &AssetCatalogEntry) {
        self.catalog_id = catalog_id;
        self.catalog_revision = entry.revision;
        self.snapshot.clone_from(&entry.profile);
        self.width_m = entry.profile.width_m;
        self.depth_m = entry.profile.depth_m;
        self.height_m = entry.profile.height_m;
    }
}

impl Project {
    pub fn asset_catalogs(&self) -> impl Iterator<Item = (EntityId, &AssetCatalogEntry)> {
        self.records().iter().filter_map(|(id, a)| match a {
            Artifact::AssetCatalog { entry } => Some((*id, entry)),
            _ => None,
        })
    }
    pub fn asset_catalog(&self, id: EntityId) -> Option<&AssetCatalogEntry> {
        match self.record(id)? {
            Artifact::AssetCatalog { entry } => Some(entry),
            _ => None,
        }
    }
    pub fn concept_assets(&self) -> impl Iterator<Item = (EntityId, &ConceptAsset)> {
        self.records().iter().filter_map(|(id, a)| match a {
            Artifact::ConceptAsset { asset } => Some((*id, asset)),
            _ => None,
        })
    }
    pub fn concept_asset(&self, id: EntityId) -> Option<&ConceptAsset> {
        match self.record(id)? {
            Artifact::ConceptAsset { asset } => Some(asset),
            _ => None,
        }
    }
    pub fn detailed_assets(&self) -> impl Iterator<Item = (EntityId, &DetailedAsset)> {
        self.records().iter().filter_map(|(id, a)| match a {
            Artifact::DetailedAsset { asset } => Some((*id, asset)),
            _ => None,
        })
    }
    pub fn detailed_asset(&self, id: EntityId) -> Option<&DetailedAsset> {
        match self.record(id)? {
            Artifact::DetailedAsset { asset } => Some(asset),
            _ => None,
        }
    }
    pub fn asset_detail_for_concept(&self, source: EntityId) -> Option<(EntityId, &DetailedAsset)> {
        self.detailed_assets()
            .find(|(_, asset)| asset.source_concept == source)
    }
    fn asset_no_change(&self, id: EntityId) -> Delta {
        Delta {
            revision: self.revision(),
            id,
            entity: None,
            site_changed: false,
        }
    }
    fn replace_asset_record(
        &mut self,
        id: EntityId,
        item: Artifact,
    ) -> Result<Delta, ProjectError> {
        if self.record(id) == Some(&item) {
            return Ok(self.asset_no_change(id));
        }
        self.execute(Command::ReplaceRecord { id, item })
    }
    pub fn create_asset_catalog(&mut self, profile: AssetProfile) -> Result<Delta, ProjectError> {
        self.execute(Command::Append(Artifact::AssetCatalog {
            entry: AssetCatalogEntry {
                revision: 1,
                profile,
            },
        }))
    }
    pub fn update_asset_catalog(
        &mut self,
        catalog_id: EntityId,
        profile: AssetProfile,
    ) -> Result<Delta, ProjectError> {
        let current = self
            .asset_catalog(catalog_id)
            .ok_or(ProjectError::InvalidMetadata)?;
        if current.profile == profile {
            return Ok(self.asset_no_change(catalog_id));
        }
        let revision = current
            .revision
            .checked_add(1)
            .ok_or(ProjectError::RevisionExhausted)?;
        self.execute(Command::ReplaceRecord {
            id: catalog_id,
            item: Artifact::AssetCatalog {
                entry: AssetCatalogEntry { revision, profile },
            },
        })
    }
    pub fn place_concept_asset(
        &mut self,
        catalog_id: EntityId,
        position: Point2,
        yaw_deg: f64,
        note: Option<EntityId>,
        zone: Option<EntityId>,
    ) -> Result<Delta, ProjectError> {
        let entry = self
            .asset_catalog(catalog_id)
            .ok_or(ProjectError::InvalidMetadata)?;
        let yaw_deg = canonical_yaw(yaw_deg).ok_or(ProjectError::InvalidMetadata)?;
        self.execute(Command::Append(Artifact::ConceptAsset {
            asset: ConceptAsset {
                catalog_id,
                position,
                yaw_deg,
                width_m: entry.profile.width_m,
                depth_m: entry.profile.depth_m,
                note,
                zone,
            },
        }))
    }
    /// Explicit one-to-one upgrade. Separate actual instances can be designed
    /// by placing separate conceptual objects; a repeated click cannot clone an
    /// already detailed bench/light/planter by accident.
    pub fn detail_asset(&mut self, source_concept: EntityId) -> Result<Delta, ProjectError> {
        if self.asset_detail_for_concept(source_concept).is_some() {
            return Err(ProjectError::InvalidSite(
                "Эта условная форма уже имеет детальный объект".into(),
            ));
        }
        let source = self
            .concept_asset(source_concept)
            .ok_or(ProjectError::InvalidMetadata)?;
        let entry = self
            .asset_catalog(source.catalog_id)
            .ok_or(ProjectError::InvalidMetadata)?;
        self.execute(Command::Append(Artifact::DetailedAsset {
            asset: DetailedAsset {
                source_concept,
                catalog_id: source.catalog_id,
                catalog_revision: entry.revision,
                snapshot: entry.profile.clone(),
                position: source.position,
                yaw_deg: source.yaw_deg,
                width_m: entry.profile.width_m,
                depth_m: entry.profile.depth_m,
                height_m: entry.profile.height_m,
            },
        }))
    }
    /// Explicit reassignment of either a Concept placeholder or an actual
    /// Detail instance. Existing object IDs, poses and associations survive.
    pub fn assign_asset_catalog(
        &mut self,
        object_id: EntityId,
        catalog_id: EntityId,
    ) -> Result<Delta, ProjectError> {
        let entry = self
            .asset_catalog(catalog_id)
            .ok_or(ProjectError::InvalidMetadata)?;
        let item = match self
            .record(object_id)
            .cloned()
            .ok_or(ProjectError::Missing(object_id))?
        {
            Artifact::ConceptAsset { mut asset } => {
                asset.catalog_id = catalog_id;
                asset.width_m = entry.profile.width_m;
                asset.depth_m = entry.profile.depth_m;
                Artifact::ConceptAsset { asset }
            }
            Artifact::DetailedAsset { mut asset } => {
                asset.assign(catalog_id, entry);
                Artifact::DetailedAsset { asset }
            }
            _ => return Err(ProjectError::InvalidMetadata),
        };
        self.replace_asset_record(object_id, item)
    }
    /// Absolute world position and plan yaw; both validated in one command.
    pub fn set_asset_pose(
        &mut self,
        object_id: EntityId,
        position: Point2,
        yaw_deg: f64,
    ) -> Result<Delta, ProjectError> {
        let yaw_deg = canonical_yaw(yaw_deg).ok_or(ProjectError::InvalidMetadata)?;
        let item = match self
            .record(object_id)
            .cloned()
            .ok_or(ProjectError::Missing(object_id))?
        {
            Artifact::ConceptAsset { mut asset } => {
                asset.position = position;
                asset.yaw_deg = yaw_deg;
                Artifact::ConceptAsset { asset }
            }
            Artifact::DetailedAsset { mut asset } => {
                asset.position = position;
                asset.yaw_deg = yaw_deg;
                Artifact::DetailedAsset { asset }
            }
            _ => return Err(ProjectError::InvalidMetadata),
        };
        self.replace_asset_record(object_id, item)
    }
    pub fn move_asset(
        &mut self,
        object_id: EntityId,
        position: Point2,
    ) -> Result<Delta, ProjectError> {
        let yaw = match self
            .record(object_id)
            .ok_or(ProjectError::Missing(object_id))?
        {
            Artifact::ConceptAsset { asset } => asset.yaw_deg,
            Artifact::DetailedAsset { asset } => asset.yaw_deg,
            _ => return Err(ProjectError::InvalidMetadata),
        };
        self.set_asset_pose(object_id, position, yaw)
    }
    pub fn rotate_asset(
        &mut self,
        object_id: EntityId,
        yaw_deg: f64,
    ) -> Result<Delta, ProjectError> {
        let position = match self
            .record(object_id)
            .ok_or(ProjectError::Missing(object_id))?
        {
            Artifact::ConceptAsset { asset } => asset.position,
            Artifact::DetailedAsset { asset } => asset.position,
            _ => return Err(ProjectError::InvalidMetadata),
        };
        self.set_asset_pose(object_id, position, yaw_deg)
    }
    pub fn resize_concept_asset(
        &mut self,
        object_id: EntityId,
        width_m: f64,
        depth_m: f64,
    ) -> Result<Delta, ProjectError> {
        let mut asset = self
            .concept_asset(object_id)
            .ok_or(ProjectError::InvalidMetadata)?
            .clone();
        asset.width_m = width_m;
        asset.depth_m = depth_m;
        self.replace_asset_record(object_id, Artifact::ConceptAsset { asset })
    }
    pub fn resize_detailed_asset(
        &mut self,
        object_id: EntityId,
        width_m: f64,
        depth_m: f64,
        height_m: f64,
    ) -> Result<Delta, ProjectError> {
        let mut asset = self
            .detailed_asset(object_id)
            .ok_or(ProjectError::InvalidMetadata)?
            .clone();
        asset.width_m = width_m;
        asset.depth_m = depth_m;
        asset.height_m = height_m;
        self.replace_asset_record(object_id, Artifact::DetailedAsset { asset })
    }
    pub fn link_concept_asset(
        &mut self,
        object_id: EntityId,
        note: Option<EntityId>,
        zone: Option<EntityId>,
    ) -> Result<Delta, ProjectError> {
        let mut asset = self
            .concept_asset(object_id)
            .ok_or(ProjectError::InvalidMetadata)?
            .clone();
        asset.note = note;
        asset.zone = zone;
        self.replace_asset_record(object_id, Artifact::ConceptAsset { asset })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        Project::new(
            Crs::Local {
                name: "Asset QA".into(),
            },
            Point2::new(500_000., 6_000_000.),
        )
        .unwrap()
    }
    fn zone(p: &mut Project) -> EntityId {
        p.execute(Command::CreateConceptSurface(SurfaceDraft {
            vertices: vec![
                Point2::new(500_000., 6_000_000.),
                Point2::new(500_030., 6_000_000.),
                Point2::new(500_030., 6_000_030.),
                Point2::new(500_000., 6_000_030.),
            ],
            label: "Зона отдыха".into(),
            note: None,
            tint: [140; 3],
            texture_ref: None,
        }))
        .unwrap();
        p.records().last().unwrap().0
    }
    #[test]
    fn builtins_are_generic_dimensions_and_source_metadata_are_validated() {
        let builtins = AssetProfile::builtins();
        assert_eq!(
            builtins.map(|p| p.model_key),
            ["generic/bench", "generic/lighting", "generic/planter"]
        );
        for profile in AssetProfile::builtins() {
            assert!(profile.valid());
            assert!(
                profile.manufacturer.is_none()
                    && profile.source_url.is_none()
                    && profile.license.is_none()
            );
            assert!(profile.specification.contains("иллюстративные"));
        }
        let mut profile = AssetProfile::bench();
        profile.model_key = "future/actual/user-asset".into();
        profile.manufacturer = Some("QA user-entered source".into());
        profile.product_sku = Some("QA-01".into());
        profile.source_url = Some("https://example.invalid/product/qa".into());
        profile.license = Some("User-supplied, not verified".into());
        profile.version = Some("v1".into());
        profile.asset_reference = Some("user-project/assets/qa.glb".into());
        assert!(profile.valid());
        let mut p = project();
        let id = p.create_asset_catalog(profile.clone()).unwrap().id;
        assert_eq!(&p.asset_catalog(id).unwrap().profile, &profile);
        for invalid in [0., f64::NAN, f64::INFINITY, 101.] {
            let before = p.to_json().unwrap();
            let token = p.history_token();
            let mut bad = profile.clone();
            bad.width_m = invalid;
            assert!(p.create_asset_catalog(bad).is_err());
            assert_eq!(p.to_json().unwrap(), before);
            assert_eq!(p.history_token(), token);
        }
        let mut bad = profile.clone();
        bad.source_url = Some("javascript://execute".into());
        assert!(!bad.valid());
        let mut bad = profile.clone();
        bad.source_url = Some("https://".into());
        assert!(!bad.valid());
        let mut bad = profile.clone();
        bad.product_sku = Some(" ".into());
        assert!(!bad.valid());
        // Existing test metadata roundtrips verbatim; no downloads or product claims.
        let bytes = p.to_json().unwrap();
        let reopened = Project::from_json(&bytes).unwrap();
        assert_eq!(reopened.asset_catalog(id).unwrap().profile, profile);
    }
    #[test]
    fn asset_catalog_snapshot_independent_concept_detail_pose_links_and_history() {
        let mut p = project();
        let note = p
            .execute(Command::Append(Artifact::Note {
                text: "Связь с планом".into(),
            }))
            .unwrap()
            .id;
        let zone = zone(&mut p);
        let bench = p.create_asset_catalog(AssetProfile::bench()).unwrap().id;
        let lighting = p.create_asset_catalog(AssetProfile::lighting()).unwrap().id;
        let planter = p.create_asset_catalog(AssetProfile::planter()).unwrap().id;
        let at = Point2::new(500_001.25, 6_000_003.75);
        let concept = p
            .place_concept_asset(bench, at, 90., Some(note), Some(zone))
            .unwrap()
            .id;
        assert_eq!(p.concept_asset(concept).unwrap().yaw_deg, 90.);
        let corners = p.concept_asset(concept).unwrap().footprint();
        assert!(
            (corners[0].x - (at.x + 0.325)).abs() < 1e-8
                && (corners[0].y - (at.y - 0.9)).abs() < 1e-8
        );
        assert!((geometry::polygon_area(&corners) - 1.8 * 0.65).abs() < 1e-8);
        p.resize_concept_asset(concept, 2.1, 0.7).unwrap();
        let concept_before = p.concept_asset(concept).unwrap().clone();
        let actual = p.detail_asset(concept).unwrap().id;
        assert!(actual > concept);
        let initial = p.detailed_asset(actual).unwrap().clone();
        assert_eq!(initial.source_concept, concept);
        assert_eq!(initial.catalog_id, bench);
        assert_eq!(initial.catalog_revision, 1);
        assert_eq!(initial.position, at);
        assert_eq!(initial.yaw_deg, 90.);
        assert_eq!(initial.width_m, 1.8); // actual profile, not conceptual footprint
        assert_eq!(initial.height_m, 0.85);
        assert_eq!(initial.model_key(), "generic/bench");
        assert_eq!(p.concept_asset(concept), Some(&concept_before));
        assert_eq!(
            p.asset_detail_for_concept(concept).map(|(id, _)| id),
            Some(actual)
        );
        let before = p.to_json().unwrap();
        let token = p.history_token();
        assert!(p.detail_asset(concept).is_err());
        assert!(
            p.execute(Command::Append(Artifact::DetailedAsset {
                asset: initial.clone()
            }))
            .is_err()
        );
        assert_eq!(p.to_json().unwrap(), before);
        assert_eq!(p.history_token(), token);
        let moved = Point2::new(at.x + 2., at.y + 3.);
        p.move_asset(actual, moved).unwrap();
        p.rotate_asset(actual, -90.).unwrap();
        assert_eq!(p.detailed_asset(actual).unwrap().position, moved);
        assert_eq!(p.detailed_asset(actual).unwrap().yaw_deg, 270.);
        p.resize_detailed_asset(actual, 1.9, 0.7, 0.9).unwrap();
        assert!(p.detailed_asset(actual).unwrap().dimensions_overridden());
        // Explicit catalog version update cannot mutate already placed geometry
        // or falsify the snapshot used before this change.
        let frozen = p.detailed_asset(actual).unwrap().clone();
        let mut updated = AssetProfile::bench();
        updated.height_m = 0.95;
        p.update_asset_catalog(bench, updated.clone()).unwrap();
        assert_eq!(p.asset_catalog(bench).unwrap().revision, 2);
        assert_eq!(p.detailed_asset(actual), Some(&frozen));
        assert_eq!(p.concept_asset(concept), Some(&concept_before));
        let before = p.to_json().unwrap();
        let rev = p.revision();
        let token = p.history_token();
        p.assign_asset_catalog(actual, lighting).unwrap();
        let lamp = p.detailed_asset(actual).unwrap();
        assert_eq!(lamp.catalog_id, lighting);
        assert_eq!(lamp.source_concept, concept);
        assert_eq!(lamp.position, moved);
        assert_eq!(lamp.yaw_deg, 270.);
        assert_eq!(lamp.model_key(), "generic/lighting");
        assert_eq!(lamp.height_m, 3.2);
        assert_eq!(lamp.snapshot, p.asset_catalog(lighting).unwrap().profile);
        assert!(!lamp.dimensions_overridden());
        assert_eq!(p.concept_asset(concept), Some(&concept_before));
        assert_eq!(p.revision(), rev + 1);
        let assigned = p.to_json().unwrap();
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), before);
        assert_eq!(p.history_token(), token);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), assigned);
        let exact_rev = p.revision();
        p.assign_asset_catalog(actual, lighting).unwrap();
        assert_eq!(p.revision(), exact_rev);
        p.assign_asset_catalog(concept, planter).unwrap();
        let c = p.concept_asset(concept).unwrap();
        assert_eq!(c.catalog_id, planter);
        assert_eq!(c.note, Some(note));
        assert_eq!(c.zone, Some(zone));
        assert_eq!(c.position, at);
        assert_eq!(c.yaw_deg, 90.);
        assert_eq!(p.detailed_asset(actual).unwrap().catalog_id, lighting);
        assert_eq!(p.detailed_asset(actual).unwrap().source_concept, concept);
        // Invalid movement, yaw, dimensions, references and forged current
        // snapshots do not change history or persisted geometry.
        let before = p.to_json().unwrap();
        let rev = p.revision();
        assert!(p.move_asset(actual, Point2::new(f64::NAN, 0.)).is_err());
        assert!(p.rotate_asset(actual, f64::INFINITY).is_err());
        assert!(p.resize_concept_asset(concept, 0., 0.8).is_err());
        assert!(
            p.link_concept_asset(concept, Some(bench), Some(zone))
                .is_err()
        );
        let mut forged = p.detailed_asset(actual).unwrap().clone();
        forged.snapshot.name = "Forged current profile".into();
        assert!(
            p.execute(Command::ReplaceRecord {
                id: actual,
                item: Artifact::DetailedAsset { asset: forged }
            })
            .is_err()
        );
        assert_eq!(p.to_json().unwrap(), before);
        assert_eq!(p.revision(), rev);
        assert!(before.contains("\"schema_version\": 15"));
        assert!(
            Project::from_json(&before.replace("\"schema_version\": 15", "\"schema_version\": 14"))
                .is_err()
        );
        let q = Project::from_json(&before).unwrap();
        assert_eq!(q.to_json().unwrap(), before);
        assert_eq!(q.detailed_asset(actual), p.detailed_asset(actual));
        assert_eq!(q.concept_asset(concept), p.concept_asset(concept));
    }
    #[test]
    fn zone_association_protects_real_generated_zone_from_removal() {
        use crate::design_graph::{DesignGraph, GraphNodeKind};
        use crate::design_patterns::{PatternOptions, ZonePattern};
        let mut p = project();
        let source = zone(&mut p);
        let mut graph = DesignGraph::default();
        let contour = graph
            .add_node(
                GraphNodeKind::Contour {
                    surface: Some(source),
                },
                [0., 0.],
            )
            .unwrap();
        let options = PatternOptions {
            spacing_m: 8.,
            ..PatternOptions::default()
        };
        let output = graph
            .add_node(
                GraphNodeKind::ZonePattern {
                    pattern: ZonePattern::Rectangular,
                    options: options.clone(),
                },
                [260., 0.],
            )
            .unwrap();
        graph.connect(output, 0, contour).unwrap();
        p.set_design_graph(graph).unwrap();
        let preview = p.preview_design_graph(output).unwrap();
        p.apply_design_graph(&preview).unwrap();
        let owned = p
            .design_graph()
            .generated
            .iter()
            .find(|r| r.active && r.key.output == output)
            .unwrap()
            .object_id;
        let catalog = p.create_asset_catalog(AssetProfile::bench()).unwrap().id;
        let concept = p
            .place_concept_asset(
                catalog,
                Point2::new(500_005., 6_000_005.),
                0.,
                None,
                Some(owned),
            )
            .unwrap()
            .id;
        let actual = p.detail_asset(concept).unwrap().id;
        let before = p.record(concept).unwrap().clone();
        let detail = p.record(actual).unwrap().clone();
        let mut graph = p.design_graph().clone();
        graph
            .set_kind(
                output,
                GraphNodeKind::ZonePattern {
                    pattern: ZonePattern::Voronoi,
                    options,
                },
            )
            .unwrap();
        p.set_design_graph(graph).unwrap();
        let preview = p.preview_design_graph(output).unwrap();
        assert!(preview.diff.protected >= 1);
        p.apply_design_graph(&preview).unwrap();
        assert!(p.record(owned).is_some());
        assert_eq!(p.record(concept), Some(&before));
        assert_eq!(p.record(actual), Some(&detail));
        let text = p.to_json().unwrap();
        assert_eq!(Project::from_json(&text).unwrap().to_json().unwrap(), text);
    }
}
