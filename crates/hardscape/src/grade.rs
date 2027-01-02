use super::*;
use crate::math::*;
use geo::{
    Buffer, Coord, LineString, Polygon,
    algorithm::buffer::{BufferStyle, LineJoin},
};
use geometry::v2::{SegmentIntersection, difference, segment_intersection, union};
use std::collections::{BTreeMap, BTreeSet};
use terrain::{Sample, TerrainSource, Tin};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GradeOperation {
    Spot {
        at: Point2,
        elevation_m: f64,
    },
    Breakline {
        points: Vec<Sample>,
    },
    Platform {
        region: Region2,
        elevation_at: Sample,
        slope_x_percent: f64,
        slope_y_percent: f64,
        apron_m: f64,
    },
}
impl GradeOperation {
    pub fn validate(&self) -> Result<()> {
        let finite =
            |s: &Sample| s.at.finite() && s.elevation.is_finite() && s.elevation.abs() < 1e7;
        match self {
            Self::Spot { at, elevation_m } => {
                if !finite(&Sample {
                    at: *at,
                    elevation: *elevation_m,
                }) {
                    return Err(HardscapeError::Invalid("отметка".into()));
                }
            }
            Self::Breakline { points } => {
                if !(2..=512).contains(&points.len())
                    || points.iter().any(|s| !finite(s))
                    || points.windows(2).any(|w| w[0].at.distance(w[1].at) < 0.001)
                {
                    return Err(HardscapeError::Invalid("линия перелома".into()));
                }
                for (i, a) in points.windows(2).enumerate() {
                    for (j, b) in points.windows(2).enumerate().skip(i + 1) {
                        if let Some(x) = segment_intersection(a[0].at, a[1].at, b[0].at, b[1].at)
                            && !(j == i + 1
                                && matches!(x,SegmentIntersection::Point{point,..} if point==a[1].at))
                        {
                            return Err(HardscapeError::Invalid(
                                "линия перелома самопересекается".into(),
                            ));
                        }
                    }
                }
            }
            Self::Platform {
                region,
                elevation_at,
                slope_x_percent,
                slope_y_percent,
                apron_m,
            } => {
                region.validate()?;
                if !finite(elevation_at)
                    || !(-100. ..=100.).contains(slope_x_percent)
                    || !(-100. ..=100.).contains(slope_y_percent)
                    || !(0.1..=100.).contains(apron_m)
                {
                    return Err(HardscapeError::Invalid("площадка, уклоны и откос".into()));
                }
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradeInput {
    pub source: TerrainSource,
    pub domain: MultiRegion2,
    pub operation: GradeOperation,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradeResult {
    pub proposed: TerrainSource,
    pub affected: MultiRegion2,
    pub earthwork: EarthworkResult,
    pub max_outside_delta_m: f64,
}
fn key(p: Point2) -> (u64, u64) {
    (
        if p.x == 0. { 0 } else { p.x.to_bits() },
        if p.y == 0. { 0 } else { p.y.to_bits() },
    )
}
fn on_segment(a: Point2, b: Point2, p: Point2) -> Option<f64> {
    if cross(a, b, p) != 0. {
        return None;
    }
    let x = b.x - a.x;
    let y = b.y - a.y;
    let t = ((p.x - a.x) * x + (p.y - a.y) * y) / (x * x + y * y);
    (0. ..=1.).contains(&t).then_some(t)
}
fn in_tri(t: [Point2; 3], p: Point2) -> bool {
    let x = [
        cross(t[0], t[1], p),
        cross(t[1], t[2], p),
        cross(t[2], t[0], p),
    ];
    x.iter().all(|x| *x >= 0.) || x.iter().all(|x| *x <= 0.)
}
fn ring_dist(p: Point2, r: &Region2) -> f64 {
    r.nearest(p).map_or(f64::INFINITY, |q| q.distance(p))
}
fn apron_region(r: &Region2, w: f64) -> Result<MultiRegion2> {
    let o = r.outer[0];
    let line = |ring: &[Point2]| {
        let mut v = ring
            .iter()
            .map(|p| Coord {
                x: p.x - o.x,
                y: p.y - o.y,
            })
            .collect::<Vec<_>>();
        v.push(v[0]);
        LineString::new(v)
    };
    let b = Polygon::new(line(&r.outer), r.holes.iter().map(|h| line(h)).collect())
        .buffer_with_style(BufferStyle::new(w).line_join(LineJoin::Bevel));
    let convert = |r: &LineString<f64>| {
        let mut v = r.0.iter().map(|p| o.offset(p.x, p.y)).collect::<Vec<_>>();
        if v.first() == v.last() {
            v.pop();
        }
        v
    };
    let m = MultiRegion2 {
        regions: b
            .0
            .iter()
            .map(|p| Region2 {
                outer: convert(p.exterior()),
                holes: p.interiors().iter().map(convert).collect(),
            })
            .collect(),
    };
    Ok(m.canonicalized()?)
}
#[derive(Clone, Copy)]
enum Control {
    Linear { za: f64, zb: f64 },
    Inner,
    Outer,
}
struct SplitEdge {
    a: usize,
    b: usize,
    points: Vec<(f64, usize)>,
}
impl SplitEdge {
    fn new(a: usize, b: usize) -> Self {
        Self {
            a,
            b,
            points: vec![(0., a), (1., b)],
        }
    }
    fn add(&mut self, t: f64, id: usize) {
        self.points.push((t, id))
    }
    fn parts(mut self) -> Result<Vec<[usize; 2]>> {
        self.points
            .sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        self.points.dedup_by(|a, b| a.1 == b.1);
        if self
            .points
            .windows(2)
            .any(|w| w[0].0 == w[1].0 && w[0].1 != w[1].1)
        {
            return Err(HardscapeError::Precision(
                "различные узлы в одной точке ограничения".into(),
            ));
        }
        Ok(self
            .points
            .windows(2)
            .filter(|w| w[0].1 != w[1].1)
            .map(|w| [w[0].1, w[1].1])
            .collect())
    }
}
struct Nodes<'a> {
    base: &'a Tin,
    samples: Vec<Sample>,
    ids: BTreeMap<(u64, u64), usize>,
    linear: BTreeMap<usize, f64>,
    inner: BTreeSet<usize>,
    outer: BTreeSet<usize>,
}
impl Nodes<'_> {
    fn get(&mut self, p: Point2) -> Result<usize> {
        if let Some(id) = self.ids.get(&key(p)) {
            return Ok(*id);
        }
        let z = self
            .base
            .sample(p)
            .ok_or_else(|| HardscapeError::Invalid("контрольная точка вне исходного TIN".into()))?
            .elevation;
        let i = self.samples.len();
        self.samples.push(Sample {
            at: p,
            elevation: z,
        });
        self.ids.insert(key(p), i);
        Ok(i)
    }
    fn set(&mut self, i: usize, c: Control, t: f64) -> Result<()> {
        match c {
            Control::Linear { za, zb } => {
                let z = za + (zb - za) * t;
                if self
                    .linear
                    .insert(i, z)
                    .is_some_and(|old| (old - z).abs() > 1e-7)
                {
                    return Err(HardscapeError::Invalid("противоречивые отметки".into()));
                }
            }
            Control::Inner => {
                self.inner.insert(i);
            }
            Control::Outer => {
                self.outer.insert(i);
            }
        }
        Ok(())
    }
}
fn affected_triangles(
    base: &Tin,
    op: &GradeOperation,
    limits: WorkLimits,
    cancel: &CancelToken,
) -> Result<MultiRegion2> {
    let mut regions = vec![];
    let mut work = 0usize;
    for tri in &base.triangles {
        let t = tri.map(|i| base.samples[i].at);
        let hit = match op {
            GradeOperation::Spot { at, .. } => in_tri(t, *at),
            GradeOperation::Breakline { points } => {
                let mut hit = false;
                for w in points.windows(2) {
                    budget(&mut work, 1, limits, cancel)?;
                    let a = w[0].at;
                    let b = w[1].at;
                    if in_tri(t, a)
                        || in_tri(t, b)
                        || [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
                            .into_iter()
                            .any(|(c, d)| segment_intersection(a, b, c, d).is_some())
                    {
                        hit = true;
                        break;
                    }
                }
                hit
            }
            GradeOperation::Platform { .. } => false,
        };
        if hit {
            regions.push(MultiRegion2 {
                regions: vec![Region2 {
                    outer: t.to_vec(),
                    holes: vec![],
                }],
            })
        }
    }
    if regions.is_empty() {
        return Err(HardscapeError::Invalid("нет затронутых граней TIN".into()));
    }
    Ok(union(&regions)?)
}
pub fn grade(input: &GradeInput, limits: WorkLimits, cancel: &CancelToken) -> Result<GradeResult> {
    limits.check()?;
    cancel.check()?;
    input.operation.validate()?;
    if input.source.samples.len() > limits.max_terrain_faces {
        return Err(HardscapeError::Budget);
    }
    let source = &input.source;
    let domain = input.domain.canonicalized()?;
    if domain.regions.is_empty() {
        return Err(HardscapeError::Invalid("нет области рельефа".into()));
    }
    let base = source.build()?;
    if base.triangles.len() > limits.max_terrain_faces {
        return Err(HardscapeError::Budget);
    }
    let affected = match &input.operation {
        GradeOperation::Platform {
            region, apron_m, ..
        } => apron_region(region, *apron_m)?,
        op => affected_triangles(&base, op, limits, cancel)?,
    };
    if difference(&affected, &domain)?.area_m2() > tol_area(affected.area_m2()) {
        return Err(HardscapeError::Invalid(
            "затронутый рельеф выходит за границу участка".into(),
        ));
    }
    let mut nodes = Nodes {
        base: &base,
        samples: source.samples.clone(),
        ids: source
            .samples
            .iter()
            .enumerate()
            .map(|(i, s)| (key(s.at), i))
            .collect(),
        linear: BTreeMap::new(),
        inner: BTreeSet::new(),
        outer: BTreeSet::new(),
    };
    let mut original = BTreeSet::new();
    for t in &base.triangles {
        for mut e in [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]] {
            e.sort_unstable();
            original.insert(e);
        }
    }
    let mut old = original
        .into_iter()
        .map(|[a, b]| SplitEdge::new(a, b))
        .collect::<Vec<_>>();
    let mut controls = vec![];
    match &input.operation {
        GradeOperation::Spot { at, elevation_m } => {
            let i = nodes.get(*at)?;
            nodes.set(
                i,
                Control::Linear {
                    za: *elevation_m,
                    zb: *elevation_m,
                },
                0.,
            )?;
            for e in &mut old {
                if let Some(t) = on_segment(nodes.samples[e.a].at, nodes.samples[e.b].at, *at) {
                    e.add(t, i)
                }
            }
        }
        GradeOperation::Breakline { points } => {
            for w in points.windows(2) {
                let a = nodes.get(w[0].at)?;
                let b = nodes.get(w[1].at)?;
                let c = Control::Linear {
                    za: w[0].elevation,
                    zb: w[1].elevation,
                };
                nodes.set(a, c, 0.)?;
                nodes.set(b, c, 1.)?;
                controls.push((SplitEdge::new(a, b), c));
            }
        }
        GradeOperation::Platform { region, .. } => {
            for (r, c) in std::iter::once((region, Control::Inner))
                .chain(affected.regions.iter().map(|r| (r, Control::Outer)))
            {
                for ring in std::iter::once(&r.outer).chain(r.holes.iter()) {
                    for (a, b) in ring
                        .iter()
                        .zip(ring.iter().cycle().skip(1))
                        .take(ring.len())
                    {
                        let a = nodes.get(*a)?;
                        let b = nodes.get(*b)?;
                        nodes.set(a, c, 0.)?;
                        nodes.set(b, c, 1.)?;
                        controls.push((SplitEdge::new(a, b), c))
                    }
                }
            }
        }
    }
    let mut work = 0usize;
    for (ce, c) in &mut controls {
        let a = nodes.samples[ce.a].at;
        let b = nodes.samples[ce.b].at;
        for e in &mut old {
            budget(&mut work, 1, limits, cancel)?;
            let u = nodes.samples[e.a].at;
            let v = nodes.samples[e.b].at;
            match segment_intersection(a, b, u, v) {
                Some(SegmentIntersection::Point { point, t, u }) => {
                    let id = nodes.get(point)?;
                    ce.add(t, id);
                    e.add(u, id);
                    nodes.set(id, *c, t)?
                }
                Some(SegmentIntersection::Overlap {
                    start,
                    end,
                    t0,
                    t1,
                    u0,
                    u1,
                }) => {
                    for (p, t, u) in [(start, t0, u0), (end, t1, u1)] {
                        let id = nodes.get(p)?;
                        ce.add(t, id);
                        e.add(u, id);
                        nodes.set(id, *c, t)?
                    }
                }
                None => {}
            }
        }
    }
    if nodes.samples.len() > limits.max_terrain_faces {
        return Err(HardscapeError::Budget);
    }
    let mut constraints = BTreeSet::new();
    for e in old.into_iter().chain(controls.into_iter().map(|(e, _)| e)) {
        for mut p in e.parts()? {
            p.sort_unstable();
            if nodes.samples[p[0]].at.distance(nodes.samples[p[1]].at) < 0.001 {
                return Err(HardscapeError::Precision(
                    "контрольный разрез создаёт ребро короче 1 мм".into(),
                ));
            }
            constraints.insert(p);
        }
    }
    if let GradeOperation::Platform {
        region,
        elevation_at,
        slope_x_percent,
        slope_y_percent,
        ..
    } = &input.operation
    {
        let plane = |p: Point2| {
            elevation_at.elevation
                + (p.x - elevation_at.at.x) * slope_x_percent / 100.
                + (p.y - elevation_at.at.y) * slope_y_percent / 100.
        };
        for (i, s) in nodes.samples.iter_mut().enumerate() {
            if nodes.inner.contains(&i) && nodes.outer.contains(&i) {
                return Err(HardscapeError::Invalid(
                    "границы площадки и откоса соприкасаются".into(),
                ));
            }
            if nodes.outer.contains(&i) {
                continue;
            }
            if nodes.inner.contains(&i) || region.contains(s.at) {
                s.elevation = plane(s.at);
            } else if affected.contains(s.at) {
                let di = ring_dist(s.at, region);
                let do_ = affected
                    .nearest(s.at)
                    .map_or(f64::INFINITY, |q| q.distance(s.at));
                let den = di + do_;
                if !den.is_finite() || den <= 0. {
                    return Err(HardscapeError::Precision("неопределённый откос".into()));
                }
                let w = do_ / den;
                s.elevation = s.elevation + (plane(s.at) - s.elevation) * w;
            }
        }
    } else {
        for (i, z) in nodes.linear {
            nodes.samples[i].elevation = z;
        }
    }
    let proposed = TerrainSource {
        samples: nodes.samples,
        breaklines: constraints.into_iter().map(|p| p.to_vec()).collect(),
    };
    proposed.build()?;
    cancel.check()?;
    let earthwork = evaluate_earthwork(
        &EarthworkInput {
            existing: source.clone(),
            proposed: proposed.clone(),
            domain: domain.clone(),
        },
        limits,
        cancel,
    )?;
    if !earthwork.complete {
        return Err(HardscapeError::Geometry("неполное покрытие рельефа".into()));
    }
    let outside = difference(&domain, &affected)?;
    let max_outside_delta_m = if outside.regions.is_empty() {
        0.
    } else {
        let e = evaluate_earthwork(
            &EarthworkInput {
                existing: source.clone(),
                proposed: proposed.clone(),
                domain: outside,
            },
            limits,
            cancel,
        )?;
        if !e.complete {
            return Err(HardscapeError::Precision(
                "неполная проверка вне зоны".into(),
            ));
        }
        let m = e
            .triangles
            .iter()
            .flat_map(|t| {
                t.existing_z
                    .into_iter()
                    .zip(t.proposed_z)
                    .map(|(a, b)| (a - b).abs())
            })
            .fold(0., f64::max);
        if m > 1e-6 {
            return Err(HardscapeError::Precision(format!(
                "вне зоны изменились отметки на {m} м"
            )));
        }
        m
    };
    Ok(GradeResult {
        proposed,
        affected,
        earthwork,
        max_outside_delta_m,
    })
}
