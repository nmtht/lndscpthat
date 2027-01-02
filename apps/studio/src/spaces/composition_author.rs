//! Scene-native P3 composition draft and one-worker latest-wins orchestration.
//! No project writes occur until an explicit validated Apply.
use super::{Editor, Selection, Space, State, Tool};
use geometry::{Point2, v2};
use procedural::{
    CancelToken,
    composition::{
        Anchor, AnchorId, CompositionGraph, CompositionId, EvaluationLimits, GraphEdge,
        GraphEdgeId, GraphNode, GraphNodeId, Operator, PortId, RecipeStyle, VariantId,
    },
};
use project::{
    EntityId, Project,
    composition::{CompositionCommand, CompositionRecipe, PreparedComposition},
    geometry_v2::RegionRole,
};
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Pick {
    Boundary,
    Guide,
    Exclusion,
    LocalMask,
    Entrance,
    Attractor,
    Repulsor,
}
impl Pick {
    pub fn label(self) -> &'static str {
        match self {
            Self::Boundary => "Область",
            Self::Guide => "Направляющие",
            Self::Exclusion => "Исключения",
            Self::LocalMask => "Локальная область",
            Self::Entrance => "Входы внутри",
            Self::Attractor => "Притяжение",
            Self::Repulsor => "Отталкивание",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Self::Boundary => "Выберите замкнутую область в сцене",
            Self::Guide => "Кликните существующую дорожку-направляющую",
            Self::Exclusion => "Кликните отдельную область, которую нельзя занимать",
            Self::LocalMask => "Выберите область локальной регенерации",
            Self::Entrance => "Вход внутри области: отступ от края ≥ половина ширины + отступ сети",
            Self::Attractor => "Кликните точку притяжения в области",
            Self::Repulsor => "Кликните точку отталкивания в области",
        }
    }
    fn anchor_role(self) -> Option<procedural::composition::AnchorRole> {
        use procedural::composition::AnchorRole;
        match self {
            Self::Entrance => Some(AnchorRole::Entrance),
            Self::Attractor => Some(AnchorRole::Attractor),
            Self::Repulsor => Some(AnchorRole::Repulsor),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Field {
    Seed,
    Width(GraphNodeId),
    Spacing(GraphNodeId),
    Clearance(GraphNodeId),
    Direction(GraphNodeId),
    Curvature(GraphNodeId),
    Attraction(GraphNodeId),
    MinArea(GraphNodeId),
    Grade(GraphNodeId),
}
impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Seed => "Вариант · seed",
            Self::Width(_) => "Ширина дорожек, м",
            Self::Spacing(_) => "Шаг сети, м",
            Self::Clearance(_) => "Отступ, м",
            Self::Direction(_) => "Направление, °",
            Self::Curvature(_) => "Изгиб",
            Self::Attraction(_) => "Влияние притяжения",
            Self::MinArea(_) => "Мин. площадь зоны, м²",
            Self::Grade(_) => "Макс. уклон, % (0 = без лимита)",
        }
    }
    fn node(self) -> Option<GraphNodeId> {
        match self {
            Self::Seed => None,
            Self::Width(id)
            | Self::Spacing(id)
            | Self::Clearance(id)
            | Self::Direction(id)
            | Self::Curvature(id)
            | Self::Attraction(id)
            | Self::MinArea(id)
            | Self::Grade(id) => Some(id),
        }
    }
    fn step(self) -> f64 {
        match self {
            Self::Seed => 1.,
            Self::Width(_) | Self::Clearance(_) => 0.5,
            Self::Spacing(_) | Self::MinArea(_) | Self::Grade(_) => 1.,
            Self::Direction(_) => 15.,
            Self::Curvature(_) | Self::Attraction(_) => 0.1,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Edit {
    Open,
    Close,
    Load(CompositionId),
    Pick(Pick),
    UseSite,
    RemoveGuide(EntityId),
    RemoveExclusion(EntityId),
    ClearMask,
    RemoveAnchor(AnchorId),
    Recipe(RecipeStyle),
    Field(Field),
    Nudge(Field, i8),
    Variant(u8),
    NewSeed,
    Preview,
    Apply,
    Advanced,
    LegacyGraph,
    Inputs,
    SelectNode(GraphNodeId),
    SelectPort(GraphNodeId, PortId),
    Rewire(GraphNodeId),
    CloneNode(GraphNodeId),
    DeleteNode(GraphNodeId),
    NodeRecipe(GraphNodeId, RecipeStyle),
    Pin(CompositionId, EntityId, bool),
}
pub(in crate::spaces) const SLOT_LABELS: [&str; 3] = ["А", "Б", "В"];

#[derive(Clone, Debug)]
struct Candidate {
    serial: u64,
    value: Arc<PreparedComposition>,
}
impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial && Arc::ptr_eq(&self.value, &other.value)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct Draft {
    pub open: bool,
    pub id: Option<CompositionId>,
    pub label: String,
    pub boundary: Option<EntityId>,
    pub guides: Vec<EntityId>,
    pub exclusions: Vec<EntityId>,
    pub anchors: Vec<Anchor>,
    pub local_mask: Option<EntityId>,
    pub graph: CompositionGraph,
    slot_graphs: [Option<CompositionGraph>; 3],
    pub pick: Option<Pick>,
    pub show_inputs: bool,
    pub advanced: bool,
    pub show_legacy: bool,
    pub text_scroll: Option<f32>,
    pub selected_node: Option<GraphNodeId>,
    pub selected_port: Option<(GraphNodeId, PortId)>,
    pub selected_slot: usize,
    pub seeds: [u64; 3],
    pub saved_slots: [Option<VariantId>; 3],
    pub error: Option<String>,
    pub busy: bool,
    pub rendered_serial: Option<u64>,
    pub render_issue: Option<String>,
    pub requested: bool,
    load_epoch: u64,
    revision: u64,
    generation: u64,
    next_anchor: u64,
    next_node: u64,
    next_edge: u64,
    cache: [Option<Candidate>; 3],
}
impl Default for Draft {
    fn default() -> Self {
        let graph = CompositionGraph::preset(RecipeStyle::Bioflow);
        Self {
            open: false,
            id: None,
            label: "Композиция".into(),
            boundary: None,
            guides: vec![],
            exclusions: vec![],
            anchors: vec![],
            local_mask: None,
            next_node: graph.nodes.iter().map(|n| n.id.0).max().unwrap_or(0) + 1,
            next_edge: graph.edges.iter().map(|n| n.id.0).max().unwrap_or(0) + 1,
            graph,
            slot_graphs: [None, None, None],
            pick: None,
            show_inputs: false,
            advanced: false,
            show_legacy: false,
            text_scroll: None,
            selected_node: None,
            selected_port: None,
            selected_slot: 0,
            seeds: [42, 43, 44],
            saved_slots: [None, None, None],
            error: None,
            busy: false,
            rendered_serial: None,
            render_issue: None,
            requested: false,
            load_epoch: 0,
            revision: 0,
            generation: 0,
            next_anchor: 1,
            cache: [None, None, None],
        }
    }
}
impl Draft {
    fn recipe(&self) -> Option<CompositionRecipe> {
        Some(CompositionRecipe {
            boundary: self.boundary?,
            guides: self.guides.clone(),
            exclusions: self.exclusions.clone(),
            anchors: self.anchors.clone(),
            graph: self.graph.clone(),
            seed: self.seeds[self.selected_slot],
            local_mask: self.local_mask,
        })
    }
    fn invalidate(&mut self, each: bool) {
        self.generation = self.generation.wrapping_add(1);
        if each {
            self.cache = [None, None, None];
            self.saved_slots = [None, None, None];
        } else {
            self.cache[self.selected_slot] = None;
            self.saved_slots[self.selected_slot] = None;
        }
        self.error = None;
        self.requested = self.ready();
        self.busy = false;
    }
    fn invalidate_topology(&mut self) {
        // Topology IDs are shared and monotone across variants. A clone,
        // rewire or deletion resets alternatives to this new common graph.
        // Style/number/seed edits thereafter are isolated per slot.
        self.slot_graphs = [None, None, None];
        self.invalidate(true);
    }
    fn select_slot(&mut self, slot: usize) -> Result<(), String> {
        if slot >= self.cache.len() {
            return Err("Вариант не найден".into());
        }
        if slot != self.selected_slot {
            self.slot_graphs[self.selected_slot] = Some(self.graph.clone());
            self.graph = self.slot_graphs[slot]
                .clone()
                .unwrap_or_else(|| self.graph.clone());
            self.selected_slot = slot;
            self.selected_node = None;
            self.selected_port = None;
            self.pick = None;
            self.generation = self.generation.wrapping_add(1);
            self.error = None;
            self.busy = false;
            self.requested = self.cache[slot].is_none() && self.ready();
        } else if self.cache[slot].is_none() && self.ready() && !self.busy && !self.requested {
            self.generation = self.generation.wrapping_add(1);
            self.requested = true;
            self.error = None;
        }
        Ok(())
    }
    pub fn slot_style(&self, slot: usize) -> Option<RecipeStyle> {
        if slot == self.selected_slot {
            return self.style();
        }
        style_of_graph(self.slot_graphs.get(slot)?.as_ref()?)
    }
    pub fn cancel(&mut self) {
        // Keep generation unique across repeated open/cancel in the same project.
        let generation = self.generation.wrapping_add(1);
        *self = Self {
            generation,
            ..Default::default()
        };
    }
    fn start(&mut self, e: &Editor) {
        self.cancel();
        self.open = true;
        self.load_epoch = e.load_epoch;
        self.revision = e.doc.model.revision();
    }
    fn refresh_revision(&mut self, e: &Editor) {
        if self.open && (e.load_epoch != self.load_epoch || e.doc.model.revision() != self.revision)
        {
            self.cancel();
        }
    }
    pub fn entrance_margin(&self) -> Option<f64> {
        let id = self.active_operator(|op| matches!(op, Operator::Network { .. }))?;
        match &self.graph.nodes.iter().find(|n| n.id == id)?.operator {
            Operator::Network {
                width_m,
                clearance_m,
                ..
            } => Some(width_m * 0.5 + clearance_m),
            _ => None,
        }
    }
    pub fn entrance_count(&self) -> usize {
        self.anchors
            .iter()
            .filter(|a| a.role == procedural::composition::AnchorRole::Entrance)
            .count()
    }
    pub fn ready(&self) -> bool {
        self.open
            && self.boundary.is_some()
            && self.entrance_count() >= 2
            && self.pick.is_none()
            && self.graph.validate().is_ok()
    }
    pub fn preview(
        &self,
        load_epoch: u64,
        revision: u64,
    ) -> Option<(u64, Arc<PreparedComposition>)> {
        if !self.open
            || self.load_epoch != load_epoch
            || self.revision != revision
            || self.busy
            || self.requested
            || self.pick.is_some()
            || self.error.is_some()
        {
            return None;
        }
        let candidate = self.cache[self.selected_slot].as_ref()?;
        Some((candidate.serial, candidate.value.clone()))
    }
    pub fn has_slot(&self, slot: usize) -> bool {
        self.cache.get(slot).is_some_and(Option::is_some)
    }
    pub fn can_apply(&self, e: &Editor) -> bool {
        self.preview(e.load_epoch, e.doc.model.revision())
            .is_some_and(|(serial, _)| {
                self.rendered_serial == Some(serial) && self.render_issue.is_none()
            })
    }
    pub fn style(&self) -> Option<RecipeStyle> {
        style_of_graph(&self.graph)
    }
    // Only the nodes actually reachable from the terminal output control Simple.
    fn active_operator(&self, predicate: impl Fn(&Operator) -> bool) -> Option<GraphNodeId> {
        let mut todo = vec![self.graph.output];
        let mut seen = std::collections::BTreeSet::new();
        let mut ids = vec![];
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            let n = self.graph.nodes.iter().find(|n| n.id == id)?;
            if predicate(&n.operator) {
                ids.push(id)
            }
            todo.extend(
                self.graph
                    .edges
                    .iter()
                    .filter(|e| e.to == id)
                    .map(|e| e.from),
            );
        }
        if ids.len() == 1 { Some(ids[0]) } else { None }
    }
    pub fn fields(&self) -> Vec<Field> {
        let mut out = vec![];
        if let Some(id) = self.active_operator(|op| matches!(op, Operator::Network { .. })) {
            out.extend([Field::Spacing(id), Field::Width(id), Field::Clearance(id)]);
        }
        if let Some(id) = self.active_operator(|op| matches!(op, Operator::Field { .. })) {
            out.extend([
                Field::Direction(id),
                Field::Curvature(id),
                Field::Attraction(id),
            ]);
        }
        out
    }
    pub fn advanced_fields(&self, id: GraphNodeId) -> Vec<Field> {
        match self
            .graph
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| &n.operator)
        {
            Some(Operator::Field { .. }) => vec![
                Field::Direction(id),
                Field::Curvature(id),
                Field::Attraction(id),
            ],
            Some(Operator::Network { .. }) => vec![
                Field::Width(id),
                Field::Spacing(id),
                Field::Clearance(id),
                Field::Grade(id),
            ],
            Some(Operator::ResidualZones { .. }) => vec![Field::MinArea(id)],
            _ => vec![],
        }
    }
    pub fn value(&self, field: Field) -> Option<String> {
        if field == Field::Seed {
            return Some(self.seeds[self.selected_slot].to_string());
        }
        let op = &self
            .graph
            .nodes
            .iter()
            .find(|n| Some(n.id) == field.node())?
            .operator;
        let x = match (field, op) {
            (Field::Width(_), Operator::Network { width_m, .. }) => *width_m,
            (Field::Spacing(_), Operator::Network { spacing_m, .. }) => *spacing_m,
            (Field::Clearance(_), Operator::Network { clearance_m, .. }) => *clearance_m,
            (Field::Direction(_), Operator::Field { direction_rad, .. }) => {
                direction_rad.to_degrees()
            }
            (Field::Curvature(_), Operator::Field { curvature, .. }) => *curvature,
            (Field::Attraction(_), Operator::Field { attraction, .. }) => *attraction,
            (Field::MinArea(_), Operator::ResidualZones { min_area_m2 }) => *min_area_m2,
            (Field::Grade(_), Operator::Network { max_grade, .. }) => max_grade.unwrap_or(0.),
            _ => return None,
        };
        Some(format!("{x:.2}"))
    }
    fn set(&mut self, field: Field, text: &str) -> Result<(), String> {
        if field == Field::Seed {
            let n = text
                .trim()
                .parse::<u64>()
                .map_err(|_| "Seed должен быть целым неотрицательным числом")?;
            if self.seeds[self.selected_slot] != n {
                self.seeds[self.selected_slot] = n;
                self.invalidate(false);
            }
            return Ok(());
        }
        let number = text
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .map_err(|_| "Введите число")?;
        if !number.is_finite() {
            return Err("Введите конечное число".into());
        }
        let id = field.node().ok_or("Не выбран узел")?;
        let n = self
            .graph
            .nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or("Узел не найден")?;
        let mut op = n.operator.clone();
        match (&mut op, field) {
            (Operator::Network { width_m, .. }, Field::Width(_)) => *width_m = number,
            (Operator::Network { spacing_m, .. }, Field::Spacing(_)) => *spacing_m = number,
            (Operator::Network { clearance_m, .. }, Field::Clearance(_)) => *clearance_m = number,
            (Operator::Field { direction_rad, .. }, Field::Direction(_)) => {
                *direction_rad = number.to_radians()
            }
            (Operator::Field { curvature, .. }, Field::Curvature(_)) => *curvature = number,
            (Operator::Field { attraction, .. }, Field::Attraction(_)) => *attraction = number,
            (Operator::ResidualZones { min_area_m2 }, Field::MinArea(_)) => *min_area_m2 = number,
            (Operator::Network { max_grade, .. }, Field::Grade(_)) => {
                *max_grade = (number != 0.).then_some(number)
            }
            _ => return Err("Параметр не принадлежит узлу".into()),
        }
        op.validate().map_err(|e| e.to_string())?;
        if op != n.operator {
            self.graph
                .nodes
                .iter_mut()
                .find(|n| n.id == id)
                .unwrap()
                .operator = op;
            self.invalidate(false);
        }
        Ok(())
    }
    fn change_style(&mut self, id: GraphNodeId, style: RecipeStyle) -> Result<(), String> {
        let node = self
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or("Узел не найден")?;
        if let Operator::Field { style: old, .. } = &mut node.operator {
            if *old != style {
                *old = style;
                self.invalidate(false)
            }
            Ok(())
        } else {
            Err("Это не поле направления".into())
        }
    }
    pub fn compatible_sources(&self, to: GraphNodeId, port: PortId) -> Vec<GraphNodeId> {
        let Some(kind) = self
            .graph
            .nodes
            .iter()
            .find(|n| n.id == to)
            .and_then(|n| n.operator.inputs().iter().find(|(p, _)| *p == port))
            .map(|(_, k)| *k)
        else {
            return vec![];
        };
        self.graph
            .nodes
            .iter()
            .filter(|n| n.id != to && n.operator.output() == kind)
            .map(|n| n.id)
            .collect()
    }
    fn rewire(&mut self, from: GraphNodeId) -> Result<(), String> {
        let (to, port) = self.selected_port.ok_or("Выберите вход узла")?;
        if !self.compatible_sources(to, port).contains(&from) {
            return Err("Несовместимый тип порта".into());
        }
        let mut graph = self.graph.clone();
        let edge = graph
            .edges
            .iter_mut()
            .find(|e| e.to == to && e.port == port)
            .ok_or("Вход не найден")?;
        if edge.from == from {
            self.selected_port = None;
            return Ok(());
        }
        edge.from = from;
        graph.validate().map_err(|e| e.to_string())?;
        self.graph = graph;
        self.selected_port = None;
        self.invalidate_topology();
        Ok(())
    }
    pub fn can_delete_node(&self, id: GraphNodeId) -> bool {
        id != self.graph.output
            && self.graph.nodes.iter().any(|n| n.id == id)
            && !self.graph.edges.iter().any(|e| e.from == id)
    }
    fn delete_node(&mut self, id: GraphNodeId) -> Result<(), String> {
        if !self.can_delete_node(id) {
            return Err("Сначала перенаправьте связи от этого узла".into());
        }
        let mut graph = self.graph.clone();
        graph.nodes.retain(|n| n.id != id);
        graph.edges.retain(|e| e.to != id);
        graph.validate().map_err(|e| e.to_string())?;
        self.graph = graph;
        self.selected_node = None;
        self.selected_port = None;
        self.invalidate_topology();
        Ok(())
    }
    fn clone_node(&mut self, id: GraphNodeId) -> Result<(), String> {
        let mut graph = self.graph.clone();
        let node = graph
            .nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or("Узел не найден")?
            .operator
            .clone();
        let new = GraphNodeId(self.next_node);
        let mut edge_next = self.next_edge;
        for e in self.graph.edges.iter().filter(|e| e.to == id) {
            graph.edges.push(GraphEdge {
                id: GraphEdgeId(edge_next),
                from: e.from,
                to: new,
                port: e.port,
            });
            edge_next = edge_next.checked_add(1).ok_or("Лимит ID связей")?;
        }
        graph.nodes.push(GraphNode {
            id: new,
            operator: node,
        });
        graph.validate().map_err(|e| e.to_string())?;
        self.next_node = self.next_node.checked_add(1).ok_or("Лимит ID узлов")?;
        self.next_edge = edge_next;
        self.graph = graph;
        self.selected_node = Some(new);
        self.invalidate_topology();
        Ok(())
    }
}

