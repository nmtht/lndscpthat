//! Planar design primitives in SI metres, CPU/f64. No renderer dependency.
use serde::{Deserialize, Serialize};
use std::{error::Error, f64::consts::TAU, fmt};

pub mod v2;

pub const TOLERANCE_M: f64 = 0.001;
const MAX_ARC_SEGMENTS: usize = 200_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point2 {
    pub x: f64,
    pub y: f64,
}
impl Point2 {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
    pub fn offset(self, dx: f64, dy: f64) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }
    fn relative(self, origin: Self) -> Self {
        Self::new(self.x - origin.x, self.y - origin.y)
    }
    fn cross(self, other: Self) -> f64 {
        self.x * other.y - self.y * other.x
    }
    fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeometryError {
    NonFinite,
    TooFewVertices,
    ShortEdge,
    SelfIntersection,
    Degenerate,
    InvalidArc,
    InvalidTransform,
    TooManySegments,
    Triangulation,
}
impl fmt::Display for GeometryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for GeometryError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Point {
        at: Point2,
    },
    Polyline {
        vertices: Vec<Point2>,
    },
    Arc {
        center: Point2,
        radius: f64,
        start: f64,
        sweep: f64,
    },
    Polygon {
        vertices: Vec<Point2>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similarity2 {
    pub pivot: Point2,
    pub translation: Point2,
    pub rotation: f64,
    pub scale: f64,
}
impl Similarity2 {
    pub fn translation(dx: f64, dy: f64) -> Self {
        Self {
            pivot: Point2::default(),
            translation: Point2::new(dx, dy),
            rotation: 0.0,
            scale: 1.0,
        }
    }
    fn valid(self) -> bool {
        self.pivot.finite()
            && self.translation.finite()
            && self.rotation.is_finite()
            && self.scale.is_finite()
            && self.scale > 0.0
    }
    fn apply(self, p: Point2) -> Point2 {
        let q = p.relative(self.pivot);
        let (s, c) = self.rotation.sin_cos();
        self.pivot.offset(
            self.translation.x + self.scale * (c * q.x - s * q.y),
            self.translation.y + self.scale * (s * q.x + c * q.y),
        )
    }
}

fn finite(points: &[Point2]) -> Result<(), GeometryError> {
    if points.iter().all(|p| p.finite()) {
        Ok(())
    } else {
        Err(GeometryError::NonFinite)
    }
}
fn edges(vertices: &[Point2], closed: bool) -> impl Iterator<Item = (Point2, Point2)> + '_ {
    vertices
        .windows(2)
        .map(|p| (p[0], p[1]))
        .chain(closed.then(|| (*vertices.last().expect("closed nonempty"), vertices[0])))
}
fn validate_vertices(vertices: &[Point2], closed: bool) -> Result<(), GeometryError> {
    if vertices.len() < if closed { 3 } else { 2 } {
        return Err(GeometryError::TooFewVertices);
    }
    finite(vertices)?;
    if edges(vertices, closed).any(|(a, b)| a.distance(b) < TOLERANCE_M) {
        return Err(GeometryError::ShortEdge);
    }
    Ok(())
}
fn arc_point(center: Point2, radius: f64, angle: f64) -> Point2 {
    center.offset(radius * angle.cos(), radius * angle.sin())
}
fn angular_offset(angle: f64, start: f64, sweep: f64) -> f64 {
    if sweep >= 0.0 {
        (angle - start).rem_euclid(TAU)
    } else {
        (start - angle).rem_euclid(TAU)
    }
}

