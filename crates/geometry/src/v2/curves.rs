use super::*;
use std::f64::consts::TAU;

impl CurveSegment {
    pub fn end(&self) -> Point2 {
        match *self {
            Self::Line { end } | Self::Arc { end, .. } | Self::Cubic { end, .. } => end,
        }
    }

    /// Construct the unique circular arc through three distinct points.
    /// The through point chooses its signed minor or major sweep. Local f64
    /// circumcentre avoids cancellation at projected survey coordinates.
    pub fn arc_through(start: Point2, through: Point2, end: Point2) -> Result<Self, V2Error> {
        local_span([start, through, end])?;
        if start.distance(through) < TOLERANCE_M
            || through.distance(end) < TOLERANCE_M
            || end.distance(start) < TOLERANCE_M
        {
            return Err(V2Error::InvalidArc);
        }
        let a = relative(through, start);
        let b = relative(end, start);
        let det = 2.0 * cross(a, b);
        // Reject effectively collinear controls instead of guessing an
        // implausibly distant centre or silently switching to a line.
        if det.abs() <= 2.0 * CLOSURE_TOLERANCE_M * norm(b) {
            return Err(V2Error::InvalidArc);
        }
        let aa = dot(a, a);
        let bb = dot(b, b);
        let center = start.offset((aa * b.y - bb * a.y) / det, (a.x * bb - b.x * aa) / det);
        let u = relative(start, center);
        let v = relative(through, center);
        let w = relative(end, center);
        let angle = |p: Point2| p.y.atan2(p.x);
        let ccw = (angle(w) - angle(u)).rem_euclid(TAU);
        let mid = (angle(v) - angle(u)).rem_euclid(TAU);
        let sweep_rad = if mid < ccw { ccw } else { ccw - TAU };
        let seg = Self::Arc {
            center,
            sweep_rad,
            end,
        };
        seg.validate_from(start)?;
        Ok(seg)
    }
    fn validate_from(&self, start: Point2) -> Result<(), V2Error> {
        point_valid(start)?;
        point_valid(self.end())?;
        match *self {
            Self::Line { end } => {
                if start.distance(end) < TOLERANCE_M {
                    return Err(V2Error::InvalidSegment {
                        segment: 0,
                        reason: "line shorter than 1 mm",
                    });
                }
                local_span([start, end])?;
            }
            Self::Arc {
                center,
                sweep_rad,
                end,
            } => {
                point_valid(center)?;
                let radius = start.distance(center);
                if !sweep_rad.is_finite()
                    || radius < TOLERANCE_M
                    || sweep_rad.abs() > TAU + 1e-12
                    || radius * sweep_rad.abs() < TOLERANCE_M
                {
                    return Err(V2Error::InvalidArc);
                }
                // Validate full supporting radius: large or ill-conditioned
                // circumcircles cannot silently exceed the native domain.
                local_span([
                    start,
                    end,
                    center.offset(radius, radius),
                    center.offset(-radius, -radius),
                ])?;
                let expected = arc_eval(start, center, sweep_rad);
                let roundoff = CLOSURE_TOLERANCE_M
                    .max(8.0 * f64::EPSILON * center.x.abs().max(center.y.abs()).max(radius));
                if end.distance(expected) > roundoff
                    || (end.distance(center) - radius).abs() > roundoff
                {
                    return Err(V2Error::InvalidArc);
                }
            }
            Self::Cubic { c1, c2, end } => {
                local_span([start, c1, c2, end])?;
                if start.distance(c1) + c1.distance(c2) + c2.distance(end) < TOLERANCE_M {
                    return Err(V2Error::InvalidSegment {
                        segment: 0,
                        reason: "degenerate cubic",
                    });
                }
            }
        }
        Ok(())
    }

    pub fn point_at(&self, start: Point2, t: f64) -> Result<Point2, V2Error> {
        parameter(t)?;
        self.validate_from(start)?;
        Ok(self.eval(start, t))
    }

