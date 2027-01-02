//! Document-owned 3D Detail viewport, using the same environmental renderer as Grove.
use super::{Editor, Space, navigation::Pose, visual::State};
use crate::grove::{
    Environment, PlantPart, ProjectGround, ProjectLodPolicy, ProjectPlantModel, ProjectWetSurface,
};
mod asset_render;
pub(in crate::spaces) mod asset_runtime;
pub(in crate::spaces) use asset_runtime::{
    AssetAvailability, AssetPreviewImage, AssetPreviewRequest, AssetPreviewState,
    AssetPreviewStatus, AssetRuntime,
};
mod canonical;
mod composition_preview;
mod concept_render;
mod dense_fixture;
mod ground_cover;
pub(in crate::spaces) mod hardscape_render;
pub(in crate::spaces) use hardscape_render::{DetailPreviewStatus, TerrainView};
pub(in crate::spaces) mod living_render;
pub(in crate::spaces) use living_render::LivingView;
mod source_refs;
mod surface_materials;
mod terrain_adapter;
mod wet_path;
use asset_render::{AssetObject, AssetPart};
use bevy::{
    asset::RenderAssetUsages,
    camera::{Exposure, Hdr, RenderTarget, ScalingMode, visibility::RenderLayers},
    core_pipeline::tonemapping::Tonemapping,
    math::{DQuat, DVec3},
    mesh::{Indices, VertexAttributeValues},
    prelude::*,
    render::render_resource::{PrimitiveTopology, TextureFormat},
};
pub(super) use composition_preview::CompositionPreviewStatus;
use concept_render::{Bounds as ConceptBounds, ConceptObject};
pub(super) use dense_fixture::dense_project;
use geometry::{Point2, Shape};
#[cfg(test)]
use geometry::{polygon_area, triangulate};
use ground_cover::CoverChunk;
use project::planting::GroundCover;
use project::{Artifact, DetailedPaving, DetailedPlant, EntityId, Project};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use terrain::{PathDesign, TerrainSource};
use terrain_adapter::{DrapedFootprint, TerrainFrame};

pub(super) const LAYER: usize = 23;

const ASPECT: f32 = 1024. / 768.;
const MIN_TOP_HEIGHT_M: f32 = 0.25;
const MAX_TOP_HEIGHT_M: f32 = 100_000.;

