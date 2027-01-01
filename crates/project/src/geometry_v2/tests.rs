use super::*;
fn project() -> Project {
    Project::new_v2(
        Crs::Local {
            name: "Geometry 2.0 test".into(),
        },
        Point2::default(),
    )
    .unwrap()
}
fn pt(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}
fn path(points: &[(f64, f64)], w: f64, label: &str) -> GeometryCommand {
    GeometryCommand::CreateCurvePath(PathDraft {
        label: label.into(),
        curve: CurvePath::from_polyline(
            &points.iter().map(|&(x, y)| pt(x, y)).collect::<Vec<_>>(),
            false,
        )
        .unwrap(),
        width: WidthProfile::constant(w),
        material: MaterialRef::LegacyUnknown,
        priority: 0,
    })
}
fn commit(p: &mut Project, c: GeometryCommand) -> EntityId {
    p.commit_geometry(p.revision(), c).unwrap().id
}
fn same_roundtrip(p: &Project) {
    let text = p.to_json().unwrap();
    let q = Project::from_json(&text).unwrap();
    assert_eq!(q.to_json().unwrap(), text);
    assert_eq!(q.geometry_v2_view(), p.geometry_v2_view());
}
fn hole_region() -> Region2 {
    Region2 {
        outer: vec![pt(0., 0.), pt(10., 0.), pt(10., 10.), pt(0., 10.)],
        holes: vec![vec![pt(3., 3.), pt(3., 7.), pt(7., 7.), pt(7., 3.)]],
    }
}
fn region(r: Region2) -> GeometryCommand {
    GeometryCommand::CreateRegion(RegionDraft {
        label: "Область".into(),
        note: None,
        tint: [110; 3],
        region: r,
        material: MaterialRef::LegacyUnknown,
    })
}

