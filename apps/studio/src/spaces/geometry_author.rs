//! Native authoring state; no persisted data until one validated typed command.
use super::{self as visual, DetailProjection, Editor, Selection, Space, State, Tool};
use bevy::prelude::*;
use geometry::v2::{
    self as g, CurvePath, CurveSegment, GeometryPolicy, Region2, V2Error, WidthProfile,
};
use geometry::{Point2, TOLERANCE_M};
use project::geometry_v2::{
    self as p, GeometryCommand, GeometryV2, MaterialRef, PathDraft, RegionDraft, SegmentAssignment,
    TopologyNodeId,
};
use project::{EntityId, Project, ProjectError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::spaces) enum Mode {
    #[default]
    Line,
    Arc,
    Cubic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Handle {
    Vertex(usize),
    Mid(usize),
    ArcBulge(usize),
    Tangent(usize, bool),
    Width(usize),
    RingVertex(usize, usize),
    RingMid(usize, usize),
    Junction(TopologyNodeId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Action {
    Mode(Mode),
    Hole,
    Insert,
    Delete,
    DeleteAuthor,
    Width,
    AddWidth,
    Coordinates,
    Material,
    Priority(i32),
    Site,
    Exclusion,
    NextCandidate,
    Back,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Field {
    Width(EntityId, usize, u64),
    Coordinates(EntityId, Handle, u64),
    Material(EntityId, u64),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::spaces) struct Author {
    pub mode: Mode,
    pub curve: Option<CurvePath>,
    pub pending: Vec<Point2>,
    pub hole: Option<(EntityId, u64)>,
    pub revision: Option<u64>,
    pub selected: Option<(EntityId, Handle)>,
    pub drag: Option<Drag>,
    pub pick_candidates: Vec<EntityId>,
    pub pick_revision: Option<u64>,
    pub error: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct Drag {
    pub id: EntityId,
    pub handle: Handle,
    pub revision: u64,
    pub base: Point2,
    pub at: Point2,
    pub moved: bool,
    pub ghost: Ghost,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::spaces) struct Ghost {
    pub rings: Vec<(Vec<Point2>, bool)>,
    pub dots: Vec<Point2>,
    pub error: Option<String>,
    pub snap: Option<Point2>,
    pub snap_label: Option<&'static str>,
}
fn policy() -> GeometryPolicy {
    GeometryPolicy::default()
}
pub(in crate::spaces) fn reason(e: V2Error) -> String {
    use V2Error::*;
    match e {
 NonFinite => "Некорректные координаты".into(), CoordinateRange => "Координаты вне допустимой точности".into(),
 TooFewVertices => "Недостаточно различных точек".into(), ShortEdge{ring,edge}=>format!("Контур {}, ребро {} короче 1 мм",ring+1,edge+1),
 Degenerate{ring}=>format!("Контур {} вырожден",ring+1), SelfIntersection{ring,edge,other}=>format!("Контур {}: рёбра {} и {} пересекаются",ring+1,edge+1,other+1),
 RingsTouch{ring,other}=>format!("Контуры {} и {} касаются или пересекаются",ring+1,other+1),
 HoleOutside{hole}=>format!("Отверстие {} должно находиться строго внутри области",hole+1),
 HolesOverlap{hole,other}=>format!("Отверстия {} и {} пересекаются",hole+1,other+1),
 InvalidArc=>"Дуга невозможна: задайте три различные неколлинеарные точки".into(),
 InvalidSegment{segment,..}=>format!("Некорректный сегмент {}",segment+1),
 InvalidWidth|InvalidWidthKnot{..}|ClosedWidthMismatch=>"Некорректный профиль ширины (0,5–20 м); замкнутая ось требует одинаковой ширины на концах".into(),
 SampleBudget|WorkBudget=>"Форма превысила допустимый объём расчёта".into(),
 InvalidClosure=>"Замкните кривую в начальной точке".into(),
 _=>format!("Некорректная геометрия ({e})") }
}
fn project_reason(e: ProjectError) -> String {
    let raw = e.to_string();
    if let ProjectError::GeometryV2(s) = e {
        if s.chars().any(|c| ('А'..='я').contains(&c)) {
            return s;
        }
        let msg = s.to_lowercase();
        if msg.contains("hole") {
            return "Отверстие выходит за границу, касается контура или пересекает другое отверстие"
                .into();
        }
        if msg.contains("arc") {
            return "Некорректная дуга".into();
        }
        if msg.contains("intersect") {
            return "Контур пересекает себя или соседнюю границу".into();
        }
        if msg.contains("budget") {
            return "Превышен допустимый объём расчёта".into();
        }
    }
    eprintln!("Geometry 2.0: {raw}");
    "Изменение не применено. Проверьте геометрию, рельеф и связи".into()
}
fn id(sel: Selection) -> EntityId {
    match sel {
        Selection::Record(id) | Selection::Geometry(id) => id,
    }
}
/// Native semantic IDs can be records or legacy site geometry. A mapped raw
/// author is not a fabricated Artifact; preserve its original EntityId.
pub(in crate::spaces) fn selection_for_id(project: &Project, id: EntityId) -> Option<Selection> {
    if project.record(id).is_some() {
        Some(Selection::Record(id))
    } else if project.get(id).is_some_and(|_| {
        project
            .geometry_v2_view()
            .is_some_and(|v| v.owns_object(id))
    }) {
        Some(Selection::Geometry(id))
    } else {
        None
    }
}
pub(in crate::spaces) fn canonical(
    project: &Project,
    selection: Option<Selection>,
) -> Option<EntityId> {
    let v = project.geometry_v2_view()?;
    let id = id(selection?);
    v.path(id)
        .map(|p| p.object_id)
        .or_else(|| v.region(id).map(|r| r.object_id))
}
fn end(curve: &CurvePath) -> Point2 {
    curve.segments.last().map_or(curve.start, CurveSegment::end)
}
fn start(curve: &CurvePath, i: usize) -> Point2 {
    if i == 0 {
        curve.start
    } else {
        curve.segments[i - 1].end()
    }
}
fn assignments(path: &p::PathAuthor) -> Vec<SegmentAssignment> {
    path.segment_ids
        .iter()
        .map(|&id| SegmentAssignment {
            existing: Some(id),
            parent: None,
        })
        .collect()
}
fn path_command(
    path: &p::PathAuthor,
    curve: CurvePath,
    segments: Vec<SegmentAssignment>,
) -> GeometryCommand {
    GeometryCommand::ReplaceCurve {
        object_id: path.object_id,
        curve,
        segments,
    }
}
fn ring_mut(region: &mut Region2, i: usize) -> Option<&mut Vec<Point2>> {
    if i == 0 {
        Some(&mut region.outer)
    } else {
        region.holes.get_mut(i - 1)
    }
}
fn midpoint(a: Point2, b: Point2) -> Point2 {
    a.offset((b.x - a.x) * 0.5, (b.y - a.y) * 0.5)
}
fn width_axis(path: &p::PathAuthor, i: usize) -> Option<(Point2, Point2)> {
    let k = path.width.knots.get(i)?;
    let flat = g::flatten(&path.curve, &policy()).ok()?;
    let edge = flat.edges().find(|e| e.station1 >= k.station)?;
    let t =
        ((k.station - edge.station0) / (edge.station1 - edge.station0).max(1e-14)).clamp(0., 1.);
    let xy = edge
        .a
        .offset((edge.b.x - edge.a.x) * t, (edge.b.y - edge.a.y) * t);
    let length = edge.a.distance(edge.b);
    if length < TOLERANCE_M {
        return None;
    }
    let n = Point2::new(
        -(edge.b.y - edge.a.y) / length,
        (edge.b.x - edge.a.x) / length,
    );
    Some((xy, n))
}
pub(in crate::spaces) fn grips(v: &GeometryV2, object: EntityId) -> Vec<(Handle, Point2)> {
    let mut out = Vec::new();
    if let Some(path) = v.path(object) {
        let c = &path.curve;
        out.push((Handle::Vertex(0), c.start));
        for (i, s) in c.segments.iter().enumerate() {
            if !(c.closed && i + 1 == c.segments.len()) {
                out.push((Handle::Vertex(i + 1), s.end()));
            }
            if let Ok(at) = c.point_at(i, 0.5) {
                out.push((Handle::Mid(i), at));
            }
            match s {
                CurveSegment::Arc { .. } => {
                    if let Ok(at) = c.point_at(i, 0.5) {
                        out.push((Handle::ArcBulge(i), at));
                    }
                }
                CurveSegment::Cubic { c1, c2, .. } => {
                    out.push((Handle::Tangent(i, false), *c1));
                    out.push((Handle::Tangent(i, true), *c2));
                }
                _ => {}
            }
        }
        for (i, k) in path.width.knots.iter().enumerate() {
            if let Some((at, n)) = width_axis(path, i) {
                out.push((
                    Handle::Width(i),
                    at.offset(n.x * k.width_m / 2., n.y * k.width_m / 2.),
                ));
            }
        }
        for node in &v.network.nodes {
            let sources: std::collections::BTreeSet<_> = node
                .relations
                .iter()
                .filter_map(|r| {
                    if let p::NodeRelation::Endpoint { source, .. } = r {
                        Some(source.object_id)
                    } else {
                        None
                    }
                })
                .collect();
            // Only pure authored endpoint nodes: interior intersection moves are not supported.
            if sources.len() > 1
                && sources.contains(&path.object_id)
                && v.network
                    .edges
                    .iter()
                    .filter(|e| e.a == node.id || e.b == node.id)
                    .all(|e| {
                        (e.a != node.id || e.t0 <= 1e-8) && (e.b != node.id || e.t1 >= 1. - 1e-8)
                    })
                && node
                    .relations
                    .iter()
                    .filter_map(|r| {
                        if let p::NodeRelation::Endpoint { source, .. } = r {
                            Some(source)
                        } else {
                            None
                        }
                    })
                    .all(|source| {
                        v.path(source.object_id).is_some_and(|p| {
                            p.segment_ids
                                .iter()
                                .position(|id| *id == source.segment_id)
                                .is_some_and(|i| {
                                    !matches!(p.curve.segments[i], CurveSegment::Arc { .. })
                                })
                        })
                    })
            {
                out.retain(|(h, pt)| {
                    !matches!(h, Handle::Vertex(_)) || pt.distance(node.xy) > TOLERANCE_M
                });
                out.insert(0, (Handle::Junction(node.id), node.xy));
            }
        }
    } else if let Some(r) = v.region(object) {
        for (j, rr) in std::iter::once(&r.region.outer)
            .chain(r.region.holes.iter())
            .enumerate()
        {
            for (i, &pt) in rr.iter().enumerate() {
                out.push((Handle::RingVertex(j, i), pt));
                out.push((Handle::RingMid(j, i), midpoint(pt, rr[(i + 1) % rr.len()])));
            }
        }
    }
    out
}
pub(in crate::spaces) fn handle_name(h: Handle) -> &'static str {
    match h {
        Handle::Vertex(_) | Handle::RingVertex(..) => "Вершина",
        Handle::Mid(_) | Handle::RingMid(..) => "Середина / вставка",
        Handle::ArcBulge(_) => "Прогиб дуги",
        Handle::Tangent(..) => "Управляющая точка",
        Handle::Width(_) => "Ширина",
        Handle::Junction(_) => "Общий узел",
    }
}
pub(in crate::spaces) fn handle_at(v: &GeometryV2, id: EntityId, h: Handle) -> Option<Point2> {
    grips(v, id)
        .into_iter()
        .find(|(k, _)| *k == h)
        .map(|(_, x)| x)
}
fn replace_endpoint(
    s: &CurveSegment,
    old_start: Point2,
    new_start: Point2,
    new_end: Point2,
) -> Result<CurveSegment, String> {
    Ok(match s {
        CurveSegment::Line { .. } => CurveSegment::Line { end: new_end },
        CurveSegment::Cubic { c1, c2, .. } => CurveSegment::Cubic {
            c1: *c1,
            c2: *c2,
            end: new_end,
        },
        CurveSegment::Arc { .. } => CurveSegment::arc_through(
            new_start,
            s.point_at(old_start, 0.5).map_err(reason)?,
            new_end,
        )
        .map_err(reason)?,
    })
}
fn move_command(
    v: &GeometryV2,
    id: EntityId,
    h: Handle,
    at: Point2,
) -> Result<GeometryCommand, String> {
    if let Handle::Junction(node_id) = h {
        return Ok(GeometryCommand::MoveSharedNode { node_id, xy: at });
    }
    if let Some(p) = v.path(id) {
        let mut c = p.curve.clone();
        let count = c.segments.len();
        match h {
            Handle::Vertex(i) => {
                if i > count {
                    return Err("Нет вершины".into());
                }
                if i == 0 {
                    c.start = at;
                    if c.closed {
                        let k = count - 1;
                        c.segments[k] = replace_endpoint(
                            &p.curve.segments[k],
                            start(&p.curve, k),
                            start(&p.curve, k),
                            at,
                        )?;
                    }
                } else {
                    let k = i - 1;
                    c.segments[k] = replace_endpoint(
                        &p.curve.segments[k],
                        start(&p.curve, k),
                        start(&p.curve, k),
                        at,
                    )?;
                }
                if i < count {
                    let old = &p.curve.segments[i];
                    c.segments[i] = replace_endpoint(old, start(&p.curve, i), at, old.end())?;
                }
            }
            Handle::ArcBulge(i) => {
                let old = c.segments.get(i).ok_or("Нет дуги")?;
                c.segments[i] =
                    CurveSegment::arc_through(start(&c, i), at, old.end()).map_err(reason)?;
            }
            Handle::Tangent(i, second) => {
                let Some(CurveSegment::Cubic { c1, c2, .. }) = c.segments.get_mut(i) else {
                    return Err("Нет управляющей точки".into());
                };
                if second { *c2 = at } else { *c1 = at }
            }
            Handle::Width(i) => {
                let (base, n) = width_axis(p, i).ok_or("Нет допустимого сечения")?;
                let width = 2. * ((at.x - base.x) * n.x + (at.y - base.y) * n.y).abs();
                return width_command(p, i, width);
            }
            _ => return Err("Выберите редактируемую ручку".into()),
        }
        return Ok(path_command(p, c, assignments(p)));
    }
    if let Some(r) = v.region(id) {
        let mut region = r.region.clone();
        if let Handle::RingVertex(j, i) = h {
            *ring_mut(&mut region, j)
                .and_then(|r| r.get_mut(i))
                .ok_or("Нет вершины")? = at;
            return Ok(GeometryCommand::ReplaceRegion {
                object_id: r.object_id,
                region,
            });
        }
    }
    Err("Нет авторской геометрии".into())
}
fn width_command(
    path: &p::PathAuthor,
    index: usize,
    width: f64,
) -> Result<GeometryCommand, String> {
    if !width.is_finite() || !(0.5..=20.).contains(&width) {
        return Err("Ширина должна быть 0,5–20 м".into());
    }
    let mut profile = path.width.clone();
    let len = profile.knots.len();
    profile.knots.get_mut(index).ok_or("Нет сечения")?.width_m = width;
    if path.curve.closed && (index == 0 || index == len - 1) {
        profile.knots[0].width_m = width;
        profile.knots[len - 1].width_m = width
    }
    Ok(GeometryCommand::SetWidthProfile {
        object_id: path.object_id,
        width: profile,
    })
}
/// Only an exact selected standalone Concept owner is eligible for the UI
/// delete affordance. The project command performs all authoritative reference
/// checks, including graph/generated/linked records, before mutation.
pub(in crate::spaces) fn can_delete_author(s: &State, e: &Editor) -> bool {
    if e.doc.active != Space::Concept
        || s.tool != Tool::Pick
        || s.author.selected.is_some()
        || s.author.active()
    {
        return false;
    }
    let Some(Selection::Record(id)) = s.selected(e.doc.active) else {
        return false;
    };
    let Some(v) = e.doc.model.geometry_v2_view() else {
        return false;
    };
    if v.site_region == Some(id) || v.exclusions.contains(&id) {
        return false;
    }
    match e.doc.model.record(id) {
        Some(project::Artifact::ConceptPath { .. }) => v.paths.contains_key(&id),
        Some(project::Artifact::Surface { .. }) => v
            .regions
            .get(&id)
            .is_some_and(|r| r.role == p::RegionRole::Surface && r.aliases.is_empty()),
        _ => false,
    }
}
pub(in crate::spaces) fn can_delete(v: &GeometryV2, id: EntityId, h: Handle) -> bool {
    if let Some(p) = v.path(id) {
        return matches!(h,Handle::Vertex(i) if !p.curve.closed&&p.curve.segments.len()>1&&(i==0||i==p.curve.segments.len()));
    }
    if let Some(r) = v.region(id)
        && let Handle::RingVertex(j, i) = h
    {
        let ring = if j == 0 {
            Some(&r.region.outer)
        } else {
            r.region.holes.get(j - 1)
        };
        return ring.is_some_and(|r| r.len() > 3 && i < r.len());
    }
    false
}
fn topology_edit(
    v: &GeometryV2,
    id: EntityId,
    h: Handle,
    insert: bool,
) -> Result<GeometryCommand, String> {
    if let Some(p) = v.path(id) {
        let mut curve = p.curve.clone();
        let mut ids = assignments(p);
        match (insert, h) {
            (true, Handle::Mid(i)) | (true, Handle::ArcBulge(i)) => {
                let segment = curve.segments.get(i).ok_or("Нет сегмента")?;
                let (a, b) = segment.split_at(start(&curve, i), 0.5).map_err(reason)?;
                curve.segments.splice(i..=i, [a, b]);
                let parent = p.segment_ids[i];
                ids.splice(
                    i..=i,
                    [
                        SegmentAssignment {
                            existing: Some(parent),
                            parent: None,
                        },
                        SegmentAssignment {
                            existing: None,
                            parent: Some(parent),
                        },
                    ],
                );
            }
            (false, Handle::Vertex(i)) if !curve.closed && curve.segments.len() > 1 => {
                if i == 0 {
                    curve.start = curve.segments.remove(0).end();
                    ids.remove(0);
                } else if i == curve.segments.len() {
                    curve.segments.pop();
                    ids.pop();
                } else {
                    return Err("Удаление внутреннего узла требует объединения сегментов. Пока доступно удаление крайних вершин открытой оси.".into());
                }
            }
            _ => {
                return Err(
                    "Выберите середину для вставки или допустимую вершину для удаления".into(),
                );
            }
        }
        return Ok(path_command(p, curve, ids));
    }
    if let Some(r) = v.region(id) {
        let mut region = r.region.clone();
        match (insert, h) {
            (true, Handle::RingMid(j, i)) => {
                let rr = ring_mut(&mut region, j).ok_or("Нет кольца")?;
                if i >= rr.len() {
                    return Err("Нет ребра".into());
                }
                rr.insert(i + 1, midpoint(rr[i], rr[(i + 1) % rr.len()]));
            }
            (false, Handle::RingVertex(j, i)) => {
                let rr = ring_mut(&mut region, j).ok_or("Нет кольца")?;
                if rr.len() <= 3 || i >= rr.len() {
                    return Err("Оставьте минимум три вершины кольца".into());
                }
                rr.remove(i);
            }
            _ => return Err("Выберите вершину или середину".into()),
        }
        return Ok(GeometryCommand::ReplaceRegion {
            object_id: r.object_id,
            region,
        });
    }
    Err("Нет авторской геометрии".into())
}
fn curve_ghost(curve: &CurvePath, width: &WidthProfile) -> Ghost {
    let mut ghost = Ghost::default();
    if curve.segments.is_empty() {
        ghost.dots.push(curve.start);
        return ghost;
    }
    match g::flatten(curve, &policy()) {
        Ok(flat) => ghost.rings.push((
            flat.points.into_iter().map(|p| p.xy).collect(),
            curve.closed,
        )),
        Err(err) => {
            ghost.error = Some(reason(err));
            ghost.rings.push((
                std::iter::once(curve.start)
                    .chain(curve.segments.iter().map(CurveSegment::end))
                    .collect(),
                false,
            ));
            return ghost;
        }
    }
    match g::path_footprint(curve, width, &policy()) {
        Ok(fp) => {
            for r in fp.regions.regions {
                ghost.rings.push((r.outer, true));
                for h in r.holes {
                    ghost.rings.push((h, true));
                }
            }
        }
        Err(e) => ghost.error = Some(reason(e)),
    }
    ghost
}
fn region_ghost(region: &Region2) -> Ghost {
    Ghost {
        rings: std::iter::once((region.outer.clone(), true))
            .chain(region.holes.iter().map(|h| (h.clone(), true)))
            .collect(),
        error: region.validate().err().map(reason),
        ..Default::default()
    }
}
fn command_ghost(v: &GeometryV2, cmd: &GeometryCommand) -> Ghost {
    match cmd {
        GeometryCommand::ReplaceCurve {
            object_id, curve, ..
        } => v
            .path(*object_id)
            .map_or_else(Ghost::default, |p| curve_ghost(curve, &p.width)),
        GeometryCommand::SetWidthProfile { object_id, width } => v
            .path(*object_id)
            .map_or_else(Ghost::default, |p| curve_ghost(&p.curve, width)),
        GeometryCommand::ReplaceRegion { region, .. } => region_ghost(region),
        GeometryCommand::MoveSharedNode { xy, .. } => Ghost {
            dots: vec![*xy],
            ..Default::default()
        },
        _ => Ghost::default(),
    }
}
pub(in crate::spaces) fn mode_label(m: Mode) -> &'static str {
    match m {
        Mode::Line => "Прямая",
        Mode::Arc => "Дуга",
        Mode::Cubic => "Кривая",
    }
}
fn next_segment(
    mode: Mode,
    from: Point2,
    points: &[Point2],
) -> Result<Option<CurveSegment>, String> {
    let count = match mode {
        Mode::Line => 1,
        Mode::Arc => 2,
        Mode::Cubic => 3,
    };
    if points.len() < count {
        return Ok(None);
    }
    if points.len() != count {
        return Err("Незавершённый сегмент".into());
    }
    Ok(Some(match mode {
        Mode::Line => CurveSegment::Line { end: points[0] },
        Mode::Arc => CurveSegment::arc_through(from, points[0], points[1]).map_err(reason)?,
        Mode::Cubic => CurveSegment::Cubic {
            c1: points[0],
            c2: points[1],
            end: points[2],
        },
    }))
}
impl Author {
    pub fn active(&self) -> bool {
        self.curve.is_some()
            || self.hole.is_some()
            || self.revision.is_some()
            || self.drag.is_some()
    }
    pub fn clear_draft(&mut self) {
        self.curve = None;
        self.pending.clear();
        self.hole = None;
        self.revision = None;
        self.error = None;
    }
    pub fn path_click(&mut self, point: Point2) -> Result<(), String> {
        if self.curve.is_none() {
            self.curve = Some(CurvePath {
                start: point,
                segments: vec![],
                closed: false,
            });
            return Ok(());
        }
        let curve = self.curve.as_mut().unwrap();
        let from = end(curve);
        if curve.closed {
            return Err("Ось замкнута · Enter завершает".into());
        }
        self.pending.push(point);
        let result = next_segment(self.mode, from, &self.pending);
        let seg = match result {
            Ok(Some(s)) => s,
            Ok(None) => return Ok(()),
            Err(e) => {
                self.pending.pop();
                return Err(e);
            }
        };
        let mut candidate = curve.clone();
        candidate.segments.push(seg);
        candidate.closed = end(&candidate).distance(candidate.start) < TOLERANCE_M;
        if candidate.closed && end(&candidate) != candidate.start {
            self.pending.pop();
            return Err("Для замыкания выберите точно начальную точку".into());
        }
        if let Err(e) = candidate.validate() {
            self.pending.pop();
            return Err(reason(e));
        }
        *curve = candidate;
        self.pending.clear();
        Ok(())
    }
    pub fn click_points(&self) -> Vec<Point2> {
        self.curve.as_ref().map_or_else(Vec::new, |c| {
            std::iter::once(c.start)
                .chain(c.segments.iter().map(CurveSegment::end))
                .chain(self.pending.iter().copied())
                .collect()
        })
    }
    pub fn backspace(&mut self) {
        self.error = None;
        if self.pending.pop().is_some() {
            return;
        }
        if let Some(c) = self.curve.as_mut() {
            if c.segments.pop().is_none() {
                self.curve = None;
                self.revision = None;
            } else {
                c.closed = false;
            }
        }
    }
}
pub(in crate::spaces) fn enabled(s: &State, e: &Editor) -> bool {
    s.scene_primary && s.scene_visible(e.doc.active) && e.doc.model.geometry_v2_view().is_some()
}
pub(in crate::spaces) fn selected(v: &GeometryV2, s: &State, space: Space) -> Option<EntityId> {
    let object = id(s.selected(space)?);
    v.path(object)
        .map(|p| p.object_id)
        .or_else(|| v.region(object).map(|r| r.object_id))
}
pub(in crate::spaces) fn screen_grips(
    s: &State,
    e: &Editor,
    projection: &DetailProjection,
    viewport: Rect,
) -> Vec<(Handle, Vec2)> {
    if !enabled(s, e)
        || s.tool != Tool::Pick
        || e.doc.active == Space::Vision
        || s.author.active() && s.author.drag.is_none()
        || s.library.open
        || s.catalog.open
        || s.design.open
        || s.guided.open
    {
        return vec![];
    }
    let v = e.doc.model.geometry_v2_view().unwrap();
    let Some(object) = selected(v, s, e.doc.active) else {
        return vec![];
    };
    let mut points = grips(v, object);
    if let Some((_, h)) = s.author.selected
        && let Some(i) = points.iter().position(|(g, _)| *g == h)
    {
        points.swap(0, i)
    }
    // Arc middle is both bulge and split: show bulge once, split via its inspector.
    points.retain(|(h,_)|!matches!(h,Handle::Mid(i) if v.path(object).is_some_and(|p|matches!(p.curve.segments[*i],CurveSegment::Arc{..}))));
    let mut cells = std::collections::BTreeSet::new();
    points
        .into_iter()
        .filter_map(|(h, p)| {
            let at = visual::scene_point(projection, viewport, p)?;
            cells
                .insert(((at.x / 12.).floor() as i32, (at.y / 12.).floor() as i32))
                .then_some((h, at))
        })
        .collect()
}
fn chord_projection(world: Point2, a: Point2, b: Point2) -> Option<Point2> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let l = dx * dx + dy * dy;
    (l > 0.).then(|| {
        let t = (((world.x - a.x) * dx + (world.y - a.y) * dy) / l).clamp(0., 1.);
        a.offset(dx * t, dy * t)
    })
}
pub(in crate::spaces) fn snapped(
    s: &State,
    model: &Project,
    projection: &DetailProjection,
    viewport: Rect,
    local: Vec2,
    exclude: Option<EntityId>,
) -> Option<(Point2, Option<&'static str>)> {
    let world = projection.ground(visual::detail_uv(viewport, local)?)?;
    if !s.snap_on {
        return Some((world, None));
    }
    let v = model.geometry_v2_view()?;
    let radius = visual::ground_aperture(projection, viewport, local);
    let mut best: Option<(u8, f32, Point2)> = None;
    let mut consider = |rank: u8, p: Point2| {
        if p.distance(world) > radius {
            return;
        }
        if let Some(at) = visual::scene_point(projection, viewport, p) {
            let d = at.distance(local);
            if d <= 9. && best.is_none_or(|(r, b, _)| rank < r || rank == r && d < b) {
                best = Some((rank, d, p));
            }
        }
    };
    if let Some(c) = &s.author.curve {
        consider(0, c.start)
    }
    for n in &v.network.nodes {
        if exclude.is_none_or(|id| {
            !n.relations.iter().any(|r| match r {
                p::NodeRelation::Endpoint { source, .. } => source.object_id == id,
                p::NodeRelation::Intersection { first, second, .. } => {
                    first.object_id == id || second.object_id == id
                }
            })
        }) {
            consider(0, n.xy);
        }
    }
    for p in v.paths.values().filter(|p| Some(p.object_id) != exclude) {
        consider(1, p.curve.start);
        for seg in &p.curve.segments {
            consider(1, seg.end());
        }
        let mut min = p.curve.start;
        let mut max = min;
        let mut bound = |q: Point2| {
            min.x = min.x.min(q.x);
            min.y = min.y.min(q.y);
            max.x = max.x.max(q.x);
            max.y = max.y.max(q.y);
        };
        for (i, seg) in p.curve.segments.iter().enumerate() {
            bound(seg.end());
            match seg {
                CurveSegment::Cubic { c1, c2, .. } => {
                    bound(*c1);
                    bound(*c2);
                }
                CurveSegment::Arc { center, .. } => {
                    let r = center.distance(start(&p.curve, i));
                    bound(center.offset(-r, -r));
                    bound(center.offset(r, r));
                }
                _ => {}
            }
        }
        if world.x >= min.x - radius
            && world.x <= max.x + radius
            && world.y >= min.y - radius
            && world.y <= max.y + radius
            && let Ok(flat) = g::flatten(&p.curve, &policy())
        {
            for edge in flat.edges() {
                let a = edge.a;
                let b = edge.b;
                let dx = b.x - a.x;
                let dy = b.y - a.y;
                if let Some(at) = chord_projection(world, a, b) {
                    consider(3, at);
                }
                if edge.t0 <= 0.5 && edge.t1 >= 0.5 && edge.t1 > edge.t0 {
                    let t = (0.5 - edge.t0) / (edge.t1 - edge.t0);
                    consider(2, a.offset(dx * t, dy * t));
                }
            }
        }
    }
    for r in v.regions.values().filter(|r| Some(r.object_id) != exclude) {
        for ring in std::iter::once(&r.region.outer).chain(r.region.holes.iter()) {
            for (i, &a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                consider(1, a);
                consider(2, midpoint(a, b));
                let dx = b.x - a.x;
                let dy = b.y - a.y;
                let l = dx * dx + dy * dy;
                if l > 0. {
                    let t = (((world.x - a.x) * dx + (world.y - a.y) * dy) / l).clamp(0., 1.);
                    consider(3, a.offset(dx * t, dy * t));
                }
            }
        }
    }
    Some(best.map_or((world, None), |(rank, _, p)| {
        (
            p,
            Some(match rank {
                0 => "Узел / начало",
                1 => "Конец",
                2 => "Середина",
                _ => "Ребро",
            }),
        )
    }))
}
pub(in crate::spaces) fn press(s: &mut State, e: &mut Editor, point: Point2) -> Result<(), String> {
    if s.author
        .revision
        .is_some_and(|r| r != e.doc.model.revision())
    {
        return Err("Проект изменился. Отмените черновик и начните заново".into());
    }
    if s.draft.len() >= 4096 {
        return Err("Слишком много точек".into());
    }
    if s.tool == Tool::Path {
        s.author.path_click(point)?;
    } else if s
        .draft
        .last()
        .is_some_and(|x| x.distance(point) < TOLERANCE_M)
    {
        return Err("Выберите другую точку".into());
    }
    s.author.revision = Some(e.doc.model.revision());
    s.author.error = None;
    if s.tool == Tool::Path {
        s.draft = s.author.click_points();
    } else {
        s.draft.push(point);
    }
    e.status = if s.tool == Tool::Path {
        if s.author.pending.is_empty() {
            format!(
                "{} · следующий сегмент или Enter",
                mode_label(s.author.mode)
            )
        } else {
            match s.author.mode {
                Mode::Arc => "Дуга · выберите конечную точку".into(),
                Mode::Cubic => {
                    if s.author.pending.len() == 1 {
                        "Кривая · вторая управляющая точка".into()
                    } else {
                        "Кривая · конечная точка".into()
                    }
                }
                _ => String::new(),
            }
        }
    } else {
        "Следующая вершина · Enter: готово · Esc: отмена".into()
    };
    Ok(())
}
pub(in crate::spaces) fn can_finish(s: &State) -> bool {
    if s.tool == Tool::Path {
        s.author
            .curve
            .as_ref()
            .is_some_and(|c| !c.segments.is_empty())
            && s.author.pending.is_empty()
    } else {
        s.draft.len() >= 3
    }
}
#[derive(Clone, PartialEq)]
struct GhostKey {
    revision: u64,
    mode: Mode,
    curve: Option<CurvePath>,
    pending: Vec<Point2>,
    hole: Option<(EntityId, u64)>,
    draft: Vec<Point2>,
    tool: Tool,
    width: f64,
    snap_on: bool,
    cursor: Option<(Vec2, Point2, f64)>,
}
#[derive(Default)]
pub(in crate::spaces) struct GhostMemo {
    last: Option<(GhostKey, Ghost)>,
}
impl GhostMemo {
    pub fn get(&mut self, s: &State, e: &Editor, p: &DetailProjection, viewport: Rect) -> Ghost {
        if let Some(d) = &s.author.drag {
            return d.ghost.clone();
        }
        let cursor = s.cursor.filter(|at| viewport.contains(*at)).and_then(|at| {
            Some((
                at,
                p.ground(visual::detail_uv(viewport, at)?)?,
                visual::ground_aperture(p, viewport, at),
            ))
        });
        let key = GhostKey {
            revision: e.doc.model.revision(),
            mode: s.author.mode,
            curve: s.author.curve.clone(),
            pending: s.author.pending.clone(),
            hole: s.author.hole,
            draft: s.draft.clone(),
            tool: s.tool,
            width: s.path_width,
            snap_on: s.snap_on,
            cursor,
        };
        if let Some((k, g)) = &self.last
            && *k == key
        {
            return g.clone();
        }
        let snap = cursor.and_then(|(at, _, _)| snapped(s, &e.doc.model, p, viewport, at, None));
        let ghost = draft_ghost(s, e, snap);
        self.last = Some((key, ghost.clone()));
        ghost
    }
}

pub(in crate::spaces) fn draft_ghost(
    s: &State,
    e: &Editor,
    cursor: Option<(Point2, Option<&'static str>)>,
) -> Ghost {
    if let Some(d) = &s.author.drag {
        return d.ghost.clone();
    }
    if s.tool == Tool::Path {
        let Some(mut c) = s.author.curve.clone() else {
            return Ghost::default();
        };
        let mut pending = s.author.pending.clone();
        let mut ghost = Ghost::default();
        if let Some((at, snap)) = cursor {
            if snap.is_some() {
                ghost.snap = Some(at);
                ghost.snap_label = snap;
            }
            pending.push(at);
            match next_segment(s.author.mode, end(&c), &pending) {
                Ok(Some(seg)) => {
                    c.segments.push(seg);
                    c.closed = end(&c) == c.start;
                    pending.clear()
                }
                Ok(None) => {}
                Err(err) => ghost.error = Some(err),
            }
        }
        let mut actual = curve_ghost(&c, &WidthProfile::constant(s.path_width));
        actual.snap = ghost.snap;
        actual.snap_label = ghost.snap_label;
        if ghost.error.is_some() {
            actual.error = ghost.error
        }
        if !pending.is_empty() {
            actual.rings.push((
                std::iter::once(end(&c))
                    .chain(pending.iter().copied())
                    .collect(),
                false,
            ));
            actual.dots = pending;
        }
        return actual;
    }
    if matches!(s.tool, Tool::Area | Tool::Mask) {
        let mut points = s.draft.clone();
        let mut snap = None;
        let mut snap_label = None;
        if let Some((at, b)) = cursor {
            if b.is_some() {
                snap = Some(at);
                snap_label = b;
            }
            if points.last().is_none_or(|p| p.distance(at) >= TOLERANCE_M) {
                points.push(at)
            }
        }
        let mut ghost = if points.len() >= 3 {
            if let Some((id, _)) = s.author.hole {
                let mut region = e
                    .doc
                    .model
                    .geometry_v2_view()
                    .and_then(|v| v.region(id))
                    .map(|r| r.region.clone())
                    .unwrap_or(Region2 {
                        outer: vec![],
                        holes: vec![],
                    });
                region.holes.push(points.clone());
                region_ghost(&region)
            } else {
                region_ghost(&Region2 {
                    outer: points.clone(),
                    holes: vec![],
                })
            }
        } else {
            Ghost {
                rings: vec![(points.clone(), false)],
                ..Default::default()
            }
        };
        ghost.dots = points;
        ghost.snap = snap;
        ghost.snap_label = snap_label;
        return ghost;
    }
    Ghost::default()
}
pub(in crate::spaces) fn commit(
    s: &mut State,
    e: &mut Editor,
    revision: u64,
    cmd: GeometryCommand,
) -> Result<EntityId, String> {
    let p = &mut e.doc.model;
    // Full canonical validation before commit; local drag preview never clones the project.
    let preview = p
        .preview_geometry(revision, cmd.clone())
        .map_err(project_reason)?;
    if let Some(site) = p.site() {
        let path_change = matches!(
            cmd,
            GeometryCommand::CreateCurvePath(_)
                | GeometryCommand::ReplaceCurve { .. }
                | GeometryCommand::SetWidthProfile { .. }
                | GeometryCommand::MoveSharedNode { .. }
        );
        let region_change = matches!(
            cmd,
            GeometryCommand::CreateRegion(_) | GeometryCommand::ReplaceRegion { .. }
        );
        if path_change || region_change {
            let tin = site
                .terrain
                .build()
                .map_err(|e| visual::contour_edit::terrain_reason(e).to_owned())?;
            if path_change {
                let before = p.geometry_v2_view();
                let changed: std::collections::BTreeSet<_> = preview
                    .candidate
                    .paths
                    .values()
                    .filter(|a| before.and_then(|b| b.path(a.object_id)) != Some(*a))
                    .map(|a| a.object_id)
                    .collect();
                for face in &preview.candidate.network.faces {
                    if face.source_objects.iter().any(|id| changed.contains(id))
                        && face
                            .triangles
                            .iter()
                            .flatten()
                            .any(|&at| tin.sample(at).is_none())
                    {
                        return Err(
                            "Полоса после обрезки границей выходит за реальный рельеф".into()
                        );
                    }
                }
            }
            if region_change
                && let Some(region) = preview.candidate.region(preview.selected_id)
                && region
                    .triangles
                    .iter()
                    .flatten()
                    .any(|&at| tin.sample(at).is_none())
            {
                return Err("Область выходит за реальный рельеф".into());
            }
        }
    }
    let d = p.commit_geometry(revision, cmd).map_err(project_reason)?;
    s.confirm_reload = false;
    Ok(d.id)
}
pub(in crate::spaces) fn finish(s: &mut State, e: &mut Editor) -> Result<(), String> {
    if !can_finish(s) {
        return Err("Завершите сегмент или добавьте необходимые вершины".into());
    }
    let revision = s.author.revision.ok_or("Черновик не начат")?;
    let cmd = if s.tool == Tool::Path {
        GeometryCommand::CreateCurvePath(PathDraft {
            label: "Дорожка".into(),
            curve: s.author.curve.clone().ok_or("Нет оси")?,
            width: WidthProfile::constant(s.path_width),
            material: MaterialRef::LegacyUnknown,
            priority: 0,
        })
    } else if let Some((id, _)) = s.author.hole {
        let mut region = e
            .doc
            .model
            .geometry_v2_view()
            .and_then(|v| v.region(id))
            .ok_or("Область удалена")?
            .region
            .clone();
        region.holes.push(s.draft.clone());
        GeometryCommand::ReplaceRegion {
            object_id: id,
            region,
        }
    } else {
        let mask = s.tool == Tool::Mask;
        GeometryCommand::CreateRegion(RegionDraft {
            label: if mask {
                "Посадочная область"
            } else {
                "Эскиз покрытия"
            }
            .into(),
            note: s.note(&e.doc.model),
            tint: if mask { [80, 135, 86] } else { [165, 150, 115] },
            region: Region2 {
                outer: s.draft.clone(),
                holes: vec![],
            },
            material: MaterialRef::LegacyUnknown,
        })
    };
    let id = match commit(s, e, revision, cmd) {
        Ok(id) => id,
        Err(err) => {
            s.author.error = Some(err.clone());
            return Err(err);
        }
    };
    s.author.clear_draft();
    s.draft.clear();
    s.drawing = false;
    s.tool = Tool::Pick;
    s.choose(e.doc.active, selection_for_id(&e.doc.model, id));
    e.status = "Геометрия сохранена одной операцией · Ctrl+Z отменяет".into();
    Ok(())
}
pub(in crate::spaces) fn begin_drag(
    s: &mut State,
    e: &mut Editor,
    p: &DetailProjection,
    viewport: Rect,
    local: Vec2,
) -> bool {
    let Some((h, _)) = screen_grips(s, e, p, viewport)
        .into_iter()
        .filter_map(|(h, x)| {
            let d = x.distance(local);
            (d <= 9.).then_some((h, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return false;
    };
    let v = e.doc.model.geometry_v2_view().unwrap();
    let Some(id) = selected(v, s, e.doc.active) else {
        return false;
    };
    let Some(base) = handle_at(v, id, h) else {
        return false;
    };
    let Some(at) = p.ground(visual::detail_uv(viewport, local).unwrap_or_default()) else {
        return false;
    };
    if at.distance(base) > visual::ground_aperture(p, viewport, local) * 1.5 {
        return false;
    }
    s.author.selected = Some((id, h));
    s.author.drag = Some(Drag {
        id,
        handle: h,
        revision: e.doc.model.revision(),
        base,
        at: base,
        moved: false,
        ghost: Ghost::default(),
    });
    e.status = format!("{} · перетащите или задайте значение", handle_name(h));
    true
}
pub(in crate::spaces) fn motion(
    s: &mut State,
    e: &Editor,
    p: &DetailProjection,
    viewport: Rect,
    local: Vec2,
    delta: Option<Point2>,
) {
    let Some(mut d) = s.author.drag.take() else {
        return;
    };
    if matches!(d.handle, Handle::Mid(_) | Handle::RingMid(..)) {
        s.author.drag = Some(d);
        return;
    }
    if let Some(delta) = delta {
        let mut at = d.base.offset(delta.x, delta.y);
        let mut snap = None;
        let mut snap_label = None;
        if !matches!(
            d.handle,
            Handle::Width(_) | Handle::ArcBulge(_) | Handle::Tangent(..)
        ) && let Some((world, Some(label))) =
            snapped(s, &e.doc.model, p, viewport, local, Some(d.id))
        {
            at = world;
            snap = Some(world);
            snap_label = Some(label);
        }
        if at != d.at || !d.moved {
            d.at = at;
            d.moved = true;
            d.ghost = match e
                .doc
                .model
                .geometry_v2_view()
                .ok_or_else(|| "Нет Geometry 2.0".to_owned())
                .and_then(|v| move_command(v, d.id, d.handle, at).map(|cmd| command_ghost(v, &cmd)))
            {
                Ok(g) => g,
                Err(msg) => Ghost {
                    dots: vec![at],
                    error: Some(msg),
                    ..Default::default()
                },
            };
            d.ghost.snap = snap;
            d.ghost.snap_label = snap_label;
        }
    } else if d.moved {
        d.ghost.error = Some("Указатель вне рельефа или сцена изменилась".into())
    }
    s.author.drag = Some(d)
}
pub(in crate::spaces) fn release(s: &mut State, e: &mut Editor) -> Result<(), String> {
    let Some(d) = s.author.drag.take() else {
        return Ok(());
    };
    if !d.moved || d.at.distance(d.base) < TOLERANCE_M {
        return Ok(());
    }
    if let Some(err) = d.ghost.error {
        return Err(err);
    }
    let v = e.doc.model.geometry_v2_view().ok_or("Нет Geometry 2.0")?;
    let cmd = move_command(v, d.id, d.handle, d.at)?;
    commit(s, e, d.revision, cmd)?;
    e.status = "Геометрия изменена одной операцией".into();
    Ok(())
}
pub(in crate::spaces) fn text_initial(_s: &State, e: &Editor, f: Field) -> Option<String> {
    let v = e.doc.model.geometry_v2_view()?;
    match f {
        Field::Width(id, i, _) => Some(format!("{} м", v.path(id)?.width.knots.get(i)?.width_m)),
        Field::Coordinates(id, h, _) => {
            let at = handle_at(v, id, h)?;
            Some(format!("{:.3};{:.3}", at.x, at.y))
        }
        Field::Material(id, _) => {
            let material = v
                .path(id)
                .map(|p| &p.material)
                .or_else(|| v.region(id).map(|p| &p.material))?;
            Some(match material {
                MaterialRef::Conceptual { name } => name.clone(),
                _ => String::new(),
            })
        }
    }
}
fn parse_num(t: &str) -> Result<f64, String> {
    t.trim()
        .replace(',', ".")
        .parse::<f64>()
        .map_err(|_| "Введите число".into())
        .and_then(|x| {
            if x.is_finite() {
                Ok(x)
            } else {
                Err("Введите конечное число".into())
            }
        })
}
fn parse_width(t: &str) -> Result<f64, String> {
    let t = t.trim();
    for (suffix, k) in [("мм", 0.001), ("см", 0.01), ("м", 1.)] {
        if let Some(x) = t.strip_suffix(suffix) {
            return Ok(parse_num(x)? * k);
        }
    }
    parse_num(t)
}
pub(in crate::spaces) fn apply_text(
    s: &mut State,
    e: &mut Editor,
    f: Field,
    value: &str,
) -> Result<(), String> {
    let v = e.doc.model.geometry_v2_view().ok_or("Нет Geometry 2.0")?;
    let (revision, cmd) = match f {
        Field::Width(id, i, rev) => (
            rev,
            width_command(v.path(id).ok_or("Нет дорожки")?, i, parse_width(value)?)?,
        ),
        Field::Coordinates(id, h, rev) => {
            let relative = value.starts_with('@');
            let (x, y) = value
                .trim_start_matches('@')
                .split_once(';')
                .ok_or("Введите X;Y")?;
            let p = Point2::new(parse_num(x)?, parse_num(y)?);
            let at = if relative {
                handle_at(v, id, h).ok_or("Ручка исчезла")?.offset(p.x, p.y)
            } else {
                p
            };
            (rev, move_command(v, id, h, at)?)
        }
        Field::Material(id, rev) => {
            if value.trim().is_empty() {
                return Err("Введите название концептуального материала".into());
            }
            let priority = v.path(id).map_or(0, |p| p.priority);
            (
                rev,
                GeometryCommand::SetMaterialPriority {
                    object_id: id,
                    material: MaterialRef::Conceptual {
                        name: value.trim().into(),
                    },
                    priority,
                },
            )
        }
    };
    commit(s, e, revision, cmd)?;
    e.status = "Свойство сохранено одной операцией".into();
    Ok(())
}
pub(in crate::spaces) fn action(s: &mut State, e: &mut Editor, a: Action) -> Result<(), String> {
    if !enabled(s, e) {
        return Err("Geometry 2.0 доступна в общей сцене проекта новой версии".into());
    }
    if let Action::Mode(mode) = a {
        if !s.author.pending.is_empty() {
            return Err("Завершите текущий сегмент или удалите последнюю точку".into());
        }
        s.author.mode = mode;
        e.status = mode_label(mode).into();
        return Ok(());
    }
    if a == Action::Back {
        s.author.selected = None;
        return Ok(());
    }
    if a == Action::NextCandidate {
        let current = s.selected(e.doc.active).map(id);
        if s.author.pick_revision != Some(e.doc.model.revision())
            || s.author.pick_candidates.len() < 2
        {
            s.author.pick_candidates.clear();
            s.author.pick_revision = None;
            return Err("Выберите соединение заново".into());
        }
        let Some(i) = s
            .author
            .pick_candidates
            .iter()
            .position(|id| Some(*id) == current)
        else {
            s.author.pick_candidates.clear();
            s.author.pick_revision = None;
            return Err("Выберите соединение заново".into());
        };
        let id = s.author.pick_candidates[(i + 1) % s.author.pick_candidates.len()];
        if e.doc
            .model
            .geometry_v2_view()
            .is_none_or(|v| !v.owns_object(id))
        {
            return Err("Объект изменился. Выберите соединение заново".into());
        }
        s.choose(e.doc.active, selection_for_id(&e.doc.model, id));
        return Ok(());
    }
    let v = e.doc.model.geometry_v2_view().unwrap();
    let id = selected(v, s, e.doc.active).ok_or("Выберите дорожку или область")?;
    let rev = e.doc.model.revision();
    let h = s.author.selected.filter(|(i, _)| *i == id).map(|(_, h)| h);
    if s.author.active() {
        return Err("Сначала завершите или отмените форму".into());
    }
    match a {
        Action::Hole => {
            if v.region(id).is_none() {
                return Err("Выберите область".into());
            }
            s.author.hole = Some((id, rev));
            s.author.revision = Some(rev);
            s.tool = Tool::Area;
            s.draft.clear();
            e.status = "Отверстие · задайте вершины внутри области · Enter".into();
        }
        Action::Insert | Action::Delete => {
            let cmd = topology_edit(v, id, h.ok_or("Выберите ручку")?, a == Action::Insert)?;
            commit(s, e, rev, cmd)?;
            s.author.selected = None;
            e.status = "Контур изменён одной операцией".into();
        }
        Action::DeleteAuthor => {
            if e.doc.active != Space::Concept
                || s.tool != Tool::Pick
                || h.is_some()
                || s.selected(e.doc.active) != Some(Selection::Record(id))
            {
                return Err(
                    "Выберите отдельный авторский объект Концепции без активной ручки".into(),
                );
            }
            // Never route alias/axis/raw site IDs; B checks all protected refs.
            if !matches!(
                e.doc.model.record(id),
                Some(project::Artifact::ConceptPath { .. } | project::Artifact::Surface { .. })
            ) {
                return Err(
                    "Удаление доступно только отдельной дорожке или области Концепции".into(),
                );
            }
            commit(s, e, rev, GeometryCommand::DeleteAuthor { object_id: id })?;
            s.author.pick_candidates.clear();
            s.author.pick_revision = None;
            s.author.selected = None;
            s.choose(e.doc.active, None);
            s.clear_drag();
            e.status = "Объект удалён одной операцией · Ctrl+Z восстанавливает".into();
        }
        Action::AddWidth => {
            let path = v.path(id).ok_or("Нет дорожки")?;
            let mut width = path.width.clone();
            if width.knots.iter().any(|k| k.station == 0.5) {
                return Err("Среднее сечение уже есть".into());
            }
            let mid = width.width_at(0.5).map_err(reason)?;
            let i = width.knots.partition_point(|k| k.station < 0.5);
            width.knots.insert(
                i,
                g::WidthKnot {
                    station: 0.5,
                    width_m: mid,
                },
            );
            commit(
                s,
                e,
                rev,
                GeometryCommand::SetWidthProfile {
                    object_id: id,
                    width,
                },
            )?;
            e.status = "Среднее сечение добавлено · перетащите ручку ширины".into();
        }
        Action::Site | Action::Exclusion => {
            if v.region(id).is_none() {
                return Err("Выберите область".into());
            }
            let mut site_region = v.site_region;
            let mut exclusions = v.exclusions.clone();
            if a == Action::Site {
                site_region = if site_region == Some(id) {
                    None
                } else {
                    Some(id)
                };
                exclusions.retain(|i| *i != id);
            } else {
                if let Some(i) = exclusions.iter().position(|i| *i == id) {
                    exclusions.remove(i);
                } else {
                    exclusions.push(id);
                    if site_region == Some(id) {
                        site_region = None
                    }
                }
            }
            commit(
                s,
                e,
                rev,
                GeometryCommand::SetRegionClip {
                    site_region,
                    exclusions,
                },
            )?;
            e.status = "Граница и исключения обновлены".into();
        }
        Action::Width => {
            let i = if let Some(Handle::Width(i)) = h { i } else { 0 };
            let f = Field::Width(id, i, rev);
            s.open_geometry_text(e, f);
        }
        Action::Coordinates => {
            let f = Field::Coordinates(id, h.ok_or("Выберите ручку")?, rev);
            s.open_geometry_text(e, f);
        }
        Action::Material => {
            s.open_geometry_text(e, Field::Material(id, rev));
        }
        Action::Priority(delta) => {
            let p = v.path(id).ok_or("Приоритет задаётся дорожке")?;
            let cmd = GeometryCommand::SetMaterialPriority {
                object_id: id,
                material: p.material.clone(),
                priority: p.priority.saturating_add(delta),
            };
            commit(s, e, rev, cmd)?;
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn xy(x: f64, y: f64) -> Point2 {
        Point2::new(500000. + x, 6000000. + y)
    }
    #[test]
    fn mixed_native_clicks_and_partial_controls() {
        let mut a = Author::default();
        a.path_click(xy(0., 0.)).unwrap();
        a.path_click(xy(4., 0.)).unwrap();
        a.mode = Mode::Arc;
        a.path_click(xy(5., 1.)).unwrap();
        assert_eq!(a.pending.len(), 1);
        a.path_click(xy(4., 2.)).unwrap();
        assert!(matches!(
            a.curve.as_ref().unwrap().segments[1],
            CurveSegment::Arc { .. }
        ));
        a.mode = Mode::Cubic;
        a.path_click(xy(3., 3.)).unwrap();
        a.path_click(xy(2., 4.)).unwrap();
        a.path_click(xy(0., 4.)).unwrap();
        assert!(matches!(
            a.curve.as_ref().unwrap().segments[2],
            CurveSegment::Cubic { .. }
        ));
        assert!(a.curve.as_ref().unwrap().validate().is_ok());
        a.backspace();
        assert_eq!(a.curve.as_ref().unwrap().segments.len(), 2);
    }
    #[test]
    fn invalid_arc_retains_draft_without_a_segment() {
        let mut a = Author {
            mode: Mode::Arc,
            ..Default::default()
        };
        a.path_click(xy(0., 0.)).unwrap();
        a.path_click(xy(1., 0.)).unwrap();
        assert!(a.path_click(xy(2., 0.)).is_err());
        assert!(a.curve.as_ref().unwrap().segments.is_empty());
        assert_eq!(a.pending.len(), 1);
    }
    #[test]
    fn curved_edge_snap_uses_canonical_chord_and_creates_shared_node() {
        let mut project = Project::new_v2(
            project::Crs::Local {
                name: "snap test".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let center = Point2::new(0., 0.);
        let begin = Point2::new(10., 0.);
        let end = Point2::new(0., 10.);
        let arc = CurveSegment::Arc {
            center,
            sweep_rad: std::f64::consts::FRAC_PI_2,
            end,
        };
        let curve = CurvePath {
            start: begin,
            segments: vec![arc],
            closed: false,
        };
        let analytic = curve.point_at(0, 0.317).unwrap();
        let flat = g::flatten(&curve, &policy()).unwrap();
        let point = flat
            .edges()
            .filter_map(|edge| chord_projection(analytic, edge.a, edge.b))
            .min_by(|a, b| a.distance(analytic).total_cmp(&b.distance(analytic)))
            .unwrap();
        assert!(point.distance(analytic) > 1e-8 && point.distance(analytic) <= 0.0005);
        let create = |curve| {
            GeometryCommand::CreateCurvePath(PathDraft {
                label: "Проверка".into(),
                curve,
                width: WidthProfile::constant(1.),
                material: MaterialRef::LegacyUnknown,
                priority: 0,
            })
        };
        project
            .commit_geometry(project.revision(), create(curve))
            .unwrap();
        let outside = Point2::new(analytic.x * 1.5, analytic.y * 1.5);
        project
            .commit_geometry(
                project.revision(),
                create(CurvePath {
                    start: outside,
                    segments: vec![CurveSegment::Line { end: point }],
                    closed: false,
                }),
            )
            .unwrap();
        let node = project
            .network_snapshot()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.xy.distance(point) < 1e-6 && n.incident.len() == 3);
        assert!(
            node.is_some(),
            "snapped authored endpoint must connect to both canonical arc edges"
        );
    }
    #[test]
    fn native_delete_author_is_atomic_and_restores_id_on_undo() {
        let mut project = Project::new_v2(
            project::Crs::Local {
                name: "delete test".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let road = project
            .commit_geometry(
                project.revision(),
                GeometryCommand::CreateCurvePath(PathDraft {
                    label: "Дорожка".into(),
                    curve: CurvePath {
                        start: Point2::new(0., 0.),
                        segments: vec![CurveSegment::Line {
                            end: Point2::new(10., 0.),
                        }],
                        closed: false,
                    },
                    width: WidthProfile::constant(2.),
                    material: MaterialRef::LegacyUnknown,
                    priority: 0,
                }),
            )
            .unwrap()
            .id;
        let region = project
            .commit_geometry(
                project.revision(),
                GeometryCommand::CreateRegion(RegionDraft {
                    label: "Граница".into(),
                    note: None,
                    tint: [110; 3],
                    region: Region2 {
                        outer: vec![
                            Point2::new(-2., -2.),
                            Point2::new(12., -2.),
                            Point2::new(12., 2.),
                            Point2::new(-2., 2.),
                        ],
                        holes: vec![],
                    },
                    material: MaterialRef::LegacyUnknown,
                }),
            )
            .unwrap()
            .id;
        project
            .commit_geometry(
                project.revision(),
                GeometryCommand::SetRegionClip {
                    site_region: Some(region),
                    exclusions: vec![],
                },
            )
            .unwrap();
        let mut e = Editor {
            doc: crate::spaces::document::Document {
                model: project,
                active: Space::Concept,
                drafts: Default::default(),
            },
            path: "unused.json".into(),
            status: String::new(),
            offset: 0,
            load_epoch: 0,
            native: false,
        };
        let mut s = State {
            scene_primary: true,
            ..Default::default()
        };
        s.choose(Space::Concept, Some(Selection::Record(region)));
        assert!(!can_delete_author(&s, &e));
        let before = e.doc.model.to_json().unwrap();
        assert!(action(&mut s, &mut e, Action::DeleteAuthor).is_err());
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        assert_eq!(s.selected(Space::Concept), Some(Selection::Record(region)));
        s.choose(Space::Concept, Some(Selection::Record(road)));
        assert!(can_delete_author(&s, &e));
        let rev = e.doc.model.revision();
        action(&mut s, &mut e, Action::DeleteAuthor).unwrap();
        assert_eq!(e.doc.model.revision(), rev + 1);
        assert!(s.selected(Space::Concept).is_none());
        assert!(e.doc.model.record(road).is_none());
        e.doc.model.undo().unwrap();
        assert!(e.doc.model.record(road).is_some());
        assert!(e.doc.model.geometry_v2_view().unwrap().path(road).is_some());
    }
    #[test]
    fn migrated_raw_site_boundary_keeps_geometry_selection() {
        let original = Project::from_json(include_str!(
            "../../../../tests/p0/P0-03-terrain-park.lndscp.json"
        ))
        .unwrap();
        let boundary = original.site().unwrap().boundary;
        assert!(original.record(boundary).is_none());
        let (project, _) = original.migrate_geometry_copy().unwrap();
        let selection = selection_for_id(&project, boundary);
        assert_eq!(selection, Some(Selection::Geometry(boundary)));
        assert_eq!(canonical(&project, selection), Some(boundary));
        let mut state = State {
            scene_primary: true,
            ..Default::default()
        };
        state.choose(Space::Concept, selection);
        assert_eq!(state.scene_choice_record(Space::Concept), Some(boundary));
        assert_eq!(state.scene_choice_record(Space::Vision), Some(boundary));
        assert_eq!(
            selected(project.geometry_v2_view().unwrap(), &state, Space::Concept),
            Some(boundary)
        );
        state.prune(&project);
        assert_eq!(state.selected(Space::Concept), selection);
    }
    #[test]
    fn hole_validation_and_width_semantics() {
        let r = Region2 {
            outer: vec![xy(0., 0.), xy(10., 0.), xy(10., 10.), xy(0., 10.)],
            holes: vec![vec![xy(2., 2.), xy(2., 4.), xy(4., 4.), xy(4., 2.)]],
        };
        assert!(region_ghost(&r).error.is_none());
        let mut bad = r;
        bad.holes[0][0] = xy(0., 1.);
        assert!(region_ghost(&bad).error.is_some());
        assert_eq!(parse_width("175 см").unwrap(), 1.75);
    }
}
