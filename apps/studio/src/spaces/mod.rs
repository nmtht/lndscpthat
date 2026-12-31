mod document;
use bevy::{
    app::ScheduleRunnerPlugin,
    camera::RenderTarget,
    input::keyboard::KeyboardInput,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};
use document::{Document, Space};
use std::path::PathBuf;

#[derive(Resource)]
struct Editor {
    doc: Document,
    path: PathBuf,
    status: String,
    offset: usize,
}
pub fn run(path: PathBuf, demo: bool) -> AppExit {
    let doc = match if demo {
        Document::new()
    } else {
        Document::open(&path)
    } {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("Cannot open {}: {e}", path.display());
            return AppExit::error();
        }
    };
    let mut app = App::new();
    app.insert_resource(Editor {
        doc,
        path,
        status: "Ready".into(),
        offset: 0,
    })
    .insert_resource(ClearColor(Color::srgb(0.038, 0.077, 0.075)))
    .insert_resource(DemoMode(demo));
    if demo {
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO));
    } else {
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "landscapethat  /  Studio".into(),
                ..default()
            }),
            ..default()
        }));
    }
    app.add_systems(Startup, setup)
        .add_systems(Update, (input, demo_tick, draw).chain())
        .run()
}
#[derive(Resource)]
struct DemoMode(bool);
#[derive(Resource)]
struct Capture {
    target: Handle<Image>,
    phase: usize,
    ticks: u32,
    waited: u32,
    seeded: bool,
    waiting: bool,
}
fn demo_tick(
    mut cmd: Commands,
    mut editor: ResMut<Editor>,
    capture: Option<ResMut<Capture>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(mut cap) = capture else {
        return;
    };
    if !cap.seeded {
        let result = (|| -> Result<(), String> {
            for (tab, line) in [
                (KeyCode::F1, "Shade Garden"),
                (KeyCode::F1, "sheet 1 Site"),
                (KeyCode::F2, "point 10m;5000mm"),
                (KeyCode::F2, "1 3"),
                (KeyCode::F3, "4 granite"),
                (KeyCode::F3, "move 3 2.5 0"),
            ] {
                editor.key(tab, false, None)?;
                editor.key(KeyCode::KeyA, false, Some(line))?;
                editor.key(KeyCode::Enter, false, None)?;
            }
            let saved = editor.doc.model.to_json().map_err(|e| e.to_string())?;
            editor.key(KeyCode::KeyS, true, None)?;
            editor.key(KeyCode::KeyZ, true, None)?;
            editor.key(KeyCode::KeyO, true, None)?;
            if editor.doc.model.to_json().map_err(|e| e.to_string())? != saved {
                return Err("Workspace reload mismatch".into());
            }
            Ok(())
        })();
        if let Err(e) = result {
            eprintln!("Spaces demo: {e}");
            exit.write(AppExit::error());
            return;
        }
        cap.seeded = true;
    }
    if cap.phase >= 3 {
        println!("Spaces demo saved three verified UI captures");
        exit.write(AppExit::Success);
        return;
    }
    if cap.waiting {
        cap.waited += 1;
        if cap.waited > 160 {
            eprintln!("Spaces capture timed out");
            exit.write(AppExit::error());
        }
        return;
    }
    let (tab, label) = [
        (KeyCode::F1, "vision"),
        (KeyCode::F2, "concept"),
        (KeyCode::F3, "detail"),
    ][cap.phase];
    if cap.ticks == 0 {
        if let Err(e) = editor.key(tab, false, None) {
            eprintln!("{e}");
            exit.write(AppExit::error());
            return;
        }
        editor.status = "Shared project | save/reopen verified".into();
    }
    cap.ticks += 1;
    if cap.ticks >= 20 {
        cap.waiting = true;
        cap.waited = 0;
        let path = editor.path.with_extension(format!("{label}.png"));
        cmd.spawn(Screenshot::image(cap.target.clone())).observe(
            move |shot: On<ScreenshotCaptured>,
                  mut c: ResMut<Capture>,
                  mut exit: MessageWriter<AppExit>| {
                match shot
                    .image
                    .clone()
                    .try_into_dynamic()
                    .map_err(|e| e.to_string())
                    .and_then(|i| i.save(&path).map_err(|e| e.to_string()))
                {
                    Ok(()) => {
                        println!("Saved {}", path.display());
                        c.phase += 1;
                        c.ticks = 0;
                        c.waiting = false;
                    }
                    Err(e) => {
                        eprintln!("Spaces screenshot failed: {e}");
                        exit.write(AppExit::error());
                    }
                }
            },
        );
    }
}

#[derive(Component, Clone, Copy)]
enum Panel {
    Header,
    Body,
    Footer,
}
fn setup(mut commands: Commands, mode: Res<DemoMode>, mut images: ResMut<Assets<Image>>) {
    let mut camera = commands.spawn((Camera2d, IsDefaultUiCamera));
    // Explicit target is required for the image-backed headless UI as well as native windows.
    let camera_id = camera.id();
    if mode.0 {
        let target = images.add(Image::new_target_texture(
            1280,
            800,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        camera.insert(RenderTarget::Image(target.clone().into()));
        commands.insert_resource(Capture {
            target,
            phase: 0,
            ticks: 0,
            waited: 0,
            seeded: false,
            waiting: false,
        });
    }
    for (panel, y, size, color) in [
        (Panel::Header, 22, 22., Color::srgb(0.76, 0.93, 0.57)),
        (Panel::Body, 135, 17., Color::WHITE),
        (Panel::Footer, 455, 16., Color::srgb(0.68, 0.87, 0.85)),
    ] {
        commands.spawn((
            panel,
            UiTargetCamera(camera_id),
            Text::new(""),
            TextFont {
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
            Node {
                position_type: PositionType::Absolute,
                left: px(28),
                top: if matches!(panel, Panel::Footer) {
                    Val::Auto
                } else {
                    px(y)
                },
                bottom: if matches!(panel, Panel::Footer) {
                    px(22)
                } else {
                    Val::Auto
                },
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
        Space::Concept => "point X;Y (m/mm)   /   <note ID> <shape ID>",
        Space::Detail => "<concept ID> <material>     /     move <shape ID> <dx> <dy>",
    };
    let rows = doc.rows();
    for (panel, mut text) in &mut panels {
        *text = Text::new(match panel {
            Panel::Header => format!(
                "landscapethat  /  {:?}    |    F1 Vision  F2 Concept  F3 Detail\n{help}",
                doc.active
            ),
            Panel::Body => format!(
                "PROJECT    /    {} records     |     Page {}\n\n{}",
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
                editor
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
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
