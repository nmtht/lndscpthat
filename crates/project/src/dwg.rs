//! Read-only native DWG input. Never executes CAD macros, resolves xrefs, or rewrites source bytes.
//! acadrust is pinned and used through its strict, bounded binary reader (MPL-2.0).
use crate::source::ReferencePath;
use acadrust::{CadDocument, DwgReadOptions, DwgReader, entities::EntityType, types::Vector3};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use geometry::Point2;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, f64::consts::TAU, io::Cursor};

pub const MAX_DWG_BYTES: usize = 32 * 1024 * 1024;
const MAX_STROKES: usize = 50_000;
const MAX_POINTS: usize = 200_000;
const MAX_VISITS: usize = 100_000;
const MAX_DEPTH: usize = 16;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CadUnit {
    Millimetre,
    Centimetre,
    Metre,
    Kilometre,
    Inch,
    Foot,
    Yard,
}
impl CadUnit {
    pub fn from_code(code: i16) -> Option<Self> {
        Some(match code {
            1 => Self::Inch,
            2 => Self::Foot,
            4 => Self::Millimetre,
            5 => Self::Centimetre,
            6 => Self::Metre,
            7 => Self::Kilometre,
            10 => Self::Yard,
            _ => return None,
        })
    }
    pub fn metres(self) -> f64 {
        match self {
            Self::Millimetre => 0.001,
            Self::Centimetre => 0.01,
            Self::Metre => 1.,
            Self::Kilometre => 1000.,
            Self::Inch => 0.0254,
            Self::Foot => 0.3048,
            Self::Yard => 0.9144,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Millimetre => "мм",
            Self::Centimetre => "см",
            Self::Metre => "м",
            Self::Kilometre => "км",
            Self::Inch => "дюймы",
            Self::Foot => "футы",
            Self::Yard => "ярды",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DwgLayerInfo {
    pub name: String,
    pub off: bool,
    pub frozen: bool,
    pub locked: bool,
    pub paths: usize,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DwgBlockInfo {
    pub name: String,
    pub base: [f64; 3],
    pub units_code: i16,
    pub xref: bool,
    pub entities: usize,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DwgPath {
    pub source_layer: String,
    pub effective_layer: String,
    pub block_chain: Vec<String>,
    pub hidden: bool,
    pub geometry: ReferencePath,
    /// Original DWG entity handle and enclosing INSERT instances, absent in schema 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub insert_handles: Vec<u64>,
    /// Actual survey Z in metres for POINT and 3D POLYLINE only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survey_z: Option<Vec<f64>>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DwgReport {
    pub model_entities: usize,
    pub source_records: usize,
    pub decoder_skipped: usize,
    pub decoder_diagnostics: usize,
    pub unsupported: BTreeMap<String, usize>,
    pub paths: usize,
    pub points: usize,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DwgSource {
    pub original_base64: String,
    pub version: String,
    pub header_units_code: i16,
    pub input_units: CadUnit,
    pub unit_override: bool,
    pub layers: Vec<DwgLayerInfo>,
    pub blocks: Vec<DwgBlockInfo>,
    pub paths: Vec<DwgPath>,
    pub report: DwgReport,
}
fn magic(bytes: &[u8]) -> Option<&str> {
    let v = std::str::from_utf8(bytes.get(..6)?).ok()?;
    matches!(
        v,
        "AC1009"
            | "AC1012"
            | "AC1014"
            | "AC1015"
            | "AC1018"
            | "AC1021"
            | "AC1024"
            | "AC1027"
            | "AC1032"
    )
    .then_some(v)
}
impl DwgSource {
    pub fn from_bytes(bytes: &[u8], override_units: Option<CadUnit>) -> Result<Self, String> {
        if bytes.len() > MAX_DWG_BYTES {
            return Err("DWG больше 32 МиБ; разбейте исходный чертёж".into());
        }
        let version = magic(bytes)
            .ok_or("Файл не является поддерживаемым бинарным DWG")?
            .to_owned();
        let options = DwgReadOptions {
            max_decompressed_bytes: Some(256 * 1024 * 1024),
            max_section_bytes: Some(128 * 1024 * 1024),
            max_mesh_faces: Some(10_000),
            max_mesh_face_indices: Some(100_000),
            defer_solid_reference_point: true,
            skip_roundtrip_data: true,
            ..Default::default()
        };
        let outcome = std::panic::catch_unwind(|| {
            DwgReader::from_stream_with_options(Cursor::new(bytes), options).read_with_stats()
        })
        .map_err(|_| "Чтение DWG прервано: неверная структура файла".to_owned())?
        .map_err(|e| {
            eprintln!("Native DWG parser: {e}");
            "Не удалось прочитать DWG: неподдерживаемый или повреждённый файл".to_owned()
        })?;
        let doc = outcome.document;
        let stats = outcome.stats;
        if !stats.stream_completed
            || stats.recovery_mode
            || !stats.has_usable_drawing_data()
            || doc.version.as_str() != version
        {
            return Err("Чертёж DWG прочитан не полностью; импорт отменён".into());
        }
        let code = doc.header.insertion_units;
        let declared = CadUnit::from_code(code);
        let units = override_units
            .or(declared)
            .ok_or("В DWG нет поддерживаемых единиц. Укажите метры или миллиметры явно.")?;
        let mut builder = Builder {
            doc: &doc,
            scale: units.metres(),
            paths: vec![],
            points: 0,
            visits: 0,
            unsupported: BTreeMap::new(),
        };
        let mut model_entities = 0;
        for item in doc.model_space_entities() {
            model_entities += 1;
            builder.entity(item, Affine::identity(), &[], &[], None, false)?;
        }
        if builder.paths.is_empty() {
            return Err(
                "В пространстве модели DWG нет поддерживаемой геометрии для просмотра".into(),
            );
        }
        let mut counts = BTreeMap::<String, usize>::new();
        for path in &builder.paths {
            *counts.entry(path.effective_layer.clone()).or_default() += 1;
        }
        let mut layers = doc
            .layers
            .iter()
            .map(|l| DwgLayerInfo {
                name: l.name.clone(),
                off: l.flags.off,
                frozen: l.flags.frozen,
                locked: l.flags.locked,
                paths: counts.remove(&l.name).unwrap_or(0),
            })
            .collect::<Vec<_>>();
        for (name, paths) in counts {
            layers.push(DwgLayerInfo {
                name,
                off: false,
                frozen: false,
                locked: false,
                paths,
            });
        }
        layers.sort_by(|a, b| a.name.cmp(&b.name));
        let mut blocks = doc
            .block_records
            .iter()
            .filter(|b| {
                !b.is_model_space() && !b.name.to_ascii_lowercase().starts_with("*paper_space")
            })
            .map(|b| DwgBlockInfo {
                name: b.name.clone(),
                base: [b.base_point.x, b.base_point.y, b.base_point.z],
                units_code: b.units,
                xref: !b.xref_path.is_empty(),
                entities: b.entity_handles.len(),
            })
            .collect::<Vec<_>>();
        blocks.sort_by(|a, b| a.name.cmp(&b.name));
        let report = DwgReport {
            model_entities,
            source_records: stats.source_records,
            decoder_skipped: stats.skipped_source_records,
            decoder_diagnostics: stats.diagnostics.len(),
            unsupported: builder.unsupported,
            paths: builder.paths.len(),
            points: builder.points,
        };
        let result = Self {
            original_base64: STANDARD.encode(bytes),
            version,
            header_units_code: code,
            input_units: units,
            unit_override: override_units.is_some(),
            layers,
            blocks,
            paths: builder.paths,
            report,
        };
        result.validate()?;
        Ok(result)
    }
    pub fn original_bytes(&self) -> Result<Vec<u8>, String> {
        if self.original_base64.len() > MAX_DWG_BYTES.div_ceil(3) * 4 {
            return Err("Слишком большой исходный DWG".into());
        }
        let bytes = STANDARD
            .decode(&self.original_base64)
            .map_err(|_| "Неверные исходные байты DWG".to_owned())?;
        if bytes.len() > MAX_DWG_BYTES || magic(&bytes) != Some(self.version.as_str()) {
            return Err("Неверный заголовок исходного DWG".into());
        }
        Ok(bytes)
    }
    pub fn validate(&self) -> Result<(), String> {
        self.original_bytes()?;
        if (!self.unit_override
            && CadUnit::from_code(self.header_units_code) != Some(self.input_units))
            || self.paths.is_empty()
            || self.paths.len() > MAX_STROKES
            || self.report.paths != self.paths.len()
            || self.layers.len() > MAX_VISITS
            || self.blocks.len() > MAX_VISITS
        {
            return Err("Неверная метаинформация DWG".into());
        }
        let mut count = 0;
        for path in &self.paths {
            if path.geometry.points.is_empty()
                || path.geometry.points.iter().any(|p| !p.finite())
                || path.block_chain.len() > MAX_DEPTH
                || path.handle == Some(0)
                || (!path.insert_handles.is_empty()
                    && path.insert_handles.len() != path.block_chain.len())
                || path.insert_handles.contains(&0)
                || path.survey_z.as_ref().is_some_and(|z| {
                    z.len() != path.geometry.points.len() || z.iter().any(|v| !v.is_finite())
                })
            {
                return Err("Неверная геометрия просмотра DWG".into());
            }
            count += path.geometry.points.len();
            if count > MAX_POINTS {
                return Err("Превышен лимит геометрии DWG".into());
            }
        }
        if count != self.report.points
            || self
                .blocks
                .iter()
                .any(|b| b.base.iter().any(|v| !v.is_finite()))
        {
            return Err("Неверная геометрия просмотра DWG".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
    sz: f64,
    tz: f64,
}
impl Affine {
    fn identity() -> Self {
        Self {
            a: 1.,
            b: 0.,
            c: 0.,
            d: 1.,
            tx: 0.,
            ty: 0.,
            sz: 1.,
            tz: 0.,
        }
    }
    fn apply(self, p: Point2) -> Point2 {
        Point2::new(
            self.a * p.x + self.b * p.y + self.tx,
            self.c * p.x + self.d * p.y + self.ty,
        )
    }
    fn compose(self, r: Self) -> Self {
        let t = self.apply(Point2::new(r.tx, r.ty));
        Self {
            a: self.a * r.a + self.b * r.c,
            b: self.a * r.b + self.b * r.d,
            c: self.c * r.a + self.d * r.c,
            d: self.c * r.b + self.d * r.d,
            tx: t.x,
            ty: t.y,
            sz: self.sz * r.sz,
            tz: self.sz * r.tz + self.tz,
        }
    }
}
fn xy(v: Vector3) -> Point2 {
    Point2::new(v.x, v.y)
}
fn normal_z(v: Vector3) -> bool {
    v.x.abs() < 1e-8 && v.y.abs() < 1e-8 && (v.z - 1.).abs() < 1e-8
}
fn arc(center: Point2, r: f64, start: f64, sweep: f64) -> Option<Vec<Point2>> {
    if !(r.is_finite()
        && r > 0.
        && start.is_finite()
        && sweep.is_finite()
        && sweep.abs() > 1e-12
        && sweep.abs() <= TAU + 1e-8)
    {
        return None;
    }
    let n = (sweep.abs() / (TAU / 144.)).ceil().max(2.) as usize;
    Some(
        (0..=n)
            .map(|i| {
                let a = start + sweep * i as f64 / n as f64;
                Point2::new(center.x + r * a.cos(), center.y + r * a.sin())
            })
            .collect(),
    )
}
fn polyline(vertices: &[(Point2, f64)], closed: bool) -> Option<Vec<Point2>> {
    if vertices.len() < 2 || vertices.len() > MAX_POINTS {
        return None;
    }
    let mut pts = vec![vertices[0].0];
    for i in 0..vertices.len() - usize::from(!closed) {
        let (a, b) = vertices[i];
        let z = vertices[(i + 1) % vertices.len()].0;
        if !b.is_finite() {
            return None;
        }
        let dx = z.x - a.x;
        let dy = z.y - a.y;
        let chord = dx.hypot(dy);
        if b.abs() > 1e-10 && chord > 1e-12 {
            let sweep = 4. * b.atan();
            let k = (1. - b * b) / (4. * b);
            let center = Point2::new((a.x + z.x) * 0.5 - dy * k, (a.y + z.y) * 0.5 + dx * k);
            let radius = (a.x - center.x).hypot(a.y - center.y);
            let start = (a.y - center.y).atan2(a.x - center.x);
            let mut curve = arc(center, radius, start, sweep)?;
            *curve.last_mut()? = z;
            pts.extend(curve.into_iter().skip(1));
        } else {
            pts.push(z);
        }
        if pts.len() > MAX_POINTS {
            return None;
        }
    }
    if closed {
        pts.pop();
    }
    Some(pts)
}
struct Builder<'a> {
    doc: &'a CadDocument,
    scale: f64,
    paths: Vec<DwgPath>,
    points: usize,
    visits: usize,
    unsupported: BTreeMap<String, usize>,
}
impl Builder<'_> {
    fn skip(&mut self, reason: &str) {
        *self.unsupported.entry(reason.to_owned()).or_default() += 1;
    }
    fn hidden(&self, layer: &str) -> bool {
        self.doc
            .layers
            .get(layer)
            .is_some_and(|l| l.flags.off || l.flags.frozen)
    }
    fn entity(
        &mut self,
        e: &EntityType,
        t: Affine,
        chain: &[String],
        handles: &[u64],
        inherited: Option<&str>,
        parent_hidden: bool,
    ) -> Result<(), String> {
        self.visits += 1;
        if self.visits > MAX_VISITS {
            return Err("Слишком много объектов или вложенных блоков DWG".into());
        }
        let original = e.common().layer.as_str();
        let effective = if original == "0" {
            inherited.unwrap_or(original)
        } else {
            original
        };
        let hidden = parent_hidden || e.common().invisible || self.hidden(effective);
        let shape = match e {
            EntityType::Point(v) => Some((vec![xy(v.location)], false)),
            EntityType::Line(v) => Some((vec![xy(v.start), xy(v.end)], false)),
            EntityType::Circle(v) if normal_z(v.normal) => arc(xy(v.center), v.radius, 0., TAU)
                .map(|mut p| {
                    p.pop();
                    (p, true)
                }),
            EntityType::Arc(v) if normal_z(v.normal) => {
                arc(xy(v.center), v.radius, v.start_angle, v.sweep_angle()).map(|p| (p, false))
            }
            EntityType::LwPolyline(v) if normal_z(v.normal) => polyline(
                &v.vertices
                    .iter()
                    .map(|q| (Point2::new(q.location.x, q.location.y), q.bulge))
                    .collect::<Vec<_>>(),
                v.is_closed,
            )
            .map(|p| (p, v.is_closed)),
            EntityType::Polyline2D(v) if normal_z(v.normal) => polyline(
                &v.vertices
                    .iter()
                    .map(|q| (xy(q.location), q.bulge))
                    .collect::<Vec<_>>(),
                v.is_closed(),
            )
            .map(|p| (p, v.is_closed())),
            EntityType::Polyline(v) => Some((
                v.vertices.iter().map(|q| xy(q.location)).collect(),
                v.is_closed(),
            )),
            EntityType::Polyline3D(v) => Some((
                v.vertices.iter().map(|q| xy(q.position)).collect(),
                v.is_closed(),
            )),
            EntityType::Insert(ins) => {
                let Some(block) = self.doc.block_records.get(&ins.block_name) else {
                    self.skip("INSERT: определение отсутствует");
                    return Ok(());
                };
                if chain.len() >= MAX_DEPTH
                    || chain
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&ins.block_name))
                {
                    self.skip("INSERT: циклический или глубокий блок");
                    return Ok(());
                }
                if !block.xref_path.is_empty() {
                    self.skip("XREF: внешний файл не открывается");
                    return Ok(());
                }
                if !normal_z(ins.normal) || ins.row_count > 1 || ins.column_count > 1 {
                    self.skip("INSERT: массив или наклонная плоскость");
                    return Ok(());
                }
                if !ins.attributes.is_empty() {
                    self.skip("ATTRIB: отображение текста");
                }
                let (sn, cs) = ins.rotation.sin_cos();
                let sx = ins.x_scale();
                let sy = ins.y_scale();
                let a = cs * sx;
                let b = -sn * sy;
                let c = sn * sx;
                let d = cs * sy;
                let local = Affine {
                    a,
                    b,
                    c,
                    d,
                    tx: ins.insert_point.x - a * block.base_point.x - b * block.base_point.y,
                    ty: ins.insert_point.y - c * block.base_point.x - d * block.base_point.y,
                    sz: ins.z_scale(),
                    tz: ins.insert_point.z - ins.z_scale() * block.base_point.z,
                };
                if [a, b, c, d, local.tx, local.ty, local.sz, local.tz]
                    .iter()
                    .any(|n| !n.is_finite())
                    || sx.abs() < 1e-12
                    || sy.abs() < 1e-12
                    || local.sz.abs() < 1e-12
                {
                    self.skip("INSERT: неверная трансформация");
                    return Ok(());
                }
                let mut next = chain.to_vec();
                next.push(ins.block_name.clone());
                let mut next_handles = handles.to_vec();
                next_handles.push(e.common().handle.value());
                for part in self.doc.entities_in_block(&ins.block_name) {
                    self.entity(
                        part,
                        t.compose(local),
                        &next,
                        &next_handles,
                        Some(effective),
                        hidden,
                    )?;
                }
                return Ok(());
            }
            _ => None,
        };
        let Some((mut points, closed)) = shape else {
            self.skip(e.as_entity().entity_type());
            return Ok(());
        };
        if points.is_empty() || closed && points.len() < 3 {
            self.skip("Вырожденная геометрия");
            return Ok(());
        }
        for p in &mut points {
            let q = t.apply(*p);
            *p = Point2::new(q.x * self.scale, q.y * self.scale);
            if !p.finite() {
                return Err("Некорректная координата DWG".into());
            }
        }
        self.points += points.len();
        if self.points > MAX_POINTS || self.paths.len() >= MAX_STROKES {
            return Err("Слишком много геометрии для просмотра DWG; разбейте чертёж".into());
        }
        let survey_z = match e {
            EntityType::Point(v) => Some(vec![v.location.z]),
            EntityType::Polyline3D(v) => Some(v.vertices.iter().map(|q| q.position.z).collect()),
            _ => None,
        }
        .map(|z| {
            z.into_iter()
                .map(|raw| (raw * t.sz + t.tz) * self.scale)
                .collect()
        });
        self.paths.push(DwgPath {
            source_layer: original.to_owned(),
            effective_layer: effective.to_owned(),
            block_chain: chain.to_vec(),
            hidden,
            geometry: ReferencePath { points, closed },
            handle: Some(e.common().handle.value()),
            insert_handles: handles.to_vec(),
            survey_z,
        });
        Ok(())
    }
}

/// Small original technical fixture, built as genuine binary DWG (not renamed DXF).
/// Used by the Studio demo and regression tests; not an authored project.
pub fn demo_dwg() -> Result<Vec<u8>, String> {
    demo_dwg_with_units(4)
}
fn demo_dwg_with_units(unit_code: i16) -> Result<Vec<u8>, String> {
    use acadrust::{
        DwgWriter,
        entities::{Circle, Insert, Line, LwPolyline, LwVertex, Text},
        tables::{BlockRecord, Layer, TableEntry},
        types::{DxfVersion, Vector2},
    };
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    doc.header.insertion_units = unit_code; // explicit drawing units
    for name in ["Граница", "Здания", "Сети", "Скрытый"] {
        let mut l = Layer::new(name);
        l.flags.off = name == "Скрытый";
        doc.layers.add(l).map_err(|e| e.to_string())?;
    }
    let mut perimeter = LwPolyline::from_points(vec![
        Vector2::new(0., 0.),
        Vector2::new(30000., 0.),
        Vector2::new(30000., 20000.),
        Vector2::new(0., 20000.),
    ]);
    perimeter.is_closed = true;
    perimeter.common.layer = "Граница".into();
    doc.add_entity(EntityType::LwPolyline(perimeter))
        .map_err(|e| e.to_string())?;
    let mut block = BlockRecord::new("Павильон");
    let handle = doc.allocate_handle();
    block.set_handle(handle);
    block.block_entity_handle = doc.allocate_handle();
    block.block_end_handle = doc.allocate_handle();
    block.base_point = Vector3::new(1000., 2000., 0.);
    doc.block_records.add(block).map_err(|e| e.to_string())?;
    let mut edge = Line::from_coords(1000., 2000., 0., 2000., 2000., 0.);
    edge.common.owner_handle = handle;
    doc.add_entity(EntityType::Line(edge))
        .map_err(|e| e.to_string())?;
    let mut building = LwPolyline::from_points(vec![
        Vector2::new(1000., 2000.),
        Vector2::new(4000., 2000.),
        Vector2::new(4000., 5000.),
        Vector2::new(1000., 5000.),
    ]);
    building.is_closed = true;
    building.common.owner_handle = handle;
    doc.add_entity(EntityType::LwPolyline(building))
        .map_err(|e| e.to_string())?;
    let mut ins = Insert::new("Павильон", Vector3::new(14000., 5000., 0.)).with_scale(2., 1., 1.);
    ins.rotation = std::f64::consts::FRAC_PI_2;
    ins.common.layer = "Здания".into();
    doc.add_entity(EntityType::Insert(ins))
        .map_err(|e| e.to_string())?;
    let mut net = LwPolyline::new();
    net.vertices = vec![
        LwVertex::with_bulge(Vector2::new(0., 10000.), 0.5),
        LwVertex::from_coords(20000., 10000.),
        LwVertex::from_coords(29000., 16000.),
    ];
    net.common.layer = "Сети".into();
    doc.add_entity(EntityType::LwPolyline(net))
        .map_err(|e| e.to_string())?;
    let mut circle = Circle::from_coords(22000., 15000., 0., 1200.);
    circle.common.layer = "Сети".into();
    doc.add_entity(EntityType::Circle(circle))
        .map_err(|e| e.to_string())?;
    let mut off = Line::from_coords(-100000., -100000., 0., 100000., 100000., 0.);
    off.common.layer = "Скрытый".into();
    doc.add_entity(EntityType::Line(off))
        .map_err(|e| e.to_string())?;
    let mut text = Text::new();
    text.value = "Примечание".into();
    text.insertion_point = Vector3::new(7000., 3000., 0.);
    text.common.layer = "Здания".into();
    doc.add_entity(EntityType::Text(text))
        .map_err(|e| e.to_string())?;
    DwgWriter::write_to_vec(&doc).map_err(|e| e.to_string())
}

/// Controlled surveyed 30×30 m site with global coordinates, real XYZ and a breakline.
pub fn surveyed_dwg() -> Result<Vec<u8>, String> {
    use acadrust::{
        DwgWriter,
        entities::{Insert, LwPolyline, Point, Polyline3D},
        tables::{BlockRecord, Layer, TableEntry},
        types::{DxfVersion, Vector2},
    };
    let mut doc = CadDocument::with_version(DxfVersion::AC1032);
    doc.header.insertion_units = 6;
    for name in ["Граница", "Отметки", "Бровка", "Скрытый"] {
        let mut layer = Layer::new(name);
        layer.flags.off = name == "Скрытый";
        doc.layers.add(layer).map_err(|e| e.to_string())?;
    }
    let xyz =
        |x: f64, y: f64| Vector3::new(500_000. + x, 6_000_000. + y, 100. + 0.02 * x + 0.01 * y);
    let mut outline = LwPolyline::from_points(
        [(0., 0.), (30., 0.), (30., 30.), (0., 30.)]
            .into_iter()
            .map(|(x, y)| {
                let p = xyz(x, y);
                Vector2::new(p.x, p.y)
            })
            .collect(),
    );
    outline.is_closed = true;
    outline.common.layer = "Граница".into();
    doc.add_entity(EntityType::LwPolyline(outline))
        .map_err(|e| e.to_string())?;
    for (x, y) in [(0., 0.), (30., 0.), (30., 30.), (0., 30.), (15., 15.)] {
        let mut point = Point::at(xyz(x, y));
        point.common.layer = "Отметки".into();
        doc.add_entity(EntityType::Point(point))
            .map_err(|e| e.to_string())?;
    }
    let mut line = Polyline3D::from_points(vec![xyz(0., 15.), xyz(15., 15.), xyz(30., 15.)]);
    line.common.layer = "Бровка".into();
    doc.add_entity(EntityType::Polyline3D(line))
        .map_err(|e| e.to_string())?;
    // Two actual INSERT instances preserve source handle and both instance IDs.
    let mut inner = BlockRecord::new("SurveyInner");
    let inner_handle = doc.allocate_handle();
    inner.set_handle(inner_handle);
    inner.block_entity_handle = doc.allocate_handle();
    inner.block_end_handle = doc.allocate_handle();
    doc.block_records.add(inner).map_err(|e| e.to_string())?;
    let mut inner_point = Point::at(Vector3::new(0., 0., 10.));
    inner_point.common.owner_handle = inner_handle;
    doc.add_entity(EntityType::Point(inner_point))
        .map_err(|e| e.to_string())?;
    let mut outer = BlockRecord::new("SurveyOuter");
    let outer_handle = doc.allocate_handle();
    outer.set_handle(outer_handle);
    outer.block_entity_handle = doc.allocate_handle();
    outer.block_end_handle = doc.allocate_handle();
    outer.base_point = Vector3::new(1., 2., 3.);
    doc.block_records.add(outer).map_err(|e| e.to_string())?;
    let mut nested = Insert::new("SurveyInner", Vector3::new(1., 2., 3.)).with_scale(1., 1., 2.);
    nested.common.owner_handle = outer_handle;
    doc.add_entity(EntityType::Insert(nested))
        .map_err(|e| e.to_string())?;
    let mut placed = Insert::new("SurveyOuter", Vector3::new(500015., 6000015., 80.45));
    placed.common.layer = "Отметки".into();
    doc.add_entity(EntityType::Insert(placed))
        .map_err(|e| e.to_string())?;
    let mut hidden = Point::at(Vector3::new(500000., 6000000., 900.));
    hidden.common.layer = "Скрытый".into();
    doc.add_entity(EntityType::Point(hidden))
        .map_err(|e| e.to_string())?;
    DwgWriter::write_to_vec(&doc).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Artifact, Command, Crs, Project, SourceKind, SourceLayer};
    #[test]
    #[ignore = "requires an independently produced local DWG fixture path in DWG_TEST_EXTERNAL"]
    fn external_native_fixture() {
        let path = std::env::var_os("DWG_TEST_EXTERNAL").expect("DWG_TEST_EXTERNAL");
        let bytes = std::fs::read(path).unwrap();
        let doc = DwgSource::from_bytes(&bytes, Some(CadUnit::Metre)).unwrap();
        assert_eq!(doc.original_bytes().unwrap(), bytes);
        assert!(!doc.paths.is_empty());
        eprintln!(
            "Native external DWG {}: {} paths, {} layers, {} blocks, decoder skipped {}, unsupported {:?}",
            doc.version,
            doc.paths.len(),
            doc.layers.len(),
            doc.blocks.len(),
            doc.report.decoder_skipped,
            doc.report.unsupported
        );
    }
    #[test]
    fn native_dwg_binary_layers_blocks_units_and_schema() {
        let bytes = demo_dwg().unwrap();
        assert_eq!(&bytes[..6], b"AC1032");
        let source = DwgSource::from_bytes(&bytes, None).unwrap();
        assert_eq!(source.original_bytes().unwrap(), bytes);
        assert_eq!(source.header_units_code, 4);
        assert_eq!(source.input_units, CadUnit::Millimetre);
        assert!(!source.unit_override);
        assert!(
            source
                .layers
                .iter()
                .any(|l| l.name == "Граница" && l.paths == 1)
        );
        assert!(source.layers.iter().any(|l| l.name == "Скрытый" && l.off));
        assert!(
            source
                .paths
                .iter()
                .any(|p| p.effective_layer == "Скрытый" && p.hidden)
        );
        let perimeter = source
            .paths
            .iter()
            .find(|p| p.effective_layer == "Граница")
            .unwrap();
        assert_eq!(
            perimeter.geometry.points,
            vec![
                Point2::new(0., 0.),
                Point2::new(30., 0.),
                Point2::new(30., 20.),
                Point2::new(0., 20.)
            ]
        );
        let edge = source
            .paths
            .iter()
            .find(|p| p.block_chain == ["Павильон"] && p.geometry.points.len() == 2)
            .unwrap();
        assert_eq!(edge.source_layer, "0");
        assert_eq!(edge.effective_layer, "Здания");
        for (p, want) in edge
            .geometry
            .points
            .iter()
            .zip([Point2::new(14., 5.), Point2::new(14., 7.)])
        {
            assert!(
                (p.x - want.x).abs() < 1e-8 && (p.y - want.y).abs() < 1e-8,
                "{p:?} != {want:?}"
            );
        }
        assert!(
            source
                .paths
                .iter()
                .any(|p| p.effective_layer == "Сети" && p.geometry.points.len() > 10)
        );
        assert!(source.report.unsupported.get("TEXT").copied().unwrap_or(0) > 0);
        let crs = Crs::Local {
            name: "test".into(),
        };
        let mut project = Project::new(crs.clone(), Point2::default()).unwrap();
        let layer =
            SourceLayer::from_dwg("test.dwg".into(), SourceKind::Buildings, crs, &bytes, None)
                .unwrap();
        assert_eq!(layer.preview().unwrap().paths.len() + 1, source.paths.len());
        let id = project
            .execute(Command::Append(Artifact::SourceLayer {
                layer: layer.clone(),
            }))
            .unwrap()
            .id;
        assert_eq!(project.entities().count(), 0);
        let json = project.to_json().unwrap();
        assert!(json.contains("\"schema_version\": 9"));
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
        let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
        old["schema_version"] = 8.into();
        let paths = old["records"][0][1]["layer"]["native_dwg"]["paths"]
            .as_array_mut()
            .unwrap();
        for path in paths {
            let obj = path.as_object_mut().unwrap();
            obj.remove("handle");
            obj.remove("insert_handles");
            obj.remove("survey_z");
        }
        let restored = Project::from_json(&old.to_string()).unwrap();
        let restored_json: serde_json::Value =
            serde_json::from_str(&restored.to_json().unwrap()).unwrap();
        assert_eq!(restored_json, old);

        assert!(
            Project::from_json(&json.replace("\"schema_version\": 9", "\"schema_version\": 7"))
                .is_err()
        );
        let mut hidden = layer.clone();
        hidden.visible = false;
        project
            .execute(Command::ReplaceRecord {
                id,
                item: Artifact::SourceLayer { layer: hidden },
            })
            .unwrap();
        project.undo().unwrap();
        assert_eq!(
            project.record(id),
            Some(&Artifact::SourceLayer {
                layer: layer.clone()
            })
        );
        let mut corrupt = layer.clone();
        corrupt
            .native_dwg
            .as_mut()
            .unwrap()
            .original_base64
            .push('X');
        assert!(
            project
                .execute(Command::ReplaceRecord {
                    id,
                    item: Artifact::SourceLayer { layer: corrupt }
                })
                .is_err()
        );
        let metres = DwgSource::from_bytes(&bytes, Some(CadUnit::Metre)).unwrap();
        assert!(metres.unit_override);
        assert_eq!(
            metres.paths[0].geometry.points[1].x,
            source.paths[0].geometry.points[1].x * 1000.
        );
        assert!(DwgSource::from_bytes(b"0\nSECTION\n2\nENTITIES\n", None).is_err());
        assert!(DwgSource::from_bytes(b"AC1032\0", None).is_err());
        let unitless = demo_dwg_with_units(0).unwrap();
        assert!(DwgSource::from_bytes(&unitless, None).is_err());
        assert!(
            DwgSource::from_bytes(&unitless, Some(CadUnit::Millimetre))
                .unwrap()
                .unit_override
        );
    }
}