    fn eval(&self, start: Point2, t: f64) -> Point2 {
        if t == 0.0 {
            return start;
        }
        if t == 1.0 {
            return self.end();
        }
        match *self {
            Self::Line { end } => lerp(start, end, t),
            Self::Arc {
                center, sweep_rad, ..
            } => arc_eval(start, center, sweep_rad * t),
            Self::Cubic { c1, c2, end } => {
                let local = [
                    Point2::default(),
                    relative(c1, start),
                    relative(c2, start),
                    relative(end, start),
                ];
                let (left, _) = split_cubic(local, t);
                start.offset(left[3].x, left[3].y)
            }
        }
    }

    /// Exact analytic split (up to f64 roundoff); no polyline conversion.
    /// Both resulting segments must satisfy the authored geometry tolerance.
    pub fn split_at(&self, start: Point2, t: f64) -> Result<(Self, Self), V2Error> {
        parameter(t)?;
        if t == 0.0 || t == 1.0 {
            return Err(V2Error::InvalidParameter);
        }
        self.validate_from(start)?;
        let mid = self.eval(start, t);
        let result = match *self {
            Self::Line { end } => (Self::Line { end: mid }, Self::Line { end }),
            Self::Arc {
                center,
                sweep_rad,
                end,
            } => (
                Self::Arc {
                    center,
                    sweep_rad: sweep_rad * t,
                    end: mid,
                },
                Self::Arc {
                    center,
                    sweep_rad: sweep_rad * (1.0 - t),
                    end,
                },
            ),
            Self::Cubic { c1, c2, end } => {
                let local = [
                    Point2::default(),
                    relative(c1, start),
                    relative(c2, start),
                    relative(end, start),
                ];
                let (a, b) = split_cubic(local, t);
                let world = |p: Point2| start.offset(p.x, p.y);
                (
                    Self::Cubic {
                        c1: world(a[1]),
                        c2: world(a[2]),
                        end: mid,
                    },
                    Self::Cubic {
                        c1: world(b[1]),
                        c2: world(b[2]),
                        end,
                    },
                )
            }
        };
        result.0.validate_from(start)?;
        result.1.validate_from(mid)?;
        Ok(result)
    }
}
fn arc_eval(start: Point2, center: Point2, theta: f64) -> Point2 {
    let q = relative(start, center);
    let (s, c) = theta.sin_cos();
    center.offset(q.x * c - q.y * s, q.x * s + q.y * c)
}
fn split_cubic(p: [Point2; 4], t: f64) -> ([Point2; 4], [Point2; 4]) {
    let a = lerp(p[0], p[1], t);
    let b = lerp(p[1], p[2], t);
    let c = lerp(p[2], p[3], t);
    let d = lerp(a, b, t);
    let e = lerp(b, c, t);
    let f = lerp(d, e, t);
    ([p[0], a, d, f], [f, e, c, p[3]])
}

impl CurvePath {
    /// An explicitly closed legacy polyline includes its known straight last
    /// edge exactly once. No smoothing or guessed curved closure.
    pub fn from_polyline(vertices: &[Point2], closed: bool) -> Result<Self, V2Error> {
        let Some(&start) = vertices.first() else {
            return Err(V2Error::TooFewVertices);
        };
        if vertices.len() < 2 || vertices.len() > MAX_SAMPLES {
            return Err(V2Error::TooFewVertices);
        }
        let mut segments = vertices[1..]
            .iter()
            .map(|&end| CurveSegment::Line { end })
            .collect::<Vec<_>>();
        if closed && segments.last().is_some_and(|s| s.end() != start) {
            segments.push(CurveSegment::Line { end: start });
        }
        let curve = Self {
            start,
            segments,
            closed,
        };
        curve.validate()?;
        Ok(curve)
    }
    pub fn validate(&self) -> Result<(), V2Error> {
        if self.segments.is_empty() {
            return Err(V2Error::TooFewVertices);
        }
        if self.segments.len() >= MAX_SAMPLES {
            return Err(V2Error::SampleBudget);
        }
        let mut start = self.start;
        let mut extent = Vec::with_capacity(self.segments.len() * 3 + 1);
        extent.push(start);
        for (i, s) in self.segments.iter().enumerate() {
            s.validate_from(start).map_err(|e| match e {
                V2Error::InvalidSegment { reason, .. } => {
                    V2Error::InvalidSegment { segment: i, reason }
                }
                V2Error::InvalidArc => V2Error::InvalidSegment {
                    segment: i,
                    reason: "invalid circular arc",
                },
                e => e,
            })?;
            match *s {
                CurveSegment::Line { end } => extent.push(end),
                CurveSegment::Cubic { c1, c2, end } => extent.extend([c1, c2, end]),
                CurveSegment::Arc { center, end, .. } => {
                    let r = start.distance(center);
                    extent.extend([center.offset(-r, -r), center.offset(r, r), end]);
                }
            }
            start = s.end();
        }
        local_span(extent)?;
        if self.closed && start.distance(self.start) > CLOSURE_TOLERANCE_M {
            return Err(V2Error::InvalidClosure);
        }
        Ok(())
    }
    pub fn point_at(&self, segment_index: usize, t: f64) -> Result<Point2, V2Error> {
        let segment = self
            .segments
            .get(segment_index)
            .ok_or(V2Error::InvalidParameter)?;
        let start = if segment_index == 0 {
            self.start
        } else {
            self.segments[segment_index - 1].end()
        };
        segment.point_at(start, t)
    }
}

