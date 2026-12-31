//! Native procedural graph inspector and cancellable background evaluation.
use super::{Config, State, ViewFont};
use bevy::{prelude::*, window::PrimaryWindow};
use geometry::Similarity2;
use procedural::{
    CancelToken, Engine, Evaluation, Graph, ManualOverride, NodeId, NodeKind, Sources,
};
use project::{Command, site::SiteSnapshot};
use std::sync::{Mutex, mpsc};
use vegetation::PlantKind;

struct Job {
    serial: u64,
    graph: Graph,
    src: Sources,
    cancel: CancelToken,
}
struct Reply {
    serial: u64,
    value: Result<Evaluation, procedural::GraphError>,
}
#[derive(Resource)]
pub(super) struct Worker {
    send: mpsc::Sender<Job>,
    receive: Mutex<mpsc::Receiver<Reply>>,
    requested: Option<(u64, CancelToken)>,
}
impl Worker {
    pub(super) fn new() -> Self {
        let (send, requests) = mpsc::channel::<Job>();
        let (replies, receive) = mpsc::channel::<Reply>();
        std::thread::spawn(move || {
            let mut engine = Engine::default();
            while let Ok(mut job) = requests.recv() {
                while let Ok(next) = requests.try_recv() {
                    job.cancel.cancel();
                    job = next;
                }
                let result = engine.evaluate(job.serial, &job.graph, &job.src, &job.cancel);
                if replies
                    .send(Reply {
                        serial: job.serial,
                        value: result,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            send,
            receive: Mutex::new(receive),
            requested: None,
        }
    }
    pub(super) fn snapshot(&mut self, state: &mut State) -> Result<Option<SiteSnapshot>, String> {
        if self
            .requested
            .as_ref()
            .is_none_or(|(serial, _)| *serial != state.serial)
        {
            if let Some((_, token)) = self.requested.take() {
                token.cancel();
            }
            let site = state.model.site().ok_or("Нет параметров участка")?;
            let src = site.sources(
                |id| state.model.get(id).map(|e| &e.shape),
                state.model.frame().origin,
            )?;
            let cancel = CancelToken::default();
            self.send
                .send(Job {
                    serial: state.serial,
                    graph: site.graph(),
                    src,
                    cancel: cancel.clone(),
                })
                .map_err(|e| e.to_string())?;
            self.requested = Some((state.serial, cancel));
            state.status = "Расчёт текущего графа (предыдущий вид не является результатом)".into();
        }
        let receiver = self.receive.get_mut().map_err(|e| e.to_string())?;
        while let Ok(reply) = receiver.try_recv() {
            if reply.serial != state.serial {
                continue;
            }
            let evaluation = reply.value.map_err(|e| e.to_string())?;
            state.status = format!(
                "Граф: пересчитано {} | из кэша {}",
                evaluation.recomputed.len(),
                evaluation.reused.len()
            );
            println!("{}", state.status);
            return Ok(Some(SiteSnapshot::from_evaluation(evaluation)));
        }
        Ok(None)
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some((_, token)) = &self.requested {
            token.cancel();
        }
    }
}

#[derive(Resource, Default)]
pub(super) struct Editor {
    selected: NodeId,
    port: usize,
    candidate: Option<NodeId>,
}
#[derive(Component)]
pub(super) struct Dock;
#[derive(Component)]
pub(super) struct NodeButton(NodeId);
#[derive(Component)]
struct Inspector;
#[derive(Component)]
pub(super) struct PanelEntry;
fn label(kind: &NodeKind) -> String {
    match kind {
        NodeKind::SiteBoundary => "Граница участка [полигон]".into(),
        NodeKind::Terrain => "Рельеф [TIN, м]".into(),
        NodeKind::Path { entity } => format!("Дорожка #{} [ось, м]", entity),
        NodeKind::Offset { step_m } => format!("Отступ {:.2} м [поверхность]", step_m),
        NodeKind::DensityField { plant } => format!(
            "Поле плотности: {} [0..1]",
            if *plant == PlantKind::Tree {
                "деревья"
            } else {
                "трава"
            }
        ),
        NodeKind::Scatter => "Размещение [экземпляры]".into(),
        NodeKind::PlantSet { overrides } => format!("Набор растений [{} правок]", overrides.len()),
    }
}
pub(super) fn setup_panel(mut commands: Commands, config: Res<Config>) {
    if !config.graph || config.demo {
        return;
    }
    commands.spawn((
        Dock,
        Node {
            position_type: PositionType::Absolute,
            top: px(14),
            right: px(14),
            width: px(405),
            padding: UiRect::all(px(14)),
            flex_direction: FlexDirection::Column,
            row_gap: px(5),
            ..default()
        },
        BackgroundColor(Color::BLACK),
    ));
}
#[allow(clippy::too_many_arguments)]
pub(super) fn panel(
    mut commands: Commands,
    config: Res<Config>,
    state: Res<State>,
    editor: Res<Editor>,
    font: Res<ViewFont>,
    dock: Query<Entity, With<Dock>>,
    children: Query<Entity, With<PanelEntry>>,
    mut signature: Local<String>,
) {
    if !config.graph || config.demo {
        return;
    }
    let Ok(parent) = dock.single() else {
        return;
    };
    let site = state.model.site().unwrap();
    let graph = site.graph();
    let selected_id = if graph.node(editor.selected).is_some() {
        editor.selected
    } else {
        graph.nodes[0].id
    };
    let next = format!(
        "{graph:?} {selected_id} {} {:?} {:?} {:?} {}",
        editor.port, editor.candidate, site.trees, site.grass, state.status
    );
    if *signature == next {
        return;
    }
    *signature = next;
    for entity in &children {
        commands.entity(entity).despawn();
    }
    commands.entity(parent).with_children(|parent|{
        parent.spawn((PanelEntry,Inspector,Text::new("ПРОЦЕДУРНЫЙ ГРАФ / 04"),TextFont{font:font.0.clone().into(),font_size:FontSize::Px(20.),..default()},TextColor(Color::WHITE)));
        for n in &graph.nodes{
            let selected=n.id==selected_id;
            parent.spawn((PanelEntry,NodeButton(n.id),Node{min_height:px(31),padding:UiRect::all(px(5)),border:UiRect::all(px(1.5)),..default()},
                BackgroundColor(Color::BLACK),BorderColor::all(if selected{Color::WHITE}else{Color::srgb(0.42,0.42,0.42)})))
                .with_child((Text::new(format!("#{:02}  {}   ← {:?}",n.id,label(&n.kind),n.inputs)),TextFont{font:font.0.clone().into(),font_size:FontSize::Px(14.),..default()},TextColor(Color::WHITE)));
        }
        let n=graph.node(selected_id).unwrap();
        let properties=match n.kind{
            NodeKind::DensityField{plant}=>{let s=if plant==PlantKind::Tree{&site.trees}else{&site.grass};format!("Сид {} | плотность {:.2}\nK/L: сид ±1",s.seed,s.density)}
            NodeKind::Path{entity}=>format!("Дорожка #{entity} — WASD: сдвиг, ,/.: ширина"),
            NodeKind::Offset{step_m}=>format!("Шаг проекции {step_m:.2} м — ,/.: изменить"),
            NodeKind::PlantSet{..}=>"R: убрать ближайшее дерево; U: сбросить правки".into(),
            _=>String::new()
        };
        parent.spawn((PanelEntry,Inspector,Text::new(format!("СВОЙСТВА #{}\n{}\nВход {} → узел {}\nI: вход / C: узел / Enter: связать\nN: копировать / Delete: удалить / F: поле GPU\n{}",n.id,properties,editor.port,editor.candidate.map_or("—".into(), |id| id.to_string()),state.status)),TextFont{font:font.0.clone().into(),font_size:FontSize::Px(14.),..default()},TextColor(Color::WHITE)));
    });
}
fn commit_site(state: &mut State, site: project::site::SiteSettings) {
    match state.model.execute(Command::SetSite(Some(Box::new(site)))) {
        Ok(_) => state.invalidate(),
        Err(e) => {
            warn!("Graph edit rejected: {e}");
            state.status = "Изменение графа отклонено".into();
        }
    }
}
pub(super) fn interact(
    config: Res<Config>,
    mut state: ResMut<State>,
    mut editor: ResMut<Editor>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Query<(&NodeButton, &ComputedNode, &UiGlobalTransform)>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
) {
    if !config.graph || config.demo {
        return;
    }
    let mut site = state.model.site().unwrap().clone();
    let mut graph = site.graph();
    if mouse.just_pressed(MouseButton::Left)
        && let Some(cursor) = window
            .single()
            .ok()
            .and_then(Window::physical_cursor_position)
        && let Some((id, _, _)) = buttons
            .iter()
            .find(|(_, node, transform)| node.contains_point(**transform, cursor))
    {
        editor.selected = id.0;
        editor.port = 0;
        editor.candidate = None;
    }
    if graph.node(editor.selected).is_none() {
        editor.selected = graph.nodes[0].id;
    }
    let selected = graph.node(editor.selected).unwrap().clone();
    if keys.just_pressed(KeyCode::Tab) {
        let index = graph
            .nodes
            .iter()
            .position(|n| n.id == selected.id)
            .unwrap();
        editor.selected = graph.nodes[(index + 1) % graph.nodes.len()].id;
        editor.port = 0;
        editor.candidate = None;
        return;
    }
    if keys.just_pressed(KeyCode::KeyI) && !selected.inputs.is_empty() {
        editor.port = (editor.port + 1) % selected.inputs.len();
        editor.candidate = None;
    }
    if keys.just_pressed(KeyCode::KeyC)
        && let Some(&upstream) = selected.inputs.get(editor.port)
    {
        let output = graph.node(upstream).unwrap().kind.output();
        let candidates = graph
            .nodes
            .iter()
            .filter(|n| n.kind.output() == output && n.id != selected.id)
            .map(|n| n.id)
            .collect::<Vec<_>>();
        if !candidates.is_empty() {
            let index = candidates
                .iter()
                .position(|id| Some(*id) == editor.candidate)
                .map_or(0, |i| (i + 1) % candidates.len());
            editor.candidate = Some(candidates[index]);
        }
    }
    if keys.just_pressed(KeyCode::Enter)
        && let Some(candidate) = editor.candidate
    {
        match graph.connect(selected.id, editor.port, candidate) {
            Ok(()) => {
                site.graph = Some(graph);
                commit_site(&mut state, site);
            }
            Err(e) => {
                warn!("Graph edit rejected: {e}");
                state.status = "Изменение графа отклонено".into();
            }
        }
        return;
    }
    if keys.just_pressed(KeyCode::KeyN) {
        if let Some(id) = graph
            .nodes
            .iter()
            .map(|n| n.id)
            .max()
            .and_then(|n| n.checked_add(1))
        {
            let mut node = selected;
            node.id = id;
            graph.nodes.push(node);
            site.graph = Some(graph);
            commit_site(&mut state, site);
            editor.selected = id;
        }
        return;
    }
    if keys.just_pressed(KeyCode::Delete)
        && selected.id != graph.output
        && !graph.nodes.iter().any(|n| n.inputs.contains(&selected.id))
    {
        graph.nodes.retain(|n| n.id != selected.id);
        site.graph = Some(graph);
        commit_site(&mut state, site);
        return;
    }
    let step = f64::from(keys.just_pressed(KeyCode::Period))
        - f64::from(keys.just_pressed(KeyCode::Comma));
    match selected.kind {
        NodeKind::Path { entity } => {
            let dx = f64::from(keys.just_pressed(KeyCode::KeyD))
                - f64::from(keys.just_pressed(KeyCode::KeyA));
            let dy = f64::from(keys.just_pressed(KeyCode::KeyW))
                - f64::from(keys.just_pressed(KeyCode::KeyS));
            if dx != 0. || dy != 0. {
                if keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::SuperLeft) {
                    return;
                }
                match state.model.execute(Command::Transform {
                    id: entity,
                    transform: Similarity2::translation(dx, dy),
                }) {
                    Ok(_) => state.invalidate(),
                    Err(e) => {
                        warn!("Graph edit error: {e}");
                        state.status = "Ошибка изменения графа".into();
                    }
                }
            } else if step != 0.
                && let Some(path) = site.paths.iter_mut().find(|p| p.entity == entity)
            {
                path.width = (path.width + step * 0.25).clamp(0.5, 10.);
                commit_site(&mut state, site);
            }
        }
        NodeKind::Offset { step_m } if step != 0. => {
            graph
                .nodes
                .iter_mut()
                .find(|n| n.id == selected.id)
                .unwrap()
                .kind = NodeKind::Offset {
                step_m: (step_m + step * 0.1).clamp(0.15, 3.),
            };
            site.graph = Some(graph);
            commit_site(&mut state, site);
        }
        NodeKind::DensityField { plant } => {
            let s = if plant == PlantKind::Tree {
                &mut site.trees
            } else {
                &mut site.grass
            };
            let seed = s.seed;
            if keys.just_pressed(KeyCode::KeyK) {
                s.seed = s.seed.wrapping_sub(1);
            }
            if keys.just_pressed(KeyCode::KeyL) {
                s.seed = s.seed.wrapping_add(1);
            }
            if s.seed != seed {
                commit_site(&mut state, site);
            }
        }
        NodeKind::PlantSet { mut overrides } => {
            let remove = keys.just_pressed(KeyCode::KeyR);
            let clear = keys.just_pressed(KeyCode::KeyU);
            if remove && !state.dirty {
                let p = site.terrain.samples[state.selected].at;
                if let Some(plant) = state
                    .last_trees
                    .iter()
                    .min_by(|a, b| a.at.distance(p).total_cmp(&b.at.distance(p)))
                {
                    overrides.push(ManualOverride::Remove { id: plant.id });
                } else {
                    return;
                }
            } else if clear {
                overrides.clear();
            } else {
                return;
            }
            graph
                .nodes
                .iter_mut()
                .find(|n| n.id == selected.id)
                .unwrap()
                .kind = NodeKind::PlantSet { overrides };
            site.graph = Some(graph);
            commit_site(&mut state, site);
        }
        _ => {}
    }
}
