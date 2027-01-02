mod cad;
mod exchange_cli;
mod grove;
mod landscape;
mod spaces;
mod ui_font;
use bevy::{
    app::ScheduleRunnerPlugin,
    prelude::*,
    render::RenderPlugin,
    window::{ExitCondition, PresentMode, WindowResolution},
    winit::WinitPlugin,
};
use render_3d::{LabConfig, RenderLabPlugin};
use std::time::Duration;
fn main() -> AppExit {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The executable opens the common project, not the unmanaged demo scene.
    // The explicit --spaces/--cad path and --grove laboratory remain compatible.
    if args.is_empty() {
        return spaces::run_home();
    }
    if matches!(
        args[0].as_str(),
        "--benchmark-gpu" | "--benchmark-gpu-child"
    ) {
        return spaces::benchmark::cli(&args);
    }
    if args.first().is_some_and(|a| a == "--survey-fixture") {
        use std::io::Write;
        let result = (|| -> Result<(), String> {
            let path = args
                .get(1)
                .ok_or("Укажите новый путь для контрольного DWG")?;
            let bytes = project::dwg::surveyed_dwg()?;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .and_then(|mut f| f.write_all(&bytes))
                .map_err(|e| e.to_string())
        })();
        return match result {
            Ok(()) => AppExit::Success,
            Err(e) => {
                eprintln!("{e}");
                AppExit::error()
            }
        };
    }
    if args.first().is_some_and(|arg| arg == "--detail-qa") {
        if args.len() != 3 {
            eprintln!("Usage: --detail-qa PLAN.json NEW-output.json");
            return AppExit::error();
        }
        return spaces::run_detail_qa(args[1].clone().into(), args[2].clone().into());
    }
    if args.first().is_some_and(|arg| {
        matches!(
            arg.as_str(),
            "--spaces"
                | "--spaces-demo"
                | "--studio-demo"
                | "--sources-demo"
                | "--dwg-demo"
                | "--site-demo"
                | "--catalog-demo"
                | "--design-graph-demo"
                | "--pattern-demo"
                | "--organic-demo"
                | "--dense-demo"
                | "--dense-stress-demo"
        )
    }) {
        let mode = match args[0].as_str() {
            "--spaces-demo" => spaces::DemoMode::Legacy,
            "--studio-demo" => spaces::DemoMode::Visual,
            "--sources-demo" => spaces::DemoMode::Sources,
            "--dwg-demo" => spaces::DemoMode::Dwg,
            "--site-demo" => spaces::DemoMode::Site,
            "--catalog-demo" => spaces::DemoMode::Catalog,
            "--design-graph-demo" => spaces::DemoMode::DesignGraph,
            "--pattern-demo" => spaces::DemoMode::PatternGraph,
            "--organic-demo" => spaces::DemoMode::OrganicGraph,
            "--dense-demo" => spaces::DemoMode::Dense,
            "--dense-stress-demo" => spaces::DemoMode::DenseStress,
            _ => spaces::DemoMode::Native,
        };
        let path = args.get(1).map_or_else(
            || match mode {
                spaces::DemoMode::Native => "project.lndscp.json".into(),
                spaces::DemoMode::Legacy => "benchmarks/output/spaces-demo.json".into(),
                spaces::DemoMode::Visual => "benchmarks/output/studio-demo.json".into(),
                spaces::DemoMode::Sources => "benchmarks/output/sources-demo.json".into(),
                spaces::DemoMode::Dwg => "benchmarks/output/dwg-demo.json".into(),
                spaces::DemoMode::Site => "benchmarks/output/site-demo.json".into(),
                spaces::DemoMode::Catalog => "benchmarks/output/catalog-demo.json".into(),
                spaces::DemoMode::DesignGraph => "benchmarks/output/design-graph-demo.json".into(),
                spaces::DemoMode::PatternGraph => "benchmarks/output/pattern-demo.json".into(),
                spaces::DemoMode::OrganicGraph => "benchmarks/output/organic-demo.json".into(),
                spaces::DemoMode::Dense => "benchmarks/output/dense-demo.json".into(),
                spaces::DemoMode::DenseStress => "benchmarks/output/dense-stress-demo.json".into(),
                spaces::DemoMode::DetailQa => unreachable!("detail QA requires an explicit plan"),
            },
            std::path::PathBuf::from,
        );
        return spaces::run(path, mode);
    }
    if matches!(args[0].as_str(), "--birch" | "--grove") {
        return grove::run(None);
    }
    if matches!(
        args[0].as_str(),
        "--birch-shot" | "--grove-shot" | "--grove-gallery" | "--grove-motion" | "--grove-quality"
    ) {
        return match grove::ShotConfig::from_args(&args) {
            Ok(config) => grove::run(Some(config)),
            Err(e) => {
                eprintln!("{e}");
                AppExit::error()
            }
        };
    }
    if matches!(
        args.first().map(String::as_str),
        Some("--import-site" | "--export-site")
    ) {
        return match exchange_cli::run(&args) {
            Ok(()) => AppExit::Success,
            Err(e) => {
                eprintln!("{e}");
                AppExit::error()
            }
        };
    }
    if matches!(
        args.first().map(String::as_str),
        Some("--cad" | "--cad-demo")
    ) {
        let demo = args[0] == "--cad-demo";
        let path = args
            .get(1)
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(if demo {
                    "benchmarks/output/cad-demo.json"
                } else {
                    "project.lndscp.json"
                })
            });
        return cad::run(cad::CadConfig { path, demo });
    }
    if matches!(
        args.first().map(String::as_str),
        Some(
            "--landscape"
                | "--landscape-demo"
                | "--graph"
                | "--graph-demo"
                | "--integrated"
                | "--integrated-demo"
        )
    ) {
        let demo = args[0].ends_with("-demo");
        let integrated = args[0].starts_with("--integrated");
        let graph = integrated || args[0].starts_with("--graph");
        let path = args
            .get(1)
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(if integrated && demo {
                    "benchmarks/output/integrated-demo.json"
                } else if integrated {
                    "integrated.lndscp.json"
                } else if graph && demo {
                    "benchmarks/output/graph-demo.json"
                } else if demo {
                    "benchmarks/output/landscape-demo.json"
                } else {
                    "landscape.lndscp.json"
                })
            });
        return landscape::run(landscape::Config {
            path,
            demo,
            graph,
            integrated,
        });
    }
    let config = match LabConfig::parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return AppExit::error();
        }
    };
    let benchmark = config.benchmark_camera.is_some();
    let mut app = App::new();
    if config.headless {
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
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::ZERO));
    } else {
        app.add_plugins(
            DefaultPlugins
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: benchmark,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "LNDSCPTHAT | Render Lab 01".into(),
                        resolution: WindowResolution::new(1920, 1080)
                            .with_scale_factor_override(1.0),
                        present_mode: if benchmark {
                            PresentMode::AutoNoVsync
                        } else {
                            PresentMode::AutoVsync
                        },
                        resizable: !benchmark,
                        ..default()
                    }),
                    ..default()
                }),
        );
    }
    app.add_plugins(RenderLabPlugin(config)).run()
}
