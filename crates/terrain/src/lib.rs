//! CPU/f64 terrain source and derived constrained Delaunay surface; no renderer dependency.
use geometry::{Point2, Shape, TOLERANCE_M};
use serde::{Deserialize, Serialize};
use spade::{
    ConstrainedDelaunayTriangulation, HasPosition, Point2 as SPoint, PositionInTriangulation,
    Triangulation,
};
use std::{error::Error, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub at: Point2,
    pub elevation: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainSource {
    pub samples: Vec<Sample>,
    pub breaklines: Vec<Vec<usize>>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceSample {
    pub elevation: f64,
    pub slope_degrees: f64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerrainError {
    TooFewSamples,
    NonFinite,
    Duplicate,
    InvalidBreakline,
    CrossingBreakline,
    Triangulation,
    Degenerate,
    InvalidSample,
    InvalidPath,
    OutsideSurface,
    TooManySections,
}
impl fmt::Display for TerrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for TerrainError {}
#[derive(Clone, Copy, Debug)]
struct Vertex {
    point: SPoint<f64>,
    index: usize,
    elevation: f64,
}
impl HasPosition for Vertex {
    type Scalar = f64;
    fn position(&self) -> SPoint<f64> {
        self.point
    }
}
type Cdt = ConstrainedDelaunayTriangulation<Vertex>;
#[derive(Debug)]
pub struct Tin {
    origin: Point2,
    cdt: Cdt,
    pub samples: Vec<Sample>,
    pub triangles: Vec<[usize; 3]>,
}
fn local(origin: Point2, p: Point2) -> SPoint<f64> {
    SPoint::new(p.x - origin.x, p.y - origin.y)
}
fn face_sample(v: [Vertex; 3], p: SPoint<f64>) -> Option<SurfaceSample> {
    let [a, b, c] = v;
    let (ux, uy) = (b.point.x - a.point.x, b.point.y - a.point.y);
    let (vx, vy) = (c.point.x - a.point.x, c.point.y - a.point.y);
    let det = ux * vy - uy * vx;
    if det.abs() < 1e-14 {
        return None;
    }
    let (qx, qy) = (p.x - a.point.x, p.y - a.point.y);
    let u = (qx * vy - qy * vx) / det;
    let w = (ux * qy - uy * qx) / det;
    let (dz1, dz2) = (b.elevation - a.elevation, c.elevation - a.elevation);
    let gx = (dz1 * vy - dz2 * uy) / det;
    let gy = (ux * dz2 - vx * dz1) / det;
    Some(SurfaceSample {
        elevation: a.elevation + u * dz1 + w * dz2,
        slope_degrees: gx.hypot(gy).atan().to_degrees(),
    })
}
impl TerrainSource {
    pub fn build(&self) -> Result<Tin, TerrainError> {
        if self.samples.len() < 3 {
            return Err(TerrainError::TooFewSamples);
        }
        if self
            .samples
            .iter()
            .any(|s| !s.at.finite() || !s.elevation.is_finite())
        {
            return Err(TerrainError::NonFinite);
        }
        let origin = self.samples[0].at;
        let vertices = self
            .samples
            .iter()
            .enumerate()
            .map(|(index, s)| Vertex {
                point: local(origin, s.at),
                index,
                elevation: s.elevation,
            })
            .collect::<Vec<_>>();
        if vertices
            .iter()
            .any(|v| !v.point.x.is_finite() || !v.point.y.is_finite())
        {
            return Err(TerrainError::NonFinite);
        }
        let mut edges = Vec::new();
        for b in &self.breaklines {
            if b.len() < 2 || b.iter().any(|&i| i >= vertices.len()) {
                return Err(TerrainError::InvalidBreakline);
            }
            for p in b.windows(2) {
                if p[0] == p[1]
                    || self.samples[p[0]].at.distance(self.samples[p[1]].at) < TOLERANCE_M
                {
                    return Err(TerrainError::InvalidBreakline);
                }
                edges.push([p[0], p[1]]);
            }
        }
        let mut conflict = false;
        let cdt = Cdt::try_bulk_load_cdt(vertices, edges, |_| conflict = true)
            .map_err(|_| TerrainError::Triangulation)?;
        if conflict {
            return Err(TerrainError::CrossingBreakline);
        }
        if cdt.num_vertices() != self.samples.len() {
            return Err(TerrainError::Duplicate);
        }
        let triangles = cdt
            .inner_faces()
            .map(|f| f.vertices().map(|v| v.data().index))
            .collect::<Vec<_>>();
        if triangles.is_empty() {
            return Err(TerrainError::Degenerate);
        }
        Ok(Tin {
            origin,
            cdt,
            samples: self.samples.clone(),
            triangles,
        })
    }
    pub fn with_height(&self, index: usize, elevation: f64) -> Result<Self, TerrainError> {
        if !elevation.is_finite() {
            return Err(TerrainError::NonFinite);
        }
        let mut source = self.clone();
        let sample = source
            .samples
            .get_mut(index)
            .ok_or(TerrainError::InvalidSample)?;
        sample.elevation = elevation;
        source.build()?;
        Ok(source)
    }
}
impl Tin {
    pub fn sample(&self, p: Point2) -> Option<SurfaceSample> {
        if !p.finite() {
            return None;
        }
        let p = local(self.origin, p);
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        match self.cdt.locate(p) {
            PositionInTriangulation::OnFace(f) => {
                face_sample(self.cdt.face(f).vertices().map(|v| *v.data()), p)
            }
            PositionInTriangulation::OnEdge(e) => {
                let e = self.cdt.directed_edge(e);
                let [a, b] = e.vertices().map(|v| *v.data());
                let (dx, dy) = (b.point.x - a.point.x, b.point.y - a.point.y);
                let t = ((p.x - a.point.x) * dx + (p.y - a.point.y) * dy) / (dx * dx + dy * dy);
                let elevation = a.elevation + (b.elevation - a.elevation) * t;
                let slope = e
                    .face()
                    .as_inner()
                    .or_else(|| e.rev().face().as_inner())
                    .and_then(|f| face_sample(f.vertices().map(|v| *v.data()), p))
                    .map_or(0.0, |s| s.slope_degrees);
                Some(SurfaceSample {
                    elevation,
                    slope_degrees: slope,
                })
            }
            PositionInTriangulation::OnVertex(v) => {
                let v = self.cdt.vertex(v);
                let slope = v
                    .out_edges()
                    .filter_map(|e| e.face().as_inner())
                    .filter_map(|f| face_sample(f.vertices().map(|v| *v.data()), p))
                    .map(|s| s.slope_degrees)
                    .fold(0.0, f64::max);
                Some(SurfaceSample {
                    elevation: v.data().elevation,
                    slope_degrees: slope,
                })
            }
            _ => None,
        }
    }
    pub fn slope_of_triangle(&self, indices: [usize; 3]) -> Option<f64> {
        let vertices = indices.map(|i| {
            self.samples.get(i).map(|s| Vertex {
                point: local(self.origin, s.at),
                index: i,
                elevation: s.elevation,
            })
        });
        let [Some(a), Some(b), Some(c)] = vertices else {
            return None;
        };
        face_sample([a, b, c], a.point).map(|s| s.slope_degrees)
    }
    pub fn constraint_count(&self) -> usize {
        self.cdt.num_constraints()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathDesign {
    pub axis: Vec<Point2>,
    pub width: f64,
}
impl PathDesign {
    pub fn validate(&self) -> Result<(), TerrainError> {
        if !self.width.is_finite() || self.width < TOLERANCE_M || self.width > 1000.0 {
            return Err(TerrainError::InvalidPath);
        }
        Shape::Polyline {
            vertices: self.axis.clone(),
        }
        .validate()
        .map_err(|_| TerrainError::InvalidPath)
    }
    pub fn excludes(&self, p: Point2, margin: f64) -> bool {
        self.axis.windows(2).any(|s| {
            geometry::closest_on_segment(p, s[0], s[1]).distance(p) <= self.width / 2.0 + margin
        })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct DrapedPath {
    pub vertices: Vec<Sample>,
    pub triangles: Vec<[usize; 3]>,
}
fn unit(a: Point2, b: Point2) -> [f64; 2] {
    let d = a.distance(b);
    [(b.x - a.x) / d, (b.y - a.y) / d]
}
fn path_join(prior: [f64; 2], dir: [f64; 2]) -> Result<[f64; 2], TerrainError> {
    let sum = [prior[0] + dir[0], prior[1] + dir[1]];
    let len = sum[0].hypot(sum[1]);
    if len < 1e-6 {
        return Err(TerrainError::InvalidPath);
    }
    let m = [sum[0] / len, sum[1] / len];
    let factor = 1.0 / (m[0] * dir[0] + m[1] * dir[1]).max(0.5);
    Ok([m[0] * factor, m[1] * factor])
}
/// Width-aware planar ribbon, including bounded miter joins. Elevation is zero
/// by construction: callers can drape it over a real survey or render on the
/// project's explicit unsurveyed flat reference datum.
pub fn path_ribbon(path: &PathDesign, step: f64) -> Result<DrapedPath, TerrainError> {
    path.validate()?;
    if !step.is_finite() || step < TOLERANCE_M {
        return Err(TerrainError::InvalidPath);
    }
    let mut centers = vec![];
    let mut directions = vec![];
    let last = path.axis.len() - 1;
    let closed = last >= 3 && path.axis[0] == path.axis[last];
    let edge_dirs = path
        .axis
        .windows(2)
        .map(|p| unit(p[0], p[1]))
        .collect::<Vec<_>>();
    let seam = if closed {
        Some(path_join(edge_dirs[last - 1], edge_dirs[0])?)
    } else {
        None
    };
    let mut joins = vec![seam.unwrap_or(edge_dirs[0])];
    for d in edge_dirs.windows(2) {
        joins.push(path_join(d[0], d[1])?);
    }
    joins.push(seam.unwrap_or(edge_dirs[last - 1]));
    for (i, p) in path.axis.windows(2).enumerate() {
        let n = (p[0].distance(p[1]) / step).ceil();
        if !n.is_finite() || n > 100_000. || centers.len() + (n as usize) > 200_000 {
            return Err(TerrainError::TooManySections);
        }
        let n = (n as usize).max(1);
        for k in 0..n {
            let t = k as f64 / n as f64;
            centers.push(p[0].offset((p[1].x - p[0].x) * t, (p[1].y - p[0].y) * t));
            // Subdivide the joined side edges, rather than abruptly switching
            // to the unjoined normal at the next station. Otherwise a station
            // closer than the corner inset would turn the strip back on itself.
            directions.push([
                joins[i][0] + (joins[i + 1][0] - joins[i][0]) * t,
                joins[i][1] + (joins[i + 1][1] - joins[i][1]) * t,
            ]);
        }
    }
    centers.push(path.axis[last]);
    directions.push(joins[last]);
    let mut vertices = Vec::with_capacity(centers.len() * 2);
    for (center, [dx, dy]) in centers.into_iter().zip(directions) {
        let h = path.width / 2.0;
        for sign in [1.0, -1.0] {
            let p = center.offset(-dy * h * sign, dx * h * sign);
            vertices.push(Sample {
                at: p,
                elevation: 0.,
            });
        }
    }
    let mut triangles = Vec::new();
    for i in 0..vertices.len() / 2 - 1 {
        let a = i * 2;
        triangles.extend([[a, a + 1, a + 3], [a, a + 3, a + 2]]);
    }
    Ok(DrapedPath {
        vertices,
        triangles,
    })
}

/// A true width-aware native path footprint (unioned offsets, including
/// self crossings and closed loops). Unlike legacy station ribbons this can
/// represent a ring's hole and collapsed tight inside turns without overlap.
/// Local f64 rebasing keeps robust offset/ear clipping away from large survey
/// coordinates. Output triangles cover the footprint once, not multiplied at
/// self intersections. Independent paths still remain distinct editable axes.
pub fn native_path_triangles(path: &PathDesign) -> Result<Vec<[Point2; 3]>, TerrainError> {
    use geo::{
        Area, LineString,
        algorithm::buffer::{Buffer, BufferStyle, LineCap, LineJoin},
    };
    path.validate()?;
    if path.axis.len() > 8192 {
        return Err(TerrainError::TooManySections);
    }
    let origin = path.axis[0];
    // Native landscape-scale offset, not an unbounded arbitrary GIS buffer.
    // Preserve sub-millimetre f64 offsets even at large survey origins.
    if origin.x.abs() > 1e12
        || origin.y.abs() > 1e12
        || path
            .axis
            .iter()
            .any(|p| (p.x - origin.x).abs() > 1e6 || (p.y - origin.y).abs() > 1e6)
    {
        return Err(TerrainError::TooManySections);
    }
    // Most lattice/network pieces are just one segment: exact rectangle,
    // no overlay allocation or artificial subdivisions.
    if path.axis.len() == 2 {
        let [dx, dy] = unit(origin, path.axis[1]);
        let half = path.width * 0.5;
        let a = origin.offset(-dy * half, dx * half);
        let b = origin.offset(dy * half, -dx * half);
        let c = path.axis[1].offset(-dy * half, dx * half);
        let d = path.axis[1].offset(dy * half, -dx * half);
        return Ok(vec![[a, b, d], [a, d, c]]);
    }
    let mut coords = path
        .axis
        .iter()
        .map(|p| (p.x - origin.x, p.y - origin.y))
        .collect::<Vec<_>>();
    // Butt-cap buffer APIs regard a repeated start point as two open ends.
    // Repeat the incoming edge ahead of a closed loop so the seam is an
    // interior join at least once. Offset union removes the duplicate edge.
    if coords.len() >= 4 && coords.first() == coords.last() {
        coords.insert(0, coords[coords.len() - 2]);
    }
    let line = LineString::from(coords);
    let footprint = line.buffer_with_style(
        BufferStyle::new(path.width * 0.5)
            .line_cap(LineCap::Butt)
            .line_join(LineJoin::Miter(std::f64::consts::FRAC_PI_3)),
    );
    let mut result = Vec::new();
    let mut covered = 0.;
    let expected = footprint.unsigned_area();
    if !expected.is_finite() || expected < TOLERANCE_M * TOLERANCE_M {
        return Err(TerrainError::InvalidPath);
    }
    for polygon in &footprint.0 {
        let mut coordinates = Vec::new();
        let mut holes = Vec::new();
        for (i, ring) in std::iter::once(polygon.exterior())
            .chain(polygon.interiors())
            .enumerate()
        {
            let end = ring
                .0
                .len()
                .saturating_sub(usize::from(ring.0.first() == ring.0.last()));
            if end < 3 {
                return Err(TerrainError::InvalidPath);
            }
            if i > 0 {
                holes.push(coordinates.len() / 2);
            }
            for p in &ring.0[..end] {
                coordinates.extend([p.x, p.y]);
            }
        }
        if coordinates.len() > 200_000 || coordinates.iter().any(|p| !p.is_finite()) {
            return Err(TerrainError::TooManySections);
        }
        let indices =
            earcutr::earcut(&coordinates, &holes, 2).map_err(|_| TerrainError::InvalidPath)?;
        for tri in indices.as_chunks::<3>().0 {
            let local = tri.map(|i| Point2::new(coordinates[2 * i], coordinates[2 * i + 1]));
            let [a, b, c] = local;
            let area = ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5;
            if area <= 1e-12 {
                continue;
            }
            covered += area;
            result.push(local.map(|p| origin.offset(p.x, p.y)));
            if result.len() > 200_000 {
                return Err(TerrainError::TooManySections);
            }
        }
    }
    if result.is_empty() || (covered - expected).abs() > 1e-6 * expected.max(1.) {
        return Err(TerrainError::InvalidPath);
    }
    Ok(result)
}

pub fn drape_path(tin: &Tin, path: &PathDesign, step: f64) -> Result<DrapedPath, TerrainError> {
    let mut ribbon = path_ribbon(path, step)?;
    for v in &mut ribbon.vertices {
        v.elevation = tin
            .sample(v.at)
            .ok_or(TerrainError::OutsideSurface)?
            .elevation;
    }
    Ok(ribbon)
}

/// Blends meadow and exposed soil according to slope; values are linear weights summing to one.
pub fn slope_weights(degrees: f64) -> [f64; 2] {
    let t = ((degrees - 12.0) / 28.0).clamp(0.0, 1.0);
    [1.0 - t, t]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source() -> TerrainSource {
        let a = Point2::new(500_000.0, 6_000_000.0);
        TerrainSource {
            samples: [(0., 0.), (100., 0.), (100., 100.), (0., 100.)]
                .into_iter()
                .map(|(x, y)| Sample {
                    at: a.offset(x, y),
                    elevation: 10.0 + 0.1 * x + 0.2 * y,
                })
                .collect(),
            breaklines: vec![vec![0, 2]],
        }
    }
    #[test]
    fn closed_ring_ribbon_has_exact_miter_seam_and_area() {
        let a = Point2::new(500_000., 6_000_000.);
        let path = PathDesign {
            axis: vec![
                a,
                a.offset(10., 0.),
                a.offset(10., 10.),
                a.offset(0., 10.),
                a,
            ],
            width: 2.,
        };
        let ribbon = path_ribbon(&path, 0.75).unwrap();
        let n = ribbon.vertices.len();
        assert_eq!(ribbon.vertices[0], ribbon.vertices[n - 2]);
        assert_eq!(ribbon.vertices[1], ribbon.vertices[n - 1]);
        let area = ribbon
            .triangles
            .iter()
            .map(|i| {
                let [a, b, c] = i.map(|i| ribbon.vertices[i].at);
                ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5
            })
            .sum::<f64>();
        assert!((area - 80.).abs() < 1e-7);
    }
    #[test]
    fn native_path_union_preserves_ring_hole_and_handles_acute_crossings() {
        let a = Point2::new(500_000., 6_000_000.);
        let axis = |coords: &[(f64, f64)]| {
            coords
                .iter()
                .map(|&(x, y)| a.offset(x, y))
                .collect::<Vec<_>>()
        };
        let area = |tri: &[Point2; 3]| {
            let [a, b, c] = *tri;
            ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5
        };
        let ring = PathDesign {
            axis: axis(&[(0., 0.), (10., 0.), (10., 10.), (0., 10.), (0., 0.)]),
            width: 2.,
        };
        let mesh = native_path_triangles(&ring).unwrap();
        assert!(
            (mesh.iter().map(area).sum::<f64>() - 80.).abs() < 1e-4,
            "square miter ring area {}",
            mesh.iter().map(area).sum::<f64>()
        );
        let center = a.offset(5., 5.);
        assert!(
            mesh.iter().all(|t| {
                let sign = |p: Point2, q: Point2| {
                    (q.x - p.x) * (center.y - p.y) - (q.y - p.y) * (center.x - p.x)
                };
                let v = [sign(t[0], t[1]), sign(t[1], t[2]), sign(t[2], t[0])];
                v.iter().any(|s| *s > 1e-8) && v.iter().any(|s| *s < -1e-8)
            }),
            "ring interior must remain open"
        );
        let crossing = PathDesign {
            axis: axis(&[(0., 0.), (8., 8.), (0., 8.), (8., 0.)]),
            width: 2.,
        };
        let mesh = native_path_triangles(&crossing).unwrap();
        // Distinct crossing arms share their surface once; sum of authored
        // axis lengths times width would double count crossing overlap.
        let naive = crossing
            .axis
            .windows(2)
            .map(|t| t[0].distance(t[1]) * 2.)
            .sum::<f64>();
        assert!(mesh.iter().map(area).sum::<f64>() < naive - 0.1);
        assert!(
            mesh.iter()
                .all(|t| area(t) > 0. && t.iter().all(|p| p.finite()))
        );
        let acute = PathDesign {
            axis: axis(&[(0., 0.), (10., 0.), (0.1, 0.1)]),
            width: 3.,
        };
        let mesh = native_path_triangles(&acute).unwrap();
        assert!(mesh.iter().map(area).sum::<f64>() < 45.);
    }
    #[test]
    fn sloped_plane_and_constraints() {
        let t = source().build().unwrap();
        assert_eq!(t.constraint_count(), 1);
        let s = t.sample(Point2::new(500_033.333, 6_000_055.555)).unwrap();
        assert!((s.elevation - (10.0 + 3.3333 + 11.111)).abs() < TOLERANCE_M);
        assert!((s.slope_degrees - 0.1_f64.hypot(0.2).atan().to_degrees()).abs() < 1e-9);
        assert!(t.sample(Point2::new(499_999.0, 6_000_000.0)).is_none());
    }
    #[test]
    fn edit_and_drape() {
        let src = source();
        let raised = src.with_height(2, 55.0).unwrap().build().unwrap();
        assert_eq!(raised.sample(src.samples[2].at).unwrap().elevation, 55.0);
        let path = PathDesign {
            axis: vec![
                src.samples[0].at.offset(10.0, 10.0),
                src.samples[0].at.offset(50.0, 50.0),
                src.samples[0].at.offset(80.0, 55.0),
            ],
            width: 4.0,
        };
        let mesh = drape_path(&raised, &path, 2.0).unwrap();
        assert!(
            mesh.vertices
                .iter()
                .all(|v| (v.elevation - raised.sample(v.at).unwrap().elevation).abs() < 1e-9)
        );
        assert!(path.excludes(path.axis[1], 0.0));
        assert!(!path.excludes(src.samples[0].at, 0.0));
    }
    #[test]
    fn rejects_bad_edges() {
        let mut s = source();
        s.breaklines.push(vec![1, 3]);
        assert!(matches!(s.build(), Err(TerrainError::CrossingBreakline)));
        s.breaklines = vec![vec![0, 99]];
        assert!(matches!(s.build(), Err(TerrainError::InvalidBreakline)));
    }
}