#[test]
fn legacy_wire_is_not_silently_migrated_and_receipt_is_immutable() {
    let old = Project::new(
        Crs::Local {
            name: "Legacy".into(),
        },
        pt(0., 0.),
    )
    .unwrap();
    let original = old.to_json().unwrap();
    assert_eq!(old.schema_version(), 4);
    assert!(old.geometry_v2_view().is_none());
    let mut old_json: serde_json::Value = serde_json::from_str(&original).unwrap();
    for version in 1..=15 {
        old_json["schema_version"] = version.into();
        let q = Project::from_json(&old_json.to_string()).unwrap();
        assert!(q.geometry_v2_view().is_none());
        assert!(!q.to_json().unwrap().contains("geometry_v2"));
    }
    let receipt = MigrationReceipt {
        source_schema: 15,
        source_sha256: "a".repeat(64),
        source_size_bytes: original.len() as u64,
    };
    let (p, report) = old
        .migrate_geometry_copy_with_receipt(receipt.clone())
        .unwrap();
    assert_eq!(report.from_schema, 15);
    assert_eq!(report.to_schema, 16);
    assert_eq!(
        p.geometry_v2_view().unwrap().migration_receipt.as_ref(),
        Some(&receipt)
    );
    assert_eq!(old.to_json().unwrap(), original);
    same_roundtrip(&p);
    let mut v: serde_json::Value = serde_json::from_str(&p.to_json().unwrap()).unwrap();
    v["schema_version"] = 15.into();
    assert!(Project::from_json(&v.to_string()).is_err());
    v["schema_version"] = 16.into();
    v.as_object_mut().unwrap().remove("geometry_v2");
    assert!(Project::from_json(&v.to_string()).is_err());
    assert!(
        old.migrate_geometry_copy_with_receipt(MigrationReceipt {
            source_schema: 16,
            source_sha256: "x".into(),
            source_size_bytes: 0
        })
        .is_err()
    );
}
#[test]
fn migrate_exact_actual_p0_copies() {
    for (text, paths, regions, reference) in [
        (
            include_str!("../../../../tests/p0/P0-01-flat-junctions.lndscp.json"),
            10,
            1,
            803.179317457,
        ),
        (
            include_str!("../../../../tests/p0/P0-02-courtyard.lndscp.json"),
            3,
            2,
            526.699848917,
        ),
        (
            include_str!("../../../../tests/p0/P0-03-terrain-park.lndscp.json"),
            2,
            3,
            515.325510780,
        ),
    ] {
        let original = Project::from_json(text).unwrap();
        let original_json = original.to_json().unwrap();
        let (copy, report) = original.migrate_geometry_copy().unwrap();
        assert_eq!((report.paths, report.regions), (paths, regions));
        assert_eq!(copy.file.entities, original.file.entities);
        assert_eq!(copy.file.records, original.file.records);
        assert_eq!(copy.file.design_graph, original.file.design_graph);
        assert_eq!(copy.site(), original.site());
        assert_eq!(copy.frame(), original.frame());
        assert_eq!(original.to_json().unwrap(), original_json);
        let g = copy.geometry_v2_view().unwrap();
        assert!(g.exclusions.is_empty());
        assert!(g.regions.values().all(|r| r.region.holes.is_empty()));
        assert!(
            (g.network.area_m2 - reference).abs() < 0.005,
            "area {} reference {reference}",
            g.network.area_m2
        );
        assert!(!copy.can_undo());
        same_roundtrip(&copy);
    }
}
#[test]
fn x_partition_priority_membership_preview_and_stable_ids() {
    let mut p = project();
    let a = commit(&mut p, path(&[(-5., 0.), (5., 0.)], 2., "A"));
    let b_cmd = path(&[(0., -5.), (0., 5.)], 2., "B");
    let before = p.to_json().unwrap();
    let preview = p.preview_geometry(p.revision(), b_cmd.clone()).unwrap();
    assert_eq!(p.to_json().unwrap(), before);
    assert!((preview.candidate.network.area_m2 - 36.).abs() < 1e-4);
    let b = commit(&mut p, b_cmd);
    assert_eq!(b, preview.selected_id);
    let n = p.network_snapshot().unwrap();
    assert!((n.area_m2 - 36.).abs() < 1e-4);
    assert_eq!(
        n.nodes
            .iter()
            .find(|r| r.xy.distance(pt(0., 0.)) < 1e-8)
            .unwrap()
            .incident
            .len(),
        4
    );
    let overlap = n
        .faces
        .iter()
        .find(|f| f.source_objects.len() == 2)
        .unwrap();
    let overlap_id = overlap.id;
    assert_eq!(overlap.owner_object_id, a);
    assert_eq!(overlap.source_objects, vec![a, b]);
    assert!((overlap.area_m2 - 4.).abs() < 1e-4);
    let old_nodes = n.nodes.iter().map(|n| n.id).collect::<Vec<_>>();
    let old_edges = n.edges.iter().map(|e| e.id).collect::<Vec<_>>();
    let saved = p.to_json().unwrap();
    commit(
        &mut p,
        GeometryCommand::SetMaterialPriority {
            object_id: b,
            material: MaterialRef::Conceptual {
                name: "Stone".into(),
            },
            priority: 1,
        },
    );
    let n = p.network_snapshot().unwrap();
    assert_eq!(n.nodes.iter().map(|n| n.id).collect::<Vec<_>>(), old_nodes);
    assert_eq!(n.edges.iter().map(|e| e.id).collect::<Vec<_>>(), old_edges);
    assert_eq!(
        n.faces
            .iter()
            .find(|f| f.source_objects.len() == 2)
            .unwrap()
            .owner_object_id,
        b
    );
    assert_eq!(
        n.faces
            .iter()
            .find(|f| f.source_objects.len() == 2)
            .unwrap()
            .id,
        overlap_id
    );
    let after = p.geometry_v2_view().unwrap().clone();
    same_roundtrip(&p);
    p.undo().unwrap();
    assert!((p.network_snapshot().unwrap().area_m2 - 36.).abs() < 1e-4);
    assert_eq!(
        p.network_snapshot()
            .unwrap()
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        old_nodes
    );
    p.redo().unwrap();
    assert_eq!(p.geometry_v2_view().unwrap().network, after.network);
    assert_ne!(p.to_json().unwrap(), saved);
    same_roundtrip(&p);
}
#[test]
fn invalid_legacy_commands_and_stale_preview_are_atomic() {
    let mut p = project();
    let id = commit(&mut p, path(&[(0., 0.), (10., 0.)], 2., "A"));
    let g = p.geometry_v2_view().unwrap();
    let axis = g.path(id).unwrap().axis_id;
    let original = p.to_json().unwrap();
    let rev = p.revision();
    let bad = path(&[(2., 0.), (8., 0.)], 2., "collinear duplicate");
    assert!(p.commit_geometry(rev, bad).is_err());
    assert!(
        p.execute(Command::Transform {
            id: axis,
            transform: Similarity2::translation(1., 0.)
        })
        .is_err()
    );
    assert!(p.execute(Command::Delete(axis)).is_err());
    assert!(p.set_concept_path_width(id, 3.).is_err());
    assert_eq!(p.revision(), rev);
    assert_eq!(p.to_json().unwrap(), original);
    let c = GeometryCommand::SetWidthProfile {
        object_id: id,
        width: WidthProfile::constant(3.),
    };
    let preview = p.preview_geometry(rev, c.clone()).unwrap();
    assert!((preview.candidate.network.area_m2 - 30.).abs() < 1e-4);
    commit(&mut p, c.clone());
    assert!(p.commit_geometry(rev, c).is_err());
    let after = p.geometry_v2_view().unwrap().clone();
    p.undo().unwrap();
    p.redo().unwrap();
    assert_eq!(p.geometry_v2_view().unwrap().network, after.network);
    let mut tampered: serde_json::Value = serde_json::from_str(&p.to_json().unwrap()).unwrap();
    tampered["entities"][axis.to_string()]["shape"]["vertices"][0]["x"] = 0.7.into();
    assert!(Project::from_json(&tampered.to_string()).is_err());
}
#[test]
fn real_hole_propagates_to_detail_and_plan_quantity() {
    let mut p = project();
    let id = commit(&mut p, region(hole_region()));
    assert!((p.geometry_v2_view().unwrap().region(id).unwrap().area_m2 - 84.).abs() < 1e-8);
    let paving = p
        .execute(Command::CreateDetailedPaving(PavingDraft {
            source_surface: id,
            kind: PavingKind::UnitPaving,
            material: "Плита".into(),
            format_mm: [200., 100.],
            pattern: "Прямая".into(),
            thickness_mm: 60.,
            layers: vec![AssemblyLayer {
                material: "Основание".into(),
                thickness_mm: 100.,
            }],
            specification: "Концептуально".into(),
        }))
        .unwrap()
        .id;
    let detail = p.geometry_v2_view().unwrap().region(paving).unwrap();
    assert_eq!(detail.region, hole_region());
    assert_eq!(detail.role, RegionRole::Paving);
    assert!((p.paving_quantities(paving).unwrap().area_m2 - 84.).abs() < 1e-8);
    let cover = p
        .execute(Command::CreateGroundCover(planting::GroundCoverDraft {
            source_surface: id,
            kind: planting::GroundCoverKind::Meadow,
            density: 0.6,
            height_m: 0.2,
            seed: 42,
            spacing_m: 0.5,
        }))
        .unwrap()
        .id;
    assert_eq!(
        p.geometry_v2_view().unwrap().region(cover).unwrap().region,
        hole_region()
    );
    let saved = p.geometry_v2_view().unwrap().clone();
    same_roundtrip(&p);
    p.undo().unwrap();
    assert!(p.record(cover).is_none());
    assert!(p.geometry_v2_view().unwrap().region(cover).is_none());
    p.redo().unwrap();
    assert_eq!(p.geometry_v2_view().unwrap().regions, saved.regions);
}
#[test]
fn explicit_site_and_exclusion_are_authoritative_not_named_inference() {
    let mut p = project();
    let site = commit(
        &mut p,
        region(Region2 {
            outer: vec![pt(0., 0.), pt(10., 0.), pt(10., 10.), pt(0., 10.)],
            holes: vec![],
        }),
    );
    let exc = commit(
        &mut p,
        region(Region2 {
            outer: vec![pt(4., 4.), pt(6., 4.), pt(6., 6.), pt(4., 6.)],
            holes: vec![],
        }),
    );
    let path_id = commit(&mut p, path(&[(-2., 5.), (12., 5.)], 2., "cross"));
    assert!((p.network_snapshot().unwrap().area_m2 - 28.).abs() < 1e-4);
    commit(
        &mut p,
        GeometryCommand::SetRegionClip {
            site_region: Some(site),
            exclusions: vec![exc],
        },
    );
    assert!((p.network_snapshot().unwrap().area_m2 - 16.).abs() < 1e-4);
    assert_eq!(
        p.geometry_v2_view()
            .unwrap()
            .path(path_id)
            .unwrap()
            .curve
            .start,
        pt(-2., 5.)
    );
    same_roundtrip(&p);
}
#[test]
fn segment_and_allocator_survive_split_undo_redo_and_branch() {
    let mut p = project();
    let id = commit(&mut p, path(&[(0., 0.), (10., 0.)], 2., "A"));
    let s = p.geometry_v2_view().unwrap().path(id).unwrap().segment_ids[0];
    let old_net = p.network_snapshot().unwrap().clone();
    let start_id = old_net
        .nodes
        .iter()
        .find(|n| n.xy == pt(0., 0.))
        .unwrap()
        .id;
    let end_id = old_net
        .nodes
        .iter()
        .find(|n| n.xy == pt(10., 0.))
        .unwrap()
        .id;
    let old_edge = old_net.edges[0].id;
    let curve = CurvePath::from_polyline(&[pt(0., 0.), pt(5., 0.), pt(10., 0.)], false).unwrap();
    commit(
        &mut p,
        GeometryCommand::ReplaceCurve {
            object_id: id,
            curve: curve.clone(),
            segments: vec![
                SegmentAssignment {
                    existing: Some(s),
                    parent: Some(s),
                },
                SegmentAssignment {
                    existing: None,
                    parent: Some(s),
                },
            ],
        },
    );
    let g = p.geometry_v2_view().unwrap().clone();
    let second = g.path(id).unwrap().segment_ids[1];
    assert_eq!(
        g.network
            .nodes
            .iter()
            .find(|n| n.xy == pt(0., 0.))
            .unwrap()
            .id,
        start_id
    );
    assert_eq!(
        g.network
            .nodes
            .iter()
            .find(|n| n.xy == pt(10., 0.))
            .unwrap()
            .id,
        end_id
    );
    let mid = g
        .network
        .nodes
        .iter()
        .find(|n| n.xy == pt(5., 0.))
        .unwrap()
        .id;
    assert_ne!(mid, start_id);
    assert_ne!(mid, end_id);
    let lineage = g
        .network
        .edge_lineage
        .iter()
        .find(|l| l.previous == old_edge)
        .unwrap();
    assert_eq!(
        lineage.descendants,
        g.network.edges.iter().map(|e| e.id).collect::<Vec<_>>()
    );
    let mut invalid: serde_json::Value = serde_json::from_str(&p.to_json().unwrap()).unwrap();
    invalid["geometry_v2"]["network"]["edge_lineage"][0]["descendants"][0] = 0.into();
    assert!(Project::from_json(&invalid.to_string()).is_err());
    invalid["geometry_v2"]["network"]["edge_lineage"][0]["descendants"][0] =
        (g.counters.next_edge + 5).into();
    assert!(Project::from_json(&invalid.to_string()).is_err());

    assert_eq!(g.path(id).unwrap().segment_ids[0], s);
    assert!(
        g.segment_lineage
            .iter()
            .any(|r| r.previous == s && r.descendants.contains(&second))
    );
    p.undo().unwrap();
    assert_eq!(
        p.geometry_v2_view().unwrap().path(id).unwrap().segment_ids,
        vec![s]
    );
    p.redo().unwrap();
    assert_eq!(
        p.geometry_v2_view().unwrap().path(id).unwrap().segment_ids,
        vec![s, second]
    );
    p.undo().unwrap();
    let x = commit(&mut p, path(&[(0., 4.), (10., 4.)], 2., "B"));
    assert!(p.geometry_v2_view().unwrap().path(x).unwrap().segment_ids[0] > second);
    same_roundtrip(&p);
}
#[test]
fn native_v2_survey_site_is_atomic_actual_dwg_and_source_preserved() {
    use crate::survey::{DwgSetup, LayerRole};
    let crs = Crs::Local {
        name: "Survey metres".into(),
    };
    let mut p = Project::new_v2(crs.clone(), Point2::default()).unwrap();
    let raw = crate::dwg::surveyed_dwg().unwrap();
    let mut layer =
        SourceLayer::from_dwg("survey.dwg".into(), SourceKind::Boundary, crs, &raw, None).unwrap();
    let mut setup = DwgSetup::for_dwg(layer.native_dwg.as_ref().unwrap());
    for (name, role) in [
        ("Граница", LayerRole::Boundary),
        ("Отметки", LayerRole::SurveyPoints),
        ("Бровка", LayerRole::Breaklines),
    ] {
        setup.rules.get_mut(name).unwrap().role = role;
    }
    layer.dwg_setup = Some(setup);
    let source = p
        .execute(Command::Append(Artifact::SourceLayer { layer }))
        .unwrap()
        .id;
    let token = p.history_token();
    let result = p.create_survey_site(source).unwrap();
    let site = p.site().unwrap();
    let boundary = site.boundary;
    assert_eq!(result.id, boundary);
    let region = p.geometry_v2_view().unwrap().region(boundary).unwrap();
    assert_eq!(region.role, RegionRole::SiteBoundary);
    assert!((region.area_m2 - 900.).abs() < 1e-6);
    assert_eq!(p.geometry_v2_view().unwrap().site_region, Some(boundary));
    assert!(
        matches!(p.record(source),Some(Artifact::SourceLayer{layer})if layer.original_bytes().unwrap()==raw)
    );
    same_roundtrip(&p);
    p.undo().unwrap();
    assert_eq!(p.history_token(), token);
    assert!(p.site().is_none());
    assert!(p.geometry_v2_view().unwrap().regions.is_empty());
    assert_eq!(p.frame().origin, Point2::default());
    p.redo().unwrap();
    assert_eq!(p.site().unwrap().boundary, boundary);
    same_roundtrip(&p);
}