/// A persisted alternative can have different numerical operators while
/// retaining the same graph identities and typed connectivity.
fn same_topology(a: &CompositionGraph, b: &CompositionGraph) -> bool {
    a.output == b.output
        && a.nodes.len() == b.nodes.len()
        && a.edges.len() == b.edges.len()
        && a.nodes.iter().all(|n| {
            b.nodes
                .iter()
                .any(|other| other.id == n.id && other.operator.output() == n.operator.output())
        })
        && a.edges.iter().all(|e| b.edges.contains(e))
}
fn style_of_graph(graph: &CompositionGraph) -> Option<RecipeStyle> {
    let mut todo = vec![graph.output];
    let mut seen = std::collections::BTreeSet::new();
    let mut styles = vec![];
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let n = graph.nodes.iter().find(|n| n.id == id)?;
        if let Operator::Field { style, .. } = n.operator {
            styles.push(style)
        }
        todo.extend(graph.edges.iter().filter(|e| e.to == id).map(|e| e.from));
    }
    if styles.len() == 1 {
        Some(styles[0])
    } else {
        None
    }
}
pub(in crate::spaces) fn operator_label(op: &Operator) -> &'static str {
    match op {
        Operator::Domain => "Область",
        Operator::Guides => "Направляющие",
        Operator::Anchors => "Точки влияния",
        Operator::Field { .. } => "Поле направления",
        Operator::Network { .. } => "Маршруты",
        Operator::Footprint => "Полотно дорожек",
        Operator::ResidualZones { .. } => "Свободные зоны",
        Operator::Compose => "Итог композиции",
    }
}
pub(in crate::spaces) fn port_label(port: PortId) -> &'static str {
    match port {
        PortId::Domain => "Область",
        PortId::Guides => "Линии",
        PortId::Anchors => "Точки",
        PortId::Field => "Поле",
        PortId::Network => "Сеть",
        PortId::Paths => "Дорожки",
        PortId::Zones => "Зоны",
    }
}
pub(in crate::spaces) fn label(p: &Project, id: EntityId) -> String {
    use project::Artifact;
    match p.record(id) {
        Some(Artifact::Surface { surface }) => format!("{} · {}", surface.label, id),
        Some(Artifact::ConceptPath { path }) => format!("{} · {}", path.label, id),
        _ if p
            .geometry_v2_view()
            .is_some_and(|g| g.site_region == Some(id)) =>
        {
            "Граница участка".into()
        }
        _ => format!("Объект {}", id),
    }
}
fn select_id(sel: Selection) -> EntityId {
    match sel {
        Selection::Record(id) | Selection::Geometry(id) => id,
    }
}
fn valid_boundary(p: &Project, id: EntityId) -> Option<EntityId> {
    p.geometry_v2_view()?
        .region(id)
        .filter(|r| matches!(r.role, RegionRole::SiteBoundary | RegionRole::Surface))
        .map(|r| r.object_id)
}
fn start_panel(s: &mut State, e: &mut Editor) -> Result<(), String> {
    if e.doc.active != Space::Concept || !s.scene_primary {
        return Err("Композиция доступна в общей сцене Концепции".into());
    }
    if e.doc.model.composition_view().is_none() {
        return Err("Сначала создайте копию проекта в формате композиции через «Файл»".into());
    }
    if s.geometry_operation_active()
        || s.drawing
        || !s.draft.is_empty()
        || s.drag.is_some()
        || s.contour_drag.is_some()
    {
        return Err("Сначала завершите или отмените текущую форму".into());
    }
    s.composition.start(e);
    s.tool = Tool::Pick;
    s.library.close();
    s.guided.open = false;
    s.guided.cancel_job();
    s.design.open = false;
    s.inspector_collapsed = false;
    s.inspector_scroll = 0.;
    s.author.selected = None;
    s.contour_grip = None;
    s.composition.boundary = s
        .selected(Space::Concept)
        .map(select_id)
        .and_then(|id| valid_boundary(&e.doc.model, id));
    if s.composition.boundary.is_none() {
        s.composition.pick = Some(Pick::Boundary);
    }
    e.status = "Проект не изменён · выберите область, затем укажите входы и ограничения".into();
    Ok(())
}
fn load(s: &mut State, e: &mut Editor, id: CompositionId) -> Result<(), String> {
    let record = e
        .doc
        .model
        .composition_view()
        .and_then(|v| v.compositions.iter().find(|r| r.id == id))
        .ok_or("Композиция не найдена")?
        .clone();
    start_panel(s, e)?;
    let recipe = record.recipe;
    let highwater = (record.next_anchor, record.next_node, record.next_edge);
    let d = &mut s.composition;
    d.id = Some(id);
    d.label = record.label;
    d.boundary = Some(recipe.boundary);
    d.guides = recipe.guides;
    d.exclusions = recipe.exclusions;
    d.anchors = recipe.anchors;
    d.local_mask = recipe.local_mask;
    d.graph = recipe.graph;
    d.seeds = [
        recipe.seed,
        recipe.seed.wrapping_add(1),
        recipe.seed.wrapping_add(2),
    ];
    let mut active_named = false;
    for (slot, label) in SLOT_LABELS.iter().enumerate() {
        let compatible = |v: &project::composition::VariantSnapshot| {
            v.label == *label
                && same_topology(&v.recipe.graph, &d.graph)
                && v.recipe.boundary == recipe.boundary
                && v.recipe.guides == d.guides
                && v.recipe.exclusions == d.exclusions
                && v.recipe.anchors == d.anchors
                && v.recipe.local_mask == d.local_mask
        };
        let selected = record
            .variants
            .iter()
            .find(|v| record.active_variant == Some(v.id) && compatible(v))
            .or_else(|| record.variants.iter().rev().find(|v| compatible(v)));
        if let Some(v) = selected {
            d.seeds[slot] = v.recipe.seed;
            d.saved_slots[slot] = Some(v.id);
            d.slot_graphs[slot] = Some(v.recipe.graph.clone());
            if record.active_variant == Some(v.id) {
                d.selected_slot = slot;
                active_named = true;
            }
        }
    }
    // The active persisted recipe is authoritative. If it has no named slot
    // (e.g. imported from another client), represent it in A rather than
    // accidentally pairing an old saved seed with the current active graph.
    if !active_named {
        d.selected_slot = 0;
        d.saved_slots[0] = None;
    }
    if d.seeds[d.selected_slot] != recipe.seed
        || d.slot_graphs[d.selected_slot].as_ref() != Some(&d.graph)
    {
        // A recipe modified by another client may still name an older active
        // result. Do not replay that result under the current parameters.
        d.saved_slots[d.selected_slot] = None;
    }
    d.seeds[d.selected_slot] = recipe.seed;
    d.slot_graphs[d.selected_slot] = Some(d.graph.clone());
    d.next_anchor = highwater.0;
    d.next_node = highwater.1;
    d.next_edge = highwater.2;
    d.pick = None;
    e.status =
        "Композиция открыта · исходные объекты защищены · расчёт только в предпросмотре".into();
    Ok(())
}
pub(in crate::spaces) fn action(s: &mut State, e: &mut Editor, edit: Edit) -> Result<(), String> {
    match edit {
        Edit::Open => {
            if s.composition.open {
                return Ok(());
            }
            return start_panel(s, e);
        }
        Edit::Load(id) => {
            if s.composition.open
                && (s.composition.busy
                    || s.composition.requested
                    || s.composition.cache.iter().any(Option::is_some))
            {
                return Err("Сначала примените или отмените черновик".into());
            }
            return load(s, e, id);
        }
        Edit::Close => {
            s.composition.cancel();
            e.status = "Композиция закрыта. Проект не изменён.".into();
            return Ok(());
        }
        Edit::Pin(id, owner, pinned) => {
            if s.composition.open {
                return Err("Сначала примените или отмените композицию".into());
            }
            let v = e
                .doc
                .model
                .composition_view()
                .and_then(|v| v.compositions.iter().find(|r| r.id == id))
                .and_then(|r| {
                    r.ownership
                        .iter()
                        .find(|o| o.active && o.object_id == owner)
                })
                .ok_or("Результат не найден")?;
            let key = v.key.clone();
            e.doc
                .model
                .edit_composition(
                    e.doc.model.revision(),
                    CompositionCommand::Pin { id, key, pinned },
                )
                .map_err(|err| err.to_string())?;
            e.status = if pinned {
                "Результат закреплён; генерация его не заменит"
            } else {
                "Явное закрепление снято; ручные правки остаются защищены"
            }
            .into();
            return Ok(());
        }
        _ => {}
    }
    if !s.composition.open {
        return Err("Откройте композицию".into());
    }
    let d = &mut s.composition;
    match edit {
        Edit::Pick(role) => {
            d.pick = (d.pick != Some(role)).then_some(role);
            if let Some(r) = d.pick {
                e.status = r.hint().into();
            }
        }
        Edit::UseSite => {
            let id = e
                .doc
                .model
                .geometry_v2_view()
                .and_then(|g| g.site_region)
                .ok_or("Граница участка не задана")?;
            set_boundary(d, id);
        }
        Edit::RemoveGuide(id) => {
            d.guides.retain(|g| *g != id);
            d.invalidate(true)
        }
        Edit::RemoveExclusion(id) => {
            d.exclusions.retain(|g| *g != id);
            d.invalidate(true)
        }
        Edit::ClearMask => {
            d.local_mask = None;
            d.invalidate(true)
        }
        Edit::RemoveAnchor(id) => {
            d.anchors.retain(|a| a.id != id);
            d.invalidate(true)
        }
        Edit::Recipe(style) => {
            let id = d
                .active_operator(|op| matches!(op, Operator::Field { .. }))
                .ok_or("В этом графе выберите поле в узлах")?;
            d.change_style(id, style)?;
        }
        Edit::Field(field) => {
            s.composition.text_scroll = Some(s.inspector_scroll);
            s.open_editor(e, super::TextKind::Composition(field));
        }
        Edit::Nudge(field, dir) => {
            if field == Field::Seed {
                let n = d.seeds[d.selected_slot].saturating_add_signed(i64::from(dir));
                d.set(field, &n.to_string())?
            } else {
                let x = d
                    .value(field)
                    .ok_or("Параметр не найден")?
                    .parse::<f64>()
                    .map_err(|_| "Число")?;
                d.set(field, &(x + f64::from(dir) * field.step()).to_string())?
            }
        }
        Edit::Variant(slot) => {
            d.select_slot(usize::from(slot))?;
            e.status = format!(
                "Вариант {} · собственные параметры, общие исходники",
                SLOT_LABELS[d.selected_slot]
            );
        }
        Edit::NewSeed => {
            let mut n = d.seeds[d.selected_slot].wrapping_add(1);
            while d.seeds.contains(&n) {
                n = n.wrapping_add(1)
            }
            d.set(Field::Seed, &n.to_string())?;
        }
        Edit::Preview => {
            d.pick = None;
            d.invalidate(false);
            if !d.ready() {
                return Err(
                    "Выберите область, минимум два входа внутри участка и проверьте связи графа"
                        .into(),
                );
            }
        }
        Edit::Apply => {
            if !d.can_apply(e) {
                return Err("Дождитесь отображения актуального предпросмотра".into());
            }
            let (.., candidate) = d
                .preview(e.load_epoch, e.doc.model.revision())
                .ok_or("Нужен актуальный предпросмотр")?;
            let candidate = candidate.as_ref().clone();
            let alternatives = d
                .cache
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != d.selected_slot)
                .filter_map(|(i, c)| {
                    c.as_ref()
                        .map(|c| (SLOT_LABELS[i].to_string(), c.value.as_ref().clone()))
                })
                .collect();
            e.doc
                .model
                .apply_composition_variants(
                    e.doc.model.revision(),
                    candidate,
                    SLOT_LABELS[d.selected_slot].into(),
                    alternatives,
                )
                .map_err(|err| err.to_string())?;
            s.confirm_reload = false;
            d.cancel();
            e.status =
                "Композиция применена · дорожки и зоны редактируемы · одна операция Undo".into();
        }
        Edit::Advanced => {
            d.advanced = !d.advanced;
            d.selected_port = None;
            s.inspector_scroll = 0.;
        }
        Edit::LegacyGraph => d.show_legacy = !d.show_legacy,
        Edit::Inputs => d.show_inputs = !d.show_inputs,
        Edit::SelectNode(id) => {
            d.selected_node = Some(id);
            d.selected_port = None;
        }
        Edit::SelectPort(id, port) => {
            d.selected_port = Some((id, port));
        }
        Edit::Rewire(id) => {
            let generation = d.generation;
            d.rewire(id)?;
            if d.generation != generation {
                e.status =
                    "Связь изменена · общая структура графа, варианты нужно рассчитать заново"
                        .into();
            }
        }
        Edit::CloneNode(id) => {
            d.clone_node(id)?;
            e.status =
                "Узел добавлен · общая структура графа, варианты нужно рассчитать заново".into();
        }
        Edit::DeleteNode(id) => {
            d.delete_node(id)?;
            e.status =
                "Узел удалён · общая структура графа, варианты нужно рассчитать заново".into();
        }
        Edit::NodeRecipe(id, style) => d.change_style(id, style)?,
        Edit::Open | Edit::Close | Edit::Load(_) | Edit::Pin(..) => unreachable!(),
    }
    Ok(())
}
fn set_boundary(d: &mut Draft, id: EntityId) {
    d.boundary = Some(id);
    d.exclusions.retain(|v| *v != id);
    if d.local_mask == Some(id) {
        d.local_mask = None
    }
    d.pick = None;
    d.invalidate(true);
}
pub(in crate::spaces) fn text(
    s: &mut State,
    _e: &mut Editor,
    field: Field,
    value: &str,
) -> Result<(), String> {
    s.composition.set(field, value)
}

