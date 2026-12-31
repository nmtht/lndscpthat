use super::*;
use bevy::{
    asset::RenderAssetUsages, camera::visibility::VisibilityRange, mesh::Indices,
    render::render_resource::PrimitiveTopology,
};
use tree::{Batch, LEAF_GROUPS, radial};

pub(super) const PLOT_SIDE: f32 = 30.;
const RADIUS: f32 = PLOT_SIDE * 0.5;
const STEPS: usize = 120;

#[derive(Clone, Copy, Debug)]
pub(super) struct Phenology {
    pub leaf_fraction: f32,
    pub autumn: f32,
    pub spring: f32,
    pub snow: f32,
    pub wet: f32,
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let v = ((x - a) / (b - a)).clamp(0., 1.);
    v * v * (3. - 2. * v)
}
pub(super) fn phenology(day: i32, precipitation: i32) -> Phenology {
    // Northern temperate demonstration, not a meteorological simulation.
    let d = (day.rem_euclid(365)) as f32;
    let spring = smooth(83., 142., d);
    let fall = smooth(237., 298., d);
    let shed = smooth(266., 329., d);
    let snow = (1. - smooth(56., 106., d)).max(smooth(310., 357., d));
    Phenology {
        leaf_fraction: spring * (1. - shed),
        autumn: fall,
        spring: (1. - smooth(125., 165., d)) * spring,
        snow: snow.max(if precipitation == 2 { 0.32 } else { 0. }),
        wet: if precipitation == 1 { 1. } else { 0. },
    }
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 16777216.
    }
    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}
pub(super) fn path_x(z: f32) -> f32 {
    (z * 0.17).sin() * 1.85 + 0.3 * (z * 0.39).sin()
}
fn path_distance(x: f32, z: f32) -> f32 {
    (x - path_x(z)).abs()
}
pub(super) fn altitude(x: f32, z: f32) -> f32 {
    let distance = x.abs().max(z.abs());
    let back = smooth(15., 47., distance)
        * (2.1 + 1.4 * (x * 0.074 + z * 0.061).sin() + 0.85 * (z * 0.1).cos()).max(0.4);
    back + 0.22 * (x * 0.29 + z * 0.12).sin()
        + 0.16 * (z * 0.31).cos()
        + 0.08 * (x * 0.62 - z * 0.43).sin()
        + 0.48 * (-((x + 7.).powi(2) + (z + 2.).powi(2)) / 80.).exp()
        + 0.32 * (-((x - 8.).powi(2) + (z - 6.).powi(2)) / 55.).exp()
}
fn position(x: f32, z: f32) -> Vec3 {
    Vec3::new(x, altitude(x, z), z)
}
fn forest_pattern(x: f32, z: f32) -> f32 {
    (0.50 + 0.25 * (x * 0.85 + z * 0.21).sin() + 0.20 * (z * 1.13 - x * 0.41).cos()).clamp(0., 1.)
}
fn ground_color(x: f32, z: f32, p: Phenology) -> Vec3 {
    let outside = smooth(13., 18., x.abs().max(z.abs()));
    let path = (1. - smooth(0.75, 1.65, path_distance(x, z))) * (1. - outside);
    let moss = forest_pattern(x, z);
    let brown = Vec3::new(0.15, 0.096, 0.051);
    let green = Vec3::new(0.105, 0.16, 0.055);
    let forest = brown
        .lerp(green, moss * (1. - p.autumn * 0.8))
        .lerp(Vec3::new(0.065, 0.115, 0.04), outside * 0.82);
    let earth = forest.lerp(Vec3::new(0.30, 0.23, 0.16), path);
    let cover = p.snow
        * smooth(
            0.55 * (1. - p.snow),
            0.8 - 0.65 * p.snow,
            moss * 0.75 + 0.24,
        )
        * (1. - path * 0.18);
    (earth * (1. - 0.45 * p.wet)).lerp(Vec3::new(0.77, 0.84, 0.90), cover)
}

