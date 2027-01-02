//! P3 composition recipes and immutable alternatives. GeometryV2 remains the
//! only spatial authority; staged proposals are private, one history operation.
use super::*;
use crate::geometry_v2::{
    self as gv, GeometryCommand, GeometryV2, MaterialRef, PathDraft, RegionDraft, RegionRole,
    SegmentAssignment,
};
use geometry::v2::{self as kernel, CurvePath, MultiRegion2, Region2};
use procedural::CancelToken;
pub use procedural::composition::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const MAX_COMPOSITIONS: usize = 64;
const MAX_VARIANTS: usize = 12;
const MAX_OWNERS: usize = 4096;
const MAX_SOURCES: usize = 256;
const MAX_OUTPUTS: usize = 128;
fn fail(msg: impl Into<String>) -> ProjectError {
    ProjectError::Composition(msg.into())
}
fn geom(err: kernel::V2Error) -> ProjectError {
    fail(err.to_string())
}
fn digest<T: Serialize>(value: &T) -> Result<String, ProjectError> {
    // Canonical project graph/source DTOs use sorted lists and maps. Hash the
    // exact serialized input rather than a transient memory representation.
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}
fn hash_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn multi(r: &Region2) -> MultiRegion2 {
    MultiRegion2 {
        regions: vec![r.clone()],
    }
}
fn next(counter: &mut u64) -> Result<u64, ProjectError> {
    let id = *counter;
    if id == 0 {
        return Err(ProjectError::IdExhausted);
    };
    *counter = id.checked_add(1).ok_or(ProjectError::IdExhausted)?;
    Ok(id)
}
fn checkpoint(cancel: &CancelToken) -> Result<(), ProjectError> {
    if cancel.cancelled() {
        Err(fail("Расчёт композиции отменён"))
    } else {
        Ok(())
    }
}
fn area_tol(area: f64) -> f64 {
    0.0001f64.max(area.abs() * 1e-6)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionMigrationReceipt {
    pub source_schema: u32,
    pub source_size_bytes: u64,
    pub source_sha256: String,
}
impl CompositionMigrationReceipt {
    fn valid(&self) -> bool {
        self.source_schema == GEOMETRY_SCHEMA
            && self.source_size_bytes > 0
            && hash_ok(&self.source_sha256)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionMigrationReport {
    pub from_schema: u32,
    pub to_schema: u32,
    pub preserved_paths: usize,
    pub preserved_regions: usize,
    pub preserved_records: usize,
    pub preserved_legacy_nodes: usize,
    pub preserved_legacy_edges: usize,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionRecipe {
    pub boundary: EntityId,
    pub guides: Vec<EntityId>,
    pub exclusions: Vec<EntityId>,
    pub anchors: Vec<Anchor>,
    pub graph: CompositionGraph,
    pub seed: u64,
    pub local_mask: Option<EntityId>,
}
impl CompositionRecipe {
    fn source_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        std::iter::once(self.boundary)
            .chain(self.guides.iter().copied())
            .chain(self.exclusions.iter().copied())
            .chain(self.local_mask)
    }
    fn normalize(&mut self) {
        self.guides.sort_unstable();
        self.exclusions.sort_unstable();
        self.anchors.sort_by_key(|a| a.id);
        self.graph.nodes.sort_by_key(|n| n.id);
        self.graph.edges.sort_by_key(|e| e.id);
    }
    fn validate(&self) -> Result<(), ProjectError> {
        self.graph.validate().map_err(|e| fail(e.to_string()))?;
        if self.boundary == 0
            || self.guides.len() > MAX_SOURCES
            || self.exclusions.len() > MAX_SOURCES
            || self.anchors.len() > MAX_SOURCES
            || self.guides.windows(2).any(|w| w[0] >= w[1])
            || self.exclusions.windows(2).any(|w| w[0] >= w[1])
            || self.exclusions.contains(&self.boundary)
            || self.anchors.windows(2).any(|w| w[0].id >= w[1].id)
            || self.anchors.iter().any(|a| a.id.0 == 0 || !a.at.finite())
            || self.source_ids().any(|id| id == 0)
        {
            return Err(fail(
                "Неверные или повторные исходные объекты/точки композиции",
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExpectedAuthor {
    Path {
        author: gv::PathAuthor,
        record: Artifact,
    },
    Region {
        author: gv::RegionAuthor,
        record: Artifact,
    },
}
impl ExpectedAuthor {
    fn from_file(file: &ProjectFile, id: EntityId) -> Result<Self, ProjectError> {
        let g = file
            .geometry_v2
            .as_ref()
            .ok_or_else(|| fail("Нет Geometry 2.0"))?;
        let record = file.record(id).cloned().ok_or(ProjectError::Missing(id))?;
        if let Some(p) = g.paths.get(&id) {
            return Ok(Self::Path {
                author: p.clone(),
                record,
            });
        }
        if let Some(r) = g.regions.get(&id) {
            let mut author = r.clone();
            author.triangles.clear();
            author.area_m2 = 0.;
            return Ok(Self::Region { author, record });
        }
        Err(ProjectError::Missing(id))
    }
    fn geometry_id(&self) -> EntityId {
        match self {
            Self::Path { author, .. } => author.axis_id,
            Self::Region { author, .. } => author.boundary_id,
        }
    }
    fn object_id(&self) -> EntityId {
        match self {
            Self::Path { author, .. } => author.object_id,
            Self::Region { author, .. } => author.object_id,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputOwnership {
    pub key: OutputKey,
    pub object_id: EntityId,
    pub active: bool,
    pub pinned: bool,
    pub expected: ExpectedAuthor,
    pub expected_digest: String,
    pub source_digest: String,
    pub input_digest: String,
    /// Stable authored domain and local-mask identities used for this output.
    pub domain_ids: Vec<EntityId>,
    pub algorithm_version: u32,
    /// Re-created semantic keys receive new entity IDs; retired IDs never re-enter allocation.
    pub previous_owner: Option<EntityId>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantSnapshot {
    pub id: VariantId,
    pub label: String,
    pub recipe: CompositionRecipe,
    pub source_digest: String,
    pub input_digest: String,
    pub result_digest: String,
    pub result: EvaluationResult,
    pub input: EvaluationInput,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionRecord {
    pub id: CompositionId,
    pub label: String,
    pub recipe: CompositionRecipe,
    pub variants: Vec<VariantSnapshot>,
    pub active_variant: Option<VariantId>,
    pub ownership: Vec<OutputOwnership>,
    pub next_node: u64,
    pub next_edge: u64,
    pub next_anchor: u64,
}
impl CompositionRecord {
    fn new(
        id: CompositionId,
        label: String,
        recipe: CompositionRecipe,
    ) -> Result<Self, ProjectError> {
        let mut r = Self {
            id,
            label,
            recipe,
            variants: vec![],
            active_variant: None,
            ownership: vec![],
            next_node: 1,
            next_edge: 1,
            next_anchor: 1,
        };
        r.update_highwater()?;
        Ok(r)
    }
    fn update_highwater(&mut self) -> Result<(), ProjectError> {
        for v in self.recipe.graph.nodes.iter().map(|n| n.id.0) {
            self.next_node = self
                .next_node
                .max(v.checked_add(1).ok_or(ProjectError::IdExhausted)?)
        }
        for v in self.recipe.graph.edges.iter().map(|e| e.id.0) {
            self.next_edge = self
                .next_edge
                .max(v.checked_add(1).ok_or(ProjectError::IdExhausted)?)
        }
        for v in self.recipe.anchors.iter().map(|a| a.id.0) {
            self.next_anchor = self
                .next_anchor
                .max(v.checked_add(1).ok_or(ProjectError::IdExhausted)?)
        }
        Ok(())
    }
    fn replace_recipe(&mut self, recipe: CompositionRecipe) -> Result<(), ProjectError> {
        if recipe.graph.nodes.iter().any(|n| {
            n.id.0 < self.next_node && !self.recipe.graph.nodes.iter().any(|old| old.id == n.id)
        }) || recipe.graph.edges.iter().any(|n| {
            n.id.0 < self.next_edge && !self.recipe.graph.edges.iter().any(|old| old.id == n.id)
        }) || recipe.anchors.iter().any(|n| {
            n.id.0 < self.next_anchor && !self.recipe.anchors.iter().any(|old| old.id == n.id)
        }) {
            return Err(fail(
                "Нельзя повторно использовать выведенный из обращения ID графа/точки",
            ));
        }
        self.recipe = recipe;
        self.update_highwater()
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionStateV1 {
    pub next_id: u64,
    pub next_variant_id: u64,
    pub compositions: Vec<CompositionRecord>,
    pub migration_receipt: Option<CompositionMigrationReceipt>,
}
impl Default for CompositionStateV1 {
    fn default() -> Self {
        Self {
            next_id: 1,
            next_variant_id: 1,
            compositions: vec![],
            migration_receipt: None,
        }
    }
}
impl CompositionStateV1 {
    pub fn get(&self, id: CompositionId) -> Option<&CompositionRecord> {
        self.compositions.iter().find(|r| r.id == id)
    }
    fn get_mut(&mut self, id: CompositionId) -> Result<&mut CompositionRecord, ProjectError> {
        self.compositions
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| fail("Композиция не найдена"))
    }
    pub(super) fn merge_highwater(&mut self, other: &Self) {
        self.next_id = self.next_id.max(other.next_id);
        self.next_variant_id = self.next_variant_id.max(other.next_variant_id);
        for r in &mut self.compositions {
            if let Some(a) = other.get(r.id) {
                r.next_node = r.next_node.max(a.next_node);
                r.next_edge = r.next_edge.max(a.next_edge);
                r.next_anchor = r.next_anchor.max(a.next_anchor);
            }
        }
    }
    pub(super) fn domain(&self, id: EntityId) -> bool {
        self.compositions.iter().any(|r| {
            r.recipe.boundary == id
                || r.recipe.local_mask == Some(id)
                || r.ownership
                    .iter()
                    .any(|o| o.active && o.domain_ids.contains(&id))
        })
    }
    pub(super) fn guide_accepts(&self, id: EntityId, shape: &Shape) -> bool {
        !self
            .compositions
            .iter()
            .any(|r| r.recipe.guides.contains(&id))
            || matches!(shape, Shape::Polyline { .. })
    }
    pub(super) fn protects(&self, id: EntityId, shape: EntityId) -> bool {
        self.compositions.iter().any(|r| {
            r.recipe.source_ids().any(|i| i == id || i == shape)
                || r.ownership.iter().any(|o| {
                    o.active
                        && (o.object_id == id
                            || o.expected.geometry_id() == shape
                            || o.domain_ids.contains(&id)
                            || o.domain_ids.contains(&shape))
                })
        })
    }
    pub(super) fn validate_in(&self, file: &ProjectFile) -> Result<(), ProjectError> {
        let g = file
            .geometry_v2
            .as_ref()
            .ok_or_else(|| fail("Композиции требуют Geometry 2.0"))?;
        if self.next_id == 0
            || self.next_variant_id == 0
            || self.compositions.len() > MAX_COMPOSITIONS
            || self.migration_receipt.as_ref().is_some_and(|r| !r.valid())
        {
            return Err(fail("Неверная квитанция или счетчики композиции"));
        }
        let mut ids = BTreeSet::new();
        let mut vids = BTreeSet::new();
        let mut active = BTreeSet::new();
        let mut global_variant_bytes = 0usize;
        for r in &self.compositions {
            if r.id.0 == 0
                || r.id.0 >= self.next_id
                || !ids.insert(r.id)
                || r.label.trim().is_empty()
                || r.label.len() > 1024
                || r.variants.len() > MAX_VARIANTS
                || r.ownership.len() > MAX_OWNERS
                || r.next_node == 0
                || r.next_edge == 0
                || r.next_anchor == 0
            {
                return Err(fail("Неверная запись композиции"));
            }
            r.recipe.validate()?;
            if r.recipe.graph.nodes.iter().any(|n| n.id.0 >= r.next_node)
                || r.recipe.graph.edges.iter().any(|n| n.id.0 >= r.next_edge)
                || r.recipe.anchors.iter().any(|n| n.id.0 >= r.next_anchor)
            {
                return Err(fail("Счётчики графа ниже активного ID"));
            }
            resolve_recipe(file, &r.recipe)?;
            let mut keys = BTreeSet::new();
            for o in &r.ownership {
                if o.key.composition != r.id
                    || o.object_id == 0
                    || o.object_id >= file.next_id
                    || o.expected.object_id() != o.object_id
                    || !hash_ok(&o.expected_digest)
                    || digest(&o.expected)? != o.expected_digest
                    || !hash_ok(&o.source_digest)
                    || !hash_ok(&o.input_digest)
                    || o.algorithm_version == 0
                    || o.domain_ids.is_empty()
                    || o.domain_ids.len() > 2
                    || o.domain_ids.windows(2).any(|ids| ids[0] >= ids[1])
                    || !o.domain_ids.contains(&o.key.source.0)
                    || o.domain_ids
                        .iter()
                        .any(|id| *id == 0 || *id >= file.next_id)
                    || o.previous_owner
                        .is_some_and(|v| v == 0 || v >= file.next_id || v == o.object_id)
                {
                    return Err(fail("Неверный паспорт результата композиции"));
                }
                if r.variants.iter().any(|v| {
                    v.input_digest == o.input_digest && v.source_digest == o.source_digest && {
                        let ids = std::iter::once(v.recipe.boundary)
                            .chain(v.recipe.local_mask)
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>();
                        ids != o.domain_ids
                    }
                }) {
                    return Err(fail(
                        "Область паспорта не соответствует сохранённому варианту",
                    ));
                }
                if o.active && o.domain_ids.iter().any(|id| !valid_domain(file, *id)) {
                    return Err(fail("Исходная область активного результата отсутствует"));
                }
                if o.active
                    && (!keys.insert(o.key.clone())
                        || !active.insert(o.object_id)
                        || (!g.paths.contains_key(&o.object_id)
                            && !g.regions.contains_key(&o.object_id))
                        || ExpectedAuthor::from_file(file, o.object_id)?.geometry_id()
                            != o.expected.geometry_id())
                {
                    return Err(fail("Неверная активная связь результата композиции"));
                }
            }
            if r.active_variant
                .is_some_and(|id| !r.variants.iter().any(|v| v.id == id))
            {
                return Err(fail("Активный вариант отсутствует"));
            }
            let mut variant_bytes = 0usize;
            for v in &r.variants {
                let bytes = serde_json::to_vec(v)?.len();
                variant_bytes = variant_bytes.saturating_add(bytes);
                global_variant_bytes = global_variant_bytes.saturating_add(bytes);
                if global_variant_bytes > 64 * 1024 * 1024 {
                    return Err(fail("Превышен общий бюджет сохранённых вариантов"));
                }
                if variant_bytes > 32 * 1024 * 1024 {
                    return Err(fail("Превышен бюджет сохранённых вариантов композиции"));
                }
                if v.id.0 == 0
                    || v.id.0 >= self.next_variant_id
                    || !vids.insert(v.id)
                    || v.label.trim().is_empty()
                    || v.label.len() > 1024
                    || !hash_ok(&v.input_digest)
                    || !hash_ok(&v.source_digest)
                    || !hash_ok(&v.result_digest)
                    || digest(&v.result)? != v.result_digest
                    || resolved_input_digest(&v.input, &v.recipe)? != v.input_digest
                    || source_digest(&v.input, &v.recipe)? != v.source_digest
                    || v.input.composition != r.id
                    || v.recipe.graph != v.input.graph
                    || v.recipe.seed != v.input.seed
                    || v.recipe.anchors != v.input.anchors
                    || v.recipe.boundary != v.input.boundary_owner.0
                {
                    return Err(fail("Повреждён неизменяемый вариант композиции"));
                }
                v.recipe.validate()?;
                validate_result_wire(r.id, &v.result)?;
            }
        }
        // Live cross-composition references would allow changes to an input
        // during regeneration. Only explicit independent authored sources.
        for r in &self.compositions {
            for id in r.recipe.source_ids() {
                if self.compositions.iter().any(|other| {
                    other
                        .ownership
                        .iter()
                        .any(|o| o.active && (o.object_id == id || o.expected.geometry_id() == id))
                }) {
                    return Err(fail(
                        "Результат композиции нельзя использовать живым источником другой композиции",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub enum CompositionCommand {
    Create {
        label: String,
        recipe: CompositionRecipe,
    },
    Replace {
        id: CompositionId,
        recipe: CompositionRecipe,
    },
    Pin {
        id: CompositionId,
        key: OutputKey,
        pinned: bool,
    },
    Detach {
        id: CompositionId,
        key: OutputKey,
    },
    RemoveVariant {
        id: CompositionId,
        variant: VariantId,
    },
}
/// Wall-clock measurements of the actual preparation path (not render FPS).
/// Ephemeral diagnostics: never part of the project/variant or its digest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct PreparationTimings {
    pub source_ms: f64,
    pub evaluate_ms: f64,
    pub validate_ms: f64,
    pub canonical_stage_ms: f64,
    pub ledger_ms: f64,
}
fn elapsed_ms(t: std::time::Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.
}
#[derive(Clone, Debug)]
pub struct PreparedComposition {
    base_revision: u64,
    base_digest: String,
    id: CompositionId,
    recipe: CompositionRecipe,
    source_digest: String,
    input_digest: String,
    result_digest: String,
    result: EvaluationResult,
    input: EvaluationInput,
    preview: Project,
    owners: Vec<(OutputKey, EntityId)>,
    timings: PreparationTimings,
}
impl PreparedComposition {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn composition_id(&self) -> CompositionId {
        self.id
    }
    pub fn input_digest(&self) -> &str {
        &self.input_digest
    }
    pub fn result_digest(&self) -> &str {
        &self.result_digest
    }
    pub fn source_digest(&self) -> &str {
        &self.source_digest
    }
    pub fn result(&self) -> &EvaluationResult {
        &self.result
    }
    pub fn input(&self) -> &EvaluationInput {
        &self.input
    }
    pub fn preview_project(&self) -> &Project {
        &self.preview
    }
    pub fn timings(&self) -> PreparationTimings {
        self.timings
    }
    pub fn owners(&self) -> &[(OutputKey, EntityId)] {
        &self.owners
    }
}

impl Project {
    pub fn new_v3(crs: Crs, origin: Point2) -> Result<Self, ProjectError> {
        let mut p = Self::new_v2(crs, origin)?;
        p.file.composition_v1 = Some(CompositionStateV1::default());
        p.file.sync_schema();
        Ok(p)
    }
    pub fn composition_domain_ids(&self) -> BTreeSet<EntityId> {
        self.composition_view()
            .into_iter()
            .flat_map(|s| &s.compositions)
            .flat_map(|r| &r.ownership)
            .filter(|o| {
                o.active
                    || self.geometry_v2_view().is_some_and(|g| {
                        g.paths.contains_key(&o.object_id) || g.regions.contains_key(&o.object_id)
                    })
            })
            .flat_map(|o| o.domain_ids.iter().copied())
            .filter(|id| valid_domain(&self.file, *id))
            .collect()
    }
    pub fn composition_view(&self) -> Option<&CompositionStateV1> {
        self.file.composition_v1.as_ref()
    }
    pub fn migrate_composition_copy_with_receipt(
        &self,
        receipt: CompositionMigrationReceipt,
    ) -> Result<(Project, CompositionMigrationReport), ProjectError> {
        if self.schema_version() != GEOMETRY_SCHEMA
            || self.file.composition_v1.is_some()
            || !receipt.valid()
        {
            return Err(fail(
                "Переход P3 требует исходную копию Geometry 2.0 (формат 16) и точную квитанцию",
            ));
        }
        let mut copy = self.composition_worker_snapshot();
        copy.revision = 0;
        copy.file.composition_v1 = Some(CompositionStateV1 {
            migration_receipt: Some(receipt),
            ..Default::default()
        });
        copy.file.sync_schema();
        let g = copy.geometry_v2_view().unwrap();
        let old = copy.design_graph();
        let rep=CompositionMigrationReport{from_schema:GEOMETRY_SCHEMA,to_schema:COMPOSITION_SCHEMA,preserved_paths:g.paths.len(),preserved_regions:g.regions.len(),preserved_records:copy.records().len(),preserved_legacy_nodes:old.nodes.len(),preserved_legacy_edges:old.nodes.iter().map(|n|n.inputs.iter().flatten().count()).sum(),warnings:vec!["Старый граф сохранён без изменения; создайте новую композицию на авторской области".into()]};
        copy.file
            .composition_v1
            .as_ref()
            .unwrap()
            .validate_in(&copy.file)?;
        Ok((copy, rep))
    }
    pub fn composition_worker_snapshot(&self) -> Project {
        Project {
            file: self.file.clone(),
            revision: self.revision,
            undo: vec![],
            redo: vec![],
        }
    }
    fn compose_state(&self) -> Result<&CompositionStateV1, ProjectError> {
        self.composition_view()
            .ok_or_else(|| fail("Создайте отдельную копию проекта в формате 17"))
    }
    pub fn composition_output_protected(&self, id: CompositionId, key: &OutputKey) -> bool {
        self.compose_state()
            .ok()
            .and_then(|s| s.get(id))
            .and_then(|r| r.ownership.iter().find(|o| o.active && &o.key == key))
            .is_some_and(|o| protected_author(&self.file, o))
    }
    pub fn edit_composition(
        &mut self,
        expected_revision: u64,
        cmd: CompositionCommand,
    ) -> Result<Delta, ProjectError> {
        self.check_composition_revision(expected_revision)?;
        let mut f = self.file.clone();
        let id = edit_state(&mut f, cmd)?;
        f.composition_v1.as_ref().unwrap().validate_in(&f)?;
        let mut delta = self.commit_staged_geometry(f, 0)?;
        delta.id = id.0; // composition ID, not native entity; never return unrelated shape
        Ok(delta)
    }
    fn check_composition_revision(&self, r: u64) -> Result<(), ProjectError> {
        self.compose_state()?;
        if self.revision() != r {
            Err(fail("Проект изменился; обновите предпросмотр"))
        } else {
            Ok(())
        }
    }
    pub fn composition_evaluation_input(
        &self,
        id: CompositionId,
        seed: u64,
    ) -> Result<EvaluationInput, ProjectError> {
        let rec = self
            .compose_state()?
            .get(id)
            .ok_or_else(|| fail("Композиция не найдена"))?;
        Ok(build_input(&self.file, rec, seed)?.0)
    }
    pub fn prepare_composition(
        &self,
        id: CompositionId,
        seed: u64,
        cancel: &CancelToken,
        limits: EvaluationLimits,
    ) -> Result<PreparedComposition, ProjectError> {
        let rec = self
            .compose_state()?
            .get(id)
            .ok_or_else(|| fail("Композиция не найдена"))?;
        let mut recipe = rec.recipe.clone();
        recipe.seed = seed;
        self.prepare_composition_draft(Some(id), rec.label.clone(), recipe, cancel, limits)
    }
    pub fn prepare_composition_draft(
        &self,
        id: Option<CompositionId>,
        label: String,
        recipe: CompositionRecipe,
        cancel: &CancelToken,
        limits: EvaluationLimits,
    ) -> Result<PreparedComposition, ProjectError> {
        let start = std::time::Instant::now();
        checkpoint(cancel)?;
        self.compose_state()?;
        let mut file = self.file.clone();
        let id = if let Some(id) = id {
            edit_state(&mut file, CompositionCommand::Replace { id, recipe })?
        } else {
            edit_state(&mut file, CompositionCommand::Create { label, recipe })?
        };
        let rec = file
            .composition_v1
            .as_ref()
            .unwrap()
            .get(id)
            .unwrap()
            .clone();
        let (input, reusable) = build_input(&file, &rec, rec.recipe.seed)?;
        checkpoint(cancel)?;
        let source_ms = elapsed_ms(start);
        let evaluate_start = std::time::Instant::now();
        let result = procedural::composition::evaluate(&input, cancel, limits)
            .map_err(|e| fail(e.to_string()))?;
        checkpoint(cancel)?;
        let evaluate_ms = elapsed_ms(evaluate_start);
        let mut prepared = self.stage_composition(file, rec, input, reusable, result, cancel)?;
        prepared.timings.source_ms = source_ms;
        prepared.timings.evaluate_ms = evaluate_ms;
        Ok(prepared)
    }
    pub fn prepare_saved_variant(
        &self,
        id: CompositionId,
        variant: VariantId,
        cancel: &CancelToken,
        _limits: EvaluationLimits,
    ) -> Result<PreparedComposition, ProjectError> {
        let start = std::time::Instant::now();
        checkpoint(cancel)?;
        let rec = self
            .compose_state()?
            .get(id)
            .ok_or_else(|| fail("Композиция не найдена"))?;
        let saved = rec
            .variants
            .iter()
            .find(|v| v.id == variant)
            .cloned()
            .ok_or_else(|| fail("Вариант не найден"))?;
        if saved.result.algorithm_version != ALGORITHM_VERSION {
            return Err(fail(
                "Сохранённая версия алгоритма доступна для чтения, но не для применения",
            ));
        }
        let mut file = self.file.clone();
        // Exact historical recipe is already reserved by a frozen variant.
        // Restore its identities rather than treating them as new node IDs.
        resolve_recipe(&file, &saved.recipe)?;
        let staged = file.composition_v1.as_mut().unwrap().get_mut(id)?;
        staged.recipe = saved.recipe.clone();
        staged.update_highwater()?;
        let rec = file
            .composition_v1
            .as_ref()
            .unwrap()
            .get(id)
            .unwrap()
            .clone();
        let (input, reusable) = build_input(&file, &rec, rec.recipe.seed)?;
        if resolved_input_digest(&input, &rec.recipe)? != saved.input_digest
            || source_digest(&input, &rec.recipe)? != saved.source_digest
        {
            return Err(fail(
                "Исходные данные варианта изменились. Рассчитайте новый вариант",
            ));
        }
        let source_ms = elapsed_ms(start);
        let mut prepared =
            self.stage_composition(file, rec, input, reusable, saved.result, cancel)?;
        prepared.timings.source_ms = source_ms;
        Ok(prepared)
    }
    fn stage_composition(
        &self,
        mut file: ProjectFile,
        rec: CompositionRecord,
        input: EvaluationInput,
        reusable: BTreeSet<EntityId>,
        mut result: EvaluationResult,
        cancel: &CancelToken,
    ) -> Result<PreparedComposition, ProjectError> {
        let validation_start = std::time::Instant::now();
        fork_protected_keys(&rec, &reusable, &mut result);
        validate_result_wire(rec.id, &result)?;
        validate_result_geometry(&input, &result, cancel)?;
        checkpoint(cancel)?;
        let input_digest = resolved_input_digest(&input, &rec.recipe)?;
        let source_digest = source_digest(&input, &rec.recipe)?;
        let result_digest = digest(&result)?;
        let validate_ms = elapsed_ms(validation_start);
        let stage_start = std::time::Instant::now();
        let owners = stage_outputs(
            &mut file,
            &rec,
            &reusable,
            &input,
            &result,
            (&source_digest, &input_digest),
            cancel,
        )?;
        let canonical_stage_ms = elapsed_ms(stage_start);
        let ledger_start = std::time::Instant::now();
        checkpoint(cancel)?;
        file.composition_v1.as_ref().unwrap().validate_in(&file)?;
        checkpoint(cancel)?;
        let base_digest = digest(&self.file)?;
        checkpoint(cancel)?;
        let ledger_ms = elapsed_ms(ledger_start);
        Ok(PreparedComposition {
            base_revision: self.revision(),
            base_digest,
            id: rec.id,
            recipe: rec.recipe,
            source_digest,
            input_digest,
            result_digest,
            result,
            input,
            preview: Project {
                file,
                revision: self.revision,
                undo: vec![],
                redo: vec![],
            },
            owners,
            timings: PreparationTimings {
                source_ms: 0.,
                evaluate_ms: 0.,
                validate_ms,
                canonical_stage_ms,
                ledger_ms,
            },
        })
    }
    fn check_prepared(
        &self,
        expected_revision: u64,
        p: &PreparedComposition,
    ) -> Result<(), ProjectError> {
        self.check_composition_revision(expected_revision)?;
        if p.base_revision != expected_revision || p.base_digest != digest(&self.file)? {
            return Err(fail("Предпросмотр устарел; рассчитайте снова"));
        }
        Ok(())
    }
    pub fn apply_composition(
        &mut self,
        expected_revision: u64,
        prepared: PreparedComposition,
        label: String,
    ) -> Result<Delta, ProjectError> {
        self.apply_composition_variants(expected_revision, prepared, label, vec![])
    }
    pub fn apply_composition_variants(
        &mut self,
        expected_revision: u64,
        prepared: PreparedComposition,
        label: String,
        alternatives: Vec<(String, PreparedComposition)>,
    ) -> Result<Delta, ProjectError> {
        self.check_prepared(expected_revision, &prepared)?;
        if alternatives.len() > MAX_VARIANTS - 1 {
            return Err(fail("Слишком много вариантов"));
        }
        for (_, p) in &alternatives {
            self.check_prepared(expected_revision, p)?;
            if p.id != prepared.id || p.source_digest != prepared.source_digest {
                return Err(fail(
                    "Сравнивайте варианты одной композиции и одних исходных данных",
                ));
            }
        }
        let selected = prepared.owners.first().map(|(_, id)| *id).unwrap_or(0);
        let mut f = prepared.preview.file.clone();
        let state = f.composition_v1.as_mut().unwrap();
        let chosen = add_variant(state, &prepared, label)?;
        for (label, p) in alternatives {
            add_variant(state, &p, label)?;
        }
        state.get_mut(prepared.id)?.active_variant = Some(chosen);
        f.composition_v1.as_ref().unwrap().validate_in(&f)?;
        self.commit_staged_geometry(f, selected)
    }
    pub fn save_composition_variant(
        &mut self,
        expected_revision: u64,
        prepared: PreparedComposition,
        label: String,
    ) -> Result<Delta, ProjectError> {
        self.check_prepared(expected_revision, &prepared)?;
        let mut file = self.file.clone();
        let state = prepared.preview.compose_state()?.get(prepared.id).unwrap();
        let recipe = prepared.recipe.clone();
        if self.compose_state()?.get(prepared.id).is_some() {
            edit_state(
                &mut file,
                CompositionCommand::Replace {
                    id: prepared.id,
                    recipe,
                },
            )?;
        } else {
            let created = edit_state(
                &mut file,
                CompositionCommand::Create {
                    label: state.label.clone(),
                    recipe,
                },
            )?;
            if created != prepared.id {
                return Err(fail("Предпросмотр устарел"));
            }
        }
        add_variant(file.composition_v1.as_mut().unwrap(), &prepared, label)?;
        file.composition_v1.as_ref().unwrap().validate_in(&file)?;
        self.commit_staged_geometry(file, 0)
    }
}

fn add_variant(
    state: &mut CompositionStateV1,
    p: &PreparedComposition,
    label: String,
) -> Result<VariantId, ProjectError> {
    if label.trim().is_empty() || label.len() > 1024 {
        return Err(fail("Введите имя варианта"));
    }
    if let Some(v) = state.get(p.id).and_then(|r| {
        r.variants.iter().find(|v| {
            v.label == label
                && v.input_digest == p.input_digest
                && v.result_digest == p.result_digest
        })
    }) {
        return Ok(v.id);
    }
    if state.get(p.id).unwrap().variants.len() >= MAX_VARIANTS {
        return Err(fail(
            "Достигнут предел сохранённых вариантов; удалите неактивный вариант",
        ));
    }
    let id = VariantId(next(&mut state.next_variant_id)?);
    state.get_mut(p.id)?.variants.push(VariantSnapshot {
        id,
        label,
        recipe: p.recipe.clone(),
        source_digest: p.source_digest.clone(),
        input_digest: p.input_digest.clone(),
        result_digest: p.result_digest.clone(),
        result: p.result.clone(),
        input: p.input.clone(),
    });
    Ok(id)
}

fn edit_state(
    file: &mut ProjectFile,
    cmd: CompositionCommand,
) -> Result<CompositionId, ProjectError> {
    let mut s = file
        .composition_v1
        .take()
        .ok_or_else(|| fail("Создайте копию проекта P3"))?;
    let id = match cmd {
        CompositionCommand::Create { label, mut recipe } => {
            normalize_recipe(file, &mut recipe)?;
            if label.trim().is_empty()
                || label.len() > 1024
                || s.compositions.len() >= MAX_COMPOSITIONS
            {
                return Err(fail("Неверное имя или число композиций"));
            }
            let id = CompositionId(next(&mut s.next_id)?);
            s.compositions
                .push(CompositionRecord::new(id, label, recipe)?);
            id
        }
        CompositionCommand::Replace { id, mut recipe } => {
            normalize_recipe(file, &mut recipe)?;
            s.get_mut(id)?.replace_recipe(recipe)?;
            id
        }
        CompositionCommand::Pin { id, key, pinned } => {
            let o = s
                .get_mut(id)?
                .ownership
                .iter_mut()
                .find(|o| o.active && o.key == key)
                .ok_or_else(|| fail("Результат отсутствует"))?;
            o.pinned = pinned;
            id
        }
        CompositionCommand::Detach { id, key } => {
            let o = s
                .get_mut(id)?
                .ownership
                .iter_mut()
                .find(|o| o.active && o.key == key)
                .ok_or_else(|| fail("Результат отсутствует"))?;
            o.active = false;
            o.pinned = false;
            id
        }
        CompositionCommand::RemoveVariant { id, variant } => {
            let r = s.get_mut(id)?;
            if r.active_variant == Some(variant) {
                return Err(fail("Нельзя удалить активный вариант"));
            }
            let old = r.variants.len();
            r.variants.retain(|v| v.id != variant);
            if old == r.variants.len() {
                return Err(fail("Вариант отсутствует"));
            }
            id
        }
    };
    file.composition_v1 = Some(s);
    Ok(id)
}

fn normalize_recipe(file: &ProjectFile, r: &mut CompositionRecipe) -> Result<(), ProjectError> {
    let g = file
        .geometry_v2
        .as_ref()
        .ok_or_else(|| fail("Нет Geometry 2.0"))?;
    r.boundary = g
        .region(r.boundary)
        .ok_or_else(|| fail("Выберите авторскую область"))?
        .object_id;
    for i in &mut r.exclusions {
        *i = g
            .region(*i)
            .ok_or_else(|| fail("Исключение должно быть авторской областью"))?
            .object_id;
    }
    if let Some(id) = r.local_mask {
        r.local_mask = Some(
            g.region(id)
                .ok_or_else(|| fail("Локальная маска должна быть авторской областью"))?
                .object_id,
        )
    }
    for id in &mut r.guides {
        if let Some(path) = g.path(*id) {
            *id = path.object_id;
        }
    }
    r.normalize();
    r.validate()?;
    resolve_recipe(file, r)
}
fn valid_domain(file: &ProjectFile, id: EntityId) -> bool {
    let Some(g) = file.geometry_v2.as_ref() else {
        return false;
    };
    let Some(domain) = g.regions.get(&id) else {
        return false;
    };
    matches!(domain.role, RegionRole::Surface | RegionRole::SiteBoundary)
        && !file.records.iter().any(|(_, a)| match a {
            Artifact::Paving { paving } => {
                paving.source_surface == id || domain.aliases.contains(&paving.source_surface)
            }
            Artifact::GroundCover { cover } => {
                cover.source_surface == id || domain.aliases.contains(&cover.source_surface)
            }
            _ => false,
        })
}
fn resolve_recipe(file: &ProjectFile, r: &CompositionRecipe) -> Result<(), ProjectError> {
    let g = file
        .geometry_v2
        .as_ref()
        .ok_or_else(|| fail("Нет Geometry 2.0"))?;
    if !valid_domain(file, r.boundary)
        || r.exclusions.iter().any(|i| !g.regions.contains_key(i))
        || r.local_mask.is_some_and(|i| !valid_domain(file, i))
    {
        return Err(fail("Исходная область композиции отсутствует"));
    }
    if r.guides.iter().any(|i| {
        !g.paths.contains_key(i)
            && !matches!(
                file.entities.get(i).map(|e| &e.shape),
                Some(Shape::Polyline { .. })
            )
    }) {
        return Err(fail("Направляющая отсутствует или не является кривой"));
    }
    Ok(())
}

fn path_region(p: &gv::PathAuthor) -> Result<MultiRegion2, ProjectError> {
    Ok(
        kernel::path_footprint(&p.curve, &p.width, &GeometryV2::policy())
            .map_err(geom)?
            .regions,
    )
}
fn author_region(g: &GeometryV2, id: EntityId) -> Result<MultiRegion2, ProjectError> {
    if let Some(p) = g.paths.get(&id) {
        path_region(p)
    } else if let Some(r) = g.regions.get(&id) {
        Ok(multi(&r.region))
    } else {
        Err(ProjectError::Missing(id))
    }
}
fn protected_author(file: &ProjectFile, o: &OutputOwnership) -> bool {
    if o.pinned
        || ExpectedAuthor::from_file(file, o.object_id)
            .and_then(|a| digest(&a))
            .ok()
            .as_deref()
            != Some(&o.expected_digest)
    {
        return true;
    }
    let id = o.object_id;
    let shape = o.expected.geometry_id();
    let linked = |v| v == id || v == shape;
    let Some(g) = file.geometry_v2.as_ref() else {
        return true;
    };
    if g.site_region == Some(id)
        || g.exclusions.contains(&id)
        || file
            .site
            .as_ref()
            .is_some_and(|s| s.references(id) || s.references(shape))
        || g.regions.get(&id).is_some_and(|r| !r.aliases.is_empty())
        || file.composition_v1.as_ref().is_some_and(|s| {
            s.compositions
                .iter()
                .any(|r| r.recipe.source_ids().any(linked))
        })
    {
        return true;
    }
    use crate::design_graph::GraphNodeKind;
    if file.design_graph.nodes.iter().any(|n| match &n.kind {
        GraphNodeKind::Contour { surface: Some(i) } | GraphNodeKind::Axis { path: Some(i) } => {
            linked(*i)
        }
        _ => false,
    }) || file.design_graph.generated.iter().any(|r| {
        linked(r.key.surface)
            || linked(r.object_id)
            || linked(r.binding_id)
            || r.concept_id.is_some_and(linked)
            || r.boundary_id.is_some_and(linked)
            || r.expected.iter().any(|(i, _)| linked(*i))
    }) {
        return true;
    }
    file.records.iter().any(|(other, item)| {
        *other != id
            && (!item.accepts_geometry(shape, None)
                || match item {
                    Artifact::Paving { paving } => linked(paving.source_surface),
                    Artifact::GroundCover { cover } => linked(cover.source_surface),
                    Artifact::ConceptAsset { asset } => asset.zone.is_some_and(linked),
                    Artifact::CatalogBinding { binding } => linked(binding.object_id),
                    _ => false,
                })
    })
}
pub(super) fn crown(at: Point2, diameter: f64) -> Result<MultiRegion2, ProjectError> {
    // Circumscribed 32-gon is conservative: the recorded circular crown lies
    // completely inside this polygon (not a fictitious survey boundary).
    let n = 32;
    let radius = diameter * 0.5 / (std::f64::consts::PI / n as f64).cos();
    let region = Region2 {
        outer: (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 + 0.5) / n as f64;
                Point2::new(at.x + radius * a.cos(), at.y + radius * a.sin())
            })
            .collect(),
        holes: vec![],
    }
    .canonicalized()
    .map_err(geom)?;
    Ok(multi(&region))
}
fn resolved_input_digest(
    i: &EvaluationInput,
    r: &CompositionRecipe,
) -> Result<String, ProjectError> {
    digest(&(i, r))
}
fn source_digest(i: &EvaluationInput, r: &CompositionRecipe) -> Result<String, ProjectError> {
    digest(&(
        r.boundary,
        r.local_mask,
        &r.exclusions,
        &r.guides,
        i.boundary_owner,
        &i.boundary,
        &i.exclusions,
        &i.guides,
        &i.anchors,
        &i.terrain,
    ))
}
fn bbox(r: &MultiRegion2) -> Option<(f64, f64, f64, f64)> {
    let mut p = r.regions.iter().flat_map(|r| r.outer.iter());
    let a = p.next()?;
    Some(p.fold((a.x, a.y, a.x, a.y), |(x, y, mx, my), p| {
        (x.min(p.x), y.min(p.y), mx.max(p.x), my.max(p.y))
    }))
}
pub(super) fn overlaps_bbox(a: &MultiRegion2, b: &MultiRegion2) -> bool {
    match (bbox(a), bbox(b)) {
        (Some((x, y, mx, my)), Some((u, v, mu, mv))) => x <= mu && u <= mx && y <= mv && v <= my,
        _ => false,
    }
}
pub(super) fn overlap_area(a: &MultiRegion2, b: &MultiRegion2) -> Result<f64, ProjectError> {
    if overlaps_bbox(a, b) {
        Ok(kernel::intersection(a, b).map_err(geom)?.area_m2())
    } else {
        Ok(0.)
    }
}
fn build_input(
    file: &ProjectFile,
    rec: &CompositionRecord,
    seed: u64,
) -> Result<(EvaluationInput, BTreeSet<EntityId>), ProjectError> {
    let r = &rec.recipe;
    resolve_recipe(file, r)?;
    r.validate()?;
    let g = file.geometry_v2.as_ref().unwrap();
    // Avoid any live generated source, including another composition. Using a
    // frozen variant as source is a later explicit import workflow.
    if file.composition_v1.as_ref().is_some_and(|s| {
        r.source_ids().any(|id| {
            s.compositions.iter().any(|c| {
                c.ownership
                    .iter()
                    .any(|o| o.active && (o.object_id == id || o.expected.geometry_id() == id))
            })
        })
    }) {
        return Err(fail(
            "Выберите независимую исходную геометрию, не результат композиции",
        ));
    }
    let mut domain = multi(&g.regions[&r.boundary].region);
    if let Some(site) = g.site_region.filter(|&i| i != r.boundary) {
        domain = kernel::intersection(&domain, &multi(&g.regions[&site].region)).map_err(geom)?;
    }
    if let Some(mask) = r.local_mask.filter(|&i| i != r.boundary) {
        domain = kernel::intersection(&domain, &multi(&g.regions[&mask].region)).map_err(geom)?;
    }
    if domain.regions.len() != 1 {
        return Err(fail(
            "Область или локальная маска должна задавать одну связную область",
        ));
    }
    let boundary = domain.regions[0].clone();
    let mut reusable = BTreeSet::new();
    for o in rec
        .ownership
        .iter()
        .filter(|o| o.active && !protected_author(file, o))
    {
        // Entirely inside mask is eligible for regeneration. Entirely outside
        // stays exact. Crossing author boundaries cannot be split implicitly.
        if r.local_mask.is_some() {
            let region = author_region(g, o.object_id)?;
            let inside = overlap_area(&region, &domain)?;
            if inside <= 1e-7 {
                continue;
            }
            if (inside - region.area_m2()).abs() > area_tol(region.area_m2()) {
                return Err(fail(format!(
                    "Объект №{} пересекает локальную маску; измените маску или закрепите объект",
                    o.object_id
                )));
            }
        }
        reusable.insert(o.object_id);
    }
    let mut blocked: BTreeMap<EntityId, MultiRegion2> = BTreeMap::new();
    let mut add = |id, reg: MultiRegion2| -> Result<(), ProjectError> {
        if overlaps_bbox(&domain, &reg) {
            if let Some(old) = blocked.get_mut(&id) {
                *old = kernel::union(&[old.clone(), reg]).map_err(geom)?
            } else {
                blocked.insert(id, reg);
            }
        }
        Ok(())
    };
    let explicit: BTreeSet<_> = r
        .exclusions
        .iter()
        .copied()
        .chain(g.exclusions.iter().copied())
        .collect();
    for id in &explicit {
        if *id == r.boundary || r.local_mask == Some(*id) {
            return Err(fail(
                "Область и локальная маска не могут одновременно быть исключением",
            ));
        }
        add(*id, multi(&g.regions[id].region))?;
    }
    for (&id, p) in &g.paths {
        if !reusable.contains(&id) {
            add(id, path_region(p)?)?;
        }
    }
    for (&id, region) in &g.regions {
        if id != r.boundary
            && r.local_mask != Some(id)
            && region.role != RegionRole::SiteBoundary
            && !reusable.contains(&id)
            && !explicit.contains(&id)
        {
            add(id, multi(&region.region))?;
        }
    }
    for (id, record) in &file.records {
        match record {
            Artifact::Symbol { symbol } => add(*id, crown(symbol.position, symbol.diameter_m)?)?,
            Artifact::Plant { plant } => add(*id, crown(plant.position, plant.mature_crown_m)?)?,
            Artifact::ConceptAsset { asset } => {
                let reg = Region2 {
                    outer: asset.footprint().to_vec(),
                    holes: vec![],
                }
                .canonicalized()
                .map_err(geom)?;
                add(*id, multi(&reg))?;
            }
            Artifact::DetailedAsset { asset } => {
                let reg = Region2 {
                    outer: asset.footprint().to_vec(),
                    holes: vec![],
                }
                .canonicalized()
                .map_err(geom)?;
                add(*id, multi(&reg))?;
            }
            _ => {}
        }
    }
    if blocked.len() > 4096 {
        return Err(fail(
            "Слишком много защищённых объектов в области композиции",
        ));
    }
    let guides = r
        .guides
        .iter()
        .map(|&id| {
            let curve = if let Some(p) = g.paths.get(&id) {
                p.curve.clone()
            } else if let Some(Entity {
                shape: Shape::Polyline { vertices },
            }) = file.entities.get(&id)
            {
                CurvePath::from_polyline(vertices, vertices.first() == vertices.last())
                    .map_err(geom)?
            } else {
                return Err(ProjectError::Missing(id));
            };
            Ok(SourceGuide {
                owner: SourceOwnerId(id),
                curve,
            })
        })
        .collect::<Result<Vec<_>, ProjectError>>()?;
    let input = EvaluationInput {
        composition: rec.id,
        graph: r.graph.clone(),
        seed,
        boundary_owner: SourceOwnerId(r.boundary),
        boundary,
        exclusions: blocked
            .into_iter()
            .map(|(id, region)| SourceRegion {
                owner: SourceOwnerId(id),
                region,
            })
            .collect(),
        guides,
        anchors: r.anchors.clone(),
        terrain: file.site.as_ref().map(|s| s.terrain.clone()),
    };
    Ok((input, reusable))
}
fn validate_result_wire(id: CompositionId, result: &EvaluationResult) -> Result<(), ProjectError> {
    if result.algorithm_version == 0
        || result.outputs.is_empty()
        || result.outputs.len() > MAX_OUTPUTS
        || result.trace.len() > 64
    {
        return Err(fail("Пустой или слишком большой результат композиции"));
    }
    let m = &result.metrics;
    if [
        m.path_length_m,
        m.path_area_m2,
        m.zone_area_m2,
        m.unallocated_m2,
    ]
    .iter()
    .any(|x| !x.is_finite() || *x < 0.)
        || m.grade_max.is_some_and(|v| !v.is_finite() || v < 0.)
        || m.max_attractor_distance_m
            .is_some_and(|v| !v.is_finite() || v < 0.)
        || m.reachable_entrances > m.required_entrances
    {
        return Err(fail("Неверные показатели композиции"));
    }
    let mut keys = BTreeSet::new();
    let mut vertices = 0usize;
    fn count(r: &Region2) -> usize {
        r.outer.len() + r.holes.iter().map(Vec::len).sum::<usize>()
    }
    for o in &result.outputs {
        if o.key.composition != id
            || o.key.node.0 == 0
            || o.key.source.0 == 0
            || o.key.branch.is_empty()
            || o.key.branch.len() > 64
            || !keys.insert(o.key.clone())
            || o.source_refs.len() > 4096
            || o.source_refs.iter().any(|s| s.0 == 0)
        {
            return Err(fail("Неверные или повторные ключи результата"));
        }
        match &o.geometry {
            OutputGeometry::Path {
                curve,
                width,
                footprint,
            } => {
                curve.validate().map_err(geom)?;
                width.validate().map_err(geom)?;
                footprint.validate().map_err(geom)?;
                vertices = vertices
                    .saturating_add(curve.segments.len())
                    .saturating_add(footprint.regions.iter().map(count).sum::<usize>());
            }
            OutputGeometry::Zone { region, .. } => {
                region.validate().map_err(geom)?;
                vertices = vertices.saturating_add(count(region));
            }
        }
        if vertices > 100_000 {
            return Err(fail("Слишком много вершин результата композиции"));
        }
    }
    Ok(())
}
fn validate_result_geometry(
    input: &EvaluationInput,
    result: &EvaluationResult,
    cancel: &CancelToken,
) -> Result<(), ProjectError> {
    checkpoint(cancel)?;
    if result.algorithm_version != ALGORITHM_VERSION {
        return Err(fail("Неподдерживаемая версия расчёта"));
    }
    let domain = multi(&input.boundary);
    let mut paths = vec![];
    let mut zones = vec![];
    for o in &result.outputs {
        checkpoint(cancel)?;
        let region = match &o.geometry {
            OutputGeometry::Path {
                curve,
                width,
                footprint,
            } => {
                let actual = kernel::path_footprint(curve, width, &GeometryV2::policy())
                    .map_err(geom)?
                    .regions;
                if actual != *footprint {
                    return Err(fail("Площадь пути не соответствует Geometry 2.0"));
                }
                paths.push(actual.clone());
                actual
            }
            OutputGeometry::Zone { region, .. } => {
                let m = multi(region);
                zones.push(m.clone());
                m
            }
        };
        let outside = kernel::difference(&region, &domain)
            .map_err(geom)?
            .area_m2();
        if outside > 0.001 {
            return Err(fail("Результат выходит за границу, отверстие или маску"));
        }
        for ex in &input.exclusions {
            checkpoint(cancel)?;
            if overlap_area(&region, &ex.region)? > 0.0001 {
                return Err(fail(format!(
                    "Результат пересекает защищённый объект №{}",
                    ex.owner.0
                )));
            }
        }
    }
    if paths.is_empty() || zones.is_empty() {
        return Err(fail("Композиция требует реальные дорожки и зоны"));
    }
    checkpoint(cancel)?;
    let union = kernel::union(&paths).map_err(geom)?;
    // Optional metric is absent in earlier frozen P3 snapshots. Preserve
    // their exact serialized digest and do not invent a value on reopen.
    // New reports with a value are independently checked against recomputed
    // material union, not the solver's centerline or field estimate.
    if let Some(reported) = result.metrics.max_attractor_distance_m {
        let mut actual: Option<f64> = None;
        for a in input
            .anchors
            .iter()
            .filter(|a| a.role == AnchorRole::Attractor)
        {
            checkpoint(cancel)?;
            let d = if union.contains(a.at) {
                0.
            } else {
                a.at.distance(
                    union
                        .nearest(a.at)
                        .ok_or_else(|| fail("Нет материала дорожек для оценки притяжения"))?,
                )
            };
            actual = Some(actual.map_or(d, |old| old.max(d)));
        }
        if actual.is_none_or(|d| !d.is_finite() || (d - reported).abs() > 0.001) {
            return Err(fail(
                "Показатель расстояния до притяжения не соответствует материалу дорожек",
            ));
        }
    }
    for (i, z) in zones.iter().enumerate() {
        checkpoint(cancel)?;
        if overlap_area(z, &union)? > 0.0001 {
            return Err(fail("Дорожки и зоны композиции пересекаются"));
        }
        for other in &zones[..i] {
            checkpoint(cancel)?;
            if overlap_area(z, other)? > 0.0001 {
                return Err(fail("Зоны композиции перекрываются"));
            }
        }
    }
    if (union.area_m2() - result.metrics.path_area_m2).abs() > area_tol(union.area_m2())
        || (zones.iter().map(MultiRegion2::area_m2).sum::<f64>() - result.metrics.zone_area_m2)
            .abs()
            > area_tol(result.metrics.zone_area_m2)
    {
        return Err(fail(
            "Площади результата не совпадают с канонической геометрией",
        ));
    }
    checkpoint(cancel)
}

fn zone_material(function: ZoneFunction) -> (&'static str, &'static str, [u8; 3], ZoneKind) {
    match function {
        ZoneFunction::Planting => (
            "composition:planting",
            "Озеленение",
            [87, 123, 82],
            ZoneKind::Planting,
        ),
        ZoneFunction::Recreation => (
            "composition:recreation",
            "Отдых",
            [173, 158, 117],
            ZoneKind::Recreation,
        ),
        ZoneFunction::Activity => (
            "composition:activity",
            "Активность",
            [192, 143, 109],
            ZoneKind::Activity,
        ),
    }
}
fn conceptual(name: &str) -> MaterialRef {
    MaterialRef::Conceptual { name: name.into() }
}
fn set_zone_fields(
    file: &mut ProjectFile,
    id: EntityId,
    function: ZoneFunction,
) -> Result<(), ProjectError> {
    let (_, name, tint, kind) = zone_material(function);
    let i = file
        .records
        .binary_search_by_key(&id, |r| r.0)
        .map_err(|_| ProjectError::Missing(id))?;
    let Artifact::Surface { surface } = &mut file.records[i].1 else {
        return Err(fail("Не область концепции"));
    };
    surface.label = name.into();
    surface.tint = tint;
    surface.functional = Some(FunctionalZone {
        kind,
        name: name.into(),
        description: "Генеративная концепция; не инженерная спецификация".into(),
        idea_ids: vec![],
    });
    Ok(())
}
fn fork_protected_keys(
    rec: &CompositionRecord,
    reusable: &BTreeSet<EntityId>,
    result: &mut EvaluationResult,
) {
    // Branch fork is semantic lineage from the protected owner, not a shape hash.
    for p in &mut result.outputs {
        while let Some(pin) = rec
            .ownership
            .iter()
            .find(|o| o.active && o.key == p.key && !reusable.contains(&o.object_id))
        {
            p.key.branch.extend([u64::MAX, pin.object_id]);
            if p.key.branch.len() > 64 {
                break;
            }
        }
    }
}
fn stage_outputs(
    file: &mut ProjectFile,
    rec: &CompositionRecord,
    reusable: &BTreeSet<EntityId>,
    input: &EvaluationInput,
    result: &EvaluationResult,
    digests: (&str, &str),
    cancel: &CancelToken,
) -> Result<Vec<(OutputKey, EntityId)>, ProjectError> {
    let mut g = file
        .geometry_v2
        .take()
        .ok_or_else(|| fail("Нет Geometry 2.0"))?;
    let (source, input_digest) = digests;
    let lineage_start = g.segment_lineage.len();
    let resolved = result
        .outputs
        .iter()
        .map(|p| (p.key.clone(), p))
        .collect::<Vec<_>>();
    let newkeys: BTreeSet<_> = resolved.iter().map(|(k, _)| k.clone()).collect();
    // Fragment ordering can change when the recipe/source changes. Never
    // steal an old EntityId for a geometrically ambiguous fragment.
    let replaceable_key =
        |o: &OutputOwnership| !o.key.branch.contains(&u64::MAX) || o.input_digest == input_digest;
    // Retire first (so P2's protected-delete guard can verify other references).
    for o in rec.ownership.iter().filter(|o| {
        o.active
            && reusable.contains(&o.object_id)
            && (!newkeys.contains(&o.key) || !replaceable_key(o))
    }) {
        checkpoint(cancel)?;
        let live = file
            .composition_v1
            .as_mut()
            .unwrap()
            .get_mut(rec.id)?
            .ownership
            .iter_mut()
            .find(|v| v.active && v.object_id == o.object_id)
            .unwrap();
        live.active = false;
        live.pinned = false;
        gv::apply_author(
            file,
            &mut g,
            GeometryCommand::DeleteAuthor {
                object_id: o.object_id,
            },
        )?;
    }
    let mut owners = Vec::new();
    let mut pending = Vec::new();
    let domain_ids = std::iter::once(rec.recipe.boundary)
        .chain(rec.recipe.local_mask)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    for (key, p) in resolved {
        checkpoint(cancel)?;
        let existing = rec.ownership.iter().find(|o| {
            o.active && o.key == key && reusable.contains(&o.object_id) && replaceable_key(o)
        });
        let id = match (&p.geometry, existing) {
            (OutputGeometry::Path { curve, width, .. }, Some(old))
                if g.paths.contains_key(&old.object_id) =>
            {
                let author = &g.paths[&old.object_id];
                let segments = curve
                    .segments
                    .iter()
                    .enumerate()
                    .map(|(i, s)| SegmentAssignment {
                        existing: author
                            .curve
                            .segments
                            .get(i)
                            .filter(|old| *old == s)
                            .and_then(|_| author.segment_ids.get(i).copied()),
                        parent: None,
                    })
                    .collect();
                let id = gv::apply_author(
                    file,
                    &mut g,
                    GeometryCommand::ReplaceCurve {
                        object_id: old.object_id,
                        curve: curve.clone(),
                        segments,
                    },
                )?;
                gv::apply_author(
                    file,
                    &mut g,
                    GeometryCommand::SetWidthProfile {
                        object_id: id,
                        width: width.clone(),
                    },
                )?;
                id
            }
            (OutputGeometry::Path { curve, width, .. }, None) => gv::apply_author(
                file,
                &mut g,
                GeometryCommand::CreateCurvePath(PathDraft {
                    label: "Дорожка композиции".into(),
                    curve: curve.clone(),
                    width: width.clone(),
                    material: conceptual("composition:path"),
                    priority: -100,
                }),
            )?,
            (OutputGeometry::Zone { region, function }, Some(old))
                if g.regions.contains_key(&old.object_id) =>
            {
                let id = gv::apply_author(
                    file,
                    &mut g,
                    GeometryCommand::ReplaceRegion {
                        object_id: old.object_id,
                        region: region.clone(),
                    },
                )?;
                let (mat, _, _, _) = zone_material(*function);
                gv::apply_author(
                    file,
                    &mut g,
                    GeometryCommand::SetMaterialPriority {
                        object_id: id,
                        material: conceptual(mat),
                        priority: 0,
                    },
                )?;
                set_zone_fields(file, id, *function)?;
                id
            }
            (OutputGeometry::Zone { region, function }, None) => {
                let (mat, label, tint, _) = zone_material(*function);
                let id = gv::apply_author(
                    file,
                    &mut g,
                    GeometryCommand::CreateRegion(RegionDraft {
                        label: label.into(),
                        note: None,
                        tint,
                        region: region.clone(),
                        material: conceptual(mat),
                    }),
                )?;
                set_zone_fields(file, id, *function)?;
                id
            }
            _ => {
                return Err(fail(
                    "Семантический ключ изменил тип объекта; создайте новый ключ",
                ));
            }
        };
        owners.push((key.clone(), id));
        pending.push((key, id, existing.map(|o| o.object_id)));
    }
    let remaps = g.segment_lineage[lineage_start..].to_vec();
    checkpoint(cancel)?;
    g.rebuild_with_remaps(&remaps)?;
    checkpoint(cancel)?;
    g.validate_compat(file)?;
    verify_native_network(&g, &owners, input, result)?;
    checkpoint(cancel)?;
    file.geometry_v2 = Some(g);
    file.sync_schema();
    file.validate_records()?;
    if !file.design_graph.valid_in(file) {
        return Err(fail("Композиция нарушает исходный граф"));
    }
    // Update expected payload only from the actual authoritative P2 commit.
    for (key, id, existing) in pending {
        checkpoint(cancel)?;
        let expected = ExpectedAuthor::from_file(file, id)?;
        let expected_digest = digest(&expected)?;
        let state = file.composition_v1.as_mut().unwrap().get_mut(rec.id)?;
        if let Some(old) = existing {
            let o = state
                .ownership
                .iter_mut()
                .find(|o| o.active && o.object_id == old)
                .unwrap();
            o.expected = expected;
            o.expected_digest = expected_digest;
            o.source_digest = source.into();
            o.input_digest = input_digest.into();
            o.domain_ids = domain_ids.clone();
            o.algorithm_version = result.algorithm_version;
        } else {
            let previous_owner = state
                .ownership
                .iter()
                .rev()
                .find(|o| !o.active && o.key == key)
                .map(|o| o.object_id);
            state.ownership.push(OutputOwnership {
                key,
                object_id: id,
                active: true,
                pinned: false,
                expected,
                expected_digest,
                source_digest: source.into(),
                input_digest: input_digest.into(),
                domain_ids: domain_ids.clone(),
                algorithm_version: result.algorithm_version,
                previous_owner,
            });
        }
    }
    checkpoint(cancel)?;
    Ok(owners)
}
fn verify_native_network(
    g: &GeometryV2,
    owners: &[(OutputKey, EntityId)],
    input: &EvaluationInput,
    result: &EvaluationResult,
) -> Result<(), ProjectError> {
    let paths: BTreeSet<_> = owners
        .iter()
        .map(|(_, i)| *i)
        .filter(|i| g.paths.contains_key(i))
        .collect();
    let area: f64 = g
        .network
        .faces
        .iter()
        .filter(|f| paths.contains(&f.owner_object_id))
        .map(|f| f.area_m2)
        .sum();
    if (area - result.metrics.path_area_m2).abs() > area_tol(result.metrics.path_area_m2) {
        return Err(fail(format!(
            "Материальная сеть P2 потеряла площадь: {:.6} ≠ {:.6}",
            area, result.metrics.path_area_m2
        )));
    }
    let mut adj = BTreeMap::<gv::TopologyNodeId, Vec<gv::TopologyNodeId>>::new();
    for e in &g.network.edges {
        if paths.contains(&e.source_object_id) {
            adj.entry(e.a).or_default().push(e.b);
            adj.entry(e.b).or_default().push(e.a);
        }
    }
    let gates = input
        .anchors
        .iter()
        .filter(|a| a.role == AnchorRole::Entrance)
        .map(|a| {
            g.network
                .nodes
                .iter()
                .filter(|n| adj.contains_key(&n.id))
                .find(|n| n.xy.distance(a.at) <= 0.001)
                .map(|n| n.id)
                .ok_or_else(|| fail(format!("Вход №{} не привязан к узлу P2", a.id.0)))
        })
        .collect::<Result<Vec<_>, ProjectError>>()?;
    if let Some(&start) = gates.first() {
        let mut reached = BTreeSet::new();
        let mut pending = vec![start];
        while let Some(n) = pending.pop() {
            if reached.insert(n) {
                pending.extend(adj.get(&n).into_iter().flatten().copied());
            }
        }
        if gates.iter().any(|id| !reached.contains(id)) {
            return Err(fail("Входы композиции не соединены в авторской сети P2"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::v2::WidthProfile;
    fn pt(x: f64, y: f64) -> Point2 {
        Point2::new(x, y)
    }
    fn rect(x: f64, y: f64, w: f64, h: f64) -> Region2 {
        Region2 {
            outer: vec![pt(x, y), pt(x + w, y), pt(x + w, y + h), pt(x, y + h)],
            holes: vec![],
        }
        .canonicalized()
        .unwrap()
    }
    fn make_region(p: &mut Project, r: Region2) -> EntityId {
        p.commit_geometry(
            p.revision(),
            GeometryCommand::CreateRegion(RegionDraft {
                label: "Исходная область".into(),
                note: None,
                tint: [90, 100, 90],
                region: r,
                material: MaterialRef::LegacyUnknown,
            }),
        )
        .unwrap()
        .id
    }
    fn fixture() -> (Project, CompositionRecipe, EntityId) {
        let mut p = Project::new_v3(Crs::Local { name: "m".into() }, pt(0., 0.)).unwrap();
        let domain = make_region(&mut p, rect(0., 0., 40., 30.));
        let guide = p
            .execute(Command::Add(Shape::Polyline {
                vertices: vec![pt(5., 5.), pt(35., 25.)],
            }))
            .unwrap()
            .id;
        let r = CompositionRecipe {
            boundary: domain,
            guides: vec![guide],
            exclusions: vec![],
            anchors: vec![
                Anchor {
                    id: AnchorId(1),
                    at: pt(5., 15.),
                    role: AnchorRole::Entrance,
                },
                Anchor {
                    id: AnchorId(2),
                    at: pt(35., 15.),
                    role: AnchorRole::Entrance,
                },
            ],
            graph: CompositionGraph::preset(RecipeStyle::Bioflow),
            seed: 42,
            local_mask: None,
        };
        (p, r, guide)
    }
    // The test exercises native P2 staging/ledger independently of the route
    // solver. Real solver smoke and GEOS acceptance are separate tests.
    fn proposal(i: &EvaluationInput, upper: bool) -> EvaluationResult {
        let curve = CurvePath::from_polyline(&[pt(5., 15.), pt(35., 15.)], false).unwrap();
        let width = WidthProfile::constant(2.);
        let footprint = kernel::path_footprint(&curve, &width, &GeometryV2::policy())
            .unwrap()
            .regions;
        let zone = rect(
            1.,
            if upper { 18. } else { 1. },
            38.,
            if i.seed == 42 { 11. } else { 10. },
        );
        let key = |node, n| OutputKey {
            composition: i.composition,
            node: GraphNodeId(node),
            source: i.boundary_owner,
            branch: vec![n],
        };
        let m = CompositionMetrics {
            path_length_m: 30.,
            path_area_m2: footprint.area_m2(),
            zone_area_m2: zone.area_m2(),
            unallocated_m2: i.boundary.area_m2() - footprint.area_m2() - zone.area_m2(),
            reachable_entrances: 2,
            required_entrances: 2,
            grade_max: None,
            max_attractor_distance_m: None,
        };
        EvaluationResult {
            algorithm_version: ALGORITHM_VERSION,
            outputs: vec![
                ProposedOutput {
                    key: key(6, 1),
                    geometry: OutputGeometry::Path {
                        curve,
                        width,
                        footprint,
                    },
                    source_refs: vec![i.boundary_owner],
                },
                ProposedOutput {
                    key: key(7, 1),
                    geometry: OutputGeometry::Zone {
                        region: zone,
                        function: ZoneFunction::Planting,
                    },
                    source_refs: vec![i.boundary_owner],
                },
            ],
            metrics: m,
            trace: i.graph.validate().unwrap(),
        }
    }
    fn prepared(
        p: &Project,
        id: Option<CompositionId>,
        recipe: CompositionRecipe,
        upper: bool,
    ) -> Result<PreparedComposition, ProjectError> {
        let mut f = p.file.clone();
        let id = edit_state(
            &mut f,
            match id {
                Some(id) => CompositionCommand::Replace { id, recipe },
                None => CompositionCommand::Create {
                    label: "Композиция".into(),
                    recipe,
                },
            },
        )?;
        let rec = f.composition_v1.as_ref().unwrap().get(id).unwrap().clone();
        let (i, reusable) = build_input(&f, &rec, rec.recipe.seed)?;
        let result = proposal(&i, upper);
        p.stage_composition(f, rec, i, reusable, result, &CancelToken::default())
    }
    #[test]
    fn real_procedural_styles_stage_native_geometry_with_holes_and_no_go() {
        let mut p = Project::new_v3(Crs::Local { name: "m".into() }, pt(0., 0.)).unwrap();
        let mut region = rect(0., 0., 80., 56.);
        region.holes.push(rect(34., 25., 8., 8.).outer);
        let boundary = make_region(&mut p, region);
        let exclusion = make_region(&mut p, rect(53., 39., 5., 6.));
        let guide = p
            .execute(Command::Add(Shape::Polyline {
                vertices: vec![pt(8., 15.), pt(39., 14.), pt(72., 40.)],
            }))
            .unwrap()
            .id;
        let anchors = vec![
            Anchor {
                id: AnchorId(1),
                at: pt(4., 6.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(2),
                at: pt(75., 48.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(3),
                at: pt(7., 49.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(4),
                at: pt(39., 17.),
                role: AnchorRole::Attractor,
            },
        ];
        let raw = p.to_json().unwrap();
        let mut previous = vec![];
        for style in [
            RecipeStyle::Bioflow,
            RecipeStyle::GreenRooms,
            RecipeStyle::Radial,
        ] {
            let recipe = CompositionRecipe {
                boundary,
                guides: vec![guide],
                exclusions: vec![exclusion],
                anchors: anchors.clone(),
                graph: CompositionGraph::preset(style),
                seed: 42,
                local_mask: None,
            };
            let v = p
                .prepare_composition_draft(
                    None,
                    "Реальный граф".into(),
                    recipe,
                    &CancelToken::default(),
                    EvaluationLimits::default(),
                )
                .unwrap_or_else(|err| panic!("{style:?}: {err}"));
            assert_eq!(v.result().metrics.reachable_entrances, 3);
            assert!(v.owners().len() > 3);
            assert!(!previous.contains(&v.result_digest().to_owned()));
            previous.push(v.result_digest().to_owned());
            assert_eq!(
                v.preview_project().geometry_v2_view().unwrap().regions[&boundary],
                p.geometry_v2_view().unwrap().regions[&boundary]
            );
            assert_eq!(p.to_json().unwrap(), raw);
        }
    }
    #[test]
    fn actual_frozen_v17_portable_readonly_roundtrip() {
        // Exact optimized independent QA Save/Redo/Reopen result. Not a
        // regenerated or constructed fixture; no P3 evaluator call on open.
        const RAW: &str =
            include_str!("../../../tests/p3/evidence/actual-frozen-variants.lndscp.json");
        const SHA: &str = "caa817f7faef02b14bb4017f5716871f76829e6388bb4a9f5d631f1e530bdefc";
        assert_eq!(RAW.len(), 1_967_346);
        assert_eq!(format!("{:x}", Sha256::digest(RAW.as_bytes())), SHA);
        let p = Project::from_json(RAW).expect("actual frozen v17 portable read");
        assert_eq!(p.schema_version(), COMPOSITION_SCHEMA);
        assert_eq!(p.revision(), 0);
        assert_eq!(p.history_token(), 0);
        assert!(!p.can_undo() && !p.can_redo());
        let state = p.composition_view().unwrap();
        assert_eq!(state.compositions.len(), 1);
        assert_eq!(state.next_id, 2);
        assert_eq!(state.next_variant_id, 4);
        let rec = state.get(CompositionId(1)).unwrap();
        assert_eq!(rec.active_variant, Some(VariantId(1)));
        assert_eq!(rec.recipe.boundary, 3);
        let expected = [
            (
                1,
                "Variant 1",
                42,
                RecipeStyle::Bioflow,
                "5f24af6b8a17ea79643b8c5b6fcaa01791307863cf2f6497e273c9ea227a14d8",
                "7c379fbdd31b251f20197a1953e2c3c7ab6ef3e761eb56476e28d0aec4da84ab",
                30,
            ),
            (
                2,
                "Variant 2",
                43,
                RecipeStyle::GreenRooms,
                "3e6a35d7477a515d35a57abebe3b5e5057b968a89571cba5238ec87179611ad3",
                "a8d9ea0941c2589f8921d768c7da7ff520d3c9a26b0c3d5dce390a7c81913195",
                28,
            ),
            (
                3,
                "Variant 3",
                44,
                RecipeStyle::Radial,
                "1fc087a3e5ea7cb7cd3dead0f20e5889fa561d0b8a29ff012ce9980203f73a6d",
                "2b9b510b3052c3fed9b57946ed417660011ae8d03c9d2a5c9f7747439c0310d2",
                11,
            ),
        ];
        assert_eq!(rec.variants.len(), expected.len());
        for (v, (id, label, seed, style, input_digest, result_digest, n)) in
            rec.variants.iter().zip(expected)
        {
            assert_eq!(v.id, VariantId(id));
            assert_eq!(v.label, label);
            assert_eq!(v.recipe.seed, seed);
            assert!(
                v.recipe
                    .graph
                    .nodes
                    .iter()
                    .any(|node| matches!(&node.operator,Operator::Field{style:s,..} if *s==style))
            );
            assert_eq!(v.input_digest, input_digest);
            assert_eq!(v.result_digest, result_digest);
            assert_eq!(
                v.source_digest,
                "2027e254d3f77f338c746ef36a34b99673ad8fdcba5eb9a5219f5a8275f8170d"
            );
            assert_eq!(v.result.algorithm_version, 1);
            assert_eq!(v.result.outputs.len(), n);
        }
        let chosen = &rec.variants[0];
        assert_eq!(rec.recipe, chosen.recipe);
        let g = p.geometry_v2_view().unwrap();
        assert_eq!(g.network.nodes.len(), 41);
        assert_eq!(g.network.edges.len(), 34);
        assert_eq!(g.network.faces.len(), 20);
        let live = rec
            .ownership
            .iter()
            .filter(|o| o.active)
            .collect::<Vec<_>>();
        assert_eq!(
            live.iter().map(|o| o.object_id).collect::<Vec<_>>(),
            (27..=85).step_by(2).collect::<Vec<_>>()
        );
        for owner in live {
            let out = chosen
                .result
                .outputs
                .iter()
                .find(|o| o.key == owner.key)
                .expect("selected frozen output key");
            match &out.geometry {
                OutputGeometry::Path { curve, width, .. } => {
                    let a = g
                        .paths
                        .get(&owner.object_id)
                        .expect("actual native selected path");
                    assert_eq!(&a.curve, curve);
                    assert_eq!(&a.width, width);
                    assert!(matches!(
                        p.record(owner.object_id),
                        Some(Artifact::ConceptPath { .. })
                    ));
                }
                OutputGeometry::Zone { region, .. } => {
                    let a = g
                        .regions
                        .get(&owner.object_id)
                        .expect("actual native selected zone");
                    assert_eq!(&a.region, region);
                    assert!(matches!(
                        p.record(owner.object_id),
                        Some(Artifact::Surface { .. })
                    ));
                }
            }
        }
        // Avoid dumping a 2 MB project into CI if a cross-platform byte drift
        // ever occurs. This is still an exact byte equality requirement.
        let reopened = p.to_json().unwrap();
        if reopened.as_bytes() != RAW.as_bytes() {
            let first = reopened
                .bytes()
                .zip(RAW.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(reopened.len().min(RAW.len()));
            panic!(
                "frozen actual project byte drift at {first}; expected {SHA}, got {:x}",
                Sha256::digest(reopened.as_bytes())
            );
        }
    }
    #[test]
    fn schema17_is_explicit_copy_and_schema16_reader_stays_strict() {
        let p = Project::new_v2(Crs::Local { name: "m".into() }, pt(0., 0.)).unwrap();
        let raw = p.to_json().unwrap();
        assert_eq!(p.schema_version(), 16);
        assert!(p.composition_view().is_none());
        let receipt = CompositionMigrationReceipt {
            source_schema: 16,
            source_size_bytes: raw.len() as u64,
            source_sha256: format!("{:x}", Sha256::digest(raw.as_bytes())),
        };
        let (copy, rep) = p
            .migrate_composition_copy_with_receipt(receipt.clone())
            .unwrap();
        assert_eq!(raw, p.to_json().unwrap());
        assert_eq!(p.geometry_v2_view(), copy.geometry_v2_view());
        assert_eq!(rep.to_schema, 17);
        assert_eq!(
            copy.composition_view().unwrap().migration_receipt,
            Some(receipt)
        );
        assert_eq!(
            Project::from_json(&copy.to_json().unwrap())
                .unwrap()
                .schema_version(),
            17
        );
        let mut wire = serde_json::to_value(&copy.file).unwrap();
        wire["schema_version"] = 16.into();
        assert!(Project::from_json(&wire.to_string()).is_err());
        wire["schema_version"] = 17.into();
        wire.as_object_mut().unwrap().remove("composition_v1");
        assert!(Project::from_json(&wire.to_string()).is_err());
    }
    #[test]
    fn preview_applies_exact_variant_native_geometry_and_one_atomic_history() {
        let (mut p, r, _) = fixture();
        let raw = p.to_json().unwrap();
        let rev = p.revision();
        let a = prepared(&p, None, r.clone(), false).unwrap();
        let mut other = r.clone();
        other.seed = 43;
        let b = prepared(&p, None, other, true).unwrap();
        assert_eq!(raw, p.to_json().unwrap());
        assert_eq!(rev, p.revision());
        assert_eq!(a.source_digest(), b.source_digest());
        assert_ne!(a.result_digest(), b.result_digest());
        let owner = a.owners().to_vec();
        let expected = a.preview_project().geometry_v2_view().unwrap().clone();
        let id = a.composition_id();
        p.apply_composition_variants(rev, a, "A".into(), vec![("B".into(), b)])
            .unwrap();
        assert_eq!(p.revision(), rev + 1);
        assert_eq!(p.geometry_v2_view(), Some(&expected));
        let state = p.composition_view().unwrap().get(id).unwrap();
        assert_eq!(state.variants.len(), 2);
        assert_eq!(state.active_variant, Some(state.variants[0].id));
        assert_eq!(state.ownership.iter().filter(|o| o.active).count(), 2);
        assert!(owner.iter().all(|(_, i)| p.record(*i).is_some()));
        let new = p.to_json().unwrap();
        let reopened = Project::from_json(&new).unwrap();
        assert_eq!(reopened.file, p.file);
        let saved = state.variants[1].id;
        let alt = p
            .prepare_saved_variant(
                id,
                saved,
                &CancelToken::default(),
                EvaluationLimits::default(),
            )
            .unwrap();
        assert_eq!(alt.result_digest(), state.variants[1].result_digest);
        assert_eq!(alt.owners()[0].1, owner[0].1);
        p.undo().unwrap();
        assert!(p.composition_view().unwrap().get(id).is_none());
        assert!(owner.iter().all(|(_, i)| p.record(*i).is_none()));
        assert_eq!(p.schema_version(), 17);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), new);
        let mut bad = serde_json::to_value(&p.file).unwrap();
        bad["composition_v1"]["compositions"][0]["variants"][0]["recipe"]["seed"] = 100.into();
        assert!(Project::from_json(&bad.to_string()).is_err());
    }
    #[test]
    fn protected_pin_and_manual_change_outlive_regeneration_and_detach_is_explicit() {
        let (mut p, r, _) = fixture();
        let a = prepared(&p, None, r.clone(), false).unwrap();
        let id = a.composition_id();
        let zone = a.owners()[1].clone();
        p.apply_composition(p.revision(), a, "A".into()).unwrap();
        let original = p.geometry_v2_view().unwrap().regions[&zone.1].clone();
        p.edit_composition(
            p.revision(),
            CompositionCommand::Pin {
                id,
                key: zone.0.clone(),
                pinned: true,
            },
        )
        .unwrap();
        assert!(p.composition_output_protected(id, &zone.0));
        let mut r2 = r.clone();
        r2.seed = 43;
        let b = prepared(&p, Some(id), r2, true).unwrap();
        assert!(b.input().exclusions.iter().any(|x| x.owner.0 == zone.1));
        assert_eq!(
            b.preview_project().geometry_v2_view().unwrap().regions[&zone.1],
            original
        );
        let new_zone = b.owners()[1].clone();
        assert_ne!(new_zone.0, zone.0);
        assert_ne!(new_zone.1, zone.1);
        p.apply_composition(p.revision(), b, "B".into()).unwrap();
        assert_eq!(p.geometry_v2_view().unwrap().regions[&zone.1], original);
        // Normal geometry edits are allowed; the exact expected payload detects
        // manual changes, protects them immediately, and never silently resets.
        p.commit_geometry(
            p.revision(),
            GeometryCommand::ReplaceRegion {
                object_id: new_zone.1,
                region: rect(2., 19., 35., 8.),
            },
        )
        .unwrap();
        assert!(p.composition_output_protected(id, &new_zone.0));
        let r0 = p.revision();
        assert!(
            p.commit_geometry(r0, GeometryCommand::DeleteAuthor { object_id: zone.1 })
                .is_err()
        );
        assert_eq!(p.revision(), r0);
        p.edit_composition(
            r0,
            CompositionCommand::Detach {
                id,
                key: zone.0.clone(),
            },
        )
        .unwrap();
        p.commit_geometry(
            p.revision(),
            GeometryCommand::DeleteAuthor { object_id: zone.1 },
        )
        .unwrap();
        assert!(p.geometry_v2_view().unwrap().region(zone.1).is_none());
    }
    #[test]
    fn no_stale_bad_graph_source_or_mixed_batch_mutation() {
        let (mut p, r, guide) = fixture();
        let a = prepared(&p, None, r.clone(), false).unwrap();
        p.execute(Command::Append(Artifact::Note {
            text: "Исходные данные изменились".into(),
        }))
        .unwrap();
        let raw = p.to_json().unwrap();
        assert!(p.apply_composition(p.revision(), a, "A".into()).is_err());
        assert_eq!(raw, p.to_json().unwrap());
        let d = p
            .edit_composition(
                p.revision(),
                CompositionCommand::Create {
                    label: "Граф".into(),
                    recipe: r.clone(),
                },
            )
            .unwrap();
        let id = CompositionId(d.id);
        let raw = p.to_json().unwrap();
        let rev = p.revision();
        assert!(
            p.execute(Command::Batch(vec![
                Command::Append(Artifact::Note {
                    text: "не сохранять".into()
                }),
                Command::Delete(guide)
            ]))
            .is_err()
        );
        assert!(
            p.execute(Command::Replace {
                id: guide,
                shape: Shape::Point { at: pt(1., 1.) }
            })
            .is_err()
        );
        let mut bad = r.clone();
        bad.graph.edges.clear();
        assert!(
            p.edit_composition(rev, CompositionCommand::Replace { id, recipe: bad })
                .is_err()
        );
        assert_eq!(raw, p.to_json().unwrap());
        assert_eq!(rev, p.revision());
        let cancel = CancelToken::default();
        cancel.cancel();
        assert!(
            p.prepare_composition(id, 42, &cancel, EvaluationLimits::default())
                .is_err()
        );
        assert_eq!(raw, p.to_json().unwrap());
    }
    #[test]
    fn optional_attractor_metric_is_legacy_digest_compatible_and_independent() {
        let (p, mut recipe, _) = fixture();
        recipe.anchors.push(Anchor {
            id: AnchorId(3),
            at: pt(20., 18.),
            role: AnchorRole::Attractor,
        });
        let mut file = p.file.clone();
        let id = edit_state(
            &mut file,
            CompositionCommand::Create {
                label: "Показатель".into(),
                recipe,
            },
        )
        .unwrap();
        let rec = file.composition_v1.as_ref().unwrap().get(id).unwrap();
        let (input, _) = build_input(&file, rec, 42).unwrap();
        let mut result = proposal(&input, false);
        let token = CancelToken::default();
        let legacy = serde_json::to_value(&result).unwrap();
        assert!(legacy["metrics"].get("max_attractor_distance_m").is_none());
        let reopened: EvaluationResult = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(serde_json::to_value(&reopened).unwrap(), legacy);
        assert_eq!(digest(&reopened).unwrap(), digest(&result).unwrap());
        validate_result_geometry(&input, &result, &token).unwrap();
        // Straight path at y=15, width2; exact material ends at y=16.
        result.metrics.max_attractor_distance_m = Some(2.);
        validate_result_geometry(&input, &result, &token).unwrap();
        result.metrics.max_attractor_distance_m = Some(2.1);
        assert!(validate_result_geometry(&input, &result, &token).is_err());
        for invalid in [-1., f64::NAN, f64::INFINITY] {
            result.metrics.max_attractor_distance_m = Some(invalid);
            assert!(validate_result_wire(id, &result).is_err());
        }
        let mut no_attractor = input.clone();
        no_attractor
            .anchors
            .retain(|a| a.role != AnchorRole::Attractor);
        result.metrics.max_attractor_distance_m = Some(0.);
        assert!(validate_result_geometry(&no_attractor, &result, &token).is_err());
    }
    #[test]
    fn canceled_native_validation_cannot_return_a_prepared_candidate() {
        let (p, r, _) = fixture();
        let mut file = p.file.clone();
        let id = edit_state(
            &mut file,
            CompositionCommand::Create {
                label: "Отмена".into(),
                recipe: r,
            },
        )
        .unwrap();
        let rec = file
            .composition_v1
            .as_ref()
            .unwrap()
            .get(id)
            .unwrap()
            .clone();
        let (input, reusable) = build_input(&file, &rec, 42).unwrap();
        let result = proposal(&input, false);
        let cancel = CancelToken::default();
        cancel.cancel();
        let before = p.to_json().unwrap();
        let rev = p.revision();
        let err = p
            .stage_composition(file, rec, input, reusable, result, &cancel)
            .unwrap_err();
        assert!(err.to_string().contains("отменён"));
        assert_eq!(p.to_json().unwrap(), before);
        assert_eq!(p.revision(), rev);
    }
    #[test]
    fn invalid_footprint_or_partial_local_mask_cannot_mutate_current_project() {
        let (mut p, r, _) = fixture();
        let a = prepared(&p, None, r.clone(), false).unwrap();
        let id = a.composition_id();
        p.apply_composition(p.revision(), a, "A".into()).unwrap();
        let mask = make_region(&mut p, rect(0., 0., 20., 30.));
        let mut recipe = r;
        recipe.local_mask = Some(mask);
        let raw = p.to_json().unwrap();
        assert!(prepared(&p, Some(id), recipe, false).is_err());
        assert_eq!(raw, p.to_json().unwrap());
        let mut f = p.file.clone();
        let rec = f.composition_v1.as_ref().unwrap().get(id).unwrap().clone();
        let (i, reusable) = build_input(&f, &rec, 42).unwrap();
        let mut result = proposal(&i, false);
        if let OutputGeometry::Path { footprint, .. } = &mut result.outputs[0].geometry {
            *footprint = multi(&rect(0., 0., 5., 5.))
        }
        assert!(
            p.stage_composition(f.clone(), rec, i, reusable, result, &CancelToken::default())
                .is_err()
        );
        f.entities.clear();
        assert_ne!(f, p.file);
        assert_eq!(raw, p.to_json().unwrap());
    }
}
