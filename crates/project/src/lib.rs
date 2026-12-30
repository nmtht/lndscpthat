//! Versioned project model and reversible commands. Renderers consume revisions/deltas, not ECS state.
pub mod dxf;
use geometry::{GeometryError, Point2, Shape, Similarity2};
use serde::{Deserialize, Serialize};
use spatial::LocalFrame;
use std::{collections::BTreeMap, error::Error, fmt};

pub const SCHEMA_VERSION: u32 = 1;
pub type EntityId = u64;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Crs {
    Local { name: String },
    Projected { authority: String, code: String },
}
impl Crs {
    fn valid(&self) -> bool {
        match self {
            Self::Local { name } => !name.trim().is_empty(),
            Self::Projected { authority, code } => {
                !authority.trim().is_empty() && !code.trim().is_empty()
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Metre,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    pub shape: Shape,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFile {
    schema_version: u32,
    units: Unit,
    crs: Crs,
    frame: LocalFrame,
    next_id: EntityId,
    #[serde(deserialize_with = "unique_entities")]
    entities: BTreeMap<EntityId, Entity>,
}
fn unique_entities<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<EntityId, Entity>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<EntityId, Entity>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("unique entity IDs")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((id, e)) = map.next_entry::<EntityId, Entity>()? {
                if out.insert(id, e).is_some() {
                    return Err(serde::de::Error::custom("duplicate entity ID"));
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Unique)
}
#[derive(Debug)]
pub enum ProjectError {
    InvalidGeometry(GeometryError),
    InvalidMetadata,
    UnsupportedVersion(u32),
    Missing(EntityId),
    IdExhausted,
    RevisionExhausted,
    Json(serde_json::Error),
}
impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for ProjectError {}
impl From<GeometryError> for ProjectError {
    fn from(v: GeometryError) -> Self {
        Self::InvalidGeometry(v)
    }
}
impl From<serde_json::Error> for ProjectError {
    fn from(v: serde_json::Error) -> Self {
        Self::Json(v)
    }
}
#[derive(Clone, Debug)]
pub enum Command {
    Add(Shape),
    Replace {
        id: EntityId,
        shape: Shape,
    },
    Transform {
        id: EntityId,
        transform: Similarity2,
    },
    Delete(EntityId),
}
#[derive(Clone, Debug, PartialEq)]
struct Edit {
    id: EntityId,
    before: Option<Entity>,
    after: Option<Entity>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Delta {
    pub revision: u64,
    pub id: EntityId,
    pub entity: Option<Entity>,
}
#[derive(Clone, Debug)]
pub struct Project {
    file: ProjectFile,
    revision: u64,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}
impl Project {
    pub fn new(crs: Crs, origin: Point2) -> Result<Self, ProjectError> {
        let file = ProjectFile {
            schema_version: SCHEMA_VERSION,
            units: Unit::Metre,
            crs,
            frame: LocalFrame { origin },
            next_id: 1,
            entities: BTreeMap::new(),
        };
        Self::from_file(file)
    }
    fn from_file(file: ProjectFile) -> Result<Self, ProjectError> {
        if file.schema_version != SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedVersion(file.schema_version));
        }
        if !file.crs.valid()
            || !file.frame.origin.finite()
            || file.next_id == 0
            || file.entities.contains_key(&0)
            || file
                .entities
                .keys()
                .next_back()
                .is_some_and(|id| *id >= file.next_id)
        {
            return Err(ProjectError::InvalidMetadata);
        }
        for e in file.entities.values() {
            e.shape.validate()?;
        }
        Ok(Self {
            file,
            revision: 0,
            undo: vec![],
            redo: vec![],
        })
    }
    pub fn entities(&self) -> impl Iterator<Item = (EntityId, &Entity)> {
        self.file.entities.iter().map(|(&id, e)| (id, e))
    }
    pub fn shapes(&self) -> impl Iterator<Item = (EntityId, &Shape)> {
        self.entities().map(|(id, e)| (id, &e.shape))
    }
    pub fn get(&self, id: EntityId) -> Option<&Entity> {
        self.file.entities.get(&id)
    }
    pub fn frame(&self) -> LocalFrame {
        self.file.frame
    }
    pub fn crs(&self) -> &Crs {
        &self.file.crs
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn to_json(&self) -> Result<String, ProjectError> {
        Ok(serde_json::to_string_pretty(&self.file)?)
    }
    pub fn from_json(s: &str) -> Result<Self, ProjectError> {
        #[derive(Deserialize)]
        struct Header {
            schema_version: u64,
        }
        let version = serde_json::from_str::<Header>(s)?.schema_version;
        if version != u64::from(SCHEMA_VERSION) {
            return Err(ProjectError::UnsupportedVersion(
                u32::try_from(version).unwrap_or(u32::MAX),
            ));
        }
        Self::from_file(serde_json::from_str(s)?)
    }
    fn next_revision(&self) -> Result<u64, ProjectError> {
        self.revision
            .checked_add(1)
            .ok_or(ProjectError::RevisionExhausted)
    }
    fn apply_edit(&mut self, edit: &Edit, forward: bool, rev: u64) -> Delta {
        let entity = if forward {
            edit.after.clone()
        } else {
            edit.before.clone()
        };
        match &entity {
            Some(e) => {
                self.file.entities.insert(edit.id, e.clone());
            }
            None => {
                self.file.entities.remove(&edit.id);
            }
        }
        self.revision = rev;
        Delta {
            revision: rev,
            id: edit.id,
            entity,
        }
    }
    pub fn execute(&mut self, cmd: Command) -> Result<Delta, ProjectError> {
        let rev = self.next_revision()?;
        let edit = match cmd {
            Command::Add(shape) => {
                shape.validate()?;
                let id = self.file.next_id;
                self.file.next_id = id.checked_add(1).ok_or(ProjectError::IdExhausted)?;
                Edit {
                    id,
                    before: None,
                    after: Some(Entity { shape }),
                }
            }
            Command::Replace { id, shape } => {
                shape.validate()?;
                let before = self.get(id).cloned().ok_or(ProjectError::Missing(id))?;
                Edit {
                    id,
                    before: Some(before),
                    after: Some(Entity { shape }),
                }
            }
            Command::Transform { id, transform } => {
                let before = self.get(id).cloned().ok_or(ProjectError::Missing(id))?;
                let shape = before.shape.transformed(transform)?;
                Edit {
                    id,
                    before: Some(before),
                    after: Some(Entity { shape }),
                }
            }
            Command::Delete(id) => {
                let before = self.get(id).cloned().ok_or(ProjectError::Missing(id))?;
                Edit {
                    id,
                    before: Some(before),
                    after: None,
                }
            }
        };
        let delta = self.apply_edit(&edit, true, rev);
        self.undo.push(edit);
        self.redo.clear();
        Ok(delta)
    }
    pub fn undo(&mut self) -> Result<Option<Delta>, ProjectError> {
        if self.undo.is_empty() {
            return Ok(None);
        }
        let rev = self.next_revision()?;
        let edit = self.undo.pop().unwrap();
        let delta = self.apply_edit(&edit, false, rev);
        self.redo.push(edit);
        Ok(Some(delta))
    }
    pub fn redo(&mut self) -> Result<Option<Delta>, ProjectError> {
        if self.redo.is_empty() {
            return Ok(None);
        }
        let rev = self.next_revision()?;
        let edit = self.redo.pop().unwrap();
        let delta = self.apply_edit(&edit, true, rev);
        self.undo.push(edit);
        Ok(Some(delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        Project::new(
            Crs::Projected {
                authority: "EPSG".into(),
                code: "32638".into(),
            },
            Point2::new(500_000.0, 6_000_000.0),
        )
        .unwrap()
    }
    fn point(x: f64) -> Shape {
        Shape::Point {
            at: Point2::new(x, 6_000_000.0),
        }
    }
    #[test]
    fn stable_ids_and_roundtrip() {
        let mut p = project();
        let a = p.execute(Command::Add(point(500_000.0))).unwrap().id;
        p.execute(Command::Transform {
            id: a,
            transform: Similarity2::translation(0.001, 2.0),
        })
        .unwrap();
        let moved = p.get(a).cloned();
        p.undo().unwrap();
        assert_ne!(p.get(a).cloned(), moved);
        p.redo().unwrap();
        assert_eq!(p.get(a).cloned(), moved);
        let mut q = Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(q.file, p.file);
        assert!(q.execute(Command::Add(point(500_010.0))).unwrap().id > a);
        assert!(p.revision() > 0);
    }
    #[test]
    fn history_invalid_edit_atomic() {
        let mut p = project();
        let a = p.execute(Command::Add(point(500_000.0))).unwrap().id;
        let rev = p.revision();
        assert!(
            p.execute(Command::Replace {
                id: a,
                shape: Shape::Point {
                    at: Point2::new(f64::NAN, 0.0)
                }
            })
            .is_err()
        );
        assert_eq!(p.revision(), rev);
        p.undo().unwrap();
        let b = p.execute(Command::Add(point(500_001.0))).unwrap().id;
        assert!(b > a);
        assert!(p.redo().unwrap().is_none());
    }
    #[test]
    fn reject_unknown_version() {
        let mut p: serde_json::Value = serde_json::from_str(&project().to_json().unwrap()).unwrap();
        p["schema_version"] = 2.into();
        assert!(matches!(
            Project::from_json(&p.to_string()),
            Err(ProjectError::UnsupportedVersion(2))
        ));
    }
}
