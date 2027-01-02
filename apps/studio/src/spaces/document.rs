use geometry::{Point2, Shape, Similarity2};
use project::{Artifact, Command, Crs, Project};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Space {
    Vision,
    Concept,
    Detail,
}
pub struct Document {
    pub model: Project,
    pub active: Space,
    pub drafts: [String; 3],
}
impl Document {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            model: Project::new(
                Crs::Local {
                    name: "Local metres".into(),
                },
                Point2::default(),
            )
            .map_err(|e| e.to_string())?,
            active: Space::Vision,
            drafts: Default::default(),
        })
    }
    /// Explicit previous-generation constructor retained for P3 regression tests.
    #[cfg(test)]
    pub fn new_v3() -> Result<Self, String> {
        Ok(Self {
            model: Project::new_v3(
                Crs::Local {
                    name: "Local metres".into(),
                },
                Point2::default(),
            )
            .map_err(|e| e.to_string())?,
            active: Space::Vision,
            drafts: Default::default(),
        })
    }
    /// The native editor creates new P5 documents; legacy constructors and
    /// opening an existing project retain their original wire schema.
    #[cfg(test)]
    pub fn new_v5() -> Result<Self, String> {
        Ok(Self {
            model: Project::new_v5(
                Crs::Local {
                    name: "Local metres".into(),
                },
                Point2::default(),
            )
            .map_err(|e| e.to_string())?,
            active: Space::Vision,
            drafts: Default::default(),
        })
    }
    /// New native documents use P6; opening existing projects preserves their wire schema.
    pub fn new_v6() -> Result<Self, String> {
        Ok(Self {
            model: Project::new_v6(
                Crs::Local {
                    name: "Local metres".into(),
                },
                Point2::default(),
            )
            .map_err(|e| e.to_string())?,
            active: Space::Vision,
            drafts: Default::default(),
        })
    }
    pub fn open_native(path: &Path) -> Result<Self, String> {
        match std::fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::new_v6(),
            Err(e) => Err(e.to_string()),
            Ok(_) => Self::open(path),
        }
    }
    pub fn open(path: &Path) -> Result<Self, String> {
        let model = match std::fs::read_to_string(path) {
            Ok(data) => Project::from_json(&data).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::new(),
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            model,
            active: Space::Vision,
            drafts: Default::default(),
        })
    }
    pub fn draft(&mut self) -> &mut String {
        &mut self.drafts[self.active as usize]
    }
    pub fn submit(&mut self) -> Result<String, String> {
        let line = self.drafts[self.active as usize].trim();
        let mut parts = line.split_whitespace();
        let number = |v: Option<&str>| {
            v.ok_or("Не указан идентификатор")?
                .parse::<u64>()
                .map_err(|_| "Неверный идентификатор")
        };
        let meters = |v: Option<&str>| {
            v.ok_or("Не указана координата")?
                .parse::<f64>()
                .map_err(|_| "Неверное значение в метрах")
        };
        let cmd = match self.active {
            Space::Vision if line.starts_with("sheet ") => {
                parts.next();
                Command::Append(Artifact::Sheet {
                    note: number(parts.next())?,
                    title: parts.collect::<Vec<_>>().join(" "),
                })
            }
            Space::Vision => Command::Append(Artifact::Note { text: line.into() }),
            Space::Concept => {
                let first = parts.next();
                let c = if first == Some("point") {
                    let at = crate::cad::precision::coordinate(
                        line.strip_prefix("point").unwrap_or_default(),
                        self.model.frame().origin,
                    )?;
                    parts.by_ref().for_each(drop);
                    Command::Add(Shape::Point { at })
                } else {
                    Command::Append(Artifact::Concept {
                        note: number(first)?,
                        geometry: number(parts.next())?,
                    })
                };
                if parts.next().is_some() {
                    return Err("Лишний параметр".into());
                }
                c
            }
            Space::Detail => {
                let first = parts.next();
                if first == Some("move") {
                    let id = number(parts.next())?;
                    let transform =
                        Similarity2::translation(meters(parts.next())?, meters(parts.next())?);
                    if parts.next().is_some() {
                        return Err("Лишний параметр".into());
                    }
                    Command::Transform { id, transform }
                } else {
                    Command::Append(Artifact::Detail {
                        concept: number(first)?,
                        material: parts.collect::<Vec<_>>().join(" "),
                    })
                }
            }
        };
        let delta = self.model.execute(cmd).map_err(|e| {
            eprintln!("Document edit: {e}");
            "Не удалось изменить проект: проверьте параметры.".to_owned()
        })?;
        self.draft().clear();
        Ok(format!("Обновлено: №{}", delta.id))
    }
    pub fn rows(&self) -> Vec<String> {
        let mut rows = vec![];
        for (id, item) in self.model.records() {
            let label = match item {
                Artifact::Note { text } if self.active != Space::Detail => {
                    format!("Заметка   {text}")
                }
                Artifact::Sheet { note, title } if self.active == Space::Vision => {
                    format!("Лист {title} ← заметка №{note}")
                }
                Artifact::Concept { note, geometry } => {
                    format!("Концепция: заметка №{note} → объект №{geometry}")
                }
                Artifact::Detail { concept, material } if self.active == Space::Detail => {
                    format!("Материал {material} ← идея №{concept}")
                }
                _ => continue,
            };
            rows.push(format!("#{id}     {label}"));
        }
        if self.active != Space::Vision {
            for (id, shape) in self.model.shapes() {
                let label = match shape {
                    Shape::Point { at } => format!("Точка X {}    Y {} м", at.x, at.y),
                    Shape::Polyline { vertices } => {
                        format!("Полилиния · {} вершин", vertices.len())
                    }
                    Shape::Polygon { .. } => {
                        format!("Полигон · {:.2} м²", shape.area().unwrap_or_default())
                    }
                    Shape::Arc { radius, .. } => format!("Дуга · R {radius} м"),
                };
                rows.push(format!("#{id}     {label}"));
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let path = std::env::temp_dir().join(format!("spaces-{}.json", std::process::id()));
        let mut doc = Document::open(&path).unwrap();
        for (space, line) in [
            (Space::Vision, "Courtyard"),
            (Space::Vision, "sheet 1 Plan"),
            (Space::Concept, "point 3 5"),
            (Space::Concept, "1 3"),
            (Space::Detail, "4 granite"),
            (Space::Detail, "move 3 1 -2"),
        ] {
            doc.active = space;
            *doc.draft() = line.into();
            doc.submit().unwrap();
        }
        assert!(doc.rows().join(" ").contains("X 4    Y 3"));
        let json = doc.model.to_json().unwrap();
        doc.active = Space::Vision;
        assert_eq!(doc.model.revision(), 6);
        doc.model.undo().unwrap();
        doc.model.redo().unwrap();
        assert_eq!(doc.model.to_json().unwrap(), json);
        let mut f = std::fs::File::create_new(&path).unwrap();
        std::io::Write::write_all(&mut f, json.as_bytes()).unwrap();
        drop(f);
        assert_eq!(
            Document::open(&path).unwrap().model.to_json().unwrap(),
            json
        );
        std::fs::remove_file(path).unwrap();
    }
}
