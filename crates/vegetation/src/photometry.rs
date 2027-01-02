//! Preliminary direct-only absolute Type-C photometry. IES intensity in cd,
//! SI distances, physical cosine; no invented emission, near-field clamp,
//! reflected/daylight/weather term or compliance claim.
use super::*;
use asset_format::PhotometryProfile;
use geometry::v2::MultiRegion2;
use terrain::TerrainSource;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhotometricFrame {
    pub origin_xyz: [f64; 3],
    pub c0: [f64; 3],
    pub c90: [f64; 3],
    pub down: [f64; 3],
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: [f64; 3], v: f64) -> [f64; 3] {
    a.map(|x| x * v)
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn finite(a: [f64; 3]) -> bool {
    a.iter().all(|x| x.is_finite())
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// World XY + Z elevation. Rz(yaw) Ry(-pitch) Rx(roll), positive pitch
/// tilts nadir toward C0, positive roll toward C90. C0/C90 explicit.
pub fn photometric_frame(
    origin_xyz: [f64; 3],
    yaw_deg: f64,
    pitch_deg: f64,
    roll_deg: f64,
) -> LivingResult<PhotometricFrame> {
    if !finite(origin_xyz)
        || !yaw_deg.is_finite()
        || !(-180. ..=180.).contains(&pitch_deg)
        || !(-180. ..=180.).contains(&roll_deg)
    {
        return Err(LivingError::Invalid("ось и центр IES".into()));
    }
    let (sy, cy) = yaw_deg.rem_euclid(360.).to_radians().sin_cos();
    let (sp, cp) = (-pitch_deg).to_radians().sin_cos();
    let (sr, cr) = roll_deg.to_radians().sin_cos();
    let r = |[x, y, z]: [f64; 3]| {
        let a = [x, cr * y - sr * z, sr * y + cr * z];
        let b = [cp * a[0] + sp * a[2], a[1], -sp * a[0] + cp * a[2]];
        [cy * b[0] - sy * b[1], sy * b[0] + cy * b[1], b[2]]
    };
    Ok(PhotometricFrame {
        origin_xyz,
        c0: r([1., 0., 0.]),
        c90: r([0., 1., 0.]),
        down: r([0., 0., -1.]),
    })
}
impl PhotometricFrame {
    fn valid(&self) -> bool {
        finite(self.origin_xyz)
            && [self.c0, self.c90, self.down]
                .into_iter()
                .all(|v| finite(v) && (norm(v) - 1.).abs() < 1e-9)
            && dot(self.c0, self.c90).abs() < 1e-9
            && dot(self.c0, self.down).abs() < 1e-9
            && dot(self.c90, self.down).abs() < 1e-9
            && norm(sub(cross(self.c0, self.c90), mul(self.down, -1.))) < 1e-9
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct PhotometricLight {
    pub owner_id: u64,
    pub profile: PhotometryProfile,
    pub frame: PhotometricFrame,
    pub dimmer: f64,
    pub minimum_distance_m: Option<f64>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiverNormal {
    #[default]
    Horizontal,
    Terrain,
}
#[derive(Clone, Debug, PartialEq)]
pub struct LightStudyInput {
    pub domain: MultiRegion2,
    pub terrain: TerrainSource,
    pub origin: Point2,
    pub spacing_m: f64,
    pub normal_mode: ReceiverNormal,
    pub lights: Vec<PhotometricLight>,
    pub terrain_occlusion: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightStatus {
    Known,
    OccludedTerrain,
    RelativeProfile,
    UnsupportedFactors,
    UnknownAngular,
    NearField,
    UnknownNearLimit,
    OutsideTerrain,
    AmbiguousNormal,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightContribution {
    pub owner_id: u64,
    pub status: LightStatus,
    pub lux: Option<f64>,
    pub distance_m: f64,
    pub horizontal_deg: Option<f64>,
    pub vertical_deg: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightSample {
    pub position: Point2,
    pub elevation_m: Option<f64>,
    pub normal_xyz: Option<[f64; 3]>,
    pub lux: Option<f64>,
    pub partial_lux: f64,
    pub contributions: Vec<LightContribution>,
    pub receiver_status: LightStatus,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightStudyResult {
    pub samples: Vec<LightSample>,
    pub complete_count: u64,
    pub incomplete_count: u64,
    pub min_lux: Option<f64>,
    pub max_lux: Option<f64>,
    pub mean_lux: Option<f64>,
}
fn validate_lights(lights: &[PhotometricLight], l: LivingLimits) -> LivingResult<()> {
    if lights.is_empty() || lights.len() > l.max_lights {
        return Err(LivingError::Invalid("набор светильников".into()));
    }
    let mut ids = std::collections::BTreeSet::new();
    for light in lights {
        let p = &light.profile;
        let v = &p.vertical_angles;
        let h = &p.horizontal_angles;
        if !ids.insert(light.owner_id)
            || !light.frame.valid()
            || !(0. ..=1.).contains(&light.dimmer)
            || light
                .minimum_distance_m
                .is_some_and(|d| !(0.001..=10000.).contains(&d))
            || v.len() < 2
            || v.len() > 361
            || h.is_empty()
            || h.len() > 721
            || v.iter().any(|v| !(0. ..=180.).contains(v))
            || h.iter().any(|h| !(0. ..=360.).contains(h))
            || !v.windows(2).all(|w| w[0] < w[1])
            || !h.windows(2).all(|w| w[0] < w[1])
            || h[0] != 0.
            || !matches!(h[h.len() - 1], 0. | 90. | 180. | 360.)
            || v.len().checked_mul(h.len()) != Some(p.candela.len())
            || p.candela
                .iter()
                .any(|x| !x.is_finite() || *x < 0. || !(*x * p.multiplier).is_finite())
            || !p.multiplier.is_finite()
            || p.multiplier <= 0.
            || p.dimensions_m.iter().any(|x| !x.is_finite() || *x < 0.)
            || !p.lumens_per_lamp.is_finite()
            || !p.ballast_factor.is_finite()
            || !p.future_use.is_finite()
        {
            return Err(LivingError::Invalid(
                "неверный проверенный профиль/ось светильника".into(),
            ));
        }
    }
    Ok(())
}
#[derive(Clone, Copy)]
struct Face {
    p: [Point2; 3],
    z: [f64; 3],
    normal: [f64; 3],
    gx: f64,
    gy: f64,
    b: [f64; 4],
}
fn area2(a: Point2, b: Point2, p: Point2) -> f64 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}
impl Face {
    fn new(mut p: [Point2; 3], mut z: [f64; 3]) -> LivingResult<Self> {
        let mut det = area2(p[0], p[1], p[2]);
        if det < 0. {
            p.swap(1, 2);
            z.swap(1, 2);
            det = -det
        }
        if det <= 0. || !det.is_finite() {
            return Err(LivingError::Geometry("вырожденный TIN".into()));
        }
        let gx = ((z[1] - z[0]) * (p[2].y - p[0].y) - (z[2] - z[0]) * (p[1].y - p[0].y)) / det;
        let gy = ((p[1].x - p[0].x) * (z[2] - z[0]) - (p[2].x - p[0].x) * (z[1] - z[0])) / det;
        let n = [-gx, -gy, 1.];
        Ok(Self {
            p,
            z,
            normal: mul(n, 1. / norm(n)),
            gx,
            gy,
            b: p.iter().fold(
                [
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ],
                |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)],
            ),
        })
    }
    fn height(self, p: Point2) -> f64 {
        self.z[0] + self.gx * (p.x - self.p[0].x) + self.gy * (p.y - self.p[0].y)
    }
    fn contains(self, p: Point2) -> bool {
        (0..3).all(|i| area2(self.p[i], self.p[(i + 1) % 3], p) >= -1e-10)
    }
    fn interval(self, a: Point2, b: Point2) -> Option<(f64, f64)> {
        let (mut lo, mut hi) = (0f64, 1f64);
        for i in 0..3 {
            let u = area2(self.p[i], self.p[(i + 1) % 3], a);
            let v = area2(self.p[i], self.p[(i + 1) % 3], b);
            if u < 0. && v < 0. {
                return None;
            }
            if (u < 0.) != (v < 0.) {
                let t = u / (u - v);
                if u < 0. {
                    lo = lo.max(t)
                } else {
                    hi = hi.min(t)
                }
            }
        }
        if hi > lo { Some((lo, hi)) } else { None }
    }
}
fn intersects(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}
struct FaceIndex {
    b: [f64; 4],
    children: Option<(Box<FaceIndex>, Box<FaceIndex>)>,
    ids: Vec<usize>,
}
impl FaceIndex {
    fn build(f: &[Face], mut ids: Vec<usize>) -> Self {
        let b = ids.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |b, i| {
                let q = f[*i].b;
                [
                    b[0].min(q[0]),
                    b[1].min(q[1]),
                    b[2].max(q[2]),
                    b[3].max(q[3]),
                ]
            },
        );
        if ids.len() <= 8 {
            return Self {
                b,
                children: None,
                ids,
            };
        }
        let k = usize::from(b[3] - b[1] > b[2] - b[0]);
        ids.sort_by(|i, j| {
            (f[*i].b[k] + f[*i].b[k + 2])
                .total_cmp(&(f[*j].b[k] + f[*j].b[k + 2]))
                .then(i.cmp(j))
        });
        let rhs = ids.split_off(ids.len() / 2);
        Self {
            b,
            children: Some((Box::new(Self::build(f, ids)), Box::new(Self::build(f, rhs)))),
            ids: vec![],
        }
    }
    fn query(&self, b: [f64; 4], out: &mut Vec<usize>) {
        if !intersects(self.b, b) {
            return;
        }
        if let Some((a, c)) = &self.children {
            a.query(b, out);
            c.query(b, out)
        } else {
            out.extend(&self.ids)
        }
    }
}
struct Surface {
    tin: Tin,
    faces: Vec<Face>,
    index: FaceIndex,
}
impl Surface {
    fn build(src: &TerrainSource) -> LivingResult<Self> {
        if src.samples.len() > 250_000 {
            return Err(LivingError::Budget);
        }
        let tin = src
            .build()
            .map_err(|e| LivingError::Geometry(e.to_string()))?;
        let faces = tin
            .triangles
            .iter()
            .map(|t| {
                Face::new(
                    t.map(|i| tin.samples[i].at),
                    t.map(|i| tin.samples[i].elevation),
                )
            })
            .collect::<LivingResult<Vec<_>>>()?;
        let index = FaceIndex::build(&faces, (0..faces.len()).collect());
        Ok(Self { tin, faces, index })
    }
    fn normal(
        &self,
        p: Point2,
        work: &mut usize,
        l: LivingLimits,
        c: &hardscape::CancelToken,
    ) -> LivingResult<Option<[f64; 3]>> {
        let mut ids = vec![];
        self.index.query([p.x, p.y, p.x, p.y], &mut ids);
        living_budget(work, ids.len(), l, c)?;
        let mut normal = None;
        for i in ids {
            let f = self.faces[i];
            if f.contains(p) {
                if normal.is_some_and(|n| norm(sub(n, f.normal)) > 1e-8) {
                    return Ok(None);
                }
                normal = Some(f.normal);
            }
        }
        Ok(normal)
    }
    fn blocked(
        &self,
        a: [f64; 3],
        b: [f64; 3],
        work: &mut usize,
        l: LivingLimits,
        c: &hardscape::CancelToken,
    ) -> LivingResult<Option<bool>> {
        let xy = |p: [f64; 3]| Point2::new(p[0], p[1]);
        let p = xy(a);
        let q = xy(b);
        if self.tin.sample(p).is_none() || self.tin.sample(q).is_none() {
            return Ok(None);
        }
        let mut ids = vec![];
        self.index.query(
            [p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y)],
            &mut ids,
        );
        living_budget(work, ids.len(), l, c)?;
        for i in ids {
            let f = self.faces[i];
            if let Some((lo, hi)) = f.interval(p, q) {
                for t in [lo.max(1e-9), hi.min(1. - 1e-9)] {
                    if t <= 0. || t >= 1. || t < lo || t > hi {
                        continue;
                    }
                    let pt = p.offset((q.x - p.x) * t, (q.y - p.y) * t);
                    let dz = a[2] + (b[2] - a[2]) * t - f.height(pt);
                    if dz < -1e-7 {
                        return Ok(Some(true));
                    }
                }
            }
        }
        Ok(Some(false))
    }
}
struct Direct<'a> {
    lights: &'a [PhotometricLight],
    surface: Option<&'a Surface>,
    occlusion: bool,
    limits: LivingLimits,
    cancel: &'a hardscape::CancelToken,
    work: usize,
}
impl Direct<'_> {
    fn sample(&mut self, point: [f64; 3], n: [f64; 3]) -> LivingResult<LightSample> {
        if !finite(point) || !finite(n) || norm(n) <= 1e-12 {
            return Err(LivingError::Invalid("точка/нормаль расчёта".into()));
        }
        let n = mul(n, 1. / norm(n));
        let mut cs = vec![];
        let mut partial = 0.;
        let mut complete = true;
        for light in self.lights {
            living_budget(&mut self.work, 1, self.limits, self.cancel)?;
            let ray = sub(point, light.frame.origin_xyz);
            let d = norm(ray);
            let mut q = LightContribution {
                owner_id: light.owner_id,
                status: LightStatus::Known,
                lux: None,
                distance_m: d,
                horizontal_deg: None,
                vertical_deg: None,
            };
            let profile = &light.profile;
            let opening = profile.dimensions_m.into_iter().fold(0., f64::max);
            let min = light.minimum_distance_m.unwrap_or(0.).max(opening * 5.);
            if profile.lumens_per_lamp != -1. {
                q.status = LightStatus::RelativeProfile
            } else if profile.ballast_factor != 1. || profile.future_use != 1. {
                q.status = LightStatus::UnsupportedFactors
            } else if min == 0. {
                q.status = LightStatus::UnknownNearLimit
            } else if d < min || d <= 0. {
                q.status = LightStatus::NearField
            } else {
                let dir = mul(ray, 1. / d);
                let x = dot(dir, light.frame.c0);
                let y = dot(dir, light.frame.c90);
                let h = y.atan2(x).to_degrees().rem_euclid(360.);
                let v = dot(dir, light.frame.down)
                    .clamp(-1., 1.)
                    .acos()
                    .to_degrees();
                q.horizontal_deg = Some(h);
                q.vertical_deg = Some(v);
                let mut intensity = profile.sample_candela(h, v);
                if x.hypot(y) < 1e-12 {
                    let first = intensity;
                    for hh in &profile.horizontal_angles {
                        if let (Some(a), Some(b)) = (first, profile.sample_candela(*hh, v)) {
                            if (a - b).abs() > 1e-6_f64.max(a.abs() * 1e-6) {
                                intensity = None;
                                break;
                            }
                        } else {
                            intensity = None;
                            break;
                        }
                    }
                }
                if let Some(i) = intensity {
                    let occl = if self.occlusion {
                        self.surface.expect("validated surface").blocked(
                            light.frame.origin_xyz,
                            point,
                            &mut self.work,
                            self.limits,
                            self.cancel,
                        )?
                    } else {
                        Some(false)
                    };
                    match occl {
                        Some(true) => {
                            q.status = LightStatus::OccludedTerrain;
                            q.lux = Some(0.)
                        }
                        Some(false) => {
                            let e = i * light.dimmer * dot(n, mul(dir, -1.)).max(0.) / (d * d);
                            if !e.is_finite() {
                                return Err(LivingError::Precision(
                                    "не конечная освещённость".into(),
                                ));
                            }
                            q.lux = Some(e)
                        }
                        None => q.status = LightStatus::OutsideTerrain,
                    }
                } else {
                    q.status = LightStatus::UnknownAngular
                }
            }
            if let Some(e) = q.lux {
                partial += e
            } else {
                complete = false
            }
            cs.push(q);
        }
        if !partial.is_finite() {
            return Err(LivingError::Precision(
                "не конечная сумма освещённости".into(),
            ));
        }
        Ok(LightSample {
            position: Point2::new(point[0], point[1]),
            elevation_m: Some(point[2]),
            normal_xyz: Some(n),
            lux: complete.then_some(partial),
            partial_lux: partial,
            contributions: cs,
            receiver_status: LightStatus::Known,
        })
    }
}
pub fn sample_direct(
    lights: &[PhotometricLight],
    point_xyz: [f64; 3],
    normal_xyz: [f64; 3],
    terrain: Option<&TerrainSource>,
    terrain_occlusion: bool,
    limits: LivingLimits,
    cancel: &hardscape::CancelToken,
) -> LivingResult<LightSample> {
    limits.validate()?;
    validate_lights(lights, limits)?;
    let surface = if terrain_occlusion {
        Some(Surface::build(terrain.ok_or_else(|| {
            LivingError::Invalid("нет TIN для проверки перекрытия".into())
        })?)?)
    } else {
        None
    };
    Direct {
        lights,
        surface: surface.as_ref(),
        occlusion: terrain_occlusion,
        limits,
        cancel,
        work: 0,
    }
    .sample(point_xyz, normal_xyz)
}
fn missing(p: Point2, z: Option<f64>, status: LightStatus) -> LightSample {
    LightSample {
        position: p,
        elevation_m: z,
        normal_xyz: None,
        lux: None,
        partial_lux: 0.,
        contributions: vec![],
        receiver_status: status,
    }
}
pub fn evaluate_light_grid(
    input: &LightStudyInput,
    limits: LivingLimits,
    cancel: &hardscape::CancelToken,
) -> LivingResult<LightStudyResult> {
    limits.validate()?;
    living_check(cancel)?;
    validate_lights(&input.lights, limits)?;
    if !input.origin.finite() || !(0.1..=1000.).contains(&input.spacing_m) {
        return Err(LivingError::Invalid("сетка освещения".into()));
    }
    let domain = input
        .domain
        .canonicalized()
        .map_err(|e| LivingError::Geometry(e.to_string()))?;
    if domain.regions.is_empty() {
        return Err(LivingError::Invalid("область освещения".into()));
    }
    let surface = Surface::build(&input.terrain)?;
    let bb = domain.regions.iter().flat_map(|r| &r.outer).fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)],
    );
    let idx = |p: f64, o: f64| -> LivingResult<i64> {
        let i = ((p - o) / input.spacing_m).floor();
        if !i.is_finite() || i.abs() > 1e12 {
            Err(LivingError::Budget)
        } else {
            Ok(i as i64)
        }
    };
    let x0 = idx(bb[0], input.origin.x)?;
    let y0 = idx(bb[1], input.origin.y)?;
    let x1 = idx(bb[2], input.origin.x)? + 1;
    let y1 = idx(bb[3], input.origin.y)? + 1;
    if (x1 - x0 + 1)
        .checked_mul(y1 - y0 + 1)
        .is_none_or(|n| n > limits.max_candidates as i64)
    {
        return Err(LivingError::Budget);
    }
    let mut direct = Direct {
        lights: &input.lights,
        surface: Some(&surface),
        occlusion: input.terrain_occlusion,
        limits,
        cancel,
        work: 0,
    };
    let mut result = LightStudyResult {
        samples: vec![],
        complete_count: 0,
        incomplete_count: 0,
        min_lux: None,
        max_lux: None,
        mean_lux: None,
    };
    let mut sum = 0.;
    for y in y0..=y1 {
        for x in x0..=x1 {
            living_check(cancel)?;
            let p = input
                .origin
                .offset(x as f64 * input.spacing_m, y as f64 * input.spacing_m);
            if !domain.contains(p) {
                continue;
            }
            if result.samples.len() >= limits.max_samples
                || (result.samples.len() + 1)
                    .checked_mul(input.lights.len())
                    .is_none_or(|n| n > 1_000_000)
            {
                return Err(LivingError::Budget);
            }
            let q = match surface.tin.sample(p) {
                None => missing(p, None, LightStatus::OutsideTerrain),
                Some(s) => {
                    let normal = match input.normal_mode {
                        ReceiverNormal::Horizontal => Some([0., 0., 1.]),
                        ReceiverNormal::Terrain => {
                            surface.normal(p, &mut direct.work, limits, cancel)?
                        }
                    };
                    if let Some(n) = normal {
                        direct.sample([p.x, p.y, s.elevation], n)?
                    } else {
                        missing(p, Some(s.elevation), LightStatus::AmbiguousNormal)
                    }
                }
            };
            if let Some(lux) = q.lux {
                result.complete_count += 1;
                sum += lux;
                result.min_lux = Some(result.min_lux.map_or(lux, |e| e.min(lux)));
                result.max_lux = Some(result.max_lux.map_or(lux, |e| e.max(lux)));
            } else {
                result.incomplete_count += 1
            }
            result.samples.push(q);
        }
    }
    if result.complete_count > 0 {
        result.mean_lux = Some(sum / result.complete_count as f64)
    }
    Ok(result)
}
