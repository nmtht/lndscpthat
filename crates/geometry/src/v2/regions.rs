use super::*;
use geo::{
    BooleanOps, Contains, Coord, Line, LineString, MultiPolygon, Polygon, Relate,
    algorithm::unary_union,
    coordinate_position::CoordPos,
    dimensions::Dimensions,
    line_intersection::{LineIntersection, line_intersection},
};
use std::collections::BTreeSet;

const MAX_OVERLAY_VERTICES: usize = MAX_SAMPLES * 8;
const MAX_SWEEP_AREA_M2: f64 = 1e-4;
fn coord(p: Point2, origin: Point2) -> Coord<f64> {
    Coord {
        x: p.x - origin.x,
        y: p.y - origin.y,
    }
}
fn world(c: Coord<f64>, origin: Point2) -> Point2 {
    origin.offset(c.x, c.y)
}
fn parameter_on(a: Point2, b: Point2, p: Point2) -> f64 {
    let ab = relative(b, a);
    let ap = relative(p, a);
    (dot(ap, ab) / dot(ab, ab)).clamp(0.0, 1.0)
}

/// Robust local segment intersection of finite, nondegenerate chords. No
/// proximity-as-crossing rule: author snapping must explicitly move inputs.
pub fn segment_intersection(
    a: Point2,
    b: Point2,
    c: Point2,
    d: Point2,
) -> Option<SegmentIntersection> {
    if [a, b, c, d].iter().any(|p| point_valid(*p).is_err()) || a == b || c == d {
        return None;
    }
    let p = Line::new(coord(a, a), coord(b, a));
    let q = Line::new(coord(c, a), coord(d, a));
    let intersection = line_intersection(p, q)?;
    let param = |x: Coord<f64>| {
        let pt = world(x, a);
        (pt, parameter_on(a, b, pt), parameter_on(c, d, pt))
    };
    match intersection {
        LineIntersection::SinglePoint { intersection, .. } => {
            let (mut point, t, u) = param(intersection);
            // Preserve exact shared source endpoints, not rebased equivalents.
            for x in [a, b, c, d] {
                if coord(x, a) == intersection {
                    point = x;
                    break;
                }
            }
            Some(SegmentIntersection::Point { point, t, u })
        }
        LineIntersection::Collinear { intersection } => {
            let (mut start, mut t0, mut u0) = param(intersection.start);
            let (mut end, mut t1, mut u1) = param(intersection.end);
            if t0 > t1 {
                std::mem::swap(&mut start, &mut end);
                std::mem::swap(&mut t0, &mut t1);
                std::mem::swap(&mut u0, &mut u1);
            }
            if start == end || t0 == t1 {
                Some(SegmentIntersection::Point {
                    point: start,
                    t: t0,
                    u: u0,
                })
            } else {
                Some(SegmentIntersection::Overlap {
                    start,
                    end,
                    t0,
                    t1,
                    u0,
                    u1,
                })
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: Point2,
    max: Point2,
}
impl Bounds {
    fn new(a: Point2, b: Point2) -> Self {
        Self {
            min: Point2::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point2::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }
    fn points<'a>(p: impl IntoIterator<Item = &'a Point2>) -> Option<Self> {
        let mut i = p.into_iter();
        let &a = i.next()?;
        let mut r = Self::new(a, a);
        for &p in i {
            r.min.x = r.min.x.min(p.x);
            r.min.y = r.min.y.min(p.y);
            r.max.x = r.max.x.max(p.x);
            r.max.y = r.max.y.max(p.y);
        }
        Some(r)
    }
    fn overlaps(self, b: Self) -> bool {
        self.max.x >= b.min.x
            && b.max.x >= self.min.x
            && self.max.y >= b.min.y
            && b.max.y >= self.min.y
    }
    fn contains(self, p: Point2) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
    fn max_span(self) -> f64 {
        (self.max.x - self.min.x).max(self.max.y - self.min.y)
    }
}
#[derive(Clone, Copy)]
struct Edge {
    a: Point2,
    b: Point2,
    ring: usize,
    index: usize,
    len: usize,
    bounds: Bounds,
}
fn edges(r: &[Point2], ring: usize) -> impl Iterator<Item = Edge> + '_ {
    r.iter()
        .copied()
        .zip(r.iter().copied().cycle().skip(1))
        .enumerate()
        .map(move |(index, (a, b))| Edge {
            a,
            b,
            ring,
            index,
            len: r.len(),
            bounds: Bounds::new(a, b),
        })
}
fn signed_area(r: &[Point2]) -> f64 {
    super::super::polygon_area(r)
}
fn ring_line(r: &[Point2], origin: Point2) -> LineString<f64> {
    let mut pts = r.iter().map(|&p| coord(p, origin)).collect::<Vec<_>>();
    if let Some(&first) = pts.first() {
        pts.push(first);
    }
    LineString::new(pts)
}
fn polygon(r: &Region2, origin: Point2) -> Polygon<f64> {
    Polygon::new(
        ring_line(&r.outer, origin),
        r.holes.iter().map(|h| ring_line(h, origin)).collect(),
    )
}
fn compare_xy(a: &Point2, b: &Point2) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
}
fn compare_ring(a: &[Point2], b: &[Point2]) -> std::cmp::Ordering {
    for (a, b) in a.iter().zip(b.iter()) {
        let order = compare_xy(a, b);
        if order != std::cmp::Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}
fn canonical_ring(mut p: Vec<Point2>, ccw: bool) -> Vec<Point2> {
    for v in &mut p {
        if v.x == 0.0 {
            v.x = 0.0;
        }
        if v.y == 0.0 {
            v.y = 0.0;
        }
    }
    if (signed_area(&p) > 0.0) != ccw {
        p.reverse();
    }
    if let Some((i, _)) = p
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| compare_xy(a, b))
    {
        p.rotate_left(i);
    }
    p
}
fn validate_ring(r: &[Point2], ring: usize, min_edge: f64) -> Result<(), V2Error> {
    if r.len() < 3 {
        return Err(V2Error::TooFewVertices);
    }
    if r.len() > MAX_SAMPLES {
        return Err(V2Error::WorkBudget);
    }
    local_span(r.iter().copied())?;
    for e in edges(r, ring) {
        let distance = e.a.distance(e.b);
        if distance == 0.0 || distance < min_edge {
            return Err(V2Error::ShortEdge {
                ring,
                edge: e.index,
            });
        }
    }
    let area = signed_area(r).abs();
    if !area.is_finite() || area == 0.0 || (min_edge > 0.0 && area < TOLERANCE_M * TOLERANCE_M) {
        return Err(V2Error::Degenerate { ring });
    }
    Ok(())
}
/// Sweep candidate bounding boxes; robust primitive verifies all possible
/// contacts. Budget includes broad-phase comparisons to avoid pathological
/// vertical/overlapping spans causing unbounded quadratic work.
fn check_edges(es: &mut [Edge]) -> Result<(), V2Error> {
    es.sort_by(|a, b| {
        a.bounds
            .min
            .x
            .total_cmp(&b.bounds.min.x)
            .then(a.bounds.min.y.total_cmp(&b.bounds.min.y))
            .then((a.ring, a.index).cmp(&(b.ring, b.index)))
    });
    let mut active: Vec<usize> = Vec::new();
    let mut pairs = 0usize;
    for i in 0..es.len() {
        let a = es[i];
        active.retain(|&j| es[j].bounds.max.x >= a.bounds.min.x);
        for &j in &active {
            pairs += 1;
            if pairs > MAX_WORK_PAIRS {
                return Err(V2Error::WorkBudget);
            }
            let b = es[j];
            if !a.bounds.overlaps(b.bounds) {
                continue;
            }
            let Some(hit) = segment_intersection(a.a, a.b, b.a, b.b) else {
                continue;
            };
            if a.ring != b.ring {
                return Err(V2Error::RingsTouch {
                    ring: a.ring,
                    other: b.ring,
                });
            }
            let adjacent = (a.index + 1) % a.len == b.index || (b.index + 1) % b.len == a.index;
            if adjacent {
                let shared = if (a.index + 1) % a.len == b.index {
                    a.b
                } else {
                    b.b
                };
                if let SegmentIntersection::Point { point, .. } = hit
                    && point.distance(shared) <= CLOSURE_TOLERANCE_M
                {
                    continue;
                }
            }
            return Err(V2Error::SelfIntersection {
                ring: a.ring,
                edge: a.index,
                other: b.index,
            });
        }
        active.push(i);
    }
    Ok(())
}
impl Region2 {
    /// Author input: no self-touch/crossing, no duplicate closing vertex,
    /// no touching/overlapping holes, edges at least 1 mm.
    pub fn validate(&self) -> Result<(), V2Error> {
        self.validate_with_min(TOLERANCE_M)
    }
    /// Derived topology validation differs only in the short-edge/area floor.
    /// Small valid features from real booleans must survive exactly.
    pub fn validate_topology(&self) -> Result<(), V2Error> {
        self.validate_with_min(0.0)
    }
    fn validate_with_min(&self, min_edge: f64) -> Result<(), V2Error> {
        let count = self.outer.len() + self.holes.iter().map(Vec::len).sum::<usize>();
        if count > MAX_SAMPLES {
            return Err(V2Error::WorkBudget);
        }
        validate_ring(&self.outer, 0, min_edge)?;
        for (i, h) in self.holes.iter().enumerate() {
            validate_ring(h, i + 1, min_edge)?;
        }
        local_span(
            self.outer
                .iter()
                .chain(self.holes.iter().flatten())
                .copied(),
        )?;
        let mut es = edges(&self.outer, 0)
            .chain(
                self.holes
                    .iter()
                    .enumerate()
                    .flat_map(|(i, h)| edges(h, i + 1)),
            )
            .collect::<Vec<_>>();
        check_edges(&mut es)?;
        let origin = self.outer[0];
        let exterior = Polygon::new(ring_line(&self.outer, origin), vec![]);
        let mut holes: Vec<(Bounds, Polygon<f64>, Point2)> = Vec::new();
        for (i, h) in self.holes.iter().enumerate() {
            let p = h[0];
            if !exterior.contains(&geo::Point(coord(p, origin))) {
                return Err(V2Error::HoleOutside { hole: i });
            }
            holes.push((
                Bounds::points(h).expect("validated nonempty hole"),
                Polygon::new(ring_line(h, origin), vec![]),
                p,
            ));
        }
        // Rings cannot intersect (checked above), so nesting/overlap is
        // equivalent to an inside point. Do not allow nested holes.
        let mut pairs = 0;
        for i in 0..holes.len() {
            let (a, ap, at) = &holes[i];
            for (j, (b, bp, bt)) in holes.iter().enumerate().skip(i + 1) {
                pairs += 1;
                if pairs > MAX_WORK_PAIRS {
                    return Err(V2Error::WorkBudget);
                }
                if !a.overlaps(*b) {
                    continue;
                }
                if (a.contains(*bt) && ap.contains(&geo::Point(coord(*bt, origin))))
                    || (b.contains(*at) && bp.contains(&geo::Point(coord(*at, origin))))
                {
                    return Err(V2Error::HolesOverlap { hole: i, other: j });
                }
            }
        }
        if self.area_m2() <= 0.0 || !self.area_m2().is_finite() {
            return Err(V2Error::Degenerate { ring: 0 });
        }
        Ok(())
    }
    fn canonical_unchecked(&self) -> Self {
        let mut holes = self
            .holes
            .iter()
            .map(|h| canonical_ring(h.clone(), false))
            .collect::<Vec<_>>();
        holes.sort_by(|a, b| compare_ring(a, b));
        Self {
            outer: canonical_ring(self.outer.clone(), true),
            holes,
        }
    }
    pub fn canonicalized(&self) -> Result<Self, V2Error> {
        self.validate_topology()?;
        Ok(self.canonical_unchecked())
    }
    pub fn area_m2(&self) -> f64 {
        signed_area(&self.outer).abs()
            - self.holes.iter().map(|h| signed_area(h).abs()).sum::<f64>()
    }
    /// Strict interior (outer and hole boundaries excluded).
    pub fn contains(&self, p: Point2) -> bool {
        if !p.finite() || self.outer.len() < 3 {
            return false;
        }
        let origin = self.outer[0];
        polygon(self, origin).contains(&geo::Point(coord(p, origin)))
    }
    /// Nearest point on any shell/hole boundary; valid input is expected.
    pub fn nearest(&self, p: Point2) -> Option<Point2> {
        if !p.finite() {
            return None;
        }
        std::iter::once(&self.outer)
            .chain(&self.holes)
            .flat_map(|r| edges(r, 0))
            .map(|e| super::super::closest_on_segment(p, e.a, e.b))
            .min_by(|a, b| {
                a.distance(p)
                    .total_cmp(&b.distance(p))
                    .then(compare_xy(a, b))
            })
    }
}
impl MultiRegion2 {
    /// Topological validation of derived multipolygons. Regions may touch at
    /// a point, but never overlap or share an entire edge.
    pub fn validate(&self) -> Result<(), V2Error> {
        if self
            .regions
            .iter()
            .map(|r| r.outer.len() + r.holes.iter().map(Vec::len).sum::<usize>())
            .sum::<usize>()
            > MAX_SAMPLES
        {
            return Err(V2Error::WorkBudget);
        }
        for r in &self.regions {
            r.validate_topology()?;
        }
        if self.regions.is_empty() {
            return Ok(());
        }
        let mut regions = self
            .regions
            .iter()
            .enumerate()
            .map(|(i, r)| (i, Bounds::points(&r.outer).expect("valid region")))
            .collect::<Vec<_>>();
        regions.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x).then(a.0.cmp(&b.0)));
        let mut pairs = 0;
        for (i, (a, ab)) in regions.iter().enumerate() {
            for (b, bb) in regions.iter().skip(i + 1) {
                if bb.min.x > ab.max.x {
                    break;
                }
                pairs += 1;
                if pairs > MAX_WORK_PAIRS {
                    return Err(V2Error::WorkBudget);
                }
                if !ab.overlaps(*bb) {
                    continue;
                }
                let origin = self.regions[*a].outer[0];
                let relation =
                    polygon(&self.regions[*a], origin).relate(&polygon(&self.regions[*b], origin));
                if relation.get(CoordPos::Inside, CoordPos::Inside) == Dimensions::TwoDimensional
                    || relation.get(CoordPos::OnBoundary, CoordPos::OnBoundary)
                        == Dimensions::OneDimensional
                {
                    return Err(V2Error::RegionsOverlap {
                        region: *a,
                        other: *b,
                    });
                }
            }
        }
        Ok(())
    }
    pub fn validate_topology(&self) -> Result<(), V2Error> {
        self.validate()
    }
    fn canonical_unchecked(&self) -> Self {
        let mut regions = self
            .regions
            .iter()
            .map(Region2::canonical_unchecked)
            .collect::<Vec<_>>();
        regions.sort_by(|a, b| compare_ring(&a.outer, &b.outer));
        Self { regions }
    }
    pub fn canonicalized(&self) -> Result<Self, V2Error> {
        self.validate()?;
        Ok(self.canonical_unchecked())
    }
    pub fn area_m2(&self) -> f64 {
        self.regions.iter().map(Region2::area_m2).sum()
    }
    pub fn contains(&self, p: Point2) -> bool {
        self.regions.iter().any(|r| r.contains(p))
    }
    pub fn nearest(&self, p: Point2) -> Option<Point2> {
        self.regions
            .iter()
            .filter_map(|r| r.nearest(p))
            .min_by(|a, b| {
                a.distance(p)
                    .total_cmp(&b.distance(p))
                    .then(compare_xy(a, b))
            })
    }
}
fn to_geo(r: &MultiRegion2, origin: Point2) -> MultiPolygon<f64> {
    MultiPolygon(r.regions.iter().map(|p| polygon(p, origin)).collect())
}
fn from_geo(r: MultiPolygon<f64>, origin: Point2) -> Result<MultiRegion2, V2Error> {
    let ring = |r: &LineString<f64>| -> Result<Vec<Point2>, V2Error> {
        if r.0.len() < 4 || r.0.first() != r.0.last() {
            return Err(V2Error::Precision(
                "overlay returned an open or undersized ring",
            ));
        }
        Ok(r.0[..r.0.len() - 1]
            .iter()
            .map(|&p| world(p, origin))
            .collect())
    };
    let mut regions = Vec::new();
    for p in &r.0 {
        let outer = ring(p.exterior())?;
        let holes = p
            .interiors()
            .iter()
            .map(ring)
            .collect::<Result<Vec<_>, _>>()?;
        regions.push(Region2 { outer, holes });
    }
    let out = MultiRegion2 { regions };
    out.canonicalized()
}
// The locked i_float adapter chooses a power-of-two grid centered on the
// local bbox (~2^29 half-span units), rounding ties away from zero. The
// extent/work check is independent of whether an overlay is actually needed.
fn overlay_bounds(regions: &[&Region2]) -> Result<(Bounds, f64), V2Error> {
    let points = regions
        .iter()
        .flat_map(|r| r.outer.iter().chain(r.holes.iter().flatten()));
    let bounds =
        Bounds::points(points.clone()).ok_or(V2Error::Precision("degenerate overlay extent"))?;
    if points.clone().count() > MAX_OVERLAY_VERTICES {
        return Err(V2Error::WorkBudget);
    }
    local_span(points.copied())?;
    let span = bounds.max_span();
    if span <= 0.0 {
        return Err(V2Error::Precision("degenerate overlay extent"));
    }
    let half = span * 0.5;
    let exponent = 29 - half.log2().round() as i32;
    let grid = 2.0_f64.powi(-exponent);
    if !grid.is_finite() || grid <= 0.0 {
        return Err(V2Error::Precision("invalid overlay integer grid"));
    }
    Ok((bounds, grid))
}

