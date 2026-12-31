//! The native CAD toolbar, precision command field and shared selection inspector.
use super::*;

pub(super) const TOP: f32 = 82.;
pub(super) const BOTTOM: f32 = 118.;
const DARK: Color = Color::BLACK;
const TILE: Color = Color::BLACK;
const ACTIVE: Color = Color::WHITE;
const OUTLINE: Color = Color::srgb(0.42, 0.42, 0.42);
const LIGHT: Color = Color::WHITE;
const MUTE: Color = Color::WHITE;
const AMBER: Color = Color::WHITE;

#[derive(Component, Clone, Copy)]
pub(super) enum Action {
    Tool(Tool),
    End,
    Mid,
    Edge,
    Grid,
    Ortho,
    Focus,
    Finish,
    Fit,
    Save,
    Open,
    Undo,
    Redo,
}
#[derive(Component, Clone, Copy)]
pub(super) enum Label {
    Entry,
    Inspector,
    Status,
    Mode,
}
#[derive(Component)]
pub(super) struct Marker;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(x),
        top: px(y),
        width: px(w),
        height: px(h),
        ..default()
    }
}
#[allow(clippy::too_many_arguments)]
fn text(
    cmd: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    node: Node,
    label: &str,
    size: f32,
    color: Color,
    kind: Option<Label>,
) {
    let mut e = cmd.spawn((
        ChildOf(parent),
        node,
        Text::new(label),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    ));
    if let Some(kind) = kind {
        e.insert(kind);
    }
}
#[allow(clippy::too_many_arguments)]
fn button(
    cmd: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    x: f32,
    y: f32,
    w: f32,
    name: &str,
    action: Action,
) -> Entity {
    let e = cmd
        .spawn((
            ChildOf(parent),
            Node {
                border_radius: BorderRadius::all(px(4.)),
                border: UiRect::all(px(1.5)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..rect(x, y, w, 32.)
            },
            BackgroundColor(TILE),
            BorderColor::all(OUTLINE),
            action,
        ))
        .id();
    cmd.spawn((
        ChildOf(e),
        Text::new(name),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(12.),
            ..default()
        },
        TextColor(LIGHT),
    ));
    e
}
pub(super) fn setup(cmd: &mut Commands, font: &Handle<Font>) {
    let top = cmd
        .spawn((
            Node {
                width: percent(100),
                height: px(TOP),
                position_type: PositionType::Absolute,
                top: px(0),
                ..default()
            },
            BackgroundColor(DARK),
        ))
        .id();
    text(
        cmd,
        top,
        font,
        rect(16., 8., 440., 24.),
        "landscapethat! / Концепция / САПР",
        18.,
        LIGHT,
        None,
    );
    text(
        cmd,
        top,
        font,
        Node {
            left: Val::Auto,
            right: px(20),
            ..rect(0., 10., 440., 20.)
        },
        "ПЛАН + 3D / ЕДИНЫЙ ПРОЕКТ / МЕТРЫ",
        13.,
        MUTE,
        None,
    );
    let mut x = 16.;
    for (name, w, action) in [
        ("1 Выбор", 68., Action::Tool(Tool::Select)),
        ("2 Точка", 66., Action::Tool(Tool::Point)),
        ("3 Линия", 68., Action::Tool(Tool::Polyline)),
        ("4 Дуга", 58., Action::Tool(Tool::Arc)),
        ("5 Контур", 76., Action::Tool(Tool::Polygon)),
        ("Всё F", 50., Action::Fit),
        ("Конец", 58., Action::End),
        ("Серед.", 65., Action::Mid),
        ("Край", 51., Action::Edge),
        ("Сетка", 58., Action::Grid),
        ("Орто", 52., Action::Ortho),
        ("Отмена", 66., Action::Undo),
        ("Повтор", 66., Action::Redo),
        ("Сохр.", 55., Action::Save),
        ("Открыть", 72., Action::Open),
    ] {
        button(cmd, top, font, x, 39., w, name, action);
        x += w + 3.;
    }
    let footer = cmd
        .spawn((
            Node {
                width: percent(100),
                height: px(BOTTOM),
                position_type: PositionType::Absolute,
                bottom: px(0),
                ..default()
            },
            BackgroundColor(DARK),
        ))
        .id();
    text(
        cmd,
        footer,
        font,
        rect(16., 8., 500., 22.),
        "ТОЧНЫЙ ВВОД / F2 или пробел",
        13.,
        MUTE,
        None,
    );
    text(
        cmd,
        footer,
        font,
        Node {
            left: Val::Auto,
            right: px(18),
            ..rect(0., 8., 590., 22.)
        },
        "X;Y / @dx;dy / @длина<угол / м или мм",
        13.,
        MUTE,
        None,
    );
    let entry = cmd
        .spawn((
            ChildOf(footer),
            Node {
                width: percent(66),
                padding: UiRect::all(px(7)),
                border_radius: BorderRadius::all(px(5.)),
                border: UiRect::all(px(1)),
                ..rect(16., 30., 0., 34.)
            },
            BackgroundColor(TILE),
            BorderColor::all(OUTLINE),
            Action::Focus,
        ))
        .id();
    text(
        cmd,
        entry,
        font,
        Node {
            width: percent(96),
            ..rect(10., 7., 0., 22.)
        },
        "> Щёлкните для точного ввода координат",
        15.,
        LIGHT,
        Some(Label::Entry),
    );
    let finish = button(
        cmd,
        footer,
        font,
        0.,
        31.,
        110.,
        "Готово Enter",
        Action::Finish,
    );
    cmd.entity(finish).insert(Node {
        left: Val::Auto,
        right: px(260.),
        border_radius: BorderRadius::all(px(4.)),
        border: UiRect::all(px(1.5)),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..rect(0., 31., 110., 32.)
    });
    text(
        cmd,
        footer,
        font,
        Node {
            left: Val::Auto,
            right: px(18),
            ..rect(0., 36., 220., 22.)
        },
        "",
        14.,
        AMBER,
        Some(Label::Mode),
    );
    text(
        cmd,
        footer,
        font,
        Node {
            width: percent(97),
            ..rect(16., 72., 0., 22.)
        },
        "",
        14.,
        LIGHT,
        Some(Label::Inspector),
    );
    text(
        cmd,
        footer,
        font,
        Node {
            width: percent(97),
            ..rect(16., 97., 0., 20.)
        },
        "",
        13.,
        MUTE,
        Some(Label::Status),
    );
    // Small viewport badges. They are overlays, not input targets.
    let badges = cmd
        .spawn(Node {
            width: percent(100),
            position_type: PositionType::Absolute,
            top: px(TOP + 9.),
            ..default()
        })
        .id();
    text(
        cmd,
        badges,
        font,
        rect(16., 0., 180., 22.),
        "СВЕРХУ / ПЛАН",
        14.,
        LIGHT,
        None,
    );
    text(
        cmd,
        badges,
        font,
        Node {
            left: percent(51),
            ..rect(0., 0., 180., 22.)
        },
        "ПЕРСПЕКТИВА / 3D",
        14.,
        LIGHT,
        None,
    );
}