#[test]
fn new_earlier_crossing_does_not_steal_surviving_intersection_ids() {
    fn cubic(r: f64) -> CurvePath {
        let r2 = 0.45;
        let r3 = 0.8;
        let k = 25.;
        let a = k;
        let b = -k * (r + r2 + r3);
        let c = k * (r * r2 + r * r3 + r2 * r3);
        let d = -k * r * r2 * r3;
        CurvePath {
            start: pt(0., d),
            segments: vec![CurveSegment::Cubic {
                c1: pt(20. / 3., d + c / 3.),
                c2: pt(40. / 3., d + 2. * c / 3. + b / 3.),
                end: pt(20., a + b + c + d),
            }],
            closed: false,
        }
    }
    let mut p = project();
    let _line = commit(&mut p, path(&[(0., 0.), (20., 0.)], 0.5, "Line"));
    let id = commit(
        &mut p,
        GeometryCommand::CreateCurvePath(PathDraft {
            label: "Cubic".into(),
            curve: cubic(-0.2),
            width: WidthProfile::constant(0.5),
            material: MaterialRef::LegacyUnknown,
            priority: 0,
        }),
    );
    let before = p.network_snapshot().unwrap().clone();
    let crosses = before
        .nodes
        .iter()
        .filter(|n| {
            n.relations
                .iter()
                .any(|r| matches!(r, NodeRelation::Intersection { .. }))
        })
        .collect::<Vec<_>>();
    assert_eq!(crosses.len(), 2);
    let seg = p.geometry_v2_view().unwrap().path(id).unwrap().segment_ids[0];
    commit(
        &mut p,
        GeometryCommand::ReplaceCurve {
            object_id: id,
            curve: cubic(0.2),
            segments: vec![SegmentAssignment {
                existing: Some(seg),
                parent: None,
            }],
        },
    );
    let after = p.network_snapshot().unwrap();
    let new = after
        .nodes
        .iter()
        .filter(|n| {
            n.relations
                .iter()
                .any(|r| matches!(r, NodeRelation::Intersection { .. }))
        })
        .collect::<Vec<_>>();
    assert_eq!(new.len(), 3);
    let first = new.iter().min_by(|a, b| a.xy.x.total_cmp(&b.xy.x)).unwrap();
    assert!(!crosses.iter().any(|old| old.id == first.id));
    for old in crosses {
        if let Some(current) = new.iter().find(|n| n.id == old.id) {
            assert!(current.xy.distance(old.xy) < 0.001)
        } else {
            assert!(after.node_lineage.iter().any(|r| r.previous == old.id));
        }
    }
    same_roundtrip(&p);
}

