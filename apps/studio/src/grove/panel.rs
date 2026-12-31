use super::*;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
#[derive(Resource)]
pub(super) struct View {
    yaw: f32,
    pitch: f32,
    distance: f32,
    mode: u8,
    hide: bool,
}
impl Default for View {
    fn default() -> Self {
        Self {
            yaw: 0.,
            pitch: -0.14,
            distance: 21.,
            mode: 0,
            hide: false,
        }
    }
}
#[derive(Component, Clone, Copy)]
pub(super) enum Action {
    Camera(u8),
    Preset(i32),
    Change(usize, i32),
    Shadow,
    Hide,
    Reset,
}
#[derive(Component)]
pub(super) struct Panel;
#[derive(Resource)]
pub(super) struct Face(Handle<Font>);
pub(super) fn setup(mut commands: Commands, mut fonts: ResMut<Assets<Font>>) {
    let font = [
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "C:/Windows/Fonts/segoeui.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok())
    .map(|b| fonts.add(Font::from_bytes(b)))
    .unwrap_or_default();
    commands.insert_resource(Face(font));
}
const DARK: Color = Color::srgb(0.119, 0.118, 0.126);
const ACTIVE: Color = Color::srgb(0.39, 0.104, 0.336);
const TILE: Color = Color::srgb(0.196, 0.191, 0.205);
fn rect(x: f32, y: f32, w: f32, h: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(x),
        top: px(y),
        width: px(w),
        height: px(h),
        border_radius: BorderRadius::all(px(5)),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    }
}
struct Canvas<'a, 'b, 'c> {
    cmd: &'a mut Commands<'b, 'c>,
    font: Handle<Font>,
    root: Entity,
}
impl Canvas<'_, '_, '_> {
    fn panel(&mut self, node: Node) {
        self.root = self
            .cmd
            .spawn((
                Panel,
                node,
                BackgroundColor(DARK),
                BoxShadow::new(Color::BLACK.with_alpha(0.28), px(0), px(7), px(1), px(16)),
            ))
            .id();
    }
    fn label(&mut self, x: f32, y: f32, msg: &str, size: f32, muted: bool) {
        self.cmd.spawn((
            ChildOf(self.root),
            Text::new(msg),
            TextFont {
                font: self.font.clone().into(),
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(if muted {
                Color::srgb(0.71, 0.69, 0.73)
            } else {
                Color::WHITE
            }),
            Node {
                position_type: PositionType::Absolute,
                left: px(x),
                top: px(y),
                ..default()
            },
        ));
    }
    fn button(&mut self, node: Node, text: &str, action: Action, on: bool) {
        let id = self
            .cmd
            .spawn((
                ChildOf(self.root),
                node,
                BackgroundColor(if on { ACTIVE } else { TILE }),
                action,
            ))
            .id();
        self.cmd.spawn((
            ChildOf(id),
            Text::new(text),
            TextFont {
                font: self.font.clone().into(),
                font_size: FontSize::Px(14.),
                ..default()
            },
            TextColor(Color::WHITE),
        ));
    }
    fn icon(&mut self, y: f32, rows: [u8; 5]) {
        for (i, bits) in rows.iter().enumerate() {
            for j in 0..5 {
                if bits & (1 << j) != 0 {
                    self.cmd.spawn((
                        ChildOf(self.root),
                        Node {
                            border_radius: default(),
                            ..rect(16. + j as f32 * 3., y + i as f32 * 3., 3., 3.)
                        },
                        BackgroundColor(Color::WHITE),
                    ));
                }
            }
        }
    }
}
pub(super) fn update(
    mut cmd: Commands,
    old: Query<Entity, With<Panel>>,
    face: Res<Face>,
    v: Res<View>,
    w: Res<Weather>,
    mut cam: Single<(&mut Transform, &mut Projection), With<Camera3d>>,
    mut prev: Local<Option<(u8, bool)>>,
) {
    let center = Vec3::Y * 6.;
    if v.is_changed() {
        let dir = Vec3::new(
            v.pitch.cos() * v.yaw.sin(),
            v.pitch.sin(),
            v.pitch.cos() * v.yaw.cos(),
        );
        *cam.0 = Transform::from_translation(center + dir * v.distance)
            .looking_at(center, if v.mode == 1 { Vec3::NEG_Z } else { Vec3::Y });
        *cam.1 = if v.mode == 0 {
            Projection::Perspective(default())
        } else {
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: v.distance * 0.8,
                },
                ..OrthographicProjection::default_3d()
            })
        };
    }
    if !w.is_changed() && *prev == Some((v.mode, v.hide)) {
        return;
    }
    *prev = Some((v.mode, v.hide));
    for id in &old {
        cmd.entity(id).despawn();
    }
    let mut ui = Canvas {
        cmd: &mut cmd,
        font: face.0.clone(),
        root: Entity::PLACEHOLDER,
    };
    ui.panel(Node {
        width: percent(100),
        border_radius: default(),
        ..rect(0., 0., 0., 46.)
    });
    ui.icon(15., [21, 14, 31, 14, 21]);
    ui.label(42., 12., "lndscpthat!", 16., false);
    for (i, s) in ["3D", "Сверху", "Аксо"].iter().enumerate() {
        ui.button(
            rect(162. + i as f32 * 80., 7., 74., 32.),
            s,
            Action::Camera(i as u8),
            v.mode == i as u8,
        );
    }
    ui.button(
        rect(412., 7., 88., 32.),
        "Вписать",
        Action::Camera(v.mode),
        false,
    );
    ui.button(
        rect(508., 7., 112., 32.),
        "Панели   Tab",
        Action::Hide,
        !v.hide,
    );
    if v.hide {
        return;
    }
    ui.panel(rect(16., 62., 209., 206.));
    ui.icon(16., [31, 0, 31, 0, 31]);
    ui.label(43., 12., "Инструменты", 17., false);
    ui.label(16., 53., "СОСТАВ СЦЕНЫ", 11., true);
    ui.icon(81., [4, 14, 31, 4, 31]);
    ui.label(43., 79., "Betula pendula", 15., false);
    ui.icon(113., [0, 4, 10, 17, 31]);
    ui.label(43., 111., "Поверхность", 15., false);
    ui.label(16., 150., "ПКМ   /   Вращение", 13., true);
    ui.label(16., 174., "Колесо   /   Масштаб", 13., true);
    ui.panel(Node {
        left: Val::Auto,
        right: px(16),
        ..rect(0., 62., 262., 432.)
    });
    ui.icon(16., [17, 14, 10, 14, 17]);
    ui.label(43., 12., "Свойства", 17., false);
    ui.label(15., 54., "НЕБО И ОСВЕЩЕНИЕ", 11., true);
    for (i, s) in ["Ясно", "Облака", "Пасмурно"].iter().enumerate() {
        let preset = [0, 4, 10][i];
        ui.button(
            rect(12. + i as f32 * 80., 78., 76., 31.),
            s,
            Action::Preset(preset),
            w.cover == preset,
        );
    }
    for (i, (s, val)) in [
        ("Время", format!("{:02}:00", w.hour)),
        ("Облака", format!("{}%", w.cover * 10)),
        ("Туман", format!("{}", w.fog)),
        ("HDRI", format!("{}%", w.ibl * 20)),
        ("Радиус AO", format!("{:.2} м", w.ao as f32 * 0.15)),
    ]
    .iter()
    .enumerate()
    {
        let y = 124. + i as f32 * 42.;
        ui.label(15., y + 6., s, 14., false);
        ui.label(137., y + 6., val, 14., false);
        ui.button(rect(98., y, 30., 30.), "−", Action::Change(i, -1), false);
        ui.button(rect(218., y, 30., 30.), "+", Action::Change(i, 1), false);
    }
    ui.button(
        rect(12., 341., 236., 32.),
        if w.shadow {
            "Тени включены"
        } else {
            "Тени выключены"
        },
        Action::Shadow,
        w.shadow,
    );
    ui.button(
        rect(12., 383., 236., 32.),
        "Сбросить освещение",
        Action::Reset,
        false,
    );
    ui.panel(Node {
        top: Val::Auto,
        bottom: px(0),
        width: percent(100),
        border_radius: default(),
        ..rect(0., 0., 0., 29.)
    });
    ui.label(15.,6.,"Студия     /     Берёза повислая     •     12 м           |           1 дерево     •     1 поверхность",13.,true);
}
#[allow(clippy::too_many_arguments)]
pub(super) fn controls(
    win: Query<&Window>,
    buttons: Query<(&Action, &ComputedNode, &UiGlobalTransform)>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut v: ResMut<View>,
    mut w: ResMut<Weather>,
) {
    if keys.just_pressed(KeyCode::Tab) {
        v.hide = !v.hide;
    }
    let Some(cursor) = win.iter().next().and_then(Window::physical_cursor_position) else {
        return;
    };
    if let Some((action, _, _)) = buttons
        .iter()
        .find(|(_, n, t)| n.contains_point(**t, cursor))
    {
        if mouse.just_pressed(MouseButton::Left) {
            match *action {
                Action::Hide => v.hide = !v.hide,
                Action::Reset => *w = default(),
                Action::Camera(mode) => {
                    *v = View {
                        mode,
                        hide: v.hide,
                        ..default()
                    };
                    if mode == 1 {
                        v.pitch = std::f32::consts::FRAC_PI_2;
                    }
                    if mode == 2 {
                        v.pitch = 0.61548;
                        v.yaw = std::f32::consts::FRAC_PI_4;
                    }
                }
                Action::Shadow => w.shadow = !w.shadow,
                Action::Preset(c) => {
                    w.cover = c;
                    w.fog = c / 2 + 1;
                }
                Action::Change(i, d) => {
                    let item = match i {
                        0 => &mut w.hour,
                        1 => &mut w.cover,
                        2 => &mut w.fog,
                        3 => &mut w.ibl,
                        _ => &mut w.ao,
                    };
                    *item = if i == 0 {
                        (*item + d).rem_euclid(24)
                    } else {
                        (*item + d).clamp(0, 10)
                    };
                }
            }
        }
        return;
    }
    if mouse.pressed(MouseButton::Right) && motion.delta != Vec2::ZERO {
        v.mode = 0;
        v.yaw -= motion.delta.x * 0.006;
        v.pitch = (v.pitch + motion.delta.y * 0.006).clamp((-5.7 / v.distance).asin(), 1.54);
    }
    if scroll.delta.y != 0. {
        v.distance = (v.distance * (-scroll.delta.y * 0.09).exp()).clamp(6., 100.);
        if v.pitch < 0. {
            v.pitch = v.pitch.max((-5.7 / v.distance).asin());
        }
    }
}
