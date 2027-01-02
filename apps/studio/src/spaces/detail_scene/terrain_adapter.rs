//! Render-only projection of the authoritative f64 TIN. Geometry, picking and
//! draped surfaces all use the same local datum and triangle interpolation.
//! No procedural hills or extrapolation are introduced into an authored site.
use super::{DetailRay, local64};
use bevy::{
    asset::RenderAssetUsages,
    math::{DVec2, DVec3},
    mesh::Indices,
    prelude::*,
    render::render_resource::PrimitiveTopology,
};
use geometry::{Point2, polygon_area, triangulate};
use std::sync::Arc;
use terrain::Tin;

#[derive(Clone, Debug, Default)]
pub(super) struct TerrainFrame {
    pub tin: Option<Arc<Tin>>,
    pub datum: f64,
}
impl TerrainFrame {
    pub fn from_tin(tin: Arc<Tin>) -> Self {
        let datum = tin.samples.first().map_or(0., |s| s.elevation);
        Self {
            tin: Some(tin),
            datum,
        }
    }
    /// Local render Y. None outside a real survey/design TIN. A project
    /// without any terrain explicitly uses its horizontal reference datum.
    pub fn elevation(&self, point: Point2) -> Option<f64> {
        if let Some(tin) = &self.tin {
            tin.sample(point).map(|s| s.elevation - self.datum)
        } else {
            point.finite().then_some(0.)
        }
    }
    pub fn position(&self, p: Point2, anchor: Point2) -> Option<DVec3> {
        let mut v = local64(p, anchor);
        v.y = self.elevation(p)?;
        v.is_finite().then_some(v)
    }
    pub fn faces(&self, anchor: Point2) -> impl Iterator<Item = [DVec3; 3]> + '_ {
        self.tin.iter().flat_map(move |tin| {
            tin.triangles.iter().map(move |t| {
                t.map(|i| {
                    let s = tin.samples[i];
                    let mut p = local64(s.at, anchor);
                    p.y = s.elevation - self.datum;
                    p
                })
            })
        })
    }
    pub fn ground_hit(&self, ray: DetailRay, anchor: Point2) -> Option<f64> {
        if self.tin.is_some() {
            self.faces(anchor)
                .filter_map(|t| ray_triangle(ray, t))
                .min_by(f64::total_cmp)
        } else {
            (ray.direction.y.abs() >= 1e-8)
                .then_some(-ray.origin.y / ray.direction.y)
                .filter(|t| t.is_finite() && *t >= 0.)
        }
    }
    pub fn path_mesh(&self, path: &terrain::PathDesign, anchor: Point2) -> Option<Mesh> {
        self.path_mesh_impl(path, anchor, false).0
    }
    /// Native concept path axes may end at the surveyed boundary. Draw only
    /// the intersection of their width-aware ribbon with actual TIN faces.
    /// The caller reports any partial or omitted visual footprint explicitly.
    pub fn concept_path_mesh(
        &self,
        path: &terrain::PathDesign,
        anchor: Point2,
    ) -> (Option<Mesh>, bool) {
        self.path_mesh_impl(path, anchor, true)
    }
    fn path_mesh_impl(
        &self,
        path: &terrain::PathDesign,
        anchor: Point2,
        partial: bool,
    ) -> (Option<Mesh>, bool) {
        let Some(first) = path.axis.first() else {
            return (None, true);
        };
        // All native network segments share survey/project-space texture
        // origin, so overlapping junctions do not introduce mismatched UVs.
        let uv_anchor = if partial {
            DVec3::ZERO
        } else {
            local64(*first, anchor)
        };
        let triangles = if partial {
            terrain::native_path_triangles(path)
        } else {
            match &self.tin {
                Some(tin) => terrain::drape_path(tin, path, 0.75),
                None => terrain::path_ribbon(path, 0.75),
            }
            .map(|ribbon| {
                ribbon
                    .triangles
                    .iter()
                    .map(|indices| indices.map(|i| ribbon.vertices[i].at))
                    .collect()
            })
        };
        let Ok(triangles) = triangles else {
            return (None, true);
        };
        let faces: Vec<_> = self.faces(anchor).collect();
        let mut mesh = Geometry::default();
        let mut tops = Vec::new();
        let mut clipped = false;
        for triangle in triangles {
            let subject = triangle.map(|p| xz(local64(p, anchor)));
            let expected = area2(subject[0], subject[1], subject[2]).abs() * 0.5;
            if expected <= 1e-12 {
                continue;
            }
            tops.clear();
            if self.tin.is_some() {
                // Split at actual TIN faces, not a straight interpolation
                // across the path sides (which can intersect a terrain ridge).
                clip_top(subject, &faces, &mut tops);
                if (top_area(&tops) - expected).abs() > 1e-7 * expected.max(1.) {
                    clipped = true;
                    if !partial {
                        return (None, true);
                    }
                }
            } else {
                tops.push(subject.map(|p| DVec3::new(p.x, 0., p.y)));
            }
            for tri in &tops {
                let tri = tri.map(|p| p + DVec3::Y * 0.025);
                let uv = tri.map(|p| [(p.x - uv_anchor.x) as f32, (p.z - uv_anchor.z) as f32]);
                mesh.triangle(tri, uv, true);
            }
        }
        (mesh.finish(true), clipped)
    }
    pub fn mesh(&self, anchor: Point2) -> Option<Mesh> {
        let tin = self.tin.as_ref()?;
        let uv_anchor = local64(tin.samples.first()?.at, anchor);
        let mut mesh = Geometry::default();
        for tri in self.faces(anchor) {
            // Fixed survey-space texture origin, not current focus/camera anchor.
            let tx = tri.map(|v| {
                [
                    ((v.x - uv_anchor.x) * 0.52) as f32,
                    ((v.z - uv_anchor.z) * 0.52) as f32,
                ]
            });
            mesh.triangle(tri, tx, true);
        }
        mesh.finish(true)
    }
}

pub(super) fn ray_triangle(ray: DetailRay, [a, b, c]: [DVec3; 3]) -> Option<f64> {
    let u = b - a;
    let v = c - a;
    let p = ray.direction.cross(v);
    let det = u.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = det.recip();
    let d = ray.origin - a;
    let s = d.dot(p) * inv;
    if !(-1e-9..=1. + 1e-9).contains(&s) {
        return None;
    }
    let q = d.cross(u);
    let t = ray.direction.dot(q) * inv;
    if t < -1e-9 || s + t > 1. + 1e-9 {
        return None;
    }
    let depth = v.dot(q) * inv;
    (depth.is_finite() && depth >= 0.).then_some(depth)
}

