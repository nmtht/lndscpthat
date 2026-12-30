//! Bevy adapter for the engine-neutral reference site. The core has no Bevy dependency.
use bevy::{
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
        render_resource::{PrimitiveTopology, TextureFormat},
        view::screenshot::{Screenshot, save_to_disk},
    },
    time::Real,
};
use render_core::{CAMERA_POSES, FIXTURE_REVISION, mesh::reference_surfaces};
use std::{io::Write, path::PathBuf};

#[derive(Clone, Debug, Resource)]
pub struct LabConfig {
    pub benchmark_camera: Option<usize>,
    pub output: PathBuf,
    pub atmosphere: bool,
    pub headless: bool,
    pub warmup: usize,
    pub samples: usize,
}
impl Default for LabConfig {
    fn default() -> Self {
        Self {
            benchmark_camera: None,
            output: PathBuf::from("benchmarks/output"),
            atmosphere: true,
            headless: false,
            warmup: 180,
            samples: 600,
        }
    }
}
impl LabConfig {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut c = Self::default();
        let mut args = args.into_iter();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--benchmark" => {
                    let n = args
                        .next()
                        .ok_or("--benchmark requires camera 1, 2 or 3")?
                        .parse::<usize>()
                        .map_err(|_| "invalid camera")?;
                    if !(1..=3).contains(&n) {
                        return Err("camera must be 1, 2 or 3".into());
                    }
                    c.benchmark_camera = Some(n - 1);
                }
                "--output" => {
                    c.output = PathBuf::from(args.next().ok_or("--output requires a directory")?)
                }
                "--no-atmosphere" => c.atmosphere = false,
                "--headless" => c.headless = true,
                "--warmup" => {
                    c.warmup = args
                        .next()
                        .ok_or("--warmup requires number")?
                        .parse()
                        .map_err(|_| "invalid warmup")?
                }
                "--samples" => {
                    c.samples = args
                        .next()
                        .ok_or("--samples requires number")?
                        .parse()
                        .map_err(|_| "invalid samples")?;
                    if c.samples == 0 {
                        return Err("samples must be positive".into());
                    }
                }
                _ => {
                    return Err(format!(
                        "unknown argument {a}; use --benchmark 1|2|3 --output DIR --no-atmosphere --headless --warmup N --samples N"
                    ));
                }
            }
        }
        if c.headless && c.benchmark_camera.is_none() {
            return Err("--headless requires --benchmark".into());
        }
        Ok(c)
    }
}

pub struct RenderLabPlugin(pub LabConfig);
impl Plugin for RenderLabPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.0.clone())
            .insert_resource(ClearColor(Color::srgb(0.61, 0.75, 0.85)))
            .init_resource::<ViewMode>()
            .init_resource::<CaptureState>()
            .add_systems(Startup, setup)
            .add_systems(Update, (camera_control, capture));
    }
}
#[derive(Resource, Default)]
struct ViewMode {
    index: usize,
    target: Vec3,
}
#[derive(Component)]
struct LabCamera;
#[derive(Resource)]
struct HeadlessTarget(Handle<Image>);
#[derive(Resource, Default)]
struct CaptureState {
    frame: usize,
    intervals: Vec<f64>,
    finished: bool,
}