pub(super) fn apply(action: Action, state: &mut CadState, path: &Path) {
    match action {
        Action::Tool(t) => state.set_tool(t),
        Action::End => state.snap_options.vertices = !state.snap_options.vertices,
        Action::Mid => state.snap_options.midpoints = !state.snap_options.midpoints,
        Action::Edge => state.snap_options.edges = !state.snap_options.edges,
        Action::Grid => state.snap_options.grid = !state.snap_options.grid,
        Action::Ortho => state.ortho = !state.ortho,
        Action::Focus => state.focused = true,
        Action::Finish => {
            if let Err(e) = state.submit_entry() {
                state.status = e;
            }
        }
        Action::Fit => state.fit_pending = true,
        Action::Save => state.save(path),
        Action::Open => state.open(path),
        Action::Undo => {
            state.grip = None;
            state.history(false)
        }
        Action::Redo => {
            state.grip = None;
            state.history(true)
        }
    }
}
fn active(a: Action, s: &CadState) -> bool {
    match a {
        Action::Tool(t) => s.tool == t,
        Action::End => s.snap_options.vertices,
        Action::Mid => s.snap_options.midpoints,
        Action::Edge => s.snap_options.edges,
        Action::Grid => s.snap_options.grid,
        Action::Ortho => s.ortho,
        Action::Focus => s.focused,
        _ => false,
    }
}
pub(super) fn update(
    state: Res<CadState>,
    mut buttons: Query<(&Action, &mut BorderColor)>,
    mut labels: Query<(&Label, &mut Text)>,
) {
    for (action, mut bg) in &mut buttons {
        let next = BorderColor::all(if active(*action, &state) {
            ACTIVE
        } else {
            OUTLINE
        });
        if *bg != next {
            *bg = next;
        }
    }
    let cursor = state
        .snap
        .map(|s| s.at)
        .or(state.cursor)
        .map(|p| format!("X {:.3}   Y {:.3}", p.x, p.y))
        .unwrap_or("X --    Y --".into());
    let snap = state.snap.map_or("--", |s| s.kind.label());
    let selected = state
        .selected
        .and_then(|id| state.model.get(id).map(|e| (id, e)));
    let stats = if let Some((id, e)) = selected {
        let shape = match &e.shape {
            Shape::Point { at } => format!("Точка ({:.3}; {:.3})", at.x, at.y),
            Shape::Polygon { vertices } => format!(
                "Полигон | {} вершин | {:.3} м²",
                vertices.len(),
                e.shape.area().unwrap_or_default()
            ),
            Shape::Polyline { vertices } => format!(
                "Ломаная | {} вершин | {:.3} м",
                vertices.len(),
                vertices
                    .windows(2)
                    .map(|p| p[0].distance(p[1]))
                    .sum::<f64>()
            ),
            Shape::Arc { radius, sweep, .. } => {
                format!("Дуга | R {:.3} м | {:.2}°", radius, sweep.to_degrees())
            }
        };
        format!("#{id}  {shape}")
    } else {
        "Нет выбора".into()
    };
    for (kind, mut t) in &mut labels {
        let next = match kind {
            Label::Entry => {
                if state.focused {
                    format!("> {}_", state.entry)
                } else if state.grip.is_some() {
                    "> F2 или щелчок для точного положения вершины".into()
                } else {
                    "> Щелчок или F2  |  X;Y / @dx;dy".into()
                }
            }
            Label::Mode => format!("{} | ПРИВЯЗКА {snap}", state.tool.label()),
            Label::Inspector => format!(
                "{stats} | {cursor} | {} фигур / {} связей",
                state.model.entities().count(),
                state.model.records().len()
            ),
            Label::Status => format!(
                "{} | версия {}{} | ПКМ: панорама/орбита | колесо: масштаб",
                state.status,
                state.model.revision(),
                if state.model.revision() != state.saved_revision {
                    " * НЕ СОХРАНЕНО"
                } else {
                    ""
                }
            ),
        };
        if t.0 != next {
            *t = Text::new(next);
        }
    }
}

