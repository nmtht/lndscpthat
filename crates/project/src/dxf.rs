//! Small explicit 2D ASCII-DXF interchange spike. Not a general CAD importer.
use crate::Project;
use geometry::{Point2, Shape};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DxfUnits {
    Metres,
    Millimetres,
}
impl DxfUnits {
    fn scale(self) -> f64 {
        match self {
            Self::Metres => 1.0,
            Self::Millimetres => 0.001,
        }
    }
}
#[derive(Debug, PartialEq)]
pub struct DxfImport {
    pub shapes: Vec<Shape>,
    pub warnings: Vec<String>,
    pub source_units: DxfUnits,
}
type Pair<'a> = (i32, &'a str);
fn lookup<'a>(p: &[Pair<'a>], code: i32) -> Option<&'a str> {
    p.iter().find(|q| q.0 == code).map(|q| q.1)
}
fn number(p: &[Pair], code: i32) -> Result<f64, String> {
    lookup(p, code)
        .ok_or_else(|| format!("missing DXF group {code}"))?
        .parse::<f64>()
        .map_err(|_| format!("invalid DXF group {code}"))
        .and_then(|v| {
            if v.is_finite() {
                Ok(v)
            } else {
                Err("non-finite DXF number".into())
            }
        })
}
fn point(p: &[Pair], x: i32, y: i32, s: f64) -> Result<Point2, String> {
    Ok(Point2::new(number(p, x)? * s, number(p, y)? * s))
}

pub fn import_ascii(text: &str, explicit_units: Option<DxfUnits>) -> Result<DxfImport, String> {
    let lines = text.lines().collect::<Vec<_>>();
    if !lines.len().is_multiple_of(2) {
        return Err("incomplete DXF pair".into());
    }
    let mut pairs = Vec::new();
    for a in lines.as_chunks::<2>().0 {
        pairs.push((
            a[0].trim()
                .parse::<i32>()
                .map_err(|_| "invalid group code")?,
            a[1].trim(),
        ));
    }
    let header_units = pairs
        .windows(2)
        .find(|p| p[0] == (9, "$INSUNITS") && p[1].0 == 70)
        .map(|p| p[1].1);
    let units = match header_units {
        Some("6") => DxfUnits::Metres,
        Some("4") => DxfUnits::Millimetres,
        Some("0") | None => {
            explicit_units.ok_or("DXF units missing; specify metres or millimetres explicitly")?
        }
        Some(v) => return Err(format!("unsupported INSUNITS {v}")),
    };
    if explicit_units.is_some_and(|u| u != units) {
        return Err("explicit unit conflicts with DXF header".into());
    }
    let start = pairs
        .windows(2)
        .position(|p| p[0] == (0, "SECTION") && p[1] == (2, "ENTITIES"))
        .ok_or("ENTITIES section missing")?
        + 2;
    let end = pairs[start..]
        .iter()
        .position(|p| *p == (0, "ENDSEC"))
        .ok_or("unterminated ENTITIES section")?
        + start;
    let s = units.scale();
    let mut result = DxfImport {
        shapes: vec![],
        warnings: vec![],
        source_units: units,
    };
    let mut i = start;
    while i < end {
        if pairs[i].0 != 0 {
            return Err("entity must start with group 0".into());
        }
        let kind = pairs[i].1;
        i += 1;
        let begin = i;
        while i < end && pairs[i].0 != 0 {
            i += 1;
        }
        let p = &pairs[begin..i];
        if !matches!(kind, "POINT" | "LINE" | "LWPOLYLINE" | "ARC") {
            result
                .warnings
                .push(format!("Skipped unsupported entity {kind}"));
            continue;
        }
        // Reject nonplanar coordinates or non-default extrusion instead of silently flattening.
        for code in [30, 31, 38, 39, 210, 220] {
            if lookup(p, code).is_some() && number(p, code)?.abs() > 1e-10 {
                return Err(format!("unsupported 3D/elevation group {code}"));
            }
        }
        if lookup(p, 230).is_some() && (number(p, 230)? - 1.0).abs() > 1e-10 {
            return Err("unsupported extrusion normal".into());
        }
        let shape = match kind {
            "POINT" => Shape::Point {
                at: point(p, 10, 20, s)?,
            },
            "LINE" => Shape::Polyline {
                vertices: vec![point(p, 10, 20, s)?, point(p, 11, 21, s)?],
            },
            "LWPOLYLINE" => {
                let mut vertices = Vec::new();
                let mut x = None;
                for &(code, v) in p {
                    match code {
                        10 => {
                            if x.is_some() {
                                return Err("missing vertex Y".into());
                            }
                            x = Some(v.parse::<f64>().map_err(|_| "invalid vertex X")? * s);
                        }
                        20 => {
                            vertices.push(Point2::new(
                                x.take().ok_or("missing vertex X")?,
                                v.parse::<f64>().map_err(|_| "invalid vertex Y")? * s,
                            ));
                        }
                        40..=43 => {
                            let v = v.parse::<f64>().map_err(|_| "invalid bulge or width")?;
                            if !v.is_finite() || v.abs() > 1e-10 {
                                return Err("bulged or variable-width polylines unsupported".into());
                            }
                        }
                        _ => {}
                    }
                }
                if x.is_some() {
                    return Err("incomplete vertex".into());
                }
                if let Some(n) = lookup(p, 90)
                    && n.parse::<usize>().map_err(|_| "invalid vertex count")? != vertices.len()
                {
                    return Err("DXF vertex count mismatch".into());
                }
                let closed = lookup(p, 70)
                    .unwrap_or("0")
                    .parse::<u32>()
                    .map_err(|_| "invalid flags")?
                    & 1
                    != 0;
                if closed {
                    Shape::Polygon { vertices }
                } else {
                    Shape::Polyline { vertices }
                }
            }
            "ARC" => {
                let start = number(p, 50)?.to_radians();
                let end = number(p, 51)?.to_radians();
                Shape::Arc {
                    center: point(p, 10, 20, s)?,
                    radius: number(p, 40)? * s,
                    start: start.rem_euclid(std::f64::consts::TAU),
                    sweep: (end - start).rem_euclid(std::f64::consts::TAU),
                }
            }
            _ => unreachable!(),
        };
        shape
            .validate()
            .map_err(|e| format!("invalid {kind}: {e}"))?;
        result.shapes.push(shape);
    }
    Ok(result)
}