fn camera_transform(index: usize) -> Transform {
    let p = CAMERA_POSES[index];
    Transform::from_translation(Vec3::from_array(p.eye))
        .looking_at(Vec3::from_array(p.target), Vec3::from_array(p.up))
}
fn projection(index: usize) -> Projection {
    if index == 2 {
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 115.0,
            },
            near: 0.1,
            far: 500.0,
            ..OrthographicProjection::default_3d()
        })
    } else {
        Projection::Perspective(PerspectiveProjection {
            fov: 50_f32.to_radians(),
            near: 0.1,
            far: 1000.0,
            ..default()
        })
    }
}
fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut media: ResMut<Assets<ScatteringMedium>>,
    mut images: ResMut<Assets<Image>>,
    config: Res<LabConfig>,
    mut mode: ResMut<ViewMode>,
) {
    mode.index = config.benchmark_camera.unwrap_or(0);
    mode.target = Vec3::from_array(CAMERA_POSES[mode.index].target);
    for surface in reference_surfaces() {
        let [r, g, b] = surface.material.srgb;
        let material = materials.add(StandardMaterial {
            base_color: Color::srgb(r, g, b),
            perceptual_roughness: surface.material.roughness,
            metallic: 0.0,
            double_sided: surface.material.name == "grass",
            cull_mode: if surface.material.name == "grass" {
                None
            } else {
                Some(bevy::render::render_resource::Face::Back)
            },
            ..default()
        });
        let data = surface.mesh;
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals)
        .with_inserted_indices(Indices::U32(data.indices));
        commands.spawn((
            Name::new(surface.material.name),
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
        ));
    }
    commands.spawn((
        Name::new("Sun"),
        DirectionalLight {
            shadow_maps_enabled: true,
            illuminance: if config.atmosphere {
                lux::RAW_SUNLIGHT
            } else {
                20_000.0
            },
            ..default()
        },
        Transform::from_xyz(-0.75, 0.8, 0.55).looking_at(Vec3::ZERO, Vec3::Y),
        SunDisk::EARTH,
        CascadeShadowConfigBuilder {
            maximum_distance: 350.0,
            first_cascade_far_bound: 35.0,
            ..default()
        }
        .build(),
    ));
    let mut camera = commands.spawn((
        Name::new("Site camera"),
        LabCamera,
        Camera3d::default(),
        camera_transform(mode.index),
        projection(mode.index),
        Tonemapping::AcesFitted,
        Exposure {
            ev100: if config.atmosphere { 13.0 } else { 10.5 },
        },
    ));
    if config.atmosphere {
        camera.insert((
            AtmosphereSettings::default(),
            AtmosphereEnvironmentMapLight::default(),
        ));
    }
    if config.headless {
        let mut target = Image::new_target_texture(1920, 1080, TextureFormat::Rgba8UnormSrgb, None);
        target.asset_usage = RenderAssetUsages::RENDER_WORLD;
        let handle = images.add(target);
        camera.insert(RenderTarget::Image(handle.clone().into()));
        commands.insert_resource(HeadlessTarget(handle));
    }
    if config.atmosphere {
        commands.spawn(Atmosphere::earth(
            media.add(ScatteringMedium::earth(256, 256)),
        ));
        commands.insert_resource(GlobalAmbientLight::NONE);
    }
    if config.benchmark_camera.is_none() {
        commands.spawn((Text::new("LNDSCPTHAT  /  RENDER LAB 01\n1 Orbit   2 Fly   3 Top   R Reset   F12 Capture\nRMB drag • Wheel zoom • WASD/QE navigate"),TextFont{font_size:FontSize::Px(20.0),..default()},TextColor(Color::WHITE),Node{position_type:PositionType::Absolute,top:px(14),left:px(14),padding:UiRect::all(px(14)),..default()},BackgroundColor(Color::srgba(0.04,0.08,0.07,0.75))));
    }
}

#[derive(SystemParam)]
struct ViewInput<'w> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    buttons: Res<'w, ButtonInput<MouseButton>>,
    motion: Res<'w, AccumulatedMouseMotion>,
    scroll: Res<'w, AccumulatedMouseScroll>,
}

