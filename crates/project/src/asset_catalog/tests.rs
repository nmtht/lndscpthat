use super::*;
use asset_format::{
    License, LodSpec, ModelSpec, ResourceRef, ResourceRole, Version, build_package,
};
use std::fs;

fn project() -> Project {
    Project::new_v4(
        Crs::Local {
            name: "P4 QA".into(),
        },
        Point2::default(),
    )
    .unwrap()
}
/// Original test tetrahedron. Actual metre geometry, not a fake declared
/// model. Bounds and standard GLB framing are independent of the A encoder.
fn glb(size: [f64; 3]) -> Vec<u8> {
    let [w, d, h] = size.map(|n| n as f32);
    let positions = [
        [-w / 2., 0., -d / 2.],
        [w / 2., 0., -d / 2.],
        [0., 0., d / 2.],
        [0., h, 0.],
    ];
    let normals = [[0., 1., 0.]; 4];
    let indices: [u16; 12] = [0, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3];
    let bin: Vec<u8> = positions
        .into_iter()
        .flatten()
        .chain(normals.into_iter().flatten())
        .flat_map(f32::to_le_bytes)
        .chain(indices.into_iter().flat_map(u16::to_le_bytes))
        .collect();
    let mut json=serde_json::to_vec(&serde_json::json!({
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"indices":2,"mode":4}]}],
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":48,"target":34962},
            {"buffer":0,"byteOffset":48,"byteLength":48,"target":34962},
            {"buffer":0,"byteOffset":96,"byteLength":24,"target":34963}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-w/2.,0.,-d/2.],"max":[w/2.,h,d/2.]},
            {"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"},
            {"bufferView":2,"componentType":5123,"count":12,"type":"SCALAR"}]
    })).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ')
    }
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4e4f534au32.to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004e4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}
fn package(version: u16, size: [f64; 3], licensed: bool) -> ValidatedPackage {
    let man = PackageManifestV1 {
        asset_id: "qa-tetra".into(),
        variant_id: "default".into(),
        version: Version {
            major: version,
            minor: 0,
            patch: 0,
        },
        name: "Авторский тестовый объект".into(),
        description: "P4 тестовая геометрия".into(),
        manufacturer: Some("QA studio".into()),
        sku: Some(format!("P4-{version}")),
        source_url: Some("https://example.invalid/test".into()),
        license: licensed.then(|| License {
            name: "CC0".into(),
            author: Some("Original QA geometry".into()),
            url: None,
            attribution: None,
            redistribution_permitted: true,
        }),
        price: Some(asset_format::Price {
            amount: 1234.,
            currency: "RUB".into(),
            as_of: "2027-01-01".into(),
            unit: "шт".into(),
            source: None,
        }),
        model: Some(ModelSpec {
            dimensions_m: size,
            pivot_m: [0.; 3],
            lods: vec![LodSpec {
                resource: "qa.glb".into(),
                min_screen_fraction: 0.,
            }],
            material_overrides: BTreeMap::new(),
        }),
        resources: vec![ResourceRef {
            name: "qa.glb".into(),
            role: ResourceRole::Model,
            sha256: String::new(),
            bytes: 0,
        }],
        ..Default::default()
    };
    build_package(man, BTreeMap::from([("qa.glb".into(), glb(size))])).unwrap()
}
fn assert_native_same(before: &Project, after: &Project) {
    assert_eq!(before.geometry_v2_view(), after.geometry_v2_view());
    assert_eq!(before.composition_view(), after.composition_view());
    assert_eq!(before.site(), after.site());
    assert_eq!(before.design_graph(), after.design_graph());
    assert_eq!(before.frame(), after.frame());
}
#[test]
fn actual_p3_migration_copy_preserves_frozen_variant_bytes_and_ids() {
    let raw = include_str!("../../../../tests/p3/evidence/actual-frozen-variants.lndscp.json");
    let p = Project::from_json(raw).unwrap();
    assert_eq!(p.schema_version(), 17);
    assert_eq!(p.to_json().unwrap(), raw);
    let (mut copy, report) = p
        .migrate_asset_catalog_copy_with_receipt(AssetCatalogMigrationReceipt {
            source_schema: 17,
            source_size_bytes: raw.len() as u64,
            source_sha256: sha(raw.as_bytes()),
        })
        .unwrap();
    assert_eq!(report.preserved_compositions, 1);
    assert_eq!(copy.schema_version(), 18);
    assert_eq!(copy.records(), p.records());
    assert_native_same(&p, &copy);
    assert_eq!(p.to_json().unwrap(), raw);
    let saved = copy.to_json().unwrap();
    assert_eq!(
        Project::from_json(&saved).unwrap().to_json().unwrap(),
        saved
    );
    let mut changed: serde_json::Value = serde_json::from_str(&saved).unwrap();
    changed["schema_version"] = 17.into();
    assert!(Project::from_json(&changed.to_string()).is_err());
    // Real P2/P3 authors and frozen alternatives are unaffected by actual
    // P4 placed package instances, not merely by an empty envelope.
    let before = copy.composition_worker_snapshot();
    let pkg = package(1, [2., 1., 1.5], true);
    let origin = copy.frame().origin;
    let id = copy
        .place_package_asset(&pkg, origin.offset(5., 5.), 0., None, None)
        .unwrap()
        .id;
    assert!(copy.pinned_asset(id).is_some());
    assert_native_same(&before, &copy);
    assert!(
        before
            .records()
            .iter()
            .all(|(id, r)| copy.record(*id) == Some(r))
    );
    let raw = copy.to_json().unwrap();
    assert_eq!(Project::from_json(&raw).unwrap().to_json().unwrap(), raw);
}
#[test]
fn pin_upgrade_deduplicates_preserves_manual_dimensions_pose_and_history() {
    let mut p = project();
    let original = p.composition_worker_snapshot();
    let one = package(1, [2., 1., 1.5], true);
    let two = package(2, [3., 1., 2.], true);
    let a = p
        .place_package_asset(&one, Point2::new(3., 4.), 90., None, None)
        .unwrap()
        .id;
    assert_eq!(p.revision(), 1);
    assert_eq!(p.asset_catalog_view().unwrap().versions.len(), 1);
    let old_id = p.detailed_asset(a).unwrap().source_concept;
    let concept = p.record(old_id).unwrap().clone();
    let b = p
        .place_package_asset(&one, Point2::new(15., 4.), 0., None, None)
        .unwrap()
        .id;
    assert_ne!(a, b);
    assert_eq!(p.asset_catalog_view().unwrap().versions.len(), 1);
    let old_proxy = p.pinned_asset(a).unwrap().proxy_catalog_id;
    p.resize_detailed_asset(a, 2.5, 1., 1.5).unwrap();
    p.set_asset_pose(a, Point2::new(-5., 8.), 42.).unwrap();
    let before_upgrade = p.to_json().unwrap();
    let prepared = p.prepare_asset_upgrade(a, &two).unwrap();
    assert!(prepared.diff().has_conflict);
    assert_eq!(prepared.diff().merged_dims, [2.5, 1., 1.5]);
    assert_eq!(prepared.diff().changed_resources, vec!["qa.glb".to_owned()]);
    assert!(p.apply_asset_upgrade(prepared.clone(), None).is_err());
    assert_eq!(p.to_json().unwrap(), before_upgrade);
    let revision = p.revision();
    assert_eq!(
        p.apply_asset_upgrade(prepared.clone(), Some(OverrideChoice::KeepMine))
            .unwrap()
            .id,
        a
    );
    assert_eq!(p.revision(), revision + 1);
    let actual = p.detailed_asset(a).unwrap();
    assert_eq!(dims(actual), [2.5, 1., 1.5]);
    assert_eq!(actual.position, Point2::new(-5., 8.));
    assert_eq!(actual.yaw_deg, 42.);
    assert_eq!(actual.source_concept, old_id);
    assert_eq!(p.record(old_id), Some(&concept));
    assert_eq!(p.pinned_asset(b).unwrap().proxy_catalog_id, old_proxy);
    assert_eq!(p.asset_binding(a).unwrap().identity, *two.identity());
    let q = p.package_asset_quantities(a).unwrap();
    assert_eq!(q.footprint_area_m2, 2.5);
    assert_eq!(q.count, 1);
    assert_eq!(q.declared_price, two.manifest().price);
    assert_native_same(&original, &p);
    let upgraded = p.to_json().unwrap();
    assert_eq!(
        Project::from_json(&upgraded).unwrap().to_json().unwrap(),
        upgraded
    );
    assert!(
        p.apply_asset_upgrade(prepared, Some(OverrideChoice::UseCatalog))
            .is_err()
    );
    p.undo().unwrap();
    assert_eq!(p.asset_binding(a).unwrap().identity, *one.identity());
    assert_eq!(dims(p.detailed_asset(a).unwrap()), [2.5, 1., 1.5]);
    p.redo().unwrap();
    assert_eq!(p.to_json().unwrap(), upgraded);
    // A regular manual pose/size edit still works, but legacy assignment
    // and raw package-proxy append/replace cannot bypass exact pin.
    assert!(p.assign_asset_catalog(a, old_proxy).is_err());
    let raw = p.to_json().unwrap();
    let mut profile = p.asset_catalog(old_proxy).unwrap().profile.clone();
    profile.name = "forged".into();
    assert!(p.update_asset_catalog(old_proxy, profile).is_err());
    let mut tampered = p.detailed_asset(a).unwrap().clone();
    tampered.catalog_revision = 2;
    assert!(
        p.execute(Command::Batch(vec![Command::ReplaceRecord {
            id: a,
            item: Artifact::DetailedAsset { asset: tampered }
        }]))
        .is_err()
    );
    assert_eq!(p.to_json().unwrap(), raw);
    let replacement = p.prepare_asset_upgrade(b, &two).unwrap();
    assert!(!replacement.diff().has_conflict);
    p.apply_asset_upgrade(replacement, None).unwrap();
    assert_eq!(dims(p.detailed_asset(b).unwrap()), [3., 1., 2.]);
}
#[test]
fn legacy_attach_preserves_source_pose_size_and_rejects_pin_collision() {
    let mut p = project();
    let cat = p.create_asset_catalog(AssetProfile::bench()).unwrap().id;
    let src = p
        .place_concept_asset(cat, Point2::new(5., 6.), 123., None, None)
        .unwrap()
        .id;
    let id = p.detail_asset(src).unwrap().id;
    p.resize_detailed_asset(id, 3., 0.7, 0.9).unwrap();
    let source = p.record(src).unwrap().clone();
    let pkg = package(1, [2., 1., 1.5], true);
    p.attach_package_asset(id, &pkg).unwrap();
    let a = p.detailed_asset(id).unwrap();
    assert_eq!(a.position, Point2::new(5., 6.));
    assert_eq!(a.yaw_deg, 123.);
    assert_eq!(dims(a), [3., 0.7, 0.9]);
    assert_eq!(p.record(src), Some(&source));
    let bad = package(1, [2.5, 1., 1.5], true);
    let saved = p.to_json().unwrap();
    assert!(p.prepare_asset_upgrade(id, &bad).is_err());
    assert!(
        p.place_package_asset(&bad, Point2::default(), 0., None, None)
            .is_err()
    );
    assert_eq!(p.to_json().unwrap(), saved);
    let mut json: serde_json::Value = serde_json::from_str(&saved).unwrap();
    json["asset_catalog_v1"]["versions"][0]["manifest"]["sku"] = "forged".into();
    assert!(Project::from_json(&json.to_string()).is_err());
}
struct TestDir(std::path::PathBuf);
impl TestDir {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "p4-project-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn library(&self, name: &str) -> PackageLibrary {
        PackageLibrary::open(self.0.join(name)).unwrap()
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn independent_store_bundle_exact_restore_and_negative_atomicity() {
    let dir = TestDir::new();
    let lib = dir.library("one");
    let clean = dir.library("two");
    let one = package(1, [2., 1., 1.5], true);
    let two = package(2, [3., 1., 2.], true);
    assert!(lib.import(&one).unwrap());
    assert!(!lib.import(&one).unwrap());
    assert!(lib.import(&two).unwrap());
    let conflict = package(1, [2.5, 1., 1.5], true);
    assert!(lib.import(&conflict).is_err());
    assert_eq!(lib.scan().unwrap().packages.len(), 2);
    let mut p = project();
    let id = p
        .place_package_asset(&one, Point2::default(), 0., None, None)
        .unwrap()
        .id;
    p.place_package_asset(&two, Point2::new(10., 10.), 0., None, None)
        .unwrap();
    let json = p.to_json().unwrap();
    assert!(matches!(
        clean.resolve(one.identity()),
        PackageResolution::Missing
    ));
    assert!(build_project_bundle(&json, &clean).is_err());
    assert_eq!(p.to_json().unwrap(), json);
    let bundle = build_project_bundle(&json, &lib).unwrap();
    assert_eq!(bundle, build_project_bundle(&json, &lib).unwrap());
    let parsed = read_project_bundle(&bundle).unwrap();
    assert_eq!(parsed.project_json(), json);
    assert_eq!(parsed.dependencies().count(), 2);
    // Corrupt/truncated/trailing data all rejected before library install.
    let mut corrupt = bundle.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(restore_project_bundle(&corrupt, &clean).is_err());
    assert!(restore_project_bundle(&bundle[..bundle.len() - 1], &clean).is_err());
    let mut extended = bundle.clone();
    extended.push(0);
    assert!(restore_project_bundle(&extended, &clean).is_err());
    assert!(clean.scan().unwrap().packages.is_empty());
    let third = dir.library("conflict");
    third.import(&conflict).unwrap();
    assert!(restore_project_bundle(&bundle, &third).is_err());
    assert_eq!(
        third.scan().unwrap().packages,
        vec![conflict.identity().clone()]
    );
    assert_eq!(restore_project_bundle(&bundle, &clean).unwrap(), json);
    assert_eq!(restore_project_bundle(&bundle, &clean).unwrap(), json);
    let reopened = Project::from_json(&json).unwrap();
    assert_eq!(reopened.pinned_asset(id), p.pinned_asset(id));
    let PackageResolution::Ready(restored) = clean.resolve(one.identity()) else {
        panic!()
    };
    assert_eq!(restored.bytes(), one.bytes());
    // Corrupt the actual stored file and verify no "latest" substitution.
    let path = fs::read_dir(clean.root())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .contains(&one.identity().package_sha256)
        })
        .unwrap();
    fs::write(path, b"corrupt").unwrap();
    assert!(matches!(
        clean.resolve(one.identity()),
        PackageResolution::Invalid(_)
    ));
    assert!(matches!(
        clean.resolve(two.identity()),
        PackageResolution::Ready(_)
    ));
    assert!(build_project_bundle(&json, &clean).is_err());
    assert!(clean.import(&one).is_err());
    assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
}
#[test]
fn missing_license_blocks_complete_export_only() {
    let dir = TestDir::new();
    let lib = dir.library("private");
    let pkg = package(1, [2., 1., 1.5], false);
    lib.import(&pkg).unwrap();
    let mut p = project();
    p.place_package_asset(&pkg, Point2::default(), 0., None, None)
        .unwrap();
    let raw = p.to_json().unwrap();
    assert!(build_project_bundle(&raw, &lib).is_err());
    assert_eq!(Project::from_json(&raw).unwrap().to_json().unwrap(), raw);
}

