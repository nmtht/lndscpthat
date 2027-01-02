use super::*;
use crate::geometry_v2::{GeometryCommand, MaterialRef, RegionDraft};
use geometry::v2::Region2;
use terrain::{Sample, TerrainSource};
use vegetation::{PlacementPattern, PlantKind, PlantingRecipe, ScatterSettings};

fn blank() -> Project {
    Project::new_v6(
        Crs::Local {
            name: "P6 QA".into(),
        },
        Point2::default(),
    )
    .unwrap()
}
fn square(x: f64, y: f64, w: f64) -> Vec<Point2> {
    vec![
        Point2::new(x, y),
        Point2::new(x + w, y),
        Point2::new(x + w, y + w),
        Point2::new(x, y + w),
    ]
}
fn site(p: &mut Project) {
    let corners = square(0., 0., 40.);
    let boundary = p
        .execute(Command::Add(Shape::Polygon {
            vertices: corners.clone(),
        }))
        .unwrap()
        .id;
    let terrain = TerrainSource {
        samples: corners
            .into_iter()
            .chain([Point2::new(20., 20.)])
            .map(|at| Sample {
                at,
                elevation: 0.05 * at.x,
            })
            .collect(),
        breaklines: vec![],
    };
    let scatter = |kind| ScatterSettings {
        seed: 1,
        kind,
        spacing: 10.,
        density: 0.,
        max_slope: 89.,
        patches: vec![],
    };
    p.execute(Command::SetSite(Some(Box::new(SiteSettings {
        terrain,
        survey: None,
        boundary,
        paths: vec![],
        trees: scatter(PlantKind::Tree),
        grass: scatter(PlantKind::Grass),
        graph: None,
        import: None,
    }))))
    .unwrap();
}
fn draft(point: Point2) -> PlantSpecDraft {
    PlantSpecDraft::new_local(point)
}
#[test]
fn explicit_copy_preserves_p4_and_p5_native_data() {
    let old = Project::from_json(include_str!(
        "../../../../tests/p4/fixtures/portable-small.json"
    ))
    .unwrap();
    let raw = old.to_json().unwrap();
    let (p5, _) = old
        .migrate_detail_copy_with_receipt(crate::detail::DetailMigrationReceipt {
            source_schema: 18,
            source_size_bytes: raw.len() as u64,
            source_sha256: sha(raw.as_bytes()),
        })
        .unwrap();
    let raw = p5.to_json().unwrap();
    let (p6, report) = p5
        .migrate_living_copy_with_receipt(LivingMigrationReceipt {
            source_schema: 19,
            source_size_bytes: raw.len() as u64,
            source_sha256: sha(raw.as_bytes()),
        })
        .unwrap();
    assert_eq!(report.to_schema, 20);
    assert_eq!(p5.records(), p6.records());
    assert_eq!(p5.geometry_v2_view(), p6.geometry_v2_view());
    assert_eq!(p5.asset_catalog_view(), p6.asset_catalog_view());
    assert_eq!(p5.detail_view(), p6.detail_view());
    assert_eq!(p5.to_json().unwrap(), raw);
    let saved = p6.to_json().unwrap();
    assert_eq!(
        Project::from_json(&saved).unwrap().to_json().unwrap(),
        saved
    );
}
#[test]
fn planted_circle_boundary_and_actual_edit_atomic_calendar() {
    let mut p = blank();
    site(&mut p);
    let cancel = CancelToken::default();
    let limits = LivingLimits::default();
    let point = Point2::new(12., 12.);
    let before = p.to_json().unwrap();
    let rev = p.revision();
    let candidate = p
        .prepare_plant_at(point, draft(point), limits, &cancel)
        .unwrap();
    let id = candidate.object_id();
    assert_eq!(p.to_json().unwrap(), before);
    assert_eq!(p.revision(), rev);
    assert!(candidate.preview_project().plant_spec(id).is_some());
    p.apply_plant_spec(candidate.clone()).unwrap();
    assert!(p.apply_plant_spec(candidate).is_err());
    let source = p.plant_spec(id).unwrap().source_concept;
    for day in [0, 364] {
        let input = p.effective_architecture(id, 0., day).unwrap();
        assert_eq!(input.day_of_year, day);
        vegetation::generate_architecture(&input, limits, &cancel).unwrap();
    }
    assert!(p.effective_architecture(id, 0., 365).is_none());
    assert!(!p.plant_present(id, -1.));
    let applied = p.to_json().unwrap();
    for rejected in [Point2::new(0.01, 12.), point] {
        assert!(
            p.prepare_plant_at(rejected, draft(rejected), limits, &cancel)
                .is_err()
        );
    }
    assert_eq!(p.to_json().unwrap(), applied);
    let mut edited = p.plant_spec_draft(id).unwrap();
    edited.age_at_reference_years = 5.;
    let edit = p.prepare_plant_spec(id, edited, limits, &cancel).unwrap();
    p.apply_plant_spec(edit).unwrap();
    assert_eq!(p.plant_spec(id).unwrap().source_concept, source);
    assert_eq!(
        p.effective_architecture(id, 2., 175)
            .unwrap()
            .growth
            .age_years,
        7.
    );
    p.undo().unwrap();
    assert_eq!(p.plant_spec(id).unwrap().age_at_reference_years, 0.);
    p.redo().unwrap();
    assert_eq!(p.plant_spec(id).unwrap().age_at_reference_years, 5.);
    let saved = p.to_json().unwrap();
    assert_eq!(
        Project::from_json(&saved).unwrap().to_json().unwrap(),
        saved
    );
}
#[test]
fn actual_group_baked_ids_retained_and_manual_edit_detected() {
    let mut p = blank();
    site(&mut p);
    let owner = p
        .commit_geometry(
            p.revision(),
            GeometryCommand::CreateRegion(RegionDraft {
                label: "P6 region".into(),
                note: None,
                tint: [120; 3],
                region: Region2 {
                    outer: square(5., 5., 20.),
                    holes: vec![square(12., 12., 3.)],
                }
                .canonicalized()
                .unwrap(),
                material: MaterialRef::LegacyUnknown,
            }),
        )
        .unwrap()
        .id;
    let cancel = CancelToken::default();
    let limits = LivingLimits::default();
    let before = p.to_json().unwrap();
    let candidate = p
        .prepare_planting_group(
            PlantGroupDraft {
                domain_owner: owner,
                guide_owner: None,
                points: vec![],
                recipe: PlantingRecipe {
                    pattern: PlacementPattern::Rows,
                    spacing_m: 5.,
                    ..PlantingRecipe::default()
                },
                species: vec![PlantGroupSpecies {
                    species_key: "birch".into(),
                    weight: 1.,
                    minimum_spacing_m: 2.,
                    draft: draft(Point2::default()),
                }],
            },
            limits,
            &cancel,
        )
        .unwrap();
    assert!(candidate.can_apply());
    assert!(!candidate.input().domain.regions[0].holes.is_empty());
    assert_eq!(p.to_json().unwrap(), before);
    let group = candidate.group_id();
    let members = candidate.member_ids().to_vec();
    p.apply_planting_group(candidate).unwrap();
    assert_eq!(p.plant_group(group).unwrap().members.len(), members.len());
    assert!(p.stale_plant_group_ids().is_empty());
    assert!(!p.group_member_manually_edited(members[0]));
    let mut edit = p.plant_spec_draft(members[0]).unwrap();
    edit.age_at_reference_years = 2.;
    let candidate = p
        .prepare_plant_spec(members[0], edit, limits, &cancel)
        .unwrap();
    p.apply_plant_spec(candidate).unwrap();
    assert!(p.group_member_manually_edited(members[0]));
    p.undo().unwrap();
    assert!(!p.group_member_manually_edited(members[0]));
    p.undo().unwrap();
    assert!(p.plant_group(group).is_none());
    assert!(members.iter().all(|id| p.plant_spec(*id).is_none()));
    p.redo().unwrap();
    assert!(members.iter().all(|id| p.plant_spec(*id).is_some()));
}

