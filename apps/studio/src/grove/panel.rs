use super::*;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};

#[derive(Resource)]
pub(super) struct View {
    yaw: f32,
    pitch: f32,
    distance: f32,
    center: Vec3,
    mode: u8,
    pub(super) hide: bool,
    pub(super) graphics_tab: bool,
}
impl Default for View {
    fn default() -> Self {
        Self::with_mode(0)
    }
}
impl View {
    pub(super) fn with_mode(mode: u8) -> Self {
        let (yaw, pitch, distance, center) = match mode {
            1 => (0., std::f32::consts::FRAC_PI_2, 39., Vec3::ZERO),
            2 => (0.62, 0.70, 38., Vec3::Y * 3.),
            3 => (0.71, -0.08, 8.5, Vec3::new(-4., 2.8, 5.)),
            4 => (0.11, -0.43, 24., Vec3::new(0., 13., -11.)),
            _ => (0.11, -0.075, 14.7, Vec3::new(0., 2.8, -5.)),
        };
        Self {
            yaw,
            pitch,
            distance,
            center,
            mode,
            hide: false,
            graphics_tab: false,
        }
    }
}
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Camera(u8),
    Preset(i32),
    Month(i32),
    Slider(usize),
    Graphics,
    QualityPreset(u8),
    QualityOption(usize, u8),
    Hide,
    Reset,
}
#[derive(Component)]
pub(super) struct Panel;
#[derive(Component)]
pub(super) struct Readout(usize);
#[derive(Component)]
pub(super) struct Fill(usize);
#[derive(Component)]
pub(super) struct Datum(usize);
#[derive(Component)]
pub(super) struct Metrics;
#[derive(Resource)]
pub(super) struct Face(Handle<Font>);
pub(super) fn setup(mut commands: Commands, mut fonts: ResMut<Assets<Font>>) {
    let font = crate::ui_font::load(&mut fonts);
    commands.insert_resource(Face(font));
}
const DARK: Color = Color::BLACK;
const ACTIVE: Color = Color::WHITE;
const TILE: Color = Color::BLACK;
const OUTLINE: Color = Color::srgb(0.42, 0.42, 0.42);
const MUTE: Color = Color::WHITE;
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
                BoxShadow::new(Color::BLACK.with_alpha(0.34), px(0), px(7), px(1), px(16)),
            ))
            .id();
    }
    fn label(&mut self, x: f32, y: f32, msg: &str, size: f32, muted: bool) -> Entity {
        self.cmd
            .spawn((
                ChildOf(self.root),
                Text::new(msg),
                TextFont {
                    font: self.font.clone().into(),
                    font_size: FontSize::Px(size),
                    ..default()
                },
                TextColor(if muted { MUTE } else { Color::WHITE }),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(x),
                    top: px(y),
                    ..default()
                },
            ))
            .id()
    }
    fn button(&mut self, mut node: Node, text: &str, action: Action, on: bool) {
        // Weather presets share the same narrow cells; keep Cyrillic labels inside their borders.
        let font_size = if matches!(node.width, Val::Px(w) if w <= 54.0) {
            11.0
        } else {
            13.0
        };
        node.border = UiRect::all(px(1.5));
        let id = self
            .cmd
            .spawn((
                ChildOf(self.root),
                node,
                BackgroundColor(TILE),
                BorderColor::all(if on { ACTIVE } else { OUTLINE }),
                action,
            ))
            .id();
        self.cmd.spawn((
            ChildOf(id),
            Text::new(text),
            TextFont {
                font: self.font.clone().into(),
                font_size: FontSize::Px(font_size),
                ..default()
            },
            TextColor(Color::WHITE),
        ));
    }
    fn slider(&mut self, index: usize, y: f32, name: &str, w: &Weather) {
        self.label(15., y, name, 13., true);
        let id = self.label(153., y, &readout(index, w), 13., false);
        self.cmd.entity(id).insert(Readout(index));
        let id = self
            .cmd
            .spawn((
                ChildOf(self.root),
                Node {
                    border: UiRect::all(px(1)),
                    ..rect(15., y + 21., 260., 19.)
                },
                BackgroundColor(TILE),
                BorderColor::all(OUTLINE),
                Action::Slider(index),
            ))
            .id();
        self.cmd.spawn((
            ChildOf(id),
            Node {
                width: percent(normalized(index, w) * 100.),
                height: percent(100),
                left: px(0),
                top: px(0),
                position_type: PositionType::Absolute,
                border_radius: BorderRadius::all(px(5)),
                ..default()
            },
            BackgroundColor(ACTIVE),
            Fill(index),
        ));
    }
}
fn normalized(i: usize, w: &Weather) -> f32 {
    match i {
        0 => w.minutes as f32 / 1439.,
        1 => w.cover as f32 / 10.,
        2 => w.fog as f32 / 10.,
        3 => w.ibl as f32 / 10.,
        4 => w.ao as f32 / 10.,
        5 => w.season as f32 / 364.,
        6 => w.wind as f32 / 10.,
        _ => w.intensity as f32 / 10.,
    }
}
fn readout(i: usize, w: &Weather) -> String {
    match i {
        0 => format!("{:02}:{:02}", w.minutes / 60, w.minutes % 60),
        1 => format!("{}%", w.cover * 10),
        2 => format!("{}%", w.fog * 10),
        3 => format!("{}%", w.ibl * 20),
        4 => format!("{:.2} м", w.ao as f32 * 0.13),
        5 => date(w.season),
        6 => format!("{}%", w.wind * 10),
        _ => format!("{}%", w.intensity * 10),
    }
}
fn date(day: i32) -> String {
    let m = [
        "Янв", "Фев", "Мар", "Апр", "Май", "Июн", "Июл", "Авг", "Сен", "Окт", "Ноя", "Дек",
    ];
    let sizes = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut left = day.clamp(0, 364);
    for (i, n) in sizes.iter().enumerate() {
        if left < *n {
            return format!("{:02} {}", left + 1, m[i]);
        }
        left -= n;
    }
    String::from("31 Дек")
}
fn active(a: Action, w: &Weather, v: &View, q: &graphics::GraphicsSettings) -> bool {
    match a {
        Action::Camera(i) => v.mode == i,
        Action::Graphics => v.graphics_tab,
        Action::QualityPreset(level) => q.preset_index() == Some(level),
        Action::QualityOption(field, level) => q.value(field) == level,
        Action::Preset(0) => w.cover < 2 && w.precipitation == 0,
        Action::Preset(1) => w.cover >= 2 && w.cover < 8 && w.precipitation == 0,
        Action::Preset(2) => w.cover >= 8 && w.precipitation == 0,
        Action::Preset(3) => w.precipitation == 1,
        Action::Preset(4) => w.precipitation == 2,
        Action::Month(d) => (w.season - d).abs() < 28,
        _ => false,
    }
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update(
    mut cmd: Commands,
    old: Query<Entity, With<Panel>>,
    face: Res<Face>,
    v: Res<View>,
    w: Res<Weather>,
    q: Res<graphics::GraphicsSettings>,
    simulation: Res<atmosphere::Simulation>,
    garden: Res<planting::Garden>,
    mut cam: Single<(&mut Transform, &mut Projection), (With<Camera3d>, Without<NonProjectCamera>)>,
    mut previous_hide: Local<Option<(bool, bool)>>,
    mut previous_wet: Local<Option<i32>>,
    mut values: Query<(&Readout, &mut Text), Without<Datum>>,
    mut fills: Query<(&Fill, &mut Node)>,
    mut buttons: Query<(&Action, &mut BorderColor), Without<Fill>>,
    responsive: (Query<&Window>, Option<Res<ShotConfig>>, ResMut<UiScale>),
    mut data: Query<(&Datum, &mut Text), Without<Readout>>,
) {
    let (windows, shot, mut ui_scale) = responsive;
    let dimensions = windows
        .iter()
        .next()
        .map(|w| (w.width(), w.height()))
        .or_else(|| shot.as_ref().map(|s| (s.width as f32, s.height as f32)));
    if let Some((width, height)) = dimensions {
        let scale = (height / 700.).min(width / 930.).clamp(0.55, 1.);
        if (ui_scale.0 - scale).abs() > 0.001 {
            ui_scale.0 = scale;
        }
    }
    if v.is_changed() || q.is_changed() {
        let dir = Vec3::new(
            v.pitch.cos() * v.yaw.sin(),
            v.pitch.sin(),
            v.pitch.cos() * v.yaw.cos(),
        );
        let mut eye = v.center + dir * v.distance;
        if v.mode != 1 {
            eye.y = eye.y.max(planting::altitude(eye.x, eye.z) + 0.6);
        }
        *cam.0 = Transform::from_translation(eye)
            .looking_at(v.center, if v.mode == 1 { Vec3::NEG_Z } else { Vec3::Y });
        *cam.1 = if v.mode == 1 {
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: v.distance,
                },
                far: q.draw_distance(),
                ..OrthographicProjection::default_3d()
            })
        } else {
            Projection::Perspective(PerspectiveProjection {
                fov: if v.mode == 2 {
                    51f32.to_radians()
                } else {
                    57f32.to_radians()
                },
                near: 0.08,
                far: q.draw_distance(),
                ..default()
            })
        };
    }
    if w.is_changed() {
        for (i, mut label) in &mut values {
            **label = readout(i.0, &w);
        }
        for (i, mut fill) in &mut fills {
            fill.width = percent(normalized(i.0, &w) * 100.);
        }
    }
    let wet = simulation.wet_bucket();
    if w.is_changed() || *previous_wet != Some(wet) {
        *previous_wet = Some(wet);
        for (d, mut text) in &mut data {
            if d.0 == 0 {
                let p = planting::phenology(w.season, w.precipitation);
                **text = format!(
                    "Листва {:02.0}%   Снег {:02.0}%   Влага {:02.0}%",
                    p.leaf_fraction * 100.,
                    p.snow * 100.,
                    simulation.wetness * 100.
                );
            }
        }
    }
    if w.is_changed() || v.is_changed() || q.is_changed() {
        for (a, mut color) in &mut buttons {
            if !matches!(a, Action::Slider(_)) {
                *color = BorderColor::all(if active(*a, &w, &v, &q) {
                    ACTIVE
                } else {
                    OUTLINE
                });
            }
        }
    }
    if *previous_hide == Some((v.hide, v.graphics_tab)) {
        return;
    }
    *previous_hide = Some((v.hide, v.graphics_tab));
    for e in &old {
        cmd.entity(e).despawn();
    }
    if v.hide {
        return;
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
    ui.label(17., 10., "landscapethat! / Роща", 16., false);
    for (i, t) in ["Пешком", "Сверху", "Обзор", "Детали", "Небо"]
        .iter()
        .enumerate()
    {
        let action = Action::Camera(i as u8);
        ui.button(
            rect(215. + i as f32 * 96., 7., 92., 32.),
            t,
            action,
            active(action, &w, &v, &q),
        );
    }
    ui.button(
        rect(699., 7., 100., 32.),
        if v.graphics_tab {
            "Атмосфера"
        } else {
            "Графика"
        },
        Action::Graphics,
        v.graphics_tab,
    );
    ui.button(rect(805., 7., 105., 32.), "Панели Tab", Action::Hide, false);
    ui.panel(rect(16., 62., 226., 250.));
    ui.label(15., 12., "Лесной фрагмент", 18., false);
    ui.label(15., 42., "ТЕХНОДЕМО  /  900 м²", 11., true);
    ui.label(
        15.,
        75.,
        &format!("Берёзы         {}", garden.trees),
        14.,
        false,
    );
    ui.label(
        15.,
        100.,
        &format!("Травы            {}", garden.grass),
        14.,
        false,
    );
    ui.label(
        15.,
        125.,
        &format!("Папоротники   {}", garden.ferns),
        14.,
        false,
    );
    ui.label(
        15.,
        150.,
        &format!("Кустарники     {}", garden.shrubs),
        14.,
        false,
    );
    ui.label(15., 187., "ПКМ   /   Вращение", 12., true);
    ui.label(15., 206., "Колесо   /   Масштаб", 12., true);
    ui.label(15., 225., "WASD   /   Перемещение", 12., true);

    ui.panel(Node {
        left: Val::Auto,
        right: px(16),
        ..rect(0., 62., 290., 594.)
    });
    if v.graphics_tab {
        ui.label(15., 13., "Графика", 18., false);
        ui.label(15., 41., "ПРЕСЕТЫ", 11., true);
        for (i, t) in ["Низкие", "Средние", "Высокие"].iter().enumerate() {
            let a = Action::QualityPreset(i as u8);
            ui.button(
                rect(12. + i as f32 * 89., 60., 84., 32.),
                t,
                a,
                active(a, &w, &v, &q),
            );
        }
        let rows: [(&str, &[&str]); 6] = [
            ("Каскадные тени", &["Выкл", "1024", "2048", "4096"]),
            ("Сглаживание", &["Выкл", "FXAA", "TAA"]),
            ("Дальность отрисовки", &["60 м", "100 м", "180 м"]),
            ("Облака", &["Статич.", "Движ.", "Деталь"]),
            (
                "Детализация растений (LOD)",
                &["Низкая", "Средняя", "Высокая"],
            ),
            ("Контактное затенение AO", &["Выкл", "Вкл"]),
        ];
        for (field, (label, options)) in rows.iter().enumerate() {
            let y = 110. + field as f32 * 68.;
            ui.label(15., y, label, 13., true);
            let width = 266. / options.len() as f32;
            for (level, t) in options.iter().enumerate() {
                let a = Action::QualityOption(field, level as u8);
                ui.button(
                    rect(12. + level as f32 * width, y + 23., width - 4., 31.),
                    t,
                    a,
                    active(a, &w, &v, &q),
                );
            }
        }
        ui.label(15., 526., "Применяются сразу; сохраняются", 12., true);
        ui.label(15., 547., "при изменении в обычном режиме.", 12., true);
        ui.label(15., 570., "F10 / вкладка атмосферы", 11., true);
    } else {
        ui.label(15., 13., "Атмосфера", 18., false);
        ui.label(15., 41., "ПОГОДА", 11., true);
        for (i, t) in ["Солнце", "Облака", "Хмуро", "Дождь", "Снег"]
            .iter()
            .enumerate()
        {
            let a = Action::Preset(i as i32);
            ui.button(
                rect(12. + i as f32 * 54., 60., 51., 29.),
                t,
                a,
                active(a, &w, &v, &q),
            );
        }
        for (i, name) in [
            (0, "Время суток"),
            (1, "Облачность"),
            (2, "Туман"),
            (3, "Сила IBL"),
            (4, "Радиус AO"),
            (6, "Ветер облаков"),
            (7, "Сила осадков"),
        ]
        .iter()
        .enumerate()
        {
            ui.slider(name.0, 104. + i as f32 * 43., name.1, &w);
        }
        ui.label(15., 409., "СЕЗОННОСТЬ  /  ГОД", 11., true);
        ui.slider(5, 428., "Дата", &w);
        for (i, (t, d)) in [("Зима", 18), ("Весна", 127), ("Лето", 175), ("Осень", 278)]
            .iter()
            .enumerate()
        {
            let a = Action::Month(*d);
            ui.button(
                rect(12. + i as f32 * 67., 476., 64., 30.),
                t,
                a,
                active(a, &w, &v, &q),
            );
        }
        let p = planting::phenology(w.season, w.precipitation);
        let id = ui.label(
            15.,
            516.,
            &format!(
                "Листва {:02.0}%   Снег {:02.0}%   Влага {:02.0}%",
                p.leaf_fraction * 100.,
                p.snow * 100.,
                simulation.wetness * 100.
            ),
            11.,
            true,
        );
        ui.cmd.entity(id).insert(Datum(0));
        ui.button(
            rect(12., 548., 266., 32.),
            "Сбросить окружение",
            Action::Reset,
            false,
        );
    }
    ui.panel(Node {
        top: Val::Auto,
        bottom: px(0),
        width: percent(100),
        border_radius: default(),
        ..rect(0., 0., 0., 29.)
    });
    ui.label(15.,6.,"Студия   /   РОЩА   •   30 × 30 м   •   PBR   •   HDR   •   геометрия растений   •   три LOD",12.,true);
    let metrics = ui.label(790., 6., "FPS —   •   мс —", 12., true);
    ui.cmd.entity(metrics).insert(Metrics);
}
fn set_slider(i: usize, f: f32, w: &mut Weather) {
    let f = f.clamp(0., 1.);
    match i {
        0 => w.minutes = ((f * 1439. / 5.).round() as i32 * 5).min(1439),
        1 => w.cover = (f * 10.).round() as i32,
        2 => w.fog = (f * 10.).round() as i32,
        3 => w.ibl = (f * 10.).round() as i32,
        4 => w.ao = (f * 10.).round() as i32,
        5 => w.season = (f * 364.).round() as i32,
        6 => w.wind = (f * 10.).round() as i32,
        _ => w.intensity = (f * 10.).round() as i32,
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn controls(
    win: Query<&Window>,
    buttons: Query<(&Action, &ComputedNode, &UiGlobalTransform)>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    mut v: ResMut<View>,
    mut w: ResMut<Weather>,
    mut q: ResMut<graphics::GraphicsSettings>,
    mut dragging: Local<Option<usize>>,
) {
    if keys.just_pressed(KeyCode::Tab) {
        v.hide = !v.hide;
    }
    if keys.just_pressed(KeyCode::F10) {
        v.graphics_tab = !v.graphics_tab;
        v.hide = false;
    }
    if !mouse.pressed(MouseButton::Left) {
        *dragging = None;
    }
    let Some(cursor) = win.iter().next().and_then(Window::physical_cursor_position) else {
        return;
    };
    if let Some(i) = *dragging {
        if let Some((_, node, transform)) =
            buttons.iter().find(|(a, _, _)| **a == Action::Slider(i))
            && let Some(inverse) = transform.try_inverse()
        {
            let f = inverse.transform_point2(cursor).x / node.size().x + 0.5;
            let mut next = w.clone();
            set_slider(i, f, &mut next);
            if *w != next {
                *w = next;
            }
        }
        return;
    }
    if let Some((action, node, t)) = buttons
        .iter()
        .find(|(_, n, t)| n.contains_point(**t, cursor))
    {
        if mouse.just_pressed(MouseButton::Left) {
            match *action {
                Action::Hide => v.hide = !v.hide,
                Action::Reset => *w = default(),
                Action::Camera(mode) => {
                    let hide = v.hide;
                    let tab = v.graphics_tab;
                    *v = View::with_mode(mode);
                    v.hide = hide;
                    v.graphics_tab = tab;
                }
                Action::Graphics => {
                    v.graphics_tab = !v.graphics_tab;
                }
                Action::QualityPreset(level) => {
                    *q = graphics::GraphicsSettings::preset(level);
                }
                Action::QualityOption(field, level) => {
                    q.set(field, level);
                }
                Action::Preset(c) => {
                    let (cov, fog, precipitation) = match c {
                        0 => (0, 1, 0),
                        1 => (4, 2, 0),
                        2 => (10, 3, 0),
                        3 => (8, 2, 1),
                        _ => (8, 3, 2),
                    };
                    w.cover = cov;
                    w.fog = fog;
                    w.precipitation = precipitation;
                    if precipitation != 0 {
                        w.intensity = if precipitation == 1 { 8 } else { 7 };
                    }
                }
                Action::Month(day) => {
                    w.season = day;
                    w.precipitation = 0;
                }
                Action::Slider(i) => {
                    if let Some(inv) = t.try_inverse() {
                        set_slider(
                            i,
                            inv.transform_point2(cursor).x / node.size().x + 0.5,
                            &mut w,
                        );
                        *dragging = Some(i);
                    }
                }
            }
        }
        return;
    }
    if mouse.pressed(MouseButton::Right) && motion.delta != Vec2::ZERO {
        if v.mode == 1 {
            v.mode = 2;
            v.pitch = 0.8;
        }
        v.yaw -= motion.delta.x * 0.006;
        v.pitch = (v.pitch + motion.delta.y * 0.006).clamp(-0.2, 1.5);
    }
    if scroll.delta.y != 0. {
        v.distance = (v.distance * (-scroll.delta.y * 0.09).exp()).clamp(2.5, 65.);
    }
    let speed = time.delta_secs() * 4.;
    let right = Vec3::new(v.yaw.cos(), 0., -v.yaw.sin());
    let forward = Vec3::new(-v.yaw.sin(), 0., -v.yaw.cos());
    let mut step = Vec3::ZERO;
    for (key, dir) in [
        (KeyCode::KeyW, forward),
        (KeyCode::KeyS, -forward),
        (KeyCode::KeyD, right),
        (KeyCode::KeyA, -right),
    ] {
        if keys.pressed(key) {
            step += dir;
        }
    }
    if step.length_squared() > 0. {
        v.center += step.normalize() * speed;
        v.center.x = v.center.x.clamp(-20., 20.);
        v.center.z = v.center.z.clamp(-20., 20.);
    }
}
pub(super) fn update_metrics(
    time: Res<Time<Real>>,
    diagnostics: Res<bevy::diagnostic::DiagnosticsStore>,
    mut q: Query<&mut Text, With<Metrics>>,
    mut last: Local<f64>,
) {
    if time.elapsed_secs_f64() - *last < 0.25 {
        return;
    }
    *last = time.elapsed_secs_f64();
    let fps = diagnostics
        .get(&bevy::diagnostic::FrameTimeDiagnosticsPlugin::FPS)
        .and_then(|d| d.smoothed());
    let ms = diagnostics
        .get(&bevy::diagnostic::FrameTimeDiagnosticsPlugin::FRAME_TIME)
        .and_then(|d| d.smoothed());
    if let (Some(fps), Some(ms)) = (fps, ms) {
        for mut text in &mut q {
            **text = format!("{fps:.1} FPS   •   {ms:.1} мс");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn date_and_slider_bounds() {
        let mut w = Weather::default();
        set_slider(5, -1., &mut w);
        assert_eq!(date(w.season), "01 Янв");
        set_slider(5, 2., &mut w);
        assert_eq!(date(w.season), "31 Дек");
        set_slider(0, 0.5, &mut w);
        assert_eq!(w.minutes, 720);
    }
}
