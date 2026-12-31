mod atmosphere;
mod fern;
mod graphics;
mod maps;
pub(crate) use maps::mip_chain as detail_texture_mips;
mod panel;
mod planting;
mod precipitation;
mod project_scene;
mod tree;
pub(crate) use project_scene::{
    Environment, EnvironmentStage, PlantPart, ProjectGround, ProjectWetSurface, ground_assets,
    install as install_project_environment,
};
pub(crate) fn project_foliage_visible(season: i32) -> bool {
    planting::phenology(season, 0).leaf_fraction > 0.35 / tree::LEAF_GROUPS as f32
}

use bevy::{
    app::ScheduleRunnerPlugin,
    camera::{Exposure, Hdr, RenderTarget, ScalingMode},
    core_pipeline::{
        prepass::{DepthPrepass, NormalPrepass},
        tonemapping::Tonemapping,
    },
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
    wind: i32,      // cloud wind, 0..10
    intensity: i32, // precipitation intensity, 0..10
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
            wind: 5,
            intensity: 7,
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
                w.cover = 8;
                w.fog = 2;
                w.intensity = 8;
            }
            "snow" => {
                w.season = 340;
                w.precipitation = 2;
                w.minutes = 13 * 60;
                w.cover = 8;
                w.fog = 3;
                w.intensity = 7;
            }
            "clouds" => {
                w.minutes = 15 * 60;
                w.cover = 6;
                w.wind = 7;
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
    quality: Option<graphics::GraphicsSettings>,
}
#[derive(Resource, Clone)]
pub(super) struct ShotConfig {
    stages: Vec<CaptureStage>,
    view: u8,
    warmup: u32,
    width: u32,
    height: u32,
    force_cloud_motion: bool,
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
        let motion = args.first().is_some_and(|x| x == "--grove-motion");
        let quality_gallery = args.first().is_some_and(|x| x == "--grove-quality");
        let motion_kind = args.get(2).map(String::as_str).unwrap_or("clouds");
        if motion && !matches!(motion_kind, "clouds" | "rain") {
            return Err("grove-motion expects clouds or rain".into());
        }
        let view_name = if quality_gallery {
            Some("ground")
        } else if motion {
            Some(if motion_kind == "clouds" {
                "sky"
            } else {
                "ground"
            })
        } else if legacy {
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
            Some("sky") => 4,
            Some(v) => return Err(format!("unknown view {v}")),
        };
        let weather = |name: &str| {
            Weather::preset(name).ok_or_else(|| {
                format!("unknown grove preset {name}; spring|summer|autumn|winter|rain|snow|night|clouds")
            })
        };
        let stages = if quality_gallery {
            let directory = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("benchmarks/output"));
            std::fs::create_dir_all(&directory)
                .map_err(|e| format!("creating quality directory: {e}"))?;
            let levels: Vec<&str> = if args.len() > 2 {
                args[2..].iter().map(String::as_str).collect()
            } else {
                vec!["low", "medium", "high"]
            };
            levels
                .into_iter()
                .map(|name| {
                    let level = match name {
                        "low" => 0,
                        "medium" => 1,
                        "high" => 2,
                        _ => return Err(format!("unknown quality {name}")),
                    };
                    Ok(CaptureStage {
                        path: directory.join(format!("grove-quality-{name}.png")),
                        weather: Weather::preset("summer").unwrap(),
                        quality: Some(graphics::GraphicsSettings::preset(level)),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?
        } else if motion {
            let directory = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("benchmarks/output"));
            std::fs::create_dir_all(&directory)
                .map_err(|e| format!("creating motion directory: {e}"))?;
            let weather = weather(motion_kind)?;
            (0..3)
                .map(|i| CaptureStage {
                    path: directory.join(format!("grove-{motion_kind}-{i}.png")),
                    weather: weather.clone(),
                    quality: None,
                })
                .collect()
        } else if gallery {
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
                        quality: None,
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
                quality: None,
            }]
        };
        let warmup = std::env::var("GROVE_WARMUP")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(32)
            .clamp(6, 240);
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
            force_cloud_motion: motion && motion_kind == "clouds",
        })
    }
}
pub fn run(shot: Option<ShotConfig>) -> AppExit {
    let mut app = App::new();
    let (mut graphics, storage) = graphics::initial(shot.is_some());
    if let Some(q) = shot
        .as_ref()
        .and_then(|c| c.stages.first().and_then(|s| s.quality))
    {
        graphics = q;
    }
    if shot.as_ref().is_some_and(|c| c.force_cloud_motion) && graphics.clouds == 0 {
        graphics.clouds = 1;
    }
    if let Some(config) = shot {
        let mut view = panel::View::with_mode(config.view);
        view.hide = std::env::var("GROVE_UI").as_deref() != Ok("1");
        view.graphics_tab = std::env::var("GROVE_GRAPHICS_UI").as_deref() == Ok("1");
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
        .add_systems(Update, capture.after(precipitation::update));
    } else {
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "landscapethat / Роща • 30 × 30 м".into(),
                resolution: WindowResolution::new(1440, 900),
                ..default()
            }),
            ..default()
        }))
        .init_resource::<Weather>()
        .init_resource::<panel::View>();
    }
    atmosphere::install(&mut app);
    app.insert_resource(graphics)
        .insert_resource(storage)
        .add_plugins(bevy::diagnostic::FrameTimeDiagnosticsPlugin::default())
        .insert_resource(GlobalAmbientLight::NONE)
        .insert_resource(DirectionalLightShadowMap { size: 2048 })
        .add_systems(Startup, (scene, panel::setup))
        .add_systems(
            Update,
            (
                panel::controls,
                atmosphere::tick,
                graphics::apply,
                lighting,
                planting::seasons,
                panel::update,
                atmosphere::clouds,
                precipitation::update,
                panel::update_metrics,
                graphics::save,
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
    precipitation::spawn(&mut commands, &mut meshes, &mut materials);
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
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn lighting(
    mut commands: Commands,
    w: Res<Weather>,
    quality: Res<graphics::GraphicsSettings>,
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
    if w.is_changed() || quality.is_changed() {
        let direct = (95000. * altitude.sqrt()) * (1. - 0.93 * cloud.powf(1.7));
        let moon = direction.y < -0.07;
        sun.0.illuminance = if moon {
            0.25 * (1. - cloud * 0.88)
        } else {
            direct
        };
        sun.0.shadow_maps_enabled = w.shadow && quality.shadow != 0;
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
                density: w.fog as f32 * 0.0030 + if w.precipitation != 0 { 0.0012 } else { 0. },
            },
            ..default()
        });
        if w.ao > 0 && quality.ao != 0 {
            cam.insert((
                DepthPrepass,
                NormalPrepass,
                ScreenSpaceAmbientOcclusion {
                    radius: w.ao as f32 * 0.13,
                    ..default()
                },
            ));
        } else {
            cam.remove::<ScreenSpaceAmbientOcclusion>()
                .remove::<NormalPrepass>();
            if quality.aa != 2 {
                cam.remove::<DepthPrepass>();
            }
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
#[allow(clippy::too_many_arguments)]
fn capture(
    mut cmd: Commands,
    target: Res<Shot>,
    config: Res<ShotConfig>,
    time: Res<Time<Real>>,
    simulation: Res<atmosphere::Simulation>,
    quality: Res<graphics::GraphicsSettings>,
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
            quantile(samples, 0.5),
            quantile(samples, 0.95),
            samples.len(),
            garden.trees,
            garden.grass,
            garden.ferns,
            garden.shrubs
        );
    }
    println!(
        "Grove capture {} simulation {:.2}s cloud offset {:.4},{:.4} wetness {:.2} graphics {:?}",
        stage.path.display(),
        simulation.elapsed,
        simulation.cloud_offset.x,
        simulation.cloud_offset.y,
        simulation.wetness,
        *quality
    );
    state.waiting = true;
    cmd.spawn(Screenshot::image(target.image.clone()))
        .observe(save_to_disk(stage.path.clone()))
        .observe(
            |_: On<ScreenshotCaptured>,
             config: Res<ShotConfig>,
             mut state: ResMut<CaptureState>,
             mut w: ResMut<Weather>,
             mut graphics: ResMut<graphics::GraphicsSettings>,
             mut taa: Query<&mut bevy::anti_alias::taa::TemporalAntiAliasing, With<Camera3d>>,
             mut exit: MessageWriter<AppExit>| {
                if state.stage + 1 == config.stages.len() {
                    exit.write(AppExit::Success);
                    return;
                }
                state.stage += 1;
                *w = config.stages[state.stage].weather.clone();
                if let Some(q) = config.stages[state.stage].quality {
                    *graphics = q;
                }
                for mut taa in &mut taa {
                    taa.reset = true;
                }
                state.frame = 0;
                state.waiting = false;
                state.samples.clear();
            },
        );
}

