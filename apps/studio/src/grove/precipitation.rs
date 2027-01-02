//! Camera-relative near/far rain fields + a bounded pool of surface ripples.
//! Streaks reuse four meshes (no per-drop ECS entities or per-frame allocation).
use super::*;
use bevy::{asset::RenderAssetUsages, mesh::Indices, render::render_resource::PrimitiveTopology};
use tree::Batch;

#[derive(Clone, Copy, Debug, Component)]
pub(super) struct RainField {
    kind: i32,
    near: bool,
    layer: i32,
    span: f32,
    tile_height: f32,
    speed: f32,
    phase: f32,
}
#[derive(Component)]
pub(super) struct Puddle;
#[derive(Clone, Copy, Debug)]
struct PuddlePatch {
    center: Vec2,
    level: f32,
    radius: f32,
}
#[derive(Component)]
pub(super) struct Ripple {
    i: usize,
}
#[derive(Resource)]
pub(super) struct RainFx {
    rain: Handle<StandardMaterial>,
    snow: Handle<StandardMaterial>,
    puddle: Handle<StandardMaterial>,
    rings: Vec<Handle<StandardMaterial>>,
    patches: Vec<PuddlePatch>,
}
fn rng(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (*seed >> 8) as f32 / 16777216.
}
fn streaks(kind: i32, near: bool, span: f32, height: f32) -> Mesh {
    let mut random = 32176u32 + 137 * kind as u32 + if near { 87239 } else { 0 };
    let mut batch = Batch::default();
    let count = match (kind, near) {
        (1, true) => 1100,
        (1, false) => 1750,
        (_, true) => 650,
        _ => 900,
    };
    for _ in 0..count {
        let p = Vec3::new(
            (rng(&mut random) - 0.5) * span,
            rng(&mut random) * height,
            (rng(&mut random) - 0.5) * span,
        );
        if kind == 1 {
            let d = Vec3::new(0.044, -0.26 - rng(&mut random) * 0.28, 0.018);
            let width = if near {
                0.0028 + rng(&mut random) * 0.0038
            } else {
                0.004 + rng(&mut random) * 0.0045
            };
            let middle = p + d * 0.52;
            let tint = Vec3::splat(0.70 + rng(&mut random) * 0.30);
            for side in [Vec3::X * width, Vec3::Z * width] {
                batch.triangle(p, middle - side, middle + side, [tint * 0.55, tint, tint]);
                batch.triangle(
                    middle - side,
                    p + d,
                    middle + side,
                    [tint, tint * 0.55, tint],
                );
            }
        } else {
            let size = 0.006 + rng(&mut random) * 0.014;
            batch.leaf(p, Vec3::Y * size * 2., Vec3::X * size, Vec3::ONE);
            batch.leaf(p, Vec3::Y * size * 2., Vec3::Z * size, Vec3::ONE);
        }
    }
    batch.mesh()
}
fn puddle_mesh(z: f32, seed: &mut u32) -> (Mesh, PuddlePatch) {
    let x = planting::path_x(z);
    let mut center = Vec2::new(x, z);
    let mut min_y = f32::INFINITY;
    // Search a small area on the existing path for a lower spot; water surface
    // remains horizontal, rather than following the slope of a ground mesh.
    for ix in -2..=2 {
        for iz in -2..=2 {
            let p = Vec2::new(x + ix as f32 * 0.12, z + iz as f32 * 0.11);
            let h = planting::altitude(p.x, p.y);
            if h < min_y {
                min_y = h;
                center = p;
            }
        }
    }
    let level = min_y + 0.026 + rng(seed) * 0.022;
    let desired = 0.34 + rng(seed) * 0.39;
    const N: usize = 32;
    let mut pos = vec![[center.x, level, center.y]];
    let mut uv = vec![[0.5, 0.5]];
    let mut minimum = desired;
    for i in 0..N {
        let a = i as f32 * std::f32::consts::TAU / N as f32;
        let dir = Vec2::new(a.cos() * 0.83, a.sin());
        let target = desired * (0.78 + 0.22 * (2. * a).sin().abs() + rng(seed) * 0.12);
        let mut r = target;
        for j in 1..=16 {
            let test = target * j as f32 / 16.;
            let p = center + dir * test;
            if planting::altitude(p.x, p.y) > level - 0.007 {
                r = (test - target / 16.).max(0.025);
                break;
            }
        }
        minimum = minimum.min(r * dir.length());
        let p = center + dir * r;
        pos.push([p.x, level, p.y]);
        uv.push([
            0.5 + dir.x * r / desired * 0.5,
            0.5 + dir.y * r / desired * 0.5,
        ]);
    }
    let mut idx = Vec::with_capacity(N * 3);
    for i in 0..N {
        idx.extend([0, ((i + 1) % N + 1) as u32, (i + 1) as u32]);
    }
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; N + 1])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
    .with_inserted_indices(Indices::U32(idx));
    (
        mesh,
        PuddlePatch {
            center,
            level,
            radius: minimum,
        },
    )
}
fn ring_mesh() -> Mesh {
    let mut batch = Batch::default();
    for i in 0..24 {
        let a = i as f32 * std::f32::consts::TAU / 24.;
        let b = (i + 1) as f32 * std::f32::consts::TAU / 24.;
        let p = Vec3::new(a.cos(), 0., a.sin());
        let q = Vec3::new(b.cos(), 0., b.sin());
        batch.triangle(p, q * 0.86, q, [Vec3::ONE; 3]);
        batch.triangle(p, p * 0.86, q * 0.86, [Vec3::ONE; 3]);
    }
    batch.mesh()
}
pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    spawn_for_scene(commands, meshes, materials, None);
}