#[test]
fn snapped_incoming_path_connects_to_non_sample_arc_chord() {
    let mut p = project();
    let start = pt(10., 0.);
    let curve = CurvePath {
        start,
        segments: vec![
            CurveSegment::arc_through(
                start,
                pt(10.0_f64 / 2.0_f64.sqrt(), 10.0_f64 / 2.0_f64.sqrt()),
                pt(0., 10.),
            )
            .unwrap(),
        ],
        closed: false,
    };
    let flat = kernel::flatten(&curve, &GeometryV2::policy()).unwrap();
    let edge = flat.edges().nth(flat.points.len() / 3).unwrap();
    let snap = pt(
        edge.a.x + (edge.b.x - edge.a.x) * 0.37,
        edge.a.y + (edge.b.y - edge.a.y) * 0.37,
    );
    commit(
        &mut p,
        GeometryCommand::CreateCurvePath(PathDraft {
            label: "Arc".into(),
            curve,
            width: WidthProfile::constant(0.5),
            material: MaterialRef::LegacyUnknown,
            priority: 0,
        }),
    );
    commit(
        &mut p,
        path(&[(snap.x * 1.6, snap.y * 1.6), (snap.x, snap.y)], 0.5, "In"),
    );
    let n = p
        .network_snapshot()
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.xy.distance(snap) < 1e-7)
        .unwrap();
    assert_eq!(n.incident.len(), 3);
    same_roundtrip(&p);
}

