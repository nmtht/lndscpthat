//! Schema 16 authoritative author geometry and shared planar topology. Legacy
//! Shape entries for canonical objects are generated compatibility projections,
//! never an independently writable source of geometry.
use super::*;
use geometry::v2::{
    self as kernel, CurvePath, CurveSegment, GeometryPolicy, Region2, WidthProfile,
};
use std::collections::{BTreeMap, BTreeSet};
mod topology;

macro_rules! id {
    ($name:ident) => {
        #[derive(
            Clone,
            Copy,
            Debug,
            Default,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            Serialize,
            Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub u64);
    };
}
id!(CurveSegmentId);
id!(TopologyNodeId);
id!(TopologyEdgeId);
id!(TopologyFaceId);
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaterialRef {
    #[default]
    LegacyUnknown,
    Conceptual {
        name: String,
    },
    Catalog {
        id: EntityId,
    },
}
impl MaterialRef {
    fn valid(&self, file: &ProjectFile) -> bool {
        match self {
            Self::LegacyUnknown => true,
            Self::Conceptual { name } => !name.trim().is_empty() && name.len() <= 1024,
            Self::Catalog { id } => matches!(
                file.record(*id),
                Some(Artifact::MaterialCatalog { .. } | Artifact::PavingCatalog { .. })
            ),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionRole {
    SiteBoundary,
    Surface,
    Paving,
    GroundCover,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathAuthor {
    pub object_id: EntityId,
    pub axis_id: EntityId,
    pub curve: CurvePath,
    pub segment_ids: Vec<CurveSegmentId>,
    pub width: WidthProfile,
    pub material: MaterialRef,
    pub priority: i32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionAuthor {
    pub object_id: EntityId,
    pub boundary_id: EntityId,
    pub aliases: Vec<EntityId>,
    pub role: RegionRole,
    pub region: Region2,
    pub material: MaterialRef,
    #[serde(skip)]
    pub triangles: Vec<[Point2; 3]>,
    #[serde(skip)]
    pub area_m2: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSegment {
    pub object_id: EntityId,
    pub segment_id: CurveSegmentId,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeRelation {
    Endpoint {
        source: SourceSegment,
        end: bool,
    },
    Intersection {
        first: SourceSegment,
        second: SourceSegment,
        ordinal: u32,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyNode {
    pub id: TopologyNodeId,
    pub xy: Point2,
    pub incident: Vec<TopologyEdgeId>,
    pub relations: Vec<NodeRelation>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyEdge {
    pub id: TopologyEdgeId,
    pub a: TopologyNodeId,
    pub b: TopologyNodeId,
    pub source_object_id: EntityId,
    pub segment_id: CurveSegmentId,
    pub t0: f64,
    pub t1: f64,
    pub ordinal: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialFace {
    pub id: TopologyFaceId,
    pub owner_object_id: EntityId,
    pub source_objects: Vec<EntityId>,
    pub material: MaterialRef,
    pub region: Region2,
    #[serde(skip)]
    pub triangles: Vec<[Point2; 3]>,
    #[serde(skip)]
    pub area_m2: f64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdLineage<I> {
    pub previous: I,
    pub descendants: Vec<I>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathNetwork {
    pub nodes: Vec<TopologyNode>,
    pub edges: Vec<TopologyEdge>,
    pub faces: Vec<MaterialFace>,
    pub node_lineage: Vec<IdLineage<TopologyNodeId>>,
    pub edge_lineage: Vec<IdLineage<TopologyEdgeId>>,
    pub face_lineage: Vec<IdLineage<TopologyFaceId>>,
    #[serde(skip)]
    pub area_m2: f64,
    #[serde(skip)]
    pub authored_area_m2: f64,
    #[serde(skip)]
    pub clipped_area_m2: f64,
    /// Independently bounded derived membership residual; no author area removed.
    #[serde(skip)]
    pub membership_residual_m2: f64,
    #[serde(skip)]
    pub membership_residual_events: usize,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyCounters {
    pub next_segment: u64,
    pub next_node: u64,
    pub next_edge: u64,
    pub next_face: u64,
}
impl Default for TopologyCounters {
    fn default() -> Self {
        Self {
            next_segment: 1,
            next_node: 1,
            next_edge: 1,
            next_face: 1,
        }
    }
}
fn allocate(x: &mut u64) -> Result<u64, ProjectError> {
    let id = *x;
    if id == 0 {
        return Err(ProjectError::IdExhausted);
    };
    *x = x.checked_add(1).ok_or(ProjectError::IdExhausted)?;
    Ok(id)
}
impl TopologyCounters {
    fn segment(&mut self) -> Result<CurveSegmentId, ProjectError> {
        allocate(&mut self.next_segment).map(CurveSegmentId)
    }
    fn node(&mut self) -> Result<TopologyNodeId, ProjectError> {
        allocate(&mut self.next_node).map(TopologyNodeId)
    }
    fn edge(&mut self) -> Result<TopologyEdgeId, ProjectError> {
        allocate(&mut self.next_edge).map(TopologyEdgeId)
    }
    fn face(&mut self) -> Result<TopologyFaceId, ProjectError> {
        allocate(&mut self.next_face).map(TopologyFaceId)
    }
    pub(super) fn merge_highwater(&mut self, other: &Self) {
        self.next_segment = self.next_segment.max(other.next_segment);
        self.next_node = self.next_node.max(other.next_node);
        self.next_edge = self.next_edge.max(other.next_edge);
        self.next_face = self.next_face.max(other.next_face);
    }
}
const KERNEL_VERSION: u32 = 1;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentLineage {
    pub previous: CurveSegmentId,
    pub descendants: Vec<CurveSegmentId>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeometryV2 {
    pub kernel_version: u32,
    #[serde(deserialize_with = "unique_authors")]
    pub paths: BTreeMap<EntityId, PathAuthor>,
    #[serde(deserialize_with = "unique_authors")]
    pub regions: BTreeMap<EntityId, RegionAuthor>,
    pub network: PathNetwork,
    pub site_region: Option<EntityId>,
    pub exclusions: Vec<EntityId>,
    pub counters: TopologyCounters,
    pub segment_lineage: Vec<SegmentLineage>,
    pub modified_ids: BTreeSet<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_receipt: Option<MigrationReceipt>,
}
fn unique_authors<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<BTreeMap<EntityId, T>, D::Error> {
    struct Unique<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Unique<T> {
        type Value = BTreeMap<EntityId, T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("unique canonical author IDs")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((id, v)) = map.next_entry::<EntityId, T>()? {
                if out.insert(id, v).is_some() {
                    return Err(serde::de::Error::custom("duplicate canonical author ID"));
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Unique(std::marker::PhantomData))
}
impl Default for GeometryV2 {
    fn default() -> Self {
        Self {
            kernel_version: KERNEL_VERSION,
            paths: BTreeMap::new(),
            regions: BTreeMap::new(),
            network: PathNetwork::default(),
            site_region: None,
            exclusions: vec![],
            counters: TopologyCounters::default(),
            segment_lineage: vec![],
            modified_ids: BTreeSet::new(),
            migration_receipt: None,
        }
    }
}
impl GeometryV2 {
    pub fn path(&self, id: EntityId) -> Option<&PathAuthor> {
        self.paths
            .get(&id)
            .or_else(|| self.paths.values().find(|p| p.axis_id == id))
    }
    pub fn region(&self, id: EntityId) -> Option<&RegionAuthor> {
        self.regions.get(&id).or_else(|| {
            self.regions
                .values()
                .find(|r| r.boundary_id == id || r.aliases.contains(&id))
        })
    }
    pub fn owns_geometry(&self, id: EntityId) -> bool {
        self.paths.values().any(|p| p.axis_id == id)
            || self.regions.values().any(|r| r.boundary_id == id)
    }
    pub fn owns_object(&self, id: EntityId) -> bool {
        self.path(id).is_some() || self.region(id).is_some()
    }
    fn region_key(&self, id: EntityId) -> Result<EntityId, ProjectError> {
        self.region(id)
            .map(|p| p.object_id)
            .ok_or(ProjectError::Missing(id))
    }
    fn path_key(&self, id: EntityId) -> Result<EntityId, ProjectError> {
        self.path(id)
            .map(|p| p.object_id)
            .ok_or(ProjectError::Missing(id))
    }
    pub fn policy() -> GeometryPolicy {
        GeometryPolicy::default()
    }
    fn mark(&mut self, object: EntityId, geometry: EntityId) {
        self.modified_ids.insert(object);
        self.modified_ids.insert(geometry);
    }
    fn rebuild(&mut self) -> Result<(), ProjectError> {
        self.rebuild_with_remaps(&[])
    }
    pub(super) fn rebuild_with_remaps(
        &mut self,
        remaps: &[SegmentLineage],
    ) -> Result<(), ProjectError> {
        if self.migration_receipt.as_ref().is_some_and(|r| !r.valid()) {
            return Err(err("Неверная квитанция исходного файла"));
        }
        if self.kernel_version != KERNEL_VERSION {
            return Err(err("Неподдерживаемая версия ядра Geometry 2.0"));
        }
        if [
            self.counters.next_segment,
            self.counters.next_node,
            self.counters.next_edge,
            self.counters.next_face,
        ]
        .contains(&0)
        {
            return Err(err("Неверные счётчики стабильных ID"));
        }
        if self.segment_lineage.len() > 200_000
            || self
                .segment_lineage
                .iter()
                .map(|r| r.descendants.len())
                .sum::<usize>()
                > 200_000
            || self.segment_lineage.iter().any(|r| {
                r.previous.0 == 0
                    || r.previous.0 >= self.counters.next_segment
                    || r.descendants.iter().copied().collect::<BTreeSet<_>>().len()
                        != r.descendants.len()
                    || r.descendants
                        .iter()
                        .any(|id| id.0 == 0 || id.0 >= self.counters.next_segment)
            })
        {
            return Err(err("Неверная история сегментов"));
        }
        if self.paths.len() > 4096 || self.regions.len() > 20_000 {
            return Err(err("Слишком много объектов Geometry 2.0"));
        }
        let mut ids = BTreeSet::new();
        for p in self.paths.values() {
            p.curve.validate().map_err(kerr)?;
            p.width.validate().map_err(kerr)?;
            if p.segment_ids.len() != p.curve.segments.len()
                || p.segment_ids
                    .iter()
                    .any(|id| id.0 == 0 || id.0 >= self.counters.next_segment || !ids.insert(*id))
            {
                return Err(err("Неверные ID сегментов кривой"));
            }
        }
        for r in self.regions.values_mut() {
            r.region.validate().map_err(kerr)?;
            if r.region.canonicalized().map_err(kerr)? != r.region {
                return Err(err("Неканонический порядок колец области"));
            }
            r.area_m2 = r.region.area_m2();
            r.triangles = kernel::triangulate(&kernel::MultiRegion2 {
                regions: vec![r.region.clone()],
            })
            .map_err(kerr)?;
        }
        if self
            .site_region
            .is_some_and(|id| !self.regions.contains_key(&id))
            || self
                .exclusions
                .iter()
                .any(|id| !self.regions.contains_key(id))
            || self
                .exclusions
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .len()
                != self.exclusions.len()
            || self
                .site_region
                .is_some_and(|id| self.exclusions.contains(&id))
        {
            return Err(err("Неверная ссылка на границу/исключения"));
        }
        let old = self.network.clone();
        self.network = topology::derive(self, &old, remaps)?;
        Ok(())
    }
    /// Validate persisted canonical topology against author geometry; then fill
    /// skipped runtime triangulation caches from validated regions. Never silently
    /// rebuild different IDs or accept tampered compatibility geometry on load.
    pub(super) fn hydrate_validate(&mut self, file: &ProjectFile) -> Result<(), ProjectError> {
        self.validate_compat(file)?;
        let snapshot = serde_json::to_value(&*self)?;
        self.rebuild()?;
        if serde_json::to_value(&*self)? != snapshot {
            return Err(err(
                "Сохранённая топология Geometry 2.0 не соответствует авторской геометрии/ID",
            ));
        }
        Ok(())
    }
    pub(super) fn validate_compat(&self, file: &ProjectFile) -> Result<(), ProjectError> {
        let mut shape_ids = BTreeSet::new();
        let mut object_ids = BTreeSet::new();
        for (&key, p) in &self.paths {
            if key != p.object_id
                || key == 0
                || !shape_ids.insert(p.axis_id)
                || !object_ids.insert(key)
                || !p.material.valid(file)
            {
                return Err(err("Неверная ссылка дорожки Geometry 2.0"));
            }
            let shape = compat_curve(&p.curve)?;
            if file.entities.get(&p.axis_id).map(|e| &e.shape) != Some(&shape) {
                return Err(err(format!(
                    "Несовпадение совместимой оси №{} и авторской кривой",
                    p.axis_id
                )));
            }
            let width = first_width(&p.width)?;
            let native = matches!(file.record(key),Some(Artifact::ConceptPath{path})if path.axis==p.axis_id && path.width_m==width);
            if native {
                native_width(&p.width)?;
            } else if p.width.knots.iter().any(|k| k.width_m > 1000.) {
                return Err(err("Ширина исходного пути участка превышает предел 1000 м"));
            }
            let legacy = key == p.axis_id
                && file
                    .site
                    .as_ref()
                    .is_some_and(|s| s.paths.iter().any(|r| r.entity == key && r.width == width));
            if !native && !legacy {
                return Err(err("Дорожка потеряла семантический исходный ID"));
            }
            if file.site.as_ref().is_some_and(|s| {
                s.paths
                    .iter()
                    .any(|r| r.entity == p.axis_id && r.width != width)
            }) {
                return Err(err("Несовпадение ширины совместимого пути участка"));
            }
        }
        for (&key, r) in &self.regions {
            if key != r.object_id
                || key == 0
                || !shape_ids.insert(r.boundary_id)
                || !object_ids.insert(key)
                || !r.material.valid(file)
            {
                return Err(err("Неверная ссылка области Geometry 2.0"));
            }
            if !matches!(file.entities.get(&r.boundary_id).map(|e|&e.shape),Some(Shape::Polygon{vertices})if ring_equivalent(vertices,&r.region.outer))
            {
                return Err(err(format!(
                    "Несовпадение совместимой границы №{} и авторской области",
                    r.boundary_id
                )));
            }
            let kind = region_reference(file, key);
            let site =
                key == r.boundary_id && file.site.as_ref().is_some_and(|s| s.boundary == key);
            if !matches!(kind,Some((id,role))if id==r.boundary_id&&role==r.role)
                && !(site && r.role == RegionRole::SiteBoundary)
            {
                return Err(err("Область потеряла семантический исходный ID"));
            }
            for id in &r.aliases {
                if *id == key
                    || !object_ids.insert(*id)
                    || !(region_reference(file, *id).is_some_and(|(b, _)| b == r.boundary_id)
                        || (*id == r.boundary_id
                            && file.site.as_ref().is_some_and(|s| s.boundary == *id)))
                {
                    return Err(err("Неверная связанная область Geometry 2.0"));
                }
            }
        }
        // Every semantic legacy geometry is represented once in schema 16.
        for (id, a) in &file.records {
            match a {
                Artifact::ConceptPath { path } => {
                    if !self.path(*id).is_some_and(|p| p.axis_id == path.axis) {
                        return Err(err("Пропущена семантическая дорожка"));
                    }
                }
                Artifact::Surface { .. }
                | Artifact::Paving { .. }
                | Artifact::GroundCover { .. }
                    if self.region(*id).is_none() =>
                {
                    return Err(err("Пропущена семантическая область"));
                }
                _ => {}
            }
        }
        if let Some(s) = &file.site
            && (self.region(s.boundary).is_none()
                || s.paths.iter().any(|p| self.path(p.entity).is_none()))
        {
            return Err(err("Пропущена геометрия участка"));
        }
        Ok(())
    }
}
fn region_reference(file: &ProjectFile, id: EntityId) -> Option<(EntityId, RegionRole)> {
    match file.record(id)? {
        Artifact::Surface { surface } => Some((surface.boundary, RegionRole::Surface)),
        Artifact::Paving { paving } => Some((paving.boundary, RegionRole::Paving)),
        Artifact::GroundCover { cover } => Some((cover.boundary, RegionRole::GroundCover)),
        _ => None,
    }
}
fn err(s: impl Into<String>) -> ProjectError {
    ProjectError::GeometryV2(s.into())
}
fn kerr(e: kernel::V2Error) -> ProjectError {
    use kernel::V2Error::*;
    err(match e {
        NonFinite => "Некорректные координаты".into(),
        CoordinateRange => "Слишком большой локальный диапазон координат".into(),
        InvalidPolicy => "Неверная политика точности".into(),
        TooFewVertices => "Недостаточно разных точек".into(),
        ShortEdge { ring, edge } => format!("Контур {ring}, ребро {edge}: слишком короткое"),
        Degenerate { ring } => format!("Контур {ring}: нулевая площадь"),
        SelfIntersection { ring, edge, other } => {
            format!("Контур {ring}: пересечение рёбер {edge} и {other}")
        }
        RingsTouch { ring, other } => format!("Контуры {ring} и {other} пересекаются или касаются"),
        HoleOutside { hole } => format!("Отверстие {hole} не внутри области"),
        HolesOverlap { hole, other } => format!("Отверстия {hole} и {other} пересекаются"),
        RegionsOverlap { region, other } => format!("Области {region} и {other} перекрываются"),
        InvalidSegment { segment, reason } => format!("Сегмент {segment}: {reason}"),
        InvalidArc => "Дуга: центр, радиус и концы не согласованы".into(),
        InvalidParameter => "Неверный параметр кривой".into(),
        InvalidClosure => "Замкните кривую точным совпадением концов".into(),
        InvalidWidth => "Неверная ширина".into(),
        InvalidWidthKnot { knot } => format!("Узел ширины {knot}: неверная станция"),
        ClosedWidthMismatch => "Начальная и конечная ширина замкнутой кривой различаются".into(),
        SampleBudget => "Превышен бюджет точной аппроксимации".into(),
        WorkBudget => "Превышен бюджет топологии".into(),
        Precision(reason) => format!("Нельзя гарантировать точность: {reason}"),
        Triangulation(reason) => format!("Не удалось триангулировать: {reason}"),
    })
}

fn first_width(w: &WidthProfile) -> Result<f64, ProjectError> {
    w.validate().map_err(kerr)?;
    Ok(w.knots
        .first()
        .ok_or_else(|| err("Нет профиля ширины"))?
        .width_m)
}
fn native_width(w: &WidthProfile) -> Result<f64, ProjectError> {
    let m = first_width(w)?;
    if w.knots.iter().any(|k| !ConceptPath::valid_width(k.width_m)) {
        return Err(err("Ширина дорожки должна быть 0,5–20 м"));
    }
    Ok(m)
}
/// Legacy polygon order is kept byte-exact on migration (generated graph
/// passports compare original order); the canonical ring itself is normalized.
/// A cyclic shift or reversed winding is the same boundary, never a new shape.
fn ring_equivalent(a: &[Point2], b: &[Point2]) -> bool {
    a.len() == b.len()
        && a.first().is_some_and(|p| {
            b.iter().enumerate().any(|(i, q)| {
                p == q && (0..a.len()).all(|j| a[j] == b[(i + j) % b.len()])
                    || p == q && (0..a.len()).all(|j| a[j] == b[(i + b.len() - j) % b.len()])
            })
        })
}

fn compat_curve(curve: &CurvePath) -> Result<Shape, ProjectError> {
    let flattened = kernel::flatten(curve, &GeometryV2::policy()).map_err(kerr)?;
    let mut vertices: Vec<Point2> = Vec::new();
    for p in flattened.points {
        if vertices
            .last()
            .is_none_or(|q| q.distance(p.xy) >= geometry::TOLERANCE_M)
        {
            vertices.push(p.xy)
        }
    }
    // Legacy compatibility only: ensure exact end, even if an adaptive sample
    // was within 1mm. Author curve and network retain every precise segment.
    let end = curve
        .segments
        .last()
        .ok_or_else(|| err("Пустая кривая"))?
        .end();
    if vertices.last() != Some(&end) {
        if vertices
            .last()
            .is_some_and(|p| p.distance(end) < geometry::TOLERANCE_M)
        {
            vertices.pop();
        }
        vertices.push(end)
    }
    let s = Shape::Polyline { vertices };
    s.validate()?;
    Ok(s)
}
#[derive(Clone, Debug)]
pub struct PathDraft {
    pub label: String,
    pub curve: CurvePath,
    pub width: WidthProfile,
    pub material: MaterialRef,
    pub priority: i32,
}
#[derive(Clone, Debug)]
pub struct RegionDraft {
    pub label: String,
    pub note: Option<EntityId>,
    pub tint: [u8; 3],
    pub region: Region2,
    pub material: MaterialRef,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentAssignment {
    pub existing: Option<CurveSegmentId>,
    pub parent: Option<CurveSegmentId>,
}
#[derive(Clone, Debug)]
pub enum GeometryCommand {
    CreateCurvePath(PathDraft),
    ReplaceCurve {
        object_id: EntityId,
        curve: CurvePath,
        segments: Vec<SegmentAssignment>,
    },
    SetWidthProfile {
        object_id: EntityId,
        width: WidthProfile,
    },
    CreateRegion(RegionDraft),
    ReplaceRegion {
        object_id: EntityId,
        region: Region2,
    },
    SetMaterialPriority {
        object_id: EntityId,
        material: MaterialRef,
        priority: i32,
    },
    SetRegionClip {
        site_region: Option<EntityId>,
        exclusions: Vec<EntityId>,
    },
    MoveSharedNode {
        node_id: TopologyNodeId,
        xy: Point2,
    },
    /// Delete only an independent native ConceptPath/Surface by exact owner ID.
    /// Never cascade or delete shared, derived, generated, or surveyed data.
    DeleteAuthor {
        object_id: EntityId,
    },
}
#[derive(Clone, Debug)]
pub struct GeometryPreview {
    pub expected_revision: u64,
    pub selected_id: EntityId,
    pub candidate: GeometryV2,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationReceipt {
    pub source_schema: u32,
    pub source_sha256: String,
    pub source_size_bytes: u64,
}
impl MigrationReceipt {
    fn valid(&self) -> bool {
        (1..=LEGACY_SCHEMA_MAX).contains(&self.source_schema)
            && self.source_size_bytes > 0
            && self.source_sha256.len() == 64
            && self.source_sha256.bytes().all(|c| c.is_ascii_hexdigit())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationReport {
    pub from_schema: u32,
    pub to_schema: u32,
    pub paths: usize,
    pub regions: usize,
    pub nodes: usize,
    pub edges: usize,
    pub faces: usize,
    pub preserved_entities: usize,
    pub preserved_records: usize,
    pub alias_count: usize,
    pub warnings: Vec<String>,
}

/// History stores only canonical data + changed compatibility projections, not
/// full source layers/embedded photo bytes or unrelated record copies.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GeometryPatch {
    geometry: GeometryV2,
    entities: Vec<(EntityId, Option<Entity>)>,
    records: Vec<(EntityId, Option<Artifact>)>,
    site: Option<Option<Box<SiteSettings>>>,
    composition: Option<Option<Box<composition::CompositionStateV1>>>,
}
impl GeometryPatch {
    pub(super) fn apply(&self, file: &mut ProjectFile) {
        let mut geo = self.geometry.clone();
        if let Some(current) = &file.geometry_v2 {
            geo.counters.merge_highwater(&current.counters)
        }
        file.geometry_v2 = Some(geo);
        if let Some(snapshot) = &self.composition {
            let mut composition = snapshot.as_deref().cloned();
            if let (Some(next), Some(current)) = (&mut composition, &file.composition_v1) {
                next.merge_highwater(current);
            }
            file.composition_v1 = composition;
        }
        for (id, e) in &self.entities {
            if let Some(e) = e {
                file.entities.insert(*id, e.clone());
            } else {
                file.entities.remove(id);
            }
        }
        for (id, a) in &self.records {
            match (file.records.binary_search_by_key(id, |r| r.0), a) {
                (Ok(i), Some(a)) => file.records[i].1 = a.clone(),
                (Ok(i), None) => {
                    file.records.remove(i);
                }
                (Err(i), Some(a)) => file.records.insert(i, (*id, a.clone())),
                (Err(_), None) => {}
            }
        }
        if let Some(site) = &self.site {
            file.site = site.as_deref().cloned();
        }
        file.sync_schema();
    }
}
impl Project {
    pub fn schema_version(&self) -> u32 {
        self.file.schema_version
    }
    pub fn geometry_v2_view(&self) -> Option<&GeometryV2> {
        self.file.geometry_v2.as_ref()
    }
    pub fn network_snapshot(&self) -> Option<&PathNetwork> {
        self.geometry_v2_view().map(|g| &g.network)
    }
    pub fn new_v2(crs: Crs, origin: Point2) -> Result<Self, ProjectError> {
        let mut p = Self::new(crs, origin)?;
        p.file.geometry_v2 = Some(GeometryV2::default());
        p.file.sync_schema();
        Ok(p)
    }
    /// Convert a clone only. The caller must exclusively save to a new path and
    /// preserve original raw bytes/hash. This method has no filesystem effects.
    pub fn migrate_geometry_copy(&self) -> Result<(Project, MigrationReport), ProjectError> {
        if self.file.geometry_v2.is_some() {
            return Err(err("Проект уже Geometry 2.0"));
        }
        let mut g = GeometryV2::default();
        let mut warnings = Vec::new();
        for (id, p) in self.concept_paths() {
            migrate_path(&mut g, &self.file, id, p.axis, p.width_m)?;
        }
        if let Some(site) = self.site() {
            for p in &site.paths {
                if let Some(author) = g.path(p.entity) {
                    if first_width(&author.width)? != p.width {
                        return Err(err(format!(
                            "Конфликт ширины общей оси №{}; сначала разрешите в исходной копии",
                            p.entity
                        )));
                    }
                    warnings.push(format!(
                        "Ось №{} совместно используется участком и концепцией",
                        p.entity
                    ));
                } else {
                    migrate_path(&mut g, &self.file, p.entity, p.entity, p.width)?;
                }
            }
        }
        for (id, _) in self.records() {
            if let Some((boundary, role)) = region_reference(&self.file, *id) {
                migrate_region(&mut g, &self.file, *id, boundary, role)?;
            }
        }
        if let Some(site) = self.site() {
            let key = migrate_region(
                &mut g,
                &self.file,
                site.boundary,
                site.boundary,
                RegionRole::SiteBoundary,
            )?;
            g.site_region = Some(key);
        }
        if !self.design_graph().is_empty() {
            warnings.push(
                "Устаревший граф и ожидаемые результаты сохранены; применение генератора ждёт P3"
                    .into(),
            );
        }
        warnings.push("Отдельные исходные контуры не объявлены отверстиями или запретными зонами автоматически".into());
        g.rebuild()?;
        g.validate_compat(&self.file)?;
        let report = MigrationReport {
            from_schema: self.schema_version(),
            to_schema: GEOMETRY_SCHEMA,
            paths: g.paths.len(),
            regions: g.regions.len(),
            nodes: g.network.nodes.len(),
            edges: g.network.edges.len(),
            faces: g.network.faces.len(),
            preserved_entities: self.file.entities.len(),
            preserved_records: self.file.records.len(),
            alias_count: g.regions.values().map(|r| r.aliases.len()).sum(),
            warnings,
        };
        let mut file = self.file.clone();
        file.geometry_v2 = Some(g);
        file.schema_version = SCHEMA_VERSION;
        Ok((Self::from_file(file)?, report))
    }
    pub fn migrate_geometry_copy_with_receipt(
        &self,
        receipt: MigrationReceipt,
    ) -> Result<(Project, MigrationReport), ProjectError> {
        if !receipt.valid() {
            return Err(err("Неверные данные исходного файла"));
        }
        let (mut p, mut report) = self.migrate_geometry_copy()?;
        report.from_schema = receipt.source_schema;
        p.file
            .geometry_v2
            .as_mut()
            .expect("migrated geometry")
            .migration_receipt = Some(receipt);
        Ok((p, report))
    }
    fn stage_geometry(
        &self,
        revision: u64,
        cmd: GeometryCommand,
    ) -> Result<(ProjectFile, EntityId), ProjectError> {
        if revision != self.revision() {
            return Err(err("Чертёж изменился; обновите предпросмотр"));
        }
        let mut file = self.file.clone();
        let mut g = file
            .geometry_v2
            .take()
            .ok_or_else(|| err("Сначала создайте копию Geometry 2.0"))?;
        let old_lineage_len = g.segment_lineage.len();
        let id = apply_author(&mut file, &mut g, cmd)?;
        let remaps = g.segment_lineage[old_lineage_len..].to_vec();
        g.rebuild_with_remaps(&remaps)?;
        g.validate_compat(&file)?;
        file.geometry_v2 = Some(g);
        file.sync_schema();
        file.validate_records()?;
        if !file.design_graph.valid_in(&file) {
            return Err(err("Правка нарушает ссылки существующего графа"));
        }
        if let Some(site) = &file.site {
            site.validate(
                |id| file.entities.get(&id).map(|e| &e.shape),
                file.frame.origin,
            )
            .map_err(ProjectError::InvalidSite)?;
        }
        Ok((file, id))
    }
    pub fn preview_geometry(
        &self,
        expected_revision: u64,
        command: GeometryCommand,
    ) -> Result<GeometryPreview, ProjectError> {
        let (f, id) = self.stage_geometry(expected_revision, command)?;
        Ok(GeometryPreview {
            expected_revision,
            selected_id: id,
            candidate: f.geometry_v2.expect("staged canonical geometry"),
        })
    }
    pub fn commit_geometry(
        &mut self,
        expected_revision: u64,
        command: GeometryCommand,
    ) -> Result<Delta, ProjectError> {
        let (f, id) = self.stage_geometry(expected_revision, command)?;
        self.commit_staged_geometry(f, id)
    }
    pub(super) fn commit_staged_geometry(
        &mut self,
        f: ProjectFile,
        id: EntityId,
    ) -> Result<Delta, ProjectError> {
        let rev = self.next_revision()?;
        let before_g = self.file.geometry_v2.as_ref().expect("validated staging");
        let after_g = f.geometry_v2.as_ref().expect("validated staging");
        let ids = self
            .file
            .entities
            .keys()
            .chain(f.entities.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        let record_ids = self
            .file
            .records
            .iter()
            .chain(f.records.iter())
            .map(|r| r.0)
            .collect::<BTreeSet<_>>();
        let eids = ids
            .into_iter()
            .filter(|id| self.file.entities.get(id) != f.entities.get(id))
            .collect::<Vec<_>>();
        let rids = record_ids
            .into_iter()
            .filter(|id| self.file.record(*id) != f.record(*id))
            .collect::<Vec<_>>();
        let site_changed = self.file.site != f.site;
        let composition_changed = self.file.composition_v1 != f.composition_v1;
        if !composition_changed
            && before_g == after_g
            && eids.is_empty()
            && rids.is_empty()
            && !site_changed
            && self.file.next_id == f.next_id
        {
            return Ok(Delta {
                revision: self.revision(),
                id,
                entity: self.get(id).cloned(),
                site_changed: false,
            });
        }
        let patch = |file: &ProjectFile, g: &GeometryV2| GeometryPatch {
            geometry: g.clone(),
            entities: eids
                .iter()
                .map(|id| (*id, file.entities.get(id).cloned()))
                .collect(),
            records: rids
                .iter()
                .map(|id| (*id, file.record(*id).cloned()))
                .collect(),
            site: site_changed.then(|| file.site.clone().map(Box::new)),
            composition: composition_changed.then(|| file.composition_v1.clone().map(Box::new)),
        };
        let edit = Edit::GeometryV2 {
            before: Box::new(patch(&self.file, before_g)),
            after: Box::new(patch(&f, after_g)),
            id,
        };
        self.file.next_id = f.next_id;
        Ok(self.commit_edit(edit, rev))
    }
    /// Existing P1 detailed commands (including frozen catalog bindings) are
    /// converted through a staged legacy operation, then their new semantic
    /// boundary is registered in the same canonical transaction. A hole in
    /// the source stays a hole, not an outer-only clone.
    pub(super) fn execute_legacy_create_v2(&mut self, cmd: Command) -> Result<Delta, ProjectError> {
        let mut f = self.file.clone();
        let mut g = f
            .geometry_v2
            .take()
            .ok_or_else(|| err("Нет Geometry 2.0"))?;
        f.sync_schema();
        let mut staged = Project {
            file: f,
            revision: self.revision,
            undo: vec![],
            redo: vec![],
        };
        let old_len = staged.file.records.len();
        let detail_source = match &cmd {
            Command::CreateDetailedPaving(d) => Some(d.source_surface),
            Command::CreateGroundCover(d) => Some(d.source_surface),
            _ => None,
        };
        let new_site = matches!(&cmd, Command::SetSite(_));
        let _ = staged.execute(cmd)?;
        let mut f = staged.file;
        let mut selected = 0;
        if new_site {
            let site = f.site.as_ref().ok_or_else(|| err("Нет нового участка"))?;
            let key = migrate_region(
                &mut g,
                &f,
                site.boundary,
                site.boundary,
                RegionRole::SiteBoundary,
            )?;
            g.site_region = Some(key);
            for path in &site.paths {
                if let Some(p) = g.path(path.entity) {
                    if first_width(&p.width)? != path.width {
                        return Err(err("Конфликт ширины общей оси"));
                    }
                } else {
                    migrate_path(&mut g, &f, path.entity, path.entity, path.width)?;
                }
            }
        } else {
            let (id, a) = f
                .records
                .get(old_len)
                .ok_or_else(|| err("Новый авторский объект отсутствует"))?;
            selected = *id;
            if let Artifact::ConceptPath { path } = a {
                migrate_path(&mut g, &f, *id, path.axis, path.width_m)?;
            } else if let Some((boundary, role)) = region_reference(&f, *id) {
                let key = migrate_region(&mut g, &f, *id, boundary, role)?;
                if let Some(source) = detail_source {
                    let region = g
                        .region(source)
                        .ok_or_else(|| err("Нет канонической области источника"))?
                        .region
                        .clone();
                    g.regions.get_mut(&key).unwrap().region = region;
                }
            } else {
                return Err(err("Неизвестный тип авторского объекта"));
            }
        }
        g.rebuild()?;
        g.validate_compat(&f)?;
        f.geometry_v2 = Some(g);
        f.sync_schema();
        f.validate_records()?;
        if !f.design_graph.valid_in(&f) {
            return Err(err("Неверные ссылки существующего графа"));
        }
        self.commit_staged_geometry(f, selected)
    }
    pub(super) fn guard_v2_legacy_command(&self, cmd: &Command) -> Result<(), ProjectError> {
        let g = self.geometry_v2_view().expect("canonical project");
        let blocked = match cmd {
            Command::Replace { id, .. } | Command::Transform { id, .. } | Command::Delete(id) => {
                g.owns_geometry(*id)
            }
            Command::Append(
                Artifact::ConceptPath { .. }
                | Artifact::Surface { .. }
                | Artifact::Paving { .. }
                | Artifact::GroundCover { .. },
            ) => true,
            Command::ReplaceRecord {
                id,
                item: Artifact::ConceptPath { path },
            } => g.path(*id).is_some_and(|p| {
                path.axis != p.axis_id || first_width(&p.width).ok() != Some(path.width_m)
            }),
            Command::ReplaceRecord { id, item } if g.region(*id).is_some() => {
                region_reference(&self.file, *id).is_some_and(|(b, role)| match item {
                    Artifact::Surface { surface } => {
                        role != RegionRole::Surface || b != surface.boundary
                    }
                    Artifact::Paving { paving } => {
                        role != RegionRole::Paving || b != paving.boundary
                    }
                    Artifact::GroundCover { cover } => {
                        role != RegionRole::GroundCover || b != cover.boundary
                    }
                    _ => true,
                })
            }
            Command::SetSite(s) => match (self.site(), s.as_deref()) {
                (Some(old), Some(new)) => {
                    old.boundary != new.boundary || old.paths != new.paths || old.graph != new.graph
                }
                (None, None) => false,
                _ => true,
            },
            _ => false,
        };
        if blocked {
            return Err(err(
                "Совместимая геометрия только для чтения; изменяйте авторскую кривую, область или сеть Geometry 2.0",
            ));
        }
        Ok(())
    }
}
fn migrate_path(
    g: &mut GeometryV2,
    file: &ProjectFile,
    id: EntityId,
    axis: EntityId,
    width: f64,
) -> Result<(), ProjectError> {
    let Some(Shape::Polyline { vertices }) = file.entities.get(&axis).map(|e| &e.shape) else {
        return Err(err("Неизвестный тип исходной оси"));
    };
    let closed = vertices.len() >= 4 && vertices.first() == vertices.last();
    let curve = CurvePath::from_polyline(vertices, closed).map_err(kerr)?;
    let mut segment_ids = Vec::new();
    for _ in &curve.segments {
        segment_ids.push(g.counters.segment()?)
    }
    let width = WidthProfile::constant(width);
    first_width(&width)?;
    g.paths.insert(
        id,
        PathAuthor {
            object_id: id,
            axis_id: axis,
            curve,
            segment_ids,
            width,
            material: MaterialRef::LegacyUnknown,
            priority: 0,
        },
    );
    Ok(())
}
fn migrate_region(
    g: &mut GeometryV2,
    file: &ProjectFile,
    id: EntityId,
    boundary: EntityId,
    role: RegionRole,
) -> Result<EntityId, ProjectError> {
    if let Some(key) = g
        .regions
        .values()
        .find(|r| r.boundary_id == boundary)
        .map(|r| r.object_id)
    {
        let r = g.regions.get_mut(&key).unwrap();
        if key != id && !r.aliases.contains(&id) {
            r.aliases.push(id);
            r.aliases.sort_unstable();
        }
        return Ok(key);
    }
    let Some(Shape::Polygon { vertices }) = file.entities.get(&boundary).map(|e| &e.shape) else {
        return Err(err("Неизвестный тип исходной области"));
    };
    let region = Region2 {
        outer: vertices.clone(),
        holes: vec![],
    };
    region.validate().map_err(kerr)?;
    let region = region.canonicalized().map_err(kerr)?;
    g.regions.insert(
        id,
        RegionAuthor {
            object_id: id,
            boundary_id: boundary,
            aliases: vec![],
            role,
            region,
            material: MaterialRef::LegacyUnknown,
            triangles: vec![],
            area_m2: 0.,
        },
    );
    Ok(id)
}
fn reserve_pair(file: &mut ProjectFile) -> Result<(EntityId, EntityId), ProjectError> {
    let axis = file.next_id;
    let object = axis.checked_add(1).ok_or(ProjectError::IdExhausted)?;
    file.next_id = object.checked_add(1).ok_or(ProjectError::IdExhausted)?;
    Ok((axis, object))
}
fn sync_path(file: &mut ProjectFile, p: &PathAuthor) -> Result<(), ProjectError> {
    let shape = compat_curve(&p.curve)?;
    file.entities.insert(p.axis_id, Entity { shape });
    let width = first_width(&p.width)?;
    if let Ok(i) = file.records.binary_search_by_key(&p.object_id, |r| r.0)
        && let Artifact::ConceptPath { path } = &mut file.records[i].1
    {
        path.width_m = width;
    }
    if let Some(site) = &mut file.site {
        for r in &mut site.paths {
            if r.entity == p.axis_id {
                r.width = width;
            }
        }
    }
    Ok(())
}
fn delete_author(
    file: &mut ProjectFile,
    g: &mut GeometryV2,
    id: EntityId,
) -> Result<EntityId, ProjectError> {
    let (shape, is_path) = match file.record(id) {
        Some(Artifact::ConceptPath { path })
            if g.paths.get(&id).is_some_and(|p| p.axis_id == path.axis) =>
        {
            (path.axis, true)
        }
        Some(Artifact::Surface { surface })
            if g.regions.get(&id).is_some_and(|r| {
                r.role == RegionRole::Surface
                    && r.boundary_id == surface.boundary
                    && r.aliases.is_empty()
            }) =>
        {
            (surface.boundary, false)
        }
        _ => {
            return Err(err(
                "Можно удалить только отдельный авторский объект Концепции, не псевдоним или связанную деталь",
            ));
        }
    };
    if shape == id
        || file
            .site
            .as_ref()
            .is_some_and(|s| s.references(shape) || s.references(id))
        || g.site_region == Some(id)
        || g.exclusions.contains(&id)
        || g.paths
            .values()
            .any(|p| p.object_id != id && p.axis_id == shape)
        || g.regions.values().any(|r| {
            r.object_id != id
                && (r.boundary_id == shape || r.aliases.contains(&id) || r.aliases.contains(&shape))
        })
    {
        return Err(err(
            "Геометрия используется участком, исключением или другим авторским объектом; удаление запрещено",
        ));
    }
    if file
        .composition_v1
        .as_ref()
        .is_some_and(|state| state.protects(id, shape))
    {
        return Err(err(
            "Объект защищён композицией; сначала устраните связь или отсоедините результат",
        ));
    }
    let protected = |key| key == id || key == shape;
    use crate::design_graph::GraphNodeKind;
    if file.design_graph.nodes.iter().any(|node| match &node.kind {
        GraphNodeKind::Contour { surface: Some(key) } | GraphNodeKind::Axis { path: Some(key) } => {
            protected(*key)
        }
        _ => false,
    }) || file.design_graph.generated.iter().any(|record| {
        protected(record.key.surface)
            || protected(record.object_id)
            || protected(record.binding_id)
            || record.concept_id.is_some_and(protected)
            || record.boundary_id.is_some_and(protected)
            || record.expected.iter().any(|(key, _)| protected(*key))
    }) {
        return Err(err(
            "Объект связан с графом или сохранённым результатом генератора; удаление запрещено",
        ));
    }
    if file
        .records
        .iter()
        .any(|(other, a)| *other != id && !a.accepts_geometry(shape, None))
    {
        return Err(err(
            "Граница или ось используется другим объектом; удаление запрещено",
        ));
    }
    // Entire operation is performed in the private staged file. Removing the
    // exact owner record and its private shape must keep ALL other semantic
    // references valid (detail, planting mask, asset zone, catalog, Vision).
    file.records.retain(|(key, _)| *key != id);
    file.entities
        .remove(&shape)
        .ok_or(ProjectError::Missing(shape))?;
    file.validate_records()
        .map_err(|_| err("Есть связанные объекты или детали; сначала устраните связи"))?;
    if is_path {
        let removed = g.paths.remove(&id).ok_or(ProjectError::Missing(id))?;
        g.segment_lineage.extend(
            removed
                .segment_ids
                .into_iter()
                .map(|previous| SegmentLineage {
                    previous,
                    descendants: vec![],
                }),
        );
    } else {
        g.regions.remove(&id).ok_or(ProjectError::Missing(id))?;
    }
    g.modified_ids.remove(&id);
    g.modified_ids.remove(&shape);
    Ok(id)
}
pub(super) fn apply_author(
    file: &mut ProjectFile,
    g: &mut GeometryV2,
    c: GeometryCommand,
) -> Result<EntityId, ProjectError> {
    match c {
        GeometryCommand::DeleteAuthor { object_id } => delete_author(file, g, object_id),
        GeometryCommand::CreateCurvePath(d) => {
            if d.label.trim().is_empty() || !d.material.valid(file) {
                return Err(err("Неверные имя/материал дорожки"));
            }
            d.curve.validate().map_err(kerr)?;
            let w = native_width(&d.width)?;
            let (axis, id) = reserve_pair(file)?;
            let mut segments = Vec::new();
            for _ in &d.curve.segments {
                segments.push(g.counters.segment()?)
            }
            let p = PathAuthor {
                object_id: id,
                axis_id: axis,
                curve: d.curve,
                segment_ids: segments,
                width: d.width,
                material: d.material,
                priority: d.priority,
            };
            file.records.push((
                id,
                Artifact::ConceptPath {
                    path: ConceptPath {
                        axis,
                        width_m: w,
                        label: d.label,
                    },
                },
            ));
            sync_path(file, &p)?;
            g.paths.insert(id, p);
            Ok(id)
        }
        GeometryCommand::ReplaceCurve {
            object_id,
            curve,
            segments,
        } => {
            let key = g.path_key(object_id)?;
            curve.validate().map_err(kerr)?;
            if segments.len() != curve.segments.len() {
                return Err(err(
                    "Укажите стабильный ID или новый сегмент для каждой части кривой",
                ));
            }
            let old = g.paths[&key].segment_ids.clone();
            if g.paths[&key].curve == curve
                && segments
                    .iter()
                    .map(|s| s.existing)
                    .eq(old.iter().copied().map(Some))
                && segments.iter().all(|s| s.parent.is_none())
            {
                return Ok(key);
            }
            let mut used = BTreeSet::new();
            let mut ids = Vec::new();
            let mut lineage: BTreeMap<CurveSegmentId, Vec<CurveSegmentId>> = BTreeMap::new();
            for s in segments {
                if s.parent.is_some_and(|p| !old.contains(&p)) {
                    return Err(err("Сегмент-родитель не принадлежит кривой"));
                }
                let id = if let Some(id) = s.existing {
                    if !old.contains(&id) || !used.insert(id) {
                        return Err(err("Неверный или повторный ID сегмента"));
                    }
                    id
                } else {
                    g.counters.segment()?
                };
                if let Some(p) = s.parent {
                    lineage.entry(p).or_default().push(id);
                }
                ids.push(id);
            }
            for id in old {
                if !ids.contains(&id) || lineage.contains_key(&id) {
                    let children = lineage.remove(&id).unwrap_or_default();
                    let indexed = ids
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(_, part)| *part == id || children.contains(part))
                        .collect::<Vec<_>>();
                    if indexed.windows(2).any(|p| p[1].0 != p[0].0 + 1) {
                        return Err(err(
                            "Части разделённого сегмента должны идти подряд в авторской кривой",
                        ));
                    }
                    let descendants = indexed.into_iter().map(|(_, id)| id).collect::<Vec<_>>();
                    if descendants != vec![id] {
                        g.segment_lineage.push(SegmentLineage {
                            previous: id,
                            descendants,
                        });
                    }
                }
            }
            let p = g.paths.get_mut(&key).unwrap();
            p.curve = curve;
            p.segment_ids = ids;
            sync_path(file, p)?;
            let axis = p.axis_id;
            g.mark(key, axis);
            Ok(key)
        }
        GeometryCommand::SetWidthProfile { object_id, width } => {
            let key = g.path_key(object_id)?;
            let p = g.paths.get_mut(&key).unwrap();
            if p.object_id != p.axis_id {
                native_width(&width)?;
            } else {
                first_width(&width)?;
                if width.knots.iter().any(|k| k.width_m > 1000.) {
                    return Err(err("Ширина пути участка превышает 1000 м"));
                }
            }
            if p.width == width {
                return Ok(key);
            }
            p.width = width;
            sync_path(file, p)?;
            let axis = p.axis_id;
            g.mark(key, axis);
            Ok(key)
        }
        GeometryCommand::CreateRegion(d) => {
            if d.label.trim().is_empty()
                || !d.material.valid(file)
                || d.note
                    .is_some_and(|id| !matches!(file.record(id), Some(Artifact::Note { .. })))
            {
                return Err(err("Неверные имя/источник/материал области"));
            }
            d.region.validate().map_err(kerr)?;
            let region = d.region.canonicalized().map_err(kerr)?;
            let (boundary, id) = reserve_pair(file)?;
            let shape = Shape::Polygon {
                vertices: region.outer.clone(),
            };
            shape.validate()?;
            file.entities.insert(boundary, Entity { shape });
            file.records.push((
                id,
                Artifact::Surface {
                    surface: ConceptSurface {
                        boundary,
                        label: d.label,
                        note: d.note,
                        tint: d.tint,
                        texture_ref: None,
                        functional: None,
                    },
                },
            ));
            g.regions.insert(
                id,
                RegionAuthor {
                    object_id: id,
                    boundary_id: boundary,
                    aliases: vec![],
                    role: RegionRole::Surface,
                    region,
                    material: d.material,
                    triangles: vec![],
                    area_m2: 0.,
                },
            );
            Ok(id)
        }
        GeometryCommand::ReplaceRegion { object_id, region } => {
            region.validate().map_err(kerr)?;
            let region = region.canonicalized().map_err(kerr)?;
            let key = g.region_key(object_id)?;
            let r = g.regions.get_mut(&key).unwrap();
            if r.region == region {
                return Ok(key);
            }
            let b = r.boundary_id;
            // Hole-only edits leave the legacy outer projection byte/value-exact.
            if r.region.outer != region.outer {
                let shape = Shape::Polygon {
                    vertices: region.outer.clone(),
                };
                shape.validate()?;
                file.entities.insert(b, Entity { shape });
            }
            r.region = region;
            g.mark(key, b);
            Ok(key)
        }
        GeometryCommand::SetMaterialPriority {
            object_id,
            material,
            priority,
        } => {
            if !material.valid(file) {
                return Err(err("Материал отсутствует"));
            }
            if let Ok(id) = g.path_key(object_id) {
                let p = g.paths.get_mut(&id).unwrap();
                if p.material == material && p.priority == priority {
                    return Ok(id);
                }
                p.material = material;
                p.priority = priority;
                let axis = p.axis_id;
                g.mark(id, axis);
                Ok(id)
            } else {
                let id = g.region_key(object_id)?;
                if priority != 0 {
                    return Err(err(
                        "Приоритет пересечений действует только для сети дорожек",
                    ));
                }
                let r = g.regions.get_mut(&id).unwrap();
                if r.material == material {
                    return Ok(id);
                }
                r.material = material;
                let b = r.boundary_id;
                g.mark(id, b);
                Ok(id)
            }
        }
        GeometryCommand::SetRegionClip {
            site_region,
            exclusions,
        } => {
            g.site_region = site_region.map(|id| g.region_key(id)).transpose()?;
            g.exclusions = exclusions
                .into_iter()
                .map(|id| g.region_key(id))
                .collect::<Result<_, _>>()?;
            g.exclusions.sort_unstable();
            if g.exclusions.windows(2).any(|p| p[0] == p[1]) {
                return Err(err("Повторное исключение"));
            }
            Ok(g.site_region.unwrap_or(0))
        }
        GeometryCommand::MoveSharedNode { node_id, xy } => {
            if !xy.finite() {
                return Err(err("Неверные координаты узла"));
            }
            let node = g
                .network
                .nodes
                .iter()
                .find(|n| n.id == node_id)
                .ok_or_else(|| err("Узел не найден"))?
                .clone();
            let mut affected = BTreeSet::new();
            for e in g
                .network
                .edges
                .iter()
                .filter(|e| e.a == node_id || e.b == node_id)
            {
                if (e.a == node_id && e.t0 > 1e-8) || (e.b == node_id && e.t1 < 1. - 1e-8) {
                    return Err(err(
                        "Узел пересечения внутри кривой: сначала разделите авторские сегменты",
                    ));
                }
            }
            for rel in node.relations {
                if let NodeRelation::Endpoint { source, end } = rel {
                    let p = g
                        .paths
                        .get_mut(&source.object_id)
                        .ok_or_else(|| err("Автор узла не найден"))?;
                    let i = p
                        .segment_ids
                        .iter()
                        .position(|id| *id == source.segment_id)
                        .ok_or_else(|| err("Сегмент узла не найден"))?;
                    if end {
                        set_end(&mut p.curve.segments[i], xy);
                        if i + 1 == p.curve.segments.len() && p.curve.closed {
                            p.curve.start = xy;
                        }
                    } else if i == 0 {
                        p.curve.start = xy;
                        if p.curve.closed {
                            set_end(p.curve.segments.last_mut().unwrap(), xy);
                        }
                    } else {
                        set_end(&mut p.curve.segments[i - 1], xy);
                    }
                    affected.insert(p.object_id);
                }
            }
            if affected.is_empty() {
                return Err(err("Нет редактируемых авторских концов узла"));
            }
            for id in &affected {
                let p = &g.paths[id];
                sync_path(file, p)?;
                let axis = p.axis_id;
                g.mark(*id, axis);
            }
            Ok(*affected.first().unwrap())
        }
    }
}
fn set_end(s: &mut CurveSegment, xy: Point2) {
    match s {
        CurveSegment::Line { end }
        | CurveSegment::Arc { end, .. }
        | CurveSegment::Cubic { end, .. } => *end = xy,
    }
}
#[cfg(test)]
mod tests;
