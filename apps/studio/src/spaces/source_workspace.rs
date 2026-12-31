//! Vision source-data viewport: read-only file references, exact export and metric overlays.
use bevy::prelude::*;
use geometry::Point2;
use project::{
    Artifact, Crs, EntityId, Project, ReferencePreview, SourceCoordinates, SourceKind, SourceLayer,
    exchange::SourceUnits,
};
use std::{io::Write, path::PathBuf};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CoordinatesChoice {
    #[default]
    Wgs84,
    Metres,
    Millimetres,
}
impl CoordinatesChoice {
    pub fn choices() -> [Self; 3] {
        [Self::Wgs84, Self::Metres, Self::Millimetres]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Wgs84 => "WGS84°",
            Self::Metres => "м проекта",
            Self::Millimetres => "мм проекта",
        }
    }
    fn declared(self, crs: &Crs) -> SourceCoordinates {
        match self {
            Self::Wgs84 => SourceCoordinates::Wgs84,
            Self::Metres => SourceCoordinates::Declared {
                crs: crs.clone(),
                units: SourceUnits::Metres,
            },
            Self::Millimetres => SourceCoordinates::Declared {
                crs: crs.clone(),
                units: SourceUnits::Millimetres,
            },
        }
    }
}
pub(super) fn kinds() -> [SourceKind; 3] {
    [
        SourceKind::Boundary,
        SourceKind::Buildings,
        SourceKind::Utilities,
    ]
}
pub(super) fn kind_label(k: SourceKind) -> &'static str {
    match k {
        SourceKind::Boundary => "Границы",
        SourceKind::Buildings => "Здания",
        SourceKind::Utilities => "Сети",
    }
}
pub(super) fn layers(p: &Project) -> impl Iterator<Item = (EntityId, &SourceLayer)> {
    p.records().iter().filter_map(|(id, a)| match a {
        Artifact::SourceLayer { layer } => Some((*id, layer)),
        _ => None,
    })
}
/// A matching frame alone is insufficient if origin is too far for the GPU/plan projection.
pub(super) fn overlay_safe(
    layer: &SourceLayer,
    project: &Project,
    preview: &ReferencePreview,
) -> bool {
    layer.overlays(project.crs())
        && preview
            .paths
            .iter()
            .flat_map(|p| &p.points)
            .all(|p| project.frame().to_render(*p, 0.).is_some())
}
pub(super) fn coordinate_label(c: &SourceCoordinates) -> String {
    match c {
        SourceCoordinates::Wgs84 => "WGS84 (EPSG:4326) · градусы".into(),
        SourceCoordinates::Declared { crs, units } => {
            let name = match crs {
                Crs::Local { name } => {
                    if name == "Local metres" {
                        "Локальные метры".into()
                    } else {
                        name.clone()
                    }
                }
                Crs::Projected { authority, code } => format!("{authority}:{code}"),
            };
            format!(
                "{} · исходные {}",
                name,
                match units {
                    SourceUnits::Metres => "м",
                    SourceUnits::Millimetres => "мм",
                }
            )
        }
    }
}
pub(super) fn same_group(a: &SourceCoordinates, b: &SourceCoordinates) -> bool {
    match (a, b) {
        (SourceCoordinates::Wgs84, SourceCoordinates::Wgs84) => true,
        (
            SourceCoordinates::Declared { crs: a, .. },
            SourceCoordinates::Declared { crs: b, .. },
        ) => a == b,
        _ => false,
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SourceState {
    pub open: bool,
    pub selected: Option<EntityId>,
    pub kind: SourceKind,
    pub coordinates: CoordinatesChoice,
    pub page: usize,
    pub pan: Vec2,
    pub zoom: f32,
    pub origin: Point2,
    pub data_ready: bool,
}
impl Default for SourceState {
    fn default() -> Self {
        Self {
            open: false,
            selected: None,
            kind: SourceKind::Boundary,
            coordinates: CoordinatesChoice::Wgs84,
            page: 0,
            pan: Vec2::ZERO,
            zoom: 1.,
            origin: Point2::default(),
            data_ready: false,
        }
    }
}
impl SourceState {
    pub fn group<'a>(&self, p: &'a Project) -> Option<&'a SourceCoordinates> {
        self.selected
            .and_then(|id| match p.record(id) {
                Some(Artifact::SourceLayer { layer }) => Some(&layer.coordinates),
                _ => None,
            })
            .or_else(|| layers(p).next().map(|(_, l)| &l.coordinates))
    }
    pub fn fit(&mut self, p: &Project, size: Vec2) {
        let mut lo = Point2::new(f64::INFINITY, f64::INFINITY);
        let mut hi = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        let group = self.group(p);
        for (_, l) in layers(p)
            .filter(|(_, l)| l.visible && group.is_some_and(|g| same_group(g, &l.coordinates)))
        {
            if let Ok(preview) = l.preview() {
                for q in preview.paths.iter().flat_map(|p| &p.points) {
                    lo.x = lo.x.min(q.x);
                    lo.y = lo.y.min(q.y);
                    hi.x = hi.x.max(q.x);
                    hi.y = hi.y.max(q.y);
                }
            }
        }
        self.data_ready = true;
        self.pan = size * 0.5;
        if !lo.finite() || !hi.finite() {
            self.origin = Point2::default();
            self.zoom = 1.;
            return;
        }
        self.origin = Point2::new(lo.x + (hi.x - lo.x) * 0.5, lo.y + (hi.y - lo.y) * 0.5);
        self.zoom = (((size.x - 80.).max(40.) as f64 / (hi.x - lo.x).max(1e-8))
            .min((size.y - 80.).max(40.) as f64 / (hi.y - lo.y).max(1e-8)))
        .clamp(0.0001, 1e8) as f32;
    }
    pub fn local(&self, q: Point2) -> Vec2 {
        self.pan
            + Vec2::new((q.x - self.origin.x) as f32, -(q.y - self.origin.y) as f32) * self.zoom
    }
    pub fn zoom_at(&mut self, at: Vec2, amt: f32) {
        let before = self.zoom;
        self.zoom = (before * (amt * 0.12).exp()).clamp(0.0001, 1e8);
        self.pan = at - (at - self.pan) * (self.zoom / before);
    }
    pub fn select(&mut self, p: &Project, id: EntityId, size: Vec2) {
        if matches!(p.record(id), Some(Artifact::SourceLayer { .. })) {
            let changed = self.group(p).is_none_or(|before| match p.record(id) {
                Some(Artifact::SourceLayer { layer }) => !same_group(before, &layer.coordinates),
                _ => true,
            });
            self.selected = Some(id);
            if changed || !self.data_ready {
                self.fit(p, size);
            }
        }
    }
    pub fn prune(&mut self, p: &Project) {
        if self
            .selected
            .is_some_and(|id| !matches!(p.record(id), Some(Artifact::SourceLayer { .. })))
        {
            self.selected = None;
            self.data_ready = false;
        }
        self.page = self.page.min(layers(p).count().saturating_sub(3));
    }
}
fn path(s: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(s.trim().trim_matches('"'));
    if p.as_os_str().is_empty() {
        return Err("Укажите путь к GeoJSON".into());
    }
    Ok(p)
}
pub(super) fn import_path(
    s: &str,
    kind: SourceKind,
    coords: CoordinatesChoice,
    p: &Project,
) -> Result<SourceLayer, String> {
    let path = path(s)?;
    let meta = std::fs::metadata(&path).map_err(|e| {
        eprintln!("Source file: {e}");
        "Файл недоступен; проверьте путь".to_owned()
    })?;
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return Err("Нужен файл GeoJSON до 8 МиБ".into());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| {
        eprintln!("Source read: {e}");
        "Не удалось прочитать GeoJSON как UTF-8".to_owned()
    })?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Некорректное имя файла")?
        .to_owned();
    SourceLayer::from_geojson(name, kind, coords.declared(p.crs()), text)
}
pub(super) fn export_path(s: &str, l: &SourceLayer) -> Result<(), String> {
    let path = path(s)?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| {
            eprintln!("Source export path: {e}");
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "Файл уже существует. Выберите новый путь.".to_owned()
            } else {
                "Не удалось создать файл. Проверьте путь и права доступа.".to_owned()
            }
        })?;
    if let Err(e) = f
        .write_all(l.original_geojson.as_bytes())
        .and_then(|_| f.sync_all())
    {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return Err({
            eprintln!("Source export: {e}");
            "Ошибка выгрузки".to_owned()
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_source_file_export_is_exact_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!(
            "lt-source-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let orig = dir.join("source.geojson");
        let dest = dir.join("export.geojson");
        let bytes=b"{\n\"type\":\"Feature\",\"properties\":{\"a\":1},\"geometry\":{\"type\":\"LineString\",\"coordinates\":[[0,0],[30000,20000]]}}\n";
        std::fs::write(&orig, bytes).unwrap();
        let p = Project::new(
            Crs::Local {
                name: "test".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let layer = import_path(
            orig.to_str().unwrap(),
            SourceKind::Utilities,
            CoordinatesChoice::Millimetres,
            &p,
        )
        .unwrap();
        assert_eq!(
            layer.preview().unwrap().paths[0].points[1],
            Point2::new(30., 20.)
        );
        assert!(overlay_safe(&layer, &p, &layer.preview().unwrap()));
        export_path(dest.to_str().unwrap(), &layer).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
        assert!(export_path(dest.to_str().unwrap(), &layer).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