fn quantile(sorted: &[f32], p: f32) -> f32 {
    let i = (sorted.len() - 1) as f32 * p.clamp(0., 1.);
    let lo = i.floor() as usize;
    let hi = i.ceil() as usize;
    sorted[lo] + (sorted[hi] - sorted[lo]) * i.fract()
}
/// Shared native birch geometry and PBR materials for the Detail studio.
/// The studio measures the actual mesh bounds to apply project dimensions.
pub(crate) fn detail_birch_assets(
    images: &mut Assets<Image>,
) -> (Vec<Mesh>, [StandardMaterial; 3]) {
    let (bark, leaves, snow) = tree::birch(7721, 1);
    let mut parts = vec![bark];
    parts.extend(leaves);
    parts.push(snow);
    let wood = maps::surface(images, true);
    let foliage = StandardMaterial {
        base_color: Color::linear_rgb(0.18, 0.36, 0.055),
        base_color_texture: Some(maps::leaf_texture(images)),
        alpha_mode: AlphaMode::Mask(0.43),
        double_sided: true,
        cull_mode: None,
        diffuse_transmission: 0.35,
        perceptual_roughness: 0.78,
        reflectance: 0.24,
        ..default()
    };
    let snow = StandardMaterial {
        base_color: Color::linear_rgb(0.93, 0.96, 1.),
        cull_mode: None,
        double_sided: true,
        perceptual_roughness: 0.94,
        reflectance: 0.20,
        ..default()
    };
    (parts, [wood, foliage, snow])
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
