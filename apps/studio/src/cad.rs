//! Sprint 2 CAD workspace. All committed edits go through the shared project model.
pub(crate) mod precision;
mod ui;
use bevy::{
    app::ScheduleRunnerPlugin,
    asset::RenderAssetUsages,
    camera::{
        CameraOutputMode, ClearColorConfig, RenderTarget, ScalingMode, Viewport,
        visibility::RenderLayers,
    },
    core_pipeline::tonemapping::Tonemapping,
    ecs::system::SystemParam,
    input::{
        keyboard::KeyboardInput,
        mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    },
    mesh::Indices,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::{BlendState, PrimitiveTopology, TextureFormat},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::{ExitCondition, PrimaryWindow, WindowResolution},
    winit::WinitPlugin,
};
use geometry::{Point2, Shape, Similarity2, TOLERANCE_M, triangulate};
use precision::{Candidate, Kind, SnapSettings};
use project::{Command, Crs, Delta, EntityId, Project, dxf};
use spatial::LocalFrame;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Resource)]
pub struct CadConfig {
    pub path: PathBuf,
    pub demo: bool,
}
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum View {
    Top,
    Perspective,
}
#[derive(Component)]
struct OrbitCenter(Vec3);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Select,
    Point,
    Polyline,
    Arc,
    Polygon,
}
impl Tool {
    fn label(self) -> &'static str {
        match self {
            Self::Select => "Выбор",
            Self::Point => "Точка",
            Self::Polyline => "Ломаная",
            Self::Arc => "Дуга",
            Self::Polygon => "Полигон",
        }
    }
}
fn project_error_ru(error: &project::ProjectError) -> String {
    use geometry::GeometryError as G;
    use project::ProjectError as P;
    match error {
        P::InvalidGeometry(g) => match g {
            G::NonFinite => "Координата должна быть конечной",
            G::TooFewVertices => "Недостаточно вершин",
            G::ShortEdge => "Слишком короткое ребро",
            G::SelfIntersection => "Самопересечение контура",
            G::Degenerate => "Вырожденная геометрия",
            G::InvalidArc => "Недопустимая дуга",
            G::InvalidTransform => "Недопустимое преобразование",
            G::TooManySegments => "Слишком много сегментов",
            G::Triangulation => "Не удалось построить поверхность",
        }
        .into(),
        P::GeometryV2(reason)
        | P::Composition(reason)
        | P::AssetCatalog(reason)
        | P::Detail(reason)
        | P::Living(reason) => reason.clone(),
        P::InvalidMetadata => "Недопустимые параметры объекта".into(),
        P::InvalidSite(_) => "Недопустимое описание участка".into(),
        P::UnsupportedVersion(v) => format!("Неподдерживаемая версия проекта: {v}"),
        P::Missing(id) => format!("Объект #{id} не найден"),
        P::IdExhausted => "Исчерпаны идентификаторы объектов".into(),
        P::RevisionExhausted => "Исчерпан журнал изменений".into(),
        P::Json(e) => format!("Ошибка JSON: строка {}, столбец {}", e.line(), e.column()),
    }
}

