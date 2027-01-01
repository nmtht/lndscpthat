//! Native visual graph canvas and inspector. All edits are routed through the
//! same graph-editor actions as the document and its undo/redo history.
use super::*;
use crate::spaces::graph_editor::{self as graph, Choice, Edit, NodeType};
use project::design_graph::{GraphNode, GraphNodeKind, GraphPort, GraphPreview, GraphTerrain};

const EDGE: Color = Color::srgb(0.62, 0.62, 0.62);
const CARD_BG: Color = Color::srgb(0.07, 0.07, 0.07);
const CARD_HEAD: Color = Color::srgb(0.15, 0.15, 0.15);
const CARD_SELECTED: Color = Color::srgb(0.29, 0.29, 0.29);

fn action(edit: Edit) -> Action {
    Action::DesignGraph(edit)
}

fn fitted(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        format!(
            "{}…",
            s.chars().take(max.saturating_sub(1)).collect::<String>()
        )
    }
}

fn is_result(port: GraphPort) -> bool {
    graph::is_result(port)
}

fn choice_label(choice: Choice) -> &'static str {
    match choice {
        Choice::Contour => "Контур проекта",
        Choice::Axis => "Ось дорожки",
        Choice::PlantCatalog => "Карточка растения",
        Choice::PavingCatalog => "Карточка покрытия",
    }
}

fn choice_text(model: &Project, kind: &project::design_graph::GraphNodeKind) -> Option<String> {
    let choice = graph::node_choice(kind)?;
    Some(match graph::choice_value(kind) {
        Some(id) => graph::choice_entries(model, choice)
            .into_iter()
            .find_map(|(candidate, name)| (candidate == id).then_some(name))
            .unwrap_or_else(|| format!("№{id} · недоступно")),
        None => "Не выбрано".into(),
    })
}

fn visible(size: Vec2, r: Rect) -> bool {
    r.max.x >= 0. && r.max.y >= 0. && r.min.x <= size.x && r.min.y <= size.y
}

/// Buttons of clipped nodes must not receive clicks outside the graph canvas.
fn fully_visible(size: Vec2, r: Rect) -> bool {
    r.min.x >= 0. && r.min.y >= 0. && r.max.x <= size.x && r.max.y <= size.y
}

#[allow(clippy::too_many_arguments)]
fn socket(
    p: &mut Painter,
    parent: Entity,
    size: Vec2,
    center: Vec2,
    diameter: f32,
    connected: bool,
    highlighted: bool,
    edit: Edit,
) {
    let r = Rect::from_center_size(center, Vec2::splat(diameter));
    // A small square socket is centred on the exact edge endpoint. Its glyph
    // distinguishes connected from empty without relying on colour.
    if fully_visible(size, r) {
        p.button(
            parent,
            r.min.x,
            r.min.y,
            r.width(),
            r.height(),
            if connected { "●" } else { "○" },
            action(edit),
            highlighted,
        );
    } else if visible(size, r) {
        p.circle(parent, center, diameter * 0.4, BG, EDGE, 1.);
    }
}

