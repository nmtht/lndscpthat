//! Authoritative Concept/Detail design graph. It is separate from the older
//! terrain graph: its outputs are read-only proposals until explicitly applied.
//! Stable cell keys own only the records this graph created, never manual work.
use super::*;
use crate::catalog::{CatalogBinding, CatalogSnapshot};
use std::collections::{BTreeMap, BTreeSet};
use terrain::PathDesign;
use vegetation::{PlantKind, ScatterSettings, scatter};

pub type NodeId = u64;
const MAX_NODES: usize = 256;
const MAX_CELLS: u64 = 50_000;
const MAX_POINTS: usize = 5_000;
const MAX_OWNED: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphPort {
    Region,
    Axis,
    Exclusion,
    Field,
    PlantPalette,
    PavingStyle,
    Plants,
    Paving,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GraphNodeKind {
    Contour {
        surface: Option<EntityId>,
    },
    Axis {
        path: Option<EntityId>,
    },
    PathExclusion {
        clearance_m: f64,
    },
    Field {
        seed: u64,
        spacing_m: f64,
        density: f64,
    },
    Exclude,
    PlantCatalog {
        catalog: Option<EntityId>,
    },
    Mix {
        seed: u64,
        weight: f64,
    },
    Planting,
    PavingCatalog {
        catalog: Option<EntityId>,
    },
    PavingLayout,
}
impl GraphNodeKind {
    pub fn output(&self) -> GraphPort {
        match self {
            Self::Contour { .. } => GraphPort::Region,
            Self::Axis { .. } => GraphPort::Axis,
            Self::PathExclusion { .. } => GraphPort::Exclusion,
            Self::Field { .. } | Self::Exclude => GraphPort::Field,
            Self::PlantCatalog { .. } | Self::Mix { .. } => GraphPort::PlantPalette,
            Self::Planting => GraphPort::Plants,
            Self::PavingCatalog { .. } => GraphPort::PavingStyle,
            Self::PavingLayout => GraphPort::Paving,
        }
    }
    pub fn inputs(&self) -> &'static [GraphPort] {
        match self {
            Self::PathExclusion { .. } => &[GraphPort::Axis],
            Self::Field { .. } => &[GraphPort::Region],
            Self::Exclude => &[GraphPort::Field, GraphPort::Exclusion],
            Self::Mix { .. } => &[GraphPort::PlantPalette, GraphPort::PlantPalette],
            Self::Planting => &[GraphPort::Field, GraphPort::PlantPalette],
            Self::PavingLayout => &[GraphPort::Region, GraphPort::PavingStyle],
            _ => &[],
        }
    }
    fn valid(&self) -> bool {
        match self {
            Self::PathExclusion { clearance_m } => (0. ..=30.).contains(clearance_m),
            Self::Field {
                spacing_m, density, ..
            } => (1. ..=30.).contains(spacing_m) && (0. ..=1.).contains(density),
            Self::Mix { weight, .. } => (0. ..=1.).contains(weight),
            Self::Contour { surface } => *surface != Some(0),
            Self::Axis { path } => *path != Some(0),
            Self::PlantCatalog { catalog } | Self::PavingCatalog { catalog } => *catalog != Some(0),
            _ => true,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphNode {
    pub id: NodeId,
    pub kind: GraphNodeKind,
    pub position: [f64; 2],
    pub inputs: Vec<Option<NodeId>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GeneratedToken {
    Cell { spacing_bits: u64, x: i32, y: i32 },
    Paving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedKey {
    pub output: NodeId,
    pub surface: EntityId,
    pub token: GeneratedToken,
}

/// The expected applied payloads distinguish an untouched generator-owned
/// object from any manual edits. Inactive entries reserve IDs for reappearance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedRecord {
    pub key: GeneratedKey,
    pub object_id: EntityId,
    pub concept_id: Option<EntityId>,
    pub binding_id: EntityId,
    pub boundary_id: Option<EntityId>,
    pub active: bool,
    pub locked: bool,
    pub expected: Vec<(EntityId, Artifact)>,
    pub expected_boundary: Option<Shape>,
}
impl GeneratedRecord {
    fn record_ids(&self) -> Vec<EntityId> {
        let mut result = vec![self.object_id, self.binding_id];
        result.extend(self.concept_id);
        result
    }
    fn unchanged(&self, p: &Project) -> bool {
        self.active && self.expected.iter().all(|(id,a)|p.record(*id)==Some(a))
            && self.boundary_id.is_none_or(|id|
                p.get(id).map(|e|&e.shape)==self.expected_boundary.as_ref()
                && !p.site().is_some_and(|s|s.references(id))
                && !p.records().iter().any(|(other,a)|*other!=self.object_id&&!a.accepts_geometry(id,None)))
            // A manually created second detail referencing our generated symbol
            // or a custom note association protects its source from deletion.
            && self.concept_id.is_none_or(|symbol| !p.records().iter().any(|(id,a)|
                *id != self.object_id && matches!(a,Artifact::Plant{plant} if plant.source_concept==symbol)))
    }
    pub fn protected(&self, p: &Project) -> bool {
        self.active && (self.locked || !self.unchanged(p))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignGraph {
    pub next_id: NodeId,
    pub nodes: Vec<GraphNode>,
    pub generated: Vec<GeneratedRecord>,
}
impl Default for DesignGraph {
    fn default() -> Self {
        Self {
            next_id: 1,
            nodes: vec![],
            generated: vec![],
        }
    }
}
impl DesignGraph {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.generated.is_empty()
    }
    pub fn node(&self, id: NodeId) -> Option<&GraphNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
    fn mutable(&mut self, id: NodeId) -> Result<&mut GraphNode, String> {
        self.nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or_else(|| "Нет узла".into())
    }
    /// Missing inputs are legitimate editing state; connected ports must
    /// match and every connected component must be acyclic.
    pub fn validate(&self) -> Result<Vec<NodeId>, String> {
        if self.nodes.len() > MAX_NODES || self.generated.len() > MAX_OWNED || self.next_id == 0 {
            return Err("Лимит графа".into());
        }
        let mut ids = BTreeSet::new();
        for n in &self.nodes {
            if n.id == 0
                || n.id >= self.next_id
                || !ids.insert(n.id)
                || !n.kind.valid()
                || n.inputs.len() != n.kind.inputs().len()
                || n.position
                    .iter()
                    .any(|x| !x.is_finite() || x.abs() > 1_000_000.)
            {
                return Err("Некорректный узел или ID".into());
            }
            for (slot, source) in n.inputs.iter().enumerate() {
                if let Some(id) = source
                    && self
                        .node(*id)
                        .is_none_or(|up| up.kind.output() != n.kind.inputs()[slot])
                {
                    return Err("Несовместимые порты или отсутствующий источник".into());
                }
            }
        }
        fn visit(
            g: &DesignGraph,
            id: NodeId,
            open: &mut BTreeSet<NodeId>,
            done: &mut BTreeSet<NodeId>,
            order: &mut Vec<NodeId>,
        ) -> Result<(), String> {
            if done.contains(&id) {
                return Ok(());
            }
            if !open.insert(id) {
                return Err("Цикл в графе".into());
            }
            for src in g.node(id).ok_or("Нет узла")?.inputs.iter().flatten() {
                visit(g, *src, open, done, order)?;
            }
            open.remove(&id);
            done.insert(id);
            order.push(id);
            Ok(())
        }
        let mut order = vec![];
        let mut done = BTreeSet::new();
        for id in ids {
            visit(self, id, &mut BTreeSet::new(), &mut done, &mut order)?;
        }
        if self.generated.iter().any(|r| {
            r.active
                && self.node(r.key.output).is_none_or(|n| {
                    n.kind.output()
                        != match r.key.token {
                            GeneratedToken::Cell { .. } => GraphPort::Plants,
                            GeneratedToken::Paving => GraphPort::Paving,
                        }
                })
        }) {
            return Err("Сначала освободите или уберите активный результат графа".into());
        }
        Ok(order)
    }
    fn mutate<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let mut next = self.clone();
        let result = f(&mut next)?;
        next.validate()?;
        *self = next;
        Ok(result)
    }
    pub fn add_node(&mut self, kind: GraphNodeKind, position: [f64; 2]) -> Result<NodeId, String> {
        self.mutate(|g| {
            let id = g.next_id;
            g.next_id = id.checked_add(1).ok_or("Исчерпаны ID узлов")?;
            g.nodes.push(GraphNode {
                id,
                inputs: vec![None; kind.inputs().len()],
                kind,
                position,
            });
            Ok(id)
        })
    }
    pub fn set_kind(&mut self, id: NodeId, kind: GraphNodeKind) -> Result<(), String> {
        self.mutate(|g| {
            let n = g.mutable(id)?;
            if n.kind.inputs() != kind.inputs() {
                n.inputs = vec![None; kind.inputs().len()];
            }
            n.kind = kind;
            Ok(())
        })
    }
    pub fn move_node(&mut self, id: NodeId, position: [f64; 2]) -> Result<(), String> {
        self.mutate(|g| {
            g.mutable(id)?.position = position;
            Ok(())
        })
    }
    pub fn connect(&mut self, target: NodeId, slot: usize, source: NodeId) -> Result<(), String> {
        self.mutate(|g| {
            *g.mutable(target)?.inputs.get_mut(slot).ok_or("Нет входа")? = Some(source);
            Ok(())
        })
    }
    pub fn disconnect(&mut self, target: NodeId, slot: usize) -> Result<(), String> {
        self.mutate(|g| {
            *g.mutable(target)?.inputs.get_mut(slot).ok_or("Нет входа")? = None;
            Ok(())
        })
    }
    pub fn remove_node(&mut self, id: NodeId) -> Result<(), String> {
        self.mutate(|g|{
            if g.node(id).is_none(){return Err("Нет узла".into())}
            if g.generated.iter().any(|r|r.key.output==id&&r.active){return Err("Выход владеет объектами; сначала уменьшите результат до нуля или освободите их".into())}
            if g.nodes.iter().any(|n|n.inputs.contains(&Some(id))){return Err("Сначала отсоедините выход узла".into())}
            g.nodes.retain(|n|n.id!=id);Ok(())
        })
    }
    fn ancestors(&self, out: NodeId) -> Result<Vec<NodeId>, String> {
        fn walk(g: &DesignGraph, id: NodeId, seen: &mut BTreeSet<NodeId>) -> Result<(), String> {
            if !seen.insert(id) {
                return Ok(());
            }
            let n = g.node(id).ok_or("Нет выходного узла")?;
            for src in &n.inputs {
                walk(
                    g,
                    src.ok_or_else(|| format!("Узел {id}: отсутствует вход"))?,
                    seen,
                )?;
            }
            Ok(())
        }
        let order = self.validate()?;
        let mut seen = BTreeSet::new();
        walk(self, out, &mut seen)?;
        Ok(order.into_iter().filter(|id| seen.contains(id)).collect())
    }
    pub(super) fn valid_in(&self, file: &ProjectFile) -> bool {
        if self.validate().is_err() {
            return false;
        }
        let mut keys = BTreeSet::new();
        let mut reserved = BTreeSet::new();
        for r in &self.generated {
            if !keys.insert(r.key)
                || r.key.output == 0
                || r.key.output >= self.next_id
                || r.key.surface == 0
                || r.expected.len() != r.record_ids().len()
                || r.expected_boundary.is_some() != r.boundary_id.is_some()
                || r.expected_boundary.as_ref().is_some_and(|shape| {
                    !matches!(shape, Shape::Polygon { .. }) || shape.validate().is_err()
                })
            {
                return false;
            }
            let ids = r.record_ids();
            if ids
                .iter()
                .chain(r.boundary_id.iter())
                .any(|id| *id == 0 || *id >= file.next_id || !reserved.insert(*id))
            {
                return false;
            }
            if r.expected
                .iter()
                .map(|(id, _)| *id)
                .collect::<BTreeSet<_>>()
                != ids.iter().copied().collect()
            {
                return false;
            }
            let expected = |id| r.expected.iter().find(|(i, _)| *i == id).map(|(_, a)| a);
            match r.key.token {
                GeneratedToken::Cell { spacing_bits, .. } => {
                    if !(1. ..=30.).contains(&f64::from_bits(spacing_bits))
                        || r.boundary_id.is_some()
                    {
                        return false;
                    }
                    let Some(symbol) = r.concept_id else {
                        return false;
                    };
                    if !matches!(expected(symbol), Some(Artifact::Symbol { .. }))
                        || !matches!(expected(r.object_id),Some(Artifact::Plant{plant})if plant.source_concept==symbol)
                    {
                        return false;
                    }
                }
                GeneratedToken::Paving => {
                    if r.concept_id.is_some()
                        || !matches!(expected(r.object_id),Some(Artifact::Paving{paving})if Some(paving.boundary)==r.boundary_id&&paving.source_surface==r.key.surface)
                    {
                        return false;
                    }
                }
            }
            if !matches!(expected(r.binding_id),Some(Artifact::CatalogBinding{binding})if binding.object_id==r.object_id)
            {
                return false;
            }
            if r.active {
                if ids.iter().any(|id| file.record(*id).is_none())
                    || r.boundary_id.is_some_and(|id| !file.polygon(id))
                {
                    return false;
                }
                // Manual editable values may differ, but ownership may not
                // alias any unrelated class or alter its source identity.
                match (expected(r.object_id), file.record(r.object_id)) {
                    (Some(Artifact::Plant { plant: a }), Some(Artifact::Plant { plant: b }))
                        if a.source_concept == b.source_concept => {}
                    (
                        Some(Artifact::Paving { paving: a }),
                        Some(Artifact::Paving { paving: b }),
                    ) if a.source_surface == b.source_surface && a.boundary == b.boundary => {}
                    _ => return false,
                }
                if r.concept_id
                    .is_some_and(|id| !matches!(file.record(id), Some(Artifact::Symbol { .. })))
                    || !matches!(file.record(r.binding_id),Some(Artifact::CatalogBinding{binding}) if binding.object_id==r.object_id)
                {
                    return false;
                }
            } else if ids
                .iter()
                .any(|id| file.record(*id).is_some() || file.entities.contains_key(id))
                || r.boundary_id
                    .is_some_and(|id| file.entities.contains_key(&id) || file.record(id).is_some())
            {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphTerrain {
    Site,
    FlatDatum,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewPlant {
    pub key: GeneratedKey,
    pub at: Point2,
    pub elevation: f64,
    pub catalog_id: EntityId,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewPaving {
    pub surface: EntityId,
    pub catalog_id: EntityId,
    pub vertices: Vec<Point2>,
    pub area_m2: f64,
    pub volume_m3: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphDiff {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub retained: usize,
    pub protected: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GraphPreview {
    pub revision: u64,
    pub output: NodeId,
    pub terrain: GraphTerrain,
    pub evaluated_nodes: Vec<NodeId>,
    pub plants: Vec<PreviewPlant>,
    pub paving: Option<PreviewPaving>,
    pub diff: GraphDiff,
}

#[derive(Clone)]
struct Region {
    source: EntityId,
    vertices: Vec<Point2>,
}
#[derive(Clone)]
struct FieldValue {
    region: Region,
    seed: u64,
    spacing_m: f64,
    density: f64,
    exclusions: Vec<(PathDesign, f64)>,
}
#[derive(Clone)]
struct Palette {
    items: Vec<(EntityId, f64)>,
    seed: u64,
}
#[derive(Clone)]
enum Value {
    Region(Region),
    Axis(PathDesign),
    Exclusion(PathDesign, f64),
    Field(FieldValue),
    Palette(Palette),
    PavingStyle(EntityId),
}

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn random(seed: u64, x: i32, y: i32, stream: u64) -> f64 {
    let pack = (u64::from(x as u32) << 32) | u64::from(y as u32);
    (mix(seed ^ mix(pack) ^ mix(0x71ee ^ stream)) >> 11) as f64 / 9_007_199_254_740_992.
}
fn bounds(
    vertices: &[Point2],
    anchor: Point2,
    spacing: f64,
) -> Result<(i32, i32, i32, i32), String> {
    let [lx, ly, hx, hy] = vertices.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[lx, ly, hx, hy], p| [lx.min(p.x), ly.min(p.y), hx.max(p.x), hy.max(p.y)],
    );
    let values = [
        ((lx - anchor.x) / spacing).floor(),
        ((ly - anchor.y) / spacing).floor(),
        ((hx - anchor.x) / spacing).ceil(),
        ((hy - anchor.y) / spacing).ceil(),
    ];
    if values
        .iter()
        .any(|v| !v.is_finite() || *v < i32::MIN as f64 || *v > i32::MAX as f64)
    {
        return Err("Некорректная сетка".into());
    }
    let [a, b, c, d] = values.map(|v| v as i32);
    let cells = (i64::from(c) - i64::from(a))
        .checked_mul(i64::from(d) - i64::from(b))
        .ok_or("Предел сетки")?;
    if cells < 0 || cells as u64 > MAX_CELLS {
        return Err("Предел 50 000 ячеек; уменьшите область".into());
    }
    Ok((a, b, c, d))
}
fn within(poly: &[Point2], p: Point2, r: f64) -> bool {
    spatial::contains_polygon(poly, p)
        && poly
            .iter()
            .zip(poly.iter().cycle().skip(1))
            .take(poly.len())
            .all(|(&a, &b)| geometry::closest_on_segment(p, a, b).distance(p) >= r)
}
fn outside(poly: &[Point2], p: Point2, r: f64) -> bool {
    !spatial::contains_polygon(poly, p)
        && poly
            .iter()
            .zip(poly.iter().cycle().skip(1))
            .take(poly.len())
            .all(|(&a, &b)| geometry::closest_on_segment(p, a, b).distance(p) >= r)
}

// A contour may touch the actual site boundary. Split every edge at
// intersections with that boundary and test interval midpoints; unlike a
// vertex-only check this rejects an edge crossing a concave site's notch.
fn polygon_within(inner: &[Point2], outer: &[Point2]) -> bool {
    let inside = |p: Point2| {
        spatial::contains_polygon(outer, p)
            || outer
                .iter()
                .zip(outer.iter().cycle().skip(1))
                .take(outer.len())
                .any(|(&a, &b)| {
                    geometry::closest_on_segment(p, a, b).distance(p) <= geometry::TOLERANCE_M
                })
    };
    if !inner.iter().all(|&p| inside(p)) {
        return false;
    }
    for (&a, &b) in inner
        .iter()
        .zip(inner.iter().cycle().skip(1))
        .take(inner.len())
    {
        let ab = Point2::new(b.x - a.x, b.y - a.y);
        let length2 = ab.x * ab.x + ab.y * ab.y;
        if length2 <= 0. {
            return false;
        }
        let mut cuts = vec![0., 1.];
        for (&c, &d) in outer
            .iter()
            .zip(outer.iter().cycle().skip(1))
            .take(outer.len())
        {
            let cd = Point2::new(d.x - c.x, d.y - c.y);
            let ca = Point2::new(c.x - a.x, c.y - a.y);
            let denominator = ab.x * cd.y - ab.y * cd.x;
            if denominator.abs() > f64::EPSILON * length2.sqrt() * cd.x.hypot(cd.y) {
                let t = (ca.x * cd.y - ca.y * cd.x) / denominator;
                let u = (ca.x * ab.y - ca.y * ab.x) / denominator;
                if (0. ..=1.).contains(&t) && (0. ..=1.).contains(&u) {
                    cuts.push(t);
                }
            } else {
                for e in [c, d] {
                    let t = ((e.x - a.x) * ab.x + (e.y - a.y) * ab.y) / length2;
                    if (0. ..=1.).contains(&t)
                        && geometry::closest_on_segment(e, a, b).distance(e)
                            <= geometry::TOLERANCE_M
                    {
                        cuts.push(t);
                    }
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        if cuts.windows(2).any(|t| {
            let mid = (t[0] + t[1]) / 2.;
            !inside(a.offset(ab.x * mid, ab.y * mid))
        }) {
            return false;
        }
    }
    true
}

impl Project {
    pub fn design_graph(&self) -> &DesignGraph {
        &self.file.design_graph
    }
    fn region(&self, source: EntityId) -> Result<Region, String> {
        let Some(Artifact::Surface { surface }) = self.record(source) else {
            return Err("Выберите концептуальный контур".into());
        };
        let Some(Shape::Polygon { vertices }) = self.get(surface.boundary).map(|e| &e.shape) else {
            return Err("Нет контура".into());
        };
        Ok(Region {
            source,
            vertices: vertices.clone(),
        })
    }
    pub fn set_design_graph(&mut self, graph: DesignGraph) -> Result<Delta, ProjectError> {
        if graph.generated != self.file.design_graph.generated {
            return Err(ProjectError::InvalidMetadata);
        }
        self.commit_graph(graph, vec![], vec![], self.file.next_id)
    }
    pub fn set_generated_lock(
        &mut self,
        output: NodeId,
        object_id: EntityId,
        locked: bool,
    ) -> Result<Delta, ProjectError> {
        let mut graph = self.design_graph().clone();
        let r = graph
            .generated
            .iter_mut()
            .find(|r| r.active && r.key.output == output && r.object_id == object_id)
            .ok_or(ProjectError::Missing(object_id))?;
        r.locked = locked;
        self.commit_graph(graph, vec![], vec![], self.file.next_id)
    }
    /// Explicitly stop owning a placed object; its concept, actual record,
    /// geometry and catalog binding remain normal manual project records.
    pub fn detach_generated(
        &mut self,
        output: NodeId,
        object_id: EntityId,
    ) -> Result<Delta, ProjectError> {
        let mut graph = self.design_graph().clone();
        let r = graph
            .generated
            .iter()
            .position(|r| r.active && r.key.output == output && r.object_id == object_id)
            .ok_or(ProjectError::Missing(object_id))?;
        graph.generated.remove(r);
        self.commit_graph(graph, vec![], vec![], self.file.next_id)
    }
    pub fn preview_design_graph(&self, output: NodeId) -> Result<GraphPreview, String> {
        let graph = self.design_graph();
        let order = graph.ancestors(output)?;
        if !matches!(
            graph.node(output).unwrap().kind.output(),
            GraphPort::Plants | GraphPort::Paving
        ) {
            return Err("Выберите выход размещения или раскладки".into());
        }
        let mut values: BTreeMap<NodeId, Value> = BTreeMap::new();
        let mut preview = GraphPreview {
            revision: self.revision(),
            output,
            terrain: if self.site().is_some() {
                GraphTerrain::Site
            } else {
                GraphTerrain::FlatDatum
            },
            evaluated_nodes: order.clone(),
            plants: vec![],
            paving: None,
            diff: GraphDiff::default(),
        };
        for id in order {
            let n = graph.node(id).unwrap();
            let get = |slot: usize| {
                n.inputs[slot]
                    .and_then(|id| values.get(&id))
                    .ok_or("Отсутствует вход")
            };
            let value = match &n.kind {
                GraphNodeKind::Contour { surface } => Some(Value::Region(
                    self.region(surface.ok_or("Не задан контур")?)?,
                )),
                GraphNodeKind::Axis { path } => {
                    let id = path.ok_or("Не задана ось")?;
                    let path = self
                        .site()
                        .and_then(|s| s.paths.iter().find(|r| r.entity == id))
                        .ok_or("Выберите реальную дорожку участка")?;
                    let Some(Shape::Polyline { vertices }) = self.get(id).map(|e| &e.shape) else {
                        return Err("Нет оси дорожки".into());
                    };
                    Some(Value::Axis(PathDesign {
                        axis: vertices.clone(),
                        width: path.width,
                    }))
                }
                GraphNodeKind::PathExclusion { clearance_m } => {
                    let Value::Axis(path) = get(0)? else {
                        return Err("Ожидается ось".into());
                    };
                    Some(Value::Exclusion(path.clone(), *clearance_m))
                }
                GraphNodeKind::Field {
                    seed,
                    spacing_m,
                    density,
                } => {
                    let Value::Region(region) = get(0)? else {
                        return Err("Ожидается контур".into());
                    };
                    Some(Value::Field(FieldValue {
                        region: region.clone(),
                        seed: *seed,
                        spacing_m: *spacing_m,
                        density: *density,
                        exclusions: vec![],
                    }))
                }
                GraphNodeKind::Exclude => {
                    let Value::Field(field) = get(0)? else {
                        return Err("Ожидается поле".into());
                    };
                    let Value::Exclusion(path, margin) = get(1)? else {
                        return Err("Ожидается исключение".into());
                    };
                    let mut field = field.clone();
                    field.exclusions.push((path.clone(), *margin));
                    Some(Value::Field(field))
                }
                GraphNodeKind::PlantCatalog { catalog } => {
                    let id = catalog.ok_or("Не выбран паспорт растения")?;
                    if !matches!(self.record(id), Some(Artifact::PlantCatalog { .. })) {
                        return Err("Нет карточки растения".into());
                    }
                    Some(Value::Palette(Palette {
                        items: vec![(id, 1.)],
                        seed: 0,
                    }))
                }
                GraphNodeKind::Mix { seed, weight } => {
                    let Value::Palette(a) = get(0)? else {
                        return Err("Ожидается палитра".into());
                    };
                    let Value::Palette(b) = get(1)? else {
                        return Err("Ожидается палитра".into());
                    };
                    let mut weights: BTreeMap<EntityId, f64> = BTreeMap::new();
                    for (i, w) in &a.items {
                        *weights.entry(*i).or_default() += w * (1. - weight)
                    }
                    for (i, w) in &b.items {
                        *weights.entry(*i).or_default() += w * weight
                    }
                    Some(Value::Palette(Palette {
                        items: weights.into_iter().filter(|(_, w)| *w > 0.).collect(),
                        seed: *seed ^ a.seed ^ b.seed,
                    }))
                }
                GraphNodeKind::Planting => {
                    let Value::Field(field) = get(0)? else {
                        return Err("Ожидается поле".into());
                    };
                    let Value::Palette(palette) = get(1)? else {
                        return Err("Ожидается палитра".into());
                    };
                    preview.plants = self.place_graph(output, field, palette)?;
                    None
                }
                GraphNodeKind::PavingCatalog { catalog } => {
                    let id = catalog.ok_or("Не выбрана конструкция")?;
                    if !matches!(self.record(id), Some(Artifact::PavingCatalog { .. })) {
                        return Err("Нет карточки конструкции".into());
                    }
                    Some(Value::PavingStyle(id))
                }
                GraphNodeKind::PavingLayout => {
                    let Value::Region(region) = get(0)? else {
                        return Err("Ожидается контур".into());
                    };
                    let Value::PavingStyle(catalog_id) = get(1)? else {
                        return Err("Ожидается конструкция".into());
                    };
                    let Some(Artifact::PavingCatalog { entry }) = self.record(*catalog_id) else {
                        return Err("Нет конструкции".into());
                    };
                    if self.records().iter().any(|(actual, a)| {
                        matches!(a,Artifact::Paving{paving} if paving.source_surface==region.source)
                            && !self.design_graph().generated.iter().any(|r| {
                                r.active && r.key.output == output && r.object_id == *actual
                            })
                    }) {
                        return Err("Контур уже детализирован вручную или другим выходом; измените существующий объект".into());
                    }
                    if let Some(site) = self.site() {
                        let geo = site.geometry(|id| self.get(id).map(|e| &e.shape))?;
                        if !polygon_within(&region.vertices, &geo.boundary)
                            || region.vertices.iter().any(|&p| geo.tin.sample(p).is_none())
                        {
                            return Err(
                                "Контур мощения выходит за границу участка или рельефа".into()
                            );
                        }
                    }
                    let area_m2 = geometry::polygon_area(&region.vertices).abs();
                    let thickness = entry.profile.thickness_mm
                        + entry
                            .profile
                            .layers
                            .iter()
                            .map(|l| l.thickness_mm)
                            .sum::<f64>();
                    let volume_m3 = area_m2 * thickness / 1000.;
                    if !area_m2.is_finite() || !volume_m3.is_finite() {
                        return Err("Некорректная площадь".into());
                    }
                    preview.paving = Some(PreviewPaving {
                        surface: region.source,
                        catalog_id: *catalog_id,
                        vertices: region.vertices.clone(),
                        area_m2,
                        volume_m3,
                    });
                    None
                }
            };
            if let Some(v) = value {
                values.insert(id, v);
            }
        }
        preview.diff = self.diff_graph(&preview)?;
        Ok(preview)
    }
    fn place_graph(
        &self,
        output: NodeId,
        field: &FieldValue,
        palette: &Palette,
    ) -> Result<Vec<PreviewPlant>, String> {
        let anchor = self.frame().origin;
        let (a, b, c, d) = bounds(&field.region.vertices, anchor, field.spacing_m)?;
        if palette.items.is_empty() {
            return Err("Пустая смесь".into());
        }
        let site = self
            .site()
            .map(|s| s.geometry(|id| self.get(id).map(|e| &e.shape)))
            .transpose()?;
        let candidates: Vec<(i32, i32, Point2, f64, bool)> = if let Some(geo) = &site {
            let settings = ScatterSettings {
                seed: field.seed,
                kind: PlantKind::Tree,
                spacing: field.spacing_m,
                density: 1.,
                max_slope: 45.,
                patches: vec![],
            };
            let desired = scatter(
                &geo.tin,
                &field.region.vertices,
                anchor,
                &geo.paths,
                &ScatterSettings {
                    density: field.density,
                    ..settings.clone()
                },
            )
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|p| p.id)
            .collect::<BTreeSet<_>>();
            scatter(
                &geo.tin,
                &field.region.vertices,
                anchor,
                &geo.paths,
                &settings,
            )
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|p| {
                (
                    p.id.cell_x,
                    p.id.cell_y,
                    p.at,
                    p.elevation,
                    desired.contains(&p.id),
                )
            })
            .collect()
        } else {
            let mut result = vec![];
            for y in b..d {
                for x in a..c {
                    let at = anchor.offset(
                        (f64::from(x) + 0.25 + random(field.seed, x, y, 0) * 0.5) * field.spacing_m,
                        (f64::from(y) + 0.25 + random(field.seed, x, y, 1) * 0.5) * field.spacing_m,
                    );
                    if spatial::contains_polygon(&field.region.vertices, at) {
                        result.push((x, y, at, 0., random(field.seed, x, y, 2) < field.density));
                    }
                }
            }
            result
        };
        if candidates.len() > MAX_POINTS {
            return Err("Предел 5000 кандидатов".into());
        }
        let replaceable = self
            .design_graph()
            .generated
            .iter()
            .filter(|r| r.active && r.key.output == output && !r.protected(self))
            .map(|r| r.object_id)
            .collect::<BTreeSet<_>>();
        let existing = self
            .records()
            .iter()
            .filter_map(|(id, a)| match a {
                Artifact::Plant { plant } if !replaceable.contains(id) => {
                    Some((plant.position, plant.mature_crown_m / 2.))
                }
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
        let mut accepted: Vec<(Point2, f64)> = vec![];
        let mut result = vec![];
        for (x, y, at, elevation, desired) in candidates {
            let mut pick = random(field.seed ^ palette.seed, x, y, 5);
            let mut catalog_id = palette.items.last().unwrap().0;
            for &(id, w) in &palette.items {
                if pick < w {
                    catalog_id = id;
                    break;
                }
                pick -= w;
            }
            let Some(Artifact::PlantCatalog { entry }) = self.record(catalog_id) else {
                return Err("Нет растения смеси".into());
            };
            let radius = entry.profile.mature_crown_m / 2.;
            let key = GeneratedKey {
                output,
                surface: field.region.source,
                token: GeneratedToken::Cell {
                    spacing_bits: field.spacing_m.to_bits(),
                    x,
                    y,
                },
            };
            // Protect the owner's manual move/override without consuming or
            // replacing that key; other generated branches are obstacles.
            if self
                .design_graph()
                .generated
                .iter()
                .any(|r| r.key == key && r.protected(self))
            {
                continue;
            }
            if !within(&field.region.vertices, at, radius)
                || site.as_ref().is_some_and(|g| {
                    !within(&g.boundary, at, radius)
                        || g.paths.iter().any(|p| p.excludes(at, radius))
                })
                || field
                    .exclusions
                    .iter()
                    .any(|(p, m)| p.excludes(at, radius + m))
                || paving.iter().any(|poly| !outside(poly, at, radius))
                || existing
                    .iter()
                    .chain(accepted.iter())
                    .any(|(p, r)| p.distance(at) < radius + r)
            {
                continue;
            }
            // Occupancy is decided on the full density stream, so lowering
            // density never shifts retained candidates or admits new cells.
            accepted.push((at, radius));
            if desired {
                result.push(PreviewPlant {
                    key,
                    at,
                    elevation,
                    catalog_id,
                })
            }
        }
        Ok(result)
    }
    fn desired_keys(preview: &GraphPreview) -> BTreeSet<GeneratedKey> {
        let mut keys = preview
            .plants
            .iter()
            .map(|p| p.key)
            .collect::<BTreeSet<_>>();
        if let Some(p) = &preview.paving {
            keys.insert(GeneratedKey {
                output: preview.output,
                surface: p.surface,
                token: GeneratedToken::Paving,
            });
        }
        keys
    }
    fn desired_record(
        &self,
        preview: &GraphPreview,
        key: GeneratedKey,
        mut r: GeneratedRecord,
    ) -> Result<GeneratedRecord, String> {
        match key.token {
            GeneratedToken::Cell { .. } => {
                let p = preview
                    .plants
                    .iter()
                    .find(|p| p.key == key)
                    .ok_or("Нет кандидата")?;
                let Some(Artifact::PlantCatalog { entry }) = self.record(p.catalog_id) else {
                    return Err("Нет растения".into());
                };
                let symbol_id = r.concept_id.ok_or("Нет ID замысла")?;
                // The profile's documented visual model selects the concept
                // glyph only; botanical identity comes from the passport.
                let kind = if entry.profile.model_key.contains("shrub") {
                    ConceptKind::Shrub
                } else if entry.profile.model_key.contains("fern") {
                    ConceptKind::PlantingMass
                } else {
                    ConceptKind::Tree
                };
                let symbol = ConceptSymbol {
                    generation: None,
                    kind,
                    label: entry.profile.name.clone(),
                    position: p.at,
                    diameter_m: entry.profile.mature_crown_m,
                    note: None,
                };
                let plant = entry.profile.detail(symbol_id, p.at);
                let binding = CatalogBinding {
                    object_id: r.object_id,
                    catalog_id: p.catalog_id,
                    snapshot: CatalogSnapshot::Plant {
                        entry: entry.clone(),
                    },
                };
                r.expected = vec![
                    (symbol_id, Artifact::Symbol { symbol }),
                    (r.object_id, Artifact::Plant { plant }),
                    (r.binding_id, Artifact::CatalogBinding { binding }),
                ];
            }
            GeneratedToken::Paving => {
                let p = preview.paving.as_ref().ok_or("Нет раскладки")?;
                let Some(Artifact::PavingCatalog { entry }) = self.record(p.catalog_id) else {
                    return Err("Нет конструкции".into());
                };
                let draft = entry.profile.draft(p.surface);
                let paving = DetailedPaving {
                    source_surface: p.surface,
                    boundary: r.boundary_id.ok_or("Нет ID контура")?,
                    kind: draft.kind,
                    material: draft.material,
                    format_mm: draft.format_mm,
                    pattern: draft.pattern,
                    thickness_mm: draft.thickness_mm,
                    layers: draft.layers,
                    specification: draft.specification,
                };
                let binding = CatalogBinding {
                    object_id: r.object_id,
                    catalog_id: p.catalog_id,
                    snapshot: CatalogSnapshot::Paving {
                        entry: entry.clone(),
                    },
                };
                r.expected = vec![
                    (r.object_id, Artifact::Paving { paving }),
                    (r.binding_id, Artifact::CatalogBinding { binding }),
                ];
                r.expected_boundary = Some(Shape::Polygon {
                    vertices: p.vertices.clone(),
                });
            }
        }
        r.active = true;
        Ok(r)
    }
    fn diff_graph(&self, preview: &GraphPreview) -> Result<GraphDiff, String> {
        let keys = Self::desired_keys(preview);
        let mut diff = GraphDiff::default();
        let mut known = BTreeSet::new();
        for r in self
            .design_graph()
            .generated
            .iter()
            .filter(|r| r.key.output == preview.output)
        {
            if r.protected(self) {
                diff.protected += 1;
                known.insert(r.key);
                continue;
            }
            if keys.contains(&r.key) {
                known.insert(r.key);
                if !r.active {
                    diff.added += 1
                } else if self.desired_record(preview, r.key, r.clone())? == *r {
                    diff.retained += 1
                } else {
                    diff.updated += 1
                }
            } else if r.active {
                diff.removed += 1
            }
        }
        diff.added += keys.difference(&known).count();
        Ok(diff)
    }
    pub fn apply_design_graph(&mut self, preview: &GraphPreview) -> Result<Delta, ProjectError> {
        if preview.revision != self.revision()
            || self
                .preview_design_graph(preview.output)
                .map_err(ProjectError::InvalidSite)?
                != *preview
        {
            return Err(ProjectError::InvalidSite(
                "Предпросмотр графа устарел".into(),
            ));
        }
        if preview.diff.added == 0 && preview.diff.updated == 0 && preview.diff.removed == 0 {
            return Ok(Delta {
                revision: self.revision(),
                id: 0,
                entity: None,
                site_changed: false,
            });
        }
        let keys = Self::desired_keys(preview);
        let mut graph = self.design_graph().clone();
        let mut next = self.file.next_id;
        let mut record_changes: BTreeMap<EntityId, Option<Artifact>> = BTreeMap::new();
        let mut entity_changes: BTreeMap<EntityId, Option<Entity>> = BTreeMap::new();
        let mut known = BTreeSet::new();
        for r in graph
            .generated
            .iter_mut()
            .filter(|r| r.key.output == preview.output)
        {
            known.insert(r.key);
            if r.protected(self) {
                continue;
            }
            if keys.contains(&r.key) {
                let desired = self
                    .desired_record(preview, r.key, r.clone())
                    .map_err(ProjectError::InvalidSite)?;
                if *r != desired {
                    for (id, a) in &desired.expected {
                        record_changes.insert(*id, Some(a.clone()));
                    }
                    if let (Some(id), Some(shape)) =
                        (desired.boundary_id, &desired.expected_boundary)
                    {
                        entity_changes.insert(
                            id,
                            Some(Entity {
                                shape: shape.clone(),
                            }),
                        );
                    }
                    *r = desired;
                }
            } else if r.active {
                for id in r.record_ids() {
                    record_changes.insert(id, None);
                }
                if let Some(id) = r.boundary_id {
                    entity_changes.insert(id, None);
                }
                r.active = false;
            }
        }
        for key in keys.difference(&known) {
            // Reserve three globally unique IDs per generated object. Removed
            // entries keep the reservation and restore the same IDs.
            let first = next;
            let object_id = first.checked_add(1).ok_or(ProjectError::IdExhausted)?;
            let binding_id = first.checked_add(2).ok_or(ProjectError::IdExhausted)?;
            next = first.checked_add(3).ok_or(ProjectError::IdExhausted)?;
            let (concept_id, boundary_id) = match key.token {
                GeneratedToken::Cell { .. } => (Some(first), None),
                GeneratedToken::Paving => (None, Some(first)),
            };
            let r = self
                .desired_record(
                    preview,
                    *key,
                    GeneratedRecord {
                        key: *key,
                        object_id,
                        concept_id,
                        binding_id,
                        boundary_id,
                        active: false,
                        locked: false,
                        expected: vec![],
                        expected_boundary: None,
                    },
                )
                .map_err(ProjectError::InvalidSite)?;
            for (id, a) in &r.expected {
                record_changes.insert(*id, Some(a.clone()));
            }
            if let (Some(id), Some(shape)) = (r.boundary_id, &r.expected_boundary) {
                entity_changes.insert(
                    id,
                    Some(Entity {
                        shape: shape.clone(),
                    }),
                );
            }
            graph.generated.push(r);
        }
        graph.generated.sort_by_key(|r| r.key);
        self.commit_graph(
            graph,
            record_changes.into_iter().collect(),
            entity_changes.into_iter().collect(),
            next,
        )
    }
}

/// History contains only the graph and changed records/geometry, not another
/// clone of the possibly large DWG source or entire project.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GraphPatch {
    graph: DesignGraph,
    records: Vec<(EntityId, Option<Artifact>)>,
    entities: Vec<(EntityId, Option<Entity>)>,
}
impl GraphPatch {
    pub(super) fn apply(&self, file: &mut ProjectFile) {
        file.design_graph = self.graph.clone();
        for (id, value) in &self.records {
            match (file.records.binary_search_by_key(id, |r| r.0), value) {
                (Ok(index), Some(a)) => file.records[index].1 = a.clone(),
                (Ok(index), None) => {
                    file.records.remove(index);
                }
                (Err(index), Some(a)) => file.records.insert(index, (*id, a.clone())),
                (Err(_), None) => {}
            }
        }
        for (id, value) in &self.entities {
            if let Some(e) = value {
                file.entities.insert(*id, e.clone());
            } else {
                file.entities.remove(id);
            }
        }
        file.sync_schema();
    }
}
impl Project {
    fn commit_graph(
        &mut self,
        graph: DesignGraph,
        records: Vec<(EntityId, Option<Artifact>)>,
        entities: Vec<(EntityId, Option<Entity>)>,
        next: EntityId,
    ) -> Result<Delta, ProjectError> {
        let rev = self.next_revision()?;
        graph.validate().map_err(ProjectError::InvalidSite)?;
        if graph == self.file.design_graph && records.is_empty() && entities.is_empty() {
            return Ok(Delta {
                revision: self.revision(),
                id: 0,
                entity: None,
                site_changed: false,
            });
        }
        let before = GraphPatch {
            graph: self.file.design_graph.clone(),
            records: records
                .iter()
                .map(|(id, _)| (*id, self.record(*id).cloned()))
                .collect(),
            entities: entities
                .iter()
                .map(|(id, _)| (*id, self.get(*id).cloned()))
                .collect(),
        };
        let after = GraphPatch {
            graph,
            records,
            entities,
        };
        // Validate staged semantic references and geometry as a unit; no
        // provisional output or ID reservation is installed on failure.
        let mut staged = self.file.clone();
        staged.next_id = next;
        after.apply(&mut staged);
        staged.validate_records()?;
        if !staged.design_graph.valid_in(&staged) {
            return Err(ProjectError::InvalidMetadata);
        }
        for (_, value) in &after.entities {
            if let Some(e) = value {
                e.shape.validate()?;
            }
        }
        if let Some(site) = &staged.site
            && after.entities.iter().any(|(id, _)| site.references(*id))
        {
            site.validate(
                |id| staged.entities.get(&id).map(|e| &e.shape),
                staged.frame.origin,
            )
            .map_err(ProjectError::InvalidSite)?;
        }
        let edit = Edit::DesignGraph {
            before: Box::new(before),
            after: Box::new(after),
        };
        self.file.next_id = next;
        let delta = self.apply_edit(&edit, true, rev);
        self.undo.push(edit);
        self.redo.clear();
        Ok(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        Project::new(
            Crs::Local {
                name: "L4 test".into(),
            },
            Point2::default(),
        )
        .unwrap()
    }
    fn surface(p: &mut Project, vertices: Vec<Point2>) -> EntityId {
        p.execute(Command::CreateConceptSurface(SurfaceDraft {
            vertices,
            label: "Участок".into(),
            note: None,
            tint: [125; 3],
            texture_ref: None,
        }))
        .unwrap();
        p.records().last().unwrap().0
    }
    fn square(p: &mut Project) -> EntityId {
        surface(
            p,
            vec![
                Point2::new(0., 0.),
                Point2::new(30., 0.),
                Point2::new(30., 30.),
                Point2::new(0., 30.),
            ],
        )
    }
    fn plant_card(p: &mut Project, name: &str) -> EntityId {
        p.execute(Command::Append(Artifact::PlantCatalog {
            entry: PlantCatalogEntry {
                profile: PlantProfile {
                    name: name.into(),
                    ..PlantProfile::default()
                },
                ..PlantCatalogEntry::default()
            },
        }))
        .unwrap()
        .id
    }
    fn plant_graph(source: EntityId, catalog: EntityId) -> (DesignGraph, NodeId, NodeId) {
        let mut g = DesignGraph::default();
        let region = g
            .add_node(
                GraphNodeKind::Contour {
                    surface: Some(source),
                },
                [0., 0.],
            )
            .unwrap();
        let field = g
            .add_node(
                GraphNodeKind::Field {
                    seed: 42,
                    spacing_m: 6.,
                    density: 1.,
                },
                [100., 0.],
            )
            .unwrap();
        let profile = g
            .add_node(
                GraphNodeKind::PlantCatalog {
                    catalog: Some(catalog),
                },
                [100., 100.],
            )
            .unwrap();
        let out = g.add_node(GraphNodeKind::Planting, [200., 0.]).unwrap();
        g.connect(field, 0, region).unwrap();
        g.connect(out, 0, field).unwrap();
        g.connect(out, 1, profile).unwrap();
        (g, field, out)
    }
    fn active(p: &Project, out: NodeId) -> BTreeMap<GeneratedKey, EntityId> {
        p.design_graph()
            .generated
            .iter()
            .filter(|r| r.active && r.key.output == out)
            .map(|r| (r.key, r.object_id))
            .collect()
    }
    fn set_density(p: &mut Project, field: NodeId, density: f64) {
        let mut graph = p.design_graph().clone();
        graph
            .set_kind(
                field,
                GraphNodeKind::Field {
                    seed: 42,
                    spacing_m: 6.,
                    density,
                },
            )
            .unwrap();
        p.set_design_graph(graph).unwrap();
    }
    #[test]
    fn concave_site_boundary_rejects_edge_crossing_notch() {
        let outer = vec![
            Point2::new(0., 0.),
            Point2::new(10., 0.),
            Point2::new(10., 4.),
            Point2::new(4., 4.),
            Point2::new(4., 10.),
            Point2::new(0., 10.),
        ];
        let crossing = vec![
            Point2::new(2., 2.),
            Point2::new(8., 2.),
            Point2::new(2., 8.),
        ];
        assert!(
            crossing
                .iter()
                .all(|&p| spatial::contains_polygon(&outer, p))
        );
        assert!(!polygon_within(&crossing, &outer));
        assert!(polygon_within(&outer, &outer));
        assert!(polygon_within(
            &[
                Point2::new(1., 1.),
                Point2::new(3., 1.),
                Point2::new(3., 3.),
                Point2::new(1., 3.)
            ],
            &outer
        ));
    }

    #[test]
    fn typed_edges_cycle_and_disconnected_branches_are_transactional() {
        let mut p = project();
        let source = square(&mut p);
        let cat = plant_card(&mut p, "Пример");
        let (mut graph, field, out) = plant_graph(source, cat);
        let initial = graph.clone();
        assert!(graph.connect(field, 0, out).is_err());
        assert_eq!(graph, initial);
        let x = graph.add_node(GraphNodeKind::Exclude, [0., 150.]).unwrap();
        let y = graph.add_node(GraphNodeKind::Exclude, [0., 200.]).unwrap();
        graph.connect(x, 0, y).unwrap();
        let before = graph.clone();
        assert!(graph.connect(y, 0, x).unwrap_err().contains("Цикл"));
        assert_eq!(graph, before);
        assert!(graph.remove_node(y).is_err());
        p.set_design_graph(graph).unwrap();
        let preview = p.preview_design_graph(out).unwrap();
        assert!(!preview.plants.is_empty());
        assert_eq!(preview.evaluated_nodes.len(), 4);
        assert_eq!(preview.terrain, GraphTerrain::FlatDatum);
        assert!(p.preview_design_graph(x).is_err());
        assert_eq!(preview, p.preview_design_graph(out).unwrap());
    }
    #[test]
    fn density_diff_reserved_ids_and_v11_migration() {
        let mut p = project();
        let source = square(&mut p);
        let cat = plant_card(&mut p, "Пример");
        let legacy = p.to_json().unwrap();
        assert!(legacy.contains("\"schema_version\": 11"));
        let (g, field, out) = plant_graph(source, cat);
        p.set_design_graph(g).unwrap();
        let graph_only = p.to_json().unwrap();
        assert!(graph_only.contains("\"schema_version\": 12"));
        assert!(
            Project::from_json(
                &graph_only.replace("\"schema_version\": 12", "\"schema_version\": 11")
            )
            .is_err()
        );
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), legacy);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), graph_only);
        let preview = p.preview_design_graph(out).unwrap();
        let count = preview.plants.len();
        assert!(count > 6);
        assert_eq!(preview.diff.added, count);
        assert_eq!(p.records().len(), 2);
        p.apply_design_graph(&preview).unwrap();
        let original = active(&p, out);
        assert_eq!(original.len(), count);
        assert!(p.apply_design_graph(&preview).is_err());
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        let again = p.preview_design_graph(out).unwrap();
        assert_eq!(again.diff.retained, count);
        assert_eq!(again.diff.added, 0);
        let before_revision = p.revision();
        p.apply_design_graph(&again).unwrap();
        assert_eq!(p.revision(), before_revision);
        set_density(&mut p, field, 0.5);
        let half = p.preview_design_graph(out).unwrap();
        assert!(half.diff.removed > 0);
        assert_eq!(half.diff.added, 0);
        p.apply_design_graph(&half).unwrap();
        let retained = active(&p, out);
        assert!(!retained.is_empty());
        assert!(retained.iter().all(|(k, id)| original.get(k) == Some(id)));
        let reduced = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&reduced).unwrap().to_json().unwrap(),
            reduced
        );
        p.undo().unwrap();
        assert_eq!(active(&p, out), original);
        p.redo().unwrap();
        assert_eq!(active(&p, out), retained);
        set_density(&mut p, field, 1.);
        let reappear = p.preview_design_graph(out).unwrap();
        assert_eq!(reappear.diff.added, count - retained.len());
        p.apply_design_graph(&reappear).unwrap();
        assert_eq!(active(&p, out), original);
    }
    #[test]
    fn manual_overrides_locks_and_unrelated_records_survive_regeneration() {
        let mut p = project();
        let source = square(&mut p);
        let cat = plant_card(&mut p, "Пример");
        let manual_symbol = p
            .execute(Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind: ConceptKind::Tree,
                    label: "Ручной".into(),
                    position: Point2::new(15., 15.),
                    diameter_m: 5.,
                    note: None,
                },
            }))
            .unwrap()
            .id;
        let manual = p.detail_from_catalog(manual_symbol, cat).unwrap().id;
        let manual_before = p.record(manual).unwrap().clone();
        let (g, field, out) = plant_graph(source, cat);
        p.set_design_graph(g).unwrap();
        let preview = p.preview_design_graph(out).unwrap();
        assert!(
            preview
                .plants
                .iter()
                .all(|p| p.at.distance(Point2::new(15., 15.)) >= 5.)
        );
        p.apply_design_graph(&preview).unwrap();
        let ids = active(&p, out).values().copied().collect::<Vec<_>>();
        assert!(ids.len() > 3);
        p.set_generated_lock(out, ids[0], true).unwrap();
        let Some(Artifact::Plant { plant }) = p.record(ids[1]) else {
            panic!()
        };
        let mut changed = plant.clone();
        changed.species = "Ручное исправление".into();
        changed.position = Point2::new(100., 100.);
        p.execute(Command::ReplaceRecord {
            id: ids[1],
            item: Artifact::Plant { plant: changed },
        })
        .unwrap();
        let changed_before = p.record(ids[1]).unwrap().clone();
        let old_preview = p.preview_design_graph(out).unwrap();
        p.execute(Command::Append(Artifact::Note {
            text: "Ручная заметка".into(),
        }))
        .unwrap();
        assert!(p.apply_design_graph(&old_preview).is_err());
        set_density(&mut p, field, 0.);
        let empty = p.preview_design_graph(out).unwrap();
        assert_eq!(empty.diff.protected, 2);
        assert_eq!(empty.diff.removed, ids.len() - 2);
        p.apply_design_graph(&empty).unwrap();
        assert_eq!(active(&p, out).len(), 2);
        assert_eq!(p.record(manual), Some(&manual_before));
        assert_eq!(p.record(ids[1]), Some(&changed_before));
        p.detach_generated(out, ids[0]).unwrap();
        assert!(p.record(ids[0]).is_some());
        assert!(!active(&p, out).values().any(|id| *id == ids[0]));
        p.undo().unwrap();
        assert!(active(&p, out).values().any(|id| *id == ids[0]));
        let mut forged = p.design_graph().clone();
        forged.generated.clear();
        assert!(p.set_design_graph(forged).is_err());
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
    }
    #[test]
    fn mix_switch_preserves_cell_ids_and_applied_passports() {
        let mut p = project();
        let source = square(&mut p);
        let a = plant_card(&mut p, "А");
        let b = plant_card(&mut p, "Б");
        let (mut graph, _, out) = plant_graph(source, a);
        let source_a = graph.node(out).unwrap().inputs[1].unwrap();
        let source_b = graph
            .add_node(
                GraphNodeKind::PlantCatalog { catalog: Some(b) },
                [100., 200.],
            )
            .unwrap();
        let mix = graph
            .add_node(
                GraphNodeKind::Mix {
                    seed: 7,
                    weight: 0.,
                },
                [200., 100.],
            )
            .unwrap();
        graph.connect(mix, 0, source_a).unwrap();
        graph.connect(mix, 1, source_b).unwrap();
        graph.connect(out, 1, mix).unwrap();
        p.set_design_graph(graph).unwrap();
        let preview = p.preview_design_graph(out).unwrap();
        assert!(preview.plants.iter().all(|p| p.catalog_id == a));
        p.apply_design_graph(&preview).unwrap();
        let ids = active(&p, out);
        let mut graph = p.design_graph().clone();
        graph
            .set_kind(
                mix,
                GraphNodeKind::Mix {
                    seed: 7,
                    weight: 1.,
                },
            )
            .unwrap();
        p.set_design_graph(graph).unwrap();
        let next = p.preview_design_graph(out).unwrap();
        assert!(next.plants.iter().all(|p| p.catalog_id == b));
        assert_eq!(next.diff.updated, ids.len());
        p.apply_design_graph(&next).unwrap();
        assert_eq!(active(&p, out), ids);
        assert!(
            ids.values()
                .all(|id| p.catalog_binding(*id).unwrap().catalog_id == b)
        );
    }
    #[test]
    fn paving_layout_quantities_manual_boundary_and_detach() {
        let mut p = project();
        let source = square(&mut p);
        let cat = p
            .execute(Command::Append(Artifact::PavingCatalog {
                entry: PavingCatalogEntry::default(),
            }))
            .unwrap()
            .id;
        let mut g = DesignGraph::default();
        let r = g
            .add_node(
                GraphNodeKind::Contour {
                    surface: Some(source),
                },
                [0., 0.],
            )
            .unwrap();
        let c = g
            .add_node(
                GraphNodeKind::PavingCatalog { catalog: Some(cat) },
                [0., 100.],
            )
            .unwrap();
        let out = g.add_node(GraphNodeKind::PavingLayout, [150., 0.]).unwrap();
        g.connect(out, 0, r).unwrap();
        g.connect(out, 1, c).unwrap();
        p.set_design_graph(g).unwrap();
        let q = p.preview_design_graph(out).unwrap();
        let paving = q.paving.as_ref().unwrap();
        assert_eq!(paving.area_m2, 900.);
        assert_eq!(paving.volume_m3, 216.);
        p.apply_design_graph(&q).unwrap();
        let id = *active(&p, out).values().next().unwrap();
        assert_eq!(p.paving_quantities(id).unwrap().total_volume_m3, 216.);
        let Some(Artifact::Paving { paving }) = p.record(id) else {
            panic!()
        };
        let boundary = paving.boundary;
        p.execute(Command::Replace {
            id: boundary,
            shape: Shape::Polygon {
                vertices: vec![
                    Point2::new(0., 0.),
                    Point2::new(15., 0.),
                    Point2::new(15., 30.),
                    Point2::new(0., 30.),
                ],
            },
        })
        .unwrap();
        let before = p.get(boundary).unwrap().clone();
        let next = p.preview_design_graph(out).unwrap();
        assert_eq!(next.diff.protected, 1);
        p.apply_design_graph(&next).unwrap();
        assert_eq!(p.get(boundary), Some(&before));
        p.detach_generated(out, id).unwrap();
        assert!(p.preview_design_graph(out).is_err());
        assert!(p.record(id).is_some());
        assert_eq!(p.paving_quantities(id).unwrap().area_m2, 450.);
    }
    #[test]
    fn actual_site_axis_exclusion_and_other_branch_scope() {
        let mut p = site::reference_project().unwrap();
        let site = p.site().unwrap();
        let axis = site.paths[0].entity;
        let Shape::Polygon { vertices } = p.get(site.boundary).unwrap().shape.clone() else {
            panic!()
        };
        let source = surface(&mut p, vertices);
        let card = plant_card(&mut p, "Пример");
        let (mut g, field, out) = plant_graph(source, card);
        let axis_node = g
            .add_node(GraphNodeKind::Axis { path: Some(axis) }, [0., 100.])
            .unwrap();
        let path_node = g
            .add_node(
                GraphNodeKind::PathExclusion { clearance_m: 7. },
                [100., 100.],
            )
            .unwrap();
        let exclude = g.add_node(GraphNodeKind::Exclude, [160., 100.]).unwrap();
        g.connect(path_node, 0, axis_node).unwrap();
        g.connect(exclude, 0, field).unwrap();
        g.connect(exclude, 1, path_node).unwrap();
        g.connect(out, 0, exclude).unwrap();
        p.set_design_graph(g).unwrap();
        let preview = p.preview_design_graph(out).unwrap();
        assert_eq!(preview.terrain, GraphTerrain::Site);
        assert!(!preview.plants.is_empty());
        let geo = p
            .site()
            .unwrap()
            .geometry(|id| p.get(id).map(|e| &e.shape))
            .unwrap();
        for each in &preview.plants {
            assert!(!geo.paths[0].excludes(each.at, 9.5));
            assert!(geo.tin.sample(each.at).is_some());
        }
        p.apply_design_graph(&preview).unwrap();
        let first = active(&p, out);
        let mut graph = p.design_graph().clone();
        let other = graph.add_node(GraphNodeKind::Planting, [300., 0.]).unwrap();
        graph.connect(other, 0, exclude).unwrap();
        let pa = graph.node(out).unwrap().inputs[1].unwrap();
        graph.connect(other, 1, pa).unwrap();
        p.set_design_graph(graph).unwrap();
        let second = p.preview_design_graph(other).unwrap();
        p.apply_design_graph(&second).unwrap();
        assert_eq!(active(&p, out), first);
    }
}