// Same locked adapter input coordinates and tie-away rounding as before.
fn overlay_grid_pair(p: Point2, bounds: Bounds, grid: f64) -> (Point2, Point2) {
    let center = Point2::new(
        (bounds.max.x - bounds.min.x) * 0.5,
        (bounds.max.y - bounds.min.y) * 0.5,
    );
    let component = |v: f64| {
        let scaled = v * grid.recip();
        f64::from((scaled + 0.5_f64.copysign(scaled)) as i32) * grid
    };
    let centered = relative(relative(p, bounds.min), center);
    let snapped = Point2::new(component(centered.x), component(centered.y));
    (centered, snapped)
}
// The moving segment between a,b and qa,qb at any interpolation time lies
// inside their four-point convex hull. If the hull is a quadrilateral, a
// diagonal triangulates it; if one point is interior, one triple is the
// whole hull. Therefore the sum of the two largest of all four triangle
// areas is an upper bound in every ordering (including degenerate contacts).
// Use local coordinates and an explicit conservative floating-point bound:
// differences/products/determinant of coordinates bounded by S contribute
// less than 64 eps*S² absolute error, padded before taking half area.
fn triangle_area_upper(a: Point2, b: Point2, c: Point2) -> f64 {
    let scale = [a, b, c]
        .into_iter()
        .map(|p| p.x.abs().max(p.y.abs()))
        .fold(1., f64::max);
    let det = cross(relative(b, a), relative(c, a)).abs();
    (det + 64. * f64::EPSILON * scale * scale) * 0.5
}
fn edge_sweep_bounds(a: Point2, b: Point2, qa: Point2, qb: Point2) -> (f64, f64) {
    let d = a.distance(qa).max(b.distance(qb));
    // Retain the enclosing oriented rectangle from the established guard as
    // an independent alternative upper bound (pad arithmetic conservatively).
    let rectangle = 2. * d * (a.distance(b) + 2. * d) * (1. + 32. * f64::EPSILON);
    let mut areas = [
        triangle_area_upper(a, b, qa),
        triangle_area_upper(a, b, qb),
        triangle_area_upper(a, qa, qb),
        triangle_area_upper(b, qa, qb),
    ];
    areas.sort_by(f64::total_cmp);
    let hull = (areas[2] + areas[3]) * (1. + 4. * f64::EPSILON);
    (rectangle, rectangle.min(hull))
}

