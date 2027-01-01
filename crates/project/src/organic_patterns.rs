//! Correlated, guide-driven landscape composition. Both output channels come
//! from one deterministic layout, not independent random grids. All dimensions
//! are in metres. No project changes, rendering, or botanical claims.
use crate::design_patterns::{PathPiece, ZonePiece};
use geo::{BooleanOps, Buffer, Coord, LineString, MultiLineString, MultiPolygon, Polygon};
use geometry::{Point2, Shape, polygon_area};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    f64::consts::{PI, TAU},
};

const MAX_STATIONS: usize = 1024;
const MAX_PIECES: usize = 512;
const EPS: f64 = 1e-7;
const MIN_EDGE: f64 = 0.002;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowPreset {
    FlowIslands,
    BranchingVeins,
    MeadowPods,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowOptions {
    pub preset: FlowPreset,
    pub seed: u64,
    pub spacing_m: f64,
    pub curvature: f64,
    pub attraction: f64,
    pub density_gradient: f64,
    pub branch_probability: f64,
    pub elongation: f64,
    pub island_fullness: f64,
    pub path_width_m: f64,
}
impl Default for FlowOptions {
    fn default() -> Self {
        Self {
            preset: FlowPreset::FlowIslands,
            seed: 42,
            spacing_m: 9.,
            curvature: 0.55,
            attraction: 0.5,
            density_gradient: 0.25,
            branch_probability: 0.35,
            elongation: 2.7,
            island_fullness: 0.75,
            path_width_m: 2.,
        }
    }
}
impl FlowOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(1. ..=1000.).contains(&self.spacing_m)
            || !(0.5..=(self.spacing_m * 0.8).min(20.)).contains(&self.path_width_m)
            || !(0. ..=1.).contains(&self.curvature)
            || !(0. ..=1.).contains(&self.attraction)
            || !(-0.8..=0.8).contains(&self.density_gradient)
            || !(0. ..=1.).contains(&self.branch_probability)
            || !(1.2..=8.).contains(&self.elongation)
            || !(0.35..=1.).contains(&self.island_fullness)
        {
            return Err("Проверьте параметры потока: шаг 1–1000 м, ширина 0,5–20 м (не более 80 % шага), кривизна/притяжение/ветвление 0–1, градиент ±0,8, вытянутость 1,2–8, полнота островов 0,35–1".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct FlowLayout {
    pub paths: Vec<PathPiece>,
    pub zones: Vec<ZonePiece>,
    pub skipped: usize,
}
fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}
fn add(a: Point2, b: Point2) -> Point2 {
    p(a.x + b.x, a.y + b.y)
}
fn sub(a: Point2, b: Point2) -> Point2 {
    p(a.x - b.x, a.y - b.y)
}
fn mul(a: Point2, t: f64) -> Point2 {
    p(a.x * t, a.y * t)
}
fn dot(a: Point2, b: Point2) -> f64 {
    a.x * b.x + a.y * b.y
}
fn cross(a: Point2, b: Point2) -> f64 {
    a.x * b.y - a.y * b.x
}
fn lerp(a: Point2, b: Point2, t: f64) -> Point2 {
    add(a, mul(sub(b, a), t))
}
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn key(items: &[u64]) -> u64 {
    items
        .iter()
        .fold(0x69dfac908ee37931, |a, b| mix(a ^ mix(*b)))
}
fn rnd(seed: u64, k: u64) -> f64 {
    (mix(seed ^ k) >> 11) as f64 / (1u64 << 53) as f64
}
fn coord(v: Point2) -> Coord<f64> {
    Coord { x: v.x, y: v.y }
}
fn line(v: &[Point2]) -> LineString<f64> {
    LineString::new(v.iter().copied().map(coord).collect())
}
fn poly(v: &[Point2]) -> Polygon<f64> {
    let mut ls = line(v);
    ls.close();
    Polygon::new(ls, vec![])
}
fn points(ls: &LineString<f64>, closed: bool) -> Vec<Point2> {
    let mut out = Vec::new();
    for &c in
        ls.0.iter()
            .take(ls.0.len().saturating_sub(usize::from(closed)))
    {
        let q = p(c.x, c.y);
        if out
            .last()
            .is_none_or(|last: &Point2| last.distance(q) >= MIN_EDGE)
        {
            out.push(q);
        }
    }
    if closed && out.len() > 2 && out[0].distance(*out.last().expect("nonempty")) < MIN_EDGE {
        out.pop();
    }
    out
}
fn length(v: &[Point2]) -> f64 {
    v.windows(2).map(|a| a[0].distance(a[1])).sum()
}
fn proper_cross(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let u = sub(b, a);
    let v = sub(d, c);
    let den = cross(u, v);
    if den.abs() < EPS {
        return false;
    }
    let q = sub(c, a);
    let t = cross(q, v) / den;
    let s = cross(q, u) / den;
    // Touching endpoints (including a branch reaching an interior point of
    // another line) are valid junctions; segment interiors may not cross.
    (EPS..1. - EPS).contains(&t) && (EPS..1. - EPS).contains(&s)
}
fn self_cross(v: &[Point2]) -> bool {
    v.windows(2).enumerate().any(|(i, a)| {
        v.windows(2)
            .skip(i + 2)
            .any(|b| segment_distance(a[0], a[1], b[0], b[1]) < EPS)
    })
}
fn segment_distance(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    if proper_cross(a, b, c, d) {
        return 0.;
    }
    geometry::closest_on_segment(a, c, d)
        .distance(a)
        .min(geometry::closest_on_segment(b, c, d).distance(b))
        .min(geometry::closest_on_segment(c, a, b).distance(c))
        .min(geometry::closest_on_segment(d, a, b).distance(d))
}
fn path_conflict(a: &[Point2], b: &[Point2]) -> bool {
    a.windows(2).enumerate().any(|(i, s)| {
        b.windows(2).enumerate().any(|(j, t)| {
            if proper_cross(s[0], s[1], t[0], t[1]) {
                return true;
            }
            // Collinear overlap or interior vertex touching another line is not
            // a permissible junction. Only whole-polyline end points may meet.
            let tol = 0.0001;
            if segment_distance(s[0], s[1], t[0], t[1]) >= tol {
                return false;
            }
            let ae = (i == 0
                && geometry::closest_on_segment(s[0], t[0], t[1]).distance(s[0]) < tol)
                || (i + 2 == a.len()
                    && geometry::closest_on_segment(s[1], t[0], t[1]).distance(s[1]) < tol);
            let be = (j == 0
                && geometry::closest_on_segment(t[0], s[0], s[1]).distance(t[0]) < tol)
                || (j + 2 == b.len()
                    && geometry::closest_on_segment(t[1], s[0], s[1]).distance(t[1]) < tol);
            !(ae || be)
        })
    })
}
fn safe_distance(v: &[Point2], boundary: &[Point2], min: f64) -> bool {
    v.windows(2).all(|a| {
        boundary
            .iter()
            .zip(boundary.iter().cycle().skip(1))
            .all(|(&c, &d)| segment_distance(a[0], a[1], c, d) >= min)
    })
}
fn smooth_guide(v: &[Point2]) -> Vec<Point2> {
    // Endpoint-preserving corner cutting. Smooth tangent directions follow
    // the user geometry instead of independent Perlin points.
    let mut g = v.to_vec();
    for _ in 0..2 {
        let mut next = vec![g[0]];
        for q in g.windows(2) {
            next.push(lerp(q[0], q[1], 0.25));
            next.push(lerp(q[0], q[1], 0.75));
        }
        next.push(*g.last().expect("guide"));
        g = next;
    }
    g
}
struct Station {
    at: Point2,
    normal: Point2,
    t: f64,
}
fn stations(guide: &[Point2], step: f64) -> Result<Vec<Station>, String> {
    let g = smooth_guide(guide);
    if self_cross(&g) {
        return Err("Направляющая пересекает себя; выберите простую линию".into());
    }
    let total = length(&g);
    let n = (total / step).ceil().max(8.);
    if n >= MAX_STATIONS as f64 {
        return Err("Направляющая слишком длинная для текущего шага".into());
    }
    let n = n as usize;
    let mut at = Vec::with_capacity(n + 1);
    let mut seg = 0;
    let mut start = 0.;
    for i in 0..=n {
        let d = total * i as f64 / n as f64;
        while seg < g.len() - 2 && start + g[seg].distance(g[seg + 1]) < d {
            start += g[seg].distance(g[seg + 1]);
            seg += 1;
        }
        let l = g[seg].distance(g[seg + 1]);
        at.push(lerp(g[seg], g[seg + 1], ((d - start) / l).clamp(0., 1.)));
    }
    let mut result = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let tangent = sub(at[(i + 1).min(n)], at[i.saturating_sub(1)]);
        let d = dot(tangent, tangent).sqrt();
        if d < MIN_EDGE {
            return Err("Вырожденный касательный вектор направляющей".into());
        }
        result.push(Station {
            at: at[i],
            normal: p(-tangent.y / d, tangent.x / d),
            t: i as f64 / n as f64,
        });
    }
    Ok(result)
}
fn signal(seed: u64, k: u64, t: f64) -> f64 {
    // Seeded, low-frequency correlated drift, not independent point jitter.
    let phase = TAU * rnd(seed, k);
    (TAU * t * (0.5 + rnd(seed, k ^ 2) * 0.6) + phase).sin() * 0.67
        + (TAU * t * 2.1 + TAU * rnd(seed, k ^ 3)).sin() * 0.25
        + (TAU * t * 4.3 + TAU * rnd(seed, k ^ 4)).sin() * 0.08
}
fn lane_offsets(stations: &[Station], lanes: i32, o: &FlowOptions) -> Vec<Vec<Point2>> {
    let mut result = Vec::new();
    for lane in -lanes..=lanes {
        let sign = lane.signum() as f64;
        let points = stations
            .iter()
            .map(|s| {
                let base_drift = o.spacing_m * o.curvature * 0.33 * signal(o.seed, 410, s.t);
                let gradient = (1. + o.density_gradient * (s.t * 2. - 1.)).clamp(0.2, 1.8);
                let mut distance = 0.;
                for gap in 1..=lane.abs() {
                    let k = key(&[lane.signum() as i64 as u64, gap as u64, 19]);
                    let convergence =
                        1. - 0.35 * o.attraction * (0.5 + 0.5 * signal(o.seed, k ^ 29, s.t));
                    let jitter = 1. + 0.44 * o.curvature * signal(o.seed, k, s.t);
                    distance += o.spacing_m * gradient * convergence * jitter;
                }
                add(s.at, mul(s.normal, base_drift + sign * distance))
            })
            .collect();
        result.push(points);
    }
    result
}
fn extent(boundary: &[Point2]) -> f64 {
    let lo = boundary
        .iter()
        .fold(p(f64::INFINITY, f64::INFINITY), |a, b| {
            p(a.x.min(b.x), a.y.min(b.y))
        });
    let hi = boundary
        .iter()
        .fold(p(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, b| {
            p(a.x.max(b.x), a.y.max(b.y))
        });
    lo.distance(hi)
}
fn mask_with_obstacles(
    boundary: &[Point2],
    obstacles: &[Vec<Point2>],
    setback: f64,
) -> MultiPolygon<f64> {
    let mut mask = poly(boundary).buffer(-setback);
    for obstacle in obstacles {
        mask = mask.difference(&poly(obstacle).buffer(setback));
    }
    mask
}
fn sort_parts(parts: &mut [Vec<Point2>]) {
    let minimum = |a: &[Point2]| {
        a.iter()
            .copied()
            .min_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)))
            .unwrap_or_default()
    };
    parts.sort_by(|a, b| {
        let (a, b) = (minimum(a), minimum(b));
        a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
    });
}
struct Collector<'a> {
    mask: &'a MultiPolygon<f64>,
    boundary: &'a [Point2],
    obstacles: &'a [Vec<Point2>],
    min: f64,
    paths: Vec<PathPiece>,
    skipped: usize,
}
impl Collector<'_> {
    fn line(&mut self, k: u64, v: &[Point2]) -> Result<(), String> {
        if v.len() < 2 || self_cross(v) {
            self.skipped += 1;
            return Ok(());
        }
        let clipped = self.mask.clip(&MultiLineString::new(vec![line(v)]), false);
        let mut parts: Vec<_> = clipped
            .0
            .iter()
            .map(|ls| points(ls, false))
            .filter(|v| v.len() >= 2 && length(v) >= self.min * 2.)
            .collect();
        sort_parts(&mut parts);
        for (i, points) in parts.into_iter().enumerate() {
            if !safe_distance(&points, self.boundary, self.min)
                || self
                    .obstacles
                    .iter()
                    .any(|b| !safe_distance(&points, b, self.min))
                || self_cross(&points)
                || self
                    .paths
                    .iter()
                    .any(|path| path_conflict(&points, &path.points))
            {
                self.skipped += 1;
                continue;
            }
            Shape::Polyline {
                vertices: points.clone(),
            }
            .validate()
            .map_err(|e| format!("Вырожденная линия потока: {e}"))?;
            self.paths.push(PathPiece {
                key: key(&[k, i as u64]),
                points,
            });
            if self.paths.len() > MAX_PIECES {
                return Err("Слишком много ветвей потока".into());
            }
        }
        Ok(())
    }
}
fn branch(
    a: &[Point2],
    b: &[Point2],
    start: usize,
    end: usize,
    merge_start: bool,
    merge_end: bool,
) -> Vec<Point2> {
    let n = end - start;
    (start..=end)
        .map(|i| {
            let t = (i - start) as f64 / n as f64;
            let ease = |t: f64| {
                let u = t.clamp(0., 1.);
                u * u * (3. - 2. * u)
            };
            let envelope = if merge_start { ease(t / 0.24) } else { 1. }
                * if merge_end { ease((1. - t) / 0.24) } else { 1. };
            lerp(a[i], b[i], envelope)
        })
        .collect()
}
fn island(
    a: &[Point2],
    b: &[Point2],
    start: usize,
    end: usize,
    o: &FlowOptions,
    k: u64,
) -> Vec<Point2> {
    let mut left = vec![];
    let mut right = vec![];
    let n = end - start;
    for i in start..=end {
        let t = (i - start) as f64 / n as f64;
        // Asymmetric but correlated leaf-like tapers. The center may drift
        // within its band; the two edges share an envelope.
        let shape = (PI * t).sin().max(0.).powf(0.65 + 0.65 * rnd(o.seed, k));
        let center = (0.5 + 0.16 * o.curvature * signal(o.seed, k ^ 61, t)).clamp(0.32, 0.68);
        let gap = a[i].distance(b[i]);
        let interior = (0.45 - o.path_width_m / gap.max(0.001) * 0.6).clamp(0.04, 0.42);
        // Fullness is an independent artist control over transverse island
        // mass. Clamp to the band, then authoritative corridor subtraction
        // and previous-island difference still enforce actual non-overlap.
        let side = (interior * (0.4 + o.island_fullness)).min(0.44)
            * shape
            * (0.85 + 0.15 * signal(o.seed, k ^ 121, t));
        left.push(lerp(a[i], b[i], center - side));
        right.push(lerp(a[i], b[i], center + side));
    }
    // Single tapered tips, never duplicate closing vertices.
    left.extend(right.into_iter().skip(1).take(n.saturating_sub(1)).rev());
    left
}
/// Generate one correlated layout. Offset lanes follow a smoothed arclength
/// frame; true tapered islands use those same bands and are clipped away from
/// the actual accepted paths and no-go areas.
pub fn generate_flow(
    boundary: &[Point2],
    guide: &[Point2],
    obstacles: &[Vec<Point2>],
    o: &FlowOptions,
) -> Result<FlowLayout, String> {
    generate_flow_impl(boundary, guide, obstacles, o, None)
}
/// Native authored guide already exists as a physical path. Retain its
/// geometry as the spine, without generating a duplicate path object.
pub fn generate_flow_with_guide(
    boundary: &[Point2],
    guide: &[Point2],
    obstacles: &[Vec<Point2>],
    o: &FlowOptions,
    guide_width_m: f64,
) -> Result<FlowLayout, String> {
    if !(0.5..=20.).contains(&guide_width_m) {
        return Err("Недопустимая ширина исходной дорожки".into());
    }
    generate_flow_impl(boundary, guide, obstacles, o, Some(guide_width_m))
}
fn generate_flow_impl(
    boundary: &[Point2],
    guide: &[Point2],
    obstacles: &[Vec<Point2>],
    o: &FlowOptions,
    guide_width: Option<f64>,
) -> Result<FlowLayout, String> {
    o.validate()?;
    if boundary.len() > 1024
        || guide.len() > 256
        || obstacles.len() > 32
        || obstacles.iter().map(Vec::len).sum::<usize>() > 2048
    {
        return Err("Слишком сложная геометрия потока".into());
    }
    Shape::Polygon {
        vertices: boundary.to_vec(),
    }
    .validate()
    .map_err(|e| format!("Граница потока: {e}"))?;
    Shape::Polyline {
        vertices: guide.to_vec(),
    }
    .validate()
    .map_err(|e| format!("Направляющая потока: {e}"))?;
    for v in obstacles {
        Shape::Polygon {
            vertices: v.clone(),
        }
        .validate()
        .map_err(|e| format!("Исключение потока: {e}"))?;
    }
    let origin = boundary[0];
    let local = |v: &[Point2]| v.iter().map(|&q| sub(q, origin)).collect::<Vec<_>>();
    let boundary = local(boundary);
    let guide = local(guide);
    let obstacles: Vec<_> = obstacles.iter().map(|v| local(v)).collect();
    let span = extent(&boundary);
    if !span.is_finite() || span > 100_000. || length(&guide) > span * 6. || self_cross(&guide) {
        return Err("Направляющая или область слишком большая/сложная".into());
    }
    let guide_length = length(&guide);
    if guide_length < o.spacing_m * 2. {
        return Err("Направляющая должна быть длиннее двух шагов потока".into());
    }
    let stations = stations(&guide, (o.spacing_m / 12.).clamp(0.2, 5.))?;
    let n = stations.len() - 1;
    let lanes = ((span / o.spacing_m * 0.5).ceil() as i32).clamp(1, 5);
    let lanes = if o.preset == FlowPreset::MeadowPods {
        lanes.min(3)
    } else {
        lanes
    };
    let mut bands = lane_offsets(&stations, lanes, o);
    let clearance = o.path_width_m + 0.005;
    let safe = mask_with_obstacles(&boundary, &obstacles, clearance * 1.015);
    if safe.0.is_empty() {
        return Err("Отступ от границы и препятствий не оставляет места для дорожек".into());
    }
    let mut c = Collector {
        mask: &safe,
        boundary: &boundary,
        obstacles: &obstacles,
        min: clearance,
        paths: vec![],
        skipped: 0,
    };
    let center = lanes as usize;
    if guide_width.is_some() {
        // Exact projections onto the original native path are used as the
        // inner curve of first-order branches. Other lanes remain smooth.
        for (i, station) in stations.iter().enumerate() {
            let nearest = guide
                .windows(2)
                .map(|a| geometry::closest_on_segment(station.at, a[0], a[1]))
                .min_by(|a, b| a.distance(station.at).total_cmp(&b.distance(station.at)))
                .ok_or("Нет исходной направляющей")?;
            bands[center][i] = nearest;
        }
    } else {
        c.line(key(&[o.preset as u64, 0, 0]), &bands[center])?;
    }
    for radius in 1..=lanes as usize {
        for sign in [-1isize, 1] {
            let lane = (center as isize + sign * radius as isize) as usize;
            let inner = (lane as isize - sign) as usize;
            let k = key(&[o.preset as u64, sign as i64 as u64, radius as u64]);
            match o.preset {
                FlowPreset::FlowIslands => {
                    let trim = (0.18 * n as f64 * rnd(o.seed, k)) as usize;
                    let end = n - (0.18 * n as f64 * rnd(o.seed, k ^ 3)) as usize;
                    let ms = radius == 1 && rnd(o.seed, k ^ 7) < o.branch_probability;
                    let me = radius == 1 && rnd(o.seed, k ^ 9) < o.branch_probability;
                    c.line(k, &branch(&bands[inner], &bands[lane], trim, end, ms, me))?;
                }
                FlowPreset::BranchingVeins => {
                    if radius != 1 {
                        continue;
                    }
                    // Two untangled loops off the central line, with optional
                    // second-order loops which use their ACTUAL parent curve.
                    for j in 0..2 {
                        let id = key(&[k, j]);
                        let a =
                            ((j as f64 / 2. + 0.04 + 0.08 * rnd(o.seed, id)) * n as f64) as usize;
                        let b = (((j + 1) as f64 / 2. - 0.03 - 0.08 * rnd(o.seed, id ^ 1))
                            * n as f64) as usize;
                        if b <= a + 8 {
                            continue;
                        }
                        let merge_end = rnd(o.seed, id ^ 2) < 0.65 + 0.35 * o.branch_probability;
                        let parent = branch(&bands[inner], &bands[lane], a, b, true, merge_end);
                        let before = c.paths.len();
                        c.line(id, &parent)?;
                        if c.paths.len() > before
                            && lanes >= 2
                            && rnd(o.seed, id ^ 88) < o.branch_probability
                        {
                            let aa = a + (b - a) / 4;
                            let bb = b - (b - a) / 4;
                            let outer = (lane as isize + sign) as usize;
                            let v = branch(
                                &parent[aa - a..=bb - a],
                                &bands[outer][aa..=bb],
                                0,
                                bb - aa,
                                true,
                                true,
                            );
                            c.line(key(&[id, 2]), &v)?;
                        }
                    }
                }
                FlowPreset::MeadowPods => {
                    // Less continuous secondary path structure, wider planted
                    // pockets and deliberately asymmetric short connections.
                    if radius == 1 || rnd(o.seed, k) < o.branch_probability {
                        let a = (n as f64 * (0.08 + 0.16 * rnd(o.seed, k))) as usize;
                        let b = (n as f64 * (0.72 + 0.22 * rnd(o.seed, k ^ 1))) as usize;
                        c.line(
                            k,
                            &branch(&bands[inner], &bands[lane], a, b, radius == 1, radius == 1),
                        )?;
                    }
                }
            }
        }
    }
    if c.paths.is_empty() {
        return Err("Направляющая и её ветви не пересекают доступную область".into());
    }

    if let Some(width) = guide_width {
        // A connecting branch may meet the authored guide at its endpoints.
        // A candidate crossing/running along the guide is not a duplicate road:
        // retain its genuinely exterior pieces, trimming to the physical guide
        // corridor so the ribbon can still join it without an interior axis
        // crossing. All pieces keep deterministic derived semantic keys.
        let corridor = line(&guide).buffer(width * 0.5 + o.path_width_m * 0.25);
        let mut accepted = Vec::new();
        for path in std::mem::take(&mut c.paths) {
            let outside = corridor.clip(&MultiLineString::new(vec![line(&path.points)]), true);
            let exterior = outside
                .0
                .iter()
                .map(|l| length(&points(l, false)))
                .sum::<f64>();
            if exterior >= length(&path.points) * 0.40 && !path_conflict(&path.points, &guide) {
                accepted.push(path);
                continue;
            }
            let mut parts = outside
                .0
                .iter()
                .map(|l| points(l, false))
                .filter(|v| v.len() >= 2 && length(v) >= clearance * 2.)
                .collect::<Vec<_>>();
            sort_parts(&mut parts);
            let before = accepted.len();
            for (i, part) in parts.into_iter().enumerate() {
                if self_cross(&part)
                    || path_conflict(&part, &guide)
                    || !safe_distance(&part, &boundary, clearance)
                    || obstacles
                        .iter()
                        .any(|o| !safe_distance(&part, o, clearance))
                    || accepted
                        .iter()
                        .any(|p: &PathPiece| path_conflict(&part, &p.points))
                    || (Shape::Polyline {
                        vertices: part.clone(),
                    })
                    .validate()
                    .is_err()
                {
                    c.skipped += 1;
                    continue;
                }
                accepted.push(PathPiece {
                    key: key(&[path.key, i as u64, 0x6775696465]),
                    points: part,
                });
                if accepted.len() > MAX_PIECES {
                    return Err("Слишком много частей ветвей потока".into());
                }
            }
            if accepted.len() == before {
                c.skipped += 1;
            }
        }
        c.paths = accepted;
        if c.paths.is_empty() {
            return Err("Новые ветви совпадают с исходной дорожкой: увеличьте шаг потока".into());
        }
    }
    let mut available = MultiPolygon::new(vec![poly(&boundary)]);
    for obstacle in &obstacles {
        available = available.difference(&poly(obstacle));
    }
    // Zones never cover the actual road corridor, including conservative joins.
    let line_set = MultiLineString::new(c.paths.iter().map(|path| line(&path.points)).collect());
    available = available.difference(&line_set.buffer(clearance));
    if let Some(width) = guide_width {
        available = available.difference(&line(&guide).buffer(width + 0.005));
    }
    let mut zones = Vec::new();
    let step = guide_length / n as f64;
    for band in 0..bands.len() - 1 {
        let mut station = (rnd(o.seed, key(&[band as u64, 13])) * o.spacing_m / step) as usize;
        let mut serial = 0u64;
        while station + 6 < n {
            let k = key(&[o.preset as u64, band as u64, serial, 0x736f6e65]);
            let g =
                (1. + o.density_gradient * (station as f64 / n as f64 * 2. - 1.)).clamp(0.2, 1.8);
            let nominal = o.spacing_m * o.elongation * g * (0.67 + 0.66 * rnd(o.seed, k));
            let nominal = if o.preset == FlowPreset::MeadowPods {
                nominal * 0.82
            } else {
                nominal
            };
            let count = (nominal / step).round().max(8.) as usize;
            let end = (station + count).min(n);
            if end > station + 6 {
                let v = island(&bands[band], &bands[band + 1], station, end, o, k);
                if (Shape::Polygon {
                    vertices: v.clone(),
                })
                .validate()
                .is_ok()
                {
                    let clipped = available.intersection(&poly(&v));
                    let mut parts = Vec::new();
                    for piece in clipped.0 {
                        if !piece.interiors().is_empty() {
                            c.skipped += 1;
                            continue;
                        }
                        let v = points(piece.exterior(), true);
                        if polygon_area(&v).abs()
                            < o.path_width_m.powi(2).max(o.spacing_m.powi(2) * 0.07)
                        {
                            continue;
                        }
                        if (Shape::Polygon {
                            vertices: v.clone(),
                        })
                        .validate()
                        .is_ok()
                        {
                            parts.push(v);
                        } else {
                            c.skipped += 1;
                        }
                    }
                    sort_parts(&mut parts);
                    for (i, v) in parts.into_iter().enumerate() {
                        available = available.difference(&poly(&v));
                        zones.push(ZonePiece {
                            key: key(&[k, i as u64]),
                            vertices: v,
                        });
                        if zones.len() > MAX_PIECES {
                            return Err("Слишком много островов потока".into());
                        }
                    }
                } else {
                    c.skipped += 1;
                }
            }
            station = end + (o.spacing_m * 0.15 / step).ceil().max(2.) as usize;
            serial += 1;
            if serial > 128 {
                return Err("Слишком много интервалов островов: увеличьте шаг".into());
            }
        }
    }
    if zones.is_empty() {
        return Err(
            "Нет подходящих островов. Измените шаг, ширину дорожек или направляющую".into(),
        );
    }
    let mut keys = BTreeSet::new();
    for path in &mut c.paths {
        if !keys.insert(path.key) {
            return Err("Коллизия ключей потока".into());
        }
        for pt in &mut path.points {
            *pt = add(*pt, origin);
        }
    }
    for zone in &mut zones {
        if !keys.insert(zone.key) {
            return Err("Коллизия ключей потока".into());
        }
        for pt in &mut zone.vertices {
            *pt = add(*pt, origin);
        }
    }
    c.paths.sort_by_key(|q| q.key);
    zones.sort_by_key(|q| q.key);
    Ok(FlowLayout {
        paths: c.paths,
        zones,
        skipped: c.skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::Area;
    fn fixture() -> (Vec<Point2>, Vec<Point2>, Vec<Vec<Point2>>) {
        let boundary = vec![
            p(0., 8.),
            p(25., 0.),
            p(74., 3.),
            p(97., 20.),
            p(91., 59.),
            p(67., 68.),
            p(29., 58.),
            p(2., 48.),
        ];
        let guide = vec![
            p(3., 27.),
            p(21., 25.),
            p(43., 43.),
            p(62., 43.),
            p(79., 26.),
            p(94., 22.),
        ];
        let obstacles = vec![vec![p(46., 11.), p(55., 11.), p(58., 20.), p(46., 21.)]];
        (boundary, guide, obstacles)
    }
    #[test]
    fn organic_presets_have_deterministic_actual_curves_and_disjoint_islands() {
        let (boundary, guide, obstacles) = fixture();
        let mask = poly(&boundary);
        let obstruction = poly(&obstacles[0]);
        let mut results = vec![];
        for preset in [
            FlowPreset::FlowIslands,
            FlowPreset::BranchingVeins,
            FlowPreset::MeadowPods,
        ] {
            let options = FlowOptions {
                preset,
                ..Default::default()
            };
            let result = generate_flow(&boundary, &guide, &obstacles, &options).unwrap();
            assert_eq!(
                result,
                generate_flow(&boundary, &guide, &obstacles, &options).unwrap()
            );
            assert!(
                result.paths.len() >= 2,
                "{preset:?}: {} paths",
                result.paths.len()
            );
            assert!(
                result.zones.len() >= 4,
                "{preset:?}: {} zones",
                result.zones.len()
            );
            assert!(result.paths.iter().any(|a| {
                a.points.len() > 16
                    && a.points
                        .windows(3)
                        .any(|w| cross(sub(w[1], w[0]), sub(w[2], w[1])).abs() > 0.005)
            }));
            let clearance = options.path_width_m + 0.005;
            let roads =
                MultiLineString::new(result.paths.iter().map(|v| line(&v.points)).collect())
                    .buffer(clearance);
            for path in &result.paths {
                assert!(!self_cross(&path.points));
                assert!(safe_distance(&path.points, &boundary, clearance));
                assert!(safe_distance(&path.points, &obstacles[0], clearance));
            }
            for (i, zone) in result.zones.iter().enumerate() {
                let z = poly(&zone.vertices);
                assert!(z.difference(&mask).unsigned_area() < 0.001);
                assert!(z.intersection(&obstruction).unsigned_area() < 0.001);
                assert!(
                    z.intersection(&roads).unsigned_area() < 0.003,
                    "{preset:?} path overlap"
                );
                for other in result.zones.iter().skip(i + 1) {
                    assert!(
                        z.intersection(&poly(&other.vertices)).unsigned_area() < 0.001,
                        "{preset:?} island overlap"
                    );
                }
            }
            results.push(result);
        }
        assert_ne!(results[0], results[1]);
        assert_ne!(results[0], results[2]);
    }
    #[test]
    fn physical_guide_is_preserved_and_not_regenerated() {
        let (boundary, guide, obstacles) = fixture();
        let o = FlowOptions {
            preset: FlowPreset::BranchingVeins,
            branch_probability: 0.8,
            ..Default::default()
        };
        let a = generate_flow_with_guide(&boundary, &guide, &obstacles, &o, 3.).unwrap();
        assert_eq!(
            a,
            generate_flow_with_guide(&boundary, &guide, &obstacles, &o, 3.).unwrap()
        );
        let corridor = line(&guide).buffer(3.005);
        for zone in &a.zones {
            assert!(poly(&zone.vertices).intersection(&corridor).unsigned_area() < 0.003);
        }
        for path in &a.paths {
            let outside = corridor.clip(&MultiLineString::new(vec![line(&path.points)]), true);
            assert!(
                outside
                    .0
                    .iter()
                    .map(|l| length(&points(l, false)))
                    .sum::<f64>()
                    > 0.1
            );
        }
    }
    #[test]
    fn smooth_native_guide_has_useful_neighboring_seed_variants_and_independent_island_fullness() {
        let (boundary, _, obstacles) = fixture();
        let guide = vec![
            p(3., 27.),
            p(10., 25.5),
            p(17., 25.),
            p(24., 27.),
            p(30., 31.),
            p(36., 36.5),
            p(43., 41.5),
            p(50., 44.),
            p(57., 43.7),
            p(64., 40.),
            p(72., 33.5),
            p(79., 27.5),
            p(86., 23.8),
            p(94., 22.),
        ];
        for seed in 42..=45 {
            for preset in [
                FlowPreset::FlowIslands,
                FlowPreset::BranchingVeins,
                FlowPreset::MeadowPods,
            ] {
                let o = FlowOptions {
                    seed,
                    preset,
                    ..Default::default()
                };
                let v = generate_flow_with_guide(&boundary, &guide, &obstacles, &o, 3.).unwrap();
                assert!(
                    v.paths.len() >= 2 && v.zones.len() >= 4,
                    "{seed} {preset:?}"
                );
            }
        }
        let narrow = generate_flow_with_guide(
            &boundary,
            &guide,
            &obstacles,
            &FlowOptions {
                island_fullness: 0.35,
                ..Default::default()
            },
            3.,
        )
        .unwrap();
        let broad = generate_flow_with_guide(
            &boundary,
            &guide,
            &obstacles,
            &FlowOptions {
                island_fullness: 1.,
                ..Default::default()
            },
            3.,
        )
        .unwrap();
        assert_eq!(narrow.paths, broad.paths);
        assert_ne!(narrow.zones, broad.zones);
        assert!(
            broad
                .zones
                .iter()
                .map(|z| polygon_area(&z.vertices).abs())
                .sum::<f64>()
                > narrow
                    .zones
                    .iter()
                    .map(|z| polygon_area(&z.vertices).abs())
                    .sum::<f64>()
        );
    }
    #[test]
    fn guide_and_seed_change_geometry_but_zero_input_is_rejected() {
        let (boundary, mut guide, obstacles) = fixture();
        let o = FlowOptions::default();
        let a = generate_flow(&boundary, &guide, &obstacles, &o).unwrap();
        let b = generate_flow(
            &boundary,
            &guide,
            &obstacles,
            &FlowOptions {
                seed: 43,
                ..o.clone()
            },
        )
        .unwrap();
        assert_ne!(a, b);
        guide[2].y -= 8.;
        assert_ne!(a, generate_flow(&boundary, &guide, &obstacles, &o).unwrap());
        assert!(generate_flow(&boundary, &guide[..1], &obstacles, &o).is_err());
        assert!(
            generate_flow(
                &boundary,
                &guide,
                &obstacles,
                &FlowOptions {
                    path_width_m: 0.2,
                    ..o.clone()
                }
            )
            .is_err()
        );
        assert!(
            generate_flow(
                &boundary,
                &guide,
                &obstacles,
                &FlowOptions {
                    path_width_m: f64::NAN,
                    ..o
                }
            )
            .is_err()
        );
    }
}
