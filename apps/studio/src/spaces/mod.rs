mod asset_editor;
pub(crate) mod benchmark;
mod catalog_editor;
mod command_palette;
mod concept_pattern;
mod contour_edit;
mod detail_qa;
mod detail_scene;
mod document;
mod graph_editor;
mod guided_editor;
mod navigation;
mod paving_edit;
mod project_session;
mod source_workspace;
mod vision_media;
mod visual;
mod visual_ui;
use bevy::{
    app::ScheduleRunnerPlugin,
    camera::RenderTarget,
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
    load_epoch: u64,
    native: bool,
}
#[derive(Resource, Clone, Copy, PartialEq, Eq)]
pub enum DemoMode {
    Native,
    Legacy,
    Visual,
    Sources,
    Dwg,
    Site,
    Catalog,
    DesignGraph,
    PatternGraph,
    OrganicGraph,
    Dense,
    DenseStress,
    DetailQa,
}
const PATTERN_CAPTURES: [&str; 18] = [
    "gallery",
    "zones-voronoi",
    "zones-hex",
    "zones-grid",
    "zones-brick",
    "zones-triangle",
    "paths-voronoi",
    "paths-hex",
    "paths-triangle",
    "paths-chladni",
    "paths-noise",
    "paths-wave",
    "paths-radial",
    "paths-rings",
    "paths-branching",
    "paths-setback",
    "applied",
    "detail3d",
];
const ORGANIC_CAPTURES: [&str; 7] = [
    "gallery",
    "flow-islands",
    "branching-veins",
    "meadow-pods",
    "seed-variant",
    "applied",
    "detail3d",
];
pub fn run_home() -> AppExit {
    run_internal(PathBuf::from("project.lndscp.json"), DemoMode::Native, true)
}
pub fn run(path: PathBuf, mode: DemoMode) -> AppExit {
    run_internal(path, mode, false)
}
pub fn run_detail_qa(plan: PathBuf, output: PathBuf) -> AppExit {
    match detail_qa::Qa::read(&plan, &output) {
        Ok(qa) => run_internal_with_qa(output, DemoMode::DetailQa, false, Some(qa)),
        Err(problem) => {
            eprintln!("Detail QA: {problem}");
            AppExit::error()
        }
    }
}
fn run_internal(path: PathBuf, mode: DemoMode, home: bool) -> AppExit {
    run_internal_with_qa(path, mode, home, None)
}
fn run_internal_with_qa(
    path: PathBuf,
    mode: DemoMode,
    home: bool,
    qa: Option<detail_qa::Qa>,
) -> AppExit {
    if mode == DemoMode::OrganicGraph
        && (path.exists()
            || path.with_extension("seed.json").exists()
            || path.with_extension("previews.jsonl").exists()
            || ORGANIC_CAPTURES
                .iter()
                .any(|n| path.with_extension(format!("{n}.png")).exists()))
    {
        eprintln!(
            "Диагностика биопотока: выберите новый путь; существующие файлы не перезаписываются."
        );
        return AppExit::error();
    }

    if mode == DemoMode::PatternGraph
        && (path.exists()
            || path.with_extension("seed.json").exists()
            || PATTERN_CAPTURES
                .iter()
                .any(|name| path.with_extension(format!("{name}.png")).exists()))
    {
        eprintln!(
            "Диагностика узоров: выберите новый путь; существующие файлы не перезаписываются."
        );
        return AppExit::error();
    }

    if mode == DemoMode::Catalog
        && (path.exists()
            || [
                "schedule.csv",
                "plant-card.png",
                "plant-passport.png",
                "paving-layers.png",
                "paving-quantities.png",
            ]
            .iter()
            .any(|suffix| path.with_extension(suffix).exists()))
    {
        eprintln!(
            "Диагностика каталога: выберите новый путь; существующие файлы не перезаписываются."
        );
        return AppExit::error();
    }
    if mode == DemoMode::DesignGraph
        && (path.exists()
            || [
                "seed.json",
                "graph.png",
                "preview.png",
                "paving-graph.png",
                "detail.png",
                "detail3d.png",
            ]
            .iter()
            .any(|suffix| path.with_extension(suffix).exists()))
    {
        eprintln!(
            "Диагностика графа: выберите новый путь; существующие файлы не перезаписываются."
        );
        return AppExit::error();
    }
    let demo = mode != DemoMode::Native;
    let doc = match if let Some(qa) = qa.as_ref() {
        Document::open(&qa.source)
    } else if demo || home {
        Document::new()
    } else {
        Document::open_native(&path)
    } {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("Не удалось открыть {}: {e}", path.display());
            return AppExit::error();
        }
    };
    let mut state = visual::State::default();
    if !demo || mode == DemoMode::DetailQa {
        state.shared_scene = true;
        state.scene_primary = true;
        state.detail_3d = true;
        state.session = project_session::Session::start(home, &path, doc.model.history_token());
    }
    let mut app = App::new();
    app.insert_resource(Editor {
        doc,
        path,
        status: "Готово".into(),
        offset: 0,
        load_epoch: 0,
        native: !demo || mode == DemoMode::DetailQa,
    })
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(mode)
    .insert_resource(state);
    if let Some(qa) = qa {
        app.insert_resource(qa);
    }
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
            close_when_requested: false,
            primary_window: Some(Window {
                title: "landscapethat / Студия".into(),
                resolution: bevy::window::WindowResolution::new(1440, 900),
                resize_constraints: bevy::window::WindowResizeConstraints {
                    min_width: 1024.,
                    min_height: 640.,
                    ..default()
                },
                ..default()
            }),
            ..default()
        }));
    }
    crate::grove::install_project_environment(&mut app, detail_scene::LAYER, demo);
    if matches!(
        mode,
        DemoMode::Site
            | DemoMode::Dense
            | DemoMode::DenseStress
            | DemoMode::DesignGraph
            | DemoMode::PatternGraph
            | DemoMode::OrganicGraph
    ) || (mode == DemoMode::Visual && std::env::var("PROJECT_WEATHER_QA").as_deref() == Ok("1"))
    {
        app.add_systems(
            Update,
            detail_scene::verify_project_render.after(crate::grove::EnvironmentStage),
        );
    }
    app.add_systems(
        Startup,
        (
            setup,
            detail_scene::setup,
            detail_scene::asset_runtime::setup,
        ),
    )
    .add_systems(
        Update,
        (
            visual::input,
            demo_tick,
            detail_qa::tick,
            detail_scene::resize_native,
            detail_scene::asset_runtime::sync,
            detail_scene::update.before(crate::grove::EnvironmentStage),
            detail_scene::asset_runtime::update_placed,
            detail_scene::living_render::update,
            detail_scene::hardscape_render::update,
            detail_scene::asset_runtime::update_preview,
            visual_ui::draw,
            detail_scene::asset_runtime::native_witness,
            detail_scene::hardscape_render::native_witness,
            detail_scene::living_render::native_witness,
        )
            .chain(),
    )
    .run()
}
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
    mode: Res<DemoMode>,
    mut state: ResMut<visual::State>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(mut cap) = capture else {
        return;
    };
    if *mode == DemoMode::DetailQa {
        return;
    }
    if !cap.seeded {
        let result = if *mode == DemoMode::OrganicGraph {
            visual::seed_organic_graph(
                &mut editor,
                &mut state,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            )
        } else if *mode == DemoMode::PatternGraph {
            visual::seed_pattern_graph(
                &mut editor,
                &mut state,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            )
        } else if *mode == DemoMode::DesignGraph {
            visual::seed_design_graph(
                &mut editor,
                &mut state,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            )
        } else if *mode == DemoMode::Catalog {
            visual::seed_catalog(
                &mut editor,
                &mut state,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            )
        } else if *mode == DemoMode::Site {
            visual::seed_site(
                &mut editor,
                &mut state,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            )
        } else if matches!(*mode, DemoMode::Dense | DemoMode::DenseStress) {
            (|| -> Result<(), String> {
                editor.doc.model =
                    detail_scene::dense_project(if *mode == DemoMode::Dense { 30. } else { 100. })?;
                let saved = editor.doc.model.to_json().map_err(|e| e.to_string())?;
                editor.key(KeyCode::KeyS, true, None)?;
                editor.key(KeyCode::KeyO, true, None)?;
                if editor.doc.model.to_json().map_err(|e| e.to_string())? != saved {
                    return Err("Данные участка изменились при открытии".into());
                }
                Ok(())
            })()
        } else if *mode == DemoMode::Dwg {
            visual::seed_dwg(
                &mut editor,
                &mut state,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            )
        } else if *mode == DemoMode::Sources {
            visual::seed_sources(
                &mut editor,
                &mut state,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            )
        } else if *mode == DemoMode::Visual {
            visual::seed(
                &mut editor,
                &mut state,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            )
        } else {
            (|| -> Result<(), String> {
                for (tab, line) in [
                    (KeyCode::F1, "Теневой сад"),
                    (KeyCode::F1, "sheet 1 Участок"),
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
                    return Err("Несовпадение проекта после открытия".into());
                }
                Ok(())
            })()
        };
        if let Err(e) = result {
            eprintln!("Ошибка демонстрации: {e}");
            exit.write(AppExit::error());
            return;
        }
        cap.seeded = true;
    }
    let qa_weather =
        *mode == DemoMode::Visual && std::env::var("PROJECT_WEATHER_QA").as_deref() == Ok("1");
    let dense = matches!(*mode, DemoMode::Dense | DemoMode::DenseStress);
    let phases = if dense {
        6
    } else if *mode == DemoMode::OrganicGraph {
        ORGANIC_CAPTURES.len()
    } else if *mode == DemoMode::PatternGraph {
        PATTERN_CAPTURES.len()
    } else if *mode == DemoMode::DesignGraph {
        5
    } else if *mode == DemoMode::Catalog {
        4
    } else if qa_weather {
        8
    } else if *mode == DemoMode::Site {
        5
    } else if *mode == DemoMode::Visual {
        6
    } else {
        3
    };
    if cap.phase >= phases {
        println!("Сохранено проверенных кадров: {phases}");
        exit.write(AppExit::Success);
        return;
    }
    if cap.waiting {
        cap.waited += 1;
        if cap.waited > 160 {
            eprintln!("Превышено время ожидания кадра");
            exit.write(AppExit::error());
        }
        return;
    }
    let (tab, label) = if dense {
        [
            (KeyCode::F2, "concept"),
            (KeyCode::F3, "detail"),
            (KeyCode::F3, "detail3d-summer"),
            (KeyCode::F3, "detail3d-winter"),
            (KeyCode::F3, "detail3d-rain"),
            (KeyCode::F3, "detail-return"),
        ][cap.phase]
    } else if *mode == DemoMode::OrganicGraph {
        (
            if cap.phase == 6 {
                KeyCode::F3
            } else {
                KeyCode::F2
            },
            ORGANIC_CAPTURES[cap.phase],
        )
    } else if *mode == DemoMode::PatternGraph {
        (
            if cap.phase == 17 {
                KeyCode::F3
            } else {
                KeyCode::F2
            },
            PATTERN_CAPTURES[cap.phase],
        )
    } else if *mode == DemoMode::DesignGraph {
        [
            (KeyCode::F2, "graph"),
            (KeyCode::F2, "preview"),
            (KeyCode::F2, "paving-graph"),
            (KeyCode::F3, "detail"),
            (KeyCode::F3, "detail3d"),
        ][cap.phase]
    } else if *mode == DemoMode::Catalog {
        [
            (KeyCode::F3, "plant-card"),
            (KeyCode::F3, "plant-passport"),
            (KeyCode::F3, "paving-layers"),
            (KeyCode::F3, "paving-quantities"),
        ][cap.phase]
    } else if *mode == DemoMode::Site {
        [
            (KeyCode::F1, "source"),
            (KeyCode::F2, "concept"),
            (KeyCode::F3, "detail"),
            (KeyCode::F3, "detail3d"),
            (KeyCode::F3, "detail-return"),
        ][cap.phase]
    } else if *mode == DemoMode::Dwg {
        [
            (KeyCode::F1, "source"),
            (KeyCode::F2, "concept"),
            (KeyCode::F3, "detail"),
        ][cap.phase]
    } else if *mode == DemoMode::Sources {
        [
            (KeyCode::F1, "geographic"),
            (KeyCode::F1, "projected"),
            (KeyCode::F2, "overlay"),
        ][cap.phase]
    } else {
        [
            (KeyCode::F1, "vision"),
            (KeyCode::F2, "concept"),
            (KeyCode::F3, "detail"),
            (KeyCode::F3, "detail3d-young"),
            (KeyCode::F3, "detail3d-mature"),
            (KeyCode::F3, "detail-return"),
            (KeyCode::F3, "detail3d-winter"),
            (KeyCode::F3, "detail3d-rain"),
        ][cap.phase]
    };
    if cap.ticks == 0 {
        if let Err(e) = editor.key(tab, false, None) {
            eprintln!("{e}");
            exit.write(AppExit::error());
            return;
        }
        state.fit(
            &editor.doc.model,
            editor.doc.active,
            visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
        );
        if *mode == DemoMode::OrganicGraph {
            if let Err(error) = visual::organic_capture_phase(
                &mut editor,
                &mut state,
                cap.phase,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            ) {
                eprintln!("Ошибка биопотока: {error}");
                exit.write(AppExit::error());
                return;
            }
        } else if *mode == DemoMode::PatternGraph {
            if let Err(error) = visual::pattern_capture_phase(
                &mut editor,
                &mut state,
                cap.phase,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            ) {
                eprintln!("Ошибка узора: {error}");
                exit.write(AppExit::error());
                return;
            }
        } else if *mode == DemoMode::DesignGraph {
            if let Err(error) = visual::design_capture_phase(
                &mut editor,
                &mut state,
                cap.phase,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            ) {
                eprintln!("Ошибка графа: {error}");
                exit.write(AppExit::error());
                return;
            }
        } else if *mode == DemoMode::Catalog {
            if let Err(error) = visual::catalog_capture_phase(
                &mut editor,
                &mut state,
                cap.phase,
                visual::Layout::new(Vec2::new(1280., 800.)).canvas.size(),
            ) {
                eprintln!("Ошибка каталога: {error}");
                exit.write(AppExit::error());
                return;
            }
        } else if *mode == DemoMode::Site {
            let size = visual::Layout::new(Vec2::new(1280., 800.)).canvas.size();
            state.source.open = cap.phase == 0;
            state.source.setup_open = cap.phase == 0;
            state.source.native_page = 0;
            if cap.phase == 0 {
                state.source.selected = Some(1);
                state.source.fit(&editor.doc.model, size);
            }
            if cap.phase == 3 {
                state.detail_focus = None;
                state.detail_focus_epoch = state.detail_focus_epoch.wrapping_add(1);
                state.detail_distance = 1.;
                state.detail_age = 1.;
            }
        } else if *mode == DemoMode::Dwg {
            let size = visual::Layout::new(Vec2::new(1280., 800.)).canvas.size();
            state.source.open = cap.phase == 0;
            if cap.phase == 0 {
                state.source.selected = Some(1);
                state.source.fit(&editor.doc.model, size);
            }
            editor.status = "DWG · исходник и выгрузка без изменений проверены".into();
        } else if *mode == DemoMode::Sources {
            let size = visual::Layout::new(Vec2::new(1280., 800.)).canvas.size();
            state.source.open = cap.phase < 2;
            if cap.phase < 2 {
                state.source.selected = Some(if cap.phase == 0 { 1 } else { 2 });
                state.source.fit(&editor.doc.model, size);
            }
            editor.status = "Исходные данные · экспорт без изменений проверен".into();
        }
        state.detail_3d = (*mode == DemoMode::Visual && matches!(cap.phase, 3 | 4 | 6 | 7))
            || (*mode == DemoMode::Site && cap.phase == 3)
            || (dense && matches!(cap.phase, 2..=4))
            || (*mode == DemoMode::DesignGraph && cap.phase == 4)
            || (*mode == DemoMode::PatternGraph && cap.phase == 17)
            || (*mode == DemoMode::OrganicGraph && cap.phase == 6);
        if dense {
            state.detail_focus = None;
            state.detail_focus_epoch = state.detail_focus_epoch.wrapping_add(1);
            state.detail_camera_preset = if cap.phase == 2 || cap.phase == 3 {
                1
            } else if cap.phase == 4 {
                2
            } else {
                0
            };
        }
        if *mode == DemoMode::Visual && matches!(cap.phase, 3 | 6 | 7) {
            state.detail_focus = if cap.phase == 3 {
                state.choice_record(Space::Detail)
            } else {
                None
            };
            state.detail_focus_epoch = state.detail_focus_epoch.wrapping_add(1);
        }
        state.detail_age = if *mode == DemoMode::Visual && cap.phase == 3 {
            0.
        } else {
            1.
        };
        state.detail_environment = match cap.phase {
            6 => crate::grove::Environment {
                season: 18,
                minutes: 720,
                weather: 4,
                ..default()
            },
            7 => crate::grove::Environment {
                season: 175,
                minutes: 840,
                weather: 3,
                ..default()
            },
            _ => default(),
        };
        if *mode == DemoMode::OrganicGraph {
            state.detail_environment = default();
        }
        if dense {
            state.detail_environment = match cap.phase {
                3 => crate::grove::Environment {
                    season: 18,
                    minutes: 720,
                    weather: 4,
                    ..default()
                },
                4 => crate::grove::Environment {
                    season: 175,
                    minutes: 840,
                    weather: 3,
                    ..default()
                },
                _ => default(),
            };
            editor.status =
                "Плотный участок · растения и площадные покрытия из единого проекта".into();
        } else if *mode == DemoMode::Site {
            editor.status = "DWG → рельеф → дорожка и реальные растения · единый проект".into();
        } else if !matches!(
            *mode,
            DemoMode::Sources | DemoMode::Dwg | DemoMode::PatternGraph | DemoMode::OrganicGraph
        ) {
            editor.status = "Общий проект · сохранение и чтение проверены".into();
        }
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
                        println!("Сохранено: {}", path.display());
                        c.phase += 1;
                        c.ticks = 0;
                        c.waiting = false;
                    }
                    Err(e) => {
                        eprintln!("Ошибка захвата кадра: {e}");
                        exit.write(AppExit::error());
                    }
                }
            },
        );
    }
}