#[test]
fn unequal_width_y_material_partition() {
    let mut p = project();
    let y = 8.660254037844386;
    commit(&mut p, path(&[(0., 0.), (10., 0.)], 2., "A"));
    commit(&mut p, path(&[(0., 0.), (-5., y)], 3., "B"));
    commit(&mut p, path(&[(0., 0.), (-5., -y)], 4., "C"));
    let n = p.network_snapshot().unwrap();
    assert!((n.area_m2 - 86.680236).abs() < 1e-4);
    assert!(n.faces.iter().all(|face| face.source_objects.len() <= 2));
    assert!((n.faces.iter().map(|face| face.area_m2).sum::<f64>() - n.area_m2).abs() < 1e-4);
    assert_eq!(
        n.nodes
            .iter()
            .find(|n| n.xy.distance(pt(0., 0.)) < 1e-8)
            .unwrap()
            .incident
            .len(),
        3
    );
    same_roundtrip(&p);
}

#[test]
fn delete_independent_author_is_one_transaction_with_lineage_and_no_cascade() {
    let mut p = project();
    let a = commit(&mut p, path(&[(-5., 0.), (5., 0.)], 2., "delete"));
    let b = commit(&mut p, path(&[(0., -5.), (0., 5.)], 2., "keep"));
    let r = commit(&mut p, region(hole_region()));
    let before = p.geometry_v2_view().unwrap().clone();
    let old_records = p.file.records.clone();
    let old_entities = p.file.entities.clone();
    let axis = before.paths[&a].axis_id;
    let segment = before.paths[&a].segment_ids[0];
    let old_json = p.to_json().unwrap();
    let rev = p.revision();
    assert!(
        p.commit_geometry(rev, GeometryCommand::DeleteAuthor { object_id: axis })
            .is_err()
    );
    let preview = p
        .preview_geometry(rev, GeometryCommand::DeleteAuthor { object_id: a })
        .unwrap();
    assert!(preview.candidate.path(a).is_none());
    assert_eq!(p.to_json().unwrap(), old_json);
    commit(&mut p, GeometryCommand::DeleteAuthor { object_id: a });
    assert!(p.record(a).is_none() && p.get(axis).is_none());
    let after = p.geometry_v2_view().unwrap().clone();
    assert!(
        after
            .segment_lineage
            .iter()
            .any(|e| e.previous == segment && e.descendants.is_empty())
    );
    assert_eq!(after.paths[&b], before.paths[&b]);
    assert_eq!(after.regions[&r], before.regions[&r]);
    assert!((after.network.area_m2 - 20.).abs() < 1e-4);
    assert_eq!(
        p.file.next_id,
        old_entities
            .keys()
            .chain(old_records.iter().map(|(id, _)| id))
            .copied()
            .max()
            .unwrap()
            + 1
    );
    same_roundtrip(&p);
    p.undo().unwrap();
    assert_eq!(p.file.records, old_records);
    assert_eq!(p.file.entities, old_entities);
    assert_eq!(p.geometry_v2_view().unwrap().network, before.network);
    assert_eq!(p.geometry_v2_view().unwrap().paths, before.paths);
    p.redo().unwrap();
    assert_eq!(p.geometry_v2_view().unwrap(), &after);
    commit(&mut p, GeometryCommand::DeleteAuthor { object_id: r });
    assert!(p.record(r).is_none());
    same_roundtrip(&p);
    p.undo().unwrap();
    assert_eq!(
        p.geometry_v2_view().unwrap().regions[&r],
        before.regions[&r]
    );
}
#[test]
fn delete_author_refuses_graph_clip_and_linked_detail_atomically() {
    use crate::design_graph::GraphNodeKind;
    let mut p = project();
    let a = commit(&mut p, path(&[(0., 0.), (10., 0.)], 2., "graph"));
    let r = commit(&mut p, region(hole_region()));
    let mut graph = p.design_graph().clone();
    graph
        .add_node(GraphNodeKind::Axis { path: Some(a) }, [0., 0.])
        .unwrap();
    p.set_design_graph(graph).unwrap();
    commit(
        &mut p,
        GeometryCommand::SetRegionClip {
            site_region: Some(r),
            exclusions: vec![],
        },
    );
    let saved = p.to_json().unwrap();
    let rev = p.revision();
    for id in [a, r] {
        assert!(
            p.commit_geometry(rev, GeometryCommand::DeleteAuthor { object_id: id })
                .is_err()
        );
    }
    assert_eq!(p.revision(), rev);
    assert_eq!(p.to_json().unwrap(), saved);
    commit(
        &mut p,
        GeometryCommand::SetRegionClip {
            site_region: None,
            exclusions: vec![],
        },
    );
    let cover = p
        .execute(Command::CreateGroundCover(planting::GroundCoverDraft {
            source_surface: r,
            kind: planting::GroundCoverKind::Meadow,
            density: 0.6,
            height_m: 0.2,
            seed: 42,
            spacing_m: 0.5,
        }))
        .unwrap()
        .id;
    let saved = p.to_json().unwrap();
    let rev = p.revision();
    assert!(
        p.commit_geometry(rev, GeometryCommand::DeleteAuthor { object_id: r })
            .is_err()
    );
    assert!(
        p.commit_geometry(rev, GeometryCommand::DeleteAuthor { object_id: cover })
            .is_err()
    );
    assert_eq!(p.to_json().unwrap(), saved);
    assert_eq!(p.revision(), rev);
}

