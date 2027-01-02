use super::*;
use crate::math::*;
use geometry::v2::{CurveSegment, difference, intersection};
use terrain::TerrainSource;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationArrayInput {
    pub path: CurvePath,
    pub spacing_m: f64,
    pub start_m: f64,
    pub end_offset_m: f64,
    pub lateral_m: f64,
    pub yaw_offset_deg: f64,
    pub align_tangent: bool,
    pub width_m: f64,
    pub depth_m: f64,
    pub domain: Option<MultiRegion2>,
    pub exclusions: Vec<MultiRegion2>,
    pub terrain: Option<TerrainSource>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrayIssue {
    OutsideBoundary,
    OutsideTerrain,
    Collision,
    OverlapCandidate,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationPose {
    pub index: u32,
    pub station_m: f64,
    pub position: Point2,
    pub yaw_deg: f64,
    pub footprint: Region2,
    pub elevation_m: Option<f64>,
    /// Actual TIN max−min across center and four footprint corners only.
    /// This is a sampled support diagnostic, not full-footprint extrema,
    /// a mounting/footing design, or an automatic tilt/height correction.
    #[serde(default)]
    pub footprint_sample_relief_m: Option<f64>,
    pub issues: Vec<ArrayIssue>,
}
fn tangent(path: &CurvePath, index: usize, t: f64, p: Point2) -> Result<Point2> {
    let start = if index == 0 {
        path.start
    } else {
        path.segments[index - 1].end()
    };
    let seg = &path.segments[index];
    let (x, y) = match seg {
        CurveSegment::Line { end } => (end.x - start.x, end.y - start.y),
        CurveSegment::Arc {
            center, sweep_rad, ..
        } => {
            let sign = sweep_rad.signum();
            (-(p.y - center.y) * sign, (p.x - center.x) * sign)
        }
        CurveSegment::Cubic { c1, c2, end } => {
            let a = 1. - t;
            let d = |s: f64, p: f64, q: f64, e: f64| {
                3. * (a * a * (p - s) + 2. * a * t * (q - p) + t * t * (e - q))
            };
            (d(start.x, c1.x, c2.x, end.x), d(start.y, c1.y, c2.y, end.y))
        }
    };
    let n = x.hypot(y);
    if !n.is_finite() || n == 0. {
        return Err(HardscapeError::Geometry(
            "неопределённая касательная в точке расстановки".into(),
        ));
    }
    Ok(Point2::new(x / n, y / n))
}
fn foot(p: Point2, yaw: f64, w: f64, d: f64) -> Region2 {
    let (s, c) = yaw.to_radians().sin_cos();
    Region2 {
        outer: [
            (-w / 2., -d / 2.),
            (w / 2., -d / 2.),
            (w / 2., d / 2.),
            (-w / 2., d / 2.),
        ]
        .map(|(x, y)| p.offset(x * c - y * s, x * s + y * c))
        .to_vec(),
        holes: vec![],
    }
}
// Physical stationing: line/arc exact; cubic arclength is bounded by the
// endpoint chord and control polygon. Sum of leaf half-gaps <= 0.1mm for
// the entire curve. Inversion operates inside the selected leaf, not on
// linear parameter interpolation (which is wrong even for straight cubics).
#[derive(Clone, Copy)]
struct Leaf {
    c: [Point2; 4],
    t0: f64,
    t1: f64,
    len: f64,
}
struct MeasureSeg {
    start: f64,
    end: f64,
    leaves: Vec<Leaf>,
}
fn split(c: [Point2; 4], t: f64) -> ([Point2; 4], [Point2; 4]) {
    let a = lerp(c[0], c[1], t);
    let b = lerp(c[1], c[2], t);
    let d = lerp(c[2], c[3], t);
    let e = lerp(a, b, t);
    let f = lerp(b, d, t);
    let g = lerp(e, f, t);
    ([c[0], a, e, g], [g, f, d, c[3]])
}
fn bounds(c: [Point2; 4]) -> (f64, f64) {
    (
        c[0].distance(c[3]),
        c.windows(2).map(|w| w[0].distance(w[1])).sum(),
    )
}
fn cubic_leaves(
    c: [Point2; 4],
    tol: f64,
    work: &mut usize,
    l: WorkLimits,
    cancel: &CancelToken,
) -> Result<Vec<Leaf>> {
    let mut out = vec![];
    let mut stack = vec![(c, 0., 1., tol, 0)];
    while let Some((c, t0, t1, tol, d)) = stack.pop() {
        budget(work, 1, l, cancel)?;
        let (lo, hi) = bounds(c);
        if !lo.is_finite() || !hi.is_finite() {
            return Err(HardscapeError::Precision("длина кубической кривой".into()));
        }
        if hi - lo <= 2. * tol {
            out.push(Leaf {
                c,
                t0,
                t1,
                len: (lo + hi) * 0.5,
            });
        } else {
            if d >= 32 {
                return Err(HardscapeError::Budget);
            }
            let (a, b) = split(c, 0.5);
            let tm = (t0 + t1) * 0.5;
            stack.push((b, tm, t1, tol * 0.5, d + 1));
            stack.push((a, t0, tm, tol * 0.5, d + 1));
        }
    }
    Ok(out)
}
fn partial_length(
    c: [Point2; 4],
    q: f64,
    work: &mut usize,
    l: WorkLimits,
    cancel: &CancelToken,
) -> Result<f64> {
    if q == 0. {
        return Ok(0.);
    }
    let (left, _) = split(c, q);
    Ok(cubic_leaves(left, 1e-8, work, l, cancel)?
        .iter()
        .map(|v| v.len)
        .sum())
}
fn measure(
    path: &CurvePath,
    work: &mut usize,
    l: WorkLimits,
    cancel: &CancelToken,
) -> Result<Vec<MeasureSeg>> {
    path.validate()?;
    let mut out = vec![];
    let mut start = path.start;
    let mut total = 0.;
    let cubics = path
        .segments
        .iter()
        .filter(|s| matches!(s, CurveSegment::Cubic { .. }))
        .count()
        .max(1);
    for seg in &path.segments {
        budget(work, 1, l, cancel)?;
        let (length, leaves) = match *seg {
            CurveSegment::Line { end } => (start.distance(end), vec![]),
            CurveSegment::Arc {
                center, sweep_rad, ..
            } => (start.distance(center) * sweep_rad.abs(), vec![]),
            CurveSegment::Cubic { c1, c2, end } => {
                let leaves = cubic_leaves(
                    [start, c1, c2, end],
                    0.0001 / cubics as f64,
                    work,
                    l,
                    cancel,
                )?;
                let len = leaves.iter().map(|leaf| leaf.len).sum();
                (len, leaves)
            }
        };
        if length <= 0. || !length.is_finite() {
            return Err(HardscapeError::Precision("длина сегмента".into()));
        }
        out.push(MeasureSeg {
            start: total,
            end: total + length,
            leaves,
        });
        total += length;
        start = seg.end();
    }
    Ok(out)
}
fn at_distance(
    segs: &[MeasureSeg],
    distance: f64,
    work: &mut usize,
    l: WorkLimits,
    cancel: &CancelToken,
) -> Result<(usize, f64)> {
    let k = segs
        .partition_point(|s| s.end < distance)
        .min(segs.len().saturating_sub(1));
    let s = segs
        .get(k)
        .ok_or_else(|| HardscapeError::Geometry("пустая кривая".into()))?;
    let mut target = (distance - s.start).clamp(0., s.end - s.start);
    if s.leaves.is_empty() {
        return Ok((k, target / (s.end - s.start)));
    }
    for leaf in &s.leaves {
        if target <= leaf.len {
            if target <= 0. {
                return Ok((k, leaf.t0));
            }
            if target >= leaf.len {
                return Ok((k, leaf.t1));
            }
            let (mut lo, mut hi) = (0., 1.);
            for _ in 0..36 {
                let mid = (lo + hi) * 0.5;
                let len = partial_length(leaf.c, mid, work, l, cancel)?;
                if len < target { lo = mid } else { hi = mid }
            }
            return Ok((k, leaf.t0 + (leaf.t1 - leaf.t0) * (lo + hi) * 0.5));
        }
        target -= leaf.len;
    }
    Ok((k, 1.))
}
/// Exact convex plan overlap measure from direct local f64 half-plane clipping.
/// No author geometry/boolean grid is changed. Both source polygons must be
/// valid, simple and convex without holes; unsupported arbitrary shapes fail.
/// The same measured area ceiling is checked before reporting the overlap.
pub fn convex_overlap_area(a: &Region2, b: &Region2) -> Result<f64> {
    a.validate_topology()?;
    b.validate_topology()?;
    if !a.holes.is_empty() || !b.holes.is_empty() {
        return Err(HardscapeError::Unsupported(
            "выпуклое пересечение не поддерживает отверстия".into(),
        ));
    }
    let origin = a.outer[0];
    let local = |p: &Point2| Point2::new(p.x - origin.x, p.y - origin.y);
    let normalize = |r: &Region2| -> Result<Vec<Point2>> {
        use geo::algorithm::kernels::{Kernel, Orientation, RobustKernel};
        let mut p = r.outer.iter().map(local).collect::<Vec<_>>();
        let c = |p: Point2| geo::Coord { x: p.x, y: p.y };
        let mut signs = p
            .iter()
            .zip(p.iter().cycle().skip(1))
            .zip(p.iter().cycle().skip(2))
            .take(p.len())
            .map(|((&a, &b), &d)| RobustKernel::orient2d(c(a), c(b), c(d)))
            .filter(|s| *s != Orientation::Collinear);
        let sign = signs
            .next()
            .ok_or_else(|| HardscapeError::Geometry("вырожденный выпуклый контур".into()))?;
        if signs.any(|s| s != sign) {
            return Err(HardscapeError::Unsupported("невыпуклый контур".into()));
        }
        if sign == Orientation::Clockwise {
            p.reverse();
        }
        Ok(p)
    };
    let mut p = normalize(a)?;
    let q = normalize(b)?;
    let max = sum_area(&p).min(sum_area(&q));
    for (&x, &y) in q.iter().zip(q.iter().cycle().skip(1)).take(q.len()) {
        p = clip_half(&p, |p| cross(x, y, p));
        if p.len() < 3 {
            return Ok(0.);
        }
    }
    let ar = sum_area(&p);
    if !ar.is_finite() || ar > max + tol_area(max) {
        return Err(HardscapeError::Precision(
            "площадь выпуклого пересечения".into(),
        ));
    }
    Ok(ar)
}
pub fn station_array(
    input: &StationArrayInput,
    limits: WorkLimits,
    cancel: &CancelToken,
) -> Result<Vec<StationPose>> {
    limits.check()?;
    cancel.check()?;
    if !(0.01..=10000.).contains(&input.spacing_m)
        || !input.start_m.is_finite()
        || input.start_m < 0.
        || !input.end_offset_m.is_finite()
        || input.end_offset_m < 0.
        || !input.lateral_m.is_finite()
        || input.lateral_m.abs() > 1000.
        || !input.yaw_offset_deg.is_finite()
        || !(0.01..=100.).contains(&input.width_m)
        || !(0.01..=100.).contains(&input.depth_m)
        || input.exclusions.len() > 10000
    {
        return Err(HardscapeError::Invalid(
            "шаг, смещение, ориентация или габариты".into(),
        ));
    }
    let mut work = 0usize;
    let measured = measure(&input.path, &mut work, limits, cancel)?;
    let length = measured
        .last()
        .ok_or_else(|| HardscapeError::Geometry("пустая кривая".into()))?
        .end;
    let end = length - input.end_offset_m;
    if end < input.start_m {
        return Err(HardscapeError::Invalid("отрезок расстановки пуст".into()));
    }
    let n = ((end - input.start_m) / input.spacing_m).floor() + 1.;
    if !n.is_finite() || n > limits.max_array as f64 {
        return Err(HardscapeError::Budget);
    }
    let domain = input
        .domain
        .as_ref()
        .map(MultiRegion2::canonicalized)
        .transpose()?;
    let exclusions = input
        .exclusions
        .iter()
        .map(MultiRegion2::canonicalized)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let obst = Index::new(
        exclusions
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                r.regions
                    .iter()
                    .map(|r| Bounds2::of(&r.outer))
                    .reduce(Bounds2::merge)
                    .map(|b| (b, i))
            })
            .collect(),
    );
    let tin = input
        .terrain
        .as_ref()
        .map(|s| {
            if s.samples.len() > limits.max_terrain_faces {
                return Err(HardscapeError::Budget);
            }
            Ok(s.build()?)
        })
        .transpose()?;
    let mut poses = vec![];
    for i in 0..n as usize {
        cancel.check()?;
        let distance = input.start_m + i as f64 * input.spacing_m;
        if input.path.closed && distance >= length - 1e-9 && input.start_m == 0. {
            continue;
        }
        let (segment, t) = at_distance(&measured, distance, &mut work, limits, cancel)?;
        let p = input.path.point_at(segment, t)?;
        let tan = tangent(&input.path, segment, t, p)?;
        let position = p.offset(-tan.y * input.lateral_m, tan.x * input.lateral_m);
        let yaw_deg = (input.yaw_offset_deg
            + if input.align_tangent {
                tan.y.atan2(tan.x).to_degrees()
            } else {
                0.
            })
        .rem_euclid(360.);
        let footprint = foot(position, yaw_deg, input.width_m, input.depth_m);
        footprint.validate()?;
        let f = MultiRegion2 {
            regions: vec![footprint.clone()],
        };
        let mut issues = vec![];
        if let Some(d) = &domain {
            budget(&mut work, 1, limits, cancel)?;
            if difference(&f, d)?.area_m2() > tol_area(footprint.area_m2()) {
                issues.push(ArrayIssue::OutsideBoundary)
            }
        }
        if let Some(obst) = &obst {
            let mut ids = vec![];
            obst.query(Bounds2::of(&footprint.outer), &mut ids);
            budget(&mut work, ids.len(), limits, cancel)?;
            for j in ids {
                if intersection(&f, &exclusions[j])?.area_m2() > tol_area(footprint.area_m2()) {
                    issues.push(ArrayIssue::Collision);
                    break;
                }
            }
        }
        let elevation_m = tin
            .as_ref()
            .and_then(|t| t.sample(position).map(|s| s.elevation));
        let footprint_sample_relief_m = tin.as_ref().and_then(|t| {
            let center = elevation_m?;
            let mut min = center;
            let mut max = center;
            for p in &footprint.outer {
                let z = t.sample(*p)?.elevation;
                min = min.min(z);
                max = max.max(z);
            }
            Some(max - min)
        });
        if tin.is_some() && footprint_sample_relief_m.is_none() {
            issues.push(ArrayIssue::OutsideTerrain);
        }
        poses.push(StationPose {
            index: i as u32,
            station_m: distance,
            position,
            yaw_deg,
            footprint,
            elevation_m,
            footprint_sample_relief_m,
            issues,
        });
    }
    if let Some(index) = Index::new(
        poses
            .iter()
            .enumerate()
            .map(|(i, p)| (Bounds2::of(&p.footprint.outer), i))
            .collect(),
    ) {
        for i in 0..poses.len() {
            let mut ids = vec![];
            index.query(Bounds2::of(&poses[i].footprint.outer), &mut ids);
            budget(&mut work, ids.len(), limits, cancel)?;
            for j in ids.into_iter().filter(|j| *j > i) {
                let a = &poses[i].footprint;
                let b = &poses[j].footprint;
                if convex_overlap_area(a, b)? > tol_area(a.area_m2()) {
                    if !poses[i].issues.contains(&ArrayIssue::OverlapCandidate) {
                        poses[i].issues.push(ArrayIssue::OverlapCandidate)
                    }
                    if !poses[j].issues.contains(&ArrayIssue::OverlapCandidate) {
                        poses[j].issues.push(ArrayIssue::OverlapCandidate)
                    }
                }
            }
        }
    }
    Ok(poses)
}
