use super::*;
use asset_format::{build_package, validate_package};
use geometry::v2::{CurvePath, WidthProfile};
use geometry_v2::{GeometryCommand, MaterialRef, PathDraft, RegionDraft};
use hardscape::{ArrayIssue, GradeOperation, LayoutKind};
use std::fs;

fn project() -> Project {
    Project::new_v5(
        Crs::Local {
            name: "P5 QA".into(),
        },
        Point2::default(),
    )
    .unwrap()
}
fn receipt(raw: &str, schema: u32) -> DetailMigrationReceipt {
    DetailMigrationReceipt {
        source_schema: schema,
        source_size_bytes: raw.len() as u64,
        source_sha256: sha(raw.as_bytes()),
    }
}
fn actual_material() -> ValidatedPackage {
    validate_package(include_bytes!(
        "../../../../tests/p4/fixtures/qa-material.lta"
    ))
    .unwrap()
}
fn actual_bench() -> ValidatedPackage {
    validate_package(include_bytes!("../../../../tests/p4/fixtures/bench-v1.lta")).unwrap()
}
fn material_version(p: &ValidatedPackage, major: u16, license: bool) -> ValidatedPackage {
    let mut m = p.manifest().clone();
    m.version.major = major;
    if !license {
        m.license = None;
    }
    let files = m
        .resources
        .iter()
        .map(|r| (r.name.clone(), p.resource_bytes(&r.name).unwrap().to_vec()))
        .collect::<BTreeMap<_, _>>();
    build_package(m, files).unwrap()
}
fn square(x: f64, y: f64, w: f64, d: f64) -> Vec<Point2> {
    vec![
        Point2::new(x, y),
        Point2::new(x + w, y),
        Point2::new(x + w, y + d),
        Point2::new(x, y + d),
    ]
}
fn region(p: &mut Project, r: Region2) -> EntityId {
    p.commit_geometry(
        p.revision(),
        GeometryCommand::CreateRegion(RegionDraft {
            label: "P5 область".into(),
            note: None,
            tint: [120; 3],
            region: r,
            material: MaterialRef::LegacyUnknown,
        }),
    )
    .unwrap()
    .id
}
fn path(p: &mut Project, points: &[Point2]) -> EntityId {
    p.commit_geometry(
        p.revision(),
        GeometryCommand::CreateCurvePath(PathDraft {
            label: "P5 ось".into(),
            curve: CurvePath::from_polyline(points, false).unwrap(),
            width: WidthProfile::constant(2.),
            material: MaterialRef::LegacyUnknown,
            priority: 0,
        }),
    )
    .unwrap()
    .id
}
fn mapping() -> MaterialMapping {
    MaterialMapping {
        repeat_m: [0.75, 0.9],
        origin_xy: Point2::new(2., 3.),
        rotation_deg: 25.,
        scale_provenance: ScaleProvenance::UserAssumption,
    }
}
fn draft(pkg: Option<&ValidatedPackage>) -> ConstructionDraft {
    let mut d = ConstructionDraft::default();
    d.layout.format_mm = Some([1000., 500.]);
    d.layout.joint_mm = Some(5.);
    if let Some(pkg) = pkg {
        d.layers[0].material = ConstructionMaterial::Package {
            identity: pkg.identity().clone(),
            mapping: mapping(),
        };
        d.material_packages.push(pkg.clone());
    }
    d
}
fn add_site(p: &mut Project, w: f64) {
    use terrain::Sample;
    use vegetation::{PlantKind, ScatterSettings};
    let corners = square(0., 0., w, w);
    let boundary = p
        .execute(Command::Add(Shape::Polygon {
            vertices: corners.clone(),
        }))
        .unwrap()
        .id;
    let samples = corners
        .into_iter()
        .chain([Point2::new(w / 2., w / 2.)])
        .map(|at| Sample {
            at,
            elevation: 0.1 * at.x + 0.05 * at.y,
        })
        .collect();
    let terrain = TerrainSource {
        samples,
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
fn near(a: f64, b: f64, t: f64) {
    assert!((a - b).abs() <= t, "{a} differs from {b}")
}
#[test]
fn actual_v18_copy_and_v19_complete_material_package_closure() {
    let raw = include_str!("../../../../tests/p4/fixtures/portable-small.json");
    let old = Project::from_json(raw).unwrap();
    assert_eq!(old.schema_version(), 18);
    assert_eq!(old.to_json().unwrap(), raw);
    let (mut p, report) = old
        .migrate_detail_copy_with_receipt(receipt(raw, 18))
        .unwrap();
    assert_eq!(report.preserved_records, 9);
    assert_eq!(report.preserved_asset_versions, 3);
    assert_eq!(report.preserved_asset_bindings, 3);
    assert_eq!(p.records(), old.records());
    assert_eq!(p.geometry_v2_view(), old.geometry_v2_view());
    assert_eq!(p.composition_view(), old.composition_view());
    assert_eq!(p.asset_catalog_view(), old.asset_catalog_view());
    let mut migrated: serde_json::Value = serde_json::from_str(&p.to_json().unwrap()).unwrap();
    migrated.as_object_mut().unwrap().remove("detail_v1");
    migrated["schema_version"] = 18.into();
    assert_eq!(
        migrated,
        serde_json::from_str::<serde_json::Value>(raw).unwrap()
    );
    let id = region(
        &mut p,
        Region2 {
            outer: square(20., 20., 8., 8.),
            holes: vec![square(22., 22., 2., 2.)],
        },
    );
    let pkg = actual_material();
    let prep = p
        .prepare_construction(
            id,
            draft(Some(&pkg)),
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    let owner = prep.owner_id();
    assert_ne!(owner, id);
    assert_eq!(
        prep.preview_project()
            .construction_assignment(owner)
            .unwrap()
            .source_id,
        id
    );
    near(prep.layout().metrics.domain_area_m2, 60., 1e-7);
    assert!(p.construction_assignment(owner).is_none());
    p.apply_construction(prep).unwrap();
    assert!(p.pinned_material(pkg.identity()).is_some());
    assert_eq!(p.package_dependency_refs().len(), 4);
    let p4_bundle = include_bytes!("../../../../tests/p4/fixtures/portable-small.ltp");
    let temp = TempDir::new();
    let library = asset_catalog::PackageLibrary::open(&temp.0).unwrap();
    asset_catalog::restore_project_bundle(p4_bundle, &library).unwrap();
    assert!(asset_catalog::build_project_bundle(&p.to_json().unwrap(), &library).is_err());
    library.import(&pkg).unwrap();
    let json = p.to_json().unwrap();
    let complete = asset_catalog::build_project_bundle(&json, &library).unwrap();
    let verified = asset_catalog::read_project_bundle(&complete).unwrap();
    assert_eq!(verified.project_json(), json);
    assert_eq!(verified.dependencies().count(), 4);
    let clean = TempDir::new();
    let restored = asset_catalog::PackageLibrary::open(&clean.0).unwrap();
    assert_eq!(
        asset_catalog::restore_project_bundle(&complete, &restored).unwrap(),
        json
    );
    assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
    assert_eq!(
        asset_catalog::build_project_bundle(&json, &restored).unwrap(),
        complete
    );
    assert_eq!(old.to_json().unwrap(), raw);
}
#[test]
fn native_detail_hole_layout_layers_material_update_and_undo() {
    let mut p = project();
    let surface = region(
        &mut p,
        Region2 {
            outer: square(0., 0., 10., 8.),
            holes: vec![square(3., 3., 2., 2.)],
        },
    );
    let original = p
        .geometry_v2_view()
        .unwrap()
        .region(surface)
        .unwrap()
        .clone();
    let pkg = actual_material();
    let v2 = material_version(&pkg, 2, true);
    let mut d = draft(Some(&pkg));
    d.layout.rotation_deg = 19.;
    d.layout.pattern = Some(LayPattern::RunningBond);
    let before = p.to_json().unwrap();
    let rev = p.revision();
    let prep = p
        .prepare_construction(surface, d, WorkLimits::default(), &CancelToken::default())
        .unwrap();
    let owner = prep.owner_id();
    assert_eq!(p.to_json().unwrap(), before);
    let metrics = &prep.layout().metrics;
    near(metrics.domain_area_m2, 76., 1e-6);
    near(
        metrics.tile_area_m2.unwrap() + metrics.joint_area_m2.unwrap() + metrics.edge_area_m2,
        76.,
        1e-5,
    );
    assert!(metrics.cut_units.unwrap() > 0);
    p.apply_construction(prep).unwrap();
    assert_eq!(p.revision(), rev + 1);
    assert_eq!(
        p.geometry_v2_view().unwrap().region(surface),
        Some(&original)
    );
    let actual = p.geometry_v2_view().unwrap().region(owner).unwrap();
    assert_eq!(actual.region, original.region);
    let ids = p
        .construction_assignment(owner)
        .unwrap()
        .layers
        .iter()
        .map(|l| l.id)
        .collect::<Vec<_>>();
    let mut d = p.construction_draft(owner).unwrap();
    d.layers[1].thickness_mm = 177.;
    d.layers[0].material = ConstructionMaterial::Package {
        identity: v2.identity().clone(),
        mapping: mapping(),
    };
    d.material_packages.push(v2.clone());
    let first = p.to_json().unwrap();
    let stage = p
        .prepare_construction(owner, d, WorkLimits::default(), &CancelToken::default())
        .unwrap();
    let stale = stage.clone();
    p.apply_construction(stage).unwrap();
    let a = p.construction_assignment(owner).unwrap();
    assert_eq!(a.layers.iter().map(|l| l.id).collect::<Vec<_>>(), ids);
    assert_eq!(a.layers[1].thickness_mm, 177.);
    assert_eq!(a.layers[0].material.package_identity(), Some(v2.identity()));
    let q = p.paving_quantities(owner).unwrap();
    near(q.layers[1].volume_m3, 76. * 0.177, 1e-8);
    assert_eq!(
        p.geometry_v2_view().unwrap().region(owner).unwrap().region,
        original.region
    );
    let after = p.to_json().unwrap();
    assert!(p.apply_construction(stale).is_err());
    p.undo().unwrap();
    assert_eq!(p.to_json().unwrap(), first);
    p.redo().unwrap();
    assert_eq!(p.to_json().unwrap(), after);
    // A second overlapping finish cannot masquerade as extra quantity.
    let overlap = region(
        &mut p,
        Region2 {
            outer: square(8., 6., 5., 4.),
            holes: vec![],
        },
    );
    let saved = p.to_json().unwrap();
    assert!(
        p.prepare_construction(
            overlap,
            draft(None),
            WorkLimits::default(),
            &CancelToken::default()
        )
        .is_err()
    );
    assert_eq!(p.to_json().unwrap(), saved);
    let cancel = CancelToken::default();
    cancel.cancel();
    assert!(
        p.prepare_construction(
            owner,
            p.construction_draft(owner).unwrap(),
            WorkLimits::default(),
            &cancel
        )
        .is_err()
    );
    assert_eq!(p.to_json().unwrap(), saved);
}
#[test]
fn actual_p0_flat_path_owner_partition_never_counts_raw_overlapping_ribbons() {
    use asset_catalog::AssetCatalogMigrationReceipt;
    use composition::CompositionMigrationReceipt;
    use geometry_v2::MigrationReceipt;
    let raw = include_str!("../../../../tests/p0/P0-01-flat-junctions.lndscp.json");
    let p = Project::from_json(raw).unwrap();
    let (p, _) = p
        .migrate_geometry_copy_with_receipt(MigrationReceipt {
            source_schema: p.schema_version(),
            source_size_bytes: raw.len() as u64,
            source_sha256: sha(raw.as_bytes()),
        })
        .unwrap();
    let s = p.to_json().unwrap();
    let (p, _) = p
        .migrate_composition_copy_with_receipt(CompositionMigrationReceipt {
            source_schema: 16,
            source_size_bytes: s.len() as u64,
            source_sha256: sha(s.as_bytes()),
        })
        .unwrap();
    let s = p.to_json().unwrap();
    let (p, _) = p
        .migrate_asset_catalog_copy_with_receipt(AssetCatalogMigrationReceipt {
            source_schema: 17,
            source_size_bytes: s.len() as u64,
            source_sha256: sha(s.as_bytes()),
        })
        .unwrap();
    let s = p.to_json().unwrap();
    let (mut p, _) = p.migrate_detail_copy_with_receipt(receipt(&s, 18)).unwrap();
    let original = p.geometry_v2_view().unwrap().clone();
    let owners = [5, 7];
    let mut total = 0.;
    for id in owners {
        let expected = original
            .network
            .faces
            .iter()
            .filter(|f| f.owner_object_id == id)
            .map(|f| f.region.area_m2())
            .sum::<f64>();
        assert!(expected > 0.);
        let mut d = draft(None);
        d.layout.kind = LayoutKind::Loose;
        d.layout.pattern = None;
        d.layout.format_mm = None;
        d.layout.joint_mm = None;
        let prep = p
            .prepare_construction(id, d, WorkLimits::default(), &CancelToken::default())
            .unwrap();
        assert_eq!(prep.owner_id(), id);
        near(prep.layout().metrics.domain_area_m2, expected, 1e-5);
        assert_eq!(prep.layout().metrics.blank_units, None);
        total += prep.layout().metrics.domain_area_m2;
        p.apply_construction(prep).unwrap();
    }
    let area = p
        .geometry_v2_view()
        .unwrap()
        .network
        .faces
        .iter()
        .filter(|f| owners.contains(&f.owner_object_id))
        .map(|f| f.region.area_m2())
        .sum::<f64>();
    near(total, area, 1e-5);
    assert_eq!(p.geometry_v2_view(), Some(&original));
}
#[test]
fn baseline_is_not_survey_and_actual_grade_fill_atomic() {
    let mut p = project();
    add_site(&mut p, 10.);
    let original = p.site().unwrap().terrain.clone();
    let domain = p.geometry_v2_view().unwrap().site_region.unwrap();
    p.capture_grade_baseline(
        "Синтетический исходный TIN".into(),
        VerticalDatum::Unspecified,
    )
    .unwrap();
    assert_eq!(
        p.grade_baseline().unwrap().origin,
        BaselineOrigin::UserDesignSnapshot
    );
    let before = p.to_json().unwrap();
    let target = original
        .samples
        .iter()
        .find(|s| s.at == Point2::new(5., 5.))
        .unwrap()
        .elevation
        + 1.;
    let prep = p
        .prepare_grade(
            GradeOperation::Spot {
                at: Point2::new(5., 5.),
                elevation_m: target,
            },
            domain,
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    assert_eq!(p.to_json().unwrap(), before);
    near(prep.earthwork().fill_m3, 100. / 3., 1e-5);
    near(prep.earthwork().cut_m3, 0., 1e-6);
    near(prep.grade_result().max_outside_delta_m, 0., 1e-6);
    let stale = prep.clone();
    p.apply_grade(prep).unwrap();
    assert_eq!(p.grade_baseline().unwrap().terrain, original);
    assert!(p.apply_grade(stale).is_err());
    let saved = p.to_json().unwrap();
    let q = p
        .earthwork(domain, WorkLimits::default(), &CancelToken::default())
        .unwrap();
    near(q.fill_m3, 100. / 3., 1e-5);
    let mut proposed = p.site().unwrap().clone();
    proposed.terrain.samples[0].elevation += 1.;
    assert!(
        p.execute(Command::SetSite(Some(Box::new(proposed))))
            .is_err()
    );
    assert_eq!(p.to_json().unwrap(), saved);
    p.undo().unwrap();
    assert_eq!(&p.site().unwrap().terrain, &original);
    p.redo().unwrap();
    assert_eq!(p.to_json().unwrap(), saved);
    assert_eq!(
        Project::from_json(&saved).unwrap().to_json().unwrap(),
        saved
    );
}
#[test]
fn exact_pinned_asset_array_collision_and_align_existing_ids() {
    let mut p = project();
    add_site(&mut p, 40.);
    let axis = path(&mut p, &[Point2::new(5., 5.), Point2::new(25., 5.)]);
    let pkg = actual_bench();
    let original = p
        .place_package_asset(&pkg, Point2::new(5., 15.), 0., None, None)
        .unwrap()
        .id;
    p.resize_detailed_asset(original, 2., 0.6, 0.95).unwrap();
    let prototype = p.detailed_asset(original).unwrap().clone();
    let req = AssetArrayRequest {
        spacing_m: 5.,
        start_m: 2.,
        end_offset_m: 2.,
        lateral_m: 4.,
        yaw_offset_deg: 0.,
        align_tangent: true,
    };
    let before = p.to_json().unwrap();
    let blocked = p
        .prepare_asset_array(
            original,
            axis,
            AssetArrayRequest {
                spacing_m: 0.5,
                ..req
            },
            &pkg,
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    assert!(!blocked.can_apply());
    assert!(
        blocked
            .poses()
            .iter()
            .any(|s| s.issues.contains(&ArrayIssue::OverlapCandidate))
    );
    assert!(p.apply_asset_array(blocked).is_err());
    assert_eq!(p.to_json().unwrap(), before);
    let prep = p
        .prepare_asset_array(
            original,
            axis,
            req,
            &pkg,
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    assert!(prep.can_apply());
    assert_eq!(prep.poses().len(), 4);
    let ids = prep.inserted_ids().to_vec();
    assert_eq!(ids.len(), 4);
    let rev = p.revision();
    p.apply_asset_array(prep).unwrap();
    assert_eq!(p.revision(), rev + 1);
    assert_eq!(p.detailed_asset(original), Some(&prototype));
    for (i, id) in ids.iter().enumerate() {
        let a = p.detailed_asset(*id).unwrap();
        assert_eq!(a.position, Point2::new(7. + i as f64 * 5., 9.));
        assert_eq!([a.width_m, a.depth_m, a.height_m], [2., 0.6, 0.95]);
        assert_eq!(p.pinned_asset(*id).unwrap().identity, *pkg.identity());
        assert_ne!(a.source_concept, prototype.source_concept);
    }
    let added = p.to_json().unwrap();
    p.undo().unwrap();
    assert!(ids.iter().all(|id| p.detailed_asset(*id).is_none()));
    p.redo().unwrap();
    assert_eq!(p.to_json().unwrap(), added);
    let align = p
        .prepare_asset_alignment(
            ids.clone(),
            axis,
            AssetArrayRequest {
                lateral_m: -2.,
                ..req
            },
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    assert!(align.can_apply());
    p.apply_asset_alignment(align).unwrap();
    for (i, id) in ids.iter().enumerate() {
        let a = p.detailed_asset(*id).unwrap();
        assert_eq!(a.position, Point2::new(7. + i as f64 * 5., 3.));
        assert!(p.pinned_asset(*id).is_some());
    }
    p.undo().unwrap();
    assert_eq!(p.to_json().unwrap(), added);
}
struct TempDir(std::path::PathBuf);
impl TempDir {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "p5-model-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn author_finish_respects_explicit_site_and_no_go_without_silent_clipping() {
    let mut p = project();
    let site = region(
        &mut p,
        Region2 {
            outer: square(0., 0., 20., 20.),
            holes: vec![],
        },
    );
    let mask = region(
        &mut p,
        Region2 {
            outer: square(5., 5., 2., 2.),
            holes: vec![],
        },
    );
    p.commit_geometry(
        p.revision(),
        GeometryCommand::SetRegionClip {
            site_region: Some(site),
            exclusions: vec![mask],
        },
    )
    .unwrap();
    let crossing = region(
        &mut p,
        Region2 {
            outer: square(3., 3., 8., 8.),
            holes: vec![],
        },
    );
    let outside = region(
        &mut p,
        Region2 {
            outer: square(18., 18., 4., 4.),
            holes: vec![],
        },
    );
    let saved = p.to_json().unwrap();
    for selected in [crossing, outside] {
        assert!(
            p.prepare_construction(
                selected,
                draft(None),
                WorkLimits::default(),
                &CancelToken::default()
            )
            .is_err()
        );
        assert_eq!(p.to_json().unwrap(), saved);
    }
    let explicit = region(
        &mut p,
        Region2 {
            outer: square(3., 3., 8., 8.),
            holes: vec![square(5., 5., 2., 2.)],
        },
    );
    let prep = p
        .prepare_construction(
            explicit,
            draft(None),
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    near(prep.layout().metrics.domain_area_m2, 60., 1e-6);
    p.apply_construction(prep).unwrap();
}

#[test]
fn changed_outline_invalidates_current_finish_and_old_limit_is_rejected() {
    let mut p = project();
    let site = region(
        &mut p,
        Region2 {
            outer: square(0., 0., 20., 20.),
            holes: vec![],
        },
    );
    let mask = region(
        &mut p,
        Region2 {
            outer: square(5., 5., 2., 2.),
            holes: vec![],
        },
    );
    p.commit_geometry(
        p.revision(),
        GeometryCommand::SetRegionClip {
            site_region: Some(site),
            exclusions: vec![mask],
        },
    )
    .unwrap();
    let source = region(
        &mut p,
        Region2 {
            outer: square(3., 3., 8., 8.),
            holes: vec![square(5., 5., 2., 2.)],
        },
    );
    let mut too_many = draft(None);
    let layer = too_many.layers[1].clone();
    too_many.layers.resize(14, layer);
    let saved = p.to_json().unwrap();
    assert!(
        p.prepare_construction(
            source,
            too_many,
            WorkLimits::default(),
            &CancelToken::default()
        )
        .is_err()
    );
    assert_eq!(p.to_json().unwrap(), saved);
    let prep = p
        .prepare_construction(
            source,
            draft(None),
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    let owner = prep.owner_id();
    p.apply_construction(prep).unwrap();
    assert!(
        p.evaluate_construction(owner, None, WorkLimits::default(), &CancelToken::default())
            .is_ok()
    );
    p.commit_geometry(
        p.revision(),
        GeometryCommand::ReplaceRegion {
            object_id: owner,
            region: Region2 {
                outer: square(3., 3., 8., 8.),
                holes: vec![],
            },
        },
    )
    .unwrap();
    // The user's actual geometry edit is retained, but neither layout nor the
    // compatibility gross quantity is reported as a valid full finish.
    assert!(p.construction_assignment(owner).is_some());
    assert!(
        p.evaluate_construction(owner, None, WorkLimits::default(), &CancelToken::default())
            .is_err()
    );
    assert!(p.paving_quantities(owner).is_none());
    p.undo().unwrap();
    assert!(
        p.evaluate_construction(owner, None, WorkLimits::default(), &CancelToken::default())
            .is_ok()
    );
    assert!(p.paving_quantities(owner).is_some());
}

#[test]
fn changed_platform_source_flags_frozen_control_without_regrading() {
    use terrain::Sample;
    use vegetation::{PlantKind, ScatterSettings};
    let mut p = project();
    let boundary = p
        .execute(Command::Add(Shape::Polygon {
            vertices: square(0., 0., 4., 4.),
        }))
        .unwrap()
        .id;
    let samples = (0..=4)
        .flat_map(|x| {
            (0..=4).map(move |y| Sample {
                at: Point2::new(x as f64, y as f64),
                elevation: 0.,
            })
        })
        .collect();
    let scatter = |kind| ScatterSettings {
        seed: 1,
        kind,
        spacing: 4.,
        density: 0.,
        max_slope: 89.,
        patches: vec![],
    };
    p.execute(Command::SetSite(Some(Box::new(SiteSettings {
        terrain: TerrainSource {
            samples,
            breaklines: vec![],
        },
        survey: None,
        boundary,
        paths: vec![],
        trees: scatter(PlantKind::Tree),
        grass: scatter(PlantKind::Grass),
        graph: None,
        import: None,
    }))))
    .unwrap();
    p.capture_grade_baseline(
        "Явная локальная поверхность".into(),
        VerticalDatum::Unspecified,
    )
    .unwrap();
    let domain = p.geometry_v2_view().unwrap().site_region.unwrap();
    let source = region(
        &mut p,
        Region2 {
            outer: square(1.2, 1.2, 1.6, 1.6),
            holes: vec![],
        },
    );
    let platform = p
        .geometry_v2_view()
        .unwrap()
        .region(source)
        .unwrap()
        .region
        .clone();
    let op = GradeOperation::Platform {
        region: platform,
        elevation_at: Sample {
            at: Point2::new(2., 2.),
            elevation: 1.,
        },
        slope_x_percent: 2.,
        slope_y_percent: 0.,
        apron_m: 0.3,
    };
    let prep = p
        .prepare_grade_for_region(
            op,
            domain,
            Some(source),
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    p.apply_grade(prep).unwrap();
    let actual = p.site().unwrap().terrain.clone();
    let control = p.detail_view().unwrap().grade_controls[0].id;
    assert!(p.stale_grade_control_ids().is_empty());
    p.commit_geometry(
        p.revision(),
        GeometryCommand::ReplaceRegion {
            object_id: source,
            region: Region2 {
                outer: square(1.3, 1.2, 1.5, 1.6),
                holes: vec![],
            },
        },
    )
    .unwrap();
    assert_eq!(p.stale_grade_control_ids(), vec![control]);
    assert_eq!(p.site().unwrap().terrain, actual);
    let raw = p.to_json().unwrap();
    let reopened = Project::from_json(&raw).unwrap();
    assert_eq!(reopened.stale_grade_control_ids(), vec![control]);
    assert_eq!(reopened.site().unwrap().terrain, actual);
    p.undo().unwrap();
    assert!(p.stale_grade_control_ids().is_empty());
    assert_eq!(p.site().unwrap().terrain, actual);
}

#[test]
fn native_array_warns_about_conservative_actual_tree_envelope_not_fake_clearance() {
    let mut p = project();
    add_site(&mut p, 40.);
    let axis = path(&mut p, &[Point2::new(5., 5.), Point2::new(25., 5.)]);
    let pkg = actual_bench();
    let prototype = p
        .place_package_asset(&pkg, Point2::new(5., 15.), 0., None, None)
        .unwrap()
        .id;
    let symbol = p
        .execute(Command::Append(Artifact::Symbol {
            symbol: ConceptSymbol {
                generation: None,
                kind: ConceptKind::Tree,
                label: "Тестовое дерево".into(),
                position: Point2::new(7., 9.),
                diameter_m: 4.,
                note: None,
            },
        }))
        .unwrap()
        .id;
    let plant = p
        .execute(Command::Append(Artifact::Plant {
            plant: DetailedPlant {
                source_concept: symbol,
                position: Point2::new(7., 9.),
                species: "Test".into(),
                cultivar: None,
                model_key: "qa-tree".into(),
                planting_height_m: 1.,
                planting_crown_m: 1.,
                mature_height_m: 5.,
                mature_crown_m: 4.,
                growth_years: 10,
                specification: "Синтетические тестовые параметры".into(),
                associated_material: None,
            },
        }))
        .unwrap()
        .id;
    let req = AssetArrayRequest {
        spacing_m: 5.,
        start_m: 2.,
        end_offset_m: 2.,
        lateral_m: 4.,
        yaw_offset_deg: 0.,
        align_tangent: true,
    };
    let before = p.to_json().unwrap();
    let pending = p
        .prepare_asset_array(
            prototype,
            axis,
            req,
            &pkg,
            WorkLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
    assert_eq!(p.to_json().unwrap(), before);
    assert!(pending.can_apply()); // explicitly a warning, not asserted trunk fit
    let w = pending
        .planting_warnings()
        .iter()
        .find(|w| w.station_index == 0 && w.plant_id == plant)
        .unwrap();
    assert!(w.planting_overlap_m2 > 0.);
    assert!(w.mature_overlap_m2 >= w.planting_overlap_m2);
    assert!(!w.conceptual);
    assert!(
        pending
            .planting_warnings()
            .iter()
            .all(|w| w.plant_id != symbol)
    );
    let plant_record = p.record(plant).unwrap().clone();
    p.apply_asset_array(pending).unwrap();
    assert_eq!(p.record(plant), Some(&plant_record));
}