/// Session-only north-up top viewport. The centre is in the authoritative
/// project CRS (f64); height_m describes the *visible* vertical span in metres,
/// independently of offscreen target pixels. No document or 3D pose mutation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TopView {
    pub center: Point2,
    pub height_m: f32,
}
impl TopView {
    fn valid(self) -> bool {
        self.center.finite() && (MIN_TOP_HEIGHT_M..=MAX_TOP_HEIGHT_M).contains(&self.height_m)
    }
    pub(super) fn pan(&mut self, delta: Vec2, canvas_height: f32) {
        if !self.valid() || !delta.is_finite() || !canvas_height.is_finite() || canvas_height <= 1.
        {
            return;
        }
        let metres = f64::from(self.height_m) / f64::from(canvas_height);
        let candidate = self.center.offset(
            -f64::from(delta.x.clamp(-2000., 2000.)) * metres,
            f64::from(delta.y.clamp(-2000., 2000.)) * metres,
        );
        if candidate.finite() {
            self.center = candidate;
        }
    }
    /// Positive wheel input zooms in; retain the world point under the cursor.
    pub(super) fn zoom(&mut self, amount: f32, uv: Vec2, aspect: f32) {
        if !self.valid()
            || !amount.is_finite()
            || !uv.is_finite()
            || !aspect.is_finite()
            || aspect <= 0.
        {
            return;
        }
        let height = (self.height_m * (-amount.clamp(-20., 20.) * 0.13).exp())
            .clamp(MIN_TOP_HEIGHT_M, MAX_TOP_HEIGHT_M);
        let change = f64::from(self.height_m - height);
        let candidate = self.center.offset(
            f64::from((uv.x.clamp(0., 1.) - 0.5) * aspect) * change,
            f64::from(0.5 - uv.y.clamp(0., 1.)) * change,
        );
        if candidate.finite() {
            self.center = candidate;
            self.height_m = height;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PlantPickBounds {
    base: Vec3,
    height: f32,
    crown: f32,
    leaf_min: Vec3,
    leaf_max: Vec3,
}
#[derive(Resource, Clone, Debug)]
pub(super) struct DetailProjection {
    active: bool,
    camera: Transform,
    fov: f32,
    /// None means perspective. Orthographic rays have varying origins.
    top: Option<TopView>,
    aspect: f32,
    near: f32,
    far: f32,
    anchor: Point2,
    terrain: TerrainFrame,
    canonical: Arc<canonical::Frame>,
    composition_domains: Arc<BTreeSet<EntityId>>,
    composition_preview: Option<CompositionPreviewStatus>,
    detail_request: Option<u64>,
    terrain_view: TerrainView,
    detail_preview: Option<DetailPreviewStatus>,
    detail_hits: Arc<BTreeMap<EntityId, Arc<Vec<[DVec3; 3]>>>>,
    detail_replaced_owners: Arc<BTreeSet<EntityId>>,
    detail_hidden_faces: Arc<BTreeSet<project::geometry_v2::TopologyFaceId>>,
    detail_ready_revision: Option<u64>,
    detail_render_note: Option<String>,
    living_hits: Arc<BTreeMap<EntityId, living_render::Hit>>,
    living_status: living_render::LivingStatus,
    plant_bounds: Arc<BTreeMap<EntityId, PlantPickBounds>>,
    paving_bounds: Arc<BTreeMap<EntityId, DrapedFootprint>>,
    cover_bounds: Arc<BTreeMap<EntityId, Vec<Point2>>>,
    asset_bounds: Arc<BTreeMap<EntityId, (AssetObject, DVec3)>>,
    concept_bounds: Arc<BTreeMap<EntityId, ConceptBounds>>,
    concept: bool,
    primary: bool,
    season: i32,
    omitted: usize,
}
impl Default for DetailProjection {
    fn default() -> Self {
        let p = PerspectiveProjection::default();
        Self {
            active: false,
            camera: Transform::IDENTITY,
            fov: p.fov,
            top: None,
            aspect: ASPECT,
            near: p.near,
            far: p.far,
            anchor: Point2::default(),
            terrain: default(),
            canonical: default(),
            composition_domains: default(),
            composition_preview: None,
            detail_request: None,
            terrain_view: TerrainView::Proposed,
            detail_preview: None,
            detail_hits: default(),
            detail_replaced_owners: default(),
            detail_hidden_faces: default(),
            detail_ready_revision: None,
            detail_render_note: None,
            living_hits: default(),
            living_status: default(),
            plant_bounds: default(),
            paving_bounds: default(),
            cover_bounds: default(),
            asset_bounds: default(),
            concept_bounds: default(),
            concept: false,
            primary: false,
            season: 175,
            omitted: 0,
        }
    }
}
#[derive(Clone, Copy)]
struct DetailRay {
    origin: DVec3,
    direction: DVec3,
}
impl DetailProjection {
    pub(super) fn camera_pose(&self) -> Option<Pose> {
        if !self.active || self.top.is_some() {
            return None;
        }
        Pose::from_render(self.camera, self.anchor, self.terrain.datum)
    }
    pub(super) fn top_view(&self) -> Option<TopView> {
        self.active.then_some(self.top).flatten()
    }
    pub(super) fn aspect_ratio(&self) -> f32 {
        self.aspect
    }
    fn ray(&self, uv: Vec2) -> Option<DetailRay> {
        if !self.active || !uv.is_finite() || !self.aspect.is_finite() || self.aspect <= 0. {
            return None;
        }
        if let Some(top) = self.top {
            let half = top.height_m * 0.5;
            let shift = Vec3::new(
                (uv.x * 2. - 1.) * half * self.aspect,
                (1. - uv.y * 2.) * half,
                0.,
            );
            let world = self.camera.translation + self.camera.rotation * shift;
            return Some(DetailRay {
                origin: world.as_dvec3(),
                direction: (self.camera.rotation * Vec3::NEG_Z)
                    .try_normalize()?
                    .as_dvec3(),
            });
        }
        let tan = (self.fov * 0.5).tan();
        let view = Vec3::new(
            (uv.x * 2. - 1.) * tan * self.aspect,
            (1. - uv.y * 2.) * tan,
            -1.,
        );
        Some(DetailRay {
            origin: self.camera.translation.as_dvec3(),
            direction: (self.camera.rotation * view).try_normalize()?.as_dvec3(),
        })
    }
    fn visible_t(&self, ray: DetailRay, t: f64) -> bool {
        let depth = t * ray
            .direction
            .dot((self.camera.rotation * Vec3::NEG_Z).as_dvec3());
        t.is_finite() && depth >= f64::from(self.near) && depth <= f64::from(self.far)
    }
    /// uv is normalized to the aspect-fitted image: x right, y down.
    pub(super) fn ground(&self, uv: Vec2) -> Option<Point2> {
        let ray = self.ray(uv)?;
        let t = self.terrain.ground_hit(ray, self.anchor)?;
        if !self.visible_t(ray, t) {
            return None;
        }
        let p = ray.origin + ray.direction * t;
        let world = self.anchor.offset(p.x, -p.z);
        world.finite().then_some(world)
    }
    #[allow(dead_code)]
    pub(super) fn omitted_count(&self) -> usize {
        self.omitted
    }
    #[allow(dead_code)]
    pub(super) fn tin(&self) -> Option<&terrain::Tin> {
        self.terrain.tin.as_deref()
    }
    #[allow(dead_code)]
    pub(super) fn has_terrain(&self) -> bool {
        self.terrain.tin.is_some()
    }
    #[allow(dead_code)]
    pub(super) fn project(&self, point: Point2, elevation: f32) -> Option<Vec2> {
        if !self.active || !point.finite() || !elevation.is_finite() {
            return None;
        }
        let p = self.terrain.position(point, self.anchor)?.as_vec3() + Vec3::Y * elevation;
        self.project_local(p)
    }
    fn project_local(&self, p: Vec3) -> Option<Vec2> {
        let v = self.camera.rotation.inverse() * (p - self.camera.translation);
        let depth = -v.z;
        if depth < self.near || depth > self.far {
            return None;
        }
        let half = self
            .top
            .map_or_else(|| depth * (self.fov * 0.5).tan(), |t| t.height_m * 0.5);
        let uv = Vec2::new(
            0.5 + 0.5 * v.x / (half * self.aspect),
            0.5 - 0.5 * v.y / half,
        );
        uv.is_finite().then_some(uv)
    }
    fn actual_path_hit(&self, ray: DetailRay) -> Option<(f64, Vec<EntityId>)> {
        if self.detail_replaced_owners.is_empty() && self.detail_hidden_faces.is_empty() {
            self.canonical.path_hit(ray)
        } else {
            self.canonical.path_hit_filtered(ray, |face| {
                !self.detail_replaced_owners.contains(&face.owner)
                    && !self.detail_hidden_faces.contains(&face.id)
            })
        }
    }
    pub(super) fn pick_candidates(&self, uv: Vec2, project: &Project, age: f32) -> Vec<EntityId> {
        let Some(id) = self.pick(uv, project, age) else {
            return Vec::new();
        };
        if self.detail_hits.contains_key(&id) {
            return vec![id];
        }
        if let Some((_, candidates)) = self.ray(uv).and_then(|ray| self.actual_path_hit(ray))
            && candidates.contains(&id)
        {
            return candidates;
        }
        if let Some(ray) = self.ray(uv) {
            let candidates =
                self.surface_candidates(ray, self.terrain.ground_hit(ray, self.anchor));
            if candidates.first() == Some(&id) {
                return candidates;
            }
        }
        vec![id]
    }
    /// Exact ray hits first; only the arithmetic-equivalent nearest plane is
    /// area-ranked. No object behind a higher surface can win the flat tie.
    fn surface_candidates(&self, ray: DetailRay, ground_t: Option<f64>) -> Vec<EntityId> {
        let mut hits: Vec<_> = self
            .concept_bounds
            .iter()
            .filter_map(|(id, bounds)| {
                let (ConceptBounds::Surface(_) | ConceptBounds::CanonicalSurface(_)) = bounds
                else {
                    return None;
                };
                let t = bounds.hit(ray)?;
                (self.visible_t(ray, t) && ground_t.is_none_or(|g| t <= g + 0.005)).then_some((
                    t,
                    self.canonical.region(*id).map(|r| r.expected_m2),
                    *id,
                ))
            })
            .collect();
        let Some(nearest) = hits.iter().map(|h| h.0).min_by(f64::total_cmp) else {
            return Vec::new();
        };
        // The same draped plane is computed from different triangulations;
        // allow only numerical noise, not a physical elevation difference.
        hits.retain(|(t, _, _)| (*t - nearest).abs() <= 1e-7);
        hits.sort_by(
            |(a, area_a, id_a), (b, area_b, id_b)| match (area_a, area_b) {
                (Some(a), Some(b)) => a.total_cmp(b).then_with(|| id_a.cmp(id_b)),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.total_cmp(b).then_with(|| id_a.cmp(id_b)),
            },
        );
        hits.into_iter().map(|(_, _, id)| id).collect()
    }
    pub(super) fn canonical_coverage(&self) -> (f64, f64, f64) {
        let c = self.canonical.coverage;
        (c.plan_m2, c.rendered_m2, c.missing_m2)
    }
    pub(super) fn composition_preview_status(&self) -> Option<&CompositionPreviewStatus> {
        self.active
            .then_some(self.composition_preview.as_ref())
            .flatten()
    }
    pub(in crate::spaces) fn detail_preview_status(&self) -> Option<&DetailPreviewStatus> {
        self.active
            .then_some(self.detail_preview.as_ref())
            .flatten()
    }
    pub(in crate::spaces) fn detail_render_note(&self) -> Option<&str> {
        self.detail_render_note.as_deref()
    }
    pub(in crate::spaces) fn detail_render_ready_revision(&self) -> Option<u64> {
        self.detail_ready_revision
    }
    pub(super) fn pick(&self, uv: Vec2, project: &Project, age: f32) -> Option<EntityId> {
        // Prepared candidates have provisional IDs and supersede some base
        // meshes. Do not emit misleading live IDs until explicitly applied.
        if self.detail_request.is_some()
            || self.terrain_view != TerrainView::Proposed
            || self
                .composition_preview
                .as_ref()
                .is_some_and(|status| status.visible)
        {
            return None;
        }
        if !(0. ..=1.).contains(&uv.x) || !(0. ..=1.).contains(&uv.y) {
            return None;
        }
        let ray = self.ray(uv)?;
        let ground_t = self.terrain.ground_hit(ray, self.anchor);
        project
            .records()
            .iter()
            .filter_map(|(id, artifact)| {
                let t = match artifact {
                    Artifact::Plant { .. } if project.plant_spec(*id).is_some() => {
                        self.living_hits.get(id).and_then(|h| h.hit(ray))
                    }
                    Artifact::Plant { plant } => plant_hit(
                        *id,
                        ray,
                        plant,
                        age,
                        self.terrain.position(plant.position, self.anchor)?,
                        self.plant_bounds.get(id).copied(),
                        self.season,
                    ),
                    Artifact::Paving { paving } => {
                        if self.detail_replaced_owners.contains(id) {
                            return None;
                        }
                        if let Some(bounds) = self.paving_bounds.get(id) {
                            bounds.hit(ray, paving_height(paving))
                        } else if self.terrain.tin.is_none()
                            && self.canonical.region(*id).is_none()
                            && self.canonical.region(paving.boundary).is_none()
                        {
                            // Converted regions use only their actual rendered
                            // mesh, even when it was omitted. The compatibility
                            // outer polygon does not encode holes.
                            match &project.get(paving.boundary)?.shape {
                                Shape::Polygon { vertices } => {
                                    paving_hit(ray, vertices, self.anchor, paving_height(paving))
                                }
                                _ => None,
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                }?;
                (self.visible_t(ray, t) && ground_t.is_none_or(|g| t <= g + 0.005))
                    .then_some((t, false, *id))
            })
            .chain(self.asset_bounds.iter().filter_map(|(id, (asset, base))| {
                let t = asset.hit(ray, *base)?;
                (self.visible_t(ray, t) && ground_t.is_none_or(|g| t <= g + 0.005)).then_some((
                    t,
                    asset.proxy,
                    *id,
                ))
            }))
            .chain(self.concept_bounds.iter().filter_map(|(id, bounds)| {
                // Vertical schematic symbols participate in the same near-hit
                // comparison as real detail instances. Flat conceptual zones
                // are below actual native paths and other authored objects.
                let ConceptBounds::Symbol(_) = bounds else {
                    return None;
                };
                let t = bounds.hit(ray)?;
                (self.visible_t(ray, t) && ground_t.is_none_or(|g| t <= g + 0.005))
                    .then_some((t, true, *id))
            }))
            .chain(self.detail_hits.iter().filter_map(|(id, tops)| {
                let t = tops
                    .iter()
                    .filter_map(|tri| terrain_adapter::ray_triangle(ray, *tri))
                    .min_by(f64::total_cmp)?;
                (self.visible_t(ray, t) && ground_t.is_none_or(|g| t <= g + 0.005))
                    .then_some((t, false, *id))
            }))
            .chain(
                self.canonical
                    .path_hit_filtered(ray, |face| {
                        !self.detail_replaced_owners.contains(&face.owner)
                            && !self.detail_hidden_faces.contains(&face.id)
                    })
                    .and_then(|(t, ids)| {
                        (self.visible_t(ray, t) && ground_t.is_none_or(|g| t <= g + 0.005))
                            .then(|| (t, false, ids[0]))
                    }),
            )
            .min_by(|(a, proxy_a, ida), (b, proxy_b, idb)| {
                a.total_cmp(b)
                    .then_with(|| {
                        if self.primary {
                            proxy_a.cmp(proxy_b)
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    })
                    .then_with(|| ida.cmp(idb))
            })
            .map(|(_, _, id)| id)
            .or_else(|| {
                let ground = self.ground(uv)?;
                // Native road ribbons sit above the conceptual zone overlay.
                // Prefer the nearest semantic axis for intersections, as in
                // the plan view. Do not return legacy geometry-only IDs.
                if (self.concept || self.primary)
                    && let Some(id) = project
                        .concept_paths()
                        .filter_map(|(id, path)| {
                            if self.canonical.is_path(id) {
                                return None;
                            }
                            let Shape::Polyline { vertices } = &project.get(path.axis)?.shape
                            else {
                                return None;
                            };
                            let distance = vertices
                                .windows(2)
                                .map(|seg| {
                                    geometry::closest_on_segment(ground, seg[0], seg[1])
                                        .distance(ground)
                                })
                                .min_by(f64::total_cmp)?;
                            (distance <= path.width_m * 0.5).then_some((distance, id))
                        })
                        .min_by(|(a, ida), (b, idb)| a.total_cmp(b).then_with(|| ida.cmp(idb)))
                        .map(|(_, id)| id)
                {
                    return Some(id);
                }
                self.cover_bounds
                    .iter()
                    .find(|(id, points)| {
                        self.canonical
                            .region_contains(**id, ground)
                            .unwrap_or_else(|| polygon_contains(points, ground))
                    })
                    .map(|(id, _)| *id)
                    .or_else(|| self.surface_candidates(ray, ground_t).first().copied())
                    .or_else(|| {
                        // A composition source shows only its true boundary;
                        // it remains an explicit selectable region in empty
                        // space, but never wins picking over a generated zone.
                        self.composition_domains
                            .iter()
                            .copied()
                            .find(|id| self.canonical.region_contains(*id, ground).unwrap_or(false))
                    })
            })
    }
}
fn local64(p: Point2, anchor: Point2) -> DVec3 {
    DVec3::new(p.x - anchor.x, 0., anchor.y - p.y)
}
fn ellipse_hit(ray: DetailRay, center: DVec3, radii: DVec3) -> Option<f64> {
    if !radii.is_finite() || radii.min_element() <= 0. {
        return None;
    }
    let o = (ray.origin - center) / radii;
    let d = ray.direction / radii;
    let a = d.length_squared();
    let b = o.dot(d);
    let c = o.length_squared() - 1.;
    let disc = b * b - a * c;
    if disc < 0. || a <= 1e-20 {
        return None;
    }
    [(-b - disc.sqrt()) / a, (-b + disc.sqrt()) / a]
        .into_iter()
        .find(|t| *t >= 0. && t.is_finite())
}
fn trunk_hit(ray: DetailRay, origin: DVec3, radius: f64, height: f64) -> Option<f64> {
    let o = ray.origin - origin;
    let d = ray.direction;
    let mut hits = Vec::with_capacity(4);
    let a = d.x * d.x + d.z * d.z;
    let b = o.x * d.x + o.z * d.z;
    let c = o.x * o.x + o.z * o.z - radius * radius;
    if a > 1e-14 {
        let disc = b * b - a * c;
        if disc >= 0. {
            for t in [(-b - disc.sqrt()) / a, (-b + disc.sqrt()) / a] {
                let y = o.y + d.y * t;
                if t >= 0. && y >= 0. && y <= height {
                    hits.push(t);
                }
            }
        }
    }
    if d.y.abs() > 1e-12 {
        for y in [0., height] {
            let t = (y - o.y) / d.y;
            let p = o + d * t;
            if t >= 0. && p.x * p.x + p.z * p.z <= radius * radius {
                hits.push(t);
            }
        }
    }
    hits.into_iter().min_by(f64::total_cmp)
}
fn plant_hit(
    id: EntityId,
    ray: DetailRay,
    p: &DetailedPlant,
    age: f32,
    at: DVec3,
    bounds: Option<PlantPickBounds>,
    season: i32,
) -> Option<f64> {
    let (h, c) = dimensions(p, age);
    // Transform the ray into the same stable per-record orientation used by
    // the shared plant mesh. The ray parameter remains in world metres.
    let inverse = DQuat::from_rotation_y(-f64::from(plant_yaw(id)));
    let ray = DetailRay {
        origin: at + inverse * (ray.origin - at),
        direction: inverse * ray.direction,
    };
    if !model_resolved(p) {
        return ellipse_hit(
            ray,
            at + DVec3::Y * (f64::from(h) * 0.5),
            DVec3::new(f64::from(c) * 0.5, f64::from(h) * 0.5, f64::from(c) * 0.5),
        );
    }
    let model = ProjectPlantModel::from_key(&p.model_key)?;
    let b = bounds?;
    if model == ProjectPlantModel::Fern && !model.foliage_visible(season) {
        return None;
    }
    let scale = DVec3::new(
        f64::from(c / b.crown),
        f64::from(h / b.height),
        f64::from(c / b.crown),
    );
    let center = at + ((b.leaf_min + b.leaf_max) * 0.5 - b.base).as_dvec3() * scale;
    let radii = ((b.leaf_max - b.leaf_min) * 0.5).as_dvec3() * scale;
    // Canopy ellipsoid approximates actual leaf bounds; trunk is finite.
    [
        model
            .foliage_visible(season)
            .then(|| ellipse_hit(ray, center, radii * 1.08))
            .flatten(),
        (model != ProjectPlantModel::Fern)
            .then(|| trunk_hit(ray, at, (0.28 * scale.x).max(0.045), f64::from(h)))
            .flatten(),
    ]
    .into_iter()
    .flatten()
    .min_by(f64::total_cmp)
}
fn paving_height(p: &DetailedPaving) -> f64 {
    (p.thickness_mm + p.layers.iter().map(|l| l.thickness_mm).sum::<f64>()) / 1000.
}
fn polygon_contains(vertices: &[Point2], p: Point2) -> bool {
    let mut inside = false;
    for i in 0..vertices.len() {
        let a = vertices[i];
        let b = vertices[(i + 1) % vertices.len()];
        let (ax, ay, bx, by) = (a.x - p.x, a.y - p.y, b.x - p.x, b.y - p.y);
        let cross = ax * by - ay * bx;
        if cross.abs() <= 1e-8 * (bx - ax).hypot(by - ay).max(1.) && ax * bx + ay * by <= 1e-8 {
            return true;
        }
        if (ay > 0.) != (by > 0.) && ax + (bx - ax) * (-ay) / (by - ay) > 0. {
            inside = !inside;
        }
    }
    inside
}
fn paving_hit(ray: DetailRay, vertices: &[Point2], anchor: Point2, height: f64) -> Option<f64> {
    let mut nearest = None::<f64>;
    let mut accept = |t: f64| {
        if t.is_finite() && t >= 0. && nearest.is_none_or(|n| t < n) {
            nearest = Some(t);
        }
    };
    if ray.direction.y.abs() > 1e-12 {
        let t = (height - ray.origin.y) / ray.direction.y;
        let p = ray.origin + ray.direction * t;
        if t >= 0. && polygon_contains(vertices, anchor.offset(p.x, -p.z)) {
            accept(t);
        }
    }
    for i in 0..vertices.len() {
        let a = local64(vertices[i], anchor);
        let b = local64(vertices[(i + 1) % vertices.len()], anchor);
        let edge = b - a;
        let cross = |u: DVec3, v: DVec3| u.x * v.z - u.z * v.x;
        let den = cross(ray.direction, edge);
        if den.abs() < 1e-12 {
            continue;
        }
        let delta = a - ray.origin;
        let t = cross(delta, edge) / den;
        let u = cross(delta, ray.direction) / den;
        let y = ray.origin.y + ray.direction.y * t;
        if t >= 0. && (0. ..=1.).contains(&u) && (0. ..=height).contains(&y) {
            accept(t);
        }
    }
    nearest
}

#[derive(Resource)]
pub(super) struct DetailImage(pub Handle<Image>);
#[derive(Component)]
pub(super) struct DetailCamera;
#[derive(Component)]
pub(super) struct DetailMesh;
#[derive(Component)]
pub(super) struct DetailTree {
    id: EntityId,
    pos: Vec3,
    plant: DetailedPlant,
    base: Vec3,
    height: f32,
    crown: f32,
    model: Option<ProjectPlantModel>,
    lod: u8,
    slot: usize,
}
#[derive(Component)]
pub(super) struct DetailPaving(EntityId, f64, f64, Vec2, bool);
#[derive(Component)]
pub(super) struct DetailPath(EntityId);
#[derive(Component)]
pub(super) struct DetailCanonicalFace(usize);
#[derive(Component)]
pub(super) struct DetailMarker;
struct PlantAsset {
    pick: Option<PlantPickBounds>,
    parts: Vec<(Handle<Mesh>, Handle<StandardMaterial>, Option<PlantPart>)>,
    base: Vec3,
    height: f32,
    crown: f32,
}
#[derive(Default)]
struct PlantLibrary {
    materials: BTreeMap<ProjectPlantModel, Vec<Handle<StandardMaterial>>>,
    meshes: BTreeMap<(Option<ProjectPlantModel>, u8), Arc<PlantAsset>>,
}
impl PlantLibrary {
    fn asset(
        &mut self,
        model: Option<ProjectPlantModel>,
        lod: u8,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Arc<PlantAsset> {
        let lod = model.map_or(0, |m| m.effective_lod(lod));
        if let Some(a) = self.meshes.get(&(model, lod)) {
            return a.clone();
        }
        let next = if let Some(model) = model {
            let mats = self.materials.entry(model).or_insert_with(|| {
                crate::grove::project_plant_materials(model, images)
                    .into_iter()
                    .map(|m| materials.add(m))
                    .collect()
            });
            model_asset(model, lod, mats, meshes)
        } else {
            placeholder_asset(meshes, materials)
        };
        let next = Arc::new(next);
        self.meshes.insert((model, lod), next.clone());
        next
    }
}
#[derive(Clone, PartialEq)]
enum DetailObject {
    Plant(EntityId, DetailedPlant),
    Paving(EntityId, DetailedPaving, Vec<Point2>),
    Cover(EntityId, GroundCover, Vec<Point2>),
    Asset(EntityId, AssetObject),
    Concept(EntityId, ConceptObject),
}
impl DetailObject {
    fn id(&self) -> EntityId {
        match self {
            Self::Plant(id, _)
            | Self::Paving(id, _, _)
            | Self::Cover(id, _, _)
            | Self::Asset(id, _)
            | Self::Concept(id, _) => *id,
        }
    }
    /// A Concept-stage selection is the stable source ID, not one of its
    /// downstream instances. Detail-stage selections still address exactly
    /// one actual record (including independently edited descendants).
    fn matches_selection(&self, selected: Option<EntityId>, concept: bool) -> bool {
        let Some(id) = selected else {
            return false;
        };
        self.id() == id
            || (concept
                && match self {
                    Self::Plant(_, p) => p.source_concept == id,
                    Self::Paving(_, p, _) => p.source_surface == id,
                    Self::Cover(_, p, _) => p.source_surface == id,
                    Self::Asset(_, a) => a.source == id,
                    Self::Concept(..) => false,
                })
    }
    fn points(&self) -> Vec<Point2> {
        match self {
            Self::Plant(_, p) => vec![p.position],
            Self::Asset(_, a) => vec![a.position],
            Self::Concept(_, object) => object.points(),
            Self::Paving(_, _, p) | Self::Cover(_, _, p) => p.clone(),
        }
    }
}
/// Only interactions which actually move/refit the perspective may regenerate
/// its transform. Changing tabs/material, top pan or top zoom cannot do so.
#[derive(Clone, PartialEq)]
struct PerspectiveKey {
    navigation: super::navigation::State,
    orbit: Vec2,
    distance: f32,
    preset: u8,
    focus_epoch: u64,
}
impl PerspectiveKey {
    fn new(state: &State) -> Self {
        Self {
            navigation: state.navigation.clone(),
            orbit: state.detail_orbit,
            distance: state.detail_distance,
            preset: state.detail_camera_preset,
            focus_epoch: state.detail_focus_epoch,
        }
    }
}
#[derive(Clone, Copy)]
struct SavedPerspective {
    transform: Transform,
    anchor: Point2,
    datum: f64,
}
impl SavedPerspective {
    fn rebase(self, anchor: Point2, datum: f64) -> Transform {
        let local = self.transform.translation.as_dvec3();
        let rebase = DVec3::new(
            self.anchor.x - anchor.x,
            self.datum - datum,
            anchor.y - self.anchor.y,
        );
        Transform::from_translation((local + rebase).as_vec3())
            .with_rotation(self.transform.rotation)
    }
}
#[derive(Default)]
pub(super) struct DetailCache {
    objects: Vec<DetailObject>,
    selected: Option<EntityId>,
    focus_id: Option<EntityId>,
    focus_epoch: u64,
    active: bool,
    anchor: Point2,
    revision: Option<u64>,
    load_epoch: u64,
    valid: bool,
    focus: Vec3,
    radius: f32,
    auto_top: Option<TopView>,
    top_override: bool,
    top_fit_epoch: u64,
    primary: bool,
    top_scene_y: (f32, f32),
    saved_projection: Option<PerspectiveProjection>,
    saved_perspective: Option<SavedPerspective>,
    perspective_key: Option<PerspectiveKey>,
    library: PlantLibrary,
    asset_library: asset_render::Library,
    marker_material: Option<Handle<StandardMaterial>>,
    concept_library: concept_render::Library,
    concept_bounds: Arc<BTreeMap<EntityId, ConceptBounds>>,
    asset_bounds: Arc<BTreeMap<EntityId, (AssetObject, DVec3)>>,
    concept: bool,
    terrain_source: Option<TerrainSource>,
    terrain: TerrainFrame,
    canonical: Arc<canonical::Frame>,
    composition_domains: Arc<BTreeSet<EntityId>>,
    composition_generated: BTreeSet<EntityId>,
    composition_preview: composition_preview::Coordinator,
    detail_request: Option<u64>,
    terrain_view: TerrainView,
    composition_domain_material: Option<Handle<StandardMaterial>>,
    paths: Vec<(EntityId, PathDesign)>,
    plant_bounds: Arc<BTreeMap<EntityId, PlantPickBounds>>,
    paving_bounds: Arc<BTreeMap<EntityId, DrapedFootprint>>,
    preview: Option<(EntityId, Point2)>,
    age: f32,
    omitted: usize,
    ground: Option<(Handle<StandardMaterial>, ProjectGround)>,
    terrain_mesh: Option<(Point2, Handle<Mesh>)>,
    surface_library: surface_materials::Library,
    cover_materials: [Option<Handle<StandardMaterial>>; 2],
    cover_bounds: Arc<BTreeMap<EntityId, Vec<Point2>>>,
    site_boundary: Option<Vec<Point2>>,
    source_signature: Vec<(EntityId, u64)>,
    source_refs: Arc<source_refs::Prepared>,
}

pub(super) fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    benchmark: Option<Res<super::benchmark::BenchmarkResolution>>,
) {
    let (width, height) = if let Some(size) = benchmark {
        (size.width, size.height)
    } else if std::env::var_os("PROJECT_RENDER_1080").is_some() {
        (1440, 1080)
    } else {
        (1024, 768)
    };
    let image = images.add(Image::new_target_texture(
        width,
        height,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.insert_resource(DetailImage(image.clone()));
    commands.init_resource::<DetailProjection>();
    commands.spawn((
        Name::new("Detail offscreen camera"),
        DetailCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            aspect_ratio: width as f32 / height as f32,
            ..default()
        }),
        Camera {
            is_active: false,
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.7, 0.78, 0.82)),
            ..default()
        },
        RenderTarget::Image(image.into()),
        RenderLayers::layer(LAYER),
        Transform::from_xyz(10., 8., 10.).looking_at(Vec3::Y, Vec3::Y),
        Hdr,
        Msaa::Off,
        Tonemapping::AcesFitted,
        Exposure { ev100: 12.7 },
    ));
    commands.spawn((
        Name::new("Grove project sun"),
        DirectionalLight::default(),
        RenderLayers::layer(LAYER),
    ));
}
#[cfg(test)]
fn local(p: Point2, anchor: Point2) -> Vec3 {
    Vec3::new((p.x - anchor.x) as f32, 0., -(p.y - anchor.y) as f32)
}
fn dimensions(plant: &DetailedPlant, age: f32) -> (f32, f32) {
    let t = f64::from(age.clamp(0., 1.));
    (
        (plant.planting_height_m + (plant.mature_height_m - plant.planting_height_m) * t) as f32,
        (plant.planting_crown_m + (plant.mature_crown_m - plant.planting_crown_m) * t) as f32,
    )
}
fn plant_yaw(id: EntityId) -> f32 {
    let h = id.wrapping_mul(0x9e3779b97f4a7c15).rotate_left(19);
    ((h >> 40) as f32 / (1_u32 << 24) as f32) * std::f32::consts::TAU
}
fn tree_transform(tree: &DetailTree, age: f32) -> Transform {
    let (h, c) = dimensions(&tree.plant, age);
    let scale = Vec3::new(c / tree.crown, h / tree.height, c / tree.crown);
    let rotation = Quat::from_rotation_y(plant_yaw(tree.id));
    Transform::from_translation(tree.pos - rotation * (tree.base * scale))
        .with_scale(scale)
        .with_rotation(rotation)
}
pub(super) fn model_resolved(plant: &DetailedPlant) -> bool {
    ProjectPlantModel::from_key(&plant.model_key).is_some()
}
fn placeholder_asset(
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> PlantAsset {
    let mesh = meshes.add(Sphere::new(0.5).mesh().uv(16, 12));
    let material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.63, 0.63, 0.63),
        perceptual_roughness: 0.9,
        ..default()
    });
    PlantAsset {
        pick: None,
        parts: vec![(mesh, material, None)],
        base: Vec3::new(0., -0.5, 0.),
        height: 1.,
        crown: 1.,
    }
}
fn model_asset(
    model: ProjectPlantModel,
    lod: u8,
    mats: &[Handle<StandardMaterial>],
    meshes: &mut Assets<Mesh>,
) -> PlantAsset {
    let parts = crate::grove::project_plant_meshes(model, lod);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut leaf_min = min;
    let mut leaf_max = max;
    for (mesh, _, role) in &parts {
        if *role == PlantPart::Snow {
            continue;
        }
        if let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        {
            for v in p {
                let v = Vec3::from_array(*v);
                min = min.min(v);
                max = max.max(v);
                if matches!(
                    role,
                    PlantPart::Leaf(_)
                        | PlantPart::ShrubLeaf(_)
                        | PlantPart::Needles
                        | PlantPart::Fern
                ) {
                    leaf_min = leaf_min.min(v);
                    leaf_max = leaf_max.max(v);
                }
            }
        }
    }
    let base = if model == ProjectPlantModel::Fern {
        Vec3::new((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5)
    } else {
        Vec3::new(0., min.y, 0.)
    };
    let height = (max.y - min.y).max(0.01);
    let crown = (leaf_max.x - leaf_min.x)
        .max(leaf_max.z - leaf_min.z)
        .max(0.01);
    PlantAsset {
        pick: Some(PlantPickBounds {
            base,
            height,
            crown,
            leaf_min,
            leaf_max,
        }),
        parts: parts
            .into_iter()
            .map(|(mesh, slot, role)| (meshes.add(mesh), mats[slot].clone(), Some(role)))
            .collect(),
        base,
        height,
        crown,
    }
}

/// Exact footprint, triangulated in original f64 world coordinates. UVs are
/// in physical tile units, independent of polygon/camera scale; sides follow
/// all boundary edges, including concave segments.
#[cfg(test)]
fn slab(
    vertices: &[Point2],
    anchor: Point2,
    bottom: f32,
    top: f32,
    format: Vec2,
    top_face: bool,
) -> Option<Mesh> {
    let tri = triangulate(vertices).ok()?;
    let corners: Vec<_> = vertices.iter().map(|p| local(*p, anchor)).collect();
    let mut pos = Vec::new();
    let mut norm = Vec::new();
    let mut uv = Vec::new();
    let mut idx = Vec::new();
    let mut add = |pts: &[Vec3], n: Vec3, tex: &[[f32; 2]], indices: &[u32]| {
        let base = pos.len() as u32;
        pos.extend(pts.iter().map(|p| p.to_array()));
        norm.extend(std::iter::repeat_n(n.to_array(), pts.len()));
        uv.extend_from_slice(tex);
        idx.extend(indices.iter().map(|i| base + i));
    };
    if top_face {
        for t in tri.as_chunks::<3>().0 {
            let mut ids = *t;
            let mut verts = ids.map(|i| {
                let v = corners[i];
                Vec3::new(v.x, top, v.z)
            });
            if (verts[1] - verts[0]).cross(verts[2] - verts[0]).y < 0. {
                verts.swap(1, 2);
                ids.swap(1, 2);
            }
            // Texture alignment is anchored to the object's first boundary vertex in f64,
            // not the camera-relative scene anchor (which changes on selection).
            let tex = ids.map(|i| {
                [
                    ((vertices[i].x - vertices[0].x) / f64::from(format.x.max(0.001))) as f32,
                    (-(vertices[i].y - vertices[0].y) / f64::from(format.y.max(0.001))) as f32,
                ]
            });
            add(&verts, Vec3::Y, &tex, &[0, 1, 2]);
        }
    }
    let ccw = polygon_area(vertices) > 0.;
    for i in 0..corners.len() {
        let a = corners[i];
        let b = corners[(i + 1) % corners.len()];
        let mut verts = [
            Vec3::new(a.x, bottom, a.z),
            Vec3::new(b.x, bottom, b.z),
            Vec3::new(b.x, top, b.z),
            Vec3::new(a.x, top, a.z),
        ];
        if !ccw {
            verts.swap(0, 1);
            verts.swap(2, 3);
        }
        let n = (verts[1] - verts[0])
            .cross(verts[2] - verts[0])
            .normalize_or(Vec3::Y);
        let length = a.distance(b) / format.x.max(0.001);
        let height = (top - bottom) / format.y.max(0.001);
        add(
            &verts,
            n,
            &[[0., 0.], [length, 0.], [length, height], [0., height]],
            &[0, 1, 2, 0, 2, 3],
        );
    }
    Some(
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, norm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx)),
    )
}
fn material_color(key: &str) -> Color {
    // Illustrative, distinct material-family tints; not certified samples.
    let key = key.to_lowercase();
    if key == "composition:path" {
        Color::srgb(0.72, 0.66, 0.54)
    } else if key == "composition:planting" {
        Color::srgb_u8(87, 123, 82)
    } else if key == "composition:recreation" {
        Color::srgb_u8(173, 158, 117)
    } else if key == "composition:activity" {
        Color::srgb_u8(192, 143, 109)
    } else if key.contains("clay")
        || key.contains("brick")
        || key.contains("кирпич")
        || key.contains("клинкер")
    {
        Color::srgb(0.66, 0.30, 0.18)
    } else if key.contains("granite") || key.contains("гранит") {
        Color::srgb(0.44, 0.48, 0.54)
    } else if key.contains("sandstone") || key.contains("песчаник") {
        Color::srgb(0.77, 0.63, 0.44)
    } else if key.contains("concrete") || key.contains("бетон") {
        Color::srgb(0.62, 0.62, 0.60)
    } else if key.contains("composite") {
        Color::srgb(0.39, 0.34, 0.30)
    } else if key.contains("thermowood") {
        Color::srgb(0.40, 0.23, 0.12)
    } else if key.contains("wood")
        || key.contains("deck")
        || key.contains("timber")
        || key.contains("дерев")
    {
        Color::srgb(0.58, 0.39, 0.23)
    } else if key.contains("sand") || key.contains("bed") {
        Color::srgb(0.72, 0.59, 0.39)
    } else if key.contains("crushed")
        || key.contains("gravel")
        || key.contains("гравий")
        || key.contains("щеб")
    {
        Color::srgb(0.46, 0.43, 0.40)
    } else if key.contains("base") || key.contains("drainage") {
        Color::srgb(0.36, 0.35, 0.32)
    } else if key.contains("stone") {
        Color::srgb(0.61, 0.58, 0.55)
    } else {
        Color::srgb(0.55, 0.52, 0.47)
    }
}

fn canonical_material_key(
    project: &Project,
    material: &project::geometry_v2::MaterialRef,
) -> String {
    match material {
        project::geometry_v2::MaterialRef::LegacyUnknown => "neutral mineral path".into(),
        project::geometry_v2::MaterialRef::Conceptual { name } => name.clone(),
        project::geometry_v2::MaterialRef::Catalog { id } => project
            .material_selection(*id)
            .map(|m| m.renderer_key)
            .or_else(|| match project.record(*id) {
                Some(Artifact::PavingCatalog { entry }) => {
                    Some(entry.profile.material.renderer_key.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| "unresolved catalog material".into()),
    }
}
#[allow(clippy::too_many_arguments)]
fn spawn_paving(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    surfaces: &mut surface_materials::Library,
    paving: &DetailedPaving,
    footprint: &DrapedFootprint,
    id: EntityId,
    visual_material: Option<&str>,
) {
    let layers = paving.layers.iter().rev();
    let mut y = 0.0_f64;
    for layer in layers {
        let top = y + layer.thickness_mm / 1000.;
        if let Some(mesh) = footprint.mesh(y, top, Vec2::ONE, false) {
            commands.spawn((
                DetailMesh,
                DetailPaving(id, y, top, Vec2::ONE, false),
                Transform::IDENTITY,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(materials.add(StandardMaterial {
                    base_color: material_color(&layer.material),
                    perceptual_roughness: 0.94,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                })),
                RenderLayers::layer(LAYER),
            ));
        }
        y = top;
    }
    let format = Vec2::new(
        (paving.format_mm[0] / 1000.) as f32,
        (paving.format_mm[1] / 1000.) as f32 * 2.,
    );
    let top = y + paving.thickness_mm / 1000.;
    if let Some(mesh) = footprint.mesh(y, top, format, true) {
        let dry_color = material_color(visual_material.unwrap_or(&paving.material));
        let mut m = surfaces.material(
            images,
            surface_materials::Style::paving(paving),
            dry_color,
            0.83,
        );
        m.double_sided = true;
        m.cull_mode = None;
        let mat = materials.add(m);
        commands.spawn((
            DetailMesh,
            DetailPaving(id, y, top, format, true),
            Transform::IDENTITY,
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(mat),
            ProjectWetSurface {
                dry_color,
                dry_roughness: 0.83,
            },
            RenderLayers::layer(LAYER),
        ));
    }
}

fn objects(project: &Project, concept: bool) -> Vec<DetailObject> {
    project
        .records()
        .iter()
        .filter_map(|(id, artifact)| match artifact {
            Artifact::Plant { plant } => Some(DetailObject::Plant(*id, plant.clone())),
            Artifact::GroundCover { cover } => match &project.get(cover.boundary)?.shape {
                Shape::Polygon { vertices } => {
                    Some(DetailObject::Cover(*id, cover.clone(), vertices.clone()))
                }
                _ => None,
            },
            Artifact::Paving { paving } => match &project.get(paving.boundary)?.shape {
                Shape::Polygon { vertices } => {
                    Some(DetailObject::Paving(*id, paving.clone(), vertices.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .chain(
            asset_render::objects(project, concept)
                .into_iter()
                .map(|(id, asset)| DetailObject::Asset(id, asset)),
        )
        .chain(
            concept
                .then(|| concept_render::objects(project))
                .into_iter()
                .flatten()
                .map(|(id, object)| DetailObject::Concept(id, object)),
        )
        .collect()
}
fn extents(
    objects: &[DetailObject],
    paths: &[(EntityId, PathDesign)],
    selected: Option<EntityId>,
    concept: bool,
    anchor: Point2,
    terrain: &TerrainFrame,
) -> (Vec3, f32) {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    let selected_exists = objects
        .iter()
        .any(|o| o.matches_selection(selected, concept))
        || paths.iter().any(|(id, _)| Some(*id) == selected);
    for o in objects
        .iter()
        .filter(|o| !selected_exists || o.matches_selection(selected, concept))
    {
        match o {
            DetailObject::Plant(_, p) => {
                let Some(a) = terrain.position(p.position, anchor).map(|p| p.as_vec3()) else {
                    continue;
                };
                let r = (p.mature_crown_m as f32) * 0.5;
                lo = lo.min(a - Vec3::new(r, 0., r));
                hi = hi.max(a + Vec3::new(r, p.mature_height_m as f32, r));
            }
            DetailObject::Asset(_, asset) => {
                let Some(base) = asset.base(asset.position, anchor, terrain) else {
                    continue;
                };
                for point in asset.corners(asset.position) {
                    let at = Vec3::new(
                        (point.x - anchor.x) as f32,
                        base.y as f32,
                        (anchor.y - point.y) as f32,
                    );
                    lo = lo.min(at);
                    hi = hi.max(at + Vec3::Y * asset.dims.y as f32);
                }
            }
            DetailObject::Concept(_, object) => {
                if let Some((a, b)) = object.extent(anchor, terrain) {
                    lo = lo.min(a);
                    hi = hi.max(b);
                }
            }
            DetailObject::Cover(_, _, points) => {
                for pt in points {
                    if let Some(a) = terrain.position(*pt, anchor).map(|p| p.as_vec3()) {
                        lo = lo.min(a);
                        hi = hi.max(a);
                    }
                }
            }
            DetailObject::Paving(_, p, points) => {
                let height = ((p.thickness_mm
                    + p.layers.iter().map(|l| l.thickness_mm).sum::<f64>())
                    / 1000.) as f32;
                for pt in points {
                    let Some(a) = terrain.position(*pt, anchor).map(|p| p.as_vec3()) else {
                        continue;
                    };
                    lo = lo.min(a);
                    hi = hi.max(a + Vec3::Y * height);
                }
            }
        }
    }
    for (_, path) in paths
        .iter()
        .filter(|(id, _)| !selected_exists || Some(*id) == selected)
    {
        let half = Vec3::new(path.width as f32 * 0.5, 0., path.width as f32 * 0.5);
        for pt in &path.axis {
            if let Some(a) = terrain.position(*pt, anchor).map(|v| v.as_vec3()) {
                lo = lo.min(a - half);
                hi = hi.max(a + half);
            }
        }
    }
    if (!selected_exists || !lo.is_finite() || !hi.is_finite())
        && let Some(tin) = &terrain.tin
    {
        for v in &tin.samples {
            if let Some(a) = terrain.position(v.at, anchor) {
                let a = a.as_vec3();
                lo = lo.min(a);
                hi = hi.max(a);
            }
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return (Vec3::ZERO, 5.);
    }
    ((lo + hi) * 0.5, (hi - lo).length().max(3.) * 0.6)
}

// Explicit inputs keep authored and read-only source bounds independent.
#[allow(clippy::too_many_arguments)]
fn scene_extents(
    canonical: &canonical::Frame,
    refs: &source_refs::Prepared,
    objects: &[DetailObject],
    paths: &[(EntityId, PathDesign)],
    selected: Option<EntityId>,
    concept: bool,
    anchor: Point2,
    terrain: &TerrainFrame,
) -> (Vec3, f32) {
    let original = extents(objects, paths, selected, concept, anchor, terrain);
    let bounds = canonical.extent(selected, anchor, terrain);
    if selected.is_some() {
        return if selected.is_some_and(|id| canonical.is_path(id) || canonical.region(id).is_some())
        {
            bounds.map_or(original, |(lo, hi)| {
                ((lo + hi) * 0.5, (hi - lo).length().max(3.) * 0.6)
            })
        } else {
            original
        };
    }
    let has_authored =
        !objects.is_empty() || !paths.is_empty() || terrain.tin.is_some() || bounds.is_some();
    let sphere = |(lo, hi): (Vec3, Vec3)| ((lo + hi) * 0.5, (hi - lo).length().max(3.) * 0.6);
    let merge = |(a, ra): (Vec3, f32), (b, rb): (Vec3, f32)| {
        let d = a.distance(b);
        if ra >= d + rb {
            return (a, ra);
        }
        if rb >= d + ra {
            return (b, rb);
        }
        if d < 1e-6 {
            return (a, ra.max(rb));
        }
        let r = (d + ra + rb) * 0.5;
        (a + (b - a) * ((r - ra) / d), r)
    };
    let authored = bounds.map_or(original, |x| merge(original, sphere(x)));
    match refs.bounds {
        Some(x) if !has_authored => sphere(x),
        Some(x) => merge(authored, sphere(x)),
        None => authored,
    }
}
/// Fixed eye-level camera on the actual document path. All target heights come
/// from the same TIN used for placement / picking, never an invented terrain.
fn eye_camera(
    preset: u8,
    paths: &[(EntityId, PathDesign)],
    objects: &[DetailObject],
    terrain: &TerrainFrame,
    anchor: Point2,
) -> Option<Transform> {
    let first = paths.first()?.1.axis.as_slice();
    let start = *first.first()?;
    let next = *first.get(1)?;
    let dx = next.x - start.x;
    let dy = next.y - start.y;
    let length = dx.hypot(dy);
    if length < 0.05 {
        return None;
    }
    let eye_at = start.offset(
        dx / length * (length * 0.52).min(1.5),
        dy / length * (length * 0.52).min(1.5),
    );
    let eye = terrain.position(eye_at, anchor)?.as_vec3() + Vec3::Y * 1.65;
    let target = if preset == 2 {
        objects
            .iter()
            .find_map(|o| match o {
                DetailObject::Paving(_, _, pts) => {
                    let sum = pts.iter().fold((0., 0.), |a, p| {
                        (a.0 + p.x - eye_at.x, a.1 + p.y - eye_at.y)
                    });
                    let center = eye_at.offset(sum.0 / pts.len() as f64, sum.1 / pts.len() as f64);
                    terrain
                        .position(center, anchor)
                        .map(|p| p.as_vec3() + Vec3::Y * 1.25)
                }
                _ => None,
            })
            .unwrap_or(terrain.position(next, anchor)?.as_vec3() + Vec3::Y * 1.3)
    } else {
        let aim = first.get(2).copied().unwrap_or(next);
        terrain.position(aim, anchor)?.as_vec3() + Vec3::Y * 1.4
    };
    (eye.distance(target) > 0.1)
        .then(|| Transform::from_translation(eye).looking_at(target, Vec3::Y))
}
fn preview_point(state: &State, id: EntityId, p: Point2) -> Point2 {
    state
        .detail_preview_world
        .filter(|(target, delta)| *target == id && delta.finite())
        .map_or(p, |(_, delta)| p.offset(delta.x, delta.y))
}
fn preview_footprint(
    state: &State,
    id: EntityId,
    points: &[Point2],
    anchor: Point2,
    terrain: &TerrainFrame,
) -> Option<DrapedFootprint> {
    let points = points
        .iter()
        .map(|p| preview_point(state, id, *p))
        .collect::<Vec<_>>();
    DrapedFootprint::from_polygon(&points, anchor, terrain)
}
fn plant_lod(
    policy: ProjectLodPolicy,
    model: Option<ProjectPlantModel>,
    plant: &DetailedPlant,
    age: f32,
    pos: Vec3,
    eye: Vec3,
    prior: Option<u8>,
) -> u8 {
    let (h, c) = dimensions(plant, age);
    model.map_or(0, |m| {
        m.effective_lod(policy.choose(pos.distance(eye), h.max(c), prior))
    })
}
fn rendered_transform(
    tree: &DetailTree,
    state: &State,
    terrain: &TerrainFrame,
    anchor: Point2,
) -> Transform {
    let mut transform = tree_transform(tree, state.detail_age);
    let point = preview_point(state, tree.id, tree.plant.position);
    if let Some(at) = terrain.position(point, anchor) {
        transform.translation += at.as_vec3() - tree.pos;
    } else {
        transform.scale = Vec3::ZERO;
    }
    transform
}
fn outline_mesh(points: &[Vec3], width: f32) -> Mesh {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let side = Vec3::Y.cross(b - a).normalize_or_zero() * width * 0.5;
        let v = [a - side, b - side, b + side, a + side];
        let k = positions.len() as u32;
        positions.extend(v.map(|p| p.to_array()));
        normals.extend([[0., 1., 0.]; 4]);
        uvs.extend([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
        indices.extend([k, k + 2, k + 1, k, k + 3, k + 2]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}
fn spawn_canonical_marker(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    material: Handle<StandardMaterial>,
    segments: &[[DVec3; 2]],
    lift: f64,
) {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for [a, b] in segments {
        let a = a.as_vec3() + Vec3::Y * lift as f32;
        let b = b.as_vec3() + Vec3::Y * lift as f32;
        let side = Vec3::Y.cross(b - a).normalize_or_zero() * 0.025;
        if side.length_squared() <= 1e-12 {
            continue;
        }
        let k = positions.len() as u32;
        positions.extend([a - side, b - side, b + side, a + side].map(|p| p.to_array()));
        normals.extend([[0., 1., 0.]; 4]);
        uvs.extend([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
        indices.extend([k, k + 2, k + 1, k, k + 3, k + 2]);
    }
    if indices.is_empty() {
        return;
    }
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices));
    commands.spawn((
        Name::new("Canonical selection boundary"),
        DetailMesh,
        DetailMarker,
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(material),
        Transform::IDENTITY,
        RenderLayers::layer(LAYER),
    ));
}
fn spawn_marker(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    material: Handle<StandardMaterial>,
    object: &DetailObject,
    anchor: Point2,
    state: &State,
    terrain: &TerrainFrame,
) -> bool {
    let (points, width): (Vec<Vec3>, f32) = match object {
        DetailObject::Plant(id, p) => {
            let at = preview_point(state, *id, p.position);
            let (_, c) = dimensions(p, state.detail_age);
            let r = (f64::from(c) * 0.5 + 0.12).max(0.2);
            let points = (0..48)
                .map(|i| {
                    let a = i as f64 * std::f64::consts::TAU / 48.;
                    terrain
                        .position(at.offset(a.cos() * r, a.sin() * r), anchor)
                        .map(|p| p.as_vec3() + Vec3::Y * 0.04)
                })
                .collect::<Option<Vec<_>>>();
            let Some(points) = points else {
                return false;
            };
            (points, 0.065)
        }
        DetailObject::Asset(id, asset) => {
            let position = preview_point(state, *id, asset.position);
            let corners = asset.corners(position);
            let Some(foot) = DrapedFootprint::from_polygon(&corners, anchor, terrain) else {
                return false;
            };
            (
                foot.sides
                    .iter()
                    .map(|s| s[0].as_vec3() + Vec3::Y * 0.06)
                    .collect(),
                0.05,
            )
        }
        DetailObject::Concept(id, object) => match object {
            ConceptObject::Surface { points, .. } => {
                let Some(foot) = preview_footprint(state, *id, points, anchor, terrain) else {
                    return false;
                };
                (
                    foot.sides
                        .iter()
                        .map(|s| s[0].as_vec3() + Vec3::Y * 0.06)
                        .collect(),
                    0.05,
                )
            }
            ConceptObject::Symbol {
                position, diameter, ..
            } => {
                let at = preview_point(state, *id, *position);
                let r = diameter * 0.5 + 0.1;
                let Some(points) = (0..48)
                    .map(|i| {
                        let a = i as f64 * std::f64::consts::TAU / 48.;
                        terrain
                            .position(at.offset(a.cos() * r, a.sin() * r), anchor)
                            .map(|p| p.as_vec3() + Vec3::Y * 0.04)
                    })
                    .collect::<Option<Vec<_>>>()
                else {
                    return false;
                };
                (points, 0.05)
            }
        },
        DetailObject::Cover(_, _, points) => {
            let Some(foot) = DrapedFootprint::from_polygon(points, anchor, terrain) else {
                return false;
            };
            (
                foot.sides
                    .iter()
                    .map(|s| s[0].as_vec3() + Vec3::Y * 0.06)
                    .collect(),
                0.06,
            )
        }
        DetailObject::Paving(id, p, points) => {
            let Some(foot) = preview_footprint(state, *id, points, anchor, terrain) else {
                return false;
            };
            (
                foot.sides
                    .iter()
                    .map(|s| s[0].as_vec3() + Vec3::Y * (paving_height(p) as f32 + 0.012))
                    .collect(),
                0.05,
            )
        }
    };
    if points.len() < 3 {
        return false;
    }
    commands.spawn((
        Name::new("Detail selection outline"),
        DetailMesh,
        DetailMarker,
        Mesh3d(meshes.add(outline_mesh(&points, width))),
        MeshMaterial3d(material),
        Transform::IDENTITY,
        RenderLayers::layer(LAYER),
        bevy::light::NotShadowCaster,
    ));
    true
}
pub(super) fn resize_native(
    e: Res<Editor>,
    state: Res<State>,
    window: Option<Single<&Window, With<bevy::window::PrimaryWindow>>>,
    image: Res<DetailImage>,
    mut images: ResMut<Assets<Image>>,
    mut projection: Single<&mut Projection, With<DetailCamera>>,
) {
    if !e.native || !state.scene_visible(e.doc.active) {
        return;
    }
    // Native offscreen QA uses the very same 1280×800 logical canvas
    // as visual_ui::draw; no desktop Window is required. Legacy demos
    // still return above because e.native is false.
    let (window_size, window_scale) = window.map_or((Vec2::new(1280., 800.), 1.), |w| {
        (Vec2::new(w.width(), w.height()), w.scale_factor())
    });
    let layout = super::visual::Layout::with_inspector(window_size, state.inspector_collapsed);
    let rect = super::visual::scene_rect(&state, layout.canvas.size());
    let size = rect.size();
    let scale = window_scale
        .min(1.5)
        .min(1600. / size.x)
        .min(1080. / size.y)
        .max(0.1);
    let width = (size.x * scale).round().max(1.) as u32;
    let height = (size.y * scale).round().max(1.) as u32;
    if images
        .get(&image.0)
        .is_some_and(|asset| asset.size() != UVec2::new(width, height))
        && let Some(mut asset) = images.get_mut(&image.0)
    {
        asset.resize(bevy::render::render_resource::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        });
    }
    let aspect = width as f32 / height as f32;
    if matches!(&**projection,Projection::Perspective(p) if (p.aspect_ratio-aspect).abs()>1e-5)
        && let Projection::Perspective(p) = &mut **projection
    {
        p.aspect_ratio = aspect;
    }
}
fn living_lighting_preview(project: &Project, space: Space, state: &State) -> bool {
    project.living_view().is_some()
        && space == Space::Detail
        && state.detail_author.mode == super::visual::detail_author::Discipline::Lighting
        && state.living_view() == LivingView::Scene
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update(
    mut commands: Commands,
    e: Res<Editor>,
    state: Res<State>,
    mut projection: ResMut<DetailProjection>,
    mut environment: ResMut<Environment>,
    lod_policy: Res<ProjectLodPolicy>,
    mut cache: Local<DetailCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    image: Res<DetailImage>,
    mut camera: Single<
        (&mut Camera, &mut Transform, &mut Projection),
        (With<DetailCamera>, Without<DetailMesh>),
    >,
    old: Query<Entity, With<DetailMesh>>,
    composition_meshes: Query<Entity, With<composition_preview::PreviewMesh>>,
    markers: Query<Entity, With<DetailMarker>>,
    mut transforms: Query<
        (
            Option<&mut DetailTree>,
            Option<&DetailPaving>,
            Option<&mut CoverChunk>,
            Option<&AssetPart>,
            &mut Transform,
            &mut Mesh3d,
            &mut Visibility,
        ),
        (With<DetailMesh>, Without<DetailCamera>),
    >,
) {
    let active = state.scene_visible(e.doc.active);
    if *environment != state.detail_environment {
        *environment = state.detail_environment;
    }
    if camera.0.is_active != active {
        camera.0.is_active = active;
    }
    if !active {
        cache
            .concept_library
            .set_lighting_preview(false, &mut materials);
        if cache.composition_preview.changed(None, false) {
            cache.composition_preview.select(None, None);
            for entity in &composition_meshes {
                commands.entity(entity).despawn();
            }
            composition_preview::set_hidden(&mut commands, default());
        }
        projection.active = false;
        projection.composition_preview = None;
        projection.detail_request = None;
        projection.detail_preview = None;
        projection.detail_hits = default();
        projection.detail_replaced_owners = default();
        projection.detail_hidden_faces = default();
        projection.detail_ready_revision = None;
        projection.detail_render_note = None;
        cache.active = false;
        return;
    }
    let entering = !cache.active;
    let primary = state.scene_primary;
    let want_top = primary && !state.detail_3d;
    let was_top = matches!(&*camera.2, Projection::Orthographic(_));
    let aspect = images
        .get(&image.0)
        .map(|a| a.size())
        .filter(|s| s.x > 0 && s.y > 0)
        .map_or(ASPECT, |s| s.x as f32 / s.y as f32);
    let detail_candidate = hardscape_render::candidate(&e, &state);
    let detail_request = detail_candidate.as_ref().map(|(serial, _)| *serial);
    let project = hardscape_render::scene_project(&e, detail_candidate.as_ref());
    cache.concept_library.set_lighting_preview(
        living_lighting_preview(project, e.doc.active, &state),
        &mut materials,
    );
    let requested_mode = if e.doc.active == Space::Detail {
        state.terrain_view()
    } else {
        TerrainView::Proposed
    };
    let baseline = hardscape_render::baseline(project);
    let terrain_view = if requested_mode != TerrainView::Proposed && baseline.is_none() {
        TerrainView::Proposed
    } else {
        requested_mode
    };
    let compare_only = terrain_view != TerrainView::Proposed;
    let detail_changed =
        cache.detail_request != detail_request || cache.terrain_view != terrain_view;
    let document_changed = cache.load_epoch != e.load_epoch;
    let concept = e.doc.active == Space::Concept || (primary && e.doc.active == Space::Vision);
    let asset_id = |selected: Option<EntityId>| {
        selected.map(|id| {
            project
                .asset_detail_for_concept(id)
                .map_or(id, |(actual, _)| actual)
        })
    };
    // Keep Concept source selection/focus IDs in the cache; the actual
    // linked descendants are matched only for camera extent and outlines.
    // Retain the existing single-instance MAF remap in Detail.
    let (selected, focus_id) = if concept {
        (state.scene_choice_record(e.doc.active), state.detail_focus)
    } else {
        (
            asset_id(state.scene_choice_record(e.doc.active)),
            asset_id(state.detail_focus),
        )
    };
    let concept_changed = cache.concept != concept;
    let data_changed = detail_changed
        || !cache.valid
        || cache.revision != Some(e.doc.model.revision())
        || cache.load_epoch != e.load_epoch
        || cache.primary != primary
        || concept_changed;
    let canonical_changed = (detail_changed
        || !cache.valid
        || cache.revision != Some(e.doc.model.revision())
        || cache.load_epoch != e.load_epoch)
        && (project.geometry_v2_view().is_some() || cache.canonical.active);
    let previous_datum = cache.terrain.datum;
    let mut canonical_built = false;
    let mut terrain_changed = false;
    let mut paths_changed = false;
    let mut objects_changed = false;
    let mut boundary_changed = false;
    let mut source_changed = false;
    let mut sources_prepared = false;
    if data_changed {
        // In the native primary workspace stage is a tool/selection context,
        // never a visibility filter for unfinished authored objects.
        let next = if compare_only {
            Vec::new()
        } else {
            objects(project, concept || primary)
        };
        let source_key = source_refs::signature(project);
        source_changed = document_changed || source_key != cache.source_signature;
        if source_changed {
            cache.source_signature = source_key;
        }
        cache.primary = primary;
        cache.concept = concept;
        objects_changed = next != cache.objects;
        if objects_changed {
            cache.objects = next;
        }
        let boundary = project
            .site()
            .and_then(|site| project.get(site.boundary))
            .and_then(|entity| match &entity.shape {
                Shape::Polygon { vertices } => Some(vertices.clone()),
                _ => None,
            });
        boundary_changed = boundary != cache.site_boundary;
        if boundary_changed {
            cache.site_boundary = boundary;
        }
        let terrain_source = if terrain_view == TerrainView::Existing {
            baseline
        } else {
            project.site().map(|site| &site.terrain)
        };
        let baseline_datum = baseline
            .and_then(|t| t.samples.first())
            .map(|s| s.elevation);
        if cache.terrain_source.as_ref() != terrain_source
            || baseline_datum.is_some_and(|z| z != cache.terrain.datum)
        {
            let frame = match terrain_source {
                Some(source) => match source.build() {
                    Ok(tin) => {
                        let mut frame = TerrainFrame::from_tin(Arc::new(tin));
                        if let Some(z) = baseline
                            .and_then(|t| t.samples.first())
                            .map(|s| s.elevation)
                        {
                            frame.datum = z;
                        }
                        frame
                    }
                    Err(err) => {
                        // A validated project normally cannot reach this path.
                        // Refuse the 3D view rather than replacing failed survey
                        // heights with an invented flat surface.
                        warn!("Project terrain invalid: {err}; 3D view disabled");
                        camera.0.is_active = false;
                        projection.active = false;
                        cache.valid = false;
                        return;
                    }
                },
                None => TerrainFrame::default(),
            };
            cache.terrain = frame;
            cache.terrain_mesh = None;
            cache.terrain_source = terrain_source.cloned();
            terrain_changed = true;
        }
        let paths = if compare_only {
            Vec::new()
        } else {
            project.all_path_designs()
        };
        paths_changed = paths != cache.paths;
        if paths_changed {
            cache.paths = paths;
        }
    }
    let focus_changed = (entering && !primary)
        || !cache.valid
        || (terrain_changed && (!detail_changed || document_changed))
        || (!primary && paths_changed && cache.objects.is_empty())
        || (cache.focus_id != focus_id && (!primary || !concept_changed))
        || cache.focus_epoch != state.detail_focus_epoch
        || (primary && document_changed);
    if !focus_changed && terrain_changed {
        let adjust = (previous_datum - cache.terrain.datum) as f32;
        camera.1.translation.y += adjust;
        cache.focus.y += adjust;
    }
    let old_anchor = cache.anchor;
    let selected_changed = cache.selected != selected || concept_changed;
    let preview_changed = cache.preview != state.detail_preview_world;
    let age_changed = (cache.age - state.detail_age).abs() > 1e-6;
    if focus_changed {
        // A surveyed site's stable f64 datum is independent of camera focus.
        // Revisiting or changing a view no longer recreates hundreds of plant
        // entities and complete field batches merely to reframe the same data.
        let anchor = baseline
            .and_then(|t| t.samples.first().map(|s| s.at))
            .or_else(|| {
                cache
                    .terrain
                    .tin
                    .as_ref()
                    .and_then(|t| t.samples.first().map(|s| s.at))
                    .or_else(|| {
                        cache
                            .objects
                            .iter()
                            .find(|o| o.matches_selection(focus_id, concept))
                            .or_else(|| cache.objects.first())
                            .and_then(|o| o.points().first().copied())
                    })
                    .or_else(|| {
                        cache
                            .paths
                            .first()
                            .and_then(|(_, p)| p.axis.first().copied())
                    })
            })
            .unwrap_or(project.frame().origin);
        if canonical_changed || terrain_changed || anchor != cache.anchor {
            cache.canonical = if compare_only {
                default()
            } else {
                Arc::new(canonical::Frame::from_project(
                    project,
                    anchor,
                    &cache.terrain,
                ))
            };
            canonical_built = true;
        }
        if source_changed || terrain_changed || anchor != cache.anchor || !cache.valid {
            cache.source_refs = if compare_only {
                default()
            } else {
                Arc::new(source_refs::prepare(project, anchor, &cache.terrain))
            };
            sources_prepared = true;
        }
        let (focus, radius) = scene_extents(
            &cache.canonical,
            &cache.source_refs,
            &cache.objects,
            &cache.paths,
            focus_id,
            concept,
            anchor,
            &cache.terrain,
        );
        cache.anchor = anchor;
        cache.focus = focus;
        cache.radius = radius;
        cache.focus_id = focus_id;
        cache.focus_epoch = state.detail_focus_epoch;
    }
    if canonical_changed && !canonical_built {
        cache.canonical = if compare_only {
            default()
        } else {
            Arc::new(canonical::Frame::from_project(
                project,
                cache.anchor,
                &cache.terrain,
            ))
        };
    }
    if data_changed || canonical_changed {
        cache.composition_domains =
            Arc::new(composition_preview::domains(project, &cache.canonical));
        cache.composition_generated = composition_preview::generated(project);
    }
    if (source_changed || terrain_changed || detail_changed) && !sources_prepared {
        cache.source_refs = if compare_only {
            default()
        } else {
            Arc::new(source_refs::prepare(project, cache.anchor, &cache.terrain))
        };
    }
    if primary && (data_changed || focus_changed || cache.auto_top.is_none()) {
        let (center, extent) = scene_extents(
            &cache.canonical,
            &cache.source_refs,
            &cache.objects,
            &cache.paths,
            None,
            concept,
            cache.anchor,
            &cache.terrain,
        );
        // Full scene bounds for clip planes, independent of selected object.
        cache.top_scene_y = (center.y - extent, center.y + extent);
    }
    // Mapping a linked selection across stage changes is not an implicit reframe.
    if primary && concept_changed {
        cache.focus_id = focus_id;
    }
    let top_override = state.top_view.filter(|top| top.valid());
    let top_fit = primary && cache.top_fit_epoch != state.top_fit_epoch;
    cache.top_fit_epoch = state.top_fit_epoch;
    if document_changed {
        cache.saved_perspective = None;
        cache.perspective_key = None;
        cache.auto_top = None;
    }
    if primary
        && (cache.auto_top.is_none()
            || focus_changed
            || top_fit
            || (cache.top_override && top_override.is_none()))
    {
        // Explicit top Fit always frames current document geometry. It never
        // changes the independent perspective focus or stored navigation pose.
        let (fit_center, fit_radius) = if top_fit {
            scene_extents(
                &cache.canonical,
                &cache.source_refs,
                &cache.objects,
                &cache.paths,
                None,
                concept,
                cache.anchor,
                &cache.terrain,
            )
        } else {
            (cache.focus, cache.radius)
        };
        let mut center = cache
            .anchor
            .offset(f64::from(fit_center.x), -f64::from(fit_center.z));
        let mut height = 2.2 * fit_radius;
        if (focus_id.is_none() || top_fit)
            && let Some(boundary) = cache.site_boundary.as_ref().filter(|v| !v.is_empty())
        {
            let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
            for pt in boundary {
                let p = local64(*pt, cache.anchor);
                lo = lo.min(p);
                hi = hi.max(p);
            }
            if lo.is_finite() && hi.is_finite() {
                let scene = fit_center.as_dvec3();
                let radius = f64::from(fit_radius);
                lo = lo.min(scene - DVec3::splat(radius));
                hi = hi.max(scene + DVec3::splat(radius));
                let mid = (lo + hi) * 0.5;
                center = cache.anchor.offset(mid.x, -mid.z);
                height = height.max(
                    ((hi.z - lo.z).max((hi.x - lo.x) / f64::from(aspect.max(0.05))) * 1.12) as f32,
                );
            }
        }
        if aspect < 1. {
            height = height.max(2.2 * fit_radius / aspect.max(0.05));
        }
        cache.auto_top = Some(TopView {
            center,
            height_m: height.clamp(MIN_TOP_HEIGHT_M, MAX_TOP_HEIGHT_M),
        });
    }
    cache.top_override = top_override.is_some();
    let top = want_top.then(|| top_override.or(cache.auto_top)).flatten();
    let perspective_key = PerspectiveKey::new(&state);
    if let Some(top) = top {
        if let Projection::Perspective(p) = &*camera.2 {
            cache.saved_projection = Some(p.clone());
        }
        let (low, high) = cache.top_scene_y;
        let y = high + 10.;
        let far = (y - low + 10.).max(20.);
        let local = local64(top.center, cache.anchor);
        let pose = Transform::from_xyz(local.x as f32, y, local.z as f32)
            .looking_to(Vec3::NEG_Y, Vec3::NEG_Z);
        if *camera.1 != pose {
            *camera.1 = pose;
        }
        let set = match &*camera.2 {
            Projection::Orthographic(p) => {
                !matches!(p.scaling_mode,ScalingMode::FixedVertical{viewport_height} if (viewport_height-top.height_m).abs()<1e-5)
                    || (p.far - far).abs() > 1e-4
                    || (p.near - 0.1).abs() > 1e-5
            }
            _ => true,
        };
        if set {
            *camera.2 = Projection::Orthographic(OrthographicProjection {
                near: 0.1,
                far,
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: top.height_m,
                },
                ..OrthographicProjection::default_3d()
            });
        }
    } else {
        if was_top {
            let mut p = cache.saved_projection.take().unwrap_or_default();
            p.aspect_ratio = aspect;
            *camera.2 = Projection::Perspective(p);
        }
        let unchanged_controls = cache.perspective_key.as_ref().is_some_and(|k| {
            k.navigation == perspective_key.navigation
                && k.orbit == perspective_key.orbit
                && k.distance == perspective_key.distance
                && k.preset == perspective_key.preset
        });
        let restore = primary
            && was_top
            && !document_changed
            && unchanged_controls
            && cache.saved_perspective.is_some();
        if restore {
            *camera.1 = cache
                .saved_perspective
                .unwrap()
                .rebase(cache.anchor, cache.terrain.datum);
        } else if focus_changed
            || if primary {
                cache.perspective_key.as_ref() != Some(&perspective_key) || was_top
            } else {
                state.is_changed()
            }
        {
            let yaw = state.detail_orbit.x;
            let pitch = state.detail_orbit.y.clamp(0.08, 1.48);
            let fit = if state.detail_focus.is_some() {
                2.7
            } else {
                1.94
            };
            let distance = (cache.radius * fit * state.detail_distance.clamp(0.3, 4.)).max(0.6);
            let offset = Vec3::new(
                yaw.cos() * pitch.cos(),
                pitch.sin(),
                yaw.sin() * pitch.cos(),
            ) * distance;
            let orbit =
                Transform::from_translation(cache.focus + offset).looking_at(cache.focus, Vec3::Y);
            *camera.1 = if let Some(free) = state
                .navigation
                .transform(cache.anchor, cache.terrain.datum)
            {
                free
            } else if state.detail_camera_preset != 0 {
                eye_camera(
                    state.detail_camera_preset,
                    &cache.paths,
                    &cache.objects,
                    &cache.terrain,
                    cache.anchor,
                )
                .unwrap_or(orbit)
            } else {
                orbit
            };
        }
        if primary {
            cache.perspective_key = Some(perspective_key);
            cache.saved_perspective = Some(SavedPerspective {
                transform: *camera.1,
                anchor: cache.anchor,
                datum: cache.terrain.datum,
            });
        }
    }
    let rebuild = detail_changed
        || !cache.valid
        || old_anchor != cache.anchor
        || objects_changed
        || terrain_changed
        || paths_changed
        || canonical_changed
        || source_changed
        || boundary_changed;
    let anchor = cache.anchor;
    // Orthographic zoom should alter scene LOD even when actual camera
    // altitude is fixed above all terrain. Use projected scale as virtual eye.
    let eye = if let Some(top) = top {
        let pos = local64(top.center, cache.anchor).as_vec3();
        Vec3::new(
            pos.x,
            cache
                .terrain
                .elevation(top.center)
                .unwrap_or(f64::from(cache.focus.y)) as f32
                + top.height_m,
            pos.z,
        )
    } else {
        camera.1.translation
    };
    let terrain = cache.terrain.clone();
    if rebuild {
        for entity in &old {
            commands.entity(entity).despawn();
        }
        cache.valid = true;
        cache.omitted = 0;
        Arc::make_mut(&mut cache.plant_bounds).clear();
        Arc::make_mut(&mut cache.paving_bounds).clear();
        Arc::make_mut(&mut cache.cover_bounds).clear();
        Arc::make_mut(&mut cache.asset_bounds).clear();
        Arc::make_mut(&mut cache.concept_bounds).clear();
        // Clone authored descriptors once per document edit; no procedural
        // SiteSnapshot evaluation or unmanaged scatter in the project renderer.
        let mut zone_budget = composition_preview::zone_budget();
        for object in cache.objects.clone() {
            match object {
                DetailObject::Plant(id, plant) => {
                    if project.plant_spec(id).is_some() {
                        continue;
                    }
                    let Some(pos) = terrain
                        .position(plant.position, anchor)
                        .map(|p| p.as_vec3())
                    else {
                        cache.omitted += 1;
                        continue;
                    };
                    let model = ProjectPlantModel::from_key(&plant.model_key);
                    let lod =
                        plant_lod(*lod_policy, model, &plant, state.detail_age, pos, eye, None);
                    let asset =
                        cache
                            .library
                            .asset(model, lod, &mut meshes, &mut materials, &mut images);
                    if let Some(bounds) = asset.pick {
                        Arc::make_mut(&mut cache.plant_bounds).insert(id, bounds);
                    }
                    for (slot, (mesh, material, part)) in asset.parts.iter().enumerate() {
                        let tree = DetailTree {
                            id,
                            pos,
                            plant: plant.clone(),
                            base: asset.base,
                            height: asset.height,
                            crown: asset.crown,
                            model,
                            lod,
                            slot,
                        };
                        let transform = rendered_transform(&tree, &state, &terrain, anchor);
                        let mut entity = commands.spawn((
                            Name::new(if model.is_some() {
                                format!("Project plant {} / {}", id, plant.model_key)
                            } else {
                                format!("Unresolved project plant {id}")
                            }),
                            DetailMesh,
                            tree,
                            Mesh3d(mesh.clone()),
                            MeshMaterial3d(material.clone()),
                            transform,
                            RenderLayers::layer(LAYER),
                        ));
                        if let Some(part) = part {
                            entity.insert((*part, Visibility::Hidden));
                        }
                    }
                }
                DetailObject::Asset(id, asset) => {
                    if asset.base(asset.position, anchor, &terrain).is_none() {
                        cache.omitted += 1;
                        continue;
                    }
                    let preview = preview_point(&state, id, asset.position);
                    if let Some(base) = asset.base(preview, anchor, &terrain) {
                        Arc::make_mut(&mut cache.asset_bounds).insert(id, (asset.clone(), base));
                    }
                    // P4 pinned resources have their own exact mesh lifecycle;
                    // never fall through to a generic model when unavailable.
                    if asset.pinned {
                        continue;
                    }
                    cache.asset_library.spawn(
                        &mut commands,
                        &mut meshes,
                        &mut materials,
                        id,
                        &asset,
                        preview,
                        anchor,
                        &terrain,
                    );
                }
                DetailObject::Concept(id, mut object) => {
                    if let (ConceptObject::Surface { tint, .. }, Some(region)) =
                        (&mut object, cache.canonical.region(id))
                    {
                        if composition_preview::is_domain(
                            &cache.canonical,
                            &cache.composition_domains,
                            id,
                        ) {
                            // Source data retained; don't put a full coincident
                            // fill below generated zones at the same height.
                            continue;
                        }
                        *tint = composition_preview::tint(project, region, *tint);
                        if cache.composition_generated.contains(&id) {
                            match composition_preview::prepare_zone(region, &mut zone_budget) {
                                Ok((mesh, footprint)) => {
                                    cache.concept_library.spawn_surface_mesh(
                                        &mut commands,
                                        &mut meshes,
                                        &mut materials,
                                        id,
                                        *tint,
                                        mesh,
                                        false,
                                        0,
                                    );
                                    Arc::make_mut(&mut cache.concept_bounds)
                                        .insert(id, ConceptBounds::CanonicalSurface(footprint));
                                }
                                Err(issue) => {
                                    warn!("Native composition zone omitted: {issue}");
                                    cache.omitted += 1;
                                }
                            }
                            continue;
                        }
                    }
                    let bounds = match (&object, cache.canonical.region(id)) {
                        (ConceptObject::Surface { .. }, Some(region)) => {
                            region.footprint.clone().map(ConceptBounds::Surface)
                        }
                        _ => object.bounds(anchor, &terrain),
                    };
                    let Some(bounds) = bounds else {
                        cache.omitted += 1;
                        continue;
                    };
                    let depth_bias = cache.canonical.region(id).map_or(0, |region| {
                        concept_render::authored_depth_bias(region.expected_m2)
                    });
                    if cache.concept_library.spawn(
                        &mut commands,
                        &mut meshes,
                        &mut materials,
                        id,
                        &object,
                        &bounds,
                        depth_bias,
                    ) {
                        Arc::make_mut(&mut cache.concept_bounds).insert(id, bounds);
                    } else {
                        cache.omitted += 1;
                    }
                }
                DetailObject::Cover(id, cover, points) => {
                    if cover.visible && cover.density > 0. {
                        Arc::make_mut(&mut cache.cover_bounds).insert(id, points);
                    }
                }
                DetailObject::Paving(id, paving, points) => {
                    let footprint = match cache.canonical.region(id) {
                        Some(region) => region.footprint.clone(),
                        None => DrapedFootprint::from_polygon(&points, anchor, &terrain),
                    };
                    let Some(footprint) = footprint else {
                        cache.omitted += 1;
                        continue;
                    };
                    let preview = if cache.canonical.region(id).is_some() {
                        Some(footprint.clone())
                    } else {
                        preview_footprint(&state, id, &points, anchor, &terrain)
                    };
                    let material_override = cache
                        .canonical
                        .region(id)
                        .filter(|r| {
                            !matches!(
                                &r.material,
                                project::geometry_v2::MaterialRef::LegacyUnknown
                            )
                        })
                        .map(|r| canonical_material_key(project, &r.material));
                    Arc::make_mut(&mut cache.paving_bounds).insert(id, footprint);
                    if let Some(footprint) = preview {
                        spawn_paving(
                            &mut commands,
                            &mut meshes,
                            &mut images,
                            &mut materials,
                            &mut cache.surface_library,
                            &paving,
                            &footprint,
                            id,
                            material_override.as_deref(),
                        );
                    }
                }
            }
        }
        // Domain outlines include site-boundary-only sources (not a
        // Concept surface record) and use actual TIN-draped ring segments.
        let domain_ids = cache.composition_domains.clone();
        for &id in domain_ids.iter() {
            if let Some(mesh) = cache
                .canonical
                .region(id)
                .and_then(composition_preview::domain_mesh)
            {
                composition_preview::spawn_domain(
                    &mut commands,
                    &mut meshes,
                    &mut materials,
                    &mut cache.composition_domain_material,
                    id,
                    mesh,
                    false,
                );
            }
        }
        if cache.ground.is_none() {
            let (material, ground) = crate::grove::ground_assets(&mut images);
            cache.ground = Some((materials.add(material), ground));
        }
        let (ground_material, ground_season) =
            cache.ground.as_ref().expect("project ground").clone();
        if terrain.tin.is_some() {
            if cache
                .terrain_mesh
                .as_ref()
                .is_none_or(|(a, _)| *a != anchor)
            {
                cache.terrain_mesh = terrain.mesh(anchor).map(|mesh| (anchor, meshes.add(mesh)));
            }
            if let Some((_, mesh)) = &cache.terrain_mesh {
                commands.spawn((
                    Name::new("Project authoritative terrain TIN"),
                    DetailMesh,
                    ground_season.clone(),
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(ground_material.clone()),
                    Transform::IDENTITY,
                    RenderLayers::layer(LAYER),
                ));
            } else {
                warn!("Unable to render authoritative terrain mesh; no flat replacement");
            }
        } else {
            let (center, radius) = scene_extents(
                &cache.canonical,
                &cache.source_refs,
                &cache.objects,
                &cache.paths,
                None,
                concept,
                anchor,
                &terrain,
            );
            let size = (radius * 8.).clamp(130., 2000.);
            commands.spawn((
                Name::new("No survey / horizontal reference datum"),
                DetailMesh,
                ground_season,
                Mesh3d(meshes.add(ProjectGround::mesh(size))),
                MeshMaterial3d(ground_material),
                Transform::from_xyz(center.x, -0.012, center.z),
                RenderLayers::layer(LAYER),
            ));
        }
        if !cache.paths.is_empty() {
            let path_color = Color::srgb(0.56, 0.55, 0.53);
            let path_material = materials.add(cache.surface_library.material(
                &mut images,
                surface_materials::Style::MineralPath,
                path_color,
                0.91,
            ));
            let mut omitted_paths = 0;
            for (id, path) in &cache.paths {
                if cache.canonical.is_path(*id) {
                    continue;
                }
                let (mesh, clipped) = if project.concept_path(*id).is_some() {
                    terrain.concept_path_mesh(path, anchor)
                } else {
                    (terrain.path_mesh(path, anchor), false)
                };
                if clipped {
                    warn!(
                        "Project path {id}: visual ribbon clipped to surveyed TIN extent; authoritative axis and width unchanged"
                    );
                }
                if let Some(mesh) = mesh {
                    commands.spawn((
                        Name::new(format!("Project draped path {id}")),
                        DetailMesh,
                        DetailPath(*id),
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(path_material.clone()),
                        ProjectWetSurface {
                            dry_color: path_color,
                            dry_roughness: 0.91,
                        },
                        Transform::IDENTITY,
                        RenderLayers::layer(LAYER),
                    ));
                } else {
                    omitted_paths += 1;
                    warn!(
                        "Project path {id}: no valid visual ribbon in actual TIN/datum; document unchanged"
                    );
                }
            }
            cache.omitted += omitted_paths;
        }
        if cache.canonical.active {
            let canonical = cache.canonical.clone();
            let mut family_materials = BTreeMap::new();
            for (index, face) in canonical.faces.iter().enumerate() {
                let Some(mesh) = face.mesh.clone() else {
                    continue;
                };
                let key = canonical_material_key(project, &face.material);
                let color = material_color(&key);
                let handle = family_materials
                    .entry(key.clone())
                    .or_insert_with(|| {
                        materials.add(cache.surface_library.material(
                            &mut images,
                            surface_materials::Style::MineralPath,
                            color,
                            0.91,
                        ))
                    })
                    .clone();
                commands.spawn((
                    Name::new(format!("Canonical material partition face {:?}", face.id)),
                    DetailMesh,
                    DetailCanonicalFace(index),
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(handle),
                    ProjectWetSurface {
                        dry_color: color,
                        dry_roughness: 0.91,
                    },
                    Transform::IDENTITY,
                    RenderLayers::layer(LAYER),
                ));
            }
            for region in canonical.regions.values() {
                // Region areas are independent semantic records, not added to
                // the path partition total. Report unsupported TIN coverage
                // without silently replacing holes or construction geometry.
                let rendered = region
                    .footprint
                    .as_ref()
                    .map_or(0., DrapedFootprint::covered_m2);
                if (region.expected_m2 - rendered).abs() > 1e-4 {
                    warn!(
                        "Canonical region {} {:?}: {:.6} m² authored, {:.6} m² geometrically covered by native TIN",
                        region.owner, region.role, region.expected_m2, rendered
                    );
                }
            }
            cache.omitted += canonical.coverage.omitted_faces;
            if canonical.coverage.missing_m2 > 1e-4 {
                warn!(
                    "Canonical partition coverage: {:.6} m² plan; {:.6} m² rendered; {:.6} m² missing, {:.6} outside TIN, {:.12} GPU sub-resolution ({} triangles), {:.6} unrepresentable ({} omitted, {} clipped); authoritative plan quantities untouched",
                    canonical.coverage.plan_m2,
                    canonical.coverage.rendered_m2,
                    canonical.coverage.missing_m2,
                    canonical.coverage.outside_tin_m2,
                    canonical.coverage.precision_discarded_m2,
                    canonical.coverage.precision_discarded_triangles,
                    canonical.coverage.unrepresentable_m2,
                    canonical.coverage.omitted_faces,
                    canonical.coverage.clipped_faces
                );
            }
        }
        let (reference_segments, reference_omitted) = source_refs::spawn(
            &mut commands,
            &mut meshes,
            &mut materials,
            &cache.source_refs,
        );
        if reference_segments > 0 || reference_omitted > 0 {
            info!(
                "Project metric reference overlays: {reference_segments} draped outline segments, {reference_omitted} incompatible/omitted layers; read-only source XY, no observed source Z"
            );
        }
        let puddles = wet_path::spawn(
            &mut commands,
            &mut meshes,
            &mut materials,
            &cache.paths,
            &terrain,
            anchor,
            &cache.canonical,
        );
        info!(
            "Project rain: {puddles} shallow visual wet spots on draped path; not engineering drainage"
        );
        let (patches, chunks) = {
            let c = &mut *cache;
            ground_cover::spawn(
                &mut commands,
                &mut meshes,
                &mut materials,
                &mut images,
                &mut c.cover_materials,
                &c.objects,
                &c.paths,
                c.site_boundary.as_deref(),
                &terrain,
                anchor,
                eye,
                *lod_policy,
                &c.canonical,
            )
        };
        info!(
            "Project fields: {patches} visual patches, {chunks} active chunk batches; no additional plant records"
        );
        let counts =
            cache
                .objects
                .iter()
                .fold((0, 0, 0), |(plants, resolved, paving), o| match o {
                    DetailObject::Plant(id, _) if project.plant_spec(*id).is_some() => {
                        (plants, resolved, paving)
                    }
                    DetailObject::Plant(_, p) => (
                        plants + 1,
                        resolved + usize::from(model_resolved(p)),
                        paving,
                    ),
                    DetailObject::Paving(..) => (plants, resolved, paving + 1),
                    DetailObject::Cover(..)
                    | DetailObject::Asset(..)
                    | DetailObject::Concept(..) => (plants, resolved, paving),
                });
        let p6_count = cache
            .objects
            .iter()
            .filter(|o| matches!(o,DetailObject::Plant(id,_) if project.plant_spec(*id).is_some()))
            .count();
        if p6_count > 0 {
            info!(
                "Project P6: {p6_count} typed plant records handled by separate exact native living renderer"
            );
        }
        info!(
            "Project 3D: {} detailed plant records ({} modelled, {} unresolved), {} paving records; {} outside terrain/omitted, actual TIN={}, {} draped paths; no demo plants",
            counts.0,
            counts.1,
            counts.0 - counts.1,
            counts.2,
            cache.omitted,
            terrain.tin.is_some(),
            cache.paths.len()
        );
        if cache.omitted > 0 {
            warn!(
                "Project 3D omitted {} objects outside surveyed terrain extent; document is unchanged",
                cache.omitted
            );
        }
    } else if state.is_changed() || lod_policy.is_changed() {
        for (tree, paving, cover, asset, mut transform, mut mesh, mut visibility) in &mut transforms
        {
            if let Some(mut tree) = tree {
                let target = plant_lod(
                    *lod_policy,
                    tree.model,
                    &tree.plant,
                    state.detail_age,
                    tree.pos,
                    eye,
                    Some(tree.lod),
                );
                if target != tree.lod {
                    let asset = cache.library.asset(
                        tree.model,
                        target,
                        &mut meshes,
                        &mut materials,
                        &mut images,
                    );
                    if let Some(part) = asset.parts.get(tree.slot) {
                        *mesh = Mesh3d(part.0.clone());
                        tree.base = asset.base;
                        tree.height = asset.height;
                        tree.crown = asset.crown;
                        tree.lod = target;
                        if let Some(bounds) = asset.pick {
                            Arc::make_mut(&mut cache.plant_bounds).insert(tree.id, bounds);
                        }
                    }
                }
                *transform = rendered_transform(&tree, &state, &terrain, anchor);
            } else if let Some(asset) = asset {
                if preview_changed
                    && (cache.preview.is_some_and(|(id, _)| id == asset.id)
                        || state
                            .detail_preview_world
                            .is_some_and(|(id, _)| id == asset.id))
                {
                    let position = preview_point(&state, asset.id, asset.position());
                    if let Some(next) = asset.transform(position, anchor, &terrain) {
                        *transform = next;
                        *visibility = Visibility::Inherited;
                    } else {
                        *visibility = Visibility::Hidden;
                    }
                }
            } else if let Some(mut cover) = cover {
                let next = cover.target(eye, *lod_policy);
                if next != cover.lod {
                    cover.lod = next;
                    *mesh = Mesh3d(cover.meshes[next as usize].clone());
                }
            } else if let Some(paving) = paving
                && preview_changed
                && (cache.preview.is_some_and(|(id, _)| id == paving.0)
                    || state
                        .detail_preview_world
                        .is_some_and(|(id, _)| id == paving.0))
            {
                // Re-tessellate the translated preview, not just translate a
                // stale slab over a new slope. No document mutation on drag.
                let Some(DetailObject::Paving(_, _, points)) =
                    cache.objects.iter().find(|o| o.id() == paving.0)
                else {
                    continue;
                };
                let footprint = match cache.canonical.region(paving.0) {
                    Some(region) => region.footprint.clone(),
                    None => preview_footprint(&state, paving.0, points, anchor, &terrain),
                };
                if let Some(footprint) = footprint
                    && let Some(next) = footprint.mesh(paving.1, paving.2, paving.3, paving.4)
                {
                    *mesh = Mesh3d(meshes.add(next));
                    *visibility = Visibility::Inherited;
                } else {
                    *visibility = Visibility::Hidden;
                }
            }
        }
    }
    if !rebuild && preview_changed {
        // Picking uses the actual preview pose, not stale authored bounds.
        let bounds = cache
            .objects
            .iter()
            .filter_map(|o| {
                let DetailObject::Asset(id, asset) = o else {
                    return None;
                };
                asset.base(asset.position, anchor, &terrain)?;
                let preview = preview_point(&state, *id, asset.position);
                let base = asset.base(preview, anchor, &terrain)?;
                Some((*id, (asset.clone(), base)))
            })
            .collect();
        cache.asset_bounds = Arc::new(bounds);
    }
    if !rebuild && (selected_changed || preview_changed || age_changed) {
        for entity in &markers {
            commands.entity(entity).despawn();
        }
    }
    if (rebuild || selected_changed || preview_changed || age_changed) && selected.is_some() {
        let material = cache
            .marker_material
            .get_or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color: Color::srgb(1., 0.73, 0.16),
                    unlit: true,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                })
            })
            .clone();
        let mut group = cache
            .objects
            .iter()
            .filter(|o| o.matches_selection(selected, concept))
            .collect::<Vec<_>>();
        group.sort_unstable_by_key(|o| o.id());
        // Normal linked groups get all actual selected outlines. For very
        // large groups use the first renderable outline deterministically,
        // rather than building hundreds of TIN-sampled rings per mouse move.
        let oversized = group.len() > 64;
        if oversized && selected_changed {
            info!(
                "Concept source {selected:?}: {} descendants; using representative selection outline (group focus includes all)",
                group.len()
            );
        }
        if let Some(id) = selected {
            let segments = cache.canonical.selected_path_segments(id, anchor, &terrain);
            if !segments.is_empty() {
                spawn_canonical_marker(
                    &mut commands,
                    &mut meshes,
                    material.clone(),
                    &segments,
                    canonical::PATH_LIFT + 0.012,
                );
            }
        }
        for object in group {
            if let Some(region) = cache.canonical.region(object.id()) {
                if let Some(foot) = &region.footprint {
                    let height = match object {
                        DetailObject::Paving(_, p, _) => paving_height(p) + 0.012,
                        _ => 0.06,
                    };
                    spawn_canonical_marker(
                        &mut commands,
                        &mut meshes,
                        material.clone(),
                        &foot.sides,
                        height,
                    );
                }
                continue;
            }
            let visible = spawn_marker(
                &mut commands,
                &mut meshes,
                material.clone(),
                object,
                anchor,
                &state,
                &terrain,
            );
            if oversized && visible {
                break;
            }
        }
    }
    // A prepared candidate is a session-scoped immutable P2 project.
    // Camera movement is not a key; render workers run only once per actual
    // request/author revision/anchor. Keep unchanged native scene entities.
    let candidate = if primary && e.doc.active == Space::Concept {
        state
            .preview_candidate(e.load_epoch, e.doc.model.revision())
            .filter(|(_, candidate)| candidate.base_revision() == e.doc.model.revision())
    } else {
        None
    };
    let composition_key = candidate
        .as_ref()
        .map(|(request, _)| composition_preview::Key {
            load_epoch: e.load_epoch,
            revision: e.doc.model.revision(),
            request: *request,
            anchor,
        });
    if cache.composition_preview.changed(composition_key, rebuild) {
        let input = candidate.map(|(_, candidate)| composition_preview::Input {
            candidate,
            base: cache.canonical.clone(),
            base_domains: (*cache.composition_domains).clone(),
            base_generated: cache.composition_generated.clone(),
            base_surfaces: cache
                .objects
                .iter()
                .filter_map(|object| match object {
                    DetailObject::Concept(id, object @ ConceptObject::Surface { .. }) => {
                        Some((*id, object.clone()))
                    }
                    _ => None,
                })
                .collect(),
            terrain: terrain.clone(),
            anchor,
        });
        cache.composition_preview.select(composition_key, input);
        if !rebuild {
            for entity in &composition_meshes {
                commands.entity(entity).despawn();
            }
        }
        composition_preview::set_hidden(&mut commands, default());
    }
    if let Some(delta) = cache.composition_preview.poll() {
        let c = &mut *cache;
        let status = delta.spawn(
            &mut commands,
            &mut meshes,
            &mut materials,
            &mut images,
            &mut c.surface_library,
            &mut c.concept_library,
            &mut c.composition_domain_material,
        );
        c.composition_preview.status = Some(status);
    }
    cache.revision = Some(e.doc.model.revision());
    cache.load_epoch = e.load_epoch;
    cache.detail_request = detail_request;
    cache.terrain_view = terrain_view;
    cache.selected = selected;
    cache.active = true;
    cache.preview = state.detail_preview_world;
    cache.age = state.detail_age;
    let (fov, near, far, actual_aspect) = match &*camera.2 {
        Projection::Perspective(p) => (p.fov, p.near, p.far, p.aspect_ratio),
        Projection::Orthographic(p) => {
            (PerspectiveProjection::default().fov, p.near, p.far, aspect)
        }
        _ => {
            projection.active = false;
            return;
        }
    };
    let previous_hits = if detail_changed || rebuild {
        default()
    } else {
        projection.detail_hits.clone()
    };
    *projection = DetailProjection {
        active: true,
        camera: *camera.1,
        fov,
        top,
        aspect: actual_aspect,
        near,
        far,
        anchor,
        terrain,
        canonical: cache.canonical.clone(),
        composition_domains: cache.composition_domains.clone(),
        composition_preview: cache.composition_preview.status.clone(),
        detail_request,
        terrain_view,
        detail_preview: detail_request.map(|request_id| DetailPreviewStatus {
            request_id,
            pending: true,
            visible: false,
            issue: None,
        }),
        detail_hits: previous_hits,
        detail_replaced_owners: if detail_changed || rebuild {
            default()
        } else {
            projection.detail_replaced_owners.clone()
        },
        detail_hidden_faces: if detail_changed || rebuild {
            default()
        } else {
            projection.detail_hidden_faces.clone()
        },
        detail_ready_revision: if detail_changed || rebuild {
            None
        } else {
            projection.detail_ready_revision
        },
        detail_render_note: if requested_mode != terrain_view {
            Some("Нет исходной поверхности для сравнения".into())
        } else {
            None
        },
        living_hits: default(),
        living_status: default(),
        plant_bounds: cache.plant_bounds.clone(),
        paving_bounds: cache.paving_bounds.clone(),
        cover_bounds: cache.cover_bounds.clone(),
        asset_bounds: cache.asset_bounds.clone(),
        concept_bounds: cache.concept_bounds.clone(),
        concept,
        primary,
        season: state.detail_environment.season,
        omitted: cache.omitted,
    };
}

/// Only enabled by the explicit PROJECT_WEATHER_QA Studio demo path. Verify
/// actual mesh entities against the live authoritative document, not a count
/// copied from records. Multiple mesh parts intentionally share one instance ID.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_project_render(
    e: Res<Editor>,
    state: Res<State>,
    projection: Res<DetailProjection>,
    trees: Query<(
        &DetailTree,
        &Transform,
        &Visibility,
        Option<&PlantPart>,
        &Mesh3d,
    )>,
    paving: Query<(&DetailPaving, &Transform, &Mesh3d)>,
    paths: Query<(&DetailPath, &Transform, &Mesh3d)>,
    canonical_faces: Query<(&DetailCanonicalFace, &Transform, &Mesh3d)>,
    covers: Query<(&CoverChunk, &Mesh3d, &Visibility)>,
    ground: Query<(&Transform, &Mesh3d), With<ProjectGround>>,
    asset_parts: Query<(&AssetPart, &Transform, &Mesh3d, &Visibility)>,
    concept_parts: Query<(&concept_render::ConceptPart, &Mesh3d)>,
    meshes: Res<Assets<Mesh>>,
    mut previous: Local<Option<(u64, u32, i32, u8)>>,
    mut verified: Local<bool>,
) {
    if !projection.active {
        *previous = None;
        return;
    }
    let key = (
        e.doc.model.revision(),
        state.detail_age.to_bits(),
        state.detail_environment.season,
        state.detail_environment.weather,
    );
    // Let deferred mesh creation and season material updates settle for a frame.
    if *previous != Some(key) {
        *previous = Some(key);
        *verified = false;
        return;
    }
    if *verified {
        return;
    }
    *verified = true;
    let mut ids = std::collections::BTreeMap::<EntityId, Vec<Option<PlantPart>>>::new();
    let mut visible_leaves = 0;
    let mut visible_snow = 0;
    let mut shared = BTreeMap::new();
    let mut lod_counts = [0usize; 3];
    for (tree, transform, visibility, part, mesh) in &trees {
        let key = (tree.model, tree.lod, tree.slot);
        assert!(
            meshes.get(&mesh.0).is_some_and(|m| m.count_vertices() > 0),
            "empty authored plant mesh part"
        );
        if let Some(previous) = shared.insert(key, mesh.0.id()) {
            assert_eq!(previous, mesh.0.id(), "mesh not shared");
        }
        if tree.slot == 0 {
            lod_counts[usize::from(tree.lod.min(2))] += 1;
        }

        let Some(Artifact::Plant { plant }) = e.doc.model.record(tree.id) else {
            panic!("Unmanaged project tree {}", tree.id)
        };
        assert_eq!(plant, &tree.plant);
        assert!(matches!(
            e.doc.model.record(plant.source_concept),
            Some(Artifact::Symbol { .. })
        ));
        let anchor = projection
            .terrain
            .position(plant.position, projection.anchor)
            .expect("rendered plant outside terrain")
            .as_vec3();
        let placement = transform.translation + transform.rotation * (tree.base * transform.scale);
        assert!(placement.distance(anchor) < 1e-4);
        let (height, crown) = dimensions(plant, state.detail_age);
        assert!((transform.scale.y * tree.height - height).abs() < 1e-4);
        assert!((transform.scale.x * tree.crown - crown).abs() < 1e-4);
        ids.entry(tree.id).or_default().push(part.copied());
        if *visibility != Visibility::Hidden {
            visible_leaves += usize::from(matches!(
                part,
                Some(PlantPart::Leaf(_) | PlantPart::ShrubLeaf(_))
            ));
            visible_snow += usize::from(matches!(part, Some(PlantPart::Snow)));
        }
    }
    let expected = objects(&e.doc.model, e.doc.active == Space::Concept);
    let mut actual_assets = BTreeMap::<EntityId, usize>::new();
    for (part, transform, mesh, visibility) in &asset_parts {
        let Some(DetailObject::Asset(_, expected_asset)) =
            expected.iter().find(|o| o.id() == part.id)
        else {
            panic!("Unmanaged project asset {}", part.id);
        };
        assert_eq!(part.object(), expected_asset);
        assert!(matches!(
            e.doc.model.record(expected_asset.source),
            Some(Artifact::ConceptAsset { .. })
        ));
        let exact = part
            .transform(
                expected_asset.position,
                projection.anchor,
                &projection.terrain,
            )
            .expect("rendered asset outside terrain");
        assert!(transform.translation.distance(exact.translation) < 1e-4);
        assert!(transform.scale.distance(exact.scale) < 1e-4);
        assert!(transform.rotation.dot(exact.rotation).abs() > 1. - 1e-5);
        assert_ne!(*visibility, Visibility::Hidden);
        assert!(meshes.get(&mesh.0).is_some_and(|m| m.count_vertices() > 0));
        *actual_assets.entry(part.id).or_default() += 1;
    }
    for object in &expected {
        if let DetailObject::Asset(id, asset) = object {
            let count = if !asset.pinned
                && asset
                    .base(asset.position, projection.anchor, &projection.terrain)
                    .is_some()
            {
                asset_render::part_count(asset)
            } else {
                0
            };
            assert_eq!(actual_assets.get(id).copied().unwrap_or_default(), count);
        }
    }
    if !actual_assets.is_empty() {
        info!(
            "Actual project asset QA: {} unique MAF records, exact transforms and nonempty mesh parts",
            actual_assets.len()
        );
    }

    // Verify schematic geometry derives from actual source IDs and is present
    // only for unresolved Concept-stage records, never unmanaged demo meshes.
    let mut actual_concept = BTreeMap::<EntityId, std::collections::BTreeSet<u8>>::new();
    for (part, mesh) in &concept_parts {
        let Some(DetailObject::Concept(_, object)) = expected.iter().find(|o| o.id() == part.id)
        else {
            panic!("Unmanaged schematic concept mesh {}", part.id);
        };
        assert!(usize::from(part.slot) < concept_render::part_count(object));
        assert!(actual_concept.entry(part.id).or_default().insert(part.slot));
        assert!(meshes.get(&mesh.0).is_some_and(|m| m.count_vertices() > 0));
    }
    for o in &expected {
        if let DetailObject::Concept(id, object) = o {
            let count = if projection.concept_bounds.contains_key(id) {
                concept_render::part_count(object)
            } else {
                0
            };
            assert_eq!(actual_concept.get(id).map_or(0, |slots| slots.len()), count);
        }
    }
    if !actual_concept.is_empty() {
        info!(
            "Actual project concept QA: {} semantic source IDs rendered as schematic geometry",
            actual_concept.len()
        );
    }

    let plants=expected.iter().filter(|o|matches!(o,DetailObject::Plant(_,p) if projection.terrain.elevation(p.position).is_some())).count();
    assert_eq!(ids.len(), plants);
    for o in &expected {
        if let DetailObject::Plant(id, p) = o {
            if projection.terrain.elevation(p.position).is_none() {
                assert!(!ids.contains_key(id));
                continue;
            }
            let parts = ids.get(id).expect("missing actual plant mesh");
            match ProjectPlantModel::from_key(&p.model_key) {
                Some(ProjectPlantModel::Birch) | Some(ProjectPlantModel::Shrub) => {
                    assert_eq!(
                        parts
                            .iter()
                            .filter(|p| matches!(p, Some(PlantPart::Bark | PlantPart::Wood)))
                            .count(),
                        1
                    );
                    assert_eq!(
                        parts
                            .iter()
                            .filter(|p| **p == Some(PlantPart::Snow))
                            .count(),
                        1
                    );
                    let leaves = parts
                        .iter()
                        .filter_map(|p| match p {
                            Some(PlantPart::Leaf(i) | PlantPart::ShrubLeaf(i)) => Some(*i),
                            _ => None,
                        })
                        .collect::<std::collections::BTreeSet<_>>();
                    assert_eq!(
                        leaves.len() + 2,
                        parts.len(),
                        "duplicate plant geometry parts"
                    );
                    assert!(!leaves.is_empty());
                }
                Some(ProjectPlantModel::Spruce) => {
                    assert_eq!(parts.len(), 2);
                    assert!(parts.contains(&Some(PlantPart::Wood)));
                    assert!(parts.contains(&Some(PlantPart::Needles)));
                }
                Some(ProjectPlantModel::Fern) => assert_eq!(parts, &[Some(PlantPart::Fern)]),
                None => assert_eq!(parts, &[None]),
            }
        }
        if let DetailObject::Paving(id, p, _) = o {
            let count = if projection.paving_bounds.contains_key(id) {
                p.layers.len() + 1
            } else {
                0
            };
            assert_eq!(
                paving.iter().filter(|(part, _, _)| part.0 == *id).count(),
                count
            );
        }
    }
    let mut terrain_triangles = 0usize;
    let mut path_triangles = 0usize;
    if projection.terrain.tin.is_some() {
        let (transform, mesh) = ground
            .single()
            .expect("one actual authoritative terrain renderer");
        assert_eq!(*transform, Transform::IDENTITY);
        let Some(VertexAttributeValues::Float32x3(positions)) = meshes
            .get(&mesh.0)
            .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION))
        else {
            panic!("terrain mesh positions absent")
        };
        let faces = projection
            .terrain
            .faces(projection.anchor)
            .collect::<Vec<_>>();
        assert_eq!(positions.len(), faces.len() * 3);
        terrain_triangles = faces.len();
        for (verts, expected) in positions.as_chunks::<3>().0.iter().zip(faces) {
            for point in verts {
                assert!(
                    expected
                        .iter()
                        .any(|e| e.distance(DVec3::from_array(point.map(f64::from))) < 0.001),
                    "terrain vertex differs from exact f64 TIN"
                );
            }
        }
        for (part, transform, mesh) in &paving {
            assert_eq!(*transform, Transform::IDENTITY);
            let Some(VertexAttributeValues::Float32x3(positions)) = meshes
                .get(&mesh.0)
                .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION))
            else {
                panic!("paving mesh positions absent")
            };
            for point in positions {
                let p = Vec3::from_array(*point);
                let world = projection.anchor.offset(f64::from(p.x), -f64::from(p.z));
                // Clip intersections on the boundary can be a float epsilon
                // outside; exact f64 footprint coverage is separately tested.
                if let Some(base) = projection.terrain.elevation(world) {
                    let offset = f64::from(p.y) - base;
                    assert!(
                        (offset - part.1).abs() < 0.002 || (offset - part.2).abs() < 0.002,
                        "paving not draped on authoritative terrain"
                    );
                }
            }
        }
    }
    // Verify all real native/legacy path meshes, including the unsurveyed
    // flat datum. Legacy surveyed ribbons must retain their full exact area.
    // Native paths may have a surveyed visual intersection at an outer edge.
    let authored_paths = e.doc.model.all_path_designs();
    let mut seen = std::collections::BTreeSet::new();
    for (part, transform, mesh) in &paths {
        assert!(
            !projection.canonical.is_path(part.0),
            "converted path emitted duplicate legacy ribbon"
        );
        assert!(seen.insert(part.0), "duplicate rendered path");
        assert_eq!(*transform, Transform::IDENTITY);
        let (_, authored) = authored_paths
            .iter()
            .find(|(id, _)| *id == part.0)
            .expect("unmanaged path mesh");
        let triangles = if e.doc.model.concept_path(part.0).is_some() {
            terrain::native_path_triangles(authored)
                .expect("canonical unioned native path footprint")
        } else {
            let original =
                terrain::path_ribbon(authored, 0.75).expect("canonical legacy path ribbon");
            original
                .triangles
                .iter()
                .map(|indices| indices.map(|i| original.vertices[i].at))
                .collect()
        };
        let expected = triangles
            .iter()
            .map(|[a, b, c]| ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5)
            .sum::<f64>();
        let Some(VertexAttributeValues::Float32x3(positions)) = meshes
            .get(&mesh.0)
            .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION))
        else {
            panic!("path mesh positions absent")
        };
        let mut area = 0.;
        for tri in positions.as_chunks::<3>().0 {
            let t = tri.map(|p| DVec3::from_array(p.map(f64::from)));
            path_triangles += 1;
            area += ((t[1].x - t[0].x) * (t[2].z - t[0].z) - (t[1].z - t[0].z) * (t[2].x - t[0].x))
                .abs()
                * 0.5;
            for p in [
                (t[0] + t[1] + t[2]) / 3.,
                (t[0] + t[1]) * 0.5,
                (t[1] + t[2]) * 0.5,
                (t[2] + t[0]) * 0.5,
            ] {
                let world = projection.anchor.offset(p.x, -p.z);
                if let Some(h) = projection.terrain.elevation(world) {
                    assert!(
                        (p.y - h - 0.025).abs() < 0.002,
                        "path ribbon intersects terrain at {world:?}"
                    );
                }
            }
        }
        let clipped = projection.terrain.tin.is_some()
            && e.doc.model.concept_path(part.0).is_some()
            && projection
                .terrain
                .concept_path_mesh(authored, projection.anchor)
                .1;
        if clipped {
            assert!(
                area > 0. && area <= expected + 0.0001 * expected.max(1.),
                "invalid clipped path area"
            );
        } else {
            assert!(
                (area - expected).abs() < 0.0001 * expected.max(1.),
                "rendered path footprint has holes"
            );
        }
    }
    for (id, path) in &authored_paths {
        if projection.canonical.is_path(*id) {
            assert!(!seen.contains(id));
            continue;
        }
        let visible = if e.doc.model.concept_path(*id).is_some() {
            projection
                .terrain
                .concept_path_mesh(path, projection.anchor)
                .0
                .is_some()
        } else {
            // Preserve original surveyed QA: a valid legacy path must render.
            true
        };
        assert_eq!(
            seen.contains(id),
            visible,
            "missing authored path mesh {id}"
        );
    }
    let mut seen_faces = BTreeSet::new();
    let mut actual_area = 0.;
    for (part, transform, mesh) in &canonical_faces {
        assert!(seen_faces.insert(part.0), "duplicate canonical face mesh");
        assert_eq!(*transform, Transform::IDENTITY);
        let face = &projection.canonical.faces[part.0];
        let footprint = face
            .footprint
            .as_ref()
            .expect("canonical mesh without footprint");
        let Some(VertexAttributeValues::Float32x3(positions)) = meshes
            .get(&mesh.0)
            .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION))
        else {
            panic!("canonical mesh positions absent")
        };
        assert_eq!(positions.len(), footprint.tops.len() * 3);
        assert!(footprint.covered_m2() <= face.expected_m2 + 1e-7 * face.expected_m2.max(1.));
        let mut area = 0.;
        for tri in positions.as_chunks::<3>().0 {
            let t = tri.map(|p| DVec3::from_array(p.map(f64::from)));
            area += ((t[1].x - t[0].x) * (t[2].z - t[0].z) - (t[1].z - t[0].z) * (t[2].x - t[0].x))
                .abs()
                * 0.5;
            for p in t {
                let world = projection.anchor.offset(p.x, -p.z);
                if let Some(h) = projection.terrain.elevation(world) {
                    assert!(
                        (p.y - h - canonical::PATH_LIFT).abs() < 0.002,
                        "canonical path mesh vertex outside TIN plane"
                    );
                }
            }
        }
        assert!((area - footprint.covered_m2()).abs() < 0.0001 * footprint.covered_m2().max(1.));
        actual_area += area;
        path_triangles += footprint.tops.len();
    }
    if projection.canonical.active {
        let (plan_m2, rendered_m2, missing_m2) = projection.canonical_coverage();
        assert_eq!(
            seen_faces.len(),
            projection
                .canonical
                .faces
                .iter()
                .filter(|f| f.footprint.is_some())
                .count()
        );
        assert!(
            (actual_area - projection.canonical.coverage.rendered_m2).abs()
                < 0.0001 * actual_area.max(1.)
        );
        println!(
            "P2 canonical mesh QA: {} partition faces; {:.6}m² plan; {:.6}m² TIN covered; {:.6}m² uncovered; actual f32 mesh {:.6}m²; no legacy overlap",
            seen_faces.len(),
            plan_m2,
            rendered_m2,
            missing_m2,
            actual_area
        );
    }
    // Deciduous leaf groups are the seasonal parts: evergreen needles are
    // independently visible and never confused with winter leaf loss.
    if state.detail_environment.season == 18 {
        assert_eq!(visible_leaves, 0);
    }
    if state.detail_environment.season == 175 {
        assert_eq!(visible_snow, 0);
    }
    let mut fields = BTreeMap::<EntityId, usize>::new();
    let mut visible_cover = 0;
    let mut cover_lod = [0usize; 3];
    for (chunk, mesh, visibility) in &covers {
        assert!(
            matches!(e.doc.model.record(chunk.field),Some(Artifact::GroundCover{cover}) if cover.visible)
        );
        assert_eq!(mesh.0, chunk.meshes[chunk.lod as usize]);
        assert!(meshes.get(&mesh.0).is_some_and(|m| m.count_vertices() > 0));
        *fields.entry(chunk.field).or_default() += chunk.patches;
        cover_lod[chunk.lod as usize] += 1;
        if *visibility != Visibility::Hidden {
            visible_cover += chunk.patches;
        }
    }
    if state.detail_environment.season == 18 {
        assert_eq!(visible_cover, 0);
    }
    println!(
        "Actual project path mesh QA: {} source path meshes, {path_triangles} exact ribbon triangles; +25mm surveyed/flat datum offsets",
        paths.iter().count()
    );
    println!(
        "Actual project field mesh QA: {} field IDs {:?}; {} visual patches, {} visible, chunk LOD {:?}; no plant records fabricated",
        fields.len(),
        fields.keys().collect::<Vec<_>>(),
        fields.values().sum::<usize>(),
        visible_cover,
        cover_lod
    );
    println!(
        "Actual project mesh QA: {} plant IDs {:?}; {} visible foliage groups; {} visible snow groups; exact source/model/position/height/crown; age {:.2}; season {}; weather {}; TIN triangles {}; shared active model-part assets {}; LOD counts {:?}; outside/omitted {}",
        ids.len(),
        ids.keys().collect::<Vec<_>>(),
        visible_leaves,
        visible_snow,
        state.detail_age,
        state.detail_environment.season,
        state.detail_environment.weather,
        terrain_triangles,
        shared.len(),
        lod_counts,
        projection.omitted_count(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concave_slab_has_exact_footprint_and_layer_elevations() {
        let origin = Point2 {
            x: 500_000.,
            y: 6_000_000.,
        };
        let pts =
            [(0., 0.), (4., 0.), (4., 2.), (2., 2.), (2., 4.), (0., 4.)].map(|(x, y)| Point2 {
                x: origin.x + x,
                y: origin.y + y,
            });
        let mesh = slab(&pts, origin, 0.03, 0.09, Vec2::new(0.2, 0.2), true).unwrap();
        let VertexAttributeValues::Float32x3(p) = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap()
        else {
            panic!("position format")
        };
        let mut area = 0.;
        let Indices::U32(ids) = mesh.indices().unwrap() else {
            panic!("indices")
        };
        for t in ids.as_chunks::<3>().0 {
            let a = Vec3::from_array(p[t[0] as usize]);
            let b = Vec3::from_array(p[t[1] as usize]);
            let c = Vec3::from_array(p[t[2] as usize]);
            if [a, b, c].iter().all(|v| (v.y - 0.09).abs() < 1e-6) {
                area += (b - a).cross(c - a).length() * 0.5;
            }
        }
        assert!((area - 12.).abs() < 1e-5);
        assert!(
            p.iter()
                .all(|v| v[0] >= 0. && v[0] <= 4. && v[2] >= -4. && v[2] <= 0.)
        );
        assert!(p.iter().any(|v| (v[1] - 0.03).abs() < 1e-6));
        let shifted = slab(
            &pts,
            origin.offset(-30., 7.),
            0.03,
            0.09,
            Vec2::new(0.2, 0.2),
            true,
        )
        .unwrap();
        assert_eq!(
            mesh.attribute(Mesh::ATTRIBUTE_UV_0),
            shifted.attribute(Mesh::ATTRIBUTE_UV_0)
        );
    }
    #[test]
    fn plant_dimensions_interpolate_independent_width_and_height() {
        let p = DetailedPlant {
            source_concept: 1,
            position: Point2::default(),
            species: "Betula pendula".into(),
            cultivar: None,
            model_key: "grove-birch".into(),
            planting_height_m: 2.,
            planting_crown_m: 1.,
            mature_height_m: 12.,
            mature_crown_m: 6.,
            growth_years: 20,
            specification: "example".into(),
            associated_material: None,
        };
        assert_eq!(dimensions(&p, 0.), (2., 1.));
        assert_eq!(dimensions(&p, 0.5), (7., 3.5));
        assert_eq!(dimensions(&p, 1.), (12., 6.));
        let tree = DetailTree {
            id: 1,
            pos: Vec3::ZERO,
            plant: p,
            base: Vec3::new(0., -0.2, 0.),
            height: 10.,
            crown: 5.,
            model: None,
            lod: 0,
            slot: 0,
        };
        let t = tree_transform(&tree, 0.5);
        assert!((t.scale.y * 10. - 7.).abs() < 1e-5);
        assert!((t.scale.x * 5. - 3.5).abs() < 1e-5);
        assert!((t.translation.y + t.scale.y * tree.base.y).abs() < 1e-5);
    }
    fn snapshot(anchor: Point2) -> DetailProjection {
        DetailProjection {
            active: true,
            camera: Transform::from_xyz(0., 20., 0.).looking_at(Vec3::ZERO, Vec3::NEG_Z),
            anchor,
            ..default()
        }
    }
    #[test]
    fn center_ray_and_inverse_ground_at_projected_crs() {
        let origin = Point2::new(500_000., 6_000_000.);
        let projection = snapshot(origin);
        assert!(
            projection
                .ground(Vec2::splat(0.5))
                .unwrap()
                .distance(origin)
                < 1e-5
        );
        let p = origin.offset(2.411, -1.827);
        let uv = projection.project(p, 0.).unwrap();
        assert!(projection.ground(uv).unwrap().distance(p) < 0.0001);
        assert!(
            DetailProjection::default()
                .ground(Vec2::splat(0.5))
                .is_none()
        );
        let grazing = DetailProjection {
            camera: Transform::from_xyz(0., 20., 0.),
            ..projection
        };
        assert!(grazing.ground(Vec2::splat(0.5)).is_none());
    }
    #[test]
    fn orthographic_roundtrip_tin_and_aspect_at_projected_crs() {
        let origin = Point2::new(500_000., 6_000_000.);
        let source = TerrainSource {
            samples: [
                (-10., -10., 100.),
                (10., -10., 104.),
                (10., 10., 112.),
                (-10., 10., 108.),
            ]
            .into_iter()
            .map(|(x, y, elevation)| terrain::Sample {
                at: origin.offset(x, y),
                elevation,
            })
            .collect(),
            breaklines: vec![],
        };
        let frame = TerrainFrame::from_tin(Arc::new(source.build().unwrap()));
        let view = TopView {
            center: origin,
            height_m: 18.,
        };
        let mut p = DetailProjection {
            top: Some(view),
            aspect: 2.,
            near: 0.1,
            far: 100.,
            terrain: frame,
            camera: Transform::from_xyz(0., 40., 0.).looking_to(Vec3::NEG_Y, Vec3::NEG_Z),
            ..snapshot(origin)
        };
        let at = origin.offset(5.25, -2.5);
        let uv = p.project(at, 0.).unwrap();
        assert!((uv.x - (0.5 + 5.25 / 36.)).abs() < 2e-6);
        assert!((uv.y - (0.5 + 2.5 / 18.)).abs() < 2e-6);
        assert!(p.ground(uv).unwrap().distance(at) < 0.0001);
        assert!(
            p.project(at, 6.).unwrap().distance(uv) < 2e-6,
            "orthographic height is not perspective parallax"
        );
        assert!(
            p.ground(Vec2::new(0.99, 0.5)).is_none(),
            "no invented terrain outside TIN"
        );
        let a = p.ray(Vec2::new(0.25, 0.5)).unwrap();
        let b = p.ray(Vec2::new(0.75, 0.5)).unwrap();
        assert!(a.direction.distance(b.direction) < 1e-8);
        assert!((a.origin.distance(b.origin) - 18.).abs() < 1e-5);
        assert_eq!(p.top_view(), Some(view));
        assert!(p.camera_pose().is_none());
        p.aspect = 0.75;
        let uv2 = p.project(at, 0.).unwrap();
        assert!((uv2.y - uv.y).abs() < 1e-6);
        assert!((uv2.x - (0.5 + 5.25 / 13.5)).abs() < 2e-6);
        assert!(p.ground(uv2).unwrap().distance(at) < 0.0001);
        p.far = 10.;
        assert!(p.ground(Vec2::splat(0.5)).is_none());
    }
    #[test]
    fn orthographic_pan_zoom_and_perspective_world_pose_restore() {
        let anchor = Point2::new(500_000., 6_000_000.);
        let mut v = TopView {
            center: anchor,
            height_m: 20.,
        };
        v.pan(Vec2::new(100., 50.), 1000.);
        assert!(v.center.distance(anchor.offset(-2., 1.)) < 1e-8);
        let uv = Vec2::new(0.75, 0.25);
        let aspect = 1.6;
        let world = |v: TopView| {
            v.center.offset(
                f64::from((uv.x - 0.5) * v.height_m * aspect),
                f64::from((0.5 - uv.y) * v.height_m),
            )
        };
        let before = world(v);
        v.zoom(3., uv, aspect);
        assert!(v.height_m < 20. && world(v).distance(before) < 1e-5);
        let unchanged = v;
        v.zoom(f32::NAN, uv, aspect);
        v.pan(Vec2::ZERO, 0.);
        assert_eq!(v, unchanged);
        let orig = Transform::from_xyz(12., 18., -30.).looking_at(Vec3::ZERO, Vec3::Y);
        let saved = SavedPerspective {
            transform: orig,
            anchor,
            datum: 120.,
        };
        let shifted = anchor.offset(50., -40.);
        let back = saved.rebase(shifted, 100.);
        assert_eq!(back.rotation, orig.rotation);
        assert!(back.translation.distance(Vec3::new(-38., 38., -70.)) < 1e-5);
        assert_eq!(
            SavedPerspective {
                transform: back,
                anchor: shifted,
                datum: 100.
            }
            .rebase(anchor, 120.),
            orig
        );
    }
    #[test]
    fn concept_projection_picks_source_ids_and_prefers_actual_native_path() {
        use project::{Command, ConceptKind, ConceptPathDraft, ConceptSymbol, Crs, SurfaceDraft};
        let origin = Point2::new(500_000., 6_000_000.);
        let mut project = Project::new(
            Crs::Local {
                name: "test".into(),
            },
            origin,
        )
        .unwrap();
        project
            .execute(Command::CreateConceptSurface(SurfaceDraft {
                vertices: [(-6., -6.), (6., -6.), (6., 6.), (-6., 6.)]
                    .map(|(x, y)| origin.offset(x, y))
                    .to_vec(),
                label: "Zone".into(),
                note: None,
                tint: [90, 120, 80],
                texture_ref: None,
            }))
            .unwrap();
        let zone = project.records().last().unwrap().0;
        let symbol = project
            .execute(Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind: ConceptKind::Tree,
                    label: "Tree symbol".into(),
                    position: origin,
                    diameter_m: 2.,
                    note: None,
                },
            }))
            .unwrap()
            .id;
        project
            .execute(Command::CreateConceptPath(ConceptPathDraft {
                points: vec![origin.offset(-5., 3.), origin.offset(5., 3.)],
                width_m: 1.,
                label: "Path".into(),
            }))
            .unwrap();
        let path = project.concept_paths().next().unwrap().0;
        let mut projection = snapshot(origin);
        projection.concept = true;
        projection.concept_bounds = Arc::new(
            concept_render::objects(&project)
                .filter_map(|(id, object)| {
                    object
                        .bounds(origin, &projection.terrain)
                        .map(|bounds| (id, bounds))
                })
                .collect(),
        );
        assert_eq!(
            projection.pick(Vec2::splat(0.5), &project, 1.),
            Some(symbol)
        );
        let uv = projection.project(origin.offset(3., -3.), 0.).unwrap();
        assert_eq!(projection.pick(uv, &project, 1.), Some(zone));
        let uv = projection.project(origin.offset(3., 3.), 0.).unwrap();
        assert_eq!(projection.pick(uv, &project, 1.), Some(path));
        let actual = objects(&project, true);
        assert!(actual.iter().any(|o| o.id() == symbol) && actual.iter().any(|o| o.id() == zone));
        assert!(objects(&project, false).is_empty());
        let mut detail = snapshot(origin);
        assert_eq!(detail.pick(Vec2::splat(0.5), &project, 1.), None);
        detail.primary = true;
        detail.concept_bounds = projection.concept_bounds.clone();
        assert_eq!(detail.pick(Vec2::splat(0.5), &project, 1.), Some(symbol));
        let uv = detail.project(origin.offset(3., 3.), 0.).unwrap();
        assert_eq!(detail.pick(uv, &project, 1.), Some(path));
        let uv = detail.project(origin.offset(3., -3.), 0.).unwrap();
        assert_eq!(detail.pick(uv, &project, 1.), Some(zone));
    }

