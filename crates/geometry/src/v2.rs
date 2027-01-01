//! Geometry 2.0: pure metre/f64 author curves, valid polygonal regions and
//! deterministic non-overlapping footprints. No project IDs or renderer.
//!
//! The author snap/short-edge tolerance is 1 mm. Derived topology keeps
//! positive-area slivers, even when shorter than that author tolerance.
//! Curves are flattened with an explicit chord and conservative length error
//! budget. Boolean operations use geo 0.32/i_overlay in a rebased local frame;
//! the robust overlay is bounded and approximate, not an analytic NURBS CAD
//! boolean. A failed bound or invalid result is an error, never a coarse
//! fallback. Output triangle winding is CCW in XY.
use super::{Point2, TOLERANCE_M};
use serde::{Deserialize, Serialize};
use std::fmt;

mod curves;
mod regions;
#[cfg(test)]
mod tests;

pub use curves::{flatten, nearest_on_curve};
pub use regions::{
    difference, intersection, path_footprint, segment_intersection, triangulate, union,
};

/// Maximum roundoff-only endpoint mismatch for closed authored paths.
/// Interactive author snapping can be wider, but must explicitly set the
/// endpoint equal to the start in the authored transaction.
pub const CLOSURE_TOLERANCE_M: f64 = 1e-8;
/// Minimum authored width and segment length (not derived triangle edge).
pub const MIN_WIDTH_M: f64 = TOLERANCE_M;
/// Explicit landscape rather than arbitrary global GIS geometry limit.
pub const MAX_WIDTH_M: f64 = 10_000.0;
pub const MAX_LOCAL_SPAN_M: f64 = 100_000.0;
pub const MAX_ABS_COORD_M: f64 = 1e9;
pub const MAX_SAMPLES: usize = 200_000;
pub const MAX_WORK_PAIRS: usize = 4_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum V2Error {
    NonFinite,
    CoordinateRange,
    InvalidPolicy,
    TooFewVertices,
    ShortEdge {
        ring: usize,
        edge: usize,
    },
    Degenerate {
        ring: usize,
    },
    SelfIntersection {
        ring: usize,
        edge: usize,
        other: usize,
    },
    RingsTouch {
        ring: usize,
        other: usize,
    },
    HoleOutside {
        hole: usize,
    },
    HolesOverlap {
        hole: usize,
        other: usize,
    },
    RegionsOverlap {
        region: usize,
        other: usize,
    },
    InvalidSegment {
        segment: usize,
        reason: &'static str,
    },
    InvalidArc,
    InvalidParameter,
    InvalidClosure,
    InvalidWidth,
    InvalidWidthKnot {
        knot: usize,
    },
    ClosedWidthMismatch,
    SampleBudget,
    WorkBudget,
    Precision(&'static str),
    Triangulation(&'static str),
}

impl fmt::Display for V2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => write!(f, "Geometry contains a non-finite value"),
            Self::CoordinateRange => write!(
                f,
                "Geometry exceeds the supported local metre extent or precision"
            ),
            Self::InvalidPolicy => write!(f, "Invalid geometry approximation or miter policy"),
            Self::TooFewVertices => write!(f, "Insufficient distinct points or segments"),
            Self::ShortEdge { ring, edge } => write!(
                f,
                "Ring {ring}, edge {edge} is shorter than the required tolerance"
            ),
            Self::Degenerate { ring } => write!(f, "Ring {ring} has no positive area"),
            Self::SelfIntersection { ring, edge, other } => write!(
                f,
                "Ring {ring} intersects itself at edges {edge} and {other}"
            ),
            Self::RingsTouch { ring, other } => {
                write!(f, "Rings {ring} and {other} cross or touch")
            }
            Self::HoleOutside { hole } => {
                write!(f, "Hole {hole} is not strictly inside the exterior")
            }
            Self::HolesOverlap { hole, other } => {
                write!(f, "Holes {hole} and {other} overlap or are nested")
            }
            Self::RegionsOverlap { region, other } => {
                write!(f, "Regions {region} and {other} overlap or share an edge")
            }
            Self::InvalidSegment { segment, reason } => {
                write!(f, "Curve segment {segment}: {reason}")
            }
            Self::InvalidArc => write!(
                f,
                "Arc center, sweep and endpoints are inconsistent or degenerate"
            ),
            Self::InvalidParameter => write!(
                f,
                "Curve parameter/station must be in the requested interval"
            ),
            Self::InvalidClosure => {
                write!(f, "Closed curve must end at its explicitly authored start")
            }
            Self::InvalidWidth => write!(
                f,
                "Width must be finite and between {MIN_WIDTH_M} and {MAX_WIDTH_M} m"
            ),
            Self::InvalidWidthKnot { knot } => write!(
                f,
                "Width knot {knot}: stations must strictly increase from 0 to 1"
            ),
            Self::ClosedWidthMismatch => write!(
                f,
                "Closed width profile must agree at the first and last station"
            ),
            Self::SampleBudget => {
                write!(f, "Curve approximation exceeds the explicit sample budget")
            }
            Self::WorkBudget => write!(f, "Geometry exceeds the topology work budget"),
            Self::Precision(reason) => {
                write!(f, "Geometry precision cannot be guaranteed: {reason}")
            }
            Self::Triangulation(reason) => write!(f, "Triangulation failed: {reason}"),
        }
    }
}
impl std::error::Error for V2Error {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurvePath {
    pub start: Point2,
    pub segments: Vec<CurveSegment>,
    pub closed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurveSegment {
    Line {
        end: Point2,
    },
    Arc {
        center: Point2,
        sweep_rad: f64,
        end: Point2,
    },
    Cubic {
        c1: Point2,
        c2: Point2,
        end: Point2,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WidthKnot {
    pub station: f64,
    pub width_m: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WidthProfile {
    pub knots: Vec<WidthKnot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region2 {
    pub outer: Vec<Point2>,
    pub holes: Vec<Vec<Point2>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultiRegion2 {
    pub regions: Vec<Region2>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlattenedPoint {
    pub xy: Point2,
    pub segment_index: usize,
    pub t: f64,
    /// Normalized sampled cumulative arclength, not normalized parameter t.
    pub station: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlattenedEdge {
    pub a: Point2,
    pub b: Point2,
    pub segment_index: usize,
    pub t0: f64,
    pub t1: f64,
    pub station0: f64,
    pub station1: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlattenedPath {
    pub points: Vec<FlattenedPoint>,
    pub sampled_length_m: f64,
    /// Analytic arc lengths and cubic control-polygon upper bound.
    pub length_upper_m: f64,
}
impl FlattenedPath {
    /// Each point after the first belongs to the source segment that produced
    /// its incoming chord. At the boundary, the next segment starts at t=0.
    pub fn edges(&self) -> impl Iterator<Item = FlattenedEdge> + '_ {
        self.points.windows(2).map(|p| FlattenedEdge {
            a: p[0].xy,
            b: p[1].xy,
            segment_index: p[1].segment_index,
            t0: if p[0].segment_index == p[1].segment_index {
                p[0].t
            } else {
                0.0
            },
            t1: p[1].t,
            station0: p[0].station,
            station1: p[1].station,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Footprint {
    pub regions: MultiRegion2,
    pub triangles: Vec<[Point2; 3]>,
    pub area_m2: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurveNearest {
    pub xy: Point2,
    pub segment_index: usize,
    pub t: f64,
    pub station: f64,
    pub distance_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeometryPolicy {
    pub max_chord_error_m: f64,
    pub max_length_error_m: f64,
    pub max_samples: usize,
    /// Max outer miter tip distance / local half width; otherwise true bevel.
    pub miter_limit: f64,
}
impl Default for GeometryPolicy {
    fn default() -> Self {
        Self {
            max_chord_error_m: 0.0005,
            max_length_error_m: 0.001,
            max_samples: MAX_SAMPLES,
            miter_limit: 2.0,
        }
    }
}
impl GeometryPolicy {
    pub fn validate(&self) -> Result<(), V2Error> {
        if self.max_chord_error_m.is_finite()
            && self.max_chord_error_m > 0.0
            && self.max_length_error_m.is_finite()
            && self.max_length_error_m > 0.0
            && (2..=MAX_SAMPLES).contains(&self.max_samples)
            && self.miter_limit.is_finite()
            && (1.0..=10.0).contains(&self.miter_limit)
        {
            Ok(())
        } else {
            Err(V2Error::InvalidPolicy)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SegmentIntersection {
    Point {
        point: Point2,
        t: f64,
        u: f64,
    },
    /// Sorted along first segment (t0 <= t1); u0/u1 may decrease.
    Overlap {
        start: Point2,
        end: Point2,
        t0: f64,
        t1: f64,
        u0: f64,
        u1: f64,
    },
}

fn point_valid(p: Point2) -> Result<(), V2Error> {
    if !p.finite() {
        return Err(V2Error::NonFinite);
    }
    if p.x.abs() > MAX_ABS_COORD_M || p.y.abs() > MAX_ABS_COORD_M {
        return Err(V2Error::CoordinateRange);
    }
    Ok(())
}
fn lerp(a: Point2, b: Point2, t: f64) -> Point2 {
    a.offset((b.x - a.x) * t, (b.y - a.y) * t)
}
fn relative(a: Point2, b: Point2) -> Point2 {
    Point2::new(a.x - b.x, a.y - b.y)
}
fn cross(a: Point2, b: Point2) -> f64 {
    a.x * b.y - a.y * b.x
}
fn dot(a: Point2, b: Point2) -> f64 {
    a.x * b.x + a.y * b.y
}
fn scale(a: Point2, s: f64) -> Point2 {
    Point2::new(a.x * s, a.y * s)
}
fn norm(a: Point2) -> f64 {
    a.x.hypot(a.y)
}
fn parameter(t: f64) -> Result<(), V2Error> {
    if t.is_finite() && (0.0..=1.0).contains(&t) {
        Ok(())
    } else {
        Err(V2Error::InvalidParameter)
    }
}
fn local_span(points: impl IntoIterator<Item = Point2>) -> Result<(), V2Error> {
    let (mut lo, mut hi) = (
        Point2::new(f64::INFINITY, f64::INFINITY),
        Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
    );
    for p in points {
        point_valid(p)?;
        lo.x = lo.x.min(p.x);
        lo.y = lo.y.min(p.y);
        hi.x = hi.x.max(p.x);
        hi.y = hi.y.max(p.y);
    }
    if hi.x - lo.x > MAX_LOCAL_SPAN_M || hi.y - lo.y > MAX_LOCAL_SPAN_M {
        Err(V2Error::CoordinateRange)
    } else {
        Ok(())
    }
}
