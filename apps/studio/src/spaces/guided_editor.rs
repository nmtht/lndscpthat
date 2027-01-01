//! Beginner-facing operation wizard. The authoritative typed graph is still
//! used behind the scenes; previews never mutate the project until Apply.
use super::graph_editor::{self, Param};
use super::{Editor, visual};
use project::{
    Artifact, EntityId, Project,
    design_graph::{GraphNodeKind, NodeId},
    design_patterns::{PathPattern, PatternOptions, ZonePattern},
    guided_generator::{GuidedKind, GuidedPreview, GuidedRequest},
    organic_patterns::{FlowOptions, FlowPreset},
};
use std::sync::{
    Arc,
    mpsc::{Receiver, TryRecvError},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Zones,
    Paths,
    Flow,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    Boundary,
    Guide,
    Obstacle,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    Open,
    Close,
    New,
    Mode(Mode),
    Zone(ZonePattern),
    Path(PathPattern),
    Flow(FlowPreset),
    Pick(Pick),
    Draw(Pick),
    UseSite,
    ClearObstacle,
    Parameter(Param),
    Nudge(Param, i8),
    Variant,
    Safe(bool),
    Preview,
    Apply,
    ClearPreview,
    Load(NodeId),
    Advanced,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct State {
    pub open: bool,
    pub boundary: Option<EntityId>,
    pub guide: Option<EntityId>,
    pub obstacle: Option<EntityId>,
    pub existing: Option<NodeId>,
    pub kind: GraphNodeKind,
    pub pick: Option<Pick>,
    pub resume: Option<Pick>,
    pub preview: Option<Arc<GuidedPreview>>,
    pub busy: bool,
    epoch: u64,
    request_job: Option<Job>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            boundary: None,
            guide: None,
            obstacle: None,
            existing: None,
            kind: default_kind(Mode::Zones),
            pick: None,
            resume: None,
            preview: None,
            busy: false,
            epoch: 0,
            request_job: None,
        }
    }
}
fn default_kind(m: Mode) -> GraphNodeKind {
    match m {
        Mode::Zones => GraphNodeKind::ZonePattern {
            pattern: ZonePattern::Voronoi,
            options: PatternOptions::default(),
        },
        Mode::Paths => GraphNodeKind::PathPattern {
            pattern: PathPattern::Wave,
            options: PatternOptions::default(),
            width_m: 2.,
            safe_boundary: true,
        },
        Mode::Flow => GraphNodeKind::FlowField {
            options: FlowOptions::default(),
        },
    }
}
pub(super) fn is_boundary(p: &Project, id: EntityId) -> bool {
    matches!(p.record(id), Some(Artifact::Surface { .. }))
}
pub(super) fn is_guide(p: &Project, id: EntityId) -> bool {
    p.concept_path(id).is_some()
}
pub(super) fn label(p: &Project, id: EntityId) -> String {
    match p.record(id) {
        Some(Artifact::Surface { surface }) => surface.label.clone(),
        Some(Artifact::ConceptPath { path }) => path.label.clone(),
        _ => "Объект".into(),
    }
}
pub(super) fn recipe_label(req: &GuidedRequest) -> &'static str {
    match &req.kind {
        GuidedKind::Zones { pattern, .. } => graph_editor::zone_label(*pattern),
        GuidedKind::Paths { pattern, .. } => graph_editor::path_label(*pattern),
        GuidedKind::Flow { options, .. } => graph_editor::flow_label(options.preset),
    }
}
pub(super) fn recipes(p: &Project) -> Vec<(NodeId, GuidedRequest)> {
    let mut rows = Vec::new();
    for n in &p.design_graph().nodes {
        if let Ok(req) = p.guided_request(n.id)
            && let Some(root) = req.existing
            && !rows.iter().any(|(id, _)| *id == root)
        {
            rows.push((root, req));
        }
    }
    rows.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
    rows
}
impl State {
    pub fn mode(&self) -> Mode {
        match self.kind {
            GraphNodeKind::ZonePattern { .. } => Mode::Zones,
            GraphNodeKind::PathPattern { .. } => Mode::Paths,
            GraphNodeKind::FlowField { .. } => Mode::Flow,
            _ => Mode::Zones,
        }
    }
    pub fn load(&mut self, p: &Project, root: NodeId) -> Result<(), String> {
        let req = p.guided_request(root)?;
        self.boundary = Some(req.boundary);
        self.existing = req.existing;
        self.pick = None;
        self.cancel_job();
        match req.kind {
            GuidedKind::Zones { pattern, options } => {
                self.kind = GraphNodeKind::ZonePattern { pattern, options };
                self.guide = None;
                self.obstacle = None;
            }
            GuidedKind::Paths {
                pattern,
                options,
                width_m,
                safe_boundary,
            } => {
                self.kind = GraphNodeKind::PathPattern {
                    pattern,
                    options,
                    width_m,
                    safe_boundary,
                };
                self.guide = None;
                self.obstacle = None;
            }
            GuidedKind::Flow {
                options,
                guide,
                obstacle,
            } => {
                self.kind = GraphNodeKind::FlowField { options };
                self.guide = Some(guide);
                self.obstacle = obstacle;
            }
        }
        self.open = true;
        Ok(())
    }
    pub fn show(&mut self, p: &Project, selected: Option<EntityId>) {
        self.open = true;
        self.pick = None;
        self.prune(p);
        if let Some(id) = selected {
            if let Some(owner) = p
                .design_graph()
                .generated
                .iter()
                .find(|r| r.active && r.object_id == id)
                && self.load(p, owner.key.output).is_ok()
            {
                return;
            }
            if is_boundary(p, id) && self.boundary != Some(id) {
                self.boundary = Some(id);
                self.existing = None;
                self.preview = None;
            }
        }
        if self.boundary.is_none() {
            let mut roots = p
                .records()
                .iter()
                .filter_map(|(id, a)| matches!(a, Artifact::Surface { .. }).then_some(*id));
            if let Some(first) = roots.next()
                && roots.next().is_none()
            {
                self.boundary = Some(first)
            }
        }
    }
    pub fn cancel_job(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.request_job = None;
        self.busy = false;
        self.preview = None;
    }
    pub fn new_recipe(&mut self) {
        self.existing = None;
        self.cancel_job();
        self.pick = None;
    }
    pub fn set_mode(&mut self, m: Mode) {
        if m != self.mode() {
            self.kind = default_kind(m);
            self.new_recipe();
        }
    }
    pub fn choose(&mut self, p: &Project, id: EntityId) -> Result<(), String> {
        let target = self.pick.unwrap_or(Pick::Boundary);
        match target {
            Pick::Boundary => {
                if !is_boundary(p, id) {
                    return Err("Выберите замкнутый контур на плане".into());
                }
                if self.obstacle == Some(id) {
                    return Err("Граница не может быть запретной зоной".into());
                }
                if self.boundary != Some(id) {
                    self.new_recipe();
                    self.boundary = Some(id);
                }
            }
            Pick::Guide => {
                if !is_guide(p, id) {
                    return Err("Выберите реальную дорожку-направляющую".into());
                }
                if self.guide != Some(id) {
                    self.new_recipe();
                    self.guide = Some(id);
                }
            }
            Pick::Obstacle => {
                if !is_boundary(p, id) || self.boundary == Some(id) {
                    return Err("Выберите отдельный замкнутый запретный контур".into());
                }
                if self.obstacle != Some(id) {
                    self.new_recipe();
                    self.obstacle = Some(id);
                }
            }
        }
        self.pick = None;
        self.preview = None;
        Ok(())
    }
    pub fn clear_obstacle(&mut self) {
        if self.obstacle.take().is_some() {
            self.new_recipe()
        }
    }
    pub fn request(&self) -> Result<GuidedRequest, String> {
        let boundary = self.boundary.ok_or("Выберите область генерации")?;
        let kind = match &self.kind {
            GraphNodeKind::ZonePattern { pattern, options } => GuidedKind::Zones {
                pattern: *pattern,
                options: options.clone(),
            },
            GraphNodeKind::PathPattern {
                pattern,
                options,
                width_m,
                safe_boundary,
            } => GuidedKind::Paths {
                pattern: *pattern,
                options: options.clone(),
                width_m: *width_m,
                safe_boundary: *safe_boundary,
            },
            GraphNodeKind::FlowField { options } => GuidedKind::Flow {
                options: options.clone(),
                guide: self.guide.ok_or("Выберите дорожку-направляющую")?,
                obstacle: self.obstacle,
            },
            _ => return Err("Неизвестный тип генерации".into()),
        };
        Ok(GuidedRequest {
            boundary,
            kind,
            existing: self.existing,
        })
    }
    pub fn ready(&self) -> bool {
        self.request().is_ok()
    }
    pub fn refresh(&mut self, _p: &Project) -> Result<(), String> {
        let request = self.request()?;
        self.cancel_job();
        self.busy = true;
        self.request_job = Some(Job::Preview(request));
        self.pick = None;
        Ok(())
    }
    pub fn change_kind(&mut self, p: &Project, kind: GraphNodeKind) -> Result<(), String> {
        let refresh = self.preview.is_some() || self.busy;
        self.cancel_job();
        self.kind = kind;
        if refresh {
            self.refresh(p)?
        }
        Ok(())
    }
    pub fn set_param(&mut self, p: &Project, param: Param, text: &str) -> Result<(), String> {
        let k = graph_editor::set_param(&self.kind, param, text)?;
        self.change_kind(p, k)
    }
    pub fn variant(&mut self, p: &Project) -> Result<(), String> {
        let mut k = self.kind.clone();
        match &mut k {
            GraphNodeKind::ZonePattern { options, .. }
            | GraphNodeKind::PathPattern { options, .. } => {
                options.seed = options.seed.wrapping_add(1)
            }
            GraphNodeKind::FlowField { options } => options.seed = options.seed.wrapping_add(1),
            _ => return Err("Выберите алгоритм".into()),
        }
        self.change_kind(p, k)
    }
    pub fn nudge(&mut self, p: &Project, param: Param, delta: i8) -> Result<(), String> {
        let value =
            graph_editor::param_value(&self.kind, param).ok_or("Этот параметр недоступен")?;
        if param == Param::Seed {
            let n = value.parse::<u64>().map_err(|_| "Неверное зерно")?;
            return self.set_param(
                p,
                param,
                &if delta > 0 {
                    n.wrapping_add(delta as u64)
                } else {
                    n.wrapping_sub((-delta) as u64)
                }
                .to_string(),
            );
        }
        let v = value.parse::<f64>().map_err(|_| "Неверное число")?;
        let step = match param {
            Param::Spacing => 1.,
            Param::Width => 0.25,
            Param::Angle => 15.,
            Param::Resolution => 8.,
            Param::ModeX | Param::ModeY => 1.,
            Param::Elongation => 0.25,
            _ => 0.05,
        };
        let next = (v + f64::from(delta) * step) * 100.;
        self.set_param(p, param, &(next.round() / 100.).to_string())
    }
    pub fn apply(&mut self, p: &Project) -> Result<(), String> {
        let preview = self.preview.as_ref().ok_or("Сначала предпросмотр")?.clone();
        if preview.revision != p.revision() {
            return Err("Проект изменился, пересчитайте предпросмотр".into());
        }
        self.cancel_job();
        self.busy = true;
        self.request_job = Some(Job::Apply(preview));
        self.pick = None;
        Ok(())
    }
    pub fn prune(&mut self, p: &Project) {
        if self.boundary.is_some_and(|id| !is_boundary(p, id)) {
            self.boundary = None;
            self.new_recipe();
        }
        if self.guide.is_some_and(|id| !is_guide(p, id)) {
            self.guide = None;
            self.new_recipe();
        }
        if self.obstacle.is_some_and(|id| !is_boundary(p, id)) {
            self.obstacle = None;
            self.new_recipe();
        }
        if self
            .existing
            .is_some_and(|id| p.guided_request(id).is_err())
        {
            self.new_recipe();
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|p0| p0.revision != p.revision())
        {
            self.preview = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Job {
    Preview(GuidedRequest),
    Apply(Arc<GuidedPreview>),
}
enum ResultValue {
    Preview(Arc<GuidedPreview>),
    Applied(Box<Project>, NodeId),
}
type PendingJob = (u64, u64, u64, Receiver<Result<ResultValue, String>>);
#[derive(Default)]
pub(super) struct Worker {
    pending: Option<PendingJob>,
}
impl Worker {
    pub fn poll(&mut self, e: &mut Editor, s: &mut visual::State) -> bool {
        let mut changed = false;
        if let Some((epoch, load, revision, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(res) => {
                    let same = *epoch == s.guided.epoch
                        && *load == e.load_epoch
                        && *revision == e.doc.model.revision();
                    let same_epoch = *epoch == s.guided.epoch;
                    self.pending = None;
                    if same {
                        changed = true;
                        s.guided.busy = false;
                        match res {
                            Ok(ResultValue::Preview(v)) => {
                                e.status = format!(
                                    "Предпросмотр: {} дорожек, {} зон · проект не изменён",
                                    v.aggregate.paths.len(),
                                    v.aggregate.zones.len()
                                );
                                s.guided.preview = Some(v);
                            }
                            Ok(ResultValue::Applied(model, root)) => {
                                e.doc.model = *model;
                                s.guided.existing = Some(root);
                                s.guided.preview = None;
                                s.design.prune(&e.doc.model);
                                s.prune(&e.doc.model);
                                e.status = "Композиция применена · одна операция истории".into();
                            }
                            Err(err) => e.status = err,
                        }
                    } else if same_epoch {
                        changed = true;
                        s.guided.busy = false;
                        s.guided.preview = None;
                        e.status =
                            "Проект изменился · результат отменён, пересчитайте предпросмотр"
                                .into();
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    let same = *epoch == s.guided.epoch;
                    self.pending = None;
                    if same {
                        s.guided.busy = false;
                        changed = true;
                        e.status = "Вычисление завершилось ошибкой".into();
                    }
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none()
            && let Some(job) = s.guided.request_job.take()
        {
            let mut model = e.doc.model.clone();
            let epoch = s.guided.epoch;
            let load = e.load_epoch;
            let revision = model.revision();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let result = match job {
                    Job::Preview(request) => model
                        .preview_guided(&request)
                        .map(|p| ResultValue::Preview(Arc::new(p))),
                    Job::Apply(preview) => model
                        .apply_guided(&preview)
                        .map(|_| ResultValue::Applied(Box::new(model), preview.root))
                        .map_err(|e| e.to_string()),
                };
                let _ = tx.send(result);
            });
            self.pending = Some((epoch, load, revision, rx));
        }
        changed
    }
}