impl Shape {
    pub fn validate(&self) -> Result<(), GeometryError> {
        match self {
            Self::Point { at } => finite(&[*at]),
            Self::Polyline { vertices } => validate_vertices(vertices, false),
            Self::Polygon { vertices } => {
                validate_vertices(vertices, true)?;
                if polygon_self_intersects(vertices) {
                    return Err(GeometryError::SelfIntersection);
                }
                if polygon_area(vertices).abs() < TOLERANCE_M * TOLERANCE_M {
                    return Err(GeometryError::Degenerate);
                }
                Ok(())
            }
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                finite(&[*center])?;
                if !radius.is_finite()
                    || !start.is_finite()
                    || !sweep.is_finite()
                    || *radius < TOLERANCE_M
                    || sweep.abs() > TAU + 1e-12
                    || radius * sweep.abs() < TOLERANCE_M
                {
                    return Err(GeometryError::InvalidArc);
                }
                if !arc_point(*center, *radius, *start).finite()
                    || !arc_point(*center, *radius, start + sweep).finite()
                {
                    return Err(GeometryError::NonFinite);
                }
                Ok(())
            }
        }
    }
    pub fn transformed(&self, t: Similarity2) -> Result<Self, GeometryError> {
        if !t.valid() {
            return Err(GeometryError::InvalidTransform);
        }
        let out = match self {
            Self::Point { at } => Self::Point { at: t.apply(*at) },
            Self::Polyline { vertices } => Self::Polyline {
                vertices: vertices.iter().map(|&p| t.apply(p)).collect(),
            },
            Self::Polygon { vertices } => Self::Polygon {
                vertices: vertices.iter().map(|&p| t.apply(p)).collect(),
            },
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => Self::Arc {
                center: t.apply(*center),
                radius: radius * t.scale,
                start: (start + t.rotation).rem_euclid(TAU),
                sweep: *sweep,
            },
        };
        out.validate()?;
        Ok(out)
    }
    pub fn contour(&self, max_error: f64) -> Result<Vec<Point2>, GeometryError> {
        self.validate()?;
        match self {
            Self::Point { at } => Ok(vec![*at]),
            Self::Polyline { vertices } => Ok(vertices.clone()),
            Self::Polygon { vertices } => {
                let mut p = vertices.clone();
                p.push(vertices[0]);
                Ok(p)
            }
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                if !max_error.is_finite() || max_error <= 0.0 {
                    return Err(GeometryError::InvalidArc);
                }
                // Stable sagitta formula: theta = 4 asin(sqrt(h / (2r))).
                let theta = 4.0 * (max_error / (2.0 * radius)).clamp(0.0, 0.5).sqrt().asin();
                let segments = (sweep.abs() / theta).ceil().max(1.0);
                if !segments.is_finite() || segments > MAX_ARC_SEGMENTS as f64 {
                    return Err(GeometryError::TooManySegments);
                }
                let n = segments as usize;
                Ok((0..=n)
                    .map(|i| arc_point(*center, *radius, start + sweep * i as f64 / n as f64))
                    .collect())
            }
        }
    }
    pub fn area(&self) -> Option<f64> {
        match self {
            Self::Polygon { vertices } => Some(polygon_area(vertices).abs()),
            _ => None,
        }
    }
    pub fn snap_points(&self) -> Vec<Point2> {
        match self {
            Self::Point { at } => vec![*at],
            Self::Polyline { vertices } | Self::Polygon { vertices } => vertices.clone(),
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => vec![
                arc_point(*center, *radius, *start),
                arc_point(*center, *radius, start + sweep),
                *center,
            ],
        }
    }
    pub fn closest_point(&self, target: Point2) -> Option<Point2> {
        if !target.finite() {
            return None;
        }
        match self {
            Self::Point { at } => Some(*at),
            Self::Polyline { vertices } | Self::Polygon { vertices } => {
                if vertices.len() < 2 {
                    return None;
                }
                edges(vertices, matches!(self, Self::Polygon { .. }))
                    .map(|(a, b)| closest_on_segment(target, a, b))
                    .min_by(|a, b| a.distance(target).total_cmp(&b.distance(target)))
            }
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let q = target.relative(*center);
                let angle = q.y.atan2(q.x);
                if angular_offset(angle, *start, *sweep) <= sweep.abs() {
                    Some(arc_point(*center, *radius, angle))
                } else {
                    let a = arc_point(*center, *radius, *start);
                    let b = arc_point(*center, *radius, start + sweep);
                    Some(if a.distance(target) <= b.distance(target) {
                        a
                    } else {
                        b
                    })
                }
            }
        }
    }
}

pub fn closest_on_segment(target: Point2, a: Point2, b: Point2) -> Point2 {
    let ab = b.relative(a);
    let l2 = ab.dot(ab);
    if l2 == 0.0 {
        return a;
    }
    let t = (target.relative(a).dot(ab) / l2).clamp(0.0, 1.0);
    a.offset(t * ab.x, t * ab.y)
}