// A valid derived footprint can contain vertices one grid step apart after
// an earlier boolean. Distance <= 2 grid alone is not evidence that these
// vertices collapse. Verify the actual quantized working contours instead.
// This is an audit of the same locked backend input, not a change to source
// or a second polygon approximation. A duplicate rounded vertex may be
// coalesced only if the resulting ring is still valid, retains orientation
// and all holes; an entire thin ring/hole may NEVER disappear. The swept
// edge convex hull (or enclosing rectangle, whichever is tighter) gives a
// conservative symmetric-difference upper bound without moving any author vertices.
fn verify_overlay_grid(
    regions: &[&Region2],
    bounds: Bounds,
    grid: f64,
) -> Result<Option<Vec<Region2>>, V2Error> {
    let risky = regions.iter().any(|r| {
        std::iter::once(&r.outer)
            .chain(&r.holes)
            .any(|ring| edges(ring, 0).any(|e| e.a.distance(e.b) <= grid * 2.0))
    });
    if !risky {
        return Ok(None);
    }
    let mut swept = 0.0;
    let mut result = Vec::with_capacity(regions.len());
    for r in regions {
        let mut ring = |source: &[Point2]| -> Result<Vec<Point2>, V2Error> {
            let vertices = source
                .iter()
                .copied()
                .map(|p| overlay_grid_pair(p, bounds, grid))
                .collect::<Vec<_>>();
            for i in 0..vertices.len() {
                let (a, qa) = vertices[i];
                let (b, qb) = vertices[(i + 1) % vertices.len()];
                let (_, bound) = edge_sweep_bounds(a, b, qa, qb);
                swept = (swept + bound) * (1. + 4. * f64::EPSILON);
                if !swept.is_finite() || swept > MAX_SWEEP_AREA_M2 {
                    return Err(V2Error::Precision("overlay grid area bound exceeded"));
                }
            }
            let mut rounded = vertices.into_iter().map(|(_, p)| p).collect::<Vec<_>>();
            rounded.dedup();
            if rounded.first() == rounded.last() {
                rounded.pop();
            }
            if rounded.len() < 3 || signed_area(source) * signed_area(&rounded) <= 0.0 {
                return Err(V2Error::Precision(
                    "overlay grid would collapse or invert a ring",
                ));
            }
            Ok(rounded)
        };
        let outer = ring(&r.outer)?;
        let holes = r
            .holes
            .iter()
            .map(|h| ring(h))
            .collect::<Result<Vec<_>, _>>()?;
        let rounded = Region2 { outer, holes };
        rounded
            .validate_topology()
            .map_err(|_| V2Error::Precision("overlay grid would change valid region topology"))?;
        result.push(rounded);
    }
    Ok(Some(result))
}
fn overlay_check<'a>(regions: impl IntoIterator<Item = &'a Region2>) -> Result<Point2, V2Error> {
    let regions = regions.into_iter().collect::<Vec<_>>();
    let (bounds, grid) = overlay_bounds(&regions)?;
    verify_overlay_grid(&regions, bounds, grid)?;
    Ok(bounds.min)
}
fn area_tolerance(area: f64) -> f64 {
    (area.abs() * 1e-6).max(1e-4)
}
fn union_regions(regions: &[Region2]) -> Result<MultiRegion2, V2Error> {
    if regions.is_empty() {
        return Ok(MultiRegion2::default());
    }
    if regions.len() == 1 {
        return Ok(MultiRegion2 {
            regions: vec![regions[0].canonicalized()?],
        });
    }
    let origin = overlay_check(regions)?;
    let polys = regions
        .iter()
        .map(|r| polygon(&r.canonical_unchecked(), origin))
        .collect::<Vec<_>>();
    // Nonzero winding union of individually valid, consistently wound strips
    // and joins; never EvenOdd on overlapping raw MultiPolygon.
    let result = from_geo(unary_union(&polys), origin)?;
    let max = regions.iter().map(Region2::area_m2).fold(0.0, f64::max);
    let sum = regions.iter().map(Region2::area_m2).sum::<f64>();
    let area = result.area_m2();
    if result.regions.is_empty()
        || area < max - area_tolerance(max)
        || area > sum + area_tolerance(sum)
    {
        return Err(V2Error::Precision(
            "union area inconsistent with its positive-area inputs",
        ));
    }
    Ok(result)
}
/// Union valid regions, grouping truly disjoint bounding boxes so arbitrarily
/// separated site pieces are retained without forcing one low-resolution
/// integer overlay. Each overlapping bbox-connected cluster is evaluated once.
pub fn union(inputs: &[MultiRegion2]) -> Result<MultiRegion2, V2Error> {
    let mut regions = Vec::new();
    for m in inputs {
        m.validate()?;
        regions.extend(m.regions.iter().cloned());
    }
    if regions.len() < 2 {
        return union_regions(&regions);
    }
    if regions
        .iter()
        .map(|r| r.outer.len() + r.holes.iter().map(Vec::len).sum::<usize>())
        .sum::<usize>()
        > MAX_OVERLAY_VERTICES
    {
        return Err(V2Error::WorkBudget);
    }
    let mut ordered = regions
        .iter()
        .enumerate()
        .map(|(i, r)| (i, Bounds::points(&r.outer).expect("valid region")))
        .collect::<Vec<_>>();
    ordered.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x).then(a.0.cmp(&b.0)));
    let mut parent = (0..regions.len()).collect::<Vec<_>>();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut budget = 0;
    for (k, (i, a)) in ordered.iter().enumerate() {
        for (j, b) in ordered.iter().skip(k + 1) {
            if b.min.x > a.max.x {
                break;
            }
            budget += 1;
            if budget > MAX_WORK_PAIRS {
                return Err(V2Error::WorkBudget);
            }
            if a.overlaps(*b) {
                let u = root(&mut parent, *i);
                let v = root(&mut parent, *j);
                if u != v {
                    parent[u.max(v)] = u.min(v);
                }
            }
        }
    }
    let mut groups = std::collections::BTreeMap::<usize, Vec<Region2>>::new();
    for (i, r) in regions.into_iter().enumerate() {
        groups.entry(root(&mut parent, i)).or_default().push(r);
    }
    let mut out = MultiRegion2::default();
    for group in groups.into_values() {
        out.regions.extend(union_regions(&group)?.regions);
    }
    out.canonicalized()
}
fn boolean(a: &MultiRegion2, b: &MultiRegion2, subtract: bool) -> Result<MultiRegion2, V2Error> {
    a.validate()?;
    b.validate()?;
    if a.regions.is_empty() {
        return Ok(MultiRegion2::default());
    }
    if b.regions.is_empty() {
        return if subtract {
            a.canonicalized()
        } else {
            Ok(MultiRegion2::default())
        };
    }
    // Process disjoint subject regions separately. An irrelevant distant
    // island must not reduce overlay precision in a local intersection.
    let mut result = MultiRegion2::default();
    let mut pairs = 0;
    let ca = a.canonical_unchecked();
    let cb = b.canonical_unchecked();
    for r in &ca.regions {
        let bounds = Bounds::points(&r.outer).expect("valid region");
        let mut candidates = Vec::new();
        for x in &cb.regions {
            pairs += 1;
            if pairs > MAX_WORK_PAIRS {
                return Err(V2Error::WorkBudget);
            }
            if bounds.overlaps(Bounds::points(&x.outer).expect("valid region")) {
                candidates.push(x.clone());
            }
        }
        if candidates.is_empty() {
            if subtract {
                result.regions.push(r.clone());
            }
            continue;
        }
        let subject = MultiRegion2 {
            regions: vec![r.clone()],
        };
        let clip = MultiRegion2 {
            regions: candidates,
        };
        if subject == clip {
            if !subtract {
                result.regions.push(r.clone());
            }
            continue;
        }
        let inputs = subject
            .regions
            .iter()
            .chain(&clip.regions)
            .collect::<Vec<_>>();
        let (bounds, grid) = overlay_bounds(&inputs)?;
        let origin = bounds.min;
        let ga = to_geo(&subject, origin);
        let gb = to_geo(&clip, origin);
        let relation = ga.relate(&gb);
        let overlap =
            relation.get(CoordPos::Inside, CoordPos::Inside) == Dimensions::TwoDimensional;
        if !overlap {
            if subtract {
                result.regions.push(r.clone());
            }
            continue;
        }
        // Exact disjoint/touch-only cases never enter integer overlay.
        if let Some(mut rounded) = verify_overlay_grid(&inputs, bounds, grid)? {
            // Within one Boolean operand, distinct islands must remain
            // disjoint (point contacts allowed) under the actual grid too.
            let clip_rounded = rounded.split_off(subject.regions.len());
            for regions in [rounded, clip_rounded] {
                MultiRegion2 { regions }.validate().map_err(|_| {
                    V2Error::Precision("overlay grid would merge or overlap distinct islands")
                })?;
            }
        }
        let raw = if subtract {
            ga.difference(&gb)
        } else {
            ga.intersection(&gb)
        };
        let out = from_geo(raw, origin)?;
        if out.area_m2() > r.area_m2() + area_tolerance(r.area_m2())
            || (!subtract
                && (out.regions.is_empty()
                    || out.area_m2() > clip.area_m2() + area_tolerance(clip.area_m2())))
            || (subtract && out.regions.is_empty() && !relation.is_within())
        {
            return Err(V2Error::Precision(
                "boolean result lost or exceeded topologically expected area",
            ));
        }
        result.regions.extend(out.regions);
    }
    result.canonicalized()
}
pub fn intersection(a: &MultiRegion2, b: &MultiRegion2) -> Result<MultiRegion2, V2Error> {
    boolean(a, b, false)
}
pub fn difference(a: &MultiRegion2, b: &MultiRegion2) -> Result<MultiRegion2, V2Error> {
    boolean(a, b, true)
}