fn xz(v: DVec3) -> DVec2 {
    DVec2::new(v.x, v.z)
}
fn cross(a: DVec2, b: DVec2) -> f64 {
    a.perp_dot(b)
}
fn area2(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    cross(b - a, c - a)
}
pub(super) fn height_on(face: [DVec3; 3], p: DVec2) -> DVec3 {
    let [a, b, c] = face;
    let d = cross(xz(b - a), xz(c - a));
    let s = cross(p - xz(a), xz(c - a)) / d;
    let t = cross(xz(b - a), p - xz(a)) / d;
    DVec3::new(p.x, a.y + s * (b.y - a.y) + t * (c.y - a.y), p.y)
}
fn overlaps(a: [DVec2; 3], b: [DVec2; 3]) -> bool {
    let span = |t: [DVec2; 3]| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
    let (a0, a1) = span(a);
    let (b0, b1) = span(b);
    a0.x <= b1.x && a1.x >= b0.x && a0.y <= b1.y && a1.y >= b0.y
}
fn clip_triangle(subject: [DVec2; 3], clip: [DVec2; 3]) -> Vec<DVec2> {
    if !overlaps(subject, clip) {
        return vec![];
    }
    let sign = area2(clip[0], clip[1], clip[2]).signum();
    let mut pts = subject.to_vec();
    for i in 0..3 {
        if pts.is_empty() {
            break;
        }
        let a = clip[i];
        let b = clip[(i + 1) % 3];
        let edge = b - a;
        let old = std::mem::take(&mut pts);
        let mut start = *old.last().unwrap();
        let mut ds = sign * cross(edge, start - a);
        let eps = 1e-11 * edge.length().max(1.);
        for end in old {
            let de = sign * cross(edge, end - a);
            let start_in = ds >= -eps;
            let end_in = de >= -eps;
            if start_in != end_in {
                let den = ds - de;
                if den.abs() > 1e-20 {
                    pts.push(start + (end - start) * (ds / den).clamp(0., 1.));
                }
            }
            if end_in {
                pts.push(end);
            }
            start = end;
            ds = de;
        }
    }
    pts.dedup_by(|a, b| a.distance_squared(*b) < 1e-20);
    pts
}
/// Shared exact top-surface tessellation for paths and designed pavings.
pub(super) fn clip_top(subject: [DVec2; 3], faces: &[[DVec3; 3]], tops: &mut Vec<[DVec3; 3]>) {
    for face in faces {
        let polygon = clip_triangle(subject, face.map(xz));
        if polygon.len() < 3 {
            continue;
        }
        for i in 1..polygon.len() - 1 {
            let p = [polygon[0], polygon[i], polygon[i + 1]];
            if area2(p[0], p[1], p[2]).abs() > 1e-12 {
                tops.push(p.map(|p| height_on(*face, p)));
            }
        }
    }
}
pub(super) fn top_area(tops: &[[DVec3; 3]]) -> f64 {
    tops.iter()
        .map(|t| area2(xz(t[0]), xz(t[1]), xz(t[2])).abs() * 0.5)
        .sum()
}