fn card(p: &mut Painter, parent: Entity, e: &Editor, s: &State, size: Vec2, node: &GraphNode) {
    let state = &s.design;
    let r = graph::node_rect(state, node);
    if !visible(size, r) {
        return;
    }
    let selected = state.selected == Some(node.id);
    let scale = state.zoom;
    let head = (32. * scale).max(13.).min(r.height());
    let panel = p.panel(parent, r, CARD_BG, true);
    p.block(
        panel,
        1.,
        1.,
        r.width() - 2.,
        head - 1.,
        if selected { CARD_SELECTED } else { CARD_HEAD },
    );
    if selected {
        p.outline(
            parent,
            &[
                r.min,
                Vec2::new(r.max.x, r.min.y),
                r.max,
                Vec2::new(r.min.x, r.max.y),
            ],
            true,
            1.6,
            LIGHT,
        );
    }
    let font = (14. * scale).clamp(10., 16.);
    let title = format!("№{} · {}", node.id, graph::node_label(&node.kind));
    let max_chars = ((r.width() - 14.) / (font * 0.65)).max(3.) as usize;
    p.text(
        panel,
        7.,
        (head - font * 1.3).max(2.) * 0.5,
        r.width() - 14.,
        (head - 3.).max(15.),
        fitted(&title, max_chars),
        font,
        LIGHT,
    );
    let inputs = node.kind.inputs();
    let diameter = (19. * scale).clamp(18., 25.);
    let port_font = (12. * scale).clamp(9., 13.);
    let port_labels = r.width() >= 105. && scale >= 0.58;
    // Inset port captions so left and right labels never meet. At very small
    // zoom the inspector still exposes every port's full type and action.
    let caption_width = (r.width() * 0.49 - diameter * 0.65 - 5.).max(18.);
    let caption_chars = (caption_width / (port_font * 0.64)).max(2.) as usize;
    let covered = |center: Vec2| {
        e.doc
            .model
            .design_graph()
            .nodes
            .iter()
            .skip_while(|other| other.id != node.id)
            .skip(1)
            .any(|other| graph::node_rect(state, other).contains(center))
    };
    for (slot, port) in inputs.iter().copied().enumerate() {
        let center = graph::input_pos(state, node, slot);
        let connected = node.inputs.get(slot).copied().flatten().is_some();
        let pending_compatible = state.pending.is_some_and(|id| {
            e.doc
                .model
                .design_graph()
                .nodes
                .iter()
                .any(|source| source.id == id && source.kind.output() == port)
        });
        if port_labels {
            p.text(
                panel,
                diameter * 0.5 + 3.,
                center.y - r.min.y - port_font * 0.65,
                caption_width,
                port_font * 1.6,
                fitted(graph::input_label(&node.kind, slot, port), caption_chars),
                port_font,
                if pending_compatible { LIGHT } else { MUTE },
            );
        }
        if !covered(center) {
            socket(
                p,
                parent,
                size,
                center,
                diameter,
                connected,
                pending_compatible,
                Edit::Input(node.id, slot),
            );
        }
    }
    let output = graph::output_pos(state, node);
    let output_type = node.kind.output();
    let has_outgoing = e
        .doc
        .model
        .design_graph()
        .nodes
        .iter()
        .any(|other| other.inputs.contains(&Some(node.id)));
    if port_labels {
        p.text(
            panel,
            r.width() - caption_width - diameter * 0.5 - 3.,
            output.y - r.min.y - port_font * 0.65,
            caption_width,
            port_font * 1.6,
            fitted(graph::port_label(output_type), caption_chars),
            port_font,
            LIGHT,
        );
    }
    if !covered(output) {
        socket(
            p,
            parent,
            size,
            output,
            diameter,
            has_outgoing || is_result(output_type),
            state.pending == Some(node.id) || state.output == Some(node.id),
            Edit::Output(node.id),
        );
    }
    // Source and numeric values are summaries only. The real parameter
    // editor is on the right; cards remain draggable by their whole body.
    let summary = choice_text(&e.doc.model, &node.kind).or_else(|| {
        graph::node_params(&node.kind).first().and_then(|param| {
            graph::param_value(&node.kind, *param)
                .map(|value| format!("{}: {}", graph::param_label(*param), value))
        })
    });
    let summary_font = (11. * scale).clamp(9., 13.);
    if let Some(summary) = summary
        && port_labels
        && r.height() - head > summary_font * 3.
    {
        let y = r.height() - summary_font * 1.65 - 4.;
        // Ensure summary doesn't occupy the last port row even at small zoom.
        let last_port_y = inputs.len().checked_sub(1).map_or(output.y, |last| {
            graph::input_pos(state, node, last).y.max(output.y)
        }) - r.min.y;
        if y > last_port_y + diameter * 0.5 + 1. {
            p.text(
                panel,
                7.,
                y,
                r.width() - 14.,
                summary_font * 1.55,
                fitted(
                    &summary,
                    ((r.width() - 14.) / (summary_font * 0.66)).max(3.) as usize,
                ),
                summary_font,
                MUTE,
            );
        }
    }
}

pub(super) fn draw_graph(p: &mut Painter, parent: Entity, e: &Editor, s: &State, size: Vec2) {
    let g = e.doc.model.design_graph();
    let state = &s.design;
    p.grid(parent, size, state.pan, 40. * state.zoom);
    for target in &g.nodes {
        for (slot, source) in target.inputs.iter().enumerate() {
            let Some(source) = source.and_then(|id| g.nodes.iter().find(|node| node.id == id))
            else {
                continue;
            };
            let active = state.selected == Some(target.id) || state.selected == Some(source.id);
            p.wire(
                parent,
                graph::output_pos(state, source),
                graph::input_pos(state, target, slot),
                if active { 2.4 } else { 1.5 },
                if active { LIGHT } else { EDGE },
            );
        }
    }
    for node in &g.nodes {
        card(p, parent, e, s, size, node);
    }
    if g.nodes.is_empty() {
        let w = (size.x - 40.).min(420.);
        let pos = Vec2::new((size.x - w) * 0.5, (size.y * 0.36 - 65.).max(25.));
        let panel = p.panel(parent, bounds(pos.x, pos.y, w, 190.), PANEL, true);
        p.text(panel, 18., 16., w - 36., 26., "Пустой граф", 22., LIGHT);
        p.text(
            panel, 18., 50., w - 36., 86.,
            "Добавьте узлы контура, поля и каталога. Соедините выход одного узла со входом следующего, затем проверьте результат перед применением.",
            15., MUTE,
        );
        p.button(
            panel,
            18.,
            142.,
            w - 36.,
            34.,
            "+ Добавить узел",
            action(Edit::AddPalette(true)),
            true,
        );
    }
    // Keep the non-interactive status in a corner so it cannot hide a socket's
    // click target. Edges and cards always use the same pan/zoom coordinates.
    let caption = format!(
        "УЗЛЫ: {}  ·  {}%",
        g.nodes.len(),
        (state.zoom * 100.).round() as i32
    );
    p.text(parent, 10., size.y - 25., 180., 20., caption, 12., MUTE);
    if let Some(source) = state
        .pending
        .and_then(|id| g.nodes.iter().find(|node| node.id == id))
    {
        p.text(
            parent,
            192.,
            size.y - 25.,
            (size.x - 202.).max(1.),
            20.,
            format!(
                "Выход №{} · {} → выберите вход",
                source.id,
                graph::port_label(source.kind.output())
            ),
            12.,
            LIGHT,
        );
    }
}