#[test]
fn explicit_removal_and_pruning_preserve_source_and_undo() {
    let mut p = project();
    let one = package(1, [2., 1., 1.5], true);
    let two = package(2, [3., 1., 2.], true);
    let id = p
        .place_package_asset(&one, Point2::default(), 0., None, None)
        .unwrap()
        .id;
    let concept_id = p.detailed_asset(id).unwrap().source_concept;
    let concept = p.record(concept_id).unwrap().clone();
    let prepared = p.prepare_asset_upgrade(id, &two).unwrap();
    p.apply_asset_upgrade(prepared, None).unwrap();
    assert!(p.remove_unused_package_version(one.identity()).is_err()); // Concept refers to V1.
    assert!(p.remove_unused_package_version(two.identity()).is_err()); // Actual refers to V2.
    let before = p.to_json().unwrap();
    p.remove_package_asset(id).unwrap();
    assert!(p.record(id).is_none());
    assert!(p.asset_binding(id).is_none());
    assert_eq!(p.record(concept_id), Some(&concept));
    p.undo().unwrap();
    assert_eq!(p.to_json().unwrap(), before);
    p.redo().unwrap();
    assert!(p.record(id).is_none());
    let before = p.to_json().unwrap();
    p.remove_unused_package_version(two.identity()).unwrap();
    assert_eq!(p.asset_catalog_view().unwrap().versions.len(), 1);
    let saved = p.to_json().unwrap();
    assert_eq!(
        Project::from_json(&saved).unwrap().to_json().unwrap(),
        saved
    );
    p.undo().unwrap();
    assert_eq!(p.to_json().unwrap(), before);
    p.redo().unwrap();
    assert_eq!(p.to_json().unwrap(), saved);
}