pub(super) fn markers(
    mut commands: Commands,
    state: Res<CadState>,
    cameras: Query<(&View, &Camera, &GlobalTransform)>,
    old: Query<Entity, With<Marker>>,
    mut previous: Local<Vec<(Vec2, bool)>>,
) {
    let mut points = vec![];
    if let Some(id) = state.selected
        && let Some(e) = state.model.get(id)
    {
        for (i, p) in precision::grips(&e.shape).into_iter().enumerate() {
            points.push((p, state.grip == Some((id, i))));
        }
    }
    if let Some(s) = state.snap {
        points.push((s.at, true));
    }
    let mut projected = vec![];
    for (_, camera, global) in &cameras {
        let Some(rect) = camera.logical_viewport_rect() else {
            continue;
        };
        for (p, highlight) in &points {
            if let Some(v) = state.model.frame().to_render(*p, 0.)
                && let Ok(q) = camera.world_to_viewport(global, Vec3::from_array(v))
                && rect.contains(q)
            {
                projected.push((q, *highlight));
            }
        }
    }
    if *previous == projected {
        return;
    }
    *previous = projected.clone();
    for e in &old {
        commands.entity(e).despawn();
    }
    for (p, highlight) in projected {
        let size = if highlight { 12. } else { 9. };
        commands.spawn((
            Marker,
            Node {
                border: UiRect::all(px(1.5)),
                ..rect(p.x - size / 2., p.y - size / 2., size, size)
            },
            BackgroundColor(if highlight {
                Color::srgba(1., 1., 1., 0.52)
            } else {
                DARK
            }),
            BorderColor::all(if highlight { AMBER } else { LIGHT }),
            ZIndex(5),
        ));
    }
}
