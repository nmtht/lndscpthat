use super::*;
use crate::math::*;
use geo::{
    Buffer, Coord, LineString, MultiPolygon,
    algorithm::{
        buffer::{BufferStyle, LineJoin},
        unary_union,
    },
};
use geometry::v2::{difference, intersection, triangulate};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    Unit,
    Slab,
    Loose,
    Deck,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayPattern {
    Stack,
    RunningBond,
    Herringbone,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeSpec {
    pub width_mm: f64,
    pub include_holes: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutRecipe {
    pub kind: LayoutKind,
    pub pattern: Option<LayPattern>,
    pub format_mm: Option<[f64; 2]>,
    pub joint_mm: Option<f64>,
    pub origin: Point2,
    pub rotation_deg: f64,
    pub bond_fraction: f64,
    pub edging: Option<EdgeSpec>,
}
impl Default for LayoutRecipe {
    fn default() -> Self {
        Self {
            kind: LayoutKind::Unit,
            pattern: Some(LayPattern::Stack),
            format_mm: Some([200., 100.]),
            joint_mm: Some(3.),
            origin: Point2::default(),
            rotation_deg: 0.,
            bond_fraction: 0.5,
            edging: None,
        }
    }
}
impl LayoutRecipe {
    pub fn validate(&self) -> Result<()> {
        if !self.origin.finite()
            || self.origin.x.abs() > 1e8
            || self.origin.y.abs() > 1e8
            || !self.rotation_deg.is_finite()
            || !(0. ..=1.).contains(&self.bond_fraction)
            || self
                .edging
                .as_ref()
                .is_some_and(|e| !(1. ..=2000.).contains(&e.width_mm))
        {
            return Err(HardscapeError::Invalid(
                "начало, поворот, смещение или ширина бордюра".into(),
            ));
        }
        match self.kind {
            LayoutKind::Deck => {
                return Err(HardscapeError::Unsupported(
                    "дощатые настилы требуют отдельного раскроя".into(),
                ));
            }
            LayoutKind::Loose => {
                if self.pattern.is_some() || self.format_mm.is_some() || self.joint_mm.is_some() {
                    return Err(HardscapeError::Invalid(
                        "сыпучее покрытие не имеет штучной раскладки".into(),
                    ));
                }
            }
            _ => {
                let [l, w] = self
                    .format_mm
                    .ok_or_else(|| HardscapeError::Invalid("формат элемента не задан".into()))?;
                let j = self
                    .joint_mm
                    .ok_or_else(|| HardscapeError::Invalid("шов не задан".into()))?;
                if !(10. ..=10000.).contains(&l)
                    || !(10. ..=10000.).contains(&w)
                    || !j.is_finite()
                    || j < 0.
                    || j >= l.min(w)
                {
                    return Err(HardscapeError::Invalid("размеры элемента и шва".into()));
                }
                let pattern = self
                    .pattern
                    .ok_or_else(|| HardscapeError::Invalid("раскладка не задана".into()))?;
                if pattern == LayPattern::Herringbone && (l + j - 2. * (w + j)).abs() > 1e-8 {
                    return Err(HardscapeError::Invalid(
                        "ёлочка: длина + шов должна равняться 2 × (ширина + шов), без растяжения"
                            .into(),
                    ));
                }
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutInput {
    pub domain: MultiRegion2,
    pub recipe: LayoutRecipe,
    pub top_thickness_mm: f64,
    pub layer_thicknesses_mm: Vec<f64>,
    pub spare_percent: Option<f64>,
    pub preview: Option<Bounds2>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileKey {
    pub row: i64,
    pub column: i64,
    pub part: u8,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileGeometry {
    pub key: TileKey,
    pub unit_triangles: Vec<[Point2; 3]>,
    pub joint_triangles: Vec<[Point2; 3]>,
    pub net_area_m2: f64,
    pub joint_area_m2: f64,
    pub piece_count: u64,
    pub cut: bool,
    /// False if the exact visual window clips this slot; quantities remain full slot.
    pub geometry_complete: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutMetrics {
    pub domain_area_m2: f64,
    pub core_area_m2: f64,
    pub edge_area_m2: f64,
    pub tile_area_m2: Option<f64>,
    pub joint_area_m2: Option<f64>,
    pub edge_length_m: f64,
    pub full_units: Option<u64>,
    pub cut_units: Option<u64>,
    pub cut_pieces: Option<u64>,
    pub blank_units: Option<u64>,
    pub blank_area_m2: Option<f64>,
    pub offcut_area_m2: Option<f64>,
    pub spare_units: Option<u64>,
    pub gross_layer_volumes_m3: Vec<f64>,
    pub top_net_volume_m3: f64,
    pub top_joint_void_m3: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutResult {
    pub core: MultiRegion2,
    pub edge: MultiRegion2,
    pub tiles: Vec<TileGeometry>,
    pub metrics: LayoutMetrics,
    pub preview_truncated: bool,
    /// Exact coverage of emitted unit/joint triangles; None if any requested
    /// geometry could not fit preview limits. Not a quantity/source domain.
    pub preview_coverage: Option<MultiRegion2>,
}
#[derive(Clone, Copy)]
struct Frame {
    origin: Point2,
    s: f64,
    c: f64,
}
impl Frame {
    fn new(r: &LayoutRecipe) -> Self {
        let (s, c) = r.rotation_deg.rem_euclid(360.).to_radians().sin_cos();
        Self {
            origin: r.origin,
            s,
            c,
        }
    }
    fn local(self, p: Point2) -> Point2 {
        let x = p.x - self.origin.x;
        let y = p.y - self.origin.y;
        Point2::new(x * self.c + y * self.s, -x * self.s + y * self.c)
    }
    fn world(self, p: Point2) -> Point2 {
        self.origin
            .offset(p.x * self.c - p.y * self.s, p.x * self.s + p.y * self.c)
    }
}
fn perimeter(r: &[Point2]) -> f64 {
    r.iter()
        .zip(r.iter().cycle().skip(1))
        .take(r.len())
        .map(|(a, b)| a.distance(*b))
        .sum()
}
fn ring_world(r: &LineString<f64>, o: Point2) -> Vec<Point2> {
    let mut p = r.0.iter().map(|v| o.offset(v.x, v.y)).collect::<Vec<_>>();
    if p.first() == p.last() {
        p.pop();
    }
    p
}
fn from_geo(g: MultiPolygon<f64>, origin: Point2) -> Result<MultiRegion2> {
    let m = MultiRegion2 {
        regions: g
            .0
            .iter()
            .map(|p| Region2 {
                outer: ring_world(p.exterior(), origin),
                holes: p
                    .interiors()
                    .iter()
                    .map(|h| ring_world(h, origin))
                    .collect(),
            })
            .collect(),
    };
    Ok(m.canonicalized()?)
}
fn edge_partition(
    domain: &MultiRegion2,
    spec: Option<&EdgeSpec>,
) -> Result<(MultiRegion2, MultiRegion2, f64)> {
    let Some(e) = spec else {
        return Ok((domain.clone(), MultiRegion2::default(), 0.));
    };
    let origin = domain.regions[0].outer[0];
    let mut polys = vec![];
    let mut length = 0.;
    for r in &domain.regions {
        for ring in std::iter::once(&r.outer).chain(r.holes.iter().filter(|_| e.include_holes)) {
            length += perimeter(ring);
            let mut coords: Vec<_> = ring
                .iter()
                .map(|p| Coord {
                    x: p.x - origin.x,
                    y: p.y - origin.y,
                })
                .collect();
            coords.push(coords[0]);
            let b = LineString::new(coords)
                .buffer_with_style(BufferStyle::new(e.width_mm / 1000.).line_join(LineJoin::Bevel));
            polys.extend(b.0)
        }
    }
    let band = from_geo(unary_union(&polys), origin)?;
    let edge = intersection(domain, &band)?;
    // Use identical original operands and local overlay grid for both
    // complementary halves. Re-clipping a previously quantized intersection
    // uses a second independently rounded grid and can lose common seams.
    let core = difference(domain, &band)?;
    let sum = core.area_m2() + edge.area_m2();
    if (sum - domain.area_m2()).abs() > tol_area(domain.area_m2()) {
        return Err(HardscapeError::Precision(format!(
            "бордюр и ядро не замыкают исходную область: domain={:.12}, edge={:.12}, core={:.12}, residual={:.12}",
            domain.area_m2(),
            edge.area_m2(),
            core.area_m2(),
            sum - domain.area_m2()
        )));
    }
    Ok((core, edge, length))
}
fn rect(x: f64, y: f64, x1: f64, y1: f64) -> Bounds2 {
    Bounds2 {
        min: Point2::new(x, y),
        max: Point2::new(x1, y1),
    }
}
fn corners(r: Bounds2) -> [Point2; 4] {
    [
        r.min,
        Point2::new(r.max.x, r.min.y),
        r.max,
        Point2::new(r.min.x, r.max.y),
    ]
}
fn idx(x: f64) -> Result<i64> {
    if !x.is_finite() || x.abs() > 1e12 {
        return Err(HardscapeError::Budget);
    }
    Ok(x.floor() as i64)
}
fn range(min: f64, max: f64, p: f64) -> Result<std::ops::RangeInclusive<i64>> {
    Ok((idx(min / p)? - 1)..=(idx(max / p)? + 1))
}
fn edge_key(a: Point2, b: Point2) -> [(u64, u64); 2] {
    let k = |p: Point2| {
        (
            if p.x == 0. { 0 } else { p.x.to_bits() },
            if p.y == 0. { 0 } else { p.y.to_bits() },
        )
    };
    let mut key = [k(a), k(b)];
    key.sort_unstable();
    key
}
fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        let p = parent[i];
        parent[i] = parent[p];
        i = parent[i]
    }
    i
}
struct Acc<'a> {
    input: &'a LayoutInput,
    limits: WorkLimits,
    cancel: &'a CancelToken,
    frame: Frame,
    triangles: Vec<[Point2; 3]>,
    index: Option<Index>,
    tiles: Vec<TileGeometry>,
    cells: usize,
    work: usize,
    render_tri: usize,
    preview_truncated: bool,
    window_incomplete: bool,
    rendered_area: f64,
    full: u64,
    cut: u64,
    cut_pieces: u64,
    net: f64,
    joint: f64,
}
impl Acc<'_> {
    fn cell(&mut self, key: TileKey, cell: Bounds2, j: f64, blank_area: f64) -> Result<()> {
        self.cells += 1;
        if self.cells > self.limits.max_cells {
            return Err(HardscapeError::Budget);
        }
        self.cancel.check()?;
        let mut candidates = vec![];
        if let Some(i) = &self.index {
            i.query(cell, &mut candidates)
        }
        if candidates.is_empty() {
            return Ok(());
        }
        candidates.sort_unstable();
        budget(
            &mut self.work,
            candidates
                .len()
                .checked_mul(5)
                .ok_or(HardscapeError::Budget)?,
            self.limits,
            self.cancel,
        )?;
        let unit = Bounds2 {
            min: cell.min.offset(j * 0.5, j * 0.5),
            max: cell.max.offset(-j * 0.5, -j * 0.5),
        };
        let strips = [
            Bounds2 {
                min: cell.min,
                max: Point2::new(cell.max.x, unit.min.y),
            },
            Bounds2 {
                min: Point2::new(cell.min.x, unit.max.y),
                max: cell.max,
            },
            Bounds2 {
                min: Point2::new(cell.min.x, unit.min.y),
                max: Point2::new(unit.min.x, unit.max.y),
            },
            Bounds2 {
                min: Point2::new(unit.max.x, unit.min.y),
                max: Point2::new(cell.max.x, unit.max.y),
            },
        ];
        let world_bounds = Bounds2::of(&corners(cell).map(|p| self.frame.world(p)));
        let requested = self
            .input
            .preview
            .is_none_or(|b| b.intersects(world_bounds));
        let retain = requested
            && self.tiles.len() < self.limits.max_preview_cells
            && self.render_tri < self.limits.max_preview_triangles;
        let mut ut = vec![];
        let mut jt = vec![];
        let mut total = 0.;
        let mut grout = 0.;
        let mut cell_area = 0.;
        let mut parent = vec![];
        let mut edges = BTreeMap::new();
        for i in candidates {
            let t = self.triangles[i];
            if !positive_overlap(t, cell) {
                continue;
            }
            let cp = clip_rect(&t, cell);
            let ca = sum_area(&cp);
            if ca == 0. {
                continue;
            }
            cell_area += ca;
            let up = if positive_overlap(t, unit) {
                clip_rect(&t, unit)
            } else {
                vec![]
            };
            let a = sum_area(&up);
            if a > 0. {
                total += a;
                let id = parent.len();
                parent.push(id);
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    if positive_edge(a, b, unit)
                        && let Some(prev) = edges.insert(edge_key(a, b), id)
                    {
                        let x = root(&mut parent, id);
                        let y = root(&mut parent, prev);
                        if x != y {
                            parent[x] = y;
                        }
                    }
                }
                if retain {
                    ut.extend(fan(&up).into_iter().map(|t| t.map(|p| self.frame.world(p))))
                }
            }
            if j > 0. {
                for r in strips {
                    if !positive_overlap(t, r) {
                        continue;
                    }
                    let p = clip_rect(&t, r);
                    grout += sum_area(&p);
                    if retain {
                        jt.extend(fan(&p).into_iter().map(|t| t.map(|p| self.frame.world(p))))
                    }
                }
            }
        }
        if (total + grout - cell_area).abs() > tol_area(cell_area) {
            return Err(HardscapeError::Precision(
                "ячейка не замыкается плиткой и швом".into(),
            ));
        }
        if cell_area == 0. {
            return Ok(());
        }
        let pieces = (0..parent.len())
            .filter(|&i| root(&mut parent, i) == i)
            .count() as u64;
        let cut = total > 0. && (total - blank_area).abs() > blank_area.max(1.) * 1e-9;
        if total > 0. {
            if cut {
                self.cut += 1;
                self.cut_pieces += pieces;
            } else {
                if pieces != 1 {
                    return Err(HardscapeError::Precision(format!(
                        "полный элемент {key:?} имеет {pieces} части, area={total:.17}, blank={blank_area:.17}"
                    )));
                }
                self.full += 1
            }
        }
        self.net += total;
        self.joint += grout;
        if retain {
            let wa = ut.iter().map(|t| area(*t)).sum::<f64>();
            let wj = jt.iter().map(|t| area(*t)).sum::<f64>();
            if (wa - total).abs() > tol_area(total) || (wj - grout).abs() > tol_area(grout) {
                return Err(HardscapeError::Precision(
                    "мировые координаты раскроя потеряли площадь".into(),
                ));
            }
            let geometry_complete = self.input.preview.is_none_or(|b| {
                ut.iter()
                    .chain(&jt)
                    .flatten()
                    .all(|p| p.x >= b.min.x && p.x <= b.max.x && p.y >= b.min.y && p.y <= b.max.y)
            });
            if let Some(window) = self.input.preview {
                let clip = |triangles: Vec<[Point2; 3]>| {
                    triangles
                        .into_iter()
                        .flat_map(|t| fan(&clip_rect(&t, window)))
                        .collect::<Vec<_>>()
                };
                ut = clip(ut);
                jt = clip(jt);
            }
            let emitted = ut.iter().chain(&jt).map(|t| area(*t)).sum::<f64>();

            if !geometry_complete {
                self.preview_truncated = true;
            }
            if self.render_tri + ut.len() + jt.len() > self.limits.max_preview_triangles {
                self.preview_truncated = true;
                self.window_incomplete = true;
            } else if emitted > 0. {
                self.render_tri += ut.len() + jt.len();
                self.rendered_area += emitted;
                self.tiles.push(TileGeometry {
                    key,
                    unit_triangles: ut,
                    joint_triangles: jt,
                    net_area_m2: total,
                    joint_area_m2: grout,
                    piece_count: pieces,
                    cut,
                    geometry_complete,
                });
            }
        } else {
            self.preview_truncated = true;
            if requested {
                self.window_incomplete = true;
            }
        }
        Ok(())
    }
}
pub fn evaluate_layout(
    input: &LayoutInput,
    limits: WorkLimits,
    cancel: &CancelToken,
) -> Result<LayoutResult> {
    limits.check()?;
    cancel.check()?;
    input.recipe.validate()?;
    let domain = input.domain.canonicalized()?;
    if domain.regions.is_empty()
        || input.layer_thicknesses_mm.len() > 12
        || !(0.01..=10000.).contains(&input.top_thickness_mm)
        || input
            .layer_thicknesses_mm
            .iter()
            .any(|t| !(0.01..=10000.).contains(t))
        || input
            .spare_percent
            .is_some_and(|p| !(0. ..=100.).contains(&p))
        || input
            .preview
            .is_some_and(|p| !p.valid() || p.max.x - p.min.x < 0.001 || p.max.y - p.min.y < 0.001)
    {
        return Err(HardscapeError::Invalid(
            "область, слои, запас или окно".into(),
        ));
    }
    let (core, edge, length) = edge_partition(&domain, input.recipe.edging.as_ref())?;
    let da = domain.area_m2();
    let ca = core.area_m2();
    let ea = edge.area_m2();
    let gross = std::iter::once(input.top_thickness_mm)
        .chain(input.layer_thicknesses_mm.iter().copied())
        .map(|t| da * t / 1000.)
        .collect();
    let mut metrics = LayoutMetrics {
        domain_area_m2: da,
        core_area_m2: ca,
        edge_area_m2: ea,
        tile_area_m2: None,
        joint_area_m2: None,
        edge_length_m: length,
        full_units: None,
        cut_units: None,
        cut_pieces: None,
        blank_units: None,
        blank_area_m2: None,
        offcut_area_m2: None,
        spare_units: None,
        gross_layer_volumes_m3: gross,
        top_net_volume_m3: da * input.top_thickness_mm / 1000.,
        top_joint_void_m3: None,
    };
    if input.recipe.kind == LayoutKind::Loose {
        return Ok(LayoutResult {
            core,
            edge,
            tiles: vec![],
            metrics,
            preview_truncated: false,
            preview_coverage: None,
        });
    }
    let [l, w] = input
        .recipe
        .format_mm
        .expect("validated")
        .map(|v| v / 1000.);
    let j = input.recipe.joint_mm.expect("validated") / 1000.;
    let blank = l * w;
    let frame = Frame::new(&input.recipe);
    let triangles = triangulate(&core)?
        .into_iter()
        .map(|t| t.map(|p| frame.local(p)))
        .collect::<Vec<_>>();
    let bounds = triangles
        .iter()
        .map(|t| Bounds2::of(t))
        .reduce(Bounds2::merge);
    let index = index_tri(&triangles);
    let mut a = Acc {
        input,
        limits,
        cancel,
        frame,
        triangles,
        index,
        tiles: vec![],
        cells: 0,
        work: 0,
        render_tri: 0,
        preview_truncated: false,
        window_incomplete: false,
        rendered_area: 0.,
        full: 0,
        cut: 0,
        cut_pieces: 0,
        net: 0.,
        joint: 0.,
    };
    if let Some(b) = bounds {
        match input.recipe.pattern.expect("validated") {
            LayPattern::Stack | LayPattern::RunningBond => {
                let lx = l + j;
                let wy = w + j;
                for row in range(b.min.y, b.max.y, wy)? {
                    let shift = if input.recipe.pattern == Some(LayPattern::RunningBond)
                        && row.rem_euclid(2) == 1
                    {
                        lx * input.recipe.bond_fraction
                    } else {
                        0.
                    };
                    for col in range(b.min.x - shift, b.max.x - shift, lx)? {
                        a.cell(
                            TileKey {
                                row,
                                column: col,
                                part: 0,
                            },
                            rect(
                                col as f64 * lx + shift,
                                row as f64 * wy,
                                (col + 1) as f64 * lx + shift,
                                (row + 1) as f64 * wy,
                            ),
                            j,
                            blank,
                        )?;
                    }
                }
            }
            LayPattern::Herringbone => {
                let p = w + j;
                let ur = range(b.min.x + b.min.y - 4. * p, b.max.x + b.max.y, 4. * p)?;
                let vr = range(
                    b.min.x - b.max.y - 3. * p,
                    b.max.x - b.min.y + 2. * p,
                    2. * p,
                )?;
                for row in ur {
                    for col in vr.clone() {
                        let ix = 2 * row + col;
                        let iy = 2 * row - col;
                        let x = ix as f64 * p;
                        let y = iy as f64 * p;
                        a.cell(
                            TileKey {
                                row,
                                column: col,
                                part: 0,
                            },
                            rect(x, y, (ix + 2) as f64 * p, (iy + 1) as f64 * p),
                            j,
                            blank,
                        )?;
                        a.cell(
                            TileKey {
                                row,
                                column: col,
                                part: 1,
                            },
                            rect(
                                (ix + 2) as f64 * p,
                                y,
                                (ix + 3) as f64 * p,
                                (iy + 2) as f64 * p,
                            ),
                            j,
                            blank,
                        )?;
                    }
                }
            }
        }
    }
    if (a.net + a.joint - ca).abs() > tol_area(ca) {
        return Err(HardscapeError::Precision(format!(
            "раскладка не замыкает площадь: {} vs {ca}",
            a.net + a.joint
        )));
    }
    let count = a.full + a.cut;
    let ba = count as f64 * blank;
    if a.net - ba > tol_area(ba) {
        return Err(HardscapeError::Precision(
            "установленная площадь больше заготовок".into(),
        ));
    }
    metrics.tile_area_m2 = Some(a.net);
    metrics.joint_area_m2 = Some(a.joint);
    metrics.full_units = Some(a.full);
    metrics.cut_units = Some(a.cut);
    metrics.cut_pieces = Some(a.cut_pieces);
    metrics.blank_units = Some(count);
    metrics.blank_area_m2 = Some(ba);
    metrics.offcut_area_m2 = Some((ba - a.net).max(0.));
    metrics.spare_units = input
        .spare_percent
        .map(|p| (count as f64 * p / 100.).ceil() as u64);
    metrics.top_net_volume_m3 = (a.net + ea) * input.top_thickness_mm / 1000.;
    metrics.top_joint_void_m3 = Some(a.joint * input.top_thickness_mm / 1000.);
    let preview_coverage = if a.window_incomplete {
        None
    } else {
        let coverage = if let Some(window) = input.preview {
            intersection(
                &core,
                &MultiRegion2 {
                    regions: vec![Region2 {
                        outer: corners(window).to_vec(),
                        holes: vec![],
                    }],
                },
            )?
        } else {
            core.clone()
        };
        if (coverage.area_m2() - a.rendered_area).abs() > tol_area(coverage.area_m2()) {
            return Err(HardscapeError::Precision(
                "отрисованный фрагмент не замыкает окно раскладки".into(),
            ));
        }
        Some(coverage)
    };
    Ok(LayoutResult {
        core,
        edge,
        tiles: a.tiles,
        metrics,
        preview_truncated: a.preview_truncated,
        preview_coverage,
    })
}
