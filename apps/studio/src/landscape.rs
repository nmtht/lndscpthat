//! Bevy view of the authoritative site model. Render entities are disposable derived data.
#[path = "graph_field.rs"]
mod graph_field;
#[path = "graph_ui.rs"]
mod graph_ui;
use bevy::{
    app::ScheduleRunnerPlugin,
    asset::RenderAssetUsages,
    camera::{Exposure, RenderTarget, ScalingMode},
    core_pipeline::tonemapping::Tonemapping,
    ecs::system::SystemParam,
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    light::{
        Atmosphere, AtmosphereEnvironmentMapLight, CascadeShadowConfigBuilder, GlobalAmbientLight,
        SunDisk, atmosphere::ScatteringMedium, light_consts::lux,
    },
    mesh::Indices,
    pbr::AtmosphereSettings,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::{PrimitiveTopology, TextureFormat},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::{ExitCondition, PrimaryWindow, WindowResolution},
    winit::WinitPlugin,
};
use project::{
    Command, Project,
    site::{SiteSnapshot, reference_project},
};
use spatial::LocalFrame;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use terrain::{Sample, slope_weights};
use vegetation::{Lod, LodThresholds, PlantInstance, PlantKind, wind_angle};

#[derive(Resource)]
pub struct Config {
    pub path: PathBuf,
    pub demo: bool,
    pub graph: bool,
    pub integrated: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DesignMode {
    Conceptual,
    Realistic,
    Technical,
}
impl DesignMode {
    fn label(self) -> &'static str {
        match self {
            Self::Conceptual => "Концепция",
            Self::Realistic => "Реалистичный",
            Self::Technical => "Технический",
        }
    }
}
#[derive(Resource)]
struct ViewFont(Handle<Font>);
#[derive(Resource)]
struct State {
    model: Project,
    slope: bool,
    dirty: bool,
    serial: u64,
    last_trees: Vec<PlantInstance>,
    field_preview: bool,
    mode: DesignMode,
    selected: usize,
    status: String,
    counts: [usize; 3],
}
impl State {
    fn invalidate(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.dirty = true;
    }

