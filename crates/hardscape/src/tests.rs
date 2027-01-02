use super::*;
use terrain::{Sample, TerrainSource};
fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> Region2 {
    Region2 {
        outer: vec![p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h)],
        holes: vec![],
    }
}
fn mr(r: Region2) -> MultiRegion2 {
    MultiRegion2 { regions: vec![r] }
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7_f64.max(b.abs() * 1e-8), "{a} != {b}")
}
fn layout(domain: MultiRegion2, recipe: LayoutRecipe) -> LayoutInput {
    LayoutInput {
        domain,
        recipe,
        top_thickness_mm: 60.,
        layer_thicknesses_mm: vec![30., 150.],
        spare_percent: Some(10.),
        preview: None,
    }
}
#[test]
fn exact_grid_and_preview_independent() {
    let r = LayoutRecipe {
        format_mm: Some([200., 200.]),
        joint_mm: Some(0.),
        ..Default::default()
    };
    let mut i = layout(mr(rect(0., 0., 1., 1.)), r);
    let q = evaluate_layout(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(q.metrics.full_units, Some(25));
    assert_eq!(q.metrics.cut_units, Some(0));
    near(q.metrics.tile_area_m2.unwrap(), 1.);
    assert_eq!(q.metrics.gross_layer_volumes_m3, vec![0.06, 0.03, 0.15]);
    assert_eq!(q.metrics.spare_units, Some(3));
    assert!(!q.preview_truncated);
    i.preview = Some(Bounds2 {
        min: p(0., 0.),
        max: p(0.1, 0.1),
    });
    let v = evaluate_layout(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert!(v.preview_truncated);
    assert_eq!(q.metrics, v.metrics);
    assert!(v.tiles.len() < q.tiles.len());
}
#[test]
fn actual_herringbone_rotated_holed_far_origin() {
    let mut d = rect(6_000_000., 5_000_000., 4., 3.);
    d.holes.push(rect(6_000_001., 5_000_001., 1., 1.).outer);
    let r = LayoutRecipe {
        pattern: Some(LayPattern::Herringbone),
        format_mm: Some([203., 100.]),
        joint_mm: Some(3.),
        rotation_deg: 27.,
        origin: p(6_000_000.123, 5_000_000.217),
        edging: Some(EdgeSpec {
            width_mm: 100.,
            include_holes: true,
        }),
        ..Default::default()
    };
    let i = layout(mr(d), r);
    let a = evaluate_layout(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    near(a.metrics.domain_area_m2, 11.);
    near(
        a.metrics.tile_area_m2.unwrap() + a.metrics.joint_area_m2.unwrap() + a.metrics.edge_area_m2,
        11.,
    );
    assert!(a.metrics.cut_units.unwrap() > 0);
    assert!(a.metrics.full_units.unwrap() > 0);
    assert!(a.metrics.offcut_area_m2.unwrap() > 0.);
    assert!(!a.preview_truncated);
    assert_eq!(
        a,
        evaluate_layout(&i, WorkLimits::default(), &CancelToken::default()).unwrap()
    );
    let mut invalid = i.clone();
    invalid.recipe.format_mm = Some([200., 100.]);
    assert!(evaluate_layout(&invalid, WorkLimits::default(), &CancelToken::default()).is_err());
}
#[test]
fn cut_disconnected_pieces_and_loose() {
    let d = MultiRegion2 {
        regions: vec![rect(0., 0., 0.8, 0.8), rect(1.2, 0., 0.8, 0.8)],
    };
    let r = LayoutRecipe {
        format_mm: Some([2000., 1000.]),
        joint_mm: Some(0.),
        ..Default::default()
    };
    let a = evaluate_layout(
        &layout(d, r),
        WorkLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    assert_eq!(a.metrics.blank_units, Some(1));
    assert_eq!(a.metrics.cut_units, Some(1));
    assert_eq!(a.metrics.cut_pieces, Some(2));
    near(a.metrics.tile_area_m2.unwrap(), 1.28);
    let loose = LayoutRecipe {
        kind: LayoutKind::Loose,
        pattern: None,
        format_mm: None,
        joint_mm: None,
        edging: Some(EdgeSpec {
            width_mm: 100.,
            include_holes: false,
        }),
        ..Default::default()
    };
    let a = evaluate_layout(
        &layout(mr(rect(0., 0., 1., 1.)), loose),
        WorkLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    near(a.metrics.edge_area_m2, 0.36);
    near(a.metrics.core_area_m2, 0.64);
    assert_eq!(a.metrics.blank_units, None);
    assert!(a.tiles.is_empty());
}
fn grid(n: usize, f: impl Fn(f64, f64) -> f64) -> TerrainSource {
    TerrainSource {
        samples: (0..=n)
            .flat_map(|y| (0..=n).map(move |x| (x, y)))
            .map(|(x, y)| Sample {
                at: p(x as f64, y as f64),
                elevation: f(x as f64, y as f64),
            })
            .collect(),
        breaklines: vec![],
    }
}
#[test]
fn exact_signed_crossing_and_missing_terrain() {
    let i = EarthworkInput {
        existing: grid(1, |_, _| 0.),
        proposed: grid(1, |x, _| x - 0.5),
        domain: mr(rect(0., 0., 1., 1.)),
    };
    let e = evaluate_earthwork(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    near(e.cut_m3, 0.125);
    near(e.fill_m3, 0.125);
    near(e.net_m3, 0.);
    near(e.covered_m2, 1.);
    near(e.max_grade_percent, 100.);
    assert!(e.complete);
    let mut i = i;
    i.domain = mr(rect(0., 0., 2., 1.));
    let e = evaluate_earthwork(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    near(e.uncovered_m2, 1.);
    assert!(!e.complete);
}
#[test]
fn actual_grade_exterior_and_profile() {
    let source = grid(4, |x, y| x * 0.1 + y * 0.05);
    let i = GradeInput {
        source: source.clone(),
        domain: mr(rect(0., 0., 4., 4.)),
        operation: GradeOperation::Spot {
            at: p(2., 2.),
            elevation_m: 1.3,
        },
    };
    let g = grade(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(source, i.source);
    near(g.max_outside_delta_m, 0.);
    near(
        g.proposed
            .build()
            .unwrap()
            .sample(p(2., 2.))
            .unwrap()
            .elevation,
        1.3,
    );
    assert!(g.earthwork.fill_m3 > 0.);
    let s = profile_line(
        &source,
        &g.proposed,
        p(0., 2.),
        p(4., 2.),
        WorkLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    assert!(s.iter().any(|s|(s.distance_m-2.).abs()<1e-9&&(s.proposed_z.unwrap()-1.3).abs()<1e-9));
}
#[test]
fn platform_and_breakline_are_real() {
    let source = grid(4, |_, _| 0.);
    let i = GradeInput {
        source: source.clone(),
        domain: mr(rect(0., 0., 4., 4.)),
        operation: GradeOperation::Platform {
            region: rect(1.2, 1.2, 1.6, 1.6),
            elevation_at: Sample {
                at: p(2., 2.),
                elevation: 1.,
            },
            slope_x_percent: 2.,
            slope_y_percent: 0.,
            apron_m: 0.3,
        },
    };
    let g = grade(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    let t = g.proposed.build().unwrap();
    near(t.sample(p(2., 2.)).unwrap().elevation, 1.);
    near(t.sample(p(1.5, 2.)).unwrap().elevation, 0.99);
    near(t.sample(p(0.2, 0.2)).unwrap().elevation, 0.);
    near(g.max_outside_delta_m, 0.);
    let b = GradeInput {
        source,
        domain: i.domain,
        operation: GradeOperation::Breakline {
            points: vec![
                Sample {
                    at: p(1.2, 1.3),
                    elevation: 0.7,
                },
                Sample {
                    at: p(2.7, 2.2),
                    elevation: 0.7,
                },
            ],
        },
    };
    let g = grade(&b, WorkLimits::default(), &CancelToken::default()).unwrap();
    near(
        g.proposed
            .build()
            .unwrap()
            .sample(p(1.95, 1.75))
            .unwrap()
            .elevation,
        0.7,
    );
    near(g.max_outside_delta_m, 0.);
}
#[test]
fn actual_station_tangent_overlap_and_cancel() {
    let path = CurvePath::from_polyline(&[p(0., 0.), p(10., 0.)], false).unwrap();
    let i = StationArrayInput {
        path,
        spacing_m: 2.,
        start_m: 0.,
        end_offset_m: 0.,
        lateral_m: 1.,
        yaw_offset_deg: 0.,
        align_tangent: true,
        width_m: 1.,
        depth_m: 0.5,
        domain: Some(mr(rect(-1., -1., 12., 3.))),
        exclusions: vec![],
        terrain: None,
    };
    let s = station_array(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(s.len(), 6);
    assert_eq!(s[2].position, p(4., 1.));
    assert_eq!(s[2].yaw_deg, 0.);
    assert!(s.iter().all(|p| p.issues.is_empty()));
    let mut i = i;
    i.width_m = 3.;
    let s = station_array(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert!(
        s.iter()
            .all(|p| p.issues.contains(&ArrayIssue::OverlapCandidate))
    );
    let c = CancelToken::default();
    c.cancel();
    assert_eq!(
        station_array(&i, WorkLimits::default(), &c).unwrap_err(),
        HardscapeError::Cancelled
    );
}
#[test]
fn cubic_arclength_not_linear_parameter() {
    let path = CurvePath {
        start: p(0., 0.),
        segments: vec![geometry::v2::CurveSegment::Cubic {
            c1: p(0.1, 0.),
            c2: p(0.2, 0.),
            end: p(10., 0.),
        }],
        closed: false,
    };
    let i = StationArrayInput {
        path,
        spacing_m: 2.,
        start_m: 0.,
        end_offset_m: 0.,
        lateral_m: 0.,
        yaw_offset_deg: 0.,
        align_tangent: true,
        width_m: 0.5,
        depth_m: 0.5,
        domain: None,
        exclusions: vec![],
        terrain: None,
    };
    let s = station_array(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(s.len(), 6);
    for a in s {
        near(a.position.x, a.station_m);
        near(a.position.y, 0.);
    }
}
#[test]
fn large_layout_window_exact_coverage_and_counts() {
    let mut i = layout(
        mr(rect(0., 0., 20., 50.)),
        LayoutRecipe {
            format_mm: Some([200., 100.]),
            joint_mm: Some(0.),
            ..Default::default()
        },
    );
    i.preview = Some(Bounds2 {
        min: p(5.031, 6.077),
        max: p(6.219, 7.301),
    });
    let a = evaluate_layout(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(a.metrics.full_units, Some(50000));
    assert_eq!(a.metrics.cut_units, Some(0));
    near(a.metrics.tile_area_m2.unwrap(), 1000.);
    assert!(a.preview_truncated);
    assert!(a.tiles.iter().any(|t| !t.geometry_complete));
    let window = a.preview_coverage.as_ref().unwrap();
    near(window.area_m2(), (6.219 - 5.031) * (7.301 - 6.077));
    near(
        a.tiles
            .iter()
            .flat_map(|t| &t.unit_triangles)
            .map(|t| crate::math::area(*t))
            .sum(),
        window.area_m2(),
    );
    let b = evaluate_layout(
        &i,
        WorkLimits {
            max_preview_cells: 1,
            ..Default::default()
        },
        &CancelToken::default(),
    )
    .unwrap();
    assert!(b.preview_coverage.is_none());
    assert_eq!(a.metrics, b.metrics);
}
#[test]
fn actual_c_hole120_border_partition() {
    let region: Region2 = serde_json::from_str(include_str!("fixtures/c-hole120.json")).unwrap();
    let expected = region.area_m2();
    let i = layout(
        mr(region),
        LayoutRecipe {
            kind: LayoutKind::Loose,
            pattern: None,
            format_mm: None,
            joint_mm: None,
            edging: Some(EdgeSpec {
                width_mm: 120.,
                include_holes: true,
            }),
            ..Default::default()
        },
    );
    let q = evaluate_layout(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    near(q.metrics.core_area_m2 + q.metrics.edge_area_m2, expected);
    assert!(q.metrics.edge_area_m2 > 0.);
}
#[test]
fn actual_c_dense_array_reports_collision() {
    let path: CurvePath = serde_json::from_str(include_str!("fixtures/c-path6.json")).unwrap();
    let i = StationArrayInput {
        path,
        spacing_m: 0.2,
        start_m: 6.,
        end_offset_m: 6.,
        lateral_m: 0.,
        yaw_offset_deg: 0.,
        align_tangent: true,
        width_m: 2.,
        depth_m: 0.5,
        domain: None,
        exclusions: vec![],
        terrain: None,
    };
    let q = station_array(&i, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert!(q.len() > 100);
    assert!(
        q.iter()
            .any(|p| p.issues.contains(&ArrayIssue::OverlapCandidate))
    );
}
#[test]
fn convex_overlap_actual_rotated_rectangles() {
    let a = rect(6_000_000., 5_000_000., 2., 0.5);
    let b = rect(6_000_000.2, 5_000_000., 2., 0.5);
    near(convex_overlap_area(&a, &b).unwrap(), 0.9);
    let c = rect(6_000_002., 5_000_000., 2., 0.5);
    near(convex_overlap_area(&a, &c).unwrap(), 0.);
    let mut b = rect(0., 0., 2., 2.);
    b.outer.reverse();
    near(convex_overlap_area(&rect(0., 0., 1., 1.), &b).unwrap(), 1.);
    let mut bad = rect(0., 0., 2., 2.);
    bad.holes.push(rect(0.2, 0.2, 0.5, 0.5).outer);
    assert!(convex_overlap_area(&a, &bad).is_err());
}
#[test]
fn actual_five_support_samples_on_slope() {
    let path = CurvePath::from_polyline(&[p(1., 1.), p(3., 1.)], false).unwrap();
    let mut input = StationArrayInput {
        path,
        spacing_m: 2.,
        start_m: 0.,
        end_offset_m: 0.,
        lateral_m: 0.,
        yaw_offset_deg: 0.,
        align_tangent: true,
        width_m: 2.,
        depth_m: 0.5,
        domain: None,
        exclusions: vec![],
        terrain: Some(grid(4, |x, y| 0.1 * x + 0.2 * y)),
    };
    let poses = station_array(&input, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(poses.len(), 2);
    for pose in &poses {
        near(pose.footprint_sample_relief_m.unwrap(), 0.3);
        assert!(pose.issues.is_empty());
        assert_eq!(pose.yaw_deg, 0.);
    }
    input.path = CurvePath::from_polyline(&[p(0., 1.), p(2., 1.)], false).unwrap();
    let poses = station_array(&input, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(poses[0].footprint_sample_relief_m, None);
    assert!(poses[0].issues.contains(&ArrayIssue::OutsideTerrain));
    input.terrain = None;
    let poses = station_array(&input, WorkLimits::default(), &CancelToken::default()).unwrap();
    assert!(poses.iter().all(|p| p.footprint_sample_relief_m.is_none()
        && !p.issues.contains(&ArrayIssue::OutsideTerrain)));
}
