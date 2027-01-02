//! Pure SI-metre detailed design kernels. Canonical P2 shapes are immutable.
mod array;
mod earthwork;
mod grade;
mod layout;
mod math;
pub use array::*;
pub use earthwork::*;
use geometry::{
    Point2,
    v2::{CurvePath, MultiRegion2, Region2},
};
pub use grade::*;
pub use layout::*;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);
impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed)
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    pub(crate) fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(HardscapeError::Cancelled)
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkLimits {
    pub max_cells: usize,
    pub max_tests: usize,
    pub max_preview_cells: usize,
    pub max_preview_triangles: usize,
    pub max_terrain_faces: usize,
    pub max_array: usize,
}
impl Default for WorkLimits {
    fn default() -> Self {
        Self {
            max_cells: 2_000_000,
            max_tests: 40_000_000,
            max_preview_cells: 25_000,
            max_preview_triangles: 300_000,
            max_terrain_faces: 250_000,
            max_array: 10_000,
        }
    }
}
impl WorkLimits {
    pub(crate) fn check(&self) -> Result<()> {
        let cap = Self::default();
        if self.max_cells > cap.max_cells
            || self.max_tests > cap.max_tests
            || self.max_preview_cells > cap.max_preview_cells
            || self.max_preview_triangles > cap.max_preview_triangles
            || self.max_terrain_faces > cap.max_terrain_faces
            || self.max_array > cap.max_array
        {
            return Err(HardscapeError::Budget);
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HardscapeError {
    Invalid(String),
    Geometry(String),
    Unsupported(String),
    Precision(String),
    Budget,
    Cancelled,
}
impl std::fmt::Display for HardscapeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(s) => write!(f, "Недопустимые параметры: {s}"),
            Self::Geometry(s) => write!(f, "Геометрия: {s}"),
            Self::Unsupported(s) => write!(f, "Не поддерживается: {s}"),
            Self::Precision(s) => write!(f, "Точность: {s}"),
            Self::Budget => write!(f, "Превышен бюджет вычислений"),
            Self::Cancelled => write!(f, "Отменено"),
        }
    }
}
impl std::error::Error for HardscapeError {}
pub(crate) type Result<T> = std::result::Result<T, HardscapeError>;
impl From<geometry::v2::V2Error> for HardscapeError {
    fn from(e: geometry::v2::V2Error) -> Self {
        Self::Geometry(e.to_string())
    }
}
impl From<terrain::TerrainError> for HardscapeError {
    fn from(e: terrain::TerrainError) -> Self {
        Self::Geometry(e.to_string())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds2 {
    pub min: Point2,
    pub max: Point2,
}
impl Bounds2 {
    pub fn valid(self) -> bool {
        self.min.finite()
            && self.max.finite()
            && self.min.x <= self.max.x
            && self.min.y <= self.max.y
    }
    pub(crate) fn intersects(self, b: Self) -> bool {
        self.min.x <= b.max.x
            && self.max.x >= b.min.x
            && self.min.y <= b.max.y
            && self.max.y >= b.min.y
    }
    pub(crate) fn of(points: &[Point2]) -> Self {
        let mut lo = Point2::new(f64::INFINITY, f64::INFINITY);
        let mut hi = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in points {
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y)
        }
        Self { min: lo, max: hi }
    }
    pub(crate) fn merge(self, b: Self) -> Self {
        Self {
            min: Point2::new(self.min.x.min(b.min.x), self.min.y.min(b.min.y)),
            max: Point2::new(self.max.x.max(b.max.x), self.max.y.max(b.max.y)),
        }
    }
}
#[cfg(test)]
mod tests;