pub fn export_ascii(project: &Project) -> Result<String, String> {
    let mut out = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    fn pair(out: &mut String, code: i32, value: impl std::fmt::Display) {
        writeln!(out, "{code}\n{value}").expect("String writes are infallible");
    }
    for (_, e) in project.entities() {
        e.shape.validate().map_err(|e| e.to_string())?;
        match &e.shape {
            Shape::Point { at } => {
                pair(&mut out, 0, "POINT");
                pair(&mut out, 8, "0");
                pair(&mut out, 10, at.x);
                pair(&mut out, 20, at.y);
                pair(&mut out, 30, 0);
            }
            Shape::Polyline { vertices } | Shape::Polygon { vertices } => {
                pair(&mut out, 0, "LWPOLYLINE");
                pair(&mut out, 8, "0");
                pair(&mut out, 90, vertices.len());
                pair(
                    &mut out,
                    70,
                    u8::from(matches!(e.shape, Shape::Polygon { .. })),
                );
                for p in vertices {
                    pair(&mut out, 10, p.x);
                    pair(&mut out, 20, p.y);
                }
            }
            Shape::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                if sweep.abs() > std::f64::consts::TAU - 1e-12 {
                    return Err("full circle not supported by this DXF ARC subset".into());
                }
                let (a, b) = if *sweep > 0.0 {
                    (*start, start + sweep)
                } else {
                    (start + sweep, *start)
                };
                pair(&mut out, 0, "ARC");
                pair(&mut out, 8, "0");
                pair(&mut out, 10, center.x);
                pair(&mut out, 20, center.y);
                pair(&mut out, 40, radius);
                pair(&mut out, 50, a.to_degrees().rem_euclid(360.0));
                pair(&mut out, 51, b.to_degrees().rem_euclid(360.0));
            }
        }
    }
    out.push_str("0\nENDSEC\n0\nEOF\n");
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Crs};
    #[test]
    fn roundtrip() {
        let mut p = Project::new(
            Crs::Local {
                name: "fixture".into(),
            },
            Point2::new(500_000.0, 6_000_000.0),
        )
        .unwrap();
        let poly = Shape::Polygon {
            vertices: vec![
                Point2::new(500_000.0, 6_000_000.0),
                Point2::new(500_010.0, 6_000_000.0),
                Point2::new(500_010.0, 6_000_010.0),
            ],
        };
        p.execute(Command::Add(poly.clone())).unwrap();
        let arc = Shape::Arc {
            center: Point2::default(),
            radius: 2.0,
            start: 0.0,
            sweep: std::f64::consts::FRAC_PI_2,
        };
        p.execute(Command::Add(arc)).unwrap();
        let i = import_ascii(&export_ascii(&p).unwrap(), None).unwrap();
        assert_eq!(i.shapes[0], poly);
        let a = i.shapes[1].contour(0.001).unwrap();
        assert!(a[0].distance(Point2::new(2.0, 0.0)) < 1e-8);
        assert!(a.last().unwrap().distance(Point2::new(0.0, 2.0)) < 1e-8);
        assert!(i.warnings.is_empty());
    }
    #[test]
    fn explicit_units() {
        let data = "0\nSECTION\n2\nENTITIES\n0\nPOINT\n10\n1000\n20\n2000\n0\nENDSEC\n0\nEOF\n";
        assert!(import_ascii(data, None).is_err());
        assert_eq!(
            import_ascii(data, Some(DxfUnits::Millimetres))
                .unwrap()
                .shapes,
            vec![Shape::Point {
                at: Point2::new(1.0, 2.0)
            }]
        );
    }
    #[test]
    fn reject_nonplanar() {
        let data = "0\nSECTION\n2\nENTITIES\n0\nPOINT\n10\n1\n20\n2\n30\n3\n0\nENDSEC\n";
        assert!(import_ascii(data, Some(DxfUnits::Metres)).is_err());
    }
}
