//! Opt-in, native executable, offscreen GPU diagnostic. Uses the exact same
//! project-owned Detail renderer and synthetic acceptance projects as Studio.
//! No project files are opened for editing, no telemetry, no network.
use super::{Editor, Space, detail_scene, document::Document, visual::State};
use bevy::{
    app::ScheduleRunnerPlugin,
    diagnostic::{DiagnosticPath, DiagnosticsStore},
    prelude::*,
    render::{
        Render, RenderApp, RenderPlugin, RenderSystems,
        diagnostic::RenderDiagnosticsPlugin,
        render_resource::{CachedPipelineState, PipelineCache, PollType, WgpuFeatures},
        renderer::{RenderAdapterInfo, RenderDevice, RenderQueue},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    shader::ShaderCacheError,
    window::ExitCondition,
    winit::WinitPlugin,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const TARGET_MS: f64 = 33.;
const DEFAULT_FRAMES: usize = 240;
const DEFAULT_WARMUP: u32 = 90;
const GPU_PATH: DiagnosticPath =
    DiagnosticPath::const_new("render/main_opaque_pass_3d/elapsed_gpu");
const SOURCE: &str = match option_env!("LANDSCAPETHAT_BENCH_SOURCE") {
    Some(v) => v,
    None => "local-unversioned-build",
};

#[derive(Resource)]
pub(super) struct BenchmarkResolution {
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Debug)]
struct Config {
    output: PathBuf,
    scenes: Vec<u32>,
    frames: usize,
    warmup: u32,
    timeout: u64,
    smoke: bool,
    static_only: bool,
}
fn usage() -> &'static str {
    "landscapethat GPU diagnostic\n  studio --benchmark-gpu [--output DIR] [--scene both|30|100]\n        [--frames N] [--warmup N] [--timeout SECONDS] [--static-only] [--smoke]\nDefault: both scenes, Medium, actual 1920x1080 offscreen 3D, eye + orbit, 90 warmup / 240 samples per phase.\nNo installer, no personal project, no network. Return report.json.\n--smoke is reduced validation only; never a hardware performance result."
}
fn parse(args: &[String]) -> Result<Config, String> {
    let mut c = Config {
        output: "gpu-benchmark-results".into(),
        scenes: vec![30, 100],
        frames: DEFAULT_FRAMES,
        warmup: DEFAULT_WARMUP,
        timeout: 900,
        smoke: false,
        static_only: false,
    };
    let mut i = 1;
    let mut frame_given = false;
    let mut warmup_given = false;
    while i < args.len() {
        let opt = args[i].as_str();
        match opt {
            "--smoke" => c.smoke = true,
            "--static-only" => c.static_only = true,
            "--help" | "-h" => return Err(usage().into()),
            "--output" | "--scene" | "--frames" | "--warmup" | "--timeout" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("missing value for {opt}"))?;
                match opt {
                    "--output" => c.output = PathBuf::from(v),
                    "--scene" => {
                        c.scenes = match v.as_str() {
                            "both" => vec![30, 100],
                            "30" => vec![30],
                            "100" => vec![100],
                            _ => return Err("scene must be both, 30 or 100".into()),
                        }
                    }
                    "--frames" => {
                        c.frames = v.parse().map_err(|_| "invalid frame count")?;
                        frame_given = true;
                    }
                    "--warmup" => {
                        c.warmup = v.parse().map_err(|_| "invalid warmup count")?;
                        warmup_given = true;
                    }
                    "--timeout" => c.timeout = v.parse().map_err(|_| "invalid timeout")?,
                    _ => unreachable!(),
                }
            }
            _ => return Err(format!("unknown option {opt}\n{}", usage())),
        }
        i += 1;
    }
    if c.smoke {
        if !frame_given {
            c.frames = 8;
        }
        if !warmup_given {
            c.warmup = 4;
        }
    }
    let min_frames = if c.smoke { 3 } else { 30 };
    if !(min_frames..=3600).contains(&c.frames)
        || !(2..=900).contains(&c.warmup)
        || !(30..=3600).contains(&c.timeout)
        || c.output.as_os_str().is_empty()
    {
        return Err("frame/warmup/timeout values out of supported bounds".into());
    }
    Ok(c)
}
fn write_new(path: &Path, value: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| {
            f.write_all(&bytes)?;
            f.write_all(b"\n")
        })
        .map_err(|e| format!("{}: {e}", path.display()))
}
fn fnv64(bytes: &[u8]) -> String {
    format!(
        "{:016x}",
        bytes
            .iter()
            .fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(*b))
                .wrapping_mul(0x100000001b3))
    )
}
fn summary(samples: &[f64]) -> Value {
    if samples.is_empty() || samples.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return Value::Null;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let nearest_rank =
        |q: f64| sorted[((q * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len()) - 1];
    json!({"samples":sorted.len(),"mean_ms":sorted.iter().sum::<f64>()/sorted.len() as f64,
        "p50_ms":nearest_rank(0.50),"p95_ms":nearest_rank(0.95),"p99_ms":nearest_rank(0.99),
        "min_ms":sorted[0],"max_ms":sorted[sorted.len()-1]})
}
fn adapter_class(name: &str, kind: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    if kind == "Cpu"
        || [
            "llvmpipe",
            "lavapipe",
            "swiftshader",
            "software",
            "basic render",
            "warp",
            "softpipe",
        ]
        .iter()
        .any(|s| name.contains(s))
    {
        "software"
    } else if matches!(kind, "IntegratedGpu" | "DiscreteGpu") {
        "hardware"
    } else {
        "unconfirmed"
    }
}
#[derive(Default)]
struct RenderState {
    adapter: Option<Value>,
    render_frames: u64,
    stable_frames: u32,
    pending: usize,
    pipeline_count: usize,
    errors: Vec<String>,
    retryable_pending: usize,
    retryable_frames: u64,
    retryable_examples: Vec<String>,
    collecting: bool,
    limit: usize,
    skipped: usize,
    prev_complete: Option<Instant>,
    completed: Vec<f64>,
    wait: Vec<f64>,
    host: Vec<f64>,
}
impl RenderState {
    fn record_pipeline_error(&mut self, error: &ShaderCacheError) {
        let msg = format!("{error:?}");
        match error {
            // Bevy 0.20.1 PipelineCache::process_pipeline explicitly queues
            // these two errors again. They are not permanent compilation errors.
            ShaderCacheError::ShaderNotLoaded(_)
            | ShaderCacheError::ShaderImportNotYetAvailable => {
                self.retryable_pending += 1;
                if self.retryable_examples.len() < 12 && !self.retryable_examples.contains(&msg) {
                    self.retryable_examples.push(msg);
                }
            }
            ShaderCacheError::ProcessShaderError(_) | ShaderCacheError::CreateShaderModule(_) => {
                if self.errors.len() < 12 && !self.errors.contains(&msg) {
                    self.errors.push(msg);
                }
            }
        }
    }
}
#[derive(Resource, Clone, Default)]
struct Shared(Arc<Mutex<RenderState>>);
#[derive(Resource, Default)]
struct RenderClock(Option<Instant>);

fn render_begin(mut clock: ResMut<RenderClock>) {
    clock.0 = Some(Instant::now());
}

// GPU queue completion is synchronized in the diagnostic only. This yields
// conservative completed-frame wall cadence, not a synthetic CPU-only FPS.
fn render_complete(
    clock: Res<RenderClock>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    info: Res<RenderAdapterInfo>,
    cache: Res<PipelineCache>,
    shared: Res<Shared>,
) {
    let before = Instant::now();
    let result = device.poll(PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(30)),
    });
    let now = Instant::now();
    let mut r = shared.0.lock().expect("benchmark render state");
    if r.adapter.is_none() {
        let kind = format!("{:?}", info.device_type);
        let backend = format!("{:?}", info.backend);
        let features = device.features();
        let timestamp_features = features
            .contains(WgpuFeatures::TIMESTAMP_QUERY | WgpuFeatures::TIMESTAMP_QUERY_INSIDE_PASSES);
        let supported_backend =
            matches!(backend.as_str(), "Vulkan" | "Dx12") && !cfg!(target_os = "macos");
        let lim = device.limits();
        r.adapter = Some(
            json!({"name":info.name,"vendor_id":info.vendor,"device_id":info.device,
           "backend":backend,"device_type":kind,"classification":adapter_class(&info.name,&kind),
           "driver":info.driver,"driver_info":info.driver_info,"gpu_timestamp_features_enabled":timestamp_features,
           "gpu_timestamp_backend_supported":supported_backend,"timestamp_period_ns":queue.get_timestamp_period(),
           "limits":{"max_texture_dimension_2d":lim.max_texture_dimension_2d,"max_buffer_size_bytes":lim.max_buffer_size},
           "dedicated_vram_bytes":null}),
        );
    }
    r.render_frames += 1;
    r.pipeline_count = cache.pipelines().count();
    r.pending = cache.waiting_pipelines().count();
    r.retryable_pending = 0;
    for pipeline in cache.pipelines() {
        if let CachedPipelineState::Err(err) = &pipeline.state {
            r.record_pipeline_error(err);
        }
    }
    if r.retryable_pending > 0 {
        r.retryable_frames += 1;
    }
    if let Err(err) = result.as_ref() {
        let msg = format!("device poll: {err}");
        if !r.errors.contains(&msg) {
            r.errors.push(msg);
        }
    }
    let stable = r.pending == 0
        && r.retryable_pending == 0
        && r.pipeline_count > 0
        && r.errors.is_empty()
        && result.as_ref().is_ok_and(|s| s.wait_finished());
    r.stable_frames = if stable {
        r.stable_frames.saturating_add(1)
    } else {
        0
    };
    if r.collecting && r.completed.len() < r.limit {
        if stable {
            if let Some(prev) = r.prev_complete {
                r.completed
                    .push(now.duration_since(prev).as_secs_f64() * 1000.);
                r.wait
                    .push(now.duration_since(before).as_secs_f64() * 1000.);
                if let Some(start) = clock.0 {
                    r.host
                        .push(before.duration_since(start).as_secs_f64() * 1000.);
                }
            }
            r.prev_complete = Some(now);
        } else {
            r.skipped += 1;
            r.prev_complete = None;
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Eye,
    Orbit,
}
impl Phase {
    fn key(self) -> &'static str {
        match self {
            Self::Eye => "eye_static",
            Self::Orbit => "orbit_sweep",
        }
    }
}
#[derive(Resource)]
struct Run {
    config: Config,
    output: PathBuf,
    scene: u32,
    fixture_identity: Value,
    start: Instant,
    phase_start: Instant,
    phase: Phase,
    phase_started_frame: u64,
    captured: bool,
    capture_in_flight: bool,
    capture_frame: u64,
    capture_attempts: u32,
    capture_error: Option<String>,
    actual_resolution: Option<[u32; 2]>,
    measuring: bool,
    measure_start: Instant,
    main_prev: Option<Instant>,
    main_samples: Vec<f64>,
    gpu_samples: Vec<f64>,
    gpu_last: Option<bevy::platform::time::Instant>,
    results: Vec<Value>,
    exit_written: bool,
}
fn current_memory() -> Value {
    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = fs::read_to_string("/proc/self/status") {
            let kib = |key: &str| {
                s.lines().find_map(|l| {
                    l.strip_prefix(key)
                        .and_then(|r| r.split_whitespace().next()?.parse::<u64>().ok())
                })
            };
            return json!({"source":"Linux /proc/self/status","rss_bytes":kib("VmRSS:").map(|v|v*1024),"peak_rss_bytes":kib("VmHWM:").map(|v|v*1024),"gpu_vram_bytes":null});
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            && out.status.success()
            && let Ok(kib) = String::from_utf8_lossy(&out.stdout).trim().parse::<u64>()
        {
            return json!({"source":"macOS ps, current own process","rss_bytes":kib*1024,"peak_rss_bytes":null,"gpu_vram_bytes":null});
        }
    }
    #[cfg(target_os = "windows")]
    {
        let text = format!(
            "$p=Get-Process -Id {}; Write-Output $p.WorkingSet64; Write-Output $p.PeakWorkingSet64",
            std::process::id()
        );
        if let Ok(out) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &text])
            .output()
            && out.status.success()
        {
            let bytes = String::from_utf8_lossy(&out.stdout);
            let values = bytes
                .lines()
                .filter_map(|v| v.trim().parse::<u64>().ok())
                .collect::<Vec<_>>();
            if values.len() == 2 {
                return json!({"source":"Windows own process working set","rss_bytes":values[0],"peak_rss_bytes":values[1],"gpu_vram_bytes":null});
            }
        }
    }
    json!({"source":"unavailable","rss_bytes":null,"peak_rss_bytes":null,"gpu_vram_bytes":null})
}
fn phase_result(run: &Run, r: &RenderState) -> Value {
    let gpu_cap = r.adapter.as_ref().is_some_and(|a| {
        a["gpu_timestamp_features_enabled"] == true && a["gpu_timestamp_backend_supported"] == true
    });
    let min_gpu = if run.config.smoke {
        3
    } else {
        30.max(run.config.frames / 2)
    };
    let gpu_valid = gpu_cap && run.gpu_samples.len() >= min_gpu;
    let completed = summary(&r.completed);
    let canonical = !run.config.smoke
        && !cfg!(debug_assertions)
        && run.config.frames >= DEFAULT_FRAMES
        && run.config.warmup >= DEFAULT_WARMUP
        && run.actual_resolution == Some([WIDTH, HEIGHT])
        && r.completed.len() == run.config.frames
        && r.skipped == 0
        && r.errors.is_empty();
    let hardware = r
        .adapter
        .as_ref()
        .is_some_and(|a| a["classification"] == "hardware");
    let p95 = completed.get("p95_ms").and_then(Value::as_f64);
    let target = if canonical && hardware {
        if p95.is_some_and(|v| v <= TARGET_MS) {
            "pass"
        } else {
            "fail"
        }
    } else {
        "not_assessed"
    };
    let reason = if !hardware {
        "adapter_not_confirmed_hardware"
    } else if !canonical {
        "noncanonical_or_incomplete_run"
    } else {
        "canonical_serial_completed_frame_cadence"
    };
    json!({"phase":run.phase.key(),"warmup_elapsed_s":run.measure_start.duration_since(run.phase_start).as_secs_f64(),
      "measurement_elapsed_s":run.measure_start.elapsed().as_secs_f64(),"completed_frame_intervals":completed,
      "main_update_intervals":summary(&run.main_samples),"render_host_elapsed_before_wait":summary(&r.host),
      "queue_wait_wall_ms":summary(&r.wait),"gpu_main_opaque_pass_timestamp":if gpu_valid {summary(&run.gpu_samples)} else {Value::Null},
      "gpu_timestamp_status":if !gpu_cap {"unsupported_backend_or_device_features"} else if !gpu_valid {"insufficient_unique_positive_samples"} else {"measured_main_opaque_pass_only"},
      "gpu_timestamp_samples_seen":run.gpu_samples.len(),"pipeline_unstable_frames_excluded":r.skipped,
      "target":{"threshold_p95_ms":TARGET_MS,"status":target,"reason":reason,"metric":"serialized completed-frame wall cadence (CPU and GPU, offscreen); not pure GPU time or present FPS"},
      "samples_raw_ms":{"completed":r.completed,"main_update":run.main_samples,"gpu_main_opaque_pass_if_valid":if gpu_valid {run.gpu_samples.clone()} else {vec![]}}})
}
fn finish(
    run: &mut Run,
    r: &RenderState,
    status: &str,
    error: Option<String>,
    exit: &mut MessageWriter<AppExit>,
) {
    if run.exit_written {
        return;
    }
    run.exit_written = true;
    if status != "complete" && run.measuring && !r.completed.is_empty() {
        let partial = phase_result(run, r);
        run.results.push(partial);
    }
    let report = json!({"schema_version":1,"benchmark":"landscapethat_medium_1080_v1","source_commit":SOURCE,
        "build_profile":if cfg!(debug_assertions){"debug"}else{"release"},"status":status,"error":error,
        "platform":{"os":std::env::consts::OS,"arch":std::env::consts::ARCH},"fixture_metres":run.scene,
        "fixture":run.fixture_identity,"adapter":r.adapter,"render":{"requested_resolution":[WIDTH,HEIGHT],"actual_resolution":run.actual_resolution,
        "mode":"offscreen native project 3D viewport; no UI compositing, window present, vsync or user editing","settings":{"preset":"Medium","shadow":2,"aa":"TAA","draw_distance_m":100,"clouds":1,"detail":1,"ao":1,"shadow_map_px":2048},
        "season_day":175,"time_minutes":960,"weather":"clouds","camera":"fixed eye-level and deterministic orbit sweep",
        "queue_completion":"device.poll Wait after every rendered frame; deliberately serialized and conservative",
        "gpu_timestamp_scope":"Bevy built-in main opaque 3D render pass only; excludes other passes, preparation and presentation; optional feature/backend, Metal unavailable"},
        "protocol":{"warmup_frames":run.config.warmup,"sample_frames_per_phase":run.config.frames,"smoke":run.config.smoke,
        "static_only":run.config.static_only,"timeout_s":run.config.timeout,"wall_s_including_setup":run.start.elapsed().as_secs_f64()},
        "phases":run.results,"pipeline_count":r.pipeline_count,"pipeline_errors":r.errors,"pipeline_retry_pending":r.retryable_pending,"pipeline_pending":r.pending,"pipeline_retry_frames":r.retryable_frames,"pipeline_retry_examples":r.retryable_examples,"process_memory":current_memory(),
        "limitations":["No telemetry/network. Synthetic acceptance project only.","No physical GPU claim for software or unconfirmed adapter.","No claim of native display FPS, dedicated VRAM or pure GPU frame time from CPU or queue wait.",
        "GPU timestamps absent on Metal; optional pass distributions are asynchronous and not paired with completed intervals. Completed cadence remains valid for hardware offscreen test."]});
    let result = write_new(&run.output.join("scene-report.json"), &report);
    match result {
        Ok(()) => {
            println!("Diagnostic {}: {}", run.scene, status);
            for phase in &run.results {
                println!(
                    "{}: p95 completed {} ms; target {}",
                    phase["phase"],
                    phase["completed_frame_intervals"]["p95_ms"],
                    phase["target"]["status"]
                );
            }
            exit.write(if status == "complete" {
                AppExit::Success
            } else {
                AppExit::error()
            });
        }
        Err(e) => {
            eprintln!("Could not write report: {e}");
            exit.write(AppExit::error());
        }
    }
}
fn pixel_check(image: &bevy::image::Image) -> Result<(u32, u32, f64, f64), String> {
    let pixels = image
        .clone()
        .try_into_dynamic()
        .map_err(|e| e.to_string())?
        .to_rgba8();
    let (w, h) = pixels.dimensions();
    let mut n = 0.;
    let mut sum = 0.;
    let mut sum2 = 0.;
    let mut green = 0.;
    let mut fallback = 0.;
    for y in (0..h).step_by(12) {
        for x in (0..w).step_by(12) {
            let [r, g, b, _] = pixels.get_pixel(x, y).0;
            let lum = (f64::from(r) + f64::from(g) + f64::from(b)) / 3.;
            n += 1.;
            sum += lum;
            sum2 += lum * lum;
            if g > r.saturating_add(4) && g > b.saturating_add(4) && g > 22 {
                green += 1.;
            }
            if r.abs_diff(159) <= 5 && g.abs_diff(173) <= 5 && b.abs_diff(180) <= 5 {
                fallback += 1.;
            }
        }
    }
    let variance = (sum2 / n - (sum / n).powi(2)).max(0.).sqrt();
    if [w, h] != [WIDTH, HEIGHT] || variance < 12. || green / n < 0.025 || fallback / n > 0.15 {
        return Err(format!(
            "unready or unexpected scene: {w}x{h}; luminance sigma {variance:.2}; green {:.3}; fallback {:.3}",
            green / n,
            fallback / n
        ));
    }
    Ok((w, h, variance, green / n))
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    mut run: ResMut<Run>,
    mut state: ResMut<State>,
    shared: Res<Shared>,
    image: Res<detail_scene::DetailImage>,
    projection: Res<detail_scene::DetailProjection>,
    diagnostics: Res<DiagnosticsStore>,
    mut exit: MessageWriter<AppExit>,
) {
    if run.exit_written {
        return;
    }
    let mut r = shared.0.lock().expect("benchmark state");
    if !r.errors.is_empty() {
        let e = r.errors.join("; ");
        finish(&mut run, &r, "failed", Some(e), &mut exit);
        return;
    }
    if run.start.elapsed() > Duration::from_secs(run.config.timeout) {
        finish(
            &mut run,
            &r,
            "incomplete",
            Some("benchmark time limit reached".into()),
            &mut exit,
        );
        return;
    }
    if !run.measuring {
        if run.phase == Phase::Orbit && !run.captured && !run.capture_in_flight {
            // warm the same deterministic orbit cycle, then freeze for the
            // actual readiness screenshot. No project/geometry mutation.
            let t = (r.render_frames - run.phase_started_frame) % u64::from(run.config.warmup);
            state.detail_orbit.x =
                0.4 + std::f32::consts::TAU * t as f32 / run.config.warmup as f32;
        }
        let phase_age = r.render_frames.saturating_sub(run.phase_started_frame);
        if !run.captured
            && !run.capture_in_flight
            && projection.has_terrain()
            && projection.omitted_count() == 0
            && phase_age >= u64::from(run.config.warmup)
            && r.stable_frames >= run.config.warmup
        {
            if run.capture_attempts >= 8 {
                let msg = run
                    .capture_error
                    .clone()
                    .unwrap_or_else(|| "no verified warmup frame".into());
                finish(&mut run, &r, "failed", Some(msg), &mut exit);
                return;
            }
            run.capture_attempts += 1;
            run.capture_in_flight = true;
            let path = run.output.join(format!("warmup-{}.png", run.phase.key()));
            commands.spawn(Screenshot::image(image.0.clone())).observe(move |shot:On<ScreenshotCaptured>,mut run:ResMut<Run>,shared:Res<Shared>| {
                run.capture_in_flight=false;
                match pixel_check(&shot.image) {
                    Ok((w,h,variance,green))=> {
                        match shot.image.clone().try_into_dynamic().map_err(|e|e.to_string()).and_then(|i|i.save(&path).map_err(|e|e.to_string())) {
                            Ok(())=> {run.actual_resolution=Some([w,h]);run.captured=true;run.capture_frame=shared.0.lock().expect("benchmark state").render_frames;
                                println!("Verified fully rendered {} {}x{} sigma={variance:.1} green={green:.3}",run.phase.key(),w,h); }
                            Err(e)=>run.capture_error=Some(e)
                        }
                    }
                    Err(e)=>{println!("Warmup screenshot not ready: {e}");run.capture_error=Some(e);}
                }
            });
        }
        let settle = if run.config.smoke { 2 } else { 8 };
        if run.captured
            && r.render_frames >= run.capture_frame + settle
            && r.stable_frames >= settle as u32
        {
            run.measuring = true;
            run.measure_start = Instant::now();
            run.main_prev = None;
            run.gpu_last = diagnostics.get_measurement(&GPU_PATH).map(|m| m.time);
            r.collecting = true;
            r.limit = run.config.frames;
            r.skipped = 0;
            r.prev_complete = None;
            r.completed.clear();
            r.wait.clear();
            r.host.clear();
            println!(
                "Sampling {} stable completed frames: {}",
                run.phase.key(),
                run.config.frames
            );
        }
        return;
    }
    let now = Instant::now();
    if let Some(prev) = run.main_prev
        && run.main_samples.len() < run.config.frames
        && r.stable_frames > 0
    {
        run.main_samples
            .push(now.duration_since(prev).as_secs_f64() * 1000.);
    }
    run.main_prev = Some(now);
    if let Some(m) = diagnostics.get_measurement(&GPU_PATH)
        && Some(m.time) != run.gpu_last
    {
        run.gpu_last = Some(m.time);
        if m.value.is_finite()
            && m.value > 0.
            && r.stable_frames > 0
            && run.gpu_samples.len() < run.config.frames
        {
            run.gpu_samples.push(m.value);
        }
    }
    if run.phase == Phase::Orbit {
        let t = (r.completed.len() as f32 / run.config.frames as f32).min(1.);
        state.detail_orbit.x = 0.4 + std::f32::consts::TAU * t;
    }
    if r.completed.len() >= run.config.frames {
        r.collecting = false;
        let value = phase_result(&run, &r);
        println!(
            "Finished {}: p95={} ms",
            run.phase.key(),
            value["completed_frame_intervals"]["p95_ms"]
        );
        run.results.push(value);
        if run.phase == Phase::Eye && !run.config.static_only {
            run.phase = Phase::Orbit;
            run.phase_start = Instant::now();
            run.phase_started_frame = r.render_frames;
            run.captured = false;
            run.capture_attempts = 0;
            run.capture_error = None;
            run.measuring = false;
            run.main_prev = None;
            run.main_samples.clear();
            run.gpu_samples.clear();
            run.gpu_last = None;
            state.detail_camera_preset = 0;
            state.detail_orbit = Vec2::new(0.4, 0.48);
            state.detail_distance = 0.76;
        } else {
            finish(&mut run, &r, "complete", None, &mut exit);
        }
    }
}
fn child_run(config: Config) -> Result<AppExit, String> {
    let scene = *config.scenes.first().ok_or("missing scene")?;
    let output = config.output.clone();
    let fixture_start = Instant::now();
    let model = detail_scene::dense_project(f64::from(scene))?;
    let fixture = model.to_json().map_err(|e| e.to_string())?;
    let counts = |kind: &str| {
        model
            .records()
            .iter()
            .filter(|(_, a)| match kind {
                "plant" => matches!(a, project::Artifact::Plant { .. }),
                "cover" => matches!(a, project::Artifact::GroundCover { .. }),
                _ => matches!(a, project::Artifact::Paving { .. }),
            })
            .count()
    };
    let identity = json!({"fnv1a64":fnv64(fixture.as_bytes()),"identity_method":"FNV-1a64 of saved deterministic fixture JSON (not cryptographic)","json_filename":"fixture.json","generation_elapsed_s":fixture_start.elapsed().as_secs_f64(),
      "bytes":fixture.len(),"plants":counts("plant"),"ground_cover_fields":counts("cover"),"pavings":counts("paving"),
      "sample_points":model.site().map(|s|s.terrain.samples.len()),"paths":model.site().map(|s|s.paths.len())});
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output.join("fixture.json"))
        .and_then(|mut f| f.write_all(fixture.as_bytes()))
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    let shared = Shared::default();
    let mut app = App::new();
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
    // Bevy 0.20.1 explicitly disables command encoder timestamp writes on
    // macOS; don't attempt that unsupported measurement there.
    if !cfg!(target_os = "macos") {
        app.add_plugins(RenderDiagnosticsPlugin);
    }
    app.insert_resource(Editor {
        doc: Document {
            model,
            active: Space::Detail,
            drafts: default(),
        },
        path: output.join("fixture.json"),
        status: "GPU diagnostic".into(),
        offset: 0,
        load_epoch: 0,
        native: false,
    })
    .insert_resource(BenchmarkResolution {
        width: WIDTH,
        height: HEIGHT,
    })
    .insert_resource(shared.clone())
    .insert_resource(Run {
        config,
        output,
        scene,
        fixture_identity: identity,
        start,
        phase_start: start,
        phase: Phase::Eye,
        phase_started_frame: 0,
        captured: false,
        capture_in_flight: false,
        capture_frame: 0,
        capture_attempts: 0,
        capture_error: None,
        actual_resolution: None,
        measuring: false,
        measure_start: start,
        main_prev: None,
        main_samples: vec![],
        gpu_samples: vec![],
        gpu_last: None,
        results: vec![],
        exit_written: false,
    })
    .insert_resource(State {
        detail_3d: true,
        detail_age: 1.,
        detail_camera_preset: 1,
        detail_environment: crate::grove::Environment {
            quality: Some(1),
            ..default()
        },
        ..default()
    })
    .insert_resource(ClearColor(Color::BLACK));
    crate::grove::install_project_environment(&mut app, detail_scene::LAYER, true);
    app.add_systems(Startup, detail_scene::setup)
        .add_systems(
            Update,
            (
                drive,
                detail_scene::update.before(crate::grove::EnvironmentStage),
            )
                .chain(),
        )
        .add_systems(
            Update,
            detail_scene::verify_project_render.after(crate::grove::EnvironmentStage),
        );
    let render = app
        .get_sub_app_mut(RenderApp)
        .ok_or("render app unavailable")?;
    render
        .insert_resource(shared)
        .init_resource::<RenderClock>()
        .add_systems(Render, render_begin.before(RenderSystems::ExtractCommands))
        .add_systems(
            Render,
            render_complete
                .after(RenderSystems::Render)
                .before(RenderSystems::Cleanup),
        );
    Ok(app.run())
}
fn run_parent(c: Config) -> Result<AppExit, String> {
    if c.output.exists() {
        return Err(format!(
            "Output already exists: {}. Choose a new directory.",
            c.output.display()
        ));
    }
    fs::create_dir_all(&c.output).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(&c.output).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut scenes = vec![];
    let mut good = true;
    for scene in &c.scenes {
        let dir = root.join(format!("scene-{scene}"));
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        let log = File::create(dir.join("run.log")).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(&exe);
        cmd.arg("--benchmark-gpu-child")
            .arg("--output")
            .arg(&dir)
            .arg("--scene")
            .arg(scene.to_string())
            .arg("--frames")
            .arg(c.frames.to_string())
            .arg("--warmup")
            .arg(c.warmup.to_string())
            .arg("--timeout")
            .arg(c.timeout.to_string());
        if c.smoke {
            cmd.arg("--smoke");
        }
        if c.static_only {
            cmd.arg("--static-only");
        }
        cmd.stdout(Stdio::from(log.try_clone().map_err(|e| e.to_string())?))
            .stderr(Stdio::from(log));
        println!(
            "Rendering {scene}x{scene} m at 1920x1080 Medium. Warmup may take several minutes..."
        );
        let start = Instant::now();
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let status = loop {
            if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
                break Some(s);
            }
            if start.elapsed() > Duration::from_secs(c.timeout + 45) {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        let actual = fs::read_to_string(dir.join("scene-report.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok());
        let report=actual.unwrap_or_else(||json!({"status":"failed","error":"child exited without a valid report; see run.log","fixture_metres":scene,"exit_code":status.as_ref().and_then(|s|s.code())}));
        good &= status.as_ref().is_some_and(|s| s.success()) && report["status"] == "complete";
        for phase in report["phases"].as_array().into_iter().flatten() {
            println!(
                "  {}: completed p95={} ms, target={}",
                phase["phase"],
                phase["completed_frame_intervals"]["p95_ms"],
                phase["target"]["status"]
            );
        }
        scenes.push(report);
    }
    let full = good
        && c.scenes == [30, 100]
        && !c.static_only
        && !c.smoke
        && scenes.iter().all(|scene| {
            scene["phases"].as_array().is_some_and(|phases| {
                phases.len() == 2
                    && phases.iter().all(|phase| {
                        matches!(phase["target"]["status"].as_str(), Some("pass" | "fail"))
                    })
            })
        });
    let aggregate_target = if !full {
        "not_assessed"
    } else if scenes.iter().all(|scene| {
        scene["phases"].as_array().is_some_and(|phases| {
            phases
                .iter()
                .all(|phase| phase["target"]["status"] == "pass")
        })
    }) {
        "pass"
    } else {
        "fail"
    };
    let report = json!({"schema_version":1,"benchmark":"landscapethat_medium_1080_v1","source_commit":SOURCE,"status":if good{"complete"}else{"incomplete"},"scenes":scenes,"hardware_target":{"status":aggregate_target,"threshold_p95_ms":TARGET_MS,"scope":"all four canonical phases of both project sizes, genuine hardware; per-phase targets are individual results"},
      "instructions":"Return report.json. Optional scene folders contain exact generated fixture, warmup image and local renderer log. No data is uploaded automatically."});
    write_new(&root.join("report.json"), &report)?;
    println!("Report: {}", root.join("report.json").display());
    Ok(if good {
        AppExit::Success
    } else {
        AppExit::error()
    })
}
pub(crate) fn cli(args: &[String]) -> AppExit {
    if args.iter().any(|s| matches!(s.as_str(), "--help" | "-h")) {
        println!("{}", usage());
        return AppExit::Success;
    }
    let result = parse(args).and_then(|c| {
        if args[0] == "--benchmark-gpu-child" {
            if c.scenes.len() != 1 || !c.output.is_dir() {
                return Err("invalid internal child output or scene".into());
            }
            child_run(c)
        } else {
            run_parent(c)
        }
    });
    result.unwrap_or_else(|e| {
        eprintln!("{e}");
        AppExit::error()
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transient_shader_dependency_is_not_terminal_but_permanent_errors_are() {
        let mut state = RenderState::default();
        state.record_pipeline_error(&ShaderCacheError::ShaderImportNotYetAvailable);
        state.record_pipeline_error(&ShaderCacheError::ShaderNotLoaded(default()));
        assert_eq!(state.retryable_pending, 2);
        assert_eq!(state.retryable_examples.len(), 2);
        assert!(state.errors.is_empty());
        state.record_pipeline_error(&ShaderCacheError::ProcessShaderError("test".into()));
        state.record_pipeline_error(&ShaderCacheError::CreateShaderModule("test".into()));
        assert_eq!(state.errors.len(), 2);
    }
    #[test]
    fn nearest_rank_and_invalid_samples() {
        let s = summary(&[4., 1., 3., 2.]);
        assert_eq!(s["p50_ms"], 2.);
        assert_eq!(s["p95_ms"], 4.);
        assert_eq!(s["mean_ms"], 2.5);
        assert!(summary(&[]).is_null());
        assert!(summary(&[1., f64::NAN]).is_null());
        assert!(summary(&[0.]).is_null());
    }
    #[test]
    fn adapter_and_protocol_do_not_claim_software() {
        assert_eq!(adapter_class("llvmpipe", "DiscreteGpu"), "software");
        assert_eq!(
            adapter_class("Microsoft Basic Render Driver", "Cpu"),
            "software"
        );
        assert_eq!(adapter_class("Apple M3", "IntegratedGpu"), "hardware");
        assert_eq!(adapter_class("Virtual GPU", "VirtualGpu"), "unconfirmed");
        let c = parse(&["--benchmark-gpu".into(), "--smoke".into()]).unwrap();
        assert_eq!(c.frames, 8);
        assert_eq!(c.scenes, vec![30, 100]);
        assert!(parse(&["--benchmark-gpu".into(), "--frames".into(), "2".into()]).is_err());
    }
}