/// Same-plane visual retessellation: P2 author triangulation is already valid,
/// but clipping thousands of long, narrow triangles independently can create
/// a great many artificial internal seams on a single TIN triangle. Their
/// f32-collapsed area can exceed the strict whole-network loss budget.
/// Recover the topology of the actual region∩TIN plane, restore EVERY
/// topology vertex to an exact source/TIN boundary vertex or intersection,
/// and triangulate that boundary itself. Never send overlay-grid coordinates
/// or change source/TIN geometry. Failed proof leaves the original f64
/// clipped triangles unchanged, for the existing strict precision gate.
fn retessellate_tin_plane(
    source: &geometry::v2::MultiRegion2,
    face: [DVec3; 3],
    original: &[[DVec3; 3]],
    lost_before: f64,
    snap_limit: f64,
) -> Option<Vec<[DVec3; 3]>> {
    use geometry::v2::{MultiRegion2, Region2};
    let clip = MultiRegion2 {
        regions: vec![Region2 {
            outer: face.map(|p| Point2::new(p.x, p.z)).to_vec(),
            holes: vec![],
        }],
    };
    let overlay = geometry::v2::intersection(source, &clip).ok()?;
    if overlay.regions.is_empty() {
        return None;
    }
    let plane = face.map(xz);
    let mut segments = Vec::new();
    // The exact TIN edges (including vertices) and exact original boundary
    // segments clipped to this actual plane. Source coordinates are local
    // f64 only; no secondary float/grid snapping of the authoring model.
    for i in 0..3 {
        segments.push([plane[i], plane[(i + 1) % 3]]);
    }
    for region in &source.regions {
        for ring in std::iter::once(&region.outer).chain(region.holes.iter()) {
            for i in 0..ring.len() {
                let a = DVec2::new(ring[i].x, ring[i].y);
                let b = DVec2::new(ring[(i + 1) % ring.len()].x, ring[(i + 1) % ring.len()].y);
                if let Some([lo, hi]) = segment_interval(a, b, plane) {
                    let at = |t| {
                        if t == 0. {
                            a
                        } else if t == 1. {
                            b
                        } else {
                            a + (b - a) * t
                        }
                    };
                    segments.push([at(lo), at(hi)]);
                }
            }
        }
    }
    let vertices = segments.iter().flatten().copied().collect::<Vec<_>>();
    let restore = |ring: &[Point2]| -> Option<Vec<Point2>> {
        let mut exact = Vec::with_capacity(ring.len());
        for p in ring {
            let wanted = DVec2::new(p.x, p.y);
            let nearest = vertices.iter().copied().min_by(|a, b| {
                a.distance_squared(wanted)
                    .total_cmp(&b.distance_squared(wanted))
            })?;
            // The overlay is for topology ONLY. If an output vertex is not
            // identifiable as an exact source/TIN boundary intersection,
            // fail closed rather than use the overlay's rounded coordinate.
            let distance = nearest.distance(wanted);
            if distance > snap_limit {
                return None;
            }
            // Numerical duplicates of the same exact intersection are
            // harmless, but two distinct equally plausible vertices are
            // not. Reject that topology rather than choose a wrong edge.
            if vertices.iter().any(|v| {
                v.distance(nearest) > 2e-10
                    && (v.distance(wanted) - distance).abs() <= 2e-9
                    && v.distance(wanted) <= snap_limit
            }) {
                return None;
            }
            exact.push(Point2::new(nearest.x, nearest.y));
        }
        // Kernel rings are open. Two distinct output vertices that restore
        // to the same exact point are ambiguous and must not be collapsed.
        if exact.len() < 3
            || exact.first() == exact.last()
            || exact.windows(2).any(|w| w[0] == w[1])
        {
            return None;
        }
        for i in 0..exact.len() {
            let a = DVec2::new(exact[i].x, exact[i].y);
            let b = DVec2::new(
                exact[(i + 1) % exact.len()].x,
                exact[(i + 1) % exact.len()].y,
            );
            if !boundary_segment_covered(a, b, &segments) {
                return None;
            }
        }
        Some(exact)
    };
    let restored = MultiRegion2 {
        regions: overlay
            .regions
            .iter()
            .map(|r| {
                Some(Region2 {
                    outer: restore(&r.outer)?,
                    holes: r
                        .holes
                        .iter()
                        .map(|h| restore(h))
                        .collect::<Option<Vec<_>>>()?,
                })
            })
            .collect::<Option<Vec<_>>>()?,
    }
    .canonicalized()
    .ok()?;
    let triangles = geometry::v2::triangulate(&restored).ok()?;
    let result = triangles
        .into_iter()
        .map(|t| t.map(|p| height_on(face, DVec2::new(p.x, p.y))))
        .collect::<Vec<_>>();
    // Both sets describe the same plane intersection. Require a stringent
    // absolute conservation check in addition to restored boundary support
    // and validated outer/hole topology. Tiny numerical closure differences
    // cannot accumulate beyond the separate whole-network coverage gate.
    let original_area = top_area(original);
    let result_area = top_area(&result);
    if result.is_empty()
        || (result_area - original_area).abs() > 1e-8
        || !result.iter().flatten().all(|p| p.is_finite())
    {
        return None;
    }
    let lost_after = precision_loss(&result);
    if lost_after + 1e-12 >= lost_before {
        return None;
    }
    // Additional bidirectional membership audit against the already exact
    // canonical author-triangle intersection, not the overlay output. Every
    // new triangle's vertices, edge midpoints and interior are on the old
    // plane/material domain, and every old material triangle interior is
    // retained. Together with exact supported boundary cycles and conserved
    // area this rules out an equal-area relocated patch or filled hole.
    let bounds = |mesh: &[[DVec3; 3]]| {
        mesh.iter()
            .map(|t| {
                let q = t.map(xz);
                let lo = q[0].min(q[1]).min(q[2]) - DVec2::splat(2e-9);
                let hi = q[0].max(q[1]).max(q[2]) + DVec2::splat(2e-9);
                (q, lo, hi)
            })
            .collect::<Vec<_>>()
    };
    let old_bounds = bounds(original);
    let new_bounds = bounds(&result);
    let contains = |p: DVec2, mesh: &[([DVec2; 3], DVec2, DVec2)]| {
        mesh.iter().any(|(q, lo, hi)| {
            if !p.cmpge(*lo).all() || !p.cmple(*hi).all() {
                return false;
            }
            let sign = area2(q[0], q[1], q[2]).signum();
            (0..3).all(|i| {
                let edge = q[(i + 1) % 3] - q[i];
                sign * cross(edge, p - q[i]) >= -2e-9 * edge.length().max(1.)
            })
        })
    };
    for t in &result {
        let q = t.map(xz);
        let samples = [
            q[0],
            q[1],
            q[2],
            (q[0] + q[1]) * 0.5,
            (q[1] + q[2]) * 0.5,
            (q[2] + q[0]) * 0.5,
            (q[0] + q[1] + q[2]) / 3.,
        ];
        if samples.into_iter().any(|p| !contains(p, &old_bounds)) {
            return None;
        }
    }
    if original.iter().any(|t| {
        let q = t.map(xz);
        !contains((q[0] + q[1] + q[2]) / 3., &new_bounds)
    }) {
        return None;
    }
    Some(result)
}

/// The whole restored edge must lie on one or more contiguous, exact clipped
/// source-boundary segments or on a real TIN edge. A vertex-only match is not
/// enough: that could silently bridge a concavity or fill a hole. Epsilon is
/// a nanometre-scale predicate guard for f64 line intersection arithmetic,
/// not a displacement of any resulting coordinate.
fn boundary_segment_covered(a: DVec2, b: DVec2, segments: &[[DVec2; 2]]) -> bool {
    let delta = b - a;
    let length = delta.length();
    if length == 0. || !length.is_finite() {
        return false;
    }
    const LINE_EPS: f64 = 2e-9;
    let mut spans = Vec::new();
    for [p, q] in segments {
        if cross(delta, *p - a).abs() > LINE_EPS * length
            || cross(delta, *q - a).abs() > LINE_EPS * length
        {
            continue;
        }
        let t = [
            (*p - a).dot(delta) / delta.length_squared(),
            (*q - a).dot(delta) / delta.length_squared(),
        ];
        let lo = t[0].min(t[1]).max(0.);
        let hi = t[0].max(t[1]).min(1.);
        if hi > lo {
            spans.push([lo, hi]);
        }
    }
    spans.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    // For a tiny edge do not allow the epsilon to stand in for its entire
    // length: require actual supporting intervals even at that scale.
    let tolerance = (LINE_EPS / length).min(1e-5);
    let mut end = 0.;
    for [lo, hi] in spans {
        if lo > end + tolerance {
            return false;
        }
        end = f64::max(end, hi);
        if end >= 1. - tolerance {
            return true;
        }
    }
    false
}

fn precision_loss(tops: &[[DVec3; 3]]) -> f64 {
    // Both authored conceptual lift levels share XY representability. Test
    // the actual f32 world coordinates, not a fictive tile-local GPU domain.
    tops.iter()
        .filter(|t| {
            !DrapedFootprint::gpu_top_valid(t, super::canonical::PATH_LIFT)
                || !DrapedFootprint::gpu_top_valid(t, super::concept_render::SURFACE_HEIGHT)
        })
        .map(|t| xy_triangle_area(*t))
        .sum()
}
fn xy_triangle_area(t: [DVec3; 3]) -> f64 {
    area2(xz(t[0]), xz(t[1]), xz(t[2])).abs() * 0.5
}