#[derive(Resource)]
struct CadState {
    model: Project,
    tool: Tool,
    draft: Vec<Point2>,
    selected: Option<EntityId>,
    cursor: Option<Point2>,
    snap: Option<Candidate>,
    snap_options: SnapSettings,
    ortho: bool,
    entry: String,
    focused: bool,
    grip: Option<(EntityId, usize)>,
    saved_revision: u64,
    confirm_reopen: bool,
    fit_pending: bool,
    pending: Vec<Delta>,
    rebuild: bool,
    status: String,
}
impl CadState {
    fn new(model: Project) -> Self {
        let saved_revision = model.revision();
        Self {
            model,
            tool: Tool::Select,
            draft: vec![],
            selected: None,
            cursor: None,
            snap: None,
            snap_options: default(),
            ortho: false,
            entry: String::new(),
            focused: false,
            grip: None,
            saved_revision,
            confirm_reopen: false,
            fit_pending: true,
            pending: vec![],
            rebuild: true,
            status: "Готово".into(),
        }
    }
    fn execute(&mut self, c: Command) {
        match self.model.execute(c) {
            Ok(d) => {
                self.selected = d.entity.as_ref().map(|_| d.id);
                self.status = format!("Версия {} | объект {}", d.revision, d.id);
                self.pending.push(d);
                self.confirm_reopen = false;
            }
            Err(e) => self.status = format!("Отклонено: {}", project_error_ru(&e)),
        }
    }
    fn history(&mut self, redo: bool) {
        let result = if redo {
            self.model.redo()
        } else {
            self.model.undo()
        };
        match result {
            Ok(Some(d)) => {
                self.selected = d.entity.as_ref().map(|_| d.id);
                self.status = format!(
                    "{} | версия {}",
                    if redo { "Повтор" } else { "Отмена" },
                    d.revision
                );
                self.pending.push(d);
                self.confirm_reopen = false;
            }
            Ok(None) => self.status = "Нет изменений".into(),
            Err(e) => self.status = project_error_ru(&e),
        }
    }
    fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.draft.clear();
        self.grip = None;
        self.focused = false;
        self.entry.clear();
        self.status = format!("{}: выберите или введите точку", tool.label());
    }
    fn current_shape(&self, v: Vec<Point2>) -> Option<Shape> {
        match self.tool {
            Tool::Polyline => Some(Shape::Polyline { vertices: v }),
            Tool::Polygon => Some(Shape::Polygon { vertices: v }),
            Tool::Arc if v.len() == 3 => {
                let [c, a, b] = [v[0], v[1], v[2]];
                let start = (a.y - c.y).atan2(a.x - c.x);
                let end = (b.y - c.y).atan2(b.x - c.x);
                Some(Shape::Arc {
                    center: c,
                    radius: c.distance(a),
                    start,
                    sweep: (end - start).rem_euclid(std::f64::consts::TAU),
                })
            }
            _ => None,
        }
    }
    fn commit_draft(&mut self) {
        if let Some(shape) = self.current_shape(self.draft.clone()) {
            let rev = self.model.revision();
            self.execute(Command::Add(shape));
            if self.model.revision() != rev {
                self.draft.clear();
            }
        }
    }
    fn click(&mut self, p: Point2) {
        match self.tool {
            Tool::Select => {} // Selection is ranked in screen pixels by the view, not snapped first.
            Tool::Point => self.execute(Command::Add(Shape::Point { at: p })),
            Tool::Polyline | Tool::Polygon | Tool::Arc => {
                if self.tool == Tool::Polygon
                    && self.draft.len() >= 3
                    && self.draft[0].distance(p) < TOLERANCE_M
                {
                    self.commit_draft();
                    return;
                }
                self.draft.push(p);
                if self.tool == Tool::Arc && self.draft.len() == 3 {
                    self.commit_draft();
                    if self.draft.len() == 3 {
                        self.draft.pop();
                    }
                }
            }
        }
    }
    fn select(&mut self, id: Option<EntityId>) {
        self.selected = id;
        self.grip = None;
        self.status = id
            .map(|n| format!("Выбран #{n} | укажите вершину для переноса"))
            .unwrap_or("Выбор снят".into());
    }
    fn grip_anchor(&self) -> Option<Point2> {
        let (id, index) = self.grip?;
        precision::grips(&self.model.get(id)?.shape)
            .get(index)
            .copied()
    }
    fn move_grip(&mut self, point: Point2) -> Result<(), String> {
        let (id, index) = self.grip.ok_or("Сначала выберите вершину")?;
        let e = self.model.get(id).ok_or("Выбранный объект не найден")?;
        let shape = precision::replace_grip(&e.shape, index, point)?;
        if shape == e.shape {
            self.grip = None;
            return Ok(());
        }
        let revision = self.model.revision();
        self.execute(Command::Replace { id, shape });
        if self.model.revision() != revision {
            self.grip = None;
            Ok(())
        } else {
            Err(self.status.clone())
        }
    }
    fn base(&self) -> Point2 {
        self.grip_anchor()
            .or_else(|| self.draft.last().copied())
            .unwrap_or(self.model.frame().origin)
    }
    fn submit_entry(&mut self) -> Result<(), String> {
        if self.entry.trim().is_empty() {
            self.commit_draft();
            self.focused = false;
            return Ok(());
        }
        let at = precision::coordinate(&self.entry, self.base())?;
        self.status.clear();
        if self.grip.is_some() {
            self.move_grip(at)?;
        } else if self.tool == Tool::Select {
            return Err("Перед вводом выберите инструмент или вершину".into());
        } else {
            self.click(at);
        }
        if self.status.starts_with("Отклонено:") {
            return Err(self.status.clone());
        }
        self.entry.clear();
        if self.draft.is_empty() {
            self.focused = false;
        } else {
            self.status = format!("Вершина {} | Enter: следующая координата", self.draft.len());
        }
        Ok(())
    }
    fn entry_key(&mut self, key: KeyCode, ctrl: bool, text: Option<&str>) {
        match key {
            KeyCode::Escape => {
                self.entry.clear();
                self.focused = false;
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                if let Err(e) = self.submit_entry() {
                    self.status = e;
                }
            }
            KeyCode::Backspace => {
                self.entry.pop();
            }
            _ if !ctrl => {
                if let Some(t) = text {
                    self.entry.extend(
                        t.chars()
                            .filter(|c| !c.is_control())
                            .take(128usize.saturating_sub(self.entry.len())),
                    );
                }
            }
            _ => {}
        }
    }
    fn save(&mut self, path: &Path) {
        self.status = match save_project(&self.model, path) {
            Ok(()) => {
                self.saved_revision = self.model.revision();
                self.confirm_reopen = false;
                format!("Сохранено: {}", path.display())
            }
            Err(e) => {
                warn!("Save error: {e}");
                format!("Не удалось сохранить: {}", path.display())
            }
        };
    }
    fn open(&mut self, path: &Path) {
        if self.model.revision() != self.saved_revision && !self.confirm_reopen {
            self.confirm_reopen = true;
            self.status =
                "Есть изменения. Сохраните или повторите открытие для отмены правок.".into();
            return;
        }
        match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|s| Project::from_json(&s).map_err(|e| e.to_string()))
        {
            Ok(m) => {
                *self = Self::new(m);
                self.status = "Проект открыт заново".into();
            }
            Err(e) => {
                warn!("Open error: {e}");
                self.status = format!("Не удалось открыть: {}", path.display());
            }
        }
    }
}
#[derive(Resource, Default)]
struct Rendered {
    items: BTreeMap<EntityId, (Entity, Handle<Mesh>)>,
    highlight: Option<EntityId>,
}
#[derive(Resource)]
struct Palette {
    line: Handle<StandardMaterial>,
    fill: Handle<StandardMaterial>,
    selected: Handle<StandardMaterial>,
}
#[derive(Resource)]
struct DemoTarget(Handle<Image>);

fn new_project() -> Project {
    Project::new(
        Crs::Local {
            name: "Локальные метры".into(),
        },
        Point2::default(),
    )
    .expect("valid origin")
}
fn material(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        unlit: true,
        cull_mode: None,
        ..default()
    }
}
fn viewport(view: View, size: UVec2, scale: f32) -> Viewport {
    let half = size.x.max(2) / 2;
    let (left, width) = if view == View::Top {
        (0, half)
    } else {
        (half, size.x.max(2) - half)
    };
    let top = (ui::TOP * scale).round() as u32;
    let bottom = (ui::BOTTOM * scale).round() as u32;
    let y = top.min(size.y.saturating_sub(1));
    let height = size.y.saturating_sub(y).saturating_sub(bottom).max(1);
    Viewport {
        physical_position: UVec2::new(left, y),
        physical_size: UVec2::new(width, height),
        ..default()
    }
}