/// Earcut on local f64 coordinates with explicit holes. Verify positive area,
/// duplicate index triples and area conservation; no hidden hole filling.
pub fn triangulate(r: &MultiRegion2) -> Result<Vec<[Point2; 3]>, V2Error> {
    let r = r.canonicalized()?;
    let mut out = Vec::new();
    for region in &r.regions {
        let origin = region.outer[0];
        let mut vertices = region.outer.clone();
        let mut holes = Vec::new();
        for h in &region.holes {
            holes.push(vertices.len());
            vertices.extend(h);
        }
        let coords = vertices
            .iter()
            .flat_map(|p| [p.x - origin.x, p.y - origin.y])
            .collect::<Vec<_>>();
        let indices = earcutr::earcut(&coords, &holes, 2)
            .map_err(|_| V2Error::Triangulation("ear clipping failed"))?;
        if indices.is_empty()
            || indices.len() % 3 != 0
            || indices.iter().any(|&i| i >= vertices.len())
        {
            return Err(V2Error::Triangulation("invalid triangle indices"));
        }
        let mut keys = BTreeSet::new();
        let mut area = 0.0;
        for ix in indices.as_chunks::<3>().0 {
            let mut key = [ix[0], ix[1], ix[2]];
            key.sort_unstable();
            let mut tri = [vertices[ix[0]], vertices[ix[1]], vertices[ix[2]]];
            let signed = cross(relative(tri[1], tri[0]), relative(tri[2], tri[0])) * 0.5;
            if !signed.is_finite() {
                return Err(V2Error::Triangulation("nonfinite triangle area"));
            }
            // Collinear vertices may yield exactly zero area in earcut; they
            // contribute no geometry and are excluded, never a positive sliver.
            if signed == 0.0 {
                continue;
            }
            if !keys.insert(key) {
                return Err(V2Error::Triangulation("duplicate positive-area triangle"));
            }
            if signed < 0.0 {
                tri.swap(1, 2);
            }
            area += signed.abs();
            out.push(tri);
        }
        let expected = region.area_m2();
        if (area - expected).abs() > (expected * 1e-9).max(1e-6) || area <= 0.0 {
            return Err(V2Error::Triangulation(
                "triangles do not conserve region area",
            ));
        }
    }
    Ok(out)
}