fn btn(p: &mut Painter, parent: Entity, w: f32, y: f32, title: &str, edit: Edit, on: bool) {
    p.button(parent, 14., y, w - 28., 30., title, action(edit), on);
}

fn pair(p: &mut Painter, parent: Entity, w: f32, y: f32, a: (&str, Edit), b: (&str, Edit)) {
    let half = (w - 34.) * 0.5;
    p.button(parent, 14., y, half, 30., a.0, action(a.1), false);
    p.button(parent, 20. + half, y, half, 30., b.0, action(b.1), false);
}

#[allow(clippy::too_many_arguments)]
fn page_navigation(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    start: usize,
    count: usize,
    page: usize,
    locks: bool,
) {
    let title = format!("{}–{} / {}", start + 1, (start + page).min(count), count);
    p.text(parent, 14. + 44., y + 6., w - 116., 24., title, 12., MUTE);
    if start > 0 {
        p.button(
            parent,
            14.,
            y,
            38.,
            29.,
            "‹",
            action(if locks {
                Edit::LockStep(-(page as i32))
            } else {
                Edit::ListStep(-(page as i32))
            }),
            false,
        );
    }
    if start + page < count {
        p.button(
            parent,
            w - 52.,
            y,
            38.,
            29.,
            "›",
            action(if locks {
                Edit::LockStep(page as i32)
            } else {
                Edit::ListStep(page as i32)
            }),
            false,
        );
    }
}