    #[test]
    fn canonical_nested_authored_regions_pick_smallest_and_cycle_without_obscuring_path() {
        use project::{Command, ConceptPathDraft, Crs, SurfaceDraft};
        let origin = Point2::new(500_000., 6_000_000.);
        let mut legacy = Project::new(
            Crs::Local {
                name: "Nested".into(),
            },
            origin,
        )
        .unwrap();
        let mut add_surface = |size: f64, label: &str, tint: [u8; 3]| {
            legacy
                .execute(Command::CreateConceptSurface(SurfaceDraft {
                    vertices: [(-size, -size), (size, -size), (size, size), (-size, size)]
                        .map(|(x, y)| origin.offset(x, y))
                        .to_vec(),
                    label: label.into(),
                    note: None,
                    tint,
                    texture_ref: None,
                }))
                .unwrap();
            legacy.records().last().unwrap().0
        };
        let outer = add_surface(42., "Outer boundary", [77, 100, 76]);
        let inner = add_surface(3.25, "Inner exclusion sketch", [165, 150, 115]);
        assert!(inner > outer);
        legacy
            .execute(Command::CreateConceptPath(ConceptPathDraft {
                points: vec![origin.offset(-8., 2.), origin.offset(8., 2.)],
                width_m: 1.,
                label: "Existing path".into(),
            }))
            .unwrap();
        let path = legacy.concept_paths().next().unwrap().0;
        let (project, _) = legacy.migrate_geometry_copy().unwrap();
        let mut projection = snapshot(origin);
        projection.concept = true;
        projection.primary = true;
        projection.top = Some(TopView {
            center: origin,
            height_m: 20.,
        });
        projection.canonical = Arc::new(canonical::Frame::from_project(
            &project,
            origin,
            &projection.terrain,
        ));
        projection.concept_bounds = Arc::new(
            [outer, inner]
                .into_iter()
                .map(|id| {
                    let region = projection.canonical.region(id).unwrap();
                    (
                        id,
                        ConceptBounds::Surface(region.footprint.clone().unwrap()),
                    )
                })
                .collect(),
        );
        let inner_area = projection.canonical.region(inner).unwrap().expected_m2;
        let outer_area = projection.canonical.region(outer).unwrap().expected_m2;
        assert!(
            concept_render::authored_depth_bias(inner_area)
                > concept_render::authored_depth_bias(outer_area)
        );
        let uv = projection
            .project(origin, concept_render::SURFACE_HEIGHT as f32)
            .unwrap();
        assert_eq!(projection.pick(uv, &project, 1.), Some(inner));
        assert_eq!(
            projection.pick_candidates(uv, &project, 1.),
            vec![inner, outer]
        );
        let uv = projection.project(origin.offset(7., -3.), 0.).unwrap();
        assert_eq!(projection.pick_candidates(uv, &project, 1.), vec![outer]);
        let uv = projection
            .project(origin.offset(0., 2.), canonical::PATH_LIFT as f32)
            .unwrap();
        assert_eq!(projection.pick(uv, &project, 1.), Some(path));
        // Perspective uses the same physical ray/region intersection.
        projection.top = None;
        projection.camera = Transform::from_xyz(10., 20., -15.).looking_at(Vec3::ZERO, Vec3::Y);
        let uv = projection
            .project(origin, concept_render::SURFACE_HEIGHT as f32)
            .unwrap();
        assert_eq!(
            projection.pick_candidates(uv, &project, 1.),
            vec![inner, outer]
        );
    }

