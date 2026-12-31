//! The native project 3D viewport runs the same Grove atmosphere and PBR
//! renderer. Its vegetation and engineering geometry come from the document,
//! never from the randomly planted demo. Environment settings are session-only.
use super::*;
use bevy::{asset::RenderAssetUsages, mesh::Indices, render::render_resource::PrimitiveTopology};
use std::collections::HashSet;

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Environment {
    pub minutes: i32,
    pub season: i32,
    /// 0 sun, 1 clouds, 2 overcast, 3 rain, 4 snow.
    pub weather: u8,
    /// None uses the existing Grove graphics settings. Otherwise 0=low, 1=medium, 2=high.
    pub quality: Option<u8>,
}
impl Default for Environment {
    fn default() -> Self {
        Self {
            minutes: 960,
            season: 175,
            weather: 1,
            quality: None,
        }
    }
}
impl Environment {
    fn weather(self) -> Weather {
        let (cover, fog, precipitation) = match self.weather {
            0 => (0, 1, 0),
            2 => (10, 3, 0),
            3 => (8, 2, 1),
            4 => (8, 3, 2),
            _ => (2, 1, 0),
        };
        Weather {
            minutes: self.minutes.rem_euclid(1440),
            season: self.season.rem_euclid(365),
            cover,
            fog,
            precipitation,
            intensity: if precipitation == 1 { 8 } else { 7 },
            ..default()
        }
    }
}
#[derive(Resource)]
pub(super) struct EnvironmentLayer(pub usize);

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct EnvironmentStage;

pub(crate) fn install(app: &mut App, layer: usize, headless: bool) {
    // All environmental entities use the project's camera layer. No second
    // window or independent model. Do not initialize Grove's planted demo.
    let (graphics, _) = graphics::initial(headless);
    atmosphere::install(app);
    app.init_resource::<Environment>()
        .init_resource::<Weather>()
        .insert_resource(EnvironmentLayer(layer))
        .insert_resource(graphics)
        .insert_resource(DirectionalLightShadowMap { size: 2048 })
        .insert_resource(GlobalAmbientLight::NONE)
        .add_systems(Startup, setup_precipitation)
        .add_systems(
            Update,
            (
                sync,
                atmosphere::tick,
                graphics::apply,
                lighting,
                season_assets,
                atmosphere::clouds,
                precipitation::update,
            )
                .chain()
                .in_set(EnvironmentStage)
                .run_if(viewport_active),
        );
}

fn viewport_active(camera: Query<&Camera, With<Camera3d>>) -> bool {
    camera.iter().any(|c| c.is_active)
}

fn setup_precipitation(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    layer: Res<EnvironmentLayer>,
) {
    precipitation::spawn_for_scene(&mut commands, &mut meshes, &mut materials, Some(layer.0));
}

