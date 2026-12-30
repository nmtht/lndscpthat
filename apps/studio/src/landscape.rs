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
}
#[derive(Resource)]
struct State {
    model: Project,
    slope: bool,
    dirty: bool,
    serial: u64,
    last_trees: Vec<PlantInstance>,
    field_preview: bool,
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
                self.status = e.to_string();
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
                self.status = "Edited source site".into();
            }
            Err(e) => self.status = e.to_string(),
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
        if reopened.site() != self.model.site() {
            return Err("site save round-trip mismatch".into());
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
                title: "LNDSCPTHAT | Landscape 03".into(),
                resolution: WindowResolution::new(1920, 1080),
                ..default()
            }),
            ..default()
        }));
    }
    let graph_mode = config.graph;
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
            selected,
            status: "Ready".into(),
            counts: [0; 3],
        })
        .insert_resource(Orbit {
            yaw: -0.68,
            pitch: 0.72,
            distance: 113.0,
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
fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut media: ResMut<Assets<ScatteringMedium>>,
    config: Res<Config>,
    orbit: Res<Orbit>,
) {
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
                base_color: Color::srgb(1.0, 0.52, 0.08),
                unlit: true,
                ..default()
            })),
            Transform::default(),
        ));
        commands.spawn((
            Hud,
            Text::new("LANDSCAPE 03"),
            TextFont {
                font_size: FontSize::Px(20.),
                ..default()
            },
            TextColor(Color::WHITE),
            Node {
                position_type: PositionType::Absolute,
                top: px(14),
                left: px(14),
                padding: UiRect::all(px(14)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.04, 0.07, 0.06, 0.8)),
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
        state.status = format!("Selected survey point #{i}");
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
    if ctrl && keys.just_pressed(KeyCode::KeyS) {
        state.status = state
            .save(&config.path)
            .map(|_| "Saved and reopened".into())
            .unwrap_or_else(|e| e);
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
                state.status = "History applied".into();
            }
            Ok(None) => {}
            Err(e) => state.status = e.to_string(),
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
                state.status = "Reopened".into();
            }
            Ok(_) => state.status = "No site settings".into(),
            Err(e) => state.status = e,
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
fn terrain_colors(site: &SiteSnapshot, overlay: bool) -> Vec<[f32; 4]> {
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
            state.status = format!("Site derivation failed: {:?}", other.err());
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
        Some(terrain_colors(&snapshot, state.slope)),
    ) else {
        state.status = "Terrain outside render precision".into();
        if config.demo {
            exit.write(AppExit::error());
        }
        return;
    };
    let mut path_meshes = Vec::new();
    for path in &snapshot.geometry.draped_paths {
        let Some(mesh) = surface(&path.vertices, &path.triangles, frame, 0.04, None) else {
            state.status = "Path outside render precision".into();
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
        let (mesh, material, translation, scale) = if tree {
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
        if tree {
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
        state.status = "Graph produced a plant on a path".into();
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
fn hud(state: Res<State>, mut texts: Query<&mut Text, With<Hud>>) {
    if let Ok(mut text) = texts.single_mut() {
        let s = state.model.site().unwrap();
        **text = format!(
            "LNDSCPTHAT / LANDSCAPE 03   Rev {}\nTIN {} faces  |  {} trees  |  {} grass\nSample #{}  height {:.2} m  Click point / [ ] select, ↑↓ edit\nTree {:.0}% (T/G)  Grass {:.0}% (Y/H)\nV slope overlay  1 orbit / 2 plan  RMB drag / wheel\nCtrl+S save / Ctrl+O open / Ctrl+Z undo\n{}",
            state.model.revision(),
            state.counts[0],
            state.counts[1],
            state.counts[2],
            state.selected,
            s.terrain.samples[state.selected].elevation,
            s.trees.density * 100.,
            s.grass.density * 100.,
            state.status
        );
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
        let png = config.path.with_extension(if *frame == 82 {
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
        state.field_preview = true;
    } else if *frame == 35 {
        *before = state.counts[1];
        if config.graph {
            let path = state.model.site().unwrap().paths[0].entity;
            match state.model.execute(Command::Transform {
                id: path,
                transform: geometry::Similarity2::translation(5., 0.),
            }) {
                Ok(_) => state.invalidate(),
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
        let color = terrain_colors(&site, false);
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
