//! Model-derived vector documentation. No rasterization of the 3D viewport.
use geo::{Area, BooleanOps, Coord, LineString, MultiPolygon, Polygon};
use geometry::{Point2, Shape};
use project::{Artifact, Project, site::SiteSnapshot};
use serde::Serialize;
use std::{fmt::Write, path::Path};
use terrain::DrapedPath;
use vegetation::PlantKind;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Quantities {
    pub site_m2: f64,
    pub paving_m2: f64,
    pub meadow_m2: f64,
    pub path_axis_m: f64,
    pub trees: usize,
    pub grass: usize,
}
#[derive(Clone, Debug)]
pub struct Plan {
    pub quantities: Quantities,
    origin: Point2,
    site: Polygon<f64>,
    paving: MultiPolygon<f64>,
    bounds: [f64; 4],
}
fn polygon(points: &[Point2], origin: Point2) -> Polygon<f64> {
    let coords = points
        .iter()
        .map(|p| Coord {
            x: p.x - origin.x,
            y: p.y - origin.y,
        })
        .collect::<Vec<_>>();
    Polygon::new(LineString::new(coords), vec![])
}
fn outline(surface: &DrapedPath) -> Vec<Point2> {
    let mut vertices = surface
        .vertices
        .iter()
        .step_by(2)
        .map(|p| p.at)
        .collect::<Vec<_>>();
    vertices.extend(
        surface
            .vertices
            .iter()
            .skip(1)
            .step_by(2)
            .rev()
            .map(|p| p.at),
    );
    vertices
}
impl Plan {
    pub fn from_snapshot(model: &Project, snapshot: &SiteSnapshot) -> Result<Self, String> {
        let origin = model.frame().origin;
        let site = polygon(&snapshot.geometry.boundary, origin);
        let mut paving = MultiPolygon(vec![]);
        for surface in &snapshot.geometry.draped_paths {
            let points = outline(surface);
            (Shape::Polygon {
                vertices: points.clone(),
            })
            .validate()
            .map_err(|e| format!("path footprint is not a simple polygon: {e}"))?;
            let path = polygon(&points, origin);
            paving = if paving.0.is_empty() {
                MultiPolygon(vec![path])
            } else {
                paving.union(&path)
            };
        }
        // Real union area, clipped to the actual site polygon. Overlapping paths count only once.
        paving = paving.intersection(&site);
        let site_m2 = site.unsigned_area();
        let paving_m2 = paving.unsigned_area();
        if !site_m2.is_finite() || !paving_m2.is_finite() || paving_m2 > site_m2 + 0.001 {
            return Err("invalid area calculation".into());
        }
        let path_axis_m = snapshot
            .geometry
            .paths
            .iter()
            .flat_map(|p| p.axis.windows(2))
            .map(|p| p[0].distance(p[1]))
            .sum();
        let bounds = site.exterior().0.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |[lx, ly, hx, hy], p| [lx.min(p.x), ly.min(p.y), hx.max(p.x), hy.max(p.y)],
        );
        Ok(Self {
            quantities: Quantities {
                site_m2,
                paving_m2,
                meadow_m2: (site_m2 - paving_m2).max(0.),
                path_axis_m,
                trees: snapshot.trees.len(),
                grass: snapshot.grass.len(),
            },
            origin,
            site,
            paving,
            bounds,
        })
    }
}
/// Versioned passport columns are actual instance fields plus explicitly frozen source metadata.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DetailPassport {
    pub catalog_id: Option<u64>,
    pub catalog_revision: Option<u32>,
    pub overridden: Option<bool>,
    pub cultivar: String,
    pub planting_height_m: Option<f64>,
    pub planting_crown_m: Option<f64>,
    pub mature_height_m: Option<f64>,
    pub mature_crown_m: Option<f64>,
    pub growth_years: Option<u16>,
    pub root_ball_cm: Option<f64>,
    pub container_litres: Option<f64>,
    pub planting_spacing_m: Option<f64>,
    pub format_x_mm: Option<f64>,
    pub format_y_mm: Option<f64>,
    pub joint_mm: Option<f64>,
    pub pattern: String,
    pub material_catalog_id: Option<u64>,
    pub material_revision: Option<u32>,
    pub material_specification: String,
    pub material_declared_source: String,
    pub material_declared_date: String,
    pub specification: String,
    pub declared_source: String,
    pub declared_date: String,
}
impl DetailPassport {
    fn for_object(model: &Project, id: u64) -> Self {
        use project::catalog::CatalogSnapshot;
        let mut out = Self::default();
        if let Some(b) = model.catalog_binding(id) {
            out.catalog_id = Some(b.catalog_id);
            out.overridden = model.catalog_overridden(id);
            let source = match &b.snapshot {
                CatalogSnapshot::Plant { entry } => {
                    out.catalog_revision = Some(entry.revision);
                    out.root_ball_cm = entry.profile.root_ball_diameter_cm;
                    out.container_litres = entry.profile.container_litres;
                    out.planting_spacing_m = entry.profile.spacing_m;
                    entry.profile.source.as_ref()
                }
                CatalogSnapshot::Paving { entry } => {
                    out.catalog_revision = Some(entry.revision);
                    out.joint_mm = Some(entry.profile.joint_mm);
                    entry.profile.source.as_ref()
                }
            };
            if let Some(source) = source {
                out.declared_source = source.reference.clone();
                out.declared_date = source.date.clone();
            }
        }
        match model.record(id) {
            Some(Artifact::Plant { plant }) => {
                out.cultivar = plant.cultivar.clone().unwrap_or_default();
                out.planting_height_m = Some(plant.planting_height_m);
                out.planting_crown_m = Some(plant.planting_crown_m);
                out.mature_height_m = Some(plant.mature_height_m);
                out.mature_crown_m = Some(plant.mature_crown_m);
                out.growth_years = Some(plant.growth_years);
                out.specification = plant.specification.clone();
            }
            Some(Artifact::Paving { paving }) => {
                out.format_x_mm = Some(paving.format_mm[0]);
                out.format_y_mm = Some(paving.format_mm[1]);
                out.pattern = paving.pattern.clone();
                out.specification = paving.specification.clone();
            }
            _ => {}
        }
        out
    }
}
/// Current Studio quantities: explicit Detail records, never generated preview or legacy scatter.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DetailRow {
    pub id: u64,
    pub source: u64,
    pub item: String,
    pub material: String,
    pub units: String,
    pub amount: f64,
    pub thickness_mm: Option<f64>,
    pub volume_m3: Option<f64>,
    pub passport: DetailPassport,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DetailSchedule {
    pub rows: Vec<DetailRow>,
    pub plants: usize,
    pub paving_objects: usize,
    pub site_m2: Option<f64>,
    pub surface_union_m2: f64,
}
impl DetailSchedule {
    pub fn from_project(model: &Project) -> Result<Self, String> {
        let mut rows = vec![];
        let mut plants = 0;
        let mut paving_objects = 0;
        let mut paving = MultiPolygon(vec![]);
        let origin = model.frame().origin;
        let mut add_polygon = |points: &[Point2]| {
            let poly = polygon(points, origin);
            paving = if paving.0.is_empty() {
                MultiPolygon(vec![poly])
            } else {
                paving.union(&poly)
            };
        };
        for (id, a) in model.records() {
            match a {
                Artifact::Plant { plant } => {
                    plants += 1;
                    rows.push(DetailRow {
                        id: *id,
                        source: plant.source_concept,
                        item: "Растение".into(),
                        material: plant.species.clone(),
                        units: "шт".into(),
                        amount: 1.,
                        thickness_mm: None,
                        volume_m3: None,
                        passport: DetailPassport::for_object(model, *id),
                    });
                }
                Artifact::GroundCover { cover } => {
                    let area = model
                        .get(cover.boundary)
                        .and_then(|e| e.shape.area())
                        .ok_or("Нет контура почвопокровной области")?;
                    rows.push(DetailRow {
                        id: *id,
                        source: cover.source_surface,
                        item: "Почвопокровное (по контуру)".into(),
                        material: cover.kind.label().into(),
                        units: "м²".into(),
                        amount: area,
                        thickness_mm: None,
                        volume_m3: None,
                        passport: DetailPassport::default(),
                    });
                }
                Artifact::Paving { paving: record } => {
                    paving_objects += 1;
                    let shape = &model
                        .get(record.boundary)
                        .ok_or("Нет контура покрытия")?
                        .shape;
                    let Shape::Polygon { vertices } = shape else {
                        return Err("Неверный контур покрытия".into());
                    };
                    add_polygon(vertices);
                    let quantities = model
                        .paving_quantities(*id)
                        .ok_or("Неверные объёмы покрытия")?;
                    for (i, layer) in quantities.layers.iter().enumerate() {
                        let mut passport = DetailPassport::for_object(model, *id);
                        if let Some(binding) = model.catalog_binding(*id)
                            && let project::catalog::CatalogSnapshot::Paving { entry } =
                                &binding.snapshot
                        {
                            let selection = if i == 0 {
                                Some(&entry.profile.material)
                            } else {
                                (record.layers.len() == entry.profile.layers.len())
                                    .then(|| entry.profile.layers.get(i - 1))
                                    .flatten()
                                    .map(|l| &l.material)
                            };
                            let key = if i == 0 {
                                Some(record.material.as_str())
                            } else {
                                record.layers.get(i - 1).map(|l| l.material.as_str())
                            };
                            if let Some(selection) = selection
                                && Some(selection.renderer_key.as_str()) == key
                            {
                                passport.material_catalog_id = selection.catalog_id;
                                passport.material_revision = selection.catalog_revision;
                                passport.material_specification =
                                    selection.specification.clone().unwrap_or_default();
                                if let Some(source) = &selection.source {
                                    passport.material_declared_source = source.reference.clone();
                                    passport.material_declared_date = source.date.clone();
                                }
                            }
                        }
                        rows.push(DetailRow {
                            id: *id,
                            source: record.source_surface,
                            item: "Слой покрытия".into(),
                            material: layer.material.clone(),
                            units: "м²".into(),
                            amount: quantities.area_m2,
                            thickness_mm: Some(layer.thickness_mm),
                            volume_m3: Some(layer.volume_m3),
                            passport,
                        });
                    }
                }
                _ => (),
            }
        }
        let site_m2 = if let Some(site) = model.site() {
            let geometry = site.geometry(|id| model.get(id).map(|e| &e.shape))?;
            for (reference, draped) in site.paths.iter().zip(&geometry.draped_paths) {
                let vertices = outline(draped);
                let area = geometry::polygon_area(&vertices).abs();
                add_polygon(&vertices);
                rows.push(DetailRow {
                    id: reference.entity,
                    source: reference.entity,
                    item: "Дорожка эскизная".into(),
                    material: "Без конструкции".into(),
                    units: "м²".into(),
                    amount: area,
                    thickness_mm: None,
                    volume_m3: None,
                    passport: DetailPassport::default(),
                });
            }
            let boundary = polygon(&geometry.boundary, origin);
            // Site-clipped union; separate construction amounts are per authored layer/object.
            paving = paving.intersection(&boundary);
            Some(boundary.unsigned_area())
        } else {
            None
        };
        let surface_union_m2 = paving.unsigned_area();
        if !surface_union_m2.is_finite() {
            return Err("Неверная суммарная площадь".into());
        }
        Ok(Self {
            rows,
            plants,
            paving_objects,
            site_m2,
            surface_union_m2,
        })
    }
    pub fn csv(&self) -> String {
        fn cell(s: &str) -> String {
            // Guard spreadsheet formula interpretation of user-authored names.
            let prefix = if s.trim_start().starts_with(['=', '+', '-', '@']) {
                "'"
            } else {
                ""
            };
            format!("\"{prefix}{}\"", s.replace('"', "\"\""))
        }
        let mut result = String::from(
            "id,source_id,объект,материал,единица,количество,толщина_мм,объём_м3,карточка_id,версия,локальные_правки,сорт,посадочная_высота_м,посадочная_крона_м,зрелая_высота_м,зрелая_крона_м,лет_до_зрелости,ком_см,контейнер_л,шаг_м,формат_X_мм,формат_Y_мм,шов_мм,раскладка,материал_id,версия_материала,спецификация_материала,заявленный_источник_материала,дата_источника_материала,спецификация,заявленный_источник_не_проверен,дата_источника\n",
        );
        fn decimal(v: Option<f64>) -> String {
            v.map_or(String::new(), |n| format!("{n:.6}"))
        }
        fn scalar<T: ToString>(v: Option<T>) -> String {
            v.map_or(String::new(), |x| x.to_string())
        }
        for r in &self.rows {
            let p = &r.passport;
            let fields = vec![
                r.id.to_string(),
                r.source.to_string(),
                cell(&r.item),
                cell(&r.material),
                cell(&r.units),
                format!("{:.6}", r.amount),
                decimal(r.thickness_mm),
                decimal(r.volume_m3),
                scalar(p.catalog_id),
                scalar(p.catalog_revision),
                p.overridden.map_or(String::new(), |v| {
                    if v { "да".into() } else { "нет".into() }
                }),
                cell(&p.cultivar),
                decimal(p.planting_height_m),
                decimal(p.planting_crown_m),
                decimal(p.mature_height_m),
                decimal(p.mature_crown_m),
                scalar(p.growth_years),
                decimal(p.root_ball_cm),
                decimal(p.container_litres),
                decimal(p.planting_spacing_m),
                decimal(p.format_x_mm),
                decimal(p.format_y_mm),
                decimal(p.joint_mm),
                cell(&p.pattern),
                scalar(p.material_catalog_id),
                scalar(p.material_revision),
                cell(&p.material_specification),
                cell(&p.material_declared_source),
                cell(&p.material_declared_date),
                cell(&p.specification),
                cell(&p.declared_source),
                cell(&p.declared_date),
            ];
            writeln!(result, "{}", fields.join(",")).unwrap();
        }
        result
    }
    pub fn write_csv(&self, path: &Path) -> Result<(), String> {
        use std::io::Write as _;
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("csv"))
        {
            return Err("Укажите новый путь с расширением .csv".into());
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| -> String {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    "Файл уже существует. Выберите новый путь.".into()
                } else {
                    "Не удалось создать файл ведомости".into()
                }
            })?;
        if file
            .write_all(self.csv().as_bytes())
            .and_then(|_| file.sync_all())
            .is_err()
        {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err("Не удалось сохранить ведомость".into());
        }
        Ok(())
    }
}
const MM: f64 = 72.0 / 25.4;
const PAGE_W: f64 = 420.0 * MM;
const PAGE_H: f64 = 297.0 * MM;
#[derive(Clone, Copy)]
struct Layout {
    scale: u32,
    factor: f64,
    min_x: f64,
    min_y: f64,
    x: f64,
    y: f64,
}
impl Layout {
    fn new(bounds: [f64; 4]) -> Result<Self, String> {
        let [lx, ly, hx, hy] = bounds;
        let width = hx - lx;
        let height = hy - ly;
        let scale = [
            50, 100, 200, 250, 500, 1000, 2000, 2500, 5000, 10000, 25000, 50000, 100000,
        ]
        .into_iter()
        .find(|&s| {
            width * 1000. * MM / f64::from(s) <= 625. && height * 1000. * MM / f64::from(s) <= 600.
        })
        .ok_or("site exceeds prototype sheet extents")?;
        let factor = 1000. * MM / f64::from(scale);
        Ok(Self {
            scale,
            factor,
            min_x: lx,
            min_y: ly,
            x: 55. + (625. - width * factor) / 2.,
            y: 100. + (600. - height * factor) / 2.,
        })
    }
    fn map(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.x + (x - self.min_x) * self.factor,
            self.y + (y - self.min_y) * self.factor,
        )
    }
}
#[derive(Default)]
struct PdfDraw(String);
impl PdfDraw {
    fn text(&mut self, x: f64, y: f64, size: f64, text: &str, bold: bool) {
        let s = text
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)")
            .chars()
            .map(|c| {
                if c.is_ascii() && !c.is_control() {
                    c
                } else {
                    '?'
                }
            })
            .collect::<String>();
        writeln!(
            self.0,
            "BT /{} {:.2} Tf 1 0 0 1 {:.3} {:.3} Tm ({}) Tj ET",
            if bold { "F2" } else { "F1" },
            size,
            x,
            y,
            s
        )
        .unwrap();
    }
    fn fill(&mut self, c: [f64; 3]) {
        writeln!(self.0, "{:.3} {:.3} {:.3} rg", c[0], c[1], c[2]).unwrap();
    }
    fn stroke(&mut self, c: [f64; 3], w: f64) {
        writeln!(self.0, "{:.3} {:.3} {:.3} RG {:.3} w", c[0], c[1], c[2], w).unwrap();
    }
    fn line(&mut self, a: (f64, f64), b: (f64, f64)) {
        writeln!(self.0, "{:.3} {:.3} m {:.3} {:.3} l S", a.0, a.1, b.0, b.1).unwrap();
    }
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, paint: &str) {
        writeln!(self.0, "{x:.3} {y:.3} {w:.3} {h:.3} re {paint}").unwrap();
    }
    fn ring(&mut self, ring: &LineString<f64>, map: Layout) {
        for (i, p) in ring.0.iter().enumerate() {
            let (x, y) = map.map(p.x, p.y);
            writeln!(self.0, "{x:.3} {y:.3} {}", if i == 0 { "m" } else { "l" }).unwrap();
        }
        self.0.push_str("h\n");
    }
    fn shape(&mut self, polygon: &Polygon<f64>, map: Layout, paint: &str) {
        self.ring(polygon.exterior(), map);
        for ring in polygon.interiors() {
            self.ring(ring, map);
        }
        writeln!(self.0, "{paint}").unwrap();
    }
    fn circle(&mut self, x: f64, y: f64, r: f64) {
        let k = r * 0.5522847498;
        writeln!(self.0,"{:.3} {y:.3} m {:.3} {:.3} {:.3} {:.3} {x:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {y:.3} c {:.3} {:.3} {:.3} {:.3} {x:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {y:.3} c h B",
            x+r,x+r,y+k,x+k,y+r,y+r,x-k,y+r,x-r,y+k,x-r,x-r,y-k,x-k,y-r,y-r,x+k,y-r,x+r,y-k,x+r).unwrap();
    }
}
const INK: [f64; 3] = [0.10, 0.17, 0.20];
const MUTED: [f64; 3] = [0.35, 0.43, 0.43];
const MEADOW: [f64; 3] = [0.86, 0.91, 0.79];
const PAVING: [f64; 3] = [0.85, 0.74, 0.54];
const TREE: [f64; 3] = [0.44, 0.63, 0.39];
fn document_pdf(stream: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W:.3} {PAGE_H:.3}] /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 6 0 R >>"
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".into(),
        format!(
            "<< /Length {} >>\nstream\n{}endstream",
            stream.len(),
            stream
        ),
    ];
    let mut bytes = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = vec![];
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend(format!("{} 0 obj\n{}\nendobj\n", i + 1, obj).as_bytes());
    }
    let start = bytes.len();
    bytes.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for off in offsets {
        bytes.extend(format!("{off:010} 00000 n \n").as_bytes());
    }
    bytes.extend(
        format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n").as_bytes(),
    );
    bytes
}
fn crs_label(model: &Project) -> String {
    match model.crs() {
        project::Crs::Local { name } => format!("Local / {name}"),
        project::Crs::Projected { authority, code } => format!("{authority}:{code}"),
    }
}
fn plan_pdf(model: &Project, snapshot: &SiteSnapshot, plan: &Plan) -> Result<Vec<u8>, String> {
    let map = Layout::new(plan.bounds)?;
    let mut d = PdfDraw::default();
    d.fill(INK);
    d.rect(0., PAGE_H - 100., PAGE_W, 100., "f");
    d.fill([0.94, 0.97, 0.94]);
    d.text(
        36.,
        PAGE_H - 39.,
        25.,
        "LNDSCPTHAT / LANDSCAPE PROTOTYPE",
        true,
    );
    d.text(
        37.,
        PAGE_H - 65.,
        12.,
        "SITE PLAN  |  SURFACE & PLANTING SCHEDULE  |  SPRINT 05",
        false,
    );
    d.text(
        1000.,
        PAGE_H - 45.,
        13.,
        &format!("1 : {}", map.scale),
        true,
    );
    d.stroke([0.78, 0.83, 0.79], 0.7);
    d.rect(25., 57., 680., 662., "S");
    d.fill(MEADOW);
    d.stroke(INK, 1.3);
    d.shape(&plan.site, map, "B");
    d.fill(PAVING);
    d.stroke([0.53, 0.44, 0.30], 0.65);
    for p in &plan.paving.0 {
        d.shape(p, map, "B*");
    }
    d.stroke([0.28, 0.43, 0.29], 0.6);
    d.fill(TREE);
    for tree in &snapshot.trees {
        let (x, y) = map.map(tree.at.x - plan.origin.x, tree.at.y - plan.origin.y);
        d.circle(x, y, 1.35 * map.factor * f64::from(tree.scale));
    }
    let [lx, ly, hx, hy] = plan.bounds;
    let (a, b) = map.map(lx, ly);
    let (c, e) = map.map(hx, hy);
    d.stroke(MUTED, 0.6);
    d.line((a, b - 11.), (c, b - 11.));
    d.line((a, b - 15.), (a, b - 7.));
    d.line((c, b - 15.), (c, b - 7.));
    d.fill(INK);
    d.text(
        (a + c) / 2. - 17.,
        b - 25.,
        10.,
        &format!("{:.1} m", hx - lx),
        true,
    );
    d.stroke(MUTED, 0.6);
    d.line((a - 12., b), (a - 12., e));
    d.line((a - 16., b), (a - 8., b));
    d.line((a - 16., e), (a - 8., e));
    d.fill(INK);
    d.text(
        a - 48.,
        (b + e) / 2.,
        9.,
        &format!("{:.1} m", hy - ly),
        true,
    );
    let bar: f64 = if hx - lx >= 40. { 20. } else { 5. };
    let bar = bar.min((hx - lx) / 2.);
    d.fill(INK);
    d.rect(50., 73., bar * map.factor / 2., 5., "f");
    d.stroke(INK, 0.8);
    d.rect(
        50. + bar * map.factor / 2.,
        73.,
        bar * map.factor / 2.,
        5.,
        "S",
    );
    d.text(50., 63., 8., "0", false);
    d.text(
        50. + bar * map.factor - 10.,
        63.,
        8.,
        &format!("{bar:.0} m"),
        false,
    );
    d.stroke(INK, 1.3);
    d.line((674., 668.), (674., 698.));
    d.line((674., 698.), (668., 686.));
    d.line((674., 698.), (680., 686.));
    d.fill(INK);
    d.text(669., 705., 10., "N", true);
    let x = 738.;
    d.fill(INK);
    d.text(x, 697., 20., "01  /  QUANTITIES", true);
    d.fill(MUTED);
    d.text(
        x,
        678.,
        10.,
        "Planar area (m2) and source-model instance counts",
        false,
    );
    let q = &plan.quantities;
    let rows = [
        ("Site area", format!("{:.2} m2", q.site_m2)),
        ("Paving (union, clipped)", format!("{:.2} m2", q.paving_m2)),
        ("Meadow / unpaved", format!("{:.2} m2", q.meadow_m2)),
        ("Path axis length", format!("{:.2} m", q.path_axis_m)),
        ("Trees", q.trees.to_string()),
        ("Grass instances", q.grass.to_string()),
    ];
    for (i, (label, value)) in rows.iter().enumerate() {
        let y = 646. - i as f64 * 33.;
        if i % 2 == 0 {
            d.fill([0.93, 0.95, 0.93]);
            d.rect(x - 7., y - 8., 410., 30., "f");
        }
        d.fill(INK);
        d.text(x, y + 3., 12., label, false);
        d.text(x + 270., y + 3., 13., value, true);
    }
    d.fill(INK);
    d.text(x, 421., 20., "02  /  LEGEND", true);
    for (i, (label, c)) in [
        ("Site / meadow", MEADOW),
        ("Path paving", PAVING),
        ("Tree canopy (schematic)", TREE),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 393. - i as f64 * 28.;
        d.fill(c);
        d.stroke(MUTED, 0.6);
        d.rect(x, y, 18., 13., "B");
        d.fill(INK);
        d.text(x + 30., y + 1., 12., label, false);
    }
    d.fill(INK);
    d.text(x, 295., 20., "03  /  SOURCE", true);
    d.fill(MUTED);
    d.text(
        x,
        273.,
        12.,
        &format!("CRS: {} | metres", crs_label(model)),
        false,
    );
    d.text(
        x,
        255.,
        12.,
        &format!("TIN: {} survey points", snapshot.geometry.tin.samples.len()),
        false,
    );
    if let Some(record) = model.site().and_then(|s| s.import.as_ref()) {
        d.text(
            x,
            237.,
            10.,
            &format!(
                "DXF: {}",
                record.dxf_name.chars().take(48).collect::<String>()
            ),
            false,
        );
        d.text(
            x,
            221.,
            10.,
            &format!(
                "CSV: {}",
                record.survey_name.chars().take(48).collect::<String>()
            ),
            false,
        );
    }
    d.text(x, 190., 12., "Read with the exported CSV and DXF.", false);
    d.text(
        x,
        171.,
        10.,
        "Tree positions are exact; canopy radius is symbolic.",
        false,
    );
    d.text(
        x,
        155.,
        10.,
        "Grass is quantified, not individually drawn on this sheet.",
        false,
    );
    d.text(
        x,
        139.,
        10.,
        "Areas use clipped path union, not the sloped surface area.",
        false,
    );
    d.text(
        x,
        123.,
        10.,
        "Prototype documentation; not construction-ready.",
        false,
    );
    d.stroke(INK, 0.7);
    d.line((25., 45.), (PAGE_W - 25., 45.));
    d.fill(INK);
    d.text(
        36.,
        28.,
        10.,
        "A3 LANDSCAPE / PRINT AT 100% / VECTOR OUTPUT",
        true,
    );
    d.text(950., 28., 10., "REFERENCE SITE   |   L-001", true);
    Ok(document_pdf(&d.0))
}
fn dxf_output(snapshot: &SiteSnapshot, plan: &Plan) -> String {
    let mut out =
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n"
            .to_string();
    fn poly(out: &mut String, layer: &str, points: impl IntoIterator<Item = Point2>, closed: bool) {
        let points = points.into_iter().collect::<Vec<_>>();
        write!(
            out,
            "0\nLWPOLYLINE\n8\n{layer}\n90\n{}\n70\n{}\n",
            points.len(),
            u8::from(closed)
        )
        .unwrap();
        for p in points {
            write!(out, "10\n{:.8}\n20\n{:.8}\n", p.x, p.y).unwrap();
        }
    }
    poly(
        &mut out,
        "SITE_BOUNDARY",
        snapshot.geometry.boundary.iter().copied(),
        true,
    );
    for path in &snapshot.geometry.paths {
        poly(&mut out, "PATH_AXIS", path.axis.iter().copied(), false);
    }
    for p in &plan.paving.0 {
        let ring = |r: &LineString<f64>| {
            r.0.iter()
                .take(r.0.len() - 1)
                .map(|p| plan.origin.offset(p.x, p.y))
                .collect::<Vec<_>>()
        };
        poly(&mut out, "PAVING", ring(p.exterior()), true);
        for h in p.interiors() {
            poly(&mut out, "PAVING_HOLE", ring(h), true);
        }
    }
    for p in &snapshot.trees {
        write!(
            out,
            "0\nPOINT\n8\nTREE\n10\n{:.8}\n20\n{:.8}\n",
            p.at.x, p.at.y
        )
        .unwrap();
    }
    out.push_str("0\nENDSEC\n0\nEOF\n");
    out
}
fn csv_quantities(q: &Quantities) -> String {
    format!(
        "metric,value,unit\nsite_area,{:.6},m2\npaving_area,{:.6},m2\nmeadow_area,{:.6},m2\npath_axis_length,{:.6},m\ntrees,{},count\ngrass,{},{unit}\n",
        q.site_m2,
        q.paving_m2,
        q.meadow_m2,
        q.path_axis_m,
        q.trees,
        q.grass,
        unit = "count"
    )
}
fn csv_plants(snapshot: &SiteSnapshot) -> String {
    let mut out = "kind,cell_x,cell_y,x_m,y_m,elevation_m,scale\n".to_string();
    for p in snapshot.trees.iter().chain(&snapshot.grass) {
        let kind = if p.id.kind == PlantKind::Tree {
            "tree"
        } else {
            "grass"
        };
        writeln!(
            out,
            "{kind},{},{},{:.8},{:.8},{:.8},{:.6}",
            p.id.cell_x, p.id.cell_y, p.at.x, p.at.y, p.elevation, p.scale
        )
        .unwrap();
    }
    out
}
pub fn export_bundle(model: &Project, directory: &Path) -> Result<Quantities, String> {
    let snapshot = model
        .site_snapshot()
        .map_err(|e| e.to_string())?
        .ok_or("project has no site")?;
    let plan = Plan::from_snapshot(model, &snapshot)?;
    let pdf = plan_pdf(model, &snapshot, &plan)?;
    let dxf = dxf_output(&snapshot, &plan);
    // Verify the exact exchange subset parses and contains a point for every tree.
    let parsed = project::dxf::import_ascii(&dxf, Some(project::dxf::DxfUnits::Metres))?;
    if !parsed.warnings.is_empty()
        || parsed
            .shapes
            .iter()
            .filter(|s| matches!(s, Shape::Point { .. }))
            .count()
            != plan.quantities.trees
    {
        return Err("DXF round-trip mismatch".into());
    }
    let manifest = serde_json::json!({"schema":1,"crs":model.crs(),"units":"metre","local_origin":model.frame().origin,"import":model.site().and_then(|s|s.import.as_ref()),"quantities":&plan.quantities,"scale":Layout::new(plan.bounds)?.scale,"note":"Planar site-clipped paving union; grass instances in CSV, tree plan symbols schematic."});
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    for (name, bytes) in [
        ("plan.pdf", pdf),
        ("plan.dxf", dxf.into_bytes()),
        (
            "quantities.csv",
            csv_quantities(&plan.quantities).into_bytes(),
        ),
        ("plants.csv", csv_plants(&snapshot).into_bytes()),
        (
            "manifest.json",
            serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        ),
    ] {
        std::fs::write(directory.join(name), bytes).map_err(|e| e.to_string())?;
    }
    Ok(plan.quantities)
}
#[cfg(test)]
mod tests {
    use super::*;
    use project::exchange::fixture_project;
    #[test]
    fn catalog_specification_csv_uses_real_instances_and_frozen_versions() {
        use project::{
            Command, ConceptKind, ConceptSymbol, Crs,
            catalog::{CatalogSource, PlantCatalogEntry},
        };
        let mut model = Project::new(
            Crs::Local {
                name: "test".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let source = model
            .execute(Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind: ConceptKind::Tree,
                    label: "symbol".into(),
                    position: Point2::new(1., 2.),
                    diameter_m: 4.,
                    note: None,
                },
            }))
            .unwrap()
            .id;
        let mut entry = PlantCatalogEntry::default();
        entry.profile.cultivar = Some("=formula".into());
        entry.profile.root_ball_diameter_cm = Some(45.);
        entry.profile.container_litres = Some(60.);
        entry.profile.source = Some(CatalogSource {
            reference: "User reference".into(),
            date: "2027-01-01".into(),
        });
        let card = model
            .execute(Command::Append(Artifact::PlantCatalog {
                entry: entry.clone(),
            }))
            .unwrap()
            .id;
        assert_eq!(DetailSchedule::from_project(&model).unwrap().plants, 0);
        let id = model.detail_from_catalog(source, card).unwrap().id;
        entry.revision += 1;
        entry.profile.root_ball_diameter_cm = Some(90.);
        model
            .execute(Command::ReplaceRecord {
                id: card,
                item: Artifact::PlantCatalog { entry },
            })
            .unwrap();
        let report = DetailSchedule::from_project(&model).unwrap();
        assert_eq!(report.plants, 1);
        assert_eq!(report.rows.len(), 1);
        let r = &report.rows[0];
        assert_eq!(r.id, id);
        assert_eq!(r.passport.catalog_revision, Some(1));
        assert_eq!(r.passport.root_ball_cm, Some(45.));
        assert_eq!(r.passport.declared_source, "User reference");
        let csv = report.csv();
        assert!(
            csv.starts_with("id,source_id,объект,материал,единица,количество,толщина_мм,объём_м3,")
        );
        assert!(csv.contains("'=formula"));
        assert!(csv.contains("45.000000"));
        assert!(!csv.contains("90.000000"));
    }
    #[test]
    fn exact_area_and_counts() {
        let p = fixture_project().unwrap();
        let s = p.site_snapshot().unwrap().unwrap();
        let plan = Plan::from_snapshot(&p, &s).unwrap();
        let q = &plan.quantities;
        assert!((q.site_m2 - 10000.).abs() < 1e-6);
        assert!(q.paving_m2 > 0. && q.paving_m2 < q.site_m2);
        assert!((q.site_m2 - q.meadow_m2 - q.paving_m2).abs() < 1e-6);
        assert_eq!(Layout::new(plan.bounds).unwrap().scale, 500);
        let pdf = plan_pdf(&p, &s, &plan).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        let dxf = dxf_output(&s, &plan);
        let parsed = project::dxf::import_ascii(&dxf, None).unwrap();
        assert_eq!(
            parsed
                .shapes
                .iter()
                .filter(|s| matches!(s, Shape::Point { .. }))
                .count(),
            q.trees
        );
        assert_eq!(csv_plants(&s).lines().count(), q.trees + q.grass + 1);
        assert!(csv_quantities(q).contains(&format!("trees,{},count", q.trees)));
    }
    #[test]
    fn overlapping_paths_not_double_counted() {
        let p = fixture_project().unwrap();
        let mut s = p.site_snapshot().unwrap().unwrap();
        let q = Plan::from_snapshot(&p, &s).unwrap().quantities;
        s.geometry
            .draped_paths
            .push(s.geometry.draped_paths[0].clone());
        let overlap = Plan::from_snapshot(&p, &s).unwrap().quantities;
        assert!(
            (q.paving_m2 - overlap.paving_m2).abs() < 0.001,
            "union difference: {}",
            (q.paving_m2 - overlap.paving_m2).abs()
        );
    }
}