fn setup(
    mut commands: Commands,
    mode: Res<DemoMode>,
    mut images: ResMut<Assets<Image>>,
    mut fonts: ResMut<Assets<Font>>,
) {
    let mut camera = commands.spawn((Camera2d, IsDefaultUiCamera));
    if *mode != DemoMode::Native {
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
    visual_ui::setup_font(&mut commands, &mut fonts);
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
                    crate::cad::save_project(&self.doc.model, &self.path).map_err(|e| {
                        eprintln!("Save: {e}");
                        "Не удалось сохранить проект. Проверьте путь и права доступа.".to_owned()
                    })?;
                    return Ok("Сохранено".into());
                }
                KeyO => {
                    self.load_epoch = self.load_epoch.wrapping_add(1);
                    let json = std::fs::read_to_string(&self.path).map_err(|e| {
                        eprintln!("Open: {e}");
                        "Не удалось прочитать файл проекта.".to_owned()
                    })?;
                    self.doc.model = project::Project::from_json(&json).map_err(|e| {
                        eprintln!("Project decode: {e}");
                        "Не удалось открыть: неверный или неподдерживаемый формат проекта."
                            .to_owned()
                    })?;
                    self.doc.drafts = default();
                    self.offset = 0;
                    return Ok("Проект открыт".into());
                }
                KeyZ | KeyY => {
                    let change = if key == KeyZ {
                        self.doc.model.undo()
                    } else {
                        self.doc.model.redo()
                    }
                    .map_err(|e| {
                        eprintln!("History: {e}");
                        "Не удалось изменить историю проекта.".to_owned()
                    })?;
                    return Ok(change.map_or("Нет изменений".into(), |d| {
                        format!("История №{}", d.id)
                    }));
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
            load_epoch: 0,
            native: false,
        };
        for (tab, line) in [
            (KeyCode::F1, "Garden"),
            (KeyCode::F1, "sheet 1 Участок"),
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