fn unit(a: Point2, b: Point2) -> Result<Point2, V2Error> {
    let d = relative(b, a);
    let l = norm(d);
    if !l.is_finite() || l <= 0.0 {
        return Err(V2Error::Precision("offset chord has zero/nonfinite length"));
    }
    Ok(scale(d, 1.0 / l))
}
fn left(t: Point2) -> Point2 {
    Point2::new(-t.y, t.x)
}
fn shifted(v: Point2, n: Point2, f: f64) -> Point2 {
    v.offset(n.x * f, n.y * f)
}
/// Push one known convex strip/join with predictable, nonzero geometry. A
/// zero-area reversal/collinear join contributes no material.
fn piece(points: Vec<Point2>, pieces: &mut Vec<Region2>) -> Result<(), V2Error> {
    let mut p = points;
    p.dedup();
    if p.first() == p.last() {
        p.pop();
    }
    if p.len() < 3 || signed_area(&p) == 0.0 {
        return Err(V2Error::Precision("offset piece collapsed"));
    }
    let r = Region2 {
        outer: p,
        holes: vec![],
    };
    r.validate_topology()?;
    pieces.push(r.canonical_unchecked());
    Ok(())
}
fn join(
    v: Point2,
    r: f64,
    prev: Point2,
    next: Point2,
    policy: &GeometryPolicy,
    pieces: &mut Vec<Region2>,
) -> Result<(), V2Error> {
    let turn = cross(prev, next);
    // Exact straight continuation/reversal has no nonzero outer wedge.
    if turn == 0.0 {
        return Ok(());
    }
    let side = -turn.signum();
    let a = scale(left(prev), side);
    let b = scale(left(next), side);
    let pa = shifted(v, a, r);
    let pb = shifted(v, b, r);
    if pa == pb || signed_area(&[v, pa, pb]) == 0.0 {
        return Ok(());
    }
    let n = Point2::new(a.x + b.x, a.y + b.y);
    let l = norm(n);
    let mut points = vec![v, pa];
    if l > 0.0 {
        let u = scale(n, 1.0 / l);
        let denom = dot(u, a);
        if denom > 0.0 && denom.recip() <= policy.miter_limit + 1e-12 {
            // Intersect local constant-half-width tangent parallels, not
            // tapered strip-edge extrapolation. Width at the join is r.
            let m = shifted(v, u, r / denom);
            if m != pa && m != pb {
                points.push(m);
            }
        }
    }
    points.push(pb);
    piece(points, pieces)
}