/// Only canonical terrain footprints use this seam-removal fallback. Ordinary
/// flat geometry and every fully representable TIN plane keep prior cached
/// author triangulation. Retessellate the high-loss planes first, stopping
/// once tiny residual loss is well below the whole-network absolute cap;
/// the final renderer still independently enforces that unchanged cap.
fn canonical_tin_tops(
    region: &geometry::v2::Region2,
    triangles: &[[Point2; 3]],
    anchor: Point2,
    faces: &[[DVec3; 3]],
) -> Vec<[DVec3; 3]> {
    use geometry::v2::{MultiRegion2, Region2};
    let mut groups = vec![Vec::new(); faces.len()];
    // Preserve P2's original subject-major/TIN-minor triangle sequence.
    // Grouping is only for seam repair, never a reason to reorder a valid
    // prior footprint. A repaired plane is substituted once, at its first
    // occurrence; every unchanged triangle keeps its previous order.
    let mut sequence = Vec::new();
    for triangle in triangles {
        let subject = triangle.map(|p| xz(local64(p, anchor)));
        for (i, (face, group)) in faces.iter().zip(&mut groups).enumerate() {
            let before = group.len();
            clip_top(subject, std::slice::from_ref(face), group);
            sequence.extend((before..group.len()).map(|index| (i, index)));
        }
    }
    let mut repaired = vec![false; groups.len()];
    let mut risky = groups
        .iter()
        .enumerate()
        .filter_map(|(i, group)| {
            let loss = precision_loss(group);
            (loss > 0.).then_some((i, loss))
        })
        .collect::<Vec<_>>();
    let mut total: f64 = risky.iter().map(|(_, loss)| loss).sum();
    // A single group with multiple genuine sub-grid slivers is retained if
    // already cheap enough. Precision is not "fixed" by hiding a large face.
    if total > 1e-6 {
        let local_ring = |ring: &[Point2]| {
            ring.iter()
                .map(|p| {
                    let v = local64(*p, anchor);
                    Point2::new(v.x, v.z)
                })
                .collect::<Vec<_>>()
        };
        let local = Region2 {
            outer: local_ring(&region.outer),
            holes: region.holes.iter().map(|h| local_ring(h)).collect(),
        };
        let (mut lo, mut hi) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
        for p in local.outer.iter().chain(local.holes.iter().flatten()) {
            let q = DVec2::new(p.x, p.y);
            lo = lo.min(q);
            hi = hi.max(q);
        }
        // Only controls identification of exact existing intersections; no
        // rounded coordinate survives restoration. Kernel overlay grid is
        // based on local span, so account for the actual TIN triangle too.
        let source = MultiRegion2 {
            regions: vec![local],
        };
        risky.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        for (i, lost) in risky {
            if total <= 1e-6 {
                break;
            }
            let face = faces[i];
            let mut min = lo;
            let mut max = hi;
            for p in face {
                let q = xz(p);
                min = min.min(q);
                max = max.max(q);
            }
            let snap_limit = ((max - min).max_element() * 2e-8).max(1e-9);
            if let Some(next) = retessellate_tin_plane(&source, face, &groups[i], lost, snap_limit)
            {
                let after = precision_loss(&next);
                total = (total - lost + after).max(0.);
                groups[i] = next;
                repaired[i] = true;
            }
        }
    }
    let mut substituted = vec![false; groups.len()];
    let mut tops = Vec::with_capacity(groups.iter().map(Vec::len).sum());
    for (i, index) in sequence {
        if repaired[i] {
            if !substituted[i] {
                tops.extend_from_slice(&groups[i]);
                substituted[i] = true;
            }
        } else {
            tops.push(groups[i][index]);
        }
    }
    tops
}
/// Clip a boundary edge to one terrain triangle, returning the interval in
/// the original edge. This splits exact paving sides at every terrain crease.
fn segment_interval(a: DVec2, b: DVec2, face: [DVec2; 3]) -> Option<[f64; 2]> {
    let sign = area2(face[0], face[1], face[2]).signum();
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    for i in 0..3 {
        let p = face[i];
        let e = face[(i + 1) % 3] - p;
        let f = sign * cross(e, a - p);
        let d = sign * cross(e, b - a);
        let eps = 1e-11 * e.length().max(1.);
        if d.abs() < eps {
            if f < -eps {
                return None;
            }
        } else {
            let t = -f / d;
            if d > 0. {
                lo = lo.max(t)
            } else {
                hi = hi.min(t)
            }
            if lo > hi + 1e-10 {
                return None;
            }
        }
    }
    (hi - lo > 1e-10).then_some([lo.clamp(0., 1.), hi.clamp(0., 1.)])
}