fn selected_node_panel(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    h: f32,
    node: &GraphNode,
) {
    let m = &e.doc.model;
    let g = m.design_graph();
    p.text(
        parent,
        14.,
        119.,
        w - 28.,
        24.,
        format!("{} · №{}", graph::node_label(&node.kind), node.id),
        17.,
        LIGHT,
    );
    p.text(
        parent,
        14.,
        144.,
        w - 28.,
        18.,
        format!("Выход: {}", graph::port_label(node.kind.output())),
        12.,
        MUTE,
    );
    let mut y = 168.;
    let inputs = node.kind.inputs();
    for (slot, port) in inputs.iter().copied().enumerate() {
        let source = node.inputs.get(slot).copied().flatten();
        let role = graph::input_label(&node.kind, slot, port);
        let title = match source {
            Some(id) => format!("{role} ← №{id}"),
            None if node.kind.input_optional(slot) => format!("{role} · не задан"),
            None => format!("{role} ← не связан"),
        };
        p.button(
            parent,
            14.,
            y,
            w - if source.is_some() { 65. } else { 28. },
            28.,
            &title,
            action(Edit::Input(node.id, slot)),
            s.design.pending.is_some(),
        );
        if source.is_some() {
            p.button(
                parent,
                w - 46.,
                y,
                32.,
                28.,
                "×",
                action(Edit::Disconnect(node.id, slot)),
                false,
            );
        }
        y += 33.;
    }
    if let Some(choice) = graph::node_choice(&node.kind) {
        let title = choice_text(m, &node.kind).unwrap_or_else(|| "Не выбрано".into());
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            17.,
            choice_label(choice),
            12.,
            MUTE,
        );
        y += 18.;
        btn(
            p,
            parent,
            w,
            y,
            &fitted(&title, 34),
            Edit::Pick(choice),
            false,
        );
        y += 35.;
    }
    if let GraphNodeKind::FlowField { options } = &node.kind {
        btn(
            p,
            parent,
            w,
            y,
            &format!("{}  ›", graph::flow_label(options.preset)),
            Edit::PatternGallery(true),
            false,
        );
        y += 34.;
        let params = graph::node_params(&node.kind);
        let half = (w - 34.) * 0.5;
        for (i, param) in params.iter().copied().enumerate() {
            let name = match param {
                graph::Param::Seed => "Зерно",
                graph::Param::Spacing => "Шаг, м",
                graph::Param::Width => "Ширина, м",
                graph::Param::Curvature => "Кривизна",
                graph::Param::Attraction => "Притяжение",
                graph::Param::DensityGradient => "Градиент",
                graph::Param::BranchProbability => "Ветвление",
                graph::Param::Elongation => "Вытянутость",
                graph::Param::IslandFullness => "Полнота островов",
                _ => graph::param_label(param),
            };
            if let Some(value) = graph::param_value(&node.kind, param) {
                p.button(
                    parent,
                    14. + (i % 2) as f32 * (half + 6.),
                    y + (i / 2) as f32 * 30.,
                    half,
                    27.,
                    &fitted(&format!("{name}: {value}"), 19),
                    action(Edit::Parameter(param)),
                    false,
                );
            }
        }
        y += params.len().div_ceil(2) as f32 * 30.;
        p.button(
            parent,
            14.,
            y,
            half,
            30.,
            "Новый вариант",
            action(Edit::FlowVariant),
            false,
        );
        p.button(
            parent,
            20. + half,
            y,
            half,
            30.,
            "Общий просмотр",
            action(Edit::Preview),
            true,
        );
        y += 34.;
        pair(
            p,
            parent,
            w,
            y,
            ("Дублировать", Edit::Duplicate),
            ("Удалить", Edit::Delete),
        );
        p.text(parent,14.,y+39.,w-28.,56.,"Свяжите выход с узлами «Дорожки потока» и «Острова потока». Одна форма, два результата. Новый вариант меняет только зерно.",12.,MUTE);
        return;
    }
    if let Some(title) = graph::pattern_label(&node.kind) {
        btn(
            p,
            parent,
            w,
            y,
            &format!("Узор: {title} ›"),
            Edit::PatternGallery(true),
            false,
        );
        y += 35.;
        if let GraphNodeKind::PathPattern { safe_boundary, .. } = &node.kind {
            btn(
                p,
                parent,
                w,
                y,
                if *safe_boundary {
                    "Отступ осей: на ширину ✓"
                } else {
                    "Отступ осей: нет"
                },
                Edit::BoundarySetback(!*safe_boundary),
                *safe_boundary,
            );
            y += 35.;
        }
        let params = graph::node_params(&node.kind);
        let half = (w - 34.) * 0.5;
        for (i, param) in params.iter().copied().enumerate() {
            if let Some(value) = graph::param_value(&node.kind, param) {
                let name = match param {
                    graph::Param::Seed => "Зерно",
                    graph::Param::Jitter => "Разброс",
                    graph::Param::Resolution => "Сетка",
                    _ => graph::param_label_for(&node.kind, param),
                };
                p.button(
                    parent,
                    14. + (i % 2) as f32 * (half + 6.),
                    y + (i / 2) as f32 * 34.,
                    half,
                    30.,
                    &fitted(&format!("{name}: {value}"), 19),
                    action(Edit::Parameter(param)),
                    false,
                );
            }
        }
        y += params.len().div_ceil(2) as f32 * 34.;
    } else {
        for param in graph::node_params(&node.kind) {
            if let Some(value) = graph::param_value(&node.kind, param) {
                let label = format!("{}: {}", graph::param_label(param), value);
                btn(
                    p,
                    parent,
                    w,
                    y,
                    &fitted(&label, 36),
                    Edit::Parameter(param),
                    false,
                );
                y += 35.;
            }
        }
    }
    if matches!(
        node.kind,
        GraphNodeKind::FlowPaths | GraphNodeKind::FlowZones
    ) {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            47.,
            if matches!(node.kind, GraphNodeKind::FlowPaths) {
                "Дорожки из общего биопотока. Исходная направляющая сохраняется."
            } else {
                "Острова из того же биопотока. Зоны не перекрывают дорожки и запреты."
            },
            12.,
            MUTE,
        );
        y += 49.;
    }
    pair(
        p,
        parent,
        w,
        y + 2.,
        ("Дублировать", Edit::Duplicate),
        ("Удалить", Edit::Delete),
    );
    y += 38.;
    if !is_result(node.kind.output()) {
        p.text(
            parent,
            14.,
            y + 5.,
            w - 28.,
            54.,
            "Чтобы связать узлы, нажмите выход справа, затем совместимый вход слева.",
            12.,
            MUTE,
        );
        return;
    }
    btn(
        p,
        parent,
        w,
        y,
        "Рассчитать предпросмотр",
        Edit::Preview,
        true,
    );
    y += 36.;
    let active = g
        .generated
        .iter()
        .filter(|record| record.active && record.key.output == node.id)
        .collect::<Vec<_>>();
    if active.is_empty() {
        p.text(
            parent,
            14.,
            y + 4.,
            w - 28.,
            55.,
            "Результат ещё не применён. Предпросмотр не изменяет проект.",
            12.,
            MUTE,
        );
        return;
    }
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        19.,
        format!("{} объектов · отвязать = оставить", active.len()),
        12.,
        MUTE,
    );
    y += 22.;
    // Direct access for the selected actual object, including a concept proxy.
    let scene_id = s.choice_record(e.doc.active);
    if h - y >= 158.
        && let Some(record) = active.iter().find(|record| {
            scene_id == Some(record.object_id)
                || (scene_id.is_some() && scene_id == record.concept_id)
        })
    {
        pair(
            p,
            parent,
            w,
            y,
            (
                if record.locked {
                    "Снять защиту выбранного"
                } else {
                    "Защитить выбранный"
                },
                Edit::Lock(record.object_id, !record.locked),
            ),
            ("Отвязать выбранный", Edit::Detach(record.object_id)),
        );
        y += 35.;
    }
    // At minimum window height this leaves at least two rows. Use paging for
    // larger generated groups rather than spawning one button per instance.
    let page = 3;
    let start = s.design.lock_start.min(active.len().saturating_sub(page));
    for (i, record) in active.iter().skip(start).take(page).enumerate() {
        let title = format!(
            "№{} · {}",
            record.object_id,
            if record.locked {
                "защищён"
            } else if record.protected(m) {
                "ручные правки"
            } else if record.has_dependents(m) {
                "связанный источник"
            } else {
                "защитить"
            }
        );
        let row_y = y + i as f32 * 32.;
        p.button(
            parent,
            14.,
            row_y,
            w - 112.,
            30.,
            &title,
            action(Edit::Lock(record.object_id, !record.locked)),
            record.locked,
        );
        p.button(
            parent,
            w - 92.,
            row_y,
            78.,
            30.,
            "Отвязать",
            action(Edit::Detach(record.object_id)),
            false,
        );
    }
    if active.len() > page {
        page_navigation(
            p,
            parent,
            w,
            y + page as f32 * 32.,
            start,
            active.len(),
            page,
            true,
        );
    }
}