    #[test]
    fn linked_source_matches_all_descendants_only_in_concept_and_frames_the_group() {
        let origin = Point2::new(500_000., 6_000_000.);
        let plant = |source_concept, x| DetailedPlant {
            source_concept,
            position: origin.offset(x, 0.),
            species: "test".into(),
            cultivar: None,
            model_key: "test/model".into(),
            planting_height_m: 2.,
            planting_crown_m: 1.,
            mature_height_m: 5.,
            mature_crown_m: 2.,
            growth_years: 10,
            specification: "test".into(),
            associated_material: None,
        };
        let objects = vec![
            DetailObject::Plant(11, plant(10, -4.)),
            DetailObject::Plant(12, plant(10, 8.)),
            DetailObject::Plant(21, plant(20, 100.)),
        ];
        let linked = objects
            .iter()
            .filter(|o| o.matches_selection(Some(10), true))
            .map(DetailObject::id)
            .collect::<Vec<_>>();
        assert_eq!(linked, vec![11, 12]);
        assert!(!objects.iter().any(|o| o.matches_selection(Some(10), false)));
        assert!(objects[0].matches_selection(Some(11), false));
        assert!(!objects[1].matches_selection(Some(11), false));
        let terrain = TerrainFrame::default();
        let (group, radius) = extents(&objects, &[], Some(10), true, origin, &terrain);
        let (single, single_radius) = extents(&objects, &[], Some(11), false, origin, &terrain);
        assert!((group.x - 2.).abs() < 1e-5 && (single.x + 4.).abs() < 1e-5);
        assert!(radius > single_radius);
    }

