//! Animated sky and continuous weather state. Only a small material uniform is
//! updated every frame; the expensive HDR environment map is not rebuilt as
//! cloud textures move.
use super::*;
use bevy::{
    asset::embedded_asset,
    reflect::TypePath,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
};

#[derive(Resource, Default, Debug)]
pub(super) struct Simulation {
    pub elapsed: f32,
    pub cloud_offset: Vec2,
    pub wetness: f32,
}
impl Simulation {
    fn advance(&mut self, dt: f32, weather: &Weather) {
        self.elapsed += dt;
        self.cloud_offset += Vec2::new(0.92, 0.38).normalize() * (weather.wind as f32 * 0.024 * dt);
        // Accumulation and drying are deliberately different time constants.
        let target = if weather.precipitation == 1 {
            weather.intensity as f32 * 0.1
        } else {
            0.
        };
        let rate = if target > self.wetness { 0.65 } else { 0.10 };
        self.wetness += (target - self.wetness).clamp(-rate * dt, rate * dt);
    }
    pub fn wet_bucket(&self) -> i32 {
        (self.wetness * 20.).round() as i32
    }
}
pub(super) fn tick(
    time: Res<Time<Real>>,
    weather: Res<Weather>,
    shot: Option<Res<ShotConfig>>,
    mut simulation: ResMut<Simulation>,
) {
    // Headless screenshot sequences advance fixed simulation time rather than
    // using slow CPU render wall time. Live rendering uses actual frame delta.
    let dt = if shot.is_some() {
        0.24
    } else {
        time.delta_secs().min(0.2)
    };
    simulation.advance(dt, &weather);
}
#[derive(Clone, Copy, Debug, ShaderType)]
struct SkyParams {
    camera: Vec4,
    cloud: Vec4, // offset.xy, cloud coverage, quality
    sun: Vec4,   // direction.xyz, warm
    light: Vec4, // twilight, exposed brightness, unused
}
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(super) struct CloudMaterial {
    #[uniform(0)]
    params: SkyParams,
}
impl Material for CloudMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://studio/grove/clouds.wesl".into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
}
#[derive(Component)]
pub(super) struct CloudDome;
pub(super) fn install(app: &mut App) {
    embedded_asset!(app, "clouds.wesl");
    app.add_plugins(MaterialPlugin::<CloudMaterial>::default())
        .init_resource::<Simulation>()
        .add_systems(Startup, setup);
}
fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<CloudMaterial>>,
    layer: Option<Res<project_scene::EnvironmentLayer>>,
) {
    let mut dome = Sphere::new(1.).mesh().uv(64, 32);
    dome.invert_winding().expect("cloud dome triangles");
    let mut entity = commands.spawn((
        Name::new("Animated cloud sky dome"),
        CloudDome,
        Mesh3d(meshes.add(dome)),
        MeshMaterial3d(materials.add(CloudMaterial {
            params: SkyParams {
                camera: Vec4::ZERO,
                cloud: Vec4::ZERO,
                sun: Vec4::Y,
                light: Vec4::ONE,
            },
        })),
        Visibility::Hidden,
        NotShadowCaster,
    ));
    if let Some(layer) = layer {
        entity.insert(bevy::camera::visibility::RenderLayers::layer(layer.0));
    }
}
#[allow(clippy::type_complexity)]
pub(super) fn clouds(
    weather: Res<Weather>,
    quality: Res<graphics::GraphicsSettings>,
    simulation: Res<Simulation>,
    camera: Single<
        (&Transform, &Exposure, &Projection),
        (
            With<Camera3d>,
            Without<NonProjectCamera>,
            Without<CloudDome>,
        ),
    >,
    mut dome: Single<
        (
            &mut Transform,
            &mut Visibility,
            &MeshMaterial3d<CloudMaterial>,
        ),
        With<CloudDome>,
    >,
    mut materials: ResMut<Assets<CloudMaterial>>,
    project_layer: Option<Res<project_scene::EnvironmentLayer>>,
) {
    let active = quality.clouds != 0 && matches!(camera.2, Projection::Perspective(_));
    *dome.1 = if active {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if !active {
        return;
    }
    // The sky dome is always behind in-range scene objects and inside the
    // perspective far clip. The static skybox remains a low-cost fallback.
    dome.0.translation = camera.0.translation;
    let distance = if project_layer.is_some() {
        // Project geometry can extend beyond the demonstration's draw distance;
        // never put a nearer opaque cloud dome in front of authored objects.
        match camera.2 {
            Projection::Perspective(p) => p.far,
            _ => quality.draw_distance(),
        }
    } else {
        quality.draw_distance()
    };
    dome.0.scale = Vec3::splat(distance * 0.985);
    let direction = solar(weather.minutes, weather.season);
    let twilight = smooth(-0.15, 0.07, direction.y);
    let warm = (1. - smooth(0., 0.55, direction.y)) * twilight;
    let sky_brightness = (11200. * direction.y.max(0.).sqrt() + 250. * twilight).max(0.65);
    if let Some(mut material) = materials.get_mut(&dome.2.0) {
        material.params = SkyParams {
            camera: camera.0.translation.extend(0.),
            cloud: Vec4::new(
                simulation.cloud_offset.x,
                simulation.cloud_offset.y,
                weather.cover as f32 * 0.1,
                quality.clouds as f32,
            ),
            sun: direction.extend(warm),
            light: Vec4::new(twilight, sky_brightness * camera.1.exposure(), 0., 0.),
        };
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn integrated_cloud_motion_respects_wind_and_time() {
        let mut s = Simulation::default();
        let mut w = Weather {
            wind: 5,
            ..default()
        };
        s.advance(1., &w);
        let first = s.cloud_offset;
        s.advance(2., &w);
        assert!((s.cloud_offset - first * 3.).length() < 1e-5);
        w.wind = 0;
        let previous = s.cloud_offset;
        s.advance(2., &w);
        assert_eq!(s.cloud_offset, previous);
    }
    #[test]
    fn wetness_accumulates_and_drains_gradually() {
        let mut s = Simulation::default();
        let mut w = Weather {
            precipitation: 1,
            intensity: 8,
            ..default()
        };
        s.advance(0.5, &w);
        assert!(s.wetness > 0. && s.wetness < 0.8);
        s.advance(2., &w);
        assert!((s.wetness - 0.8).abs() < 1e-5);
        w.precipitation = 0;
        s.advance(1., &w);
        assert!((s.wetness - 0.7).abs() < 1e-5);
        s.advance(20., &w);
        assert_eq!(s.wetness, 0.);
    }
}
