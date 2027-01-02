//! Independent P6 native witness. Usage: <recovered P5 extracted root> <new output dir>.
use asset_format::{
    AssetKind, LodSpec, ModelSpec, PlantSpec, ResourceRef, ResourceRole, ValidatedPackage,
    build_package, inspect_glb, validate_package,
};
use geometry::Point2;
use geometry::v2::{CurvePath, CurveSegment, Region2, WidthKnot, WidthProfile};
use hardscape::CancelToken;
use project::Project;
use project::asset_catalog::{PackageLibrary, build_project_bundle, restore_project_bundle};
use project::geometry_v2::{GeometryCommand, MaterialRef, PathDraft, RegionDraft};
use project::living::{
    LightSpecDraft, LightingStudyDraft, LivingMigrationReceipt, PassportSource, PlantGroupDraft,
    PlantGroupSpecies, PlantSpecDraft, PlantVisual,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Write, path::Path};
use terrain::{Sample, TerrainSource};
use vegetation::{
    ArchitectureForm, ArchitectureInput, ArchitectureRecipe, GrowthSpec, LivingLimits,
    PhenologyRecipe, PhotometricLight, PlacementPattern, PlantingRecipe, ReceiverNormal,
    evaluate_planting, generate_architecture, photometric_frame, sample_direct,
};

