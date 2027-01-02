//! Typed, revision-scoped procedural graph. The cache owns derived values; sources remain project records.
pub mod composition;
use geometry::{Point2, Shape};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use terrain::{DrapedPath, PathDesign, TerrainSource, Tin, drape_path};
use vegetation::{PlantId, PlantInstance, PlantKind, ScatterSettings, scatter_cancellable};

pub type NodeId = u64;
pub type EntityId = u64;
const MAX_NODES: usize = 512;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    Boundary,
    Terrain,
    Axis,
    Surface,
    Density,
    Plants,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeKind {
    SiteBoundary,
    Terrain,
    Path { entity: EntityId },
    Offset { step_m: f64 },
    DensityField { plant: PlantKind },
    Scatter,
    PlantSet { overrides: Vec<ManualOverride> },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ManualOverride {
    Remove { id: PlantId },
    Move { id: PlantId, at: Point2 },
}
impl ManualOverride {
    fn id(&self) -> PlantId {
        match self {
            Self::Remove { id } | Self::Move { id, .. } => *id,
        }
    }
}
impl NodeKind {
    pub fn output(&self) -> Port {
        match self {
            Self::SiteBoundary => Port::Boundary,
            Self::Terrain => Port::Terrain,
            Self::Path { .. } => Port::Axis,
            Self::Offset { .. } => Port::Surface,
            Self::DensityField { .. } => Port::Density,
            Self::Scatter | Self::PlantSet { .. } => Port::Plants,
        }
    }
    fn ports(&self) -> (&'static [Port], Option<Port>) {
        match self {
            Self::SiteBoundary | Self::Terrain | Self::Path { .. } | Self::DensityField { .. } => {
                (&[], None)
            }
            Self::Offset { .. } => (&[Port::Axis, Port::Terrain], None),
            Self::Scatter => (
                &[Port::Boundary, Port::Terrain, Port::Density],
                Some(Port::Surface),
            ),
            Self::PlantSet { .. } => (
                &[Port::Boundary, Port::Terrain, Port::Plants, Port::Plants],
                Some(Port::Surface),
            ),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    pub inputs: Vec<NodeId>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub output: NodeId,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Sources {
    pub anchor: Point2,
    pub boundary: Vec<Point2>,
    pub terrain: TerrainSource,
    pub paths: BTreeMap<EntityId, PathDesign>,
    pub trees: ScatterSettings,
    pub grass: ScatterSettings,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    Invalid(String),
    Cancelled,
}
impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(s) => write!(f, "{s}"),
            Self::Cancelled => write!(f, "evaluation cancelled"),
        }
    }
}
impl std::error::Error for GraphError {}
fn invalid(s: impl Into<String>) -> GraphError {
    GraphError::Invalid(s.into())
}
impl Graph {
    /// Canonical site graph; the path list is sorted by stable source entity ID.
    pub fn for_paths(paths: impl IntoIterator<Item = EntityId>) -> Self {
        let mut nodes = vec![
            Node {
                id: 1,
                kind: NodeKind::SiteBoundary,
                inputs: vec![],
            },
            Node {
                id: 2,
                kind: NodeKind::Terrain,
                inputs: vec![],
            },
            Node {
                id: 3,
                kind: NodeKind::DensityField {
                    plant: PlantKind::Tree,
                },
                inputs: vec![],
            },
            Node {
                id: 4,
                kind: NodeKind::DensityField {
                    plant: PlantKind::Grass,
                },
                inputs: vec![],
            },
        ];
        let mut next = 5;
        let mut offsets = vec![];
        let path_ids = paths.into_iter().collect::<BTreeSet<_>>();
        for entity in path_ids {
            nodes.push(Node {
                id: next,
                kind: NodeKind::Path { entity },
                inputs: vec![],
            });
            nodes.push(Node {
                id: next + 1,
                kind: NodeKind::Offset { step_m: 0.75 },
                inputs: vec![next, 2],
            });
            offsets.push(next + 1);
            next += 2;
        }
        let scatter_inputs = |density| [vec![1, 2, density], offsets.clone()].concat();
        nodes.push(Node {
            id: next,
            kind: NodeKind::Scatter,
            inputs: scatter_inputs(3),
        });
        nodes.push(Node {
            id: next + 1,
            kind: NodeKind::Scatter,
            inputs: scatter_inputs(4),
        });
        nodes.push(Node {
            id: next + 2,
            kind: NodeKind::PlantSet { overrides: vec![] },
            inputs: [vec![1, 2, next, next + 1], offsets].concat(),
        });
        Self {
            nodes,
            output: next + 2,
        }
    }
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    /// Type, arity, dangling-edge, unique-ID and cycle validation. Every node is checked, even if not connected to the output.
    pub fn validate(&self) -> Result<Vec<NodeId>, GraphError> {
        if self.nodes.is_empty() || self.nodes.len() > MAX_NODES {
            return Err(invalid("invalid graph size"));
        }
        let mut nodes = BTreeMap::new();
        for n in &self.nodes {
            if n.id == 0 || nodes.insert(n.id, n).is_some() {
                return Err(invalid("duplicate/zero node ID"));
            }
            match &n.kind {
                NodeKind::Offset { step_m }
                    if !step_m.is_finite() || *step_m < geometry::TOLERANCE_M =>
                {
                    return Err(invalid("invalid offset step in metres"));
                }
                NodeKind::PlantSet { overrides } => {
                    let mut ids = BTreeSet::new();
                    for entry in overrides {
                        if !ids.insert(entry.id())
                            || matches!(entry,ManualOverride::Move{at,..} if !at.finite())
                        {
                            return Err(invalid("duplicate or invalid manual override"));
                        }
                    }
                }
                _ => {}
            }
        }
        if !matches!(
            nodes.get(&self.output).map(|n| &n.kind),
            Some(NodeKind::PlantSet { .. })
        ) {
            return Err(invalid("output must be PlantSet"));
        }
        for n in &self.nodes {
            let (fixed, tail) = n.kind.ports();
            if n.inputs.len() < fixed.len() || (tail.is_none() && n.inputs.len() != fixed.len()) {
                return Err(invalid(format!("node {}: wrong input count", n.id)));
            }
            for (i, id) in n.inputs.iter().enumerate() {
                let src = nodes
                    .get(id)
                    .ok_or_else(|| invalid(format!("missing input {id}")))?;
                let expected = fixed
                    .get(i)
                    .copied()
                    .or(tail)
                    .ok_or_else(|| invalid("too many inputs"))?;
                if src.kind.output() != expected {
                    return Err(invalid(format!(
                        "node {}: port {i} expects {expected:?}, got {:?}",
                        n.id,
                        src.kind.output()
                    )));
                }
            }
        }
        let mut states = BTreeMap::new();
        let mut ordered = vec![];
        fn visit(
            id: NodeId,
            nodes: &BTreeMap<NodeId, &Node>,
            states: &mut BTreeMap<NodeId, u8>,
            ordered: &mut Vec<NodeId>,
        ) -> Result<(), GraphError> {
            match states.get(&id) {
                Some(1) => return Err(invalid("graph cycle")),
                Some(2) => return Ok(()),
                _ => {}
            }
            states.insert(id, 1);
            for &dep in &nodes[&id].inputs {
                visit(dep, nodes, states, ordered)?;
            }
            states.insert(id, 2);
            ordered.push(id);
            Ok(())
        }
        for &id in nodes.keys() {
            visit(id, &nodes, &mut states, &mut ordered)?;
        }
        Ok(ordered)
    }
    /// A site output must consume both scatter kinds, the same source terrain/boundary,
    /// and all project path surfaces (not an unrelated preview). Prevents inconsistent exports.
    pub fn validate_site(&self, sources: &Sources) -> Result<Vec<NodeId>, GraphError> {
        let order = self.validate()?;
        let terminal = self.node(self.output).unwrap();
        let b = terminal.inputs[0];
        let t = terminal.inputs[1];
        let offsets = &terminal.inputs[4..];
        let mut entities = BTreeSet::new();
        for &id in offsets {
            let n = self.node(id).unwrap();
            let axis = self.node(n.inputs[0]).unwrap();
            let NodeKind::Path { entity } = axis.kind else {
                unreachable!()
            };
            if n.inputs[1] != t || !sources.paths.contains_key(&entity) || !entities.insert(entity)
            {
                return Err(invalid(
                    "output paths must uniquely reference project paths on the same terrain",
                ));
            }
        }
        if entities != sources.paths.keys().copied().collect() {
            return Err(invalid("output does not include every project path"));
        }
        let mut kinds = BTreeSet::new();
        for &id in &terminal.inputs[2..4] {
            let n = self.node(id).unwrap();
            if !matches!(n.kind, NodeKind::Scatter)
                || n.inputs[0] != b
                || n.inputs[1] != t
                || n.inputs[3..] != *offsets
            {
                return Err(invalid("PlantSet requires two coherent Scatter inputs"));
            }
            let Some(Node {
                kind: NodeKind::DensityField { plant },
                ..
            }) = self.node(n.inputs[2])
            else {
                return Err(invalid("scatter density input"));
            };
            kinds.insert(*plant);
        }
        if kinds != BTreeSet::from([PlantKind::Tree, PlantKind::Grass]) {
            return Err(invalid("both tree and grass fields required"));
        }
        Ok(order)
    }
    /// Transactional edge edit: failed type/cycle check leaves original graph unchanged.
    pub fn connect(
        &mut self,
        node: NodeId,
        port: usize,
        upstream: NodeId,
    ) -> Result<(), GraphError> {
        let mut trial = self.clone();
        let n = trial
            .nodes
            .iter_mut()
            .find(|n| n.id == node)
            .ok_or_else(|| invalid("unknown node"))?;
        let socket = n
            .inputs
            .get_mut(port)
            .ok_or_else(|| invalid("unknown port"))?;
        *socket = upstream;
        trial.validate()?;
        *self = trial;
        Ok(())
    }
}
#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);
impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    fn checkpoint(&self) -> Result<(), GraphError> {
        if self.cancelled() {
            Err(GraphError::Cancelled)
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
enum SourceKey {
    None,
    Boundary(Vec<Point2>),
    Terrain(TerrainSource),
    Path(PathDesign),
    Density(ScatterSettings),
    Anchor(Point2),
}
#[derive(Debug)]
pub struct PathSurface {
    pub design: PathDesign,
    pub surface: DrapedPath,
}
#[derive(Debug)]
pub enum Value {
    Boundary(Vec<Point2>),
    Terrain(Arc<Tin>),
    Axis(PathDesign),
    Surface(PathSurface),
    Density(ScatterSettings),
    Plants(Vec<PlantInstance>),
}
#[derive(Clone)]
struct Cached {
    node: Node,
    key: SourceKey,
    value: Arc<Value>,
}
#[derive(Default)]
pub struct Engine {
    cache: BTreeMap<NodeId, Cached>,
}
#[derive(Debug)]
pub struct Evaluation {
    pub revision: u64,
    pub recomputed: Vec<NodeId>,
    pub reused: Vec<NodeId>,
    pub terrain: Arc<Tin>,
    pub boundary: Vec<Point2>,
    pub paths: Vec<PathDesign>,
    pub surfaces: Vec<DrapedPath>,
    pub plants: Vec<PlantInstance>,
}
impl Engine {
    /// Evaluate into a new cache, publish only on success. A cancellation or invalid geometry
    /// leaves the prior cache intact and never returns an output labelled with the new revision.
    pub fn evaluate(
        &mut self,
        revision: u64,
        graph: &Graph,
        src: &Sources,
        cancel: &CancelToken,
    ) -> Result<Evaluation, GraphError> {
        cancel.checkpoint()?;
        let order = graph.validate_site(src)?;
        let mut stage = BTreeMap::<NodeId, Cached>::new();
        let mut dirty = BTreeSet::new();
        let mut recomputed = vec![];
        let mut reused = vec![];
        for id in order {
            cancel.checkpoint()?;
            let n = graph.node(id).unwrap();
            let key = match &n.kind {
                NodeKind::SiteBoundary => SourceKey::Boundary(src.boundary.clone()),
                NodeKind::Terrain => SourceKey::Terrain(src.terrain.clone()),
                NodeKind::Path { entity } => SourceKey::Path(
                    src.paths
                        .get(entity)
                        .ok_or_else(|| invalid("path source missing"))?
                        .clone(),
                ),
                NodeKind::DensityField { plant } => {
                    SourceKey::Density(if *plant == PlantKind::Tree {
                        src.trees.clone()
                    } else {
                        src.grass.clone()
                    })
                }
                NodeKind::Scatter => SourceKey::Anchor(src.anchor),
                _ => SourceKey::None,
            };
            if let Some(old) = self.cache.get(&id)
                && old.node == *n
                && old.key == key
                && !n.inputs.iter().any(|id| dirty.contains(id))
            {
                stage.insert(id, old.clone());
                reused.push(id);
                continue;
            }
            let inputs = n
                .inputs
                .iter()
                .map(|id| stage[id].value.as_ref())
                .collect::<Vec<_>>();
            let value = evaluate_node(n, &key, &inputs, src, cancel)?;
            stage.insert(
                id,
                Cached {
                    node: n.clone(),
                    key,
                    value: Arc::new(value),
                },
            );
            dirty.insert(id);
            recomputed.push(id);
        }
        cancel.checkpoint()?;
        let terminal = graph.node(graph.output).unwrap();
        let get = |id: NodeId| stage[&id].value.as_ref();
        let Value::Boundary(boundary) = get(terminal.inputs[0]) else {
            unreachable!()
        };
        let Value::Terrain(terrain) = get(terminal.inputs[1]) else {
            unreachable!()
        };
        let Value::Plants(plants) = get(graph.output) else {
            unreachable!()
        };
        let mut paths = vec![];
        let mut surfaces = vec![];
        for &id in &terminal.inputs[4..] {
            let Value::Surface(path) = get(id) else {
                unreachable!()
            };
            paths.push(path.design.clone());
            surfaces.push(path.surface.clone());
        }
        let result = Evaluation {
            revision,
            recomputed,
            reused,
            terrain: terrain.clone(),
            boundary: boundary.clone(),
            paths,
            surfaces,
            plants: plants.clone(),
        };
        self.cache = stage;
        Ok(result)
    }
}
fn evaluate_node(
    node: &Node,
    key: &SourceKey,
    inputs: &[&Value],
    src: &Sources,
    cancel: &CancelToken,
) -> Result<Value, GraphError> {
    match (&node.kind, key) {
        (NodeKind::SiteBoundary, SourceKey::Boundary(boundary)) => {
            (Shape::Polygon {
                vertices: boundary.clone(),
            })
            .validate()
            .map_err(|e| invalid(e.to_string()))?;
            Ok(Value::Boundary(boundary.clone()))
        }
        (NodeKind::Terrain, SourceKey::Terrain(source)) => Ok(Value::Terrain(Arc::new(
            source.build().map_err(|e| invalid(e.to_string()))?,
        ))),
        (NodeKind::Path { .. }, SourceKey::Path(path)) => {
            path.validate().map_err(|e| invalid(e.to_string()))?;
            Ok(Value::Axis(path.clone()))
        }
        (NodeKind::DensityField { .. }, SourceKey::Density(s)) => {
            s.validate().map_err(|e| invalid(e.to_string()))?;
            Ok(Value::Density(s.clone()))
        }
        (NodeKind::Offset { step_m }, _) => {
            let [Value::Axis(path), Value::Terrain(tin)] = inputs else {
                unreachable!()
            };
            Ok(Value::Surface(PathSurface {
                design: path.clone(),
                surface: drape_path(tin, path, *step_m).map_err(|e| invalid(e.to_string()))?,
            }))
        }
        (NodeKind::Scatter, _) => {
            let [
                Value::Boundary(boundary),
                Value::Terrain(tin),
                Value::Density(settings),
                rest @ ..,
            ] = inputs
            else {
                unreachable!()
            };
            let paths = path_designs(rest);
            let result = scatter_cancellable(tin, boundary, src.anchor, &paths, settings, || {
                cancel.cancelled()
            });
            match result {
                Ok(plants) => Ok(Value::Plants(plants)),
                Err(vegetation::ScatterError::Cancelled) => Err(GraphError::Cancelled),
                Err(e) => Err(invalid(e.to_string())),
            }
        }
        (NodeKind::PlantSet { overrides }, _) => {
            let [
                Value::Boundary(boundary),
                Value::Terrain(tin),
                Value::Plants(a),
                Value::Plants(b),
                rest @ ..,
            ] = inputs
            else {
                unreachable!()
            };
            if boundary.iter().any(|&p| tin.sample(p).is_none()) {
                return Err(invalid("boundary lies outside terrain extent"));
            }
            let paths = path_designs(rest);
            let changes: BTreeMap<_, _> =
                overrides.iter().map(|entry| (entry.id(), entry)).collect();
            let mut ids = BTreeSet::new();
            let mut result = Vec::with_capacity(a.len() + b.len());
            for mut plant in a.iter().chain(b).copied() {
                cancel.checkpoint()?;
                if !ids.insert(plant.id) {
                    return Err(invalid("duplicate plant ID"));
                }
                match changes.get(&plant.id) {
                    Some(ManualOverride::Remove { .. }) => continue,
                    Some(ManualOverride::Move { at, .. }) => {
                        let settings = if plant.id.kind == PlantKind::Tree {
                            &src.trees
                        } else {
                            &src.grass
                        };
                        let margin = settings.spacing
                            * if plant.id.kind == PlantKind::Tree {
                                0.25
                            } else {
                                0.08
                            };
                        let Some(hit) = tin
                            .sample(*at)
                            .filter(|s| s.slope_degrees <= settings.max_slope)
                        else {
                            return Err(invalid("manual move off terrain or too steep"));
                        };
                        if !spatial::contains_polygon(boundary, *at)
                            || paths.iter().any(|p| p.excludes(*at, margin))
                        {
                            return Err(invalid(
                                "manual move intersects protected path or leaves boundary",
                            ));
                        }
                        plant.at = *at;
                        plant.elevation = hit.elevation;
                    }
                    None => {}
                }
                result.push(plant);
            }
            Ok(Value::Plants(result))
        }
        _ => Err(invalid("invalid node source")),
    }
}
fn path_designs(values: &[&Value]) -> Vec<PathDesign> {
    values
        .iter()
        .map(|v| match v {
            Value::Surface(s) => s.design.clone(),
            _ => unreachable!(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrain::Sample;
    fn sources() -> Sources {
        let boundary = vec![
            Point2::new(0., 0.),
            Point2::new(20., 0.),
            Point2::new(20., 20.),
            Point2::new(0., 20.),
        ];
        let terrain = TerrainSource {
            samples: boundary
                .iter()
                .map(|&at| Sample { at, elevation: 0. })
                .collect(),
            breaklines: vec![],
        };
        let path = PathDesign {
            axis: vec![Point2::new(3., 10.), Point2::new(17., 10.)],
            width: 2.,
        };
        let settings = |kind, spacing| ScatterSettings {
            seed: 42,
            kind,
            spacing,
            density: 1.,
            max_slope: 45.,
            patches: vec![],
        };
        Sources {
            anchor: Point2::new(0., 0.),
            boundary,
            terrain,
            paths: BTreeMap::from([(52, path)]),
            trees: settings(PlantKind::Tree, 2.),
            grass: settings(PlantKind::Grass, 0.5),
        }
    }
    #[test]
    fn rejects_type_cycle_and_incoherent_paths() {
        let mut graph = Graph::for_paths([52]);
        assert!(graph.validate_site(&sources()).is_ok());
        let before = graph.clone();
        assert!(graph.connect(6, 0, 2).is_err());
        assert_eq!(graph, before);
        assert!(
            graph
                .connect(graph.output, 2, graph.output)
                .unwrap_err()
                .to_string()
                .contains("cycle")
        );
        assert_eq!(graph, before);
        graph
            .nodes
            .iter_mut()
            .find(|n| n.id == 7)
            .unwrap()
            .inputs
            .pop();
        assert!(graph.validate().is_ok());
        assert!(graph.validate_site(&sources()).is_err());
    }
    #[test]
    fn dirty_propagates_path_change_and_seed_only_to_dependents() {
        let graph = Graph::for_paths([52]);
        let mut sources = sources();
        let mut engine = Engine::default();
        let token = CancelToken::default();
        let first = engine.evaluate(1, &graph, &sources, &token).unwrap();
        assert_eq!(first.recomputed.len(), graph.nodes.len());
        let unchanged = engine.evaluate(1, &graph, &sources, &token).unwrap();
        assert!(unchanged.recomputed.is_empty());
        assert_eq!(first.plants, unchanged.plants);
        sources
            .paths
            .get_mut(&52)
            .unwrap()
            .axis
            .iter_mut()
            .for_each(|p| p.y += 3.);
        let second = engine.evaluate(2, &graph, &sources, &token).unwrap();
        assert_eq!(second.reused, vec![1, 2, 3, 4]);
        assert_eq!(second.recomputed, vec![5, 6, 7, 8, 9]);
        assert_ne!(first.plants, second.plants);
        assert_ne!(first.surfaces, second.surfaces);
        assert!(
            second
                .plants
                .iter()
                .all(|p| !second.paths[0].excludes(p.at, 0.))
        );
        sources.trees.seed += 1;
        let third = engine.evaluate(3, &graph, &sources, &token).unwrap();
        assert_eq!(third.recomputed, vec![3, 7, 9]);
        assert!(Arc::ptr_eq(&second.terrain, &third.terrain));
        let full = Engine::default()
            .evaluate(3, &graph, &sources, &token)
            .unwrap();
        assert_eq!(third.plants, full.plants);
    }
    #[test]
    fn cancellation_and_manual_override_are_transactional() {
        let mut graph = Graph::for_paths([52]);
        let mut sources = sources();
        let mut engine = Engine::default();
        let token = CancelToken::default();
        let first = engine.evaluate(1, &graph, &sources, &token).unwrap();
        let id = first.plants[0].id;
        let NodeKind::PlantSet { overrides } = &mut graph.nodes.last_mut().unwrap().kind else {
            unreachable!()
        };
        overrides.push(ManualOverride::Remove { id });
        let removed = engine.evaluate(2, &graph, &sources, &token).unwrap();
        assert_eq!(removed.recomputed, vec![9]);
        assert_eq!(removed.plants.len() + 1, first.plants.len());
        assert!(!removed.plants.iter().any(|p| p.id == id));
        sources.grass.seed += 1;
        let cancelled = CancelToken::default();
        cancelled.cancel();
        assert_eq!(
            engine
                .evaluate(3, &graph, &sources, &cancelled)
                .unwrap_err(),
            GraphError::Cancelled
        );
        let fresh = engine.evaluate(3, &graph, &sources, &token).unwrap();
        assert_eq!(fresh.recomputed, vec![4, 8, 9]);
        assert_eq!(fresh.revision, 3);
        let NodeKind::PlantSet { overrides } = &mut graph.nodes.last_mut().unwrap().kind else {
            unreachable!()
        };
        overrides[0] = ManualOverride::Move {
            id,
            at: Point2::new(10., 10.),
        };
        assert!(engine.evaluate(4, &graph, &sources, &token).is_err());
        let NodeKind::PlantSet { overrides } = &mut graph.nodes.last_mut().unwrap().kind else {
            unreachable!()
        };
        overrides[0] = ManualOverride::Remove { id };
        assert!(
            engine
                .evaluate(3, &graph, &sources, &token)
                .unwrap()
                .recomputed
                .is_empty()
        );
    }
}
