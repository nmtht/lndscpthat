//! Native graph interaction state. All graph topology, ownership and generated records
//! live in the Project; preview and pointer gestures are not durable model mutations.
use bevy::prelude::*;
use project::{
    Artifact, EntityId, Project,
    design_graph::{DesignGraph, GraphNode, GraphNodeKind, GraphPort, GraphPreview, NodeId},
    design_patterns::{PathPattern, PatternOptions, ZonePattern},
    organic_patterns::{FlowOptions, FlowPreset},
};
pub(super) const CARD_W: f32 = 208.;
pub(super) const PORT_STEP: f32 = 28.;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Drag {
    pub id: NodeId,
    pub start: Vec2,
    pub original: [f64; 2],
    pub delta: Vec2,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct State {
    pub open: bool,
    pub plan: bool,
    pub selected: Option<NodeId>,
    pub pending: Option<NodeId>,
    pub adding: bool,
    pub picker: Option<Choice>,
    pub pattern_gallery: bool,
    pub list_start: usize,
    pub pan: Vec2,
    pub zoom: f32,
    pub preview: Option<GraphPreview>,
    pub output: Option<NodeId>,
    pub drag: Option<Drag>,
    pub lock_start: usize,
}
impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            plan: false,
            selected: None,
            pending: None,
            adding: false,
            picker: None,
            pattern_gallery: false,
            list_start: 0,
            pan: Vec2::new(20., 20.),
            zoom: 1.,
            preview: None,
            output: None,
            drag: None,
            lock_start: 0,
        }
    }
}
pub(super) fn is_result(port: GraphPort) -> bool {
    matches!(
        port,
        GraphPort::Plants | GraphPort::Paving | GraphPort::Zones | GraphPort::Paths
    )
}
pub(super) fn is_previewable(port: GraphPort) -> bool {
    is_result(port) || port == GraphPort::FlowField
}
fn output_kind(k: &GraphNodeKind) -> bool {
    is_previewable(k.output())
}
impl State {
    pub fn prune(&mut self, p: &Project) {
        let g = p.design_graph();
        let has = |id| g.nodes.iter().any(|n| n.id == id);
        if self.selected.is_some_and(|id| !has(id)) {
            self.selected = None;
            self.picker = None;
        }
        if self.pending.is_some_and(|id| !has(id)) {
            self.pending = None;
        }
        if self.output.is_some_and(|id| !has(id)) {
            self.output = None;
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|v| v.revision != p.revision())
        {
            self.preview = None;
        }
        self.drag = None;
    }
    pub fn select(&mut self, g: &DesignGraph, id: NodeId) {
        if self.preview.as_ref().is_some_and(|p| p.output != id) {
            self.preview = None;
        }
        if let Some(n) = g.nodes.iter().find(|n| n.id == id) {
            self.selected = Some(id);
            self.adding = false;
            self.picker = None;
            self.pattern_gallery = false;
            if output_kind(&n.kind) {
                self.output = Some(id);
                self.lock_start = 0;
            }
        }
    }
    pub fn fit(&mut self, g: &DesignGraph, size: Vec2) {
        if g.nodes.is_empty() {
            self.pan = Vec2::new(20., 20.);
            self.zoom = 1.;
            return;
        }
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for n in &g.nodes {
            let p = Vec2::new(n.position[0] as f32, n.position[1] as f32);
            lo = lo.min(p);
            hi = hi.max(p + Vec2::new(CARD_W, node_height(n)));
        }
        let extent = (hi - lo).max(Vec2::splat(1.));
        let available = (size - Vec2::splat(76.)).max(Vec2::splat(80.));
        self.zoom = (available.x / extent.x)
            .min(available.y / extent.y)
            .clamp(0.30, 1.15);
        self.pan = size * 0.5 - (lo + hi) * 0.5 * self.zoom;
    }
    pub fn zoom_at(&mut self, at: Vec2, amount: f32) {
        let old = self.zoom;
        self.zoom = (old * (amount * 0.12).exp()).clamp(0.25, 1.8);
        self.pan = at - (at - self.pan) * (self.zoom / old);
    }
    pub fn pan_by(&mut self, delta: Vec2) {
        self.pan += delta;
    }
    pub fn press(&mut self, g: &DesignGraph, at: Vec2) {
        self.picker = None;
        self.pattern_gallery = false;
        self.adding = false;
        self.drag = None;
        if let Some(n) = g
            .nodes
            .iter()
            .rev()
            .find(|n| node_rect(self, n).contains(at))
        {
            let original = n.position;
            let id = n.id;
            self.select(g, id);
            self.drag = Some(Drag {
                id,
                start: at,
                original,
                delta: Vec2::ZERO,
            });
        } else {
            self.selected = None;
            self.pending = None;
        }
    }
    pub fn motion(&mut self, at: Vec2) {
        if let Some(d) = &mut self.drag {
            d.delta = at - d.start;
        }
    }
    pub fn finish_drag(&mut self) -> Option<(NodeId, [f64; 2])> {
        let d = self.drag.take()?;
        if d.delta.length() < 3. {
            return None;
        }
        Some((
            d.id,
            [
                d.original[0] + f64::from(d.delta.x / self.zoom),
                d.original[1] + f64::from(d.delta.y / self.zoom),
            ],
        ))
    }
    pub fn add_position(&self, g: &DesignGraph) -> [f64; 2] {
        for i in 0..512 {
            let at = [40. + (i % 3) as f64 * 266., 40. + (i / 3) as f64 * 190.];
            if g.nodes.iter().all(|n| {
                (n.position[0] - at[0]).abs() > 210. || (n.position[1] - at[1]).abs() > 155.
            }) {
                return at;
            }
        }
        [40., 40. + g.nodes.len() as f64 * 190.]
    }
}
fn node_height(n: &GraphNode) -> f32 {
    (76. + n.kind.inputs().len() as f32 * PORT_STEP).max(110.)
}
pub(super) fn node_rect(s: &State, n: &GraphNode) -> Rect {
    let mut at = Vec2::new(n.position[0] as f32, n.position[1] as f32) * s.zoom + s.pan;
    if let Some(d) = s.drag
        && d.id == n.id
    {
        at += d.delta;
    }
    Rect::from_corners(at, at + Vec2::new(CARD_W, node_height(n)) * s.zoom)
}
pub(super) fn input_pos(s: &State, n: &GraphNode, slot: usize) -> Vec2 {
    let r = node_rect(s, n);
    Vec2::new(r.min.x, r.min.y + (62. + slot as f32 * PORT_STEP) * s.zoom)
}
pub(super) fn output_pos(s: &State, n: &GraphNode) -> Vec2 {
    let r = node_rect(s, n);
    Vec2::new(r.max.x, r.min.y + 62. * s.zoom)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NodeType {
    Contour,
    Axis,
    PathExclusion,
    Field,
    Exclude,
    PlantCatalog,
    Mix,
    Planting,
    PavingCatalog,
    PavingLayout,
    ZonePattern,
    PathPattern,
    FlowField,
    FlowPaths,
    FlowZones,
}
impl NodeType {
    pub const ALL: [Self; 15] = [
        Self::Contour,
        Self::Axis,
        Self::PathExclusion,
        Self::Field,
        Self::Exclude,
        Self::PlantCatalog,
        Self::Mix,
        Self::Planting,
        Self::PavingCatalog,
        Self::PavingLayout,
        Self::ZonePattern,
        Self::PathPattern,
        Self::FlowField,
        Self::FlowPaths,
        Self::FlowZones,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Contour => "Контур",
            Self::Axis => "Ось дорожки",
            Self::PathExclusion => "Отступ",
            Self::Field => "Поле посадки",
            Self::Exclude => "Исключить зону",
            Self::PlantCatalog => "Растение каталога",
            Self::Mix => "Смешать растения",
            Self::Planting => "Посадка · выход",
            Self::PavingCatalog => "Конструкция каталога",
            Self::PavingLayout => "Мощение · выход",
            Self::ZonePattern => "Узор зон",
            Self::PathPattern => "Узор дорожек",
            Self::FlowField => "Биопоток",
            Self::FlowPaths => "Дорожки потока",
            Self::FlowZones => "Острова потока",
        }
    }
    pub fn kind(self, selected: Option<EntityId>, p: &Project) -> GraphNodeKind {
        match self {
            Self::Contour => GraphNodeKind::Contour {
                surface: selected
                    .filter(|id| matches!(p.record(*id), Some(Artifact::Surface { .. }))),
            },
            Self::Axis => GraphNodeKind::Axis {
                path: selected.filter(|id| p.path_design(*id).is_some()),
            },
            Self::PathExclusion => GraphNodeKind::PathExclusion { clearance_m: 1. },
            Self::Field => GraphNodeKind::Field {
                seed: 42,
                spacing_m: 3.,
                density: 0.8,
            },
            Self::Exclude => GraphNodeKind::Exclude,
            Self::PlantCatalog => GraphNodeKind::PlantCatalog { catalog: None },
            Self::Mix => GraphNodeKind::Mix {
                seed: 42,
                weight: 0.5,
            },
            Self::Planting => GraphNodeKind::Planting,
            Self::PavingCatalog => GraphNodeKind::PavingCatalog { catalog: None },
            Self::PavingLayout => GraphNodeKind::PavingLayout,
            Self::ZonePattern => GraphNodeKind::ZonePattern {
                pattern: ZonePattern::Voronoi,
                options: PatternOptions::default(),
            },
            Self::PathPattern => GraphNodeKind::PathPattern {
                pattern: PathPattern::Voronoi,
                options: PatternOptions::default(),
                width_m: 1.2,
                safe_boundary: false,
            },
            Self::FlowField => GraphNodeKind::FlowField {
                options: FlowOptions::default(),
            },
            Self::FlowPaths => GraphNodeKind::FlowPaths,
            Self::FlowZones => GraphNodeKind::FlowZones,
        }
    }
}
pub(super) fn node_label(k: &GraphNodeKind) -> &'static str {
    if let Some(name) = pattern_label(k) {
        return name;
    }
    match k {
        GraphNodeKind::Contour { .. } => NodeType::Contour,
        GraphNodeKind::Axis { .. } => NodeType::Axis,
        GraphNodeKind::PathExclusion { .. } => NodeType::PathExclusion,
        GraphNodeKind::Field { .. } => NodeType::Field,
        GraphNodeKind::Exclude => NodeType::Exclude,
        GraphNodeKind::PlantCatalog { .. } => NodeType::PlantCatalog,
        GraphNodeKind::Mix { .. } => NodeType::Mix,
        GraphNodeKind::Planting => NodeType::Planting,
        GraphNodeKind::PavingCatalog { .. } => NodeType::PavingCatalog,
        GraphNodeKind::PavingLayout => NodeType::PavingLayout,
        GraphNodeKind::ZonePattern { .. } => NodeType::ZonePattern,
        GraphNodeKind::PathPattern { .. } => NodeType::PathPattern,
        GraphNodeKind::FlowField { .. } => NodeType::FlowField,
        GraphNodeKind::FlowPaths => NodeType::FlowPaths,
        GraphNodeKind::FlowZones => NodeType::FlowZones,
    }
    .label()
}
pub(super) fn port_label(p: GraphPort) -> &'static str {
    match p {
        GraphPort::Region => "Область",
        GraphPort::Axis => "Ось",
        GraphPort::Exclusion => "Запрет",
        GraphPort::Field => "Поле",
        GraphPort::PlantPalette => "Палитра",
        GraphPort::PavingStyle => "Состав",
        GraphPort::Plants => "Посадки",
        GraphPort::Paving => "Мощение",
        GraphPort::Zones => "Зоны",
        GraphPort::Paths => "Дорожки",
        GraphPort::FlowField => "Поток",
    }
}
pub(super) fn input_label(k: &GraphNodeKind, slot: usize, port: GraphPort) -> &'static str {
    if matches!(k, GraphNodeKind::FlowField { .. }) {
        return match slot {
            0 => "Граница",
            1 => "Направляющая",
            2 => "Запрет (опц.)",
            _ => port_label(port),
        };
    }
    port_label(port)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Contour,
    Axis,
    PlantCatalog,
    PavingCatalog,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Param {
    Seed,
    Spacing,
    Density,
    Clearance,
    Weight,
    Angle,
    ModeX,
    ModeY,
    Resolution,
    Jitter,
    Width,
    Curvature,
    Attraction,
    DensityGradient,
    BranchProbability,
    Elongation,
    IslandFullness,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    Toggle,
    Plan(bool),
    Fit,
    AddPalette(bool),
    Add(NodeType),
    Select(NodeId),
    Output(NodeId),
    Input(NodeId, usize),
    Disconnect(NodeId, usize),
    Delete,
    Duplicate,
    Parameter(Param),
    PatternGallery(bool),
    ZoneAlgorithm(ZonePattern),
    PathAlgorithm(PathPattern),
    FlowPreset(FlowPreset),
    FlowVariant,
    BoundarySetback(bool),
    Pick(Choice),
    Choose(EntityId),
    ListStep(i32),
    BackChoice,
    Preview,
    Apply,
    ClearPreview,
    Lock(EntityId, bool),
    LockStep(i32),
    Detach(EntityId),
}
pub(super) fn param_label(p: Param) -> &'static str {
    match p {
        Param::Seed => "Случайное зерно",
        Param::Spacing => "Шаг, м",
        Param::Density => "Заполнение 0–1",
        Param::Clearance => "Отступ от края, м",
        Param::Weight => "Доля второго 0–1",
        Param::Angle => "Угол, °",
        Param::ModeX => "Мода X",
        Param::ModeY => "Мода Y",
        Param::Resolution => "Разрешение",
        Param::Jitter => "Разброс 0–1",
        Param::Width => "Ширина, м",
        Param::Curvature => "Кривизна 0–1",
        Param::Attraction => "Притяжение 0–1",
        Param::DensityGradient => "Градиент плотности ±0,8",
        Param::BranchProbability => "Ветвление 0–1",
        Param::Elongation => "Вытянутость 1,2–8",
        Param::IslandFullness => "Полнота островов 0,35–1",
    }
}
pub(super) const ZONE_PATTERNS: [ZonePattern; 5] = [
    ZonePattern::Voronoi,
    ZonePattern::Hexagonal,
    ZonePattern::Rectangular,
    ZonePattern::Staggered,
    ZonePattern::Triangular,
];
pub(super) const PATH_PATTERNS: [PathPattern; 9] = [
    PathPattern::Voronoi,
    PathPattern::Hexagonal,
    PathPattern::Triangular,
    PathPattern::Chladni,
    PathPattern::Noise,
    PathPattern::Wave,
    PathPattern::Radial,
    PathPattern::Concentric,
    PathPattern::Branching,
];
pub(super) fn zone_label(p: ZonePattern) -> &'static str {
    match p {
        ZonePattern::Voronoi => "Зоны Вороного",
        ZonePattern::Hexagonal => "Соты",
        ZonePattern::Rectangular => "Квадратная сетка",
        ZonePattern::Staggered => "Кирпичная сетка",
        ZonePattern::Triangular => "Треугольники",
    }
}
pub(super) fn path_label(p: PathPattern) -> &'static str {
    match p {
        PathPattern::Voronoi => "Рёбра Вороного",
        PathPattern::Hexagonal => "Сеть сот",
        PathPattern::Triangular => "Треугольная сеть",
        PathPattern::Chladni => "Фигуры Хладни",
        PathPattern::Noise => "Линии шума",
        PathPattern::Wave => "Волны",
        PathPattern::Radial => "Лучи",
        PathPattern::Concentric => "Кольца",
        PathPattern::Branching => "Ветвление",
    }
}
pub(super) const FLOW_PRESETS: [FlowPreset; 3] = [
    FlowPreset::FlowIslands,
    FlowPreset::BranchingVeins,
    FlowPreset::MeadowPods,
];
pub(super) fn flow_label(p: FlowPreset) -> &'static str {
    match p {
        FlowPreset::FlowIslands => "Текучие острова",
        FlowPreset::BranchingVeins => "Жилки и ветви",
        FlowPreset::MeadowPods => "Луговые куртины",
    }
}
pub(super) fn flow_description(p: FlowPreset) -> &'static str {
    match p {
        FlowPreset::FlowIslands => "Длинные изгибы и вытянутые острова между руслами.",
        FlowPreset::BranchingVeins => "Ветви отходят от направляющей и возвращаются к ней.",
        FlowPreset::MeadowPods => "Разреженные дорожки, свободные группы зелёных островов.",
    }
}
pub(super) fn set_flow_preset(
    k: &GraphNodeKind,
    preset: FlowPreset,
) -> Result<GraphNodeKind, String> {
    let GraphNodeKind::FlowField { options } = k else {
        return Err("Выберите узел биопотока".into());
    };
    let mut options = options.clone();
    options.preset = preset;
    options.validate()?;
    Ok(GraphNodeKind::FlowField { options })
}
pub(super) fn flow_variant(k: &GraphNodeKind) -> Result<GraphNodeKind, String> {
    let GraphNodeKind::FlowField { options } = k else {
        return Err("Выберите узел биопотока".into());
    };
    let mut options = options.clone();
    // Neighbouring stored seeds are hashed inside the deterministic generator.
    // Changing seed is a normal undoable node edit, never an implicit apply.
    options.seed = options.seed.wrapping_add(1);
    Ok(GraphNodeKind::FlowField { options })
}
pub(super) fn pattern_label(k: &GraphNodeKind) -> Option<&'static str> {
    match k {
        GraphNodeKind::ZonePattern { pattern, .. } => Some(zone_label(*pattern)),
        GraphNodeKind::PathPattern { pattern, .. } => Some(path_label(*pattern)),
        _ => None,
    }
}
fn options(k: &GraphNodeKind) -> Option<&PatternOptions> {
    match k {
        GraphNodeKind::ZonePattern { options, .. } | GraphNodeKind::PathPattern { options, .. } => {
            Some(options)
        }
        _ => None,
    }
}
pub(super) fn param_label_for(k: &GraphNodeKind, p: Param) -> &'static str {
    match (k, p) {
        (
            GraphNodeKind::PathPattern {
                pattern: PathPattern::Radial,
                ..
            },
            Param::ModeX,
        ) => "Число лучей",
        (
            GraphNodeKind::PathPattern {
                pattern: PathPattern::Branching,
                ..
            },
            Param::ModeX,
        ) => "Глубина",
        (
            GraphNodeKind::PathPattern {
                pattern: PathPattern::Wave,
                ..
            },
            Param::ModeY,
        ) => "Частота",
        _ => param_label(p),
    }
}
pub(super) fn node_params(k: &GraphNodeKind) -> Vec<Param> {
    match k {
        GraphNodeKind::Field { .. } => vec![Param::Seed, Param::Spacing, Param::Density],
        GraphNodeKind::PathExclusion { .. } => vec![Param::Clearance],
        GraphNodeKind::Mix { .. } => vec![Param::Seed, Param::Weight],
        GraphNodeKind::FlowField { .. } => vec![
            Param::Spacing,
            Param::Width,
            Param::Curvature,
            Param::Attraction,
            Param::DensityGradient,
            Param::BranchProbability,
            Param::Elongation,
            Param::IslandFullness,
            Param::Seed,
        ],
        GraphNodeKind::ZonePattern { pattern, .. } => {
            if *pattern == ZonePattern::Voronoi {
                vec![Param::Spacing, Param::Angle, Param::Seed, Param::Jitter]
            } else {
                vec![Param::Spacing, Param::Angle]
            }
        }
        GraphNodeKind::PathPattern { pattern, .. } => {
            let mut params = match pattern {
                PathPattern::Voronoi => {
                    vec![Param::Spacing, Param::Angle, Param::Seed, Param::Jitter]
                }
                PathPattern::Chladni => {
                    vec![Param::Angle, Param::ModeX, Param::ModeY, Param::Resolution]
                }
                PathPattern::Noise => {
                    vec![Param::Spacing, Param::Angle, Param::Seed, Param::Resolution]
                }
                PathPattern::Wave => vec![
                    Param::Spacing,
                    Param::Angle,
                    Param::Seed,
                    Param::ModeY,
                    Param::Resolution,
                ],
                PathPattern::Radial => vec![Param::Angle, Param::ModeX],
                PathPattern::Concentric => vec![Param::Spacing, Param::Angle, Param::Resolution],
                PathPattern::Branching => vec![
                    Param::Spacing,
                    Param::Angle,
                    Param::Seed,
                    Param::ModeX,
                    Param::Jitter,
                ],
                _ => vec![Param::Spacing, Param::Angle],
            };
            params.push(Param::Width);
            params
        }
        _ => vec![],
    }
}
pub(super) fn param_value(k: &GraphNodeKind, p: Param) -> Option<String> {
    if let GraphNodeKind::FlowField { options: o } = k {
        return match p {
            Param::Seed => Some(o.seed.to_string()),
            Param::Spacing => Some(o.spacing_m.to_string()),
            Param::Width => Some(o.path_width_m.to_string()),
            Param::Curvature => Some(o.curvature.to_string()),
            Param::Attraction => Some(o.attraction.to_string()),
            Param::DensityGradient => Some(o.density_gradient.to_string()),
            Param::BranchProbability => Some(o.branch_probability.to_string()),
            Param::Elongation => Some(o.elongation.to_string()),
            Param::IslandFullness => Some(o.island_fullness.to_string()),
            _ => None,
        };
    }
    if let Some(o) = options(k) {
        return match p {
            Param::Seed => Some(o.seed.to_string()),
            Param::Spacing => Some(o.spacing_m.to_string()),
            Param::Angle => Some(o.angle_deg.to_string()),
            Param::ModeX => Some(o.mode_x.to_string()),
            Param::ModeY => Some(o.mode_y.to_string()),
            Param::Resolution => Some(o.resolution.to_string()),
            Param::Jitter => Some(o.jitter.to_string()),
            Param::Width => {
                if let GraphNodeKind::PathPattern { width_m, .. } = k {
                    Some(width_m.to_string())
                } else {
                    None
                }
            }
            _ => None,
        };
    }
    match (k, p) {
        (GraphNodeKind::Field { seed, .. } | GraphNodeKind::Mix { seed, .. }, Param::Seed) => {
            Some(seed.to_string())
        }
        (GraphNodeKind::Field { spacing_m, .. }, Param::Spacing) => Some(spacing_m.to_string()),
        (GraphNodeKind::Field { density, .. }, Param::Density) => Some(density.to_string()),
        (GraphNodeKind::PathExclusion { clearance_m }, Param::Clearance) => {
            Some(clearance_m.to_string())
        }
        (GraphNodeKind::Mix { weight, .. }, Param::Weight) => Some(weight.to_string()),
        _ => None,
    }
}
pub(super) fn set_param(k: &GraphNodeKind, p: Param, value: &str) -> Result<GraphNodeKind, String> {
    let mut next = k.clone();
    let f = || {
        let x = value
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .map_err(|_| "Введите число")?;
        if !x.is_finite() {
            Err("Введите конечное число")
        } else {
            Ok(x)
        }
    };
    if let GraphNodeKind::FlowField { options } = &mut next {
        match p {
            Param::Seed => {
                options.seed = value
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| "Зерно — целое неотрицательное число")?
            }
            Param::Spacing => options.spacing_m = f()?,
            Param::Width => options.path_width_m = f()?,
            Param::Curvature => options.curvature = f()?,
            Param::Attraction => options.attraction = f()?,
            Param::DensityGradient => options.density_gradient = f()?,
            Param::BranchProbability => options.branch_probability = f()?,
            Param::Elongation => options.elongation = f()?,
            Param::IslandFullness => options.island_fullness = f()?,
            _ => return Err("Нет параметра у биопотока".into()),
        }
        options.validate()?;
        return Ok(next);
    }
    if let GraphNodeKind::PathPattern { width_m, .. } = &mut next
        && p == Param::Width
    {
        *width_m = f()?;
        return Ok(next);
    }
    if let GraphNodeKind::ZonePattern { options, .. } | GraphNodeKind::PathPattern { options, .. } =
        &mut next
    {
        let n = || {
            value
                .trim()
                .parse::<u32>()
                .map_err(|_| "Введите целое положительное число")
        };
        match p {
            Param::Seed => {
                options.seed = value
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| "Зерно — целое неотрицательное число")?
            }
            Param::Spacing => options.spacing_m = f()?,
            Param::Angle => options.angle_deg = f()?,
            Param::ModeX => options.mode_x = n()?,
            Param::ModeY => options.mode_y = n()?,
            Param::Resolution => options.resolution = n()?,
            Param::Jitter => options.jitter = f()?,
            _ => return Err("Нет параметра у узла".into()),
        }
        options.validate()?;
        return Ok(next);
    }
    match (&mut next, p) {
        (GraphNodeKind::Field { seed, .. } | GraphNodeKind::Mix { seed, .. }, Param::Seed) => {
            *seed = value
                .trim()
                .parse::<u64>()
                .map_err(|_| "Зерно — целое неотрицательное число")?
        }
        (GraphNodeKind::Field { spacing_m, .. }, Param::Spacing) => *spacing_m = f()?,
        (GraphNodeKind::Field { density, .. }, Param::Density) => *density = f()?,
        (GraphNodeKind::PathExclusion { clearance_m }, Param::Clearance) => *clearance_m = f()?,
        (GraphNodeKind::Mix { weight, .. }, Param::Weight) => *weight = f()?,
        _ => return Err("Нет параметра у узла".into()),
    }
    Ok(next)
}
pub(super) fn node_choice(k: &GraphNodeKind) -> Option<Choice> {
    match k {
        GraphNodeKind::Contour { .. } => Some(Choice::Contour),
        GraphNodeKind::Axis { .. } => Some(Choice::Axis),
        GraphNodeKind::PlantCatalog { .. } => Some(Choice::PlantCatalog),
        GraphNodeKind::PavingCatalog { .. } => Some(Choice::PavingCatalog),
        _ => None,
    }
}
pub(super) fn choice_value(k: &GraphNodeKind) -> Option<EntityId> {
    match k {
        GraphNodeKind::Contour { surface } => *surface,
        GraphNodeKind::Axis { path } => *path,
        GraphNodeKind::PlantCatalog { catalog } | GraphNodeKind::PavingCatalog { catalog } => {
            *catalog
        }
        _ => None,
    }
}
pub(super) fn choice_entries(m: &Project, c: Choice) -> Vec<(EntityId, String)> {
    if c == Choice::Axis {
        return m
            .all_path_designs()
            .into_iter()
            .map(|(id, p)| (id, format!("Дорожка №{} · {:.1} м", id, p.width)))
            .collect();
    }
    m.records()
        .iter()
        .filter_map(|(id, a)| match (c, a) {
            (Choice::Contour, Artifact::Surface { surface }) => Some((
                *id,
                format!(
                    "{} · {:.1} м²",
                    surface.label,
                    m.get(surface.boundary)
                        .and_then(|e| e.shape.area())
                        .unwrap_or_default()
                ),
            )),
            (Choice::PlantCatalog, Artifact::PlantCatalog { entry }) => {
                Some((*id, format!("{} · v{}", entry.profile.name, entry.revision)))
            }
            (Choice::PavingCatalog, Artifact::PavingCatalog { entry }) => {
                Some((*id, format!("{} · v{}", entry.profile.name, entry.revision)))
            }
            _ => None,
        })
        .collect()
}
pub(super) fn set_choice(
    k: &GraphNodeKind,
    id: EntityId,
    m: &Project,
) -> Result<GraphNodeKind, String> {
    let c = node_choice(k).ok_or("Источник не поддерживается")?;
    if !choice_entries(m, c)
        .iter()
        .any(|(candidate, _)| *candidate == id)
    {
        return Err("Выберите существующий объект нужного типа".into());
    }
    Ok(match c {
        Choice::Contour => GraphNodeKind::Contour { surface: Some(id) },
        Choice::Axis => GraphNodeKind::Axis { path: Some(id) },
        Choice::PlantCatalog => GraphNodeKind::PlantCatalog { catalog: Some(id) },
        Choice::PavingCatalog => GraphNodeKind::PavingCatalog { catalog: Some(id) },
    })
}

