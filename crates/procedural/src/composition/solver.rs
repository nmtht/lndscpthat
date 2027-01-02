//! The same typed graph is run for guided recipes and edited graphs. Routing
//! works in continuous metres on a bounded discretization, then authors real
//! shared-junction curves and checks their exact P2 swept footprints.
use super::*;
use geometry::v2::{self as g, CurveSegment, GeometryPolicy, SegmentIntersection};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, VecDeque},
    sync::Arc,
};
use terrain::Tin;

const AREA_EPS: f64 = 0.00001;
const CLEAR_EPS: f64 = 0.001;
type CResult<T> = Result<T, CompositionError>;
fn invalid(s: &str) -> CompositionError {
    CompositionError::InvalidInput(s.into())
}
fn fail(s: impl Into<String>) -> CompositionError {
    CompositionError::Infeasible(s.into())
}
fn multi(r: Region2) -> MultiRegion2 {
    MultiRegion2 { regions: vec![r] }
}
fn lerp(a: Point2, b: Point2, t: f64) -> Point2 {
    a.offset((b.x - a.x) * t, (b.y - a.y) * t)
}
fn ring_edges(r: &[Point2]) -> impl Iterator<Item = (Point2, Point2)> + '_ {
    r.iter()
        .copied()
        .zip(r.iter().copied().cycle().skip(1))
        .take(r.len())
}
fn all_edges(r: &MultiRegion2) -> Vec<(Point2, Point2)> {
    r.regions
        .iter()
        .flat_map(|r| {
            std::iter::once(&r.outer)
                .chain(&r.holes)
                .flat_map(|r| ring_edges(r))
        })
        .collect()
}
fn bounds(r: &Region2) -> (Point2, Point2) {
    let mut lo = r.outer[0];
    let mut hi = lo;
    for p in &r.outer {
        lo.x = lo.x.min(p.x);
        lo.y = lo.y.min(p.y);
        hi.x = hi.x.max(p.x);
        hi.y = hi.y.max(p.y);
    }
    (lo, hi)
}
fn point_seg(p: Point2, a: Point2, b: Point2) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let d = dx.mul_add(dx, dy * dy);
    if d == 0. {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / d).clamp(0., 1.);
    p.distance(lerp(a, b, t))
}
fn bbox_near(a: Point2, b: Point2, c: Point2, d: Point2, r: f64) -> bool {
    a.x.min(b.x) - r <= c.x.max(d.x)
        && a.x.max(b.x) + r >= c.x.min(d.x)
        && a.y.min(b.y) - r <= c.y.max(d.y)
        && a.y.max(b.y) + r >= c.y.min(d.y)
}
fn seg_distance(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    if g::segment_intersection(a, b, c, d).is_some() {
        return 0.;
    }
    point_seg(a, c, d)
        .min(point_seg(b, c, d))
        .min(point_seg(c, a, b))
        .min(point_seg(d, a, b))
}
fn closer_than(a: Point2, b: Point2, segments: &[(Point2, Point2)], margin: f64) -> bool {
    segments
        .iter()
        .any(|&(c, d)| bbox_near(a, b, c, d, margin) && seg_distance(a, b, c, d) < margin)
}
// A local ray parity test avoids reconstructing a geo polygon for each grid
// node. The separate strict clearance predicate excludes all ring boundaries.
fn inside_ring(p: Point2, ring: &[Point2]) -> bool {
    let mut inside = false;
    for (a, b) in ring_edges(ring) {
        if (a.y > p.y) != (b.y > p.y) {
            let x = (a.x - p.x) + (b.x - a.x) * (p.y - a.y) / (b.y - a.y);
            if x > 0. {
                inside = !inside;
            }
        }
    }
    inside
}
fn inside(p: Point2, r: &MultiRegion2) -> bool {
    r.regions
        .iter()
        .any(|r| inside_ring(p, &r.outer) && !r.holes.iter().any(|h| inside_ring(p, h)))
}
fn mix64(mut n: u64) -> u64 {
    n = n.wrapping_add(0x9e3779b97f4a7c15);
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
    n ^ (n >> 31)
}
fn rand(seed: u64) -> f64 {
    (mix64(seed) >> 11) as f64 / (1u64 << 53) as f64
}
struct Budget<'a> {
    cancel: &'a CancelToken,
    remaining: usize,
    limits: EvaluationLimits,
}
impl Budget<'_> {
    fn tick(&mut self, n: usize) -> CResult<()> {
        if self.cancel.cancelled() {
            return Err(CompositionError::Cancelled);
        }
        self.remaining = self
            .remaining
            .checked_sub(n)
            .ok_or(CompositionError::Budget)?;
        Ok(())
    }
}
#[derive(Clone)]
struct Domain {
    allowed: MultiRegion2,
    edges: Vec<(Point2, Point2)>,
    outer_edges: Vec<(Point2, Point2)>,
    lo: Point2,
    hi: Point2,
}
impl Domain {
    fn make(i: &EvaluationInput, b: &mut Budget<'_>) -> CResult<Self> {
        // The resolved boundary may be an exact derived site/mask
        // intersection, so use the P2 topology tolerance (no authored input
        // can bypass the project-side native author validation).
        i.boundary.validate_topology()?;
        let (lo, hi) = bounds(&i.boundary);
        let boundary = multi(i.boundary.clone());
        let mut blocked = Vec::new();
        let mut exclusions = i.exclusions.iter().collect::<Vec<_>>();
        exclusions.sort_by_key(|v| v.owner);
        for e in exclusions {
            b.tick(1)?;
            e.region.validate()?;
            blocked.push(e.region.clone());
        }
        let blocked = g::union(&blocked)?;
        let allowed = g::difference(&boundary, &blocked)?;
        if allowed.regions.is_empty() || allowed.area_m2() < 1. {
            return Err(fail("Границы и исключения не оставляют рабочей области"));
        }
        let edges = all_edges(&allowed);
        Ok(Self {
            allowed,
            edges,
            outer_edges: ring_edges(&i.boundary.outer).collect(),
            lo,
            hi,
        })
    }
    fn point_ok(&self, p: Point2, margin: f64) -> bool {
        inside(p, &self.allowed)
            && !self
                .edges
                .iter()
                .any(|&(a, b)| bbox_near(p, p, a, b, margin) && point_seg(p, a, b) < margin)
    }
    fn segment_ok(&self, a: Point2, b: Point2, margin: f64) -> bool {
        inside(lerp(a, b, 0.5), &self.allowed) && !closer_than(a, b, &self.edges, margin)
    }
}
#[derive(Clone)]
struct Field {
    style: RecipeStyle,
    direction: f64,
    curvature: f64,
    attraction: f64,
    phase: f64,
    guides: Vec<(Point2, Point2)>,
    attractors: Vec<Point2>,
    repulsors: Vec<Point2>,
    center: Point2,
    /// Soft destination: explicit anchor, guide, or radial center.
    hub: Option<(u64, u64, Point2)>,
    site_edges: Vec<(Point2, Point2)>,
    lo: Point2,
    span: f64,
}
struct FieldControls {
    style: RecipeStyle,
    direction: f64,
    curvature: f64,
    attraction: f64,
}
impl Field {
    fn make(
        controls: FieldControls,
        seed: u64,
        domain: &Domain,
        guides: &[SourceGuide],
        anchors: &[Anchor],
        b: &mut Budget<'_>,
    ) -> CResult<Self> {
        let FieldControls {
            style,
            direction,
            curvature,
            attraction,
        } = controls;
        let mut chords = vec![];
        let mut guide_hub: Option<(u64, f64, Point2)> = None;
        let mut sorted = guides.iter().collect::<Vec<_>>();
        sorted.sort_by_key(|g| g.owner);
        for guide in sorted {
            b.tick(1)?;
            let flat = g::flatten(
                &guide.curve,
                &GeometryPolicy {
                    max_chord_error_m: 0.05,
                    max_length_error_m: 0.03,
                    ..GeometryPolicy::default()
                },
            )?;
            if let Some(mid) = flat
                .points
                .iter()
                .min_by(|a, b| (a.station - 0.5).abs().total_cmp(&(b.station - 0.5).abs()))
                && guide_hub.is_none_or(|(_, len, _)| flat.sampled_length_m > len)
            {
                guide_hub = Some((guide.owner.0, flat.sampled_length_m, mid.xy));
            }
            chords.extend(flat.edges().map(|e| (e.a, e.b)));
            if chords.len() > 4096 {
                return Err(CompositionError::Budget);
            }
        }
        let mut asort = anchors.iter().collect::<Vec<_>>();
        asort.sort_by_key(|a| a.id);
        let attractors = asort
            .iter()
            .filter(|a| a.role == AnchorRole::Attractor)
            .map(|a| a.at)
            .collect::<Vec<_>>();
        let repulsors = asort
            .iter()
            .filter(|a| a.role == AnchorRole::Repulsor)
            .map(|a| a.at)
            .collect::<Vec<_>>();
        let center = attractors
            .first()
            .copied()
            .unwrap_or(lerp(domain.lo, domain.hi, 0.5));
        let hub = if attraction > 0.15 || style == RecipeStyle::Radial {
            asort
                .iter()
                .find(|a| a.role == AnchorRole::Attractor)
                .map(|a| (1, a.id.0, a.at))
                .or_else(|| {
                    if style == RecipeStyle::Bioflow {
                        guide_hub.map(|(id, _, p)| (2, id, p))
                    } else {
                        None
                    }
                })
                .or_else(|| (style == RecipeStyle::Radial).then_some((3, 0, center)))
        } else {
            None
        };
        let phase = rand(seed) * std::f64::consts::TAU;
        let direction = direction + (rand(seed ^ 0xAC397B) - 0.5) * curvature * 0.9;
        Ok(Self {
            style,
            direction,
            curvature,
            attraction,
            phase,
            guides: chords,
            attractors,
            repulsors,
            center,
            hub,
            site_edges: domain.outer_edges.clone(),
            lo: domain.lo,
            span: (domain.hi.x - domain.lo.x).max(domain.hi.y - domain.lo.y),
        })
    }
    fn base_angle(&self, p: Point2) -> f64 {
        let x = (p.x - self.lo.x) / self.span;
        let y = (p.y - self.lo.y) / self.span;
        match self.style {
            RecipeStyle::Bioflow => {
                self.direction
                    + self.curvature
                        * (1.2 * (y * 6. + self.phase).sin() + 0.65 * (x * 5. - self.phase).sin())
            }
            RecipeStyle::GreenRooms => self.direction,
            RecipeStyle::Radial => (p.y - self.center.y).atan2(p.x - self.center.x),
        }
    }
    fn cost(&self, a: Point2, b: Point2, spacing: f64) -> f64 {
        let p = lerp(a, b, 0.5);
        let heading = (b.y - a.y).atan2(b.x - a.x);
        let base = self.base_angle(p);
        // Axial anisotropy. Green rooms prefer a pair of perpendicular
        // directions; radial paths prefer a spoke; Bioflow follows waves.
        let mismatch = match self.style {
            RecipeStyle::GreenRooms => ((heading - base) * 2.).sin().abs(),
            _ => (heading - base).sin().abs(),
        };
        let strength = match self.style {
            RecipeStyle::Bioflow => 1.4 * self.curvature,
            RecipeStyle::GreenRooms => 1.7,
            RecipeStyle::Radial => 1.3,
        };
        let x = (p.x - self.lo.x) / spacing;
        let y = (p.y - self.lo.y) / spacing;
        let organic = match self.style {
            RecipeStyle::Bioflow => {
                1. + self.curvature
                    * 0.38
                    * ((x * 0.95 + self.phase + 0.7 * (y * 0.8).sin()).cos() + 1.)
            }
            RecipeStyle::GreenRooms => {
                1. + 0.22
                    * ((x * self.direction.sin() - y * self.direction.cos() + self.phase)
                        .sin()
                        .abs())
            }
            RecipeStyle::Radial => {
                1. + 0.14 * ((p.distance(self.center) / spacing * 1.6 + self.phase).sin() + 1.)
            }
        };
        let guide = self
            .guides
            .iter()
            .map(|&(a, b)| point_seg(p, a, b))
            .fold(f64::INFINITY, f64::min);
        let attract = self
            .attractors
            .iter()
            .map(|a| p.distance(*a))
            .fold(f64::INFINITY, f64::min);
        let repel = self
            .repulsors
            .iter()
            .map(|a| p.distance(*a))
            .fold(f64::INFINITY, f64::min);
        let preferred = guide.min(attract);
        let influence = if preferred.is_finite() {
            1. - 0.55 * self.attraction * (-preferred / spacing).exp()
        } else {
            1.
        };
        let repulsion = 1. + 1.8 * self.attraction * (-repel / spacing).exp();
        let edge_distance = self
            .site_edges
            .iter()
            .map(|&(a, b)| point_seg(p, a, b))
            .fold(f64::INFINITY, f64::min);
        let edge_pref = 1.
            + (1.10 + 0.75 * self.curvature)
                * (1. - (edge_distance / (spacing * 1.1)).clamp(0., 1.)).powi(2);
        a.distance(b) * organic * (1. + strength * mismatch) * influence * repulsion * edge_pref
    }
}
struct TerrainCheck {
    tin: Tin,
    edges: Vec<(Point2, Point2)>,
}
impl TerrainCheck {
    fn new(source: &TerrainSource) -> CResult<Self> {
        let tin = source.build().map_err(|e| invalid(&format!("TIN: {e}")))?;
        let mut keys = BTreeSet::new();
        for t in &tin.triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                keys.insert((a.min(b), a.max(b)));
            }
        }
        let edges = keys
            .into_iter()
            .map(|(a, b)| (tin.samples[a].at, tin.samples[b].at))
            .collect();
        Ok(Self { tin, edges })
    }
    // Exact longitudinal grade of each linear flattened chord across the
    // actual piecewise-planar TIN faces, not terrain gradient or sample grid.
    fn grade(&self, a: Point2, b: Point2) -> Option<f64> {
        // The terrain must cover both exact native endpoints, not just
        // interior probes (e.g. a chord grazing the TIN edge).
        self.tin.sample(a)?;
        self.tin.sample(b)?;
        let len = a.distance(b);
        if len < 1e-9 {
            return Some(0.);
        }
        let mut stations = vec![0., 1.];
        for &(c, d) in &self.edges {
            if !bbox_near(a, b, c, d, 0.) {
                continue;
            }
            match g::segment_intersection(a, b, c, d) {
                Some(SegmentIntersection::Point { t, .. }) => stations.push(t.clamp(0., 1.)),
                Some(SegmentIntersection::Overlap { t0, t1, .. }) => {
                    stations.push(t0.clamp(0., 1.));
                    stations.push(t1.clamp(0., 1.));
                }
                None => {}
            }
        }
        stations.sort_by(|a, b| a.total_cmp(b));
        stations.dedup_by(|a, b| (*a - *b).abs() < 1e-8);
        let mut peak = 0.0f64;
        for pair in stations.windows(2) {
            let p = lerp(a, b, pair[0]);
            let q = lerp(a, b, pair[1]);
            // Sampling strictly within each interval avoids an ambiguous
            // face location at an exactly intersecting TIN edge.
            let u = lerp(p, q, 0.25);
            let v = lerp(p, q, 0.75);
            let z1 = self.tin.sample(u)?.elevation;
            let z2 = self.tin.sample(v)?.elevation;
            let ds = u.distance(v);
            if ds > 1e-8 {
                peak = peak.max((z1 - z2).abs() / ds * 100.);
            }
        }
        Some(peak)
    }
}

