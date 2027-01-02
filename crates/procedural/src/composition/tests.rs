use super::*;
use geometry::v2::{self as g, CurveSegment, GeometryPolicy};
fn rect(x: f64, y: f64, w: f64, h: f64) -> Region2 {
    Region2 {
        outer: vec![
            Point2::new(x, y),
            Point2::new(x + w, y),
            Point2::new(x + w, y + h),
            Point2::new(x, y + h),
        ],
        holes: vec![],
    }
}
fn fixture(style: RecipeStyle) -> EvaluationInput {
    let mut boundary = rect(0., 0., 80., 56.);
    boundary.holes.push(rect(34., 25., 8., 8.).outer);
    EvaluationInput {
        composition: CompositionId(1),
        graph: CompositionGraph::preset(style),
        seed: 42,
        boundary_owner: SourceOwnerId(5),
        boundary,
        exclusions: vec![SourceRegion {
            owner: SourceOwnerId(10),
            region: MultiRegion2 {
                regions: vec![rect(53., 39., 5., 6.)],
            },
        }],
        guides: vec![SourceGuide {
            owner: SourceOwnerId(11),
            curve: CurvePath::from_polyline(
                &[
                    Point2::new(8., 15.),
                    Point2::new(39., 14.),
                    Point2::new(72., 40.),
                ],
                false,
            )
            .unwrap(),
        }],
        anchors: vec![
            Anchor {
                id: AnchorId(1),
                at: Point2::new(4., 6.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(2),
                at: Point2::new(75., 48.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(3),
                at: Point2::new(7., 49.),
                role: AnchorRole::Entrance,
            },
            Anchor {
                id: AnchorId(4),
                at: Point2::new(39., 17.),
                role: AnchorRole::Attractor,
            },
        ],
        terrain: None,
    }
}
fn eval(i: &EvaluationInput) -> EvaluationResult {
    evaluate(i, &CancelToken::default(), EvaluationLimits::default()).unwrap()
}
#[test]
fn graph_ports_and_cancellation() {
    let i = fixture(RecipeStyle::Bioflow);
    assert_eq!(i.graph.validate().unwrap().len(), 8);
    let mut g = i.graph.clone();
    g.edges[0].from = GraphNodeId(2);
    assert!(g.validate().is_err());
    let mut g = i.graph.clone();
    g.edges.push(g.edges[0].clone());
    assert!(g.validate().is_err());
    let cancel = CancelToken::default();
    cancel.cancel();
    assert_eq!(
        evaluate(&i, &cancel, EvaluationLimits::default()).unwrap_err(),
        CompositionError::Cancelled
    );
    assert_eq!(
        evaluate(
            &i,
            &CancelToken::default(),
            EvaluationLimits {
                max_grid_cells: 3,
                ..Default::default()
            }
        )
        .unwrap_err(),
        CompositionError::Budget
    );
}
#[test]
fn connected_material_deterministic_and_distinct() {
    let mut footprints = Vec::new();
    for style in [
        RecipeStyle::Bioflow,
        RecipeStyle::GreenRooms,
        RecipeStyle::Radial,
    ] {
        let i = fixture(style);
        let result = eval(&i);
        assert_eq!(result, eval(&i));
        assert_eq!(result.metrics.reachable_entrances, 3);
        assert!(result.metrics.path_length_m > 50. && result.metrics.zone_area_m2 > 1000.);
        let boundary = MultiRegion2 {
            regions: vec![i.boundary.clone()],
        };
        let allowed = g::difference(&boundary, &i.exclusions[0].region).unwrap();
        let mut paths = vec![];
        let mut zones = vec![];
        let mut endpoints = Vec::new();
        for out in &result.outputs {
            match &out.geometry {
                OutputGeometry::Path {
                    curve,
                    width,
                    footprint,
                } => {
                    assert_eq!(
                        *footprint,
                        g::path_footprint(curve, width, &GeometryPolicy::default())
                            .unwrap()
                            .regions
                    );
                    assert!(g::difference(footprint, &allowed).unwrap().area_m2() < 0.0001);
                    let mut start = curve.start;
                    for segment in &curve.segments {
                        let end = segment.end();
                        endpoints.push((start, end));
                        start = end;
                    }
                    paths.push(footprint.clone());
                    if style == RecipeStyle::Bioflow {
                        assert!(
                            curve.segments.iter().any(|s| matches!(
                                s,
                                CurveSegment::Cubic { .. } | CurveSegment::Arc { .. }
                            )) || curve.segments.len() == 1
                        );
                    }
                }
                OutputGeometry::Zone { region, .. } => {
                    region.validate().unwrap();
                    zones.push(MultiRegion2 {
                        regions: vec![region.clone()],
                    });
                }
            }
        }
        let paths = g::union(&paths).unwrap();
        let zones = g::union(&zones).unwrap();
        assert!(g::intersection(&paths, &zones).unwrap().area_m2() < 0.0001);
        assert!(g::difference(&zones, &allowed).unwrap().area_m2() < 0.0001);
        let start = i.anchors[0].at;
        let mut seen = vec![start];
        loop {
            let n = seen.len();
            for &(a, b) in &endpoints {
                if seen.contains(&a) && !seen.contains(&b) {
                    seen.push(b);
                }
                if seen.contains(&b) && !seen.contains(&a) {
                    seen.push(a);
                }
            }
            if seen.len() == n {
                break;
            }
        }
        for a in &i.anchors[..3] {
            assert!(seen.contains(&a.at), "anchor {:?}", a.at);
        }
        footprints.push(paths);
    }
    for i in 0..footprints.len() {
        for j in 0..i {
            let diff = g::difference(&footprints[i], &footprints[j])
                .unwrap()
                .area_m2()
                + g::difference(&footprints[j], &footprints[i])
                    .unwrap()
                    .area_m2();
            assert!(diff > 10., "recipes did not change actual paths");
        }
    }
}
#[test]
fn impossible_constraints_refuse() {
    let mut i = fixture(RecipeStyle::Bioflow);
    i.exclusions.push(SourceRegion {
        owner: SourceOwnerId(20),
        region: MultiRegion2 {
            regions: vec![rect(20., -2., 2., 60.)],
        },
    });
    assert!(matches!(
        evaluate(&i, &CancelToken::default(), EvaluationLimits::default()),
        Err(CompositionError::Infeasible(_))
    ));
    let mut i = fixture(RecipeStyle::Bioflow);
    i.anchors[0].at = Point2::new(0.2, 8.);
    assert!(matches!(
        evaluate(&i, &CancelToken::default(), EvaluationLimits::default()),
        Err(CompositionError::Infeasible(_))
    ));
    let mut i = fixture(RecipeStyle::Bioflow);
    let Operator::Network { max_grade, .. } = &mut i.graph.nodes[4].operator else {
        panic!()
    };
    *max_grade = Some(8.);
    assert!(matches!(
        evaluate(&i, &CancelToken::default(), EvaluationLimits::default()),
        Err(CompositionError::InvalidInput(_))
    ));
}

#[test]
fn seed_and_survey_origin_keep_a_connected_native_solution() {
    let i = fixture(RecipeStyle::Bioflow);
    let a = eval(&i);
    let mut j = i.clone();
    j.seed = 43;
    let b = evaluate(&j, &CancelToken::default(), EvaluationLimits::default())
        .unwrap_or_else(|e| panic!("seed43: {e}"));
    let union_paths = |r: &EvaluationResult| {
        g::union(
            &r.outputs
                .iter()
                .filter_map(|o| match &o.geometry {
                    OutputGeometry::Path { footprint, .. } => Some(footprint.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>(),
        )
        .unwrap()
    };
    let u = union_paths(&a);
    let v = union_paths(&b);
    let sym = g::difference(&u, &v).unwrap().area_m2() + g::difference(&v, &u).unwrap().area_m2();
    assert!(sym > 5., "seed did not meaningfully change geometry");
    let shift = |p: &mut Point2| *p = p.offset(700_000., 5_321_000.);
    let translate = |r: &mut Region2| {
        r.outer.iter_mut().for_each(shift);
        r.holes
            .iter_mut()
            .flat_map(|h| h.iter_mut())
            .for_each(shift);
    };
    let mut far = i.clone();
    translate(&mut far.boundary);
    for e in &mut far.exclusions {
        for r in &mut e.region.regions {
            translate(r);
        }
    }
    for a in &mut far.anchors {
        shift(&mut a.at);
    }
    for guide in &mut far.guides {
        shift(&mut guide.curve.start);
        for s in &mut guide.curve.segments {
            match s {
                CurveSegment::Line { end } => shift(end),
                CurveSegment::Arc { center, end, .. } => {
                    shift(center);
                    shift(end);
                }
                CurveSegment::Cubic { c1, c2, end } => {
                    shift(c1);
                    shift(c2);
                    shift(end);
                }
            }
        }
    }
    let f = evaluate(&far, &CancelToken::default(), EvaluationLimits::default())
        .unwrap_or_else(|e| panic!("far: {e}"));
    assert_eq!(f.metrics.reachable_entrances, a.metrics.reachable_entrances);
    assert!((f.metrics.path_area_m2 - a.metrics.path_area_m2).abs() < 0.1);
    assert!((f.metrics.zone_area_m2 - a.metrics.zone_area_m2).abs() < 0.1);
}
#[test]
fn actual_tin_grade_is_not_flat_or_surface_slope_proxy() {
    use terrain::Sample;
    let mut i = fixture(RecipeStyle::Bioflow);
    i.terrain = Some(TerrainSource {
        samples: [(-5., -5.), (85., -5.), (85., 61.), (-5., 61.)]
            .iter()
            .map(|&(x, y)| Sample {
                at: Point2::new(x, y),
                elevation: 100. + x * 0.05,
            })
            .collect(),
        breaklines: vec![],
    });
    let Operator::Network { max_grade, .. } = &mut i.graph.nodes[4].operator else {
        panic!()
    };
    *max_grade = Some(6.);
    let r = eval(&i);
    assert!(r.metrics.grade_max.is_some_and(|v| v > 4.8 && v <= 5.0001));
    // Missing TIN coverage at the only distant entrance is a genuine
    // infeasibility, not a flat fallback.
    i.terrain.as_mut().unwrap().samples.retain(|s| s.at.x < 10.);
    i.terrain.as_mut().unwrap().samples.push(Sample {
        at: Point2::new(15., 30.),
        elevation: 100.75,
    });
    assert!(evaluate(&i, &CancelToken::default(), EvaluationLimits::default()).is_err());
}

/// Exact public Project::composition_evaluation_input from the P0 A/B
/// prepared fixtures, including all immutable old path footprints and
/// author-declared plant masks. These are synthetic acceptance projects,
/// not simplified versions of the obstacle geometry. The raw exports
/// were archived by independent E (A SHA5ec8ff00…, B d7506b70…).
#[test]
fn actual_p0_protected_corridors_remain_connected() {
    for (name, raw) in [
        ("A", include_str!("fixtures/p0-A-resolved.json")),
        ("B", include_str!("fixtures/p0-B-resolved.json")),
    ] {
        let input: EvaluationInput = serde_json::from_str(raw).unwrap();
        let result = evaluate(&input, &CancelToken::default(), EvaluationLimits::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            result.metrics.reachable_entrances, result.metrics.required_entrances,
            "{name}"
        );
        assert_eq!(
            result.metrics.reachable_entrances,
            input
                .anchors
                .iter()
                .filter(|a| a.role == AnchorRole::Entrance)
                .count()
        );
        assert!(
            result.metrics.path_length_m > 40. && result.metrics.zone_area_m2 > 100.,
            "{name}"
        );
        eprintln!(
            "{name} path {:.2}m zones {:.2}m² unallocated {:.2}m²",
            result.metrics.path_length_m,
            result.metrics.zone_area_m2,
            result.metrics.unallocated_m2
        );
    }
}

/// Numeric proxies for the visual review, not a replacement for actual
/// native screenshots: organic islands vary their scale, remain in real
/// path residual, and active-use zones have physical path adjacency.
#[test]
fn tapered_organic_islands_have_hierarchy_and_honest_adjacency() {
    let i = fixture(RecipeStyle::Bioflow);
    let r = eval(&i);
    let paths = g::union(
        &r.outputs
            .iter()
            .filter_map(|o| match &o.geometry {
                OutputGeometry::Path { footprint, .. } => Some(footprint.clone()),
                _ => None,
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let zones = r
        .outputs
        .iter()
        .filter_map(|o| match &o.geometry {
            OutputGeometry::Zone { region, function } => Some((region, *function)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(zones.len() >= 5);
    assert!(zones.iter().any(|(z, _)| z.outer.len() >= 10));
    let (minimum, maximum) = zones
        .iter()
        .map(|(z, _)| z.area_m2())
        .fold((f64::INFINITY, 0.0f64), |(a, b), x| (a.min(x), b.max(x)));
    assert!(maximum > minimum * 2.);
    assert!(r.metrics.unallocated_m2 > 30.);
    for (z, f) in zones {
        if f != ZoneFunction::Planting {
            let a = z
                .outer
                .iter()
                .filter_map(|&p| paths.nearest(p).map(|q| p.distance(q)))
                .fold(f64::INFINITY, f64::min);
            let b = paths
                .regions
                .iter()
                .flat_map(|r| std::iter::once(&r.outer).chain(&r.holes))
                .flatten()
                .filter_map(|&p| z.nearest(p).map(|q| p.distance(q)))
                .fold(f64::INFINITY, f64::min);
            let distance = a.min(b);
            assert!(distance <= 1.200001, "active zone isolated by {distance}");
        }
    }
    let attractor = i
        .anchors
        .iter()
        .find(|a| a.role == AnchorRole::Attractor)
        .unwrap();
    let distance = if paths.contains(attractor.at) {
        0.
    } else {
        paths.nearest(attractor.at).unwrap().distance(attractor.at)
    };
    assert!((r.metrics.max_attractor_distance_m.unwrap() - distance).abs() < 1e-6);
}

/// Exact independently resolved B43 Green Rooms input includes the two
/// larger explicit shrub masks added by E. The prior valid solution had
/// 91 author segments / 12,768 footprint vertices / 11,487 zone vertices
/// and took 46s pure optimized. Avoid regression to raster micro-zigzags;
/// this test bounds the actual reference complexity, NOT a universal
/// geometry cap or a wall-time assertion on a shared runner.
#[test]
fn actual_b43_does_not_reintroduce_pathological_micro_geometry() {
    let input: EvaluationInput =
        serde_json::from_str(include_str!("fixtures/p0-B43-protected.json")).unwrap();
    let output = eval(&input);
    assert_eq!(output.metrics.reachable_entrances, 4);
    let mut segments = 0usize;
    let mut path_vertices = 0usize;
    let mut zone_vertices = 0usize;
    for o in &output.outputs {
        match &o.geometry {
            OutputGeometry::Path {
                curve, footprint, ..
            } => {
                segments += curve.segments.len();
                path_vertices += footprint
                    .regions
                    .iter()
                    .map(|r| r.outer.len() + r.holes.iter().map(Vec::len).sum::<usize>())
                    .sum::<usize>();
            }
            OutputGeometry::Zone { region, .. } => {
                zone_vertices +=
                    region.outer.len() + region.holes.iter().map(Vec::len).sum::<usize>()
            }
        }
    }
    assert!(
        segments < 75 && path_vertices < 8000 && zone_vertices < 4000,
        "actual B43 complexity: {segments}/{path_vertices}/{zone_vertices}"
    );
}

/// Exact B45 Bioflow, independently accepted by pure P2 before project
/// staging but rejected by the legacy outer-ring compatibility check
/// because one narrow hairpin gap was 0.25mm. New islands must satisfy
/// both real author validation and the compatibility projection.
#[test]
fn actual_b45_regions_are_legacy_authorable() {
    let i: EvaluationInput =
        serde_json::from_str(include_str!("fixtures/p0-B45-protected.json")).unwrap();
    let r = eval(&i);
    assert_eq!(r.metrics.reachable_entrances, 4);
    for o in r.outputs {
        if let OutputGeometry::Zone { region, .. } = o.geometry {
            assert!(
                (geometry::Shape::Polygon {
                    vertices: region.outer.clone()
                })
                .validate()
                .is_ok(),
                "key {:?}",
                o.key.branch
            );
            region.validate().unwrap();
        }
    }
}

/// B48's legitimate positive derived sub-mm chords were not a P2
/// precision defect. The actual fitted terminal cubic did, however,
/// initially point backwards along its own chord. The guided solver
/// must prefer a legal non-overshooting spline or the actual fillet.
#[test]
fn actual_b48_removes_backwards_terminal_spline() {
    let i: EvaluationInput =
        serde_json::from_str(include_str!("fixtures/p0-B48-protected.json")).unwrap();
    let r = eval(&i);
    assert_eq!(r.metrics.reachable_entrances, 4);
    for o in r.outputs {
        if let OutputGeometry::Path { curve, .. } = o.geometry {
            let mut a = curve.start;
            for s in curve.segments {
                let end = s.end();
                if let CurveSegment::Cubic { c1, c2, .. } = s {
                    let dx = end.x - a.x;
                    let dy = end.y - a.y;
                    assert!(
                        (c1.x - a.x) * dx + (c1.y - a.y) * dy >= -1e-8,
                        "backwards cubic start {:?}",
                        o.key.branch
                    );
                    assert!(
                        (end.x - c2.x) * dx + (end.y - c2.y) * dy >= -1e-8,
                        "backwards cubic end {:?}",
                        o.key.branch
                    );
                }
                a = end;
            }
        }
    }
}

/// Exact B53 Radial previously failed the overly broad swept-rectangle
/// grid-area bound when subtracting the canonical union from a sector.
/// The core's conservative hull proof retains the same 1e-4m² cap.
#[test]
fn actual_b53_radial_survives_proven_grid_contact() {
    let i: EvaluationInput =
        serde_json::from_str(include_str!("fixtures/p0-B53-protected.json")).unwrap();
    let r = eval(&i);
    assert_eq!(r.metrics.reachable_entrances, 4);
    assert!(r.metrics.zone_area_m2 > 100. && r.metrics.path_area_m2 > 50.);
    for o in r.outputs {
        if let OutputGeometry::Zone { region, .. } = o.geometry {
            region.validate().unwrap();
            (geometry::Shape::Polygon {
                vertices: region.outer.clone(),
            })
            .validate()
            .unwrap();
        }
    }
}
