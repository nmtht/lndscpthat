//! Strict site import boundary: ASCII DXF plan + XYZ survey CSV, explicit units and declared common CRS.
use crate::{
    Command, Crs, Project,
    dxf::{self, DxfUnits},
    site::{PathRef, SiteSettings},
};
use geometry::{Point2, Shape};
use procedural::Graph;
use serde::{Deserialize, Serialize};
use terrain::{Sample, TerrainSource};
use vegetation::{PlantKind, ScatterSettings};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceUnits {
    Metres,
    Millimetres,
}
impl SourceUnits {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "m" => Ok(Self::Metres),
            "mm" => Ok(Self::Millimetres),
            _ => Err("units must be m or mm".into()),
        }
    }
    fn scale(self) -> f64 {
        match self {
            Self::Metres => 1.,
            Self::Millimetres => 0.001,
        }
    }
    fn dxf(self) -> DxfUnits {
        match self {
            Self::Metres => DxfUnits::Metres,
            Self::Millimetres => DxfUnits::Millimetres,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRecord {
    pub dxf_name: String,
    pub survey_name: String,
    pub dxf_units: SourceUnits,
    pub survey_units: SourceUnits,
    pub warnings: Vec<String>,
}
pub struct ImportSpec {
    pub dxf_units: SourceUnits,
    pub survey_units: SourceUnits,
    pub crs: Crs,
    pub path_width_m: f64,
    pub dxf_name: String,
    pub survey_name: String,
}
/// CSV has exactly three fields x,y,z and a header. Quoted or locale-specific numeric fields are intentionally unsupported.
pub fn parse_xyz(csv: &str, units: SourceUnits) -> Result<Vec<Sample>, String> {
    let mut lines = csv.lines();
    let header = lines
        .next()
        .ok_or("empty survey CSV")?
        .trim_start_matches('\u{feff}');
    if header.trim() != "x,y,z" {
        return Err("CSV header must be x,y,z".into());
    }
    let mut result = vec![];
    for (index, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
        let [x, y, z] = fields.as_slice() else {
            return Err(format!("CSV line {}: expected three numbers", index + 2));
        };
        let parse = |v: &str| {
            v.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .map(|x| x * units.scale())
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("CSV line {}: invalid coordinate", index + 2))
        };
        result.push(Sample {
            at: Point2::new(parse(x)?, parse(y)?),
            elevation: parse(z)?,
        });
        if result.len() > 1_000_000 {
            return Err("survey exceeds prototype point limit".into());
        }
    }
    if result.len() < 3 {
        return Err("at least three survey points required".into());
    }
    Ok(result)
}
pub fn import_site(dxf_text: &str, csv: &str, spec: ImportSpec) -> Result<Project, String> {
    if !spec.path_width_m.is_finite() || spec.path_width_m <= 0. {
        return Err("path width must be positive metres".into());
    }
    let source = dxf::import_ascii(dxf_text, Some(spec.dxf_units.dxf()))?;
    let polygons = source
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Polygon { vertices } => Some(vertices),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [boundary] = polygons.as_slice() else {
        return Err("site import requires exactly one closed boundary polygon".into());
    };
    let (min, max) = boundary.iter().fold(
        (
            Point2::new(f64::INFINITY, f64::INFINITY),
            Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        ),
        |(lo, hi), p| {
            (
                Point2::new(lo.x.min(p.x), lo.y.min(p.y)),
                Point2::new(hi.x.max(p.x), hi.y.max(p.y)),
            )
        },
    );
    let origin = Point2::new(min.x + (max.x - min.x) * 0.5, min.y + (max.y - min.y) * 0.5);
    let mut model = Project::new(spec.crs, origin).map_err(|e| e.to_string())?;
    let mut boundary_id = None;
    let mut paths = vec![];
    for shape in source.shapes {
        let is_boundary = matches!(shape, Shape::Polygon { .. });
        let is_path = matches!(shape, Shape::Polyline { .. });
        let id = model
            .execute(Command::Add(shape))
            .map_err(|e| e.to_string())?
            .id;
        if is_boundary {
            boundary_id = Some(id);
        }
        if is_path {
            paths.push(PathRef {
                entity: id,
                width: spec.path_width_m,
            });
        }
    }
    if paths.is_empty() {
        return Err("site import requires at least one path axis polyline".into());
    }
    let terrain = TerrainSource {
        samples: parse_xyz(csv, spec.survey_units)?,
        breaklines: vec![],
    };
    let trees = ScatterSettings {
        seed: 42,
        kind: PlantKind::Tree,
        spacing: 4.7,
        density: 0.72,
        max_slope: 45.,
        patches: vec![],
    };
    let grass = ScatterSettings {
        seed: 123,
        kind: PlantKind::Grass,
        spacing: 0.78,
        density: 0.55,
        max_slope: 65.,
        patches: vec![],
    };
    let graph = Some(Graph::for_paths(paths.iter().map(|p| p.entity)));
    model
        .execute(Command::SetSite(Some(Box::new(SiteSettings {
            survey: None,
            terrain,
            boundary: boundary_id.ok_or("boundary missing")?,
            paths,
            trees,
            grass,
            graph,
            import: Some(ImportRecord {
                dxf_name: spec.dxf_name,
                survey_name: spec.survey_name,
                dxf_units: spec.dxf_units,
                survey_units: spec.survey_units,
                warnings: source.warnings,
            }),
        }))))
        .map_err(|e| e.to_string())?;
    Ok(model)
}
pub fn fixture_project() -> Result<Project, String> {
    import_site(
        include_str!("../fixtures/site.dxf"),
        include_str!("../fixtures/survey.csv"),
        ImportSpec {
            dxf_units: SourceUnits::Metres,
            survey_units: SourceUnits::Metres,
            crs: Crs::Projected {
                authority: "EPSG".into(),
                code: "32638".into(),
            },
            path_width_m: 3.2,
            dxf_name: "synthetic-site.dxf".into(),
            survey_name: "synthetic-survey.csv".into(),
        },
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn import_fixture_with_crs_provenance() {
        let p = fixture_project().unwrap();
        let s = p.site().unwrap();
        assert_eq!(p.frame().origin, Point2::new(500000., 6000000.));
        assert_eq!(s.terrain.samples.len(), 441);
        assert!(s.import.as_ref().unwrap().warnings.is_empty());
        let q = Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(p.site(), q.site());
        assert_eq!(
            p.site_snapshot().unwrap().unwrap().trees,
            q.site_snapshot().unwrap().unwrap().trees
        );
    }
    #[test]
    fn csv_units_and_rejection() {
        let rows = parse_xyz(
            "x,y,z\n0,0,500\n1000,0,1000\n0,1000,2000\n",
            SourceUnits::Millimetres,
        )
        .unwrap();
        assert_eq!(
            rows[1],
            Sample {
                at: Point2::new(1., 0.),
                elevation: 1.
            }
        );
        assert!(parse_xyz("x,y,z\n1,2,NaN", SourceUnits::Metres).is_err());
        assert!(parse_xyz("x,y,z\n1,2,3,4", SourceUnits::Metres).is_err());
    }
}
