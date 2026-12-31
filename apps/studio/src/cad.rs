//! Sprint 2 desktop CAD lab. Model commands own edits; shared meshes feed both viewports.
use bevy::{
    app::ScheduleRunnerPlugin,
    asset::RenderAssetUsages,
    camera::{RenderTarget, ScalingMode, Viewport},
    core_pipeline::tonemapping::Tonemapping,
    ecs::system::SystemParam,
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    mesh::Indices,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::{PrimitiveTopology, TextureFormat},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::{ExitCondition, PrimaryWindow, WindowResolution},
    winit::WinitPlugin,
};
use geometry::{Point2, Shape, Similarity2, TOLERANCE_M, triangulate};
use project::{Command, Crs, Delta, EntityId, Project, dxf};
use spatial::{LocalFrame, Snap};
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
struct Hud;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Select,
    Point,
    Polyline,
    Arc,
    Polygon,
}
#[derive(Resource)]
struct CadState {
    model: Project,
    tool: Tool,
    draft: Vec<Point2>,
    selected: Option<EntityId>,
    cursor: Option<Point2>,
    snap: Option<Snap>,
    pending: Vec<Delta>,
    rebuild: bool,
    status: String,
}
impl CadState {
    fn new(model: Project) -> Self {
        Self {
            model,
            tool: Tool::Select,
            draft: vec![],
            selected: None,
            cursor: None,
            snap: None,
            pending: vec![],
            rebuild: true,
            status: "Ready".into(),
        }
    }
    fn execute(&mut self, c: Command) {
        match self.model.execute(c) {
            Ok(d) => {
                self.selected = d.entity.as_ref().map(|_| d.id);
                self.status = format!("Revision {} | entity {}", d.revision, d.id);
                self.pending.push(d);
            }
            Err(e) => self.status = format!("Rejected: {e}"),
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
                    "{} | rev {}",
                    if redo { "Redo" } else { "Undo" },
                    d.revision
                );
                self.pending.push(d);
            }
            Ok(None) => self.status = "Nothing to change".into(),
            Err(e) => self.status = e.to_string(),
        }
    }
    fn commit_draft(&mut self) {
        let v = self.draft.clone();
        let shape = match self.tool {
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
        };
        if let Some(shape) = shape {
            let rev = self.model.revision();
            self.execute(Command::Add(shape));
            if self.model.revision() != rev {
                self.draft.clear();
            }
        }
    }
    fn click(&mut self, p: Point2) {
        match self.tool {
            Tool::Select => {
                self.selected = spatial::pick(self.model.shapes(), p, 0.8);
                self.status = self
                    .selected
                    .map(|id| format!("Selected {id}"))
                    .unwrap_or("Selection cleared".into());
            }
            Tool::Point => self.execute(Command::Add(Shape::Point { at: p })),
            Tool::Polyline | Tool::Polygon | Tool::Arc => {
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
            name: "Local metres".into(),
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
fn viewport(view: View, size: UVec2) -> Viewport {
    let half = size.x.max(2) / 2;
    let (left, width) = if view == View::Top {
        (0, half)
    } else {
        (half, size.x.max(2) - half)
    };
    Viewport {
        physical_position: UVec2::new(left, 0),
        physical_size: UVec2::new(width, size.y.max(1)),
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
                title: "LNDSCPTHAT | CAD Lab 02".into(),
                resolution: WindowResolution::new(1920, 1080),
                ..default()
            }),
            ..default()
        }));
    }
    app.insert_resource(config)
        .insert_resource(CadState::new(model))
        .init_resource::<Rendered>()
        .insert_resource(ClearColor(Color::srgb(0.10, 0.13, 0.15)))
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                resize_views,
                handle_input,
                render_deltas,
                preview,
                update_hud,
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
    config: Res<CadConfig>,
    mut state: ResMut<CadState>,
) {
    commands.insert_resource(Palette {
        line: mats.add(material(Color::srgb(0.19, 0.84, 0.94))),
        fill: mats.add(material(Color::srgb(0.16, 0.39, 0.35))),
        selected: mats.add(material(Color::srgb(1.0, 0.65, 0.20))),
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
            Camera3d::default(),
            Camera {
                order: if view == View::Top { 0 } else { 1 },
                viewport: Some(viewport(view, UVec2::new(1920, 1080))),
                ..default()
            },
            proj,
            Transform::from_translation(eye).looking_at(Vec3::ZERO, up),
            Tonemapping::AcesFitted,
        ));
        if let Some(t) = &target {
            cam.insert(RenderTarget::Image(t.clone().into()));
        }
        let id = cam.id();
        if !config.demo {
            commands.spawn((
                UiTargetCamera(id),
                Text::new(if view == View::Top {
                    "TOP | Plan, metres"
                } else {
                    "3D | Shared model"
                }),
                TextFont {
                    font_size: FontSize::Px(19.0),
                    ..default()
                },
                TextColor(Color::WHITE),
                Node {
                    position_type: PositionType::Absolute,
                    top: px(14),
                    left: px(14),
                    padding: UiRect::all(px(8)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.03, 0.06, 0.08, 0.8)),
            ));
        }
        if view == View::Top && !config.demo {
            commands.spawn((
                UiTargetCamera(id),
                Hud,
                Text::new("CAD LAB"),
                TextFont {
                    font_size: FontSize::Px(15.0),
                    ..default()
                },
                TextColor(Color::WHITE),
                Node {
                    position_type: PositionType::Absolute,
                    bottom: px(14),
                    left: px(14),
                    padding: UiRect::all(px(10)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.03, 0.06, 0.08, 0.85)),
            ));
        }
    }
    commands.spawn((
        Name::new("Grid plane"),
        Mesh3d(meshes.add(Plane3d::default().mesh().size(110.0, 110.0))),
        MeshMaterial3d(mats.add(material(Color::srgb(0.17, 0.21, 0.23)))),
        Transform::from_xyz(0.0, -0.05, 0.0),
    ));
    let mut grid = MeshParts::default();
    for i in -10..=10 {
        let x = i as f32 * 5.0;
        grid.segment([x, 0.0, -50.0], [x, 0.0, 50.0], 0.025);
        grid.segment([-50.0, 0.0, x], [50.0, 0.0, x], 0.025);
    }
    commands.spawn((
        Mesh3d(meshes.add(grid.into_mesh())),
        MeshMaterial3d(mats.add(material(Color::srgb(0.30, 0.36, 0.38)))),
    ));
    if config.demo
        && let Err(e) = seed_demo(&mut state, &config.path)
    {
        state.status = format!("DEMO ERROR: {e}");
    }
}
fn seed_demo(s: &mut CadState, path: &Path) -> Result<(), String> {
    let p = Point2::new;
    let boundary = Shape::Polygon {
        vertices: vec![
            p(-42.0, -40.0),
            p(42.0, -40.0),
            p(42.0, 40.0),
            p(8.0, 40.0),
            p(-12.0, 27.0),
            p(-42.0, 40.0),
        ],
    };
    s.execute(Command::Add(boundary));
    let id = s
        .model
        .execute(Command::Add(Shape::Polyline {
            vertices: vec![
                p(-34.0, -25.0),
                p(-10.0, -7.0),
                p(10.0, 10.0),
                p(31.0, 30.0),
            ],
        }))
        .map_err(|e| e.to_string())?
        .id;
    s.model
        .execute(Command::Transform {
            id,
            transform: Similarity2::translation(2.0, 0.0),
        })
        .map_err(|e| e.to_string())?;
    let moved = s.model.get(id).cloned();
    s.model.undo().map_err(|e| e.to_string())?;
    s.model.redo().map_err(|e| e.to_string())?;
    if moved != s.model.get(id).cloned() {
        return Err("history mismatch".into());
    }
    s.model
        .execute(Command::Add(Shape::Arc {
            center: p(17.0, -15.0),
            radius: 12.0,
            start: 0.0,
            sweep: 2.7,
        }))
        .map_err(|e| e.to_string())?;
    s.model
        .execute(Command::Add(Shape::Point { at: p(-23.0, 15.0) }))
        .map_err(|e| e.to_string())?;
    save_project(&s.model, path)?;
    let json = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let reopened = Project::from_json(&json).map_err(|e| e.to_string())?;
    if reopened.to_json().map_err(|e| e.to_string())?
        != s.model.to_json().map_err(|e| e.to_string())?
    {
        return Err("save/reopen mismatch".into());
    }
    s.model = reopened;
    s.rebuild = true;
    s.pending.clear();
    s.selected = Some(id);
    s.status = "Demo round-trip verified".into();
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
            let new = viewport(*view, w.physical_size());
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
    )>,
    config: Res<CadConfig>,
) {
    let Some(w) = window else {
        return;
    };
    let k = &input.keys;
    let p = w.cursor_position();
    let ctrl = k.pressed(KeyCode::ControlLeft) || k.pressed(KeyCode::SuperLeft);
    if ctrl && k.just_pressed(KeyCode::KeyZ) {
        state.history(k.pressed(KeyCode::ShiftLeft));
    } else if ctrl && k.just_pressed(KeyCode::KeyY) {
        state.history(true);
    }
    if ctrl && k.just_pressed(KeyCode::KeyS) {
        state.status = match save_project(&state.model, &config.path) {
            Ok(()) => format!("Saved {}", config.path.display()),
            Err(e) => format!("Save error: {e}"),
        };
    }
    if ctrl && k.just_pressed(KeyCode::KeyO) {
        match std::fs::read_to_string(&config.path)
            .map_err(|e| e.to_string())
            .and_then(|s| Project::from_json(&s).map_err(|e| e.to_string()))
        {
            Ok(m) => {
                *state = CadState::new(m);
                state.status = "Project reopened".into();
            }
            Err(e) => state.status = format!("Open error: {e}"),
        }
    }
    if ctrl && k.just_pressed(KeyCode::KeyE) {
        let path = config.path.with_extension("dxf");
        state.status = match dxf::export_ascii(&state.model)
            .and_then(|s| std::fs::write(&path, s).map_err(|e| e.to_string()))
        {
            Ok(()) => format!("DXF exported {}", path.display()),
            Err(e) => e,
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
                state.status = format!("DXF imported {n}, warnings {}", i.warnings.len());
            }
            Err(e) => state.status = e,
        }
    }
    if let Some((_, tool)) = [
        (KeyCode::Digit1, Tool::Select),
        (KeyCode::Digit2, Tool::Point),
        (KeyCode::Digit3, Tool::Polyline),
        (KeyCode::Digit4, Tool::Arc),
        (KeyCode::Digit5, Tool::Polygon),
    ]
    .into_iter()
    .find(|(key, _)| k.just_pressed(*key))
    {
        state.tool = tool;
        state.draft.clear();
    }
    if k.just_pressed(KeyCode::Escape) {
        state.draft.clear();
        state.selected = None;
    }
    if k.just_pressed(KeyCode::Enter) {
        state.commit_draft();
    }
    if let Some(id) = state.selected {
        if k.just_pressed(KeyCode::Delete) || k.just_pressed(KeyCode::Backspace) {
            state.execute(Command::Delete(id));
            state.selected = None;
        }
        let step = if k.pressed(KeyCode::ShiftLeft) {
            1.0
        } else {
            0.25
        };
        let dx = step
            * (f64::from(k.just_pressed(KeyCode::ArrowRight))
                - f64::from(k.just_pressed(KeyCode::ArrowLeft)));
        let dy = step
            * (f64::from(k.just_pressed(KeyCode::ArrowUp))
                - f64::from(k.just_pressed(KeyCode::ArrowDown)));
        if dx != 0.0 || dy != 0.0 {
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
                1.0
            };
            if (rotation != 0.0 || scale != 1.0)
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
    for (view, camera, global, mut transform, mut projection) in &mut cameras {
        let Some(cursor) = p else {
            continue;
        };
        let Some(rect) = camera.logical_viewport_rect() else {
            continue;
        };
        if cursor.x < rect.min.x
            || cursor.x >= rect.max.x
            || cursor.y < rect.min.y
            || cursor.y >= rect.max.y
        {
            continue;
        }
        if let Ok(ray) = camera.viewport_to_world(global, cursor) {
            let d = ray.direction.y;
            if d.abs() > 1e-5 {
                let t = -ray.origin.y / d;
                if t >= 0.0 {
                    let hit = ray.get_point(t);
                    if let Some(world) = state.model.frame().from_render(hit.to_array()) {
                        state.cursor = Some(world);
                        state.snap = spatial::snap(state.model.shapes(), world, 0.8);
                        if input.mouse.just_pressed(MouseButton::Left) {
                            let at = state.snap.map(|s| s.at).unwrap_or(world);
                            state.click(at);
                        }
                    }
                }
            }
        }
        let delta = input.motion.delta;
        let zoom = (-input.scroll.delta.y * 0.12).exp().clamp(0.3, 3.0);
        if *view == View::Top {
            if let Projection::Orthographic(ortho) = &mut *projection {
                ortho.scale = (ortho.scale * zoom).clamp(0.1, 10.0);
                if input.mouse.pressed(MouseButton::Right) {
                    transform.translation.x -= delta.x * 0.12 * ortho.scale;
                    transform.translation.z -= delta.y * 0.12 * ortho.scale;
                }
            }
        } else {
            let (yaw, pitch, _) = transform.rotation.to_euler(EulerRot::YXZ);
            let distance = (transform.translation.length() * zoom).clamp(20.0, 350.0);
            if input.mouse.pressed(MouseButton::Right) {
                transform.rotation = Quat::from_euler(
                    EulerRot::YXZ,
                    yaw - delta.x * 0.004,
                    (pitch - delta.y * 0.004).clamp(-1.5, -0.1),
                    0.0,
                );
            }
            transform.translation = -transform.forward() * distance;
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
                state.status = format!(
                    "Entity {} outside render precision or tessellation budget",
                    delta.id
                );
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
    let gray = Color::srgb(0.9, 0.9, 0.7);
    for pair in state.draft.windows(2) {
        if let (Some(a), Some(b)) = (f.to_render(pair[0], 0.1), f.to_render(pair[1], 0.1)) {
            gizmos.line(Vec3::from_array(a), Vec3::from_array(b), gray);
        }
    }
    if let Some(p) = state.snap.map(|s| s.at).or(state.cursor)
        && let Some(a) = f.to_render(p, 0.11)
    {
        let v = Vec3::from_array(a);
        if state.snap.is_some() {
            gizmos.line(
                v - Vec3::X * 0.45,
                v + Vec3::X * 0.45,
                Color::srgb(1.0, 0.5, 0.0),
            );
            gizmos.line(
                v - Vec3::Z * 0.45,
                v + Vec3::Z * 0.45,
                Color::srgb(1.0, 0.5, 0.0),
            );
        }
        if let Some(last) = state.draft.last().and_then(|p| f.to_render(*p, 0.1)) {
            gizmos.line(Vec3::from_array(last), v, gray);
        }
    }
}
fn update_hud(state: Res<CadState>, hud: Option<Single<&mut Text, With<Hud>>>) {
    if let Some(mut text) = hud {
        let area = state
            .selected
            .and_then(|id| state.model.get(id))
            .and_then(|e| e.shape.area())
            .map(|a| format!(" | area {a:.3} m²"))
            .unwrap_or_default();
        let cursor = state
            .cursor
            .map(|p| format!(" | X {:.3} Y {:.3}", p.x, p.y))
            .unwrap_or_default();
        **text = Text::new(format!(
            "1 Select  2 Point  3 Polyline  4 Arc  5 Polygon\nEnter finish | Esc cancel | Arrows move, Q/E rotate, [ ] scale | Ctrl/Cmd+Z/Y undo/redo\nCtrl/Cmd+S/O save/open | I/E DXF | RMB/scroll camera\n{:?} | {} entities | snap {}{area}{cursor}\n{}",
            state.tool,
            state.model.entities().count(),
            state.snap.is_some(),
            state.status
        ));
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
    if state.status.starts_with("DEMO ERROR") {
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
            let l = viewport(View::Top, size);
            let r = viewport(View::Perspective, size);
            assert_eq!(l.physical_position.x, 0);
            assert_eq!(l.physical_size.x, r.physical_position.x);
            assert_eq!(l.physical_size.x + r.physical_size.x, x);
        }
    }
}