/// Signed shoelace area about a local origin avoids large-coordinate cancellation.
pub fn polygon_area(vertices: &[Point2]) -> f64 {
    let Some(&origin) = vertices.first() else {
        return 0.0;
    };
    if vertices.len() < 3 {
        return 0.0;
    }
    edges(vertices, true)
        .map(|(a, b)| a.relative(origin).cross(b.relative(origin)))
        .sum::<f64>()
        * 0.5
}

fn near_segment(p: Point2, a: Point2, b: Point2) -> bool {
    closest_on_segment(p, a, b).distance(p) < TOLERANCE_M * 0.5
}
fn segments_cross(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let ab = b.relative(a);
    let cd = d.relative(c);
    let o1 = ab.cross(c.relative(a));
    let o2 = ab.cross(d.relative(a));
    let o3 = cd.cross(a.relative(c));
    let o4 = cd.cross(b.relative(c));
    ((o1 > 0.0 && o2 < 0.0 || o1 < 0.0 && o2 > 0.0)
        && (o3 > 0.0 && o4 < 0.0 || o3 < 0.0 && o4 > 0.0))
        || near_segment(a, c, d)
        || near_segment(b, c, d)
        || near_segment(c, a, b)
        || near_segment(d, a, b)
}
// Keep the previous exact pairwise predicate as an oracle and exceptional
// fallback (nonfinite or overflow-scale input to this public helper).
fn polygon_self_intersects_quadratic(v: &[Point2]) -> bool {
    let n = v.len();
    if n < 3 {
        return true;
    }
    for i in 0..n {
        if adjacent_edges_double_back(v, i) {
            return true;
        }
        for j in i + 1..n {
            if j == i + 1 || i == 0 && j == n - 1 {
                continue;
            }
            if segments_cross(v[i], v[(i + 1) % n], v[j], v[(j + 1) % n]) {
                return true;
            }
        }
    }
    false
}
fn adjacent_edges_double_back(v: &[Point2], i: usize) -> bool {
    let n = v.len();
    let prior = v[(i + n - 1) % n].relative(v[i]);
    let next = v[(i + 1) % n].relative(v[i]);
    prior.dot(next) > 0.0
        && prior.cross(next).abs()
            <= TOLERANCE_M * 0.5 * prior.x.hypot(prior.y).min(next.x.hypot(next.y))
}
/// Same legacy adjacency and contact predicate, with a conservative broad phase.
/// A true crossing needs overlapping bounds; endpoint-near-segment needs
/// bounds separated by less than 0.5 mm. Additional floating-point padding
/// only broadens candidate selection; it never changes the exact predicate.
pub fn polygon_self_intersects(v: &[Point2]) -> bool {
    let n = v.len();
    if n < 16
        || v.iter()
            .any(|p| !p.finite() || p.x.abs() > 1e100 || p.y.abs() > 1e100)
    {
        return polygon_self_intersects_quadratic(v);
    }
    if (0..n).any(|i| adjacent_edges_double_back(v, i)) {
        return true;
    }
    #[derive(Clone, Copy)]
    struct BoxedEdge {
        i: usize,
        min_x: f64,
        max_x: f64,
        min_y: f64,
        max_y: f64,
    }
    let scale = v
        .iter()
        .map(|p| p.x.abs().max(p.y.abs()))
        .fold(1., f64::max);
    let margin = TOLERANCE_M * 0.5 + 8. * f64::EPSILON * scale;
    // Subtract the nearby endpoints instead of adding 0.5mm to a large
    // world coordinate, which can round the expansion away at far origins.
    let separated = |max: f64, min: f64| min > max && min - max > margin;
    let mut bounds = v
        .iter()
        .copied()
        .zip(v.iter().copied().cycle().skip(1))
        .take(n)
        .enumerate()
        .map(|(i, (a, b))| BoxedEdge {
            i,
            min_x: a.x.min(b.x),
            max_x: a.x.max(b.x),
            min_y: a.y.min(b.y),
            max_y: a.y.max(b.y),
        })
        .collect::<Vec<_>>();
    bounds.sort_unstable_by(|a, b| {
        a.min_x
            .total_cmp(&b.min_x)
            .then(a.min_y.total_cmp(&b.min_y))
            .then(a.i.cmp(&b.i))
    });
    let mut active: Vec<BoxedEdge> = Vec::new();
    for a in bounds {
        active.retain(|b| !separated(b.max_x, a.min_x));
        for b in &active {
            let (i, j) = (a.i.min(b.i), a.i.max(b.i));
            if j == i + 1
                || i == 0 && j == n - 1
                || separated(a.max_y, b.min_y)
                || separated(b.max_y, a.min_y)
            {
                continue;
            }
            // Original orientation/order and endpoint proximity checks are
            // unchanged. Only provably separated boxes were omitted.
            if segments_cross(v[i], v[(i + 1) % n], v[j], v[(j + 1) % n]) {
                return true;
            }
        }
        active.push(a);
    }
    false
}