pub fn run(config: CadConfig) -> AppExit {
    let model = if !config.demo && config.path.exists() {
        match std::fs::read_to_string(&config.path)
            .map_err(|e| e.to_string())
            .and_then(|s| Project::from_json(&s).map_err(|e| e.to_string()))
        {
            Ok(m) => m,
            Err(e) => {
                eprintln!("Project open failed: {e}");
                return AppExit::error();
            }
        }
    } else if config.demo {
        Project::new(
            Crs::Projected {
                authority: "EPSG".into(),
                code: "32638".into(),
            },
            Point2::new(500_000., 6_000_000.),
        )
        .expect("valid demo origin")
    } else {
        new_project()
    };
    let mut app = App::new();
    if config.demo {
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::ZERO));
    } else {
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "landscapethat! / Концепция | САПР".into(),
                resolution: WindowResolution::new(1920, 1080),
                ..default()
            }),
            ..default()
        }));
    }
    app.insert_resource(config)
        .insert_resource(CadState::new(model))
        .init_resource::<Rendered>()
        .insert_resource(ClearColor(Color::BLACK))
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                resize_views,
                handle_input,
                render_deltas,
                preview,
                ui::update,
                ui::markers,
                demo_capture,
            )
                .chain(),
        )
        .run()
}
fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut fonts: ResMut<Assets<Font>>,
    config: Res<CadConfig>,
    mut state: ResMut<CadState>,
) {
    commands.insert_resource(Palette {
        line: mats.add(material(Color::srgb(0.72, 0.72, 0.72))),
        fill: mats.add(material(Color::srgb(0.28, 0.28, 0.28))),
        selected: mats.add(material(Color::WHITE)),
    });
    let target = if config.demo {
        let mut texture =
            Image::new_target_texture(1920, 1080, TextureFormat::Rgba8UnormSrgb, None);
        texture.asset_usage = RenderAssetUsages::RENDER_WORLD;
        let handle = images.add(texture);
        commands.insert_resource(DemoTarget(handle.clone()));
        Some(handle)
    } else {
        None
    };
    for (view, eye, up) in [
        (View::Top, Vec3::new(0.0, 130.0, 0.0), Vec3::NEG_Z),
        (View::Perspective, Vec3::new(103.0, 110.0, 103.0), Vec3::Y),
    ] {
        let proj = if view == View::Top {
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: 120.0,
                },
                ..OrthographicProjection::default_3d()
            })
        } else {
            Projection::Perspective(PerspectiveProjection {
                fov: 50_f32.to_radians(),
                ..default()
            })
        };
        let mut cam = commands.spawn((
            view,
            OrbitCenter(Vec3::ZERO),
            Camera3d::default(),
            Camera {
                order: if view == View::Top { 0 } else { 1 },
                viewport: Some(viewport(view, UVec2::new(1920, 1080), 1.0)),
                ..default()
            },
            proj,
            Transform::from_translation(eye).looking_at(Vec3::ZERO, up),
            Tonemapping::AcesFitted,
        ));
        if let Some(t) = &target {
            cam.insert(RenderTarget::Image(t.clone().into()));
        }
    }
    // The full-window UI has its own single-sample transparent buffer.
    // Blend it over both completed 3D viewports; reusing the last 3D buffer loses the plan.
    let mut overlay = commands.spawn((
        Camera2d,
        Camera {
            order: 2,
            clear_color: ClearColorConfig::Custom(Color::NONE),
            output_mode: CameraOutputMode::Write {
                blend_state: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                clear_color: ClearColorConfig::None,
            },
            ..default()
        },
        IsDefaultUiCamera,
        RenderLayers::layer(2),
        Msaa::Off,
    ));
    if let Some(t) = &target {
        overlay.insert(RenderTarget::Image(t.clone().into()));
    }
    let font = crate::ui_font::load(&mut fonts);
    ui::setup(&mut commands, &font);
    commands.spawn((
        Name::new("Grid plane"),
        Mesh3d(meshes.add(Plane3d::default().mesh().size(110.0, 110.0))),
        MeshMaterial3d(mats.add(material(Color::BLACK))),
        Transform::from_xyz(0.0, -0.05, 0.0),
    ));
    let mut minor = MeshParts::default();
    for i in -50..=50 {
        if i % 5 != 0 {
            let x = i as f32;
            minor.segment([x, 0.001, -50.], [x, 0.001, 50.], 0.009);
            minor.segment([-50., 0.001, x], [50., 0.001, x], 0.009);
        }
    }
    commands.spawn((
        Mesh3d(meshes.add(minor.into_mesh())),
        MeshMaterial3d(mats.add(material(Color::srgb(0.13, 0.13, 0.13)))),
    ));
    let mut grid = MeshParts::default();
    for i in -10..=10 {
        let x = i as f32 * 5.0;
        grid.segment([x, 0.0, -50.0], [x, 0.0, 50.0], 0.025);
        grid.segment([-50.0, 0.0, x], [50.0, 0.0, x], 0.025);
    }
    commands.spawn((
        Mesh3d(meshes.add(grid.into_mesh())),
        MeshMaterial3d(mats.add(material(Color::srgb(0.32, 0.32, 0.32)))),
    ));
    if config.demo
        && let Err(e) = seed_demo(&mut state, &config.path)
    {
        state.status = format!("ОШИБКА ДЕМО: {e}");
    }
}
fn seed_demo(s: &mut CadState, path: &Path) -> Result<(), String> {
    // Use the same numerical command path that the native entry field uses.
    let type_point = |s: &mut CadState, text: &str| {
        s.entry = text.into();
        s.submit_entry()
    };
    s.set_tool(Tool::Polygon);
    for input in [
        "500000;6000000",
        "@30m;0",
        "@0;30000mm",
        "@-30;0",
        "500000;6000000",
    ] {
        type_point(s, input)?;
    }
    let boundary = s.selected.ok_or("No boundary")?;
    if s.model.get(boundary).and_then(|e| e.shape.area()) != Some(900.) {
        return Err("Area is not 900 m²".into());
    }
    s.set_tool(Tool::Polyline);
    for input in ["500000;6000015", "@15;0", "@15;2.5"] {
        type_point(s, input)?;
    }
    s.commit_draft();
    let path_id = s.selected.ok_or("No path")?;
    let old = s.model.get(path_id).cloned();
    s.set_tool(Tool::Select);
    s.select(Some(path_id));
    s.grip = Some((path_id, 1));
    type_point(s, "@0;2500mm")?;
    let moved = s.model.get(path_id).cloned();
    if old == moved {
        return Err("Grip edit did not change model".into());
    }
    s.history(false);
    if s.model.get(path_id).cloned() != old {
        return Err("Undo mismatch".into());
    }
    s.history(true);
    if s.model.get(path_id).cloned() != moved {
        return Err("Redo mismatch".into());
    }
    s.set_tool(Tool::Arc);
    for input in ["500022;6000008", "@4;0", "500022;6000012"] {
        type_point(s, input)?;
    }
    s.set_tool(Tool::Point);
    type_point(s, "500005.001;6000006.002")?;
    save_project(&s.model, path)?;
    let reopened = Project::from_json(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if reopened.to_json().map_err(|e| e.to_string())?
        != s.model.to_json().map_err(|e| e.to_string())?
    {
        return Err("Save/reopen mismatch".into());
    }
    let dxf = dxf::export_ascii(&reopened)?;
    let imported = dxf::import_ascii(&dxf, None)?;
    if imported.shapes.len() != 4 {
        return Err("DXF round-trip mismatch".into());
    }
    *s = CadState::new(reopened);
    s.select(Some(path_id));
    s.status =
        "Проверено: 30 × 30 м = 900 м² | вершина +2,500 м | отмена/повтор | JSON и DXF".into();
    Ok(())
}

pub(crate) fn save_project(p: &Project, path: &Path) -> Result<(), String> {
    use std::{fs::OpenOptions, io::Write};
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let json = p.to_json().map_err(|e| e.to_string())?;
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let tmp = parent.join(format!(".lndscp-save-{}-{epoch}.tmp", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| e.to_string())
}
fn resize_views(
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    mut cameras: Query<(&View, &mut Camera)>,
) {
    if let Some(w) = window {
        for (view, mut camera) in &mut cameras {
            let new = viewport(*view, w.physical_size(), w.scale_factor());
            if camera.viewport.as_ref().is_none_or(|v| {
                v.physical_size != new.physical_size || v.physical_position != new.physical_position
            }) {
                camera.viewport = Some(new);
            }
        }
    }
}
#[derive(SystemParam)]
struct Input<'w> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    mouse: Res<'w, ButtonInput<MouseButton>>,
    motion: Res<'w, AccumulatedMouseMotion>,
    scroll: Res<'w, AccumulatedMouseScroll>,
}
#[allow(clippy::type_complexity)]
fn fit_views(
    state: &mut CadState,
    cameras: &mut Query<(
        &View,
        &Camera,
        &GlobalTransform,
        &mut Transform,
        &mut Projection,
        &mut OrbitCenter,
    )>,
) {
    if !state.fit_pending {
        return;
    }
    state.fit_pending = false;
    let frame = state.model.frame();
    let points = state
        .model
        .shapes()
        .flat_map(|(_, s)| s.contour(0.1).unwrap_or_else(|_| s.snap_points()))
        .filter_map(|p| frame.to_render(p, 0.))
        .map(Vec3::from_array)
        .collect::<Vec<_>>();
    let (low, high) = if points.is_empty() {
        (Vec3::new(-15., 0., -15.), Vec3::new(15., 0., 15.))
    } else {
        points.into_iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(p), hi.max(p)),
        )
    };
    let center = (low + high) * 0.5;
    let size = (high - low).x.max((high - low).z).max(6.) * 1.4;
    for (view, cam, _, mut t, mut p, mut orbit) in cameras {
        orbit.0 = center;
        let aspect = cam
            .logical_viewport_size()
            .map(|s| s.x / s.y.max(1.))
            .unwrap_or(1.)
            .max(0.25);
        if *view == View::Top {
            *t = Transform::from_translation(center + Vec3::Y * 130.)
                .looking_at(center, Vec3::NEG_Z);
            if let Projection::Orthographic(o) = &mut *p {
                o.scaling_mode = ScalingMode::FixedVertical {
                    viewport_height: size / aspect.min(1.),
                };
                o.scale = 1.;
            }
        } else {
            *t = Transform::from_translation(
                center + Vec3::new(1., 1.1, 1.).normalize() * (size / aspect.min(1.) * 1.35),
            )
            .looking_at(center, Vec3::Y);
        }
    }
}
#[allow(clippy::type_complexity)]
fn handle_input(
    input: Input,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    mut state: ResMut<CadState>,
    mut cameras: Query<(
        &View,
        &Camera,
        &GlobalTransform,
        &mut Transform,
        &mut Projection,
        &mut OrbitCenter,
    )>,
    config: Res<CadConfig>,
    buttons: Query<(&ui::Action, &ComputedNode, &UiGlobalTransform)>,
    mut events: MessageReader<KeyboardInput>,
) {
    fit_views(&mut state, &mut cameras);
    let key_events = events
        .read()
        .filter(|e| e.state.is_pressed())
        .collect::<Vec<_>>();
    let Some(w) = window else {
        return;
    };
    let k = &input.keys;
    let p = w.cursor_position();
    let ctrl = k.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);
    let shift = k.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if input.mouse.just_pressed(MouseButton::Left) {
        if let Some(physical) = w.physical_cursor_position()
            && let Some((action, _, _)) = buttons
                .iter()
                .find(|(_, n, t)| n.contains_point(**t, physical))
        {
            ui::apply(*action, &mut state, &config.path);
            return;
        }
        if p.is_some_and(|p| p.y >= ui::TOP && p.y < w.height() - ui::BOTTOM) {
            state.focused = false;
        }
    }
    if state.focused {
        for e in key_events {
            if state.focused {
                state.entry_key(e.key_code, ctrl, e.text.as_deref());
            }
        }
        return;
    }
    if ctrl && k.just_pressed(KeyCode::KeyZ) {
        state.grip = None;
        state.history(shift);
    } else if ctrl && k.just_pressed(KeyCode::KeyY) {
        state.grip = None;
        state.history(true);
    }
    if ctrl && k.just_pressed(KeyCode::KeyS) {
        state.save(&config.path);
    }
    if ctrl && k.just_pressed(KeyCode::KeyO) {
        state.open(&config.path);
    }
    if ctrl && k.just_pressed(KeyCode::KeyE) {
        let path = config.path.with_extension("dxf");
        state.status = match dxf::export_ascii(&state.model)
            .and_then(|s| std::fs::write(&path, s).map_err(|e| e.to_string()))
        {
            Ok(()) => format!("DXF экспортирован: {}", path.display()),
            Err(e) => {
                warn!("DXF export: {e}");
                "Ошибка экспорта DXF".into()
            }
        };
    }
    if ctrl && k.just_pressed(KeyCode::KeyI) {
        let path = config.path.with_extension("dxf");
        match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|s| dxf::import_ascii(&s, None))
        {
            Ok(i) => {
                let n = i.shapes.len();
                for s in i.shapes {
                    state.execute(Command::Add(s));
                }
                state.status = format!(
                    "DXF импортировано: {n}, предупреждений: {}",
                    i.warnings.len()
                );
                state.fit_pending = true;
            }
            Err(e) => {
                warn!("DXF import: {e}");
                state.status = "Ошибка импорта DXF".into();
            }
        }
    }
    if !ctrl
        && let Some((_, tool)) = [
            (KeyCode::Digit1, Tool::Select),
            (KeyCode::Digit2, Tool::Point),
            (KeyCode::Digit3, Tool::Polyline),
            (KeyCode::Digit4, Tool::Arc),
            (KeyCode::Digit5, Tool::Polygon),
        ]
        .into_iter()
        .find(|(key, _)| k.just_pressed(*key))
    {
        state.set_tool(tool);
    }
    if k.just_pressed(KeyCode::Escape) {
        state.grip = None;
        state.draft.clear();
        state.selected = None;
        state.entry.clear();
    }
    if k.just_pressed(KeyCode::F2) || k.just_pressed(KeyCode::Space) {
        state.focused = true;
        state.entry.clear();
        return;
    }
    if k.just_pressed(KeyCode::KeyF) && !ctrl {
        state.fit_pending = true;
    }
    if k.just_pressed(KeyCode::Enter) {
        state.commit_draft();
    }
    if state.tool != Tool::Select && k.just_pressed(KeyCode::Backspace) {
        state.draft.pop();
    }
    if state.tool == Tool::Select
        && state.grip.is_none()
        && let Some(id) = state.selected
    {
        if k.just_pressed(KeyCode::Delete) || k.just_pressed(KeyCode::Backspace) {
            state.execute(Command::Delete(id));
        }
        let step = if shift { 1. } else { 0.25 };
        let dx = step
            * (f64::from(k.just_pressed(KeyCode::ArrowRight))
                - f64::from(k.just_pressed(KeyCode::ArrowLeft)));
        let dy = step
            * (f64::from(k.just_pressed(KeyCode::ArrowUp))
                - f64::from(k.just_pressed(KeyCode::ArrowDown)));
        if dx != 0. || dy != 0. {
            state.execute(Command::Transform {
                id,
                transform: Similarity2::translation(dx, dy),
            });
        }
        if !ctrl {
            let rotation = (f64::from(k.just_pressed(KeyCode::KeyQ))
                - f64::from(k.just_pressed(KeyCode::KeyE)))
                * 15_f64.to_radians();
            let scale = if k.just_pressed(KeyCode::BracketLeft) {
                0.9
            } else if k.just_pressed(KeyCode::BracketRight) {
                1.1
            } else {
                1.
            };
            if (rotation != 0. || scale != 1.)
                && let Some(e) = state.model.get(id)
            {
                let points = e.shape.snap_points();
                let pivot = if let Shape::Arc { center, .. } = &e.shape {
                    *center
                } else {
                    let origin = points[0];
                    origin.offset(
                        points.iter().map(|p| p.x - origin.x).sum::<f64>() / points.len() as f64,
                        points.iter().map(|p| p.y - origin.y).sum::<f64>() / points.len() as f64,
                    )
                };
                state.execute(Command::Transform {
                    id,
                    transform: Similarity2 {
                        pivot,
                        translation: Point2::default(),
                        rotation,
                        scale,
                    },
                });
            }
        }
    }
    state.cursor = None;
    state.snap = None;
    for (view, camera, global, mut transform, mut projection, orbit) in &mut cameras {
        let Some(cursor) = p else {
            continue;
        };
        let Some(rect) = camera.logical_viewport_rect() else {
            continue;
        };
        if !rect.contains(cursor) {
            continue;
        }
        let mut hit_local = None;
        if let Ok(ray) = camera.viewport_to_world(global, cursor) {
            let d = ray.direction.y;
            if d.abs() > 1e-5 {
                let t = -ray.origin.y / d;
                if t >= 0. {
                    let hit = ray.get_point(t);
                    hit_local = Some(hit);
                    let frame = state.model.frame();
                    if let Some(world) = frame.from_render(hit.to_array()) {
                        let project = |p: Point2| {
                            frame
                                .to_render(p, 0.)
                                .and_then(|p| {
                                    camera.world_to_viewport(global, Vec3::from_array(p)).ok()
                                })
                                .map(|p| [f64::from(p.x), f64::from(p.y)])
                        };
                        let pointer = [f64::from(cursor.x), f64::from(cursor.y)];
                        let close = if state.tool == Tool::Polygon && state.draft.len() >= 3 {
                            state.draft.first().copied()
                        } else {
                            None
                        };
                        state.cursor = Some(if state.ortho && state.tool != Tool::Select {
                            if let Some(last) = state.draft.last() {
                                if (world.x - last.x).abs() >= (world.y - last.y).abs() {
                                    Point2::new(world.x, last.y)
                                } else {
                                    Point2::new(last.x, world.y)
                                }
                            } else {
                                world
                            }
                        } else {
                            world
                        });
                        if state.tool != Tool::Select || state.grip.is_some() {
                            state.snap = precision::snap(
                                state.model.shapes(),
                                world,
                                pointer,
                                frame.origin,
                                state.snap_options,
                                state.grip.map(|g| g.0),
                                close,
                                project,
                            );
                        }
                        if input.mouse.just_pressed(MouseButton::Left) {
                            let at = state.snap.map_or_else(
                                || {
                                    if state.ortho && state.tool != Tool::Select {
                                        if let Some(last) = state.draft.last() {
                                            let dx = world.x - last.x;
                                            let dy = world.y - last.y;
                                            if dx.abs() >= dy.abs() {
                                                Point2::new(world.x, last.y)
                                            } else {
                                                Point2::new(last.x, world.y)
                                            }
                                        } else {
                                            world
                                        }
                                    } else {
                                        world
                                    }
                                },
                                |s| s.at,
                            );
                            if state.grip.is_some() {
                                if let Err(e) = state.move_grip(at) {
                                    state.status = e;
                                }
                            } else if state.tool == Tool::Select {
                                let grip = state.selected.and_then(|id| {
                                    state.model.get(id).and_then(|e| {
                                        precision::grips(&e.shape)
                                            .into_iter()
                                            .enumerate()
                                            .filter_map(|(i, p)| {
                                                precision::candidate(
                                                    p,
                                                    Some(id),
                                                    Kind::Vertex,
                                                    pointer,
                                                    &project,
                                                )
                                                .map(|c| (i, c.pixels))
                                            })
                                            .min_by(|a, b| a.1.total_cmp(&b.1))
                                            .map(|(i, _)| (id, i))
                                    })
                                });
                                if let Some(g) = grip {
                                    state.grip = Some(g);
                                    state.status="Вершина активна | укажите точку или F2 для ввода (Esc — отмена)".into();
                                } else {
                                    let id = precision::pick(
                                        state.model.shapes(),
                                        world,
                                        pointer,
                                        project,
                                    );
                                    state.select(id);
                                }
                            } else {
                                state.click(at);
                            }
                        }
                    }
                }
            }
        }
        let delta = input.motion.delta;
        let zoom = (-input.scroll.delta.y * 0.12).exp().clamp(0.3, 3.);
        if *view == View::Top {
            if let Projection::Orthographic(o) = &mut *projection {
                let before = o.scale;
                let ratio = o.area.height() / rect.height().max(1.);
                if input.scroll.delta.y != 0. {
                    o.scale = (before * zoom).clamp(0.01, 100.);
                    if let Some(hit) = hit_local {
                        let factor = 1. - o.scale / before;
                        let dx = (hit.x - transform.translation.x) * factor;
                        let dz = (hit.z - transform.translation.z) * factor;
                        transform.translation.x += dx;
                        transform.translation.z += dz;
                    }
                }
                if input.mouse.pressed(MouseButton::Right) {
                    transform.translation.x -= delta.x * ratio;
                    transform.translation.z -= delta.y * ratio;
                }
            }
        } else if input.mouse.pressed(MouseButton::Right) || input.scroll.delta.y != 0. {
            let (yaw, pitch, _) = transform.rotation.to_euler(EulerRot::YXZ);
            let distance = ((transform.translation - orbit.0).length() * zoom).clamp(2., 1000.);
            if input.mouse.pressed(MouseButton::Right) {
                transform.rotation = Quat::from_euler(
                    EulerRot::YXZ,
                    yaw - delta.x * 0.004,
                    (pitch - delta.y * 0.004).clamp(-1.5, -0.1),
                    0.,
                );
            }
            transform.translation = orbit.0 - transform.forward() * distance;
        }
    }
}

