//! Explicit world XY metres to local Bevy XYZ mapping (Y up, north = -Z).
use geometry::{Point2, Shape, TOLERANCE_M};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalFrame {
    pub origin: Point2,
}
impl LocalFrame {
    pub fn to_render(self, p: Point2, height: f64) -> Option<[f32; 3]> {
        if !self.origin.finite() || !p.finite() || !height.is_finite() {
            return None;
        }
        let local = [p.x - self.origin.x, height, self.origin.y - p.y];
        let gpu = local.map(|v| v as f32);
        if gpu
            .iter()
            .zip(local)
            .all(|(&f, d)| f.is_finite() && (f64::from(f) - d).abs() <= TOLERANCE_M * 0.5)
        {
            Some(gpu)
        } else {
            None
        }
    }
    pub fn from_render(self, p: [f32; 3]) -> Option<Point2> {
        if !self.origin.finite() || p.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let p = self.origin.offset(f64::from(p[0]), -f64::from(p[2]));
        p.finite().then_some(p)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SnapKind {
    Vertex,
    Edge,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub entity: u64,
    pub at: Point2,
    pub distance: f64,
    pub kind: SnapKind,
}

/// Nearest vertex has priority over an edge within the same pick aperture.
/// Stable tie-breaks avoid flickering with equal-distance candidates.
pub fn snap<'a>(
    shapes: impl IntoIterator<Item = (u64, &'a Shape)>,
    target: Point2,
    radius: f64,
) -> Option<Snap> {
    if !target.finite() || !radius.is_finite() || radius < 0.0 {
        return None;
    }
    let mut best: Option<Snap> = None;
    for (id, s) in shapes {
        let candidates = s
            .snap_points()
            .into_iter()
            .map(|p| (p, SnapKind::Vertex))
            .chain(s.closest_point(target).map(|p| (p, SnapKind::Edge)));
        for (at, kind) in candidates {
            let distance = target.distance(at);
            if !distance.is_finite() || distance > radius {
                continue;
            }
            let candidate = Snap {
                entity: id,
                at,
                distance,
                kind,
            };
            if best.is_none_or(|b| {
                kind.cmp(&b.kind)
                    .then(distance.total_cmp(&b.distance))
                    .then(id.cmp(&b.entity))
                    .is_lt()
            }) {
                best = Some(candidate);
            }
        }
    }
    best
}

pub fn contains_polygon(vertices: &[Point2], p: Point2) -> bool {
    if vertices.len() < 3 || !p.finite() {
        return false;
    }
    let mut inside = false;
    let mut a = vertices[vertices.len() - 1];
    for &b in vertices {
        if (a.y > p.y) != (b.y > p.y) && p.x - a.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) {
            inside = !inside;
        }
        a = b;
    }
    inside
}

pub fn pick<'a>(
    shapes: impl IntoIterator<Item = (u64, &'a Shape)>,
    target: Point2,
    radius: f64,
) -> Option<u64> {
    if !target.finite() || !radius.is_finite() || radius < 0.0 {
        return None;
    }
    let mut best: Option<(f64, u64)> = None;
    for (id, shape) in shapes {
        let distance = shape
            .closest_point(target)
            .map(|p| p.distance(target))
            .unwrap_or(f64::INFINITY);
        let interior =
            matches!(shape,Shape::Polygon{vertices} if contains_polygon(vertices,target));
        // Boundaries are preferred to polygon interiors. Higher IDs win interior ties.
        let score = if distance <= radius {
            distance
        } else if interior {
            radius + 1.0
        } else {
            continue;
        };
        if best.is_none_or(|b| score.total_cmp(&b.0).then(b.1.cmp(&id)).is_lt()) {
            best = Some((score, id));
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_precision() {
        let f = LocalFrame {
            origin: Point2::new(6_000_000.0, 5_000_000.0),
        };
        let p = f.origin.offset(50.001, 99.999);
        let q = f.from_render(f.to_render(p, 0.0).unwrap()).unwrap();
        assert!(p.distance(q) < TOLERANCE_M);
        assert!(
            f.to_render(f.origin.offset(80_000_000.1, 0.0), 0.0)
                .is_none()
        );
    }
    #[test]
    fn stable_selection() {
        let s = Shape::Polyline {
            vertices: vec![Point2::new(0.0, 0.0), Point2::new(10.0, 0.0)],
        };
        let a = snap([(7, &s), (2, &s)], Point2::new(0.1, 0.1), 1.0).unwrap();
        assert_eq!(a.entity, 2);
        assert_eq!(a.kind, SnapKind::Vertex);
        assert_eq!(pick([(7, &s)], Point2::new(5.0, 0.1), 0.5), Some(7));
        assert_eq!(pick([(7, &s)], Point2::new(5.0, 5.0), 0.5), None);
    }
}