pub(in crate::spaces) fn pick_scene(
    s: &mut State,
    e: &mut Editor,
    projected: Vec<EntityId>,
    point: Option<Point2>,
) -> Result<(), String> {
    let d = &mut s.composition;
    let Some(role) = d.pick else {
        e.status = "Композиция · выберите роль исходного объекта справа или отмените".into();
        return Ok(());
    };
    let p = &e.doc.model;
    let g = p.geometry_v2_view().ok_or("Geometry 2.0 не найдено")?;
    if let Some(anchor_role) = role.anchor_role() {
        let at = point.ok_or("Выберите точку на поверхности")?;
        let boundary = d
            .boundary
            .and_then(|id| g.region(id))
            .ok_or("Сначала выберите область")?;
        if !boundary.region.contains(at) {
            return Err("Точка должна лежать внутри области, вне отверстий".into());
        }
        if anchor_role == procedural::composition::AnchorRole::Entrance
            && let Some(margin) = d.entrance_margin()
            && let Some(nearest) = boundary.region.nearest(at)
            && nearest.distance(at) < margin
        {
            return Err(format!(
                "Вход должен быть не ближе {margin:.2} м от края и отверстий"
            ));
        }
        if d.anchors.len() >= 64 {
            return Err("Не более 64 точек влияния".into());
        }
        if d.anchors
            .iter()
            .any(|a| a.role == anchor_role && a.at.distance(at) < 0.01)
        {
            return Err("Точка уже добавлена".into());
        }
        let id = AnchorId(d.next_anchor);
        d.next_anchor = d.next_anchor.checked_add(1).ok_or("Лимит ID точек")?;
        d.anchors.push(Anchor {
            id,
            at,
            role: anchor_role,
        });
    } else if role == Pick::Guide {
        let id = projected
            .iter()
            .find_map(|id| g.path(*id).map(|a| a.object_id))
            .ok_or("Кликните именно дорожку")?;
        if !d.guides.contains(&id) {
            d.guides.push(id);
            d.guides.sort();
        }
    } else {
        let mut regions = projected
            .iter()
            .filter_map(|id| g.region(*id))
            .filter(|r| matches!(r.role, RegionRole::SiteBoundary | RegionRole::Surface))
            .collect::<Vec<_>>();
        if let Some(at) = point {
            let mut fallback = g
                .regions
                .values()
                .filter(|r| {
                    matches!(r.role, RegionRole::SiteBoundary | RegionRole::Surface)
                        && r.region.contains(at)
                })
                .collect::<Vec<_>>();
            fallback.sort_by(|a, b| a.area_m2.total_cmp(&b.area_m2));
            regions.extend(fallback);
        }
        let region = regions
            .into_iter()
            .find(|r| role == Pick::Boundary || Some(r.object_id) != d.boundary)
            .ok_or("Выберите отдельную замкнутую область")?;
        let id = region.object_id;
        match role {
            Pick::Boundary => set_boundary(d, id),
            Pick::Exclusion => {
                if !d.exclusions.contains(&id) {
                    d.exclusions.push(id);
                    d.exclusions.sort();
                }
            }
            Pick::LocalMask => d.local_mask = Some(id),
            _ => unreachable!(),
        }
    }
    d.pick = None;
    d.invalidate(true);
    e.status = format!("{} · добавлено. Проект не менялся.", role.label());
    Ok(())
}