#[derive(Clone)]
struct PathDraft {
    branch: Vec<u64>,
    curve: CurvePath,
    width: WidthProfile,
    footprint: MultiRegion2,
    length: f64,
    grade: Option<f64>,
}
#[derive(Clone)]
struct Paths {
    items: Vec<PathDraft>,
    union: MultiRegion2,
    required: usize,
    reachable: usize,
    spacing_m: f64,
}
#[derive(Clone)]
struct ZoneDraft {
    branch: Vec<u64>,
    region: Region2,
    function: ZoneFunction,
}

#[derive(Clone, Copy)]
struct NetControls {
    width: f64,
    spacing: f64,
    clearance: f64,
    max_grade: Option<f64>,
}

struct Grid {
    points: Vec<Point2>,
    valid: Vec<bool>,
    nx: usize,
    ny: usize,
    step: f64,
    extra: Vec<Vec<usize>>,
}
impl Grid {
    fn make(
        domain: &Domain,
        controls: NetControls,
        terrain: Option<&TerrainCheck>,
        step_factor: f64,
        with_navmesh: bool,
        b: &mut Budget<'_>,
    ) -> CResult<Self> {
        let dx = domain.hi.x - domain.lo.x;
        let dy = domain.hi.y - domain.lo.y;
        // Width-aware grid: narrow traversable passages need more cells, not
        // an unbounded microscopic raster. Bound before allocating.
        let step = (controls.spacing / 7.)
            .min(controls.width * 0.65)
            .clamp(0.35, 3.0)
            * step_factor;
        let nx = (dx / step).ceil() as usize + 1;
        let ny = (dy / step).ceil() as usize + 1;
        let count = nx
            .checked_mul(ny)
            .filter(|c| *c <= b.limits.max_grid_cells)
            .ok_or(CompositionError::Budget)?;
        let margin = controls.width * 0.5 + controls.clearance + 0.010;
        let mut points = Vec::with_capacity(count);
        let mut valid = Vec::with_capacity(count);
        for y in 0..ny {
            for x in 0..nx {
                b.tick(scan_units(domain.edges.len()))?;
                let p = domain.lo.offset(x as f64 * step, y as f64 * step);
                let ok =
                    domain.point_ok(p, margin) && terrain.is_none_or(|t| t.tin.sample(p).is_some());
                points.push(p);
                valid.push(ok);
            }
        }
        let mut grid = Self {
            points,
            valid,
            nx,
            ny,
            step,
            extra: vec![vec![]; count],
        };
        if with_navmesh {
            grid.add_navmesh(domain, controls, terrain, b)?;
        }
        Ok(grid)
    }
    fn base_count(&self) -> usize {
        self.nx * self.ny
    }
    fn neighbors(&self, index: usize) -> Vec<usize> {
        let mut neighbors = self.extra[index].clone();
        if index < self.base_count() {
            let (x, y) = (index % self.nx, index / self.nx);
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let (Some(i), Some(j)) = (x.checked_add_signed(dx), y.checked_add_signed(dy))
                    else {
                        continue;
                    };
                    if i < self.nx && j < self.ny {
                        let n = j * self.nx + i;
                        if self.valid[n] {
                            neighbors.push(n);
                        }
                    }
                }
            }
        }
        neighbors.sort_unstable();
        neighbors.dedup();
        neighbors
    }
    fn add_edge(&mut self, a: usize, c: usize) {
        if a != c {
            self.extra[a].push(c);
            self.extra[c].push(a);
        }
    }
    fn add_point(&mut self, p: Point2, b: &mut Budget<'_>) -> CResult<usize> {
        b.tick(1)?;
        if self.points.len() >= b.limits.max_grid_cells {
            return Err(CompositionError::Budget);
        }
        let id = self.points.len();
        self.points.push(p);
        self.valid.push(true);
        self.extra.push(vec![]);
        Ok(id)
    }
    fn add_navmesh(
        &mut self,
        domain: &Domain,
        c: NetControls,
        terrain: Option<&TerrainCheck>,
        b: &mut Budget<'_>,
    ) -> CResult<()> {
        // Coarse regular samples can miss a legal winding neck. A second
        // planner uses actual portal connectivity of the conservatively
        // eroded continuous center region and adds those portals to the
        // same field graph. The erosion is ONLY a routing aid: every edge
        // and the resulting authoritative P2 footprint still receive the
        // original full-width clearance checks.
        use geo::{
            Buffer, Coord, LineString, MultiPolygon, Polygon,
            algorithm::buffer::{BufferStyle, LineJoin},
        };
        let origin = domain.lo;
        let line = |r: &[Point2]| {
            let mut v = r
                .iter()
                .map(|p| Coord {
                    x: p.x - origin.x,
                    y: p.y - origin.y,
                })
                .collect::<Vec<_>>();
            v.push(v[0]);
            LineString::new(v)
        };
        let source = MultiPolygon(
            domain
                .allowed
                .regions
                .iter()
                .map(|r| Polygon::new(line(&r.outer), r.holes.iter().map(|h| line(h)).collect()))
                .collect(),
        );
        let margin = c.width * 0.5 + c.clearance + 0.005;
        let erosion = margin + 0.003;
        // Round join chord sagitta <1mm even at the largest supported
        // clearance radius. Positive offset on holes preserves narrow
        // curved passages without approximating them by a square grid.
        let angle = (0.004 / erosion).sqrt().clamp(0.008, 0.05);
        let free =
            source.buffer_with_style(BufferStyle::new(-erosion).line_join(LineJoin::Round(angle)));
        let ring = |r: &LineString<f64>| {
            r.0.iter()
                .take(r.0.len().saturating_sub(1))
                .map(|p| origin.offset(p.x, p.y))
                .collect::<Vec<_>>()
        };
        let free = MultiRegion2 {
            regions: free
                .0
                .iter()
                .map(|p| Region2 {
                    outer: ring(p.exterior()),
                    holes: p.interiors().iter().map(ring).collect(),
                })
                .collect(),
        };
        b.tick(scan_units(count_vertices(&free)))?;
        if free.regions.is_empty() {
            return Err(fail(
                "При заданной ширине не осталось связного пространства для маршрута",
            ));
        }
        if count_vertices(&free) > b.limits.max_vertices {
            return Err(CompositionError::Budget);
        }
        let triangles = g::triangulate(&free)?;
        if triangles.len() > b.limits.max_grid_cells / 2 {
            return Err(CompositionError::Budget);
        }
        let point_ok =
            |p| domain.point_ok(p, margin) && terrain.is_none_or(|t| t.tin.sample(p).is_some());
        let key = |p: Point2| {
            (
                if p.x == 0. { 0 } else { p.x.to_bits() },
                if p.y == 0. { 0 } else { p.y.to_bits() },
            )
        };
        let mut portals = BTreeMap::<((u64, u64), (u64, u64)), (Point2, Vec<usize>)>::new();
        for t in triangles {
            b.tick(scan_units(domain.edges.len()))?;
            let p = t[0].offset(
                ((t[1].x - t[0].x) + (t[2].x - t[0].x)) / 3.,
                ((t[1].y - t[0].y) + (t[2].y - t[0].y)) / 3.,
            );
            if !point_ok(p) {
                continue;
            }
            let center = self.add_point(p, b)?;
            for (a, d) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (ka, kd) = (key(a), key(d));
                let pair = (ka.min(kd), ka.max(kd));
                portals
                    .entry(pair)
                    .or_insert_with(|| (lerp(a, d, 0.5), vec![]))
                    .1
                    .push(center);
            }
        }
        for (p, neighbors) in portals.into_values() {
            if neighbors.len() != 2 {
                continue;
            } // no false connection across a border
            b.tick(scan_units(domain.edges.len()))?;
            if !point_ok(p) {
                continue;
            }
            let n = self.add_point(p, b)?;
            for center in neighbors {
                self.add_edge(n, center);
            }
        }
        let base = self.base_count();
        // Join navmesh portals and centroids to nearby ordinary field
        // samples; actual edge legality is checked lazily by Routing.
        // This preserves the full original artistic field, while allowing
        // routes through legal channels smaller than the regular grid.
        for i in base..self.points.len() {
            b.tick(1)?;
            let p = self.points[i];
            let x = ((p.x - domain.lo.x) / self.step).round() as isize;
            let y = ((p.y - domain.lo.y) / self.step).round() as isize;
            for yy in y - 2..=y + 2 {
                for xx in x - 2..=x + 2 {
                    if xx < 0 || yy < 0 || xx as usize >= self.nx || yy as usize >= self.ny {
                        continue;
                    }
                    let n = yy as usize * self.nx + xx as usize;
                    if self.valid[n]
                        && p.distance(self.points[n]) <= self.step * 2.2
                        && p.distance(self.points[n]) >= 0.001
                    {
                        self.add_edge(i, n);
                    }
                }
            }
        }
        Ok(())
    }
    fn closest(
        &self,
        p: Point2,
        domain: &Domain,
        controls: NetControls,
        terrain: Option<&TerrainCheck>,
    ) -> Option<usize> {
        let margin = controls.width * 0.5 + controls.clearance + 0.005;
        self.points
            .iter()
            .enumerate()
            .filter(|(i, q)| self.valid[*i] && q.distance(p) <= self.step * 4.)
            .filter(|(_, q)| {
                domain.segment_ok(p, **q, margin) && grade_ok(p, **q, terrain, controls.max_grade)
            })
            .min_by(|a, b| {
                a.1.distance(p)
                    .total_cmp(&b.1.distance(p))
                    .then(a.0.cmp(&b.0))
            })
            .map(|(i, _)| i)
    }
}
fn grade_ok(a: Point2, b: Point2, t: Option<&TerrainCheck>, mx: Option<f64>) -> bool {
    t.is_none_or(|t| {
        if let Some(mx) = mx {
            t.grade(a, b).is_some_and(|v| v <= mx + 1e-6)
        } else {
            t.tin.sample(lerp(a, b, 0.5)).is_some()
        }
    })
}
#[derive(Clone, Copy, Debug)]
struct Q {
    cost: f64,
    node: usize,
}
impl PartialEq for Q {
    fn eq(&self, o: &Self) -> bool {
        self.cost.to_bits() == o.cost.to_bits() && self.node == o.node
    }
}
impl Eq for Q {}
impl PartialOrd for Q {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Q {
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost
            .total_cmp(&self.cost)
            .then_with(|| o.node.cmp(&self.node))
    }
}
fn edge_key(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}
fn diagonal_cross(a: usize, b: usize, nx: usize, existing: &BTreeSet<(usize, usize)>) -> bool {
    let (x, y) = (a % nx, a / nx);
    let (u, v) = (b % nx, b / nx);
    x != u && y != v && existing.contains(&edge_key(y * nx + u, v * nx + x))
}
struct Routing<'a> {
    grid: &'a Grid,
    domain: &'a Domain,
    field: &'a Field,
    controls: NetControls,
    terrain: Option<&'a TerrainCheck>,
    valid_edges: BTreeMap<(usize, usize), bool>,
}
impl Routing<'_> {
    fn connect(
        &mut self,
        start: usize,
        targets: &BTreeSet<usize>,
        existing: &BTreeSet<(usize, usize)>,
        near_gate_targets: &BTreeSet<usize>,
        b: &mut Budget<'_>,
    ) -> CResult<Vec<usize>> {
        if targets.contains(&start) {
            return Ok(vec![start]);
        }
        let mut distances = vec![f64::INFINITY; self.grid.points.len()];
        let mut prev = vec![usize::MAX; distances.len()];
        let mut heap = BinaryHeap::new();
        distances[start] = 0.;
        heap.push(Q {
            cost: 0.,
            node: start,
        });
        let margin = self.controls.width * 0.5 + self.controls.clearance + 0.005;
        while let Some(Q { cost, node }) = heap.pop() {
            b.tick(1)?;
            if cost > distances[node] {
                continue;
            }
            if targets.contains(&node) {
                let mut path = vec![node];
                let mut at = node;
                while at != start {
                    at = prev[at];
                    if at == usize::MAX {
                        return Err(fail("Разрыв маршрута"));
                    }
                    path.push(at);
                }
                path.reverse();
                return Ok(path);
            }
            let a = self.grid.points[node];
            for n in self.grid.neighbors(node) {
                b.tick(scan_units(
                    self.field.guides.len()
                        + self.field.attractors.len()
                        + self.field.repulsors.len()
                        + self.field.site_edges.len(),
                ))?;
                if node < self.grid.base_count()
                    && n < self.grid.base_count()
                    && diagonal_cross(node, n, self.grid.nx, existing)
                {
                    continue;
                }
                let p = self.grid.points[n];
                let key = edge_key(node, n);
                let ok = if let Some(ok) = self.valid_edges.get(&key) {
                    *ok
                } else {
                    let terrain_edges = if self.controls.max_grade.is_some() {
                        self.terrain.map_or(0, |t| t.edges.len())
                    } else {
                        0
                    };
                    b.tick(scan_units(self.domain.edges.len() + terrain_edges))?;
                    let ok = self.domain.segment_ok(a, p, margin)
                        && grade_ok(a, p, self.terrain, self.controls.max_grade);
                    self.valid_edges.insert(key, ok);
                    ok
                };
                if !ok {
                    continue;
                }
                // A junction right beside an already connected entrance
                // creates a tiny isolated-looking stub. Prefer a proper
                // intermediate trunk junction without excluding a gate
                // target that is the only feasible connection.
                let junction_penalty = if targets.len() > 1
                    && targets.contains(&n)
                    && near_gate_targets.contains(&n)
                {
                    self.controls.spacing * 0.85
                } else {
                    0.
                };
                let d = cost + self.field.cost(a, p, self.controls.spacing) + junction_penalty;
                if d < distances[n] {
                    distances[n] = d;
                    prev[n] = node;
                    heap.push(Q { cost: d, node: n });
                }
            }
        }
        Err(fail(
            "Обязательный вход не соединяется с сетью при заданной ширине и ограничениях",
        ))
    }
}