#[cfg(test)]
mod flow_ui_tests {
    use super::*;

    #[test]
    fn flow_controls_edit_validated_shared_options() {
        let k = GraphNodeKind::FlowField {
            options: FlowOptions::default(),
        };
        let edited = set_param(&k, Param::Curvature, "0,72").unwrap();
        assert_eq!(
            param_value(&edited, Param::Curvature).as_deref(),
            Some("0.72")
        );
        assert!(set_param(&edited, Param::DensityGradient, "0.95").is_err());
        assert!(set_param(&edited, Param::Width, "99").is_err());
        assert!(set_param(&edited, Param::IslandFullness, "0,2").is_err());
        assert!(set_param(&edited, Param::IslandFullness, "0,9").is_ok());
        let preset = set_flow_preset(&edited, FlowPreset::BranchingVeins).unwrap();
        let variant = flow_variant(&preset).unwrap();
        let GraphNodeKind::FlowField { options: a } = preset else {
            panic!("expected flow");
        };
        let GraphNodeKind::FlowField { options: b } = variant else {
            panic!("expected flow");
        };
        assert_eq!(b.seed, a.seed + 1);
        assert_eq!(b.curvature, a.curvature);
        assert_eq!(b.preset, FlowPreset::BranchingVeins);
        assert_eq!(b.spacing_m, a.spacing_m);
        assert!(is_previewable(GraphPort::FlowField));
        assert!(!is_result(GraphPort::FlowField));
    }
}
