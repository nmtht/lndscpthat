use super::*;
pub(crate) fn cross(a: Point2, b: Point2, c: Point2) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}
pub(crate) fn area(t: [Point2; 3]) -> f64 {
    cross(t[0], t[1], t[2]).abs() * 0.5
}
pub(crate) fn fan(p: &[Point2]) -> Vec<[Point2; 3]> {
    if p.len() < 3 {
        return vec![];
    }
    let mut out = vec![];
    for w in p[1..].windows(2) {
        let mut t = [p[0], w[0], w[1]];
        let c = cross(t[0], t[1], t[2]);
        if c < 0. {
            t.swap(1, 2)
        }
        if c != 0. {
            out.push(t)
        }
    }
    out
}
pub(crate) fn sum_area(p: &[Point2]) -> f64 {
    if p.len() < 3 {
        return 0.;
    }
    p[1..]
        .windows(2)
        .map(|w| cross(p[0], w[0], w[1]))
        .sum::<f64>()
        .abs()
        * 0.5
}
pub(crate) fn lerp(a: Point2, b: Point2, t: f64) -> Point2 {
    a.offset((b.x - a.x) * t, (b.y - a.y) * t)
}
/// Convex clipping against a signed affine half-plane. Exact boundary points
/// retained, no epsilon welding and no dropping positive-area slivers.
pub(crate) fn clip_half(p: &[Point2], f: impl Fn(Point2) -> f64) -> Vec<Point2> {
    let mut out = Vec::new();
    if p.is_empty() {
        return out;
    }
    let mut a = *p.last().expect("nonempty");
    let mut da = f(a);
    for &b in p {
        let db = f(b);
        if (da >= 0.) != (db >= 0.) {
            let t = da / (da - db);
            out.push(lerp(a, b, t.clamp(0., 1.)));
        }
        if db >= 0. {
            out.push(b)
        }
        a = b;
        da = db;
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}
// Axis-aligned clip intersections use the exact authored lattice coordinate,
// not a rounded lerp on that coordinate. This prevents phantom cut slots at
// an exactly shared side and keeps adjacent pitch rectangles watertight.
fn clip_axis(poly: &[Point2], value: f64, x_axis: bool, positive: bool) -> Vec<Point2> {
    let coord = |p: Point2| if x_axis { p.x } else { p.y };
    let f = |p: Point2| {
        if positive {
            coord(p) - value
        } else {
            value - coord(p)
        }
    };
    let mut out = vec![];
    let Some(&last) = poly.last() else { return out };
    let (mut a, mut da) = (last, f(last));
    for &b in poly {
        let db = f(b);
        if (da >= 0.) != (db >= 0.) {
            let mut q = lerp(a, b, (da / (da - db)).clamp(0., 1.));
            if x_axis {
                q.x = value
            } else {
                q.y = value
            }
            out.push(q);
        }
        if db >= 0. {
            out.push(b)
        }
        a = b;
        da = db;
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}
pub(crate) fn clip_rect(poly: &[Point2], b: Bounds2) -> Vec<Point2> {
    let p = clip_axis(poly, b.min.x, true, true);
    let p = clip_axis(&p, b.max.x, true, false);
    let p = clip_axis(&p, b.min.y, false, true);
    clip_axis(&p, b.max.y, false, false)
}
/// Strict positive-area overlap of two convex shapes by robust SAT signs.
/// A mathematically touching triangle is never turned into a floating-point
/// sliver by clipping; true positive slivers still pass, with no area floor.
pub(crate) fn positive_overlap(mut t: [Point2; 3], r: Bounds2) -> bool {
    use geo::algorithm::kernels::{Kernel, Orientation, RobustKernel};
    let b = Bounds2::of(&t);
    if b.max.x <= r.min.x
        || b.min.x >= r.max.x
        || b.max.y <= r.min.y
        || b.min.y >= r.max.y
        || r.min.x >= r.max.x
        || r.min.y >= r.max.y
    {
        return false;
    }
    let c = |p: Point2| geo::Coord { x: p.x, y: p.y };
    if RobustKernel::orient2d(c(t[0]), c(t[1]), c(t[2])) == Orientation::Clockwise {
        t.swap(1, 2)
    }
    let corners = [
        r.min,
        Point2::new(r.max.x, r.min.y),
        r.max,
        Point2::new(r.min.x, r.max.y),
    ];
    [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
        .into_iter()
        .all(|(a, b)| {
            corners
                .iter()
                .any(|p| RobustKernel::orient2d(c(a), c(b), c(*p)) == Orientation::CounterClockwise)
        })
}
pub(crate) fn clip_tri(poly: &[Point2], mut t: [Point2; 3]) -> Vec<Point2> {
    if cross(t[0], t[1], t[2]) < 0. {
        t.swap(1, 2)
    }
    let p = clip_half(poly, |p| cross(t[0], t[1], p));
    let p = clip_half(&p, |p| cross(t[1], t[2], p));
    clip_half(&p, |p| cross(t[2], t[0], p))
}
/// Shared source triangle edge intersects rectangle in a positive segment.
pub(crate) fn positive_edge(a: Point2, b: Point2, r: Bounds2) -> bool {
    // Strict intersection with the rectangle interior, using exact robust
    // side signs rather than subtracting nearly identical ratios t0/t1.
    // For a non-axis segment, its x and y parameter intervals each intersect
    // the segment interval iff the corresponding axis projections strictly
    // overlap. The infinite line cuts the rectangle interior iff its corners
    // have both orientation signs. The three open intervals then have a
    // common positive-length interval (one-dimensional Helly property).
    use geo::algorithm::kernels::{Kernel, Orientation, RobustKernel};
    if a == b {
        return false;
    }
    let ox = a.x.max(b.x) > r.min.x && a.x.min(b.x) < r.max.x;
    let oy = a.y.max(b.y) > r.min.y && a.y.min(b.y) < r.max.y;
    if a.x == b.x {
        return a.x > r.min.x && a.x < r.max.x && oy;
    }
    if a.y == b.y {
        return a.y > r.min.y && a.y < r.max.y && ox;
    }
    if !ox || !oy {
        return false;
    }
    let c = |p: Point2| geo::Coord { x: p.x, y: p.y };
    let corners = [
        r.min,
        Point2::new(r.max.x, r.min.y),
        r.max,
        Point2::new(r.min.x, r.max.y),
    ];
    let mut left = false;
    let mut right = false;
    for p in corners {
        match RobustKernel::orient2d(c(a), c(b), c(p)) {
            Orientation::CounterClockwise => left = true,
            Orientation::Clockwise => right = true,
            Orientation::Collinear => {}
        }
    }
    left && right
}
/// Deterministic median AABB hierarchy. Queries stream small candidate sets.
#[derive(Debug)]
pub(crate) struct Index {
    bounds: Bounds2,
    kind: IndexKind,
}
#[derive(Debug)]
enum IndexKind {
    Leaf(Vec<(Bounds2, usize)>),
    Branch(Box<Index>, Box<Index>),
}
impl Index {
    pub fn new(items: Vec<(Bounds2, usize)>) -> Option<Self> {
        if items.is_empty() {
            return None;
        }
        Some(Self::build(items))
    }
    fn build(mut items: Vec<(Bounds2, usize)>) -> Self {
        let bounds = items
            .iter()
            .map(|x| x.0)
            .reduce(Bounds2::merge)
            .expect("nonempty");
        if items.len() <= 8 {
            return Self {
                bounds,
                kind: IndexKind::Leaf(items),
            };
        }
        let x = bounds.max.x - bounds.min.x >= bounds.max.y - bounds.min.y;
        items.sort_by(|a, b| {
            let c = |v: Bounds2| {
                if x {
                    v.min.x + v.max.x
                } else {
                    v.min.y + v.max.y
                }
            };
            c(a.0).total_cmp(&c(b.0)).then(a.1.cmp(&b.1))
        });
        let rhs = items.split_off(items.len() / 2);
        Self {
            bounds,
            kind: IndexKind::Branch(Box::new(Self::build(items)), Box::new(Self::build(rhs))),
        }
    }
    pub fn query(&self, b: Bounds2, out: &mut Vec<usize>) {
        if !self.bounds.intersects(b) {
            return;
        }
        match &self.kind {
            IndexKind::Leaf(items) => {
                for (r, i) in items {
                    if r.intersects(b) {
                        out.push(*i)
                    }
                }
            }
            IndexKind::Branch(a, c) => {
                a.query(b, out);
                c.query(b, out)
            }
        }
    }
}
pub(crate) fn index_tri(t: &[[Point2; 3]]) -> Option<Index> {
    Index::new(
        t.iter()
            .enumerate()
            .map(|(i, t)| (Bounds2::of(t), i))
            .collect(),
    )
}
pub(crate) fn budget(work: &mut usize, extra: usize, l: WorkLimits, c: &CancelToken) -> Result<()> {
    *work = work
        .checked_add(extra)
        .filter(|n| *n <= l.max_tests)
        .ok_or(HardscapeError::Budget)?;
    c.check()
}
pub(crate) fn tol_area(a: f64) -> f64 {
    (a.abs() * 1e-8).max(1e-6)
}