type R<T> = Result<T, Box<dyn std::error::Error>>;
fn check(v: bool, msg: &str) -> R<()> {
    if v { Ok(()) } else { Err(msg.into()) }
}
fn sha(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn write(p: &Path, b: &[u8]) -> R<()> {
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(p)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}
fn data(out: &Path, n: &str, v: &Value) -> R<String> {
    let f = format!("{n}.json");
    write(&out.join(&f), &serde_json::to_vec(v)?)?;
    Ok(f)
}
fn save(out: &Path, n: &str, p: &Project) -> R<String> {
    let f = format!("{n}.json");
    write(&out.join(&f), p.to_json()?.as_bytes())?;
    Ok(f)
}
fn xyz(source: &TerrainSource) -> R<Vec<[[f64; 3]; 3]>> {
    let t = source.build()?;
    Ok(t.triangles
        .iter()
        .map(|tri| {
            tri.map(|i| {
                let s = t.samples[i];
                [s.at.x, s.at.y, s.elevation]
            })
        })
        .collect())
}
fn migrate(root: &Path, out: &Path, name: &str) -> R<Project> {
    let path = root.join("model").join(format!("{name}.json"));
    let raw = fs::read(&path)?;
    let original = Project::from_json(std::str::from_utf8(&raw)?)?;
    check(
        original.schema_version() == 19,
        "actual P5 exact source required",
    )?;
    let before = original.to_json()?;
    let (p, report) = original.migrate_living_copy_with_receipt(LivingMigrationReceipt {
        source_schema: 19,
        source_size_bytes: raw.len() as u64,
        source_sha256: sha(&raw),
    })?;
    check(
        original.to_json()? == before && fs::read(&path)? == raw,
        "migration changed original",
    )?;
    check(
        p.schema_version() == 20 && report.from_schema == 19 && report.to_schema == 20,
        "migration not explicit 19→20",
    )?;
    save(out, &format!("{name}-migrated"), &p)?;
    Ok(p)
}
fn package_file(raw: &[u8]) -> R<ValidatedPackage> {
    Ok(validate_package(raw)?)
}
fn native_package(root: &Path, name: &str) -> R<ValidatedPackage> {
    package_file(&fs::read(root.join("assets").join(format!("{name}.lta")))?)
}
fn relative_lamp() -> R<ValidatedPackage> {
    package_file(include_bytes!("../../../tests/p4/fixtures/qa-lamp.lta"))
}
fn absolute_lamp(relative: &ValidatedPackage, name: &str, raw: &[u8]) -> R<ValidatedPackage> {
    let mut manifest = relative.manifest().clone();
    manifest.asset_id = format!("p6-{name}");
    manifest.name = format!("P6 QA {name} (синтетический профиль)");
    manifest.description =
        "Original mathematical absolute IES fixture; no measured product claim.".into();
    let resource = manifest
        .photometry
        .as_ref()
        .ok_or("relative IES missing")?
        .resource
        .clone();
    let mut resources = BTreeMap::new();
    for r in &manifest.resources {
        resources.insert(
            r.name.clone(),
            if r.name == resource {
                raw.to_vec()
            } else {
                relative
                    .resource_bytes(&r.name)
                    .ok_or("source resource missing")?
                    .to_vec()
            },
        );
    }
    Ok(build_package(manifest, resources)?)
}
fn static_plant(relative: &ValidatedPackage) -> R<ValidatedPackage> {
    let raw = include_bytes!("../../../tests/p6/fixtures/static-plant.glb");
    let mut m = relative.manifest().clone();
    m.asset_id = "p6-static-plant".into();
    m.kind = AssetKind::Plant;
    m.name = "P6 QA статическая геометрическая модель растения".into();
    m.description = "Original geometric QA, not a real plant product.".into();
    m.photometry = None;
    let a = inspect_glb(raw)?;
    let name = "models/static-plant.glb".to_owned();
    m.model = Some(ModelSpec {
        dimensions_m: a.dimensions_m(),
        pivot_m: a.base_pivot_m(),
        lods: vec![LodSpec {
            resource: name.clone(),
            min_screen_fraction: 0.,
        }],
        material_overrides: BTreeMap::new(),
    });
    m.plant = Some(PlantSpec {
        species: Some("Synthetic plant QA".into()),
        planting_height_m: Some(1.2),
        mature_height_m: Some(1.2),
        mature_crown_width_m: Some(0.6),
    });
    m.resources = vec![ResourceRef {
        name: name.clone(),
        role: ResourceRole::Model,
        sha256: String::new(),
        bytes: 0,
    }];
    Ok(build_package(m, BTreeMap::from([(name, raw.to_vec())]))?)
}
fn plant(
    form: ArchitectureForm,
    point: Point2,
    height: f64,
    crown: f64,
    mature_h: f64,
    mature_c: f64,
) -> PlantSpecDraft {
    let mut d = PlantSpecDraft::new_local(point);
    d.plant.species = format!("Synthetic QA {form:?}");
    d.plant.specification = "Illustrative geometry only, not botanical or nursery data".into();
    d.plant.planting_height_m = height;
    d.plant.planting_crown_m = crown;
    d.plant.mature_height_m = mature_h;
    d.plant.mature_crown_m = mature_c;
    d.plant.growth_years = 10;
    let p = &mut d.passport.profile;
    p.name = d.plant.species.clone();
    p.species = d.plant.species.clone();
    p.planting_height_m = height;
    p.planting_crown_m = crown;
    p.mature_height_m = mature_h;
    p.mature_crown_m = mature_c;
    p.growth_years = 10;
    p.specification = d.plant.specification.clone();
    d.visual = PlantVisual::Procedural {
        recipe: ArchitectureRecipe::preset(form),
    };
    d.phenology = PhenologyRecipe::preset(form);
    d
}
fn architecture(out: &Path, limits: LivingLimits, c: &CancelToken) -> R<()> {
    let mut rows = vec![];
    for (name, form, h, d) in [
        ("broadleaf", ArchitectureForm::Broadleaf, 6., 3.),
        ("conifer", ArchitectureForm::Conifer, 8., 3.),
        ("shrub", ArchitectureForm::Shrub, 2., 2.),
        ("herbaceous", ArchitectureForm::Herbaceous, 0.9, 0.6),
    ] {
        let mut r = ArchitectureRecipe::preset(form);
        r.asymmetry = 0.75;
        r.seed = 314159;
        for (season, age, day) in [
            ("summer", 10., 175),
            ("winter", 10., 364),
            ("spring", 10., 100),
            ("young", 0., 175),
            ("autumn", 10., 285),
            ("jan1", 10., 0),
        ] {
            let input = ArchitectureInput {
                recipe: r.clone(),
                growth: GrowthSpec {
                    planting_height_m: h * 0.35,
                    planting_crown_m: d * 0.35,
                    mature_height_m: h,
                    mature_crown_m: d,
                    growth_years: 10,
                    age_years: age,
                },
                phenology: PhenologyRecipe::preset(form),
                day_of_year: day,
            };
            let geometry = generate_architecture(&input, limits, c)?;
            check(
                geometry == generate_architecture(&input, limits, c)?,
                "architecture nondeterministic",
            )?;
            rows.push(json!({"name":format!("{name}-{season}"),"input":input,"geometry":geometry}));
        }
    }
    data(out, "architectures", &json!(rows))?;
    Ok(())
}
fn plant_edit(p: &mut Project, out: &Path, limits: LivingLimits, c: &CancelToken) -> R<u64> {
    let owner = 12;
    let mut d = p.plant_spec_draft(owner)?;
    d.age_at_reference_years = 6.;
    d.yaw_deg = 31.;
    if let PlantVisual::Procedural { recipe } = &mut d.visual {
        recipe.primary_branches = 24;
        recipe.asymmetry = 0.7;
    }
    let before = p.to_json()?;
    let r = p.revision();
    save(out, "C-plant-before", p)?;
    let prepared = p.prepare_plant_spec(owner, d, limits, c)?;
    check(
        prepared.object_id() == owner && p.to_json()? == before && p.revision() == r,
        "existing plant preview changed native ID/source",
    )?;
    save(out, "C-plant-preview", prepared.preview_project())?;
    p.apply_plant_spec(prepared)?;
    check(p.revision() == r + 1, "plant not one action")?;
    let edited = p.to_json()?;
    save(out, "C-plant-applied", p)?;
    p.undo()?.ok_or("plant undo missing")?;
    save(out, "C-plant-undo", p)?;
    p.redo()?.ok_or("plant redo missing")?;
    check(p.to_json()? == edited, "plant redo differed")?;
    save(out, "C-plant-redo", p)?;
    let mut rows = vec![];
    for (name, year, day) in [
        ("native-jan1", 0., 0),
        ("native-winter", 0., 364),
        ("native-summer", 0., 175),
        ("native-mature", 20., 175),
    ] {
        let input = p
            .effective_architecture(owner, year, day)
            .ok_or("native effective season/age missing")?;
        let geometry = generate_architecture(&input, limits, c)?;
        rows.push(json!({"name":name,"input":input,"geometry":geometry}));
    }
    data(out, "native-plant-architecture", &json!(rows))?;
    check(p.to_json()? == edited, "season changed persisted project")?;
    check(
        p.effective_architecture(owner, -100., 175).is_none()
            && p.effective_architecture(owner, 0., 365).is_none(),
        "preplant/invalid day not refused",
    )?;
    let mut bad = plant(
        ArchitectureForm::Shrub,
        Point2::new(0.1, 0.1),
        1.,
        1.,
        1.5,
        1.5,
    );
    bad.plant.position = Point2::new(0.1, 0.1);
    check(
        p.prepare_plant_at(Point2::new(0.1, 0.1), bad, limits, c)
            .is_err(),
        "new full-circle outside accepted",
    )?;
    let cancelled = CancelToken::default();
    cancelled.cancel();
    let d = p.plant_spec_draft(owner)?;
    check(
        p.prepare_plant_spec(owner, d, limits, &cancelled).is_err(),
        "cancelled plant edit not refused",
    )?;
    check(p.to_json()? == edited, "negative plant test mutated source")?;
    Ok(owner)
}
fn new_single(p: &mut Project, out: &Path, limits: LivingLimits, c: &CancelToken) -> R<u64> {
    let point = Point2::new(60., 90.);
    let d = plant(ArchitectureForm::Conifer, point, 1.6, 0.9, 5.0, 2.5);
    let b = p.to_json()?;
    let rev = p.revision();
    save(out, "C-single-before", p)?;
    let pr = p.prepare_plant_at(point, d.clone(), limits, c)?;
    let id = pr.object_id();
    check(
        p.to_json()? == b && p.revision() == rev,
        "single preview mutated original",
    )?;
    save(out, "C-single-preview", pr.preview_project())?;
    p.apply_plant_spec(pr)?;
    check(p.revision() == rev + 1, "single not one action")?;
    save(out, "C-single-applied", p)?;
    let done = p.to_json()?;
    check(
        p.prepare_plant_at(point, d, limits, c).is_err() && p.to_json()? == done,
        "actual occupied planted circle not protected",
    )?;
    p.undo()?.ok_or("single undo absent")?;
    save(out, "C-single-undo", p)?;
    p.redo()?.ok_or("single redo absent")?;
    save(out, "C-single-redo", p)?;
    let input = p
        .effective_architecture(id, 0., 175)
        .ok_or("actual new single architecture missing")?;
    let geom = generate_architecture(&input, limits, c)?;
    data(
        out,
        "C-single-geometry",
        &json!([{"name":"new-native-conifer","input":input,"geometry":geom}]),
    )?;
    Ok(id)
}
#[allow(clippy::too_many_arguments)] // Independent fixture matrix, not production API.
fn group(
    p: &mut Project,
    out: &Path,
    name: &str,
    domain: u64,
    guide: Option<u64>,
    recipe: PlantingRecipe,
    species: Vec<PlantGroupSpecies>,
    limits: LivingLimits,
    c: &CancelToken,
) -> R<Value> {
    let before = p.to_json()?;
    let revision = p.revision();
    let bf = save(out, &format!("{name}-before"), p)?;
    let draft = PlantGroupDraft {
        domain_owner: domain,
        guide_owner: guide,
        points: vec![],
        recipe,
        species,
    };
    let pr = p.prepare_planting_group(draft, limits, c)?;
    check(
        pr.can_apply() && !pr.member_ids().is_empty(),
        "actual group no feasible candidates",
    )?;
    check(
        p.to_json()? == before && p.revision() == revision,
        "group preview changed source",
    )?;
    if name == "C-mix142" {
        for (n, spacing) in [("C-dense-1k", 0.45), ("C-dense-10k", 0.15)] {
            let mut input = pr.input().clone();
            input.recipe.spacing_m = spacing;
            input.recipe.pattern = PlacementPattern::Rows;
            input.recipe.density = 1.;
            for species in &mut input.species {
                species.planting_crown_m = 0.08;
                species.mature_crown_m = 0.12;
                species.minimum_spacing_m = 0.08;
            }
            let result = evaluate_planting(&input, limits, c)?;
            check(
                result == evaluate_planting(&input, limits, c)?,
                "dense planting candidate nondeterministic",
            )?;
            data(
                out,
                n,
                &json!({"input":input,"result":result,"terrain_xyz":xyz(&input.terrain)?}),
            )?;
            println!(
                "actual pure {n} candidates={} accepted={}",
                result.examined,
                result.accepted.len()
            );
        }
        let limit = LivingLimits {
            max_candidates: 10,
            ..limits
        };
        check(
            evaluate_planting(pr.input(), limit, c).is_err(),
            "plant candidate cap ignored",
        )?;
    }
    let ids = pr.member_ids().to_vec();
    let gid = pr.group_id();
    let result = pr.result().clone();
    let f = data(
        out,
        &format!("{name}-result"),
        &json!({"input":pr.input(),"result":result,"domain_owner":domain,"guide_owner":guide,"group_id":gid,"ids":ids,"terrain_xyz":xyz(&pr.input().terrain)?}),
    )?;
    save(out, &format!("{name}-preview"), pr.preview_project())?;
    p.apply_planting_group(pr)?;
    check(p.revision() == revision + 1, "group not one history action")?;
    let ap = save(out, &format!("{name}-applied"), p)?;
    p.undo()?.ok_or("group undo missing")?;
    let u = save(out, &format!("{name}-undo"), p)?;
    p.redo()?.ok_or("group redo missing")?;
    let re = save(out, &format!("{name}-redo"), p)?;
    check(
        p.plant_group(gid)
            .ok_or("group missing after redo")?
            .members
            .len()
            == ids.len(),
        "group count changed",
    )?;
    println!(
        "actual {name} owner={domain} accepted={} examined={}",
        ids.len(),
        result.examined
    );
    Ok(
        json!({"name":name,"file":f,"before":bf,"project":ap,"undo":u,"redo":re,"ids":ids,"group_id":gid}),
    )
}
fn species(form: ArchitectureForm, key: &str, h: f64, d: f64) -> PlantGroupSpecies {
    PlantGroupSpecies {
        species_key: key.into(),
        weight: 1.,
        minimum_spacing_m: d,
        draft: plant(form, Point2::default(), h, d, h * 1.8, d * 1.5),
    }
}
fn add_no_go(p: &mut Project) -> R<u64> {
    let site = p
        .geometry_v2_view()
        .ok_or("actual geometry missing")?
        .site_region;
    let mut exclusions = p
        .geometry_v2_view()
        .ok_or("actual geometry missing")?
        .exclusions
        .clone();
    let id = p
        .commit_geometry(
            p.revision(),
            GeometryCommand::CreateRegion(RegionDraft {
                label: "QA явная запретная область посадки".into(),
                note: None,
                tint: [120, 80, 80],
                material: MaterialRef::LegacyUnknown,
                region: Region2 {
                    outer: vec![
                        Point2::new(49., 69.),
                        Point2::new(51., 69.),
                        Point2::new(51., 71.),
                        Point2::new(49., 71.),
                    ],
                    holes: vec![],
                },
            }),
        )?
        .id;
    exclusions.push(id);
    p.commit_geometry(
        p.revision(),
        GeometryCommand::SetRegionClip {
            site_region: site,
            exclusions,
        },
    )?;
    Ok(id)
}
fn add_guide(p: &mut Project) -> R<u64> {
    let points = [
        Point2::new(4., 18.),
        Point2::new(4., 48.),
        Point2::new(5., 73.),
    ];
    let curve = CurvePath {
        start: points[0],
        segments: vec![
            CurveSegment::Line { end: points[1] },
            CurveSegment::Line { end: points[2] },
        ],
        closed: false,
    };
    let command = GeometryCommand::CreateCurvePath(PathDraft {
        label: "QA отдельная авторская направляющая изгороди".into(),
        curve,
        width: WidthProfile {
            knots: vec![
                WidthKnot {
                    station: 0.,
                    width_m: 0.5,
                },
                WidthKnot {
                    station: 1.,
                    width_m: 0.5,
                },
            ],
        },
        material: MaterialRef::Conceptual {
            name: "Направляющая QA".into(),
        },
        priority: 0,
    });
    Ok(p.commit_geometry(p.revision(), command)?.id)
}
fn direct_case(
    out: &Path,
    c: &CancelToken,
    limits: LivingLimits,
    asym: &ValidatedPackage,
    relative: &ValidatedPackage,
) -> R<()> {
    let iso = asset_format::parse_ies(include_bytes!(
        "../../../tests/p6/fixtures/absolute-isotropic.ies"
    ))?;
    let quadrant = asset_format::parse_ies(include_bytes!(
        "../../../tests/p6/fixtures/absolute-quadrant.ies"
    ))?;
    let ridge = TerrainSource {
        samples: [
            (0., -1., 0.),
            (2., -1., 2.),
            (4., -1., 0.),
            (0., 1., 0.),
            (2., 1., 2.),
            (4., 1., 0.),
        ]
        .into_iter()
        .map(|(x, y, z)| Sample {
            at: Point2::new(x, y),
            elevation: z,
        })
        .collect(),
        breaklines: vec![vec![1, 4]],
    };
    let mut rows = vec![];
    let mut one = |name: &str,
                   profile: asset_format::PhotometryProfile,
                   profile_name: &str,
                   src: [f64; 3],
                   angles: [f64; 3],
                   point: [f64; 3],
                   normal: [f64; 3],
                   dimmer: f64,
                   near: Option<f64>,
                   occluded: bool|
     -> R<()> {
        let frame = photometric_frame(src, angles[0], angles[1], angles[2])?;
        let a = PhotometricLight {
            owner_id: 1,
            profile,
            frame: frame.clone(),
            dimmer,
            minimum_distance_m: near,
        };
        let result = sample_direct(
            &[a],
            point,
            normal,
            if occluded { Some(&ridge) } else { None },
            occluded,
            limits,
            c,
        )?;
        rows.push(json!({"name":name,"profile":profile_name,"source":src,"angles":angles,"point":point,"normal":normal,"dimmer":dimmer,"near":near,"terrain_occlusion":occluded,"terrain_xyz":if occluded{xyz(&ridge)?}else{vec![]},"frame":frame,"result":result}));
        Ok(())
    };
    for d in [1., 2., 4., 5.] {
        one(
            &format!("iso-{d}"),
            iso.clone(),
            "absolute-isotropic.ies",
            [0., 0., d],
            [0.; 3],
            [0.; 3],
            [0., 0., 1.],
            1.,
            Some(0.1),
            false,
        )?;
    }
    one(
        "iso-incidence",
        iso.clone(),
        "absolute-isotropic.ies",
        [0., 0., 5.],
        [0.; 3],
        [0.; 3],
        [0., 1., 1.],
        1.,
        Some(0.1),
        false,
    )?;
    one(
        "iso-unknown-near",
        iso.clone(),
        "absolute-isotropic.ies",
        [0., 0., 5.],
        [0.; 3],
        [0.; 3],
        [0., 0., 1.],
        1.,
        None,
        false,
    )?;
    one(
        "iso-near",
        iso.clone(),
        "absolute-isotropic.ies",
        [0., 0., 0.05],
        [0.; 3],
        [0.; 3],
        [0., 0., 1.],
        1.,
        Some(0.1),
        false,
    )?;
    one(
        "iso-backface",
        iso.clone(),
        "absolute-isotropic.ies",
        [0., 0., 5.],
        [0.; 3],
        [0.; 3],
        [0., 0., -1.],
        1.,
        Some(0.1),
        false,
    )?;
    one(
        "ridge",
        iso.clone(),
        "absolute-isotropic.ies",
        [0., 0., 1.],
        [0.; 3],
        [4., 0., 1.],
        [0., 0., 1.],
        1.,
        Some(0.1),
        true,
    )?;
    one(
        "ridge-clear",
        iso.clone(),
        "absolute-isotropic.ies",
        [0., 0., 4.],
        [0.; 3],
        [4., 0., 3.],
        [0., 0., 1.],
        1.,
        Some(0.1),
        true,
    )?;
    one(
        "asym-rotated",
        asym.photometry().ok_or("absolute IES missing")?.clone(),
        "absolute-asym.ies",
        [0., 0., 5.],
        [90., 12., -5.],
        [1.2, 1., 0.],
        [0., 0., 1.],
        0.65,
        Some(0.2),
        false,
    )?;
    one(
        "relative",
        relative.photometry().ok_or("relative IES missing")?.clone(),
        "relative",
        [0., 0., 5.],
        [0.; 3],
        [0.; 3],
        [0., 0., 1.],
        1.,
        Some(0.1),
        false,
    )?;
    one(
        "angular-unknown",
        quadrant.clone(),
        "absolute-quadrant.ies",
        [0., 0., 0.],
        [0.; 3],
        [2., 0., 2.],
        [0., 0., -1.],
        1.,
        Some(0.1),
        false,
    )?;
    data(out, "direct-cases", &json!(rows))?;
    Ok(())
}
fn light(
    p: &mut Project,
    out: &Path,
    name: &str,
    pkg: &ValidatedPackage,
    point: Point2,
    yaw: f64,
) -> R<u64> {
    let id = p.place_package_asset(pkg, point, yaw, None, None)?.id;
    let b = p.to_json()?;
    let r = p.revision();
    save(out, &format!("{name}-before"), p)?;
    let mut d: LightSpecDraft = p.light_spec_draft(id, pkg)?;
    d.emitter_local_m = [0.22, 2.55, 0.06];
    d.yaw_deg = 13.;
    d.pitch_deg = 8.;
    d.roll_deg = -3.;
    d.dimmer = 0.75;
    d.minimum_distance_m = Some(0.8);
    d.enabled = true;
    d.cct_kelvin = Some(3000.);
    let pr = p.prepare_light_spec(id, d)?;
    check(
        p.to_json()? == b && p.revision() == r,
        "lamp preview mutated source",
    )?;
    save(out, &format!("{name}-preview"), pr.preview_project())?;
    p.apply_light_spec(pr)?;
    check(p.revision() == r + 1, "lamp edit not one history action")?;
    save(out, &format!("{name}-applied"), p)?;
    p.undo()?.ok_or("lamp undo absent")?;
    save(out, &format!("{name}-undo"), p)?;
    p.redo()?.ok_or("lamp redo absent")?;
    save(out, &format!("{name}-redo"), p)?;
    Ok(id)
}
#[allow(clippy::too_many_arguments)] // Independent fixture matrix, not production API.
fn study(
    p: &mut Project,
    out: &Path,
    name: &str,
    ids: Vec<u64>,
    packages: Vec<ValidatedPackage>,
    normal: ReceiverNormal,
    limits: LivingLimits,
    c: &CancelToken,
) -> R<Value> {
    let r = p.revision();
    let before = p.to_json()?;
    let bf = save(out, &format!("{name}-before"), p)?;
    let d = LightingStudyDraft {
        domain_owner: 10,
        light_ids: ids,
        origin: Point2::new(0.31, -0.17),
        spacing_m: 2.,
        normal_mode: normal,
        terrain_occlusion: true,
        packages,
    };
    let pr = p.prepare_lighting_study(d, limits, c)?;
    check(
        pr.can_apply() && p.to_json()? == before,
        "light preview invalid/mutated source",
    )?;
    let gid = pr.study_id();
    let result = pr.result().clone();
    let f = data(
        out,
        &format!("{name}-result"),
        &json!({"result":result,"domain":p.construction_domain(10)?,"frames":pr.input().lights.iter().map(|l|json!({"owner_id":l.owner_id,"frame":l.frame,"dimmer":l.dimmer,"minimum_distance_m":l.minimum_distance_m})).collect::<Vec<_>>(),"normal_mode":pr.input().normal_mode,"origin":pr.input().origin,"spacing_m":pr.input().spacing_m,"terrain_occlusion":pr.input().terrain_occlusion,"terrain_xyz":xyz(&p.site().ok_or("actual TIN missing")?.terrain)?,"study_id":gid}),
    )?;
    save(out, &format!("{name}-preview"), pr.preview_project())?;
    p.apply_lighting_study(pr)?;
    check(p.revision() == r + 1, "study not one action")?;
    let ap = save(out, &format!("{name}-applied"), p)?;
    p.undo()?.ok_or("study undo missing")?;
    let u = save(out, &format!("{name}-undo"), p)?;
    p.redo()?.ok_or("study redo missing")?;
    let re = save(out, &format!("{name}-redo"), p)?;
    println!(
        "actual study {name} complete={} incomplete={}",
        result.complete_count, result.incomplete_count
    );
    Ok(json!({"name":name,"file":f,"before":bf,"project":ap,"undo":u,"redo":re,"study_id":gid}))
}
fn static_case(
    p: &mut Project,
    out: &Path,
    pkg: &ValidatedPackage,
    limits: LivingLimits,
    c: &CancelToken,
) -> R<()> {
    // Real existing native original plant attached to exact static package. No
    // false procedural growth; preserve legacy source, don't invent new plant.
    let owner = 14;
    let mut d = p.plant_spec_draft(owner)?;
    let old = p.to_json()?;
    let mut profile = d.passport.profile.clone();
    profile.species = "Synthetic plant QA".into();
    profile.name = "Synthetic static plant QA".into();
    profile.planting_height_m = 1.2;
    profile.mature_height_m = 1.2;
    profile.mature_crown_m = 0.6;
    profile.planting_crown_m = 0.6;
    d.passport.profile = profile.clone();
    d.passport.source = PassportSource::Package {
        identity: pkg.identity().clone(),
        user_supplemented: true,
    };
    // New exact package metadata retained, author effective geometry may be
    // separately authored. No fake morphology on static package.
    d.visual = PlantVisual::StaticPackage {
        identity: pkg.identity().clone(),
    };
    d.packages = vec![pkg.clone()];
    let pr = p.prepare_plant_spec(owner, d, limits, c)?;
    check(
        p.to_json()? == old && pr.object_id() == owner,
        "static attach preview changed source",
    )?;
    save(out, "C-static-before", p)?;
    p.apply_plant_spec(pr)?;
    save(out, "C-static-applied", p)?;
    check(
        p.effective_architecture(owner, 10., 175).is_none(),
        "static package incorrectly procedural",
    )?;
    p.undo()?.ok_or("static undo absent")?;
    save(out, "C-static-undo", p)?;
    p.redo()?.ok_or("static redo absent")?;
    save(out, "C-static-redo", p)?;
    Ok(())
}
fn run(root: &Path, out: &Path) -> R<()> {
    fs::create_dir(out)?;
    let c = CancelToken::default();
    let limits = LivingLimits::default();
    let a = migrate(root, out, "A-base")?;
    let b = migrate(root, out, "B-base")?;
    let mut p = migrate(root, out, "C-restored")?;
    check(
        a.site().is_none() && b.site().is_none(),
        "expected legacy flat samples",
    )?;
    let d = plant(
        ArchitectureForm::Broadleaf,
        Point2::new(5., 5.),
        1.,
        0.6,
        2.,
        1.,
    );
    check(
        a.prepare_plant_at(Point2::new(5., 5.), d, limits, &c)
            .is_err(),
        "new plant without actual TIN accepted",
    )?;
    architecture(out, limits, &c)?;
    let owner = plant_edit(&mut p, out, limits, &c)?;
    let new_plant = new_single(&mut p, out, limits, &c)?;
    let relative = relative_lamp()?;
    let absolute = absolute_lamp(
        &relative,
        "absolute-asym",
        include_bytes!("../../../tests/p6/fixtures/absolute-asym.ies"),
    )?;
    let static_pkg = static_plant(&relative)?;
    fs::create_dir(out.join("packages"))?;
    for (n, pkg) in [
        ("qa-relative", &relative),
        ("p6-absolute-asym", &absolute),
        ("p6-static-plant", &static_pkg),
    ] {
        write(&out.join("packages").join(format!("{n}.lta")), pkg.bytes())?;
    }
    direct_case(out, &c, limits, &absolute, &relative)?;
    static_case(&mut p, out, &static_pkg, limits, &c)?;
    // Positive actual group on existing source polygon with two holes and
    // protected actual paths/plants/MAF. Small authored herbaceous QA sizes.
    let no_go = add_no_go(&mut p)?;
    let mixed = vec![
        species(ArchitectureForm::Herbaceous, "herb", 0.35, 0.3),
        species(ArchitectureForm::Shrub, "shrub", 0.6, 0.4),
    ];
    let recipe = PlantingRecipe {
        pattern: PlacementPattern::Staggered,
        spacing_m: 1.1,
        rotation_deg: 19.,
        seed: 1234,
        density: 1.,
        origin: Point2::new(0.2, -0.3),
        ..Default::default()
    };
    let mix = group(
        &mut p, out, "C-mix142", 142, None, recipe, mixed, limits, &c,
    )?;
    // Separate author guide, not an existing carriageway or fake spline.
    let guide = add_guide(&mut p)?;
    let recipe = PlantingRecipe {
        pattern: PlacementPattern::Hedge,
        spacing_m: 0.8,
        seed: 444,
        density: 1.,
        allow_group_crown_overlap: true,
        ..Default::default()
    };
    let hedge = group(
        &mut p,
        out,
        "C-hedge",
        4,
        Some(guide),
        recipe,
        vec![species(ArchitectureForm::Shrub, "hedge", 0.65, 0.65)],
        limits,
        &c,
    )?;
    let mut edited_copy = Project::from_json(&p.to_json()?)?;
    let selected = mix["ids"].as_array().ok_or("mix ids")?[0]
        .as_u64()
        .ok_or("mix id")?;
    let mut d = edited_copy.plant_spec_draft(selected)?;
    let stale = edited_copy.prepare_plant_spec(selected, d.clone(), limits, &c)?;
    d.yaw_deg += 11.;
    let edit = edited_copy.prepare_plant_spec(selected, d, limits, &c)?;
    edited_copy.apply_plant_spec(edit)?;
    check(
        edited_copy.group_member_manually_edited(selected),
        "manual native member edit not visible",
    )?;
    let e = edited_copy.to_json()?;
    check(
        edited_copy.apply_plant_spec(stale).is_err() && edited_copy.to_json()? == e,
        "stale candidate mutated manually edited group",
    )?;
    save(out, "C-manual-member-edited", &edited_copy)?;
    let lamp = light(&mut p, out, "C-lamp", &absolute, Point2::new(60., 68.), 37.)?;
    let known = study(
        &mut p,
        out,
        "C-study-absolute",
        vec![lamp],
        vec![absolute.clone()],
        ReceiverNormal::Horizontal,
        limits,
        &c,
    )?;
    let relative_id = light(
        &mut p,
        out,
        "C-relative-lamp",
        &relative,
        Point2::new(62., 70.),
        0.,
    )?;
    let partial = study(
        &mut p,
        out,
        "C-study-partial",
        vec![lamp, relative_id],
        vec![absolute.clone(), relative.clone()],
        ReceiverNormal::Horizontal,
        limits,
        &c,
    )?;
    let terrain = study(
        &mut p,
        out,
        "C-study-terrain",
        vec![lamp],
        vec![absolute.clone()],
        ReceiverNormal::Terrain,
        limits,
        &c,
    )?;
    let mut changed = Project::from_json(&p.to_json()?)?;
    let asset = changed
        .detailed_asset(lamp)
        .ok_or("actual lamp disappeared")?
        .clone();
    changed.resize_detailed_asset(lamp, asset.width_m, asset.depth_m, asset.height_m + 0.1)?;
    check(
        changed.light_spec_needs_review(lamp),
        "changed native mount dimensions not flagged",
    )?;
    check(
        !changed.stale_lighting_study_ids().is_empty(),
        "changed source did not stale frozen light study",
    )?;
    save(out, "C-lamp-review-required", &changed)?;
    let lib = PackageLibrary::open(out.join("lib"))?;
    for n in ["bench-v1", "bench-v2", "real-paving"] {
        lib.import(&native_package(root, n)?)?;
    }
    for pkg in [&relative, &absolute, &static_pkg] {
        lib.import(pkg)?;
    }
    let raw = p.to_json()?;
    let bundle = build_project_bundle(&raw, &lib)?;
    write(&out.join("C-complete.ltp"), &bundle)?;
    let clean = PackageLibrary::open(out.join("clean-lib"))?;
    let restored = restore_project_bundle(&bundle, &clean)?;
    check(restored == raw, "P6 portable raw mismatch")?;
    write(&out.join("C-restored.json"), restored.as_bytes())?;
    data(
        out,
        "index",
        &json!({"plant_owner":owner,"new_plant":new_plant,"groups":[mix,hedge],"studies":[known,partial,terrain],"lamp":lamp,"relative_lamp":relative_id,"guide":guide,"no_go":no_go,"raw_sha256":sha(raw.as_bytes()),"bundle_sha256":sha(&bundle)}),
    )?;
    Ok(())
}
fn main() -> R<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    check(
        args.len() == 2,
        "usage p6_diagnostic <P5 extracted root> <new output dir>",
    )?;
    run(Path::new(&args[0]), Path::new(&args[1]))
}
