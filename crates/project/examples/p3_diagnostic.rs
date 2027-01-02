//! Developer-only P3 diagnostic. Uses public Project APIs and actual native
//! GeometryV2 derived data. Independent geometry acceptance is tests/p3/check_runs.py.
//! Usage: cargo run --locked -p project --example p3_diagnostic --
//!   tests/p3/reference.json tests/p0 /NEW-output-dir [--subset]
use geometry::{Point2, v2::*};
use procedural::CancelToken;
use project::Project;
use project::composition::*;
use project::geometry_v2::{
    GeometryCommand, GeometryV2, MaterialRef, MigrationReceipt, RegionDraft,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Instant};

type R<T> = Result<T, String>;
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn xy(v: &Value) -> R<Point2> {
    if let Some(a) = v.as_array()
        && a.len() == 2
    {
        return Ok(Point2::new(
            a[0].as_f64().ok_or("x")?,
            a[1].as_f64().ok_or("y")?,
        ));
    }
    serde_json::from_value(v.clone()).map_err(error)
}
fn ring(v: &Value) -> R<Vec<Point2>> {
    v.as_array().ok_or("ring")?.iter().map(xy).collect()
}
fn region(v: &Value) -> R<Region2> {
    Ok(Region2 {
        outer: ring(&v["outer"])?,
        holes: v["holes"]
            .as_array()
            .ok_or("holes")?
            .iter()
            .map(ring)
            .collect::<R<_>>()?,
    })
}
fn text(v: &Value) -> R<&str> {
    v.as_str().ok_or_else(|| "expected string".into())
}
fn number(v: &Value) -> R<u64> {
    v.as_u64().ok_or_else(|| "expected integer".into())
}
fn array(v: &Value) -> R<&Vec<Value>> {
    v.as_array().ok_or_else(|| "expected array".into())
}
fn write_project(dir: &Path, name: &str, p: &Project) -> R<String> {
    let filename = format!("{name}.json");
    let raw = p.to_json().map_err(error)?;
    let path = dir.join(&filename);
    // Exclusive output location; reject accidental overwrite.
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(error)?;
    use std::io::Write;
    f.write_all(raw.as_bytes()).map_err(error)?;
    Ok(filename)
}
fn cmd(p: &mut Project, c: GeometryCommand) -> R<u64> {
    p.commit_geometry(p.revision(), c)
        .map(|d| d.id)
        .map_err(error)
}
fn add_region(p: &mut Project, r: Region2, label: String) -> R<u64> {
    cmd(
        p,
        GeometryCommand::CreateRegion(RegionDraft {
            label,
            note: None,
            tint: [100, 75, 75],
            region: r,
            material: MaterialRef::Conceptual {
                name: "P3 QA no-go".into(),
            },
        }),
    )
}
fn prepare(
    source_dir: &Path,
    dir: &Path,
    c: &Value,
) -> R<(Project, CompositionId, CompositionRecipe, String)> {
    let source = source_dir.join(text(&c["source"])?);
    let bytes = std::fs::read(&source).map_err(error)?;
    let sha = hash(&bytes);
    if sha != text(&c["source_sha256"])? || bytes.len() as u64 != number(&c["source_size_bytes"])? {
        return Err("immutable raw source SHA/size changed".into());
    }
    let original =
        Project::from_json(std::str::from_utf8(&bytes).map_err(error)?).map_err(error)?;
    let (v16, _) = original
        .migrate_geometry_copy_with_receipt(MigrationReceipt {
            source_schema: original.schema_version(),
            source_size_bytes: bytes.len() as u64,
            source_sha256: sha,
        })
        .map_err(error)?;
    let raw16 = v16.to_json().map_err(error)?;
    write_project(dir, &format!("{}-v16", text(&c["name"])?), &v16)?;
    let (mut p, _) = v16
        .migrate_composition_copy_with_receipt(CompositionMigrationReceipt {
            source_schema: 16,
            source_size_bytes: raw16.len() as u64,
            source_sha256: hash(raw16.as_bytes()),
        })
        .map_err(error)?;
    let boundary = number(&c["source_region_id"])?;
    if c["site_hole_added"].as_bool().unwrap_or(false) {
        cmd(
            &mut p,
            GeometryCommand::ReplaceRegion {
                object_id: boundary,
                region: region(&c["site"])?,
            },
        )?;
    }
    let mut exclusions = Vec::new();
    for m in array(&c["masks"])? {
        let label = text(&m["id"])?;
        if label.starts_with("plant-") {
            // Existing plants already resolve circumscribed mature crown
            // occupancy. A larger independent test design mask is an explicit
            // authored QA input, however: never silently assume a 1m shrub
            // has the reference's 1.5m protected radius.
            let source_id = number(&m["source_id"])?;
            let Some(project::Artifact::Plant { plant }) = p.record(source_id) else {
                return Err(format!("missing actual QA plant {source_id}"));
            };
            let reg = region(&m["region"])?;
            let expected_radius = reg
                .outer
                .iter()
                .map(|v| v.distance(plant.position))
                .fold(0., f64::max);
            if expected_radius > plant.mature_crown_m * 0.5 + 1e-9 {
                exclusions.push(add_region(
                    &mut p,
                    reg,
                    format!("P3 QA explicit plant setback {source_id}"),
                )?);
            }
            continue;
        }
        if let Some(id) = m["source_id"].as_u64() {
            exclusions.push(id);
        } else {
            exclusions.push(add_region(
                &mut p,
                region(&m["region"])?,
                format!("P3 QA {label}"),
            )?);
        }
    }
    let guides = array(&c["guides"])?
        .iter()
        .map(number)
        .collect::<R<Vec<_>>>()?;
    let mut anchors = Vec::new();
    for v in array(&c["entrances"])? {
        anchors.push(Anchor {
            id: AnchorId(number(&v["id"])?),
            at: xy(&v["xy"])?,
            role: AnchorRole::Entrance,
        });
    }
    for (i, v) in array(&c["attractors"])?.iter().enumerate() {
        anchors.push(Anchor {
            id: AnchorId(100 + i as u64),
            at: xy(&v["xy"])?,
            role: AnchorRole::Attractor,
        });
    }
    let recipe = CompositionRecipe {
        boundary,
        guides,
        exclusions,
        anchors,
        graph: graph(c, RecipeStyle::Bioflow)?,
        seed: 42,
        local_mask: None,
    };
    let delta = p
        .edit_composition(
            p.revision(),
            CompositionCommand::Create {
                label: format!("P3 QA {}", text(&c["name"])?),
                recipe: recipe.clone(),
            },
        )
        .map_err(error)?;
    let id = CompositionId(delta.id);
    let path = write_project(dir, &format!("{}-prepared", text(&c["name"])?), &p)?;
    if std::fs::read(source).map_err(error)? != bytes {
        return Err("original source bytes altered".into());
    }
    Ok((p, id, recipe, path))
}
fn graph(case: &Value, style: RecipeStyle) -> R<CompositionGraph> {
    let mut g = CompositionGraph::preset(style);
    for node in &mut g.nodes {
        match &mut node.operator {
            Operator::Network {
                width_m,
                clearance_m,
                max_grade,
                ..
            } => {
                *width_m = case["path_width_m"].as_f64().ok_or("width")?;
                *clearance_m = case["site_clearance_m"].as_f64().ok_or("clearance")?;
                *max_grade = case["max_longitudinal_grade_percent"].as_f64();
            }
            Operator::ResidualZones { min_area_m2 } => {
                *min_area_m2 = case["zone_min_area_m2"].as_f64().ok_or("min zone")?
            }
            _ => {}
        }
    }
    Ok(g)
}
fn style(seed: u64) -> RecipeStyle {
    match (seed - 42) % 3 {
        0 => RecipeStyle::Bioflow,
        1 => RecipeStyle::GreenRooms,
        _ => RecipeStyle::Radial,
    }
}
fn style_name(s: RecipeStyle) -> &'static str {
    match s {
        RecipeStyle::Bioflow => "bioflow",
        RecipeStyle::GreenRooms => "green_rooms",
        RecipeStyle::Radial => "radial",
    }
}
fn native_snapshot(p: &Project) -> R<Value> {
    let g = p.geometry_v2_view().ok_or("no canonical geometry")?;
    let policy = GeometryV2::policy();
    let mut paths = Vec::new();
    for a in g.paths.values() {
        let flat = flatten(&a.curve, &policy).map_err(error)?;
        let footprint = path_footprint(&a.curve, &a.width, &policy).map_err(error)?;
        paths.push(json!({
            "object_id":a.object_id,"axis_id":a.axis_id,"curve":a.curve,
            "width":a.width,"native_segment_ids":a.segment_ids,
            "flattened":flat,"footprint":footprint,"material":a.material,"priority":a.priority
        }));
    }
    let n = p.network_snapshot().ok_or("no network")?;
    let faces = n
        .faces
        .iter()
        .map(|f| {
            json!({
                "id":f.id,"owner_object_id":f.owner_object_id,"source_objects":f.source_objects,
                "region":f.region,"triangles":f.triangles,"area_m2":f.area_m2,"material":f.material,
            })
        })
        .collect::<Vec<_>>();
    let regions = g
        .regions
        .values()
        .map(|r| {
            json!({
                "object_id":r.object_id,"boundary_id":r.boundary_id,"region":r.region,
                "triangles":r.triangles,"area_m2":r.area_m2,"role":r.role,"material":r.material,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"paths":paths,"regions":regions,"network":{
        "nodes":n.nodes,"edges":n.edges,"faces":faces,"area_m2":n.area_m2,
        "membership_residual_m2":n.membership_residual_m2,"membership_residual_events":n.membership_residual_events,
        "node_lineage":n.node_lineage,"edge_lineage":n.edge_lineage,"face_lineage":n.face_lineage,
    }}))
}
fn export_input(input: &EvaluationInput) -> R<Value> {
    let mut triangles = Vec::new();
    if let Some(src) = &input.terrain {
        let tin = src.build().map_err(error)?;
        triangles = tin
            .triangles
            .iter()
            .map(|t| {
                t.map(|i| {
                    let s = tin.samples[i];
                    [s.at.x, s.at.y, s.elevation]
                })
            })
            .collect();
    }
    let exclusions = input
        .exclusions
        .iter()
        .flat_map(|s| s.region.regions.iter())
        .collect::<Vec<_>>();
    let entrances = input
        .anchors
        .iter()
        .filter(|a| a.role == AnchorRole::Entrance)
        .map(|a| json!({"id":a.id,"xy":[a.at.x,a.at.y]}))
        .collect::<Vec<_>>();
    Ok(
        json!({"boundary":input.boundary,"exclusions":exclusions,"entrances":entrances,
        "terrain_triangles_xyz":triangles,"raw_input":input}),
    )
}
#[allow(clippy::too_many_arguments)] // Explicit independent witness context, not production API.
fn evaluate_case(
    p: &Project,
    id: CompositionId,
    r: &CompositionRecipe,
    c: &Value,
    seed: u64,
    s: RecipeStyle,
    dir: &Path,
    kind: &str,
) -> R<(Value, Option<PreparedComposition>)> {
    let name = text(&c["name"])?;
    let mut draft = r.clone();
    draft.graph = graph(c, s)?;
    draft.seed = seed;
    let before = p.to_json().map_err(error)?;
    let revision = p.revision();
    let current_token = p.history_token();
    let t = Instant::now();
    let result = p.prepare_composition_draft(
        Some(id),
        "P3 QA".into(),
        draft,
        &CancelToken::default(),
        EvaluationLimits::default(),
    );
    let ms = t.elapsed().as_secs_f64() * 1000.;
    let mutated = before != p.to_json().map_err(error)?
        || revision != p.revision()
        || current_token != p.history_token();
    let mut row = json!({"case":name,"seed":seed,"recipe":style_name(s),"kind":kind,"wall_ms":ms,"mutated":mutated});
    match result {
        Err(e) => {
            row["error"] = json!(e.to_string());
            Ok((row, None))
        }
        Ok(pr) => {
            let new = pr.preview_project();
            let g = new.geometry_v2_view().ok_or("candidate no geometry")?;
            let old = p.geometry_v2_view().ok_or("base no geometry")?;
            let newpaths = g
                .paths
                .keys()
                .filter(|i| !old.paths.contains_key(i))
                .copied()
                .collect::<Vec<_>>();
            let newregions = g
                .regions
                .keys()
                .filter(|i| !old.regions.contains_key(i))
                .copied()
                .collect::<Vec<_>>();
            let candidate = write_project(
                dir,
                &format!("{name}-{seed}-{}-{kind}-candidate", style_name(s)),
                new,
            )?;
            row["candidate_file"] = json!(candidate);
            row["input"] = export_input(pr.input())?;
            row["snapshot"] = native_snapshot(new)?;
            row["generated_path_ids"] = json!(newpaths);
            row["generated_zone_ids"] = json!(newregions);
            row["result"] = json!(pr.result());
            row["owners"] = json!(pr.owners());
            row["phase_ms"] = json!(pr.timings());
            row["input_digest"] = json!(pr.input_digest());
            row["result_digest"] = json!(pr.result_digest());
            Ok((row, Some(pr)))
        }
    }
}

fn box_region(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
    Region2 {
        outer: vec![
            Point2::new(x0, y0),
            Point2::new(x1, y0),
            Point2::new(x1, y1),
            Point2::new(x0, y1),
        ],
        holes: vec![],
    }
}
fn local_mask_witnesses(
    p: &Project,
    after: &Project,
    id: CompositionId,
    recipe: &CompositionRecipe,
    c: &Value,
    dir: &Path,
) -> R<Value> {
    let name = text(&c["name"])?;
    let mut cut = after.clone();
    let g = cut.geometry_v2_view().ok_or("geometry")?;
    let rec = cut
        .composition_view()
        .and_then(|s| s.get(id))
        .ok_or("composition")?;
    // Freeze a definitely connected mask strictly inside a native generated
    // zone triangle. A broad bbox half could split a concave site before the
    // intended protected-author cut check, testing the wrong refusal reason.
    let mut chosen: Option<(f64, u64, Region2)> = None;
    for owner in rec.ownership.iter().filter(|o| o.active && !o.pinned) {
        let Some(reg) = g.regions.get(&owner.object_id) else {
            continue;
        };
        for t in &reg.triangles {
            let center = Point2::new(
                (t[0].x + t[1].x + t[2].x) / 3.,
                (t[0].y + t[1].y + t[2].y) / 3.,
            );
            let dist = (0..3)
                .map(|j| {
                    let a = t[j];
                    let b = t[(j + 1) % 3];
                    let dx = b.x - a.x;
                    let dy = b.y - a.y;
                    ((dx * (center.y - a.y) - dy * (center.x - a.x)).abs()) / dx.hypot(dy)
                })
                .fold(f64::INFINITY, f64::min);
            let h = dist / 3.;
            let size = 4. * h * h;
            if h.is_finite()
                && size > 0.02
                && size < reg.area_m2 - 0.02
                && chosen.as_ref().is_none_or(|q| size > q.0)
            {
                chosen = Some((
                    size,
                    reg.object_id,
                    box_region(center.x - h, center.y - h, center.x + h, center.y + h),
                ));
            }
        }
    }
    let (_, obj, cutter) =
        chosen.ok_or("no generated zone has a suitable interior test rectangle")?;
    let reg = &g.regions[&obj];
    let inside = intersection(
        &MultiRegion2 {
            regions: vec![reg.region.clone()],
        },
        &MultiRegion2 {
            regions: vec![cutter.clone()],
        },
    )
    .map_err(error)?
    .area_m2();
    if !(inside > 0.01 && inside < reg.area_m2 - 0.01) {
        return Err("test local cutter did not cross actual output".into());
    }
    let mask = add_region(&mut cut, cutter, "P3 QA crossing local mask".into())?;
    let mut draft = recipe.clone();
    draft.local_mask = Some(mask);
    let before = write_project(dir, &format!("{name}-tx-local-refusal-before"), &cut)?;
    let refusal = cut.prepare_composition_draft(
        Some(id),
        "P3 QA".into(),
        draft,
        &CancelToken::default(),
        EvaluationLimits::default(),
    );
    let Err(refusal) = refusal else {
        return Err("local mask cutting live output accepted".into());
    };
    let after = write_project(dir, &format!("{name}-tx-local-refusal-after"), &cut)?;
    let mut result = json!({"local_refusal_before":before,"local_refusal_after":after,"local_refusal_mask":mask,"local_refusal_crossed":obj,"local_refusal_error":refusal.to_string()});
    if name == "A" {
        let mut local = p.clone();
        let mask = add_region(
            &mut local,
            box_region(1., 1., 99., 69.),
            "P3 QA positive local mask".into(),
        )?;
        let base = write_project(dir, "A-tx-local-base", &local)?;
        let mut draft = recipe.clone();
        draft.local_mask = Some(mask);
        let one = local
            .prepare_composition_draft(
                Some(id),
                "P3 QA local".into(),
                draft.clone(),
                &CancelToken::default(),
                EvaluationLimits::default(),
            )
            .map_err(error)?;
        let ids1 = one.owners().iter().map(|(_, i)| *i).collect::<Vec<_>>();
        local
            .apply_composition(local.revision(), one, "Local first".into())
            .map_err(error)?;
        let first = write_project(dir, "A-tx-local-first", &local)?;
        draft.seed = 43;
        draft.graph = graph(c, RecipeStyle::GreenRooms)?;
        let two = local
            .prepare_composition_draft(
                Some(id),
                "P3 QA local".into(),
                draft,
                &CancelToken::default(),
                EvaluationLimits::default(),
            )
            .map_err(error)?;
        let ids2 = two.owners().iter().map(|(_, i)| *i).collect::<Vec<_>>();
        local
            .apply_composition(local.revision(), two, "Local second".into())
            .map_err(error)?;
        let second = write_project(dir, "A-tx-local-second", &local)?;
        result["local_positive"] = json!({"base":base,"first":first,"second":second,"mask":mask,"first_owners":ids1,"second_owners":ids2});
    }
    Ok(result)
}
fn run_transactions(
    p: &Project,
    id: CompositionId,
    r: &CompositionRecipe,
    c: &Value,
    dir: &Path,
    accepted: &[(u64, RecipeStyle, PreparedComposition)],
) -> R<Value> {
    let name = text(&c["name"])?;
    if accepted.len() < 3 {
        return Err("fewer than 3 accepted actual alternatives".into());
    }
    let mut live = p.clone();
    let before = write_project(dir, &format!("{name}-tx-before"), &live)?;
    // Cancelled prepare must refuse and leave author/history state unchanged;
    // merely dropping immutable preview is also checked.
    let ct = CancelToken::default();
    ct.cancel();
    if live
        .prepare_composition(id, 42, &ct, EvaluationLimits::default())
        .is_ok()
    {
        return Err("cancel request accepted".into());
    }
    let canceled = write_project(dir, &format!("{name}-tx-canceled"), &live)?;
    let chosen = accepted[0].2.clone();
    let other = accepted[1..3]
        .iter()
        .enumerate()
        .map(|(i, x)| (format!("Variant {}", i + 2), x.2.clone()))
        .collect();
    let revision = live.revision();
    live.apply_composition_variants(revision, chosen, "Variant 1".into(), other)
        .map_err(error)?;
    let rev_after = live.revision();
    let after = write_project(dir, &format!("{name}-tx-after"), &live)?;
    live.undo().map_err(error)?.ok_or("no undo")?;
    let undo = write_project(dir, &format!("{name}-tx-undo"), &live)?;
    live.redo().map_err(error)?.ok_or("no redo")?;
    let redo = write_project(dir, &format!("{name}-tx-redo"), &live)?;
    let raw = live.to_json().map_err(error)?;
    let reopened = Project::from_json(&raw).map_err(error)?;
    let reopened_file = write_project(dir, &format!("{name}-tx-reopened"), &reopened)?;
    let saved_alternative = reopened
        .composition_view()
        .and_then(|s| s.get(id))
        .and_then(|r| r.variants.get(1))
        .ok_or("saved alternative absent")?
        .clone();
    let before_saved = reopened.to_json().map_err(error)?;
    let saved_preview = reopened
        .prepare_saved_variant(
            id,
            saved_alternative.id,
            &CancelToken::default(),
            EvaluationLimits::default(),
        )
        .map_err(error)?;
    if saved_preview.result_digest() != saved_alternative.result_digest
        || reopened.to_json().map_err(error)? != before_saved
    {
        return Err("saved alternative not exact immutable preview".into());
    }
    let saved_preview_file = write_project(
        dir,
        &format!("{name}-tx-saved-variant-preview"),
        saved_preview.preview_project(),
    )?;
    let saved_preview_owners = saved_preview.owners().to_vec();
    let local_witness = local_mask_witnesses(p, &reopened, id, r, c, dir)?;
    // Stale exact prepared object, not synthetic command.
    let mut stale = p.clone();
    let mut stale_recipe = r.clone();
    stale_recipe.seed = 999;
    stale
        .edit_composition(
            stale.revision(),
            CompositionCommand::Replace {
                id,
                recipe: stale_recipe,
            },
        )
        .map_err(error)?;
    let stale_before = write_project(dir, &format!("{name}-tx-stale-before"), &stale)?;
    if stale
        .apply_composition(
            stale.revision(),
            accepted[0].2.clone(),
            "STALE SHOULD FAIL".into(),
        )
        .is_ok()
    {
        return Err("stale prepared candidate unexpectedly applied".into());
    }
    let stale_after = write_project(dir, &format!("{name}-tx-stale-after"), &stale)?;
    // Actual protected native output, modify authored width first, then pin.
    // Prefer a zone for viable regeneration (path pins may partition required
    // entrances; if infeasible separately report rather than suppress).
    let record = live
        .composition_view()
        .ok_or("state")?
        .get(id)
        .ok_or("record")?;
    let owners = record.ownership.clone();
    let g = live.geometry_v2_view().ok_or("geometry")?;
    let pin = owners
        .iter()
        .filter(|o| o.active && g.regions.contains_key(&o.object_id))
        .min_by(|a, b| {
            g.regions[&a.object_id]
                .area_m2
                .total_cmp(&g.regions[&b.object_id].area_m2)
        })
        .ok_or("no zone to pin")?
        .clone();
    live.edit_composition(
        live.revision(),
        CompositionCommand::Pin {
            id,
            key: pin.key.clone(),
            pinned: true,
        },
    )
    .map_err(error)?;
    if !live.composition_output_protected(id, &pin.key) {
        return Err("pin does not protect actual output".into());
    }
    let pin_before = write_project(dir, &format!("{name}-tx-pin-before"), &live)?;
    // Independent manual canonical geometry + material edits on generated
    // author, no pin flag. Add a proper interior hole using the actual native
    // triangulation, small enough to remain below the generated zone minimum.
    let mut manual = reopened.clone();
    let authored = manual
        .geometry_v2_view()
        .ok_or("manual geometry")?
        .regions
        .get(&pin.object_id)
        .ok_or("manual region")?;
    let mut changed_region = authored.region.clone();
    let mut candidates = Vec::new();
    for t in &authored.triangles {
        let center = Point2::new(
            (t[0].x + t[1].x + t[2].x) / 3.,
            (t[0].y + t[1].y + t[2].y) / 3.,
        );
        let dist = (0..3)
            .map(|j| {
                let a = t[j];
                let b = t[(j + 1) % 3];
                let dx = b.x - a.x;
                let dy = b.y - a.y;
                (dx * (center.y - a.y) - dy * (center.x - a.x)).abs() / dx.hypot(dy)
            })
            .fold(f64::INFINITY, f64::min);
        let h = (dist / 3.).min(0.7);
        if h.is_finite() && 4. * h * h > 0.02 {
            candidates.push((h, center));
        }
    }
    let (h, center) = candidates
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .ok_or("manual native zone has no valid interior hole")?;
    let mut hole = box_region(center.x - h, center.y - h, center.x + h, center.y + h).outer;
    hole.reverse();
    changed_region.holes.push(hole);
    cmd(
        &mut manual,
        GeometryCommand::ReplaceRegion {
            object_id: pin.object_id,
            region: changed_region,
        },
    )?;
    cmd(
        &mut manual,
        GeometryCommand::SetMaterialPriority {
            object_id: pin.object_id,
            material: MaterialRef::Conceptual {
                name: "P3 QA manual material".into(),
            },
            priority: 0,
        },
    )?;
    if !manual.composition_output_protected(id, &pin.key) {
        return Err("manual canonical change not protected".into());
    }
    let manual_before = write_project(dir, &format!("{name}-tx-manual-before"), &manual)?;
    let saved = manual
        .composition_view()
        .and_then(|s| s.get(id))
        .and_then(|r| r.active_variant)
        .ok_or("active saved variant missing")?;
    if manual
        .prepare_saved_variant(
            id,
            saved,
            &CancelToken::default(),
            EvaluationLimits::default(),
        )
        .is_ok()
    {
        return Err("saved variant not marked stale after protected source edit".into());
    }
    let mut chosen_seed = None;
    let mut last_error = String::new();
    for seed in (80..85).chain(42..45) {
        let mut recipe = r.clone();
        recipe.seed = seed;
        recipe.graph = graph(c, style(42 + (seed - 42) % 3))?;
        match live.prepare_composition_draft(
            Some(id),
            "P3 QA".into(),
            recipe,
            &CancelToken::default(),
            EvaluationLimits::default(),
        ) {
            Ok(candidate) => {
                match live.apply_composition(
                    live.revision(),
                    candidate,
                    format!("Pinned reseed {seed}"),
                ) {
                    Ok(_) => {
                        chosen_seed = Some(seed);
                        break;
                    }
                    Err(e) => last_error = e.to_string(),
                }
            }
            Err(e) => last_error = e.to_string(),
        }
    }
    let seed = chosen_seed.ok_or(format!("pin regeneration no viable result: {last_error}"))?;
    let pin_after = write_project(dir, &format!("{name}-tx-pin-after"), &live)?;
    let mut manual_recipe = r.clone();
    manual_recipe.seed = seed;
    manual_recipe.graph = graph(c, style(42 + (seed - 42) % 3))?;
    let mut manual_reseed = None;
    let mut manual_error = String::new();
    for try_seed in std::iter::once(seed).chain((80..85).filter(|x| *x != seed)) {
        manual_recipe.seed = try_seed;
        manual_recipe.graph = graph(c, style(42 + (try_seed - 42) % 3))?;
        let before = manual.to_json().map_err(error)?;
        let prep = manual.prepare_composition_draft(
            Some(id),
            "P3 QA".into(),
            manual_recipe.clone(),
            &CancelToken::default(),
            EvaluationLimits::default(),
        );
        let applied = prep.and_then(|candidate| {
            manual.apply_composition(
                manual.revision(),
                candidate,
                "Manual geometry/material reseed".into(),
            )
        });
        match applied {
            Ok(_) => {
                manual_reseed = Some(try_seed);
                break;
            }
            Err(e) => {
                manual_error = e.to_string();
                if manual.to_json().map_err(error)? != before {
                    return Err("manual failed regeneration mutated actual project".into());
                }
            }
        }
    }
    let manual_seed = manual_reseed.ok_or(format!(
        "manual geometry regeneration no viable result: {manual_error}"
    ))?;
    let manual_after = write_project(dir, &format!("{name}-tx-manual-after"), &manual)?;
    let mut out = json!({
      "before":before,"after":after,"canceled":canceled,"undo":undo,"redo":redo,
      "reopened":reopened_file,"stale_before":stale_before,"stale_after":stale_after,
      "pin_before":pin_before,"pin_after":pin_after,"pinned_id":pin.object_id,
      "pinned_kind":"regions","manual_before":manual_before,"manual_after":manual_after,"manual_reseed":manual_seed,"saved_preview_file":saved_preview_file,"saved_preview_owners":saved_preview_owners,"saved_alternative_id":saved_alternative.id,"pinned_reseed":seed,"before_revision":revision,"after_revision":rev_after
    });
    for (k, v) in local_witness.as_object().ok_or("bad local witness")? {
        out[k] = v.clone();
    }
    Ok(out)
}
fn stream_run(dir: &Path, row: Value, paths: &mut Vec<String>) -> R<()> {
    let filename = format!(
        "run-{}-{}-{}-{}.json",
        text(&row["case"])?,
        number(&row["seed"])?,
        text(&row["recipe"])?,
        text(&row["kind"])?
    );
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(&filename))
        .map_err(error)?;
    serde_json::to_writer(f, &row).map_err(error)?;
    paths.push(filename);
    Ok(())
}
#[allow(clippy::too_many_arguments)] // Compact QA progress index, no production API.
fn index(
    dir: &Path,
    name: &str,
    runs: &[String],
    files: &serde_json::Map<String, Value>,
    transactions: &serde_json::Map<String, Value>,
    tx_errors: &serde_json::Map<String, Value>,
    prep_errors: &serde_json::Map<String, Value>,
    complete: bool,
) -> R<()> {
    let data = json!({"schema":"landscapethat-p3-actual/2","prepared_files":files,"run_files":runs,"transactions":transactions,
        "transaction_errors":tx_errors,"preparation_errors":prep_errors,"complete":complete});
    let tmp = dir.join("index-tmp.json");
    std::fs::write(&tmp, serde_json::to_vec(&data).map_err(error)?).map_err(error)?;
    std::fs::rename(&tmp, dir.join(name)).map_err(error)?;
    Ok(())
}
fn main() -> R<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() < 3 {
        return Err("expected reference, P0 source dir, new output dir [--subset] [--case A|B|C|A-blocked] [--baseline-only]".into());
    }
    let mut subset = false;
    let mut case_filter = Vec::new();
    let mut baseline_only = false;
    let mut at = 3;
    while at < args.len() {
        match args[at].as_str() {
            "--subset" => subset = true,
            "--case" => {
                at += 1;
                case_filter.push(args.get(at).ok_or("missing case name")?.clone());
            }
            "--baseline-only" => baseline_only = true,
            _ => return Err(format!("unknown diagnostic argument {}", args[at])),
        }
        at += 1;
    }
    let reference: Value =
        serde_json::from_slice(&std::fs::read(&args[0]).map_err(error)?).map_err(error)?;
    let sources = Path::new(&args[1]);
    let dir = Path::new(&args[2]);
    std::fs::create_dir(dir).map_err(error)?;
    let seeds = array(&reference["seeds"])?;
    let seeds = if subset {
        &seeds[..3]
    } else {
        seeds.as_slice()
    };
    let mut runs = Vec::new();
    let mut files = serde_json::Map::new();
    let mut transactions = serde_json::Map::new();
    let mut tx_errors = serde_json::Map::new();
    let mut prep_errors = serde_json::Map::new();
    for case in array(&reference["cases"])?
        .iter()
        .chain(array(&reference["infeasible_cases"])?)
    {
        let name = text(&case["name"])?;
        if !case_filter.is_empty() && !case_filter.iter().any(|x| x == name) {
            continue;
        }
        eprintln!("fixture {name}");
        let (p, id, recipe, file) = match prepare(sources, dir, case) {
            Ok(v) => v,
            Err(e) => {
                prep_errors.insert(name.into(), json!(e));
                index(
                    dir,
                    "progress.json",
                    &runs,
                    &files,
                    &transactions,
                    &tx_errors,
                    &prep_errors,
                    false,
                )?;
                continue;
            }
        };
        files.insert(name.into(), json!(file));
        index(
            dir,
            "progress.json",
            &runs,
            &files,
            &transactions,
            &tx_errors,
            &prep_errors,
            false,
        )?;
        let negative = case["expected_infeasible"].as_bool().unwrap_or(false);
        let range = if negative { &seeds[..1] } else { seeds };
        let mut accepted = Vec::new();
        for v in range {
            let seed = number(v)?;
            let s = style(seed);
            let (row, pr) = evaluate_case(&p, id, &recipe, case, seed, s, dir, "baseline")?;
            eprintln!(
                "  {seed} {} {}",
                style_name(s),
                row.get("error")
                    .map(Value::to_string)
                    .unwrap_or_else(|| format!(
                        "PASS {:.1} ms",
                        row["wall_ms"].as_f64().unwrap_or(0.)
                    ))
            );
            if let Some(pr) = pr
                && accepted.len() < 3
            {
                accepted.push((seed, s, pr));
            }
            stream_run(dir, row, &mut runs)?;
            index(
                dir,
                "progress.json",
                &runs,
                &files,
                &transactions,
                &tx_errors,
                &prep_errors,
                false,
            )?;
        }
        if !negative && !baseline_only {
            // Compare all three recipe operators at exactly seed42 and the
            // same immutable source, not just seed+style changing together.
            for s in [RecipeStyle::GreenRooms, RecipeStyle::Radial] {
                let row = evaluate_case(&p, id, &recipe, case, 42, s, dir, "recipe_compare")?.0;
                stream_run(dir, row, &mut runs)?;
                index(
                    dir,
                    "progress.json",
                    &runs,
                    &files,
                    &transactions,
                    &tx_errors,
                    &prep_errors,
                    false,
                )?;
            }
            if let Some((seed, s, _)) = accepted.first() {
                let row = evaluate_case(&p, id, &recipe, case, *seed, *s, dir, "repeat")?.0;
                stream_run(dir, row, &mut runs)?;
                index(
                    dir,
                    "progress.json",
                    &runs,
                    &files,
                    &transactions,
                    &tx_errors,
                    &prep_errors,
                    false,
                )?;
            }
            match run_transactions(&p, id, &recipe, case, dir, &accepted) {
                Ok(t) => {
                    transactions.insert(name.into(), t);
                }
                Err(e) => {
                    eprintln!("  TX FAIL: {e}");
                    tx_errors.insert(name.into(), json!(e));
                }
            }
        }
        index(
            dir,
            "progress.json",
            &runs,
            &files,
            &transactions,
            &tx_errors,
            &prep_errors,
            false,
        )?;
    }
    index(
        dir,
        "actual.json",
        &runs,
        &files,
        &transactions,
        &tx_errors,
        &prep_errors,
        case_filter.is_empty() && !baseline_only,
    )?;
    Ok(())
}
