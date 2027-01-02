//! Independent P5 actual product witness, not a simulator. Usage: <recovered samples root> <new output dir>.
use asset_format::{ValidatedPackage, validate_package};
use geometry::Point2;
use hardscape::{
    Bounds2, CancelToken, EarthworkInput, EdgeSpec, GradeOperation, LayPattern, LayoutInput,
    LayoutKind, WorkLimits,
};
use project::asset_catalog::{
    AssetCatalogMigrationReceipt, PackageLibrary, build_project_bundle, restore_project_bundle,
};
use project::detail::{
    AssetArrayRequest, ConstructionDraft, ConstructionMaterial, DetailMigrationReceipt,
    MaterialMapping, ScaleProvenance, VerticalDatum,
};
use project::survey::{DwgSetup, LayerRole as SurveyLayerRole};
use project::{Artifact, Command, Crs, Project, SourceKind, SourceLayer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};
use terrain::{Sample, TerrainSource};

type R<T> = Result<T, Box<dyn std::error::Error>>;
fn check(ok: bool, msg: &str) -> R<()> {
    if ok { Ok(()) } else { Err(msg.into()) }
}
fn sha(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn write(path: &Path, b: &[u8]) -> R<()> {
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}
fn data(out: &Path, name: &str, v: &Value) -> R<String> {
    let f = format!("{name}.json");
    write(&out.join(&f), &serde_json::to_vec(v)?)?;
    Ok(f)
}
fn save(out: &Path, name: &str, p: &Project) -> R<String> {
    let f = format!("{name}.json");
    write(&out.join(&f), p.to_json()?.as_bytes())?;
    Ok(f)
}
fn load(path: &Path) -> R<Project> {
    let raw = fs::read(path)?;
    let p = Project::from_json(std::str::from_utf8(&raw)?)?;
    let (p, raw) = if p.schema_version() == 17 {
        let (p, _) = p.migrate_asset_catalog_copy_with_receipt(AssetCatalogMigrationReceipt {
            source_schema: 17,
            source_size_bytes: raw.len() as u64,
            source_sha256: sha(&raw),
        })?;
        let raw = p.to_json()?.into_bytes();
        (p, raw)
    } else {
        (p, raw)
    };
    check(p.schema_version() == 18, "actual P4 source expected")?;
    let (p, _) = p.migrate_detail_copy_with_receipt(DetailMigrationReceipt {
        source_schema: 18,
        source_size_bytes: raw.len() as u64,
        source_sha256: sha(&raw),
    })?;
    Ok(p)
}
fn package(samples: &Path, name: &str) -> R<ValidatedPackage> {
    Ok(validate_package(&fs::read(
        samples.join("assets").join(format!("{name}.lta")),
    )?)?)
}
#[allow(clippy::too_many_arguments)] // Independent matrix descriptor; not production API.
fn layout_case(
    p: &mut Project,
    out: &Path,
    name: &str,
    source: u64,
    pattern: Option<LayPattern>,
    format: Option<[f64; 2]>,
    rotation: f64,
    edge: bool,
    material: &ValidatedPackage,
) -> R<Value> {
    let mut draft = ConstructionDraft::default();
    draft.layout.kind = if pattern.is_some() {
        LayoutKind::Unit
    } else {
        LayoutKind::Loose
    };
    draft.layout.pattern = pattern;
    draft.layout.format_mm = format;
    draft.layout.joint_mm = pattern.map(|_| 3.);
    draft.layout.origin = Point2::new(0.31, -0.27);
    draft.layout.rotation_deg = rotation;
    draft.layout.bond_fraction = 0.5;
    let mapped = ConstructionMaterial::Package {
        identity: material.identity().clone(),
        mapping: MaterialMapping {
            repeat_m: [1.25, 0.75],
            origin_xy: Point2::new(0.2, -0.4),
            rotation_deg: 23.,
            scale_provenance: ScaleProvenance::UserAssumption,
        },
    };
    draft.layers[0].material = mapped.clone();
    draft.layers[0].thickness_mm = 60.;
    draft.layers[1].thickness_mm = 150.;
    draft.spare_percent = pattern.map(|_| 7.5);
    draft.material_packages.push(material.clone());
    if edge {
        draft.layout.edging = Some(EdgeSpec {
            width_mm: 120.,
            include_holes: true,
        });
        draft.edge_material = Some(mapped);
    }
    let base = p.to_json()?;
    let before_file = save(out, &format!("{name}-before"), p)?;
    let start = p.revision();
    let cancel = CancelToken::default();
    let limits = WorkLimits::default();
    let t = std::time::Instant::now();
    let prepared = p.prepare_construction(source, draft.clone(), limits, &cancel)?;
    let ms = t.elapsed().as_secs_f64() * 1000.;
    check(
        p.to_json()? == base && p.revision() == start,
        "construction preview mutated project",
    )?;
    let owner = prepared.owner_id();
    let input = LayoutInput {
        domain: prepared.preview_project().construction_domain(owner)?,
        recipe: draft.layout.clone(),
        top_thickness_mm: draft.layers[0].thickness_mm,
        layer_thicknesses_mm: draft
            .layers
            .iter()
            .skip(1)
            .map(|x| x.thickness_mm)
            .collect(),
        spare_percent: draft.spare_percent,
        preview: None,
    };
    let f = data(
        out,
        &format!("{name}-layout"),
        &json!({"input":input,"result":prepared.layout(),"prepare_ms":ms}),
    )?;
    let stale = p.prepare_construction(source, draft.clone(), limits, &cancel)?;
    let stop = CancelToken::default();
    stop.cancel();
    check(
        p.prepare_construction(source, draft.clone(), limits, &stop)
            .is_err()
            && p.to_json()? == base,
        "cancelled construction mutation",
    )?;
    p.apply_construction(prepared)?;
    check(
        p.revision() == start + 1,
        "construction not single history action",
    )?;
    let applied = p.to_json()?;
    let apply_file = save(out, &format!("{name}-applied"), p)?;
    check(
        p.apply_construction(stale).is_err() && p.to_json()? == applied,
        "stale construction mutation",
    )?;
    p.undo()?.ok_or("construction undo missing")?;
    let undo_file = save(out, &format!("{name}-undo"), p)?;
    p.redo()?.ok_or("construction redo missing")?;
    let redo_file = save(out, &format!("{name}-redo"), p)?;
    let reread = Project::from_json(&p.to_json()?)?;
    check(
        reread.to_json()? == p.to_json()?,
        "construction JSON reopen",
    )?;
    let repeat = reread.evaluate_construction(owner, None, limits, &cancel)?;
    check(
        repeat == reread.evaluate_construction(owner, None, limits, &cancel)?,
        "construction deterministic",
    )?;
    let before_invalid = p.to_json()?;
    let mut invalid = draft;
    invalid.layout.kind = LayoutKind::Deck;
    check(
        p.prepare_construction(owner, invalid, limits, &cancel)
            .is_err()
            && p.to_json()? == before_invalid,
        "unsupported deck mutated actual project",
    )?;
    println!("actual {name} owner={owner} layout {ms:.2}ms");
    Ok(
        json!({"name":name,"owner":owner,"source":source,"file":f,"before":before_file,"project":apply_file,"undo":undo_file,"redo":redo_file}),
    )
}
fn xyz(source: &TerrainSource) -> R<Vec<[[f64; 3]; 3]>> {
    let t = source.build()?;
    Ok(t.triangles
        .iter()
        .map(|i| {
            i.map(|j| {
                let s = t.samples[j];
                [s.at.x, s.at.y, s.elevation]
            })
        })
        .collect())
}
fn earth_file(
    out: &Path,
    name: &str,
    input: &EarthworkInput,
    result: &hardscape::EarthworkResult,
) -> R<String> {
    data(
        out,
        name,
        &json!({"input":input,"result":result,"existing_triangles":xyz(&input.existing)?,"proposed_triangles":xyz(&input.proposed)?}),
    )
}
fn grade_case(p: &mut Project, out: &Path) -> R<Value> {
    let cancel = CancelToken::default();
    let limits = WorkLimits::default();
    let owner = 10;
    let source = p.site().ok_or("no actual terrain")?.terrain.clone();
    p.capture_grade_baseline(
        "QA explicit synthetic source (not survey)".into(),
        VerticalDatum::Local {
            label: "QA metre datum".into(),
        },
    )?;
    let base = p.to_json()?;
    let base_file = save(out, "C-grade-before", p)?;
    let at = Point2::new(60., 68.);
    let z = source
        .build()?
        .sample(at)
        .ok_or("spot outside native TIN")?
        .elevation;
    let operation = GradeOperation::Spot {
        at,
        elevation_m: z + 0.45,
    };
    let prepared = p.prepare_grade(operation.clone(), owner, limits, &cancel)?;
    check(p.to_json()? == base, "grade preview mutated project")?;
    let stale = p.prepare_grade(operation, owner, limits, &cancel)?;
    let input = EarthworkInput {
        existing: source.clone(),
        proposed: prepared.grade_result().proposed.clone(),
        domain: p.construction_domain(owner)?,
    };
    let f = earth_file(out, "C-grade-earthwork", &input, prepared.earthwork())?;
    let affected = data(out, "C-grade-affected", &json!(prepared.grade_result()))?;
    let start = p.revision();
    p.apply_grade(prepared)?;
    check(p.revision() == start + 1, "grade not one action")?;
    let apply_file = save(out, "C-grade-applied", p)?;
    let b = p.to_json()?;
    check(
        p.apply_grade(stale).is_err() && p.to_json()? == b,
        "stale grade mutation",
    )?;
    p.undo()?.ok_or("grade undo missing")?;
    let undo = save(out, "C-grade-undo", p)?;
    p.redo()?.ok_or("grade redo missing")?;
    let redo = save(out, "C-grade-redo", p)?;
    let invalid = GradeOperation::Spot {
        at: Point2::new(-100., -100.),
        elevation_m: z,
    };
    let raw = p.to_json()?;
    check(
        p.prepare_grade(invalid, owner, limits, &cancel).is_err() && p.to_json()? == raw,
        "invalid grade mutation",
    )?;
    println!("actual C grade complete");
    Ok(
        json!({"file":f,"affected":affected,"before":base_file,"project":apply_file,"undo":undo,"redo":redo,"owner":owner}),
    )
}
fn alternative_grade_cases(before: &Project, out: &Path) -> R<Vec<Value>> {
    let source = before
        .site()
        .ok_or("C alternate missing TIN")?
        .terrain
        .clone();
    let tin = source.build()?;
    let at = Point2::new(60., 68.);
    let z = tin
        .sample(at)
        .ok_or("platform reference outside")?
        .elevation;
    let region = before
        .geometry_v2_view()
        .ok_or("actual geometry")?
        .region(10)
        .ok_or("actual region10")?
        .region
        .clone();
    let p0 = Point2::new(20., 20.);
    let p1 = Point2::new(30., 25.);
    let points = vec![
        Sample {
            at: p0,
            elevation: tin.sample(p0).ok_or("breakline p0 outside")?.elevation + 0.2,
        },
        Sample {
            at: p1,
            elevation: tin.sample(p1).ok_or("breakline p1 outside")?.elevation - 0.2,
        },
    ];
    let ops = [
        ("C-breakline", GradeOperation::Breakline { points }),
        (
            "C-platform",
            GradeOperation::Platform {
                region,
                elevation_at: Sample {
                    at,
                    elevation: z + 0.15,
                },
                slope_x_percent: 1.,
                slope_y_percent: -1.,
                apron_m: 2.,
            },
        ),
    ];
    let mut rows = Vec::new();
    let cancel = CancelToken::default();
    let limits = WorkLimits::default();
    let owner = 4;
    for (name, op) in ops {
        let mut p = Project::from_json(&before.to_json()?)?;
        let raw = p.to_json()?;
        let before_file = save(out, &format!("{name}-before"), &p)?;
        let pr = p.prepare_grade(op, owner, limits, &cancel)?;
        check(p.to_json()? == raw, "alternate grade preview mutation")?;
        let input = EarthworkInput {
            existing: source.clone(),
            proposed: pr.grade_result().proposed.clone(),
            domain: p.construction_domain(owner)?,
        };
        let f = earth_file(out, &format!("{name}-earthwork"), &input, pr.earthwork())?;
        let affected = data(out, &format!("{name}-affected"), &json!(pr.grade_result()))?;
        p.apply_grade(pr)?;
        let apply_file = save(out, &format!("{name}-applied"), &p)?;
        p.undo()?.ok_or("alternate grade undo")?;
        let undo = save(out, &format!("{name}-undo"), &p)?;
        p.redo()?.ok_or("alternate grade redo")?;
        let redo = save(out, &format!("{name}-redo"), &p)?;
        rows.push(json!({"name":name,"file":f,"affected":affected,"before":before_file,"project":apply_file,"undo":undo,"redo":redo,"owner":owner}));
        println!("actual {name} grade complete");
    }
    Ok(rows)
}

fn warning_rows(w: &[project::detail::PlantingEnvelopeWarning]) -> Vec<Value> {
    w.iter().map(|v|json!({"station_index":v.station_index,"plant_id":v.plant_id,"planting_overlap_m2":v.planting_overlap_m2,"mature_overlap_m2":v.mature_overlap_m2,"conceptual":v.conceptual})).collect()
}

fn array_case(p: &mut Project, out: &Path, pkg: &ValidatedPackage) -> R<Value> {
    let limits = WorkLimits::default();
    let cancel = CancelToken::default();
    let path = 6;
    let prototype = 169;
    let base = p.to_json()?;
    let before = save(out, "C-array-before", p)?;
    // Actual existing C path geometry; narrow station parameters keep valid prototype footprint on surveyed TIN.
    let req = AssetArrayRequest {
        spacing_m: 12.,
        start_m: 6.,
        end_offset_m: 6.,
        lateral_m: 0.,
        yaw_offset_deg: 0.,
        align_tangent: true,
    };
    let a = p.prepare_asset_array(prototype, path, req, pkg, limits, &cancel)?;
    check(p.to_json()? == base, "array preview mutated project")?;
    let terrain_xyz = xyz(&p.site().ok_or("actual TIN missing")?.terrain)?;
    let f = data(
        out,
        "C-array-poses",
        &json!({"terrain_xyz":terrain_xyz,"poses":a.poses(),"planting_warnings":warning_rows(a.planting_warnings()),"ids":a.inserted_ids(),"can_apply":a.can_apply(),"path":path,"prototype":prototype,"spacing_m":req.spacing_m,"start_m":req.start_m,"end_offset_m":req.end_offset_m,"lateral_m":req.lateral_m,"yaw_offset_deg":req.yaw_offset_deg,"align_tangent":req.align_tangent}),
    )?;
    check(
        a.can_apply(),
        "actual positive array request not feasible; inspect exact issues",
    )?;
    let curved_path = 90;
    let curved_req = AssetArrayRequest {
        spacing_m: 8.,
        ..req
    };
    let curved = p.prepare_asset_array(prototype, curved_path, curved_req, pkg, limits, &cancel)?;
    let curved_file = data(
        out,
        "C-curved-array-poses",
        &json!({"terrain_xyz":terrain_xyz,"poses":curved.poses(),"planting_warnings":warning_rows(curved.planting_warnings()),"ids":curved.inserted_ids(),"can_apply":curved.can_apply(),"path":curved_path,"prototype":prototype,"spacing_m":curved_req.spacing_m,"start_m":curved_req.start_m,"end_offset_m":curved_req.end_offset_m,"lateral_m":curved_req.lateral_m,"yaw_offset_deg":curved_req.yaw_offset_deg,"align_tangent":curved_req.align_tangent}),
    )?;
    check(
        curved.can_apply() && p.to_json()? == base,
        "curved preview blocked or mutation",
    )?;
    let stale = p.prepare_asset_array(prototype, path, req, pkg, limits, &cancel)?;
    let bad = p.prepare_asset_array(
        prototype,
        path,
        AssetArrayRequest {
            spacing_m: 0.2,
            ..req
        },
        pkg,
        limits,
        &cancel,
    )?;
    check(
        !bad.can_apply(),
        "overlapping array unexpectedly applicable",
    )?;
    let negative = data(
        out,
        "C-array-overlap",
        &json!({"terrain_xyz":terrain_xyz,"poses":bad.poses(),"planting_warnings":warning_rows(bad.planting_warnings()),"can_apply":bad.can_apply(),"path":path,"prototype":prototype,"spacing_m":0.2,"start_m":req.start_m,"end_offset_m":req.end_offset_m,"lateral_m":req.lateral_m,"yaw_offset_deg":req.yaw_offset_deg,"align_tangent":req.align_tangent}),
    )?;
    check(
        p.apply_asset_array(bad).is_err() && p.to_json()? == base,
        "overlap array partial mutation",
    )?;
    let moving = a.inserted_ids().to_vec();
    p.apply_asset_array(a)?;
    let apply_file = save(out, "C-array-applied", p)?;
    let b = p.to_json()?;
    check(
        p.apply_asset_array(stale).is_err() && p.to_json()? == b,
        "stale array mutation",
    )?;
    p.undo()?.ok_or("array undo missing")?;
    let undo = save(out, "C-array-undo", p)?;
    p.redo()?.ok_or("array redo missing")?;
    let redo = save(out, "C-array-redo", p)?;
    let align_base = p.to_json()?;
    let alignment_req = AssetArrayRequest {
        lateral_m: 2.,
        ..req
    };
    let aligned =
        p.prepare_asset_alignment(moving.clone(), path, alignment_req, limits, &cancel)?;
    let alignment_file = data(
        out,
        "C-alignment-poses",
        &json!({"terrain_xyz":terrain_xyz,"poses":aligned.poses(),"planting_warnings":warning_rows(aligned.planting_warnings()),"ids":aligned.owner_ids(),"can_apply":aligned.can_apply(),"path":path,"prototype":prototype,"spacing_m":alignment_req.spacing_m,"start_m":alignment_req.start_m,"end_offset_m":alignment_req.end_offset_m,"lateral_m":alignment_req.lateral_m,"yaw_offset_deg":alignment_req.yaw_offset_deg,"align_tangent":alignment_req.align_tangent}),
    )?;
    check(
        aligned.can_apply()
            && aligned.owner_ids() == moving.as_slice()
            && p.to_json()? == align_base,
        "alignment not ready/no mutation",
    )?;
    p.apply_asset_alignment(aligned)?;
    let alignment_applied = save(out, "C-alignment-applied", p)?;
    p.undo()?.ok_or("alignment undo missing")?;
    let alignment_undo = save(out, "C-alignment-undo", p)?;
    p.redo()?.ok_or("alignment redo missing")?;
    let alignment_redo = save(out, "C-alignment-redo", p)?;
    println!("actual C array complete");
    Ok(
        json!({"file":f,"negative":negative,"curved":curved_file,"before":before,"project":apply_file,"undo":undo,"redo":redo,"alignment":{"file":alignment_file,"before":redo,"project":alignment_applied,"undo":alignment_undo,"redo":alignment_redo}}),
    )
}
fn dwg_case(out: &Path) -> R<Value> {
    let crs = Crs::Local {
        name: "Own synthetic surveyed DWG metres".into(),
    };
    let mut p = Project::new_v5(crs.clone(), Point2::default())?;
    let raw = project::dwg::surveyed_dwg()?;
    check(&raw[..6] == b"AC1032", "actual own DWG format")?;
    write(&out.join("survey-own.dwg"), &raw)?;
    let mut layer = SourceLayer::from_dwg(
        "survey-own.dwg".into(),
        SourceKind::Boundary,
        crs,
        &raw,
        None,
    )?;
    let mut setup = DwgSetup::for_dwg(layer.native_dwg.as_ref().ok_or("actual DWG decode")?);
    for (n, role) in [
        ("Граница", SurveyLayerRole::Boundary),
        ("Отметки", SurveyLayerRole::SurveyPoints),
        ("Бровка", SurveyLayerRole::Breaklines),
    ] {
        setup
            .rules
            .get_mut(n)
            .ok_or("actual DWG source layer absent")?
            .role = role;
    }
    layer.dwg_setup = Some(setup);
    let source_id = p
        .execute(Command::Append(Artifact::SourceLayer { layer }))?
        .id;
    let boundary = p.create_survey_site(source_id)?.id;
    let original = p
        .site()
        .ok_or("actual survey site absent")?
        .survey
        .as_ref()
        .ok_or("actual survey original absent")?
        .original
        .clone();
    p.capture_grade_baseline(
        "Own authored DWG survey fixture".into(),
        VerticalDatum::Local {
            label: "Own synthetic datum, metres".into(),
        },
    )?;
    let before = save(out, "DWG-grade-before", &p)?;
    let cancel = CancelToken::default();
    let limits = WorkLimits::default();
    let at = Point2::new(500012., 6000010.);
    let z = original
        .build()?
        .sample(at)
        .ok_or("actual survey spot outside")?
        .elevation;
    let prepared = p.prepare_grade(
        GradeOperation::Spot {
            at,
            elevation_m: z + 0.5,
        },
        boundary,
        limits,
        &cancel,
    )?;
    let input = EarthworkInput {
        existing: original.clone(),
        proposed: prepared.grade_result().proposed.clone(),
        domain: p.construction_domain(boundary)?,
    };
    let f = earth_file(out, "DWG-grade-earthwork", &input, prepared.earthwork())?;
    let affected = data(out, "DWG-grade-affected", &json!(prepared.grade_result()))?;
    p.apply_grade(prepared)?;
    check(
        p.site().unwrap().survey.as_ref().unwrap().original == original,
        "actual Survey.original mutated",
    )?;
    let Artifact::SourceLayer { layer } = p.record(source_id).ok_or("actual DWG source removed")?
    else {
        return Err("actual DWG record wrong class".into());
    };
    check(
        layer.original_bytes()? == raw,
        "actual DWG source bytes changed",
    )?;
    let apply_file = save(out, "DWG-grade-applied", &p)?;
    p.undo()?.ok_or("DWG grade undo")?;
    let undo = save(out, "DWG-grade-undo", &p)?;
    p.redo()?.ok_or("DWG grade redo")?;
    let redo = save(out, "DWG-grade-redo", &p)?;
    Ok(
        json!({"file":f,"affected":affected,"before":before,"project":apply_file,"undo":undo,"redo":redo,"owner":boundary,"source":source_id,"source_sha256":sha(&raw)}),
    )
}

fn dense_layout_case(p: &Project, out: &Path) -> R<Value> {
    let recipe = hardscape::LayoutRecipe {
        format_mm: Some([50., 40.]),
        joint_mm: Some(2.),
        ..Default::default()
    };
    let input = LayoutInput {
        domain: p.construction_domain(5)?,
        recipe,
        top_thickness_mm: 60.,
        layer_thicknesses_mm: vec![150.],
        spare_percent: Some(5.),
        preview: Some(Bounds2 {
            min: Point2::new(10., 14.),
            max: Point2::new(12., 16.),
        }),
    };
    let t = std::time::Instant::now();
    let result =
        hardscape::evaluate_layout(&input, WorkLimits::default(), &CancelToken::default())?;
    check(
        result.metrics.blank_units.unwrap_or(0) > 50_000,
        "actual dense fixture must exceed 50000 blanks",
    )?;
    check(
        result.preview_truncated,
        "dense preview should be window bound",
    )?;
    let f = data(
        out,
        "A-dense-layout",
        &json!({"input":input,"result":result,"wall_ms":t.elapsed().as_secs_f64()*1000.}),
    )?;
    let limit = WorkLimits {
        max_cells: 100,
        ..Default::default()
    };
    check(
        hardscape::evaluate_layout(&input, limit, &CancelToken::default()).is_err(),
        "dense budget ignored",
    )?;
    let project = save(out, "A-dense-source", p)?;
    Ok(json!({"name":"A-dense-50k","owner":5,"file":f,"project":project}))
}

fn analytic_cross_zero(out: &Path) -> R<Value> {
    // Explicit authored flat/reference vs z=x-1 crossing, opposite triangulation constraints.
    let coords = [
        Point2::new(0., 0.),
        Point2::new(2., 0.),
        Point2::new(2., 2.),
        Point2::new(0., 2.),
    ];
    let original = TerrainSource {
        samples: coords.map(|at| Sample { at, elevation: 0. }).to_vec(),
        breaklines: vec![vec![0, 2]],
    };
    let proposed = TerrainSource {
        samples: coords
            .map(|at| Sample {
                at,
                elevation: at.x - 1.,
            })
            .to_vec(),
        breaklines: vec![vec![1, 3]],
    };
    let input = EarthworkInput {
        existing: original,
        proposed,
        domain: geometry::v2::MultiRegion2 {
            regions: vec![geometry::v2::Region2 {
                outer: coords.to_vec(),
                holes: vec![],
            }],
        },
    };
    let result =
        hardscape::evaluate_earthwork(&input, WorkLimits::default(), &CancelToken::default())?;
    let file = earth_file(out, "analytic-cross-zero", &input, &result)?;
    Ok(json!({"name":"analytic-cross-zero","file":file}))
}

fn run(samples: &Path, out: &Path) -> R<()> {
    fs::create_dir(out)?;
    let mut a = load(&samples.join("legacy-p3/P3-A-native-authored-three-variants.lndscp.json"))?;
    let mut b = load(&samples.join("legacy-p3/P3-B-courtyard-bioflow.lndscp.json"))?;
    let mut c = load(&samples.join("portable/native-authored-upgraded.lndscp.json"))?;
    save(out, "A-base", &a)?;
    save(out, "B-base", &b)?;
    save(out, "C-base", &c)?;
    let mat = package(samples, "real-paving")?;
    let bench = package(samples, "bench-v2")?;
    let mut layouts = Vec::new();
    let mut failures = Vec::new();
    for (which, name, id, pattern, format, rotation, edge) in [
        (
            0,
            "A-path5",
            5,
            Some(LayPattern::Stack),
            Some([600., 300.]),
            17.,
            true,
        ),
        (
            0,
            "A-path7",
            7,
            Some(LayPattern::RunningBond),
            Some([600., 300.]),
            -23.,
            false,
        ),
        (
            1,
            "B-hole61",
            61,
            Some(LayPattern::Herringbone),
            Some([603., 300.]),
            31.,
            true,
        ),
        (2, "C-hole120", 120, None, None, 0., true),
    ] {
        let p = match which {
            0 => &mut a,
            1 => &mut b,
            _ => &mut c,
        };
        match layout_case(p, out, name, id, pattern, format, rotation, edge, &mat) {
            Ok(row) => layouts.push(row),
            Err(e) => {
                eprintln!("FAIL {name}: {e}");
                failures.push(json!({"name":name,"error":e.to_string()}));
            }
        }
    }
    match dense_layout_case(&a, out) {
        Ok(row) => layouts.push(row),
        Err(e) => {
            eprintln!("FAIL A dense: {e}");
            failures.push(json!({"name":"A dense","error":e.to_string()}));
        }
    }
    let analytical = match analytic_cross_zero(out) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("FAIL cross-zero: {e}");
            failures.push(json!({"name":"cross-zero","error":e.to_string()}));
            Value::Null
        }
    };
    let grade = match grade_case(&mut c, out) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("FAIL C grade: {e}");
            failures.push(json!({"name":"C grade","error":e.to_string()}));
            Value::Null
        }
    };
    let alternatives = if grade.is_null() {
        Vec::new()
    } else {
        let p = Project::from_json(&fs::read_to_string(out.join("C-grade-before.json"))?)?;
        match alternative_grade_cases(&p, out) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("FAIL C alternate grade: {e}");
                failures.push(json!({"name":"C alternate grade","error":e.to_string()}));
                Vec::new()
            }
        }
    };
    let dwg = match dwg_case(out) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("FAIL own DWG grade: {e}");
            failures.push(json!({"name":"DWG grade","error":e.to_string()}));
            Value::Null
        }
    };
    let array = match array_case(&mut c, out, &bench) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("FAIL C array: {e}");
            failures.push(json!({"name":"C array","error":e.to_string()}));
            Value::Null
        }
    };
    let lib = PackageLibrary::open(out.join("lib"))?;
    for n in ["bench-v1", "bench-v2", "real-paving"] {
        lib.import(&package(samples, n)?)?;
    }
    let raw = c.to_json()?;
    let bundle = build_project_bundle(&raw, &lib)?;
    write(&out.join("C-complete.ltp"), &bundle)?;
    let clean = PackageLibrary::open(out.join("clean-lib"))?;
    let restored = restore_project_bundle(&bundle, &clean)?;
    check(restored == raw, "portable raw mismatch")?;
    write(&out.join("C-restored.json"), restored.as_bytes())?;
    data(
        out,
        "index",
        &json!({"layouts":layouts,"analytical":analytical,"grade":grade,"alternatives":alternatives,"dwg":dwg,"array":array,"failures":failures,"bundle_sha256":sha(&bundle),"raw_sha256":sha(raw.as_bytes())}),
    )?;
    check(
        failures.is_empty(),
        "actual independent witness had failures; inspect index",
    )
}
fn main() -> R<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    check(
        args.len() == 2,
        "usage: p5_diagnostic <samples> <new output>",
    )?;
    run(Path::new(&args[0]), Path::new(&args[1]))
}
