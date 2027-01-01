//! Developer-only P2 project diagnostic. Uses only public native Project APIs,
//! actual kernel footprints/topology and migration. No production edits or fake output.
//! Usage: cargo run --locked -p project --example p2_diagnostic -- tests/p2/reference.json tests/p0 /NEW-output-dir
use geometry::{Point2, v2::*};
use project::geometry_v2::{
    GeometryCommand, GeometryV2, MaterialRef, MigrationReceipt, PathDraft, RegionDraft,
};
use project::{Crs, Project};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::Path;

fn point(v: &Value) -> Result<Point2, String> {
    if let Some(a) = v.as_array()
        && a.len() == 2
    {
        return Ok(Point2::new(
            a[0].as_f64().ok_or("point x")?,
            a[1].as_f64().ok_or("point y")?,
        ));
    }
    serde_json::from_value(v.clone()).map_err(|e| e.to_string())
}
fn points(v: &Value) -> Result<Vec<Point2>, String> {
    v.as_array()
        .ok_or("expected point list")?
        .iter()
        .map(point)
        .collect()
}
fn region(v: &Value) -> Result<Region2, String> {
    let outer = points(&v["outer"])?;
    let holes = v["holes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(points)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Region2 { outer, holes })
}
fn explicit_curve(v: &Value, closed: bool) -> Result<CurvePath, String> {
    let start = point(&v["start"])?;
    let segments = v["segments"]
        .as_array()
        .ok_or("curve segments")?
        .iter()
        .map(|row| {
            let obj = row.as_object().ok_or("curve segment object")?;
            let (kind, p) = obj.iter().next().ok_or("curve segment variant")?;
            let end = point(&p["end"])?;
            match kind.as_str() {
                "Line" => Ok(CurveSegment::Line { end }),
                "Arc" => Ok(CurveSegment::Arc {
                    end,
                    center: point(&p["center"])?,
                    sweep_rad: p["sweep_rad"].as_f64().ok_or("arc sweep")?,
                }),
                "Cubic" => Ok(CurveSegment::Cubic {
                    end,
                    c1: point(&p["c1"])?,
                    c2: point(&p["c2"])?,
                }),
                _ => Err("unknown curve segment".to_string()),
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(CurvePath {
        start,
        segments,
        closed,
    })
}
fn width(v: &Value) -> Result<WidthProfile, String> {
    Ok(WidthProfile {
        knots: v
            .as_array()
            .ok_or("width knots")?
            .iter()
            .map(|p| {
                Ok(WidthKnot {
                    station: p[0].as_f64().ok_or("station")?,
                    width_m: p[1].as_f64().ok_or("width")?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
    })
}
fn curve(v: &Value, path: &Value) -> Result<CurvePath, String> {
    let closed = path["closed"].as_bool().unwrap_or(false);
    if !v["curve"].is_null() {
        return explicit_curve(&v["curve"], closed);
    }
    let p = points(&path["points"])?;
    let start = *p.first().ok_or("path start")?;
    Ok(CurvePath {
        start,
        segments: p[1..]
            .iter()
            .map(|&end| CurveSegment::Line { end })
            .collect(),
        closed,
    })
}
fn material(label: &Value) -> MaterialRef {
    MaterialRef::Conceptual {
        name: label.as_str().unwrap_or("neutral").into(),
    }
}
fn commit(p: &mut Project, command: GeometryCommand) -> Result<u64, String> {
    let revision = p.revision();
    let before = p.to_json().map_err(|e| e.to_string())?;
    let preview = p.preview_geometry(revision, command.clone());
    if let Err(e) = preview {
        if p.to_json().map_err(|x| x.to_string())? != before || p.revision() != revision {
            return Err("native preview mutated rejected project".into());
        }
        let result = p.commit_geometry(revision, command);
        if result.is_ok()
            || p.to_json().map_err(|x| x.to_string())? != before
            || p.revision() != revision
        {
            return Err("invalid command mutated or unexpectedly committed".into());
        }
        return Err(e.to_string());
    }
    let preview = preview.map_err(|e| e.to_string())?;
    if p.to_json().map_err(|e| e.to_string())? != before || p.revision() != revision {
        return Err("native preview mutated project".into());
    }
    let d = p
        .commit_geometry(revision, command)
        .map_err(|e| e.to_string())?;
    if d.id != preview.selected_id
        || p.revision() != revision + 1
        || p.geometry_v2_view() != Some(&preview.candidate)
    {
        return Err("preview/commit mismatch or multiple revisions".into());
    }
    Ok(d.id)
}
fn snapshot(p: &Project, native_to_fixture: &BTreeMap<u64, u64>) -> Result<Value, String> {
    let g = p.geometry_v2_view().ok_or("no v2 geometry")?;
    let policy = GeometryV2::policy();
    let mut paths = Vec::new();
    for a in g.paths.values() {
        let id = *native_to_fixture
            .get(&a.object_id)
            .ok_or("unmapped path id")?;
        let flattened = flatten(&a.curve, &policy).map_err(|e| e.to_string())?;
        let footprint = path_footprint(&a.curve, &a.width, &policy).map_err(|e| e.to_string())?;
        paths.push(json!({"object_id":id,"native_object_id":a.object_id,"native_axis_id":a.axis_id,"native_segment_ids":a.segment_ids,"flattened":flattened,"footprint":footprint,"priority":a.priority,"material":a.material}));
    }
    paths.sort_by_key(|r| r["object_id"].as_u64().unwrap_or(0));
    let n = p.network_snapshot().ok_or("no network")?;
    let mut edges = Vec::new();
    for e in &n.edges {
        let id = *native_to_fixture
            .get(&e.source_object_id)
            .ok_or("unmapped edge source")?;
        let mut v = serde_json::to_value(e).map_err(|e| e.to_string())?;
        v["native_source_object_id"] = json!(e.source_object_id);
        v["source_object_id"] = json!(id);
        edges.push(v);
    }
    let mut faces = Vec::new();
    for f in &n.faces {
        let owner = *native_to_fixture
            .get(&f.owner_object_id)
            .ok_or("unmapped face owner")?;
        let sources = f
            .source_objects
            .iter()
            .map(|x| {
                native_to_fixture
                    .get(x)
                    .copied()
                    .ok_or("unmapped face source")
            })
            .collect::<Result<Vec<_>, _>>()?;
        faces.push(json!({"id":f.id,"owner_object_id":owner,"native_owner_object_id":f.owner_object_id,"source_objects":sources,"native_source_objects":f.source_objects,"material":f.material,"region":f.region,"triangles":f.triangles,"area_m2":f.area_m2}));
    }
    let regions=g.regions.values().map(|r|json!({"object_id":r.object_id,"boundary_id":r.boundary_id,"role":r.role,"aliases":r.aliases,"region":r.region,"triangles":r.triangles,"area_m2":r.area_m2})).collect::<Vec<_>>();
    Ok(
        json!({"paths":paths,"network":{"nodes":n.nodes,"edges":edges,"faces":faces,"area_m2":n.area_m2,"authored_area_m2":n.authored_area_m2,"clipped_area_m2":n.clipped_area_m2,"node_lineage":n.node_lineage,"edge_lineage":n.edge_lineage,"face_lineage":n.face_lineage},"regions":regions,"site_region":g.site_region,"exclusions":g.exclusions,"counters":g.counters,"segment_lineage":g.segment_lineage,"native_to_fixture":native_to_fixture}),
    )
}
fn exact_reopen(p: &Project) -> Result<bool, String> {
    let text = p.to_json().map_err(|e| e.to_string())?;
    let q = Project::from_json(&text).map_err(|e| e.to_string())?;
    Ok(q.to_json().map_err(|e| e.to_string())? == text
        && q.geometry_v2_view() == p.geometry_v2_view())
}
fn make_project(v: &Value) -> Result<(Project, BTreeMap<u64, u64>), String> {
    let origin = if v["origin"].is_null() {
        Point2::default()
    } else {
        point(&v["origin"])?
    };
    let mut p = Project::new_v2(
        Crs::Local {
            name: "independent P2 synthetic QA".into(),
        },
        origin,
    )
    .map_err(|e| e.to_string())?;
    if !v["site"].is_null() {
        let r = region(&v["site"])?;
        let id = commit(
            &mut p,
            GeometryCommand::CreateRegion(RegionDraft {
                label: "explicit QA site".into(),
                note: None,
                tint: [110; 3],
                region: r,
                material: MaterialRef::LegacyUnknown,
            }),
        )?;
        commit(
            &mut p,
            GeometryCommand::SetRegionClip {
                site_region: Some(id),
                exclusions: vec![],
            },
        )?;
    }
    let mut ids = BTreeMap::new();
    for row in v["paths"].as_array().ok_or("paths")? {
        let c = curve(v, row)?;
        let width = width(&row["width_knots"])?;
        let fixture = row["object_id"].as_u64().ok_or("fixture id")?;
        let id = commit(
            &mut p,
            GeometryCommand::CreateCurvePath(PathDraft {
                label: format!("QA-{fixture}"),
                curve: c,
                width,
                material: material(&row["material"]),
                priority: row["priority"].as_i64().unwrap_or(0) as i32,
            }),
        )?;
        ids.insert(id, fixture);
    }
    Ok((p, ids))
}
fn case(v: &Value) -> Result<Value, String> {
    let (p, ids) = make_project(v)?;
    let mut x = snapshot(&p, &ids)?;
    x["case"] = v["name"].clone();
    x["exact_save_reopen"] = json!(exact_reopen(&p)?);
    x["native_schema"] = json!(p.schema_version());
    Ok(x)
}
fn p0_migrate(row: &Value, dir: &Path, out: &Path) -> Result<Value, String> {
    let name = row["name"].as_str().ok_or("fixture name")?;
    let source = dir.join(name);
    let raw = std::fs::read(&source).map_err(|e| e.to_string())?;
    let text = std::str::from_utf8(&raw).map_err(|e| e.to_string())?;
    let wire: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let old = Project::from_json(text).map_err(|e| e.to_string())?;
    let old_text = old.to_json().map_err(|e| e.to_string())?;
    let receipt = MigrationReceipt {
        source_schema: wire["schema_version"].as_u64().ok_or("old wire version")? as u32,
        source_sha256: row["source_sha256"]
            .as_str()
            .ok_or("source SHA reference")?
            .into(),
        source_size_bytes: raw.len() as u64,
    };
    let (mut p, migration) = old
        .migrate_geometry_copy_with_receipt(receipt)
        .map_err(|e| e.to_string())?;
    let same_entities = p.entities().eq(old.entities());
    let same_records = p.records() == old.records();
    let same_site = p.site() == old.site();
    let same_frame = p.frame() == old.frame();
    let same_graph = p.design_graph() == old.design_graph();
    let ids = p
        .geometry_v2_view()
        .ok_or("no migrated v2")?
        .paths
        .keys()
        .map(|&id| (id, id))
        .collect::<BTreeMap<_, _>>();
    let mut x = snapshot(&p, &ids)?;
    let saved = p.to_json().map_err(|e| e.to_string())?;
    let filename = out.join(format!("{name}.migrated.json"));
    // Never overwrite an existing original or prior QA output.
    use std::fs::OpenOptions;
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&filename)
        .map_err(|e| e.to_string())?;
    f.write_all(saved.as_bytes()).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    let reread = std::fs::read_to_string(&filename).map_err(|e| e.to_string())?;
    let q = Project::from_json(&reread).map_err(|e| e.to_string())?;
    let exact_disk_reopen = q.to_json().map_err(|e| e.to_string())? == saved
        && q.geometry_v2_view() == p.geometry_v2_view();
    let id = *ids.keys().next().ok_or("empty migrated paths")?;
    let before = p.geometry_v2_view().ok_or("before geometry")?.clone();
    let path = before.paths.get(&id).ok_or("before path")?;
    let original_axis = path.axis_id;
    let original_segments = path.segment_ids.clone();
    let mut changed_width = path.width.clone();
    for knot in &mut changed_width.knots {
        knot.width_m += 0.5;
    }
    commit(
        &mut p,
        GeometryCommand::SetWidthProfile {
            object_id: id,
            width: changed_width,
        },
    )?;
    let after = p.geometry_v2_view().ok_or("after geometry")?.clone();
    let unchanged_segment_ids = after.paths[&id].axis_id == original_axis
        && after.paths[&id].segment_ids == original_segments;
    let node_ids_same = before
        .network
        .nodes
        .iter()
        .map(|n| n.id)
        .collect::<BTreeSet<_>>()
        == after
            .network
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<BTreeSet<_>>();
    let edge_ids_same = before
        .network
        .edges
        .iter()
        .map(|n| n.id)
        .collect::<BTreeSet<_>>()
        == after
            .network
            .edges
            .iter()
            .map(|n| n.id)
            .collect::<BTreeSet<_>>();
    p.undo().map_err(|e| e.to_string())?.ok_or("undo missing")?;
    let undo = p.geometry_v2_view().ok_or("undo geometry")?;
    let undo_exact = undo.paths == before.paths
        && undo.regions == before.regions
        && undo.network == before.network;
    p.redo().map_err(|e| e.to_string())?.ok_or("redo missing")?;
    let redo = p.geometry_v2_view().ok_or("redo geometry")?;
    let redo_exact =
        redo.paths == after.paths && redo.regions == after.regions && redo.network == after.network;
    let original_unchanged = old.to_json().map_err(|e| e.to_string())? == old_text
        && std::fs::read(&source).map_err(|e| e.to_string())? == raw;
    x["case"] = json!(name);
    x["migration"] = json!(migration);
    x["saved_relative_path"] = json!(filename.file_name().unwrap_or_default().to_string_lossy());
    x["checks"] = json!({"same_entities":same_entities,"same_records":same_records,"same_site":same_site,"same_frame":same_frame,"same_graph":same_graph,"exact_disk_reopen":exact_disk_reopen,"original_unchanged":original_unchanged,"unchanged_segment_ids":unchanged_segment_ids,"node_ids_same_after_width_edit":node_ids_same,"edge_ids_same_after_width_edit":edge_ids_same,"undo_exact":undo_exact,"redo_exact":redo_exact,"edited_roundtrip":exact_reopen(&p)?});
    x["width_edit_after"] = snapshot(&p, &ids)?;
    Ok(x)
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let argv = std::env::args_os().skip(1).collect::<Vec<_>>();
    if argv.len() != 3 {
        return Err("specify reference.json, P0 source directory, new output directory".into());
    }
    let d: Value = serde_json::from_slice(&std::fs::read(&argv[0])?)?;
    let p0 = Path::new(&argv[1]);
    let out = Path::new(&argv[2]);
    std::fs::create_dir(out)?;
    let mut results = Vec::new();
    for c in d["cases"].as_array().ok_or("cases")? {
        results.push(
            case(c).unwrap_or_else(|e| json!({"case":c["name"],"project_rejected":true,"error":e})),
        );
    }
    for c in d["invalid_cases"].as_array().ok_or("invalid cases")? {
        let r = make_project(&c["input"]);
        results.push(match r {
            Ok(_) => json!({"case":c["name"],"rejected":false}),
            Err(e) => json!({"case":c["name"],"rejected":true,"error":e}),
        });
    }
    let mut migrations = Vec::new();
    for r in d["p0"].as_array().ok_or("p0")? {
        migrations
            .push(p0_migrate(r, p0, out).unwrap_or_else(|e| json!({"case":r["name"],"error":e})))
    }
    serde_json::to_writer(
        io::stdout().lock(),
        &json!({"cases":results,"migrations":migrations,"note":"Native public project API diagnostics, no physical renderer claim. Project-rejected positive inputs remain explicit scope/diagnostic, not topology passes."}),
    )?;
    io::stdout().write_all(b"\n")?;
    Ok(())
}