pub fn triangulate(vertices: &[Point2]) -> Result<Vec<usize>, GeometryError> {
    Shape::Polygon {
        vertices: vertices.to_vec(),
    }
    .validate()?;
    let origin = vertices[0];
    let flattened = vertices
        .iter()
        .flat_map(|p| {
            let q = p.relative(origin);
            [q.x, q.y]
        })
        .collect::<Vec<_>>();
    let triangles =
        earcutr::earcut(&flattened, &[], 2).map_err(|_| GeometryError::Triangulation)?;
    if triangles.is_empty()
        || triangles.len() % 3 != 0
        || triangles.iter().any(|&i| i >= vertices.len())
    {
        return Err(GeometryError::Triangulation);
    }
    let area = triangles
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[a, b, c]| {
            vertices[b]
                .relative(vertices[a])
                .cross(vertices[c].relative(vertices[a]))
                .abs()
                * 0.5
        })
        .sum::<f64>();
    let reference = polygon_area(vertices).abs();
    if (area - reference).abs() > reference * 1e-9 + TOLERANCE_M * TOLERANCE_M {
        return Err(GeometryError::Triangulation);
    }
    Ok(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn square(x: f64, y: f64) -> Vec<Point2> {
        vec![
            Point2::new(x, y),
            Point2::new(x + 10.0, y),
            Point2::new(x + 10.0, y + 10.0),
            Point2::new(x, y + 10.0),
        ]
    }
    #[test]
    fn sweep_equals_old_predicate_for_near_contacts_and_far_origins() {
        for origin in [
            Point2::new(0., 0.),
            Point2::new(6_000_000., 5_000_000.),
            Point2::new(1e12, -1e12),
        ] {
            for gap in [0., 0.0002, 0.00049, 0.0005, 0.00051, 0.0008, 0.003, 0.2] {
                // Two inward fingers meet/touch/nearly touch. Extra collinear
                // samples ensure the new sweep, not its small-n fallback, runs.
                let ring = vec![
                    Point2::new(0., 0.),
                    Point2::new(1., 0.),
                    Point2::new(2., 0.),
                    Point2::new(4., 0.),
                    Point2::new(4., 3. - gap / 2.),
                    Point2::new(6., 3. - gap / 2.),
                    Point2::new(6., 0.),
                    Point2::new(8., 0.),
                    Point2::new(10., 0.),
                    Point2::new(10., 2.),
                    Point2::new(10., 4.),
                    Point2::new(10., 6.),
                    Point2::new(8., 6.),
                    Point2::new(6., 6.),
                    Point2::new(6., 3. + gap / 2.),
                    Point2::new(4., 3. + gap / 2.),
                    Point2::new(4., 6.),
                    Point2::new(2., 6.),
                    Point2::new(0., 6.),
                    Point2::new(0., 4.),
                    Point2::new(0., 2.),
                ];
                let ring = ring
                    .into_iter()
                    .map(|p| origin.offset(p.x, p.y))
                    .collect::<Vec<_>>();
                assert_eq!(
                    polygon_self_intersects(&ring),
                    polygon_self_intersects_quadratic(&ring),
                    "gap={gap}, origin={origin:?}"
                );
                if origin == Point2::default() && gap == 0.00049 {
                    assert!(polygon_self_intersects(&ring));
                }
                if origin == Point2::default() && gap == 0.00051 {
                    assert!(!polygon_self_intersects(&ring));
                }
                let mut crossed = ring.clone();
                crossed.swap(8, 12);
                assert_eq!(
                    polygon_self_intersects(&crossed),
                    polygon_self_intersects_quadratic(&crossed)
                );
                let mut retrace = ring.clone();
                retrace[7] = retrace[9];
                assert_eq!(
                    polygon_self_intersects(&retrace),
                    polygon_self_intersects_quadratic(&retrace)
                );
            }
        }
    }
    #[test]
    fn sweep_matches_quadratic_many_deterministic_random_and_degenerate_rings() {
        let mut state = 0x91f76af6821be2a7u64;
        let mut rand = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 11) as f64) / (1u64 << 53) as f64
        };
        for case in 0..500 {
            let n = 16 + case % 100;
            let o = if case % 2 == 0 {
                Point2::new(6e6, -5e6)
            } else {
                Point2::new(0., 0.)
            };
            let mut ring = (0..n)
                .map(|i| {
                    let a = TAU * i as f64 / n as f64;
                    let r = 5. + 15. * rand();
                    o.offset(a.cos() * r, a.sin() * r)
                })
                .collect::<Vec<_>>();
            if case % 3 == 0 {
                let a = (rand() * n as f64) as usize;
                let b = (rand() * n as f64) as usize;
                ring.swap(a, b);
            }
            if case % 7 == 0 {
                ring[n / 2] = ring[n / 2 - 2];
            }
            if case % 11 == 0 {
                ring[n / 2] = ring[0].offset(rand() * 0.001, rand() * 0.001);
            }
            assert_eq!(
                polygon_self_intersects(&ring),
                polygon_self_intersects_quadratic(&ring),
                "case {case}"
            );
        }
        let mut bad = vec![Point2::default(); 20];
        bad[3].x = f64::NAN;
        assert_eq!(
            polygon_self_intersects(&bad),
            polygon_self_intersects_quadratic(&bad)
        );
    }
    #[test]
    fn actual_c_radial_outline_exact_old_oracle_and_timing() {
        #[derive(Deserialize)]
        struct Fixture {
            outer: Vec<Point2>,
        }
        let f: Fixture =
            serde_json::from_str(include_str!("../tests/fixtures/p3-c-radial-outline.json"))
                .unwrap();
        assert_eq!(f.outer.len(), 3854);
        let t = std::time::Instant::now();
        let old = polygon_self_intersects_quadratic(&f.outer);
        let old_ms = t.elapsed().as_secs_f64() * 1000.;
        let t = std::time::Instant::now();
        let new = polygon_self_intersects(&f.outer);
        let new_ms = t.elapsed().as_secs_f64() * 1000.;
        assert!(!old);
        assert_eq!(old, new);
        eprintln!(
            "actual C Radial authored ring {} vertices, old quadratic {:.3} ms, broad phase {:.3} ms",
            f.outer.len(),
            old_ms,
            new_ms
        );
    }
    #[test]
    fn large_coordinates() {
        let p = square(6_000_000.0, 5_000_000.0);
        assert!((polygon_area(&p) - 100.0).abs() < 1e-6);
        assert_eq!(triangulate(&p).unwrap().len(), 6);
    }
    #[test]
    fn concave_and_crossed() {
        let mut p = square(0.0, 0.0);
        p.insert(2, Point2::new(4.0, 4.0));
        assert_eq!(triangulate(&p).unwrap().len(), 9);
        p = square(0.0, 0.0);
        p.swap(1, 2);
        assert_eq!(triangulate(&p), Err(GeometryError::SelfIntersection));
    }
    #[test]
    fn arcs_and_snaps() {
        let s = Shape::Arc {
            center: Point2::new(0.0, 0.0),
            radius: 10.0,
            start: 0.0,
            sweep: std::f64::consts::FRAC_PI_2,
        };
        let p = s.contour(TOLERANCE_M).unwrap();
        for q in p.windows(2) {
            let mid = Point2::new((q[0].x + q[1].x) / 2.0, (q[0].y + q[1].y) / 2.0);
            assert!(10.0 - mid.distance(Point2::default()) <= TOLERANCE_M + 1e-10);
        }
        assert!(
            (s.closest_point(Point2::new(11.0, 9.0))
                .unwrap()
                .distance(Point2::default())
                - 10.0)
                .abs()
                < 1e-10
        );
    }
    #[test]
    fn reject_degenerate() {
        assert!(
            Shape::Polyline {
                vertices: vec![Point2::default(), Point2::new(0.0001, 0.0)]
            }
            .validate()
            .is_err()
        );
        assert!(
            Shape::Point {
                at: Point2::new(f64::NAN, 0.0)
            }
            .validate()
            .is_err()
        );
    }
}
