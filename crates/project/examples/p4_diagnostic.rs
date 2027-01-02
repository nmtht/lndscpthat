//! Independent opt-in P4 witness using only actual public asset/project APIs.
//! QA oracle and fixture source generator are tests/p4 (separate Python code).
//! Usage: p4_diagnostic <actual LTA dir> <actual P3 C project> <new output dir>
use asset_format::{
    DecodedMaterial, DecodedTexture, PhotometryUnits, ValidatedPackage, validate_package,
};
use geometry::Point2;
use project::asset_catalog::{
    AssetCatalogMigrationReceipt, OverrideChoice, PackageLibrary, PackageResolution,
    build_project_bundle, read_project_bundle, restore_project_bundle,
};
use project::{AssetProfile, Crs, Project};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

type R<T> = Result<T, Box<dyn std::error::Error>>;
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
fn save(out: &Path, name: &str, p: &Project) -> R<String> {
    let s = p.to_json()?;
    write(&out.join(format!("{name}.json")), s.as_bytes())?;
    Ok(sha(s.as_bytes()))
}
fn package(dir: &Path, name: &str) -> R<ValidatedPackage> {
    Ok(validate_package(&fs::read(
        dir.join(format!("{name}.lta")),
    )?)?)
}
fn check(condition: bool, message: &str) -> R<()> {
    if condition {
        Ok(())
    } else {
        Err(format!("P4 witness: {message}").into())
    }
}
fn texture(t: Option<&DecodedTexture>) -> Value {
    t.map_or(Value::Null,|t|{let w=t.width as usize;let h=t.height as usize;let points=[(0,0),(w/2,h/2),(w-1,h-1)];let pixels=points.into_iter().map(|(x,y)|{let i=(y*w+x)*4;(format!("{x},{y}"),t.rgba8[i..i+4].to_vec())}).collect::<BTreeMap<_,_>>();json!({"sha256":t.sha256,"dimensions":[w,h],"srgb":t.srgb,"rgba_sha256":sha(&t.rgba8),"selected_rgba":pixels})})
}
fn material(m: &DecodedMaterial) -> Value {
    json!({"base_color":m.base_color,"metallic":m.metallic,"roughness":m.roughness,"emissive":m.emissive,"alpha_mode":m.alpha_mode,"alpha_cutoff":m.alpha_cutoff,"double_sided":m.double_sided,"base_color_texture":texture(m.base_color_texture.as_ref()),"metallic_roughness_texture":texture(m.metallic_roughness_texture.as_ref()),"normal_texture":texture(m.normal_texture.as_ref()),"occlusion_texture":texture(m.occlusion_texture.as_ref()),"emissive_texture":texture(m.emissive_texture.as_ref())})
}
fn decoded(dir: &Path, out: &Path) -> R<Vec<Value>> {
    let mut paths = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|v| v == "lta"))
        .map(|e| e.path())
        .collect::<Vec<_>>();
    paths.sort();
    let mut reports = vec![];
    for path in paths {
        let raw = fs::read(&path)?;
        let t = Instant::now();
        let p = validate_package(&raw)?;
        let elapsed = t.elapsed().as_secs_f64() * 1000.;
        let models=p.models().iter().map(|m|json!({"min_screen_fraction":m.min_screen_fraction,"min":m.aabb.min,"max":m.aabb.max,"dimensions_m":m.aabb.dimensions_m(),"base_pivot_m":m.aabb.base_pivot_m(),"materials":m.materials.iter().map(material).collect::<Vec<_>>(),"primitives":m.primitives.iter().map(|v|json!({"positions":v.positions,"normals":v.normals,"tangents":v.tangents,"uv0":v.uv0,"indices":v.indices,"material_index":v.material_index,"min":v.aabb.min,"max":v.aabb.max})).collect::<Vec<_>>() })).collect::<Vec<_>>();
        let profile=p.photometry().map(|q| { let samples = [[0.,0.],[0.,30.],[45.,45.],[180.,60.],[270.,30.],[359.,1.],[360.,0.],[0.,181.]].into_iter().map(|[h,v]|json!({"h":h,"v":v,"candela":q.sample_candela(h,v)})).collect::<Vec<_>>(); json!({"version":q.version,"header":q.header,"lamp_count":q.lamp_count,"lumens_per_lamp":q.lumens_per_lamp,"multiplier":q.multiplier,"units":match q.units {PhotometryUnits::Feet=>1,PhotometryUnits::Metres=>2},"dimensions_m":q.dimensions_m,"ballast_factor":q.ballast_factor,"future_use":q.future_use,"input_watts":q.input_watts,"vertical_angles":q.vertical_angles,"horizontal_angles":q.horizontal_angles,"candela":q.candela,"samples":samples }) });
        let name = path.file_stem().and_then(|v| v.to_str()).ok_or("path")?;
        let report = json!({"file":name,"identity":p.identity(),"manifest":p.manifest(),"raw_sha256":sha(&raw),"decode_wall_ms":elapsed,"model_status":format!("{:?}",p.model_status()),"photometry_status":format!("{:?}",p.photometry_status()),"models":models,"material":p.material().map(material),"photometry":profile});
        write(
            &out.join(format!("decoded-{name}.json")),
            &serde_json::to_vec(&report)?,
        )?;
        reports.push(json!({"file":name,"sha256":sha(&raw),"decode_wall_ms":elapsed,"models":p.models().len(),"primitives":p.models().iter().map(|m|m.primitives.len()).sum::<usize>(),"status":"decoded"}));
        println!("decoded {name} {elapsed:0.2}ms");
    }
    Ok(reports)
}
fn dims(a: &project::DetailedAsset) -> [f64; 3] {
    [a.width_m, a.depth_m, a.height_m]
}
fn root_hashes(path: &Path) -> R<BTreeMap<String, String>> {
    let mut a = BTreeMap::new();
    for e in fs::read_dir(path)? {
        let e = e?;
        if e.file_type()?.is_file() {
            a.insert(
                e.file_name().to_string_lossy().into_owned(),
                sha(&fs::read(e.path())?),
            );
        }
    }
    Ok(a)
}
fn same_json(p: &Project, before: &str, rev: u64, msg: &str) -> R<()> {
    check(p.revision() == rev && p.to_json()? == before, msg)
}
fn state(p: &Project, id: u64) -> R<Value> {
    let a = p.detailed_asset(id).ok_or("missing detail")?;
    let pin = p.pinned_asset(id).ok_or("missing pin")?;
    let q = p.package_asset_quantities(id).ok_or("missing quantities")?;
    Ok(
        json!({"id":id,"detail":a,"concept":p.concept_asset(a.source_concept),"identity":pin.identity,"manifest_sha256":pin.manifest_sha256,"dimensions":q.dimensions_m,"footprint":a.footprint(),"area_m2":q.footprint_area_m2,"count":q.count,"declared_price":q.declared_price}),
    )
}
fn transactions(packdir: &Path, src: &Path, out: &Path) -> R<Value> {
    let src_raw = fs::read_to_string(src)?;
    let original = Project::from_json(&src_raw)?;
    let digest = sha(src_raw.as_bytes());
    let (mut p, migration) =
        original.migrate_asset_catalog_copy_with_receipt(AssetCatalogMigrationReceipt {
            source_schema: 17,
            source_size_bytes: src_raw.len() as u64,
            source_sha256: digest.clone(),
        })?;
    check(
        original.schema_version() == 17
            && p.schema_version() == 18
            && sha(fs::read(src)?.as_slice()) == digest,
        "migration source/format",
    )?;
    save(out, "migrated18", &p)?;
    let bench1 = package(packdir, "bench-v1")?;
    let bench2 = package(packdir, "bench-v2")?;
    let bench3 = package(packdir, "bench-v3-priced")?;
    let lamp = package(packdir, "qa-lamp")?;
    let picnic = package(packdir, "real-picnic")?;
    let collision = package(packdir, "bench-v1-collision")?;
    let unknown = package(packdir, "qa-unknown-license")?;
    let meta = package(packdir, "qa-metadata")?;
    let lib = PackageLibrary::open(out.join("library"))?;
    for pkg in [&bench1, &bench2, &bench3, &lamp, &picnic, &unknown] {
        check(lib.import(pkg)?, "first immutable install")?;
        check(!lib.import(pkg)?, "duplicate exact no-op")?;
    }
    let initial_files = root_hashes(lib.root())?;
    check(
        lib.import(&collision).is_err() && root_hashes(lib.root())? == initial_files,
        "same version collision changed library",
    )?;
    check(lib.scan()?.issues.is_empty(), "clean library scan")?;
    let r = p.revision();
    let id = p
        .place_package_asset(&bench1, Point2::new(20., 20.), 90., Some(1), Some(4))?
        .id;
    check(p.revision() == r + 1, "place must be one native revision")?;
    let source_id = p.detailed_asset(id).ok_or("new detail")?.source_concept;
    let id2 = p
        .place_package_asset(&bench1, Point2::new(30., 20.), 0., Some(1), Some(4))?
        .id;
    let id_lamp = p
        .place_package_asset(&lamp, Point2::new(65., 30.), 90., Some(1), Some(4))?
        .id;
    let id_picnic = p
        .place_package_asset(&picnic, Point2::new(70., 60.), 90., Some(1), Some(4))?
        .id;
    let base_state = state(&p, id)?;
    let original2 = state(&p, id2)?;
    let raw = p.to_json()?;
    let r = p.revision();
    check(
        p.place_package_asset(&meta, Point2::new(20., 20.), 0., None, None)
            .is_err(),
        "no model placement must refuse",
    )?;
    same_json(&p, &raw, r, "metadata placement mutated")?;
    check(
        p.place_package_asset(&bench1, Point2::new(-1., -1.), 0., None, None)
            .is_err(),
        "outside TIN placement must refuse",
    )?;
    same_json(&p, &raw, r, "outside TIN mutated")?;
    check(
        p.set_asset_pose(id, Point2::new(-0.2, 10.), 90.).is_err(),
        "outside TIN pose must refuse",
    )?;
    same_json(&p, &raw, r, "outside pose mutated")?;
    let raw = p.to_json()?;
    let r = p.revision();
    check(
        p.prepare_asset_upgrade(id, &collision).is_err(),
        "same version collision staged",
    )?;
    same_json(&p, &raw, r, "collision mutated")?;
    check(
        p.prepare_asset_upgrade(id, &lamp).is_err(),
        "different asset class staged",
    )?;
    p.resize_detailed_asset(id, 2.0, 0.6, 0.95)?;
    p.set_asset_pose(id, Point2::new(22., 25.), 90.)?;
    let before = p.to_json()?;
    let r = p.revision();
    let prepared = p.prepare_asset_upgrade(id, &bench2)?;
    let d = prepared.diff();
    check(
        d.has_conflict
            && d.actual_dims == [2., 0.6, 0.95]
            && d.merged_dims == [2., 0.6, 0.95]
            && d.merged_terrain_supported,
        "upgrade conflict/dim/TIN witness",
    )?;
    let diff = json!({"old":d.old_defaults,"actual":d.actual_dims,"new":d.new_defaults,"merged":d.merged_dims,"conflict":d.has_conflict,"resources":d.changed_resources,"metadata_changed":d.metadata_changed});
    check(
        p.apply_asset_upgrade(prepared.clone(), None).is_err(),
        "explicit conflict choice required",
    )?;
    same_json(&p, &before, r, "refused conflict mutated")?;
    p.set_asset_pose(id, Point2::new(22.5, 25.5), 90.)?;
    let pre = p.to_json()?;
    let r = p.revision();
    check(
        p.apply_asset_upgrade(prepared, Some(OverrideChoice::KeepMine))
            .is_err(),
        "stale prepared applied",
    )?;
    same_json(&p, &pre, r, "stale mutated")?;
    let prior = state(&p, id)?;
    save(out, "before-upgrade", &p)?;
    let prepared = p.prepare_asset_upgrade(id, &bench2)?;
    let delta = p.apply_asset_upgrade(prepared, Some(OverrideChoice::KeepMine))?;
    check(
        delta.id == id && p.revision() == r + 1,
        "upgrade id and one revision",
    )?;
    let upgraded = state(&p, id)?;
    check(
        p.detailed_asset(id).ok_or("detail")?.source_concept == source_id
            && dims(p.detailed_asset(id).ok_or("detail")?) == [2., 0.6, 0.95]
            && state(&p, id2)? == original2,
        "upgrade preserve override/unchanged peer",
    )?;
    save(out, "after-upgrade", &p)?;
    p.undo()?.ok_or("undo")?;
    check(state(&p, id)? == prior, "undo actual identity/dim/pose")?;
    save(out, "after-undo", &p)?;
    p.redo()?.ok_or("redo")?;
    check(state(&p, id)? == upgraded, "redo actual identity/dim/pose")?;
    save(out, "after-redo", &p)?;
    let prepared = p.prepare_asset_upgrade(id, &bench3)?;
    check(
        !prepared.diff().has_conflict,
        "mere metadata version should preserve manual dims without new conflict",
    )?;
    p.apply_asset_upgrade(prepared, Some(OverrideChoice::KeepMine))?;
    let priced = state(&p, id)?;
    let pin = p.pinned_asset(id).ok_or("priced pin")?;
    check(
        pin.manifest.supplier.as_deref() == Some("Синтетический поставщик QA, не реальный")
            && pin.manifest.price.as_ref().is_some_and(|x| {
                x.amount == 1234.5 && x.currency == "RUB" && x.as_of == "2027-01-02"
            }),
        "supplier/dated price exact",
    )?;
    let original_peer = state(&p, id2)?;
    let peer_src = p.detailed_asset(id2).ok_or("peer")?.source_concept;
    let prepared = p.prepare_asset_upgrade(id2, &bench2)?;
    p.apply_asset_upgrade(prepared, Some(OverrideChoice::UseCatalog))?;
    let peer2 = state(&p, id2)?;
    let prepared = p.prepare_asset_upgrade(id2, &picnic)?;
    p.apply_asset_upgrade(prepared, Some(OverrideChoice::UseCatalog))?;
    check(
        p.detailed_asset(id2).ok_or("peer replace")?.source_concept == peer_src
            && p.pinned_asset(id2).ok_or("peer pin")?.identity == *picnic.identity(),
        "same-id real replacement",
    )?;
    let peer3 = state(&p, id2)?;
    // Attach actual package to a legacy symbolic source and to an already
    // detailed, manually resized unpinned object without changing stable IDs.
    let legacy = p.create_asset_catalog(AssetProfile::bench())?.id;
    let concept = p
        .place_concept_asset(legacy, Point2::new(50., 40.), 37., Some(1), Some(4))?
        .id;
    let concept_before = p.concept_asset(concept).ok_or("legacy source")?.clone();
    let attached = p.attach_package_asset(concept, &bench1)?.id;
    check(
        p.concept_asset(concept) == Some(&concept_before)
            && p.detailed_asset(attached).ok_or("attached")?.source_concept == concept,
        "attach symbolic source stable",
    )?;
    let concept2 = p
        .place_concept_asset(legacy, Point2::new(53., 43.), 21., Some(1), Some(4))?
        .id;
    let old_detail = p.detail_asset(concept2)?.id;
    p.resize_detailed_asset(old_detail, 1.9, 0.65, 0.88)?;
    let old_detail_state = p.detailed_asset(old_detail).ok_or("legacy detail")?.clone();
    let new_detail = p.attach_package_asset(old_detail, &picnic)?.id;
    check(
        new_detail == old_detail
            && dims(p.detailed_asset(new_detail).ok_or("attached detail")?)
                == dims(&old_detail_state)
            && p.detailed_asset(new_detail).ok_or("attach")?.source_concept == concept2,
        "attach old detail stable id/manual dims",
    )?;
    let finalraw = p.to_json()?;
    let finalsha = sha(finalraw.as_bytes());
    write(&out.join("final18.json"), finalraw.as_bytes())?;
    let reopened = Project::from_json(&finalraw)?;
    check(reopened.to_json()? == finalraw, "save/reopen exact bytes")?;
    let bundle = build_project_bundle(&finalraw, &lib)?;
    write(&out.join("complete-project.ltp"), &bundle)?;
    let verified = read_project_bundle(&bundle)?;
    check(
        verified.project_json() == finalraw,
        "bundle raw project exact",
    )?;
    let clean = PackageLibrary::open(out.join("clean-library"))?;
    let restored = restore_project_bundle(&bundle, &clean)?;
    check(
        restored == finalraw && Project::from_json(&restored)?.to_json()? == finalraw,
        "clean restore exact project",
    )?;
    let deps = verified
        .dependencies()
        .map(|(i, b)| json!({"identity":i,"sha256":sha(b),"bytes":b.len()}))
        .collect::<Vec<_>>();
    check(
        clean.scan()?.packages.len() == deps.len() && clean.scan()?.issues.is_empty(),
        "clean restore exact package closure",
    )?;
    for (i, b) in verified.dependencies() {
        match clean.resolve(i) {
            PackageResolution::Ready(pkg) => check(pkg.bytes() == b, "clean exact dependency")?,
            _ => return Err("clean dependency unresolved".into()),
        }
    }
    // A destination containing conflicting version must fail before any new blob
    // is installed, leaving the pre-existing valid content untouched.
    let conflicting = PackageLibrary::open(out.join("conflict-library"))?;
    conflicting.import(&collision)?;
    let conflict_before = root_hashes(conflicting.root())?;
    check(
        restore_project_bundle(&bundle, &conflicting).is_err()
            && root_hashes(conflicting.root())? == conflict_before,
        "failed restore partial/conflict mutation",
    )?;
    let missing = PackageLibrary::open(out.join("missing-library"))?;
    missing.import(&bench2)?;
    check(
        matches!(
            missing.resolve(bench1.identity()),
            PackageResolution::Missing
        ),
        "latest substituted for missing pin",
    )?;
    check(
        build_project_bundle(&finalraw, &missing).is_err(),
        "incomplete export accepted",
    )?;
    missing.import(&bench1)?;
    let rawpath = fs::read_dir(missing.root())?
        .filter_map(Result::ok)
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .ends_with(&format!("{}.lta", bench1.identity().package_sha256))
        })
        .ok_or("expected exact installed file")?
        .path();
    fs::write(&rawpath, b"LTA1 corrupt own QA file")?;
    check(
        matches!(
            missing.resolve(bench1.identity()),
            PackageResolution::Invalid(_)
        ),
        "tampered exact pin substituted",
    )?;
    check(
        missing.import(&bench1).is_err(),
        "tampered preexisting file overwritten",
    )?;
    check(
        build_project_bundle(&finalraw, &missing).is_err(),
        "corrupt dependency complete export accepted",
    )?;
    let mut unlicensed = Project::new_v4(
        Crs::Local {
            name: "Synthetic permission witness".into(),
        },
        Point2::default(),
    )?;
    unlicensed.place_package_asset(&unknown, Point2::new(0., 0.), 0., None, None)?;
    check(
        build_project_bundle(&unlicensed.to_json()?, &lib).is_err(),
        "unknown permission complete export accepted",
    )?;
    #[cfg(not(unix))]
    let readonly_test = "unavailable on this OS";
    #[cfg(unix)]
    let readonly_test = {
        use std::os::unix::fs::PermissionsExt;
        let ro = PackageLibrary::open(out.join("read-only-library"))?;
        let permissions = fs::metadata(ro.root())?.permissions();
        let before = root_hashes(ro.root())?;
        fs::set_permissions(ro.root(), fs::Permissions::from_mode(0o555))?;
        let result = ro.import(&bench1);
        fs::set_permissions(ro.root(), permissions)?;
        check(
            result.is_err() && root_hashes(ro.root())? == before,
            "read-only destination mutated or imported",
        )?;
        "PASS actual Unix permission"
    };
    // Exact tiny own-data bundle for portable cross-OS CI fixture. No real asset
    // redistribution required; source is independently generated CC0 geometry.
    let mut small = Project::new_v4(
        Crs::Local {
            name: "P4 small portable QA".into(),
        },
        Point2::default(),
    )?;
    let sid = small
        .place_package_asset(&bench1, Point2::new(1., 2.), 90., None, None)?
        .id;
    small.place_package_asset(&bench1, Point2::new(4., 2.), 0., None, None)?;
    small.place_package_asset(&lamp, Point2::new(8., 3.), 90., None, None)?;
    small.resize_detailed_asset(sid, 2., 0.6, 0.95)?;
    let s = small.prepare_asset_upgrade(sid, &bench2)?;
    small.apply_asset_upgrade(s, Some(OverrideChoice::KeepMine))?;
    let smallraw = small.to_json()?;
    write(&out.join("portable-small.json"), smallraw.as_bytes())?;
    let smallbundle = build_project_bundle(&smallraw, &lib)?;
    write(&out.join("portable-small.ltp"), &smallbundle)?;
    Ok(
        json!({"status":"PASS","source_sha256":digest,"migration":{"from":migration.from_schema,"to":migration.to_schema,"records":migration.preserved_records,"paths":migration.preserved_paths,"regions":migration.preserved_regions,"compositions":migration.preserved_compositions},"base_id":id,"peer_id":id2,"lamp_id":id_lamp,"picnic_id":id_picnic,"base_state":base_state,"before_upgrade":prior,"after_upgrade":upgraded,"priced":priced,"conflict_diff":diff,"peer_before":original_peer,"peer_v2":peer2,"peer_replaced":peer3,"attached_symbol":attached,"attached_legacy_detail":new_detail,"source_concept":source_id,"final_sha256":finalsha,"bundle_sha256":sha(&bundle),"bundle_dependencies":deps,"small_bundle_sha256":sha(&smallbundle),"small_project_sha256":sha(smallraw.as_bytes()),"negative":"PASS metadata/outside/collision/wrong-class/stale/required conflict/missing/tampered/unknown license/conflicting restore","read_only":readonly_test}),
    )
}
fn main() -> R<()> {
    let a = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    check(
        a.len() == 3,
        "usage: p4_diagnostic <LTA dir> <P3 v17 C project> <new output dir>",
    )?;
    let out = &a[2];
    fs::create_dir(out)?;
    let dec = decoded(&a[0], out)?;
    write(
        &out.join("decoded-index.json"),
        &serde_json::to_vec_pretty(&dec)?,
    )?;
    let t = transactions(&a[0], &a[1], out)?;
    write(
        &out.join("transaction-report.json"),
        &serde_json::to_vec_pretty(&t)?,
    )?;
    println!("P4 actual native model witness PASS");
    Ok(())
}