#[test]
fn mixed_curve_with_derived_subgrid_edge_on_actual_p0_a() {
    // Deterministic near-native reproduction: original Line→Arc→Cubic on
    // the actual A fixture. Footprint has a valid numerical edge of about
    // 8.43e-8 m after first overlay. A true overlap with path #19 means
    // bbox/nonintersection shortcuts alone cannot correct this case.
    let source = Project::from_json(include_str!(
        "../../../../tests/p0/P0-01-flat-junctions.lndscp.json"
    ))
    .unwrap();
    let (mut p, _) = source.migrate_geometry_copy().unwrap();
    let original = p.geometry_v2_view().unwrap().clone();
    let curve = CurvePath {
        start: pt(4.64207, 34.436110000000006),
        segments: vec![
            CurveSegment::Line {
                end: pt(27.327531999999998, 34.436110000000006),
            },
            CurveSegment::Arc {
                center: pt(33.306336, 38.65307289032257),
                sweep_rad: 1.913019214923275,
                end: pt(39.28514, 34.436110000000006),
            },
            CurveSegment::Cubic {
                c1: pt(45.253946000000006, 37.305536000000004),
                c2: pt(56.001796000000006, 35.855826),
                end: pt(69.149166, 34.436110000000006),
            },
        ],
        closed: false,
    };
    let width = WidthProfile::constant(3.);
    let id = commit(
        &mut p,
        GeometryCommand::CreateCurvePath(PathDraft {
            label: "Line–Arc–Cubic".into(),
            curve: curve.clone(),
            width,
            material: MaterialRef::LegacyUnknown,
            priority: 0,
        }),
    );
    let after = p.geometry_v2_view().unwrap();
    assert_eq!(after.paths[&id].curve, curve);
    assert!(
        original
            .paths
            .iter()
            .all(|(id, author)| &after.paths[id] == author)
    );
    assert!((199.0..201.0).contains(&(after.network.area_m2 - original.network.area_m2)));
    assert!(
        after
            .network
            .faces
            .iter()
            .any(|f| f.source_objects.contains(&id) && f.source_objects.contains(&19))
    );
    same_roundtrip(&p);
    p.undo().unwrap();
    assert_eq!(p.geometry_v2_view().unwrap().paths, original.paths);
    assert_eq!(p.geometry_v2_view().unwrap().network, original.network);
}