/// Create variable-width butt-capped footprint. Width knots are inserted into
/// the flattened axis by sampled cumulative arclength. Deterministic union of
/// trapezoidal strips and outer miter/bevel joins removes all self-overlap,
/// including crossings/retraced stretches; closed loops preserve genuine holes.
pub fn path_footprint(
    curve: &CurvePath,
    width: &WidthProfile,
    policy: &GeometryPolicy,
) -> Result<Footprint, V2Error> {
    width.validate()?;
    if curve.closed && width.knots.first().unwrap().width_m != width.knots.last().unwrap().width_m {
        return Err(V2Error::ClosedWidthMismatch);
    }
    let f = flatten(curve, policy)?;
    let mut samples = Vec::with_capacity(f.points.len() + width.knots.len());
    let first = f.points[0];
    samples.push((first.xy, width.at_validated(first.station) * 0.5));
    let mut knot = 1usize;
    for e in f.edges() {
        while knot < width.knots.len() && width.knots[knot].station < e.station1 {
            let k = width.knots[knot];
            if k.station > e.station0 {
                let t = (k.station - e.station0) / (e.station1 - e.station0);
                let xy = lerp(e.a, e.b, t);
                if xy == samples.last().unwrap().0 || xy == e.b {
                    return Err(V2Error::Precision(
                        "width knot collapses at source coordinate precision",
                    ));
                }
                samples.push((xy, k.width_m * 0.5));
            }
            knot += 1;
        }
        if knot < width.knots.len() && width.knots[knot].station == e.station1 {
            knot += 1;
        }
        samples.push((e.b, width.at_validated(e.station1) * 0.5));
        if samples.len() > policy.max_samples {
            return Err(V2Error::SampleBudget);
        }
    }
    let mut pieces = Vec::with_capacity(samples.len() * 2);
    let mut tangents = Vec::with_capacity(samples.len() - 1);
    for w in samples.windows(2) {
        let ((a, ra), (b, rb)) = (w[0], w[1]);
        let t = unit(a, b)?;
        let n = left(t);
        tangents.push(t);
        // Preserve the centre as a shared vertex on each cross section.
        // Join wedges meet these exact integer-grid nodes. Without explicit
        // centre vertices, rounding a diagonal cross-section and its partial
        // join edge independently can produce a grid-wide crack/spike.
        piece(
            vec![
                shifted(a, n, -ra),
                shifted(b, n, -rb),
                b,
                shifted(b, n, rb),
                shifted(a, n, ra),
                a,
            ],
            &mut pieces,
        )?;
    }
    for i in 1..tangents.len() {
        let (v, r) = samples[i];
        join(v, r, tangents[i - 1], tangents[i], policy, &mut pieces)?;
    }
    if curve.closed {
        let (v, r) = samples[0];
        join(
            v,
            r,
            *tangents.last().unwrap(),
            tangents[0],
            policy,
            &mut pieces,
        )?;
    }
    let regions = union_regions(&pieces)?;
    let area_m2 = regions.area_m2();
    let triangles = triangulate(&regions)?;
    if area_m2 <= 0.0 || triangles.is_empty() {
        return Err(V2Error::Precision("path has no material footprint"));
    }
    Ok(Footprint {
        regions,
        triangles,
        area_m2,
    })
}

