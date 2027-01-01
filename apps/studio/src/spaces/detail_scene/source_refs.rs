//! Read-only source outlines, never converted into authored buildings or utility
//! topology. The existing normalized metric preview is used only when its
//! declared CRS matches the project and frame precision check passes.
use super::{DetailMesh, LAYER, TerrainFrame, terrain_adapter};
use bevy::{
    asset::RenderAssetUsages, camera::visibility::RenderLayers, math::DVec3, mesh::Indices,
    prelude::*, render::render_resource::PrimitiveTopology,
};
use geometry::Point2;
use project::{EntityId, Project, SourceKind, survey::LayerRole};
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
};

pub(super) fn signature(project: &Project) -> Vec<(EntityId, u64)> {
    // Compare only on document edits, never every camera frame. Source bytes
    // and setup/visibility are part of the existing serialized record.
    super::super::source_workspace::layers(project)
        .map(|(id, layer)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            layer.name.hash(&mut h);
            layer.visible.hash(&mut h);
            layer.original_geojson.as_bytes().hash(&mut h);
            if let Some(dwg) = &layer.native_dwg {
                dwg.original_base64.as_bytes().hash(&mut h);
                dwg.paths.len().hash(&mut h);
            }
            // No full serialized source copy; only small alignment/role
            // metadata must be serialized for the cache key.
            if let Ok(text) =
                serde_json::to_string(&(layer.kind, &layer.coordinates, &layer.dwg_setup))
            {
                text.hash(&mut h);
            }
            (id, h.finish())
        })
        .collect()
}
fn color(kind: SourceKind, role: Option<LayerRole>) -> Option<[f32; 3]> {
    Some(match role {
        Some(LayerRole::Ignore) => return None,
        Some(LayerRole::Boundary) => [0.45, 0.84, 0.93],
        Some(LayerRole::Buildings) => [0.85, 0.70, 0.40],
        Some(LayerRole::Utilities) => [0.86, 0.49, 0.71],
        Some(LayerRole::SurveyPoints | LayerRole::Breaklines) => [0.95, 0.78, 0.44],
        _ => match kind {
            SourceKind::Boundary => [0.45, 0.84, 0.93],
            SourceKind::Buildings => [0.85, 0.70, 0.40],
            SourceKind::Utilities => [0.86, 0.49, 0.71],
        },
    })
}
fn mesh(segments: &[[DVec3; 2]]) -> Option<Mesh> {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for [a, b] in segments {
        let a = a.as_vec3() + Vec3::Y * 0.055;
        let b = b.as_vec3() + Vec3::Y * 0.055;
        let side = Vec3::Y.cross(b - a).normalize_or_zero() * 0.022;
        if side.length_squared() <= 1e-12 {
            continue;
        }
        let k = positions.len() as u32;
        positions.extend([a - side, b - side, b + side, a + side].map(|p| p.to_array()));
        normals.extend([[0., 1., 0.]; 4]);
        indices.extend([k, k + 2, k + 1, k, k + 3, k + 2]);
    }
    if indices.is_empty() {
        return None;
    }
    Some(
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_indices(Indices::U32(indices)),
    )
}
#[derive(Clone, Debug, Default)]
pub(super) struct Prepared {
    groups: Vec<(EntityId, [u8; 3], Vec<[DVec3; 2]>)>,
    pub bounds: Option<(Vec3, Vec3)>,
    omitted: usize,
}
/// Prepare once per source/terrain/frame change. Fit and actual renderer use
/// the same draped segments, including the TIN clipping and CRS gate.
pub(super) fn prepare(project: &Project, anchor: Point2, terrain: &TerrainFrame) -> Prepared {
    let faces = terrain.faces(anchor).collect::<Vec<_>>();
    let mut result = Prepared::default();
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for (id, layer) in super::super::source_workspace::layers(project).filter(|(_, l)| l.visible) {
        let Ok(preview) = layer.preview() else {
            result.omitted += 1;
            continue;
        };
        if !super::super::source_workspace::overlay_safe(layer, project, &preview) {
            result.omitted += 1;
            warn!("Source layer {id}: no 3D overlay; source CRS/metric frame incompatible");
            continue;
        }
        let mut groups = BTreeMap::<[u8; 3], Vec<[DVec3; 2]>>::new();
        let mut outside = 0usize;
        for (i, path) in preview.paths.iter().enumerate() {
            let role = preview.roles.get(i).copied().flatten();
            let Some(rgb) = color(layer.kind, role) else {
                continue;
            };
            let key = rgb.map(|c| (c * 255.).round() as u8);
            let segments = groups.entry(key).or_default();
            let mut add = |a: Point2, b: Point2| {
                let draped = terrain_adapter::drape_segment(a, b, anchor, terrain, &faces);
                if draped.is_empty() {
                    outside += 1;
                }
                segments.extend(draped);
            };
            if path.points.len() == 1 {
                let p = path.points[0];
                add(p.offset(-0.15, 0.), p.offset(0.15, 0.));
                add(p.offset(0., -0.15), p.offset(0., 0.15));
            } else {
                for pts in path.points.windows(2) {
                    add(pts[0], pts[1]);
                }
                if path.closed && path.points.len() > 2 {
                    add(*path.points.last().unwrap(), path.points[0]);
                }
            }
        }
        if outside > 0 {
            warn!(
                "Source layer {id}: {outside} reference segments outside surveyed TIN omitted, no extrapolated Z"
            );
        }
        for (rgb, segments) in groups {
            let segments = segments
                .into_iter()
                .filter(|[a, b]| {
                    let a = a.as_vec3();
                    let b = b.as_vec3();
                    a.is_finite() && b.is_finite() && Vec3::Y.cross(b - a).length_squared() > 1e-12
                })
                .collect::<Vec<_>>();
            if segments.is_empty() {
                continue;
            }
            for point in segments.iter().flatten() {
                let p = point.as_vec3() + Vec3::Y * 0.055;
                lo = lo.min(p);
                hi = hi.max(p);
            }
            result.groups.push((id, rgb, segments));
        }
    }
    result.bounds = (lo.is_finite() && hi.is_finite()).then_some((lo, hi));
    result
}
/// Reference outlines are intentionally not pickable as authored geometry.
pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    prepared: &Prepared,
) -> (usize, usize) {
    let mut count = 0;
    for (id, rgb, segments) in &prepared.groups {
        let Some(mesh) = mesh(segments) else { continue };
        count += segments.len();
        let c = rgb.map(|v| f32::from(v) / 255.);
        let material = materials.add(StandardMaterial {
            base_color: Color::srgb(c[0], c[1], c[2]),
            unlit: true,
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        commands.spawn((
            Name::new(format!("Read-only metric source overlay {id}")),
            DetailMesh,
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            Transform::IDENTITY,
            RenderLayers::layer(LAYER),
            bevy::light::NotShadowCaster,
        ));
    }
    (count, prepared.omitted)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_only_bounds_use_same_metric_geometry_and_exclude_unaligned_wgs84() {
        let crs = project::Crs::Local {
            name: "garden".into(),
        };
        let origin = Point2::default();
        let mut p = Project::new(crs.clone(), origin).unwrap();
        let geo=r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"LineString","coordinates":[[100,200],[120,210]]},"properties":{}}]}"#.to_string();
        let source = project::SourceLayer::from_geojson(
            "reference".into(),
            SourceKind::Utilities,
            project::SourceCoordinates::Declared {
                crs,
                units: project::exchange::SourceUnits::Metres,
            },
            geo,
        )
        .unwrap();
        p.execute(project::Command::Append(project::Artifact::SourceLayer {
            layer: source,
        }))
        .unwrap();
        let unaligned = project::SourceLayer::from_geojson(
            "WGS84 reference".into(), SourceKind::Utilities,
            project::SourceCoordinates::Wgs84,
            r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"LineString","coordinates":[[47,53],[48,54]]},"properties":{}}]}"#.to_string(),
        ).unwrap();
        p.execute(project::Command::Append(project::Artifact::SourceLayer {
            layer: unaligned,
        }))
        .unwrap();
        let prepared = prepare(&p, origin, &TerrainFrame::default());
        let (lo, hi) = prepared.bounds.unwrap();
        assert_eq!(lo.x, 100.);
        assert_eq!(hi.x, 120.);
        assert_eq!(lo.z, -210.);
        assert_eq!(hi.z, -200.);
        assert_eq!(
            prepared
                .groups
                .iter()
                .map(|(_, _, s)| s.len())
                .sum::<usize>(),
            1
        );
    }
}
