//! Generic, project-owned small-form assets. No manufacturer model lookup,
//! external asset loading, or implied product specification.
use super::{DetailMesh, DetailRay, LAYER, TerrainFrame};
use bevy::{
    camera::visibility::RenderLayers,
    math::{DQuat, DVec3},
    prelude::*,
};
use geometry::Point2;
use project::{Artifact, EntityId, Project};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct AssetObject {
    pub position: Point2,
    pub yaw_deg: f64,
    pub dims: DVec3,
    pub model_key: String,
    pub source: EntityId,
    pub proxy: bool,
    pub pinned: bool,
}
impl AssetObject {
    pub fn corners(&self, position: Point2) -> [Point2; 4] {
        let (s, c) = self.yaw_deg.to_radians().sin_cos();
        let (w, d) = (self.dims.x * 0.5, self.dims.z * 0.5);
        [(-w, -d), (w, -d), (w, d), (-w, d)]
            .map(|(x, y)| position.offset(x * c - y * s, x * s + y * c))
    }
    pub fn base(&self, position: Point2, anchor: Point2, terrain: &TerrainFrame) -> Option<DVec3> {
        // Do not invent grades for placements outside survey coverage.
        self.corners(position)
            .iter()
            .try_for_each(|p| terrain.elevation(*p).map(|_| ()))?;
        terrain.position(position, anchor)
    }
    fn rotation(&self) -> DQuat {
        // Plan positive CCW maps to world +Y rotation (plan Y = world -Z).
        DQuat::from_rotation_y(self.yaw_deg.to_radians())
    }
    pub fn hit(&self, ray: DetailRay, base: DVec3) -> Option<f64> {
        let inv = self.rotation().inverse();
        let o = inv * (ray.origin - base);
        let d = inv * ray.direction;
        let lo = DVec3::new(-self.dims.x / 2., 0., -self.dims.z / 2.);
        let hi = DVec3::new(self.dims.x / 2., self.dims.y, self.dims.z / 2.);
        let mut near: f64 = 0.;
        let mut far = f64::INFINITY;
        for axis in 0..3 {
            if d[axis].abs() < 1e-12 {
                if o[axis] < lo[axis] || o[axis] > hi[axis] {
                    return None;
                }
                continue;
            }
            let (a, b) = (
                (lo[axis] - o[axis]) / d[axis],
                (hi[axis] - o[axis]) / d[axis],
            );
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if far < near {
                return None;
            }
        }
        near.is_finite().then_some(near)
    }
}

pub(super) fn objects(project: &Project, concept: bool) -> BTreeMap<EntityId, AssetObject> {
    let detailed = project
        .detailed_assets()
        .map(|(_, a)| a.source_concept)
        .collect::<std::collections::BTreeSet<_>>();
    project
        .records()
        .iter()
        .filter_map(|(id, record)| {
            let object = match record {
                Artifact::DetailedAsset { asset } => AssetObject {
                    position: asset.position,
                    yaw_deg: asset.yaw_deg,
                    dims: DVec3::new(asset.width_m, asset.height_m, asset.depth_m),
                    model_key: asset.snapshot.model_key.clone(),
                    source: asset.source_concept,
                    proxy: false,
                    pinned: project.pinned_asset(*id).is_some(),
                },
                Artifact::ConceptAsset { asset } if concept && !detailed.contains(id) => {
                    let profile = &project.asset_catalog(asset.catalog_id)?.profile;
                    AssetObject {
                        position: asset.position,
                        yaw_deg: asset.yaw_deg,
                        dims: DVec3::new(asset.width_m, profile.height_m, asset.depth_m),
                        model_key: profile.model_key.clone(),
                        source: *id,
                        proxy: true,
                        pinned: false,
                    }
                }
                _ => return None,
            };
            Some((*id, object))
        })
        .collect()
}

pub(super) fn resolved(key: &str) -> bool {
    matches!(
        key,
        "generic/bench" | "generic/lighting" | "generic/planter"
    )
}

#[derive(Clone, Copy, Debug)]
struct Part {
    center: Vec3,
    size: Vec3,
    material: usize,
}
fn part(center: [f32; 3], size: [f32; 3], material: usize) -> Part {
    Part {
        center: Vec3::from_array(center),
        size: Vec3::from_array(size),
        material,
    }
}
pub(super) fn part_count(asset: &AssetObject) -> usize {
    parts(&asset.model_key, asset.proxy).len()
}
fn parts(key: &str, proxy: bool) -> Vec<Part> {
    // Coordinates are normalized to the exact profile width/height/depth.
    if proxy || !resolved(key) {
        return vec![part([0., 0.5, 0.], [1., 1., 1.], 3)];
    }
    match key {
        "generic/bench" => vec![
            part([0., 0.50, 0.], [1., 0.10, 1.], 0),
            part([0., 0.775, -0.44], [1., 0.45, 0.12], 0),
            part([-0.38, 0.225, 0.], [0.10, 0.45, 0.8], 1),
            part([0.38, 0.225, 0.], [0.10, 0.45, 0.8], 1),
        ],
        "generic/lighting" => vec![
            part([0., 0.025, 0.], [0.75, 0.05, 0.75], 1),
            part([0., 0.49, 0.], [0.22, 0.88, 0.22], 1),
            part([0., 0.96, 0.], [1., 0.08, 1.], 1),
            part([0., 0.91, 0.], [0.8, 0.04, 0.8], 2),
        ],
        "generic/planter" => vec![
            part([0., 0.05, 0.], [1., 0.10, 1.], 2),
            part([-0.44, 0.55, 0.], [0.12, 0.90, 1.], 2),
            part([0.44, 0.55, 0.], [0.12, 0.90, 1.], 2),
            part([0., 0.55, -0.44], [0.76, 0.90, 0.12], 2),
            part([0., 0.55, 0.44], [0.76, 0.90, 0.12], 2),
            part([0., 0.76, 0.], [0.76, 0.04, 0.76], 4),
        ],
        _ => unreachable!(),
    }
}