#[cfg(test)]
mod grid_sweep_tests {
    use super::*;
    #[derive(Deserialize)]
    struct Witness {
        seed: u64,
        subject: MultiRegion2,
        clip: MultiRegion2,
        geos_quantization_diff_m2: f64,
        geos_difference_area_m2: f64,
    }
    #[test]
    fn exact_native_c_operands_fit_unchanged_grid_area_cap() {
        let witnesses: Vec<Witness> = serde_json::from_str(include_str!(
            "../../tests/fixtures/p3-c-overlay-contact.json"
        ))
        .unwrap();
        assert_eq!(witnesses.len(), 3);
        for w in witnesses {
            let inputs = w
                .subject
                .regions
                .iter()
                .chain(&w.clip.regions)
                .collect::<Vec<_>>();
            let (bounds, grid) = overlay_bounds(&inputs).unwrap();
            let mut old = 0.;
            let mut tight = 0.;
            for r in &inputs {
                for ring in std::iter::once(&r.outer).chain(&r.holes) {
                    let pairs = ring
                        .iter()
                        .copied()
                        .map(|p| overlay_grid_pair(p, bounds, grid))
                        .collect::<Vec<_>>();
                    for j in 0..pairs.len() {
                        let (a, qa) = pairs[j];
                        let (b, qb) = pairs[(j + 1) % pairs.len()];
                        let (rect, bound) = edge_sweep_bounds(a, b, qa, qb);
                        old += rect;
                        tight += bound;
                    }
                }
            }
            assert!(old > MAX_SWEEP_AREA_M2, "old bound {}: {old}", w.seed);
            assert!(
                tight > w.geos_quantization_diff_m2 && tight < MAX_SWEEP_AREA_M2,
                "seed {}: tight={tight} actual={}",
                w.seed,
                w.geos_quantization_diff_m2
            );
            assert!(
                verify_overlay_grid(&inputs, bounds, grid)
                    .unwrap()
                    .is_some()
            );
            let area = difference(&w.subject, &w.clip).unwrap().area_m2();
            assert!(
                (area - w.geos_difference_area_m2).abs() < 1e-4,
                "seed {} actual area={area} GEOS={}",
                w.seed,
                w.geos_difference_area_m2
            );
            eprintln!(
                "C{} actual original bound={old:.9e}, tighter bound={tight:.9e}, GEOS quantized diff={:.9e}, exact difference area delta={:.9e}",
                w.seed,
                w.geos_quantization_diff_m2,
                (area - w.geos_difference_area_m2).abs()
            );
        }
    }
    #[test]
    fn meaningful_displacement_still_exceeds_unchanged_cap_and_cannot_be_ignored() {
        let p = Point2::new;
        let (_, tangent) =
            edge_sweep_bounds(p(0., 0.), p(10., 0.), p(0.000001, 0.), p(10.000001, 0.));
        assert!(tangent < 1e-8);
        let (_, normal) = edge_sweep_bounds(p(0., 0.), p(10., 0.), p(0., 0.001), p(10., 0.001));
        assert!(normal >= 0.01);
        // Direct audit at a deliberately coarse test grid, with a valid tiny
        // derived collinear edge to exercise the risky quantized-ring branch.
        let r = Region2 {
            outer: vec![
                p(0., 0.),
                p(0.0001, 0.),
                p(100.00023, 0.),
                p(100.00023, 100.00039),
                p(0., 100.00039),
            ],
            holes: vec![],
        };
        r.validate_topology().unwrap();
        let bounds = Bounds::points(&r.outer).unwrap();
        assert!(matches!(
            verify_overlay_grid(&[&r], bounds, 0.001),
            Err(V2Error::Precision("overlay grid area bound exceeded"))
        ));
    }
}
