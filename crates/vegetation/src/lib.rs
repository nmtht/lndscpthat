//! Deterministic cell-based planting and LOD classification, independent of GPU implementation.
use geometry::{Point2, Shape, TOLERANCE_M};
use serde::{Deserialize, Serialize};
use std::{error::Error, fmt};
use terrain::{PathDesign, Tin};

const MAX_CELLS: usize = 2_000_000;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlantKind {
    Tree,
    Grass,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlantId {
    pub kind: PlantKind,
    pub cell_x: i32,
    pub cell_y: i32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantInstance {
    pub id: PlantId,
    pub at: Point2,
    pub elevation: f64,
    pub yaw: f32,
    pub scale: f32,
    pub phase: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DensityPatch {
    pub polygon: Vec<Point2>,
    pub multiplier: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScatterSettings {
    pub seed: u64,
    pub kind: PlantKind,
    pub spacing: f64,
    pub density: f64,
    pub max_slope: f64,
    pub patches: Vec<DensityPatch>,
}
impl ScatterSettings {
    pub fn validate(&self) -> Result<(), ScatterError> {
        if !self.spacing.is_finite()
            || self.spacing < TOLERANCE_M
            || !self.density.is_finite()
            || !(0.0..=1.0).contains(&self.density)
            || !self.max_slope.is_finite()
            || !(0.0..90.0).contains(&self.max_slope)
        {
            return Err(ScatterError::InvalidSettings);
        }
        for p in &self.patches {
            if !p.multiplier.is_finite()
                || !(0.0..=1.0).contains(&p.multiplier)
                || (Shape::Polygon {
                    vertices: p.polygon.clone(),
                })
                .validate()
                .is_err()
            {
                return Err(ScatterError::InvalidSettings);
            }
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScatterError {
    InvalidSettings,
    InvalidBoundary,
    TooManyCells,
    Cancelled,
}
impl fmt::Display for ScatterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for ScatterError {}
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn random(seed: u64, id: PlantId, stream: u64) -> f64 {
    let packed = (u64::from(id.cell_x as u32) << 32) | u64::from(id.cell_y as u32);
    let k = if id.kind == PlantKind::Tree {
        0x71ee
    } else {
        0x6a55
    };
    (mix(seed ^ mix(packed) ^ mix(k ^ stream)) >> 11) as f64 / 9_007_199_254_740_992.0
}
fn instance(id: PlantId, at: Point2, elevation: f64, seed: u64) -> PlantInstance {
    PlantInstance {
        id,
        at,
        elevation,
        yaw: (random(seed, id, 3) * std::f64::consts::TAU) as f32,
        scale: (0.72 + random(seed, id, 4) * 0.55) as f32,
        phase: (random(seed, id, 5) * std::f64::consts::TAU) as f32,
    }
}
fn cell_range(lo: f64, hi: f64, anchor: f64, step: f64) -> Result<(i32, i32), ScatterError> {
    let lo = ((lo - anchor) / step).floor();
    let hi = ((hi - anchor) / step).ceil();
    if !lo.is_finite() || !hi.is_finite() || lo < i32::MIN as f64 || hi > i32::MAX as f64 || hi < lo
    {
        return Err(ScatterError::TooManyCells);
    }
    Ok((lo as i32, hi as i32))
}

/// One jittered candidate per anchored cell. Density edits preserve IDs and do not reroll retained plants.
/// Boundary, terrain slope, masks and draped-path clearances are evaluated on CPU.
pub fn scatter(
    tin: &Tin,
    boundary: &[Point2],
    anchor: Point2,
    paths: &[PathDesign],
    s: &ScatterSettings,
) -> Result<Vec<PlantInstance>, ScatterError> {
    scatter_cancellable(tin, boundary, anchor, paths, s, || false)
}
/// Cooperative cancellation checks at cell granularity; no partial planting is returned.
pub fn scatter_cancellable(
    tin: &Tin,
    boundary: &[Point2],
    anchor: Point2,
    paths: &[PathDesign],
    s: &ScatterSettings,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<PlantInstance>, ScatterError> {
    s.validate()?;
    if !anchor.finite()
        || (Shape::Polygon {
            vertices: boundary.to_vec(),
        })
        .validate()
        .is_err()
    {
        return Err(ScatterError::InvalidBoundary);
    }
    let (xmin, xmax, ymin, ymax) = boundary.iter().fold(
        (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ),
        |(xmin, xmax, ymin, ymax), p| (xmin.min(p.x), xmax.max(p.x), ymin.min(p.y), ymax.max(p.y)),
    );
    let (a, b) = cell_range(xmin, xmax, anchor.x, s.spacing)?;
    let (c, d) = cell_range(ymin, ymax, anchor.y, s.spacing)?;
    let cells = (i64::from(b) - i64::from(a))
        .checked_mul(i64::from(d) - i64::from(c))
        .ok_or(ScatterError::TooManyCells)?;
    if cells > MAX_CELLS as i64 {
        return Err(ScatterError::TooManyCells);
    }
    let mut result = Vec::new();
    for y in c..d {
        for x in a..b {
            if cancelled() {
                return Err(ScatterError::Cancelled);
            }
            let id = PlantId {
                kind: s.kind,
                cell_x: x,
                cell_y: y,
            };
            let p = anchor.offset(
                (f64::from(x) + 0.25 + random(s.seed, id, 0) * 0.5) * s.spacing,
                (f64::from(y) + 0.25 + random(s.seed, id, 1) * 0.5) * s.spacing,
            );
            if !spatial::contains_polygon(boundary, p) {
                continue;
            }
            let mut density = s.density;
            for patch in &s.patches {
                if spatial::contains_polygon(&patch.polygon, p) {
                    density *= patch.multiplier;
                }
            }
            if random(s.seed, id, 2) >= density {
                continue;
            }
            let margin = if s.kind == PlantKind::Tree {
                s.spacing * 0.25
            } else {
                s.spacing * 0.08
            };
            if paths.iter().any(|a| a.excludes(p, margin)) {
                continue;
            }
            if let Some(sample) = tin.sample(p)
                && sample.slope_degrees <= s.max_slope
            {
                result.push(instance(id, p, sample.elevation, s.seed));
            }
        }
    }
    Ok(result)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lod {
    Near,
    Medium,
    Far,
    Culled,
}
#[derive(Clone, Copy, Debug)]
pub struct LodThresholds {
    pub near: f64,
    pub medium: f64,
    pub far: f64,
}
impl LodThresholds {
    pub fn classify(self, plant: &PlantInstance, eye: [f64; 3]) -> Lod {
        let distance = (plant.at.x - eye[0])
            .hypot(plant.at.y - eye[2])
            .hypot(plant.elevation - eye[1]);
        if distance <= self.near {
            Lod::Near
        } else if distance <= self.medium {
            Lod::Medium
        } else if distance <= self.far {
            Lod::Far
        } else {
            Lod::Culled
        }
    }
}
pub fn wind_angle(plant: &PlantInstance, time: f32, strength: f32) -> f32 {
    if !time.is_finite() || !strength.is_finite() {
        return 0.0;
    }
    (time * 1.6 + plant.phase).sin()
        * strength.clamp(0.0, 1.0)
        * if plant.id.kind == PlantKind::Tree {
            0.035
        } else {
            0.2
        }
}

/// Synthetic independent CPU stress fixture for data generation/classification; no GPU claims.
pub fn stress_instances(
    kind: PlantKind,
    count: usize,
    seed: u64,
) -> Result<Vec<PlantInstance>, ScatterError> {
    if count > MAX_CELLS {
        return Err(ScatterError::TooManyCells);
    }
    let side = (count as f64).sqrt().ceil().max(1.0) as usize;
    let spacing = if kind == PlantKind::Tree { 4.0 } else { 0.6 };
    let half = side as f64 * spacing / 2.0;
    Ok((0..count)
        .map(|i| {
            let id = PlantId {
                kind,
                cell_x: (i % side) as i32,
                cell_y: (i / side) as i32,
            };
            let at = Point2::new(
                f64::from(id.cell_x) * spacing - half,
                f64::from(id.cell_y) * spacing - half,
            );
            instance(id, at, 0.0, seed)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrain::{Sample, TerrainSource};
    fn bounds() -> Vec<Point2> {
        vec![
            Point2::new(0.0, 0.0),
            Point2::new(50.0, 0.0),
            Point2::new(50.0, 50.0),
            Point2::new(0.0, 50.0),
        ]
    }
    fn settings() -> ScatterSettings {
        ScatterSettings {
            seed: 123,
            kind: PlantKind::Tree,
            spacing: 3.0,
            density: 0.5,
            max_slope: 45.0,
            patches: vec![],
        }
    }
    #[test]
    fn stable_density_and_path() {
        let boundary = bounds();
        let t = TerrainSource {
            samples: boundary
                .iter()
                .map(|&at| Sample { at, elevation: 0.0 })
                .collect(),
            breaklines: vec![],
        }
        .build()
        .unwrap();
        let path = PathDesign {
            axis: vec![Point2::new(0.0, 25.0), Point2::new(50.0, 25.0)],
            width: 4.0,
        };
        let low = settings();
        let mut high = low.clone();
        high.density = 1.0;
        let a = scatter(
            &t,
            &boundary,
            Point2::default(),
            std::slice::from_ref(&path),
            &low,
        )
        .unwrap();
        let b = scatter(
            &t,
            &boundary,
            Point2::default(),
            std::slice::from_ref(&path),
            &high,
        )
        .unwrap();
        assert_eq!(
            a,
            scatter(
                &t,
                &boundary,
                Point2::default(),
                std::slice::from_ref(&path),
                &low
            )
            .unwrap()
        );
        assert!(a.len() < b.len());
        assert!(
            a.iter()
                .all(|p| b.contains(p) && !path.excludes(p.at, 0.75))
        );
    }
    #[test]
    fn mask_and_lod() {
        let boundary = bounds();
        let t = TerrainSource {
            samples: boundary
                .iter()
                .map(|&at| Sample { at, elevation: 0.0 })
                .collect(),
            breaklines: vec![],
        }
        .build()
        .unwrap();
        let mut s = settings();
        s.patches.push(DensityPatch {
            polygon: boundary.clone(),
            multiplier: 0.0,
        });
        assert!(
            scatter(&t, &boundary, Point2::default(), &[], &s)
                .unwrap()
                .is_empty()
        );
        let p = stress_instances(PlantKind::Grass, 100, 1).unwrap()[0];
        let lod = LodThresholds {
            near: 10.0,
            medium: 20.0,
            far: 30.0,
        };
        assert_eq!(lod.classify(&p, [p.at.x, 0.0, p.at.y]), Lod::Near);
        assert_eq!(lod.classify(&p, [1000.0, 0.0, 1000.0]), Lod::Culled);
        assert!(wind_angle(&p, 1.0, 1.0).abs() <= 0.2);
    }
    #[test]
    fn stress_unique_ids() {
        let p = stress_instances(PlantKind::Tree, 10_000, 42).unwrap();
        assert_eq!(p.len(), 10_000);
        assert_eq!(
            p.iter()
                .map(|p| p.id)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            p.len()
        );
    }
}

// P6 pure native kernels. Legacy scatter remains unchanged.
mod architecture;
mod living_layout;
mod photometry;
pub use architecture::*;
pub use living_layout::*;
pub use photometry::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LivingLimits {
    pub max_branches: usize,
    pub max_leaves: usize,
    pub max_candidates: usize,
    pub max_checks: usize,
    pub max_samples: usize,
    pub max_lights: usize,
}
impl Default for LivingLimits {
    fn default() -> Self {
        Self {
            max_branches: 4096,
            max_leaves: 80_000,
            max_candidates: 2_000_000,
            max_checks: 40_000_000,
            max_samples: 100_000,
            max_lights: 128,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LivingError {
    Invalid(String),
    Geometry(String),
    Unsupported(String),
    Precision(String),
    Budget,
    Cancelled,
}
impl fmt::Display for LivingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(s) => write!(f, "Параметры: {s}"),
            Self::Geometry(s) => write!(f, "Геометрия: {s}"),
            Self::Unsupported(s) => write!(f, "Недоступно: {s}"),
            Self::Precision(s) => write!(f, "Точность: {s}"),
            Self::Budget => write!(f, "Превышен бюджет вычислений"),
            Self::Cancelled => write!(f, "Отменено"),
        }
    }
}
impl Error for LivingError {}
type LivingResult<T> = std::result::Result<T, LivingError>;
impl LivingLimits {
    fn validate(self) -> LivingResult<()> {
        let d = Self::default();
        if self.max_branches > d.max_branches
            || self.max_leaves > d.max_leaves
            || self.max_candidates > d.max_candidates
            || self.max_checks > d.max_checks
            || self.max_samples > d.max_samples
            || self.max_lights > d.max_lights
        {
            return Err(LivingError::Budget);
        }
        Ok(())
    }
}
fn living_check(cancel: &hardscape::CancelToken) -> LivingResult<()> {
    if cancel.is_cancelled() {
        Err(LivingError::Cancelled)
    } else {
        Ok(())
    }
}
fn living_budget(
    n: &mut usize,
    add: usize,
    l: LivingLimits,
    c: &hardscape::CancelToken,
) -> LivingResult<()> {
    *n = n
        .checked_add(add)
        .filter(|q| *q <= l.max_checks)
        .ok_or(LivingError::Budget)?;
    living_check(c)
}
fn living_rng(seed: u64, keys: &[u64]) -> f64 {
    let h = keys.iter().fold(seed, |h, k| mix(h ^ mix(*k)));
    (mix(h) >> 11) as f64 / 9_007_199_254_740_992.
}
#[cfg(test)]
mod living_tests;
