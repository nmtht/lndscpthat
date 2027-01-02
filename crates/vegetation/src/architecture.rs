//! Explicit authored procedural forms, not calibrated botanical predictions.
use super::*;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchitectureForm {
    #[default]
    Broadleaf,
    Conifer,
    Shrub,
    Herbaceous,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrownForm {
    #[default]
    Oval,
    Conical,
    Columnar,
    Umbrella,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhenologyKind {
    #[default]
    Deciduous,
    Evergreen,
    Herbaceous,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchitectureRecipe {
    pub form: ArchitectureForm,
    pub crown: CrownForm,
    pub stem_count: u16,
    pub primary_branches: u16,
    pub secondary_branches: u16,
    pub branch_angle_deg: f64,
    pub clear_trunk_fraction: f64,
    pub taper: f64,
    pub asymmetry: f64,
    pub leaf_size_m: f64,
    pub leaf_density: f64,
    pub seed: u64,
}
impl Default for ArchitectureRecipe {
    fn default() -> Self {
        Self::preset(ArchitectureForm::Broadleaf)
    }
}
impl ArchitectureRecipe {
    pub fn preset(form: ArchitectureForm) -> Self {
        let (
            crown,
            stem_count,
            primary_branches,
            secondary_branches,
            branch_angle_deg,
            clear_trunk_fraction,
            leaf_size_m,
        ) = match form {
            ArchitectureForm::Broadleaf => (CrownForm::Oval, 1, 22, 4, 28., 0.25, 0.20),
            ArchitectureForm::Conifer => (CrownForm::Conical, 1, 40, 3, 8., 0.12, 0.18),
            ArchitectureForm::Shrub => (CrownForm::Oval, 7, 5, 3, 32., 0.04, 0.11),
            ArchitectureForm::Herbaceous => (CrownForm::Umbrella, 9, 3, 1, 42., 0.03, 0.14),
        };
        Self {
            form,
            crown,
            stem_count,
            primary_branches,
            secondary_branches,
            branch_angle_deg,
            clear_trunk_fraction,
            taper: 0.8,
            asymmetry: 0.25,
            leaf_size_m,
            leaf_density: 0.8,
            seed: 42,
        }
    }
    pub fn validate(&self) -> LivingResult<()> {
        if !(1..=24).contains(&self.stem_count)
            || !(1..=64).contains(&self.primary_branches)
            || self.secondary_branches > 12
            || !(0. ..=75.).contains(&self.branch_angle_deg)
            || !(0. ..=0.7).contains(&self.clear_trunk_fraction)
            || !(0.1..=1.).contains(&self.taper)
            || !(0. ..=1.).contains(&self.asymmetry)
            || !(0.01..=1.).contains(&self.leaf_size_m)
            || !(0. ..=1.).contains(&self.leaf_density)
        {
            return Err(LivingError::Invalid(
                "стволы, ветви, угол, крона или листья".into(),
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrowthSpec {
    pub planting_height_m: f64,
    pub planting_crown_m: f64,
    pub mature_height_m: f64,
    pub mature_crown_m: f64,
    pub growth_years: u16,
    pub age_years: f64,
}
impl GrowthSpec {
    pub fn validate(&self) -> LivingResult<()> {
        if [
            self.planting_height_m,
            self.planting_crown_m,
            self.mature_height_m,
            self.mature_crown_m,
        ]
        .into_iter()
        .any(|v| !(0.03..=100.).contains(&v))
            || self.mature_height_m < self.planting_height_m
            || self.mature_crown_m < self.planting_crown_m
            || !(1..=500).contains(&self.growth_years)
            || !(0. ..=500.).contains(&self.age_years)
        {
            return Err(LivingError::Invalid(
                "посадочные/зрелые габариты и возраст".into(),
            ));
        }
        Ok(())
    }
    pub fn dimensions(&self) -> LivingResult<[f64; 2]> {
        self.validate()?;
        let t = smooth(self.age_years / f64::from(self.growth_years));
        Ok([
            self.planting_height_m + (self.mature_height_m - self.planting_height_m) * t,
            self.planting_crown_m + (self.mature_crown_m - self.planting_crown_m) * t,
        ])
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhenologyRecipe {
    pub kind: PhenologyKind,
    pub leaf_on_start: u16,
    pub leaf_on_end: u16,
    pub autumn_start: u16,
    pub leaf_off_end: u16,
    pub bloom_start: Option<u16>,
    pub bloom_end: Option<u16>,
}
impl Default for PhenologyRecipe {
    fn default() -> Self {
        Self {
            kind: PhenologyKind::Deciduous,
            leaf_on_start: 83,
            leaf_on_end: 142,
            autumn_start: 237,
            leaf_off_end: 329,
            bloom_start: None,
            bloom_end: None,
        }
    }
}
impl PhenologyRecipe {
    pub fn preset(form: ArchitectureForm) -> Self {
        match form {
            ArchitectureForm::Conifer => Self {
                kind: PhenologyKind::Evergreen,
                ..Default::default()
            },
            ArchitectureForm::Herbaceous => Self {
                kind: PhenologyKind::Herbaceous,
                bloom_start: Some(145),
                bloom_end: Some(230),
                ..Default::default()
            },
            _ => Self::default(),
        }
    }
    pub fn validate(&self) -> LivingResult<()> {
        if !(self.leaf_on_start < self.leaf_on_end
            && self.leaf_on_end <= self.autumn_start
            && self.autumn_start < self.leaf_off_end
            && self.leaf_off_end < 365)
            || !match (self.bloom_start, self.bloom_end) {
                (None, None) => true,
                (Some(a), Some(b)) => a < b && b < 365,
                _ => false,
            }
        {
            return Err(LivingError::Invalid("дни сезонности 0–364".into()));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchitectureInput {
    pub recipe: ArchitectureRecipe,
    pub growth: GrowthSpec,
    pub phenology: PhenologyRecipe,
    pub day_of_year: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchKey {
    pub stem: u16,
    pub primary: u16,
    pub secondary: u16,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub key: BranchKey,
    pub parent: Option<BranchKey>,
    pub attach_index: Option<u16>,
    pub points: Vec<[f64; 3]>,
    pub radii_m: Vec<f64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeafKey {
    pub branch: BranchKey,
    pub index: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeafKind {
    Broadleaf,
    Needle,
    Grass,
    Flower,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeafCluster {
    pub key: LeafKey,
    pub position: [f64; 3],
    pub direction: [f64; 3],
    pub side: [f64; 3],
    pub half_width_m: f64,
    pub length_m: f64,
    pub color: [f32; 3],
    pub kind: LeafKind,
    pub active: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantGeometry {
    pub branches: Vec<Branch>,
    pub leaves: Vec<LeafCluster>,
    pub height_m: f64,
    pub crown_m: f64,
    pub bounds_min: [f64; 3],
    pub bounds_max: [f64; 3],
    pub leaf_fraction: f64,
    pub flower_fraction: f64,
}
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn seasonal(p: &PhenologyRecipe, d: u16) -> (f64, f64, f64) {
    let q = f64::from(d);
    let up = smooth((q - f64::from(p.leaf_on_start)) / f64::from(p.leaf_on_end - p.leaf_on_start));
    let down = smooth((q - f64::from(p.autumn_start)) / f64::from(p.leaf_off_end - p.autumn_start));
    let leaf = if p.kind == PhenologyKind::Evergreen {
        1.
    } else {
        up * (1. - down)
    };
    let flower = match (p.bloom_start, p.bloom_end) {
        (Some(a), Some(b)) => {
            let t = (q - f64::from(a)) / f64::from(b - a);
            if !(0. ..=1.).contains(&t) {
                0.
            } else {
                smooth(t * 5.) * smooth((1. - t) * 5.)
            }
        }
        _ => 0.,
    };
    (leaf, down, flower)
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|v| v * s)
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}
fn len(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: [f64; 3]) -> [f64; 3] {
    let l = len(a);
    if l > 1e-12 {
        scale(a, 1. / l)
    } else {
        [0., 1., 0.]
    }
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn radial(a: f64) -> [f64; 3] {
    [a.cos(), 0., a.sin()]
}
fn crown(c: CrownForm, t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    match c {
        CrownForm::Oval => {
            (1. - ((t - 0.38) / 0.78).powi(2)).max(0.).sqrt() * (1. - 0.8 * t.powf(3.))
        }
        CrownForm::Conical => (1. - t).powf(0.83).max(0.08),
        CrownForm::Columnar => 0.46 + 0.5 * (std::f64::consts::PI * t).sin().max(0.).powf(0.5),
        CrownForm::Umbrella => (0.28 + 0.72 * smooth(t * 2.5)) * (1. - 0.65 * t.powf(4.)),
    }
}
fn rnd(seed: u64, k: BranchKey, stream: u64) -> f64 {
    living_rng(
        seed,
        &[
            u64::from(k.stem),
            u64::from(k.primary),
            u64::from(k.secondary),
            stream,
        ],
    )
}
fn branch(
    key: BranchKey,
    parent: Option<(BranchKey, usize)>,
    points: Vec<[f64; 3]>,
    radius: f64,
    taper: f64,
) -> Branch {
    let n = points.len();
    let radii_m = (0..n)
        .map(|i| radius * (1. - taper * i as f64 / (n - 1) as f64).max(0.04))
        .collect();
    Branch {
        key,
        parent: parent.map(|v| v.0),
        attach_index: parent.map(|v| v.1 as u16),
        points,
        radii_m,
    }
}
fn attach(parent: &Branch, f: f64) -> (usize, [f64; 3], f64) {
    let i = ((parent.points.len() - 1) as f64 * f)
        .round()
        .clamp(1., (parent.points.len() - 2) as f64) as usize;
    (i, parent.points[i], parent.radii_m[i])
}
fn curve(
    start: [f64; 3],
    angle: f64,
    length: f64,
    rise: f64,
    noise: f64,
    steps: usize,
    h: f64,
) -> Vec<[f64; 3]> {
    (0..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            let mut p = add(
                start,
                add(
                    scale(radial(angle), length * t),
                    [0., rise * t * (1.30 - 0.3 * t), 0.],
                ),
            );
            p = add(
                p,
                scale(
                    radial(angle + 1.57),
                    noise * (std::f64::consts::PI * t).sin() * t,
                ),
            );
            p[1] = p[1].clamp(0.0, h * 0.97);
            if i == 0 { start } else { p }
        })
        .collect()
}
fn foliage(
    b: &Branch,
    r: &ArchitectureRecipe,
    phase: (f64, f64, f64),
    out: &mut Vec<LeafCluster>,
    l: LivingLimits,
    c: &hardscape::CancelToken,
    h: f64,
) -> LivingResult<()> {
    if r.leaf_density == 0. {
        return Ok(());
    }
    let kind = match r.form {
        ArchitectureForm::Conifer => LeafKind::Needle,
        ArchitectureForm::Herbaceous => LeafKind::Grass,
        _ => LeafKind::Broadleaf,
    };
    let length = b
        .points
        .windows(2)
        .map(|w| len(sub(w[1], w[0])))
        .sum::<f64>();
    let count = ((length / r.leaf_size_m * 2.2 * r.leaf_density).ceil() as usize).clamp(2, 64);
    for i in 0..count {
        living_check(c)?;
        if out.len() >= l.max_leaves {
            return Err(LivingError::Budget);
        }
        let f = 0.26 + 0.72 * (i as f64 + 0.5) / count as f64;
        let x = f * (b.points.len() - 1) as f64;
        let idx = x.floor() as usize;
        let p = add(
            b.points[idx],
            scale(sub(b.points[idx + 1], b.points[idx]), x - idx as f64),
        );
        let angle = i as f64 * 2.399963229728653 + rnd(r.seed, b.key, 100 + i as u64) * 0.8;
        let direction = unit(add(
            radial(angle),
            [0., 0.25 + rnd(r.seed, b.key, 300 + i as u64) * 0.7, 0.],
        ));
        let side = unit(cross([0., 1., 0.], direction));
        let size = r.leaf_size_m.min(h * 0.22) * (0.75 + 0.5 * rnd(r.seed, b.key, 500 + i as u64));
        let a = phase.1 as f32;
        let color = if kind == LeafKind::Needle {
            [0.13, 0.34, 0.12]
        } else {
            [0.19 + 0.55 * a, 0.48 - 0.12 * a, 0.12 - 0.05 * a]
        };
        out.push(LeafCluster {
            key: LeafKey {
                branch: b.key,
                index: i as u16,
            },
            position: p,
            direction,
            side,
            half_width_m: size * if kind == LeafKind::Needle { 0.22 } else { 0.35 },
            length_m: size,
            color,
            kind,
            active: rnd(r.seed, b.key, 700 + i as u64) < phase.0,
        });
    }
    if r.form == ArchitectureForm::Herbaceous
        && (b.key.secondary > 0 || r.secondary_branches == 0 && b.key.primary > 0)
    {
        if out.len() >= l.max_leaves {
            return Err(LivingError::Budget);
        }
        let s = (r.leaf_size_m * 0.6).min(h * 0.14);
        out.push(LeafCluster {
            key: LeafKey {
                branch: b.key,
                index: 1000,
            },
            position: *b.points.last().expect("branch"),
            direction: [0., 1., 0.],
            side: [1., 0., 0.],
            half_width_m: s,
            length_m: s * 1.3,
            color: [0.84, 0.42, 0.64],
            kind: LeafKind::Flower,
            active: rnd(r.seed, b.key, 999) < phase.2,
        });
    }
    Ok(())
}
fn envelope(branches: &[Branch], leaves: &[LeafCluster]) -> ([f64; 3], [f64; 3]) {
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    let mut include = |p: [f64; 3]| {
        for k in 0..3 {
            mn[k] = mn[k].min(p[k]);
            mx[k] = mx[k].max(p[k])
        }
    };
    for b in branches {
        for (p, r) in b.points.iter().zip(&b.radii_m) {
            include([p[0] - r, (p[1] - r).max(0.), p[2] - r]);
            include([p[0] + r, p[1] + r, p[2] + r]);
        }
    }
    for l in leaves {
        for t in [0., 1.] {
            for s in [-1., 1.] {
                include(add(
                    add(l.position, scale(l.direction, l.length_m * t)),
                    scale(l.side, l.half_width_m * s),
                ));
            }
        }
    }
    (mn, mx)
}
// The authored crown diameter is a conservative disc about the true root,
// not merely an axis-aligned width. Include every swept stem radius and leaf
// corner (including dormant clusters) in the all-season placement envelope.
fn radial_extent(branches: &[Branch], leaves: &[LeafCluster]) -> f64 {
    let mut r: f64 = 0.;
    for b in branches {
        for (p, w) in b.points.iter().zip(&b.radii_m) {
            r = r.max(p[0].hypot(p[2]) + w)
        }
    }
    for l in leaves {
        for t in [0., 1.] {
            for s in [-1., 1.] {
                let p = add(
                    add(l.position, scale(l.direction, l.length_m * t)),
                    scale(l.side, l.half_width_m * s),
                );
                r = r.max(p[0].hypot(p[2]));
            }
        }
    }
    r
}
fn fit(
    branches: &mut [Branch],
    leaves: &mut [LeafCluster],
    h: f64,
    c: f64,
) -> LivingResult<([f64; 3], [f64; 3])> {
    for _ in 0..8 {
        let (_, mx) = envelope(branches, leaves);
        let cw = 2. * radial_extent(branches, leaves);
        if cw <= 0. || mx[1] <= 0. || !cw.is_finite() || !mx[1].is_finite() {
            return Err(LivingError::Geometry("пустая архитектура".into()));
        }
        let xz = c * 0.998 / cw;
        let y = h / mx[1];
        let t = |p: [f64; 3]| [p[0] * xz, p[1] * y, p[2] * xz];
        for b in branches.iter_mut() {
            for p in &mut b.points {
                *p = t(*p)
            }
            for r in &mut b.radii_m {
                *r *= xz.min(y)
            }
        }
        for l in leaves.iter_mut() {
            l.position = t(l.position);
            let d = t(scale(l.direction, l.length_m));
            let s = t(scale(l.side, l.half_width_m));
            l.length_m = len(d);
            l.direction = unit(d);
            let s = sub(s, scale(l.direction, dot(s, l.direction)));
            l.half_width_m = len(s);
            l.side = unit(s);
        }
    }
    let (mn, mx) = envelope(branches, leaves);
    let cw = 2. * radial_extent(branches, leaves);
    if cw > c + 1e-9
        || (cw - c).abs() > c * 0.015
        || (mx[1] - h).abs() > h * 0.015
        || mn[1] < -0.02 * h
    {
        return Err(LivingError::Precision(format!(
            "габариты архитектуры {}×{} вместо {h}×{c}",
            mx[1], cw
        )));
    }
    Ok((mn, mx))
}
pub fn generate_architecture(
    input: &ArchitectureInput,
    l: LivingLimits,
    cancel: &hardscape::CancelToken,
) -> LivingResult<PlantGeometry> {
    l.validate()?;
    living_check(cancel)?;
    input.recipe.validate()?;
    input.phenology.validate()?;
    let [h, c] = input.growth.dimensions()?;
    if input.day_of_year >= 365 {
        return Err(LivingError::Invalid("день года".into()));
    }
    let r = &input.recipe;
    let t = smooth(input.growth.age_years / f64::from(input.growth.growth_years));
    let phase = seasonal(&input.phenology, input.day_of_year);
    let mut branches = vec![];
    let mut leaves = vec![];
    let push = |b: Branch,
                leaf: bool,
                bs: &mut Vec<Branch>,
                ls: &mut Vec<LeafCluster>|
     -> LivingResult<()> {
        living_check(cancel)?;
        if bs.len() >= l.max_branches {
            return Err(LivingError::Budget);
        }
        if b.points.windows(2).any(|w| len(sub(w[1], w[0])) <= 1e-10) {
            return Err(LivingError::Geometry("нулевой сегмент ветви".into()));
        }
        if leaf {
            foliage(&b, r, phase, ls, l, cancel, h)?
        }
        bs.push(b);
        Ok(())
    };
    for stem in 0..r.stem_count {
        let key = BranchKey {
            stem,
            primary: 0,
            secondary: 0,
        };
        let theta = f64::from(stem) * 2.399963229728653 + rnd(r.seed, key, 0) * 0.6;
        let spread = if r.stem_count == 1 {
            c * 0.03 * r.asymmetry
        } else {
            c * 0.24 * (0.6 + rnd(r.seed, key, 1) * 0.4)
        };
        let sh = h
            * (if stem == 0 {
                0.985
            } else {
                0.65 + 0.32 * rnd(r.seed, key, 2)
            });
        let rad = (if r.form == ArchitectureForm::Herbaceous {
            0.008
        } else {
            0.018
        }) * h
            / f64::from(r.stem_count).sqrt();
        let pts = (0..=32)
            .map(|i| {
                let u = i as f64 / 32.;
                let mut p = scale(radial(theta), spread * u * (0.35 + 0.65 * u));
                p[1] = sh * u;
                add(
                    p,
                    scale(
                        radial(theta + 1.57),
                        r.asymmetry * c * 0.025 * (u * 8.).sin() * u,
                    ),
                )
            })
            .collect();
        let trunk = branch(key, None, pts, rad, r.taper);
        let primary = ((f64::from(r.primary_branches) * (0.38 + 0.62 * t)).ceil() as u16).max(1);
        for i in 1..=primary {
            let k = BranchKey {
                stem,
                primary: i,
                secondary: 0,
            };
            let u = f64::from(i - 1) / f64::from(r.primary_branches.max(2) - 1);
            let (idx, start, pr) = attach(
                &trunk,
                r.clear_trunk_fraction + (0.91 - r.clear_trunk_fraction) * u,
            );
            let a =
                theta + f64::from(i) * 2.399963229728653 + (rnd(r.seed, k, 1) - 0.5) * r.asymmetry;
            let reach = c * 0.5 * crown(r.crown, u) * (0.72 + 0.27 * rnd(r.seed, k, 2));
            let rise = (reach * r.branch_angle_deg.to_radians().tan()).min((h - start[1]) * 0.8);
            let b = branch(
                k,
                Some((key, idx)),
                curve(start, a, reach, rise, c * r.asymmetry * 0.04, 8, h),
                (pr * 0.48).min(reach * 0.035),
                r.taper,
            );
            let second = ((f64::from(r.secondary_branches) * (0.45 + 0.55 * t)).ceil() as u16)
                .min(r.secondary_branches);
            for j in 1..=second {
                let sk = BranchKey {
                    stem,
                    primary: i,
                    secondary: j,
                };
                let v = 0.22 + 0.65 * f64::from(j) / f64::from(r.secondary_branches.max(1));
                let (idx, o, pr) = attach(&b, v);
                let angle =
                    a + if j % 2 == 0 { -1. } else { 1. } * (0.55 + rnd(r.seed, sk, 1) * 0.65);
                let length = reach * (0.16 + 0.27 * rnd(r.seed, sk, 2)) * (1. - 0.5 * v);
                let rise = (length * (0.45 + 0.6 * rnd(r.seed, sk, 4))).min((h - o[1]) * 0.7);
                let sb = branch(
                    sk,
                    Some((k, idx)),
                    curve(o, angle, length, rise, c * r.asymmetry * 0.015, 5, h),
                    (pr * 0.48).min(length * 0.035),
                    r.taper,
                );
                push(sb, true, &mut branches, &mut leaves)?;
            }
            push(b, true, &mut branches, &mut leaves)?;
        }
        push(
            trunk,
            r.form == ArchitectureForm::Herbaceous,
            &mut branches,
            &mut leaves,
        )?;
    }
    branches.sort_by_key(|b| b.key);
    leaves.sort_by_key(|l| l.key);
    let (bounds_min, bounds_max) = fit(&mut branches, &mut leaves, h, c)?;
    Ok(PlantGeometry {
        branches,
        leaves,
        height_m: h,
        crown_m: c,
        bounds_min,
        bounds_max,
        leaf_fraction: phase.0,
        flower_fraction: phase.2,
    })
}
