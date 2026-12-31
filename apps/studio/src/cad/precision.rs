//! Renderer-independent coordinate and screen-aperture helpers for the CAD workspace.
use geometry::{Point2, Shape};

pub(super) const APERTURE: f64 = 10.0;

fn length(token: &str) -> Result<f64, String> {
    let t = token.trim().to_lowercase().replace(',', ".");
    let (number, factor) = if let Some(v) = t.strip_suffix("mm").or_else(|| t.strip_suffix("мм"))
    {
        (v, 0.001)
    } else if let Some(v) = t.strip_suffix('m').or_else(|| t.strip_suffix('м')) {
        (v, 1.0)
    } else {
        (t.as_str(), 1.0)
    };
    number
        .trim()
        .parse::<f64>()
        .ok()
        .map(|n| n * factor)
        .filter(|n| n.is_finite())
        .ok_or_else(|| "Недопустимая длина (метры или миллиметры)".into())
}

/// Absolute X;Y in world metres, @dx;dy relative to the last point, or @length<degrees.
/// The semicolon avoids ambiguity with decimal commas; whitespace separates a simple pair too.
pub(crate) fn coordinate(input: &str, base: Point2) -> Result<Point2, String> {
    let trimmed = input.trim();
    let relative = trimmed.starts_with('@');
    let s = trimmed.strip_prefix('@').unwrap_or(trimmed);
    let out = if let Some((distance, angle)) = s.split_once('<') {
        if !relative {
            return Err("Полярный ввод начинается с @ (например, @3.2м<90)".into());
        }
        let d = length(distance)?;
        let deg = angle
            .trim()
            .trim_end_matches('°')
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or("Недопустимый угол")?;
        if d < 0.0 {
            return Err("Полярная длина не может быть отрицательной".into());
        }
        let (sin, cos) = deg.rem_euclid(360.0).to_radians().sin_cos();
        base.offset(d * cos, d * sin)
    } else {
        let tokens: Vec<_> = if s.contains(';') {
            s.split(';').collect()
        } else {
            s.split_whitespace().collect()
        };
        let [x, y] = tokens.as_slice() else {
            return Err("Введите X;Y или @dx;dy, например @2500мм;0".into());
        };
        let (x, y) = (length(x)?, length(y)?);
        if relative {
            base.offset(x, y)
        } else {
            Point2::new(x, y)
        }
    };
    out.finite()
        .then_some(out)
        .ok_or_else(|| "Координата должна быть конечной".into())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Kind {
    Close,
    Vertex,
    Midpoint,
    Center,
    Edge,
    Grid,
}
impl Kind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Close => "ЗАМЫКАНИЕ",
            Self::Vertex => "КОНЕЦ",
            Self::Midpoint => "СЕРЕДИНА",
            Self::Center => "ЦЕНТР",
            Self::Edge => "КРАЙ",
            Self::Grid => "СЕТКА",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Candidate {
    pub entity: Option<u64>,
    pub at: Point2,
    pub kind: Kind,
    pub pixels: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SnapSettings {
    pub vertices: bool,
    pub midpoints: bool,
    pub edges: bool,
    pub grid: bool,
}
impl Default for SnapSettings {
    fn default() -> Self {
        Self {
            vertices: true,
            midpoints: true,
            edges: true,
            grid: false,
        }
    }
}

pub(super) fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub(super) fn candidate(
    at: Point2,
    entity: Option<u64>,
    kind: Kind,
    cursor: [f64; 2],
    project: &impl Fn(Point2) -> Option<[f64; 2]>,
) -> Option<Candidate> {
    let pixels = distance(project(at)?, cursor);
    (pixels.is_finite() && pixels <= APERTURE).then_some(Candidate {
        entity,
        at,
        kind,
        pixels,
    })
}

fn segments(shape: &Shape) -> Vec<(Point2, Point2)> {
    match shape {
        Shape::Polyline { vertices } | Shape::Polygon { vertices } => {
            let mut out = vertices
                .windows(2)
                .map(|p| (p[0], p[1]))
                .collect::<Vec<_>>();
            if matches!(shape, Shape::Polygon { .. })
                && let (Some(a), Some(b)) = (vertices.last(), vertices.first())
            {
                out.push((*a, *b));
            }
            out
        }
        _ => vec![],
    }
}

/// Candidate coordinates are always f64 geometry; the projector is only for the aperture/ranking.
/// End/mid/center have priority, then nearest edge, grid optional. Stable ID/order ties.
#[allow(clippy::too_many_arguments)]
pub(super) fn snap<'a>(
    shapes: impl IntoIterator<Item = (u64, &'a Shape)>,
    target: Point2,
    cursor: [f64; 2],
    origin: Point2,
    settings: SnapSettings,
    exclude: Option<u64>,
    close: Option<Point2>,
    project: impl Fn(Point2) -> Option<[f64; 2]>,
) -> Option<Candidate> {
    let mut best = None;
    let mut consider = |at, entity, kind| {
        if let Some(c) = candidate(at, entity, kind, cursor, &project)
            && best.is_none_or(|b: Candidate| {
                c.kind
                    .cmp(&b.kind)
                    .then(c.pixels.total_cmp(&b.pixels))
                    .then(c.entity.cmp(&b.entity))
                    .is_lt()
            })
        {
            best = Some(c);
        }
    };
    if let Some(p) = close {
        consider(p, None, Kind::Close);
    }
    for (id, shape) in shapes {
        if Some(id) == exclude {
            continue;
        }
        if settings.vertices {
            match shape {
                Shape::Arc { center, .. } => {
                    let points = shape.snap_points();
                    for p in points.into_iter().take(2) {
                        consider(p, Some(id), Kind::Vertex);
                    }
                    consider(*center, Some(id), Kind::Center);
                }
                _ => {
                    for p in shape.snap_points() {
                        consider(p, Some(id), Kind::Vertex);
                    }
                }
            }
        }
        if settings.midpoints {
            if let Shape::Arc {
                center,
                radius,
                start,
                sweep,
            } = shape
            {
                let a = start + sweep / 2.;
                consider(
                    center.offset(radius * a.cos(), radius * a.sin()),
                    Some(id),
                    Kind::Midpoint,
                );
            }
            for (a, b) in segments(shape) {
                consider(
                    a.offset((b.x - a.x) / 2., (b.y - a.y) / 2.),
                    Some(id),
                    Kind::Midpoint,
                );
            }
        }
        if settings.edges {
            // Every line segment is considered separately; arc projection is analytical in world space.
            let segs = segments(shape);
            if segs.is_empty() {
                if let Some(p) = shape.closest_point(target) {
                    consider(p, Some(id), Kind::Edge);
                }
            } else {
                for (a, b) in segs {
                    consider(
                        geometry::closest_on_segment(target, a, b),
                        Some(id),
                        Kind::Edge,
                    );
                }
            }
        }
    }
    if settings.grid {
        consider(
            origin.offset((target.x - origin.x).round(), (target.y - origin.y).round()),
            None,
            Kind::Grid,
        );
    }
    best
}

/// Select geometry based on an un-snapped pointer. Boundaries outrank filled polygon interiors.
pub(super) fn pick<'a>(
    shapes: impl IntoIterator<Item = (u64, &'a Shape)>,
    target: Point2,
    cursor: [f64; 2],
    project: impl Fn(Point2) -> Option<[f64; 2]>,
) -> Option<u64> {
    let mut best = None;
    for (id, shape) in shapes {
        let segs = segments(shape);
        let boundary = if segs.is_empty() {
            shape
                .closest_point(target)
                .and_then(&project)
                .map(|q| distance(q, cursor))
                .unwrap_or(f64::INFINITY)
        } else {
            segs.into_iter()
                .filter_map(|(a, b)| project(geometry::closest_on_segment(target, a, b)))
                .map(|q| distance(q, cursor))
                .min_by(f64::total_cmp)
                .unwrap_or(f64::INFINITY)
        };
        let inside =
            matches!(shape,Shape::Polygon{vertices} if spatial::contains_polygon(vertices,target));
        let score = if boundary <= APERTURE {
            boundary
        } else if inside {
            APERTURE + 1.
        } else {
            continue;
        };
        if best.is_none_or(|(b, bid): (f64, u64)| score.total_cmp(&b).then(bid.cmp(&id)).is_lt()) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id)
}

/// Arc center only in this slice. Point and polyline/polygon vertices have explicit grips.
pub(super) fn grips(shape: &Shape) -> Vec<Point2> {
    match shape {
        Shape::Point { at } => vec![*at],
        Shape::Arc { center, .. } => vec![*center],
        Shape::Polyline { vertices } | Shape::Polygon { vertices } => vertices.clone(),
    }
}
pub(super) fn replace_grip(shape: &Shape, index: usize, at: Point2) -> Result<Shape, String> {
    let mut out = shape.clone();
    match &mut out {
        Shape::Point { at: p } if index == 0 => *p = at,
        Shape::Arc { center, .. } if index == 0 => *center = at,
        Shape::Polyline { vertices } | Shape::Polygon { vertices } => {
            *vertices.get_mut(index).ok_or("Неизвестная вершина")? = at
        }
        _ => return Err("Неизвестная вершина".into()),
    }
    out.validate()
        .map_err(|e| super::project_error_ru(&project::ProjectError::InvalidGeometry(e)))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precise_coordinates_units_and_bad_input() {
        let o = Point2::new(500_000., 6_000_000.);
        assert_eq!(coordinate("500000;6000000", o).unwrap(), o);
        assert_eq!(coordinate("@2500mm;2,500м", o).unwrap(), o.offset(2.5, 2.5));
        assert!(coordinate("@3m<90", o).unwrap().distance(o.offset(0., 3.)) < 1e-8);
        for bad in ["NaN;1", "5m", "1;2;3", "@inf;0", "3<90", "@-4<0", "@2<NaN"] {
            assert!(coordinate(bad, o).is_err(), "{bad}");
        }
    }
    #[test]
    fn same_aperture_at_different_zoom_and_ties() {
        let s = Shape::Polyline {
            vertices: vec![Point2::new(0., 0.), Point2::new(10., 0.)],
        };
        for zoom in [2., 20., 200.] {
            let project = |p: Point2| Some([p.x * zoom, p.y * zoom]);
            let hit = Point2::new(5., 3. / zoom);
            let c = snap(
                [(7, &s), (2, &s)],
                hit,
                [5. * zoom, 3.],
                Point2::default(),
                SnapSettings::default(),
                None,
                None,
                project,
            )
            .unwrap();
            assert_eq!(c.kind, Kind::Midpoint);
            assert_eq!(c.entity, Some(2));
            assert_eq!(c.at, Point2::new(5., 0.));
            assert!(
                snap(
                    [(7, &s)],
                    Point2::new(5., 11. / zoom),
                    [5. * zoom, 11.],
                    Point2::default(),
                    SnapSettings::default(),
                    None,
                    None,
                    project
                )
                .is_none()
            );
        }
    }
    #[test]
    fn grip_validation_remains_atomic() {
        let p = Shape::Polygon {
            vertices: vec![
                Point2::new(0., 0.),
                Point2::new(30., 0.),
                Point2::new(30., 30.),
                Point2::new(0., 30.),
            ],
        };
        assert_eq!(p.area(), Some(900.));
        assert!(replace_grip(&p, 1, Point2::new(0., 30.)).is_err());
        let q = replace_grip(&p, 1, Point2::new(32.5, 0.)).unwrap();
        assert_eq!(q.area(), Some(937.5));
    }
}