fn simplify(
    points: &[Point2],
    tolerance: f64,
    domain: &Domain,
    margin: f64,
    terrain: Option<&TerrainCheck>,
    max_grade: Option<f64>,
    budget: &mut Budget<'_>,
) -> CResult<Vec<Point2>> {
    if points.len() < 3 {
        return Ok(points.to_vec());
    }
    let mut output = vec![points[0]];
    let mut a = 0usize;
    // A later chord can be legal even if an earlier one is not. Do not
    // stop at the first portal/raster micro-zigzag. The bounded lookahead,
    // physical deviation and full envelope are all independent checks.
    while a + 1 < points.len() {
        budget.tick(1)?;
        let mut best = a + 1;
        for j in (a + 2..=points.len().min(a + 48) - 1).rev() {
            budget.tick(1)?;
            let p = points[a];
            let q = points[j];
            if p.distance(q) < 0.001
                || points[a + 1..j]
                    .iter()
                    .any(|r| point_seg(*r, p, q) > tolerance)
            {
                continue;
            }
            budget.tick(scan_units(
                domain.edges.len()
                    + if max_grade.is_some() {
                        terrain.map_or(0, |t| t.edges.len())
                    } else {
                        0
                    },
            ))?;
            if domain.segment_ok(p, q, margin) && grade_ok(p, q, terrain, max_grade) {
                best = j;
                break;
            }
        }
        output.push(points[best]);
        a = best;
    }
    Ok(output)
}
fn curve_from(points: &[Point2], round: f64, min_round_len: f64) -> CResult<CurvePath> {
    if points.len() < 2 {
        return Err(fail("Маршрут слишком короткий"));
    }
    let mut segments = Vec::new();
    let mut current = points[0];
    for i in 1..points.len() - 1 {
        let (a, p, q) = (points[i - 1], points[i], points[i + 1]);
        let (l1, l2) = (a.distance(p), p.distance(q));
        if l1 < 0.001 || l2 < 0.001 {
            continue;
        }
        let dot = ((p.x - a.x) * (q.x - p.x) + (p.y - a.y) * (q.y - p.y)) / (l1 * l2);
        if round < 0.001 || dot > 0.997 || l1.min(l2) < min_round_len {
            if current.distance(p) >= 0.001 {
                segments.push(CurveSegment::Line { end: p });
                current = p;
            }
            continue;
        }
        let r = round.min(l1 * 0.37).min(l2 * 0.37);
        if r < 0.005 {
            if current.distance(p) >= 0.001 {
                segments.push(CurveSegment::Line { end: p });
                current = p;
            }
            continue;
        }
        let u = lerp(p, a, r / l1);
        let v = lerp(p, q, r / l2);
        if current.distance(u) >= 0.001 {
            segments.push(CurveSegment::Line { end: u });
            current = u;
        }
        let c1 = lerp(current, p, 2. / 3.);
        let c2 = lerp(v, p, 2. / 3.);
        if current.distance(v) >= 0.001 {
            segments.push(CurveSegment::Cubic { c1, c2, end: v });
            current = v;
        }
    }
    let end = *points.last().unwrap();
    if current.distance(end) >= 0.001 {
        segments.push(CurveSegment::Line { end });
    }
    let curve = CurvePath {
        start: points[0],
        segments,
        closed: false,
    };
    curve.validate()?;
    Ok(curve)
}
/// Fit a G1-continuous chain of native cubic Beziers through the legal
/// simplified route vertices. Handles are bounded by adjacent chord length;
/// this is never a free unconstrained curve. A candidate is accepted only
/// after the same exact swept-width and TIN checks as every other path.
fn spline_curve(points: &[Point2], tension: f64) -> CResult<CurvePath> {
    if points.len() < 2 {
        return Err(fail("Маршрут слишком короткий для кривой"));
    }
    let mut tangent = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        let prev = if i == 0 { p } else { points[i - 1] };
        let next = if i + 1 == points.len() {
            p
        } else {
            points[i + 1]
        };
        let length = prev.distance(next);
        if length < 0.001 {
            return Err(fail("Слишком близкие станции кривой"));
        }
        tangent.push(Point2::new(
            (next.x - prev.x) / length,
            (next.y - prev.y) / length,
        ));
    }
    let mut segments = Vec::new();
    for i in 0..points.len() - 1 {
        let (a, c) = (points[i], points[i + 1]);
        let len = a.distance(c);
        if len < 0.001 {
            return Err(fail("Слишком короткая хорда кривой"));
        }
        // A G1 fit must advance along each own chord, not overshoot
        // backwards at a terminal/near-reversal (actual B48 witness).
        // A rejected spline still has the existing legal fillet/line
        // candidates, each with full swept-width validation.
        let dx = c.x - a.x;
        let dy = c.y - a.y;
        if tangent[i].x * dx + tangent[i].y * dy <= 0.
            || tangent[i + 1].x * dx + tangent[i + 1].y * dy <= 0.
        {
            return Err(fail("Плавная кривая развернулась против собственной хорды"));
        }
        let previous = if i == 0 {
            len
        } else {
            points[i - 1].distance(a)
        };
        let following = if i + 2 == points.len() {
            len
        } else {
            c.distance(points[i + 2])
        };
        let h1 = (len * 0.34).min(previous * 0.42) * tension;
        let h2 = (len * 0.34).min(following * 0.42) * tension;
        let c1 = a.offset(tangent[i].x * h1, tangent[i].y * h1);
        let c2 = c.offset(-tangent[i + 1].x * h2, -tangent[i + 1].y * h2);
        segments.push(CurveSegment::Cubic { c1, c2, end: c });
    }
    let curve = CurvePath {
        start: points[0],
        segments,
        closed: false,
    };
    curve.validate()?;
    Ok(curve)
}
fn check_path(
    curve: &CurvePath,
    width: &WidthProfile,
    domain: &Domain,
    clearance: f64,
    terrain: Option<&TerrainCheck>,
    max_grade: Option<f64>,
    b: &mut Budget<'_>,
) -> CResult<(MultiRegion2, f64, Option<f64>)> {
    b.tick(1)?;
    let p = g::path_footprint(curve, width, &GeometryPolicy::default())?;
    let delta = g::difference(&p.regions, &domain.allowed)?.area_m2();
    if delta > AREA_EPS {
        return Err(fail(format!(
            "Дорожка выходит из допустимой области на {delta:.6} м²"
        )));
    }
    let margin = (clearance - CLEAR_EPS).max(0.);
    if margin > 0. {
        for (a, c) in all_edges(&p.regions) {
            b.tick(scan_units(domain.edges.len()))?;
            if closer_than(a, c, &domain.edges, margin) {
                return Err(fail("Полная ширина дорожки нарушает защитный отступ"));
            }
        }
    }
    b.tick(1)?;
    let flat = g::flatten(curve, &GeometryPolicy::default())?;
    let mut grade = None;
    if let Some(t) = terrain {
        let mut peak = 0.0f64;
        for e in flat.edges() {
            b.tick(scan_units(t.edges.len()))?;
            peak = peak.max(
                t.grade(e.a, e.b)
                    .ok_or_else(|| fail("Маршрут за пределами TIN"))?,
            );
        }
        if max_grade.is_some_and(|m| peak > m + 1e-6) {
            return Err(fail(format!(
                "Продольный уклон {peak:.2}% превышает заданный предел"
            )));
        }
        grade = Some(peak);
    }
    Ok((p.regions, flat.sampled_length_m, grade))
}
fn connect_edges(points: &[usize], edges: &mut BTreeSet<(usize, usize)>) {
    for p in points.windows(2) {
        if p[0] != p[1] {
            edges.insert(edge_key(p[0], p[1]));
        }
    }
}
fn curve_end(p: &CurvePath) -> Point2 {
    p.segments.last().expect("validated curve").end()
}
fn reverse_curve(p: &CurvePath) -> CurvePath {
    let mut start = p.start;
    let mut segments = Vec::with_capacity(p.segments.len());
    for segment in &p.segments {
        let end = segment.end();
        segments.push(match segment {
            CurveSegment::Line { .. } => CurveSegment::Line { end: start },
            CurveSegment::Arc {
                center, sweep_rad, ..
            } => CurveSegment::Arc {
                center: *center,
                sweep_rad: -sweep_rad,
                end: start,
            },
            CurveSegment::Cubic { c1, c2, .. } => CurveSegment::Cubic {
                c1: *c2,
                c2: *c1,
                end: start,
            },
        });
        start = end;
    }
    segments.reverse();
    CurvePath {
        start,
        segments,
        closed: false,
    }
}
fn ray_from(p: &CurvePath, junction: Point2) -> Option<Point2> {
    let q = if p.start == junction {
        p.point_at(0, 0.1).ok()?
    } else if curve_end(p) == junction {
        p.point_at(p.segments.len() - 1, 0.9).ok()?
    } else {
        return None;
    };
    let len = q.distance(junction);
    (len > 1e-8).then(|| Point2::new((q.x - junction.x) / len, (q.y - junction.y) / len))
}
// Join the two most nearly opposite routes at a degree-three/four node
// as one native through-path. The shared vertex is retained as an exact
// authored segment endpoint; the remaining spur ends there. Compared to
// three independently capped paths this removes coincident triple-source
// intersection slivers and makes the route hierarchy visually legible.
fn merge_trunks(
    mut paths: Vec<PathDraft>,
    domain: &Domain,
    controls: NetControls,
    terrain: Option<&TerrainCheck>,
    b: &mut Budget<'_>,
) -> CResult<Vec<PathDraft>> {
    let bits = |p: Point2| {
        (
            if p.x == 0. { 0 } else { p.x.to_bits() },
            if p.y == 0. { 0 } else { p.y.to_bits() },
        )
    };
    loop {
        let mut ends = BTreeMap::<(u64, u64), (Point2, Vec<usize>)>::new();
        for (idx, p) in paths.iter().enumerate() {
            for at in [p.curve.start, curve_end(&p.curve)] {
                ends.entry(bits(at))
                    .or_insert_with(|| (at, vec![]))
                    .1
                    .push(idx);
            }
        }
        // At a four-way node one previous merge leaves a through-path
        // plus two capped paths. Count that exact internal authored vertex
        // too, then merge the remaining pair. Prefer stable branch lineage
        // rather than coordinate ordering when multiple junctions qualify.
        let mut eligible = ends
            .into_values()
            .filter(|(at, branches)| {
                if branches.len() < 2 {
                    return false;
                }
                let through = paths
                    .iter()
                    .enumerate()
                    .filter(|(k, p)| {
                        !branches.contains(k) && p.curve.segments.iter().any(|s| s.end() == *at)
                    })
                    .count();
                branches.len() + through > 2
            })
            .collect::<Vec<_>>();
        eligible.sort_by(|a, c| {
            let ka = a.1.iter().map(|&i| &paths[i].branch).min();
            let kc = c.1.iter().map(|&i| &paths[i].branch).min();
            ka.cmp(&kc)
        });
        let Some((junction, branches)) = eligible.into_iter().next() else {
            break;
        };
        let mut pairs = Vec::new();
        for (i, &a) in branches.iter().enumerate() {
            for &c in branches.iter().skip(i + 1) {
                let Some(u) = ray_from(&paths[a].curve, junction) else {
                    continue;
                };
                let Some(v) = ray_from(&paths[c].curve, junction) else {
                    continue;
                };
                let dot = u.x * v.x + u.y * v.y;
                pairs.push((dot, a, c));
            }
        }
        pairs.sort_by(|a, c| {
            a.0.total_cmp(&c.0)
                .then(paths[a.1].branch.cmp(&paths[c.1].branch))
                .then(paths[a.2].branch.cmp(&paths[c.2].branch))
        });
        let mut joined = None;
        let mut last = None;
        for (_, a, c) in pairs {
            b.tick(1)?;
            let p = &paths[a];
            let q = &paths[c];
            let mut first = if curve_end(&p.curve) == junction {
                p.curve.clone()
            } else {
                reverse_curve(&p.curve)
            };
            let second = if q.curve.start == junction {
                q.curve.clone()
            } else {
                reverse_curve(&q.curve)
            };
            if curve_end(&first) != second.start || first.start == curve_end(&second) {
                continue;
            }
            first.segments.extend(second.segments);
            let width = WidthProfile::constant(
                p.width
                    .knots
                    .iter()
                    .chain(&q.width.knots)
                    .map(|k| k.width_m)
                    .fold(0., f64::max),
            );
            let mut lineages = [p.branch.clone(), q.branch.clone()];
            lineages.sort();
            let mut branch = vec![4, lineages[0].len() as u64];
            branch.extend(&lineages[0]);
            branch.extend(&lineages[1]);
            if branch.len() > 64 {
                return Err(CompositionError::Budget);
            }
            match check_path(
                &first,
                &width,
                domain,
                controls.clearance,
                terrain,
                controls.max_grade,
                b,
            ) {
                Ok((footprint, length, grade)) => {
                    joined = Some((
                        a,
                        c,
                        PathDraft {
                            branch,
                            curve: first,
                            width,
                            footprint,
                            length,
                            grade,
                        },
                    ));
                    break;
                }
                Err(e @ (CompositionError::Budget | CompositionError::Cancelled)) => return Err(e),
                Err(e) => last = Some(e),
            }
        }
        let (a, c, merged) = joined.ok_or_else(|| {
            last.unwrap_or_else(|| fail("Не удалось построить общий ствол в узле"))
        })?;
        paths.remove(a.max(c));
        paths.remove(a.min(c));
        paths.push(merged);
    }
    paths.sort_by(|a, b| a.branch.cmp(&b.branch));
    Ok(paths)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TerminalLabel {
    Entrance(AnchorId),
    /// An optional internal destination; never a fabricated entrance.
    Hub {
        kind: u64,
        source: u64,
    },
}
fn network_attempt(
    domain: &Domain,
    field: &Field,
    anchors: &[Anchor],
    controls: NetControls,
    terrain: Option<&TerrainCheck>,
    resolution: (f64, bool, bool),
    b: &mut Budget<'_>,
) -> CResult<Vec<PathDraft>> {
    if controls.max_grade.is_some() && terrain.is_none() {
        return Err(invalid("Для ограничения уклона нужен реальный TIN"));
    }
    let mut entrances = anchors
        .iter()
        .filter(|a| a.role == AnchorRole::Entrance)
        .collect::<Vec<_>>();
    entrances.sort_by_key(|a| a.id);
    if entrances.len() < 2 {
        return Err(invalid("Отметьте не менее двух входов"));
    }
    let grid = Grid::make(domain, controls, terrain, resolution.0, resolution.1, b)?;
    let mut attach = BTreeMap::new();
    let margin = controls.width * 0.5 + controls.clearance;
    for a in &entrances {
        b.tick(scan_units(grid.points.len()))?;
        if !domain.point_ok(a.at, margin) {
            return Err(fail(format!(
                "Вход {} слишком близок к границе или исключению для заданной ширины",
                a.id.0
            )));
        }
        let at = grid
            .closest(a.at, domain, controls, terrain)
            .ok_or_else(|| fail(format!("У входа {} нет допустимого подключения", a.id.0)))?;
        attach.insert(a.id, at);
    }
    let mut routing = Routing {
        grid: &grid,
        domain,
        field,
        controls,
        terrain,
        valid_edges: BTreeMap::new(),
    };
    let mut tree = BTreeSet::new();
    let mut edges = BTreeSet::new();
    let start = attach[&entrances[0].id];
    // A soft source-linked internal destination creates a legible
    // circulation hierarchy. Select an actual nearby legal grid/portal
    // center, never move the source anchor itself. If this optional
    // destination is disconnected, keep the mandatory gate solve.
    let mut retained_hub = None;
    if resolution.2
        && let Some((kind, source, target)) = field.hub
    {
        let range = if kind == 3 {
            field.span * 0.35
        } else {
            controls.spacing * 1.05
        };
        let candidate = grid
            .points
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                grid.valid[*i]
                    && p.distance(target) <= range
                    && entrances
                        .iter()
                        .all(|a| p.distance(a.at) > controls.width * 1.6)
            })
            .min_by(|a, c| {
                a.1.distance(target)
                    .total_cmp(&c.1.distance(target))
                    .then(a.0.cmp(&c.0))
            })
            .map(|(i, _)| i);
        if let Some(hub) = candidate {
            tree.insert(hub);
            match routing.connect(start, &tree, &edges, &BTreeSet::new(), b) {
                Ok(p) => {
                    connect_edges(&p, &mut edges);
                    tree.extend(p);
                    retained_hub = Some((hub, TerminalLabel::Hub { kind, source }));
                }
                Err(e @ (CompositionError::Budget | CompositionError::Cancelled)) => {
                    return Err(e);
                }
                Err(_) => {
                    tree.clear();
                    tree.insert(start);
                }
            }
        }
    }
    if tree.is_empty() {
        tree.insert(start);
    }
    // Stop at the first real tree node. Existing grid edges are never
    // duplicated; a soft junction penalty favors interior connections.
    for a in entrances.iter().skip(1) {
        let near = tree
            .iter()
            .copied()
            .filter(|&n| {
                entrances
                    .iter()
                    .any(|gate| grid.points[n].distance(gate.at) < controls.width * 1.5)
            })
            .collect();
        let p = routing.connect(attach[&a.id], &tree, &edges, &near, b)?;
        connect_edges(&p, &mut edges);
        tree.extend(p);
    }
    // Explicit input entrances are leaves of the network, using exact
    // native coordinates. Grid endpoints are shared XY junctions.
    let mut points = grid.points.clone();
    let mut labels = BTreeMap::new();
    if let Some((node, label)) = retained_hub {
        labels.insert(node, label);
    }
    for a in &entrances {
        let at = attach[&a.id];
        if a.at.distance(points[at]) < 0.001 {
            points[at] = a.at;
            if labels.insert(at, TerminalLabel::Entrance(a.id)).is_some() {
                return Err(fail("Два входа попадают в одну точку"));
            }
        } else {
            let i = points.len();
            points.push(a.at);
            labels.insert(i, TerminalLabel::Entrance(a.id));
            edges.insert(edge_key(i, at));
        }
    }
    let mut adjacent = BTreeMap::<usize, Vec<usize>>::new();
    for &(a, c) in &edges {
        adjacent.entry(a).or_default().push(c);
        adjacent.entry(c).or_default().push(a);
    }
    for n in adjacent.values_mut() {
        n.sort_unstable();
    }
    // Remove only unlabeled dead ends; the explicitly feasible optional
    // destination is semantic route lineage, not a discarded raster point.
    loop {
        let leaves = adjacent
            .iter()
            .filter(|(n, v)| v.len() <= 1 && !labels.contains_key(n))
            .map(|(n, _)| *n)
            .collect::<Vec<_>>();
        if leaves.is_empty() {
            break;
        }
        for n in leaves {
            if let Some(v) = adjacent.remove(&n) {
                for a in v {
                    if let Some(list) = adjacent.get_mut(&a) {
                        list.retain(|i| *i != n);
                    }
                }
            }
        }
    }
    let root = *labels
        .iter()
        .find(|(_, v)| **v == TerminalLabel::Entrance(entrances[0].id))
        .map(|(k, _)| k)
        .ok_or_else(|| fail("Утерян вход"))?;
    // Orient tree away from a stable anchor; subtree entrance IDs are
    // semantic lineage of each maximal branch, independent of grid cells.
    let mut parent = BTreeMap::from([(root, root)]);
    let mut order = vec![];
    let mut queue = VecDeque::from([root]);
    while let Some(n) = queue.pop_front() {
        order.push(n);
        for &m in adjacent.get(&n).into_iter().flatten() {
            if let std::collections::btree_map::Entry::Vacant(entry) = parent.entry(m) {
                entry.insert(n);
                queue.push_back(m);
            }
        }
    }
    if labels.keys().any(|n| !parent.contains_key(n)) {
        return Err(fail("Входы не образуют связную сеть"));
    }
    let mut subtree = BTreeMap::<usize, BTreeSet<TerminalLabel>>::new();
    for &n in order.iter().rev() {
        let mut ids = BTreeSet::new();
        if let Some(a) = labels.get(&n) {
            ids.insert(*a);
        }
        for &m in adjacent.get(&n).into_iter().flatten() {
            if parent.get(&m) == Some(&n) && m != n {
                ids.extend(subtree[&m].iter().copied());
            }
        }
        subtree.insert(n, ids);
    }
    let mut results = Vec::new();
    for &n in &order {
        if n != root && adjacent[&n].len() == 2 && !labels.contains_key(&n) {
            continue;
        }
        for &first in &adjacent[&n] {
            if parent.get(&first) != Some(&n) || first == n {
                continue;
            }
            let mut chain = vec![n, first];
            let mut at = first;
            loop {
                if adjacent[&at].len() != 2 || labels.contains_key(&at) {
                    break;
                }
                let Some(&next) = adjacent[&at]
                    .iter()
                    .find(|&&m| parent.get(&m) == Some(&at) && m != at)
                else {
                    break;
                };
                chain.push(next);
                at = next;
            }
            let mut branch = vec![1, entrances[0].id.0];
            for label in &subtree[&first] {
                match *label {
                    TerminalLabel::Entrance(id) => branch.push(id.0),
                    TerminalLabel::Hub { kind, source } => branch.extend([0, kind, source]),
                }
            }
            // Do not return a path representing an empty unlabeled spur.
            if branch.len() < 3 {
                continue;
            }
            let raw = chain.iter().map(|&i| points[i]).collect::<Vec<_>>();
            let branch_width = if subtree[&first].len() > 1 {
                controls.width
            } else {
                (controls.width * 0.88).max(0.5)
            };
            let width = WidthProfile::constant(branch_width);
            let mut solved = None;
            let mut last = None;
            let tolerance = match field.style {
                RecipeStyle::Bioflow => grid.step * (1.02 + 0.40 * field.curvature),
                RecipeStyle::GreenRooms => (grid.step * 1.18).max(controls.spacing * 0.14),
                RecipeStyle::Radial => (grid.step * 1.30).max(controls.spacing * 0.17),
            };
            let rounding = match field.style {
                RecipeStyle::Bioflow => controls.spacing * (0.32 + field.curvature * 0.35),
                RecipeStyle::GreenRooms => controls.spacing * 0.13,
                RecipeStyle::Radial => controls.spacing * 0.33,
            };
            let use_spline = matches!(field.style, RecipeStyle::Bioflow | RecipeStyle::Radial)
                && field.curvature > 0.05;
            let mut fits = Vec::new();
            if use_spline {
                fits.push((tolerance, rounding, true, 0.));
            }
            // Sparse intentional corners are preferable to turning every
            // 0.5m raster or navigation portal into a tightly sampled cubic.
            fits.extend([
                (tolerance, rounding, false, controls.spacing * 0.22),
                (tolerance * 0.8, rounding, false, 0.),
                (tolerance * 0.55, rounding * 0.45, false, 0.),
                (0.05, 0., false, 0.),
            ]);
            let mut deferred = Vec::new();
            for (tol, round, spline, min_round) in fits {
                b.tick(1)?;
                let simplified = simplify(
                    &raw,
                    tol,
                    domain,
                    margin + 0.002,
                    terrain,
                    controls.max_grade,
                    b,
                )?;
                let fit = if spline {
                    spline_curve(&simplified, 0.55 + 0.40 * field.curvature)
                } else {
                    curve_from(&simplified, round, min_round)
                };
                let curve = match fit {
                    Ok(curve) => curve,
                    Err(e) => {
                        last = Some(e);
                        continue;
                    }
                };
                // Do not discard a feasible complex curve for a timing
                // quota. Try a simpler legal authored shape first; if no
                // simpler candidate works, the deferred result still uses
                // the full P2 precision and actual footprint validation.
                if let Ok(flat) = g::flatten(&curve, &GeometryPolicy::default())
                    && flat.points.len() > 1800
                {
                    deferred.push(curve);
                    continue;
                }
                match check_path(
                    &curve,
                    &width,
                    domain,
                    controls.clearance,
                    terrain,
                    controls.max_grade,
                    b,
                ) {
                    Ok((footprint, length, grade)) => {
                        solved = Some(PathDraft {
                            branch: branch.clone(),
                            curve,
                            width: width.clone(),
                            footprint,
                            length,
                            grade,
                        });
                        break;
                    }
                    Err(e @ (CompositionError::Cancelled | CompositionError::Budget)) => {
                        return Err(e);
                    }
                    Err(e) => last = Some(e),
                }
            }
            if solved.is_none() {
                for curve in deferred {
                    match check_path(
                        &curve,
                        &width,
                        domain,
                        controls.clearance,
                        terrain,
                        controls.max_grade,
                        b,
                    ) {
                        Ok((footprint, length, grade)) => {
                            solved = Some(PathDraft {
                                branch: branch.clone(),
                                curve,
                                width: width.clone(),
                                footprint,
                                length,
                                grade,
                            });
                            break;
                        }
                        Err(e @ (CompositionError::Cancelled | CompositionError::Budget)) => {
                            return Err(e);
                        }
                        Err(e) => last = Some(e),
                    }
                }
            }
            results.push(
                solved.ok_or_else(|| last.unwrap_or_else(|| fail("Не удалось оформить кривую")))?,
            );
            if results.len() > b.limits.max_outputs {
                return Err(CompositionError::Budget);
            }
        }
    }
    if results.is_empty() {
        return Err(fail("Не создана связная система дорожек"));
    }
    let results = merge_trunks(results, domain, controls, terrain, b)?;
    let mut unique = BTreeSet::new();
    if results.iter().any(|p| !unique.insert(p.branch.clone())) {
        return Err(fail("Неоднозначная топология ветвей"));
    }
    Ok(results)
}

