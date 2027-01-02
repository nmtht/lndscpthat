use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotometryUnits {
    Feet,
    Metres,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PhotometryProfile {
    pub version: String,
    pub header: Vec<String>,
    pub lamp_count: u32,
    pub lumens_per_lamp: f64,
    pub multiplier: f64,
    pub units: PhotometryUnits,
    pub dimensions_m: [f64; 3],
    pub ballast_factor: f64,
    pub future_use: f64,
    pub input_watts: f64,
    pub vertical_angles: Vec<f64>,
    pub horizontal_angles: Vec<f64>,
    /// Raw candela in horizontal-major order, multiplier not baked.
    pub candela: Vec<f64>,
}
impl PhotometryProfile {
    /// Measured distribution after declared candela multiplier; this is not an
    /// illuminance calculation. Unsupported vertical coverage returns None.
    pub fn sample_candela(&self, horizontal_deg: f64, vertical_deg: f64) -> Option<f64> {
        if !horizontal_deg.is_finite() || !vertical_deg.is_finite() {
            return None;
        }
        let v = bracket(&self.vertical_angles, vertical_deg)?;
        let mut h = horizontal_deg.rem_euclid(360.);
        let last = *self.horizontal_angles.last()?;
        if last == 0. {
            h = 0.
        } else if last == 90. {
            h = h.rem_euclid(180.);
            if h > 90. {
                h = 180. - h
            }
        } else if last == 180. && h > 180. {
            h = 360. - h
        }
        let a = bracket(&self.horizontal_angles, h)?;
        let w = self.vertical_angles.len();
        let get = |i: usize, j: usize| self.candela[i * w + j];
        let c0 = get(a.0, v.0) * (1. - v.2) + get(a.0, v.1) * v.2;
        let c1 = get(a.1, v.0) * (1. - v.2) + get(a.1, v.1) * v.2;
        Some((c0 * (1. - a.2) + c1 * a.2) * self.multiplier)
    }
}
fn bracket(xs: &[f64], x: f64) -> Option<(usize, usize, f64)> {
    if x < *xs.first()? || x > *xs.last()? {
        return None;
    }
    let i = xs.partition_point(|v| *v < x);
    if i == 0 || xs[i] == x {
        Some((i, i, 0.))
    } else {
        Some((i - 1, i, (x - xs[i - 1]) / (xs[i] - xs[i - 1])))
    }
}
pub fn parse_ies(bytes: &[u8]) -> Result<PhotometryProfile> {
    if bytes.is_empty() || bytes.len() > 512 * 1024 {
        return Err(err("IES превышен размер"));
    }
    let s = std::str::from_utf8(bytes).map_err(|_| err("IES ожидается текст UTF-8/ASCII"))?;
    let mut lines = s.lines();
    let version = lines.next().ok_or_else(|| err("IES пустой"))?.trim();
    if !["IESNA:LM-63-1995", "IESNA:LM-63-2002", "IES:LM-63-2019"].contains(&version) {
        return Err(err("IES версия не поддерживается (LM-63 1995/2002/2019)"));
    }
    let mut header = vec![];
    loop {
        let l = lines
            .next()
            .ok_or_else(|| err("IES отсутствует TILT"))?
            .trim();
        if l.starts_with("TILT=") {
            if l != "TILT=NONE" {
                return Err(err("IES поддерживает только TILT=NONE"));
            }
            break;
        }
        if header.len() >= 256 || l.len() > 4096 || l.chars().any(|c| c.is_control() && c != '\t') {
            return Err(err("IES заголовок"));
        }
        header.push(l.to_owned());
    }
    let body = lines.collect::<Vec<_>>().join("\n");
    let mut tokens = body
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty());
    fn num<'a>(t: &mut impl Iterator<Item = &'a str>) -> Result<f64> {
        let x = t
            .next()
            .ok_or_else(|| err("IES неполная таблица"))?
            .parse::<f64>()
            .map_err(|_| err("IES неверное число"))?;
        if !x.is_finite() {
            return Err(err("IES не конечное число"));
        }
        Ok(x)
    }
    fn count<'a>(t: &mut impl Iterator<Item = &'a str>, max: u32) -> Result<u32> {
        let x = num(t)?;
        if x.fract() != 0. || x < 1. || x > f64::from(max) {
            return Err(err("IES неверный размер таблицы"));
        }
        Ok(x as u32)
    }
    let lamp_count = count(&mut tokens, 1000)?;
    let lumens_per_lamp = num(&mut tokens)?;
    let multiplier = num(&mut tokens)?;
    if lumens_per_lamp != -1. && lumens_per_lamp < 0. || multiplier <= 0. || multiplier > 1e9 {
        return Err(err("IES lumens/multiplier"));
    }
    let nv = count(&mut tokens, 361)? as usize;
    let nh = count(&mut tokens, 721)? as usize;
    if num(&mut tokens)? != 1. {
        return Err(err("IES только фотометрия Type C"));
    }
    let units = match num(&mut tokens)? {
        1. => PhotometryUnits::Feet,
        2. => PhotometryUnits::Metres,
        _ => return Err(err("IES единицы")),
    };
    let mut dimensions_m = [num(&mut tokens)?, num(&mut tokens)?, num(&mut tokens)?];
    if dimensions_m.iter().any(|x| *x < 0. || *x > 100.) {
        return Err(err("IES сложные формы светящего тела не поддерживаются"));
    }
    if units == PhotometryUnits::Feet {
        for x in &mut dimensions_m {
            *x *= 0.3048
        }
    }
    let ballast_factor = num(&mut tokens)?;
    let future_use = num(&mut tokens)?;
    let input_watts = num(&mut tokens)?;
    if ballast_factor <= 0. || future_use < 0. || input_watts < 0. {
        return Err(err("IES отрицательные паспортные значения"));
    }
    let mut read = |n| (0..n).map(|_| num(&mut tokens)).collect::<Result<Vec<_>>>();
    let vertical_angles = read(nv)?;
    let horizontal_angles = read(nh)?;
    let candela = read(nv * nh)?;
    if tokens.next().is_some() {
        return Err(err("IES лишние значения"));
    }
    if nv < 2
        || !matches!(vertical_angles[0], 0. | 90.)
        || !matches!(vertical_angles[nv - 1], 90. | 180.)
        || vertical_angles.iter().any(|x| !(0. ..=180.).contains(x))
        || !vertical_angles.windows(2).all(|w| w[0] < w[1])
        || horizontal_angles[0] != 0.
        || !matches!(horizontal_angles[nh - 1], 0. | 90. | 180. | 360.)
        || !horizontal_angles.windows(2).all(|w| w[0] < w[1])
        || candela
            .iter()
            .any(|x| *x < 0. || !(*x * multiplier).is_finite() || *x * multiplier > 1e12)
    {
        return Err(err(
            "IES углы, диапазоны, симметрия или candela вне поддерживаемого Type C",
        ));
    }
    if horizontal_angles[nh - 1] == 360.
        && candela[..nv]
            .iter()
            .zip(&candela[(nh - 1) * nv..])
            .any(|(a, b)| (a - b).abs() > 1e-6_f64.max(a.abs() * 1e-5))
    {
        return Err(err("IES значения на 0 и 360° не совпадают"));
    }
    Ok(PhotometryProfile {
        version: version.to_owned(),
        header,
        lamp_count,
        lumens_per_lamp,
        multiplier,
        units,
        dimensions_m,
        ballast_factor,
        future_use,
        input_watts,
        vertical_angles,
        horizontal_angles,
        candela,
    })
}