impl WidthProfile {
    pub fn constant(width_m: f64) -> Self {
        Self {
            knots: vec![
                WidthKnot {
                    station: 0.0,
                    width_m,
                },
                WidthKnot {
                    station: 1.0,
                    width_m,
                },
            ],
        }
    }
    pub fn validate(&self) -> Result<(), V2Error> {
        if self.knots.len() < 2 || self.knots.len() > MAX_SAMPLES {
            return Err(V2Error::InvalidWidthKnot { knot: 0 });
        }
        for (i, k) in self.knots.iter().enumerate() {
            if !k.width_m.is_finite() || !(MIN_WIDTH_M..=MAX_WIDTH_M).contains(&k.width_m) {
                return Err(V2Error::InvalidWidth);
            }
            if !k.station.is_finite()
                || !(0.0..=1.0).contains(&k.station)
                || (i == 0 && k.station != 0.0)
                || (i + 1 == self.knots.len() && k.station != 1.0)
                || (i > 0 && k.station <= self.knots[i - 1].station)
            {
                return Err(V2Error::InvalidWidthKnot { knot: i });
            }
        }
        Ok(())
    }
    pub fn width_at(&self, station: f64) -> Result<f64, V2Error> {
        parameter(station)?;
        self.validate()?;
        Ok(self.at_validated(station))
    }
    pub(super) fn at_validated(&self, station: f64) -> f64 {
        let i = self.knots.partition_point(|k| k.station < station);
        if i == 0 {
            return self.knots[0].width_m;
        }
        if i == self.knots.len() {
            return self.knots[i - 1].width_m;
        }
        let (a, b) = (self.knots[i - 1], self.knots[i]);
        a.width_m + (b.width_m - a.width_m) * ((station - a.station) / (b.station - a.station))
    }
}