fn camera_control(
    view: ViewInput,
    time: Res<Time>,
    mut mode: ResMut<ViewMode>,
    mut camera: Single<(&mut Transform, &mut Projection), With<LabCamera>>,
    config: Res<LabConfig>,
) {
    let ViewInput {
        keys: input,
        buttons,
        motion,
        scroll,
    } = view;
    if config.benchmark_camera.is_some() {
        return;
    }
    let (t, p) = &mut *camera;
    if let Some(i) = [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3]
        .into_iter()
        .position(|k| input.just_pressed(k))
        .or_else(|| input.just_pressed(KeyCode::KeyR).then_some(mode.index))
    {
        mode.index = i;
        mode.target = Vec3::from_array(CAMERA_POSES[i].target);
        **t = camera_transform(i);
        **p = projection(i);
        return;
    }
    let dt = time.delta_secs();
    let key = |a, b| f32::from(input.pressed(a)) - f32::from(input.pressed(b));
    let side = key(KeyCode::KeyD, KeyCode::KeyA);
    let forward = key(KeyCode::KeyW, KeyCode::KeyS);
    let vertical = key(KeyCode::KeyE, KeyCode::KeyQ);
    let delta = if buttons.pressed(MouseButton::Right) {
        motion.delta * 0.004
    } else {
        Vec2::ZERO
    };
    let zoom = (-scroll.delta.y * 0.12).exp().clamp(0.2, 5.0);
    match mode.index {
        0 => {
            let (yaw, pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
            let distance = (t.translation.distance(mode.target) * zoom).clamp(4.0, 400.0);
            t.rotation = Quat::from_euler(
                EulerRot::YXZ,
                yaw - delta.x,
                (pitch - delta.y).clamp(-1.54, -0.05),
                0.0,
            );
            let pan = (t.right() * side
                + Vec3::Y * vertical
                + Vec3::new(t.forward().x, 0.0, t.forward().z).normalize_or_zero() * forward)
                * dt
                * 18.0;
            mode.target += pan;
            t.translation = mode.target - t.forward() * distance;
        }
        1 => {
            let (yaw, pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
            t.rotation = Quat::from_euler(
                EulerRot::YXZ,
                yaw - delta.x,
                (pitch - delta.y).clamp(-1.54, 1.54),
                0.0,
            );
            let direction =
                (t.right() * side + t.forward() * forward + Vec3::Y * vertical).normalize_or_zero();
            t.translation += direction
                * dt
                * if input.pressed(KeyCode::ShiftLeft) {
                    40.0
                } else {
                    10.0
                };
        }
        _ => {
            t.translation += Vec3::new(side, 0.0, -forward) * dt * 30.0;
            if let Projection::Orthographic(ortho) = &mut **p {
                ortho.scale = (ortho.scale * zoom).clamp(0.05, 15.0);
            }
        }
    }
}

fn capture(
    mut commands: Commands,
    input: Res<ButtonInput<KeyCode>>,
    time: Res<Time<Real>>,
    config: Res<LabConfig>,
    target: Option<Res<HeadlessTarget>>,
    mut state: ResMut<CaptureState>,
    mut exit: MessageWriter<AppExit>,
) {
    if config.benchmark_camera.is_none() {
        if input.just_pressed(KeyCode::F12) {
            if let Err(e) = std::fs::create_dir_all(&config.output) {
                eprintln!("cannot create output: {e}");
                return;
            }
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(config.output.join("interactive.png")));
        }
        return;
    }
    state.frame += 1;
    if state.frame > config.warmup && state.intervals.len() < config.samples {
        state.intervals.push(time.delta_secs_f64() * 1000.0);
    }
    if state.intervals.len() == config.samples && !state.finished {
        state.finished = true;
        let result = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(&config.output)?;
            let stem = format!("camera-{}", config.benchmark_camera.expect("benchmark") + 1);
            let mut f = std::fs::File::create(config.output.join(format!("{stem}.csv")))?;
            writeln!(f, "fixture_revision,frame,wall_ms")?;
            for (i, ms) in state.intervals.iter().enumerate() {
                writeln!(f, "{FIXTURE_REVISION},{i},{ms:.5}")?;
            }
            let mut sorted = state.intervals.clone();
            sorted.sort_by(f64::total_cmp);
            let percentile =
                |p: f64| sorted[((sorted.len() as f64 * p).ceil() as usize).saturating_sub(1)];
            println!(
                "wall frame interval: p50={:.3} ms p95={:.3} ms (not GPU timing)",
                percentile(0.5),
                percentile(0.95)
            );
            let shot = match &target {
                Some(target) => Screenshot::image(target.0.clone()),
                None => Screenshot::primary_window(),
            };
            commands
                .spawn(shot)
                .observe(save_to_disk(config.output.join(format!("{stem}.png"))));
            Ok(())
        })();
        if let Err(e) = result {
            eprintln!("benchmark output failed: {e}");
            exit.write(AppExit::error());
        }
    }
    if state.finished && state.frame > config.warmup + config.samples {
        let path = config.output.join(format!(
            "camera-{}.png",
            config.benchmark_camera.expect("benchmark") + 1
        ));
        if path.is_file() {
            exit.write(AppExit::Success);
        } else if state.frame > config.warmup + config.samples + 60 {
            eprintln!("screenshot did not arrive");
            exit.write(AppExit::error());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn benchmark_arguments() {
        assert_eq!(
            LabConfig::parse(["--benchmark".into(), "3".into()])
                .unwrap()
                .benchmark_camera,
            Some(2)
        );
        assert!(LabConfig::parse(["--benchmark".into(), "0".into()]).is_err());
        assert!(LabConfig::parse(["--samples".into(), "0".into()]).is_err());
    }
}