// State only carries immutable candidate Arcs and request identity. The owning
// worker lives in PointerState, so RenderKey clones never retain a worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    load: u64,
    revision: u64,
    generation: u64,
    slot: usize,
}
impl Stamp {
    fn current(d: &Draft) -> Self {
        Self {
            load: d.load_epoch,
            revision: d.revision,
            generation: d.generation,
            slot: d.selected_slot,
        }
    }
}
struct Job {
    stamp: Stamp,
    cancel: CancelToken,
    rx: Receiver<Result<PreparedComposition, String>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
#[derive(Default)]
pub(in crate::spaces) struct Worker {
    job: Option<Job>,
    due: Option<(Stamp, Instant)>,
    serial: u64,
}
impl Worker {
    pub fn poll(&mut self, e: &mut Editor, s: &mut State) -> bool {
        let d = &mut s.composition;
        let before = d.open;
        d.refresh_revision(e);
        let stamp = Stamp::current(d);
        if let Some(job) = &self.job
            && (!d.open || job.stamp != stamp)
        {
            job.cancel.cancel();
        }
        if let Some(job) = &self.job {
            match job.rx.try_recv() {
                Ok(res) => {
                    let current = d.open && job.stamp == stamp && d.requested;
                    self.job = None;
                    if current {
                        d.busy = false;
                        d.requested = false;
                        match res {
                            Ok(value) => {
                                self.serial = self.serial.wrapping_add(1);
                                d.cache[d.selected_slot] = Some(Candidate {
                                    serial: self.serial,
                                    value: Arc::new(value),
                                });
                                d.error = None;
                                e.status =
                                    "Предпросмотр готов · проверенная геометрия, проект не изменён"
                                        .into();
                            }
                            Err(err) => {
                                d.error = Some(err.clone());
                                e.status = format!("Композиция: {err}");
                            }
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    let current = d.open && job.stamp == stamp;
                    self.job = None;
                    if current {
                        d.busy = false;
                        d.requested = false;
                        d.error = Some("Расчёт неожиданно завершился".into());
                    }
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if !d.open || !d.requested || d.pick.is_some() {
            self.due = None;
            return before != d.open;
        }
        if !d.ready() {
            d.requested = false;
            d.busy = false;
            d.error = d
                .graph
                .validate()
                .err()
                .map(|x| x.to_string())
                .or_else(|| Some("Выберите область".into()));
            return before != d.open;
        }
        if self.due.is_none_or(|(old, _)| old != stamp) {
            self.due = Some((stamp, Instant::now() + Duration::from_millis(200)));
        }
        if self.job.is_some() || self.due.is_some_and(|(_, due)| Instant::now() < due) {
            return before != d.open;
        }
        self.due = None;
        let recipe = d.recipe().expect("ready");
        let snapshot = e.doc.model.composition_worker_snapshot();
        let id = d.id;
        let saved = d.saved_slots[d.selected_slot];
        let label = d.label.clone();
        let cancel = CancelToken::default();
        let token = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let spawn = std::thread::Builder::new()
            .name("composition-preview".into())
            .spawn(move || {
                let result = if let (Some(id), Some(variant)) = (id, saved) {
                    snapshot
                        .prepare_saved_variant(id, variant, &token, EvaluationLimits::default())
                        .map_err(|err| format!("{err}. Нажмите «Рассчитать» для нового варианта."))
                } else {
                    snapshot
                        .prepare_composition_draft(
                            id,
                            label,
                            recipe,
                            &token,
                            EvaluationLimits::default(),
                        )
                        .map_err(|err| err.to_string())
                };
                let _ = tx.send(result);
            });
        if let Err(err) = spawn {
            d.error = Some(format!("Не удалось запустить расчёт: {err}"));
            d.requested = false;
            d.busy = false;
            return before != d.open;
        }
        self.job = Some(Job { stamp, cancel, rx });
        d.busy = true;
        d.error = None;
        e.status = format!(
            "Рассчитывается вариант {} · камера доступна",
            SLOT_LABELS[d.selected_slot]
        );
        before != d.open
    }
}

/// Real source contours and anchor markers, projected by the same terrain
/// camera as the committed geometry. No generated mesh is drawn by this overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RingKey {
    load_epoch: u64,
    revision: u64,
    boundary: Option<EntityId>,
    guides: Vec<EntityId>,
    exclusions: Vec<EntityId>,
    local_mask: Option<EntityId>,
}
#[derive(Default)]
pub(in crate::spaces) struct RingMemo {
    key: Option<RingKey>,
    rings: Vec<(Vec<Point2>, bool)>,
}
impl RingMemo {
    pub fn get(&mut self, d: &Draft, p: &Project, load_epoch: u64) -> &[(Vec<Point2>, bool)] {
        let key = RingKey {
            load_epoch,
            revision: p.revision(),
            boundary: d.boundary,
            guides: d.guides.clone(),
            exclusions: d.exclusions.clone(),
            local_mask: d.local_mask,
        };
        if self.key.as_ref() != Some(&key) {
            self.rings = source_rings(d, p);
            self.key = Some(key);
        }
        &self.rings
    }
}
fn outline_samples(points: &[Point2]) -> Vec<Point2> {
    let step = points.len().div_ceil(2048).max(1);
    let mut out = points.iter().step_by(step).copied().collect::<Vec<_>>();
    if let Some(last) = points.last()
        && out.last() != Some(last)
    {
        out.push(*last)
    }
    out
}
fn source_rings(d: &Draft, p: &Project) -> Vec<(Vec<Point2>, bool)> {
    let Some(g) = p.geometry_v2_view() else {
        return vec![];
    };
    let mut rings = vec![];
    for id in d
        .boundary
        .into_iter()
        .chain(d.exclusions.iter().copied())
        .chain(d.local_mask)
    {
        if let Some(r) = g.region(id) {
            rings.push((outline_samples(&r.region.outer), true));
            rings.extend(r.region.holes.iter().map(|h| (outline_samples(h), true)));
        }
    }
    for id in &d.guides {
        if let Some(path) = g.path(*id)
            && let Ok(f) = v2::flatten(&path.curve, &v2::GeometryPolicy::default())
        {
            let step = f.points.len().div_ceil(1024).max(1);
            let mut points = f
                .points
                .iter()
                .step_by(step)
                .map(|p| p.xy)
                .collect::<Vec<_>>();
            if let Some(last) = f.points.last()
                && points.last() != Some(&last.xy)
            {
                points.push(last.xy)
            }
            rings.push((points, path.curve.closed));
        }
    }
    rings
}

pub(in crate::spaces) fn owned_selection(
    s: &State,
    e: &Editor,
) -> Option<(CompositionId, EntityId, bool)> {
    let selected = select_id(s.selected(Space::Concept)?);
    let g = e.doc.model.geometry_v2_view()?;
    let id = g
        .path(selected)
        .map(|p| p.object_id)
        .or_else(|| g.region(selected).map(|r| r.object_id))?;
    let state = e.doc.model.composition_view()?;
    state.compositions.iter().find_map(|c| {
        c.ownership
            .iter()
            .find(|o| o.active && o.object_id == id)
            .map(|o| (c.id, o.object_id, o.pinned))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use procedural::composition::AnchorRole;
    fn draft_ready() -> Draft {
        Draft {
            open: true,
            boundary: Some(99),
            anchors: vec![
                Anchor {
                    id: AnchorId(1),
                    at: Point2::new(5., 5.),
                    role: AnchorRole::Entrance,
                },
                Anchor {
                    id: AnchorId(2),
                    at: Point2::new(25., 35.),
                    role: AnchorRole::Entrance,
                },
            ],
            next_anchor: 3,
            load_epoch: 4,
            revision: 9,
            ..Default::default()
        }
    }
    #[test]
    fn graph_controls_change_same_graph_and_reject_bad_numeric_value() {
        let mut d = draft_ready();
        assert!(d.ready());
        let width = d
            .fields()
            .into_iter()
            .find(|field| matches!(field, Field::Width(_)))
            .unwrap();
        let original = d.graph.clone();
        assert!(d.set(width, "-2").is_err());
        assert_eq!(d.graph, original);
        assert_eq!(d.generation, 0);
        d.set(width, "3,5").unwrap();
        assert_ne!(d.graph, original);
        assert!(d.requested);
        assert_eq!(d.value(width).as_deref(), Some("3.50"));
        assert_eq!(d.entrance_margin(), Some(2.25));
        assert!(d.graph.validate().is_ok());
        assert_eq!(d.seeds, [42, 43, 44]);
    }
    #[test]
    fn graph_clone_rewire_delete_is_typed_and_nonreusing() {
        let mut d = draft_ready();
        let field = d
            .active_operator(|op| matches!(op, Operator::Field { .. }))
            .unwrap();
        let network = d
            .active_operator(|op| matches!(op, Operator::Network { .. }))
            .unwrap();
        d.clone_node(field).unwrap();
        let new = d.selected_node.unwrap();
        assert_ne!(new, field);
        assert!(d.can_delete_node(new));
        d.selected_port = Some((network, PortId::Field));
        assert!(d.rewire(network).is_err());
        d.rewire(new).unwrap();
        assert!(!d.can_delete_node(new));
        assert!(d.graph.validate().is_ok());
        assert!(d.style().is_none()); // network and zones now intentionally use different fields
        d.change_style(new, RecipeStyle::GreenRooms).unwrap();
        d.selected_port = Some((network, PortId::Field));
        d.rewire(field).unwrap();
        d.delete_node(new).unwrap();
        let next = d.next_node;
        d.clone_node(field).unwrap();
        assert!(d.selected_node.unwrap().0 >= next);
        assert_ne!(d.selected_node, Some(new));
    }
    #[test]
    fn minimum_input_and_stamp_invalidate_cancelled_or_stale_requests() {
        let mut d = draft_ready();
        let stamp = Stamp::current(&d);
        d.anchors.pop();
        d.invalidate(true);
        assert!(!d.ready());
        assert!(!d.requested);
        assert_ne!(Stamp::current(&d), stamp);
        let after = Stamp::current(&d);
        d.cancel();
        assert!(!d.open);
        assert!(d.preview(4, 9).is_none());
        assert_ne!(Stamp::current(&d), after);
        assert_ne!(
            Stamp::current(&Draft {
                open: true,
                load_epoch: 5,
                revision: 9,
                ..Default::default()
            }),
            stamp
        );
        let token = CancelToken::default();
        let (_tx, rx) = mpsc::channel();
        let job = Job {
            stamp,
            cancel: token.clone(),
            rx,
        };
        drop(job);
        assert!(token.cancelled());
    }
    #[test]
    fn native_prepared_a_survives_b_style_and_width_changes_but_not_new_sources() {
        use project::geometry_v2::{GeometryCommand, MaterialRef, RegionDraft};
        let point = Point2::new;
        let rect = |x, y, w, h| v2::Region2 {
            outer: vec![
                point(x, y),
                point(x + w, y),
                point(x + w, y + h),
                point(x, y + h),
            ],
            holes: vec![],
        };
        let mut project =
            Project::new_v3(project::Crs::Local { name: "m".into() }, point(0., 0.)).unwrap();
        let mut create = |r: v2::Region2| {
            project
                .commit_geometry(
                    project.revision(),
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
        };
        let mut region = rect(0., 0., 80., 56.);
        region.holes.push(rect(34., 25., 8., 8.).outer);
        let boundary = create(region);
        let exclusion = create(rect(53., 39., 5., 6.));
        let guide = project
            .execute(project::Command::Add(geometry::Shape::Polyline {
                vertices: vec![point(8., 15.), point(39., 14.), point(72., 40.)],
            }))
            .unwrap()
            .id;
        let mut d = draft_ready();
        d.boundary = Some(boundary);
        d.exclusions = vec![exclusion];
        d.guides = vec![guide];
        d.revision = project.revision();
        d.anchors = vec![
            Anchor {
                id: AnchorId(1),
                at: point(4., 6.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(2),
                at: point(75., 48.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(3),
                at: point(7., 49.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(4),
                at: point(39., 17.),
                role: AnchorRole::Attractor,
            },
        ];
        let unchanged = project.to_json().unwrap();
        let candidate = Arc::new(
            project
                .prepare_composition_draft(
                    None,
                    "Сравнение".into(),
                    d.recipe().unwrap(),
                    &CancelToken::default(),
                    EvaluationLimits::default(),
                )
                .unwrap(),
        );
        d.cache[0] = Some(Candidate {
            serial: 91,
            value: candidate.clone(),
        });
        let a_graph = d.graph.clone();
        let width = d
            .fields()
            .into_iter()
            .find(|f| matches!(f, Field::Width(_)))
            .unwrap();
        let original_width = d.value(width).unwrap();
        d.select_slot(1).unwrap();
        assert_eq!(d.graph, a_graph); // first B branches from current A
        let field = d
            .active_operator(|o| matches!(o, Operator::Field { .. }))
            .unwrap();
        d.change_style(field, RecipeStyle::GreenRooms).unwrap();
        d.set(width, "3.5").unwrap();
        d.set(Field::Seed, "73").unwrap();
        let b_graph = d.graph.clone();
        assert!(same_topology(&a_graph, &b_graph));
        assert_ne!(a_graph, b_graph);
        assert!(d.has_slot(0));
        assert!(d.requested && d.preview(4, d.revision).is_none());
        d.select_slot(0).unwrap();
        assert_eq!(d.graph, a_graph);
        assert_eq!(d.style(), Some(RecipeStyle::Bioflow));
        assert_eq!(d.value(width).unwrap(), original_width);
        assert!(!d.requested);
        let (serial, restored) = d.preview(4, d.revision).unwrap();
        assert_eq!(serial, 91);
        assert!(Arc::ptr_eq(&restored, &candidate));
        d.select_slot(1).unwrap();
        assert_eq!(d.graph, b_graph);
        assert_eq!(d.style(), Some(RecipeStyle::GreenRooms));
        assert_eq!(d.value(width).as_deref(), Some("3.50"));
        assert_eq!(d.seeds[1], 73);
        d.guides.clear();
        d.invalidate(true);
        assert!(!d.has_slot(0));
        assert!(!d.has_slot(1));
        assert_eq!(d.saved_slots, [None, None, None]);
        d.select_slot(0).unwrap();
        assert_eq!(d.graph, a_graph);
        assert!(d.requested);
        assert!(d.preview(4, d.revision).is_none());
        assert_eq!(project.to_json().unwrap(), unchanged);
        // Advanced structural changes reset all variant graphs explicitly and
        // continue to use monotonic node IDs, rather than reusing retired IDs.
        d.select_slot(1).unwrap();
        d.clone_node(field).unwrap();
        let common = d.graph.clone();
        assert!(d.slot_graphs.iter().all(Option::is_none));
        d.select_slot(0).unwrap();
        assert_eq!(d.graph, common);
    }
    #[test]
    fn local_seeds_do_not_overwrite_other_saved_slots() {
        let mut d = draft_ready();
        d.saved_slots = [Some(VariantId(1)), Some(VariantId(2)), Some(VariantId(3))];
        d.selected_slot = 1;
        d.set(Field::Seed, "4321").unwrap();
        assert_eq!(d.seeds, [42, 4321, 44]);
        assert_eq!(
            d.saved_slots,
            [Some(VariantId(1)), None, Some(VariantId(3))]
        );
        assert!(d.requested);
        let field = d.fields()[0];
        let old = d.value(field).unwrap().parse::<f64>().unwrap();
        d.set(field, &(old + field.step()).to_string()).unwrap();
        assert_eq!(
            d.saved_slots,
            [Some(VariantId(1)), None, Some(VariantId(3))]
        );
    }
}
