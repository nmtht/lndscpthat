//! Headless, actual native Detail action path for independent synthetic QA.
//! This does not simulate mouse input or claim a physical GPU or desktop test.
//! All edits use the same State actions/text/pick handlers as the real editor.
use super::{
    Capture, Editor,
    document::Space,
    visual::{
        self, Action, State,
        detail_author::{self, Discipline, Edit, Field, GradeMode, MaterialTarget},
    },
};
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, ScreenshotCaptured},
};
use geometry::Point2;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const LABELS: [&str; 7] = [
    "before",
    "preview",
    "applied",
    "undo",
    "redo",
    "comparison",
    "detail",
];
#[derive(Clone, Copy, Debug)]
enum Operation {
    Paving {
        owner: u64,
        rotation: Option<f64>,
        repeat_x: Option<f64>,
        top_thickness: Option<f64>,
    },
    Grade {
        domain: u64,
        spot: Point2,
        elevation: f64,
    },
    Breakline {
        domain: u64,
        start: Point2,
        end: Point2,
        start_elevation: f64,
        end_elevation: f64,
    },
    Array {
        prototype: u64,
        path: u64,
        spacing: f64,
        start: f64,
        end: f64,
        lateral: f64,
        yaw: f64,
    },
}
#[derive(Resource)]
pub(super) struct Qa {
    pub source: PathBuf,
    pub library: PathBuf,
    op: Operation,
    alignment_owners: Option<Vec<u64>>,
    source_bytes: Vec<u8>,
    before: Option<String>,
    before_revision: u64,
    before_token: u64,
    applied: Option<String>,
    active_phase: usize,
    phase_started: Instant,
    phase_action_done: bool,
    cancel_probe: bool,
    cancelled: bool,
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn num(v: &Value, name: &str) -> Result<f64, String> {
    v[name]
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("QA: invalid {name}"))
}
fn id(v: &Value, name: &str) -> Result<u64, String> {
    v[name]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("QA: invalid {name}"))
}
fn optional_num(v: &Value, name: &str) -> Result<Option<f64>, String> {
    if v.get(name).is_none_or(Value::is_null) {
        Ok(None)
    } else {
        num(v, name).map(Some)
    }
}
fn path(v: &Value, name: &str) -> Result<PathBuf, String> {
    v[name]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| format!("QA: missing {name}"))
}
fn read_bounded(path: &Path, cap: u64) -> Result<Vec<u8>, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > cap {
        return Err(format!("QA expected a regular file within {cap} bytes"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > cap {
        return Err("QA file grew beyond its bound".into());
    }
    Ok(bytes)
}
impl Qa {
    pub(super) fn read(plan: &Path, output: &Path) -> Result<Self, String> {
        let v: Value =
            serde_json::from_slice(&read_bounded(plan, 64 * 1024)?).map_err(|e| e.to_string())?;
        let source = path(&v, "source")?;
        let library = path(&v, "library")?;
        if !library.is_dir() {
            return Err("QA: exact test library directory missing".into());
        }
        let op = match v["operation"].as_str() {
            Some("paving") => Operation::Paving {
                owner: id(&v, "owner")?,
                rotation: optional_num(&v, "rotation_deg")?,
                repeat_x: optional_num(&v, "repeat_x_m")?,
                top_thickness: optional_num(&v, "top_thickness_mm")?,
            },
            Some("grade") => Operation::Grade {
                domain: id(&v, "domain")?,
                spot: Point2::new(num(&v, "x")?, num(&v, "y")?),
                elevation: num(&v, "elevation_m")?,
            },
            Some("breakline") => Operation::Breakline {
                domain: id(&v, "domain")?,
                start: Point2::new(num(&v, "start_x")?, num(&v, "start_y")?),
                end: Point2::new(num(&v, "end_x")?, num(&v, "end_y")?),
                start_elevation: num(&v, "start_elevation_m")?,
                end_elevation: num(&v, "end_elevation_m")?,
            },
            Some("array" | "alignment") => Operation::Array {
                prototype: id(&v, "prototype")?,
                path: id(&v, "path")?,
                spacing: num(&v, "spacing_m")?,
                start: num(&v, "start_m")?,
                end: num(&v, "end_offset_m")?,
                lateral: num(&v, "lateral_m")?,
                yaw: num(&v, "yaw_offset_deg")?,
            },
            _ => {
                return Err(
                    "QA: operation must be paving, grade, breakline, array or alignment".into(),
                );
            }
        };
        let alignment_owners = if v["operation"].as_str() == Some("alignment") {
            let owners = v["owners"]
                .as_array()
                .ok_or("QA alignment owners required")?;
            if !(2..=256).contains(&owners.len()) {
                return Err("QA alignment owners count".into());
            }
            let ids = owners
                .iter()
                .map(|id| {
                    id.as_u64()
                        .filter(|id| *id > 0)
                        .ok_or("QA invalid alignment owner")
                })
                .collect::<Result<Vec<_>, _>>()?;
            if ids
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != ids.len()
            {
                return Err("QA repeated alignment owner".into());
            }
            Some(ids)
        } else {
            None
        };
        if output.exists()
            || LABELS.iter().any(|l| {
                output.with_extension(format!("{l}.png")).exists()
                    || output.with_extension(format!("{l}.json")).exists()
            })
            || output.with_extension("report.json").exists()
        {
            return Err("QA: output paths must be new".into());
        }
        let source_bytes = read_bounded(&source, 64 * 1024 * 1024)?;
        Ok(Self {
            source,
            library,
            op,
            alignment_owners,
            source_bytes,
            before: None,
            before_revision: 0,
            before_token: 0,
            applied: None,
            active_phase: usize::MAX,
            phase_started: Instant::now(),
            phase_action_done: false,
            cancel_probe: v["cancel_probe"].as_bool().unwrap_or(false),
            cancelled: false,
        })
    }
    fn verify_source(&self) -> Result<(), String> {
        if read_bounded(&self.source, 64 * 1024 * 1024)? != self.source_bytes {
            return Err("QA: source bytes changed".into());
        }
        Ok(())
    }
    fn mode(&self) -> Discipline {
        match self.op {
            Operation::Paving { .. } => Discipline::Paving,
            Operation::Grade { .. } | Operation::Breakline { .. } => Discipline::Terrain,
            Operation::Array { .. } => Discipline::Maf,
        }
    }
    fn owner(&self) -> u64 {
        match self.op {
            Operation::Paving { owner, .. } => owner,
            Operation::Grade { domain, .. } | Operation::Breakline { domain, .. } => domain,
            Operation::Array { prototype, .. } => prototype,
        }
    }
}
fn view_size() -> Vec2 {
    visual::Layout::new(Vec2::new(1280., 800.)).canvas.size()
}
fn edit(e: &mut Editor, s: &mut State, a: Edit) -> Result<(), String> {
    s.apply(e, Action::DetailAuthor(a), view_size())
}
fn numeric(s: &mut State, f: Field, n: f64) -> Result<(), String> {
    detail_author::text(s, f, &n.to_string())
}
fn choose(e: &Editor, s: &mut State, owner: u64) -> Result<(), String> {
    let selection = visual::geometry_author::selection_for_id(&e.doc.model, owner)
        .ok_or_else(|| format!("QA: real owner #{owner} not found"))?;
    s.choose(Space::Detail, Some(selection));
    s.detail_focus = Some(owner);
    s.detail_focus_epoch = s.detail_focus_epoch.wrapping_add(1);
    Ok(())
}
fn begin(e: &mut Editor, s: &mut State, qa: &Qa) -> Result<(), String> {
    edit(e, s, Edit::Mode(qa.mode()))?;
    choose(e, s, qa.owner())?;
    match qa.op {
        Operation::Paving {
            rotation,
            repeat_x,
            top_thickness,
            ..
        } => {
            edit(e, s, Edit::BeginConstruction)?;
            if let Some(n) = rotation {
                numeric(s, Field::Rotation, n)?;
            }
            if let Some(n) = repeat_x {
                numeric(s, Field::RepeatX(MaterialTarget::Layer(0)), n)?;
            }
            if let Some(n) = top_thickness {
                numeric(s, Field::LayerThickness(0), n)?;
            }
        }
        Operation::Grade {
            domain,
            spot,
            elevation,
        } => {
            if e.doc.model.grade_baseline().is_none() {
                return Err("QA: select an actual project with explicit immutable baseline".into());
            }
            edit(e, s, Edit::BeginGrade)?;
            detail_author::pick_scene(s, e, vec![domain], None)?;
            detail_author::pick_scene(s, e, vec![], Some(spot))?;
            numeric(s, Field::GradeElevation, elevation)?;
        }
        Operation::Breakline {
            domain,
            start,
            end,
            start_elevation,
            end_elevation,
        } => {
            if e.doc.model.grade_baseline().is_none() {
                return Err("QA exact immutable baseline required".into());
            }
            edit(e, s, Edit::BeginGrade)?;
            detail_author::pick_scene(s, e, vec![domain], None)?;
            edit(e, s, Edit::GradeMode(GradeMode::Breakline))?;
            detail_author::pick_scene(s, e, vec![], Some(start))?;
            detail_author::pick_scene(s, e, vec![], Some(end))?;
            numeric(s, Field::GradeStartElevation, start_elevation)?;
            numeric(s, Field::GradeEndElevation, end_elevation)?;
        }
        Operation::Array {
            path,
            spacing,
            start,
            end,
            lateral,
            yaw,
            ..
        } => {
            if let Some(ids) = &qa.alignment_owners {
                // Use the exact native Shift-click group handler, not injected IDs.
                s.group[Space::Detail as usize].clear();
                for id in ids {
                    s.toggle_group_id(e, *id)?;
                }
                if s.group_ids(Space::Detail) != *ids {
                    return Err("QA native selected group mismatch".into());
                }
                edit(e, s, Edit::BeginAlign)?;
            } else {
                edit(e, s, Edit::BeginArray)?;
            }
            detail_author::pick_scene(s, e, vec![path], None)?;
            numeric(s, Field::ArraySpacing, spacing)?;
            numeric(s, Field::ArrayStart, start)?;
            numeric(s, Field::ArrayEnd, end)?;
            numeric(s, Field::ArrayLateral, lateral)?;
            numeric(s, Field::ArrayYaw, yaw)?;
        }
    }
    edit(e, s, Edit::Prepare)
}
fn json_bytes(e: &Editor) -> Result<String, String> {
    e.doc.model.to_json().map_err(|e| e.to_string())
}
fn witness(e: &Editor, label: &str, data: &str) -> Result<(), String> {
    super::project_session::write_new_bytes(
        &e.path.with_extension(format!("{label}.json")),
        data.as_bytes(),
    )
}
fn semantic(raw: &str) -> Result<Value, String> {
    let mut v: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    if let Some(obj) = v.as_object_mut() {
        obj.remove("next_id");
    }
    if let Some(obj) = v["geometry_v2"].as_object_mut() {
        obj.remove("counters");
    }
    if let Some(obj) = v["detail_v1"].as_object_mut() {
        obj.remove("next_layer_id");
        obj.remove("next_grade_control_id");
    }
    Ok(v)
}
fn step(e: &mut Editor, s: &mut State, qa: &mut Qa, phase: usize) -> Result<bool, String> {
    if qa.active_phase != phase {
        qa.verify_source()?;
        qa.active_phase = phase;
        qa.phase_started = Instant::now();
        qa.phase_action_done = false;
    }
    if qa.phase_started.elapsed() > Duration::from_secs(300) {
        return Err(format!(
            "QA: phase {} exceeded 300s",
            LABELS.get(phase).unwrap_or(&"complete")
        ));
    }
    if phase == 0 && !qa.phase_action_done {
        if e.doc.model.schema_version() != project::DETAIL_SCHEMA {
            return Err("QA: actual schema19 document required".into());
        }
        e.doc.active = Space::Detail;
        s.shared_scene = true;
        s.scene_primary = true;
        s.detail_3d = true;
        s.set_asset_library_root(qa.library.clone());
        s.fit(&e.doc.model, Space::Detail, view_size());
        edit(e, s, Edit::Mode(qa.mode()))?;
        choose(e, s, qa.owner())?;
        match qa.op {
            Operation::Paving { .. } => s.detail_distance = 0.5,
            Operation::Array { path, .. } => {
                s.detail_focus = Some(path);
                s.detail_focus_epoch = s.detail_focus_epoch.wrapping_add(1);
            }
            Operation::Grade { .. } => {}
            Operation::Breakline { start, end, .. } => {
                s.apply(e, Action::DetailView(false), view_size())?;
                s.top_view = Some(super::detail_scene::TopView {
                    center: Point2::new((start.x + end.x) * 0.5, (start.y + end.y) * 0.5),
                    height_m: 25.,
                });
            }
        }
        let raw = json_bytes(e)?;
        qa.before_revision = e.doc.model.revision();
        qa.before_token = e.doc.model.history_token();
        witness(e, "before", &raw)?;
        qa.before = Some(raw);
        qa.phase_action_done = true;
    } else if phase == 1 {
        if !qa.phase_action_done {
            begin(e, s, qa)?;
            qa.phase_action_done = true;
            return Ok(false);
        }
        if let Some(problem) = s
            .detail_author
            .issue
            .as_ref()
            .or(s.detail_author.render_issue.as_ref())
        {
            return Err(format!("QA preview: {problem}"));
        }
        if !s.detail_author.ready() {
            return Ok(false);
        }
        if e.doc.model.revision() != qa.before_revision
            || json_bytes(e)? != *qa.before.as_ref().ok_or("QA before missing")?
        {
            return Err("QA preview changed source model".into());
        }
        let (_, p) = s
            .detail_prepared_preview(e.load_epoch, e.doc.model.revision())
            .ok_or("QA stale preview")?;
        let path = e.path.with_extension("preview.json");
        if !path.exists() {
            super::project_session::write_new_bytes(
                &path,
                p.preview_project()
                    .to_json()
                    .map_err(|x| x.to_string())?
                    .as_bytes(),
            )?;
        }
    } else if phase == 2 {
        if qa.cancel_probe && !qa.cancelled {
            edit(e, s, Edit::Cancel)?;
            if json_bytes(e)? != *qa.before.as_ref().ok_or("QA before missing")? {
                return Err("QA cancel changed model".into());
            }
            qa.cancelled = true;
            begin(e, s, qa)?;
            return Ok(false);
        }
        if !qa.phase_action_done {
            if let Some(problem) = s
                .detail_author
                .issue
                .as_ref()
                .or(s.detail_author.render_issue.as_ref())
            {
                return Err(format!("QA re-preview: {problem}"));
            }
            if !s.detail_author.ready() {
                return Ok(false);
            }
            edit(e, s, Edit::Apply)?;
            if e.doc.model.revision() != qa.before_revision + 1 {
                return Err("QA apply not one revision".into());
            }
            let raw = json_bytes(e)?;
            witness(e, "applied", &raw)?;
            qa.applied = Some(raw);
            qa.phase_action_done = true;
        }
    } else if phase == 3 && !qa.phase_action_done {
        s.apply(e, Action::Undo, view_size())?;
        let raw = json_bytes(e)?;
        if e.doc.model.history_token() != qa.before_token
            || semantic(&raw)? != semantic(qa.before.as_ref().ok_or("QA before missing")?)?
        {
            return Err("QA one Undo did not restore actual author state".into());
        }
        witness(e, "undo", &raw)?;
        qa.phase_action_done = true;
    } else if phase == 4 && !qa.phase_action_done {
        s.apply(e, Action::Redo, view_size())?;
        let raw = json_bytes(e)?;
        if semantic(&raw)? != semantic(qa.applied.as_ref().ok_or("QA applied missing")?)? {
            return Err("QA Redo did not restore author state".into());
        }
        witness(e, "redo", &raw)?;
        super::project_session::write_new_bytes(&e.path, raw.as_bytes())?;
        let reopened = project::Project::from_json(
            &std::fs::read_to_string(&e.path).map_err(|x| x.to_string())?,
        )
        .map_err(|x| x.to_string())?;
        if reopened.to_json().map_err(|x| x.to_string())? != raw {
            return Err("QA persisted file exact reopen mismatch".into());
        }
        qa.phase_action_done = true;
    } else if phase == 5 && !qa.phase_action_done {
        s.apply(e, Action::DetailView(false), view_size())?;
        match qa.op {
            Operation::Paving { owner, .. } => {
                // The exact canonical selected domain fixes the north-up close view.
                // A 12 m span selects the real near cut/joint mesh in this QA fixture.
                let domain = e
                    .doc
                    .model
                    .construction_domain(owner)
                    .map_err(|x| x.to_string())?;
                let (mut lo, mut hi) = (
                    Point2::new(f64::INFINITY, f64::INFINITY),
                    Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
                );
                for p in domain.regions.iter().flat_map(|r| &r.outer) {
                    lo.x = lo.x.min(p.x);
                    lo.y = lo.y.min(p.y);
                    hi.x = hi.x.max(p.x);
                    hi.y = hi.y.max(p.y);
                }
                if !lo.finite() || !hi.finite() {
                    return Err("QA empty canonical paving focus".into());
                }
                s.top_view = Some(super::detail_scene::TopView {
                    center: Point2::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5),
                    height_m: 12.,
                });
                edit(e, s, Edit::InspectQuantities)?;
            }
            Operation::Grade { .. } | Operation::Breakline { .. } => {
                edit(e, s, Edit::View(super::detail_scene::TerrainView::Delta))?;
                edit(e, s, Edit::InspectEarthwork)?;
            }
            Operation::Array { path, lateral, .. } => {
                let domain = e
                    .doc
                    .model
                    .construction_domain(path)
                    .map_err(|x| x.to_string())?;
                let (mut lo, mut hi) = (
                    Point2::new(f64::INFINITY, f64::INFINITY),
                    Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
                );
                for p in domain.regions.iter().flat_map(|r| &r.outer) {
                    lo.x = lo.x.min(p.x);
                    lo.y = lo.y.min(p.y);
                    hi.x = hi.x.max(p.x);
                    hi.y = hi.y.max(p.y);
                }
                if !lo.finite() || !hi.finite() {
                    return Err("QA empty canonical array route".into());
                }
                let padding = 2. * (lateral.abs() + 3.);
                let span = (hi.y - lo.y).max((hi.x - lo.x) / 1.5) + padding;
                s.top_view = Some(super::detail_scene::TopView {
                    center: Point2::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5),
                    height_m: span as f32,
                });
            }
        }
        qa.phase_action_done = true;
    }
    if phase == 6 && !qa.phase_action_done {
        match qa.op {
            Operation::Paving { owner, .. } => {
                let domain = e
                    .doc
                    .model
                    .construction_domain(owner)
                    .map_err(|x| x.to_string())?;
                // Close to an actual hole edge, otherwise an actual exterior edge.
                // 1.8m vertical span resolves the physical 3mm joint at native pixels.
                let ring = domain
                    .regions
                    .iter()
                    .flat_map(|r| &r.holes)
                    .next()
                    .or_else(|| domain.regions.first().map(|r| &r.outer))
                    .ok_or("QA empty paving contour")?;
                let [a, b, ..] = ring.as_slice() else {
                    return Err("QA short paving contour".into());
                };
                s.top_view = Some(super::detail_scene::TopView {
                    center: Point2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5),
                    height_m: 1.8,
                });
            }
            Operation::Grade { .. } | Operation::Breakline { .. } => {
                edit(e, s, Edit::View(super::detail_scene::TerrainView::Existing))?
            }
            Operation::Array { prototype, .. } => {
                s.apply(e, Action::DetailView(true), view_size())?;
                // Actual existing selected/placed asset only; never a fabricated proxy.
                let selected = s
                    .scene_choice_record(Space::Detail)
                    .filter(|id| e.doc.model.pinned_asset(*id).is_some())
                    .unwrap_or(prototype);
                s.detail_focus = Some(selected);
                s.detail_focus_epoch = s.detail_focus_epoch.wrapping_add(1);
                s.detail_distance = 0.5;
            }
        }
        qa.phase_action_done = true;
    }
    if phase == 5 {
        if let Some(problem) = s.detail_author.issue.as_ref() {
            return Err(format!("QA exact current quantities: {problem}"));
        }
        let inspected = match qa.op {
            Operation::Paving { owner, .. } => s
                .detail_author
                .quantities
                .as_ref()
                .is_some_and(|(id, rev, _)| *id == owner && *rev == e.doc.model.revision()),
            Operation::Grade { domain, .. } | Operation::Breakline { domain, .. } => s
                .detail_author
                .earthwork
                .as_ref()
                .is_some_and(|(id, rev, _)| *id == domain && *rev == e.doc.model.revision()),
            Operation::Array { .. } => true,
        };
        if !inspected {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(super) fn tick(
    mut commands: Commands,
    mut e: ResMut<Editor>,
    mut s: ResMut<State>,
    cap: Option<ResMut<Capture>>,
    qa: Option<ResMut<Qa>>,
    projection: Res<super::detail_scene::DetailProjection>,
    mut exit: MessageWriter<AppExit>,
) {
    let (Some(mut cap), Some(mut qa)) = (cap, qa) else {
        return;
    };
    if cap.phase >= LABELS.len() {
        let result = (|| -> Result<(), String> {
            qa.verify_source()?;
            let saved = std::fs::read(&e.path).map_err(|x| x.to_string())?;
            let report = json!({"status":"PASS","mode":"headless actual native State actions/renderer, not mouse/GPU hardware","source_sha256":sha(&qa.source_bytes),"saved_sha256":sha(&saved),"before_revision":qa.before_revision,"final_revision":e.doc.model.revision(),"one_apply":true,"undo_redo":true,"cancel_probe":qa.cancelled,"alignment_owners":qa.alignment_owners,"source_unchanged":true,"captures":LABELS});
            super::project_session::write_new_bytes(
                &e.path.with_extension("report.json"),
                &serde_json::to_vec_pretty(&report).map_err(|x| x.to_string())?,
            )
        })();
        if let Err(problem) = result {
            eprintln!("Detail QA: {problem}");
            exit.write(AppExit::error());
        } else {
            exit.write(AppExit::Success);
        }
        return;
    }
    if cap.waiting {
        if qa.phase_started.elapsed() > Duration::from_secs(300) {
            eprintln!("Detail QA: capture timed out");
            exit.write(AppExit::error());
        }
        return;
    }
    match step(&mut e, &mut s, &mut qa, cap.phase) {
        Ok(true) => {}
        Ok(false) => {
            cap.ticks = 0;
            return;
        }
        Err(problem) => {
            eprintln!("Detail QA: {problem}");
            exit.write(AppExit::error());
            return;
        }
    }
    // The exact current committed native draw must actually be installed;
    // a pending asynchronous mesh/material worker is not a valid frame.
    if cap.phase != 1 && projection.detail_render_ready_revision() != Some(e.doc.model.revision()) {
        cap.ticks = 0;
        return;
    }
    cap.ticks += 1;
    // The native renderer has synchronous pipeline compilation and the exact
    // readiness gate above. Eight actual presented/update ticks allow the
    // offscreen texture and the inspector to settle without pretending FPS.
    if cap.ticks < 8 {
        return;
    }
    cap.waiting = true;
    let path = e.path.with_extension(format!("{}.png", LABELS[cap.phase]));
    commands
        .spawn(Screenshot::image(cap.target.clone()))
        .observe(
            move |shot: On<ScreenshotCaptured>,
                  mut c: ResMut<Capture>,
                  mut exit: MessageWriter<AppExit>| {
                match shot
                    .image
                    .clone()
                    .try_into_dynamic()
                    .map_err(|x| x.to_string())
                    .and_then(|im| im.save(&path).map_err(|x| x.to_string()))
                {
                    Ok(()) => {
                        println!("P5 actual headless detail capture {}", path.display());
                        c.phase += 1;
                        c.ticks = 0;
                        c.waiting = false;
                    }
                    Err(problem) => {
                        eprintln!("Detail QA capture: {problem}");
                        exit.write(AppExit::error());
                    }
                }
            },
        );
}