struct Builder {
    points: Vec<FlattenedPoint>,
    max_samples: usize,
    upper: f64,
}
impl Builder {
    fn push(&mut self, xy: Point2, segment_index: usize, t: f64) -> Result<(), V2Error> {
        if self.points.len() >= self.max_samples {
            return Err(V2Error::SampleBudget);
        }
        if !xy.finite() {
            return Err(V2Error::NonFinite);
        }
        if self.points.last().is_some_and(|p| p.xy == xy) {
            return Err(V2Error::Precision(
                "flattened chord collapsed at coordinate precision",
            ));
        }
        self.points.push(FlattenedPoint {
            xy,
            segment_index,
            t,
            station: 0.0,
        });
        Ok(())
    }
}
struct CubicLeaves<'a> {
    builder: &'a mut Builder,
    origin: Point2,
    exact_end: Point2,
    segment_index: usize,
    chord_error: f64,
}
impl CubicLeaves<'_> {
    fn recurse(
        &mut self,
        p: [Point2; 4],
        t0: f64,
        t1: f64,
        length_budget: f64,
        depth: usize,
    ) -> Result<(), V2Error> {
        let chord = p[0].distance(p[3]);
        let upper = p[0].distance(p[1]) + p[1].distance(p[2]) + p[2].distance(p[3]);
        let dev = super::super::closest_on_segment(p[1], p[0], p[3])
            .distance(p[1])
            .max(super::super::closest_on_segment(p[2], p[0], p[3]).distance(p[2]));
        // A Bezier lies within its control hull. Distances of all controls
        // to the chord segment bound geometric error; polygon arclength
        // upper minus lower bounds the unsampled cubic length.
        if chord > 0.0 && dev <= self.chord_error && (upper - chord).max(0.0) <= length_budget {
            self.builder.upper += upper;
            let xy = if t1 == 1.0 {
                self.exact_end
            } else {
                self.origin.offset(p[3].x, p[3].y)
            };
            return self.builder.push(xy, self.segment_index, t1);
        }
        if depth >= 60 || self.builder.points.len() + 1 >= self.builder.max_samples {
            return Err(V2Error::SampleBudget);
        }
        let (left, right) = split_cubic(p, 0.5);
        let mid = (t0 + t1) * 0.5;
        if mid == t0 || mid == t1 {
            return Err(V2Error::SampleBudget);
        }
        self.recurse(left, t0, mid, length_budget * 0.5, depth + 1)?;
        self.recurse(right, mid, t1, length_budget * 0.5, depth + 1)
    }
}

pub fn flatten(curve: &CurvePath, policy: &GeometryPolicy) -> Result<FlattenedPath, V2Error> {
    curve.validate()?;
    policy.validate()?;
    if curve.segments.len() + 1 > policy.max_samples {
        return Err(V2Error::SampleBudget);
    }
    let mut b = Builder {
        points: vec![FlattenedPoint {
            xy: curve.start,
            segment_index: 0,
            t: 0.0,
            station: 0.0,
        }],
        max_samples: policy.max_samples,
        upper: 0.0,
    };
    let mut start = curve.start;
    // Allocate conservative *global* absolute length error across curved
    // segments; exact lines need none. Recursion apportions a segment budget
    // across its two halves, avoiding an unbounded total error by leaf count.
    let curve_count = curve
        .segments
        .iter()
        .filter(|s| !matches!(s, CurveSegment::Line { .. }))
        .count()
        .max(1);
    let length_budget = policy.max_length_error_m / curve_count as f64;
    let roundoff = curve.start.x.abs().max(curve.start.y.abs()).max(1.0) * f64::EPSILON * 8.0;
    if roundoff >= policy.max_chord_error_m * 0.5 {
        return Err(V2Error::Precision(
            "requested chord tolerance below source coordinate precision",
        ));
    }
    let chord_budget = policy.max_chord_error_m - roundoff;
    for (i, seg) in curve.segments.iter().enumerate() {
        match *seg {
            CurveSegment::Line { end } => {
                b.upper += start.distance(end);
                b.push(end, i, 1.0)?;
            }
            CurveSegment::Arc {
                center,
                sweep_rad,
                end,
            } => {
                let r = start.distance(center);
                let theta = sweep_rad.abs();
                // Stable sagitta bound, also cap subarc angle at PI/2 so a
                // full circle never degenerates to its repeated endpoint.
                let angle = (4.0 * (chord_budget / (2.0 * r)).clamp(0.0, 0.5).sqrt().asin())
                    .min(std::f64::consts::FRAC_PI_2);
                // n chords: r*theta - 2*r*n*sin(theta/(2*n)) <=
                // r*theta^3/(24*n^2), analytically (sin x >= x-x^3/6).
                let by_length = (r * theta.powi(3) / (24.0 * length_budget)).sqrt();
                let n = (theta / angle).max(by_length).ceil().max(1.0);
                if !n.is_finite() || n > (b.max_samples - b.points.len()) as f64 {
                    return Err(V2Error::SampleBudget);
                }
                let n = n as usize;
                b.upper += r * theta;
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let xy = if k == n {
                        end
                    } else {
                        arc_eval(start, center, sweep_rad * t)
                    };
                    b.push(xy, i, t)?;
                }
            }
            CurveSegment::Cubic { c1, c2, end } => {
                let local = [
                    Point2::default(),
                    relative(c1, start),
                    relative(c2, start),
                    relative(end, start),
                ];
                let mut leaves = CubicLeaves {
                    builder: &mut b,
                    origin: start,
                    exact_end: end,
                    segment_index: i,
                    chord_error: chord_budget,
                };
                leaves.recurse(local, 0.0, 1.0, length_budget, 0)?;
            }
        }
        start = seg.end();
    }
    if curve.closed {
        // Numerical closure only; explicit author endpoint remains untouched.
        b.points.last_mut().expect("nonempty validated path").xy = curve.start;
    }
    let mut len = 0.0;
    for i in 1..b.points.len() {
        let d = b.points[i - 1].xy.distance(b.points[i].xy);
        if !d.is_finite() || d <= 0.0 {
            return Err(V2Error::Precision("flattened adjacent points coincide"));
        }
        len += d;
        b.points[i].station = len;
    }
    if !len.is_finite() || len < TOLERANCE_M {
        return Err(V2Error::Precision(
            "flattened path has no measurable length",
        ));
    }
    let upper = b.upper.max(len);
    if upper - len > policy.max_length_error_m + roundoff * 2.0 {
        return Err(V2Error::Precision(
            "requested global arclength bound exceeded at source precision",
        ));
    }
    for p in &mut b.points {
        p.station /= len;
    }
    b.points
        .last_mut()
        .expect("nonempty validated path")
        .station = 1.0;
    Ok(FlattenedPath {
        points: b.points,
        sampled_length_m: len,
        length_upper_m: upper,
    })
}