fn network(
    domain: &Domain,
    field: &Field,
    anchors: &[Anchor],
    controls: NetControls,
    terrain: Option<&TerrainCheck>,
    b: &mut Budget<'_>,
) -> CResult<Vec<PathDraft>> {
    let mut last = None;
    for resolution in [
        (1.0, false, true),
        (0.75, false, true),
        (1.0, true, true),
        (1.0, true, false),
    ] {
        b.tick(1)?;
        match network_attempt(domain, field, anchors, controls, terrain, resolution, b) {
            Ok(paths) => return Ok(paths),
            Err(
                e @ (CompositionError::Cancelled
                | CompositionError::Budget
                | CompositionError::InvalidInput(_)
                | CompositionError::InvalidGraph(_)),
            ) => return Err(e),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| fail("Не найден связный маршрут")))
}

// Scan charges count fixed-size chunks of source primitives in addition
// to graph/grid operations. Prevent a massive guide/TIN from making an
// apparently small grid request effectively unbounded.
fn scan_units(n: usize) -> usize {
    n.div_ceil(64).max(1)
}
fn count_vertices(m: &MultiRegion2) -> usize {
    m.regions
        .iter()
        .map(|r| r.outer.len() + r.holes.iter().map(Vec::len).sum::<usize>())
        .sum()
}
fn prune_ring(mut ring: Vec<Point2>) -> Vec<Point2> {
    // Remove author-submillimetre adjacent edges only. This is checked
    // again against actual residual domain and area before acceptance.
    loop {
        let mut found = None;
        for i in 0..ring.len() {
            if ring[i].distance(ring[(i + 1) % ring.len()]) < 0.001 {
                found = Some((i + 1) % ring.len());
                break;
            }
        }
        if ring.len() <= 3 {
            break;
        }
        if let Some(j) = found {
            ring.remove(j);
        } else {
            break;
        }
    }
    ring
}
// A visible 8 cm conceptual setback defines separate editable green islands.
// It is real authored geometry, not a hidden epsilon used to waive invalidity.
// The area lost to this border is reported in unallocated_m2. Buffering is
// performed in a local coordinate frame; every output is revalidated through P2.
const ZONE_SETBACK_M: f64 = 0.08;
fn inset_region(region: &Region2, setback_m: f64) -> Vec<Region2> {
    use geo::{
        Buffer, Coord, LineString, Polygon,
        algorithm::buffer::{BufferStyle, LineJoin},
    };
    let origin = region.outer[0];
    let line = |r: &[Point2]| {
        let mut coords = r
            .iter()
            .map(|p| Coord {
                x: p.x - origin.x,
                y: p.y - origin.y,
            })
            .collect::<Vec<_>>();
        coords.push(coords[0]);
        LineString::new(coords)
    };
    let poly = Polygon::new(
        line(&region.outer),
        region.holes.iter().map(|h| line(h)).collect(),
    );
    let result = poly.buffer_with_style(BufferStyle::new(-setback_m).line_join(LineJoin::Bevel));
    let ring = |l: &LineString<f64>| {
        prune_ring(
            l.0.iter()
                .take(l.0.len().saturating_sub(1))
                .map(|c| origin.offset(c.x, c.y))
                .collect(),
        )
    };
    result
        .0
        .iter()
        .filter_map(|p| {
            let r = Region2 {
                outer: ring(p.exterior()),
                holes: p.interiors().iter().map(ring).collect(),
            };
            r.canonicalized().ok().filter(|r| r.validate().is_ok())
        })
        .collect()
}
fn inset_zone(region: &Region2) -> Vec<Region2> {
    inset_region(region, ZONE_SETBACK_M)
}
fn legacy_zone_ready(region: &Region2) -> bool {
    // Geometry 2.0 also emits the legacy outer-ring compatibility shape.
    // Honour its stricter near-contact tolerance at generation time.
    (geometry::Shape::Polygon {
        vertices: region.outer.clone(),
    })
    .validate()
    .is_ok()
}
// A concept island is newly authored polygon geometry, not a lossy
// simplification of someone's original boundary. After the explicit 8cm
// setback, remove near-collinear polygon detail at a 2cm design tolerance
// to avoid inheriting thousands of invisible sub-mm samples from P2 paths.
// The candidate must retain every hole and pass the original strict P2
// author/containment checks, otherwise keep the exact inset.
const ZONE_DESIGN_SIMPLIFY_M: f64 = 0.02;
fn compact_zone(region: &Region2) -> Option<Region2> {
    use geo::{Coord, LineString, Polygon, Simplify};
    let n = region.outer.len() + region.holes.iter().map(Vec::len).sum::<usize>();
    if n < 24 {
        return None;
    }
    let origin = region.outer[0];
    let line = |r: &[Point2]| {
        let mut coords = r
            .iter()
            .map(|p| Coord {
                x: p.x - origin.x,
                y: p.y - origin.y,
            })
            .collect::<Vec<_>>();
        coords.push(coords[0]);
        LineString::new(coords)
    };
    let poly = Polygon::new(
        line(&region.outer),
        region.holes.iter().map(|h| line(h)).collect(),
    )
    .simplify(ZONE_DESIGN_SIMPLIFY_M);
    if poly.interiors().len() != region.holes.len() {
        return None;
    }
    let ring = |r: &LineString<f64>| {
        prune_ring(
            r.0.iter()
                .take(r.0.len().saturating_sub(1))
                .map(|p| origin.offset(p.x, p.y))
                .collect(),
        )
    };
    let candidate = Region2 {
        outer: ring(poly.exterior()),
        holes: poly.interiors().iter().map(ring).collect(),
    };
    if candidate.outer.len() + candidate.holes.iter().map(Vec::len).sum::<usize>() >= n
        || candidate.holes.len() != region.holes.len()
        || candidate.validate().is_err()
        || !legacy_zone_ready(&candidate)
    {
        return None;
    }
    // Bound the meaningful designed area change; the true resulting
    // area, not a proxy, is accounted in metrics after application.
    let perimeter = std::iter::once(&region.outer)
        .chain(&region.holes)
        .flat_map(|r| ring_edges(r))
        .map(|(a, b)| a.distance(b))
        .sum::<f64>();
    if (candidate.area_m2() - region.area_m2()).abs() > perimeter * ZONE_DESIGN_SIMPLIFY_M {
        return None;
    }
    candidate.canonicalized().ok()
}
fn zone_valid(
    region: &Region2,
    domain: &Domain,
    paths: &Paths,
    mask: &MultiRegion2,
) -> CResult<bool> {
    let proposed = multi(region.clone());
    Ok(
        g::difference(&proposed, &domain.allowed)?.area_m2() <= AREA_EPS
            && g::intersection(&proposed, &paths.union)?.area_m2() <= AREA_EPS
            && g::difference(&proposed, mask)?.area_m2() <= AREA_EPS,
    )
}
fn authorable_zone(
    region: Region2,
    domain: &Domain,
    paths: &Paths,
    mask: &MultiRegion2,
    min_area: f64,
    b: &mut Budget<'_>,
) -> CResult<Region2> {
    let try_candidate = |candidate: &Region2| -> CResult<bool> {
        Ok(candidate.area_m2() >= min_area
            && legacy_zone_ready(candidate)
            && zone_valid(candidate, domain, paths, mask)?)
    };
    if let Some(compact) = compact_zone(&region)
        && try_candidate(&compact).is_ok_and(|ok| ok)
    {
        return Ok(compact);
    }
    if try_candidate(&region)? {
        return Ok(region);
    }
    // A real B45 region was valid in P2 but had a 0.25mm hairpin gap
    // in the outer projection. Do not weaken Shape validation: repair
    // only this newly generated island with an extra small inward design
    // trim, preserving one component, every hole, and actual subset.
    let original = multi(region.clone());
    let perimeter = std::iter::once(&region.outer)
        .chain(&region.holes)
        .flat_map(|r| ring_edges(r))
        .map(|(a, c)| a.distance(c))
        .sum::<f64>();
    for extra in [0.002, 0.005, 0.01] {
        b.tick(1)?;
        let mut repaired = inset_region(&region, extra);
        if repaired.len() != 1 {
            continue;
        }
        let r = repaired.pop().expect("one component");
        if r.holes.len() != region.holes.len()
            || r.area_m2() < min_area
            || region.area_m2() - r.area_m2() > perimeter * extra * 2. + AREA_EPS
        {
            continue;
        }
        let mut fits = Vec::new();
        if let Some(c) = compact_zone(&r) {
            fits.push(c);
        }
        fits.push(r);
        for c in fits {
            b.tick(1)?;
            // This is a conservative *authoring* modification, not a
            // tolerance allowing raw source geometry to move.
            if g::difference(&multi(c.clone()), &original)
                .is_ok_and(|outside| outside.area_m2() <= AREA_EPS)
                && try_candidate(&c).is_ok_and(|ok| ok)
            {
                return Ok(c);
            }
        }
    }
    Err(fail(
        "Остров не проходит проверку собственного контура; уменьшите размер либо измените композицию",
    ))
}
fn zone_masks(
    domain: &Domain,
    field: &Field,
    spacing: f64,
    seed: u64,
    b: &mut Budget<'_>,
) -> CResult<Vec<(Vec<u64>, MultiRegion2)>> {
    let center = lerp(domain.lo, domain.hi, 0.5);
    let radius = domain.lo.distance(domain.hi) * 0.75 + spacing * 2.;
    let mut masks = Vec::new();
    let world = |u: f64, v: f64| {
        center.offset(
            field.direction.cos() * u - field.direction.sin() * v,
            field.direction.sin() * u + field.direction.cos() * v,
        )
    };
    match field.style {
        RecipeStyle::Radial => {
            let hub = field.center;
            let radius = radius * 2. + center.distance(hub);
            let sectors =
                ((domain.lo.distance(domain.hi) / spacing * 0.54).round() as usize).clamp(4, 12);
            let phase = field.direction + field.phase * 0.15;
            for j in 0..sectors {
                b.tick(1)?;
                let a = phase + j as f64 * std::f64::consts::TAU / sectors as f64;
                let c = phase + (j + 1) as f64 * std::f64::consts::TAU / sectors as f64;
                let r = Region2 {
                    outer: vec![
                        hub,
                        hub.offset(radius * a.cos(), radius * a.sin()),
                        hub.offset(radius * c.cos(), radius * c.sin()),
                    ],
                    holes: vec![],
                };
                r.validate()?;
                masks.push((vec![2, 3, j as u64], multi(r)));
            }
        }
        RecipeStyle::Bioflow => {
            // Interlaced but never overlapping curvilinear cells. All
            // bands use the SAME longitudinal stations. Adjacent band
            // boundaries are independently waved, so the widths are
            // genuinely variable (not a global translation of ribbons).
            let width = spacing * 1.35;
            let dx = domain.hi.x - domain.lo.x;
            let dy = domain.hi.y - domain.lo.y;
            let (sn, cs) = field.direction.sin_cos();
            // Work on actual rotated bounds (plus a design margin), not
            // a huge surrounding square of empty candidate masks.
            let u_radius = (dx * cs.abs() + dy * sn.abs()) * 0.5 + spacing;
            let v_radius = (dx * sn.abs() + dy * cs.abs()) * 0.5 + spacing;
            let bands = (2. * v_radius / width).ceil() as usize + 3;
            let n = (2. * u_radius / (spacing * 0.22)).ceil() as usize;
            if bands > 48 || n > 240 {
                return Err(CompositionError::Budget);
            }
            let n = n.max(16);
            let origin = -v_radius - width + field.phase / std::f64::consts::TAU * width * 0.5;
            let band_y = |j: usize, u: f64| {
                let t = u / spacing;
                let k = j as f64;
                let common = spacing
                    * field.curvature
                    * (0.55 * (t * 0.58 + field.phase).sin()
                        + 0.26 * (t * 0.29 - field.phase).sin());
                let variable = width
                    * field.curvature
                    * (0.17 * (t * 0.75 + k * 1.39 + field.phase).sin()
                        + 0.10 * (t * 0.33 - k * 0.81 - field.phase).sin());
                origin + k * width + common + variable
            };
            for j in 0..bands {
                // Seeded stagger and irregular long/short hierarchy. Every
                // island is a true closed polygon with tapered ends inside
                // a band; negative space remains honest unallocated area.
                let mut k = 0usize;
                let mut cell = 0usize;
                while k < n {
                    b.tick(1)?;
                    let token = mix64(seed ^ mix64(j as u64) ^ mix64(cell as u64));
                    let run = if cell == 0 {
                        5 + (token % 9) as usize
                    } else {
                        8 + (token % 15) as usize
                    };
                    let stop = (k + run).min(n);
                    if stop - k < 3 {
                        break;
                    }
                    let end_width = 0.19 + 0.23 * rand(token ^ 0xB467);
                    let bulk = 0.87 + 0.12 * rand(token ^ 0xD3A8);
                    let skew = (rand(token ^ 0x2F62) - 0.5) * 0.20;
                    let edge = |station: usize, upper: bool| {
                        let u = -u_radius + 2. * u_radius * station as f64 / n as f64;
                        let t = (station - k) as f64 / (stop - k) as f64;
                        let swell = (std::f64::consts::PI * t).sin().max(0.).powf(0.45);
                        let breadth = end_width + (bulk - end_width) * swell;
                        let middle =
                            0.5 + skew * (std::f64::consts::TAU * t).sin() * (1. - breadth);
                        let fraction = (middle
                            + if upper { breadth * 0.5 } else { -breadth * 0.5 })
                        .clamp(0.01, 0.99);
                        let low = band_y(j, u);
                        let high = band_y(j + 1, u);
                        world(u, low + (high - low) * fraction)
                    };
                    let mut outer = (k..=stop).map(|s| edge(s, false)).collect::<Vec<_>>();
                    outer.extend((k..=stop).rev().map(|s| edge(s, true)));
                    let region = Region2 {
                        outer,
                        holes: vec![],
                    };
                    region.validate()?;
                    // A mask cell key is a semantic band/station lineage.
                    // Use actual station interval, not its incidental
                    // sorted position. A seed that changes the cut retires
                    // that island, while matching intervals keep identity.
                    masks.push((vec![2, 1, j as u64, k as u64, stop as u64], multi(region)));
                    if masks.len() > 512 {
                        return Err(CompositionError::Budget);
                    }
                    k = stop;
                    cell += 1;
                }
            }
        }
        RecipeStyle::GreenRooms => {
            let width = spacing * 1.8;
            let bands = ((radius * 2. / width).ceil() as usize).clamp(1, 64);
            if bands > 40 {
                return Err(CompositionError::Budget);
            }
            let origin = -radius - width * 0.5 + field.phase / std::f64::consts::TAU * width;
            let actual = bands + 2;
            let room = spacing * 2.8;
            let count = ((radius * 2. / room).ceil() as usize) + 2;
            if count.checked_mul(actual).is_none_or(|n| n > 256) {
                return Err(CompositionError::Budget);
            }
            for j in 0..actual {
                let low = origin + j as f64 * width;
                let start = -radius - room + if j % 2 == 0 { 0. } else { room * 0.5 };
                for k in 0..count {
                    b.tick(1)?;
                    let left = start + k as f64 * room;
                    let right = left + room;
                    let r = Region2 {
                        outer: vec![
                            world(left, low),
                            world(right, low),
                            world(right, low + width),
                            world(left, low + width),
                        ],
                        holes: vec![],
                    };
                    r.validate()?;
                    masks.push((vec![2, 2, j as u64, k as u64], multi(r)));
                }
            }
        }
    }
    Ok(masks)
}
fn zones(
    domain: &Domain,
    paths: &Paths,
    field: &Field,
    min_area: f64,
    seed: u64,
    b: &mut Budget<'_>,
) -> CResult<Vec<ZoneDraft>> {
    if domain.allowed.area_m2() - paths.union.area_m2() < min_area {
        return Err(fail("Не осталось места для зон заданной площади"));
    }
    let mut items = Vec::new();
    let masks = zone_masks(domain, field, paths.spacing_m, seed, b)?;
    let path_edges = all_edges(&paths.union);
    // Numerical residual is tracked rather than assigning tiny or invalid
    // fragments fake ownership. A rejected piece is never silently filled.
    for (base, mask) in masks {
        b.tick(1)?;
        if mask.regions.iter().all(|r| {
            let (lo, hi) = bounds(r);
            hi.x < domain.lo.x || lo.x > domain.hi.x || hi.y < domain.lo.y || lo.y > domain.hi.y
        }) {
            continue;
        }
        // Keep original operands instead of re-overlaying the entire
        // derived residual network for every mask. Equivalent spatial
        // operation: (domain ∩ mask) minus the actual path union.
        let within = g::intersection(&domain.allowed, &mask)
            .map_err(|e| CompositionError::Geometry(format!("маска {base:?}: {e}")))?;
        let cut = g::difference(&within, &paths.union)
            .map_err(|e| CompositionError::Geometry(format!("дорожки-маска {base:?}: {e}")))?;
        let candidate_count = cut.regions.len();
        for (component, r) in cut.regions.into_iter().enumerate() {
            b.tick(1)?;
            if r.area_m2() < min_area {
                continue;
            }
            // Exact derived clip may contain submillimetre topology
            // vertices; the explicit design setback can remove these
            // before author validation, without dropping its whole island.
            let mut inset = inset_zone(&r);
            // Stable canonical component order, not geo container iteration.
            inset.sort_by(|a, b| {
                a.outer[0]
                    .x
                    .total_cmp(&b.outer[0].x)
                    .then(a.outer[0].y.total_cmp(&b.outer[0].y))
            });
            let inset_count = inset.len();
            for (inset_i, mut region) in inset.into_iter().enumerate() {
                b.tick(1)?;
                if region.area_m2() < min_area {
                    continue;
                }
                region = authorable_zone(region, domain, paths, &mask, min_area, b).map_err(
                    |e| match e {
                        CompositionError::Geometry(s) => {
                            CompositionError::Geometry(format!("зона {base:?}: {s}"))
                        }
                        CompositionError::Infeasible(s) => {
                            CompositionError::Infeasible(format!("зона {base:?}: {s}"))
                        }
                        _ => e,
                    },
                )?;
                // Native author ring, not analytical buffer or preview mesh.
                // Avoid tiny disconnected shards and classify the functional
                // sketch by actual area / recipe cadence.
                let (lo, hi) = bounds(&region);
                let perimeter = ring_edges(&region.outer)
                    .map(|(a, b)| a.distance(b))
                    .sum::<f64>();
                let width_proxy = 2. * region.area_m2() / perimeter.max(0.001);
                if (hi.x - lo.x).min(hi.y - lo.y) < 0.35
                    || (field.style == RecipeStyle::Bioflow && width_proxy < 1.0)
                {
                    continue;
                }
                let mut branch = base.clone();
                if candidate_count > 1 || inset_count > 1 {
                    // A clipped mask can split by unrelated geometry. Do not
                    // recycle fragment identity across a seed change.
                    branch.extend([u64::MAX, seed, component as u64, inset_i as u64]);
                }
                let rhythm = mix64(branch.iter().fold(seed, |s, k| mix64(s ^ k))) % 10;
                // Only label active/recreation sketches beside an
                // actual generated path. This is geometric adjacency,
                // not certified pedestrian or legal accessibility.
                let nearby = path_edges
                    .iter()
                    .copied()
                    .filter(|&(a, c)| bbox_near(lo, hi, a, c, 1.2))
                    .collect::<Vec<_>>();
                b.tick(scan_units(path_edges.len()))?;
                let accessible =
                    ring_edges(&region.outer).any(|(a, c)| closer_than(a, c, &nearby, 1.2));
                let near_attractor = field.attractors.iter().any(|&p| {
                    inside_ring(p, &region.outer)
                        || ring_edges(&region.outer)
                            .any(|(a, c)| point_seg(p, a, c) < paths.spacing_m * 0.65)
                });
                let function = if accessible
                    && width_proxy >= 1.5
                    && rhythm == 2
                    && region.area_m2() > min_area * 8.
                {
                    ZoneFunction::Activity
                } else if accessible
                    && width_proxy >= 1.5
                    && (rhythm < 3 || near_attractor)
                    && region.area_m2() > min_area * 2.
                {
                    ZoneFunction::Recreation
                } else {
                    ZoneFunction::Planting
                };
                items.push(ZoneDraft {
                    branch,
                    region,
                    function,
                });
                if items.len() + paths.items.len() > b.limits.max_outputs {
                    return Err(CompositionError::Budget);
                }
            }
        }
    }
    if items.is_empty() {
        return Err(fail(
            "Нет зон, удовлетворяющих минимальной площади и топологии",
        ));
    }
    Ok(items)
}
enum Value {
    Domain(Domain),
    Guides(Vec<SourceGuide>),
    Anchors(Vec<Anchor>),
    Field(Field),
    Network {
        paths: Vec<PathDraft>,
        required: usize,
        spacing: f64,
    },
    Paths(Paths),
    Zones(Vec<ZoneDraft>),
    Composition(EvaluationResult),
}
fn output_key(i: &EvaluationInput, node: GraphNodeId, branch: Vec<u64>) -> OutputKey {
    OutputKey {
        composition: i.composition,
        node,
        source: i.boundary_owner,
        branch,
    }
}
fn compose(
    i: &EvaluationInput,
    node: GraphNodeId,
    d: &Domain,
    p: &Paths,
    z: &[ZoneDraft],
    anchors: &[Anchor],
    b: &mut Budget<'_>,
) -> CResult<EvaluationResult> {
    let required = anchors
        .iter()
        .filter(|a| a.role == AnchorRole::Entrance)
        .count();
    if required != p.required || p.reachable != required || p.items.is_empty() || z.is_empty() {
        return Err(fail("Несогласованные источники выхода композиции"));
    }
    let mut sources = vec![i.boundary_owner];
    sources.extend(i.exclusions.iter().map(|e| e.owner));
    sources.extend(i.guides.iter().map(|e| e.owner));
    sources.sort_unstable();
    sources.dedup();
    let mut metrics = CompositionMetrics {
        required_entrances: required,
        reachable_entrances: p.reachable,
        path_area_m2: p.union.area_m2(),
        ..Default::default()
    };
    let material_edges = all_edges(&p.union);
    metrics.max_attractor_distance_m = anchors
        .iter()
        .filter(|a| a.role == AnchorRole::Attractor)
        .map(|a| {
            if p.union.contains(a.at) {
                0.
            } else {
                material_edges
                    .iter()
                    .map(|&(u, v)| point_seg(a.at, u, v))
                    .fold(f64::INFINITY, f64::min)
            }
        })
        .max_by(f64::total_cmp);
    let mut outputs = Vec::new();
    for path in &p.items {
        b.tick(1)?;
        metrics.path_length_m += path.length;
        if let Some(grade) = path.grade {
            metrics.grade_max = Some(metrics.grade_max.map_or(grade, |v| v.max(grade)));
        }
        outputs.push(ProposedOutput {
            key: output_key(i, node, path.branch.clone()),
            geometry: OutputGeometry::Path {
                curve: path.curve.clone(),
                width: path.width.clone(),
                footprint: path.footprint.clone(),
            },
            source_refs: sources.clone(),
        });
    }
    let mut occupied = MultiRegion2::default();
    for zone in z {
        b.tick(1)?;
        let m = multi(zone.region.clone());
        if g::difference(&m, &d.allowed)
            .map_err(|e| {
                CompositionError::Geometry(format!("зона {:?}, outside: {e}", zone.branch))
            })?
            .area_m2()
            > AREA_EPS
            || g::intersection(&m, &p.union)?.area_m2() > AREA_EPS
            || g::intersection(&m, &occupied)
                .map_err(|e| {
                    CompositionError::Geometry(format!("зона {:?}, слои: {e}", zone.branch))
                })?
                .area_m2()
                > AREA_EPS
        {
            return Err(fail(
                "Выходные зоны пересекаются с дорожками, исключениями или другими зонами",
            ));
        }
        occupied = g::union(&[occupied, m]).map_err(|e| {
            CompositionError::Geometry(format!("зона {:?}, объединение: {e}", zone.branch))
        })?;
        metrics.zone_area_m2 += zone.region.area_m2();
        outputs.push(ProposedOutput {
            key: output_key(i, node, zone.branch.clone()),
            geometry: OutputGeometry::Zone {
                region: zone.region.clone(),
                function: zone.function,
            },
            source_refs: sources.clone(),
        });
    }
    outputs.sort_by(|a, b| a.key.cmp(&b.key));
    if outputs.windows(2).any(|p| p[0].key == p[1].key) {
        return Err(fail("Повторный ключ выхода"));
    }
    let n = outputs
        .iter()
        .map(|o| match &o.geometry {
            OutputGeometry::Path { footprint, .. } => count_vertices(footprint),
            OutputGeometry::Zone { region, .. } => {
                region.outer.len() + region.holes.iter().map(Vec::len).sum::<usize>()
            }
        })
        .sum::<usize>();
    if outputs.len() > b.limits.max_outputs || n > b.limits.max_vertices {
        return Err(CompositionError::Budget);
    }
    metrics.unallocated_m2 =
        (d.allowed.area_m2() - metrics.path_area_m2 - metrics.zone_area_m2).max(0.);
    Ok(EvaluationResult {
        algorithm_version: ALGORITHM_VERSION,
        outputs,
        metrics,
        trace: vec![],
    })
}
fn evaluate_node(
    n: &GraphNode,
    inputs: &BTreeMap<PortId, Arc<Value>>,
    i: &EvaluationInput,
    terrain: Option<&TerrainCheck>,
    b: &mut Budget<'_>,
) -> CResult<Value> {
    let v = |key: PortId| {
        inputs
            .get(&key)
            .map(AsRef::as_ref)
            .ok_or_else(|| CompositionError::InvalidGraph("Отсутствующий порт".into()))
    };
    use Operator as O;
    use PortId as P;
    use Value as V;
    match &n.operator {
        O::Domain => Ok(V::Domain(Domain::make(i, b)?)),
        O::Guides => Ok(V::Guides(i.guides.clone())),
        O::Anchors => Ok(V::Anchors(i.anchors.clone())),
        O::Field {
            style,
            direction_rad,
            curvature,
            attraction,
        } => {
            let (V::Domain(d), V::Guides(g), V::Anchors(a)) =
                (v(P::Domain)?, v(P::Guides)?, v(P::Anchors)?)
            else {
                return Err(invalid("Тип поля"));
            };
            Ok(V::Field(Field::make(
                FieldControls {
                    style: *style,
                    direction: *direction_rad,
                    curvature: *curvature,
                    attraction: *attraction,
                },
                i.seed ^ n.id.0,
                d,
                g,
                a,
                b,
            )?))
        }
        O::Network {
            width_m,
            spacing_m,
            clearance_m,
            max_grade,
        } => {
            let (V::Domain(d), V::Anchors(a), V::Field(f)) =
                (v(P::Domain)?, v(P::Anchors)?, v(P::Field)?)
            else {
                return Err(invalid("Типы сети"));
            };
            let c = NetControls {
                width: *width_m,
                spacing: *spacing_m,
                clearance: *clearance_m,
                max_grade: *max_grade,
            };
            let paths = network(d, f, a, c, terrain, b)?;
            Ok(V::Network {
                paths,
                required: a.iter().filter(|a| a.role == AnchorRole::Entrance).count(),
                spacing: *spacing_m,
            })
        }
        O::Footprint => {
            let V::Network {
                paths,
                required,
                spacing,
            } = v(P::Network)?
            else {
                return Err(invalid("Тип контура сети"));
            };
            b.tick(1)?;
            let union = g::union(
                &paths
                    .iter()
                    .map(|p| p.footprint.clone())
                    .collect::<Vec<_>>(),
            )?;
            Ok(V::Paths(Paths {
                items: paths.clone(),
                union,
                required: *required,
                reachable: *required,
                spacing_m: *spacing,
            }))
        }
        O::ResidualZones { min_area_m2 } => {
            let (V::Domain(d), V::Paths(p), V::Field(f)) =
                (v(P::Domain)?, v(P::Paths)?, v(P::Field)?)
            else {
                return Err(invalid("Типы остаточных зон"));
            };
            Ok(V::Zones(zones(d, p, f, *min_area_m2, i.seed, b)?))
        }
        O::Compose => {
            let (V::Domain(d), V::Paths(p), V::Zones(z), V::Anchors(a)) =
                (v(P::Domain)?, v(P::Paths)?, v(P::Zones)?, v(P::Anchors)?)
            else {
                return Err(invalid("Типы композиции"));
            };
            Ok(V::Composition(compose(i, n.id, d, p, z, a, b)?))
        }
    }
}
pub(super) fn evaluate(
    i: &EvaluationInput,
    cancel: &CancelToken,
    limits: EvaluationLimits,
) -> CResult<EvaluationResult> {
    let mut b = Budget {
        cancel,
        remaining: limits.max_work,
        limits,
    };
    b.tick(1)?;
    if i.composition.0 == 0
        || i.boundary_owner.0 == 0
        || i.anchors.len() > 64
        || i.guides.len() > 32
        || i.exclusions.len() > 256
    {
        return Err(invalid("Отсутствующий ID или превышение числа источников"));
    }
    let mut anchor_ids = BTreeSet::new();
    for a in &i.anchors {
        if a.id.0 == 0
            || !anchor_ids.insert(a.id)
            || !a.at.finite()
            || a.at.x.abs() > g::MAX_ABS_COORD_M
            || a.at.y.abs() > g::MAX_ABS_COORD_M
        {
            return Err(invalid("Некорректный ID или координата точки"));
        }
    }
    let mut guide_ids = BTreeSet::new();
    for g in &i.guides {
        if g.owner.0 == 0 || !guide_ids.insert(g.owner) {
            return Err(invalid("Некорректная ссылка направляющей"));
        }
        g.curve.validate()?;
    }
    let mut exclusion_ids = BTreeSet::new();
    for e in &i.exclusions {
        if e.owner.0 == 0 || !exclusion_ids.insert(e.owner) {
            return Err(invalid("Некорректная ссылка исключения"));
        }
    }
    let source_vertices = i.boundary.outer.len()
        + i.boundary.holes.iter().map(Vec::len).sum::<usize>()
        + i.exclusions
            .iter()
            .map(|r| count_vertices(&r.region))
            .sum::<usize>()
        + i.guides
            .iter()
            .map(|g| g.curve.segments.len() * 3 + 1)
            .sum::<usize>()
        + i.terrain.as_ref().map_or(0, |t| {
            t.samples.len() + t.breaklines.iter().map(Vec::len).sum::<usize>()
        });
    if source_vertices > limits.max_vertices
        || i.terrain.as_ref().is_some_and(|t| t.samples.len() > 20_000)
    {
        return Err(CompositionError::Budget);
    }
    b.tick(scan_units(source_vertices))?;
    let order = i.graph.validate()?;
    let nodes = i
        .graph
        .nodes
        .iter()
        .map(|n| (n.id, n))
        .collect::<BTreeMap<_, _>>();
    let mut needed = BTreeSet::from([i.graph.output]);
    let mut todo = vec![i.graph.output];
    while let Some(id) = todo.pop() {
        for edge in i.graph.edges.iter().filter(|e| e.to == id) {
            if needed.insert(edge.from) {
                todo.push(edge.from);
            }
        }
    }
    let terrain = i.terrain.as_ref().map(TerrainCheck::new).transpose()?;
    let mut values = BTreeMap::new();
    let mut trace = vec![];
    for id in order.into_iter().filter(|id| needed.contains(id)) {
        b.tick(1)?;
        let inputs = i
            .graph
            .edges
            .iter()
            .filter(|e| e.to == id)
            .map(|e| (e.port, Arc::clone(&values[&e.from])))
            .collect();
        let out =
            evaluate_node(nodes[&id], &inputs, i, terrain.as_ref(), &mut b).map_err(
                |e| match e {
                    CompositionError::Geometry(s) => {
                        CompositionError::Geometry(format!("узел {}: {s}", id.0))
                    }
                    _ => e,
                },
            )?;
        values.insert(id, Arc::new(out));
        trace.push(id);
    }
    let result = values
        .remove(&i.graph.output)
        .ok_or_else(|| invalid("Выход композиции"))?;
    let Value::Composition(mut output) =
        Arc::try_unwrap(result).map_err(|_| invalid("Выход композиции занят"))?
    else {
        return Err(invalid("Некорректный выход композиции"));
    };
    output.trace = trace;
    b.tick(1)?;
    Ok(output)
}