/// Drape a source/boundary segment on actual TIN intervals. Outside portions
/// are omitted, not extrapolated. Flat datum only when no survey exists.
pub(super) fn drape_segment(
    a: Point2,
    b: Point2,
    anchor: Point2,
    frame: &TerrainFrame,
    faces: &[[DVec3; 3]],
) -> Vec<[DVec3; 2]> {
    let a = xz(local64(a, anchor));
    let b = xz(local64(b, anchor));
    if a.distance_squared(b) <= 1e-20 {
        return Vec::new();
    }
    if frame.tin.is_none() {
        return vec![[a, b].map(|p| DVec3::new(p.x, 0., p.y))];
    }
    let mut segments: Vec<_> = faces
        .iter()
        .filter_map(|f| segment_interval(a, b, f.map(xz)).map(|t| (t, *f)))
        .collect();
    segments.sort_by(|(a, _), (b, _)| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    let mut end = 0.0_f64;
    let mut result = Vec::new();
    for ([lo, hi], face) in segments {
        let lo = lo.max(end);
        if hi - lo <= 1e-10 {
            continue;
        }
        result.push([a + (b - a) * lo, a + (b - a) * hi].map(|p| height_on(face, p)));
        end = hi;
    }
    result
}
/// Exact footprint in XY, subdivided at terrain-triangle boundaries; the
/// vertical assembly thickness is only a visual drape, not a grading design.
#[derive(Clone, Debug)]
pub(super) struct DrapedFootprint {
    pub tops: Vec<[DVec3; 3]>,
    pub sides: Vec<[DVec3; 2]>,
    uv_origin: DVec2,
    ccw: bool,
}
impl DrapedFootprint {
    pub fn from_polygon(vertices: &[Point2], anchor: Point2, frame: &TerrainFrame) -> Option<Self> {
        let ids = triangulate(vertices).ok()?;
        // Never silently display a partially cropped designed paving.
        let corners: Vec<_> = vertices
            .iter()
            .map(|p| frame.position(*p, anchor))
            .collect::<Option<_>>()?;
        let mut tops = vec![];
        let mut sides = vec![];
        if frame.tin.is_some() {
            let faces: Vec<_> = frame.faces(anchor).collect();
            for ix in ids.as_chunks::<3>().0 {
                let subject = ix.map(|i| xz(corners[i]));
                clip_top(subject, &faces, &mut tops);
            }
            // Source polygon vertices are all inside the convex TIN. Check
            // actual area rather than allowing a partial/degenerate render.
            let expected = polygon_area(vertices).abs();
            let covered = top_area(&tops);
            if (covered - expected).abs() > 1e-7 * expected.max(1.) {
                return None;
            }
            for i in 0..corners.len() {
                let a = xz(corners[i]);
                let b = xz(corners[(i + 1) % corners.len()]);
                let mut segments = faces
                    .iter()
                    .filter_map(|f| segment_interval(a, b, f.map(xz)).map(|t| (t, *f)))
                    .collect::<Vec<_>>();
                segments.sort_by(|(a, _), (b, _)| {
                    a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1]))
                });
                let mut end = 0.0_f64;
                for ([lo, hi], face) in segments {
                    let lo = lo.max(end);
                    if hi - lo <= 1e-10 {
                        continue;
                    }
                    sides.push([a + (b - a) * lo, a + (b - a) * hi].map(|p| height_on(face, p)));
                    end = hi;
                }
                if end < 1. - 1e-8 {
                    return None;
                }
            }
        } else {
            tops.extend(
                ids.as_chunks::<3>()
                    .0
                    .iter()
                    .map(|ids| ids.map(|i| corners[i])),
            );
            sides
                .extend((0..corners.len()).map(|i| [corners[i], corners[(i + 1) % corners.len()]]));
        }
        Some(Self {
            tops,
            sides,
            uv_origin: xz(corners[0]),
            ccw: polygon_area(vertices) > 0.,
        })
    }
    /// Canonical author triangles already validated and triangulated by the
    /// project geometry kernel. Never triangulate a compatibility Shape here.
    /// A partially covered render keeps its actual XY intersection and reports
    /// covered area; source geometry/quantities remain untouched.
    // Explicit cached source triangles, coordinate frame and coverage policy.
    #[allow(clippy::too_many_arguments)]
    pub fn from_cached_region(
        region: &geometry::v2::Region2,
        triangles: &[[Point2; 3]],
        expected: f64,
        anchor: Point2,
        uv_origin: Point2,
        frame: &TerrainFrame,
        faces: &[[DVec3; 3]],
        allow_partial: bool,
    ) -> Option<Self> {
        if !expected.is_finite() || expected <= 0. || triangles.is_empty() {
            return None;
        }
        let tops = if frame.tin.is_some() {
            canonical_tin_tops(region, triangles, anchor, faces)
        } else {
            triangles
                .iter()
                .map(|t| t.map(|p| local64(p, anchor)))
                .collect()
        };
        let covered = top_area(&tops);
        let tolerance = 1e-7 * expected.max(1.);
        if covered <= 1e-12
            || covered > expected + tolerance
            || (!allow_partial && (covered - expected).abs() > tolerance)
        {
            return None;
        }
        let mut sides = Vec::new();
        // Canonicalize only the derived ring traversal, not authored bytes;
        // B may retain legacy winding. Outer CCW/hole CW put material to the
        // same side of each directed ring. Cached triangles remain unchanged.
        let region = region.canonicalized().ok()?;
        for ring in std::iter::once(&region.outer).chain(region.holes.iter()) {
            for i in 0..ring.len() {
                let a = xz(local64(ring[i], anchor));
                let b = xz(local64(ring[(i + 1) % ring.len()], anchor));
                if frame.tin.is_none() {
                    sides.push([a, b].map(|p| DVec3::new(p.x, 0., p.y)));
                    continue;
                }
                let mut segments: Vec<_> = faces
                    .iter()
                    .filter_map(|f| segment_interval(a, b, f.map(xz)).map(|t| (t, *f)))
                    .collect();
                segments.sort_by(|(a, _), (b, _)| {
                    a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1]))
                });
                let mut end = 0.0_f64;
                for ([lo, hi], face) in segments {
                    if !allow_partial && lo > end + 1e-8 {
                        return None;
                    }
                    let lo = lo.max(end);
                    if hi - lo <= 1e-10 {
                        continue;
                    }
                    sides.push([a + (b - a) * lo, a + (b - a) * hi].map(|p| height_on(face, p)));
                    end = hi;
                }
                if !allow_partial && end < 1. - 1e-8 {
                    return None;
                }
            }
        }
        Some(Self {
            tops,
            sides,
            uv_origin: xz(local64(uv_origin, anchor)),
            ccw: true,
        })
    }
    pub fn covered_m2(&self) -> f64 {
        top_area(&self.tops)
    }
    /// Test representability in the actual lifted GPU coordinate frame.
    pub(super) fn gpu_top_valid(tri: &[DVec3; 3], lift: f64) -> bool {
        let t = tri.map(|v| v + DVec3::Y * lift);
        let gpu = t.map(|p| p.as_vec3());
        let q = gpu.map(|p| p.as_dvec3());
        let exact = area2(xz(t[0]), xz(t[1]), xz(t[2]));
        let rounded = area2(xz(q[0]), xz(q[1]), xz(q[2]));
        gpu.iter().all(|p| p.is_finite())
            && exact * rounded > 0.
            && (gpu[1] - gpu[0]).cross(gpu[2] - gpu[0]).length_squared() > 0.
    }
    /// Reject meaningful precision loss; discard only genuinely collapsed
    /// sub-resolution source triangles, within remaining *whole network*
    /// budget. Retained f64 tops are the very same triangle set sent to mesh
    /// creation and ray picking; semantic plan/region geometry is untouched.
    pub fn discard_subresolution_tops(
        &mut self,
        lift: f64,
        remaining_m2: f64,
    ) -> Result<(usize, f64), (usize, f64)> {
        let mut count = 0;
        let mut area = 0.;
        for tri in &self.tops {
            if !Self::gpu_top_valid(tri, lift) {
                count += 1;
                area += top_area(std::slice::from_ref(tri));
            }
        }
        if count == self.tops.len() || !area.is_finite() || area > remaining_m2 {
            return Err((count, area));
        }
        if count > 0 {
            self.tops.retain(|t| Self::gpu_top_valid(t, lift));
        }
        Ok((count, area))
    }
    /// Path material partition is a single surface, not overlapping sides or
    /// stacked per-path ribbons. All faces have the same explicit visual lift.
    pub fn top_mesh(&self, top: f64, format: Vec2) -> Option<Mesh> {
        let mut mesh = Geometry::default();
        for tri in &self.tops {
            let t = tri.map(|v| v + DVec3::Y * top);
            // The caller must filter strictly bounded sub-resolution losses
            // before mesh creation; all retained triangles must represent.
            if !Self::gpu_top_valid(tri, top) {
                return None;
            }
            let uv = t.map(|v| {
                let p = xz(v) - self.uv_origin;
                [
                    (p.x / f64::from(format.x.max(0.001))) as f32,
                    (p.y / f64::from(format.y.max(0.001))) as f32,
                ]
            });
            mesh.triangle(t, uv, true);
        }
        mesh.finish(true)
    }
    pub fn hit_top(&self, ray: DetailRay, height: f64) -> Option<f64> {
        self.tops
            .iter()
            .filter_map(|tri| ray_triangle(ray, tri.map(|p| p + DVec3::Y * height)))
            .min_by(f64::total_cmp)
    }
    pub fn mesh(&self, bottom: f64, top: f64, format: Vec2, top_face: bool) -> Option<Mesh> {
        let mut mesh = Geometry::default();
        if top_face {
            for tri in &self.tops {
                let t = tri.map(|v| v + DVec3::Y * top);
                let uv = t.map(|v| {
                    let v = xz(v) - self.uv_origin;
                    [
                        (v.x / f64::from(format.x.max(0.001))) as f32,
                        (v.y / f64::from(format.y.max(0.001))) as f32,
                    ]
                });
                mesh.triangle(t, uv, true);
            }
        }
        for &[a, b] in &self.sides {
            let mut v = [
                a + DVec3::Y * bottom,
                b + DVec3::Y * bottom,
                b + DVec3::Y * top,
                a + DVec3::Y * top,
            ];
            if !self.ccw {
                v.swap(0, 1);
                v.swap(2, 3);
            }
            let l = (xz(a).distance(xz(b)) / f64::from(format.x.max(0.001))) as f32;
            let h = ((top - bottom) / f64::from(format.y.max(0.001))) as f32;
            mesh.triangle([v[0], v[1], v[2]], [[0., 0.], [l, 0.], [l, h]], false);
            mesh.triangle([v[0], v[2], v[3]], [[0., 0.], [l, h], [0., h]], false);
        }
        mesh.finish(top_face)
    }
    pub fn hit(&self, ray: DetailRay, height: f64) -> Option<f64> {
        let top = self
            .tops
            .iter()
            .filter_map(|tri| ray_triangle(ray, tri.map(|p| p + DVec3::Y * height)));
        let side = self.sides.iter().flat_map(|&[a, b]| {
            let c = b + DVec3::Y * height;
            let d = a + DVec3::Y * height;
            [[a, b, c], [a, c, d]]
                .into_iter()
                .filter_map(move |t| ray_triangle(ray, t))
        });
        top.chain(side).min_by(f64::total_cmp)
    }
}
#[derive(Default)]
struct Geometry {
    pos: Vec<[f32; 3]>,
    norm: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    idx: Vec<u32>,
}
impl Geometry {
    fn triangle(&mut self, mut t: [DVec3; 3], mut uv: [[f32; 2]; 3], up: bool) {
        let Some(mut n) = (t[1] - t[0]).cross(t[2] - t[0]).try_normalize() else {
            return;
        };
        if up && n.y < 0. {
            t.swap(1, 2);
            uv.swap(1, 2);
            n = -n;
        }
        let i = self.pos.len() as u32;
        self.pos.extend(t.map(|v| v.as_vec3().to_array()));
        self.norm.extend([n.as_vec3().to_array(); 3]);
        self.uv.extend(uv);
        self.idx.extend([i, i + 1, i + 2]);
    }
    fn finish(self, tangents: bool) -> Option<Mesh> {
        if self.idx.is_empty() {
            return None;
        }
        let mut m = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.norm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_indices(Indices::U32(self.idx));
        if tangents {
            m.generate_tangents().ok()?;
        }
        Some(m)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use terrain::{Sample, TerrainSource};
    fn fixture() -> (Point2, TerrainFrame) {
        let anchor = Point2::new(500_000., 6_000_000.);
        // Non-planar two-triangle hill with a shared diagonal breakline.
        let src = TerrainSource {
            samples: [
                (0., 0., 100.),
                (10., 0., 102.),
                (10., 10., 105.),
                (0., 10., 100.),
            ]
            .map(|(x, y, z)| Sample {
                at: anchor.offset(x, y),
                elevation: z,
            })
            .to_vec(),
            breaklines: vec![vec![0, 2]],
        };
        (
            anchor,
            TerrainFrame::from_tin(Arc::new(src.build().unwrap())),
        )
    }
    #[test]
    fn exact_tin_plane_retessellation_removes_internal_f32_seam_without_moving_boundary() {
        use geometry::v2::{MultiRegion2, Region2};
        // At this world coordinate X=80 and 80+3µm round to the same f32.
        // The exact source rectangle itself needs no such internal seam:
        // it arises solely from a valid but unfortunate author triangulation.
        let p = |x, z| DVec2::new(x, z);
        let a = p(80., 80.);
        let b = p(80. + 3e-6, 80.);
        let c = p(80. + 3e-6, 85.);
        let d = p(80., 85.);
        let e = p(85., 80.);
        let f = p(85., 85.);
        let face = [
            DVec3::new(70., 2., 70.),
            DVec3::new(100., 9., 70.),
            DVec3::new(70., 5., 100.),
        ];
        let source = MultiRegion2 {
            regions: vec![Region2 {
                outer: [a, e, f, d].map(|v| Point2::new(v.x, v.y)).to_vec(),
                holes: vec![],
            }],
        };
        let original =
            [[a, b, c], [a, c, d], [b, e, f], [b, f, c]].map(|t| t.map(|v| height_on(face, v)));
        let lost = precision_loss(&original);
        assert!(lost > 1e-5, "fixture actually loses world-f32 area {lost}");
        let corrected = retessellate_tin_plane(&source, face, &original, lost, 1e-6)
            .expect("exact restored plane must be representable");
        assert_eq!(corrected.len(), 2, "no artificial internal seam");
        assert_eq!(precision_loss(&corrected), 0.);
        assert!((top_area(&corrected) - 25.).abs() < 1e-9);
        assert!((top_area(&corrected) - top_area(&original)).abs() < 1e-9);
        for vertex in corrected.iter().flatten() {
            assert!(
                [a, e, f, d].contains(&xz(*vertex)),
                "no manufactured/rounded world coordinates"
            );
            assert_eq!(*vertex, height_on(face, xz(*vertex)));
        }
    }

    #[test]
    fn restored_edge_support_rejects_shortcuts_across_noncollinear_boundary() {
        let a = DVec2::new(0., 0.);
        let b = DVec2::new(1., 0.);
        let c = DVec2::new(1., 1.);
        assert!(!boundary_segment_covered(a, c, &[[a, b], [b, c]]));
        let m = DVec2::new(0.5, 0.);
        assert!(boundary_segment_covered(a, b, &[[a, m], [m, b]]));
    }

    /// Optional bounded independent oracle export, from the exact production
    /// cached-region -> TIN clip path (f64 before renderer float conversion).
    #[test]
    fn export_p2_terrain_oracle_cases() {
        let Ok(out) = std::env::var("P2_TERRAIN_QA_OUT") else {
            return;
        };
        let reference = std::env::var_os("P2_TERRAIN_QA_REFERENCE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../tests/p2/reference.json")
            });
        let doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(reference).unwrap()).unwrap();
        let mut results = Vec::new();
        for case in doc["terrain_cases"].as_array().unwrap() {
            let input: Vec<[[f64; 3]; 3]> =
                serde_json::from_value(case["terrain_triangles_xyz"].clone()).unwrap();
            let mut samples: Vec<Sample> = Vec::new();
            let mut edges = std::collections::BTreeSet::new();
            let mut expected_faces = std::collections::BTreeSet::new();
            for triangle in input {
                let mut ids = triangle.map(|[x, y, z]| {
                    let at = Point2::new(x, y);
                    if let Some(i) = samples.iter().position(|s| s.at == at) {
                        assert_eq!(samples[i].elevation, z);
                        i
                    } else {
                        samples.push(Sample { at, elevation: z });
                        samples.len() - 1
                    }
                });
                for i in 0..3 {
                    let mut e = [ids[i], ids[(i + 1) % 3]];
                    e.sort_unstable();
                    edges.insert(e);
                }
                ids.sort_unstable();
                expected_faces.insert(ids);
            }
            let tin = TerrainSource {
                samples,
                breaklines: edges.into_iter().map(|e| e.to_vec()).collect(),
            }
            .build()
            .unwrap();
            let actual_faces = tin
                .triangles
                .iter()
                .map(|t| {
                    let mut t = *t;
                    t.sort_unstable();
                    t
                })
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(actual_faces, expected_faces, "fixture TIN topology");
            let to_ring = |v: &serde_json::Value| {
                serde_json::from_value::<Vec<[f64; 2]>>(v.clone())
                    .unwrap()
                    .into_iter()
                    .map(|[x, y]| Point2::new(x, y))
                    .collect::<Vec<_>>()
            };
            let region = geometry::v2::Region2 {
                outer: to_ring(&case["footprint"]["outer"]),
                holes: case["footprint"]["holes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(to_ring)
                    .collect(),
            };
            let triangles = geometry::v2::triangulate(&geometry::v2::MultiRegion2 {
                regions: vec![region.clone()],
            })
            .unwrap();
            let anchor = Point2::new(0., 0.);
            let frame = TerrainFrame::from_tin(Arc::new(tin));
            let faces = frame.faces(anchor).collect::<Vec<_>>();
            let foot = DrapedFootprint::from_cached_region(
                &region,
                &triangles,
                region.area_m2(),
                anchor,
                anchor,
                &frame,
                &faces,
                false,
            )
            .unwrap();
            let lift = 0.025;
            assert!(foot.top_mesh(lift, Vec2::ONE).is_some());
            let xyz = foot
                .tops
                .iter()
                .map(|t| t.map(|p| [p.x + anchor.x, anchor.y - p.z, p.y + frame.datum + lift]))
                .collect::<Vec<_>>();
            results.push(
                serde_json::json!({"case":case["name"],"visual_lift_m":lift,"triangles_xyz":xyz}),
            );
        }
        std::fs::write(
            out,
            serde_json::to_vec_pretty(&serde_json::json!({"cases":results})).unwrap(),
        )
        .unwrap();
    }
    #[test]
    fn canonical_hole_exact_mesh_and_ray_share_same_triangles() {
        let origin = Point2::new(500_000., 6_000_000.);
        let ring = |xy: &[(f64, f64)]| {
            xy.iter()
                .map(|(x, y)| origin.offset(*x, *y))
                .collect::<Vec<_>>()
        };
        let region = geometry::v2::Region2 {
            outer: ring(&[(1., 1.), (9., 1.), (9., 9.), (1., 9.)]),
            holes: vec![ring(&[(3., 3.), (3., 7.), (7., 7.), (7., 3.)])],
        };
        let triangles = geometry::v2::triangulate(&geometry::v2::MultiRegion2 {
            regions: vec![region.clone()],
        })
        .unwrap();
        let (_, terrain) = fixture();
        let faces = terrain.faces(origin).collect::<Vec<_>>();
        let foot = DrapedFootprint::from_cached_region(
            &region, &triangles, 48., origin, origin, &terrain, &faces, false,
        )
        .unwrap();
        assert!((foot.covered_m2() - 48.).abs() < 1e-8);
        let ray = |x: f64, y: f64| DetailRay {
            origin: DVec3::new(x, 20., -y),
            direction: DVec3::NEG_Y,
        };
        assert!(
            foot.hit_top(ray(5., 5.), 0.025).is_none(),
            "hole must remain empty"
        );
        let t = foot.hit_top(ray(2., 2.), 0.025).unwrap();
        let hit = ray(2., 2.).origin + ray(2., 2.).direction * t;
        assert!((hit.y - terrain.elevation(origin.offset(2., 2.)).unwrap() - 0.025).abs() < 1e-9);
        assert!(foot.top_mesh(0.025, Vec2::ONE).is_some());
        assert!(
            foot.sides
                .iter()
                .any(|e| (e[0].x - 3.).abs() < 1e-9 && (e[1].x - 3.).abs() < 1e-9),
            "hole has its own draped side boundary"
        );
    }
    #[test]
    fn canonical_coverage_reports_partial_tin_not_silent_fill() {
        let (origin, terrain) = fixture();
        let faces = terrain.faces(origin).collect::<Vec<_>>();
        let region = geometry::v2::Region2 {
            outer: [(-2., 2.), (2., 2.), (2., 8.), (-2., 8.)]
                .map(|(x, y)| origin.offset(x, y))
                .to_vec(),
            holes: vec![],
        };
        let triangles = geometry::v2::triangulate(&geometry::v2::MultiRegion2 {
            regions: vec![region.clone()],
        })
        .unwrap();
        let partial = DrapedFootprint::from_cached_region(
            &region, &triangles, 24., origin, origin, &terrain, &faces, true,
        )
        .unwrap();
        assert!((partial.covered_m2() - 12.).abs() < 1e-8);
        assert!(
            DrapedFootprint::from_cached_region(
                &region, &triangles, 24., origin, origin, &terrain, &faces, false
            )
            .is_none()
        );
        let edge = drape_segment(
            origin.offset(-2., 5.),
            origin.offset(2., 5.),
            origin,
            &terrain,
            &faces,
        );
        assert!(
            (edge
                .iter()
                .map(|s| xz(s[0]).distance(xz(s[1])))
                .sum::<f64>()
                - 2.)
                .abs()
                < 1e-8
        );
    }
    #[test]
    fn native_path_flat_and_survey_edge_uses_real_width_and_datum() {
        let (a, survey) = fixture();
        let path = terrain::PathDesign {
            axis: vec![a.offset(0., 2.), a.offset(0., 8.)],
            width: 2.,
        };
        let flat = TerrainFrame::default();
        let area_and_height = |f: &TerrainFrame, mesh: Mesh| {
            let Some(bevy::mesh::VertexAttributeValues::Float32x3(points)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!("path positions absent")
            };
            points
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| {
                    let t = tri.map(|p| DVec3::from_array(p.map(f64::from)));
                    let mid = (t[0] + t[1] + t[2]) / 3.;
                    let elev = f.elevation(a.offset(mid.x, -mid.z)).unwrap();
                    assert!((mid.y - elev - 0.025).abs() < 0.002);
                    ((t[1].x - t[0].x) * (t[2].z - t[0].z) - (t[1].z - t[0].z) * (t[2].x - t[0].x))
                        .abs()
                        * 0.5
                })
                .sum::<f64>()
        };
        let (m, clip) = flat.concept_path_mesh(&path, a);
        assert!(!clip);
        assert!((area_and_height(&flat, m.unwrap()) - 12.).abs() < 1e-5);
        let (m, clip) = survey.concept_path_mesh(&path, a);
        assert!(clip);
        assert!((area_and_height(&survey, m.unwrap()) - 6.).abs() < 1e-5);
        assert!(survey.path_mesh(&path, a).is_none());
    }
    #[test]
    fn exact_ground_hit_large_coordinates() {
        let (a, f) = fixture();
        let p = a.offset(7.5, 2.5);
        let expected = f.elevation(p).unwrap();
        let ray = DetailRay {
            origin: DVec3::new(7.5, 30., -2.5),
            direction: DVec3::NEG_Y,
        };
        assert!((f.ground_hit(ray, a).unwrap() - (30. - expected)).abs() < 1e-9);
        assert!(f.elevation(a.offset(11., 5.)).is_none());
        assert!(
            f.ground_hit(
                DetailRay {
                    origin: DVec3::new(11., 30., -5.),
                    ..ray
                },
                a
            )
            .is_none()
        );
        assert!(f.mesh(a).is_some());
    }
    #[test]
    fn hundred_metre_path_never_sinks_across_transverse_crest() {
        // 1m crest along x=50, with 2.4m path centered exactly on the ridge.
        // The old two-edge ribbon sits well below the central terrain even
        // with arbitrarily fine longitudinal stations. Actual triangle
        // clipping must preserve both plan area and all interior heights.
        let anchor = Point2::new(500_000., 6_000_000.);
        let mut samples = vec![];
        for y in [0., 50., 100.] {
            for x in [0., 48., 50., 52., 100.] {
                samples.push(Sample {
                    at: anchor.offset(x, y),
                    elevation: 100. + if x == 50. { 1. } else { 0. },
                });
            }
        }
        let source = TerrainSource {
            samples,
            breaklines: vec![],
        };
        let tin = Arc::new(source.build().unwrap());
        let terrain = TerrainFrame::from_tin(tin.clone());
        let path = terrain::PathDesign {
            axis: vec![anchor.offset(50., 2.), anchor.offset(50., 98.)],
            width: 2.4,
        };
        let old = terrain::drape_path(&tin, &path, 0.75).unwrap();
        let crest = tin.sample(anchor.offset(50., 50.)).unwrap().elevation;
        assert!(
            old.vertices
                .iter()
                .all(|p| p.elevation + 0.025 < crest - 0.5)
        );
        let mesh = terrain
            .path_mesh(&path, anchor)
            .expect("complete exact path skin");
        let bevy::mesh::VertexAttributeValues::Float32x3(points) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap()
        else {
            panic!("positions")
        };
        let mut area = 0.;
        let mut hit = f64::INFINITY;
        let ray = DetailRay {
            origin: DVec3::new(50., 20., -50.),
            direction: DVec3::NEG_Y,
        };
        for tri in points.as_chunks::<3>().0 {
            let t = tri.map(|p| DVec3::from_array(p.map(f64::from)));
            area += area2(xz(t[0]), xz(t[1]), xz(t[2])).abs() * 0.5;
            let centroid = (t[0] + t[1] + t[2]) / 3.;
            for p in [
                t[0],
                t[1],
                t[2],
                centroid,
                (t[0] + t[1]) * 0.5,
                (t[1] + t[2]) * 0.5,
                (t[2] + t[0]) * 0.5,
            ] {
                let world = anchor.offset(p.x, -p.z);
                assert!(
                    (p.y - terrain.elevation(world).unwrap() - 0.025).abs() < 1e-5,
                    "triangle intersects crest at {world:?}"
                );
            }
            if let Some(t) = ray_triangle(ray, t) {
                hit = hit.min(t);
            }
        }
        assert!((area - 2.4 * 96.).abs() < 0.001, "path area changed {area}");
        assert!(
            (hit - (20. - terrain.elevation(anchor.offset(50., 50.)).unwrap() - 0.025)).abs()
                < 1e-5,
            "crest is not entirely covered"
        );
    }
    #[test]
    fn paving_drapes_exact_area_and_elevation() {
        let (a, f) = fixture();
        let pts = [(1., 1.), (9., 1.), (9., 9.), (5., 9.), (5., 5.), (1., 5.)]
            .map(|(x, y)| a.offset(x, y));
        let footprint = DrapedFootprint::from_polygon(&pts, a, &f).unwrap();
        assert!(footprint.tops.len() > 4);
        for p in footprint.tops.iter().flatten() {
            let world = a.offset(p.x, -p.z);
            assert!((f.elevation(world).unwrap() - p.y).abs() < 1e-8);
        }
        let ray = DetailRay {
            origin: DVec3::new(6., 30., -7.),
            direction: DVec3::NEG_Y,
        };
        let base = f.elevation(a.offset(6., 7.)).unwrap();
        assert!((footprint.hit(ray, 0.24).unwrap() - (30. - base - 0.24)).abs() < 1e-8);
        assert!(footprint.mesh(0., 0.24, Vec2::ONE, true).is_some());
        let bad = pts.map(|p| p.offset(8., 0.));
        assert!(DrapedFootprint::from_polygon(&bad, a, &f).is_none());
    }
}