#[derive(Component)]
pub(in crate::spaces) struct AssetPart {
    pub id: EntityId,
    object: AssetObject,
    part: Part,
}
impl AssetPart {
    pub(super) fn transform(
        &self,
        position: Point2,
        anchor: Point2,
        terrain: &TerrainFrame,
    ) -> Option<Transform> {
        let base = self.object.base(position, anchor, terrain)?;
        let rotation = self.object.rotation();
        let scale = self.object.dims.as_vec3();
        Some(
            Transform::from_translation(
                (base + rotation * (self.part.center * scale).as_dvec3()).as_vec3(),
            )
            .with_rotation(rotation.as_quat())
            .with_scale(scale * self.part.size),
        )
    }
    pub(super) fn object(&self) -> &AssetObject {
        &self.object
    }
    pub fn position(&self) -> Point2 {
        self.object.position
    }
}

#[derive(Default)]
pub(super) struct Library {
    mesh: Option<Handle<Mesh>>,
    materials: Vec<Handle<StandardMaterial>>,
}
impl Library {
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        id: EntityId,
        object: &AssetObject,
        preview_position: Point2,
        anchor: Point2,
        terrain: &TerrainFrame,
    ) {
        let mesh = self
            .mesh
            .get_or_insert_with(|| meshes.add(Cuboid::new(1., 1., 1.)))
            .clone();
        if self.materials.is_empty() {
            self.materials = [
                (Color::srgb(0.43, 0.27, 0.16), 0.0),
                (Color::srgb(0.19, 0.20, 0.21), 0.5),
                (Color::srgb(0.67, 0.66, 0.61), 0.0),
                (Color::srgb(0.48, 0.51, 0.54), 0.0),
                (Color::srgb(0.22, 0.16, 0.10), 0.0),
            ]
            .into_iter()
            .map(|(base_color, metallic)| {
                materials.add(StandardMaterial {
                    base_color,
                    metallic,
                    perceptual_roughness: 0.74,
                    ..default()
                })
            })
            .collect();
        }
        for part in parts(&object.model_key, object.proxy) {
            let asset = AssetPart {
                id,
                object: object.clone(),
                part,
            };
            let transform = asset.transform(preview_position, anchor, terrain);
            let visibility = if transform.is_some() {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            commands.spawn((
                Name::new(format!(
                    "Project {} asset {id}",
                    if object.proxy {
                        "concept proxy"
                    } else if resolved(&object.model_key) {
                        "generic"
                    } else {
                        "unresolved schematic"
                    }
                )),
                DetailMesh,
                asset,
                Mesh3d(mesh.clone()),
                MeshMaterial3d(self.materials[part.material].clone()),
                transform.unwrap_or_default(),
                visibility,
                RenderLayers::layer(LAYER),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concept_proxy_is_replaced_by_actual_record_without_duplication() {
        let mut project = Project::new(
            project::Crs::Local {
                name: "Generic asset QA".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let catalog = project
            .create_asset_catalog(project::AssetProfile::bench())
            .unwrap()
            .id;
        let source = project
            .place_concept_asset(catalog, Point2::new(3., 4.), 90., None, None)
            .unwrap()
            .id;
        assert_eq!(
            objects(&project, true).keys().copied().collect::<Vec<_>>(),
            vec![source]
        );
        assert!(objects(&project, false).is_empty());
        let actual = project.detail_asset(source).unwrap().id;
        for concept in [false, true] {
            let rendered = objects(&project, concept);
            assert_eq!(rendered.keys().copied().collect::<Vec<_>>(), vec![actual]);
            assert_eq!(rendered[&actual].source, source);
            assert!(!rendered[&actual].proxy);
        }
    }
    #[test]
    fn generic_parts_and_rotated_bounds_are_exact() {
        for key in [
            "generic/bench",
            "generic/lighting",
            "generic/planter",
            "future/unresolved",
        ] {
            let p = parts(key, false);
            let lo = p.iter().fold(Vec3::splat(f32::INFINITY), |v, p| {
                v.min(p.center - p.size * 0.5)
            });
            let hi = p.iter().fold(Vec3::splat(f32::NEG_INFINITY), |v, p| {
                v.max(p.center + p.size * 0.5)
            });
            assert!((lo - Vec3::new(-0.5, 0., -0.5)).length() < 1e-6);
            assert!((hi - Vec3::new(0.5, 1., 0.5)).length() < 1e-6);
        }
        let anchor = Point2::new(5e5, 6e6);
        let object = AssetObject {
            position: anchor,
            yaw_deg: 90.,
            dims: DVec3::new(2., 1., 0.5),
            model_key: "generic/bench".into(),
            source: 1,
            proxy: false,
            pinned: false,
        };
        let base = object
            .base(anchor, anchor, &TerrainFrame::default())
            .unwrap();
        assert!(
            object
                .hit(
                    DetailRay {
                        origin: DVec3::new(0., 0.5, 3.),
                        direction: DVec3::NEG_Z
                    },
                    base
                )
                .is_some()
        );
        assert!(
            object
                .hit(
                    DetailRay {
                        origin: DVec3::new(0.7, 0.5, 3.),
                        direction: DVec3::NEG_Z
                    },
                    base
                )
                .is_none()
        );
        assert!((geometry::polygon_area(&object.corners(anchor)).abs() - 1.).abs() < 1e-8);
    }
}
