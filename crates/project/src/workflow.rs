use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Artifact {
    Note { text: String },
    Sheet { note: EntityId, title: String },
    Concept { note: EntityId, geometry: EntityId },
    Detail { concept: EntityId, material: String },
}

impl Artifact {
    fn valid(&self, file: &ProjectFile) -> bool {
        let find = |id: &EntityId| {
            file.records
                .binary_search_by_key(id, |r| r.0)
                .ok()
                .map(|idx| &file.records[idx].1)
        };
        let note_exists = |id| matches!(find(id), Some(Self::Note { .. }));
        match self {
            Self::Note { text } => !text.trim().is_empty(),
            Self::Sheet { note, title } => note_exists(note) && !title.trim().is_empty(),
            Self::Concept { note, geometry } => {
                note_exists(note) && file.entities.contains_key(geometry)
            }
            Self::Detail { concept, material } => {
                matches!(find(concept), Some(Self::Concept { .. })) && !material.trim().is_empty()
            }
        }
    }
}

impl ProjectFile {
    // Preserve the v4 wire format for CAD and integrated projects without artifacts.
    pub(super) fn sync_schema(&mut self) {
        self.schema_version = if self.records.is_empty() {
            4
        } else {
            SCHEMA_VERSION
        };
    }

    pub(super) fn validate_records(&self) -> Result<(), ProjectError> {
        let mut last = 0;
        for (id, item) in &self.records {
            if *id <= last
                || *id >= self.next_id
                || self.entities.contains_key(id)
                || !item.valid(self)
            {
                return Err(ProjectError::InvalidMetadata);
            }
            last = *id;
        }
        Ok(())
    }
}
impl Project {
    pub fn records(&self) -> &[(EntityId, Artifact)] {
        &self.file.records
    }
    pub(super) fn append_record(&mut self, item: Artifact) -> Result<Edit, ProjectError> {
        if !item.valid(&self.file) {
            return Err(ProjectError::InvalidMetadata);
        }
        let id = self.file.next_id;
        self.file.next_id = id.checked_add(1).ok_or(ProjectError::IdExhausted)?;
        Ok(Edit::Record(id, item))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_ids_links_and_history() {
        let mut p = Project::new(
            Crs::Local {
                name: "site".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let legacy = p.to_json().unwrap();
        for version in 1..=4 {
            let json = legacy.replace(
                "\"schema_version\": 4",
                &format!("\"schema_version\": {version}"),
            );
            assert_eq!(
                Project::from_json(&json).unwrap().to_json().unwrap(),
                legacy
            );
        }
        let note = p
            .execute(Command::Append(Artifact::Note {
                text: "Shade".into(),
            }))
            .unwrap()
            .id;
        let geometry = p
            .execute(Command::Add(Shape::Point {
                at: Point2::default(),
            }))
            .unwrap()
            .id;
        assert!(
            p.execute(Command::Append(Artifact::Detail {
                concept: note,
                material: "ash".into()
            }))
            .is_err()
        );
        let concept = p
            .execute(Command::Append(Artifact::Concept { note, geometry }))
            .unwrap()
            .id;
        assert_eq!((note, geometry, concept), (1, 2, 3));
        assert!(p.execute(Command::Delete(geometry)).is_err());
        let saved = p.to_json().unwrap();
        assert!(Project::from_json(&saved.replace("\"geometry\": 2", "\"geometry\": 1")).is_err());
        assert_eq!(Project::from_json(&saved).unwrap().records(), p.records());
        p.undo().unwrap();
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
        p.undo().unwrap();
        p.execute(Command::Delete(geometry)).unwrap();
        assert_eq!(
            p.execute(Command::Append(Artifact::Sheet {
                note,
                title: "Plan".into()
            }))
            .unwrap()
            .id,
            4
        );
    }
}
