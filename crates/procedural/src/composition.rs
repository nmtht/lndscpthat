//! P3 immutable, typed concept-composition graph. All space is native f64
//! Geometry 2.0: this module never allocates project entities or writes a scene.
use crate::CancelToken;
use geometry::{
    Point2,
    v2::{CurvePath, MultiRegion2, Region2, WidthProfile},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};
use terrain::TerrainSource;

mod solver;
#[cfg(test)]
mod tests;

pub const ALGORITHM_VERSION: u32 = 1;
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
id!(CompositionId);
id!(GraphNodeId);
id!(GraphEdgeId);
id!(SourceOwnerId);
id!(AnchorId);
id!(VariantId);
id!(OverrideId);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeStyle {
    Bioflow,
    GreenRooms,
    Radial,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortId {
    Domain,
    Guides,
    Anchors,
    Field,
    Network,
    Paths,
    Zones,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    Domain,
    Guides,
    Anchors,
    Field,
    Network,
    Paths,
    Zones,
    Composition,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operator {
    Domain,
    Guides,
    Anchors,
    Field {
        style: RecipeStyle,
        direction_rad: f64,
        curvature: f64,
        attraction: f64,
    },
    Network {
        width_m: f64,
        spacing_m: f64,
        clearance_m: f64,
        /// Maximum absolute longitudinal grade in percent (rise/run × 100).
        max_grade: Option<f64>,
    },
    Footprint,
    ResidualZones {
        min_area_m2: f64,
    },
    Compose,
}
impl Operator {
    pub fn inputs(&self) -> &'static [(PortId, ValueKind)] {
        use PortId as P;
        use ValueKind as V;
        match self {
            Self::Domain | Self::Guides | Self::Anchors => &[],
            Self::Field { .. } => &[
                (P::Domain, V::Domain),
                (P::Guides, V::Guides),
                (P::Anchors, V::Anchors),
            ],
            Self::Network { .. } => &[
                (P::Domain, V::Domain),
                (P::Anchors, V::Anchors),
                (P::Field, V::Field),
            ],
            Self::Footprint => &[(P::Network, V::Network)],
            Self::ResidualZones { .. } => &[
                (P::Domain, V::Domain),
                (P::Paths, V::Paths),
                (P::Field, V::Field),
            ],
            Self::Compose => &[
                (P::Domain, V::Domain),
                (P::Paths, V::Paths),
                (P::Zones, V::Zones),
                (P::Anchors, V::Anchors),
            ],
        }
    }
    pub fn output(&self) -> ValueKind {
        match self {
            Self::Domain => ValueKind::Domain,
            Self::Guides => ValueKind::Guides,
            Self::Anchors => ValueKind::Anchors,
            Self::Field { .. } => ValueKind::Field,
            Self::Network { .. } => ValueKind::Network,
            Self::Footprint => ValueKind::Paths,
            Self::ResidualZones { .. } => ValueKind::Zones,
            Self::Compose => ValueKind::Composition,
        }
    }
    pub fn validate(&self) -> Result<(), CompositionError> {
        let valid = |x: f64, lo: f64, hi: f64| x.is_finite() && (lo..=hi).contains(&x);
        let ok = match self {
            Self::Field {
                direction_rad,
                curvature,
                attraction,
                ..
            } => {
                valid(
                    *direction_rad,
                    -std::f64::consts::TAU,
                    std::f64::consts::TAU,
                ) && valid(*curvature, 0., 1.)
                    && valid(*attraction, 0., 1.)
            }
            Self::Network {
                width_m,
                spacing_m,
                clearance_m,
                max_grade,
            } => {
                valid(*width_m, 0.5, 20.)
                    && valid(*spacing_m, 2., 100.)
                    && valid(*clearance_m, 0., 20.)
                    && max_grade.is_none_or(|v| valid(v, 1., 100.))
            }
            Self::ResidualZones { min_area_m2 } => valid(*min_area_m2, 0.01, 100_000.),
            _ => true,
        };
        if !ok {
            return Err(CompositionError::InvalidGraph(
                "Параметр вне допустимых границ".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphNode {
    pub id: GraphNodeId,
    pub operator: Operator,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphEdge {
    pub id: GraphEdgeId,
    pub from: GraphNodeId,
    pub to: GraphNodeId,
    pub port: PortId,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub output: GraphNodeId,
}
impl CompositionGraph {
    pub fn preset(style: RecipeStyle) -> Self {
        use Operator::*;
        use PortId as P;
        let nodes = vec![
            Domain,
            Guides,
            Anchors,
            Field {
                style,
                direction_rad: 0.35,
                curvature: if style == RecipeStyle::Bioflow {
                    0.8
                } else {
                    0.35
                },
                attraction: 0.65,
            },
            Network {
                width_m: 2.5,
                spacing_m: 12.,
                clearance_m: 0.5,
                max_grade: None,
            },
            Footprint,
            ResidualZones { min_area_m2: 6. },
            Compose,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, operator)| GraphNode {
            id: GraphNodeId(i as u64 + 1),
            operator,
        })
        .collect();
        let edges = [
            (1, 4, P::Domain),
            (2, 4, P::Guides),
            (3, 4, P::Anchors),
            (1, 5, P::Domain),
            (3, 5, P::Anchors),
            (4, 5, P::Field),
            (5, 6, P::Network),
            (1, 7, P::Domain),
            (6, 7, P::Paths),
            (4, 7, P::Field),
            (1, 8, P::Domain),
            (6, 8, P::Paths),
            (7, 8, P::Zones),
            (3, 8, P::Anchors),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (from, to, port))| GraphEdge {
            id: GraphEdgeId(i as u64 + 1),
            from: GraphNodeId(from),
            to: GraphNodeId(to),
            port,
        })
        .collect();
        Self {
            nodes,
            edges,
            output: GraphNodeId(8),
        }
    }
    pub fn validate(&self) -> Result<Vec<GraphNodeId>, CompositionError> {
        let bad = |s: &str| CompositionError::InvalidGraph(s.into());
        if self.nodes.is_empty() || self.nodes.len() > 64 || self.edges.len() > 256 {
            return Err(bad("Граф пуст или превышает лимит"));
        }
        let mut nodes = BTreeMap::new();
        for n in &self.nodes {
            if n.id.0 == 0 || nodes.insert(n.id, n).is_some() {
                return Err(bad("Повторный либо нулевой ID узла"));
            }
            n.operator.validate()?;
        }
        if nodes
            .get(&self.output)
            .is_none_or(|n| n.operator.output() != ValueKind::Composition)
        {
            return Err(bad("Выход графа должен быть композицией"));
        }
        let mut edge_ids = BTreeSet::new();
        let mut input = BTreeMap::<(GraphNodeId, PortId), GraphNodeId>::new();
        for e in &self.edges {
            if e.id.0 == 0 || !edge_ids.insert(e.id) {
                return Err(bad("Повторный либо нулевой ID связи"));
            }
            let a = nodes
                .get(&e.from)
                .ok_or_else(|| bad("Неизвестный исходный узел"))?;
            let b = nodes
                .get(&e.to)
                .ok_or_else(|| bad("Неизвестный целевой узел"))?;
            if !b.operator.inputs().contains(&(e.port, a.operator.output())) {
                return Err(bad("Несовместимые типы портов"));
            }
            if input.insert((e.to, e.port), e.from).is_some() {
                return Err(bad("В одном порте несколько связей"));
            }
        }
        for n in nodes.values() {
            for &(p, _) in n.operator.inputs() {
                if !input.contains_key(&(n.id, p)) {
                    return Err(bad("Отсутствует обязательная связь"));
                }
            }
        }
        fn visit(
            id: GraphNodeId,
            nodes: &BTreeMap<GraphNodeId, &GraphNode>,
            input: &BTreeMap<(GraphNodeId, PortId), GraphNodeId>,
            active: &mut BTreeSet<GraphNodeId>,
            done: &mut BTreeSet<GraphNodeId>,
            order: &mut Vec<GraphNodeId>,
        ) -> Result<(), CompositionError> {
            if done.contains(&id) {
                return Ok(());
            }
            if !active.insert(id) {
                return Err(CompositionError::InvalidGraph("Цикл".into()));
            }
            for &(p, _) in nodes[&id].operator.inputs() {
                visit(input[&(id, p)], nodes, input, active, done, order)?;
            }
            active.remove(&id);
            done.insert(id);
            order.push(id);
            Ok(())
        }
        let mut order = Vec::new();
        let mut done = BTreeSet::new();
        let mut active = BTreeSet::new();
        visit(
            self.output,
            &nodes,
            &input,
            &mut active,
            &mut done,
            &mut order,
        )?;
        // All nodes must be structurally valid, even disconnected scratch nodes.
        for &id in nodes.keys() {
            visit(id, &nodes, &input, &mut active, &mut done, &mut order)?;
        }
        Ok(order)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRegion {
    pub owner: SourceOwnerId,
    pub region: MultiRegion2,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceGuide {
    pub owner: SourceOwnerId,
    pub curve: CurvePath,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorRole {
    Entrance,
    Attractor,
    Repulsor,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub id: AnchorId,
    pub at: Point2,
    pub role: AnchorRole,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationInput {
    pub composition: CompositionId,
    pub graph: CompositionGraph,
    pub seed: u64,
    pub boundary_owner: SourceOwnerId,
    pub boundary: Region2,
    pub exclusions: Vec<SourceRegion>,
    pub guides: Vec<SourceGuide>,
    pub anchors: Vec<Anchor>,
    pub terrain: Option<TerrainSource>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvaluationLimits {
    pub max_grid_cells: usize,
    pub max_work: usize,
    pub max_outputs: usize,
    pub max_vertices: usize,
}
impl Default for EvaluationLimits {
    fn default() -> Self {
        Self {
            max_grid_cells: 60_000,
            max_work: 4_000_000,
            max_outputs: 96,
            max_vertices: 100_000,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputKey {
    pub composition: CompositionId,
    pub node: GraphNodeId,
    pub source: SourceOwnerId,
    pub branch: Vec<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneFunction {
    Planting,
    Recreation,
    Activity,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OutputGeometry {
    Path {
        curve: CurvePath,
        width: WidthProfile,
        footprint: MultiRegion2,
    },
    Zone {
        region: Region2,
        function: ZoneFunction,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedOutput {
    pub key: OutputKey,
    pub geometry: OutputGeometry,
    pub source_refs: Vec<SourceOwnerId>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionMetrics {
    pub path_length_m: f64,
    pub path_area_m2: f64,
    pub zone_area_m2: f64,
    pub unallocated_m2: f64,
    pub reachable_entrances: usize,
    pub required_entrances: usize,
    /// Actual longitudinal grade percent along flattened native chords; None without TIN.
    pub grade_max: Option<f64>,
    /// Worst geometric distance from explicit attractor to generated path
    /// material. Soft design feedback only, None if no attractor specified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_attractor_distance_m: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationResult {
    pub algorithm_version: u32,
    pub outputs: Vec<ProposedOutput>,
    pub metrics: CompositionMetrics,
    pub trace: Vec<GraphNodeId>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompositionError {
    InvalidGraph(String),
    InvalidInput(String),
    Infeasible(String),
    Geometry(String),
    Budget,
    Cancelled,
}
impl fmt::Display for CompositionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGraph(s) => write!(f, "Граф: {s}"),
            Self::InvalidInput(s) => write!(f, "Исходные данные: {s}"),
            Self::Infeasible(s) => write!(f, "Нет допустимого решения: {s}"),
            Self::Geometry(s) => write!(f, "Геометрия: {s}"),
            Self::Budget => write!(
                f,
                "Достигнут предел вычислений. Уменьшите область или детализацию."
            ),
            Self::Cancelled => write!(f, "Расчёт отменён"),
        }
    }
}
impl std::error::Error for CompositionError {}
impl From<geometry::v2::V2Error> for CompositionError {
    fn from(e: geometry::v2::V2Error) -> Self {
        Self::Geometry(e.to_string())
    }
}
pub fn evaluate(
    input: &EvaluationInput,
    cancel: &CancelToken,
    limits: EvaluationLimits,
) -> Result<EvaluationResult, CompositionError> {
    solver::evaluate(input, cancel, limits)
}