    fn edit(&mut self, height: f64, trees: f64, grass: f64) {
        let mut settings = self.model.site().expect("site validated").clone();
        let sample = settings.terrain.samples[self.selected];
        match settings
            .terrain
            .with_height(self.selected, sample.elevation + height)
        {
            Ok(t) => settings.terrain = t,
            Err(e) => {
                warn!("Terrain edit error: {e}");
                self.status = "Ошибка изменения рельефа".into();
                return;
            }
        }
        settings.trees.density = (settings.trees.density + trees).clamp(0.0, 1.0);
        settings.grass.density = (settings.grass.density + grass).clamp(0.0, 1.0);
        match self
            .model
            .execute(Command::SetSite(Some(Box::new(settings))))
        {
            Ok(_) => {
                self.invalidate();
                self.status = "Исходные данные участка изменены".into();
            }
            Err(e) => {
                warn!("Site edit error: {e}");
                self.status = "Ошибка изменения участка".into();
            }
        }
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = self.model.to_json().map_err(|e| e.to_string())?;
        std::fs::write(path, &json).map_err(|e| e.to_string())?;
        let reopened =
            Project::from_json(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if reopened.to_json().map_err(|e| e.to_string())? != json {
            return Err("Проект после повторного чтения отличается".into());
        }
        Ok(())
    }
}
#[derive(Component)]
struct LandscapeItem;
#[derive(Component)]
struct LandscapeCamera;
#[derive(Component)]
struct Hud;
#[derive(Component)]
struct SampleMarker;
#[derive(Component)]
struct PlantView {
    plant: PlantInstance,
    base: Vec3,
    lod: Lod,
    trunk: bool,
}
#[derive(Resource)]
struct Palette {
    terrain: Handle<StandardMaterial>,
    path: Handle<StandardMaterial>,
    tree: Handle<StandardMaterial>,
    trunk: Handle<StandardMaterial>,
    grass: Handle<StandardMaterial>,
    tree_mesh: [Handle<Mesh>; 3],
    grass_mesh: [Handle<Mesh>; 3],
    trunk_mesh: Handle<Mesh>,
}
#[derive(Resource)]
struct DemoTarget(Handle<Image>);
#[derive(Resource)]
struct Orbit {
    yaw: f32,
    pitch: f32,
    distance: f32,
    center: Vec3,
    top: bool,
}
impl Orbit {
    fn transform(&self) -> Transform {
        if self.top {
            return Transform::from_translation(self.center + Vec3::Y * self.distance)
                .looking_at(self.center, Vec3::NEG_Z);
        }
        let d = Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.cos() * self.pitch.cos(),
        );
        Transform::from_translation(self.center + d * self.distance)
            .looking_at(self.center, Vec3::Y)
    }
}
pub fn run(config: Config) -> AppExit {
    let model = if !config.demo && config.path.exists() {
        std::fs::read_to_string(&config.path)
            .map_err(|e| e.to_string())
            .and_then(|s| Project::from_json(&s).map_err(|e| e.to_string()))
    } else if config.integrated {
        project::exchange::fixture_project()
    } else {
        reference_project().map_err(|e| e.to_string())
    };
    let model = match model {
        Ok(p) if p.site().is_some() => p,
        Ok(_) => {
            eprintln!("Project has no terrain/site settings");
            return AppExit::error();
        }
        Err(e) => {
            eprintln!("Project open failed: {e}");
            return AppExit::error();
        }
    };
    let selected = model.site().unwrap().terrain.samples.len() / 2;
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
                title: "landscapethat | Ландшафт 03".into(),
                resolution: WindowResolution::new(1920, 1080),
                ..default()
            }),
            ..default()
        }));
    }
    let graph_mode = config.graph;
    let integrated = config.integrated;
    if graph_mode {
        app.insert_resource(graph_ui::Worker::new());
        graph_field::install(&mut app);
    }
    app.init_resource::<graph_ui::Editor>();
    app.insert_resource(config)
        .insert_resource(State {
            model,
            slope: false,
            dirty: true,
            serial: 0,
            last_trees: Vec::new(),
            field_preview: false,
            mode: if integrated {
                DesignMode::Conceptual
            } else {
                DesignMode::Realistic
            },
            selected,
            status: "Готово".into(),
            counts: [0; 3],
        })
        .insert_resource(Orbit {
            yaw: -0.68,
            pitch: 0.72,
            distance: if integrated { 145.0 } else { 113.0 },
            center: Vec3::ZERO,
            top: false,
        })
        .insert_resource(GlobalAmbientLight::NONE)
        .add_systems(Startup, (setup, graph_ui::setup_panel))
        .add_systems(
            Update,
            (
                select_sample,
                input,
                integrated_demo_camera,
                graph_ui::interact,
                rebuild,
                graph_ui::panel,
                animate_plants,
                marker,
                hud,
                demo,
            )
                .chain(),
        )
        .run()
}
fn mat(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        perceptual_roughness: 0.92,
        metallic: 0.0,
        ..default()
    }
}
fn grass_mesh(cross: bool) -> Mesh {
    let mut positions = vec![[-0.24, 0., 0.], [0.24, 0., 0.], [0.08, 0.65, 0.]];
    let mut normals = vec![[0., 0., 1.]; 3];
    if cross {
        positions.extend([[0., 0., -0.24], [0., 0., 0.24], [0., 0.68, 0.05]]);
        normals.extend([[1., 0., 0.]; 3]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
}
#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut fonts: ResMut<Assets<Font>>,
    mut media: ResMut<Assets<ScatteringMedium>>,
    config: Res<Config>,
    orbit: Res<Orbit>,
) {
    let font = crate::ui_font::load(&mut fonts);
    commands.insert_resource(ViewFont(font.clone()));
    let mut foliage = mat(Color::srgb(0.23, 0.46, 0.16));
    foliage.double_sided = true;
    foliage.cull_mode = None;
    let mut grass = mat(Color::srgb(0.31, 0.52, 0.14));
    grass.double_sided = true;
    grass.cull_mode = None;
    let palette = Palette {
        terrain: mats.add(mat(Color::WHITE)),
        path: mats.add(mat(Color::srgb(0.72, 0.63, 0.47))),
        tree: mats.add(foliage),
        trunk: mats.add(mat(Color::srgb(0.28, 0.18, 0.09))),
        grass: mats.add(grass),
        tree_mesh: [
            meshes.add(Sphere::new(1.0).mesh().uv(14, 9)),
            meshes.add(Sphere::new(1.0).mesh().uv(8, 5)),
            meshes.add(Sphere::new(1.0).mesh().uv(5, 3)),
        ],
        grass_mesh: [
            meshes.add(grass_mesh(true)),
            meshes.add(grass_mesh(false)),
            meshes.add(grass_mesh(false)),
        ],
        trunk_mesh: meshes.add(Cylinder::new(0.15, 2.4)),
    };
    commands.insert_resource(palette);
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            illuminance: lux::RAW_SUNLIGHT,
            ..default()
        },
        Transform::from_xyz(-0.75, 0.9, 0.65).looking_at(Vec3::ZERO, Vec3::Y),
        SunDisk::EARTH,
        CascadeShadowConfigBuilder {
            maximum_distance: 200.,
            first_cascade_far_bound: 35.,
            ..default()
        }
        .build(),
    ));
    commands.spawn(Atmosphere::earth(
        media.add(ScatteringMedium::earth(256, 256)),
    ));
    let mut camera = commands.spawn((
        LandscapeCamera,
        Camera3d::default(),
        orbit.transform(),
        Tonemapping::AcesFitted,
        Exposure { ev100: 13. },
        AtmosphereSettings::default(),
        AtmosphereEnvironmentMapLight::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 54_f32.to_radians(),
            ..default()
        }),
    ));
    if config.demo {
        let mut target = Image::new_target_texture(1920, 1080, TextureFormat::Rgba8UnormSrgb, None);
        target.asset_usage = RenderAssetUsages::RENDER_WORLD;
        let handle = images.add(target);
        camera.insert(RenderTarget::Image(handle.clone().into()));
        commands.insert_resource(DemoTarget(handle));
    } else {
        commands.spawn((
            SampleMarker,
            Mesh3d(meshes.add(Sphere::new(0.35))),
            MeshMaterial3d(mats.add(StandardMaterial {
                base_color: Color::WHITE,
                unlit: true,
                ..default()
            })),
            Transform::default(),
        ));
        commands.spawn((
            Hud,
            Text::new("ЛАНДШАФТ 03"),
            TextFont {
                font: font.clone().into(),
                font_size: FontSize::Px(16.),
                ..default()
            },
            TextColor(Color::WHITE),
            Node {
                position_type: PositionType::Absolute,
                top: px(14),
                left: px(14),
                width: px(500),
                padding: UiRect::all(px(14)),
                ..default()
            },
            BackgroundColor(Color::BLACK),
        ));
    }
}
fn select_sample(
    config: Res<Config>,
    mut state: ResMut<State>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<LandscapeCamera>>,
    buttons: Res<ButtonInput<MouseButton>>,
) {
    if config.demo || !buttons.just_pressed(MouseButton::Left) {
        return;
    }
    let Some(cursor) = window.single().ok().and_then(Window::cursor_position) else {
        return;
    };
    let frame = state.model.frame();
    let selected = state
        .model
        .site()
        .unwrap()
        .terrain
        .samples
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let at = frame.to_render(s.at, s.elevation)?;
            let pos = camera
                .0
                .world_to_viewport(camera.1, Vec3::from_array(at))
                .ok()?;
            Some((i, pos.distance_squared(cursor)))
        })
        .filter(|&(_, d)| d <= 24.0 * 24.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i);
    if let Some(i) = selected {
        state.selected = i;
        state.status = format!("Выбрана точка съёмки #{i}");
    }
}
fn marker(state: Res<State>, mut query: Query<&mut Transform, With<SampleMarker>>) {
    let Ok(mut tf) = query.single_mut() else {
        return;
    };
    let sample = state.model.site().unwrap().terrain.samples[state.selected];
    if let Some(at) = state
        .model
        .frame()
        .to_render(sample.at, sample.elevation + 0.4)
    {
        tf.translation = Vec3::from_array(at);
    }
}
#[derive(SystemParam)]
struct MouseInput<'w> {
    buttons: Res<'w, ButtonInput<MouseButton>>,
    motion: Res<'w, AccumulatedMouseMotion>,
    scroll: Res<'w, AccumulatedMouseScroll>,
}
fn input(
    config: Res<Config>,
    mut state: ResMut<State>,
    mut orbit: ResMut<Orbit>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: MouseInput,
    mut camera: Single<(&mut Transform, &mut Projection), With<LandscapeCamera>>,
) {
    if config.demo {
        return;
    }
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::SuperLeft);
    if config.integrated {
        let mode = if keys.just_pressed(KeyCode::Digit3) {
            Some(DesignMode::Conceptual)
        } else if keys.just_pressed(KeyCode::Digit4) {
            Some(DesignMode::Realistic)
        } else if keys.just_pressed(KeyCode::Digit5) {
            Some(DesignMode::Technical)
        } else {
            None
        };
        if let Some(mode) = mode.filter(|m| *m != state.mode) {
            state.mode = mode;
            orbit.top = mode == DesignMode::Technical;
            state.field_preview = false;
            state.invalidate();
        }
        if ctrl && keys.just_pressed(KeyCode::KeyE) {
            let path = documentation_directory(&config.path);
            state.status = match documentation::export_bundle(&state.model, &path) {
                Ok(q) => format!(
                    "Экспорт: {} | {:.2} м² мощения | {} деревьев",
                    path.display(),
                    q.paving_m2,
                    q.trees
                ),
                Err(e) => {
                    warn!("Export rejected: {e}");
                    "Ошибка экспорта".into()
                }
            };
        }
    }

    if ctrl && keys.just_pressed(KeyCode::KeyS) {
        state.status = state
            .save(&config.path)
            .map(|_| "Сохранено и проверено повторным чтением".into())
            .unwrap_or_else(|e| {
                warn!("Save error: {e}");
                "Ошибка сохранения".into()
            });
    } else if ctrl && (keys.just_pressed(KeyCode::KeyZ) || keys.just_pressed(KeyCode::KeyY)) {
        let redo = keys.just_pressed(KeyCode::KeyY) || keys.pressed(KeyCode::ShiftLeft);
        let result = if redo {
            state.model.redo()
        } else {
            state.model.undo()
        };
        match result {
            Ok(Some(_)) => {
                state.invalidate();
                state.status = "Действие истории применено".into();
            }
            Ok(None) => {}
            Err(e) => {
                warn!("History error: {e}");
                state.status = "Ошибка применения истории".into();
            }
        }
    }
    if keys.just_pressed(KeyCode::KeyO) && ctrl {
        match std::fs::read_to_string(&config.path)
            .map_err(|e| e.to_string())
            .and_then(|s| Project::from_json(&s).map_err(|e| e.to_string()))
        {
            Ok(p) if p.site().is_some() => {
                state.selected = p.site().unwrap().terrain.samples.len() / 2;
                state.model = p;
                state.invalidate();
                state.status = "Проект открыт заново".into();
            }
            Ok(_) => state.status = "Нет параметров участка".into(),
            Err(e) => {
                warn!("Open error: {e}");
                state.status = "Не удалось открыть проект".into();
            }
        }
    }
    let n = state.model.site().unwrap().terrain.samples.len();
    if keys.just_pressed(KeyCode::BracketLeft) {
        state.selected = (state.selected + n - 1) % n;
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        state.selected = (state.selected + 1) % n;
    }
    let height = f64::from(keys.just_pressed(KeyCode::ArrowUp))
        - f64::from(keys.just_pressed(KeyCode::ArrowDown));
    let trees = 0.1
        * (f64::from(keys.just_pressed(KeyCode::KeyT))
            - f64::from(keys.just_pressed(KeyCode::KeyG)));
    let grass = 0.1
        * (f64::from(keys.just_pressed(KeyCode::KeyY) && !ctrl)
            - f64::from(keys.just_pressed(KeyCode::KeyH)));
    if height != 0. || trees != 0. || grass != 0. {
        state.edit(height, trees, grass);
    }
    if keys.just_pressed(KeyCode::KeyV) {
        state.slope = !state.slope;
        state.invalidate();
    }
    if config.graph && keys.just_pressed(KeyCode::KeyF) {
        state.field_preview = !state.field_preview;
        if state.field_preview {
            orbit.top = true;
        }
    }
    if keys.just_pressed(KeyCode::Digit1) {
        orbit.top = false;
    }
    if keys.just_pressed(KeyCode::Digit2) {
        orbit.top = true;
    }
    if mouse.buttons.pressed(MouseButton::Right) {
        orbit.yaw -= mouse.motion.delta.x * 0.005;
        orbit.pitch = (orbit.pitch + mouse.motion.delta.y * 0.005).clamp(0.12, 1.45);
    }
    orbit.distance = (orbit.distance - mouse.scroll.delta.y * 5.).clamp(8., 220.);
    *camera.0 = orbit.transform();
    *camera.1 = if orbit.top {
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: orbit.distance,
            },
            ..OrthographicProjection::default_3d()
        })
    } else {
        Projection::Perspective(PerspectiveProjection {
            fov: 54_f32.to_radians(),
            ..default()
        })
    };
}
fn surface(
    samples: &[Sample],
    triangles: &[[usize; 3]],
    frame: LocalFrame,
    offset: f64,
    colors: Option<Vec<[f32; 4]>>,
) -> Option<Mesh> {
    let positions: Vec<[f32; 3]> = samples
        .iter()
        .map(|s| frame.to_render(s.at, s.elevation + offset))
        .collect::<Option<_>>()?;
    let mut normals = vec![Vec3::ZERO; positions.len()];
    let mut indices = Vec::with_capacity(triangles.len() * 3);
    for &[a, b, c] in triangles {
        let p = Vec3::from_array(positions[a]);
        let q = Vec3::from_array(positions[b]);
        let r = Vec3::from_array(positions[c]);
        let mut normal = (q - p).cross(r - p);
        let mut winding = [a, b, c];
        if normal.y < 0. {
            normal = -normal;
            winding.swap(1, 2);
        }
        for i in winding {
            normals[i] += normal;
            indices.push(i as u32);
        }
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        normals
            .into_iter()
            .map(|n| n.normalize_or_zero().to_array())
            .collect::<Vec<_>>(),
    )
    .with_inserted_indices(Indices::U32(indices));
    if let Some(colors) = colors {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    }
    Some(mesh)
}
fn terrain_colors(site: &SiteSnapshot, overlay: bool, mode: DesignMode) -> Vec<[f32; 4]> {
    let tin = &site.geometry.tin;
    let mut slopes = vec![(0.0, 0u32); tin.samples.len()];
    for &tri in &tin.triangles {
        let deg = tin.slope_of_triangle(tri).unwrap_or(0.);
        for i in tri {
            slopes[i].0 += deg;
            slopes[i].1 += 1;
        }
    }
    slopes
        .into_iter()
        .map(|(sum, n)| {
            let degree = sum / f64::from(n.max(1));
            let [a, b] = slope_weights(degree);
            let (low, high) = if overlay {
                ([0.04, 0.65, 0.23], [0.95, 0.06, 0.02])
            } else if mode == DesignMode::Conceptual {
                ([0.33, 0.49, 0.31], [0.42, 0.34, 0.23])
            } else if mode == DesignMode::Technical {
                ([0.82, 0.88, 0.83], [0.72, 0.73, 0.70])
            } else {
                ([0.13, 0.23, 0.065], [0.28, 0.18, 0.09])
            };
            [
                (low[0] * a + high[0] * b) as f32,
                (low[1] * a + high[1] * b) as f32,
                (low[2] * a + high[2] * b) as f32,
                1.,
            ]
        })
        .collect()
}
fn lod_index(lod: Lod) -> usize {
    match lod {
        Lod::Near => 0,
        Lod::Medium => 1,
        Lod::Far | Lod::Culled => 2,
    }
}
fn classify(plant: &PlantInstance, frame: LocalFrame, eye: Vec3) -> Lod {
    let p = frame.from_render(eye.to_array()).unwrap_or(frame.origin);
    let thresholds = if plant.id.kind == PlantKind::Tree {
        LodThresholds {
            near: 65.,
            medium: 125.,
            far: 245.,
        }
    } else {
        LodThresholds {
            near: 35.,
            medium: 80.,
            far: 155.,
        }
    };
    thresholds.classify(plant, [p.x, f64::from(eye.y), p.y])
}
#[derive(SystemParam)]
struct SceneAssets<'w> {
    worker: Option<ResMut<'w, graph_ui::Worker>>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    palette: Res<'w, Palette>,
}
fn rebuild(
    mut commands: Commands,
    mut state: ResMut<State>,
    config: Res<Config>,
    old: Query<Entity, With<LandscapeItem>>,
    mut assets: SceneAssets,
    camera: Single<&Transform, With<LandscapeCamera>>,
    mut exit: MessageWriter<AppExit>,
) {
    if !state.dirty {
        return;
    }
    let derived = if let Some(worker) = assets.worker.as_mut() {
        match worker.snapshot(&mut state) {
            Ok(Some(s)) => Ok(Some(s)),
            Ok(None) => {
                for e in &old {
                    commands.entity(e).insert(Visibility::Hidden);
                }
                return;
            }
            Err(e) => Err(e),
        }
    } else {
        state.model.site_snapshot().map_err(|e| e.to_string())
    };
    let snapshot = match derived {
        Ok(Some(s)) => s,
        other => {
            warn!("Site derivation failed: {:?}", other.err());
            state.status = "Не удалось рассчитать участок".into();
            if config.demo {
                exit.write(AppExit::error());
            }
            return;
        }
    };
    let frame = state.model.frame();
    let tin = &snapshot.geometry.tin;
    let Some(mesh) = surface(
        &tin.samples,
        &tin.triangles,
        frame,
        0.,
        Some(terrain_colors(&snapshot, state.slope, state.mode)),
    ) else {
        state.status = "Рельеф за пределами точности отрисовки".into();
        if config.demo {
            exit.write(AppExit::error());
        }
        return;
    };
    let mut path_meshes = Vec::new();
    for path in &snapshot.geometry.draped_paths {
        let Some(mesh) = surface(&path.vertices, &path.triangles, frame, 0.04, None) else {
            state.status = "Дорожка за пределами точности отрисовки".into();
            if config.demo {
                exit.write(AppExit::error());
            }
            return;
        };
        path_meshes.push(mesh);
    }
    for e in &old {
        commands.entity(e).despawn();
    }
    let palette = &assets.palette;
    for (handle, color) in [
        (&palette.terrain, Color::WHITE),
        (
            &palette.path,
            match state.mode {
                DesignMode::Technical => Color::srgb(0.60, 0.50, 0.36),
                DesignMode::Conceptual => Color::srgb(0.92, 0.79, 0.54),
                DesignMode::Realistic => Color::srgb(0.72, 0.63, 0.47),
            },
        ),
        (
            &palette.tree,
            match state.mode {
                DesignMode::Technical => Color::srgb(0.16, 0.38, 0.29),
                DesignMode::Conceptual => Color::srgb(0.27, 0.53, 0.31),
                DesignMode::Realistic => Color::srgb(0.23, 0.46, 0.16),
            },
        ),
        (&palette.trunk, Color::srgb(0.28, 0.18, 0.09)),
        (&palette.grass, Color::srgb(0.31, 0.52, 0.14)),
    ] {
        if let Some(mut material) = assets.materials.get_mut(handle) {
            material.unlit = state.mode != DesignMode::Realistic;
            material.base_color = color;
        }
    }
    commands.spawn((
        LandscapeItem,
        Mesh3d(assets.meshes.add(mesh)),
        MeshMaterial3d(palette.terrain.clone()),
    ));
    for mesh in path_meshes {
        commands.spawn((
            LandscapeItem,
            Mesh3d(assets.meshes.add(mesh)),
            MeshMaterial3d(palette.path.clone()),
        ));
    }
    for &plant in snapshot.trees.iter().chain(&snapshot.grass) {
        if state.mode == DesignMode::Technical && plant.id.kind == PlantKind::Grass {
            continue;
        }
        let Some(base) = frame
            .to_render(plant.at, plant.elevation)
            .map(Vec3::from_array)
        else {
            continue;
        };
        let lod = classify(&plant, frame, camera.translation);
        let i = lod_index(lod);
        let vis = if lod == Lod::Culled {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
        let tree = plant.id.kind == PlantKind::Tree;
        let (mesh, material, translation, scale) = if state.mode == DesignMode::Technical {
            (
                palette.tree_mesh[0].clone(),
                palette.tree.clone(),
                base + Vec3::Y * 0.16,
                Vec3::new(1.6, 0.12, 1.6) * plant.scale,
            )
        } else if tree {
            (
                palette.tree_mesh[i].clone(),
                palette.tree.clone(),
                base + Vec3::Y * 3.1 * plant.scale,
                Vec3::new(1.6, 2., 1.6) * plant.scale,
            )
        } else {
            (
                palette.grass_mesh[i].clone(),
                palette.grass.clone(),
                base,
                Vec3::splat(plant.scale),
            )
        };
        commands.spawn((
            LandscapeItem,
            PlantView {
                plant,
                base,
                lod,
                trunk: false,
            },
            Mesh3d(mesh),
            MeshMaterial3d(material),
            Transform::from_translation(translation)
                .with_scale(scale)
                .with_rotation(Quat::from_rotation_y(plant.yaw)),
            vis,
        ));
        if tree && state.mode != DesignMode::Technical {
            commands.spawn((
                LandscapeItem,
                PlantView {
                    plant,
                    base,
                    lod,
                    trunk: true,
                },
                Mesh3d(palette.trunk_mesh.clone()),
                MeshMaterial3d(palette.trunk.clone()),
                Transform::from_translation(base + Vec3::Y * 1.2 * plant.scale)
                    .with_scale(Vec3::splat(plant.scale)),
                vis,
            ));
        }
    }
    if config.graph
        && snapshot.trees.iter().chain(&snapshot.grass).any(|p| {
            snapshot
                .geometry
                .paths
                .iter()
                .any(|path| path.excludes(p.at, 0.))
        })
    {
        state.status = "Граф разместил растение на дорожке".into();
        if config.demo {
            exit.write(AppExit::error());
        }
        return;
    }
    state.last_trees = snapshot.trees.clone();
    state.counts = [
        tin.triangles.len(),
        snapshot.trees.len(),
        snapshot.grass.len(),
    ];
    state.dirty = false;
}
fn animate_plants(
    state: Res<State>,
    palette: Res<Palette>,
    time: Res<Time>,
    camera: Single<&Transform, With<LandscapeCamera>>,
    mut plants: Query<
        (&mut PlantView, &mut Transform, &mut Mesh3d, &mut Visibility),
        Without<LandscapeCamera>,
    >,
) {
    let frame = state.model.frame();
    for (mut p, mut tf, mut mesh, mut visibility) in &mut plants {
        if state.dirty {
            *visibility = Visibility::Hidden;
            continue;
        }
        if state.mode == DesignMode::Technical {
            *visibility = Visibility::Visible;
            continue;
        }
        let lod = classify(&p.plant, frame, camera.translation);
        if p.lod != lod {
            p.lod = lod;
            if !p.trunk {
                mesh.0 = if p.plant.id.kind == PlantKind::Tree {
                    palette.tree_mesh[lod_index(lod)].clone()
                } else {
                    palette.grass_mesh[lod_index(lod)].clone()
                };
            }
        }
        *visibility = if lod == Lod::Culled || (p.trunk && lod == Lod::Far) {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
        if !p.trunk {
            let angle = if lod == Lod::Near || lod == Lod::Medium {
                wind_angle(&p.plant, time.elapsed_secs(), 0.55)
            } else {
                0.
            };
            tf.rotation = Quat::from_rotation_z(angle) * Quat::from_rotation_y(p.plant.yaw);
            if p.plant.id.kind == PlantKind::Tree {
                tf.translation = p.base + Vec3::new(-angle * 1.2, 3.1, 0.) * p.plant.scale;
            }
        }
    }
}
fn hud(state: Res<State>, config: Res<Config>, mut texts: Query<&mut Text, With<Hud>>) {
    if let Ok(mut text) = texts.single_mut() {
        let s = state.model.site().unwrap();
        **text = format!(
            "landscapethat / ЛАНДШАФТ | версия {} | {}\nTIN: {} граней | {} деревьев | {} трав\nТочка #{} | высота {:.2} м\nЩелчок / [ ]: выбор, ↑↓: высота\nДеревья {:.0}% (T/G), травы {:.0}% (Y/H)\nV: уклоны, 1: орбита, 2: план, ПКМ / колесо\nCtrl+S: сохранить, Ctrl+O: открыть, Ctrl+Z: отмена{}\n{}",
            state.model.revision(),
            state.mode.label(),
            state.counts[0],
            state.counts[1],
            state.counts[2],
            state.selected,
            s.terrain.samples[state.selected].elevation,
            s.trees.density * 100.,
            s.grass.density * 100.,
            if config.integrated {
                "\n3/4/5: вид, Ctrl+E: экспорт"
            } else {
                ""
            },
            state.status
        );
    }
}
fn documentation_directory(path: &Path) -> PathBuf {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("site");
    path.with_file_name(format!("{stem}-documentation"))
}
fn integrated_demo_camera(
    config: Res<Config>,
    state: Res<State>,
    orbit: Res<Orbit>,
    mut camera: Single<(&mut Transform, &mut Projection), With<LandscapeCamera>>,
) {
    if !config.demo || !config.integrated {
        return;
    }
    if state.mode == DesignMode::Technical {
        *camera.0 = Transform::from_xyz(0., 135., 0.).looking_at(Vec3::ZERO, Vec3::NEG_Z);
        *camera.1 = Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 115.,
            },
            ..OrthographicProjection::default_3d()
        });
    } else {
        *camera.0 = orbit.transform();
    }
}
fn demo(
    mut commands: Commands,
    config: Res<Config>,
    mut state: ResMut<State>,
    target: Option<Res<DemoTarget>>,
    mut frame: Local<usize>,
    mut before: Local<usize>,
    mut exit: MessageWriter<AppExit>,
) {
    if !config.demo {
        return;
    }
    if config.graph && state.dirty {
        return;
    }
    *frame += 1;
    let Some(target) = target else {
        return;
    };
    if *frame == 20 || *frame == 52 || (config.graph && *frame == 82) {
        let final_frame = if config.graph {
            *frame == 82
        } else {
            *frame == 52
        };
        if final_frame && ((!config.graph && state.counts[1] >= *before) || state.dirty) {
            eprintln!("Landscape demo did not update planting");
            exit.write(AppExit::error());
            return;
        }
        if let Err(e) = state.save(&config.path) {
            eprintln!("Landscape save: {e}");
            exit.write(AppExit::error());
            return;
        }
        if config.integrated && final_frame {
            let output = documentation_directory(&config.path);
            let result = std::fs::read_to_string(&config.path)
                .map_err(|e| e.to_string())
                .and_then(|s| Project::from_json(&s).map_err(|e| e.to_string()))
                .and_then(|p| documentation::export_bundle(&p, &output));
            match result {
                Ok(q) => println!(
                    "Verified integrated export: {:.2} m2 site, {:.2} m2 paving, {} trees, {} grass",
                    q.site_m2, q.paving_m2, q.trees, q.grass
                ),
                Err(e) => {
                    eprintln!("Integrated export failed: {e}");
                    exit.write(AppExit::error());
                    return;
                }
            }
        }
        let png = config.path.with_extension(if config.integrated {
            if *frame == 20 {
                "conceptual.png"
            } else if *frame == 52 {
                "realistic.png"
            } else {
                "technical.png"
            }
        } else if *frame == 82 {
            "field.png"
        } else if *frame == 52 {
            "after.png"
        } else {
            "before.png"
        });
        commands.spawn(Screenshot::image(target.0.clone())).observe(
            move |shot: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| match shot
                .image
                .clone()
                .try_into_dynamic()
                .map_err(|e| e.to_string())
                .and_then(|image| image.save(&png).map_err(|e| e.to_string()))
            {
                Ok(()) => {
                    println!("Landscape demo saved {}", png.display());
                    if final_frame {
                        exit.write(AppExit::Success);
                    }
                }
                Err(e) => {
                    eprintln!("Landscape capture: {e}");
                    exit.write(AppExit::error());
                }
            },
        );
    } else if config.graph && *frame == 65 {
        if config.integrated {
            state.mode = DesignMode::Technical;
            state.invalidate();
        } else {
            state.field_preview = true;
        }
    } else if *frame == 35 {
        *before = state.counts[1];
        if config.graph {
            let path = state.model.site().unwrap().paths[0].entity;
            let previous = state.model.to_json().ok();
            match state.model.execute(Command::Transform {
                id: path,
                transform: geometry::Similarity2::translation(5., 0.),
            }) {
                Ok(_) => {
                    if config.integrated {
                        let after = state.model.to_json().ok();
                        if state.model.undo().ok().flatten().is_none()
                            || state.model.to_json().ok() != previous
                            || state.model.redo().ok().flatten().is_none()
                            || state.model.to_json().ok() != after
                        {
                            eprintln!("Integrated undo/redo round-trip failed");
                            exit.write(AppExit::error());
                            return;
                        }
                        state.mode = DesignMode::Realistic;
                    }
                    state.invalidate();
                }
                Err(e) => {
                    eprintln!("Graph path edit: {e}");
                    exit.write(AppExit::error());
                }
            }
        } else {
            state.edit(6., -0.5, -0.25);
        }
        if !state.dirty {
            eprintln!("Landscape edit failed: {}", state.status);
            exit.write(AppExit::error());
        }
    } else if *frame > 180 {
        eprintln!("Landscape demo timed out");
        exit.write(AppExit::error());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terrain_mesh_upward_and_color_count() {
        let p = reference_project().unwrap();
        let site = p.site_snapshot().unwrap().unwrap();
        let tin = &site.geometry.tin;
        let color = terrain_colors(&site, false, DesignMode::Realistic);
        assert_eq!(color.len(), tin.samples.len());
        let mesh = surface(&tin.samples, &tin.triangles, p.frame(), 0.0, Some(color)).unwrap();
        assert_eq!(mesh.count_vertices(), tin.samples.len());
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(normal)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("normal attribute missing");
        };
        assert!(normal.iter().all(|n| n[1] > 0.0));
    }
}