pub(super) fn inspector(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32, h: f32) {
    let model = &e.doc.model;
    let state = &s.design;
    let g = model.design_graph();
    p.text(parent, 14., 11., w - 102., 28., "Граф проекта", 20., LIGHT);
    p.button(
        parent,
        w - 82.,
        9.,
        68.,
        32.,
        "Закрыть",
        action(Edit::Toggle),
        false,
    );
    if let Some(edit) = &s.editing
        && let TextKind::GraphParam(id, param) = edit.kind
    {
        label(
            p,
            parent,
            w,
            53.,
            g.node(id).map_or(graph::param_label(param), |node| {
                graph::param_label_for(&node.kind, param)
            }),
        );
        let region = p.panel(parent, bounds(14., 82., w - 28., 85.), BG, true);
        p.text(
            region,
            8.,
            12.,
            w - 44.,
            63.,
            format!("{}|", edit.buffer),
            18.,
            LIGHT,
        );
        full(p, parent, w, 180., "Сохранить значение", Action::ApplyText);
        full(p, parent, w, 222., "Отмена", Action::CancelText);
        p.text(parent, 14., 273., w - 28., 65., "Введите число. Изменение параметра сохраняется в графе; объекты не меняются без нового применения.", 13., MUTE);
        return;
    }
    let button_w = (w - 40.) / 3.;
    for (i, (name, edit, active)) in [
        ("Граф", Edit::Plan(false), !state.plan),
        ("План", Edit::Plan(true), state.plan),
        ("Вписать", Edit::Fit, false),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            parent,
            14. + i as f32 * (button_w + 6.),
            45.,
            button_w,
            30.,
            name,
            action(edit),
            active,
        );
    }
    // Dedicated review mode separates evaluation from application, with no
    // automatic commit and no apply button for a stale preview.
    if let Some(preview) = &state.preview {
        if preview.revision != model.revision() {
            p.text(parent,14.,87.,w-28.,74.,"Предпросмотр устарел. Проект или граф изменён; повторите расчёт перед применением.",14.,LIGHT);
            btn(
                p,
                parent,
                w,
                174.,
                "Сбросить предпросмотр",
                Edit::ClearPreview,
                false,
            );
            return;
        }
        p.text(parent, 14., 88., w - 28., 27., "Предпросмотр", 19., LIGHT);
        label(
            p,
            parent,
            w,
            116.,
            format!("Выход №{} · версия {}", preview.output, preview.revision),
        );
        label(
            p,
            parent,
            w,
            137.,
            match preview.terrain {
                GraphTerrain::Site => "На поверхности участка",
                GraphTerrain::FlatDatum => "Плоская отметка · без рельефа",
            },
        );
        if model
            .design_graph()
            .node(preview.output)
            .is_some_and(|n| n.kind.output() == GraphPort::FlowField)
        {
            p.text(
                parent,
                14.,
                164.,
                w - 28.,
                30.,
                format!(
                    "Дорожки: {} · {:.1} м",
                    preview.paths.len(),
                    preview.paths.iter().map(|v| v.length_m).sum::<f64>()
                ),
                15.,
                LIGHT,
            );
            p.text(
                parent,
                14.,
                200.,
                w - 28.,
                30.,
                format!(
                    "Острова: {} · {:.1} м²",
                    preview.zones.len(),
                    preview.zones.iter().map(|v| v.area_m2).sum::<f64>()
                ),
                15.,
                LIGHT,
            );
            p.block(parent, 14., 239., w - 28., 1., EDGE);
            p.text(parent,14.,252.,w-28.,88.,"Общий результат предназначен для выбора композиции. Он не меняет проект. Дорожки и острова применяются отдельно через подключённые выходы.",13.,MUTE);
            btn(
                p,
                parent,
                w,
                350.,
                "Вернуться к параметрам",
                Edit::ClearPreview,
                false,
            );
            return;
        }
        let summary = preview_summary(model, preview);
        p.text(parent, 14., 164., w - 28., 26., summary, 15., LIGHT);
        p.block(parent, 14., 197., w - 28., 1., EDGE);
        let diff = &preview.diff;
        for (i, (name, value)) in [
            ("Добавить", diff.added),
            ("Обновить", diff.updated),
            ("Удалить", diff.removed),
            ("Без изменений", diff.retained),
            ("Защищено / ручные правки", diff.protected),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 206. + i as f32 * 24.;
            p.text(parent, 14., y, w - 72., 24., name, 13., MUTE);
            p.text(parent, w - 58., y, 44., 24., value.to_string(), 14., LIGHT);
        }
        p.block(parent, 14., 330., w - 28., 1., EDGE);
        p.text(
            parent,
            14.,
            341.,
            w - 28.,
            48.,
            "Применение меняет только объекты этого выхода. Защищённые объекты остаются.",
            12.,
            MUTE,
        );
        if diff.added + diff.updated + diff.removed > 0 {
            btn(p, parent, w, 396., "Применить к проекту", Edit::Apply, true);
        } else {
            p.text(
                parent,
                14.,
                402.,
                w - 28.,
                23.,
                "Нет изменений для применения",
                13.,
                LIGHT,
            );
        }
        btn(
            p,
            parent,
            w,
            432.,
            "Сбросить предпросмотр",
            Edit::ClearPreview,
            false,
        );
        return;
    }
    if state.pattern_gallery {
        let selected = state.selected.and_then(|id| g.node(id));
        p.text(
            parent,
            14.,
            88.,
            w - 28.,
            27.,
            if selected.is_some_and(|n| matches!(n.kind, GraphNodeKind::FlowField { .. })) {
                "Органические формы"
            } else {
                "Библиотека узоров"
            },
            20.,
            LIGHT,
        );
        btn(
            p,
            parent,
            w,
            121.,
            "‹ Назад к параметрам",
            Edit::PatternGallery(false),
            false,
        );
        let half = (w - 34.) * 0.5;
        if let Some(node) = selected {
            match &node.kind {
                GraphNodeKind::ZonePattern { pattern, .. } => {
                    p.text(
                        parent,
                        14.,
                        159.,
                        w - 28.,
                        44.,
                        "ЗАМКНУТЫЕ ЗОНЫ · реальное деление исходного контура",
                        13.,
                        MUTE,
                    );
                    for (i, kind) in graph::ZONE_PATTERNS.into_iter().enumerate() {
                        p.button(
                            parent,
                            14. + (i % 2) as f32 * (half + 6.),
                            211. + (i / 2) as f32 * 38.,
                            half,
                            32.,
                            graph::zone_label(kind),
                            action(Edit::ZoneAlgorithm(kind)),
                            kind == *pattern,
                        );
                    }
                    p.text(parent,14.,342.,w-28.,80.,"Каждая часть — отдельная зона. Её можно выбрать как контур посадки или покрытия, редактировать и связать с каталогом.",13.,MUTE);
                }
                GraphNodeKind::PathPattern { pattern, .. } => {
                    p.text(
                        parent,
                        14.,
                        159.,
                        w - 28.,
                        44.,
                        "СЕТИ ДОРОЖЕК · оси, обрезанные исходной границей",
                        13.,
                        MUTE,
                    );
                    for (i, kind) in graph::PATH_PATTERNS.into_iter().enumerate() {
                        p.button(
                            parent,
                            14. + (i % 2) as f32 * (half + 6.),
                            211. + (i / 2) as f32 * 38.,
                            half,
                            32.,
                            graph::path_label(kind),
                            action(Edit::PathAlgorithm(kind)),
                            kind == *pattern,
                        );
                    }
                    p.text(parent,14.,407.,w-28.,58.,"Геометрия осей и ширина сохраняются как объекты. Открытая линия не превращается в фиктивную зону.",12.,MUTE);
                }
                GraphNodeKind::FlowField { options } => {
                    for (i, preset) in graph::FLOW_PRESETS.into_iter().enumerate() {
                        let y = 161. + i as f32 * 88.;
                        btn(
                            p,
                            parent,
                            w,
                            y,
                            graph::flow_label(preset),
                            Edit::FlowPreset(preset),
                            preset == options.preset,
                        );
                        p.text(
                            parent,
                            14.,
                            y + 35.,
                            w - 28.,
                            49.,
                            graph::flow_description(preset),
                            12.,
                            MUTE,
                        );
                    }
                    p.text(
                        parent,
                        14.,
                        430.,
                        w - 28.,
                        45.,
                        "Выбор сценария сохраняет остальные параметры и зерно.",
                        12.,
                        MUTE,
                    );
                }
                _ => {}
            }
        }
        return;
    }
    if let Some(choice) = state.picker {
        p.text(
            parent,
            14.,
            88.,
            w - 28.,
            26.,
            choice_label(choice),
            18.,
            LIGHT,
        );
        btn(
            p,
            parent,
            w,
            121.,
            "‹ Назад к узлу",
            Edit::BackChoice,
            false,
        );
        let entries = graph::choice_entries(model, choice);
        let page = 4;
        let start = state.list_start.min(entries.len().saturating_sub(page));
        if entries.is_empty() {
            p.text(parent,14.,161.,w-28.,100.,"Подходящих объектов или карточек в проекте пока нет. Создайте их в рабочем пространстве или каталоге, затем вернитесь к графу.",14.,MUTE);
        } else {
            let chosen = state
                .selected
                .and_then(|id| g.nodes.iter().find(|node| node.id == id))
                .and_then(|node| graph::choice_value(&node.kind));
            for (i, (id, title)) in entries.iter().skip(start).take(page).enumerate() {
                btn(
                    p,
                    parent,
                    w,
                    161. + i as f32 * 38.,
                    &fitted(title, 36),
                    Edit::Choose(*id),
                    chosen == Some(*id),
                );
            }
            if entries.len() > page {
                page_navigation(p, parent, w, 320., start, entries.len(), page, false);
            }
            p.text(parent,14.,363.,w-28.,50.,"Граф хранит ссылку на объект проекта. Пересчёт использует его текущую геометрию или карточку.",12.,MUTE);
        }
        return;
    }
    btn(
        p,
        parent,
        w,
        82.,
        if state.adding {
            "− Закрыть список узлов"
        } else {
            "+ Добавить узел"
        },
        Edit::AddPalette(!state.adding),
        state.adding,
    );
    if state.adding {
        p.text(
            parent,
            14.,
            124.,
            w - 28.,
            22.,
            "ВЫБЕРИТЕ ТИП УЗЛА",
            12.,
            MUTE,
        );
        let half = (w - 34.) * 0.5;
        for (i, kind) in NodeType::ALL.into_iter().enumerate() {
            p.button(
                parent,
                14. + (i % 2) as f32 * (half + 6.),
                151. + (i / 2) as f32 * 33.,
                half,
                29.,
                kind.label(),
                action(Edit::Add(kind)),
                false,
            );
        }
        p.text(parent,14.,420.,w-28.,68.,"Биопоток: контур + ось (запрет по желанию) → биопоток → дорожки / острова. Посадки используют отдельное поле и каталог.",12.,MUTE);
        return;
    }
    if let Some(node) = state
        .selected
        .and_then(|id| g.nodes.iter().find(|node| node.id == id))
    {
        selected_node_panel(p, parent, e, s, w, h, node);
    } else {
        p.text(parent, 14., 126., w - 28., 25., "Выберите узел", 18., LIGHT);
        p.text(parent,14.,157.,w-28.,105.,"Перетащите карточку, чтобы переместить узел. Соединение: сначала выход справа, затем вход слева. Колесо — масштаб, средняя кнопка — перемещение вида.",14.,MUTE);
        let outputs = g
            .nodes
            .iter()
            .filter(|node| graph::is_previewable(node.kind.output()))
            .collect::<Vec<_>>();
        if !outputs.is_empty() {
            label(
                p,
                parent,
                w,
                278.,
                format!("Выходы графа: {}", outputs.len()),
            );
            for (i, node) in outputs.iter().take(4).enumerate() {
                btn(
                    p,
                    parent,
                    w,
                    303. + i as f32 * 34.,
                    &format!("{} · №{}", graph::node_label(&node.kind), node.id),
                    Edit::Select(node.id),
                    false,
                );
            }
        }
    }
}

