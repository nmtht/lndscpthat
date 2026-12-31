//! Vision source-data viewport: read-only file references, exact export and metric overlays.
use bevy::prelude::*;
use geometry::Point2;
use project::{
    Artifact, Crs, EntityId, Project, ReferencePreview, SourceCoordinates, SourceKind, SourceLayer,
    dwg::{CadUnit, MAX_DWG_BYTES},
    exchange::SourceUnits,
};
use std::{io::Write, path::PathBuf};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CoordinatesChoice {
    #[default]
    DwgHeader,
    Wgs84,
    Metres,
    Millimetres,
}
impl CoordinatesChoice {
    pub fn choices() -> [Self; 4] {
        [
            Self::DwgHeader,
            Self::Metres,
            Self::Millimetres,
            Self::Wgs84,
        ]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::DwgHeader => "Из DWG",
            Self::Wgs84 => "WGS84°",
            Self::Metres => "м",
            Self::Millimetres => "мм",
        }
    }
    fn declared(self, crs: &Crs) -> Result<SourceCoordinates, String> {
        Ok(match self {
            Self::DwgHeader => return Err("Для GeoJSON выберите WGS84 или метры/миллиметры".into()),
            Self::Wgs84 => SourceCoordinates::Wgs84,
            Self::Metres => SourceCoordinates::Declared {
                crs: crs.clone(),
                units: SourceUnits::Metres,
            },
            Self::Millimetres => SourceCoordinates::Declared {
                crs: crs.clone(),
                units: SourceUnits::Millimetres,
            },
        })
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
        SourceCoordinates::Cad { crs } => format!("{} · плоскость DWG, метры", crs_label(crs)),
        SourceCoordinates::Declared { crs, units } => {
            let name = crs_label(crs);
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
fn crs_label(crs: &Crs) -> String {
    match crs {
        Crs::Local { name } if name == "Local metres" => "Локальные метры".into(),
        Crs::Local { name } => name.clone(),
        Crs::Projected { authority, code } => format!("{authority}:{code}"),
    }
}
pub(super) fn same_group(a: &SourceCoordinates, b: &SourceCoordinates) -> bool {
    match (a, b) {
        (SourceCoordinates::Wgs84, SourceCoordinates::Wgs84) => true,
        (
            SourceCoordinates::Declared { crs: a, .. } | SourceCoordinates::Cad { crs: a },
            SourceCoordinates::Declared { crs: b, .. } | SourceCoordinates::Cad { crs: b },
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
    pub setup_open: bool,
    pub native_page: usize,
    pub request: Option<Request>,
    pub job_active: bool,
    pub job_epoch: u64,
}
impl Default for SourceState {
    fn default() -> Self {
        Self {
            open: false,
            selected: None,
            kind: SourceKind::Boundary,
            coordinates: CoordinatesChoice::DwgHeader,
            page: 0,
            pan: Vec2::ZERO,
            zoom: 1.,
            origin: Point2::default(),
            data_ready: false,
            setup_open: false,
            native_page: 0,
            request: None,
            job_active: false,
            job_epoch: 0,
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
            self.native_page = 0;
            self.setup_open = false;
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
        return Err("Укажите путь к исходному DWG или GeoJSON".into());
    }
    Ok(p)
}
pub(super) fn import_path(
    s: &str,
    kind: SourceKind,
    coords: CoordinatesChoice,
    p: &Crs,
) -> Result<SourceLayer, String> {
    let path = path(s)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Некорректное имя файла")?
        .to_owned();
    let limit = match ext.as_str() {
        "dwg" => MAX_DWG_BYTES,
        "geojson" | "json" => 8 * 1024 * 1024,
        _ => return Err("Выберите исходный .dwg (или дополнительный .geojson)".into()),
    };
    let meta = std::fs::metadata(&path).map_err(|e| {
        eprintln!("Source file: {e}");
        "Файл недоступен; проверьте путь".to_owned()
    })?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err(format!(
            "Нужен файл {} до {} МиБ",
            ext.to_uppercase(),
            limit / (1024 * 1024)
        ));
    }
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| {
            eprintln!("Source read: {e}");
            "Не удалось прочитать исходный файл".to_owned()
        })?;
    if bytes.len() > limit {
        return Err("Исходный файл превышает лимит".into());
    }
    if ext == "dwg" {
        let override_units = match coords {
            CoordinatesChoice::DwgHeader => None,
            CoordinatesChoice::Metres => Some(CadUnit::Metre),
            CoordinatesChoice::Millimetres => Some(CadUnit::Millimetre),
            CoordinatesChoice::Wgs84 => {
                return Err(
                    "DWG содержит чертёжные координаты. Выберите единицы DWG, м или мм.".into(),
                );
            }
        };
        SourceLayer::from_dwg(name, kind, p.clone(), &bytes, override_units)
    } else {
        let text =
            String::from_utf8(bytes).map_err(|_| "Не удалось прочитать GeoJSON как UTF-8")?;
        SourceLayer::from_geojson(name, kind, coords.declared(p)?, text)
    }
}
pub(super) fn export_path(s: &str, l: &SourceLayer) -> Result<(), String> {
    let path = path(s)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if l.native_dwg.is_some() && !ext.eq_ignore_ascii_case("dwg") {
        return Err("Для выгрузки оригинала DWG укажите путь .dwg".into());
    }
    if l.native_dwg.is_none()
        && !(ext.eq_ignore_ascii_case("geojson") || ext.eq_ignore_ascii_case("json"))
    {
        return Err("Для выгрузки GeoJSON укажите путь .geojson или .json".into());
    }
    let bytes = l.original_bytes()?;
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
    if let Err(e) = f.write_all(&bytes).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return Err({
            eprintln!("Source export: {e}");
            "Ошибка выгрузки".to_owned()
        });
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Request {
    Browse,
    Import {
        path: String,
        kind: SourceKind,
        coordinates: CoordinatesChoice,
    },
}
enum JobResult {
    Browse(Option<PathBuf>),
    Import(Box<Result<SourceLayer, String>>),
}
#[derive(Default)]
pub(super) struct Worker {
    pending: Option<(u64, u64, std::sync::mpsc::Receiver<JobResult>)>,
}
impl Worker {
    pub fn poll(&mut self, editor: &mut super::Editor, state: &mut super::visual::State) {
        use super::visual::TextKind;
        use std::sync::mpsc::TryRecvError;
        if let Some((epoch, load, receiver)) = &self.pending {
            match receiver.try_recv() {
                Ok(result) => {
                    let active = state.source.job_active
                        && *epoch == state.source.job_epoch
                        && *load == editor.load_epoch;
                    self.pending = None;
                    if active {
                        state.source.job_active = false;
                        match result {
                            JobResult::Browse(Some(path)) => {
                                if let Some(edit) = state
                                    .editing
                                    .as_mut()
                                    .filter(|e| e.kind == TextKind::SourceImport)
                                {
                                    if let Some(path) = path.to_str() {
                                        edit.buffer = path.into();
                                        editor.status =
                                            "Проверьте единицы, затем нажмите «Готово»".into();
                                    } else {
                                        editor.status = "Имя файла не представимо в UTF-8".into();
                                    }
                                }
                            }
                            JobResult::Browse(None) => {
                                editor.status =
                                    "Файл не выбран. Можно вставить путь вручную.".into()
                            }
                            JobResult::Import(result) => match *result {
                                Ok(layer) => match state.install_source(editor, layer) {
                                    Ok(()) => (),
                                    Err(e) => editor.status = e,
                                },
                                Err(e) => editor.status = e,
                            },
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    let active = state.source.job_active
                        && *epoch == state.source.job_epoch
                        && *load == editor.load_epoch;
                    self.pending = None;
                    if active {
                        state.source.job_active = false;
                        editor.status = "Операция с файлом завершилась ошибкой".into();
                    }
                }
                Err(TryRecvError::Empty) => (),
            }
        }
        if self.pending.is_none()
            && let Some(request) = state.source.request.take()
        {
            let crs = editor.doc.model.crs().clone();
            let (send, recv) = std::sync::mpsc::channel();
            let epoch = state.source.job_epoch;
            let load = editor.load_epoch;
            std::thread::spawn(move || {
                let result = match request {
                    Request::Browse => JobResult::Browse(
                        rfd::FileDialog::new()
                            .set_title("Выберите исходный DWG")
                            .add_filter("DWG", &["dwg"])
                            .add_filter("GeoJSON", &["geojson", "json"])
                            .pick_file(),
                    ),
                    Request::Import {
                        path,
                        kind,
                        coordinates,
                    } => JobResult::Import(Box::new(import_path(&path, kind, coordinates, &crs))),
                };
                let _ = send.send(result);
            });
            self.pending = Some((epoch, load, recv));
        }
    }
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
            p.crs(),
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
