//! Versioned project model and reversible commands. Renderers consume revisions/deltas, not ECS state.
pub mod asset_catalog;
pub mod asset_library;
pub mod catalog;
pub mod composition;
mod concept_path;
pub mod design_graph;
pub mod design_patterns;
pub mod detail;
pub mod geometry_v2;
pub mod guided_generator;
pub mod living;
pub mod organic_patterns;
pub use concept_path::{ConceptPath, ConceptPathDraft};
mod domain;
pub mod dwg;
pub mod dxf;
pub mod exchange;
pub mod planting;
pub mod site;
pub mod source;
pub mod survey;
pub use source::{ReferencePath, ReferencePreview, SourceCoordinates, SourceKind, SourceLayer};
mod workflow;
pub use asset_library::{
    AssetCatalogEntry, AssetCategory, AssetProfile, ConceptAsset, DetailedAsset,
};
pub use catalog::{
    CatalogBinding, CatalogLayer, CatalogSnapshot, CatalogSource, MaterialCatalogEntry,
    MaterialProfile, MaterialSelection, PavingCatalogEntry, PavingProfile, PavingQuantities,
    PavingQuantityLayer, PlantCatalogEntry, PlantProfile,
};
pub use domain::{
    AssemblyLayer, CanvasPoint, ConceptKind, ConceptSurface, ConceptSymbol, DetailedPaving,
    DetailedPlant, FunctionalZone, MAX_VISION_MEDIA_BYTES, MAX_VISION_MEDIA_COUNT,
    MAX_VISION_MEDIA_TOTAL_BYTES, MAX_ZONE_IDEAS, PavingDraft, PavingKind, SurfaceDraft,
    VisionLayout, VisionLink, VisionMedia, VisionMediaMime, ZoneKind,
};
use geometry::{GeometryError, Point2, Shape, Similarity2};
use serde::{Deserialize, Serialize};
use site::{SiteSettings, SiteSnapshot};
use spatial::LocalFrame;
use std::{collections::BTreeMap, error::Error, fmt};
pub use workflow::Artifact;

