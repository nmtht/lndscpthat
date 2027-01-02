//! Small rain sheen patches on actual surveyed draped paths. No fluid, drainage
//! or flood inference: skip steep/uncovered spots and never modify the document.
use super::{DetailMesh, LAYER, TerrainFrame, canonical};
use crate::grove::ProjectRainPatch;
use bevy::{
    asset::RenderAssetUsages, camera::visibility::RenderLayers, mesh::Indices, prelude::*,
    render::render_resource::PrimitiveTopology,
};
use geometry::Point2;
use project::EntityId;
use terrain::PathDesign;

fn spot(
    terrain: &TerrainFrame,
    anchor: Point2,
    center: Point2,
    radius: f64,
) -> Option<(Mesh, Vec3)> {
    terrain.tin.as_ref()?;
    let middle = terrain.position(center, anchor)?.as_vec3();
    let ring = (0..24)
        .map(|i| {
            let a = i as f64 * std::f64::consts::TAU / 24.;
            let r = radius * (0.83 + 0.14 * (a * 3.).sin() + 0.07 * (a * 5.).cos());
            terrain
                .position(center.offset(a.cos() * r, a.sin() * r * 0.82), anchor)
                .map(|v| v.as_vec3())
        })
        .collect::<Option<Vec<_>>>()?;
    let hi = ring.iter().fold(middle.y, |h, p| h.max(p.y));
    let lo = ring.iter().fold(middle.y, |h, p| h.min(p.y));
    if hi - lo > 0.047 {
        return None;
    }
    let mut pos = vec![[0., 0., 0.]];
    pos.extend(ring.iter().map(|p| [p.x - middle.x, 0., p.z - middle.z]));
    let mut idx = vec![];
    for i in 0..24 {
        idx.extend([0, (i + 1) as u32, ((i + 1) % 24 + 1) as u32]);
    }
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; 25])
    .with_inserted_indices(Indices::U32(idx));
    Some((mesh, Vec3::new(middle.x, hi + 0.033, middle.z)))
}
pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    paths: &[(EntityId, PathDesign)],
    terrain: &TerrainFrame,
    anchor: Point2,
    canonical: &canonical::Frame,
) -> usize {
    let water = materials.add(StandardMaterial {
        base_color: Color::linear_rgba(0.09, 0.12, 0.13, 0.62),
        perceptual_roughness: 0.07,
        reflectance: 0.56,
        alpha_mode: AlphaMode::Blend,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let mut count = 0;
    let mut used = Vec::<(Point2, f64)>::new();
    for (id, path) in paths {
        for (i, s) in path.axis.windows(2).enumerate() {
            if count >= 32 {
                return count;
            }
            let len = s[0].distance(s[1]);
            let steps = (len / 4.).ceil() as usize;
            if len < 0.5 {
                continue;
            }
            let r = (path.width * 0.22).clamp(0.10, 0.36);
            for j in 0..steps.min(8) {
                let t = (j as f64 + 0.5) / steps as f64;
                let dx = (s[1].x - s[0].x) / len;
                let dy = (s[1].y - s[0].y) / len;
                let lateral = path.width * 0.11 * (if (i + j) % 2 == 0 { 1. } else { -1. });
                let at = s[0].offset(dx * t * len - dy * lateral, dy * t * len + dx * lateral);
                if canonical.is_path(*id) {
                    // A legacy compatibility axis is only a weather candidate.
                    // Actual footprint ownership/holes govern whether every
                    // point of the cosmetic patch lies on the material union.
                    if !canonical.path_contains(at, 0.)
                        || (0..24).any(|k| {
                            let a = k as f64 * std::f64::consts::TAU / 24.;
                            !canonical.path_contains(
                                at.offset(r * 1.05 * a.cos(), r * 1.05 * a.sin()),
                                0.,
                            )
                        })
                        || used.iter().any(|(p, old_r)| p.distance(at) < r + old_r)
                    {
                        continue;
                    }
                }
                if let Some((mesh, pos)) = spot(terrain, anchor, at, r) {
                    if canonical.is_path(*id) {
                        used.push((at, r));
                    }
                    commands.spawn((
                        Name::new(format!("Project path {id} wet sheen")),
                        DetailMesh,
                        ProjectRainPatch,
                        super::composition_preview::WetPathOwner(canonical.path_owner(*id)),
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(water.clone()),
                        Transform::from_translation(pos),
                        Visibility::Hidden,
                        RenderLayers::layer(LAYER),
                        bevy::light::NotShadowCaster,
                    ));
                    count += 1;
                    if count >= 32 {
                        return count;
                    }
                }
            }
        }
    }
    count
}
