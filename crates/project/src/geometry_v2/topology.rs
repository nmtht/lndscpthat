//! Deterministic local planar network. IDs are matched by persistent source
//! relations, never by renderer coordinates or flattened chord indices.
use super::*;
use kernel::{MultiRegion2, SegmentIntersection};
const NODE_EPS: f64 = 1e-7;
const MAX_PAIRS: usize = 4_000_000;
const MAX_MARKS: usize = 200_000;
const MAX_FACES: usize = 20_000;
#[derive(Clone, Debug)]
struct Chord {
    src: SourceSegment,
    a: Point2,
    b: Point2,
    t0: f64,
    t1: f64,
    lo_x: f64,
    hi_x: f64,
    lo_y: f64,
    hi_y: f64,
}
#[derive(Clone, Debug)]
struct Mark {
    src: SourceSegment,
    t: f64,
    xy: Point2,
    relation: NodeRelation,
}
#[derive(Clone, Debug)]
struct Hit {
    ta: f64,
    tb: f64,
    xy: Point2,
}
#[derive(Clone, Debug, Default)]
struct Group {
    marks: Vec<Mark>,
    relations: Vec<NodeRelation>,
    xy: Point2,
    id: TopologyNodeId,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct EdgeKey {
    src: SourceSegment,
    a: TopologyNodeId,
    b: TopologyNodeId,
    ordinal: u32,
}
// A point interpolated on a chord can lie one or two floating-point ULPs
// outside it under exact predicates. Recover only authored endpoint contact
// within arithmetic roundoff, never a geometric snapping radius.
fn rounded_endpoint_hit(c: &Chord, d: &Chord) -> Option<SegmentIntersection> {
    if c.src == d.src {
        return None;
    }
    let contact = |p: Point2, a: Point2, b: Point2| {
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let t = ((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy);
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        let q = Point2::new(a.x + dx * t, a.y + dy * t);
        let scale = [
            p.x.abs(),
            p.y.abs(),
            a.x.abs(),
            a.y.abs(),
            b.x.abs(),
            b.y.abs(),
            1.0,
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        (p.distance(q) <= (32. * f64::EPSILON * scale).min(1e-8)).then_some(t)
    };
    for (p, t, author_t) in [(c.a, 0., c.t0), (c.b, 1., c.t1)] {
        if (author_t == 0. || author_t == 1.)
            && let Some(u) = contact(p, d.a, d.b)
        {
            return Some(SegmentIntersection::Point { point: p, t, u });
        }
    }
    for (p, u, author_t) in [(d.a, 0., d.t0), (d.b, 1., d.t1)] {
        if (author_t == 0. || author_t == 1.)
            && let Some(t) = contact(p, c.a, c.b)
        {
            return Some(SegmentIntersection::Point { point: p, t, u });
        }
    }
    None
}
fn ekey(e: &TopologyEdge) -> EdgeKey {
    EdgeKey {
        src: SourceSegment {
            object_id: e.source_object_id,
            segment_id: e.segment_id,
        },
        a: e.a,
        b: e.b,
        ordinal: e.ordinal,
    }
}
fn src_key(s: SourceSegment) -> (EntityId, CurveSegmentId) {
    (s.object_id, s.segment_id)
}
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-10
}
fn id_valid<I: Ord + Copy>(
    ids: impl Iterator<Item = I>,
    limit: u64,
    as_u64: impl Fn(I) -> u64,
) -> bool {
    let mut seen = BTreeSet::new();
    ids.into_iter()
        .all(|i| as_u64(i) > 0 && as_u64(i) < limit && seen.insert(i))
}

type NetworkParts = (
    Vec<TopologyNode>,
    Vec<TopologyEdge>,
    Vec<IdLineage<TopologyNodeId>>,
    Vec<IdLineage<TopologyEdgeId>>,
);
type PartitionParts = (
    Vec<MaterialFace>,
    f64,
    f64,
    f64,
    Vec<IdLineage<TopologyFaceId>>,
    f64,
    usize,
);
fn history_valid<I: Ord + Copy>(
    items: &[IdLineage<I>],
    limit: u64,
    num: impl Fn(I) -> u64,
) -> bool {
    items.len() <= MAX_MARKS
        && items.iter().map(|r| r.descendants.len()).sum::<usize>() <= MAX_MARKS
        && items.iter().all(|r| {
            num(r.previous) > 0
                && num(r.previous) < limit
                && r.descendants.windows(2).all(|x| x[0] < x[1])
                && r.descendants
                    .iter()
                    .all(|id| num(*id) > 0 && num(*id) < limit)
        })
}
fn budget(work: &mut usize) -> Result<(), ProjectError> {
    *work += 1;
    if *work > MAX_PAIRS {
        Err(err(
            "Топология превысила бюджет сравнений; разделите участок",
        ))
    } else {
        Ok(())
    }
}
fn remap_relation(
    r: &NodeRelation,
    remaps: &BTreeMap<CurveSegmentId, Vec<CurveSegmentId>>,
) -> Option<NodeRelation> {
    match r {
        NodeRelation::Endpoint { source, end } => {
            let mut source = *source;
            if let Some(parts) = remaps.get(&source.segment_id) {
                source.segment_id = if *end {
                    *parts.last()?
                } else {
                    *parts.first()?
                };
            }
            Some(NodeRelation::Endpoint { source, end: *end })
        }
        NodeRelation::Intersection { first, second, .. }
            if remaps.contains_key(&first.segment_id)
                || remaps.contains_key(&second.segment_id) =>
        {
            None
        }
        _ => Some(r.clone()),
    }
}
#[derive(Clone, Debug)]
struct OldCross {
    ordinal: u32,
    xy: Point2,
    ta: Option<f64>,
    tb: Option<f64>,
}
fn assign_cross_ordinals(
    hits: &[Hit],
    old: &[OldCross],
    work: &mut usize,
) -> Result<Vec<u32>, ProjectError> {
    if hits.len() == 1 && old.len() == 1 {
        return Ok(vec![old[0].ordinal]);
    }
    let mut ids = vec![None; hits.len()];
    let mut matched = vec![0usize; old.len()];
    let mut candidates = vec![Vec::<usize>::new(); hits.len()];
    // Multiple crossings never inherit an ordinal just because an earlier
    // intersection appeared or disappeared. Reuse an unambiguous parametric
    // witness within the documented flatten error; retire unmatched relations.
    for (i, h) in hits.iter().enumerate() {
        for (j, o) in old.iter().enumerate() {
            budget(work)?;
            if o.ta.is_some_and(|t| (t - h.ta).abs() <= 0.001)
                && o.tb.is_some_and(|t| (t - h.tb).abs() <= 0.001)
                && o.xy.distance(h.xy) <= 0.001
            {
                candidates[i].push(j);
                matched[j] += 1;
            }
        }
    }
    let mut next = old
        .iter()
        .map(|o| o.ordinal)
        .max()
        .map_or(Ok(0), |n| n.checked_add(1).ok_or(ProjectError::IdExhausted))?;
    for (i, c) in candidates.iter().enumerate() {
        if c.len() == 1 && matched[c[0]] == 1 {
            ids[i] = Some(old[c[0]].ordinal)
        } else {
            ids[i] = Some(next);
            next = next.checked_add(1).ok_or(ProjectError::IdExhausted)?;
        }
    }
    Ok(ids.into_iter().map(Option::unwrap).collect())
}
pub(super) fn derive(
    g: &mut GeometryV2,
    old: &PathNetwork,
    remaps: &[SegmentLineage],
) -> Result<PathNetwork, ProjectError> {
    if !id_valid(old.nodes.iter().map(|n| n.id), g.counters.next_node, |i| {
        i.0
    }) || !id_valid(old.edges.iter().map(|e| e.id), g.counters.next_edge, |i| {
        i.0
    }) || !id_valid(old.faces.iter().map(|f| f.id), g.counters.next_face, |i| {
        i.0
    }) {
        return Err(err("Неверные сохранённые ID топологии"));
    }
    if old.nodes.len() > MAX_MARKS
        || old.nodes.iter().map(|n| n.relations.len()).sum::<usize>() > MAX_MARKS
        || old
            .faces
            .iter()
            .map(|f| f.source_objects.len())
            .sum::<usize>()
            > MAX_MARKS
        || old.edges.len() > MAX_MARKS
        || old.faces.len() > MAX_FACES
        || !history_valid(&old.node_lineage, g.counters.next_node, |i| i.0)
        || !history_valid(&old.edge_lineage, g.counters.next_edge, |i| i.0)
        || !history_valid(&old.face_lineage, g.counters.next_face, |i| i.0)
    {
        return Err(err(
            "Некорректная или превышающая бюджет сохранённая история топологии",
        ));
    }
    let (mut nodes, edges, node_lineage, edge_lineage) = network(g, old, remaps)?;
    let mut node_index = BTreeMap::new();
    for (i, n) in nodes.iter_mut().enumerate() {
        n.incident.clear();
        node_index.insert(n.id, i);
    }
    for e in &edges {
        nodes[node_index[&e.a]].incident.push(e.id);
        if e.b != e.a {
            nodes[node_index[&e.b]].incident.push(e.id);
        }
    }
    for n in &mut nodes {
        n.incident.sort_unstable();
    }
    let (
        faces,
        area,
        authored,
        clipped,
        face_lineage,
        membership_residual_m2,
        membership_residual_events,
    ) = partition(g, old)?;
    Ok(PathNetwork {
        nodes,
        edges,
        faces,
        area_m2: area,
        authored_area_m2: authored,
        clipped_area_m2: clipped,
        membership_residual_m2,
        membership_residual_events,
        node_lineage,
        edge_lineage,
        face_lineage,
    })
}
fn network(
    g: &mut GeometryV2,
    old: &PathNetwork,
    remaps: &[SegmentLineage],
) -> Result<NetworkParts, ProjectError> {
    let remaps = remaps
        .iter()
        .map(|r| (r.previous, r.descendants.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut old_params: BTreeMap<(TopologyNodeId, SourceSegment), Vec<f64>> = BTreeMap::new();
    for e in &old.edges {
        let src = SourceSegment {
            object_id: e.source_object_id,
            segment_id: e.segment_id,
        };
        old_params.entry((e.a, src)).or_default().push(e.t0);
        old_params.entry((e.b, src)).or_default().push(e.t1);
    }
    for ts in old_params.values_mut() {
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| close(*a, *b));
    }
    let mut old_pairs: BTreeMap<(SourceSegment, SourceSegment), Vec<OldCross>> = BTreeMap::new();
    for n in &old.nodes {
        for r in &n.relations {
            if let NodeRelation::Intersection {
                first,
                second,
                ordinal,
            } = r
            {
                if remaps.contains_key(&first.segment_id) || remaps.contains_key(&second.segment_id)
                {
                    continue;
                }
                let pa = old_params.get(&(n.id, *first));
                let pb = old_params.get(&(n.id, *second));
                let (ta, tb) = if first == second {
                    (
                        pa.and_then(|v| v.first()).copied(),
                        pa.and_then(|v| v.get(1)).copied(),
                    )
                } else {
                    (
                        pa.and_then(|v| (v.len() == 1).then(|| v[0])),
                        pb.and_then(|v| (v.len() == 1).then(|| v[0])),
                    )
                };
                old_pairs
                    .entry((*first, *second))
                    .or_default()
                    .push(OldCross {
                        ordinal: *ordinal,
                        xy: n.xy,
                        ta,
                        tb,
                    });
            }
        }
    }
    let mut marks = Vec::new();
    let mut chords = Vec::new();
    for p in g.paths.values() {
        let flat = kernel::flatten(&p.curve, &GeometryV2::policy()).map_err(kerr)?;
        if chords
            .len()
            .saturating_add(flat.points.len().saturating_sub(1))
            > MAX_MARKS
            || marks
                .len()
                .saturating_add(p.curve.segments.len().saturating_mul(2))
                > MAX_MARKS
        {
            return Err(err(
                "Слишком много аппроксимированных частей или узлов сети",
            ));
        }
        let mut start = p.curve.start;
        for (i, s) in p.curve.segments.iter().enumerate() {
            let src = SourceSegment {
                object_id: p.object_id,
                segment_id: p.segment_ids[i],
            };
            let end = s.end();
            marks.push(Mark {
                src,
                t: 0.,
                xy: start,
                relation: NodeRelation::Endpoint {
                    source: src,
                    end: false,
                },
            });
            marks.push(Mark {
                src,
                t: 1.,
                xy: end,
                relation: NodeRelation::Endpoint {
                    source: src,
                    end: true,
                },
            });
            start = end;
        }
        for e in flat.edges() {
            let src = SourceSegment {
                object_id: p.object_id,
                segment_id: p.segment_ids[e.segment_index],
            };
            chords.push(Chord {
                src,
                a: e.a,
                b: e.b,
                t0: e.t0,
                t1: e.t1,
                lo_x: e.a.x.min(e.b.x),
                hi_x: e.a.x.max(e.b.x),
                lo_y: e.a.y.min(e.b.y),
                hi_y: e.a.y.max(e.b.y),
            });
        }
    }
    if chords.len() > MAX_MARKS {
        return Err(err("Слишком много аппроксимированных частей сети"));
    }
    // Sweep over x interval; local bounding tests exclude nonintersecting paths.
    let mut order = (0..chords.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        chords[a]
            .lo_x
            .total_cmp(&chords[b].lo_x)
            .then_with(|| chords[a].lo_y.total_cmp(&chords[b].lo_y))
            .then(a.cmp(&b))
    });
    let mut active: Vec<usize> = Vec::new();
    let mut hits: BTreeMap<(SourceSegment, SourceSegment), Vec<Hit>> = BTreeMap::new();
    let mut pairs = 0usize;
    let mut total_hits = 0usize;
    for i in order {
        let c = &chords[i];
        active.retain(|&j| chords[j].hi_x + NODE_EPS >= c.lo_x);
        for &j in &active {
            pairs += 1;
            if pairs > MAX_PAIRS {
                return Err(err("Сетка пересечений превышает бюджет; разделите участок"));
            }
            let d = &chords[j];
            if d.hi_y + NODE_EPS < c.lo_y || c.hi_y + NODE_EPS < d.lo_y {
                continue;
            }
            // Adjacent chords of the same author segment share a sample point,
            // not a real intersection. A nonadjacent self-crossing remains.
            let Some(hit) = kernel::segment_intersection(c.a, c.b, d.a, d.b)
                .or_else(|| rounded_endpoint_hit(c, d))
            else {
                continue;
            };
            match hit {
                SegmentIntersection::Overlap { start, end, .. } => {
                    if start.distance(end) > NODE_EPS {
                        return Err(err(format!(
                            "Неоднозначное совпадение осей: объекты №{} / №{}, сегменты {} / {}",
                            c.src.object_id,
                            d.src.object_id,
                            c.src.segment_id.0,
                            d.src.segment_id.0
                        )));
                    }
                }
                SegmentIntersection::Point { point, t, u } => {
                    let tc = (c.t0 + (c.t1 - c.t0) * t).clamp(0., 1.);
                    let td = (d.t0 + (d.t1 - d.t0) * u).clamp(0., 1.);
                    if c.src == d.src && close(tc, td) {
                        continue;
                    }
                    if c.src.object_id == d.src.object_id
                        && ((close(tc, 0.) || close(tc, 1.)) && (close(td, 0.) || close(td, 1.)))
                    {
                        continue;
                    }
                    let (key, ta, tb) =
                        if src_key(c.src) < src_key(d.src) || (c.src == d.src && tc <= td) {
                            ((c.src, d.src), tc, td)
                        } else {
                            ((d.src, c.src), td, tc)
                        };
                    total_hits += 1;
                    if marks.len().saturating_add(total_hits.saturating_mul(2)) > MAX_MARKS {
                        return Err(err("Слишком много пересечений сети"));
                    }
                    hits.entry(key).or_default().push(Hit { ta, tb, xy: point });
                }
            }
        }
        active.push(i);
    }
    for ((a, b), mut hh) in hits {
        hh.sort_by(|x, y| x.ta.total_cmp(&y.ta).then(x.tb.total_cmp(&y.tb)));
        hh.dedup_by(|x, y| {
            close(x.ta, y.ta) && close(x.tb, y.tb) && x.xy.distance(y.xy) <= NODE_EPS
        });
        let ordinals = assign_cross_ordinals(
            &hh,
            old_pairs.get(&(a, b)).map_or(&[], Vec::as_slice),
            &mut pairs,
        )?;
        for (h, ordinal) in hh.into_iter().zip(ordinals) {
            let rel = NodeRelation::Intersection {
                first: a,
                second: b,
                ordinal,
            };
            marks.push(Mark {
                src: a,
                t: h.ta,
                xy: h.xy,
                relation: rel.clone(),
            });
            marks.push(Mark {
                src: b,
                t: h.tb,
                xy: h.xy,
                relation: rel,
            });
        }
    }
    if marks.len() > MAX_MARKS {
        return Err(err("Слишком много узлов сети"));
    }
    marks.sort_by(|a, b| {
        a.src
            .cmp(&b.src)
            .then(a.t.total_cmp(&b.t))
            .then(a.relation.cmp(&b.relation))
    });
    // Numerical coordinate bucket used only to merge coincident marks from
    // exact geometric relations. Persisted IDs use relation keys below.
    let origin = marks.first().map_or(Point2::default(), |m| m.xy);
    let mut bins: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    let mut groups: Vec<Group> = Vec::new();
    for m in marks {
        let x = ((m.xy.x - origin.x) / NODE_EPS).floor();
        let y = ((m.xy.y - origin.y) / NODE_EPS).floor();
        if !x.is_finite() || !y.is_finite() || x.abs() > 1e16 || y.abs() > 1e16 {
            return Err(err("Неверная локальная точность узла"));
        }
        let k = (x as i64, y as i64);
        let mut found = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(v) = bins.get(&(k.0 + dx, k.1 + dy)) {
                    found.extend(
                        v.iter()
                            .copied()
                            .filter(|&i| groups[i].xy.distance(m.xy) <= NODE_EPS),
                    );
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        if found.len() > 1 {
            return Err(err(
                "Неоднозначные почти совпадающие узлы; уточните авторские точки",
            ));
        }
        if let Some(i) = found.first() {
            groups[*i].marks.push(m)
        } else {
            let xy = m.xy;
            groups.push(Group {
                marks: vec![m],
                xy,
                ..Default::default()
            });
            bins.entry(k).or_default().push(groups.len() - 1);
        }
    }
    for gr in &mut groups {
        gr.relations = gr.marks.iter().map(|m| m.relation.clone()).collect();
        gr.relations.sort();
        gr.relations.dedup();
    }
    groups.sort_by(|a, b| a.relations.cmp(&b.relations));
    let mut claimed = BTreeSet::new();
    let old_rels: Vec<_> = old
        .nodes
        .iter()
        .map(|n| {
            let mut rs = n
                .relations
                .iter()
                .filter_map(|r| remap_relation(r, &remaps))
                .collect::<Vec<_>>();
            rs.sort();
            rs.dedup();
            (n.id, rs)
        })
        .collect();
    let mut exact: BTreeMap<Vec<NodeRelation>, Vec<TopologyNodeId>> = BTreeMap::new();
    let mut relation_index: BTreeMap<NodeRelation, Vec<TopologyNodeId>> = BTreeMap::new();
    for (id, rs) in &old_rels {
        if !rs.is_empty() {
            exact.entry(rs.clone()).or_default().push(*id)
        }
        for r in rs {
            relation_index.entry(r.clone()).or_default().push(*id)
        }
    }
    for gr in &mut groups {
        if let Some(ids) = exact.get(&gr.relations) {
            if ids.len() != 1 || !claimed.insert(ids[0]) {
                return Err(err("Неоднозначный совпадающий ID узла"));
            }
            gr.id = ids[0];
        }
    }
    // Partial relations preserve only one-to-one correspondences; split/merge
    // generates fresh IDs plus explicit parent lineage rather than guessing.
    let mut candidates = Vec::with_capacity(groups.len());
    let mut used = BTreeMap::<TopologyNodeId, usize>::new();
    for gr in &groups {
        let mut ids = BTreeSet::new();
        if gr.id.0 == 0 {
            for r in &gr.relations {
                if let Some(v) = relation_index.get(r) {
                    for id in v {
                        budget(&mut pairs)?;
                        if !claimed.contains(id) {
                            ids.insert(*id);
                        }
                    }
                }
            }
        }
        for id in &ids {
            *used.entry(*id).or_default() += 1
        }
        candidates.push(ids)
    }
    for (gr, ids) in groups.iter_mut().zip(candidates) {
        if gr.id.0 != 0 {
            continue;
        }
        if ids.len() == 1 && used[ids.first().unwrap()] == 1 {
            gr.id = *ids.first().unwrap();
            claimed.insert(gr.id);
        } else {
            gr.id = g.counters.node()?
        }
    }
    let mut new_relations: BTreeMap<NodeRelation, Vec<TopologyNodeId>> = BTreeMap::new();
    for gr in &groups {
        for r in &gr.relations {
            new_relations.entry(r.clone()).or_default().push(gr.id);
        }
    }
    let mut node_lineage = old.node_lineage.clone();
    for (id, rs) in &old_rels {
        let mut descendants = BTreeSet::new();
        for r in rs {
            if let Some(v) = new_relations.get(r) {
                for id in v {
                    budget(&mut pairs)?;
                    descendants.insert(*id);
                }
            }
        }
        let descendants = descendants.into_iter().collect::<Vec<_>>();
        if descendants != vec![*id] {
            node_lineage.push(IdLineage {
                previous: *id,
                descendants,
            });
        }
    }
    let mut by_segment: BTreeMap<SourceSegment, Vec<(f64, TopologyNodeId, Point2)>> =
        BTreeMap::new();
    let mut nodes = Vec::new();
    for gr in groups {
        for m in gr.marks {
            by_segment
                .entry(m.src)
                .or_default()
                .push((m.t, gr.id, gr.xy));
        }
        nodes.push(TopologyNode {
            id: gr.id,
            xy: gr.xy,
            incident: vec![],
            relations: gr.relations,
        });
    }
    nodes.sort_by_key(|n| n.id);
    let old_edges = old
        .edges
        .iter()
        .filter(|e| !remaps.contains_key(&e.segment_id))
        .map(|e| (ekey(e), e.id))
        .collect::<BTreeMap<_, _>>();
    let mut edges = Vec::new();
    for (src, mut mm) in by_segment {
        mm.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        mm.dedup_by(|a, b| close(a.0, b.0) && a.1 == b.1);
        let mut repeats: BTreeMap<(TopologyNodeId, TopologyNodeId), u32> = BTreeMap::new();
        for v in mm.windows(2) {
            let (t0, a, _) = v[0];
            let (t1, b, _) = v[1];
            if close(t0, t1) {
                if a != b {
                    return Err(err("Два узла на одном параметре сегмента"));
                }
                continue;
            }
            let ordinal = *repeats.entry((a, b)).and_modify(|n| *n += 1).or_insert(0);
            let key = EdgeKey { src, a, b, ordinal };
            let id = if let Some(id) = old_edges.get(&key) {
                *id
            } else {
                g.counters.edge()?
            };
            edges.push(TopologyEdge {
                id,
                a,
                b,
                source_object_id: src.object_id,
                segment_id: src.segment_id,
                t0,
                t1,
                ordinal,
            });
        }
    }
    edges.sort_by_key(|e| e.id);
    let mut edge_lineage = old.edge_lineage.clone();
    let mut edge_index: BTreeMap<SourceSegment, Vec<&TopologyEdge>> = BTreeMap::new();
    for e in &edges {
        edge_index
            .entry(SourceSegment {
                object_id: e.source_object_id,
                segment_id: e.segment_id,
            })
            .or_default()
            .push(e);
    }
    for prev in &old.edges {
        let children = remaps.get(&prev.segment_id);
        let ids = children.cloned().unwrap_or_else(|| vec![prev.segment_id]);
        let mut descendants = BTreeSet::new();
        for segment_id in ids {
            if let Some(es) = edge_index.get(&SourceSegment {
                object_id: prev.source_object_id,
                segment_id,
            }) {
                for e in es {
                    budget(&mut pairs)?;
                    if children.is_some() || (e.t0 < prev.t1 - 1e-10 && e.t1 > prev.t0 + 1e-10) {
                        descendants.insert(e.id);
                    }
                }
            }
        }
        let descendants = descendants.into_iter().collect::<Vec<_>>();
        if descendants != vec![prev.id] {
            edge_lineage.push(IdLineage {
                previous: prev.id,
                descendants,
            });
        }
    }
    if !history_valid(&node_lineage, g.counters.next_node, |i| i.0)
        || !history_valid(&edge_lineage, g.counters.next_edge, |i| i.0)
    {
        return Err(err("История топологии превышает бюджет"));
    }
    Ok((nodes, edges, node_lineage, edge_lineage))
}

#[derive(Clone, Debug)]
struct Piece {
    owner: EntityId,
    source: Vec<EntityId>,
    material: MaterialRef,
    region: MultiRegion2,
}
fn multi(r: &Region2) -> MultiRegion2 {
    MultiRegion2 {
        regions: vec![r.clone()],
    }
}
fn area(r: &MultiRegion2) -> f64 {
    r.regions.iter().map(Region2::area_m2).sum()
}
fn empty(r: &MultiRegion2) -> bool {
    r.regions.is_empty()
}
fn bbox(r: &MultiRegion2) -> Option<(Point2, Point2)> {
    let mut a = Point2::new(f64::INFINITY, f64::INFINITY);
    let mut b = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in r.regions.iter().flat_map(|x| &x.outer) {
        a.x = a.x.min(p.x);
        a.y = a.y.min(p.y);
        b.x = b.x.max(p.x);
        b.y = b.y.max(p.y);
    }
    a.finite().then_some((a, b))
}
fn may_overlap(a: &MultiRegion2, b: &MultiRegion2) -> bool {
    let Some((a0, a1)) = bbox(a) else {
        return false;
    };
    let Some((b0, b1)) = bbox(b) else {
        return false;
    };
    a0.x <= b1.x && a1.x >= b0.x && a0.y <= b1.y && a1.y >= b0.y
}
// Audit only: measure sub-tolerance overlay slivers without turning them into
// author geometry. Use a common nearby origin, finite-area checks and the
// existing bounded pair budget. All actual geometry still uses kernel v2.
fn audit_geo(m: &MultiRegion2, origin: Point2) -> geo::MultiPolygon<f64> {
    use geo::{Coord, LineString, MultiPolygon, Polygon};
    MultiPolygon(
        m.regions
            .iter()
            .map(|r| {
                let ring = |ps: &[Point2]| {
                    LineString::new(
                        ps.iter()
                            .chain(ps.first())
                            .map(|p| Coord {
                                x: p.x - origin.x,
                                y: p.y - origin.y,
                            })
                            .collect(),
                    )
                };
                Polygon::new(ring(&r.outer), r.holes.iter().map(|h| ring(h)).collect())
            })
            .collect(),
    )
}
fn audit_overlay_area(
    a: &MultiRegion2,
    b: &MultiRegion2,
    subtract: bool,
) -> Result<f64, ProjectError> {
    use geo::{Area, BooleanOps};
    let origin = bbox(a).map_or(Point2::new(0., 0.), |(lo, _)| lo);
    let ga = audit_geo(a, origin);
    let gb = audit_geo(b, origin);
    let result = if subtract {
        ga.difference(&gb)
    } else {
        ga.intersection(&gb)
    };
    let result = result.unsigned_area();
    if !result.is_finite() {
        return Err(err("Неконечная площадь контрольного наложения"));
    }
    Ok(result)
}
// Independent f64 triangle clipping upper bound, not the integer polygon
// overlay used by the kernel. Each clip half-plane is expanded by a small
// local-coordinate floating-point allowance, so exact point/line contacts and
// roundoff-size derived membership intersections are distinguishable from a
// meaningful missing area. Author rings and material coverage remain unchanged.
const MAX_MEMBERSHIP_EVENT_M2: f64 = 1e-6;
const MAX_MEMBERSHIP_RESIDUAL_M2: f64 = 1e-4;
fn triangle_overlap_bound(a: [Point2; 3], b: [Point2; 3]) -> Option<f64> {
    let minmax = |t: [Point2; 3]| {
        t.iter().fold(
            (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            |(x, y, mx, my), p| (x.min(p.x), y.min(p.y), mx.max(p.x), my.max(p.y)),
        )
    };
    let (ax, ay, amx, amy) = minmax(a);
    let (bx, by, bmx, bmy) = minmax(b);
    if ax > bmx || bx > amx || ay > bmy || by > amy {
        return Some(0.);
    }
    let origin = a[0];
    let local = |p: Point2| Point2::new(p.x - origin.x, p.y - origin.y);
    let a = a.map(local);
    let b = b.map(local);
    let scale = a
        .iter()
        .chain(&b)
        .map(|p| p.x.abs().max(p.y.abs()))
        .fold(1., f64::max);
    let eps = 128. * f64::EPSILON * scale * scale;
    if !eps.is_finite() || eps > MAX_MEMBERSHIP_EVENT_M2 {
        return None;
    }
    let cross = |u: Point2, v: Point2, w: Point2| {
        (v.x - u.x).mul_add(w.y - u.y, -(v.y - u.y) * (w.x - u.x))
    };
    let mut poly = a.to_vec();
    let sign = cross(b[0], b[1], b[2]).signum();
    if sign == 0. {
        return None;
    }
    for j in 0..3 {
        if poly.is_empty() {
            return Some(eps);
        }
        let u = b[j];
        let v = b[(j + 1) % 3];
        let dist = |p| sign * cross(u, v, p) + eps;
        let mut clipped = Vec::new();
        let mut last = *poly.last()?;
        let mut d0 = dist(last);
        for &point in &poly {
            let d1 = dist(point);
            if (d0 >= 0.) != (d1 >= 0.) {
                let denom = d0 - d1;
                if !denom.is_finite() || denom == 0. {
                    return None;
                }
                let t = (d0 / denom).clamp(0., 1.);
                clipped.push(Point2::new(
                    (point.x - last.x).mul_add(t, last.x),
                    (point.y - last.y).mul_add(t, last.y),
                ));
            }
            if d1 >= 0. {
                clipped.push(point)
            }
            last = point;
            d0 = d1;
        }
        poly = clipped;
    }
    let value = if poly.len() < 3 {
        0.
    } else {
        (1..poly.len() - 1)
            .map(|j| cross(poly[0], poly[j], poly[j + 1]))
            .sum::<f64>()
            .abs()
            * 0.5
    };
    (value.is_finite()).then_some(value + eps)
}
fn overlay_sliver_bound(
    a: &MultiRegion2,
    b: &MultiRegion2,
    work: &mut usize,
) -> Result<Option<f64>, ProjectError> {
    let at = kernel::triangulate(a).map_err(kerr)?;
    let bt = kernel::triangulate(b).map_err(kerr)?;
    let mut sum = 0.;
    for &a in &at {
        for &b in &bt {
            budget(work)?;
            let Some(area) = triangle_overlap_bound(a, b) else {
                return Ok(None);
            };
            sum += area;
            if sum > MAX_MEMBERSHIP_EVENT_M2 {
                return Ok(None);
            }
        }
    }
    Ok(Some(sum))
}

#[cfg(test)]
#[test]
fn independent_triangle_sliver_bound_rejects_meaningful_membership_loss() {
    let p = Point2::new;
    let a = [p(0., 0.), p(10., 0.), p(0., 10.)];
    let b = [p(10., 0.), p(20., 0.), p(10., 10.)];
    let c = [p(1., 1.), p(2., 1.), p(1., 2.)];
    let tiny = triangle_overlap_bound(a, b).unwrap();
    assert!(tiny <= MAX_MEMBERSHIP_EVENT_M2);
    assert!(triangle_overlap_bound(a, c).unwrap() >= 0.5);
}

#[cfg(test)]
#[test]
fn actual_curved_triple_membership_contact_has_independent_tiny_bound() {
    #[derive(Deserialize)]
    struct Contact {
        prior: MultiRegion2,
        next: MultiRegion2,
        bound: f64,
    }
    let raw: Contact =
        serde_json::from_str(include_str!("fixtures/p3-derived-membership-contact.json")).unwrap();
    let mut work = 0;
    let bound = overlay_sliver_bound(&raw.prior, &raw.next, &mut work)
        .unwrap()
        .unwrap();
    assert!(bound > 0. && bound <= MAX_MEMBERSHIP_EVENT_M2);
    assert!((bound - raw.bound).abs() < 1e-10);
    assert!(kernel::intersection(&raw.prior, &raw.next).is_err());
    assert!(audit_overlay_area(&raw.prior, &raw.next, false).unwrap() < 1e-8);
}

fn partition(g: &mut GeometryV2, old: &PathNetwork) -> Result<PartitionParts, ProjectError> {
    let clip = g.site_region.map(|id| multi(&g.regions[&id].region));
    let excludes = g
        .exclusions
        .iter()
        .map(|id| multi(&g.regions[id].region))
        .collect::<Vec<_>>();
    let exclusion = if excludes.is_empty() {
        MultiRegion2::default()
    } else {
        kernel::union(&excludes).map_err(kerr)?
    };
    let mut ordered = g.paths.values().collect::<Vec<_>>();
    ordered.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then(a.object_id.cmp(&b.object_id))
    });
    let mut pieces: Vec<Piece> = Vec::new();
    let mut authored = 0.;
    let mut clipped = 0.;
    let mut footprints = Vec::new();
    let mut work = 0usize;
    let mut membership_residual_m2 = 0.;
    let mut membership_residual_events = 0;
    for p in ordered {
        let f = kernel::path_footprint(&p.curve, &p.width, &GeometryV2::policy())
            .map_err(|e| err(format!("Дорожка №{}: {e}", p.object_id)))?;
        authored += f.area_m2;
        let mut poly = f.regions;
        if let Some(c) = &clip {
            poly = kernel::intersection(&poly, c).map_err(kerr)?
        }
        if !empty(&exclusion) {
            poly = kernel::difference(&poly, &exclusion).map_err(kerr)?
        }
        if empty(&poly) {
            continue;
        }
        clipped += area(&poly);
        // New-only area = new original footprint minus union of preceding
        // original footprints. Do not subtract derived intersection pieces:
        // independently rounded overlay boundaries can move a shared corner
        // by a few nanometres and create a self-touching ring on re-overlay.
        let mut candidates = Vec::new();
        for previous in &footprints {
            budget(&mut work)?;
            if may_overlap(previous, &poly) {
                candidates.push(previous.clone());
            }
        }
        let remainder = match candidates.len() {
            0 => poly.clone(),
            1 => kernel::difference(&poly, &candidates[0])
                .map_err(|e| err(format!("Остаток дорожки №{}: {e}", p.object_id)))?,
            _ => {
                let occupied = kernel::union(&candidates).map_err(|e| {
                    err(format!(
                        "Объединение предыдущих дорожек для №{}: {e}",
                        p.object_id
                    ))
                })?;
                kernel::difference(&poly, &occupied)
                    .map_err(|e| err(format!("Остаток дорожки №{}: {e}", p.object_id)))?
            }
        };
        footprints.push(poly.clone());
        let mut next = Vec::new();
        for mut prior in pieces.drain(..) {
            work += 1;
            if work > MAX_PAIRS {
                return Err(err("Слишком много пересекающихся материальных областей"));
            }
            if !may_overlap(&prior.region, &poly) {
                next.push(prior);
                continue;
            }
            let intersection = match kernel::intersection(&prior.region, &poly) {
                Ok(value) => value,
                Err(
                    e @ kernel::V2Error::Precision(
                        "boolean result lost or exceeded topologically expected area",
                    ),
                ) if prior.source.len() > 1 => {
                    // A quantized pair-membership fragment can meet a third
                    // ribbon at zero-area or sub-tolerance sliver. Only an
                    // independent triangle bound may retain the prior face;
                    // never change its region or skip coverage/overlap audit.
                    let bound = overlay_sliver_bound(&prior.region, &poly, &mut work)?;
                    if let Some(bound) =
                        bound.filter(|v| membership_residual_m2 + v <= MAX_MEMBERSHIP_RESIDUAL_M2)
                    {
                        membership_residual_m2 += bound;
                        membership_residual_events += 1;
                        next.push(prior);
                        continue;
                    }
                    return Err(err(format!(
                        "Пересечение источников {:?} с №{}: {e}; независимая граница погрешности {bound:?}",
                        prior.source, p.object_id
                    )));
                }
                Err(e) => {
                    return Err(err(format!(
                        "Пересечение источников {:?} с №{}: {e}",
                        prior.source, p.object_id
                    )));
                }
            };
            if empty(&intersection) {
                next.push(prior);
                continue;
            }
            let prior_only = kernel::difference(&prior.region, &poly).map_err(|e| {
                err(format!(
                    "Вычитание новой дорожки №{} из источников {:?}: {e}",
                    p.object_id, prior.source
                ))
            })?;
            let mut membership = prior.source.clone();
            membership.push(p.object_id);
            membership[1..].sort_unstable();
            membership.dedup();
            if !empty(&prior_only) {
                let mut old_piece = prior.clone();
                old_piece.region = prior_only;
                next.push(old_piece)
            }
            prior.region = intersection;
            prior.source = membership;
            next.push(prior);
        }
        if !empty(&remainder) {
            next.push(Piece {
                owner: p.object_id,
                source: vec![p.object_id],
                material: p.material.clone(),
                region: remainder,
            });
        }
        pieces = next;
        if pieces.len() > MAX_FACES {
            return Err(err("Слишком много граней; уменьшите сложность сети"));
        }
    }
    // Equal membership/material pieces form one region group. Union removes
    // shared internal boundaries; disconnected components remain distinct.
    type Signature = (EntityId, Vec<EntityId>, MaterialRef);
    let mut groups: BTreeMap<Signature, Vec<MultiRegion2>> = BTreeMap::new();
    for p in pieces {
        groups
            .entry((p.owner, p.source, p.material))
            .or_default()
            .push(p.region);
    }
    let mut faces = Vec::new();
    let mut face_lineage = old.face_lineage.clone();
    let mut old_groups: BTreeMap<Vec<EntityId>, Vec<&MaterialFace>> = BTreeMap::new();
    for f in &old.faces {
        let mut membership = f.source_objects.clone();
        membership.sort_unstable();
        old_groups.entry(membership).or_default().push(f)
    }
    for ((owner, sources, material), rs) in groups {
        let merged = if rs.len() == 1 {
            rs.into_iter().next().unwrap()
        } else {
            kernel::union(&rs)
                .map_err(|e| err(format!("Объединение граней источников {sources:?}: {e}")))?
        };
        let mut membership = sources.clone();
        membership.sort_unstable();
        let prev = old_groups.get(&membership).map_or(&[][..], Vec::as_slice);
        let regions = merged.regions;
        let mut ids = vec![None; regions.len()];
        let mut claimed = BTreeSet::new();
        for (i, region) in regions.iter().enumerate() {
            for f in prev {
                budget(&mut work)?;
                if f.region == *region {
                    if ids[i].is_some() || !claimed.insert(f.id) {
                        return Err(err("Неоднозначная сохранённая грань"));
                    }
                    ids[i] = Some(f.id);
                }
            }
        }
        let mut cand = vec![Vec::<TopologyFaceId>::new(); regions.len()];
        let mut usage = BTreeMap::<TopologyFaceId, usize>::new();
        for (i, region) in regions.iter().enumerate() {
            if ids[i].is_some() {
                continue;
            }
            let a = multi(region);
            for f in prev {
                budget(&mut work)?;
                if claimed.contains(&f.id) {
                    continue;
                }
                let b = multi(&f.region);
                if may_overlap(&a, &b) && audit_overlay_area(&a, &b, false)? > 1e-8 {
                    cand[i].push(f.id);
                    *usage.entry(f.id).or_default() += 1;
                }
            }
        }
        for (i, region) in regions.into_iter().enumerate() {
            let id = if let Some(id) = ids[i] {
                id
            } else if cand[i].len() == 1 && usage[&cand[i][0]] == 1 {
                cand[i][0]
            } else if ids.len() == 1 && prev.len() == 1 {
                prev[0].id
            } else {
                g.counters.face()?
            };
            let area_m2 = region.area_m2();
            let triangles = kernel::triangulate(&multi(&region)).map_err(kerr)?;
            faces.push(MaterialFace {
                id,
                owner_object_id: owner,
                source_objects: sources.clone(),
                material: material.clone(),
                region,
                triangles,
                area_m2,
            });
        }
    }
    faces.sort_by_key(|f| f.id);
    // Independently check union coverage and pair overlaps: equal sums alone
    // could conceal a gap canceled by double counting elsewhere.
    let sum = faces.iter().map(|f| f.area_m2).sum::<f64>();
    let reference = if footprints.is_empty() {
        MultiRegion2::default()
    } else {
        kernel::union(&footprints).map_err(kerr)?
    };
    let reference_area = area(&reference);
    let tol = (reference_area * 1e-6).max(1e-4);
    let face_regions = faces.iter().map(|f| multi(&f.region)).collect::<Vec<_>>();
    use geo::{Area, BooleanOps};
    let origin = bbox(&reference).map_or(Point2::default(), |(lo, _)| lo);
    let ref_geo = audit_geo(&reference, origin);
    let face_geo = face_regions
        .iter()
        .flat_map(|f| audit_geo(f, origin).0)
        .collect::<Vec<_>>();
    let unioned = geo::algorithm::bool_ops::unary_union(&face_geo);
    let union_area = unioned.unsigned_area();
    if !union_area.is_finite()
        || (sum - reference_area).abs() > tol
        || (sum - union_area).abs() > tol
    {
        return Err(err(
            "Объединение материальных граней не совпадает с авторской площадью",
        ));
    }
    if !empty(&reference) && !face_geo.is_empty() {
        let missing = ref_geo.difference(&unioned).unsigned_area();
        let extra = unioned.difference(&ref_geo).unsigned_area();
        if !missing.is_finite() || !extra.is_finite() || missing > tol || extra > tol {
            return Err(err(
                "Материальная сеть оставляет непокрытую область или выходит за исходное объединение",
            ));
        }
    }
    for i in 0..face_regions.len() {
        for j in 0..i {
            budget(&mut work)?;
            if may_overlap(&face_regions[i], &face_regions[j])
                && audit_overlay_area(&face_regions[i], &face_regions[j], false)? > 1e-4
            {
                return Err(err("Материальные грани перекрываются"));
            }
        }
    }
    let current = faces.iter().map(|f| (f.id, f)).collect::<BTreeMap<_, _>>();
    let mut owner_index = BTreeMap::<EntityId, Vec<&MaterialFace>>::new();
    for f in &faces {
        for id in &f.source_objects {
            owner_index.entry(*id).or_default().push(f);
        }
    }
    for prev in &old.faces {
        if current
            .get(&prev.id)
            .is_some_and(|f| f.region == prev.region && f.source_objects == prev.source_objects)
        {
            continue;
        }
        let mut pool = BTreeMap::new();
        for id in &prev.source_objects {
            if let Some(fs) = owner_index.get(id) {
                for f in fs {
                    budget(&mut work)?;
                    pool.insert(f.id, *f);
                }
            }
        }
        let mut descendants = Vec::new();
        for f in pool.values() {
            budget(&mut work)?;
            if f.id == prev.id {
                descendants.push(f.id);
                continue;
            }
            let a = multi(&prev.region);
            let b = multi(&f.region);
            if may_overlap(&a, &b) && audit_overlay_area(&a, &b, false)? > 1e-8 {
                descendants.push(f.id);
            }
        }
        descendants.sort_unstable();
        descendants.dedup();
        if descendants != vec![prev.id] {
            face_lineage.push(IdLineage {
                previous: prev.id,
                descendants,
            });
        }
    }
    if faces.len() > MAX_FACES || !history_valid(&face_lineage, g.counters.next_face, |i| i.0) {
        return Err(err("История граней превышает бюджет"));
    }
    Ok((
        faces,
        sum,
        authored,
        clipped,
        face_lineage,
        membership_residual_m2,
        membership_residual_events,
    ))
}