#[test]
fn real_tin_coverage_rejects_uncovered_placement_or_upgrade_without_mutation() {
    use terrain::{Sample, TerrainSource};
    use vegetation::{PlantKind, ScatterSettings};
    let mut p = project();
    let points = [
        Point2::new(0., 0.),
        Point2::new(10., 0.),
        Point2::new(10., 10.),
        Point2::new(0., 10.),
    ];
    let boundary = p
        .execute(Command::Add(Shape::Polygon {
            vertices: points.to_vec(),
        }))
        .unwrap()
        .id;
    let terrain = TerrainSource {
        samples: points
            .into_iter()
            .map(|at| Sample {
                at,
                elevation: at.x * 0.1 + at.y * 0.2,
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
    let one = package(1, [2., 1., 1.5], true);
    let two = package(2, [3., 1., 2.], true);
    let before = p.to_json().unwrap();
    assert!(
        p.place_package_asset(&one, Point2::new(9.5, 5.), 0., None, None)
            .is_err()
    );
    assert_eq!(p.to_json().unwrap(), before);
    let id = p
        .place_package_asset(&one, Point2::new(8.8, 5.), 0., None, None)
        .unwrap()
        .id;
    let saved = p.to_json().unwrap();
    let diff = p.prepare_asset_upgrade(id, &two).unwrap();
    assert!(!diff.diff().merged_terrain_supported);
    assert!(!diff.diff().new_defaults_terrain_supported);
    assert!(p.apply_asset_upgrade(diff.clone(), None).is_err());
    assert!(p.resize_detailed_asset(id, 9., 1., 1.).is_err());
    assert!(p.set_asset_pose(id, Point2::new(9.5, 5.), 0.).is_err());
    assert_eq!(p.to_json().unwrap(), saved);
    p.set_asset_pose(id, Point2::new(7.5, 5.), 0.).unwrap();
    assert!(p.apply_asset_upgrade(diff, None).is_err());
    let prepared = p.prepare_asset_upgrade(id, &two).unwrap();
    assert!(prepared.diff().merged_terrain_supported);
    p.apply_asset_upgrade(prepared, None).unwrap();
    assert_eq!(dims(p.detailed_asset(id).unwrap()), [3., 1., 2.]);
}

/// Independent E's actual model transaction/bundle, frozen on Linux. On every
/// CI platform load the exact source bytes, retain the actual native IDs and
/// override (not defaults), and restore the exact package blobs into a fresh
/// local library. No geometry, asset or project generation is involved.
#[test]
fn actual_frozen_v18_portable_bundle_cross_platform() {
    let raw = include_str!("../../../../tests/p4/fixtures/portable-small.json");
    let bundle = include_bytes!("../../../../tests/p4/fixtures/portable-small.ltp");
    const V1: &str = "6c788e65240095022cb9a5fbe2e50a3d86c681715e9a63715583aa8dc8b5595a";
    const V2: &str = "e15dc090dc0699770bd61cf3bfd4f3dafeb3006d6fde2e6de68f3aef3dffb8ae";
    const LAMP: &str = "d4d9f81c23c29a1179aae6601d9436cb9a2bc80501ba29759c0b6a7e22312105";
    assert_eq!(
        sha(raw.as_bytes()),
        "6bcdbf9a3b4a8977eb703b23a18e37a9a3627dc4cb256d03823da68f9e4f19f2"
    );
    assert_eq!(
        sha(bundle),
        "1481397fc48fff1ff53398c5383e90e5b4037ef4df30e27eb3ab001504548fe7"
    );
    let verified = read_project_bundle(bundle).unwrap();
    assert_eq!(verified.project_json(), raw);
    let dependencies = verified.dependencies().collect::<Vec<_>>();
    assert_eq!(
        dependencies
            .iter()
            .map(|(id, _)| id.package_sha256.as_str())
            .collect::<Vec<_>>(),
        vec![V1, LAMP, V2]
    );
    for (id, bytes) in &dependencies {
        assert_eq!(sha(bytes), id.package_sha256);
    }
    let model = Project::from_json(raw).unwrap();
    assert_eq!(model.schema_version(), ASSET_CATALOG_SCHEMA);
    assert_eq!(model.revision(), 0);
    assert_eq!(model.history_token(), 0);
    assert_eq!(
        model
            .records()
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        (1..=9).collect::<Vec<_>>()
    );
    assert_eq!(model.asset_catalog_view().unwrap().versions.len(), 3);
    for (id, source, catalog, digest, point, yaw) in [
        (3, 2, 9, V2, Point2::new(1., 2.), 90.),
        (5, 4, 1, V1, Point2::new(4., 2.), 0.),
        (8, 7, 6, LAMP, Point2::new(8., 3.), 90.),
    ] {
        let asset = model.detailed_asset(id).unwrap();
        assert_eq!(asset.source_concept, source);
        assert_eq!(asset.catalog_id, catalog);
        assert_eq!(asset.position, point);
        assert_eq!(asset.yaw_deg, yaw);
        assert_eq!(
            model.pinned_asset(id).unwrap().identity.package_sha256,
            digest
        );
    }
    let overridden = model.detailed_asset(3).unwrap();
    assert_eq!(dims(overridden), [2., 0.6, 0.95]);
    assert!(overridden.dimensions_overridden());
    assert!(!model.detailed_asset(5).unwrap().dimensions_overridden());
    assert!(!model.detailed_asset(8).unwrap().dimensions_overridden());
    assert_eq!(model.to_json().unwrap().as_bytes(), raw.as_bytes());

    let temp = TestDir::new();
    let library = temp.library("frozen-v18");
    for (id, _) in &dependencies {
        assert!(matches!(library.resolve(id), PackageResolution::Missing));
    }
    assert_eq!(verified.install(&library).unwrap(), 3);
    assert_eq!(verified.install(&library).unwrap(), 0);
    for (id, bytes) in dependencies {
        let PackageResolution::Ready(package) = library.resolve(id) else {
            panic!("Frozen exact dependency could not be restored");
        };
        assert_eq!(package.identity(), id);
        assert_eq!(package.bytes(), bytes);
        assert_eq!(
            package.manifest(),
            &model
                .asset_catalog_view()
                .unwrap()
                .version(&id.package_sha256)
                .unwrap()
                .manifest
        );
    }
    // Reassembly from exact original project bytes and restored byte-identical
    // dependencies, not a regenerated scene or re-encoded model.
    assert_eq!(
        build_project_bundle(raw, &library).unwrap().as_slice(),
        bundle
    );
    assert_eq!(restore_project_bundle(bundle, &library).unwrap(), raw);
}
