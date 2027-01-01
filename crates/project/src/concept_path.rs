//! Native concept path objects are authoritative project geometry with a
//! physical width. They work on a flat datum without fabricating a survey.
//! They coexist with legacy SiteSettings paths without changing its graph.
use super::*;
use terrain::PathDesign;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptPath {
    pub axis: EntityId,
    pub width_m: f64,
    pub label: String,
}

impl ConceptPath {
    pub fn valid_width(width_m: f64) -> bool {
        (0.5..=20.).contains(&width_m)
    }
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        Self::valid_width(self.width_m)
            && !self.label.trim().is_empty()
            && matches!(
                file.entities.get(&self.axis).map(|e| &e.shape),
                Some(Shape::Polyline { .. })
            )
    }
}

#[derive(Clone, Debug)]
pub struct ConceptPathDraft {
    pub points: Vec<Point2>,
    pub width_m: f64,
    pub label: String,
}

impl Project {
    /// Yields semantic path record IDs, not overlay geometry or legacy scatter.
    pub fn concept_paths(&self) -> impl Iterator<Item = (EntityId, &ConceptPath)> {
        self.records().iter().filter_map(|(id, a)| match a {
            Artifact::ConceptPath { path } => Some((*id, path)),
            _ => None,
        })
    }
    pub fn concept_path(&self, id_or_axis: EntityId) -> Option<(EntityId, &ConceptPath)> {
        self.concept_paths()
            .find(|(id, path)| *id == id_or_axis || path.axis == id_or_axis)
    }
    /// Accept the semantic record ID, its axis ID, or legacy site path entity.
    pub fn path_design(&self, id: EntityId) -> Option<PathDesign> {
        let (axis, width) = if let Some((_, path)) = self.concept_path(id) {
            (path.axis, path.width_m)
        } else {
            let path = self.site()?.paths.iter().find(|path| path.entity == id)?;
            (path.entity, path.width)
        };
        let Shape::Polyline { vertices } = &self.get(axis)?.shape else {
            return None;
        };
        Some(PathDesign {
            axis: vertices.clone(),
            width,
        })
    }
    /// Native and legacy path designs without duplicate references to an axis.
    /// Native IDs take precedence when an old site also references their axis.
    pub fn all_path_designs(&self) -> Vec<(EntityId, PathDesign)> {
        let mut axes = std::collections::BTreeSet::new();
        let mut result = vec![];
        for (id, path) in self.concept_paths() {
            if axes.insert(path.axis)
                && let Some(design) = self.path_design(id)
            {
                result.push((id, design));
            }
        }
        if let Some(site) = self.site() {
            for path in &site.paths {
                if axes.insert(path.entity)
                    && let Some(design) = self.path_design(path.entity)
                {
                    result.push((path.entity, design));
                }
            }
        }
        result
    }
    pub(super) fn create_concept_path(
        &mut self,
        draft: ConceptPathDraft,
    ) -> Result<Edit, ProjectError> {
        let shape = Shape::Polyline {
            vertices: draft.points,
        };
        shape.validate()?;
        if !ConceptPath::valid_width(draft.width_m) || draft.label.trim().is_empty() {
            return Err(ProjectError::InvalidMetadata);
        }
        let axis = self.file.next_id;
        let record = axis.checked_add(1).ok_or(ProjectError::IdExhausted)?;
        let next = record.checked_add(1).ok_or(ProjectError::IdExhausted)?;
        self.file.next_id = next;
        Ok(Edit::EntityRecord {
            geometry_id: axis,
            geometry: Entity { shape },
            record_id: record,
            item: Box::new(Artifact::ConceptPath {
                path: ConceptPath {
                    axis,
                    width_m: draft.width_m,
                    label: draft.label,
                },
            }),
        })
    }
    /// Add path in one undoable edit; returns its actual semantic record ID.
    pub fn add_concept_path(&mut self, draft: ConceptPathDraft) -> Result<Delta, ProjectError> {
        let id = self
            .file
            .next_id
            .checked_add(1)
            .ok_or(ProjectError::IdExhausted)?;
        let mut delta = self.execute(Command::CreateConceptPath(draft))?;
        delta.id = id;
        Ok(delta)
    }
    /// Editing its width is a normal manual modification, hence a generated
    /// path's frozen passport no longer matches and subsequent graph apply protects it.
    pub fn set_concept_path_width(
        &mut self,
        id_or_axis: EntityId,
        width_m: f64,
    ) -> Result<Delta, ProjectError> {
        let (id, path) = self
            .concept_path(id_or_axis)
            .ok_or(ProjectError::Missing(id_or_axis))?;
        let mut path = path.clone();
        path.width_m = width_m;
        self.execute(Command::ReplaceRecord {
            id,
            item: Artifact::ConceptPath { path },
        })
    }
    /// Delete a manual path and its private axis as one undoable command.
    /// Generator-owned paths must first be detached, and referenced paths
    /// must be disconnected from the consuming graph/site.
    pub fn delete_concept_path(&mut self, id_or_axis: EntityId) -> Result<Delta, ProjectError> {
        let (id, path) = self
            .concept_path(id_or_axis)
            .ok_or(ProjectError::Missing(id_or_axis))?;
        let axis = path.axis;
        if self.design_graph().generated.iter().any(|r|r.active&&r.object_id==id)
            || self.design_graph().nodes.iter().any(|n|matches!(&n.kind,design_graph::GraphNodeKind::Axis{path:Some(referenced)}if *referenced==id||*referenced==axis))
            || self.site().is_some_and(|s|s.references(axis))
            || self.records().iter().any(|(other,a)|*other!=id&&!a.accepts_geometry(axis,None)) {
            return Err(ProjectError::InvalidSite("Дорожка принадлежит графу или используется источником; сначала отвяжите и отсоедините её".into()));
        }
        let mut delta = self.commit_graph(
            self.design_graph().clone(),
            vec![(id, None)],
            vec![(axis, None)],
            self.file.next_id,
        )?;
        delta.id = id;
        Ok(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flat_native_path_geometry_width_delete_and_history() {
        let mut p = Project::new(
            Crs::Local {
                name: "Test".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let legacy = p.to_json().unwrap();
        let id = p
            .add_concept_path(ConceptPathDraft {
                points: vec![Point2::new(1., 1.), Point2::new(21., 1.)],
                width_m: 2.,
                label: "Дорожка".into(),
            })
            .unwrap()
            .id;
        let (_, path) = p.concept_path(id).unwrap();
        let axis = path.axis;
        assert_ne!(id, axis);
        assert_eq!(p.path_design(id), p.path_design(axis));
        assert_eq!(p.all_path_designs().len(), 1);
        assert!(p.site().is_none());
        let saved = p.to_json().unwrap();
        assert!(saved.contains("\"schema_version\": 13"));
        assert!(
            Project::from_json(&saved.replace("\"schema_version\": 13", "\"schema_version\": 12"))
                .is_err()
        );
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        p.set_concept_path_width(axis, 3.).unwrap();
        assert_eq!(p.path_design(id).unwrap().width, 3.);
        assert!(p.set_concept_path_width(id, 21.).is_err());
        p.execute(Command::Replace {
            id: axis,
            shape: Shape::Polyline {
                vertices: vec![Point2::new(1., 2.), Point2::new(21., 2.)],
            },
        })
        .unwrap();
        assert_eq!(p.path_design(id).unwrap().axis[0], Point2::new(1., 2.));
        assert!(p.execute(Command::Delete(axis)).is_err());
        let mut graph = p.design_graph().clone();
        let node = graph
            .add_node(
                design_graph::GraphNodeKind::Axis { path: Some(id) },
                [0., 0.],
            )
            .unwrap();
        p.set_design_graph(graph).unwrap();
        assert!(p.delete_concept_path(id).is_err());
        let mut graph = p.design_graph().clone();
        graph.remove_node(node).unwrap();
        p.set_design_graph(graph).unwrap();
        let before = p.to_json().unwrap();
        p.delete_concept_path(id).unwrap();
        assert!(p.path_design(id).is_none());
        assert!(p.get(axis).is_none());
        // Monotonic next_id is intentionally not restored; semantic schema returns to v4.
        assert!(p.to_json().unwrap().contains("\"schema_version\": 4"));
        assert!(legacy.contains("\"schema_version\": 4"));
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), before);
        p.redo().unwrap();
        assert!(p.path_design(id).is_none());
    }
}