pub const LEGACY_SCHEMA_MAX: u32 = 15;
pub const GEOMETRY_SCHEMA: u32 = 16;
pub const COMPOSITION_SCHEMA: u32 = 17;
pub const ASSET_CATALOG_SCHEMA: u32 = 18;
pub const DETAIL_SCHEMA: u32 = 19;
pub const LIVING_SCHEMA: u32 = 20;
pub const SCHEMA_VERSION: u32 = LIVING_SCHEMA;
pub type EntityId = u64;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Crs {
    Local { name: String },
    Projected { authority: String, code: String },
}
impl Crs {
    fn valid(&self) -> bool {
        match self {
            Self::Local { name } => !name.trim().is_empty(),
            Self::Projected { authority, code } => {
                !authority.trim().is_empty() && !code.trim().is_empty()
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Metre,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    pub shape: Shape,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFile {
    schema_version: u32,
    units: Unit,
    crs: Crs,
    frame: LocalFrame,
    next_id: EntityId,
    #[serde(deserialize_with = "unique_entities")]
    entities: BTreeMap<EntityId, Entity>,
    #[serde(default)]
    site: Option<SiteSettings>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    records: Vec<(EntityId, Artifact)>,
    #[serde(default, skip_serializing_if = "VisionLayout::is_empty")]
    vision: VisionLayout,
    #[serde(default, skip_serializing_if = "design_graph::DesignGraph::is_empty")]
    design_graph: design_graph::DesignGraph,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    geometry_v2: Option<geometry_v2::GeometryV2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    composition_v1: Option<composition::CompositionStateV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asset_catalog_v1: Option<asset_catalog::AssetCatalogStateV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail_v1: Option<detail::DetailStateV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    living_v1: Option<living::LivingStateV1>,
}
fn unique_entities<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<EntityId, Entity>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<EntityId, Entity>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("unique entity IDs")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((id, e)) = map.next_entry::<EntityId, Entity>()? {
                if out.insert(id, e).is_some() {
                    return Err(serde::de::Error::custom("duplicate entity ID"));
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Unique)
}
#[derive(Debug)]
pub enum ProjectError {
    InvalidGeometry(GeometryError),
    InvalidMetadata,
    InvalidSite(String),
    GeometryV2(String),
    Composition(String),
    AssetCatalog(String),
    Detail(String),
    Living(String),
    UnsupportedVersion(u32),
    Missing(EntityId),
    IdExhausted,
    RevisionExhausted,
    Json(serde_json::Error),
}
impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::GeometryV2(message)
        | Self::Composition(message)
        | Self::AssetCatalog(message)
        | Self::Detail(message)
        | Self::Living(message) = self
        {
            return f.write_str(message);
        }
        write!(f, "{self:?}")
    }
}
impl Error for ProjectError {}
impl From<GeometryError> for ProjectError {
    fn from(v: GeometryError) -> Self {
        Self::InvalidGeometry(v)
    }
}
impl From<serde_json::Error> for ProjectError {
    fn from(v: serde_json::Error) -> Self {
        Self::Json(v)
    }
}
#[derive(Clone, Debug)]
pub enum Command {
    /// Apply a group as one history revision. All operations succeed or none are installed.
    Batch(Vec<Command>),
    Reframe(Point2),
    Append(Artifact),
    ReplaceRecord {
        id: EntityId,
        item: Artifact,
    },
    SetVision(Box<VisionLayout>),
    CreateConceptSurface(SurfaceDraft),
    CreateConceptPath(ConceptPathDraft),
    CreateDetailedPaving(PavingDraft),
    CreateGroundCover(planting::GroundCoverDraft),
    Add(Shape),
    Replace {
        id: EntityId,
        shape: Shape,
    },
    Transform {
        id: EntityId,
        transform: Similarity2,
    },
    Delete(EntityId),
    SetSite(Option<Box<SiteSettings>>),
}
#[derive(Clone, Debug, PartialEq)]
enum Edit {
    GeometryV2 {
        before: Box<geometry_v2::GeometryPatch>,
        after: Box<geometry_v2::GeometryPatch>,
        id: EntityId,
    },
    Batch(Vec<Edit>),
    LivingState {
        before: Box<living::LivingPatch>,
        after: Box<living::LivingPatch>,
    },
    DetailState {
        before: Box<detail::DetailPatch>,
        after: Box<detail::DetailPatch>,
    },
    AssetPackageState {
        before: Box<asset_catalog::AssetCatalogPatch>,
        after: Box<asset_catalog::AssetCatalogPatch>,
    },
    DesignGraph {
        before: Box<design_graph::GraphPatch>,
        after: Box<design_graph::GraphPatch>,
    },
    Frame {
        before: LocalFrame,
        after: LocalFrame,
    },
    Record(EntityId, Box<Artifact>),
    RecordRemove(EntityId, Box<Artifact>),
    EntityRecord {
        geometry_id: EntityId,
        geometry: Entity,
        record_id: EntityId,
        item: Box<Artifact>,
    },
    RecordReplace {
        id: EntityId,
        before: Box<Artifact>,
        after: Box<Artifact>,
    },
    Vision {
        before: Box<VisionLayout>,
        after: Box<VisionLayout>,
    },
    Entity {
        id: EntityId,
        before: Option<Entity>,
        after: Option<Entity>,
    },
    Site {
        before: Option<Box<SiteSettings>>,
        after: Option<Box<SiteSettings>>,
    },
}
/// A committed edit retains the logical history position assigned on first
/// execution. Undo/redo advance the revision (for cache invalidation) while
/// moving the history cursor back to an already assigned token.
#[derive(Clone, Debug)]
struct HistoryEntry {
    edit: Edit,
    token: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Delta {
    pub revision: u64,
    pub id: EntityId,
    pub entity: Option<Entity>,
    pub site_changed: bool,
}
#[derive(Clone, Debug)]
pub struct Project {
    file: ProjectFile,
    revision: u64,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
}
impl Project {
    pub fn new(crs: Crs, origin: Point2) -> Result<Self, ProjectError> {
        let file = ProjectFile {
            schema_version: SCHEMA_VERSION,
            units: Unit::Metre,
            crs,
            frame: LocalFrame { origin },
            next_id: 1,
            entities: BTreeMap::new(),
            site: None,
            records: vec![],
            vision: VisionLayout::default(),
            design_graph: design_graph::DesignGraph::default(),
            geometry_v2: None,
            composition_v1: None,
            asset_catalog_v1: None,
            detail_v1: None,
            living_v1: None,
        };
        Self::from_file(file)
    }
    fn from_file(mut file: ProjectFile) -> Result<Self, ProjectError> {
        if file.schema_version != SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedVersion(file.schema_version));
        }
        if !file.crs.valid()
            || !file.frame.origin.finite()
            || file.next_id == 0
            || file.entities.contains_key(&0)
            || file
                .entities
                .keys()
                .next_back()
                .is_some_and(|id| *id >= file.next_id)
        {
            return Err(ProjectError::InvalidMetadata);
        }
        file.validate_records()?;
        if !file.design_graph.valid_in(&file) {
            return Err(ProjectError::InvalidMetadata);
        }
        if let Some(mut canonical) = file.geometry_v2.take() {
            canonical.hydrate_validate(&file)?;
            file.geometry_v2 = Some(canonical);
        }
        if let Some(state) = &file.composition_v1 {
            state.validate_in(&file)?;
        }
        file.sync_schema();
        for e in file.entities.values() {
            e.shape.validate()?;
        }
        if let Some(site) = &file.site {
            site.validate(
                |id| file.entities.get(&id).map(|e| &e.shape),
                file.frame.origin,
            )
            .map_err(ProjectError::InvalidSite)?;
        }
        let project = Self {
            file,
            revision: 0,
            undo: vec![],
            redo: vec![],
        };
        if let Some(survey) = project.site().and_then(|s| s.survey.as_ref()) {
            survey
                .validate(&project)
                .map_err(ProjectError::InvalidSite)?;
        }
        Ok(project)
    }
    pub fn entities(&self) -> impl Iterator<Item = (EntityId, &Entity)> {
        self.file.entities.iter().map(|(&id, e)| (id, e))
    }
    pub fn shapes(&self) -> impl Iterator<Item = (EntityId, &Shape)> {
        self.entities().map(|(id, e)| (id, &e.shape))
    }
    pub fn get(&self, id: EntityId) -> Option<&Entity> {
        self.file.entities.get(&id)
    }
    pub fn frame(&self) -> LocalFrame {
        self.file.frame
    }
    pub fn crs(&self) -> &Crs {
        &self.file.crs
    }
    pub fn site(&self) -> Option<&SiteSettings> {
        self.file.site.as_ref()
    }
    pub fn site_snapshot(&self) -> Result<Option<SiteSnapshot>, ProjectError> {
        self.site()
            .map(|site| {
                site.snapshot(|id| self.get(id).map(|e| &e.shape), self.frame().origin)
                    .map_err(ProjectError::InvalidSite)
            })
            .transpose()
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Session-local logical history cursor. Capture this after a successful
    /// save to determine whether the user-visible project has since changed.
    /// New edits get fresh tokens; undo and redo recover existing tokens.
    /// Unlike revisions, these can move backward. They are not serialized:
    /// opening/replacing a document starts a new session at token zero.
    /// The monotonic entity ID allocator is intentionally not rolled back.
    pub fn history_token(&self) -> u64 {
        self.undo.last().map_or(0, |entry| entry.token)
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn to_json(&self) -> Result<String, ProjectError> {
        Ok(serde_json::to_string_pretty(&self.file)?)
    }
    pub fn from_json(s: &str) -> Result<Self, ProjectError> {
        #[derive(Deserialize)]
        struct Header {
            schema_version: u64,
        }
        let version = serde_json::from_str::<Header>(s)?.schema_version;
        if !(1..=u64::from(SCHEMA_VERSION)).contains(&version) {
            return Err(ProjectError::UnsupportedVersion(
                u32::try_from(version).unwrap_or(u32::MAX),
            ));
        }
        let mut file: ProjectFile = serde_json::from_str(s)?;
        if (file.schema_version >= GEOMETRY_SCHEMA) != file.geometry_v2.is_some()
            || (file.schema_version >= COMPOSITION_SCHEMA) != file.composition_v1.is_some()
            || (file.schema_version >= ASSET_CATALOG_SCHEMA) != file.asset_catalog_v1.is_some()
            || (file.schema_version >= DETAIL_SCHEMA) != file.detail_v1.is_some()
            || (file.schema_version == LIVING_SCHEMA) != file.living_v1.is_some()
        {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version == 1 && file.site.is_some() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version == 2 && file.site.as_ref().is_some_and(|s| s.graph.is_some()) {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 4 && file.site.as_ref().is_some_and(|s| s.import.is_some()) {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 5 && !file.records.is_empty() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 6 && file.needs_v6() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 7 && file.needs_v7() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 8 && file.needs_v8() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 9 && file.needs_v9() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 10 && file.needs_v10() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 11 && file.needs_v11() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 12 && !file.design_graph.is_empty() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 13 && file.needs_v13() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 14 && file.design_graph.needs_v14() {
            return Err(ProjectError::InvalidMetadata);
        }
        if file.schema_version < 15 && file.needs_v15() {
            return Err(ProjectError::InvalidMetadata);
        }
        file.schema_version = SCHEMA_VERSION;
        Self::from_file(file)
    }
    fn next_revision(&self) -> Result<u64, ProjectError> {
        self.revision
            .checked_add(1)
            .ok_or(ProjectError::RevisionExhausted)
    }
    fn apply_edit(&mut self, edit: &Edit, forward: bool, rev: u64) -> Delta {
        self.revision = rev;
        match edit {
            Edit::GeometryV2 { before, after, id } => {
                (if forward { after } else { before }).apply(&mut self.file);
                Delta {
                    revision: rev,
                    id: *id,
                    entity: self.get(*id).cloned(),
                    site_changed: true,
                }
            }
            Edit::LivingState { before, after } => {
                (if forward { after } else { before })
                    .apply(self.file.living_v1.as_mut().expect("living history state"));
                self.file.sync_schema();
                Delta {
                    revision: rev,
                    id: 0,
                    entity: None,
                    site_changed: false,
                }
            }
            Edit::DetailState { before, after } => {
                (if forward { after } else { before })
                    .apply(self.file.detail_v1.as_mut().expect("detail history state"));
                self.file.sync_schema();
                Delta {
                    revision: rev,
                    id: 0,
                    entity: None,
                    site_changed: false,
                }
            }
            Edit::AssetPackageState { before, after } => {
                (if forward { after } else { before }).apply(
                    self.file
                        .asset_catalog_v1
                        .as_mut()
                        .expect("package history state"),
                );
                self.file.sync_schema();
                Delta {
                    revision: rev,
                    id: 0,
                    entity: None,
                    site_changed: false,
                }
            }
            Edit::Batch(edits) => {
                let mut last = Delta {
                    revision: rev,
                    id: 0,
                    entity: None,
                    site_changed: false,
                };
                let order: Box<dyn Iterator<Item = &Edit>> = if forward {
                    Box::new(edits.iter())
                } else {
                    Box::new(edits.iter().rev())
                };
                for item in order {
                    let delta = self.apply_edit(item, forward, rev);
                    last.site_changed |= delta.site_changed;
                    if delta.id != 0 {
                        last.id = delta.id;
                        last.entity = delta.entity;
                    }
                }
                self.file.sync_schema();
                last
            }
            Edit::DesignGraph { before, after } => {
                (if forward { after } else { before }).apply(&mut self.file);
                Delta {
                    revision: rev,
                    id: 0,
                    entity: None,
                    site_changed: false,
                }
            }
            Edit::Frame { before, after } => {
                self.file.frame = if forward { *after } else { *before };
                Delta {
                    revision: rev,
                    id: 0,
                    entity: None,
                    site_changed: true,
                }
            }
            Edit::EntityRecord {
                geometry_id,
                geometry,
                record_id,
                item,
            } => {
                let entity = if forward {
                    self.file.entities.insert(*geometry_id, geometry.clone());
                    self.file.records.push((*record_id, item.as_ref().clone()));
                    Some(geometry.clone())
                } else {
                    self.file.records.pop();
                    self.file.entities.remove(geometry_id);
                    None
                };
                self.file.sync_schema();
                Delta {
                    revision: rev,
                    id: *geometry_id,
                    entity,
                    site_changed: false,
                }
            }
            Edit::Record(id, item) => {
                if forward {
                    self.file.records.push((*id, item.as_ref().clone()));
                } else {
                    self.file.records.pop();
                }
                self.file.sync_schema();
                Delta {
                    revision: rev,
                    id: *id,
                    entity: None,
                    site_changed: false,
                }
            }
            Edit::RecordRemove(id, item) => {
                let index = self.file.records.binary_search_by_key(id, |r| r.0);
                if forward {
                    self.file
                        .records
                        .remove(index.expect("valid record removal"));
                } else {
                    self.file.records.insert(
                        index.expect_err("valid record restore"),
                        (*id, item.as_ref().clone()),
                    );
                }
                self.file.sync_schema();
                Delta {
                    revision: rev,
                    id: *id,
                    entity: None,
                    site_changed: false,
                }
            }
            Edit::RecordReplace { id, before, after } => {
                let index = self
                    .file
                    .records
                    .binary_search_by_key(id, |r| r.0)
                    .expect("valid record history");
                self.file.records[index].1 = if forward {
                    after.as_ref().clone()
                } else {
                    before.as_ref().clone()
                };
                self.file.sync_schema();
                Delta {
                    revision: rev,
                    id: *id,
                    entity: None,
                    site_changed: false,
                }
            }
            Edit::Vision { before, after } => {
                self.file.vision = if forward {
                    after.as_ref().clone()
                } else {
                    before.as_ref().clone()
                };
                self.file.sync_schema();
                Delta {
                    revision: rev,
                    id: 0,
                    entity: None,
                    site_changed: false,
                }
            }
            Edit::Entity { id, before, after } => {
                let entity = if forward {
                    after.clone()
                } else {
                    before.clone()
                };
                if let Some(e) = &entity {
                    self.file.entities.insert(*id, e.clone());
                } else {
                    self.file.entities.remove(id);
                }
                Delta {
                    revision: rev,
                    id: *id,
                    entity,
                    site_changed: self.file.site.as_ref().is_some_and(|s| s.references(*id)),
                }
            }
            Edit::Site { before, after } => {
                self.file.site = if forward {
                    after.as_deref().cloned()
                } else {
                    before.as_deref().cloned()
                };
                Delta {
                    revision: rev,
                    id: 0,
                    entity: None,
                    site_changed: true,
                }
            }
        }
    }
    pub fn execute(&mut self, cmd: Command) -> Result<Delta, ProjectError> {
        self.guard_package_legacy_command(&cmd)?;
        self.guard_detail_legacy_command(&cmd)?;
        self.guard_living_legacy_command(&cmd)?;
        if let Command::Delete(id) = &cmd
            && self
                .file
                .composition_v1
                .as_ref()
                .is_some_and(|s| s.protects(*id, *id))
        {
            return Err(ProjectError::Composition(
                "Объект используется композициями; сначала устраните связь".into(),
            ));
        }
        if let Command::Replace { id, shape } = &cmd
            && self
                .file
                .composition_v1
                .as_ref()
                .is_some_and(|s| !s.guide_accepts(*id, shape))
        {
            return Err(ProjectError::Composition(
                "Направляющая композиции должна оставаться кривой".into(),
            ));
        }
        let detailed_source = match &cmd {
            Command::CreateDetailedPaving(d) => Some(d.source_surface),
            Command::CreateGroundCover(d) => Some(d.source_surface),
            _ => None,
        };
        if detailed_source.is_some_and(|id| {
            self.file
                .composition_v1
                .as_ref()
                .is_some_and(|s| s.domain(id))
                || self.composition_domain_ids().contains(&id)
        }) {
            return Err(ProjectError::Composition(
                "Нельзя детализировать исходную область композиции; выберите созданную зону".into(),
            ));
        }
        if self.file.geometry_v2.is_some() {
            match &cmd {
                Command::CreateConceptPath(_)
                | Command::CreateConceptSurface(_)
                | Command::CreateDetailedPaving(_)
                | Command::CreateGroundCover(_) => return self.execute_legacy_create_v2(cmd),
                Command::SetSite(site) if self.file.site.is_none() && site.is_some() => {
                    return self.execute_legacy_create_v2(cmd);
                }
                _ => self.guard_v2_legacy_command(&cmd)?,
            }
        }
        let rev = self.next_revision()?;
        let edit = match cmd {
            Command::Batch(commands) => {
                if commands.is_empty()
                    || commands.len() > 20_000
                    || commands.iter().any(|c| matches!(c, Command::Batch(_)))
                {
                    return Err(ProjectError::InvalidMetadata);
                }
                let mut staged = Self {
                    file: self.file.clone(),
                    revision: self.revision,
                    undo: vec![],
                    redo: vec![],
                };
                for command in commands {
                    staged.execute(command)?;
                }
                self.file.next_id = staged.file.next_id;
                Edit::Batch(staged.undo.into_iter().map(|entry| entry.edit).collect())
            }
            Command::Reframe(origin) => {
                if !origin.finite() || self.site().is_some() {
                    return Err(ProjectError::InvalidMetadata);
                }
                Edit::Frame {
                    before: self.file.frame,
                    after: LocalFrame { origin },
                }
            }
            Command::Append(item) => self.append_record(item)?,
            Command::ReplaceRecord { id, item } => self.replace_record(id, item)?,
            Command::SetVision(layout) => self.set_vision(*layout)?,
            Command::CreateConceptSurface(draft) => self.create_surface(draft)?,
            Command::CreateConceptPath(draft) => self.create_concept_path(draft)?,
            Command::CreateDetailedPaving(draft) => self.detail_surface(draft)?,
            Command::CreateGroundCover(draft) => self.create_ground_cover(draft)?,
            Command::Add(shape) => {
                shape.validate()?;
                let id = self.file.next_id;
                self.file.next_id = id.checked_add(1).ok_or(ProjectError::IdExhausted)?;
                Edit::Entity {
                    id,
                    before: None,
                    after: Some(Entity { shape }),
                }
            }
            Command::Replace { id, shape } => {
                shape.validate()?;
                let before = self.get(id).cloned().ok_or(ProjectError::Missing(id))?;
                Edit::Entity {
                    id,
                    before: Some(before),
                    after: Some(Entity { shape }),
                }
            }
            Command::Transform { id, transform } => {
                let before = self.get(id).cloned().ok_or(ProjectError::Missing(id))?;
                let shape = before.shape.transformed(transform)?;
                Edit::Entity {
                    id,
                    before: Some(before),
                    after: Some(Entity { shape }),
                }
            }
            Command::Delete(id) => {
                let before = self.get(id).cloned().ok_or(ProjectError::Missing(id))?;
                Edit::Entity {
                    id,
                    before: Some(before),
                    after: None,
                }
            }
            Command::SetSite(site) => {
                if let Some(s) = &site {
                    if self
                        .site()
                        .and_then(|s| s.survey.as_ref())
                        .is_some_and(|old| s.survey.as_ref() != Some(old))
                    {
                        return Err(ProjectError::InvalidMetadata);
                    }
                    if let Some(survey) = &s.survey {
                        survey.validate(self).map_err(ProjectError::InvalidSite)?;
                    }

                    s.validate(|id| self.get(id).map(|e| &e.shape), self.frame().origin)
                        .map_err(ProjectError::InvalidSite)?;
                }
                Edit::Site {
                    before: self.file.site.clone().map(Box::new),
                    after: site,
                }
            }
        };
        if let Edit::Entity { id, after, .. } = &edit
            && self
                .records()
                .iter()
                .any(|(_, item)| !item.accepts_geometry(*id, after.as_ref().map(|e| &e.shape)))
        {
            return Err(ProjectError::InvalidMetadata);
        }
        if let Edit::Entity { id, after, .. } = &edit
            && let Some(s) = &self.file.site
            && s.references(*id)
        {
            s.validate(
                |other| {
                    if other == *id {
                        after.as_ref().map(|e| &e.shape)
                    } else {
                        self.get(other).map(|e| &e.shape)
                    }
                },
                self.frame().origin,
            )
            .map_err(ProjectError::InvalidSite)?;
        }
        Ok(self.commit_edit(edit, rev))
    }
    fn commit_edit(&mut self, edit: Edit, rev: u64) -> Delta {
        let delta = self.apply_edit(&edit, true, rev);
        self.undo.push(HistoryEntry { edit, token: rev });
        self.redo.clear();
        delta
    }
    pub fn undo(&mut self) -> Result<Option<Delta>, ProjectError> {
        if self.undo.is_empty() {
            return Ok(None);
        }
        let rev = self.next_revision()?;
        let entry = self.undo.pop().unwrap();
        let delta = self.apply_edit(&entry.edit, false, rev);
        self.redo.push(entry);
        Ok(Some(delta))
    }
    pub fn redo(&mut self) -> Result<Option<Delta>, ProjectError> {
        if self.redo.is_empty() {
            return Ok(None);
        }
        let rev = self.next_revision()?;
        let entry = self.redo.pop().unwrap();
        let delta = self.apply_edit(&entry.edit, true, rev);
        self.undo.push(entry);
        Ok(Some(delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        Project::new(
            Crs::Projected {
                authority: "EPSG".into(),
                code: "32638".into(),
            },
            Point2::new(500_000.0, 6_000_000.0),
        )
        .unwrap()
    }
    fn point(x: f64) -> Shape {
        Shape::Point {
            at: Point2::new(x, 6_000_000.0),
        }
    }
    #[test]
    fn stable_ids_and_roundtrip() {
        let mut p = project();
        let a = p.execute(Command::Add(point(500_000.0))).unwrap().id;
        p.execute(Command::Transform {
            id: a,
            transform: Similarity2::translation(0.001, 2.0),
        })
        .unwrap();
        let moved = p.get(a).cloned();
        p.undo().unwrap();
        assert_ne!(p.get(a).cloned(), moved);
        p.redo().unwrap();
        assert_eq!(p.get(a).cloned(), moved);
        let mut q = Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(q.file, p.file);
        assert!(q.execute(Command::Add(point(500_010.0))).unwrap().id > a);
        assert!(p.revision() > 0);
    }
    #[test]
    fn history_invalid_edit_atomic() {
        let mut p = project();
        let a = p.execute(Command::Add(point(500_000.0))).unwrap().id;
        let rev = p.revision();
        assert!(
            p.execute(Command::Replace {
                id: a,
                shape: Shape::Point {
                    at: Point2::new(f64::NAN, 0.0)
                }
            })
            .is_err()
        );
        assert_eq!(p.revision(), rev);
        p.undo().unwrap();
        let b = p.execute(Command::Add(point(500_001.0))).unwrap().id;
        assert!(b > a);
        assert!(p.redo().unwrap().is_none());
    }
    #[test]
    fn history_cursor_tracks_saved_state_across_undo_redo_and_branches() {
        let mut p = project();
        assert_eq!(p.history_token(), 0);
        assert!(!p.can_undo() && !p.can_redo());
        assert!(p.undo().unwrap().is_none());
        assert!(p.redo().unwrap().is_none());
        let a = p.execute(Command::Add(point(500_000.))).unwrap().id;
        let saved = p.history_token();
        assert_ne!(saved, 0);
        assert!(p.can_undo() && !p.can_redo());
        let before_batch_revision = p.revision();
        p.execute(Command::Batch(vec![
            Command::Add(point(500_001.)),
            Command::Add(point(500_002.)),
        ]))
        .unwrap();
        let batch = p.history_token();
        assert_ne!(batch, saved);
        assert_eq!(p.revision(), before_batch_revision + 1);
        assert_eq!(p.entities().count(), 3);
        p.undo().unwrap();
        assert_eq!(p.history_token(), saved);
        assert_eq!(p.entities().count(), 1);
        assert!(p.can_undo() && p.can_redo());
        let after_undo_revision = p.revision();
        assert!(after_undo_revision > batch);
        // Failed staged batch must leave the current cursor and redo intact.
        assert!(
            p.execute(Command::Batch(vec![
                Command::Add(point(500_003.)),
                Command::Replace {
                    id: a,
                    shape: point(f64::NAN),
                },
            ]))
            .is_err()
        );
        assert_eq!(p.history_token(), saved);
        assert_eq!(p.revision(), after_undo_revision);
        assert!(p.can_redo());
        p.redo().unwrap();
        assert_eq!(p.history_token(), batch);
        assert_eq!(p.entities().count(), 3);
        p.undo().unwrap();
        p.undo().unwrap();
        assert_eq!(p.history_token(), 0);
        assert!(!p.can_undo() && p.can_redo());
        // The fresh branch cannot accidentally compare equal to a saved token
        // on the discarded branch, and allocated entity IDs stay monotonic.
        let b = p.execute(Command::Add(point(500_010.))).unwrap().id;
        assert!(b > a + 2);
        assert!(p.history_token() > batch);
        assert!(!p.can_redo());
        assert_eq!(p.clone().history_token(), p.history_token());
        let json = p.to_json().unwrap();
        let mut q = Project::from_json(&json).unwrap();
        assert_eq!(q.to_json().unwrap(), json);
        assert_eq!(q.history_token(), 0);
        assert!(!q.can_undo() && !q.can_redo());
        assert!(q.execute(Command::Add(point(500_020.))).unwrap().id > b);
    }
    #[test]
    fn reject_unknown_version() {
        let mut p: serde_json::Value = serde_json::from_str(&project().to_json().unwrap()).unwrap();
        p["schema_version"] = 99.into();
        assert!(matches!(
            Project::from_json(&p.to_string()),
            Err(ProjectError::UnsupportedVersion(99))
        ));
    }
}
