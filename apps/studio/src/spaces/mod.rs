mod document;
use bevy::{input::keyboard::KeyboardInput, prelude::*};
use document::{Document, Space};
use std::path::PathBuf;

#[derive(Resource)]
struct Editor {
    doc: Document,
    path: PathBuf,
    status: String,
    offset: usize,
}
pub fn run(path: PathBuf) -> AppExit {
    let doc = match Document::open(&path) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("Cannot open {}: {e}", path.display());
            return AppExit::error();
        }
    };
    App::new()
        .insert_resource(Editor {
            doc,
            path,
            status: "Ready".into(),
            offset: 0,
        })
        .insert_resource(ClearColor(Color::srgb(0.038, 0.077, 0.075)))
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "landscapethat  /  Studio".into(),
                ..default()
            }),
            ..default()
        }))
        .add_systems(Startup, setup)
        .add_systems(Update, (input, draw).chain())
        .run()
}
#[derive(Component)]
enum Panel {
    Header,
    Body,
    Footer,
}
fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
    for (panel, y, size, color) in [
        (Panel::Header, 22, 22., Color::srgb(0.76, 0.93, 0.57)),
        (Panel::Body, 135, 17., Color::WHITE),
        (Panel::Footer, 455, 16., Color::srgb(0.68, 0.87, 0.85)),
    ] {
        commands.spawn((
            panel,
            Text::new(""),
            TextFont {
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
            Node {
                position_type: PositionType::Absolute,
                left: px(28),
                top: px(y),
                width: percent(94),
                padding: UiRect::all(px(14)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.07, 0.14, 0.14)),
        ));
    }
}
impl Editor {
    fn key(&mut self, key: KeyCode, ctrl: bool, text: Option<&str>) -> Result<String, String> {
        use KeyCode::{
            Backspace, Enter, Escape, F1, F2, F3, KeyO, KeyS, KeyY, KeyZ, NumpadEnter, PageDown,
            PageUp,
        };
        if ctrl {
            match key {
                KeyS => {
                    crate::cad::save_project(&self.doc.model, &self.path)?;
                    return Ok("Saved".into());
                }
                KeyO => {
                    let json = std::fs::read_to_string(&self.path).map_err(|e| e.to_string())?;
                    self.doc.model =
                        project::Project::from_json(&json).map_err(|e| e.to_string())?;
                    self.doc.drafts = default();
                    self.offset = 0;
                    return Ok("Reopened".into());
                }
                KeyZ | KeyY => {
                    let change = if key == KeyZ {
                        self.doc.model.undo()
                    } else {
                        self.doc.model.redo()
                    }
                    .map_err(|e| e.to_string())?;
                    return Ok(change.map_or("No change".into(), |d| format!("History #{}", d.id)));
                }
                _ => return Ok(self.status.clone()),
            }
        }
        match key {
            F1 | F2 | F3 => {
                self.doc.active = match key {
                    F1 => Space::Vision,
                    F2 => Space::Concept,
                    _ => Space::Detail,
                };
                self.offset = 0;
            }
            PageUp => self.offset = self.offset.saturating_sub(10),
            PageDown => {
                if self.offset + 10 < self.doc.rows().len() {
                    self.offset += 10
                }
            }
            Enter | NumpadEnter => return self.doc.submit(),
            Backspace => {
                self.doc.draft().pop();
            }
            Escape => self.doc.draft().clear(),
            _ => {
                if let Some(chars) = text {
                    self.doc
                        .draft()
                        .extend(chars.chars().filter(|c| !c.is_control()));
                }
            }
        }
        Ok(self.status.clone())
    }
}
fn input(
    mut editor: ResMut<Editor>,
    keys: Res<ButtonInput<KeyCode>>,
    mut events: MessageReader<KeyboardInput>,
) {
    let ctrl = keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);
    for event in events.read().filter(|e| e.state.is_pressed()) {
        editor.status = editor
            .key(event.key_code, ctrl, event.text.as_deref())
            .unwrap_or_else(|e| format!("Error: {e}"));
    }
}
fn draw(editor: Res<Editor>, mut panels: Query<(&Panel, &mut Text)>) {
    if !editor.is_changed() {
        return;
    }
    let doc = &editor.doc;
    let help = match doc.active {
        Space::Vision => "Type a note     /     sheet <note ID> <title>",
        Space::Concept => "point <X> <Y>     /     <note ID> <shape ID>",
        Space::Detail => "<concept ID> <material>     /     move <shape ID> <dx> <dy>",
    };
    let rows = doc.rows();
    for (panel, mut text) in &mut panels {
        *text = Text::new(match panel {
            Panel::Header => format!(
                "landscapethat      /      {:?}                          F1 Vision     F2 Concept     F3 Detail\n{help}",
                doc.active
            ),
            Panel::Body => format!(
                "PROJECT    /    {} records     •     Page {}\n\n{}",
                rows.len(),
                editor.offset / 10 + 1,
                rows.iter()
                    .skip(editor.offset)
                    .take(10)
                    .map(|s| s.chars().take(85).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            Panel::Footer => format!(
                "> {}_\n\n{}    /    {}    /    revision {}\nEnter apply     Esc clear     PgUp/PgDn browse     Ctrl/Cmd + S save   O reload   Z undo   Y redo",
                doc.drafts[doc.active as usize],
                editor.status,
                editor.path.display(),
                doc.model.revision()
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn studio_keys_save_and_reload() {
        let path = std::env::temp_dir().join(format!(
            "studio-keys-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut editor = Editor {
            doc: Document::open(&path).unwrap(),
            path,
            status: String::new(),
            offset: 0,
        };
        for (tab, line) in [
            (KeyCode::F1, "Garden"),
            (KeyCode::F1, "sheet 1 Site"),
            (KeyCode::F2, "point 10 5"),
            (KeyCode::F2, "1 3"),
            (KeyCode::F3, "4 stone"),
        ] {
            editor.key(tab, false, None).unwrap();
            editor.key(KeyCode::KeyA, false, Some(line)).unwrap();
            editor.key(KeyCode::Enter, false, None).unwrap();
        }
        let saved = editor.doc.model.to_json().unwrap();
        editor.key(KeyCode::KeyS, true, None).unwrap();
        editor.key(KeyCode::F1, false, None).unwrap();
        editor.key(KeyCode::KeyZ, true, None).unwrap();
        assert_ne!(saved, editor.doc.model.to_json().unwrap());
        editor.key(KeyCode::KeyO, true, None).unwrap();
        assert_eq!(saved, editor.doc.model.to_json().unwrap());
        assert_eq!(editor.doc.active, Space::Vision);
        std::fs::remove_file(editor.path).unwrap();
    }
}