pub(super) fn spawn_for_scene(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    project_layer: Option<usize>,
) {
    let rain = materials.add(StandardMaterial {
        base_color: Color::srgba(0.68, 0.78, 0.91, 0.43),
        double_sided: true,
        cull_mode: None,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let snow = materials.add(StandardMaterial {
        base_color: Color::srgba(0.95, 0.97, 1., 0.72),
        double_sided: true,
        cull_mode: None,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    for kind in [1, 2] {
        for near in [false, true] {
            let (span, height) = if near { (14., 8.) } else { (42., 15.) };
            let handle = meshes.add(streaks(kind, near, span, height));
            for layer in 0..2 {
                let mut entity = commands.spawn((
                    Name::new(if near {
                        "Near precipitation"
                    } else {
                        "Far precipitation"
                    }),
                    RainField {
                        kind,
                        near,
                        layer,
                        span,
                        tile_height: height,
                        speed: if kind == 1 {
                            9.8 + layer as f32 * 1.1
                        } else {
                            0.85 + layer as f32 * 0.17
                        },
                        phase: if near { 1.7 } else { 0. },
                    },
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(if kind == 1 {
                        rain.clone()
                    } else {
                        snow.clone()
                    }),
                    Visibility::Hidden,
                    NotShadowCaster,
                    Transform::default(),
                ));
                if let Some(layer) = project_layer {
                    entity.insert(bevy::camera::visibility::RenderLayers::layer(layer));
                }
            }
        }
    }
    let puddle = materials.add(StandardMaterial {
        base_color: Color::srgba(0.10, 0.13, 0.15, 0.70),
        perceptual_roughness: 0.065,
        metallic: 0.,
        reflectance: 0.62,
        alpha_mode: AlphaMode::Blend,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let mut patches = Vec::new();
    let mut seed = 73291;
    // The demo path and its puddles are not part of a project document.
    if project_layer.is_none() {
        for z in [-11.2, -8.7, -6.2, -3.7, -0.8, 2.1, 4.6, 7.3, 9.7, 12.1] {
            let (mesh, patch) = puddle_mesh(z, &mut seed);
            patches.push(patch);
            commands.spawn((
                Name::new("Rainwater puddle on existing path"),
                Puddle,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(puddle.clone()),
                Visibility::Hidden,
                NotShadowCaster,
            ));
        }
    }
    let rings = (0..6)
        .map(|i| {
            materials.add(StandardMaterial {
                base_color: Color::srgba(0.68, 0.78, 0.89, 0.30 * (1. - i as f32 / 6.)),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                double_sided: true,
                cull_mode: None,
                ..default()
            })
        })
        .collect::<Vec<_>>();
    let ring = meshes.add(ring_mesh());
    if project_layer.is_none() {
        for i in 0..90 {
            commands.spawn((
                Name::new("Rain ripple"),
                Ripple { i },
                Mesh3d(ring.clone()),
                MeshMaterial3d(rings[0].clone()),
                Visibility::Hidden,
                NotShadowCaster,
                Transform::default(),
            ));
        }
    }
    commands.insert_resource(RainFx {
        rain,
        snow,
        puddle,
        rings,
        patches,
    });
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update(
    weather: Res<Weather>,
    quality: Res<graphics::GraphicsSettings>,
    simulation: Res<atmosphere::Simulation>,
    fx: Res<RainFx>,
    camera: Single<
        &Transform,
        (
            With<Camera3d>,
            Without<NonProjectCamera>,
            Without<RainField>,
            Without<Ripple>,
        ),
    >,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut precipitation: Query<
        (&RainField, &mut Transform, &mut Visibility),
        (Without<Camera3d>, Without<Ripple>, Without<Puddle>),
    >,
    mut puddles: Query<&mut Visibility, (With<Puddle>, Without<RainField>, Without<Ripple>)>,
    mut ripples: Query<
        (
            &Ripple,
            &mut Transform,
            &mut Visibility,
            &mut MeshMaterial3d<StandardMaterial>,
        ),
        (Without<RainField>, Without<Puddle>, Without<Camera3d>),
    >,
    mut prev: Local<Option<(i32, i32, i32, i32)>>,
) {
    let key = (
        weather.intensity,
        weather.minutes / 20,
        weather.season / 15,
        simulation.wet_bucket(),
    );
    if *prev != Some(key) {
        *prev = Some(key);
        let power = weather.intensity as f32 * 0.1;
        let day = smooth(-0.15, 0.2, solar(weather.minutes, weather.season).y);
        if let Some(mut rain) = materials.get_mut(&fx.rain) {
            let c = Vec3::new(0.26, 0.33, 0.46).lerp(Vec3::new(0.72, 0.82, 0.94), day);
            rain.base_color = Color::srgba(c.x, c.y, c.z, 0.23 + power * 0.36);
        }
        if let Some(mut snow) = materials.get_mut(&fx.snow) {
            snow.base_color = Color::srgba(0.95, 0.97, 1., 0.52 + power * 0.42);
        }
        if let Some(mut puddle) = materials.get_mut(&fx.puddle) {
            puddle.base_color = Color::srgba(
                0.075,
                0.095,
                0.12,
                smooth(0.34, 0.90, simulation.wetness) * 0.82,
            );
        }
    }
    let t = simulation.elapsed;
    let eye = camera.translation;
    let power = weather.intensity;
    for (p, mut tr, mut visible) in &mut precipitation {
        let active = p.kind == weather.precipitation
            && power > 0
            && (p.near || power >= 4)
            && (p.layer == 0 || power >= if p.near { 4 } else { 6 })
            && (quality.detail != 0 || p.near || p.layer == 0);
        *visible = if active {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if active {
            // The broad field follows whole-cell world space anchors instead
            // of locking individual particles to the eye. Layers wrap in Y.
            let step = p.span * 0.25;
            let anchor = Vec2::new((eye.x / step).round() * step, (eye.z / step).round() * step);
            let base = (eye.y / p.tile_height).floor() * p.tile_height;
            let wind = (weather.wind as f32 / 10.) * 1.2;
            let drift = (t * wind + p.phase).sin() * if p.kind == 1 { 1.5 } else { 2.8 };
            tr.translation = Vec3::new(
                anchor.x + drift,
                base + (-t * p.speed + p.phase).rem_euclid(p.tile_height)
                    + p.layer as f32 * p.tile_height
                    - p.tile_height,
                anchor.y + drift * 0.24,
            );
        }
    }
    let pond = simulation.wetness > 0.38;
    for mut visible in &mut puddles {
        *visible = if pond {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    let rain = weather.precipitation == 1 && power > 0 && pond;
    let limit = [24, 60, 90][quality.detail as usize];
    for (r, mut tr, mut vis, mut mat) in &mut ripples {
        let active = rain && r.i < limit * power as usize / 10;
        *vis = if active {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if !active {
            continue;
        }
        let patch = &fx.patches[r.i % fx.patches.len()];
        let clock = t * (1.60 + (r.i % 7) as f32 * 0.16) + r.i as f32 * 0.473;
        let phase = clock.fract();
        let mut seed = (r.i as u32)
            .wrapping_mul(16361)
            .wrapping_add((clock.floor() as u32).wrapping_mul(31267));
        let a = rng(&mut seed) * std::f32::consts::TAU;
        let radius = rng(&mut seed).sqrt() * patch.radius * 0.63;
        tr.translation = Vec3::new(
            patch.center.x + a.cos() * radius,
            patch.level + 0.006,
            patch.center.y + a.sin() * radius,
        );
        tr.scale = Vec3::splat((0.016 + phase * 0.18).min(patch.radius * 0.31));
        let bucket = (phase * fx.rings.len() as f32) as usize;
        let handle = &fx.rings[bucket.min(fx.rings.len() - 1)];
        if mat.0 != *handle {
            mat.0 = handle.clone();
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn water_surface_is_horizontal_and_bounded() {
        let mut seed = 9182;
        let (m, p) = super::puddle_mesh(3., &mut seed);
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) =
            m.attribute(bevy::prelude::Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("missing puddle positions")
        };
        assert_eq!(pos.len(), 33);
        assert!(pos.iter().all(|v| (v[1] - p.level).abs() < 1e-6));
        assert!(p.radius > 0.);
    }
}
