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
        .insert_resource(ProjectLodPolicy(graphics.detail))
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

fn viewport_active(camera: Query<&Camera, (With<Camera3d>, Without<NonProjectCamera>)>) -> bool {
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
    mut lod: ResMut<ProjectLodPolicy>,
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
    if lod.0 != graphics.detail {
        lod.0 = graphics.detail;
    }
}

/// Native project model keys, intentionally restricted to known visual assets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ProjectPlantModel {
    Birch,
    Spruce,
    Shrub,
    Fern,
}
impl ProjectPlantModel {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "grove/birch/procedural" => Some(Self::Birch),
            "grove/spruce/procedural" => Some(Self::Spruce),
            "grove/shrub/procedural" => Some(Self::Shrub),
            "grove/fern/scanned" => Some(Self::Fern),
            _ => None,
        }
    }
    pub fn effective_lod(self, lod: u8) -> u8 {
        match self {
            Self::Birch | Self::Shrub => lod.min(2),
            Self::Spruce | Self::Fern => 0,
        }
    }
    pub fn foliage_visible(self, season: i32) -> bool {
        let p = planting::phenology(season, 0);
        match self {
            Self::Spruce => true,
            Self::Fern => p.snow < 0.57,
            Self::Birch | Self::Shrub => p.leaf_fraction > 0.35 / tree::LEAF_GROUPS as f32,
        }
    }
}
/// Project viewport's actual renderer settings determine LOD. Existing demo
/// graphics configuration is unchanged; session presets never alter records.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub(crate) struct ProjectLodPolicy(pub u8);
impl ProjectLodPolicy {
    pub fn choose(self, distance: f32, size: f32, previous: Option<u8>) -> u8 {
        let scale = (size / 10.).clamp(0.45, 2.);
        let near = [0., 8., 14.][self.0.min(2) as usize] * scale;
        let mid = [12., 22., 35.][self.0.min(2) as usize] * scale;
        // A 15% deadband avoids flickering when an orbit crosses a threshold.
        let wanted = if near > 0. && distance < near {
            0
        } else if distance < mid {
            1
        } else {
            2
        };
        match previous {
            Some(0) if near > 0. && distance < near * 1.15 => 0,
            Some(1) if (near == 0. || distance > near * 0.85) && distance < mid * 1.15 => 1,
            Some(2) if distance > mid * 0.85 => 2,
            _ => wanted,
        }
    }
}
/// All parts use a shared material slot and stable structural role across LOD.
pub(crate) fn project_plant_meshes(
    model: ProjectPlantModel,
    lod: u8,
) -> Vec<(Mesh, usize, PlantPart)> {
    match model {
        ProjectPlantModel::Birch | ProjectPlantModel::Shrub => {
            let (wood, leaves, snow) = if model == ProjectPlantModel::Birch {
                tree::project_birch(7721, model.effective_lod(lod) as usize)
            } else {
                tree::shrub(3807, model.effective_lod(lod) as usize)
            };
            let mut parts = vec![(
                wood,
                0,
                if model == ProjectPlantModel::Birch {
                    PlantPart::Bark
                } else {
                    PlantPart::Wood
                },
            )];
            parts.extend(leaves.into_iter().enumerate().map(|(i, m)| {
                (
                    m,
                    1,
                    if model == ProjectPlantModel::Birch {
                        PlantPart::Leaf(i)
                    } else {
                        PlantPart::ShrubLeaf(i)
                    },
                )
            }));
            parts.push((snow, 2, PlantPart::Snow));
            parts
        }
        ProjectPlantModel::Spruce => {
            let [wood, needles] = tree::spruce(9031);
            vec![(wood, 0, PlantPart::Wood), (needles, 1, PlantPart::Needles)]
        }
        ProjectPlantModel::Fern => {
            let mesh = fern::meshes()
                .into_iter()
                .next()
                .expect("embedded CC0 fern");
            vec![(mesh, 0, PlantPart::Fern)]
        }
    }
}
pub(crate) fn project_plant_materials(
    model: ProjectPlantModel,
    images: &mut Assets<Image>,
) -> Vec<StandardMaterial> {
    let snow = StandardMaterial {
        base_color: Color::linear_rgb(0.93, 0.96, 1.),
        cull_mode: None,
        double_sided: true,
        perceptual_roughness: 0.94,
        reflectance: 0.20,
        ..default()
    };
    match model {
        ProjectPlantModel::Birch | ProjectPlantModel::Shrub => {
            let bark = if model == ProjectPlantModel::Birch {
                maps::surface(images, true)
            } else {
                maps::wood(images)
            };
            let foliage = StandardMaterial {
                base_color: Color::linear_rgb(0.22, 0.41, 0.075),
                base_color_texture: Some(if model == ProjectPlantModel::Birch {
                    maps::leaf_texture(images)
                } else {
                    maps::shrub_leaf(images)
                }),
                alpha_mode: AlphaMode::Mask(0.43),
                double_sided: true,
                cull_mode: None,
                diffuse_transmission: if model == ProjectPlantModel::Birch {
                    0.42
                } else {
                    0.32
                },
                perceptual_roughness: 0.78,
                reflectance: 0.24,
                ..default()
            };
            vec![bark, foliage, snow]
        }
        ProjectPlantModel::Spruce => vec![
            maps::wood(images),
            StandardMaterial {
                base_color_texture: Some(maps::fir_twig(images)),
                alpha_mode: AlphaMode::Mask(0.45),
                double_sided: true,
                cull_mode: None,
                diffuse_transmission: 0.14,
                perceptual_roughness: 0.93,
                reflectance: 0.15,
                ..default()
            },
        ],
        ProjectPlantModel::Fern => vec![maps::fern(images)],
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlantPart {
    Bark,
    Wood,
    Leaf(usize),
    ShrubLeaf(usize),
    Needles,
    Fern,
    Snow,
}
impl PlantPart {
    fn visible(self, phenology: planting::Phenology) -> bool {
        match self {
            Self::Bark | Self::Wood | Self::Needles => true,
            Self::Leaf(i) | Self::ShrubLeaf(i) => {
                phenology.leaf_fraction > (i as f32 + 0.35) / tree::LEAF_GROUPS as f32
            }
            Self::Fern => phenology.snow < 0.57,
            Self::Snow => phenology.snow > 0.43,
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProjectGround {
    dry: StandardMaterial,
    snow: StandardMaterial,
}
/// Shared scanned ground/snow materials for the actual TIN or an explicit
/// flat reference datum when no survey exists.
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
/// Season state for a render-only authored field. All tiles share two material
/// handles and their visibility never changes authored project records.
#[derive(Component, Clone, Copy)]
pub(crate) struct ProjectRainPatch;
#[derive(Component, Clone, Copy)]
pub(crate) struct ProjectCover {
    pub meadow: bool,
}
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn season_assets(
    weather: Res<Weather>,
    simulation: Res<atmosphere::Simulation>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut plants: Query<
        (
            Ref<PlantPart>,
            &MeshMaterial3d<StandardMaterial>,
            &mut Visibility,
        ),
        (Without<ProjectCover>, Without<ProjectRainPatch>),
    >,
    ground: Query<(Ref<ProjectGround>, &MeshMaterial3d<StandardMaterial>)>,
    paving: Query<(Ref<ProjectWetSurface>, &MeshMaterial3d<StandardMaterial>)>,
    mut covers: Query<
        (
            Ref<ProjectCover>,
            &MeshMaterial3d<StandardMaterial>,
            &mut Visibility,
        ),
        (Without<PlantPart>, Without<ProjectRainPatch>),
    >,
    mut rain_patches: Query<
        (
            Ref<ProjectRainPatch>,
            &MeshMaterial3d<StandardMaterial>,
            &mut Visibility,
        ),
        (Without<PlantPart>, Without<ProjectCover>),
    >,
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
                PlantPart::Leaf(_) | PlantPart::ShrubLeaf(_) => {
                    let shrub = matches!(*part, PlantPart::ShrubLeaf(_));
                    let summer = if shrub {
                        Vec3::new(0.37, 0.56, 0.20)
                    } else {
                        Vec3::new(0.24, 0.40, 0.11)
                    }
                    .lerp(Vec3::new(0.34, 0.48, 0.12), phenology.spring);
                    let c = summer.lerp(Vec3::new(0.84, 0.46, 0.08), phenology.autumn)
                        * (1. - wet * 0.20);
                    mat.base_color = Color::linear_rgb(c.x, c.y, c.z);
                    mat.perceptual_roughness = 0.78 - wet * 0.34;
                    mat.reflectance = 0.24 + wet * 0.12;
                }
                PlantPart::Wood => {
                    mat.base_color = Color::linear_rgb(
                        0.87 * (1. - wet * 0.25),
                        0.81 * (1. - wet * 0.25),
                        0.72 * (1. - wet * 0.25),
                    );
                    mat.perceptual_roughness = 0.98 - wet * 0.35;
                }
                PlantPart::Needles | PlantPart::Fern => {
                    // Preserve the actual scanned foliage texture; evergreen
                    // needles remain green, fern appearance is illustrative.
                    let tint = if *part == PlantPart::Fern {
                        Vec3::ONE.lerp(Vec3::new(0.8, 0.67, 0.40), phenology.autumn * 0.65)
                    } else {
                        Vec3::ONE
                    };
                    let c = tint * (1. - wet * 0.22);
                    mat.base_color = Color::linear_rgb(c.x, c.y, c.z);
                    mat.perceptual_roughness = 0.91 - wet * 0.3;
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
                Vec3::new(0.126, 0.184, 0.093).lerp(Vec3::new(0.19, 0.137, 0.083), phenology.autumn)
            } * (1. - 0.25 * wet);
            m.base_color = Color::linear_rgb(c.x, c.y, c.z);
            m.base_color_texture = source.base_color_texture.clone();
            m.normal_map_texture = source.normal_map_texture.clone();
            m.occlusion_texture = source.occlusion_texture.clone();
            m.metallic_roughness_texture = source.metallic_roughness_texture.clone();
            m.perceptual_roughness = 0.97 - wet * 0.45;
            m.reflectance = 0.30 + wet * 0.12;
        }
    }
    for (cover, handle, mut visibility) in &mut covers {
        if !changed && !cover.is_added() {
            continue;
        }
        *visibility = if phenology.snow > 0.56 {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        if !adjusted.insert(handle.0.id()) {
            continue;
        }
        if let Some(mut m) = materials.get_mut(&handle.0) {
            let summer = if cover.meadow {
                Vec3::new(1.00, 1.00, 0.89)
            } else {
                Vec3::new(0.96, 1., 0.90)
            };
            let c =
                summer.lerp(Vec3::new(1., 0.72, 0.47), phenology.autumn * 0.72) * (1. - 0.24 * wet);
            m.base_color = Color::linear_rgb(c.x, c.y, c.z);
            m.perceptual_roughness = 0.90 - wet * 0.24;
            m.reflectance = 0.21 + 0.12 * wet;
        }
    }
    for (patch, handle, mut visibility) in &mut rain_patches {
        if !changed && !patch.is_added() {
            continue;
        }
        *visibility = if wet > 0.36 && phenology.snow < 0.56 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if adjusted.insert(handle.0.id())
            && let Some(mut m) = materials.get_mut(&handle.0)
        {
            m.base_color = Color::linear_rgba(0.09, 0.12, 0.13, 0.24 + wet * 0.48);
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
    fn known_models_and_lod_deadband() {
        assert_eq!(
            ProjectPlantModel::from_key("grove/fern/scanned"),
            Some(ProjectPlantModel::Fern)
        );
        assert_eq!(ProjectPlantModel::from_key("bad/model"), None);
        assert!(ProjectPlantModel::Spruce.foliage_visible(18));
        assert!(!ProjectPlantModel::Fern.foliage_visible(18));
        let policy = ProjectLodPolicy(1);
        assert_eq!(policy.choose(5., 10., None), 0);
        assert_eq!(policy.choose(8.5, 10., Some(0)), 0);
        assert_eq!(policy.choose(12., 10., Some(0)), 1);
        assert_eq!(policy.choose(30., 10., Some(1)), 2);
        assert_ne!(ProjectLodPolicy(0).choose(1., 10., None), 0);
        let f = project_plant_meshes(ProjectPlantModel::Fern, 0);
        assert_eq!(f.len(), 1);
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