#[derive(Default)]
struct MeshParts {
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
}
impl MeshParts {
    fn vertex(&mut self, p: [f32; 3]) -> u32 {
        let i = self.positions.len() as u32;
        self.positions.push(p);
        i
    }
    fn segment(&mut self, a: [f32; 3], b: [f32; 3], width: f32) {
        let dx = b[0] - a[0];
        let dz = b[2] - a[2];
        let l = dx.hypot(dz);
        if l < 1e-6 {
            return;
        }
        let (nx, nz) = (-dz / l * width / 2.0, dx / l * width / 2.0);
        let i = self.vertex([a[0] + nx, a[1], a[2] + nz]);
        self.vertex([a[0] - nx, a[1], a[2] - nz]);
        self.vertex([b[0] - nx, b[1], b[2] - nz]);
        self.vertex([b[0] + nx, b[1], b[2] + nz]);
        self.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    fn into_mesh(self) -> Mesh {
        let normals = vec![[0.0, 1.0, 0.0]; self.positions.len()];
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}
fn shape_mesh(s: &Shape, f: LocalFrame) -> Option<Mesh> {
    let mut m = MeshParts::default();
    match s {
        Shape::Point { at } => {
            let p = f.to_render(*at, 0.04)?;
            m.segment([p[0] - 0.45, p[1], p[2]], [p[0] + 0.45, p[1], p[2]], 0.35);
            m.segment([p[0], p[1], p[2] - 0.45], [p[0], p[1], p[2] + 0.45], 0.35);
        }
        Shape::Polygon { vertices } => {
            let indices = triangulate(vertices).ok()?;
            for &v in vertices {
                m.vertex(f.to_render(v, 0.015)?);
            }
            m.indices.extend(indices.into_iter().map(|i| i as u32));
        }
        _ => {
            let contour = s.contour(TOLERANCE_M).ok()?;
            for pair in contour.windows(2) {
                m.segment(
                    f.to_render(pair[0], 0.035)?,
                    f.to_render(pair[1], 0.035)?,
                    0.24,
                );
            }
        }
    }
    Some(m.into_mesh())
}
fn render_deltas(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    palette: Res<Palette>,
    mut state: ResMut<CadState>,
    mut rendered: ResMut<Rendered>,
) {
    if state.rebuild {
        for (_, (e, h)) in std::mem::take(&mut rendered.items) {
            commands.entity(e).despawn();
            meshes.remove(h.id());
        }
        state.pending = state
            .model
            .entities()
            .map(|(id, e)| Delta {
                revision: state.model.revision(),
                id,
                entity: Some(e.clone()),
                site_changed: false,
            })
            .collect();
        state.rebuild = false;
    }
    for delta in std::mem::take(&mut state.pending) {
        if let Some((e, h)) = rendered.items.remove(&delta.id) {
            commands.entity(e).despawn();
            meshes.remove(h.id());
        }
        if let Some(e) = delta.entity {
            if let Some(mesh) = shape_mesh(&e.shape, state.model.frame()) {
                let h = meshes.add(mesh);
                let mat = if state.selected == Some(delta.id) {
                    palette.selected.clone()
                } else if matches!(e.shape, Shape::Polygon { .. }) {
                    palette.fill.clone()
                } else {
                    palette.line.clone()
                };
                let r = commands
                    .spawn((
                        Name::new(format!("CAD {}", delta.id)),
                        Mesh3d(h.clone()),
                        MeshMaterial3d(mat),
                    ))
                    .id();
                rendered.items.insert(delta.id, (r, h));
            } else {
                state.status =
                    format!("Объект {} превышает точность или лимит отрисовки", delta.id);
            }
        }
    }
    if rendered.highlight != state.selected {
        for id in [rendered.highlight, state.selected].into_iter().flatten() {
            if let Some((e, _)) = rendered.items.get(&id) {
                let mat = if state.selected == Some(id) {
                    palette.selected.clone()
                } else if state
                    .model
                    .get(id)
                    .is_some_and(|e| matches!(e.shape, Shape::Polygon { .. }))
                {
                    palette.fill.clone()
                } else {
                    palette.line.clone()
                };
                commands.entity(*e).insert(MeshMaterial3d(mat));
            }
        }
        rendered.highlight = state.selected;
    }
}
fn preview(state: Res<CadState>, mut gizmos: Gizmos) {
    let f = state.model.frame();
    let amber = Color::WHITE;
    let mut draw = |points: &[Point2], closed: bool, color: Color| {
        let segs = points.windows(2).map(|p| (p[0], p[1])).chain(if closed {
            points.last().zip(points.first()).map(|(a, b)| (*a, *b))
        } else {
            None
        });
        for (a, b) in segs {
            if let (Some(a), Some(b)) = (f.to_render(a, 0.12), f.to_render(b, 0.12)) {
                gizmos.line(Vec3::from_array(a), Vec3::from_array(b), color);
            }
        }
    };
    for (id, s) in state.model.shapes() {
        if let Shape::Polygon { vertices } = s {
            draw(
                vertices,
                true,
                if Some(id) == state.selected {
                    amber
                } else {
                    Color::srgb(0.68, 0.68, 0.68)
                },
            );
        }
    }
    let target = if state.focused && !state.entry.is_empty() {
        precision::coordinate(&state.entry, state.base()).ok()
    } else {
        state.snap.map(|s| s.at).or(state.cursor)
    };
    if let Some((id, index)) = state.grip
        && let Some(e) = state.model.get(id)
        && let Some(p) = target
    {
        if let Ok(candidate) = precision::replace_grip(&e.shape, index, p)
            && let Ok(points) = candidate.contour(0.01)
        {
            draw(&points, false, amber);
        }
    } else if !state.draft.is_empty() {
        let mut draft = state.draft.clone();
        if let Some(p) = target {
            draft.push(p);
        }
        if state.tool == Tool::Arc
            && let Some(shape) = state.current_shape(draft.clone())
            && let Ok(points) = shape.contour(0.01)
        {
            draw(&points, false, amber);
        } else {
            let closed = state.tool == Tool::Polygon && draft.len() >= 3;
            draw(&draft, closed, amber);
        }
    }
}

fn demo_capture(
    mut commands: Commands,
    config: Res<CadConfig>,
    state: Res<CadState>,
    target: Option<Res<DemoTarget>>,
    rendered: Res<Rendered>,
    mut frames: Local<usize>,
    mut exit: MessageWriter<AppExit>,
) {
    if !config.demo {
        return;
    }
    if state.status.starts_with("ОШИБКА ДЕМО") {
        eprintln!("{}", state.status);
        exit.write(AppExit::error());
        return;
    }
    *frames += 1;
    if *frames == 20 {
        if rendered.items.len() != 4 || rendered.items.len() != state.model.entities().count() {
            eprintln!("CAD demo did not render all four entities");
            exit.write(AppExit::error());
            return;
        }
        if let Some(target) = target {
            let png = config.path.with_extension("png");
            commands.spawn(Screenshot::image(target.0.clone())).observe(
                move |shot: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                    let result = shot
                        .image
                        .clone()
                        .try_into_dynamic()
                        .map_err(|e| e.to_string())
                        .and_then(|image| image.save(&png).map_err(|e| e.to_string()));
                    match result {
                        Ok(()) => {
                            println!("CAD demo saved verified capture: {}", png.display());
                            exit.write(AppExit::Success);
                        }
                        Err(e) => {
                            eprintln!("CAD capture failed: {e}");
                            exit.write(AppExit::error());
                        }
                    }
                },
            );
        }
    }
    if *frames > 120 {
        eprintln!("CAD demo screenshot timeout");
        exit.write(AppExit::error());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_demo_via_same_state_machine() {
        let mut s = CadState::new(new_project());
        s.tool = Tool::Polyline;
        s.click(Point2::new(0.0, 0.0));
        s.click(Point2::new(2.0, 1.0));
        s.commit_draft();
        let id = s.selected.unwrap();
        assert_eq!(s.model.entities().count(), 1);
        assert!(s.draft.is_empty());
        let before = s.model.get(id).cloned();
        s.execute(Command::Transform {
            id,
            transform: Similarity2::translation(1.0, 0.0),
        });
        assert_ne!(before, s.model.get(id).cloned());
        s.history(false);
        assert_eq!(before, s.model.get(id).cloned());
        s.history(true);
        assert_ne!(before, s.model.get(id).cloned());
        assert_eq!(s.pending.len(), 4);
        assert!(shape_mesh(&s.model.get(id).unwrap().shape, s.model.frame()).is_some());
    }
    #[test]
    fn paired_viewports_cover_even_and_odd_sizes() {
        for x in [1920, 1921] {
            let size = UVec2::new(x, 1080);
            let l = viewport(View::Top, size, 1.);
            let r = viewport(View::Perspective, size, 1.);
            assert_eq!(l.physical_position.x, 0);
            assert_eq!(l.physical_size.x, r.physical_position.x);
            assert_eq!(l.physical_size.x + r.physical_size.x, x);
        }
    }
    #[test]
    fn exact_linked_cad_edit_history_and_save() {
        use project::Artifact;
        let origin = Point2::new(500_000., 6_000_000.);
        let mut state = CadState::new(
            Project::new(
                Crs::Projected {
                    authority: "EPSG".into(),
                    code: "32638".into(),
                },
                origin,
            )
            .unwrap(),
        );
        let note = state
            .model
            .execute(Command::Append(Artifact::Note {
                text: "Garden".into(),
            }))
            .unwrap()
            .id;
        state.set_tool(Tool::Polygon);
        state.focused = true;
        // Digit keys inside the entry are text, not tool shortcuts. Same dispatch as native keyboard events.
        state.entry_key(KeyCode::Digit5, false, Some("500000;6000000"));
        state.entry_key(KeyCode::Enter, false, None);
        for p in ["@30000mm;0", "@0;30m", "@-30;0", "500000;6000000"] {
            state.entry = p.into();
            state.submit_entry().unwrap();
        }
        let polygon = state.selected.unwrap();
        assert_eq!(state.model.get(polygon).unwrap().shape.area(), Some(900.));
        let linked = state
            .model
            .execute(Command::Append(Artifact::Concept {
                note,
                geometry: polygon,
            }))
            .unwrap()
            .id;
        state
            .model
            .execute(Command::Append(Artifact::Detail {
                concept: linked,
                material: "stone".into(),
            }))
            .unwrap();
        let records = state.model.records().to_vec();
        state.set_tool(Tool::Select);
        state.select(Some(polygon));
        state.grip = Some((polygon, 1));
        let rev = state.model.revision();
        state.entry = "500000;6000030".into();
        assert!(state.submit_entry().is_err());
        assert_eq!(state.model.revision(), rev);
        state.entry = "@2500mm;0".into();
        state.submit_entry().unwrap();
        assert_eq!(state.model.get(polygon).unwrap().shape.area(), Some(937.5));
        assert_eq!(state.model.records(), records);
        state.history(false);
        assert_eq!(state.model.get(polygon).unwrap().shape.area(), Some(900.));
        state.history(true);
        let path = std::env::temp_dir().join(format!(
            "cad-linked-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        state.save(&path);
        let saved = state.model.to_json().unwrap();
        state.execute(Command::Transform {
            id: polygon,
            transform: Similarity2::translation(0.001, 0.),
        });
        let changed = state.model.to_json().unwrap();
        assert_ne!(saved, changed);
        state.open(&path);
        assert_eq!(state.model.to_json().unwrap(), changed);
        state.open(&path);
        assert_eq!(state.model.to_json().unwrap(), saved);
        let data = dxf::export_ascii(&state.model).unwrap();
        let decoded = dxf::import_ascii(&data, None).unwrap();
        assert_eq!(decoded.shapes[0].area(), Some(937.5));
        std::fs::remove_file(path).unwrap();
    }
}
