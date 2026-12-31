//! Bounded, deterministic concept-only visual strokes. No construction quantities or material
//! specifications are inferred; the outline remains the exact original project geometry.
use bevy::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pattern {
    Plain,
    Meadow,
    Hatch,
    Mosaic,
}
impl Pattern {
    pub const ALL: [Self; 4] = [Self::Plain, Self::Meadow, Self::Hatch, Self::Mosaic];
    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Meadow => "Meadow",
            Self::Hatch => "Hatch",
            Self::Mosaic => "Mosaic",
        }
    }
    pub fn key(self) -> Option<String> {
        match self {
            Self::Plain => None,
            Self::Meadow => Some("sketch:meadow".into()),
            Self::Hatch => Some("sketch:hatch".into()),
            Self::Mosaic => Some("sketch:mosaic".into()),
        }
    }
    pub fn from_key(key: Option<&str>) -> Self {
        match key {
            Some("sketch:meadow") => Self::Meadow,
            Some("sketch:hatch") => Self::Hatch,
            Some("sketch:mosaic") => Self::Mosaic,
            _ => Self::Plain,
        }
    }
}

fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut result = false;
    for (&a, &b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y) {
            result = !result;
        }
    }
    result
}

/// Clips a segment against a simple concave polygon. Intersections split it into disjoint
/// runs; midpoint classification excludes the outside even on a deeply concave footprint.
fn clip(a: Vec2, b: Vec2, poly: &[Vec2]) -> Vec<(Vec2, Vec2)> {
    let d = b - a;
    if d.length_squared() < 1e-4 {
        return vec![];
    }
    let mut ts = vec![0., 1.];
    for (&p, &q) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let e = q - p;
        let det = d.perp_dot(e);
        if det.abs() < 1e-5 {
            continue;
        }
        let ap = p - a;
        let t = ap.perp_dot(e) / det;
        let u = ap.perp_dot(d) / det;
        if (0. ..=1.).contains(&t) && (0. ..=1.).contains(&u) {
            ts.push(t);
        }
    }
    ts.sort_by(f32::total_cmp);
    ts.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    ts.windows(2)
        .filter_map(|t| {
            ((t[1] - t[0]) * d.length() >= 0.8 && inside(a + d * ((t[0] + t[1]) * 0.5), poly))
                .then_some((a + d * t[0], a + d * t[1]))
        })
        .collect()
}

fn noise(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e3779b9) ^ (y as u32).wrapping_mul(0x85ebca6b);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb352d);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.
}

/// Pixel-space visual strokes clipped to the footprint. Grid is anchored to the site origin
/// or drag-preview offset. The lower spacing bound and hard cap protect interactive zoom.
pub(super) fn strokes(
    pattern: Pattern,
    polygon: &[Vec2],
    canvas: Vec2,
    anchor: Vec2,
    zoom: f32,
) -> Vec<(Vec2, Vec2)> {
    if pattern == Pattern::Plain
        || polygon.len() < 3
        || !canvas.is_finite()
        || !anchor.is_finite()
        || !zoom.is_finite()
    {
        return vec![];
    }
    let (lo, hi) = polygon.iter().fold(
        (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
        |(lo, hi), &p| (lo.min(p), hi.max(p)),
    );
    let lo = lo.max(Vec2::ZERO);
    let hi = hi.min(canvas);
    if lo.x >= hi.x || lo.y >= hi.y {
        return vec![];
    }
    let spacing = (zoom * 0.9)
        .clamp(16., 60.)
        .max(((hi.x - lo.x) * (hi.y - lo.y) / 250.).sqrt());
    let mut out = vec![];
    let mut add = |a, b| {
        if out.len() < 1200 {
            out.extend(clip(a, b, polygon).into_iter().take(1200 - out.len()));
        }
    };
    let start = ((lo - anchor) / spacing).floor().as_ivec2();
    let end = ((hi - anchor) / spacing).ceil().as_ivec2();
    match pattern {
        Pattern::Plain => {}
        Pattern::Meadow => {
            for i in 0..(end.x.saturating_sub(start.x).min(100) + 1) {
                for j in 0..(end.y.saturating_sub(start.y).min(100) + 1) {
                    let x = start.x.saturating_add(i);
                    let y = start.y.saturating_add(j);
                    let p = anchor
                        + Vec2::new(x as f32 + noise(x, y) * 0.45, y as f32 + noise(y, x) * 0.45)
                            * spacing;
                    let r = (spacing * 0.18).clamp(2., 7.);
                    add(p + Vec2::new(-r, -r), p + Vec2::new(0., r));
                    add(p + Vec2::new(0., r), p + Vec2::new(r, -r * 0.7));
                }
            }
        }
        Pattern::Hatch => {
            let start = ((lo.x + lo.y - anchor.x - anchor.y) / spacing).floor() as i32;
            let end = ((hi.x + hi.y - anchor.x - anchor.y) / spacing).ceil() as i32;
            for i in 0..=(end.saturating_sub(start)).min(200) {
                let c = (start.saturating_add(i) as f32) * spacing + anchor.x + anchor.y;
                add(Vec2::new(c - lo.y, lo.y), Vec2::new(c - hi.y, hi.y));
            }
        }
        Pattern::Mosaic => {
            for j in 0..=(end.y.saturating_sub(start.y)).min(100) {
                let y = start.y.saturating_add(j);
                let py = anchor.y + y as f32 * spacing;
                add(Vec2::new(lo.x, py), Vec2::new(hi.x, py));
                for i in 0..=(end.x.saturating_sub(start.x)).min(100) {
                    let x = start.x.saturating_add(i);
                    let px = anchor.x + (x as f32 + if y % 2 == 0 { 0. } else { 0.5 }) * spacing;
                    add(Vec2::new(px, py), Vec2::new(px, py + spacing));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patterns_clip_concave_footprints_and_repeat() {
        let poly = vec![
            Vec2::new(2., 2.),
            Vec2::new(230., 2.),
            Vec2::new(230., 230.),
            Vec2::new(150., 230.),
            Vec2::new(150., 80.),
            Vec2::new(70., 80.),
            Vec2::new(70., 230.),
            Vec2::new(2., 230.),
        ];
        for p in [Pattern::Meadow, Pattern::Hatch, Pattern::Mosaic] {
            let runs = strokes(p, &poly, Vec2::splat(240.), Vec2::ZERO, 20.);
            assert!(!runs.is_empty());
            assert!(runs.len() <= 1200);
            assert_eq!(runs, strokes(p, &poly, Vec2::splat(240.), Vec2::ZERO, 20.));
            assert!(runs.into_iter().all(|(a, b)| inside((a + b) * 0.5, &poly)));
            assert_eq!(Pattern::from_key(p.key().as_deref()), p);
        }
        assert!(strokes(Pattern::Plain, &poly, Vec2::splat(240.), Vec2::ZERO, 20.).is_empty());
    }
}
