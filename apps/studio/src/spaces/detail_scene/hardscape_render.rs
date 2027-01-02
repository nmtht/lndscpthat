//! P5 renderer: the actual B construction owner and A typed exact partition,
//! clipped to the authoritative native TIN. The worker creates CPU mesh data;
//! only the render thread installs handles. No semantic geometry is authored.
use super::{
    DetailCanonicalFace, DetailPath, DetailPaving, DetailProjection, LAYER, TerrainFrame,
    asset_runtime::{AssetAvailability, AssetRuntime, P4PlacedPart},
    composition_preview::WetPathOwner,
    concept_render::ConceptPart,
    local64, material_color,
    terrain_adapter::{DrapedFootprint, clip_top, top_area},
};
use crate::{
    grove::ProjectGround,
    spaces::{
        Editor, Space,
        visual::{State, detail_author::PreviewCandidate},
    },
};
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::RenderLayers,
    math::{DVec2, DVec3},
    mesh::Indices,
    prelude::*,
    render::render_resource::PrimitiveTopology,
};
use geometry::{
    Point2,
    v2::{MultiRegion2, Region2},
};
use hardscape::{CancelToken, EarthworkResult, LayoutKind, LayoutResult, WorkLimits};
use project::{
    EntityId, Project,
    detail::{ConstructionAssignment, ConstructionMaterial, ElevationReference, MaterialMapping},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, mpsc},
};

const AREA_CAP: f64 = 1e-4;
const NEAR_TRIANGLE_CAP: usize = 500_000;
const FAR_TRIANGLE_CAP: usize = 350_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::spaces) enum TerrainView {
    #[default]
    Proposed,
    Existing,
    Delta,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct DetailPreviewStatus {
    pub request_id: u64,
    pub pending: bool,
    pub visible: bool,
    pub issue: Option<String>,
}

pub(super) fn candidate(e: &Editor, state: &State) -> Option<(u64, PreviewCandidate)> {
    (e.doc.active == Space::Detail)
        .then(|| state.detail_prepared_preview(e.load_epoch, e.doc.model.revision()))
        .flatten()
        .filter(|(_, candidate)| candidate.base_revision() == e.doc.model.revision())
}
pub(super) fn scene_project<'a>(
    e: &'a Editor,
    prepared: Option<&'a (u64, PreviewCandidate)>,
) -> &'a Project {
    // Construction previews replace only their native affected surfaces once
    // the actual mesh is ready. Grade and array use the immutable staged scene.
    match prepared.map(|(_, candidate)| candidate) {
        Some(PreviewCandidate::Construction(_)) | None => &e.doc.model,
        Some(candidate) => candidate.preview_project(),
    }
}
pub(super) fn baseline(project: &Project) -> Option<&terrain::TerrainSource> {
    project.detail_view()?;
    project
        .grade_baseline()
        .map(|b| &b.terrain)
        .or_else(|| project.site()?.survey.as_ref().map(|s| &s.original))
}