#[test]
fn absolute_ies_study_retains_exact_package_and_stales_on_dimmer_edit() {
    use asset_format::{build_package, validate_package};
    use vegetation::ReceiverNormal;
    let original =
        validate_package(include_bytes!("../../../../tests/p4/fixtures/qa-lamp.lta")).unwrap();
    // Independently authored analytic test photometry, explicitly not measured.
    // Preserve exact own P4 model and all resources, make the IES absolute.
    let mut manifest = original.manifest().clone();
    manifest.version.major += 10;
    let ies = manifest.photometry.as_ref().unwrap().resource.clone();
    let mut resources = manifest
        .resources
        .iter()
        .map(|r| {
            (
                r.name.clone(),
                original.resource_bytes(&r.name).unwrap().to_vec(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let text = String::from_utf8(resources[&ies].clone()).unwrap();
    assert!(text.contains("1 1000 2 5"));
    resources.insert(ies, text.replace("1 1000 2 5", "1 -1 2 5").into_bytes());
    let pkg = build_package(manifest, resources).unwrap();
    assert_eq!(pkg.photometry().unwrap().lumens_per_lamp, -1.);
    let mut p = blank();
    site(&mut p);
    let id = p
        .place_package_asset(&pkg, Point2::new(20., 20.), 25., None, None)
        .unwrap()
        .id;
    let mut draft = p.light_spec_draft(id, &pkg).unwrap();
    assert!(!draft.enabled);
    draft.enabled = true;
    draft.emitter_local_m = [0., 3., 0.];
    draft.minimum_distance_m = Some(1.);
    draft.cct_kelvin = Some(3000.);
    let pending = p.prepare_light_spec(id, draft).unwrap();
    p.apply_light_spec(pending).unwrap();
    assert_eq!(p.light_spec(id).unwrap().identity, *pkg.identity());
    assert!(!p.light_spec_needs_review(id));
    let study = p
        .prepare_lighting_study(
            LightingStudyDraft {
                domain_owner: p.geometry_v2_view().unwrap().site_region.unwrap(),
                light_ids: vec![id],
                origin: Point2::default(),
                spacing_m: 5.,
                normal_mode: ReceiverNormal::Horizontal,
                terrain_occlusion: false,
                packages: vec![pkg.clone()],
            },
            LivingLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    assert!(study.can_apply());
    assert!(study.result().complete_count > 0);
    assert!(study.result().max_lux.unwrap() > 0.);
    assert_eq!(study.input().lights[0].owner_id, id);
    let sid = study.study_id();
    let frozen = study.result().clone();
    p.apply_lighting_study(study).unwrap();
    assert!(p.stale_lighting_study_ids().is_empty());
    let mut draft = p.light_spec_draft(id, &pkg).unwrap();
    draft.dimmer = 0.5;
    let edit = p.prepare_light_spec(id, draft).unwrap();
    p.apply_light_spec(edit).unwrap();
    assert_eq!(p.stale_lighting_study_ids(), vec![sid]);
    assert_eq!(p.lighting_study(sid).unwrap().result, frozen);
    p.undo().unwrap();
    assert!(p.stale_lighting_study_ids().is_empty());
    let saved = p.to_json().unwrap();
    assert_eq!(
        Project::from_json(&saved).unwrap().to_json().unwrap(),
        saved
    );
}