    #[test]
    fn ray_hits_exact_concave_paving_top_and_side() {
        let origin = Point2::new(500_000., 6_000_000.);
        let pts = [(0., 0.), (4., 0.), (4., 2.), (2., 2.), (2., 4.), (0., 4.)]
            .map(|(x, y)| origin.offset(x, y));
        let ray = |x, z| DetailRay {
            origin: DVec3::new(x, 10., z),
            direction: DVec3::NEG_Y,
        };
        assert!((paving_hit(ray(1., -3.), &pts, origin, 0.24).unwrap() - 9.76).abs() < 1e-8);
        assert!(paving_hit(ray(3., -3.), &pts, origin, 0.24).is_none());
        let side = DetailRay {
            origin: DVec3::new(-2., 0.12, -1.),
            direction: DVec3::X,
        };
        assert!((paving_hit(side, &pts, origin, 0.24).unwrap() - 2.).abs() < 1e-8);
    }
    #[test]
    fn pick_prefers_nearest_rendered_record_and_ignores_concept() {
        use project::{
            AssemblyLayer, Command, ConceptKind, ConceptSymbol, Crs, PavingDraft, PavingKind,
            SurfaceDraft,
        };
        let origin = Point2::new(500_000., 6_000_000.);
        let mut project = Project::new(
            Crs::Local {
                name: "test".into(),
            },
            origin,
        )
        .unwrap();
        let pts = vec![
            origin.offset(-3., -3.),
            origin.offset(3., -3.),
            origin.offset(3., 3.),
            origin.offset(-3., 3.),
        ];
        project
            .execute(Command::CreateConceptSurface(SurfaceDraft {
                vertices: pts,
                label: "Idea".into(),
                note: None,
                tint: [120, 120, 120],
                texture_ref: None,
            }))
            .unwrap();
        let source = project.records().last().unwrap().0;
        project
            .execute(Command::CreateDetailedPaving(PavingDraft {
                source_surface: source,
                kind: PavingKind::UnitPaving,
                material: "Stone".into(),
                format_mm: [200., 100.],
                pattern: "Running bond".into(),
                thickness_mm: 60.,
                layers: vec![AssemblyLayer {
                    material: "Base".into(),
                    thickness_mm: 150.,
                }],
                specification: "Test".into(),
            }))
            .unwrap();
        let paving = project.records().last().unwrap().0;
        let concept = project
            .execute(Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind: ConceptKind::Tree,
                    label: "Tree".into(),
                    position: origin,
                    diameter_m: 2.,
                    note: None,
                },
            }))
            .unwrap()
            .id;
        let plant = DetailedPlant {
            source_concept: concept,
            position: origin,
            species: "Unknown tree".into(),
            cultivar: None,
            model_key: "unresolved/model".into(),
            planting_height_m: 2.,
            planting_crown_m: 1.,
            mature_height_m: 5.,
            mature_crown_m: 2.,
            growth_years: 10,
            specification: "Test".into(),
            associated_material: None,
        };
        let plant_id = project
            .execute(Command::Append(Artifact::Plant { plant }))
            .unwrap()
            .id;
        let projection = snapshot(origin);
        assert_eq!(
            projection.pick(Vec2::splat(0.5), &project, 0.5),
            Some(plant_id)
        );
        let uv = projection.project(origin.offset(2.5, 2.5), 0.21).unwrap();
        assert_eq!(projection.pick(uv, &project, 0.5), Some(paving));
        let uv = projection.project(origin.offset(5., 5.), 0.).unwrap();
        assert_eq!(projection.pick(uv, &project, 0.5), None);
        // The project renderer enumerates authored Detail objects only.
        // An unresolved model remains one logical instance, never another tree.
        let original = objects(&project, false);
        assert_eq!(
            original.iter().map(DetailObject::id).collect::<Vec<_>>(),
            vec![paving, plant_id]
        );
        let Some(Artifact::Plant { plant }) = project.record(plant_id) else {
            panic!()
        };
        let mut moved = plant.clone();
        assert!(!model_resolved(&moved));
        moved.position = moved.position.offset(3.125, -2.);
        project
            .execute(Command::ReplaceRecord {
                id: plant_id,
                item: Artifact::Plant {
                    plant: moved.clone(),
                },
            })
            .unwrap();
        assert!(
            matches!(objects(&project, false).last(), Some(DetailObject::Plant(id,p)) if *id==plant_id && *p==moved)
        );
        let reopened = Project::from_json(&project.to_json().unwrap()).unwrap();
        assert!(objects(&reopened, false) == objects(&project, false));
        project.undo().unwrap();
        assert!(objects(&project, false) == original);
        project.redo().unwrap();
        assert!(objects(&project, false) == objects(&reopened, false));
    }
}