#[cfg(test)]
mod detail_schedule_tests {
    use super::*;
    use project::{
        AssemblyLayer, Command, Crs, PavingDraft, PavingKind, SourceKind, SourceLayer,
        SurfaceDraft,
        planting::{PlantType, ProposalSettings},
        survey::{DwgSetup, LayerRole},
    };
    #[test]
    fn actual_schedule_ignores_preview_and_counts_real_layers() {
        let crs = Crs::Local {
            name: "метры".into(),
        };
        let mut model = Project::new(crs.clone(), Point2::default()).unwrap();
        let mut layer = SourceLayer::from_dwg(
            "test.dwg".into(),
            SourceKind::Boundary,
            crs,
            &project::dwg::surveyed_dwg().unwrap(),
            None,
        )
        .unwrap();
        let mut setup = DwgSetup::for_dwg(layer.native_dwg.as_ref().unwrap());
        for (name, role) in [
            ("Граница", LayerRole::Boundary),
            ("Отметки", LayerRole::SurveyPoints),
            ("Бровка", LayerRole::Breaklines),
        ] {
            setup.rules.get_mut(name).unwrap().role = role;
        }
        layer.dwg_setup = Some(setup);
        let source = model
            .execute(Command::Append(Artifact::SourceLayer { layer }))
            .unwrap()
            .id;
        model.create_survey_site(source).unwrap();
        let at = |x, y| Point2::new(500000. + x, 6000000. + y);
        model
            .add_site_path(vec![at(0., 15.), at(30., 15.)], 3.)
            .unwrap();
        for (x, y, w, h) in [(2., 20., 12., 8.), (8., 4., 4., 4.)] {
            model
                .execute(Command::CreateConceptSurface(SurfaceDraft {
                    vertices: vec![at(x, y), at(x + w, y), at(x + w, y + h), at(x, y + h)],
                    label: "Эскиз".into(),
                    note: None,
                    tint: [165, 150, 115],
                    texture_ref: None,
                }))
                .unwrap();
        }
        let masks = model
            .records()
            .iter()
            .filter_map(|(id, a)| matches!(a, Artifact::Surface { .. }).then_some(*id))
            .collect::<Vec<_>>();
        let proposal = model
            .propose_planting(
                masks[0],
                ProposalSettings {
                    plant: PlantType::Shrub,
                    spacing_m: 3.,
                    density: 1.,
                    seed: 42,
                },
            )
            .unwrap();
        assert!(!proposal.plants.is_empty());
        assert_eq!(DetailSchedule::from_project(&model).unwrap().plants, 0);
        model.bake_planting(&proposal).unwrap();
        model
            .execute(Command::CreateDetailedPaving(PavingDraft {
                source_surface: masks[1],
                kind: PavingKind::UnitPaving,
                material: "Камень".into(),
                format_mm: [200., 100.],
                pattern: "Running bond".into(),
                thickness_mm: 60.,
                layers: vec![AssemblyLayer {
                    material: "Основание".into(),
                    thickness_mm: 180.,
                }],
                specification: "Эскиз".into(),
            }))
            .unwrap();
        let schedule = DetailSchedule::from_project(&model).unwrap();
        assert_eq!(schedule.plants, proposal.plants.len());
        assert_eq!(schedule.paving_objects, 1);
        assert_eq!(schedule.site_m2, Some(900.));
        assert!((schedule.surface_union_m2 - 106.).abs() < 1e-8);
        assert!(
            (schedule
                .rows
                .iter()
                .filter_map(|r| r.volume_m3)
                .sum::<f64>()
                - 3.84)
                .abs()
                < 1e-8
        );
        assert_eq!(
            schedule
                .rows
                .iter()
                .filter(|r| r.item == "Растение")
                .count(),
            proposal.plants.len()
        );
    }
}