fn sync(
    environment: Res<Environment>,
    mut weather: ResMut<Weather>,
    mut graphics: ResMut<graphics::GraphicsSettings>,
) {
    let next = environment.weather();
    if *weather != next {
        *weather = next;
    }
    if let Some(preset) = environment.quality {
        let next = graphics::GraphicsSettings::preset(preset);
        if *graphics != next {
            *graphics = next;
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlantPart {
    Bark,
    Leaf(usize),
    Snow,
}
impl PlantPart {
    fn visible(self, phenology: planting::Phenology) -> bool {
        match self {
            Self::Bark => true,
            Self::Leaf(i) => phenology.leaf_fraction > (i as f32 + 0.35) / tree::LEAF_GROUPS as f32,
            Self::Snow => phenology.snow > 0.43,
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProjectGround {
    dry: StandardMaterial,
    snow: StandardMaterial,
}
/// Modelled project elevations are not implemented yet. Use a horizontal
/// datum with physically scaled scanned materials, not invented demo hills.
pub(crate) fn ground_assets(images: &mut Assets<Image>) -> (StandardMaterial, ProjectGround) {
    let dry = maps::ground(images);
    let snow = maps::snow_floor(images);
    (dry.clone(), ProjectGround { dry, snow })
}

impl ProjectGround {
    pub(crate) fn mesh(size: f32) -> Mesh {
        let a = size * 0.5;
        let points = [[-a, 0., -a], [-a, 0., a], [a, 0., a], [a, 0., -a]];
        let uv = points.map(|p| [p[0] * 0.52, p[2] * 0.52]);
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points.to_vec())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; 4])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv.to_vec())
        .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
        mesh.generate_tangents().expect("project ground UVs");
        mesh
    }
}
/// Rain wets the actual selected paving material; its type, construction,
/// texture and colour keys remain the document's own data.
#[derive(Component, Clone, Copy)]
pub(crate) struct ProjectWetSurface {
    pub dry_color: Color,
    pub dry_roughness: f32,
}
#[allow(clippy::type_complexity)]
fn season_assets(
    weather: Res<Weather>,
    simulation: Res<atmosphere::Simulation>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut plants: Query<(
        Ref<PlantPart>,
        &MeshMaterial3d<StandardMaterial>,
        &mut Visibility,
    )>,
    ground: Query<(Ref<ProjectGround>, &MeshMaterial3d<StandardMaterial>)>,
    paving: Query<(Ref<ProjectWetSurface>, &MeshMaterial3d<StandardMaterial>)>,
    mut previous: Local<Option<(i32, i32, i32)>>,
) {
    let key = (
        weather.season,
        weather.precipitation,
        simulation.wet_bucket(),
    );
    let changed = *previous != Some(key);
    *previous = Some(key);
    let mut phenology = planting::phenology(weather.season, weather.precipitation);
    phenology.wet = simulation.wet_bucket() as f32 / 20.;
    let wet = phenology.wet;
    let mut adjusted = HashSet::new();
    for (part, handle, mut visibility) in &mut plants {
        // Recreated meshes on document edits must adopt the active season even
        // when the weather is unchanged. Shared assets are mutated only once.
        if !changed && !part.is_added() {
            continue;
        }
        *visibility = if part.visible(phenology) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if !adjusted.insert(handle.0.id()) {
            continue;
        }
        if let Some(mut mat) = materials.get_mut(&handle.0) {
            match *part {
                PlantPart::Bark => {
                    mat.perceptual_roughness = 1. - wet * 0.40;
                    mat.reflectance = 0.5 + wet * 0.08;
                    mat.base_color =
                        Color::linear_rgb(1. - wet * 0.25, 1. - wet * 0.25, 1. - wet * 0.24);
                }
                PlantPart::Leaf(_) => {
                    let summer = Vec3::new(0.19, 0.35, 0.046)
                        .lerp(Vec3::new(0.31, 0.43, 0.075), phenology.spring);
                    let c = summer.lerp(Vec3::new(0.80, 0.46, 0.045), phenology.autumn)
                        * (1. - wet * 0.2);
                    mat.base_color = Color::linear_rgb(c.x, c.y, c.z);
                    mat.perceptual_roughness = 0.78 - wet * 0.34;
                    mat.reflectance = 0.24 + wet * 0.12;
                }
                PlantPart::Snow => {}
            }
        }
    }
    for (g, handle) in &ground {
        if !changed && !g.is_added() {
            continue;
        }
        let source = if phenology.snow > 0.56 {
            &g.snow
        } else {
            &g.dry
        };
        if let Some(mut m) = materials.get_mut(&handle.0) {
            let c = if phenology.snow > 0.56 {
                Vec3::ONE
            } else {
                Vec3::new(0.29, 0.34, 0.22).lerp(Vec3::new(0.42, 0.32, 0.20), phenology.autumn)
            } * (1. - 0.25 * wet);
            m.base_color = Color::linear_rgb(c.x, c.y, c.z);
            m.base_color_texture = source.base_color_texture.clone();
            m.normal_map_texture = source.normal_map_texture.clone();
            m.occlusion_texture = source.occlusion_texture.clone();
            m.metallic_roughness_texture = source.metallic_roughness_texture.clone();
            m.perceptual_roughness = 0.97 - wet * 0.71;
            m.reflectance = 0.30 + wet * 0.24;
        }
    }
    for (p, handle) in &paving {
        if !changed && !p.is_added() {
            continue;
        }
        if let Some(mut m) = materials.get_mut(&handle.0) {
            let c = p.dry_color.to_linear();
            m.base_color = Color::linear_rgba(
                c.red * (1. - 0.25 * wet),
                c.green * (1. - 0.25 * wet),
                c.blue * (1. - 0.25 * wet),
                c.alpha,
            );
            m.perceptual_roughness = (p.dry_roughness - wet * 0.46).max(0.12);
            m.reflectance = 0.3 + wet * 0.24;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn environment_controls_independent() {
        let mut e = Environment {
            minutes: 22 * 60,
            season: 18,
            weather: 3,
            quality: Some(0),
        };
        let w = e.weather();
        assert_eq!((w.minutes, w.season, w.precipitation), (22 * 60, 18, 1));
        e.weather = 4;
        assert_eq!(e.weather().precipitation, 2);
        assert!(solar(w.minutes, w.season).y < 0.);
    }
    #[test]
    fn plant_parts_have_seasonal_visibility_without_identity_change() {
        let summer = planting::phenology(175, 0);
        let winter = planting::phenology(18, 2);
        assert!(PlantPart::Bark.visible(summer) && PlantPart::Bark.visible(winter));
        for group in 0..tree::LEAF_GROUPS {
            assert!(PlantPart::Leaf(group).visible(summer));
            assert!(!PlantPart::Leaf(group).visible(winter));
        }
        assert!(!PlantPart::Snow.visible(summer));
        assert!(PlantPart::Snow.visible(winter));
    }
}
