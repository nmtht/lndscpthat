mod maps;
mod panel;
mod tree;
use bevy::{
    app::ScheduleRunnerPlugin,
    camera::{Exposure, Hdr, RenderTarget, ScalingMode},
    core_pipeline::tonemapping::Tonemapping,
    light::{CascadeShadowConfigBuilder, Skybox},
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

#[derive(Resource, PartialEq, Clone)]
struct Weather {
    hour: i32,
    cover: i32,
    fog: i32,
    ibl: i32,
    ao: i32,
    shadow: bool,
}
impl Default for Weather {
    fn default() -> Self {
        Self {
            hour: 16,
            cover: 4,
            fog: 3,
            ibl: 5,
            ao: 4,
            shadow: true,
        }
    }
}
#[derive(Resource)]
struct Shot(Handle<Image>);
pub fn run(shot: bool) -> AppExit {
    let mut app = App::new();
    if shot {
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
        .add_systems(Update, capture);
    } else {
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "lndscpthat!   /   Betula pendula".into(),
                resolution: WindowResolution::new(1440, 900),
                ..default()
            }),
            ..default()
        }));
    }
    app.insert_resource(GlobalAmbientLight::NONE)
        .init_resource::<Weather>()
        .init_resource::<panel::View>()
        .add_systems(Startup, (scene, panel::setup))
        .add_systems(Update, (panel::controls, lighting, panel::update).chain())
        .run()
}
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    windows: Query<&Window>,
) {
    let [bark, leaves] = tree::birch();
    let mut ground = Plane3d::default().mesh().size(600., 600.).build();
    if let Some(bevy::mesh::VertexAttributeValues::Float32x2(uv)) =
        ground.attribute_mut(Mesh::ATTRIBUTE_UV_0)
    {
        for p in uv {
            *p = [p[0] * 86., p[1] * 86.];
        }
    }
    ground.generate_tangents().unwrap();
    commands.spawn((
        Name::new("Ground"),
        Mesh3d(meshes.add(ground)),
        MeshMaterial3d(materials.add(maps::surface(&mut images, false))),
    ));
    commands
        .spawn((
            Name::new("Betula pendula"),
            Mesh3d(meshes.add(bark)),
            MeshMaterial3d(materials.add(maps::surface(&mut images, true))),
        ))
        .with_child((
            Mesh3d(meshes.add(leaves)),
            MeshMaterial3d(materials.add(StandardMaterial {
                double_sided: true,
                cull_mode: None,
                perceptual_roughness: 0.72,
                ..default()
            })),
        ));
    commands.spawn((
        DirectionalLight::default(),
        CascadeShadowConfigBuilder {
            first_cascade_far_bound: 22.,
            maximum_distance: 90.,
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
        let h = images.add(Image::new_target_texture(
            1280,
            800,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        cam.insert(RenderTarget::Image(h.clone().into()));
        commands.insert_resource(Shot(h));
    }
}
fn lighting(
    mut commands: Commands,
    w: Res<Weather>,
    mut images: ResMut<Assets<Image>>,
    camera: Single<Entity, With<Camera3d>>,
    mut last_sky: Local<Option<(i32, i32, i32)>>,
    mut sun: Single<(&mut DirectionalLight, &mut Transform)>,
) {
    if !w.is_changed() {
        return;
    }
    let phase = (w.hour as f32 - 6.) * std::f32::consts::PI / 14.;
    let altitude = phase.sin().max(0.);
    let day = 0.024 + altitude.sqrt();
    let warm = (1. - altitude).powi(2);
    let overcast = w.cover as f32 / 10.;
    let dir = Vec3::new(phase.cos(), altitude, 0.46).normalize();
    sun.0.illuminance = 82000. * altitude.sqrt() * (1. - overcast.powi(2));
    sun.0.shadow_maps_enabled = w.shadow;
    sun.0.color = Color::srgb(1., 0.96 - warm * 0.36, 0.88 - warm * 0.6);
    *sun.1 = Transform::from_translation(dir).looking_at(Vec3::ZERO, Vec3::Y);
    let mut cam = commands.entity(*camera);
    let key = (w.hour, w.cover, w.ibl);
    if *last_sky != Some(key) {
        *last_sky = Some(key);
        let sky = images.add(maps::sky(dir, overcast, warm));
        // Bevy only derives the filtered maps on cameras without an existing probe.
        cam.remove::<EnvironmentMapLight>();
        cam.insert((
            Skybox {
                image: Some(sky.clone()),
                brightness: 12500. * day,
                ..default()
            },
            GeneratedEnvironmentMapLight {
                environment_map: sky,
                intensity: day * w.ibl as f32 * 3600.,
                ..default()
            },
        ));
    }
    cam.insert(DistanceFog {
        color: Color::linear_rgb(1.47 * day, 1.66 * day, 1.79 * day),
        falloff: FogFalloff::ExponentialSquared {
            density: w.fog as f32 * 0.003,
        },
        ..default()
    });
    if w.ao > 0 {
        cam.insert(ScreenSpaceAmbientOcclusion {
            radius: w.ao as f32 * 0.15,
            ..default()
        });
    } else {
        cam.remove::<ScreenSpaceAmbientOcclusion>();
    }
}
fn capture(mut cmd: Commands, target: Res<Shot>, mut frame: Local<u32>) {
    *frame += 1;
    if *frame == 10 {
        cmd.spawn(Screenshot::image(target.0.clone()))
            .observe(save_to_disk("birch.png"))
            .observe(
                |_: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                    exit.write(AppExit::Success);
                },
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_environment_invalidates_probe_but_fog_keeps_it() {
        let mut app = App::new();
        app.init_resource::<Weather>()
            .init_resource::<Assets<Image>>()
            .add_systems(Update, lighting);
        let world = app.world_mut();
        world.spawn((DirectionalLight::default(), Transform::default()));
        let cam = world.spawn(Camera3d::default()).id();
        app.update();
        let sky = app
            .world()
            .get::<GeneratedEnvironmentMapLight>(cam)
            .unwrap()
            .clone();
        app.world_mut()
            .entity_mut(cam)
            .insert(EnvironmentMapLight::default());
        app.world_mut().resource_mut::<Weather>().fog = 8;
        app.update();
        assert!(app.world().get::<EnvironmentMapLight>(cam).is_some());
        app.world_mut().resource_mut::<Weather>().hour = 22;
        app.world_mut().resource_mut::<Weather>().ao = 0;
        app.update();
        let entity = app.world().entity(cam);
        assert!(entity.get::<EnvironmentMapLight>().is_none());
        assert!(entity.get::<ScreenSpaceAmbientOcclusion>().is_none());
        assert!(
            entity
                .get::<GeneratedEnvironmentMapLight>()
                .unwrap()
                .intensity
                < sky.intensity
        );
    }
}
