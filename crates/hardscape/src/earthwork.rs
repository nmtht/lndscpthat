use super::*;
use crate::math::*;
use geometry::v2::triangulate;
use terrain::{TerrainSource, Tin};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarthworkInput {
    pub existing: TerrainSource,
    pub proposed: TerrainSource,
    pub domain: MultiRegion2,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarthworkTriangle {
    pub xy: [Point2; 3],
    pub existing_z: [f64; 3],
    pub proposed_z: [f64; 3],
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarthworkResult {
    pub cut_m3: f64,
    pub fill_m3: f64,
    pub net_m3: f64,
    pub covered_m2: f64,
    pub uncovered_m2: f64,
    pub complete: bool,
    pub max_grade_percent: f64,
    pub triangles: Vec<EarthworkTriangle>,
}
#[derive(Clone, Copy)]
struct Plane {
    xy: [Point2; 3],
    z: [f64; 3],
    gx: f64,
    gy: f64,
}
impl Plane {
    fn new(xy: [Point2; 3], z: [f64; 3]) -> Result<Self> {
        let dx = xy[1].x - xy[0].x;
        let dy = xy[1].y - xy[0].y;
        let ex = xy[2].x - xy[0].x;
        let ey = xy[2].y - xy[0].y;
        let det = dx * ey - dy * ex;
        if det == 0. || !det.is_finite() {
            return Err(HardscapeError::Precision(
                "вырожденная плоскость TIN".into(),
            ));
        }
        let gx = ((z[1] - z[0]) * ey - (z[2] - z[0]) * dy) / det;
        let gy = (dx * (z[2] - z[0]) - ex * (z[1] - z[0])) / det;
        if !gx.is_finite() || !gy.is_finite() {
            return Err(HardscapeError::Precision("градиент TIN".into()));
        }
        Ok(Self { xy, z, gx, gy })
    }
    fn height(self, p: Point2) -> f64 {
        self.z[0] + self.gx * (p.x - self.xy[0].x) + self.gy * (p.y - self.xy[0].y)
    }
}
fn planes(tin: &Tin, origin: Point2, l: WorkLimits) -> Result<Vec<Plane>> {
    if tin.triangles.len() > l.max_terrain_faces {
        return Err(HardscapeError::Budget);
    }
    tin.triangles
        .iter()
        .map(|t| {
            Plane::new(
                t.map(|i| {
                    let p = tin.samples[i].at;
                    Point2::new(p.x - origin.x, p.y - origin.y)
                }),
                t.map(|i| tin.samples[i].elevation),
            )
        })
        .collect()
}
fn source_limits(s: &TerrainSource, l: WorkLimits) -> Result<()> {
    if s.samples.len() > l.max_terrain_faces
        || s.breaklines
            .iter()
            .try_fold(0usize, |a, b| a.checked_add(b.len()))
            .is_none_or(|n| n > l.max_tests)
    {
        return Err(HardscapeError::Budget);
    }
    Ok(())
}
pub fn evaluate_earthwork(
    input: &EarthworkInput,
    limits: WorkLimits,
    cancel: &CancelToken,
) -> Result<EarthworkResult> {
    limits.check()?;
    cancel.check()?;
    source_limits(&input.existing, limits)?;
    source_limits(&input.proposed, limits)?;
    let domain = input.domain.canonicalized()?;
    if domain.regions.is_empty() {
        return Err(HardscapeError::Invalid("нет области земляных работ".into()));
    }
    let origin = domain.regions[0].outer[0];
    let ex = planes(&input.existing.build()?, origin, limits)?;
    let pr = planes(&input.proposed.build()?, origin, limits)?;
    let ix = Index::new(
        ex.iter()
            .enumerate()
            .map(|(i, p)| (Bounds2::of(&p.xy), i))
            .collect(),
    )
    .ok_or(HardscapeError::Geometry("пустой исходный TIN".into()))?;
    let ip = Index::new(
        pr.iter()
            .enumerate()
            .map(|(i, p)| (Bounds2::of(&p.xy), i))
            .collect(),
    )
    .ok_or(HardscapeError::Geometry("пустой проектный TIN".into()))?;
    let mut out = EarthworkResult {
        cut_m3: 0.,
        fill_m3: 0.,
        net_m3: 0.,
        covered_m2: 0.,
        uncovered_m2: 0.,
        complete: false,
        max_grade_percent: 0.,
        triangles: vec![],
    };
    let mut work = 0usize;
    for d in triangulate(&domain)? {
        cancel.check()?;
        let d = d.map(|p| Point2::new(p.x - origin.x, p.y - origin.y));
        let mut old = vec![];
        ix.query(Bounds2::of(&d), &mut old);
        old.sort_unstable();
        budget(&mut work, old.len(), limits, cancel)?;
        for i in old {
            let a = ex[i];
            let c = clip_tri(&d, a.xy);
            if sum_area(&c) == 0. {
                continue;
            }
            let mut next = vec![];
            ip.query(Bounds2::of(&c), &mut next);
            next.sort_unstable();
            budget(&mut work, next.len(), limits, cancel)?;
            for j in next {
                let b = pr[j];
                let both = clip_tri(&c, b.xy);
                let ca = sum_area(&both);
                if ca == 0. {
                    continue;
                }
                out.covered_m2 += ca;
                out.max_grade_percent = out.max_grade_percent.max(b.gx.hypot(b.gy) * 100.);
                let delta = |p: Point2| b.height(p) - a.height(p);
                let ds = both.iter().map(|&p| delta(p)).collect::<Vec<_>>();
                if ds.iter().any(|v| !v.is_finite()) {
                    return Err(HardscapeError::Precision(
                        "не конечная разность высот".into(),
                    ));
                }
                let pieces = if ds.iter().all(|x| *x >= 0.) {
                    vec![(both, true)]
                } else if ds.iter().all(|x| *x <= 0.) {
                    vec![(both, false)]
                } else {
                    vec![
                        (clip_half(&both, delta), true),
                        (clip_half(&both, |p| -delta(p)), false),
                    ]
                };
                let mut covered = 0.;
                for (poly, positive) in pieces {
                    for tri in fan(&poly) {
                        let ar = area(tri);
                        covered += ar;
                        let existing_z = tri.map(|p| a.height(p));
                        let proposed_z = tri.map(|p| b.height(p));
                        let value = ar
                            * existing_z
                                .iter()
                                .zip(proposed_z)
                                .map(|(e, p)| p - e)
                                .sum::<f64>()
                            / 3.;
                        if !value.is_finite()
                            || positive && value < -1e-9
                            || !positive && value > 1e-9
                        {
                            return Err(HardscapeError::Precision(
                                "разделение земляных работ по знаку".into(),
                            ));
                        }
                        if positive {
                            out.fill_m3 += value.max(0.)
                        } else {
                            out.cut_m3 += (-value).max(0.)
                        }
                        if out.triangles.len() >= limits.max_terrain_faces {
                            return Err(HardscapeError::Budget);
                        }
                        let xy = tri.map(|p| origin.offset(p.x, p.y));
                        if (area(xy) - ar).abs() > tol_area(ar) {
                            return Err(HardscapeError::Precision(
                                "потеря площади общего TIN".into(),
                            ));
                        }
                        out.triangles.push(EarthworkTriangle {
                            xy,
                            existing_z,
                            proposed_z,
                        });
                    }
                }
                if (covered - ca).abs() > tol_area(ca) {
                    return Err(HardscapeError::Precision(
                        "разделение cut/fill не замыкает площадь".into(),
                    ));
                }
            }
        }
    }
    let da = domain.area_m2();
    if out.covered_m2 - da > tol_area(da) {
        return Err(HardscapeError::Precision("перекрытие общего TIN".into()));
    }
    out.uncovered_m2 = (da - out.covered_m2).max(0.);
    out.complete = out.uncovered_m2 <= tol_area(da);
    out.net_m3 = out.fill_m3 - out.cut_m3;
    Ok(out)
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileStation {
    pub distance_m: f64,
    pub position: Point2,
    pub existing_z: Option<f64>,
    pub proposed_z: Option<f64>,
}
/// Exact linear profile breakpoints at edges of both real TINs. No extrapolation.
pub fn profile_line(
    existing: &TerrainSource,
    proposed: &TerrainSource,
    from: Point2,
    to: Point2,
    limits: WorkLimits,
    cancel: &CancelToken,
) -> Result<Vec<ProfileStation>> {
    use geometry::v2::{SegmentIntersection, segment_intersection};
    limits.check()?;
    cancel.check()?;
    source_limits(existing, limits)?;
    source_limits(proposed, limits)?;
    let length = from.distance(to);
    if !length.is_finite() || length < 0.001 {
        return Err(HardscapeError::Invalid("линия профиля".into()));
    }
    let a = existing.build()?;
    let b = proposed.build()?;
    let mut stations = vec![0., 1.];
    let mut work = 0;
    for tin in [&a, &b] {
        let mut edges = std::collections::BTreeSet::new();
        for tri in &tin.triangles {
            for mut edge in [[tri[0], tri[1]], [tri[1], tri[2]], [tri[2], tri[0]]] {
                edge.sort_unstable();
                edges.insert(edge);
            }
        }
        for [i, j] in edges {
            budget(&mut work, 1, limits, cancel)?;
            match segment_intersection(from, to, tin.samples[i].at, tin.samples[j].at) {
                Some(SegmentIntersection::Point { t, .. }) => stations.push(t),
                Some(SegmentIntersection::Overlap { t0, t1, .. }) => {
                    stations.push(t0);
                    stations.push(t1)
                }
                None => {}
            }
        }
    }
    stations.sort_by(f64::total_cmp);
    stations.dedup();
    if stations.len() > limits.max_terrain_faces {
        return Err(HardscapeError::Budget);
    }
    Ok(stations
        .into_iter()
        .map(|t| {
            let p = lerp(from, to, t);
            ProfileStation {
                distance_m: t * length,
                position: p,
                existing_z: a.sample(p).map(|s| s.elevation),
                proposed_z: b.sample(p).map(|s| s.elevation),
            }
        })
        .collect())
}
