mod fern;
mod maps;
mod panel;
mod planting;
mod tree;

use bevy::{
    app::ScheduleRunnerPlugin,
    camera::{Exposure, Hdr, RenderTarget, ScalingMode},
    core_pipeline::tonemapping::Tonemapping,
    light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, NotShadowCaster, Skybox},
    pbr::ScreenSpaceAmbientOcclusion,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
    window::{ExitCondition, WindowResolution},
    winit::WinitPlugin,
};
use std::path::PathBuf;

#[derive(Resource, PartialEq, Clone, Debug)]
struct Weather {
    minutes: i32,
    cover: i32,
    fog: i32,
    ibl: i32,
    ao: i32,
    season: i32,        // 0..364, Jan 1 = 0 (northern temperate)
    precipitation: i32, // 0 none, 1 rain, 2 snow
    shadow: bool,
}
impl Default for Weather {
    fn default() -> Self {
        Self {
            minutes: 16 * 60,
            cover: 2,
            fog: 1,
            ibl: 5,
            ao: 4,
            season: 175,
            precipitation: 0,
            shadow: true,
        }
    }
}
impl Weather {
    fn preset(name: &str) -> Option<Self> {
        let mut w = Self::default();
        match name {
            "spring" => {
                w.season = 127;
                w.minutes = 9 * 60;
                w.cover = 4;
            }
            "summer" => {}
            "autumn" => {
                w.season = 278;
                w.minutes = 15 * 60;
                w.cover = 5;
                w.fog = 3;
            }
            "winter" => {
                w.season = 18;
                w.minutes = 12 * 60;
                w.cover = 5;
                w.fog = 2;
            }
            "rain" => {
                w.precipitation = 1;
                w.minutes = 14 * 60;
                w.cover = 10;
                w.fog = 6;
            }
            "snow" => {
                w.season = 340;
                w.precipitation = 2;
                w.minutes = 13 * 60;
                w.cover = 9;
                w.fog = 6;
            }
            "night" => {
                w.minutes = 22 * 60;
                w.cover = 1;
                w.fog = 2;
            }
            _ => return None,
        }
        Some(w)
    }
}
#[derive(Resource)]
struct Shot {
    image: Handle<Image>,
}
#[derive(Clone)]
struct CaptureStage {
    path: PathBuf,
    weather: Weather,
}
#[derive(Resource, Clone)]
pub(super) struct ShotConfig {
    stages: Vec<CaptureStage>,
    view: u8,
    warmup: u32,
    width: u32,
    height: u32,
}
#[derive(Resource, Default)]
struct CaptureState {
    stage: usize,
    frame: u32,
    waiting: bool,
    samples: Vec<f32>,
}
impl ShotConfig {
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let legacy = args.first().is_some_and(|x| x == "--birch-shot");
        let gallery = args.first().is_some_and(|x| x == "--grove-gallery");
        let view_name = if legacy {
            None
        } else if gallery {
            args.get(2).map(String::as_str)
        } else {
            args.get(3).map(String::as_str)
        };
        let view = match view_name {
            None | Some("ground") => 0,
            Some("top") => 1,
            Some("overview") => 2,
            Some("detail") => 3,
            Some(v) => return Err(format!("unknown view {v}")),
        };
        let weather = |name: &str| {
            Weather::preset(name).ok_or_else(|| {
                format!("unknown grove preset {name}; spring|summer|autumn|winter|rain|snow|night")
            })
        };
        let stages = if gallery {
            let directory = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("benchmarks/output"));
            std::fs::create_dir_all(&directory)
                .map_err(|e| format!("creating gallery directory: {e}"))?;
            let presets: Vec<&str> = if args.len() > 3 {
                args[3..].iter().map(String::as_str).collect()
            } else {
                vec!["spring", "summer", "autumn", "winter"]
            };
            presets
                .into_iter()
                .map(|name| {
                    Ok(CaptureStage {
                        path: directory.join(format!("grove-{name}.png")),
                        weather: weather(name)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?
        } else {
            let preset = if legacy {
                "summer"
            } else {
                args.get(1).map(String::as_str).unwrap_or("summer")
            };
            let path = if legacy {
                PathBuf::from("birch.png")
            } else {
                args.get(2)
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(format!("grove-{preset}.png")))
            };
            vec![CaptureStage {
                path,
                weather: weather(preset)?,
            }]
        };
        let warmup = std::env::var("GROVE_WARMUP")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(32)
            .clamp(12, 240);
        let dimension = |name: &str, default: u32| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(default)
                .clamp(320, 3840)
        };
        Ok(Self {
            stages,
            view,
            warmup,
            width: dimension("GROVE_WIDTH", 1280),
            height: dimension("GROVE_HEIGHT", 800),
        })
    }
}
pub fn run(shot: Option<ShotConfig>) -> AppExit {
    let mut app = App::new();
    if let Some(config) = shot {
        let mut view = panel::View::with_mode(config.view);
        view.hide = std::env::var("GROVE_UI").as_deref() != Ok("1");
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
        .add_plugins(ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO))
        .insert_resource(config.stages[0].weather.clone())
        .insert_resource(view)
        .insert_resource(config)
        .init_resource::<CaptureState>()
        .add_systems(Update, capture);
    } else {
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "lndscpthat!   /   Grove • 30 × 30 m".into(),
                resolution: WindowResolution::new(1440, 900),
                ..default()
            }),
            ..default()
        }))
        .init_resource::<Weather>()
        .init_resource::<panel::View>();
    }
    app.add_plugins(bevy::diagnostic::FrameTimeDiagnosticsPlugin::default())
        .insert_resource(GlobalAmbientLight::NONE)
        .insert_resource(DirectionalLightShadowMap { size: 2048 })
        .add_systems(Startup, (scene, panel::setup))
        .add_systems(
            Update,
            (
                panel::controls,
                lighting,
                planting::seasons,
                panel::update,
                panel::update_metrics,
                precipitation,
            )
                .chain(),
        )
        .run()
}
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    windows: Query<&Window>,
    w: Res<Weather>,
    config: Option<Res<ShotConfig>>,
) {
    let started = std::time::Instant::now();
    planting::spawn(&mut commands, &mut meshes, &mut images, &mut materials, &w);
    let unique = meshes.iter().count();
    let unique_triangles: usize = meshes
        .iter()
        .map(|(_, m)| m.indices().map_or(m.count_vertices() / 3, |i| i.len() / 3))
        .sum();
    println!(
        "Grove generated scene in {:.2}s • {unique} unique meshes • {unique_triangles} unique triangles",
        started.elapsed().as_secs_f32()
    );
    spawn_precipitation(&mut commands, &mut meshes, &mut materials);
    commands.spawn((
        DirectionalLight::default(),
        CascadeShadowConfigBuilder {
            num_cascades: 3,
            first_cascade_far_bound: 9.,
            maximum_distance: 55.,
            ..default()
        }
        .build(),
    ));
    let mut cam = commands.spawn((
        Camera3d::default(),
        IsDefaultUiCamera,
        Hdr,
        Msaa::Off,
        bevy::anti_alias::taa::TemporalAntiAliasing::default(),
        Tonemapping::AcesFitted,
        Exposure { ev100: 12.7 },
    ));
    if windows.is_empty() {
        let (width, height) = config.map(|c| (c.width, c.height)).unwrap_or((1280, 800));
        let h = images.add(Image::new_target_texture(
            width,
            height,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        cam.insert(RenderTarget::Image(h.clone().into()));
        commands.insert_resource(Shot { image: h });
    }
}
fn solar(minutes: i32, season: i32) -> Vec3 {
    // East-X, north-Z, fixed latitude 55°N. Daylight length varies with season.
    let lat = 55f32.to_radians();
    let solar_declination =
        (23.44f32 * (std::f32::consts::TAU * (season as f32 - 80.) / 365.).sin()).to_radians();
    let h = (minutes as f32 / 60. - 12.) * std::f32::consts::PI / 12.;
    let y = lat.sin() * solar_declination.sin() + lat.cos() * solar_declination.cos() * h.cos();
    let x = -solar_declination.cos() * h.sin();
    let z = lat.cos() * solar_declination.sin() - lat.sin() * solar_declination.cos() * h.cos();
    Vec3::new(x, y, z).normalize()
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn sky_key(w: &Weather) -> (i32, i32, i32) {
    // Expensive environment filtering is not triggered by AO, fog, IBL,
    // snow slider etc.; only quantised celestial direction and cloud cover.
    (w.minutes / 30, w.cover / 2, w.season / 15)
}
#[derive(Default)]
struct SkyState {
    applied: Option<(i32, i32, i32)>,
    pending: Option<((i32, i32, i32), f64)>,
}
#[allow(clippy::type_complexity)]
fn lighting(
    mut commands: Commands,
    w: Res<Weather>,
    time: Res<Time<Real>>,
    mut images: ResMut<Assets<Image>>,
    mut camera: Single<
        (
            Entity,
            Option<&mut Skybox>,
            Option<&mut EnvironmentMapLight>,
            Option<&mut GeneratedEnvironmentMapLight>,
            &mut Exposure,
        ),
        With<Camera3d>,
    >,
    mut sky_state: Local<SkyState>,
    mut sun: Single<(&mut DirectionalLight, &mut Transform)>,
) {
    let direction = solar(w.minutes, w.season);
    let altitude = direction.y.max(0.);
    let twilight = smooth(-0.15, 0.07, direction.y);
    let day = smooth(-0.04, 0.22, direction.y);
    let warm = (1. - smooth(0.0, 0.55, direction.y)) * twilight;
    let cloud = w.cover as f32 / 10.;
    let sky_brightness = (12500. * altitude.sqrt() + 250. * twilight).max(0.65);
    let ibl = (18500. * day + 700. * twilight + 0.9) * (w.ibl as f32 / 5.);
    let (entity, sky, environment, generated, exposure) = &mut *camera;
    if w.is_changed() {
        let direct = (95000. * altitude.sqrt()) * (1. - 0.93 * cloud.powf(1.7));
        let moon = direction.y < -0.07;
        sun.0.illuminance = if moon {
            0.25 * (1. - cloud * 0.88)
        } else {
            direct
        };
        sun.0.shadow_maps_enabled = w.shadow;
        sun.0.color = if moon {
            Color::srgb(0.64, 0.76, 1.)
        } else {
            Color::srgb(1., 0.97 - warm * 0.25, 0.91 - warm * 0.50)
        };
        let light_dir = if moon { -direction } else { direction };
        *sun.1 = Transform::from_translation(light_dir).looking_at(Vec3::ZERO, Vec3::Y);
        exposure.ev100 = 1.8 + day * 10.6 + twilight * (1. - day) * 6.0;
        if let Some(sky) = sky {
            sky.brightness = sky_brightness;
        }
        if let Some(env) = environment {
            env.intensity = ibl;
        }
        if let Some(env) = generated {
            env.intensity = ibl;
        }
        let fog_color = Vec3::new(0.009, 0.018, 0.045).lerp(
            Vec3::new(1.14, 1.30, 1.48).lerp(Vec3::new(1.45, 0.91, 0.48), warm * 0.45),
            twilight,
        );
        let mut cam = commands.entity(*entity);
        cam.insert(DistanceFog {
            color: Color::linear_rgb(fog_color.x, fog_color.y, fog_color.z),
            falloff: FogFalloff::ExponentialSquared {
                density: w.fog as f32 * 0.0048 + if w.precipitation != 0 { 0.003 } else { 0. },
            },
            ..default()
        });
        if w.ao > 0 {
            cam.insert(ScreenSpaceAmbientOcclusion {
                radius: w.ao as f32 * 0.13,
                ..default()
            });
        } else {
            cam.remove::<ScreenSpaceAmbientOcclusion>();
        }
    }
    let key = sky_key(&w);
    if sky_state.applied == Some(key) {
        sky_state.pending = None;
        return;
    }
    let now = time.elapsed_secs_f64();
    if sky_state.pending.is_none_or(|(k, _)| k != key) {
        sky_state.pending = Some((key, now));
    }
    let ready =
        sky_state.applied.is_none() || sky_state.pending.is_some_and(|(_, t)| now - t >= 0.18);
    if !ready {
        return;
    }
    sky_state.applied = Some(key);
    sky_state.pending = None;
    let image = images.add(maps::sky(direction, cloud, warm, twilight));
    commands
        .entity(*entity)
        .remove::<EnvironmentMapLight>()
        .insert((
            Skybox {
                image: Some(image.clone()),
                brightness: sky_brightness,
                ..default()
            },
            GeneratedEnvironmentMapLight {
                environment_map: image,
                intensity: ibl,
                ..default()
            },
        ));
}
#[derive(Component)]
struct Precipitation {
    kind: i32,
    layer: i32,
}
fn spawn_precipitation(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let mut rng = 32176u32;
    let mut random = || {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        (rng >> 8) as f32 / 16777216.
    };
    for kind in [1, 2] {
        let mut batch = tree::Batch::default();
        let count = if kind == 1 { 1800 } else { 850 };
        for _ in 0..count {
            let p = Vec3::new(random() * 32. - 16., random() * 12., random() * 32. - 16.);
            if kind == 1 {
                let d = Vec3::new(0.04, -0.23 - random() * 0.10, 0.015);
                let width = 0.005 + random() * 0.004;
                for side in [Vec3::X * width, Vec3::Z * width] {
                    batch.triangle(p - side, p + side, p + d, [Vec3::ONE; 3]);
                }
            } else {
                let size = 0.012 + random() * 0.019;
                batch.leaf(p, Vec3::Y * size * 2., Vec3::X * size, Vec3::ONE);
                batch.leaf(p, Vec3::Y * size * 2., Vec3::Z * size, Vec3::ONE);
            }
        }
        let mesh = meshes.add(batch.mesh());
        let material = materials.add(StandardMaterial {
            base_color: if kind == 1 {
                Color::srgba(0.58, 0.69, 0.81, 0.34)
            } else {
                Color::srgba(0.95, 0.97, 1., 0.84)
            },
            double_sided: true,
            cull_mode: None,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        for layer in 0..3 {
            commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                Visibility::Hidden,
                Transform::default(),
                Precipitation { kind, layer },
                NotShadowCaster,
            ));
        }
    }
}
fn precipitation(
    w: Res<Weather>,
    t: Res<Time<Real>>,
    mut q: Query<(&Precipitation, &mut Transform, &mut Visibility)>,
) {
    for (p, mut tr, mut v) in &mut q {
        let active = p.kind == w.precipitation;
        *v = if active {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if active {
            let speed = if p.kind == 1 { 8.8 } else { 0.85 };
            tr.translation.y =
                (-t.elapsed_secs() * speed).rem_euclid(12.) + p.layer as f32 * 12. - 12.;
            tr.translation.x = if p.kind == 1 {
                0.
            } else {
                (t.elapsed_secs() * 0.4).sin() * 0.5
            };
        }
    }
}
fn capture(
    mut cmd: Commands,
    target: Res<Shot>,
    config: Res<ShotConfig>,
    time: Res<Time<Real>>,
    garden: Res<planting::Garden>,
    mut state: ResMut<CaptureState>,
) {
    if state.waiting {
        return;
    }
    state.frame += 1;
    let stage = &config.stages[state.stage];
    if matches!(state.frame, 1 | 4 | 8 | 12 | 24) {
        println!(
            "Grove {} warmup frame {}/{}",
            stage.path.display(),
            state.frame,
            config.warmup
        );
    }
    if state.frame > 8 {
        state.samples.push(time.delta_secs() * 1000.);
    }
    if state.frame != config.warmup {
        return;
    }
    state.samples.sort_by(|a, b| a.total_cmp(b));
    let samples = &state.samples;
    if !samples.is_empty() {
        println!(
            "grove {} frame wall ms p50={:.2} p95={:.2} ({} samples); {} trees {} grass clumps {} ferns {} shrubs",
            stage.path.display(),
            samples[samples.len() / 2],
            samples[(samples.len() - 1) * 95 / 100],
            samples.len(),
            garden.trees,
            garden.grass,
            garden.ferns,
            garden.shrubs
        );
    }
    state.waiting = true;
    cmd.spawn(Screenshot::image(target.image.clone()))
        .observe(save_to_disk(stage.path.clone()))
        .observe(
            |_: On<ScreenshotCaptured>,
             config: Res<ShotConfig>,
             mut state: ResMut<CaptureState>,
             mut w: ResMut<Weather>,
             mut taa: Single<&mut bevy::anti_alias::taa::TemporalAntiAliasing>,
             mut exit: MessageWriter<AppExit>| {
                if state.stage + 1 == config.stages.len() {
                    exit.write(AppExit::Success);
                    return;
                }
                state.stage += 1;
                *w = config.stages[state.stage].weather.clone();
                taa.reset = true;
                state.frame = 0;
                state.waiting = false;
                state.samples.clear();
            },
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solar_day_and_season() {
        assert!(solar(12 * 60, 172).y > 0.80);
        assert!(solar(12 * 60, 355).y < 0.24);
        assert!(solar(0, 172).y < 0.0);
        assert!(solar(6 * 60, 172).x > 0.8);
        assert!((solar(12 * 60, 172).length() - 1.).abs() < 1e-5);
    }
    #[test]
    fn expensive_probe_key_excludes_cheap_controls() {
        let mut w = Weather::default();
        let key = sky_key(&w);
        w.ibl = 8;
        w.fog = 8;
        w.ao = 0;
        w.shadow = false;
        assert_eq!(key, sky_key(&w));
        w.minutes = 22 * 60;
        assert_ne!(key, sky_key(&w));
    }
}