fn preview_summary(model: &Project, preview: &GraphPreview) -> String {
    match model
        .design_graph()
        .node(preview.output)
        .map(|n| n.kind.output())
    {
        Some(GraphPort::FlowField) => format!(
            "{} дорожек · {} островов",
            preview.paths.len(),
            preview.zones.len()
        ),
        Some(GraphPort::Zones) => format!(
            "Зоны: {} · {:.2} м²",
            preview.zones.len(),
            preview.zones.iter().map(|z| z.area_m2).sum::<f64>()
        ),
        Some(GraphPort::Paths) => format!(
            "Дорожки: {} · {:.1} м",
            preview.paths.len(),
            preview.paths.iter().map(|v| v.length_m).sum::<f64>()
        ),
        _ => {
            if let Some(paving) = &preview.paving {
                format!(
                    "Покрытие: {:.2} м² · {:.3} м³",
                    paving.area_m2, paving.volume_m3
                )
            } else {
                format!("Точки посадки: {}", preview.plants.len())
            }
        }
    }
}

/// Draw only revision-pinned, exact evaluation results. Markers show planting
/// coordinates, not canopy footprints, and no real Artifact is drawn here.
pub(super) fn draw_preview(p: &mut Painter, parent: Entity, e: &Editor, s: &State, size: Vec2) {
    let Some(preview) = &s.design.preview else {
        return;
    };
    let model = &e.doc.model;
    if preview.revision != model.revision() {
        return;
    }
    let organic = model.design_graph().node(preview.output).is_some_and(|n| {
        matches!(
            n.kind,
            GraphNodeKind::FlowField { .. } | GraphNodeKind::FlowPaths | GraphNodeKind::FlowZones
        )
    });
    draw_result(
        p,
        parent,
        e,
        s,
        size,
        preview,
        organic,
        preview_summary(model, preview),
    );
}
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_result(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    size: Vec2,
    preview: &GraphPreview,
    organic: bool,
    summary: String,
) {
    let model = &e.doc.model;
    if preview.revision != model.revision() {
        return;
    }
    let local = |point| s.local_position(model, e.doc.active, point);
    if let Some(paving) = &preview.paving {
        let points = paving
            .vertices
            .iter()
            .map(|&point| local(point))
            .collect::<Vec<_>>();
        p.fill_polygon(parent, &points, size, Color::srgba(1., 1., 1., 0.12));
        p.outline(parent, &points, true, 2.4, LIGHT);
    }
    for (i, zone) in preview.zones.iter().enumerate() {
        let points = zone
            .vertices
            .iter()
            .map(|&pt| local(pt))
            .collect::<Vec<_>>();
        p.fill_polygon(
            parent,
            &points,
            size,
            if organic {
                if i % 2 == 0 {
                    Color::srgb(0.33, 0.47, 0.29)
                } else {
                    Color::srgb(0.38, 0.51, 0.32)
                }
            } else {
                Color::srgba(1., 1., 1., if i % 2 == 0 { 0.10 } else { 0.18 })
            },
        );
        p.outline(
            parent,
            &points,
            true,
            1.5,
            if organic {
                Color::srgb(0.60, 0.74, 0.48)
            } else {
                LIGHT
            },
        );
    }
    for path in &preview.paths {
        let points = path.points.iter().map(|&pt| local(pt)).collect::<Vec<_>>();
        let zoom = s.view(e.doc.active).zoom;
        let width = (path.width_m as f32 * zoom).clamp(1., 90.);
        if organic {
            // Opaque equal-colour joints avoid the segmented translucent stripe
            // artifacts of stacked line rectangles. This is a visual width
            // guide; core geometry checks actual native miter-buffer triangles.
            let lane = Color::srgb(0.47, 0.59, 0.63);
            p.outline(parent, &points, false, width, lane);
            if points.len() <= 2048 {
                for &point in &points {
                    p.circle(parent, point, width * 0.5, lane, lane, 0.);
                }
            }
        } else {
            p.outline(
                parent,
                &points,
                false,
                width,
                Color::srgba(1., 1., 1., 0.17),
            );
        }
        p.outline(
            parent,
            &points,
            false,
            1.5,
            if organic {
                Color::srgb(0.72, 0.84, 0.88)
            } else {
                LIGHT
            },
        );
    }
    for plant in &preview.plants {
        let xy = local(plant.at);
        if xy.x >= -8. && xy.y >= -8. && xy.x <= size.x + 8. && xy.y <= size.y + 8. {
            p.circle(parent, xy, 5., BG, LIGHT, 1.5);
        }
    }
    let w = size.x.min(300.) - 20.;
    let badge = p.panel(parent, bounds(10., 10., w, 51.), BG, true);
    p.text(
        badge,
        10.,
        7.,
        w - 20.,
        19.,
        "ПРЕДПРОСМОТР · не объекты",
        13.,
        LIGHT,
    );
    p.text(badge, 10., 26., w - 20., 18., summary, 12., MUTE);
}