#[derive(Clone)]
struct Draw {
    owner: EntityId,
    material: ConstructionMaterial,
    mesh: Option<Mesh>,
    handle: Option<Handle<Mesh>>,
    tops: Vec<[DVec3; 3]>,
    context_face: Option<project::geometry_v2::TopologyFaceId>,
    vertical: bool,
}
struct OwnerDraw {
    owner: EntityId,
    source: EntityId,
    far: Vec<Draw>,
    near: Option<Vec<Draw>>,
    far_hits: Arc<Vec<[DVec3; 3]>>,
    near_hits: Option<Arc<Vec<[DVec3; 3]>>>,
    near_partial: bool,
    large: bool,
    threshold_m: f32,
    expected: f64,
    missing: f64,
}
struct Plan {
    owners: Vec<OwnerDraw>,
    ground: Option<Mesh>,
    delta: Option<Mesh>,
    ground_handle: Option<Handle<Mesh>>,
    delta_handle: Option<Handle<Mesh>>,
    remainders: Vec<Draw>,
    remainder_sources: BTreeSet<EntityId>,
    remainder_faces: BTreeSet<project::geometry_v2::TopologyFaceId>,
    note: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    epoch: u64,
    revision: u64,
    request: Option<u64>,
    library_generation: u64,
    anchor: [u64; 2],
    datum: u64,
    mode: TerrainView,
    window: Option<[i64; 2]>,
}
struct Job {
    key: Key,
    cancel: CancelToken,
    rx: Mutex<mpsc::Receiver<Result<Plan, String>>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
pub(in crate::spaces) struct Coordinator {
    wanted: Option<Key>,
    job: Option<Job>,
    plan: Option<Plan>,
    plan_key: Option<Key>,
    large_scale: Option<f64>,
    issue: Option<String>,
    parts: Vec<Entity>,
    hidden: BTreeSet<Entity>,
    installed: Option<Vec<(EntityId, bool)>>,
    hits: Arc<BTreeMap<EntityId, Arc<Vec<[DVec3; 3]>>>>,
    replaced_owners: Arc<BTreeSet<EntityId>>,
    replaced_faces: Arc<BTreeSet<project::geometry_v2::TopologyFaceId>>,
    last_log: Option<(Option<u64>, bool, bool, Option<String>)>,
    unresolved: Option<String>,
    schematic_materials: Vec<Handle<StandardMaterial>>,
    schematic_lighting: bool,
}
#[derive(Component)]
pub(in crate::spaces) struct P5SurfacePart {
    pub owner: EntityId,
    pub near: bool,
    pub triangles: usize,
    pub pickable: bool,
    pub package: Option<asset_format::AssetVersionIdentity>,
    pub mapping: Option<MaterialMapping>,
    pub diagnostic: bool,
}
#[derive(Component)]
pub(in crate::spaces) struct P5GroundPart;

fn area_xy(t: [Point2; 3]) -> f64 {
    ((t[1].x - t[0].x) * (t[2].y - t[0].y) - (t[1].y - t[0].y) * (t[2].x - t[0].x)).abs() * 0.5
}
fn triangulate(region: &MultiRegion2) -> Result<Vec<[Point2; 3]>, String> {
    if region.regions.is_empty() {
        return Ok(vec![]);
    }
    geometry::v2::triangulate(region).map_err(|e| e.to_string())
}
#[derive(Clone, Copy)]
struct Bounds {
    lo: DVec2,
    hi: DVec2,
}
impl Bounds {
    fn triangle(t: [DVec2; 3]) -> Self {
        Self {
            lo: t[0].min(t[1]).min(t[2]),
            hi: t[0].max(t[1]).max(t[2]),
        }
    }
    fn overlaps(self, b: Self) -> bool {
        self.lo.x <= b.hi.x && b.lo.x <= self.hi.x && self.lo.y <= b.hi.y && b.lo.y <= self.hi.y
    }
}
fn xz(p: DVec3) -> DVec2 {
    DVec2::new(p.x, p.z)
}
/// Spatial broadphase only. The actual clipped f64 triangles always use the
/// original native TIN plane and original partition triangles.
struct TinIndex {
    faces: Vec<[DVec3; 3]>,
    bounds: Vec<Bounds>,
    origin: DVec2,
    grid: f64,
    buckets: BTreeMap<(i64, i64), Vec<usize>>,
    wide: Vec<usize>,
}
impl TinIndex {
    fn new(frame: &TerrainFrame, anchor: Point2) -> Self {
        let faces = frame.faces(anchor).collect::<Vec<_>>();
        let bounds = faces
            .iter()
            .map(|t| Bounds::triangle(t.map(xz)))
            .collect::<Vec<_>>();
        let origin = bounds
            .iter()
            .fold(DVec2::splat(f64::INFINITY), |p, b| p.min(b.lo));
        let hi = bounds
            .iter()
            .fold(DVec2::splat(f64::NEG_INFINITY), |p, b| p.max(b.hi));
        let grid =
            ((hi - origin).max_element() / ((faces.len().max(1) as f64).sqrt())).clamp(0.01, 1e7);
        let mut index = Self {
            faces,
            bounds,
            origin,
            grid,
            buckets: BTreeMap::new(),
            wide: vec![],
        };
        for i in 0..index.bounds.len() {
            let [x0, y0] = index.cell(index.bounds[i].lo);
            let [x1, y1] = index.cell(index.bounds[i].hi);
            let count = (x1 - x0 + 1).saturating_mul(y1 - y0 + 1);
            if count > 4096 {
                index.wide.push(i);
                continue;
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    index.buckets.entry((x, y)).or_default().push(i);
                }
            }
        }
        index
    }
    fn cell(&self, p: DVec2) -> [i64; 2] {
        ((p - self.origin) / self.grid)
            .floor()
            .to_array()
            .map(|v| v as i64)
    }
    fn clip(&self, source: [DVec3; 3], out: &mut Vec<[DVec3; 3]>) {
        if self.faces.is_empty() {
            out.push(source);
            return;
        }
        let xy = source.map(xz);
        let b = Bounds::triangle(xy);
        let [x0, y0] = self.cell(b.lo);
        let [x1, y1] = self.cell(b.hi);
        let mut candidates = self.wide.clone();
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 4096 {
            candidates.extend(0..self.faces.len());
        } else {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if let Some(ids) = self.buckets.get(&(x, y)) {
                        candidates.extend(ids);
                    }
                }
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        for id in candidates {
            if b.overlaps(self.bounds[id]) {
                clip_top(xy, std::slice::from_ref(&self.faces[id]), out);
            }
        }
    }
}
fn map_uv(point: DVec3, anchor: Point2, mapping: Option<&MaterialMapping>) -> [f64; 2] {
    if let Some(m) = mapping {
        let (s, c) = m.rotation_deg.to_radians().sin_cos();
        let x = (anchor.x - m.origin_xy.x) + point.x;
        let y = (anchor.y - m.origin_xy.y) - point.z;
        [
            (x * c + y * s) / m.repeat_m[0],
            (-x * s + y * c) / m.repeat_m[1],
        ]
    } else {
        [point.x, point.z]
    }
}
fn mapping(material: &ConstructionMaterial) -> Option<&MaterialMapping> {
    match material {
        ConstructionMaterial::Package { mapping, .. } => Some(mapping),
        _ => None,
    }
}
/// Actual triangles + explicit physical plan repeat. The tangent is derived
/// from the same local f64 position/UV differential, not a guessed normal map.
fn mesh_from_tops(
    tops: &[[DVec3; 3]],
    anchor: Point2,
    map: Option<&MaterialMapping>,
) -> Result<Mesh, String> {
    let first = *tops.first().ok_or("Пустая сетка покрытия")?;
    let shift = map_uv(first[0], anchor, map).map(f64::floor);
    let mut positions = Vec::with_capacity(tops.len() * 3);
    let mut normals = Vec::with_capacity(tops.len() * 3);
    let mut uvs = Vec::with_capacity(tops.len() * 3);
    let mut tangents = Vec::with_capacity(tops.len() * 3);
    for &raw in tops {
        let mut t = raw;
        let mut n = (t[1] - t[0])
            .cross(t[2] - t[0])
            .try_normalize()
            .ok_or("Вырожденная грань покрытия")?;
        if n.y < 0. {
            t.swap(1, 2);
            n = -n;
        }
        let uv = t.map(|p| {
            let v = map_uv(p, anchor, map);
            DVec2::new(v[0] - shift[0], v[1] - shift[1])
        });
        let e1 = t[1] - t[0];
        let e2 = t[2] - t[0];
        let d1 = uv[1] - uv[0];
        let d2 = uv[2] - uv[0];
        let det = d1.x * d2.y - d1.y * d2.x;
        if !det.is_finite() || det.abs() < 1e-20 {
            return Err("UV покрытия вырождены".into());
        }
        let tangent = ((e1 * d2.y - e2 * d1.y) / det)
            .try_normalize()
            .ok_or("Касательная покрытия")?;
        let bitangent = (e2 * d1.x - e1 * d2.x) / det;
        let sign = if n.cross(tangent).dot(bitangent) < 0. {
            -1.
        } else {
            1.
        };
        let tangent = tangent.as_vec3();
        positions.extend(t.map(|p| p.as_vec3().to_array()));
        normals.extend([n.as_vec3().to_array(); 3]);
        uvs.extend(uv.map(|p| p.as_vec2().to_array()));
        tangents.extend([[tangent.x, tangent.y, tangent.z, sign]; 3]);
    }
    let indices = (0..positions.len() as u32).collect::<Vec<_>>();
    Ok(Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tangents)
    .with_inserted_indices(Indices::U32(indices)))
}
#[allow(clippy::too_many_arguments)]
fn prepare_role(
    owner: EntityId,
    material: ConstructionMaterial,
    triangles: &[[Point2; 3]],
    anchor: Point2,
    index: &TinIndex,
    lift: f64,
    remaining: &mut f64,
    limit: usize,
    cancel: &CancelToken,
) -> Result<Option<Draw>, String> {
    if triangles.is_empty() {
        return Ok(None);
    }
    let expected = triangles.iter().map(|&t| area_xy(t)).sum::<f64>();
    let mut tops = vec![];
    for (i, t) in triangles.iter().enumerate() {
        if i.is_multiple_of(128) && cancel.is_cancelled() {
            return Err("Отменено".into());
        }
        index.clip(t.map(|p| local64(p, anchor)), &mut tops);
        if tops.len() > limit {
            return Err("Превышен бюджет близкой 3D геометрии".into());
        }
    }
    let covered = top_area(&tops);
    let lost = (expected - covered).max(0.);
    if (expected - covered).abs() > AREA_CAP || lost > *remaining {
        return Err(format!(
            "Неполное покрытие TIN: {covered:.6}/{expected:.6} м²"
        ));
    }
    *remaining -= lost;
    let mut precision = 0.;
    tops.retain(|t| {
        if DrapedFootprint::gpu_top_valid(t, lift) {
            true
        } else {
            precision += top_area(std::slice::from_ref(t));
            false
        }
    });
    if tops.is_empty() || precision > *remaining {
        return Err(format!("3D точность покрытия: потеря {precision:.8} м²"));
    }
    *remaining -= precision;
    for t in &mut tops {
        for p in t {
            p.y += lift;
        }
    }
    // Spatially grouped vertex arrays keep texture coordinates local without
    // per-unit entities. Repeating texture shift is integer-only per batch.
    let mesh = mesh_from_tops(&tops, anchor, mapping(&material))?;
    Ok(Some(Draw {
        owner,
        material,
        mesh: Some(mesh),
        handle: None,
        tops,
        context_face: None,
        vertical: false,
    }))
}
fn legacy(name: &str) -> ConstructionMaterial {
    ConstructionMaterial::Legacy {
        name: name.into(),
        specification: None,
    }
}
/// Exact authored outer/hole ring pieces exposed on the union of raised
/// constructions. Collinearity only identifies the real existing edge;
/// resulting points lie on the owner's own original segment. Shared internal
/// seams never receive duplicated vertical walls.
fn exposed_ring_segments(domain: &MultiRegion2, exposed: &MultiRegion2) -> Vec<[Point2; 2]> {
    let mut out = vec![];
    let union_edges = exposed
        .regions
        .iter()
        .flat_map(|r| std::iter::once(&r.outer).chain(r.holes.iter()))
        .flat_map(|ring| (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]))
        .collect::<Vec<_>>();
    for region in &domain.regions {
        for ring in std::iter::once(&region.outer).chain(region.holes.iter()) {
            for i in 0..ring.len() {
                let a = ring[i];
                let b = ring[(i + 1) % ring.len()];
                let d = DVec2::new(b.x - a.x, b.y - a.y);
                let len = d.length();
                if len <= 1e-12 {
                    continue;
                }
                let mut intervals = vec![];
                for other in &union_edges {
                    let q = other.map(|p| DVec2::new(p.x - a.x, p.y - a.y));
                    let tolerance = (len * 1e-9).max(1e-8);
                    if q.iter().any(|p| d.perp_dot(*p).abs() / len > tolerance) {
                        continue;
                    }
                    let t = q.map(|p| p.dot(d) / d.length_squared());
                    let lo = t[0].min(t[1]).max(0.);
                    let hi = t[0].max(t[1]).min(1.);
                    if hi > lo {
                        intervals.push([lo, hi]);
                    }
                }
                intervals.sort_by(|a, b| a[0].total_cmp(&b[0]));
                let mut merged: Vec<[f64; 2]> = vec![];
                for interval in intervals {
                    if let Some(last) = merged.last_mut()
                        && interval[0] <= last[1] + 1e-10
                    {
                        last[1] = last[1].max(interval[1]);
                    } else {
                        merged.push(interval);
                    }
                }
                for [lo, hi] in merged {
                    if (hi - lo) * len <= 1e-10 {
                        continue;
                    }
                    // Preserve exact endpoint bytes at the owner's original corners.
                    let point = |t: f64| {
                        if t <= 1e-10 {
                            a
                        } else if t >= 1. - 1e-10 {
                            b
                        } else {
                            a.offset(d.x * t, d.y * t)
                        }
                    };
                    out.push([point(lo), point(hi)]);
                }
            }
        }
    }
    out
}
/// Real exposed vertical strips only; not a structural cut section. Each
/// layer uses its declared thickness/material, UV metres along wall/height,
/// intentionally distinct from plan-metric top UV.
#[allow(clippy::too_many_arguments)]
fn raised_wall_draws(
    assignment: &ConstructionAssignment,
    domain: &MultiRegion2,
    exposed: &MultiRegion2,
    frame: &TerrainFrame,
    index: &TinIndex,
    anchor: Point2,
    cancel: &CancelToken,
) -> Result<Vec<Draw>, String> {
    if assignment.elevation_reference != ElevationReference::BaseAtGrade {
        return Ok(vec![]);
    }
    let mut segments = vec![];
    for [a, b] in exposed_ring_segments(domain, exposed) {
        if cancel.is_cancelled() {
            return Err("Отменено".into());
        }
        let draped = super::terrain_adapter::drape_segment(a, b, anchor, frame, &index.faces);
        let expected = a.distance(b);
        let covered = draped
            .iter()
            .map(|[a, b]| xz(*a).distance(xz(*b)))
            .sum::<f64>();
        if (covered - expected).abs() > 1e-6_f64.max(expected * 1e-8) {
            return Err("Открытая кромка конструкции не полностью покрыта TIN".into());
        }
        segments.extend(draped);
    }
    if segments.is_empty() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    let mut bottom = 0.;
    let mut wall_loss = 0.;
    for layer in assignment.layers.iter().rev() {
        let top = bottom + layer.thickness_mm / 1000.;
        let repeat = mapping(&layer.material).map_or([1., 1.], |m| m.repeat_m);
        let mut positions = vec![];
        let mut normals = vec![];
        let mut tangents = vec![];
        let mut uvs = vec![];
        let mut tops = vec![];
        let mut station = 0.;
        for &[a, b] in &segments {
            let d = b - a;
            let length = d.length();
            if length <= 1e-12 {
                continue;
            }
            let tangent = d / length;
            let normal = d.cross(DVec3::Y).normalize();
            let vertices = [
                a + DVec3::Y * bottom,
                b + DVec3::Y * bottom,
                b + DVec3::Y * top,
                a + DVec3::Y * top,
            ];
            let offset = (station / repeat[0]).floor();
            let uv = [
                [station / repeat[0] - offset, 0.],
                [(station + length) / repeat[0] - offset, 0.],
                [
                    (station + length) / repeat[0] - offset,
                    (top - bottom) / repeat[1],
                ],
                [station / repeat[0] - offset, (top - bottom) / repeat[1]],
            ];
            station += length;
            for ids in [[0, 1, 2], [0, 2, 3]] {
                let t = ids.map(|i| vertices[i]);
                let p = t.map(|v| v.as_vec3());
                let exact = (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5;
                if p.iter().any(|v| !v.is_finite())
                    || (p[1] - p[0]).cross(p[2] - p[0]).length_squared() == 0.
                {
                    wall_loss += exact;
                    if wall_loss > AREA_CAP {
                        return Err("Точность открытой стенки конструкции".into());
                    }
                    continue;
                }
                positions.extend(p.map(|v| v.to_array()));
                normals.extend([normal.as_vec3().to_array(); 3]);
                let tangent = tangent.as_vec3();
                tangents.extend([[tangent.x, tangent.y, tangent.z, 1.]; 3]);
                uvs.extend(ids.map(|i| uv[i].map(|x| x as f32)));
                tops.push(t);
            }
        }
        if tops.is_empty() {
            return Err("Нет представимой открытой стенки слоя".into());
        }
        let indices = (0..positions.len() as u32).collect::<Vec<_>>();
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tangents)
        .with_inserted_indices(Indices::U32(indices));
        out.push(Draw {
            owner: assignment.owner_id,
            material: layer.material.clone(),
            mesh: Some(mesh),
            handle: None,
            tops,
            context_face: None,
            vertical: true,
        });
        bottom = top;
    }
    Ok(out)
}
#[allow(clippy::too_many_arguments)]
fn owner_layout(
    assignment: &ConstructionAssignment,
    layout: &LayoutResult,
    domain: &MultiRegion2,
    exposed: &MultiRegion2,
    frame: &TerrainFrame,
    index: &TinIndex,
    anchor: Point2,
    near_budget: &mut usize,
    cancel: &CancelToken,
) -> Result<OwnerDraw, String> {
    let owner = assignment.owner_id;
    let finish = assignment
        .layers
        .first()
        .ok_or("Нет финишного слоя")?
        .material
        .clone();
    let edge = assignment
        .edge_material
        .clone()
        .unwrap_or_else(|| legacy("Условная кромка"));
    let lift = match assignment.elevation_reference {
        ElevationReference::FinishedGrade => 0.,
        ElevationReference::BaseAtGrade => {
            assignment
                .layers
                .iter()
                .map(|l| l.thickness_mm)
                .sum::<f64>()
                / 1000.
        }
    };
    let mut remaining = AREA_CAP;
    let mut far = vec![];
    if let Some(draw) = prepare_role(
        owner,
        finish.clone(),
        &triangulate(&layout.core)?,
        anchor,
        index,
        lift,
        &mut remaining,
        FAR_TRIANGLE_CAP,
        cancel,
    )? {
        far.push(draw);
    }
    if let Some(draw) = prepare_role(
        owner,
        edge.clone(),
        &triangulate(&layout.edge)?,
        anchor,
        index,
        lift,
        &mut remaining,
        FAR_TRIANGLE_CAP,
        cancel,
    )? {
        far.push(draw);
    }
    let far_missing = AREA_CAP - remaining;
    let mut near = None;
    let mut near_partial = false;
    if assignment.layout.kind != LayoutKind::Loose
        && !layout.tiles.is_empty()
        && let Some(coverage) = &layout.preview_coverage
    {
        let tile = layout
            .tiles
            .iter()
            .flat_map(|t| t.unit_triangles.iter().copied())
            .collect::<Vec<_>>();
        let joint = layout
            .tiles
            .iter()
            .flat_map(|t| t.joint_triangles.iter().copied())
            .collect::<Vec<_>>();
        if tile.len() + joint.len() <= *near_budget {
            let mut budget = AREA_CAP;
            let close = (|| -> Result<Vec<Draw>, String> {
                let mut close = vec![];
                let rest =
                    geometry::v2::difference(&layout.core, coverage).map_err(|e| e.to_string())?;
                near_partial = rest.area_m2() > 1e-8;
                if let Some(draw) = prepare_role(
                    owner,
                    finish.clone(),
                    &triangulate(&rest)?,
                    anchor,
                    index,
                    lift,
                    &mut budget,
                    *near_budget,
                    cancel,
                )? {
                    close.push(draw);
                }
                if let Some(draw) = prepare_role(
                    owner,
                    finish,
                    &tile,
                    anchor,
                    index,
                    lift,
                    &mut budget,
                    *near_budget,
                    cancel,
                )? {
                    close.push(draw);
                }
                if let Some(draw) = prepare_role(
                    owner,
                    legacy("Шов: материал не задан"),
                    &joint,
                    anchor,
                    index,
                    lift,
                    &mut budget,
                    *near_budget,
                    cancel,
                )? {
                    close.push(draw);
                }
                if let Some(draw) = prepare_role(
                    owner,
                    edge,
                    &triangulate(&layout.edge)?,
                    anchor,
                    index,
                    lift,
                    &mut budget,
                    *near_budget,
                    cancel,
                )? {
                    close.push(draw);
                }
                let coverage = close.iter().map(|d| top_area(&d.tops)).sum::<f64>();
                if (coverage - layout.metrics.domain_area_m2).abs() > AREA_CAP {
                    return Err("Раскрой не замыкает исходную площадь в 3D".into());
                }
                Ok(close)
            })();
            match close {
                Ok(close) if close.iter().map(|d| d.tops.len()).sum::<usize>() <= *near_budget => {
                    *near_budget -= close.iter().map(|d| d.tops.len()).sum::<usize>();
                    near = Some(close);
                }
                Err(issue) => info!(
                    "P5 exact near mesh unavailable owner={owner}: {issue}; full canonical far visual retained"
                ),
                _ => {}
            }
        }
    }
    let rendered = far.iter().map(|d| top_area(&d.tops)).sum::<f64>();
    if (rendered - layout.metrics.domain_area_m2).abs() > AREA_CAP {
        return Err(format!("Граница покрытия {owner} не замкнулась в 3D"));
    }
    let threshold_m = assignment
        .layout
        .format_mm
        .map_or(0., |d| d[0].min(d[1]) as f32 * 0.1);
    let sides = raised_wall_draws(assignment, domain, exposed, frame, index, anchor, cancel)?;
    if let Some(close) = near.as_mut() {
        close.extend(sides.iter().cloned());
    }
    far.extend(sides);
    let far_hits = Arc::new(
        far.iter()
            .flat_map(|draw| draw.tops.iter().copied())
            .collect(),
    );
    let near_hits = near.as_ref().map(|draws| {
        Arc::new(
            draws
                .iter()
                .flat_map(|draw| draw.tops.iter().copied())
                .collect(),
        )
    });
    Ok(OwnerDraw {
        owner,
        source: assignment.source_id,
        far,
        near,
        far_hits,
        near_hits,
        near_partial,
        large: layout.preview_truncated,
        threshold_m,
        expected: layout.metrics.domain_area_m2,
        missing: far_missing,
    })
}
/// Ground under true finished grade is removed from the *render mesh only*.
/// Use exact native TIN triangles and actual canonical construction union.
fn masked_ground(
    index: &TinIndex,
    anchor: Point2,
    masks: &[MultiRegion2],
    cancel: &CancelToken,
) -> Result<Option<Mesh>, String> {
    if index.faces.is_empty() || masks.is_empty() {
        return Ok(None);
    }
    let union = geometry::v2::union(masks).map_err(|e| e.to_string())?;
    if union.regions.is_empty() {
        return Ok(None);
    }
    let mut result = vec![];
    let mut discarded = 0.;
    for (i, face) in index.faces.iter().enumerate() {
        if i.is_multiple_of(64) && cancel.is_cancelled() {
            return Err("Отменено".into());
        }
        let world = face.map(|p| anchor.offset(p.x, -p.z));
        let triangle = MultiRegion2 {
            regions: vec![Region2 {
                outer: world.to_vec(),
                holes: vec![],
            }],
        };
        let nearby = union
            .regions
            .iter()
            .filter(|reg| {
                let mut lo = DVec2::splat(f64::INFINITY);
                let mut hi = DVec2::splat(f64::NEG_INFINITY);
                for p in &reg.outer {
                    let q = xz(local64(*p, anchor));
                    lo = lo.min(q);
                    hi = hi.max(q);
                }
                Bounds { lo, hi }.overlaps(index.bounds[i])
            })
            .cloned()
            .collect::<Vec<_>>();
        if nearby.is_empty() {
            result.push(*face);
            continue;
        }
        let difference = geometry::v2::difference(&triangle, &MultiRegion2 { regions: nearby })
            .map_err(|e| e.to_string())?;
        for tri in triangulate(&difference)? {
            // This point is on a previously clipped exact TIN triangle plane.
            let t = tri.map(|p| {
                let q = xz(local64(p, anchor));
                super::terrain_adapter::height_on(*face, q)
            });
            if DrapedFootprint::gpu_top_valid(&t, 0.) {
                result.push(t);
            } else {
                discarded += top_area(&[t]);
                if discarded > AREA_CAP {
                    return Err("Точность маски рельефа".into());
                }
            }
        }
        if result.len() > FAR_TRIANGLE_CAP {
            return Err("Превышен бюджет маски рельефа".into());
        }
    }
    if result.is_empty() {
        return Ok(Some(
            Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, Vec::<[f32; 3]>::new()),
        ));
    }
    let map = MaterialMapping {
        repeat_m: [1. / 0.52; 2],
        origin_xy: anchor,
        rotation_deg: 0.,
        scale_provenance: project::detail::ScaleProvenance::UserAssumption,
    };
    mesh_from_tops(&result, anchor, Some(&map)).map(Some)
}
/// P5 finished cover lies on native TIN; an older +14mm concept fill must
/// not obscure it. Preserve independent concept source geometry and show only
/// its exact remaining visual area after subtracting the construction mask.
fn concept_remainders(
    project: &Project,
    index: &TinIndex,
    anchor: Point2,
    masks: &[MultiRegion2],
    cancel: &CancelToken,
) -> Result<(Vec<Draw>, BTreeSet<EntityId>), String> {
    if masks.is_empty() {
        return Ok((vec![], BTreeSet::new()));
    }
    let union = geometry::v2::union(masks).map_err(|e| e.to_string())?;
    let mut draws = vec![];
    let mut hidden = BTreeSet::new();
    let Some(g) = project.geometry_v2_view() else {
        return Ok((draws, hidden));
    };
    let composition_domains = project.composition_domain_ids();
    for (id, object) in super::concept_render::objects(project) {
        let super::ConceptObject::Surface { tint, .. } = object else {
            continue;
        };
        let Some(region) = g.region(id) else {
            continue;
        };
        if composition_domains.contains(&region.object_id) {
            continue;
        }
        let original = MultiRegion2 {
            regions: vec![region.region.clone()],
        };
        let intersection =
            geometry::v2::intersection(&original, &union).map_err(|e| e.to_string())?;
        if intersection.area_m2() <= 1e-10 {
            continue;
        }
        hidden.insert(id);
        let remainder = geometry::v2::difference(&original, &union).map_err(|e| e.to_string())?;
        let triangles = triangulate(&remainder)?;
        let mut remaining = AREA_CAP;
        if let Some(draw) = prepare_role(
            id,
            legacy(&format!(
                "p5-visual-concept-tint:{},{},{}",
                tint[0], tint[1], tint[2]
            )),
            &triangles,
            anchor,
            index,
            super::concept_render::SURFACE_HEIGHT,
            &mut remaining,
            FAR_TRIANGLE_CAP,
            cancel,
        )? {
            draws.push(draw);
        }
    }
    Ok((draws, hidden))
}
fn path_remainders(
    project: &Project,
    index: &TinIndex,
    anchor: Point2,
    masks: &[MultiRegion2],
    assigned: &BTreeSet<EntityId>,
    cancel: &CancelToken,
) -> Result<(Vec<Draw>, BTreeSet<project::geometry_v2::TopologyFaceId>), String> {
    if masks.is_empty() {
        return Ok((vec![], BTreeSet::new()));
    }
    let union = geometry::v2::union(masks).map_err(|e| e.to_string())?;
    let mut draws = vec![];
    let mut hidden = BTreeSet::new();
    let Some(network) = project.network_snapshot() else {
        return Ok((draws, hidden));
    };
    for face in &network.faces {
        if assigned.contains(&face.owner_object_id) {
            continue;
        }
        if cancel.is_cancelled() {
            return Err("Отменено".into());
        }
        let original = MultiRegion2 {
            regions: vec![face.region.clone()],
        };
        let overlap = geometry::v2::intersection(&original, &union).map_err(|e| e.to_string())?;
        if overlap.area_m2() <= 1e-10 {
            continue;
        }
        hidden.insert(face.id);
        let remainder = geometry::v2::difference(&original, &union).map_err(|e| e.to_string())?;
        let mut budget = AREA_CAP;
        if let Some(mut draw) = prepare_role(
            face.owner_object_id,
            legacy(&super::canonical_material_key(project, &face.material)),
            &triangulate(&remainder)?,
            anchor,
            index,
            super::canonical::PATH_LIFT,
            &mut budget,
            FAR_TRIANGLE_CAP,
            cancel,
        )? {
            draw.context_face = Some(face.id);
            draws.push(draw);
        }
    }
    Ok((draws, hidden))
}
fn comparison(
    project: &Project,
    prepared: Option<&PreviewCandidate>,
    cancel: &CancelToken,
) -> Result<EarthworkResult, String> {
    if let Some(PreviewCandidate::Grade(grade)) = prepared {
        return Ok(grade.earthwork().clone());
    }
    let site = project.site().ok_or("Нет проектного рельефа")?;
    project
        .earthwork(site.boundary, WorkLimits::default(), cancel)
        .map_err(|e| e.to_string())
}
fn delta_mesh(
    result: &EarthworkResult,
    anchor: Point2,
    datum: f64,
) -> Result<(Mesh, String), String> {
    let max = result
        .triangles
        .iter()
        .flat_map(|t| {
            t.existing_z
                .iter()
                .zip(t.proposed_z.iter())
                .map(|(a, b)| (b - a).abs())
        })
        .fold(0., f64::max)
        .max(0.001);
    let mut positions = vec![];
    let mut normals = vec![];
    let mut colors = vec![];
    let mut lost = 0.;
    for item in &result.triangles {
        let mut t = std::array::from_fn(|i| {
            let mut p = local64(item.xy[i], anchor);
            p.y = item.proposed_z[i] - datum;
            p
        });
        let mut values =
            std::array::from_fn::<_, 3, _>(|i| item.proposed_z[i] - item.existing_z[i]);
        if !DrapedFootprint::gpu_top_valid(&t, 0.) {
            lost += top_area(&[t]);
            continue;
        }
        let mut n = (t[1] - t[0]).cross(t[2] - t[0]).normalize();
        if n.y < 0. {
            t.swap(1, 2);
            values.swap(1, 2);
            n = -n;
        }
        positions.extend(t.map(|p| p.as_vec3().to_array()));
        normals.extend([n.as_vec3().to_array(); 3]);
        colors.extend(values.map(|value| {
            let strength = (value.abs() / max) as f32;
            let zero = Vec3::new(0.72, 0.74, 0.72);
            let end = if value < 0. {
                Vec3::new(0.8, 0.13, 0.07)
            } else {
                Vec3::new(0.08, 0.43, 0.85)
            };
            let rgb = zero.lerp(end, strength.sqrt());
            [rgb.x, rgb.y, rgb.z, 1.]
        }));
    }
    if positions.is_empty() || lost > AREA_CAP {
        return Err(format!("Точность карты Δ: потеря {lost:.8} м²"));
    }
    let indices = (0..positions.len() as u32).collect::<Vec<_>>();
    Ok((
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(indices)),
        format!(
            "Δ, м: красный −{max:.3}, серый 0, синий +{max:.3}; выемка {:.2} м³, насыпь {:.2} м³; общая область {:.2} м², не покрыто {:.2} м²",
            result.cut_m3, result.fill_m3, result.covered_m2, result.uncovered_m2
        ),
    ))
}
fn prepare(
    project: &Project,
    prepared: Option<&PreviewCandidate>,
    frame: &TerrainFrame,
    anchor: Point2,
    mode: TerrainView,
    window: Option<hardscape::Bounds2>,
    cancel: &CancelToken,
) -> Result<Plan, String> {
    if mode == TerrainView::Existing {
        return Ok(Plan {
            owners: vec![],
            ground: None,
            delta: None,
            ground_handle: None,
            delta_handle: None,
            remainders: vec![],
            remainder_sources: BTreeSet::new(),
            remainder_faces: BTreeSet::new(),
            note: Some("Исходная поверхность · только просмотр".into()),
        });
    }
    if mode == TerrainView::Delta {
        let result = comparison(project, prepared, cancel)?;
        let (mesh, note) = delta_mesh(&result, anchor, frame.datum)?;
        return Ok(Plan {
            owners: vec![],
            ground: None,
            delta: Some(mesh),
            ground_handle: None,
            delta_handle: None,
            remainders: vec![],
            remainder_sources: BTreeSet::new(),
            remainder_faces: BTreeSet::new(),
            note: Some(note),
        });
    }
    let mut owners = vec![];
    let mut masks = vec![];
    let mut all_masks = vec![];
    let mut near_budget = NEAR_TRIANGLE_CAP;
    let index = TinIndex::new(frame, anchor);
    if let Some(detail) = project.detail_view() {
        let raised = detail
            .assignments
            .iter()
            .filter(|a| a.elevation_reference == ElevationReference::BaseAtGrade)
            .map(|a| {
                project
                    .construction_domain(a.owner_id)
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let exposed = if raised.len() == 1 {
            raised[0].clone()
        } else if raised.is_empty() {
            MultiRegion2 { regions: vec![] }
        } else {
            geometry::v2::union(&raised).map_err(|e| e.to_string())?
        };
        for assignment in &detail.assignments {
            if cancel.is_cancelled() {
                return Err("Отменено".into());
            }
            let layout = match prepared {
                Some(PreviewCandidate::Construction(candidate))
                    if candidate.owner_id() == assignment.owner_id && window.is_none() =>
                {
                    candidate.layout().clone()
                }
                _ => project
                    .evaluate_construction(
                        assignment.owner_id,
                        window,
                        WorkLimits::default(),
                        cancel,
                    )
                    .map_err(|e| e.to_string())?,
            };
            let domain = project
                .construction_domain(assignment.owner_id)
                .map_err(|e| e.to_string())?;
            owners.push(owner_layout(
                assignment,
                &layout,
                &domain,
                &exposed,
                frame,
                &index,
                anchor,
                &mut near_budget,
                cancel,
            )?);
            if assignment.elevation_reference == ElevationReference::FinishedGrade {
                masks.push(domain.clone());
            }
            all_masks.push(domain);
        }
    }
    let ground = masked_ground(&index, anchor, &masks, cancel)?;
    let (mut remainders, remainder_sources) =
        concept_remainders(project, &index, anchor, &all_masks, cancel)?;
    let (path_remainders, remainder_faces) = path_remainders(
        project,
        &index,
        anchor,
        &all_masks,
        &owners.iter().map(|o| o.owner).collect(),
        cancel,
    )?;
    remainders.extend(path_remainders);
    Ok(Plan {
        owners,
        ground,
        delta: None,
        ground_handle: None,
        delta_handle: None,
        remainders,
        remainder_sources,
        remainder_faces,
        note: None,
    })
}

type LegacyQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut RenderLayers,
        Option<&'static DetailCanonicalFace>,
        Option<&'static DetailPath>,
        Option<&'static DetailPaving>,
        Option<&'static ConceptPart>,
        Option<&'static WetPathOwner>,
        Option<&'static ProjectGround>,
        Option<&'static MeshMaterial3d<StandardMaterial>>,
    ),
    (Without<P5SurfacePart>, Without<P5GroundPart>),
>;
fn clear(commands: &mut Commands, cache: &mut Coordinator, legacy: &mut LegacyQuery) {
    for id in std::mem::take(&mut cache.parts) {
        commands.entity(id).despawn();
    }
    for id in std::mem::take(&mut cache.hidden) {
        if let Ok((_, mut layers, ..)) = legacy.get_mut(id) {
            *layers = RenderLayers::layer(LAYER);
        }
    }
    cache.installed = None;
    cache.schematic_materials.clear();
    cache.hits = default();
    cache.replaced_owners = default();
    cache.replaced_faces = default();
}
#[allow(clippy::too_many_arguments)]
fn set_hidden(
    cache: &mut Coordinator,
    legacy: &mut LegacyQuery,
    projection: &DetailProjection,
    owners: &BTreeSet<EntityId>,
    sources: &BTreeSet<EntityId>,
    faces: &BTreeSet<project::geometry_v2::TopologyFaceId>,
    context_paths: &BTreeSet<EntityId>,
    hide_ground: bool,
) {
    for (id, mut layers, face, path, paving, concept, wet, ground, _) in legacy {
        let hide = face
            .and_then(|f| projection.canonical.faces.get(f.0))
            .is_some_and(|f| owners.contains(&f.owner) || faces.contains(&f.id))
            || path.is_some_and(|p| owners.contains(&p.0))
            || paving.is_some_and(|p| owners.contains(&p.0))
            || concept.is_some_and(|p| sources.contains(&p.id))
            || wet.is_some_and(|p| owners.contains(&p.0) || context_paths.contains(&p.0))
            || (hide_ground && ground.is_some());
        if hide {
            if *layers != RenderLayers::none() {
                *layers = RenderLayers::none();
            }
            cache.hidden.insert(id);
        }
    }
}
/// A neutral illustrative grout tone when the author has not specified a
/// joint material. This is only the color of real clipped joint triangles;
/// do not inflate seams, modify finish textures or claim a product sample.
fn legacy_finish_color(name: &str) -> Color {
    if name == "Шов: материал не задан" {
        Color::srgb_u8(96, 93, 85)
    } else {
        material_color(name)
    }
}
fn schematic(material: &ConstructionMaterial) -> bool {
    matches!(material,ConstructionMaterial::Legacy{name,..} if name.starts_with("p5-visual-concept-tint:"))
}
fn material_handle(
    material: &ConstructionMaterial,
    lighting_preview: bool,
    runtime: &mut AssetRuntime,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Result<Option<Handle<StandardMaterial>>, String> {
    match material {
        ConstructionMaterial::Legacy { name, .. } => {
            let concept = name.strip_prefix("p5-visual-concept-tint:").and_then(|s| {
                let v = s
                    .split(',')
                    .map(str::parse::<u8>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                let [r, g, b] = v.as_slice() else {
                    return None;
                };
                Some(Color::srgb_u8(*r, *g, *b))
            });
            Ok(Some(materials.add(StandardMaterial {
                base_color: concept.unwrap_or_else(|| legacy_finish_color(name)),
                unlit: concept.is_some() && !lighting_preview,
                perceptual_roughness: 0.88,
                ..default()
            })))
        }
        ConstructionMaterial::Package { identity, .. } => {
            match runtime.construction_material(identity, meshes, materials, images) {
                Ok(handle) => Ok(handle),
                Err(issue) => Err(issue),
            }
        }
    }
}
fn status(
    projection: &mut DetailProjection,
    request: Option<u64>,
    pending: bool,
    visible: bool,
    issue: Option<String>,
) {
    if pending || !visible || issue.is_some() {
        projection.detail_ready_revision = None;
    }
    projection.detail_preview = request.map(|request_id| DetailPreviewStatus {
        request_id,
        pending,
        visible,
        issue,
    });
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(in crate::spaces) fn update(
    mut commands: Commands,
    e: Res<Editor>,
    state: Res<State>,
    mut projection: ResMut<DetailProjection>,
    mut runtime: ResMut<AssetRuntime>,
    mut cache: Local<Coordinator>,
    mut legacy: LegacyQuery,
    placed: Query<(&P4PlacedPart, &Transform)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    if !projection.active || e.doc.active != Space::Detail {
        clear(&mut commands, &mut cache, &mut legacy);
        cache.wanted = None;
        cache.plan = None;
        cache.plan_key = None;
        cache.large_scale = None;
        if let Some(job) = &cache.job {
            job.cancel.cancel();
        }
        projection.detail_hits = default();
        projection.detail_replaced_owners = default();
        projection.detail_hidden_faces = default();
        projection.detail_ready_revision = None;
        return;
    }
    let prepared = candidate(&e, &state);
    let request = prepared.as_ref().map(|(serial, _)| *serial);
    let project = prepared
        .as_ref()
        .map(|(_, candidate)| candidate.preview_project())
        .unwrap_or(&e.doc.model);
    let mode = projection.terrain_view;
    let lighting_preview = super::living_lighting_preview(project, e.doc.active, &state);
    if cache.schematic_lighting != lighting_preview {
        for handle in &cache.schematic_materials {
            if let Some(mut material) = materials.get_mut(handle) {
                material.unlit = !lighting_preview;
            }
        }
        cache.schematic_lighting = lighting_preview;
    }
    let mut key = Key {
        epoch: e.load_epoch,
        revision: e.doc.model.revision(),
        request,
        library_generation: state.asset_library_generation(),
        anchor: [projection.anchor.x.to_bits(), projection.anchor.y.to_bits()],
        datum: projection.terrain.datum.to_bits(),
        mode,
        window: None,
    };
    let same_base = cache.wanted.is_some_and(|mut previous| {
        previous.window = None;
        previous == key
    });
    if !same_base {
        cache.large_scale = None;
    }
    let center = projection.ground(Vec2::splat(0.5));
    let span = projection.top.map_or_else(
        || {
            let distance = center
                .and_then(|p| projection.terrain.position(p, projection.anchor))
                .map_or(projection.camera.translation.length(), |p| {
                    p.as_vec3().distance(projection.camera.translation)
                })
                .max(0.1);
            2. * distance * (projection.fov * 0.5).tan()
        },
        |top| top.height_m,
    );
    if same_base
        && mode == TerrainView::Proposed
        && let Some(width) = cache.large_scale
    {
        key.window = cache.wanted.and_then(|k| k.window);
        if span as f64 <= width * 0.92
            && let Some(center) = center
        {
            let step = width * 0.5;
            key.window = Some([
                ((center.x - projection.anchor.x) / step).floor() as i64,
                ((center.y - projection.anchor.y) / step).floor() as i64,
            ]);
        }
    }
    if cache.wanted != Some(key) {
        if !same_base {
            clear(&mut commands, &mut cache, &mut legacy);
            projection.detail_hits = default();
            projection.detail_replaced_owners = default();
            projection.detail_hidden_faces = default();
            cache.plan = None;
            cache.plan_key = None;
            cache.unresolved = None;
        }
        if let Some(job) = &cache.job {
            job.cancel.cancel();
        }
        cache.wanted = Some(key);
        cache.issue = None;
    }
    if let Some(job) = &cache.job {
        let job_key = job.key;
        let cancelled = job.cancel.is_cancelled();
        let result = job.rx.lock().unwrap_or_else(|p| p.into_inner()).try_recv();
        match result {
            Ok(result) => {
                if cache.wanted == Some(job_key) && !cancelled {
                    match result {
                        Ok(plan) => {
                            if job_key.window.is_none() {
                                cache.large_scale = plan
                                    .owners
                                    .iter()
                                    .filter(|o| o.large && o.threshold_m > 0.)
                                    .map(|o| o.threshold_m as f64)
                                    .min_by(f64::total_cmp);
                            }
                            clear(&mut commands, &mut cache, &mut legacy);
                            cache.plan = Some(plan);
                            cache.plan_key = Some(job_key);
                        }
                        Err(issue) => {
                            if cache.plan.is_none() {
                                cache.issue = Some(issue);
                            } else {
                                info!(
                                    "P5 close-window LOD unavailable: {issue}; exact whole footprint retained"
                                );
                                cache.plan_key = Some(job_key);
                            }
                        }
                    }
                }
                cache.job = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                if cache.wanted == Some(job_key) && !cancelled {
                    cache.issue = Some("Подготовка 3D прервана".into());
                }
                cache.job = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    if cache.plan_key != Some(key) && cache.issue.is_none() && cache.job.is_none() {
        let snapshot = project.composition_worker_snapshot();
        let prepared = prepared.as_ref().map(|(_, p)| p.clone());
        let frame = projection.terrain.clone();
        let anchor = projection.anchor;
        let window = key.window.zip(cache.large_scale).map(|(cell, width)| {
            let step = width * 0.5;
            let center =
                anchor.offset((cell[0] as f64 + 0.5) * step, (cell[1] as f64 + 0.5) * step);
            hardscape::Bounds2 {
                min: center.offset(-width * 0.5, -width * 0.5),
                max: center.offset(width * 0.5, width * 0.5),
            }
        });
        let cancel = CancelToken::default();
        let worker_cancel = cancel.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let result = prepare(
                &snapshot,
                prepared.as_ref(),
                &frame,
                anchor,
                mode,
                window,
                &worker_cancel,
            );
            info!(
                "P5 native CPU prep {:.2}ms mode={mode:?}",
                started.elapsed().as_secs_f64() * 1000.
            );
            let _ = tx.send(result);
        });
        cache.job = Some(Job {
            key,
            cancel,
            rx: Mutex::new(rx),
        });
    }
    if let Some(issue) = &cache.issue {
        projection.detail_render_note = Some(issue.clone());
        status(&mut projection, request, false, false, Some(issue.clone()));
        return;
    }
    let Some(plan) = &cache.plan else {
        status(&mut projection, request, true, false, None);
        projection.detail_render_note = Some("Подготовка нативной геометрии".into());
        return;
    };
    // LOD does not re-evaluate layout or exact quantities on camera movement.
    let selection = plan
        .owners
        .iter()
        .map(|owner| {
            let was_near = cache
                .installed
                .as_ref()
                .and_then(|x| x.iter().find(|(id, _)| *id == owner.owner))
                .is_some_and(|(_, near)| *near);
            (
                owner.owner,
                owner.near.is_some()
                    && span <= owner.threshold_m * if was_near { 1.12 } else { 0.9 },
            )
        })
        .collect::<Vec<_>>();
    let owners = plan.owners.iter().map(|o| o.owner).collect::<BTreeSet<_>>();
    let sources = plan
        .owners
        .iter()
        .map(|o| o.source)
        .chain(plan.remainder_sources.iter().copied())
        .collect::<BTreeSet<_>>();
    let faces = plan.remainder_faces.clone();
    let context_paths = projection
        .canonical
        .faces
        .iter()
        .filter(|f| faces.contains(&f.id))
        .map(|f| f.owner)
        .collect::<BTreeSet<_>>();
    let hide_ground = plan.ground.is_some()
        || plan.delta.is_some()
        || plan.ground_handle.is_some()
        || plan.delta_handle.is_some();
    if cache.installed.as_ref() != Some(&selection) {
        // Only install all exact draw pieces when their actual pinned texture
        // handles are ready. Legacy/no-material is explicit schematic color.
        let mut handles = vec![];
        let mut pending = false;
        let mut unresolved = None;
        for (owner, (_, near)) in plan.owners.iter().zip(&selection) {
            for draw in if *near {
                owner.near.as_ref().unwrap()
            } else {
                &owner.far
            } {
                match material_handle(
                    &draw.material,
                    lighting_preview,
                    &mut runtime,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                ) {
                    Ok(Some(handle)) => handles.push((handle, false)),
                    Ok(None) => pending = true,
                    Err(issue) => {
                        unresolved = Some(issue);
                        handles.push((
                            materials.add(StandardMaterial {
                                base_color: Color::srgb(0.9, 0.12, 0.65),
                                unlit: true,
                                ..default()
                            }),
                            true,
                        ));
                    }
                }
            }
        }
        let original_path_materials = legacy
            .iter_mut()
            .filter_map(|(_, _, face, _, _, _, _, _, mat)| {
                Some((projection.canonical.faces.get(face?.0)?.id, mat?.0.clone()))
            })
            .collect::<BTreeMap<_, _>>();
        for draw in &plan.remainders {
            if let Some(handle) = draw
                .context_face
                .and_then(|id| original_path_materials.get(&id))
            {
                handles.push((handle.clone(), false));
                continue;
            }
            match material_handle(
                &draw.material,
                lighting_preview,
                &mut runtime,
                &mut meshes,
                &mut materials,
                &mut images,
            ) {
                Ok(Some(handle)) => handles.push((handle, false)),
                Ok(None) => pending = true,
                Err(issue) => {
                    unresolved = Some(issue);
                    handles.push((
                        materials.add(StandardMaterial {
                            base_color: Color::srgb(0.9, 0.12, 0.65),
                            unlit: true,
                            ..default()
                        }),
                        true,
                    ));
                }
            }
        }
        if pending {
            projection.detail_hits = cache.hits.clone();
            projection.detail_replaced_owners = cache.replaced_owners.clone();
            projection.detail_hidden_faces = cache.replaced_faces.clone();
            projection.detail_render_note =
                Some("Подготовка закреплённых PBR-карт покрытия".into());
            status(&mut projection, request, true, false, None);
            return;
        }
        // Capture ground material before clearing previous overlay entities.
        let ground_material = legacy
            .iter_mut()
            .find_map(|(_, _, _, _, _, _, _, ground, mat)| Some((ground?.clone(), mat?.0.clone())));
        let mut draws = Vec::new();
        let mut schematic_materials = vec![];
        let mut hits = BTreeMap::<EntityId, Arc<Vec<[DVec3; 3]>>>::new();
        let mut handles = handles.into_iter();
        let plan = cache.plan.as_mut().expect("plan ready");
        for (owner, (_, near)) in plan.owners.iter_mut().zip(&selection) {
            hits.insert(
                owner.owner,
                if *near {
                    owner.near_hits.as_ref().unwrap().clone()
                } else {
                    owner.far_hits.clone()
                },
            );
            for draw in if *near {
                owner.near.as_mut().unwrap()
            } else {
                &mut owner.far
            } {
                let mesh = draw
                    .handle
                    .get_or_insert_with(|| {
                        meshes.add(draw.mesh.take().expect("one native mesh upload"))
                    })
                    .clone();
                let (handle, diagnostic) = handles.next().expect("one material per draw");
                draws.push((
                    draw.owner,
                    *near,
                    draw.tops.len(),
                    mesh,
                    handle,
                    true,
                    if diagnostic {
                        None
                    } else {
                        draw.material.package_identity().cloned()
                    },
                    if diagnostic || draw.vertical {
                        None
                    } else {
                        mapping(&draw.material).cloned()
                    },
                    diagnostic,
                ));
            }
        }
        for draw in &mut plan.remainders {
            if draw.context_face.is_some() {
                let entry = hits.entry(draw.owner).or_insert_with(|| Arc::new(vec![]));
                Arc::make_mut(entry).extend(draw.tops.iter().copied());
            }
            let mesh = draw
                .handle
                .get_or_insert_with(|| {
                    meshes.add(draw.mesh.take().expect("one native remainder upload"))
                })
                .clone();
            let (handle, diagnostic) = handles.next().expect("remainder material");
            if !diagnostic && schematic(&draw.material) {
                schematic_materials.push(handle.clone());
            }
            draws.push((
                draw.owner,
                false,
                draw.tops.len(),
                mesh,
                handle,
                draw.context_face.is_some(),
                None,
                None,
                diagnostic,
            ));
        }
        if plan.ground_handle.is_none()
            && let Some(mesh) = plan.ground.take()
        {
            plan.ground_handle = Some(meshes.add(mesh));
        }
        if plan.delta_handle.is_none()
            && let Some(mesh) = plan.delta.take()
        {
            plan.delta_handle = Some(meshes.add(mesh));
        }
        let ground = plan.ground_handle.clone();
        let delta = plan.delta_handle.clone();
        clear(&mut commands, &mut cache, &mut legacy);
        cache.schematic_materials = schematic_materials;
        for (owner, near, triangles, mesh, material, pickable, package, mapping, diagnostic) in
            draws
        {
            cache.parts.push(
                commands
                    .spawn((
                        Name::new(format!(
                            "P5 native surface {} {}",
                            owner,
                            if near {
                                "exact units/joints"
                            } else {
                                "whole footprint LOD or clipped context"
                            }
                        )),
                        P5SurfacePart {
                            owner,
                            near,
                            triangles,
                            pickable,
                            package,
                            mapping,
                            diagnostic,
                        },
                        Mesh3d(mesh),
                        MeshMaterial3d(material),
                        Transform::IDENTITY,
                        RenderLayers::layer(LAYER),
                    ))
                    .id(),
            );
        }
        if let (Some(mesh), Some((ground, material))) = (ground, ground_material)
            && meshes.get(&mesh).is_some_and(|m| m.count_vertices() > 0)
        {
            cache.parts.push(
                commands
                    .spawn((
                        Name::new("P5 authoritative TIN visual mask"),
                        P5GroundPart,
                        ground,
                        Mesh3d(mesh),
                        MeshMaterial3d(material),
                        Transform::IDENTITY,
                        RenderLayers::layer(LAYER),
                    ))
                    .id(),
            );
        }
        if let Some(mesh) = delta {
            cache.parts.push(
                commands
                    .spawn((
                        Name::new("P5 actual common TIN signed delta"),
                        P5GroundPart,
                        Mesh3d(mesh),
                        MeshMaterial3d(materials.add(StandardMaterial {
                            base_color: Color::WHITE,
                            unlit: true,
                            ..default()
                        })),
                        Transform::IDENTITY,
                        RenderLayers::layer(LAYER),
                    ))
                    .id(),
            );
        }
        cache.hits = Arc::new(hits);
        cache.replaced_owners = Arc::new(owners.clone());
        cache.replaced_faces = Arc::new(faces.clone());
        cache.installed = Some(selection.clone());
        cache.unresolved = unresolved;
        for (owner, (_, near)) in cache
            .plan
            .as_ref()
            .expect("plan")
            .owners
            .iter()
            .zip(&selection)
        {
            let hits = if *near {
                owner.near_hits.as_ref().unwrap()
            } else {
                &owner.far_hits
            };
            info!(
                "P5_OWNER_COVERAGE id={} near={} partial={} exact_triangles={} authored_m2={:.9} retained_m2={:.9} omitted_m2={:.9}",
                owner.owner,
                near,
                owner.near_partial,
                hits.len(),
                owner.expected,
                top_area(hits),
                (owner.expected - top_area(hits)).max(0.)
            );
        }
    }
    set_hidden(
        &mut cache,
        &mut legacy,
        &projection,
        &owners,
        &sources,
        &faces,
        &context_paths,
        hide_ground,
    );
    projection.detail_hits = cache.hits.clone();
    projection.detail_replaced_owners = cache.replaced_owners.clone();
    projection.detail_hidden_faces = cache.replaced_faces.clone();
    let plan = cache.plan.as_ref().expect("installed");
    let area = plan.owners.iter().map(|o| o.expected).sum::<f64>();
    let missing = plan.owners.iter().map(|o| o.missing).sum::<f64>();
    let near_count = selection.iter().filter(|(_, near)| *near).count();
    let partial_count = plan
        .owners
        .iter()
        .zip(&selection)
        .filter(|(o, (_, near))| *near && o.near_partial)
        .count();
    let note=plan.note.clone().or_else(||(!selection.is_empty()).then(||format!("3D: {near_count}/{} раскрой вблизи (окон: {partial_count}); остальное — точная граница, упрощённый LOD. Площадь {:.2} м²; материал швов условный",selection.len(),area)));
    projection.detail_render_note = cache.unresolved.clone().or(note).or_else(|| {
        (state.terrain_view() != projection.terrain_view)
            .then_some("Нет исходной поверхности для сравнения".into())
    });
    let changed_assets = project
        .detailed_assets()
        .filter(|(id, _)| e.doc.model.record(*id) != project.record(*id))
        .map(|(id, _)| id)
        .collect::<BTreeSet<_>>();
    let array_pending = matches!(
        prepared.as_ref().map(|(_, c)| c),
        Some(PreviewCandidate::Array(_) | PreviewCandidate::Alignment(_))
    ) && changed_assets
        .iter()
        .any(|id| !placed.iter().any(|(p, _)| p.id == *id && !p.diagnostic));
    let unresolved = cache.unresolved.clone().or_else(|| {
        prepared
            .as_ref()
            .filter(|(_, c)| !c.can_apply())
            .map(|_| "Конфликт расстановки: применение недоступно".into())
    });
    let issue = unresolved.or_else(|| {
        (array_pending
            && changed_assets.iter().any(|id| {
                matches!(
                    runtime.availability(
                        *id,
                        project
                            .pinned_asset(*id)
                            .map_or("", |pin| pin.identity.package_sha256.as_str())
                    ),
                    AssetAvailability::Missing
                        | AssetAvailability::Invalid(_)
                        | AssetAvailability::Unsupported(_)
                )
            }))
        .then_some("Не удалось подготовить закреплённую модель МАФ".into())
    });
    // The same native P4 renderer runs before this system. A committed
    // scene is not ready until every visible pinned MAF has its exact current
    // world pose and verified package mesh (or an explicitly unavailable
    // diagnostic at that pose). Existing/Δ intentionally hide design MAF.
    let mut maf_pending = false;
    let mut maf_unresolved = 0usize;
    if mode == TerrainView::Proposed {
        let scene = scene_project(&e, prepared.as_ref());
        for (id, asset) in scene.detailed_assets() {
            let Some(pin) = scene.pinned_asset(id) else {
                continue;
            };
            let Some((_, base)) = projection.asset_bounds.get(&id) else {
                continue;
            }; // explicit outside TIN omission
            let availability = runtime.availability(id, &pin.identity.package_sha256);
            let diagnostic = match availability {
                AssetAvailability::Ready => false,
                AssetAvailability::Pending => {
                    maf_pending = true;
                    continue;
                }
                AssetAvailability::Missing
                | AssetAvailability::Invalid(_)
                | AssetAvailability::Unsupported(_) => {
                    maf_unresolved += 1;
                    true
                }
            };
            let yaw = Quat::from_rotation_y(asset.yaw_deg.to_radians() as f32);
            let visible = placed.iter().any(|(part, transform)| {
                part.id == id
                    && part.package_sha256 == pin.identity.package_sha256
                    && part.diagnostic == diagnostic
                    && transform.translation.distance(base.as_vec3()) < 1e-4
                    && transform.rotation.dot(yaw).abs() > 1. - 1e-5
            });
            if !visible {
                maf_pending = true;
            }
        }
    }
    if maf_unresolved > 0 && request.is_none() {
        let maf_note = format!(
            "МАФ: {maf_unresolved} недоступных пакетов · показаны диагностические габариты"
        );
        projection.detail_render_note = Some(
            projection
                .detail_render_note
                .as_ref()
                .map_or(maf_note.clone(), |note| format!("{note}; {maf_note}")),
        );
    }
    // P6 actual mesh/package/light readiness is scheduled before this gate.
    let issue = issue.or_else(|| projection.living_status.issue.clone());
    let living_pending = projection.living_status.pending;
    let living_note = projection
        .living_status
        .note
        .clone()
        .or_else(|| projection.living_status.issue.clone());
    if let Some(note) = living_note {
        projection.detail_render_note = Some(
            projection
                .detail_render_note
                .as_ref()
                .map_or(note.clone(), |old| format!("{old}; {note}")),
        );
    }
    let ready = !array_pending && !maf_pending && !living_pending && issue.is_none();
    let pending = (array_pending || maf_pending || living_pending) && issue.is_none();
    let log = (request, pending, ready, issue.clone());
    status(&mut projection, request, pending, ready, issue);
    projection.detail_ready_revision = (ready
        || request.is_none() && !pending && !maf_pending && !living_pending)
        .then_some(e.doc.model.revision());
    if cache.last_log.as_ref() != Some(&log) {
        cache.last_log = Some(log);
        info!(
            "P5_NATIVE_DETAIL request={:?} owners={} near={} plan_m2={area:.6} max_loss_m2={missing:.8} actual_tin={} arrays_pending={array_pending}",
            request,
            selection.len(),
            near_count,
            projection.terrain.tin.is_some()
        );
    }
}

/// Actual GPU-bound mesh payload witness (not a screenshot or GPU FPS claim).
/// Enabled in native headless/desktop QA with P5_NATIVE_RENDER_QA=1.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(in crate::spaces) fn native_witness(
    projection: Res<DetailProjection>,
    runtime: Res<AssetRuntime>,
    parts: Query<(
        &P5SurfacePart,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
        &Transform,
    )>,
    meshes: Res<Assets<Mesh>>,
    materials: Res<Assets<StandardMaterial>>,
    images: Res<Assets<Image>>,
    mut previous: Local<Option<Vec<(EntityId, bool, usize, String)>>>,
) {
    if std::env::var_os("P5_NATIVE_RENDER_QA").is_none()
        || !projection.active
        || projection.detail_ready_revision.is_none()
    {
        return;
    }
    let mut fingerprint = parts
        .iter()
        .map(|(part, mesh, _, _)| {
            (
                part.owner,
                part.near,
                part.triangles,
                format!("{:?}", mesh.0.id()),
            )
        })
        .collect::<Vec<_>>();
    fingerprint.sort();
    if previous.as_ref() == Some(&fingerprint) {
        return;
    }
    let mut actual = BTreeMap::<EntityId, Vec<[[u32; 3]; 3]>>::new();
    let mut triangles = 0usize;
    let mut diagnostic_parts = 0usize;
    let mut uv_records = Vec::new();
    let export = std::env::var_os("P5_NATIVE_UV_QA_OUT");
    for (part, mesh, material, transform) in &parts {
        use bevy::mesh::VertexAttributeValues as V;
        let mesh = meshes.get(&mesh.0).expect("actual P5 native mesh");
        let Some(V::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
            panic!("P5 positions missing");
        };
        let Some(V::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
            panic!("P5 UV missing");
        };
        assert_eq!(positions.len(), uv.len());
        assert_eq!(positions.len(), part.triangles * 3);
        assert_eq!(*transform, Transform::IDENTITY);
        if part.diagnostic {
            diagnostic_parts += 1;
            assert!(part.package.is_none());
        }
        if let Some(identity) = &part.package {
            runtime.verify_construction_material(
                identity,
                materials.get(&material.0).unwrap(),
                &images,
            );
            if export.is_some()
                && let Some(mapping) = &part.mapping
            {
                let sample=positions.iter().zip(uv).take(48).map(|(pos,uv)|{
                    let point=DVec3::from_array(pos.map(f64::from));
                    let expected=map_uv(point,projection.anchor,Some(mapping));
                    let repeat_offset=[expected[0]-f64::from(uv[0]),expected[1]-f64::from(uv[1])];
                    serde_json::json!({"world_xy":[projection.anchor.x+point.x,projection.anchor.y-point.z],"local_xyz":pos,"uv0":uv,"integer_repeat_offset":repeat_offset})
                }).collect::<Vec<_>>();
                uv_records.push(serde_json::json!({"owner_id":part.owner,"near":part.near,"triangles":part.triangles,"identity":identity,"mapping":mapping,"texture_roles":runtime.construction_texture_witness(identity),"samples":sample}));
            }
        }
        if part.pickable {
            let target = actual.entry(part.owner).or_default();
            for t in positions.as_chunks::<3>().0 {
                let mut bits = t.map(|p| p.map(f32::to_bits));
                bits.sort();
                target.push(bits);
            }
        }
        triangles += part.triangles;
    }
    for (owner, actual) in &mut actual {
        let expected = projection
            .detail_hits
            .get(owner)
            .expect("actual P5 pick triangles");
        let mut expected = expected
            .iter()
            .map(|t| {
                let mut bits = t.map(|p| p.as_vec3().to_array().map(f32::to_bits));
                bits.sort();
                bits
            })
            .collect::<Vec<_>>();
        expected.sort();
        actual.sort();
        assert_eq!(
            actual.as_slice(),
            expected.as_slice(),
            "P5 renderer/ray native triangle data differs for owner {owner}"
        );
    }
    assert_eq!(actual.len(), projection.detail_hits.len());
    if let Some(path) = export
        && !uv_records.is_empty()
    {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("explicit P5 QA UV output");
        serde_json::to_writer(&mut file,&serde_json::json!({"revision":projection.detail_ready_revision,"anchor":projection.anchor,"datum":projection.terrain.datum,"actual_tin":projection.terrain.tin.is_some(),"draws":uv_records})).unwrap();
        writeln!(file).unwrap();
    }
    info!(
        "P5_NATIVE_MESH_WITNESS owners={} actual_triangles={} unresolved_material_parts={} exact mesh/ray and resolved P4 material textures verified",
        actual.len(),
        triangles,
        diagnostic_parts
    );
    *previous = Some(fingerprint);
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::detail::{ConstructionLayer, LayerId, LayerRole, ScaleProvenance};
    use terrain::{Sample, TerrainSource};
    fn site() -> (Point2, TerrainFrame, MultiRegion2) {
        let anchor = Point2::new(500_000., 6_000_000.);
        let source = TerrainSource {
            samples: vec![
                (0., 0., 100.),
                (10., 0., 101.),
                (10., 10., 103.),
                (0., 10., 102.),
            ]
            .into_iter()
            .map(|(x, y, elevation)| Sample {
                at: anchor.offset(x, y),
                elevation,
            })
            .collect(),
            breaklines: vec![vec![0, 2]],
        };
        let region = Region2 {
            outer: [(0., 0.), (8., 0.), (8., 6.), (4., 6.), (4., 4.), (0., 4.)]
                .map(|(x, y)| anchor.offset(x, y))
                .to_vec(),
            holes: vec![
                [(1., 1.), (1., 2.), (2., 2.), (2., 1.)]
                    .map(|(x, y)| anchor.offset(x, y))
                    .to_vec(),
            ],
        };
        (
            anchor,
            TerrainFrame::from_tin(Arc::new(source.build().unwrap())),
            MultiRegion2 {
                regions: vec![region],
            },
        )
    }
    fn recipe(anchor: Point2) -> hardscape::LayoutRecipe {
        hardscape::LayoutRecipe {
            kind: LayoutKind::Unit,
            pattern: Some(hardscape::LayPattern::RunningBond),
            format_mm: Some([400., 200.]),
            joint_mm: Some(5.),
            origin: anchor,
            rotation_deg: 17.,
            bond_fraction: 0.5,
            edging: Some(hardscape::EdgeSpec {
                width_mm: 150.,
                include_holes: true,
            }),
        }
    }
    #[test]
    fn actual_cut_joint_edge_tin_and_window_remainder_close_exactly() {
        let (anchor, frame, domain) = site();
        let index = TinIndex::new(&frame, anchor);
        let recipe = recipe(anchor);
        let assignment = ConstructionAssignment {
            owner_id: 10,
            source_id: 9,
            layout: recipe.clone(),
            layers: vec![ConstructionLayer {
                id: LayerId(1),
                role: LayerRole::Finish,
                thickness_mm: 60.,
                material: legacy("Камень"),
            }],
            edge_material: Some(legacy("Борт")),
            elevation_reference: ElevationReference::FinishedGrade,
            spare_percent: None,
        };
        for preview in [
            None,
            Some(hardscape::Bounds2 {
                min: anchor.offset(1.5, 0.5),
                max: anchor.offset(5., 3.),
            }),
        ] {
            let output = hardscape::evaluate_layout(
                &hardscape::LayoutInput {
                    domain: domain.clone(),
                    recipe: recipe.clone(),
                    top_thickness_mm: 60.,
                    layer_thicknesses_mm: vec![],
                    spare_percent: None,
                    preview,
                },
                WorkLimits::default(),
                &CancelToken::default(),
            )
            .unwrap();
            let mut budget = NEAR_TRIANGLE_CAP;
            let draw = owner_layout(
                &assignment,
                &output,
                &domain,
                &domain,
                &frame,
                &index,
                anchor,
                &mut budget,
                &CancelToken::default(),
            )
            .unwrap();
            let exact = draw
                .near_hits
                .as_ref()
                .expect("actual clipped near tiles/joints + far remainder");
            assert!((top_area(exact) - domain.area_m2()).abs() <= AREA_CAP);
            assert_eq!(draw.near_partial, preview.is_some());
            assert!((top_area(&draw.far_hits) - domain.area_m2()).abs() <= AREA_CAP);
            for triangle in exact.iter() {
                for p in triangle {
                    let at = anchor.offset(p.x, -p.z);
                    assert!((p.y - frame.elevation(at).unwrap()).abs() < 1e-7);
                }
                let centroid = (triangle[0] + triangle[1] + triangle[2]) / 3.;
                assert!(domain.regions[0].contains(anchor.offset(centroid.x, -centroid.z)));
            }
            assert!(draw.near.as_ref().unwrap().len() >= 3);
        }
        let ground = masked_ground(
            &index,
            anchor,
            std::slice::from_ref(&domain),
            &CancelToken::default(),
        )
        .unwrap()
        .unwrap();
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) =
            ground.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!()
        };
        let area = positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| top_area(&[t.map(|p| DVec3::from_array(p.map(f64::from)))]))
            .sum::<f64>();
        assert!((area + domain.area_m2() - 100.).abs() < 1e-4);
    }
    #[test]
    fn raised_assembly_exposes_outer_hole_layers_but_not_shared_wall() {
        let (anchor, frame, domain) = site();
        let index = TinIndex::new(&frame, anchor);
        let assignment = ConstructionAssignment {
            owner_id: 1,
            source_id: 1,
            layout: recipe(anchor),
            layers: vec![
                ConstructionLayer {
                    id: LayerId(1),
                    role: LayerRole::Finish,
                    thickness_mm: 60.,
                    material: legacy("Финиш"),
                },
                ConstructionLayer {
                    id: LayerId(2),
                    role: LayerRole::Base,
                    thickness_mm: 140.,
                    material: legacy("Основание"),
                },
            ],
            edge_material: None,
            elevation_reference: ElevationReference::BaseAtGrade,
            spare_percent: None,
        };
        let walls = raised_wall_draws(
            &assignment,
            &domain,
            &domain,
            &frame,
            &index,
            anchor,
            &CancelToken::default(),
        )
        .unwrap();
        assert_eq!(walls.len(), 2);
        assert!(walls.iter().all(|d| d.vertical && !d.tops.is_empty()));
        assert!(
            walls
                .iter()
                .flat_map(|d| &d.tops)
                .all(|t| top_area(&[*t]) < 1e-10)
        );
        let upper = walls[1]
            .tops
            .iter()
            .flatten()
            .map(|p| p.y - frame.elevation(anchor.offset(p.x, -p.z)).unwrap())
            .fold(0., f64::max);
        assert!((upper - 0.2).abs() < 1e-8);
        // Adjacent rectangles share a full edge. Union perimeter must omit
        // the coincident wall; no hidden duplicate internal layer side.
        let r = |x: f64| MultiRegion2 {
            regions: vec![Region2 {
                outer: [(x, 0.), (x + 2., 0.), (x + 2., 2.), (x, 2.)]
                    .map(|(x, y)| anchor.offset(x, y))
                    .to_vec(),
                holes: vec![],
            }],
        };
        let a = r(0.);
        let b = r(2.);
        let union = geometry::v2::union(&[a.clone(), b]).unwrap();
        let length = exposed_ring_segments(&a, &union)
            .iter()
            .map(|[a, b]| a.distance(*b))
            .sum::<f64>();
        assert!((length - 6.).abs() < 1e-7);
    }
    #[test]
    fn unspecified_joint_color_is_neutral_and_scoped_to_real_grout() {
        assert_eq!(
            legacy_finish_color("Шов: материал не задан"),
            Color::srgb_u8(96, 93, 85),
        );
        assert_eq!(legacy_finish_color("Гранит"), material_color("Гранит"));
        assert_eq!(
            legacy_finish_color("Условная кромка"),
            material_color("Условная кромка"),
        );
    }
    #[test]
    fn metric_uv_rotation_and_actual_f64_anchor_are_independent_of_tile_format() {
        let anchor = Point2::new(500_000., 6_000_000.);
        let map = MaterialMapping {
            repeat_m: [0.5, 0.25],
            origin_xy: anchor,
            rotation_deg: 90.,
            scale_provenance: ScaleProvenance::UserAssumption,
        };
        assert_eq!(map_uv(DVec3::ZERO, anchor, Some(&map)), [0., 0.]);
        let u = map_uv(DVec3::new(1., 0.25, 0.), anchor, Some(&map));
        assert!(u[0].abs() < 1e-12 && (u[1] + 4.).abs() < 1e-12);
        let v = map_uv(DVec3::new(0., 0.25, -1.), anchor, Some(&map));
        assert!((v[0] - 2.).abs() < 1e-12 && v[1].abs() < 1e-12);
        let mesh = mesh_from_tops(
            &[[
                DVec3::ZERO,
                DVec3::new(1., 0.25, 0.),
                DVec3::new(0., 0.25, -1.),
            ]],
            anchor,
            Some(&map),
        )
        .unwrap();
        assert_eq!(mesh.count_vertices(), 3);
        assert!(mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_some());
    }
}
