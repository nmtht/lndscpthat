//! Canonical actual plant placement. No legacy center-only scatter fallback.
use super::*;
use geometry::v2::{CurvePath, MultiRegion2, Region2};
use std::collections::BTreeMap;
use terrain::TerrainSource;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementPattern {
    Rows,
    Staggered,
    #[default]
    Organic,
    Hedge,
    Brush,
    Single,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FootprintPolicy {
    #[default]
    Planting,
    Mature,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantingRecipe {
    pub pattern: PlacementPattern,
    pub origin: Point2,
    pub rotation_deg: f64,
    pub spacing_m: f64,
    pub density: f64,
    pub seed: u64,
    pub max_slope_percent: f64,
    pub footprint_policy: FootprintPolicy,
    pub allow_group_crown_overlap: bool,
}
impl Default for PlantingRecipe {
    fn default() -> Self {
        Self {
            pattern: PlacementPattern::Organic,
            origin: Point2::default(),
            rotation_deg: 0.,
            spacing_m: 2.,
            density: 1.,
            seed: 42,
            max_slope_percent: 50.,
            footprint_policy: FootprintPolicy::Planting,
            allow_group_crown_overlap: false,
        }
    }
}
impl PlantingRecipe {
    pub fn validate(&self) -> LivingResult<()> {
        if !self.origin.finite()
            || self.origin.x.abs() > geometry::v2::MAX_ABS_COORD_M
            || self.origin.y.abs() > geometry::v2::MAX_ABS_COORD_M
            || !self.rotation_deg.is_finite()
            || !(0.05..=100.).contains(&self.spacing_m)
            || !(0. ..=1.).contains(&self.density)
            || !(0. ..=1000.).contains(&self.max_slope_percent)
        {
            return Err(LivingError::Invalid(
                "шаг, заполнение, уклон или начало посадок".into(),
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesMix {
    pub species_key: String,
    pub weight: f64,
    pub planting_crown_m: f64,
    pub mature_crown_m: f64,
    pub minimum_spacing_m: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OccupiedPlant {
    pub position: Point2,
    pub radius_m: f64,
    pub owner_id: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantingInput {
    pub domain: MultiRegion2,
    pub recipe: PlantingRecipe,
    pub species: Vec<SpeciesMix>,
    pub guide: Option<CurvePath>,
    pub points: Vec<Point2>,
    pub exclusions: Vec<MultiRegion2>,
    pub occupied: Vec<OccupiedPlant>,
    pub terrain: TerrainSource,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantCandidateKey {
    pub row: i64,
    pub column: i64,
    pub part: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementIssue {
    Density,
    OutsideMask,
    Exclusion,
    Occupied,
    Spacing,
    OutsideTerrain,
    Slope,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantingCandidate {
    pub key: PlantCandidateKey,
    pub species_key: String,
    pub position: Point2,
    pub elevation_m: f64,
    pub yaw_deg: f64,
    pub radius_m: f64,
    pub seed: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RejectedCandidate {
    pub key: PlantCandidateKey,
    pub position: Point2,
    pub issue: PlacementIssue,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantingResult {
    pub accepted: Vec<PlantingCandidate>,
    pub rejected_counts: BTreeMap<PlacementIssue, u64>,
    pub rejected_examples: Vec<RejectedCandidate>,
    pub examined: u64,
    pub area_m2: f64,
}
fn radius(s: &SpeciesMix, policy: FootprintPolicy) -> f64 {
    0.5 * match policy {
        FootprintPolicy::Planting => s.planting_crown_m,
        FootprintPolicy::Mature => s.mature_crown_m,
    }
}
fn keys(k: PlantCandidateKey) -> [u64; 3] {
    [k.row as u64, k.column as u64, u64::from(k.part)]
}
fn rand(seed: u64, k: PlantCandidateKey, stream: u64) -> f64 {
    let [a, b, c] = keys(k);
    living_rng(seed, &[a, b, c, stream])
}
/// Bound only the rounding from nominal rotated local lattice coordinates
/// reconstructed at world-scale and differenced/hypot. This is many orders
/// below a design millimetre; no domain, protected occupancy or exclusion
/// clearance is relaxed. If a world frame exceeds this arithmetic budget,
/// refuse rather than silently treating a real physical gap as equality.
fn group_distance_epsilon(
    origin: Point2,
    a: Point2,
    b: Point2,
    required: f64,
) -> LivingResult<f64> {
    let scale = [origin.x, origin.y, a.x, a.y, b.x, b.y, required, 1.]
        .into_iter()
        .map(f64::abs)
        .fold(1., f64::max);
    let e = 8. * f64::EPSILON * scale;
    if !e.is_finite() || e > 1e-6 {
        return Err(LivingError::Precision(
            "не хватает разрешения мировых координат для шага посадки".into(),
        ));
    }
    Ok(e)
}
fn circle_fits(domain: &MultiRegion2, p: Point2, r: f64) -> bool {
    domain
        .regions
        .iter()
        .any(|d| d.contains(p) && d.nearest(p).is_some_and(|q| q.distance(p) >= r))
}
fn circle_hits(d: &Region2, p: Point2, r: f64) -> bool {
    d.contains(p) || d.nearest(p).is_some_and(|q| q.distance(p) < r)
}
fn bounds(r: &Region2) -> [f64; 4] {
    r.outer.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[a, b, c, d], p| [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)],
    )
}
fn near_box(b: [f64; 4], p: Point2, r: f64) -> bool {
    p.x + r >= b[0] && p.y + r >= b[1] && p.x - r <= b[2] && p.y - r <= b[3]
}
fn bin(p: Point2, origin: Point2, size: f64) -> LivingResult<(i64, i64)> {
    let x = ((p.x - origin.x) / size).floor();
    let y = ((p.y - origin.y) / size).floor();
    if !x.is_finite() || !y.is_finite() || x.abs() > 1e12 || y.abs() > 1e12 {
        return Err(LivingError::Budget);
    }
    Ok((x as i64, y as i64))
}
#[derive(Clone, Copy)]
struct Occupancy {
    position: Point2,
    radius: f64,
    spacing: f64,
}
struct Build<'a> {
    input: &'a PlantingInput,
    limits: LivingLimits,
    cancel: &'a hardscape::CancelToken,
    domain: MultiRegion2,
    tin: Tin,
    hull: Vec<[Point2; 2]>,
    exclusions: Vec<([f64; 4], Region2)>,
    protected: BTreeMap<(i64, i64), Vec<Occupancy>>,
    placed: BTreeMap<(i64, i64), Vec<Occupancy>>,
    bin_size: f64,
    total_weight: f64,
    checks: usize,
    result: PlantingResult,
}
impl Build<'_> {
    fn reject(&mut self, k: PlantCandidateKey, p: Point2, issue: PlacementIssue) {
        *self.result.rejected_counts.entry(issue).or_default() += 1;
        if self.result.rejected_examples.len() < 256 {
            self.result.rejected_examples.push(RejectedCandidate {
                key: k,
                position: p,
                issue,
            })
        }
    }
    fn candidate(&mut self, k: PlantCandidateKey, p: Point2, yaw: f64) -> LivingResult<()> {
        living_check(self.cancel)?;
        self.result.examined += 1;
        if self.result.examined > self.limits.max_candidates as u64 {
            return Err(LivingError::Budget);
        }
        let recipe = &self.input.recipe;
        let area = matches!(
            recipe.pattern,
            PlacementPattern::Rows | PlacementPattern::Staggered | PlacementPattern::Organic
        );
        if area && rand(recipe.seed, k, 0) >= recipe.density {
            self.reject(k, p, PlacementIssue::Density);
            return Ok(());
        }
        let mut target = rand(recipe.seed, k, 1) * self.total_weight;
        let species = self
            .input
            .species
            .iter()
            .find(|s| {
                target -= s.weight;
                target < 0.
            })
            .unwrap_or_else(|| self.input.species.last().expect("validated"));
        let r = radius(species, recipe.footprint_policy);
        living_budget(
            &mut self.checks,
            self.domain.regions.len(),
            self.limits,
            self.cancel,
        )?;
        if !circle_fits(&self.domain, p, r) {
            self.reject(k, p, PlacementIssue::OutsideMask);
            return Ok(());
        }
        living_budget(
            &mut self.checks,
            self.exclusions.len(),
            self.limits,
            self.cancel,
        )?;
        if self
            .exclusions
            .iter()
            .any(|(b, d)| near_box(*b, p, r) && circle_hits(d, p, r))
        {
            self.reject(k, p, PlacementIssue::Exclusion);
            return Ok(());
        }
        let (x, y) = bin(p, recipe.origin, self.bin_size)?;
        let spacing = if area {
            recipe.spacing_m.max(species.minimum_spacing_m)
        } else {
            species.minimum_spacing_m
        };
        for iy in y - 1..=y + 1 {
            for ix in x - 1..=x + 1 {
                if let Some(v) = self.protected.get(&(ix, iy)) {
                    living_budget(&mut self.checks, v.len(), self.limits, self.cancel)?;
                    if v.iter().any(|o| o.position.distance(p) < o.radius + r) {
                        self.reject(k, p, PlacementIssue::Occupied);
                        return Ok(());
                    }
                }
                if let Some(v) = self.placed.get(&(ix, iy)) {
                    living_budget(&mut self.checks, v.len(), self.limits, self.cancel)?;
                    for o in v {
                        let d = o.position.distance(p);
                        let required =
                            spacing
                                .max(o.spacing)
                                .max(if recipe.allow_group_crown_overlap {
                                    0.
                                } else {
                                    o.radius + r
                                });
                        let epsilon =
                            group_distance_epsilon(recipe.origin, p, o.position, required)?;
                        if d < 0.001 || d + epsilon < required {
                            self.reject(k, p, PlacementIssue::Spacing);
                            return Ok(());
                        }
                    }
                }
            }
        }
        let Some(sample) = self.tin.sample(p) else {
            self.reject(k, p, PlacementIssue::OutsideTerrain);
            return Ok(());
        };
        living_budget(&mut self.checks, self.hull.len(), self.limits, self.cancel)?;
        if self
            .hull
            .iter()
            .any(|[a, b]| geometry::closest_on_segment(p, *a, *b).distance(p) < r)
        {
            self.reject(k, p, PlacementIssue::OutsideTerrain);
            return Ok(());
        }
        if sample.slope_degrees.to_radians().tan() * 100. > recipe.max_slope_percent {
            self.reject(k, p, PlacementIssue::Slope);
            return Ok(());
        }
        self.placed.entry((x, y)).or_default().push(Occupancy {
            position: p,
            radius: r,
            spacing,
        });
        let [a, b, c] = keys(k);
        let seed = mix(recipe.seed ^ mix(a) ^ mix(b) ^ mix(c));
        if self.result.accepted.len() >= 100_000 {
            return Err(LivingError::Budget);
        }
        self.result.accepted.push(PlantingCandidate {
            key: k,
            species_key: species.species_key.clone(),
            position: p,
            elevation_m: sample.elevation,
            yaw_deg: yaw.rem_euclid(360.),
            radius_m: r,
            seed,
        });
        Ok(())
    }
}
pub fn evaluate_planting(
    input: &PlantingInput,
    limits: LivingLimits,
    cancel: &hardscape::CancelToken,
) -> LivingResult<PlantingResult> {
    limits.validate()?;
    living_check(cancel)?;
    input.recipe.validate()?;
    let domain = input
        .domain
        .canonicalized()
        .map_err(|e| LivingError::Geometry(e.to_string()))?;
    if domain.regions.is_empty()
        || input.species.is_empty()
        || input.species.len() > 64
        || input.exclusions.len() > 10_000
        || input.occupied.len() > 100_000
        || input.terrain.samples.len() > 250_000
    {
        return Err(LivingError::Invalid(
            "область, состав посадок или ограничения".into(),
        ));
    }
    let mut unique = std::collections::BTreeSet::new();
    for s in &input.species {
        if s.species_key.trim().is_empty()
            || s.species_key.len() > 128
            || !unique.insert(&s.species_key)
            || !(0.000001..=1e6).contains(&s.weight)
            || !(0.01..=100.).contains(&s.planting_crown_m)
            || !(s.planting_crown_m..=100.).contains(&s.mature_crown_m)
            || !(0. ..=100.).contains(&s.minimum_spacing_m)
        {
            return Err(LivingError::Invalid(
                "состав, вес или размер растения".into(),
            ));
        }
    }
    let mut max_radius = input
        .species
        .iter()
        .map(|s| radius(s, input.recipe.footprint_policy))
        .fold(0., f64::max);
    for o in &input.occupied {
        if !o.position.finite() || !(0. ..=100.).contains(&o.radius_m) {
            return Err(LivingError::Invalid("занятая посадка".into()));
        }
        max_radius = max_radius.max(o.radius_m)
    }
    let size = (2. * max_radius)
        .max(input.recipe.spacing_m)
        .max(
            input
                .species
                .iter()
                .map(|s| s.minimum_spacing_m)
                .fold(0., f64::max),
        )
        .max(0.05);
    let mut protected: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for o in &input.occupied {
        protected
            .entry(bin(o.position, input.recipe.origin, size)?)
            .or_default()
            .push(Occupancy {
                position: o.position,
                radius: o.radius_m,
                spacing: 0.,
            })
    }
    let mut exclusions = vec![];
    for d in &input.exclusions {
        let d = d
            .canonicalized()
            .map_err(|e| LivingError::Geometry(e.to_string()))?;
        for r in d.regions {
            exclusions.push((bounds(&r), r));
        }
    }
    let tin = input
        .terrain
        .build()
        .map_err(|e| LivingError::Geometry(e.to_string()))?;
    let mut edges = BTreeMap::new();
    for t in &tin.triangles {
        for mut e in [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]] {
            e.sort_unstable();
            *edges.entry(e).or_insert(0u8) += 1;
        }
    }
    let hull = edges
        .into_iter()
        .filter(|(_, n)| *n == 1)
        .map(|(e, _)| e.map(|i| tin.samples[i].at))
        .collect();
    let area_m2 = domain.area_m2();
    let total_weight = input.species.iter().map(|s| s.weight).sum();
    let mut b = Build {
        input,
        limits,
        cancel,
        domain,
        tin,
        hull,
        exclusions,
        protected,
        placed: BTreeMap::new(),
        bin_size: size,
        total_weight,
        checks: 0,
        result: PlantingResult {
            accepted: vec![],
            rejected_counts: BTreeMap::new(),
            rejected_examples: vec![],
            examined: 0,
            area_m2,
        },
    };
    let r = &input.recipe;
    match r.pattern {
        PlacementPattern::Rows | PlacementPattern::Staggered | PlacementPattern::Organic => {
            let (s, c) = r.rotation_deg.rem_euclid(360.).to_radians().sin_cos();
            let local = |p: Point2| {
                let x = p.x - r.origin.x;
                let y = p.y - r.origin.y;
                Point2::new(x * c + y * s, -x * s + y * c)
            };
            let w = r.spacing_m;
            let h = if r.pattern == PlacementPattern::Staggered {
                w * 3f64.sqrt() * 0.5
            } else {
                w
            };
            let mut bb = [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ];
            for p in b.domain.regions.iter().flat_map(|r| &r.outer) {
                let p = local(*p);
                bb = [
                    bb[0].min(p.x),
                    bb[1].min(p.y),
                    bb[2].max(p.x),
                    bb[3].max(p.y),
                ]
            }
            let a = bin(Point2::new(bb[0] / w, bb[1] / h), Point2::default(), 1.)?;
            let z = bin(Point2::new(bb[2] / w, bb[3] / h), Point2::default(), 1.)?;
            let cells = (z.0 - a.0 + 3)
                .checked_mul(z.1 - a.1 + 3)
                .ok_or(LivingError::Budget)?;
            if cells > limits.max_candidates as i64 {
                return Err(LivingError::Budget);
            }
            for row in a.1 - 1..=z.1 + 1 {
                for col in a.0 - 1..=z.0 + 1 {
                    let k = PlantCandidateKey {
                        row,
                        column: col,
                        part: 0,
                    };
                    let dx = if r.pattern == PlacementPattern::Organic {
                        (rand(r.seed, k, 2) - 0.5) * 0.8
                    } else {
                        0.
                    };
                    let dy = if r.pattern == PlacementPattern::Organic {
                        (rand(r.seed, k, 3) - 0.5) * 0.8
                    } else {
                        0.
                    };
                    let x = (col as f64
                        + dx
                        + if r.pattern == PlacementPattern::Staggered && row.rem_euclid(2) == 1 {
                            0.5
                        } else {
                            0.
                        })
                        * w;
                    let y = (row as f64 + dy) * h;
                    let p = r.origin.offset(x * c - y * s, x * s + y * c);
                    b.candidate(k, p, rand(r.seed, k, 4) * 360.)?
                }
            }
        }
        PlacementPattern::Hedge | PlacementPattern::Brush if input.guide.is_some() => {
            let path = input.guide.clone().expect("guide");
            let mut hl = hardscape::WorkLimits::default();
            hl.max_array = limits.max_candidates.min(hl.max_array);
            let poses = hardscape::station_array(
                &hardscape::StationArrayInput {
                    path,
                    spacing_m: r.spacing_m,
                    start_m: 0.,
                    end_offset_m: 0.,
                    lateral_m: 0.,
                    yaw_offset_deg: r.rotation_deg,
                    align_tangent: true,
                    width_m: 0.01,
                    depth_m: 0.01,
                    domain: None,
                    exclusions: vec![],
                    terrain: None,
                },
                hl,
                cancel,
            )
            .map_err(|e| LivingError::Geometry(e.to_string()))?;
            for p in poses {
                b.candidate(
                    PlantCandidateKey {
                        row: 0,
                        column: i64::from(p.index),
                        part: 1,
                    },
                    p.position,
                    p.yaw_deg,
                )?
            }
        }
        PlacementPattern::Brush | PlacementPattern::Single => {
            if input.points.is_empty()
                || input.points.len() > limits.max_candidates
                || input.points.iter().any(|p| !p.finite())
                || (r.pattern == PlacementPattern::Single && input.points.len() != 1)
            {
                return Err(LivingError::Invalid(
                    "точки кисти или одиночная посадка".into(),
                ));
            }
            for (i, p) in input.points.iter().enumerate() {
                b.candidate(
                    PlantCandidateKey {
                        row: 0,
                        column: i as i64,
                        part: 2,
                    },
                    *p,
                    r.rotation_deg,
                )?
            }
        }
        PlacementPattern::Hedge => {
            return Err(LivingError::Invalid(
                "выберите авторскую кривую изгороди".into(),
            ));
        }
    }
    Ok(b.result)
}
