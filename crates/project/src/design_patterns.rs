//! Deterministic procedural geometry in SI metres. No renderer, randomness
//! outside the supplied seed, or project mutation. Each result is a simple
//! polygon or a polyline; disconnected intersections are explicit pieces.
use geo::{BooleanOps, Buffer, Coord, LineString, Polygon};
use geometry::{Point2, Shape, polygon_area};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::{PI, TAU},
};

const MAX_CELLS: usize = 4096;
const MAX_SITES: usize = 1024;
const MAX_PIECES: usize = 20_000;
const EPS: f64 = 1e-7;
const MIN_EDGE: f64 = 0.001;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZonePattern {
    Voronoi,
    Hexagonal,
    Rectangular,
    Staggered,
    Triangular,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathPattern {
    Voronoi,
    Hexagonal,
    Triangular,
    Chladni,
    Noise,
    Wave,
    Radial,
    Concentric,
    Branching,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternOptions {
    pub seed: u64,
    pub spacing_m: f64,
    pub angle_deg: f64,
    pub mode_x: u32,
    pub mode_y: u32,
    pub resolution: u32,
    pub jitter: f64,
}
impl Default for PatternOptions {
    fn default() -> Self {
        Self {
            seed: 42,
            spacing_m: 4.,
            angle_deg: 0.,
            mode_x: 3,
            mode_y: 5,
            resolution: 64,
            jitter: 0.65,
        }
    }
}
impl PatternOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(0.1..=10_000.).contains(&self.spacing_m)
            || !(-360.0..=360.0).contains(&self.angle_deg)
            || !(1..=32).contains(&self.mode_x)
            || !(1..=32).contains(&self.mode_y)
            || !(8..=128).contains(&self.resolution)
            || !(0.0..=1.0).contains(&self.jitter)
        {
            return Err("Недопустимые параметры узора: шаг 0,1–10000 м, угол ±360°, моды 1–32, разрешение 8–128, разброс 0–1".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ZonePiece {
    pub key: u64,
    pub vertices: Vec<Point2>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PathPiece {
    pub key: u64,
    pub points: Vec<Point2>,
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
fn cross(a: Point2, b: Point2) -> f64 {
    a.x * b.y - a.y * b.x
}
fn dot(a: Point2, b: Point2) -> f64 {
    a.x * b.x + a.y * b.y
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
        .fold(0x8e2bb56c9fe34d21, |a, b| mix(a ^ mix(*b)))
}
fn random(seed: u64, id: u64) -> f64 {
    (mix(seed ^ id) >> 11) as f64 / (1u64 << 53) as f64
}
fn polygon(v: &[Point2]) -> Polygon<f64> {
    let mut c: Vec<_> = v.iter().map(|v| Coord { x: v.x, y: v.y }).collect();
    c.push(c[0]);
    Polygon::new(LineString::new(c), vec![])
}
struct Frame {
    origin: Point2,
    cos: f64,
    sin: f64,
    boundary: Vec<Point2>,
    lo: Point2,
    hi: Point2,
}
impl Frame {
    fn new(boundary: &[Point2], o: &PatternOptions) -> Result<Self, String> {
        o.validate()?;
        if boundary.len() > 1024 {
            return Err("Граница узора содержит более 1024 вершин".into());
        }
        Shape::Polygon {
            vertices: boundary.to_vec(),
        }
        .validate()
        .map_err(|e| format!("Некорректная граница узора: {e}"))?;
        let origin = boundary[0];
        let (sin, cos) = o.angle_deg.to_radians().sin_cos();
        let mut f = Self {
            origin,
            cos,
            sin,
            boundary: vec![],
            lo: p(f64::INFINITY, f64::INFINITY),
            hi: p(f64::NEG_INFINITY, f64::NEG_INFINITY),
        };
        for &v in boundary {
            let a = sub(v, origin);
            let q = p(a.x * cos + a.y * sin, -a.x * sin + a.y * cos);
            f.lo = p(f.lo.x.min(q.x), f.lo.y.min(q.y));
            f.hi = p(f.hi.x.max(q.x), f.hi.y.max(q.y));
            f.boundary.push(q);
        }
        let span = sub(f.hi, f.lo);
        if !span.finite() || span.x > 1_000_000. || span.y > 1_000_000. {
            return Err("Слишком большая область узора".into());
        }
        Ok(f)
    }
    fn world(&self, v: Point2) -> Point2 {
        add(
            self.origin,
            p(
                v.x * self.cos - v.y * self.sin,
                v.x * self.sin + v.y * self.cos,
            ),
        )
    }
    fn center(&self) -> Point2 {
        mul(add(self.lo, self.hi), 0.5)
    }
    fn radius(&self) -> f64 {
        self.lo.distance(self.hi) * 0.5
    }
}
type Cell = (u64, Vec<Point2>);
fn box_points(a: Point2, b: Point2) -> Vec<Point2> {
    vec![a, p(b.x, a.y), b, p(a.x, b.y)]
}
fn half_plane(v: &[Point2], normal: Point2, mid: Point2) -> Vec<Point2> {
    let mut out = Vec::new();
    for (&a, &b) in v.iter().zip(v.iter().cycle().skip(1)) {
        let va = dot(sub(a, mid), normal);
        let vb = dot(sub(b, mid), normal);
        if va <= EPS {
            out.push(a);
        }
        if (va < -EPS && vb > EPS) || (va > EPS && vb < -EPS) {
            out.push(lerp(a, b, va / (va - vb)));
        } else if va > EPS && vb.abs() <= EPS {
            out.push(b);
        }
    }
    out
}
fn cells(f: &Frame, pattern: ZonePattern, o: &PatternOptions) -> Result<Vec<Cell>, String> {
    let d = o.spacing_m;
    let (dx, dy) = match pattern {
        ZonePattern::Hexagonal => (d * 1.5, d * 3f64.sqrt()),
        ZonePattern::Triangular => (d, d * 3f64.sqrt() * 0.5),
        _ => (d, d),
    };
    let xs = ((f.hi.x - f.lo.x) / dx).ceil() + 4.;
    let ys = ((f.hi.y - f.lo.y) / dy).ceil() + 4.;
    let cap = if pattern == ZonePattern::Voronoi {
        MAX_SITES
    } else if pattern == ZonePattern::Triangular {
        MAX_CELLS / 2
    } else {
        MAX_CELLS
    };
    if xs * ys > cap as f64 {
        return Err("Слишком много ячеек: увеличьте шаг узора".into());
    }
    let (nx, ny) = (xs as i32, ys as i32);
    let mut out = vec![];
    let mut seeds = vec![];
    for j in -2..ny - 2 {
        for i in -2..nx - 2 {
            let k = key(&[pattern as u64, i as i64 as u64, j as i64 as u64]);
            let mut a = p(f.lo.x + i as f64 * dx, f.lo.y + j as f64 * dy);
            match pattern {
                ZonePattern::Voronoi => {
                    a = add(
                        a,
                        p(
                            (random(o.seed, k) - 0.5) * d * o.jitter * 0.9,
                            (random(o.seed, k ^ 1) - 0.5) * d * o.jitter * 0.9,
                        ),
                    );
                    seeds.push((k, a));
                }
                ZonePattern::Hexagonal => {
                    a.y += (i.rem_euclid(2) as f64) * dy * 0.5;
                    out.push((
                        k,
                        (0..6)
                            .map(|t| {
                                let angle = TAU * t as f64 / 6.;
                                add(a, p(d * angle.cos(), d * angle.sin()))
                            })
                            .collect(),
                    ));
                }
                ZonePattern::Rectangular | ZonePattern::Staggered => {
                    if pattern == ZonePattern::Staggered {
                        a.x += (j.rem_euclid(2) as f64) * dx * 0.5;
                    }
                    out.push((k, box_points(a, add(a, p(dx, dy)))));
                }
                ZonePattern::Triangular => {
                    a.x += (j.rem_euclid(2) as f64) * dx * 0.5;
                    let shift = if j.rem_euclid(2) == 0 {
                        dx * 0.5
                    } else {
                        -dx * 0.5
                    };
                    let b = add(a, p(dx, 0.));
                    let c = add(a, p(shift, dy));
                    let e = add(c, p(dx, 0.));
                    if shift > 0. {
                        out.push((key(&[k, 0]), vec![a, b, c]));
                        out.push((key(&[k, 1]), vec![b, e, c]));
                    } else {
                        out.push((key(&[k, 0]), vec![a, b, e]));
                        out.push((key(&[k, 1]), vec![a, e, c]));
                    }
                }
            }
        }
    }
    if pattern == ZonePattern::Voronoi {
        let b = box_points(f.lo.offset(-d * 3., -d * 3.), f.hi.offset(d * 3., d * 3.));
        for &(k, a) in &seeds {
            let mut v = b.clone();
            for &(other, s) in &seeds {
                if k == other {
                    continue;
                }
                v = half_plane(&v, sub(s, a), mul(add(s, a), 0.5));
                if v.len() < 3 {
                    break;
                }
            }
            if v.len() >= 3 {
                out.push((k, v));
            }
        }
    }
    Ok(out)
}
fn clean_ring(mut v: Vec<Point2>) -> Vec<Point2> {
    let mut i = 0;
    while v.len() > 2 && i < v.len() {
        let n = v.len();
        let a = v[(i + n - 1) % n];
        let b = v[i];
        let c = v[(i + 1) % n];
        if a.distance(b) < MIN_EDGE || geometry::closest_on_segment(b, a, c).distance(b) < EPS {
            v.remove(i);
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    if polygon_area(&v) < 0. {
        v.reverse();
    }
    if let Some((i, _)) = v
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)))
    {
        v.rotate_left(i);
    }
    v
}
pub fn generate_zones(
    boundary: &[Point2],
    pattern: ZonePattern,
    options: &PatternOptions,
) -> Result<Vec<ZonePiece>, String> {
    let f = Frame::new(boundary, options)?;
    let mask = polygon(&f.boundary);
    let mut out = vec![];
    let mut keys = BTreeSet::new();
    for (k, cell) in cells(&f, pattern, options)? {
        if cell.len() < 3 {
            continue;
        }
        let intersection = mask.intersection(&polygon(&cell));
        let mut parts = vec![];
        for part in intersection.0 {
            if !part.interiors().is_empty() {
                return Err("Ячейка с внутренним отверстием не поддерживается".into());
            }
            let v = clean_ring(
                part.exterior()
                    .0
                    .iter()
                    .take(part.exterior().0.len().saturating_sub(1))
                    .map(|q| p(q.x, q.y))
                    .collect(),
            );
            if polygon_area(&v).abs() < MIN_EDGE * MIN_EDGE {
                continue;
            }
            Shape::Polygon {
                vertices: v.clone(),
            }
            .validate()
            .map_err(|e| format!("Вырожденная часть узора: {e}"))?;
            parts.push(v);
        }
        parts.sort_by(|a, b| a[0].x.total_cmp(&b[0].x).then(a[0].y.total_cmp(&b[0].y)));
        for (i, v) in parts.into_iter().enumerate() {
            let id = key(&[k, i as u64]);
            if !keys.insert(id) {
                return Err("Коллизия ключей ячеек".into());
            }
            out.push(ZonePiece {
                key: id,
                vertices: v.into_iter().map(|v| f.world(v)).collect(),
            });
            if out.len() > MAX_PIECES {
                return Err("Слишком много частей узора".into());
            }
        }
    }
    out.sort_by_key(|v| v.key);
    Ok(out)
}
// Clip a segment at every contour intersection, including collinear overlaps.
// Midpoint classification yields multiple disconnected parts for concave sites.
fn inside(point: Point2, v: &[Point2]) -> bool {
    let mut yes = false;
    for (&a, &b) in v.iter().zip(v.iter().cycle().skip(1)) {
        if geometry::closest_on_segment(point, a, b).distance(point) < EPS {
            return true;
        }
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            yes = !yes;
        }
    }
    yes
}
fn clip(a: Point2, b: Point2, v: &[Point2]) -> Vec<(Point2, Point2)> {
    let d = sub(b, a);
    let norm = dot(d, d);
    if norm < MIN_EDGE * MIN_EDGE {
        return vec![];
    }
    let mut ts = vec![0., 1.];
    for (&c, &e) in v.iter().zip(v.iter().cycle().skip(1)) {
        let s = sub(e, c);
        let ca = sub(c, a);
        let den = cross(d, s);
        if den.abs() > EPS {
            let t = cross(ca, s) / den;
            let u = cross(ca, d) / den;
            if t > 0. && t < 1. && (-EPS..=1. + EPS).contains(&u) {
                ts.push(t);
            }
        } else if cross(ca, d).abs() < EPS {
            for t in [dot(ca, d) / norm, dot(sub(e, a), d) / norm] {
                if t > 0. && t < 1. {
                    ts.push(t);
                }
            }
        }
    }
    ts.sort_by(f64::total_cmp);
    ts.dedup_by(|a, b| (*a - *b).abs() < EPS);
    ts.windows(2)
        .filter_map(|t| {
            let x = lerp(a, b, t[0]);
            let y = lerp(a, b, t[1]);
            (x.distance(y) >= MIN_EDGE && inside(lerp(x, y, 0.5), v)).then_some((x, y))
        })
        .collect()
}
type Quant = (i64, i64);
fn quant(v: Point2) -> Quant {
    (
        (v.x * 100_000.).round() as i64,
        (v.y * 100_000.).round() as i64,
    )
}
type Segment = (Point2, Point2);
fn marching(f: &Frame, pattern: PathPattern, o: &PatternOptions) -> Vec<Segment> {
    let n = o.resolution as usize;
    let span = sub(f.hi, f.lo);
    let phase = random(o.seed, 73) * TAU;
    let field = |x: f64, y: f64| match pattern {
        PathPattern::Chladni => {
            (PI * o.mode_x as f64 * x).cos() * (PI * o.mode_y as f64 * y).cos()
                - (PI * o.mode_y as f64 * x).cos() * (PI * o.mode_x as f64 * y).cos()
        }
        PathPattern::Wave => (TAU * span.x * x / o.spacing_m
            + 0.65 * (TAU * o.mode_y as f64 * y + phase).sin())
        .sin(),
        _ => {
            // Smooth seeded multi-frequency Fourier noise; not random per pixel.
            let nx = span.x / o.spacing_m;
            let ny = span.y / o.spacing_m;
            (TAU * (x * nx * 0.45 + y * ny * 0.17) + phase).sin()
                + 0.6 * (TAU * (x * nx * 0.19 - y * ny * 0.53) + random(o.seed, 19) * TAU).sin()
                + 0.28 * (TAU * (x * nx * 0.79 + y * ny * 0.71) + random(o.seed, 21) * TAU).cos()
        }
    };
    let pos = |x: usize, y: usize| {
        p(
            f.lo.x + span.x * x as f64 / n as f64,
            f.lo.y + span.y * y as f64 / n as f64,
        )
    };
    let val = |x: usize, y: usize| field(x as f64 / n as f64, y as f64 / n as f64);
    let mut result = vec![];
    for j in 0..n {
        for i in 0..n {
            let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let values = corners.map(|(x, y)| val(x, y));
            let mut edges = vec![];
            for k in 0..4 {
                let l = (k + 1) % 4;
                if (values[k] >= 0.) != (values[l] >= 0.) {
                    let (x, y) = corners[k];
                    let (u, v) = corners[l];
                    edges.push(lerp(
                        pos(x, y),
                        pos(u, v),
                        values[k] / (values[k] - values[l]),
                    ));
                }
            }
            if edges.len() == 2 {
                result.push((edges[0], edges[1]));
            } else if edges.len() == 4 {
                let center = field((i as f64 + 0.5) / n as f64, (j as f64 + 0.5) / n as f64);
                if (center >= 0.) == (values[0] >= 0.) {
                    result.extend([(edges[0], edges[1]), (edges[2], edges[3])]);
                } else {
                    result.extend([(edges[0], edges[3]), (edges[1], edges[2])]);
                }
            }
        }
    }
    result
}
fn raw_segments(
    f: &Frame,
    pattern: PathPattern,
    o: &PatternOptions,
) -> Result<Vec<Segment>, String> {
    let mut out = vec![];
    match pattern {
        PathPattern::Voronoi | PathPattern::Hexagonal | PathPattern::Triangular => {
            let z = match pattern {
                PathPattern::Voronoi => ZonePattern::Voronoi,
                PathPattern::Hexagonal => ZonePattern::Hexagonal,
                _ => ZonePattern::Triangular,
            };
            for (_, v) in cells(f, z, o)? {
                out.extend(v.iter().copied().zip(v.iter().copied().cycle().skip(1)));
            }
        }
        PathPattern::Chladni | PathPattern::Noise | PathPattern::Wave => {
            if pattern == PathPattern::Chladni && o.mode_x == o.mode_y {
                return Err("Для узора Хладни нужны разные моды".into());
            }
            if pattern != PathPattern::Chladni
                && f.radius() / o.spacing_m > o.resolution as f64 / 8.
            {
                return Err("Увеличьте разрешение или шаг контурного узора".into());
            }
            if pattern == PathPattern::Chladni && o.resolution < 4 * o.mode_x.max(o.mode_y) {
                return Err("Разрешение должно быть не меньше четырёхкратной моды Хладни".into());
            }
            out = marching(f, pattern, o);
        }
        PathPattern::Radial => {
            let c = f.center();
            let r = f.radius() * 1.01;
            if o.mode_x < 3 {
                return Err("Радиальный узор требует не менее трёх лучей".into());
            }
            let count = o.mode_x;
            for i in 0..count {
                let t = TAU * i as f64 / count as f64;
                out.push((c, add(c, p(r * t.cos(), r * t.sin()))));
            }
        }
        PathPattern::Concentric => {
            let c = f.center();
            let r = f.radius();
            let count = (r / o.spacing_m).floor();
            if count > 128. {
                return Err("Слишком много концентрических контуров".into());
            }
            for i in 1..=count as u32 {
                let r = i as f64 * o.spacing_m;
                let ring: Vec<_> = (0..o.resolution)
                    .map(|j| {
                        let t = TAU * j as f64 / o.resolution as f64;
                        add(c, p(r * t.cos(), r * t.sin()))
                    })
                    .collect();
                out.extend(
                    ring.iter()
                        .copied()
                        .zip(ring.iter().copied().cycle().skip(1)),
                );
            }
        }
        PathPattern::Branching => {
            let span = sub(f.hi, f.lo);
            let start = p(f.center().x, f.lo.y - span.y * 0.02);
            if o.mode_x > 8 {
                return Err("Глубина ветвления должна быть не больше 8".into());
            }
            let depth = o.mode_x;
            let length = o.spacing_m.min(f.radius() * 0.7);
            let mut stack = vec![(1u64, start, PI * 0.5, length, 0)];
            while let Some((id, a, angle, len, d)) = stack.pop() {
                let b = add(a, p(angle.cos() * len, angle.sin() * len));
                out.push((a, b));
                if d < depth && len > MIN_EDGE * 10. {
                    for (index, sign) in [(0, -1.), (1, 1.)] {
                        let k = key(&[id, index]);
                        let turn = sign * (0.45 + random(o.seed, k) * 0.5 * o.jitter);
                        stack.push((
                            k,
                            b,
                            angle + turn,
                            len * (0.72 + 0.1 * random(o.seed, k ^ 1)),
                            d + 1,
                        ));
                    }
                }
            }
        }
    }
    if out.len() > MAX_PIECES * 2 {
        return Err("Слишком много отрезков узора".into());
    }
    Ok(out)
}
// Unique undirected graph. At junctions stop; degree-two chains become single
// polylines, including closed rings. Stable traversal follows quantized keys.
pub fn generate_paths(
    boundary: &[Point2],
    pattern: PathPattern,
    options: &PatternOptions,
) -> Result<Vec<PathPiece>, String> {
    let f = Frame::new(boundary, options)?;
    generate_paths_in_frame(&f, pattern, options, &[&f.boundary], None)
}

/// Generates the original pattern in its original coordinate frame, clipping
/// axes into a conservative inset. The rounded offset is an approximation;
/// every output segment is subsequently checked against the original boundary
/// analytically, so an unsafe result is never accepted. The caller chooses a
/// setback that also accounts for its particular path joins and end caps.
pub fn generate_paths_inset(
    boundary: &[Point2],
    pattern: PathPattern,
    options: &PatternOptions,
    setback_m: f64,
) -> Result<Vec<PathPiece>, String> {
    if !setback_m.is_finite() || setback_m < 0. {
        return Err("Недопустимый отступ осей дорожек".into());
    }
    if setback_m == 0. {
        return generate_paths(boundary, pattern, options);
    }
    let f = Frame::new(boundary, options)?;
    if setback_m >= (f.hi.x - f.lo.x).min(f.hi.y - f.lo.y) * 0.5 {
        return Err("Отступ не оставляет места для осей дорожек".into());
    }
    // A round inset is represented by chords. Slightly enlarge the inset
    // to account for the default 0.2-rad join step and numeric roundoff.
    let margin = setback_m * 1.01 + MIN_EDGE;
    let eroded = polygon(&f.boundary).buffer(-margin);
    let mut masks = Vec::new();
    for part in eroded.0 {
        if !part.interiors().is_empty() {
            return Err("Отступ с внутренними отверстиями пока не поддерживается".into());
        }
        let ring = &part.exterior().0;
        let points: Vec<_> = ring
            .iter()
            .take(ring.len().saturating_sub(1))
            .map(|q| p(q.x, q.y))
            .collect();
        if points.len() >= 3 && polygon_area(&points).abs() >= MIN_EDGE * MIN_EDGE {
            masks.push(points);
        }
    }
    if masks.is_empty() {
        return Err("Отступ не оставляет места для осей дорожек".into());
    }
    if masks.iter().map(Vec::len).sum::<usize>() > 4096 {
        return Err("Слишком сложная граница после отступа".into());
    }
    masks.sort_by(|a, b| {
        let min = |v: &[Point2]| {
            v.iter()
                .copied()
                .min_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)))
                .unwrap_or_default()
        };
        let (a, b) = (min(a), min(b));
        a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
    });
    let refs: Vec<_> = masks.iter().map(Vec::as_slice).collect();
    let paths = generate_paths_in_frame(&f, pattern, options, &refs, Some(setback_m))?;
    if paths.is_empty() {
        return Err("Внутри отступа нет линий узора: измените шаг или отступ".into());
    }
    Ok(paths)
}
fn segment_distance(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    let u = sub(b, a);
    let v = sub(d, c);
    let den = cross(u, v);
    if den.abs() > EPS {
        let q = sub(c, a);
        let t = cross(q, v) / den;
        let s = cross(q, u) / den;
        if (0. ..=1.).contains(&t) && (0. ..=1.).contains(&s) {
            return 0.;
        }
    }
    geometry::closest_on_segment(a, c, d)
        .distance(a)
        .min(geometry::closest_on_segment(b, c, d).distance(b))
        .min(geometry::closest_on_segment(c, a, b).distance(c))
        .min(geometry::closest_on_segment(d, a, b).distance(d))
}
fn local_point(f: &Frame, point: Point2) -> Point2 {
    let d = sub(point, f.origin);
    p(d.x * f.cos + d.y * f.sin, -d.x * f.sin + d.y * f.cos)
}
fn generate_paths_in_frame(
    f: &Frame,
    pattern: PathPattern,
    options: &PatternOptions,
    masks: &[&[Point2]],
    setback: Option<f64>,
) -> Result<Vec<PathPiece>, String> {
    let mut edges: BTreeSet<(Quant, Quant)> = BTreeSet::new();
    let mut points: BTreeMap<Quant, Point2> = BTreeMap::new();
    let mut adj: BTreeMap<Quant, BTreeSet<Quant>> = BTreeMap::new();
    let raw = raw_segments(f, pattern, options)?;
    if setback.is_some()
        && raw
            .len()
            .saturating_mul(masks.iter().map(|v| v.len()).sum::<usize>() + f.boundary.len())
            > 32_000_000
    {
        return Err("Слишком сложный узор для отступа: увеличьте шаг или упростите границу".into());
    }
    for (a, b) in raw {
        for (a, b) in masks.iter().flat_map(|mask| clip(a, b, mask)) {
            let (u, v) = (quant(a), quant(b));
            if u == v {
                continue;
            }
            let edge = if u < v { (u, v) } else { (v, u) };
            if edges.insert(edge) {
                points.entry(u).or_insert(a);
                points.entry(v).or_insert(b);
                adj.entry(u).or_default().insert(v);
                adj.entry(v).or_default().insert(u);
            }
        }
    }
    if edges.len() > MAX_PIECES {
        return Err("Слишком много рёбер узора".into());
    }
    let original = edges.len();
    let mut starts: Vec<_> = adj
        .iter()
        .filter_map(|(id, n)| (n.len() != 2).then_some(*id))
        .collect();
    starts.extend(adj.keys().copied());
    let mut out = vec![];
    let mut keys = BTreeSet::new();
    let mut visited = 0;
    for start in starts {
        for &next in &adj[&start] {
            let edge = if start < next {
                (start, next)
            } else {
                (next, start)
            };
            if !edges.remove(&edge) {
                continue;
            }
            let mut chain = vec![start, next];
            visited += 1;
            let (mut a, mut b) = (start, next);
            while b != start && adj[&b].len() == 2 {
                let c = *adj[&b].iter().find(|&&c| c != a).expect("degree two");
                let edge = if b < c { (b, c) } else { (c, b) };
                if !edges.remove(&edge) {
                    break;
                }
                chain.push(c);
                visited += 1;
                a = b;
                b = c;
            }
            // Full ordered chain geometry is part of identity, not result order.
            let id = chain.iter().fold(key(&[pattern as u64]), |h, (x, y)| {
                key(&[h, *x as u64, *y as u64])
            });
            if !keys.insert(id) {
                return Err("Коллизия ключей путей".into());
            }
            let v: Vec<_> = chain.into_iter().map(|q| f.world(points[&q])).collect();
            Shape::Polyline {
                vertices: v.clone(),
            }
            .validate()
            .map_err(|e| format!("Вырожденная линия узора: {e}"))?;
            if let Some(min) = setback {
                for pair in v.windows(2) {
                    // Rebase the actual world-space values returned to callers.
                    let (a, b) = (local_point(f, pair[0]), local_point(f, pair[1]));
                    if !inside(lerp(a, b, 0.5), &f.boundary)
                        || f.boundary
                            .iter()
                            .zip(f.boundary.iter().cycle().skip(1))
                            .any(|(&c, &d)| segment_distance(a, b, c, d) < min)
                    {
                        return Err("Не удалось подтвердить безопасный отступ осей дорожек".into());
                    }
                }
            }
            out.push(PathPiece { key: id, points: v });
        }
    }
    if visited != original {
        return Err("Не все рёбра узора прослежены".into());
    }
    out.sort_by_key(|v| v.key);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn square() -> Vec<Point2> {
        box_points(p(500000., 6000000.), p(500030., 6000030.))
    }
    fn concave() -> Vec<Point2> {
        vec![
            p(0., 0.),
            p(30., 0.),
            p(30., 30.),
            p(20., 30.),
            p(20., 10.),
            p(10., 10.),
            p(10., 30.),
            p(0., 30.),
        ]
    }
    #[test]
    fn zone_partitions_are_deterministic_and_conserve_area() {
        for boundary in [square(), concave()] {
            for pattern in [
                ZonePattern::Voronoi,
                ZonePattern::Hexagonal,
                ZonePattern::Rectangular,
                ZonePattern::Staggered,
                ZonePattern::Triangular,
            ] {
                let options = PatternOptions {
                    angle_deg: 17.0,
                    ..Default::default()
                };
                let a = generate_zones(&boundary, pattern, &options).unwrap();
                assert_eq!(a, generate_zones(&boundary, pattern, &options).unwrap());
                assert!(a.len() > 8);
                let total = a
                    .iter()
                    .map(|z| polygon_area(&z.vertices).abs())
                    .sum::<f64>();
                assert!(
                    (total - polygon_area(&boundary).abs()).abs() < 0.03,
                    "{pattern:?}: {total}"
                );
                let f = Frame::new(&boundary, &options).unwrap();
                for z in &a {
                    for &v in &z.vertices {
                        let d = sub(v, f.origin);
                        let local = p(d.x * f.cos + d.y * f.sin, -d.x * f.sin + d.y * f.cos);
                        // geo overlay integer-grid roundoff may be a few microns.
                        assert!(
                            inside(local, &f.boundary)
                                || f.boundary
                                    .iter()
                                    .zip(f.boundary.iter().cycle().skip(1))
                                    .any(|(&a, &b)| geometry::closest_on_segment(local, a, b)
                                        .distance(local)
                                        < 0.0001)
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn concave_mask_can_split_one_cell() {
        let mut boundary = concave();
        for pt in &mut boundary {
            if pt.y == 30. {
                pt.y = 60.;
            }
        }
        let options = PatternOptions {
            spacing_m: 35.,
            ..Default::default()
        };
        let parts = generate_zones(&boundary, ZonePattern::Rectangular, &options).unwrap();
        // One bottom U and two disconnected islands from the same top cell.
        assert_eq!(parts.len(), 3);
        assert!(
            (parts
                .iter()
                .map(|z| polygon_area(&z.vertices).abs())
                .sum::<f64>()
                - 1300.)
                .abs()
                < 0.001
        );
    }
    #[test]
    fn all_path_algorithms_clip_and_deduplicate_segments() {
        let boundary = concave();
        let options = PatternOptions::default();
        for pattern in [
            PathPattern::Voronoi,
            PathPattern::Hexagonal,
            PathPattern::Triangular,
            PathPattern::Chladni,
            PathPattern::Noise,
            PathPattern::Wave,
            PathPattern::Radial,
            PathPattern::Concentric,
            PathPattern::Branching,
        ] {
            let a = generate_paths(&boundary, pattern, &options).unwrap();
            assert!(!a.is_empty(), "{pattern:?}");
            assert_eq!(a, generate_paths(&boundary, pattern, &options).unwrap());
            let mut unique = BTreeSet::new();
            for path in a {
                for pair in path.points.windows(2) {
                    let a = pair[0];
                    let b = pair[1];
                    assert!(
                        inside(lerp(a, b, 0.5), &boundary),
                        "{pattern:?} {a:?} {b:?}"
                    );
                    let (a, b) = (quant(a), quant(b));
                    assert!(
                        unique.insert(if a < b { (a, b) } else { (b, a) }),
                        "{pattern:?}"
                    );
                }
            }
        }
    }
    #[test]
    fn inset_paths_preserve_frame_and_validate_exact_distance() {
        let boundary = square();
        let options = PatternOptions {
            mode_x: 4,
            ..Default::default()
        };
        let base = generate_paths(&boundary, PathPattern::Radial, &options).unwrap();
        assert_eq!(
            base,
            generate_paths_inset(&boundary, PathPattern::Radial, &options, 0.).unwrap()
        );
        let inset = generate_paths_inset(&boundary, PathPattern::Radial, &options, 2.).unwrap();
        assert_eq!(inset.len(), 4);
        for path in inset {
            for point in &path.points {
                assert!((point.x - 500015.).abs() < 1e-6 || (point.y - 6000015.).abs() < 1e-6);
                assert!(
                    point.x >= 500002.
                        && point.x <= 500028.
                        && point.y >= 6000002.
                        && point.y <= 6000028.
                );
            }
        }
        assert!(generate_paths_inset(&boundary, PathPattern::Radial, &options, 15.).is_err());
        assert!(generate_paths_inset(&boundary, PathPattern::Radial, &options, f64::NAN).is_err());
    }
    #[test]
    fn inset_separates_narrow_neck_without_crossing_fragments() {
        let boundary = vec![
            p(0., 0.),
            p(10., 0.),
            p(10., 4.),
            p(20., 4.),
            p(20., 0.),
            p(30., 0.),
            p(30., 10.),
            p(20., 10.),
            p(20., 6.),
            p(10., 6.),
            p(10., 10.),
            p(0., 10.),
        ];
        let options = PatternOptions {
            mode_x: 4,
            ..Default::default()
        };
        let paths = generate_paths_inset(&boundary, PathPattern::Radial, &options, 1.5).unwrap();
        assert_eq!(paths.len(), 2);
        for path in &paths {
            assert!(path.points.iter().all(|v| v.x < 10.) || path.points.iter().all(|v| v.x > 20.));
            for pair in path.points.windows(2) {
                for (&c, &d) in boundary.iter().zip(boundary.iter().cycle().skip(1)) {
                    assert!(segment_distance(pair[0], pair[1], c, d) >= 1.5);
                }
            }
        }
        assert_eq!(
            paths,
            generate_paths_inset(&boundary, PathPattern::Radial, &options, 1.5).unwrap()
        );
    }
    #[test]
    fn invalid_limits_and_chladni_modes_fail() {
        let mut o = PatternOptions {
            spacing_m: 0.1,
            ..Default::default()
        };
        assert!(generate_zones(&square(), ZonePattern::Voronoi, &o).is_err());
        o.spacing_m = f64::NAN;
        assert!(o.validate().is_err());
        o = PatternOptions {
            mode_x: 3,
            mode_y: 3,
            ..Default::default()
        };
        assert!(generate_paths(&square(), PathPattern::Chladni, &o).is_err());
        o.mode_x = 2;
        assert!(generate_paths(&square(), PathPattern::Radial, &o).is_err());
        o.mode_x = 9;
        assert!(generate_paths(&square(), PathPattern::Branching, &o).is_err());
        o.mode_x = 3;
        o.mode_y = 7;
        assert!(
            !generate_paths(&square(), PathPattern::Chladni, &o)
                .unwrap()
                .is_empty()
        );
    }
}