/// Approximate nearest source parameter using the bounded chord partition.
/// The returned position is evaluated on the *actual* source segment, never
/// a fake inserted sampled vertex. Distances are not engineering projections;
/// the chord tolerance bounds the geometric proximity of sampled edges.
pub fn nearest_on_curve(
    curve: &CurvePath,
    target: Point2,
    policy: &GeometryPolicy,
) -> Result<CurveNearest, V2Error> {
    point_valid(target)?;
    let f = flatten(curve, policy)?;
    let (mut best, mut best_distance) = (None, f64::INFINITY);
    for e in f.edges() {
        let ab = relative(e.b, e.a);
        let denominator = dot(ab, ab);
        let frac = (dot(relative(target, e.a), ab) / denominator).clamp(0.0, 1.0);
        let chord_dist = lerp(e.a, e.b, frac).distance(target);
        // No point of the source subcurve can be farther from the chord
        // than the flatten bound. Discard provably worse candidate chords.
        if chord_dist > best_distance + policy.max_chord_error_m {
            continue;
        }
        let seg = &curve.segments[e.segment_index];
        let start = if e.segment_index == 0 {
            curve.start
        } else {
            curve.segments[e.segment_index - 1].end()
        };
        let eval = |t: f64| seg.eval(start, t);
        let mut accept = |t: f64| {
            let xy = eval(t);
            let distance_m = xy.distance(target);
            if distance_m < best_distance {
                // Station is arclength along sampled chords, not curve t.
                // Project the evaluated point back onto its local chord.
                let u = (dot(relative(xy, e.a), ab) / denominator).clamp(0.0, 1.0);
                best_distance = distance_m;
                best = Some(CurveNearest {
                    xy,
                    segment_index: e.segment_index,
                    t,
                    station: e.station0 + (e.station1 - e.station0) * u,
                    distance_m,
                });
            }
        };
        accept(e.t0);
        accept(e.t1);
        accept(e.t0 + (e.t1 - e.t0) * frac);
        if matches!(seg, CurveSegment::Line { .. }) {
            continue;
        }
        // Nonuniform cubic parameterization can be straight geometrically
        // but wildly nonlinear in t. Refine within this bounded chord
        // interval rather than treating its projected fraction as source t.
        let (mut lo, mut hi) = (e.t0, e.t1);
        for _ in 0..64 {
            let l = lo + (hi - lo) / 3.0;
            let r = hi - (hi - lo) / 3.0;
            if eval(l).distance(target) <= eval(r).distance(target) {
                hi = r;
            } else {
                lo = l;
            }
        }
        accept((lo + hi) * 0.5);
    }
    best.ok_or(V2Error::TooFewVertices)
}
