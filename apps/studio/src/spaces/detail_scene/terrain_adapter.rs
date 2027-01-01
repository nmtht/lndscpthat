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
fn height_on(face: [DVec3; 3], p: DVec2) -> DVec3 {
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
fn clip_top(subject: [DVec2; 3], faces: &[[DVec3; 3]], tops: &mut Vec<[DVec3; 3]>) {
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
fn top_area(tops: &[[DVec3; 3]]) -> f64 {
    tops.iter()
        .map(|t| area2(xz(t[0]), xz(t[1]), xz(t[2])).abs() * 0.5)
        .sum()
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
