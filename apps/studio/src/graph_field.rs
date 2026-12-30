//! GPU density preview, intentionally approximate and never used for exact geometry.
use super::{Config, LandscapeCamera, State};
use bevy::{
    asset::embedded_asset,
    camera::ScalingMode,
    prelude::*,
    reflect::TypePath,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
};
const LIMIT: usize = 32;
#[derive(Clone, Debug, ShaderType)]
struct FieldParams {
    settings: Vec4,
    segments: [Vec4; LIMIT],
    widths: [Vec4; LIMIT],
    boundary: [Vec4; LIMIT],
}
impl Default for FieldParams {
    fn default() -> Self {
        Self {
            settings: Vec4::ZERO,
            segments: [Vec4::ZERO; LIMIT],
            widths: [Vec4::ZERO; LIMIT],
            boundary: [Vec4::ZERO; LIMIT],
        }
    }
}
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct FieldMaterial {
    #[uniform(0)]
    params: FieldParams,
}
impl Material for FieldMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://studio/graph_field.wesl".into()
    }
}
#[derive(Component)]
struct FieldPlane;
pub(super) fn install(app: &mut App) {
    embedded_asset!(app, "graph_field.wesl");
    app.add_plugins(MaterialPlugin::<FieldMaterial>::default())
        .add_systems(Startup, setup)
        .add_systems(Update, update);
}
fn setup(
    mut commands: Commands,
    mut materials: ResMut<Assets<FieldMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    commands.spawn((
        FieldPlane,
        Mesh3d(meshes.add(Plane3d::default().mesh().size(1., 1.))),
        MeshMaterial3d(materials.add(FieldMaterial {
            params: FieldParams::default(),
        })),
        Visibility::Hidden,
    ));
}
type PreviewCamera<'w, 's> = Single<
    'w,
    's,
    (&'static mut Transform, &'static mut Projection),
    (With<LandscapeCamera>, Without<FieldPlane>),
>;
fn update(
    config: Res<Config>,
    state: Res<State>,
    mut materials: ResMut<Assets<FieldMaterial>>,
    mut plane: Single<
        (
            &MeshMaterial3d<FieldMaterial>,
            &mut Visibility,
            &mut Transform,
        ),
        With<FieldPlane>,
    >,
    mut camera: PreviewCamera,
    mut last: Local<Option<u64>>,
) {
    *plane.1 = if state.field_preview {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    if !state.field_preview {
        return;
    }
    if config.demo {
        *camera.0 = Transform::from_xyz(0., 135., 0.).looking_at(Vec3::ZERO, Vec3::NEG_Z);
        *camera.1 = Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 115.,
            },
            ..OrthographicProjection::default_3d()
        });
    }
    if *last == Some(state.serial) {
        return;
    }
    *last = Some(state.serial);
    let site = state.model.site().unwrap();
    let Ok(sources) = site.sources(
        |id| state.model.get(id).map(|e| &e.shape),
        state.model.frame().origin,
    ) else {
        return;
    };
    let frame = state.model.frame();
    let mut params = FieldParams::default();
    let mut n = 0;
    for path in sources.paths.values() {
        for pair in path.axis.windows(2) {
            if n == LIMIT {
                break;
            }
            let (Some(a), Some(b)) = (frame.to_render(pair[0], 0.), frame.to_render(pair[1], 0.))
            else {
                continue;
            };
            params.segments[n] = Vec4::new(a[0], a[2], b[0], b[2]);
            params.widths[n].x = (path.width / 2.) as f32;
            n += 1;
        }
    }
    let mut border = 0;
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for (a, b) in sources
        .boundary
        .iter()
        .zip(sources.boundary.iter().cycle().skip(1))
        .take(LIMIT)
    {
        let (Some(a), Some(b)) = (frame.to_render(*a, 0.), frame.to_render(*b, 0.)) else {
            continue;
        };
        let pa = Vec2::new(a[0], a[2]);
        let pb = Vec2::new(b[0], b[2]);
        min = min.min(pa).min(pb);
        max = max.max(pa).max(pb);
        params.boundary[border] = Vec4::new(pa.x, pa.y, pb.x, pb.y);
        border += 1;
    }
    params.settings = Vec4::new(
        sources.trees.density as f32,
        n as f32,
        border as f32,
        sources.grass.density as f32,
    );
    if let Some(mut material) = materials.get_mut(&plane.0.0) {
        material.params = params;
    }
    if min.is_finite() && max.is_finite() {
        let center = (min + max) * 0.5;
        let elevation = sources
            .terrain
            .samples
            .iter()
            .map(|s| s.elevation)
            .fold(f64::NEG_INFINITY, f64::max) as f32
            + 8.;
        plane.2.translation = Vec3::new(center.x, elevation, center.y);
        plane.2.scale = Vec3::new((max.x - min.x).max(0.1), 1., (max.y - min.y).max(0.1));
    }
}