#[derive(Resource)]
pub(super) struct Garden {
    pub trees: usize,
    pub grass: usize,
    pub ferns: usize,
    pub shrubs: usize,
    ground: Vec<Handle<Mesh>>,
    leaves: Handle<StandardMaterial>,
    grass_material: Handle<StandardMaterial>,
    fern_material: Handle<StandardMaterial>,
    shrub_material: Handle<StandardMaterial>,
    wood: Handle<StandardMaterial>,
    ground_material: Handle<StandardMaterial>,
    dry_ground: StandardMaterial,
    snow_ground: StandardMaterial,
}
#[derive(Component)]
pub(super) struct LeafGroup(usize);
#[derive(Component)]
pub(super) struct GrassPatch(f32);
#[derive(Component)]
pub(super) struct Litter;
#[derive(Component)]
pub(super) struct SnowCover;

fn terrain_mesh(min: Vec2, max: Vec2, n: usize, p: Phenology) -> Mesh {
    let mut pos = Vec::with_capacity((n + 1) * (n + 1));
    let mut normals = Vec::with_capacity(pos.capacity());
    let mut uv = Vec::with_capacity(pos.capacity());
    let mut color = Vec::with_capacity(pos.capacity());
    let mut idx = Vec::with_capacity(n * n * 6);
    for iz in 0..=n {
        for ix in 0..=n {
            let x = min.x + (max.x - min.x) * ix as f32 / n as f32;
            let z = min.y + (max.y - min.y) * iz as f32 / n as f32;
            let y = altitude(x, z);
            let nx = (altitude(x - 0.04, z) - altitude(x + 0.04, z)) / 0.08;
            let nz = (altitude(x, z - 0.04) - altitude(x, z + 0.04)) / 0.08;
            pos.push([x, y, z]);
            normals.push(Vec3::new(nx, 1., nz).normalize().to_array());
            uv.push([x * 0.52, z * 0.52]);
            color.push(ground_color(x, z, p).extend(1.).to_array());
            if ix < n && iz < n {
                let a = (iz * (n + 1) + ix) as u32;
                let b = a + (n + 1) as u32;
                idx.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, color)
    .with_inserted_indices(Indices::U32(idx));
    mesh.generate_tangents().expect("terrain UVs");
    mesh
}
fn leaf_mat(images: &mut Assets<Image>) -> StandardMaterial {
    StandardMaterial {
        base_color: Color::linear_rgb(0.18, 0.36, 0.055),
        base_color_texture: Some(maps::leaf_texture(images)),
        alpha_mode: AlphaMode::Mask(0.43),
        double_sided: true,
        cull_mode: None,
        diffuse_transmission: 0.35,
        perceptual_roughness: 0.78,
        reflectance: 0.24,
        ..default()
    }
}
fn grass_mat() -> StandardMaterial {
    StandardMaterial {
        double_sided: true,
        cull_mode: None,
        diffuse_transmission: 0.28,
        perceptual_roughness: 0.91,
        reflectance: 0.23,
        ..default()
    }
}
fn range(lod: usize) -> VisibilityRange {
    // Leaf silhouettes use hard-switch LOD thresholds. In dense thin foliage
    // a dither crossfade produced visible checkerboard stipple even with TAA.
    match lod {
        0 => VisibilityRange::abrupt(0., 16.),
        1 => VisibilityRange::abrupt(16., 33.),
        _ => VisibilityRange::abrupt(33., 100.),
    }
}
fn add_blade(batch: &mut Batch, p: Vec3, rng: &mut Rng, scale: f32) {
    let a = rng.next() * std::f32::consts::TAU;
    let side = radial(a) * rng.between(0.004, 0.011) * scale;
    let lean = radial(a + 1.57) * rng.between(0.08, 0.28) * scale;
    let height = rng.between(0.12, 0.40) * scale;
    let b = p + lean * 0.3 + Vec3::Y * height * 0.55;
    let tip = p + lean + Vec3::Y * height;
    let base = Vec3::new(0.085, 0.125, 0.028);
    let mid = Vec3::new(0.17, 0.29, 0.045) * rng.between(0.65, 1.4);
    let top = Vec3::new(0.33, 0.45, 0.095);
    batch.triangle(p - side, p + side, b + side * 0.6, [base, base, mid]);
    batch.triangle(p - side, b + side * 0.6, b - side * 0.6, [base, mid, mid]);
    batch.triangle(b - side * 0.6, b + side * 0.6, tip, [mid, mid, top]);
}
fn add_shrub(batch: &mut Batch, p: Vec3, rng: &mut Rng, scale: f32) {
    for _ in 0..23 {
        let a = rng.next() * std::f32::consts::TAU;
        let length = rng.between(0.35, 0.8) * scale;
        let center = p + radial(a) * length * 0.65 + Vec3::Y * length;
        for _ in 0..9 {
            let b = rng.next() * std::f32::consts::TAU;
            let q = center
                + radial(b) * rng.between(0., 0.19) * scale
                + Vec3::Y * rng.between(-0.15, 0.15);
            batch.leaf(
                q,
                (radial(b) + Vec3::Y * 0.3) * rng.between(0.08, 0.15) * scale,
                radial(b + 1.57) * 0.045 * scale,
                Vec3::new(0.12, 0.24, 0.045) * rng.between(0.7, 1.4),
            );
        }
    }
}
pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    w: &Weather,
) {
    let p = phenology(w.season, w.precipitation);
    let dry_ground = maps::ground(images);
    let snow_ground = maps::snow_floor(images);
    let ground_material = materials.add(dry_ground.clone());
    let wood = materials.add(maps::surface(images, true));
    let leaves = materials.add(leaf_mat(images));
    let grass_material = materials.add(grass_mat());
    let fern_material = materials.add(maps::fern(images));
    let shrub_material = materials.add(grass_mat());
    let fern_models = fern::meshes()
        .into_iter()
        .map(|m| meshes.add(m))
        .collect::<Vec<_>>();
    let litter_material = materials.add(StandardMaterial {
        double_sided: true,
        cull_mode: None,
        perceptual_roughness: 0.93,
        ..default()
    });
    let stone = materials.add(StandardMaterial {
        base_color: Color::srgb(0.29, 0.30, 0.275),
        perceptual_roughness: 0.91,
        ..default()
    });
    let snow_material = materials.add(StandardMaterial {
        base_color: Color::linear_rgb(0.93, 0.96, 1.),
        cull_mode: None,
        double_sided: true,
        perceptual_roughness: 0.94,
        reflectance: 0.20,
        ..default()
    });
    let stone_mesh = meshes.add(Sphere::new(1.).mesh().ico(1).expect("stone mesh"));
    let mut ground = Vec::new();
    for (min, max, n) in [
        (Vec2::splat(-RADIUS), Vec2::splat(RADIUS), STEPS),
        (Vec2::new(-65., -65.), Vec2::new(-RADIUS, 65.), 50),
        (Vec2::new(RADIUS, -65.), Vec2::new(65., 65.), 50),
        (Vec2::new(-RADIUS, -65.), Vec2::new(RADIUS, -RADIUS), 40),
        (Vec2::new(-RADIUS, RADIUS), Vec2::new(RADIUS, 65.), 40),
    ] {
        let mesh = meshes.add(terrain_mesh(min, max, n, p));
        ground.push(mesh.clone());
        commands.spawn((
            Name::new("Ground"),
            Mesh3d(mesh),
            MeshMaterial3d(ground_material.clone()),
        ));
    }
    // Four reusable variations; each mesh/material pair is shared across instances.
    let variants: Vec<_> = (0..4)
        .map(|k| {
            (0..3)
                .map(|lod| {
                    let (bark, foliage, snow) = tree::birch(7721 + k * 3901, lod);
                    (
                        meshes.add(bark),
                        foliage.map(|m| meshes.add(m)),
                        meshes.add(snow),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let mut rng = Rng(918076);
    let mut trees = 0;
    let mut grass = 0;
    let mut ferns = 0;
    let mut shrubs = 0;
    for iz in 0..7 {
        for ix in 0..7 {
            let x = -12.9 + ix as f32 * 4.3 + rng.between(-0.85, 0.85);
            let z = -12.9 + iz as f32 * 4.3 + rng.between(-0.95, 0.95);
            if path_distance(x, z) < 2.5 || rng.next() < 0.10 {
                continue;
            }
            let scale = rng.between(0.56, 1.05);
            let transform = Transform::from_translation(position(x, z))
                .with_rotation(Quat::from_rotation_y(rng.next() * std::f32::consts::TAU))
                .with_scale(Vec3::new(
                    scale * rng.between(0.85, 1.16),
                    scale,
                    scale * rng.between(0.85, 1.16),
                ));
            let variant = &variants[trees % variants.len()];
            for (lod, (bark, foliage, snow)) in variant.iter().enumerate() {
                commands.spawn((
                    Name::new("Betula pendula / bark"),
                    Mesh3d(bark.clone()),
                    MeshMaterial3d(wood.clone()),
                    transform,
                    range(lod),
                ));
                commands.spawn((
                    Name::new("Snow on branch tops"),
                    Mesh3d(snow.clone()),
                    MeshMaterial3d(snow_material.clone()),
                    transform,
                    range(lod),
                    SnowCover,
                    Visibility::Hidden,
                ));
                for (i, leaf) in foliage.iter().enumerate() {
                    commands.spawn((
                        Name::new("Betula pendula / leaf"),
                        Mesh3d(leaf.clone()),
                        MeshMaterial3d(leaves.clone()),
                        transform,
                        range(lod),
                        LeafGroup(i),
                    ));
                }
            }
            trees += 1;
        }
    }
    let evergreen_mat = materials.add(StandardMaterial {
        base_color_texture: Some(maps::fir_twig(images)),
        alpha_mode: AlphaMode::Mask(0.45),
        double_sided: true,
        cull_mode: None,
        diffuse_transmission: 0.14,
        perceptual_roughness: 0.93,
        reflectance: 0.15,
        ..default()
    });
    let evergreen_wood = materials.add(StandardMaterial {
        perceptual_roughness: 0.98,
        ..default()
    });
    let spruce_meshes = (0..3)
        .map(|i| tree::spruce(9031 + 2325 * i).map(|m| meshes.add(m)))
        .collect::<Vec<_>>();
    let spawn_spruce =
        |commands: &mut Commands, x: f32, z: f32, scale: f32, angle: f32, i: usize| {
            let transform = Transform::from_translation(position(x, z))
                .with_rotation(Quat::from_rotation_y(angle))
                .with_scale(Vec3::splat(scale));
            let [wood, needles] = &spruce_meshes[i % spruce_meshes.len()];
            commands.spawn((
                Name::new("Evergreen context"),
                Mesh3d(wood.clone()),
                MeshMaterial3d(evergreen_wood.clone()),
                transform,
                VisibilityRange::abrupt(0., 120.),
            ));
            commands.spawn((
                Mesh3d(needles.clone()),
                MeshMaterial3d(evergreen_mat.clone()),
                transform,
                VisibilityRange::abrupt(0., 120.),
            ));
        };
    // Low-cost backdrop, not counted as plants in the 30m × 30m plot.
    let backdrop = [(40usize, 20., 32.), (50, 34., 52.)];
    for (ring, (count, inner, outer)) in backdrop.into_iter().enumerate() {
        for i in 0..count {
            let a = (i as f32 + 0.4 * ring as f32 + rng.between(-0.15, 0.15))
                * std::f32::consts::TAU
                / count as f32;
            let r = rng.between(inner, outer);
            let xy = Vec2::new(a.sin(), a.cos()) * r;
            let t = Transform::from_translation(position(xy.x, xy.y))
                .with_rotation(Quat::from_rotation_y(rng.next() * std::f32::consts::TAU))
                .with_scale(Vec3::splat(rng.between(0.88, 1.45)));
            if ring == 1 && i % 2 == 0 {
                spawn_spruce(
                    commands,
                    xy.x,
                    xy.y,
                    rng.between(0.85, 1.35),
                    rng.next() * std::f32::consts::TAU,
                    i,
                );
                continue;
            }
            let (bark, foliage, snow) = &variants[i % 4][2];
            commands.spawn((
                Mesh3d(bark.clone()),
                MeshMaterial3d(wood.clone()),
                t,
                VisibilityRange::abrupt(0., 120.),
            ));
            commands.spawn((
                Mesh3d(snow.clone()),
                MeshMaterial3d(snow_material.clone()),
                t,
                VisibilityRange::abrupt(0., 120.),
                SnowCover,
                Visibility::Hidden,
            ));
            for (j, m) in foliage.iter().enumerate() {
                commands.spawn((
                    Mesh3d(m.clone()),
                    MeshMaterial3d(leaves.clone()),
                    t,
                    VisibilityRange::abrupt(0., 120.),
                    LeafGroup(j),
                ));
            }
        }
    }
    // A natural forest edge behind the path eliminates the empty backdrop;
    // this mixed woodland is context rather than part of planting totals.
    for i in 0..16 {
        let x = -25. + i as f32 * 3.3 + rng.between(-0.9, 0.9);
        let z = -20. - rng.between(0., 8.);
        spawn_spruce(
            commands,
            x,
            z,
            rng.between(0.65, 1.15),
            rng.next() * std::f32::consts::TAU,
            i,
        );
    }
    for iz in 0..6 {
        for ix in 0..6 {
            let mut grass_batch = Batch::default();
            let mut shrub_batch = Batch::default();
            let mut litter_batch = Batch::default();
            let origin_x = -RADIUS + ix as f32 * 5.;
            let origin_z = -RADIUS + iz as f32 * 5.;
            for _ in 0..220 {
                let x = origin_x + rng.next() * 5.;
                let z = origin_z + rng.next() * 5.;
                let dist = path_distance(x, z);
                let density = smooth(0.82, 1.65, dist) * (0.5 + forest_pattern(x, z) * 0.5);
                if rng.next() > density {
                    continue;
                }
                let scale = rng.between(0.5, 1.22);
                let q = position(x, z);
                for _ in 0..9 {
                    let a = q + Vec3::new(rng.between(-0.1, 0.1), -0.012, rng.between(-0.1, 0.1));
                    add_blade(&mut grass_batch, a, &mut rng, scale);
                }
                grass += 1;
            }
            for _ in 0..13 {
                let x = origin_x + rng.next() * 5.;
                let z = origin_z + rng.next() * 5.;
                if path_distance(x, z) < 1.9 || rng.next() > forest_pattern(x, z) + 0.25 {
                    continue;
                }
                let scale = rng.between(0.7, 1.4);
                let m = fern_models[ferns % fern_models.len()].clone();
                commands.spawn((
                    Name::new("Scanned fern / Poly Haven"),
                    Mesh3d(m),
                    MeshMaterial3d(fern_material.clone()),
                    Transform::from_translation(position(x, z))
                        .with_rotation(Quat::from_rotation_y(rng.next() * std::f32::consts::TAU))
                        .with_scale(Vec3::splat(scale)),
                    VisibilityRange::abrupt(0., 36.),
                    GrassPatch(0.5),
                ));
                ferns += 1;
            }
            for _ in 0..4 {
                let x = origin_x + rng.next() * 5.;
                let z = origin_z + rng.next() * 5.;
                if path_distance(x, z) < 2.1 {
                    continue;
                }
                let scale = rng.between(0.65, 1.1);
                add_shrub(&mut shrub_batch, position(x, z), &mut rng, scale);
                shrubs += 1;
            }
            for _ in 0..70 {
                let x = origin_x + rng.next() * 5.;
                let z = origin_z + rng.next() * 5.;
                if path_distance(x, z) < 0.62 {
                    continue;
                }
                let q = position(x, z) + Vec3::Y * 0.018;
                let a = rng.next() * std::f32::consts::TAU;
                let c = Vec3::new(0.40, 0.16, 0.031).lerp(Vec3::new(0.58, 0.42, 0.12), rng.next());
                litter_batch.leaf(
                    q,
                    radial(a) * rng.between(0.035, 0.075),
                    radial(a + 1.57) * 0.025,
                    c,
                );
            }
            let vr = VisibilityRange {
                start_margin: 0.0..0.0,
                end_margin: 30.0..40.0,
                use_aabb: true,
            };
            commands.spawn((
                Mesh3d(meshes.add(grass_batch.mesh())),
                MeshMaterial3d(grass_material.clone()),
                vr.clone(),
                GrassPatch(rng.next()),
            ));
            if !shrub_batch.is_empty() {
                commands.spawn((
                    Mesh3d(meshes.add(shrub_batch.mesh())),
                    MeshMaterial3d(shrub_material.clone()),
                    vr.clone(),
                    GrassPatch(0.5),
                ));
            }
            commands.spawn((
                Mesh3d(meshes.add(litter_batch.mesh())),
                MeshMaterial3d(litter_material.clone()),
                vr,
                Litter,
            ));
            for _ in 0..5 {
                let x = origin_x + rng.next() * 5.;
                let z = origin_z + rng.next() * 5.;
                let dist = path_distance(x, z);
                if dist < 0.7 || (dist > 2.5 && rng.next() > 0.38) {
                    continue;
                }
                let scale = rng.between(0.035, 0.16);
                commands.spawn((
                    Mesh3d(stone_mesh.clone()),
                    MeshMaterial3d(stone.clone()),
                    VisibilityRange::abrupt(0., 55.),
                    Transform::from_translation(position(x, z))
                        .with_rotation(Quat::from_rotation_y(rng.next() * std::f32::consts::TAU))
                        .with_scale(Vec3::new(
                            scale,
                            scale * 0.43,
                            scale * rng.between(0.65, 1.3),
                        )),
                ));
            }
        }
    }
    commands.insert_resource(Garden {
        trees,
        grass,
        ferns,
        shrubs,
        ground,
        leaves,
        grass_material,
        fern_material,
        shrub_material,
        wood,
        ground_material,
        dry_ground,
        snow_ground,
    });
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn seasons(
    w: Res<Weather>,
    simulation: Res<atmosphere::Simulation>,
    garden: Res<Garden>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut seasonal: Query<
        (
            Option<&LeafGroup>,
            Option<&GrassPatch>,
            Option<&Litter>,
            Option<&SnowCover>,
            &mut Visibility,
        ),
        Or<(
            With<LeafGroup>,
            With<GrassPatch>,
            With<Litter>,
            With<SnowCover>,
        )>,
    >,
    mut prev: Local<Option<(i32, i32, i32)>>,
) {
    let key = (w.season, w.precipitation, simulation.wet_bucket());
    if *prev == Some(key) {
        return;
    }
    *prev = Some(key);
    let mut p = phenology(w.season, w.precipitation);
    p.wet = simulation.wet_bucket() as f32 / 20.;
    for h in &garden.ground {
        if let Some(mut mesh) = meshes.get_mut(h)
            && let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        {
            let colors: Vec<_> = pos
                .iter()
                .map(|v| ground_color(v[0], v[2], p).extend(1.).to_array())
                .collect();
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        }
    }
    if let Some(mut m) = materials.get_mut(&garden.leaves) {
        let summer = Vec3::new(0.19, 0.35, 0.046).lerp(Vec3::new(0.31, 0.43, 0.075), p.spring);
        let autumn = Vec3::new(0.80, 0.46, 0.045);
        let c = summer.lerp(autumn, p.autumn) * (1. - p.wet * 0.2);
        m.base_color = Color::linear_rgb(c.x, c.y, c.z);
        m.perceptual_roughness = 0.78 - p.wet * 0.34;
        m.reflectance = 0.24 + p.wet * 0.12;
    }
    for (leaf, grass, litter, snow, mut v) in &mut seasonal {
        let visible = if let Some(g) = leaf {
            p.leaf_fraction > (g.0 as f32 + 0.35) / LEAF_GROUPS as f32
        } else if let Some(g) = grass {
            p.snow < 0.57 + g.0 * 0.36
        } else if litter.is_some() {
            p.autumn > 0.32 && p.snow < 0.55
        } else {
            snow.is_some() && p.snow > 0.43
        };
        *v = if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    for h in [
        &garden.grass_material,
        &garden.fern_material,
        &garden.shrub_material,
    ] {
        if let Some(mut m) = materials.get_mut(h) {
            let green = Vec3::ONE;
            let golden = Vec3::new(1.0, 0.77, 0.32);
            let c =
                green.lerp(golden, p.autumn.max(1. - p.leaf_fraction) * 0.75) * (1. - 0.22 * p.wet);
            m.base_color = Color::linear_rgb(c.x, c.y, c.z);
            m.perceptual_roughness = 0.9 - p.wet * 0.37;
            m.reflectance = 0.23 + p.wet * 0.12;
        }
    }
    if let Some(mut m) = materials.get_mut(&garden.wood) {
        m.perceptual_roughness = 1. - p.wet * 0.40;
        m.reflectance = 0.5 + p.wet * 0.08;
        m.base_color = Color::linear_rgb(1. - p.wet * 0.25, 1. - p.wet * 0.25, 1. - p.wet * 0.24);
    }
    if let Some(mut m) = materials.get_mut(&garden.ground_material) {
        // Keep the same PBR shader features: switch only texture handles as
        // snow becomes continuous, rather than tinting dry twigs pure white.
        let source = if p.snow > 0.56 {
            &garden.snow_ground
        } else {
            &garden.dry_ground
        };
        m.base_color_texture = source.base_color_texture.clone();
        m.normal_map_texture = source.normal_map_texture.clone();
        m.occlusion_texture = source.occlusion_texture.clone();
        m.metallic_roughness_texture = source.metallic_roughness_texture.clone();
        m.perceptual_roughness = 0.97 - p.wet * 0.71;
        m.reflectance = 0.30 + p.wet * 0.24;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phenology_has_ordered_seasons() {
        assert_eq!(phenology(15, 0).leaf_fraction, 0.);
        assert!(phenology(15, 0).snow > 0.95);
        assert!(phenology(182, 0).leaf_fraction > 0.98);
        assert_eq!(phenology(182, 0).snow, 0.);
        assert!(phenology(286, 0).autumn > 0.6);
        assert!(phenology(286, 0).leaf_fraction < 1.);
        assert!(phenology(160, 1).wet > 0.9);
    }
    #[test]
    fn ground_changes_from_earth_to_snow() {
        let summer = ground_color(8., 4., phenology(182, 0));
        let winter = ground_color(8., 4., phenology(18, 0));
        assert!(summer.x < 0.35);
        assert!(winter.x > 0.7);
    }
    #[test]
    fn path_winds_inside_plot() {
        for d in -15..=15 {
            assert!(path_x(d as f32).abs() < 3.);
            assert_eq!(path_distance(path_x(d as f32), d as f32), 0.);
        }
    }
}
