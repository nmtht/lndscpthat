//! Reference-only surveyed/source GeoJSON. Original UTF-8 bytes remain untouched in the
//! project; the display paths are derived, never authored CAD entities or engineering topology.
use crate::{
    Crs,
    dwg::{CadUnit, DwgSource},
    exchange::SourceUnits,
};
use geometry::Point2;
use serde::{Deserialize, Serialize};
use serde_json::Value;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_POINTS: usize = 100_000;
const MAX_FEATURES: usize = 10_000;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Boundary,
    Buildings,
    Utilities,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceCoordinates {
    /// RFC7946 WGS84 longitude / latitude degrees. Not a metric CAD overlay.
    Wgs84,
    /// User-declared matching projected or local coordinate frame and explicit source units.
    Declared { crs: Crs, units: SourceUnits },
    /// User-declared common project coordinates; DWG header units are retained in native data.
    Cad { crs: Crs },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLayer {
    pub name: String,
    pub kind: SourceKind,
    pub coordinates: SourceCoordinates,
    pub visible: bool,
    pub original_geojson: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_dwg: Option<Box<DwgSource>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dwg_setup: Option<crate::survey::DwgSetup>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferencePath {
    pub points: Vec<Point2>,
    pub closed: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ReferencePreview {
    pub paths: Vec<ReferencePath>,
    pub features: usize,
    pub coordinates: usize,
    pub roles: Vec<Option<crate::survey::LayerRole>>,
}
impl SourceLayer {
    pub fn from_geojson(
        name: String,
        kind: SourceKind,
        coordinates: SourceCoordinates,
        text: String,
    ) -> Result<Self, String> {
        let layer = Self {
            name,
            kind,
            coordinates,
            visible: true,
            original_geojson: text,
            native_dwg: None,
            dwg_setup: None,
        };
        layer.preview()?;
        Ok(layer)
    }
    pub fn from_dwg(
        name: String,
        kind: SourceKind,
        crs: Crs,
        bytes: &[u8],
        override_units: Option<CadUnit>,
    ) -> Result<Self, String> {
        let native_dwg = DwgSource::from_bytes(bytes, override_units)?;
        let layer = Self {
            name,
            kind,
            coordinates: SourceCoordinates::Cad { crs },
            visible: true,
            original_geojson: String::new(),
            native_dwg: Some(Box::new(native_dwg)),
            dwg_setup: None,
        };
        layer.preview()?;
        Ok(layer)
    }
    pub fn original_bytes(&self) -> Result<Vec<u8>, String> {
        match &self.native_dwg {
            Some(d) => d.original_bytes(),
            None => Ok(self.original_geojson.as_bytes().to_vec()),
        }
    }
    pub fn format(&self) -> &'static str {
        if self.native_dwg.is_some() {
            "DWG"
        } else {
            "GeoJSON"
        }
    }
    /// Overlay is only valid for a declared CRS matching the project's coordinate frame.
    /// Its preview coordinates are normalized to metres, with no reprojection.
    pub fn overlays(&self, project_crs: &Crs) -> bool {
        matches!(&self.coordinates,SourceCoordinates::Declared{crs,..}|SourceCoordinates::Cad{crs} if crs==project_crs)
    }
    pub fn preview(&self) -> Result<ReferencePreview, String> {
        if self.name.trim().is_empty() || self.name.len() > 512 {
            return Err("Укажите имя исходного слоя".into());
        }
        if let SourceCoordinates::Declared { crs, .. } | SourceCoordinates::Cad { crs } =
            &self.coordinates
            && !crs.valid()
        {
            return Err("Не указана система координат источника".into());
        }
        if let Some(dwg) = &self.native_dwg {
            if !self.original_geojson.is_empty()
                || !matches!(self.coordinates, SourceCoordinates::Cad { .. })
            {
                return Err("Неверный тип исходных данных DWG".into());
            }
            dwg.validate()?;
            if let Some(setup) = &self.dwg_setup {
                setup.validate(dwg)?;
            }
            let paths_and_roles = dwg
                .paths
                .iter()
                .filter(|p| {
                    !p.hidden
                        && self
                            .dwg_setup
                            .as_ref()
                            .is_none_or(|s| s.visible(&p.effective_layer))
                })
                .map(|p| {
                    let mut path = p.geometry.clone();
                    if let Some(setup) = &self.dwg_setup {
                        for point in &mut path.points {
                            *point = setup.align_xy(*point);
                        }
                    }
                    (
                        path,
                        self.dwg_setup
                            .as_ref()
                            .map(|s| s.rule(&p.effective_layer).role),
                    )
                })
                .collect::<Vec<_>>();
            let (paths, roles): (Vec<_>, Vec<_>) = paths_and_roles.into_iter().unzip();
            if paths.iter().flat_map(|p| &p.points).any(|p| !p.finite()) {
                return Err("Совмещение даёт недопустимые координаты".into());
            }
            return Ok(ReferencePreview {
                coordinates: paths.iter().map(|p| p.points.len()).sum(),
                features: dwg.report.model_entities,
                paths,
                roles,
            });
        }
        if self.dwg_setup.is_some() || matches!(self.coordinates, SourceCoordinates::Cad { .. }) {
            return Err("Не сохранён исходный DWG".into());
        }
        if self.original_geojson.len() > MAX_BYTES {
            return Err("GeoJSON больше 8 МиБ; разбейте исходный слой".into());
        }
        let root: Value =
            serde_json::from_str(self.original_geojson.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("Ошибка JSON: строка {}, столбец {}", e.line(), e.column()))?;
        if self.coordinates == SourceCoordinates::Wgs84
            && root.get("crs").is_some_and(|c| !c.is_null())
        {
            return Err("GeoJSON содержит устаревшее поле crs. Явно объявите систему источника; перепроецирование не выполняется.".into());
        }
        let mut builder = Builder {
            mode: &self.coordinates,
            paths: vec![],
            features: 0,
            total: 0,
        };
        match ty(&root)? {
            "FeatureCollection" => {
                let fs = array(&root, "features")?;
                if fs.len() > MAX_FEATURES {
                    return Err("Больше 10 000 объектов в исходном слое".into());
                }
                for f in fs {
                    builder.feature(f)?;
                }
            }
            "Feature" => builder.feature(&root)?,
            _ => {
                builder.geometry(&root, 0)?;
                builder.features = 1;
            }
        }
        if builder.paths.is_empty() {
            return Err("Исходный слой не содержит геометрии для просмотра".into());
        }
        Ok(ReferencePreview {
            roles: vec![None; builder.paths.len()],
            paths: builder.paths,
            features: builder.features,
            coordinates: builder.total,
        })
    }
    pub(super) fn valid(&self) -> bool {
        self.preview().is_ok()
    }
    pub(super) fn same_source(&self, other: &Self) -> bool {
        self.name == other.name
            && self.kind == other.kind
            && self.coordinates == other.coordinates
            && self.original_geojson == other.original_geojson
            && self.native_dwg == other.native_dwg
    }
}
fn ty(v: &Value) -> Result<&str, String> {
    v.get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "Нет типа GeoJSON".into())
}
fn array<'a>(v: &'a Value, key: &str) -> Result<&'a [Value], String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("GeoJSON: отсутствует массив {key}"))
}
fn list(v: &Value) -> Result<&[Value], String> {
    v.as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "Неверный массив координат GeoJSON".into())
}
struct Builder<'a> {
    mode: &'a SourceCoordinates,
    paths: Vec<ReferencePath>,
    features: usize,
    total: usize,
}
impl Builder<'_> {
    fn pos(&mut self, v: &Value) -> Result<Point2, String> {
        let a = list(v)?;
        if a.len() < 2 || a.len() > 4 || a.iter().any(|n| !n.as_f64().is_some_and(f64::is_finite)) {
            return Err("Неверная координата GeoJSON".into());
        }
        let (x, y) = (a[0].as_f64().unwrap(), a[1].as_f64().unwrap());
        self.total += 1;
        if self.total > MAX_POINTS {
            return Err("Больше 100 000 исходных координат; разбейте слой".into());
        }
        let scale = match self.mode {
            SourceCoordinates::Wgs84 => {
                if !(-180. ..=180.).contains(&x) || !(-90. ..=90.).contains(&y) {
                    return Err(
                        "WGS84: долгота/широта вне допустимого диапазона; проверьте CRS источника"
                            .into(),
                    );
                }
                1.
            }
            SourceCoordinates::Declared {
                units: SourceUnits::Metres,
                ..
            } => 1.,
            SourceCoordinates::Declared {
                units: SourceUnits::Millimetres,
                ..
            } => 0.001,
            SourceCoordinates::Cad { .. } => {
                return Err("Для GeoJSON выберите другие координаты".into());
            }
        };
        let p = Point2::new(x * scale, y * scale);
        if !p.finite() {
            return Err("Неверная координата источника".into());
        }
        Ok(p)
    }
    fn path(&mut self, v: &Value, closed: bool) -> Result<(), String> {
        let a = list(v)?;
        let min = if closed { 4 } else { 2 };
        if a.len() < min {
            return Err("Недостаточно вершин GeoJSON".into());
        }
        let mut points = a
            .iter()
            .map(|q| self.pos(q))
            .collect::<Result<Vec<_>, _>>()?;
        if closed {
            if points.first() != points.last() {
                return Err("Кольцо GeoJSON не замкнуто".into());
            }
            points.pop();
        }
        self.paths.push(ReferencePath { points, closed });
        Ok(())
    }
    fn point(&mut self, v: &Value) -> Result<(), String> {
        let p = self.pos(v)?;
        self.paths.push(ReferencePath {
            points: vec![p],
            closed: false,
        });
        Ok(())
    }
    fn polygon(&mut self, v: &Value) -> Result<(), String> {
        let rings = list(v)?;
        if rings.is_empty() {
            return Err("Пустой полигон GeoJSON".into());
        }
        for ring in rings {
            self.path(ring, true)?;
        }
        Ok(())
    }
    fn feature(&mut self, f: &Value) -> Result<(), String> {
        if ty(f)? != "Feature" {
            return Err("FeatureCollection содержит не Feature".into());
        }
        self.features += 1;
        let geom = f.get("geometry").ok_or("Feature без geometry")?;
        if !geom.is_null() {
            self.geometry(geom, 0)?
        }
        Ok(())
    }
    fn geometry(&mut self, v: &Value, depth: usize) -> Result<(), String> {
        if depth > 8 {
            return Err("Слишком глубокая GeometryCollection".into());
        }
        let kind = ty(v)?;
        if kind == "GeometryCollection" {
            for g in array(v, "geometries")? {
                self.geometry(g, depth + 1)?;
            }
            return Ok(());
        }
        let c = v.get("coordinates").ok_or("GeoJSON без coordinates")?;
        match kind {
            "Point" => self.point(c)?,
            "MultiPoint" => {
                for p in list(c)? {
                    self.point(p)?;
                }
            }
            "LineString" => self.path(c, false)?,
            "MultiLineString" => {
                for p in list(c)? {
                    self.path(p, false)?;
                }
            }
            "Polygon" => self.polygon(c)?,
            "MultiPolygon" => {
                for p in list(c)? {
                    self.polygon(p)?;
                }
            }
            _ => return Err(format!("Неподдерживаемый тип GeoJSON: {kind}")),
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Artifact, Command, Project};
    const DATA: &str = "{\n\"type\":\"FeatureCollection\",\"features\":[{\"type\":\"Feature\",\"properties\":{\"survey\":\"source\"},\"geometry\":{\"type\":\"Polygon\",\"coordinates\":[[[0,0],[30,0],[30,30],[0,30],[0,0]],[[1,1],[2,1],[2,2],[1,2],[1,1]]]}}]}\n";
    #[test]
    fn exact_source_roundtrip_and_schema() {
        let mut p = Project::new(
            Crs::Local {
                name: "site".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let before = p.to_json().unwrap();
        let layer = SourceLayer::from_geojson(
            "source.geojson".into(),
            SourceKind::Boundary,
            SourceCoordinates::Declared {
                crs: p.crs().clone(),
                units: SourceUnits::Metres,
            },
            DATA.into(),
        )
        .unwrap();
        assert_eq!(layer.preview().unwrap().paths.len(), 2);
        assert!(layer.overlays(p.crs()));
        let id = p
            .execute(Command::Append(Artifact::SourceLayer {
                layer: layer.clone(),
            }))
            .unwrap()
            .id;
        let json = p.to_json().unwrap();
        assert!(json.contains("\"schema_version\": 7"));
        assert_eq!(p.shapes().count(), 0);
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
        let mut hidden = layer.clone();
        hidden.visible = false;
        p.execute(Command::ReplaceRecord {
            id,
            item: Artifact::SourceLayer { layer: hidden },
        })
        .unwrap();
        p.undo().unwrap();
        assert_eq!(
            p.record(id),
            Some(&Artifact::SourceLayer {
                layer: layer.clone()
            })
        );
        let mut altered = layer.clone();
        altered.original_geojson.push(' ');
        assert!(
            p.execute(Command::ReplaceRecord {
                id,
                item: Artifact::SourceLayer { layer: altered }
            })
            .is_err()
        );
        p.undo().unwrap();
        assert_eq!(
            p.to_json()
                .unwrap()
                .replace("\"next_id\": 2", "\"next_id\": 1"),
            before
        );
    }
    #[test]
    fn explicit_degrees_vs_project_metres() {
        let crs = Crs::Local {
            name: "site".into(),
        };
        let w = SourceLayer::from_geojson(
            "w.geojson".into(),
            SourceKind::Buildings,
            SourceCoordinates::Wgs84,
            DATA.into(),
        )
        .unwrap();
        assert!(!w.overlays(&crs));
        let g = SourceLayer::from_geojson(
            "mm.geojson".into(),
            SourceKind::Utilities,
            SourceCoordinates::Declared {
                crs: crs.clone(),
                units: SourceUnits::Millimetres,
            },
            DATA.into(),
        )
        .unwrap();
        assert_eq!(
            g.preview().unwrap().paths[0].points[1],
            Point2::new(0.03, 0.)
        );
        assert!(g.overlays(&crs));
        assert!(
            SourceLayer::from_geojson(
                "bad".into(),
                SourceKind::Boundary,
                SourceCoordinates::Wgs84,
                DATA.replace("30,0", "300,0")
            )
            .is_err()
        );
    }
}
