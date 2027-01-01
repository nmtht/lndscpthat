//! Guided recipes are a convenient, transactional front end to the existing
//! native design graph. There is no separate geometry engine or wire schema.
//! Every proposal previews exactly the terminal outputs it will apply.
use super::*;
use crate::design_graph::{DesignGraph, GraphDiff, GraphNodeKind, GraphPreview, NodeId};
use crate::design_patterns::{PathPattern, PatternOptions, ZonePattern};
use crate::organic_patterns::FlowOptions;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub enum GuidedKind {
    Zones {
        pattern: ZonePattern,
        options: PatternOptions,
    },
    Paths {
        pattern: PathPattern,
        options: PatternOptions,
        width_m: f64,
        safe_boundary: bool,
    },
    Flow {
        options: FlowOptions,
        guide: EntityId,
        obstacle: Option<EntityId>,
    },
}
impl GuidedKind {
    fn node_kind(&self) -> GraphNodeKind {
        match self {
            Self::Zones { pattern, options } => GraphNodeKind::ZonePattern {
                pattern: *pattern,
                options: options.clone(),
            },
            Self::Paths {
                pattern,
                options,
                width_m,
                safe_boundary,
            } => GraphNodeKind::PathPattern {
                pattern: *pattern,
                options: options.clone(),
                width_m: *width_m,
                safe_boundary: *safe_boundary,
            },
            Self::Flow { options, .. } => GraphNodeKind::FlowField {
                options: options.clone(),
            },
        }
    }
    fn same_family(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct GuidedRequest {
    /// Semantic Concept Surface record ID, not its geometry ID.
    pub boundary: EntityId,
    pub kind: GuidedKind,
    /// Existing compatible recipe root; for Flow this is the FlowField ID.
    /// A Flow terminal ID is also accepted and resolved to its root.
    pub existing: Option<NodeId>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GuidedPreview {
    pub request: GuidedRequest,
    /// Base project revision; the preview can only be applied to this revision.
    pub revision: u64,
    pub root: NodeId,
    /// The actual owning terminals; Flow paths first, then islands/zones.
    pub outputs: Vec<NodeId>,
    /// Combined display of actual terminal proposals, with the base revision
    /// and the sum of their added/updated/removed/retained/protected counts.
    pub aggregate: GraphPreview,
    /// Individual terminal proposals at successive staged revisions. These
    /// must not be applied independently to the caller's project.
    pub terminals: Vec<GraphPreview>,
    /// True when applying also creates or updates the editable graph recipe.
    pub graph_changed: bool,
}

/// Independent exact recipe topology. No reused upstream node is ever edited
/// by the guided tool: a linked advanced graph must be edited in graph mode.
struct Recipe {
    request: GuidedRequest,
    root: NodeId,
    boundary: NodeId,
    guide: Option<NodeId>,
    obstacle: Option<NodeId>,
    outputs: Vec<NodeId>,
}
fn consumers(graph: &DesignGraph, source: NodeId) -> Vec<(NodeId, usize)> {
    graph
        .nodes
        .iter()
        .flat_map(|n| {
            n.inputs
                .iter()
                .enumerate()
                .filter_map(move |(slot, upstream)| {
                    (*upstream == Some(source)).then_some((n.id, slot))
                })
        })
        .collect()
}
fn private_input(graph: &DesignGraph, root: NodeId, slot: usize) -> Result<NodeId, String> {
    let source = graph
        .node(root)
        .and_then(|n| n.inputs.get(slot))
        .copied()
        .flatten()
        .ok_or("Не подключён обязательный источник рецепта")?;
    if consumers(graph, source) != [(root, slot)] {
        return Err("Источник используется другим узлом. Редактируйте общий граф вручную".into());
    }
    Ok(source)
}
fn contour(graph: &DesignGraph, source: NodeId) -> Result<EntityId, String> {
    match graph.node(source).map(|n| &n.kind) {
        Some(GraphNodeKind::Contour { surface: Some(id) }) => Ok(*id),
        _ => Err("Рецепт должен иметь независимый исходный контур".into()),
    }
}
fn axis(graph: &DesignGraph, source: NodeId) -> Result<EntityId, String> {
    match graph.node(source).map(|n| &n.kind) {
        Some(GraphNodeKind::Axis { path: Some(id) }) => Ok(*id),
        _ => Err("Рецепт должен иметь независимую направляющую".into()),
    }
}
fn recipe(graph: &DesignGraph, output: NodeId) -> Result<Recipe, String> {
    let selected = graph.node(output).ok_or("Нет выбранного узла")?;
    let root = match selected.kind {
        GraphNodeKind::FlowPaths | GraphNodeKind::FlowZones => selected
            .inputs
            .first()
            .copied()
            .flatten()
            .ok_or("Не подключён поток")?,
        _ => output,
    };
    let root_node = graph.node(root).ok_or("Нет узла рецепта")?;
    if !matches!(
        root_node.kind,
        GraphNodeKind::ZonePattern { .. }
            | GraphNodeKind::PathPattern { .. }
            | GraphNodeKind::FlowField { .. }
    ) {
        return Err("Этот узел нельзя редактировать простым генератором".into());
    }
    let boundary = private_input(graph, root, 0)?;
    let surface = contour(graph, boundary)?;
    let (kind, guide, obstacle, outputs) =
        match &root_node.kind {
            GraphNodeKind::ZonePattern { pattern, options } => (
                GuidedKind::Zones {
                    pattern: *pattern,
                    options: options.clone(),
                },
                None,
                None,
                vec![root],
            ),
            GraphNodeKind::PathPattern {
                pattern,
                options,
                width_m,
                safe_boundary,
            } => (
                GuidedKind::Paths {
                    pattern: *pattern,
                    options: options.clone(),
                    width_m: *width_m,
                    safe_boundary: *safe_boundary,
                },
                None,
                None,
                vec![root],
            ),
            GraphNodeKind::FlowField { options } => {
                let guide = private_input(graph, root, 1)?;
                let guide_id = axis(graph, guide)?;
                let obstacle = if root_node.inputs.get(2).copied().flatten().is_some() {
                    Some(private_input(graph, root, 2)?)
                } else {
                    None
                };
                let obstacle_id = obstacle.map(|id| contour(graph, id)).transpose()?;
                // Paired terminals are part of the recipe. Do not silently change
                // an advanced graph with a missing/duplicate/extra consumer.
                let mut paths = None;
                let mut zones = None;
                for (id, slot) in consumers(graph, root) {
                    if slot != 0 || !consumers(graph, id).is_empty() {
                        return Err("Поток связан с другими узлами. Используйте граф".into());
                    }
                    match graph.node(id).map(|n| &n.kind) {
                        Some(GraphNodeKind::FlowPaths) if paths.is_none() => paths = Some(id),
                        Some(GraphNodeKind::FlowZones) if zones.is_none() => zones = Some(id),
                        _ => return Err(
                            "Поток должен иметь только один выход дорожек и один выход островов"
                                .into(),
                        ),
                    }
                }
                let outputs = vec![
                    paths.ok_or("Нет самостоятельного выхода дорожек потока")?,
                    zones.ok_or("Нет самостоятельного выхода островов потока")?,
                ];
                (
                    GuidedKind::Flow {
                        options: options.clone(),
                        guide: guide_id,
                        obstacle: obstacle_id,
                    },
                    Some(guide),
                    obstacle,
                    outputs,
                )
            }
            _ => unreachable!("validated recipe root"),
        };
    if outputs.iter().any(|&id| !consumers(graph, id).is_empty()) {
        return Err("Результат связан с другим узлом. Редактируйте его в графе".into());
    }
    Ok(Recipe {
        request: GuidedRequest {
            boundary: surface,
            kind,
            existing: Some(root),
        },
        root,
        boundary,
        guide,
        obstacle,
        outputs,
    })
}

// Deliberately conservative separation exceeds the editor's 208x160 max card
// size, including port handles. Search whole recipe blocks so new source and
// result nodes remain grouped, even with unrelated advanced nodes elsewhere.
fn free(graph: &DesignGraph, p: [f64; 2]) -> bool {
    graph
        .nodes
        .iter()
        .all(|n| (n.position[0] - p[0]).abs() >= 240. || (n.position[1] - p[1]).abs() >= 200.)
}
fn positions(graph: &DesignGraph, offsets: &[[f64; 2]]) -> Result<Vec<[f64; 2]>, String> {
    for i in 0..512 {
        let origin = [40. + (i % 4) as f64 * 880., 40. + (i / 4) as f64 * 700.];
        let candidates = offsets
            .iter()
            .map(|o| [origin[0] + o[0], origin[1] + o[1]])
            .collect::<Vec<_>>();
        if candidates.iter().all(|&p| free(graph, p)) {
            return Ok(candidates);
        }
    }
    Err("Нет свободного места для группы узлов".into())
}
fn build_graph(
    graph: &mut DesignGraph,
    request: &GuidedRequest,
) -> Result<(NodeId, Vec<NodeId>), String> {
    if let Some(existing) = request.existing {
        let old = recipe(graph, existing)?;
        if !request.kind.same_family(&old.request.kind) {
            return Err(
                "Нельзя менять тип существующего результата. Создайте отдельный рецепт".into(),
            );
        }
        graph.set_kind(
            old.boundary,
            GraphNodeKind::Contour {
                surface: Some(request.boundary),
            },
        )?;
        graph.set_kind(old.root, request.kind.node_kind())?;
        if let GuidedKind::Flow {
            guide, obstacle, ..
        } = &request.kind
        {
            let guide_node = old.guide.ok_or("Нет независимой направляющей")?;
            graph.set_kind(guide_node, GraphNodeKind::Axis { path: Some(*guide) })?;
            match (old.obstacle, obstacle) {
                (Some(id), Some(surface)) => graph.set_kind(
                    id,
                    GraphNodeKind::Contour {
                        surface: Some(*surface),
                    },
                )?,
                (Some(id), None) => {
                    graph.disconnect(old.root, 2)?;
                    graph.remove_node(id)?;
                }
                (None, Some(surface)) => {
                    let boundary_pos = graph.node(old.boundary).ok_or("Нет контура")?.position;
                    let at = [boundary_pos[0], boundary_pos[1] + 440.];
                    let at = if at.iter().all(|n| n.abs() <= 1_000_000.) && free(graph, at) {
                        at
                    } else {
                        positions(graph, &[[0., 0.]])?[0]
                    };
                    let id = graph.add_node(
                        GraphNodeKind::Contour {
                            surface: Some(*surface),
                        },
                        at,
                    )?;
                    graph.connect(old.root, 2, id)?;
                }
                (None, None) => {}
            }
        }
        return Ok((old.root, old.outputs));
    }
    if let GuidedKind::Flow {
        guide, obstacle, ..
    } = &request.kind
    {
        let pos = positions(
            graph,
            &[
                [0., 0.],
                [0., 220.],
                [0., 440.],
                [260., 0.],
                [520., 0.],
                [520., 220.],
            ],
        )?;
        let boundary = graph.add_node(
            GraphNodeKind::Contour {
                surface: Some(request.boundary),
            },
            pos[0],
        )?;
        let axis = graph.add_node(GraphNodeKind::Axis { path: Some(*guide) }, pos[1])?;
        let obstacle_node = obstacle
            .map(|surface| {
                graph.add_node(
                    GraphNodeKind::Contour {
                        surface: Some(surface),
                    },
                    pos[2],
                )
            })
            .transpose()?;
        let root = graph.add_node(request.kind.node_kind(), pos[3])?;
        let paths = graph.add_node(GraphNodeKind::FlowPaths, pos[4])?;
        let zones = graph.add_node(GraphNodeKind::FlowZones, pos[5])?;
        graph.connect(root, 0, boundary)?;
        graph.connect(root, 1, axis)?;
        if let Some(id) = obstacle_node {
            graph.connect(root, 2, id)?;
        }
        graph.connect(paths, 0, root)?;
        graph.connect(zones, 0, root)?;
        Ok((root, vec![paths, zones]))
    } else {
        let pos = positions(graph, &[[0., 0.], [260., 0.]])?;
        let boundary = graph.add_node(
            GraphNodeKind::Contour {
                surface: Some(request.boundary),
            },
            pos[0],
        )?;
        let root = graph.add_node(request.kind.node_kind(), pos[1])?;
        graph.connect(root, 0, boundary)?;
        Ok((root, vec![root]))
    }
}
fn add_diff(diff: &mut GraphDiff, next: GraphDiff) {
    diff.added += next.added;
    diff.updated += next.updated;
    diff.removed += next.removed;
    diff.retained += next.retained;
    diff.protected += next.protected;
}

impl Project {
    fn validate_guided_request(&self, request: &GuidedRequest) -> Result<(), String> {
        let is_surface = |id| matches!(self.record(id), Some(Artifact::Surface { .. }));
        if !is_surface(request.boundary) {
            return Err("Выберите реальную замкнутую зону-границу".into());
        }
        if let GuidedKind::Flow {
            guide, obstacle, ..
        } = request.kind
        {
            if self.path_design(guide).is_none() {
                return Err("Выберите реальную направляющую дорожку".into());
            }
            if obstacle.is_some_and(|id| id == request.boundary || !is_surface(id)) {
                return Err("Запретная зона должна быть отдельным замкнутым контуром".into());
            }
        }
        Ok(())
    }
    /// Recover an independent compatible recipe from its root or a Flow
    /// terminal. Shared/extended graphs are left to the advanced graph editor.
    pub fn guided_request(&self, output: NodeId) -> Result<GuidedRequest, String> {
        let r = recipe(self.design_graph(), output)?.request;
        self.validate_guided_request(&r)?;
        Ok(r)
    }
    fn stage_guided(&self, request: &GuidedRequest) -> Result<(GuidedPreview, Project), String> {
        self.validate_guided_request(request)?;
        let mut graph = self.design_graph().clone();
        let (root, outputs) = build_graph(&mut graph, request)?;
        let graph_changed = &graph != self.design_graph();
        // Unlike cloning Project wholesale, avoid copying its possibly large
        // undo stack. Only this recipe's staged edits are collected.
        let mut staged = Project {
            file: self.file.clone(),
            revision: self.revision(),
            undo: vec![],
            redo: vec![],
        };
        staged.set_design_graph(graph).map_err(|e| e.to_string())?;
        let mut terminals = Vec::with_capacity(outputs.len());
        for &output in &outputs {
            let p = staged.preview_design_graph(output)?;
            // Flow's second terminal is evaluated against the first terminal's
            // applied state (same ownership, duplicate/protection rules as the
            // real graph). No provisional result enters the caller's document.
            staged.apply_design_graph(&p).map_err(|e| e.to_string())?;
            terminals.push(p);
        }
        let first = terminals.first().ok_or("Нет выходов рецепта")?;
        let mut aggregate = GraphPreview {
            revision: self.revision(),
            output: root,
            terrain: first.terrain,
            evaluated_nodes: vec![],
            plants: vec![],
            paving: None,
            zones: vec![],
            paths: vec![],
            diff: GraphDiff::default(),
        };
        let mut visited = BTreeSet::new();
        for p in &terminals {
            for &id in &p.evaluated_nodes {
                if visited.insert(id) {
                    aggregate.evaluated_nodes.push(id);
                }
            }
            aggregate.zones.extend(p.zones.iter().cloned());
            aggregate.paths.extend(p.paths.iter().cloned());
            add_diff(&mut aggregate.diff, p.diff);
        }
        Ok((
            GuidedPreview {
                request: request.clone(),
                revision: self.revision(),
                root,
                outputs,
                aggregate,
                terminals,
                graph_changed,
            },
            staged,
        ))
    }
    /// Pure preview of an atomic recipe transaction: exactly the same graph
    /// edits and terminal applications are staged as in Apply, but discarded.
    pub fn preview_guided(&self, request: &GuidedRequest) -> Result<GuidedPreview, String> {
        self.stage_guided(request).map(|(preview, _)| preview)
    }
    /// Revalidate the complete proposal on the current document, then commit
    /// every staged graph and native geometry edit as one history entry.
    pub fn apply_guided(&mut self, preview: &GuidedPreview) -> Result<Delta, ProjectError> {
        let stale = || ProjectError::InvalidSite("Предпросмотр генератора устарел".into());
        if preview.revision != self.revision() {
            return Err(stale());
        }
        let (fresh, staged) = self
            .stage_guided(&preview.request)
            .map_err(ProjectError::InvalidSite)?;
        if fresh != *preview {
            return Err(stale());
        }
        if staged.undo.is_empty() {
            return Ok(Delta {
                revision: self.revision(),
                id: 0,
                entity: None,
                site_changed: false,
            });
        }
        let revision = self.next_revision()?;
        self.file.next_id = staged.file.next_id;
        let edits = staged.undo.into_iter().map(|entry| entry.edit).collect();
        Ok(self.commit_edit(Edit::Batch(edits), revision))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design_graph::GeneratedKey;
    use std::collections::BTreeMap;

    fn project() -> Project {
        Project::new(
            Crs::Local {
                name: "Guided QA".into(),
            },
            Point2::default(),
        )
        .unwrap()
    }
    fn rectangle(p: &mut Project, x: f64, y: f64, w: f64, h: f64) -> EntityId {
        p.execute(Command::CreateConceptSurface(SurfaceDraft {
            vertices: vec![
                Point2::new(x, y),
                Point2::new(x + w, y),
                Point2::new(x + w, y + h),
                Point2::new(x, y + h),
            ],
            label: "Граница".into(),
            note: None,
            tint: [125; 3],
            texture_ref: None,
        }))
        .unwrap();
        p.records().last().unwrap().0
    }
    fn semantic(p: &Project) -> serde_json::Value {
        let mut v: serde_json::Value = serde_json::from_str(&p.to_json().unwrap()).unwrap();
        v.as_object_mut().unwrap().remove("next_id");
        v
    }
    fn owners(p: &Project, output: NodeId) -> BTreeMap<GeneratedKey, EntityId> {
        p.design_graph()
            .generated
            .iter()
            .filter(|r| r.active && r.key.output == output)
            .map(|r| (r.key, r.object_id))
            .collect()
    }
    fn real_outputs(p: &Project, preview: &GuidedPreview) {
        for path in &preview.aggregate.paths {
            let r = p
                .design_graph()
                .generated
                .iter()
                .find(|r| r.active && r.key == path.key)
                .unwrap();
            let model = p.path_design(r.object_id).unwrap();
            assert_eq!(model.axis, path.points);
            assert_eq!(model.width, path.width_m);
        }
        for zone in &preview.aggregate.zones {
            let r = p
                .design_graph()
                .generated
                .iter()
                .find(|r| r.active && r.key == zone.key)
                .unwrap();
            let Some(Artifact::Surface { surface }) = p.record(r.object_id) else {
                panic!("native zone missing")
            };
            assert_eq!(
                p.get(surface.boundary).unwrap().shape,
                Shape::Polygon {
                    vertices: zone.vertices.clone()
                }
            );
        }
    }
    #[test]
    fn all_fourteen_guided_patterns_commit_real_outputs() {
        let mut kinds = vec![];
        for pattern in [
            ZonePattern::Voronoi,
            ZonePattern::Hexagonal,
            ZonePattern::Rectangular,
            ZonePattern::Staggered,
            ZonePattern::Triangular,
        ] {
            kinds.push(GuidedKind::Zones {
                pattern,
                options: PatternOptions::default(),
            });
        }
        for pattern in [
            PathPattern::Voronoi,
            PathPattern::Hexagonal,
            PathPattern::Triangular,
            PathPattern::Chladni,
            PathPattern::Noise,
            PathPattern::Wave,
            PathPattern::Radial,
            PathPattern::Concentric,
            PathPattern::Branching,
        ] {
            kinds.push(GuidedKind::Paths {
                pattern,
                options: PatternOptions::default(),
                width_m: 2.,
                safe_boundary: false,
            });
        }
        for kind in kinds {
            let mut p = project();
            let boundary = rectangle(&mut p, 0., 0., 30., 30.);
            let request = GuidedRequest {
                boundary,
                kind,
                existing: None,
            };
            let bytes = p.to_json().unwrap();
            let before = semantic(&p);
            let rev = p.revision();
            let token = p.history_token();
            let preview = p.preview_guided(&request).unwrap();
            assert!(
                !preview.aggregate.zones.is_empty() || !preview.aggregate.paths.is_empty(),
                "{:?}",
                request.kind
            );
            assert!(preview.graph_changed);
            assert_eq!(preview.revision, rev);
            assert_eq!(preview.aggregate.revision, rev);
            assert_eq!(preview.outputs, [preview.root]);
            assert_eq!(
                p.to_json().unwrap(),
                bytes,
                "preview/cancel must not reserve IDs"
            );
            assert_eq!(p.history_token(), token);
            let delta = p.apply_guided(&preview).unwrap();
            assert_eq!(delta.revision, rev + 1);
            assert_eq!(p.revision(), rev + 1);
            assert_eq!(
                owners(&p, preview.root).len(),
                preview.aggregate.paths.len() + preview.aggregate.zones.len()
            );
            real_outputs(&p, &preview);
            assert_eq!(
                p.guided_request(preview.root).unwrap(),
                GuidedRequest {
                    existing: Some(preview.root),
                    ..request.clone()
                }
            );
            let after = p.to_json().unwrap();
            p.undo().unwrap();
            assert_eq!(semantic(&p), before);
            assert_eq!(p.history_token(), token);
            p.redo().unwrap();
            assert_eq!(p.to_json().unwrap(), after);
            real_outputs(&p, &preview);
        }
    }
    #[test]
    fn protected_update_reuses_ids_and_rejects_stale_or_forged_preview() {
        let mut p = project();
        let boundary = rectangle(&mut p, 0., 0., 40., 30.);
        let mut request = GuidedRequest {
            boundary,
            existing: None,
            kind: GuidedKind::Paths {
                pattern: PathPattern::Wave,
                options: PatternOptions::default(),
                width_m: 1.,
                safe_boundary: false,
            },
        };
        let first = p.preview_guided(&request).unwrap();
        let mut forged = first.clone();
        forged.aggregate.diff.added += 1;
        let original = p.to_json().unwrap();
        assert!(p.apply_guided(&forged).is_err());
        assert_eq!(p.to_json().unwrap(), original);
        p.apply_guided(&first).unwrap();
        let ids = owners(&p, first.root);
        assert!(ids.len() > 1);
        let protected = *ids.values().next().unwrap();
        let Some(Artifact::ConceptPath { path }) = p.record(protected) else {
            panic!()
        };
        let mut path = path.clone();
        path.label = "Ручная дорожка".into();
        p.execute(Command::ReplaceRecord {
            id: protected,
            item: Artifact::ConceptPath { path },
        })
        .unwrap();
        let manual = p.record(protected).unwrap().clone();
        let old_next = p.file.next_id;
        request.existing = Some(first.root);
        let GuidedKind::Paths { width_m, .. } = &mut request.kind else {
            panic!()
        };
        *width_m = 1.5;
        let v = p.preview_guided(&request).unwrap();
        assert_eq!(v.root, first.root);
        assert_eq!(v.outputs, first.outputs);
        assert!(v.aggregate.diff.updated > 0);
        assert_eq!(v.aggregate.diff.protected, 1);
        let before = p.to_json().unwrap();
        let rev = p.revision();
        p.apply_guided(&v).unwrap();
        assert_eq!(p.revision(), rev + 1);
        assert_eq!(owners(&p, first.root), ids);
        assert_eq!(p.file.next_id, old_next);
        assert_eq!(p.record(protected), Some(&manual));
        let after = p.to_json().unwrap();
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), before);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), after);
        let current = p.preview_guided(&request).unwrap();
        assert!(!current.graph_changed);
        assert_eq!(
            current.aggregate.diff.added
                + current.aggregate.diff.updated
                + current.aggregate.diff.removed,
            0
        );
        assert_eq!(current.aggregate.diff.protected, 1);
        let rev = p.revision();
        let token = p.history_token();
        p.apply_guided(&current).unwrap();
        assert_eq!(p.revision(), rev);
        assert_eq!(p.history_token(), token);
        p.execute(Command::Append(Artifact::Note {
            text: "Independent".into(),
        }))
        .unwrap();
        let unchanged = p.to_json().unwrap();
        assert!(p.apply_guided(&current).is_err());
        assert_eq!(p.to_json().unwrap(), unchanged);
    }
    #[test]
    fn flow_is_one_transaction_recoverable_from_either_terminal_and_preserves_siblings() {
        let mut p = project();
        let boundary = rectangle(&mut p, 0., 0., 100., 60.);
        let obstacle_surface = rectangle(&mut p, 42., 42., 10., 10.);
        let guide = p
            .add_concept_path(ConceptPathDraft {
                points: vec![
                    Point2::new(5., 24.),
                    Point2::new(33., 31.),
                    Point2::new(68., 27.),
                    Point2::new(95., 36.),
                ],
                width_m: 2.,
                label: "Направляющая".into(),
            })
            .unwrap()
            .id;
        let separate = rectangle(&mut p, 150., 0., 20., 20.);
        let sibling = p
            .preview_guided(&GuidedRequest {
                boundary: separate,
                existing: None,
                kind: GuidedKind::Zones {
                    pattern: ZonePattern::Rectangular,
                    options: PatternOptions::default(),
                },
            })
            .unwrap();
        p.apply_guided(&sibling).unwrap();
        let sibling_owners = owners(&p, sibling.root);
        let sibling_nodes = p.design_graph().nodes.clone();
        let before = semantic(&p);
        let raw = p.to_json().unwrap();
        let rev = p.revision();
        let token = p.history_token();
        let guide_before = p.path_design(guide).unwrap();
        let mut request = GuidedRequest {
            boundary,
            existing: None,
            kind: GuidedKind::Flow {
                options: FlowOptions::default(),
                guide,
                obstacle: Some(obstacle_surface),
            },
        };
        let v = p.preview_guided(&request).unwrap();
        assert_eq!(v.outputs.len(), 2);
        assert_eq!(v.terminals.len(), 2);
        assert_eq!(v.aggregate.paths, v.terminals[0].paths);
        assert_eq!(v.aggregate.zones, v.terminals[1].zones);
        assert!(!v.aggregate.paths.is_empty() && !v.aggregate.zones.is_empty());
        assert_eq!(
            v.aggregate.diff.added,
            v.aggregate.paths.len() + v.aggregate.zones.len()
        );
        assert!(
            v.aggregate
                .paths
                .iter()
                .all(|path| path.key.output == v.outputs[0])
        );
        assert!(
            v.aggregate
                .zones
                .iter()
                .all(|zone| zone.key.output == v.outputs[1])
        );
        assert_eq!(p.to_json().unwrap(), raw);
        p.apply_guided(&v).unwrap();
        assert_eq!(p.revision(), rev + 1);
        real_outputs(&p, &v);
        assert_eq!(p.path_design(guide).unwrap(), guide_before);
        assert_eq!(owners(&p, sibling.root), sibling_owners);
        for node in &sibling_nodes {
            assert_eq!(p.design_graph().node(node.id), Some(node));
        }
        for new in p
            .design_graph()
            .nodes
            .iter()
            .filter(|n| !sibling_nodes.iter().any(|old| old.id == n.id))
        {
            assert!(
                sibling_nodes
                    .iter()
                    .all(|old| (old.position[0] - new.position[0]).abs() >= 240.
                        || (old.position[1] - new.position[1]).abs() >= 200.)
            );
        }
        let exact = p.to_json().unwrap();
        let mut reopened = Project::from_json(&exact).unwrap();
        assert_eq!(reopened.to_json().unwrap(), exact);
        request.existing = Some(v.root);
        for output in [v.root, v.outputs[0], v.outputs[1]] {
            assert_eq!(reopened.guided_request(output).unwrap(), request);
        }
        let no_op = reopened.preview_guided(&request).unwrap();
        assert!(!no_op.graph_changed);
        // Existing native outputs are retained in aggregate geometry with their
        // real terminal owners (not incorrectly skipped as duplicate manual work).
        assert_eq!(no_op.aggregate.paths, v.aggregate.paths);
        assert_eq!(no_op.aggregate.zones, v.aggregate.zones);
        assert_eq!(no_op.aggregate.diff.retained, v.aggregate.diff.added);
        reopened.apply_guided(&no_op).unwrap();
        assert_eq!(reopened.revision(), 0);
        assert!(!reopened.can_undo());
        assert_eq!(reopened.to_json().unwrap(), exact);
        p.undo().unwrap();
        assert_eq!(semantic(&p), before);
        assert_eq!(p.history_token(), token);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), exact);
        // One existing recipe, both terminals, a new seed. Preserve one manual
        // path and ensure the unrelated zone output keeps its exact ownership.
        let path_id = *owners(&p, v.outputs[0]).values().next().unwrap();
        let Some(Artifact::ConceptPath { path }) = p.record(path_id) else {
            panic!()
        };
        let mut path = path.clone();
        path.label = "Ручная форма".into();
        p.execute(Command::ReplaceRecord {
            id: path_id,
            item: Artifact::ConceptPath { path },
        })
        .unwrap();
        let manual = p.record(path_id).unwrap().clone();
        let old_semantic = semantic(&p);
        let GuidedKind::Flow { options, .. } = &mut request.kind else {
            panic!()
        };
        options.seed += 1;
        let changed = p.preview_guided(&request).unwrap();
        assert_eq!(changed.outputs, v.outputs);
        assert!(changed.aggregate.diff.protected >= 1);
        let rev = p.revision();
        p.apply_guided(&changed).unwrap();
        assert_eq!(p.revision(), rev + 1);
        assert_eq!(p.record(path_id), Some(&manual));
        assert_eq!(owners(&p, sibling.root), sibling_owners);
        assert_eq!(p.path_design(guide).unwrap(), guide_before);
        let changed_bytes = p.to_json().unwrap();
        p.undo().unwrap();
        assert_eq!(semantic(&p), old_semantic);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), changed_bytes);
        let GuidedKind::Flow { obstacle, .. } = &mut request.kind else {
            panic!()
        };
        *obstacle = None;
        let removed = p.preview_guided(&request).unwrap();
        p.apply_guided(&removed).unwrap();
        assert_eq!(p.guided_request(v.root).unwrap(), request);
        assert_eq!(removed.outputs, v.outputs);
        let GuidedKind::Flow { obstacle: next, .. } = &mut request.kind else {
            panic!()
        };
        *next = Some(obstacle_surface);
        let reconnected = p.preview_guided(&request).unwrap();
        p.apply_guided(&reconnected).unwrap();
        assert_eq!(p.guided_request(v.root).unwrap(), request);
        assert_eq!(reconnected.outputs, v.outputs);
    }
    #[test]
    fn independent_recipe_not_shared_advanced_graph_and_invalid_requests_leave_exact_bytes() {
        let mut p = project();
        let boundary = rectangle(&mut p, 0., 0., 30., 30.);
        let mut graph = DesignGraph::default();
        let shared = graph
            .add_node(
                GraphNodeKind::Contour {
                    surface: Some(boundary),
                },
                [40., 40.],
            )
            .unwrap();
        let kind = GuidedKind::Zones {
            pattern: ZonePattern::Voronoi,
            options: PatternOptions::default(),
        };
        let a = graph.add_node(kind.node_kind(), [300., 40.]).unwrap();
        let b = graph.add_node(kind.node_kind(), [300., 260.]).unwrap();
        graph.connect(a, 0, shared).unwrap();
        graph.connect(b, 0, shared).unwrap();
        p.set_design_graph(graph.clone()).unwrap();
        let before = p.to_json().unwrap();
        assert!(p.guided_request(a).is_err());
        assert!(
            p.preview_guided(&GuidedRequest {
                boundary,
                kind: kind.clone(),
                existing: Some(a)
            })
            .is_err()
        );
        assert!(
            p.preview_guided(&GuidedRequest {
                boundary: 999999,
                kind: kind.clone(),
                existing: None
            })
            .is_err()
        );
        assert!(
            p.preview_guided(&GuidedRequest {
                boundary,
                kind: GuidedKind::Flow {
                    options: FlowOptions::default(),
                    guide: 999999,
                    obstacle: None
                },
                existing: None
            })
            .is_err()
        );
        assert_eq!(p.to_json().unwrap(), before);
        let v = p
            .preview_guided(&GuidedRequest {
                boundary,
                kind,
                existing: None,
            })
            .unwrap();
        p.apply_guided(&v).unwrap();
        for old in &graph.nodes {
            assert_eq!(p.design_graph().node(old.id), Some(old));
        }
        assert_ne!(v.root, a);
        assert_ne!(v.root, b);
        let before = p.to_json().unwrap();
        assert!(
            p.preview_guided(&GuidedRequest {
                boundary,
                existing: Some(v.root),
                kind: GuidedKind::Paths {
                    pattern: PathPattern::Wave,
                    options: PatternOptions::default(),
                    width_m: 1.,
                    safe_boundary: false
                }
            })
            .is_err()
        );
        assert_eq!(p.to_json().unwrap(), before);
    }
}
