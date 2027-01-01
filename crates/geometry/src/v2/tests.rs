use super::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}
fn ring(x: f64, y: f64, w: f64, h: f64) -> Vec<Point2> {
    vec![p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h)]
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> MultiRegion2 {
    MultiRegion2 {
        regions: vec![Region2 {
            outer: ring(x, y, w, h),
            holes: vec![],
        }],
    }
}
fn line(a: Point2, b: Point2) -> CurvePath {
    CurvePath::from_polyline(&[a, b], false).unwrap()
}
fn fp(path: &CurvePath, w: f64) -> Footprint {
    path_footprint(path, &WidthProfile::constant(w), &GeometryPolicy::default()).unwrap()
}
fn approx(a: f64, b: f64, e: f64) {
    assert!(
        (a - b).abs() <= e,
        "actual {a}, expected {b}, tolerance {e}"
    );
}
fn mesh_area(t: &[[Point2; 3]]) -> f64 {
    t.iter()
        .map(|t| {
            let a = cross(relative(t[1], t[0]), relative(t[2], t[0])) * 0.5;
            assert!(a > 0.0);
            a
        })
        .sum()
}
#[test]
fn exact_rectangle_and_taper_knots() {
    let c = line(p(500000.0, 6000000.0), p(500010.0, 6000000.0));
    let f = fp(&c, 2.0);
    approx(f.area_m2, 20.0, 1e-8);
    approx(mesh_area(&f.triangles), 20.0, 1e-8);
    let w = WidthProfile {
        knots: vec![
            WidthKnot {
                station: 0.0,
                width_m: 2.0,
            },
            WidthKnot {
                station: 0.25,
                width_m: 6.0,
            },
            WidthKnot {
                station: 1.0,
                width_m: 4.0,
            },
        ],
    };
    let f = path_footprint(&c, &w, &GeometryPolicy::default()).unwrap();
    approx(f.area_m2, 47.5, 1e-4);
    assert!(f.regions.contains(p(500002.5, 6000002.9)));
    assert!(!f.regions.contains(p(500000.0, 6000000.0)));
    approx(w.width_at(0.125).unwrap(), 4.0, 1e-12);
}
#[test]
fn perpendicular_union_partition_and_touch() {
    let a = fp(&line(p(-5., 0.), p(5., 0.)), 2.0);
    let b = fp(&line(p(0., -5.), p(0., 5.)), 2.0);
    let union_ab = union(&[a.regions.clone(), b.regions.clone()]).unwrap();
    approx(union_ab.area_m2(), 36., 1e-4);
    approx(
        intersection(&a.regions, &b.regions).unwrap().area_m2(),
        4.,
        1e-4,
    );
    let b_minus_a = difference(&b.regions, &a.regions).unwrap();
    approx(b_minus_a.area_m2(), 16., 1e-4);
    assert!(
        intersection(&a.regions, &b_minus_a)
            .unwrap()
            .regions
            .is_empty()
    );
    assert_eq!(
        union_ab,
        union(&[b.regions.clone(), a.regions.clone()]).unwrap()
    );
    assert!(triangulate(&MultiRegion2::default()).unwrap().is_empty());
    let adjacent = union(&[rect(0., 0., 2., 2.), rect(2., 0., 2., 2.)]).unwrap();
    approx(adjacent.area_m2(), 8., 1e-7);
    assert_eq!(adjacent.regions.len(), 1);
    let tangent = union(&[rect(0., 0., 2., 2.), rect(2., 2., 2., 2.)]).unwrap();
    assert_eq!(tangent.regions.len(), 2);
    approx(tangent.area_m2(), 8., 1e-7);
}
#[test]
fn closed_loop_hole_and_reversal() {
    let c = CurvePath::from_polyline(&ring(0., 0., 10., 10.), true).unwrap();
    assert_eq!(c.segments.len(), 4);
    let f = fp(&c, 2.0);
    assert_eq!(f.regions.regions.len(), 1);
    assert_eq!(f.regions.regions[0].holes.len(), 1);
    approx(f.area_m2, 144. - 64., 1e-4);
    approx(mesh_area(&f.triangles), 80., 1e-4);
    assert!(!f.regions.contains(p(5., 5.)));
    assert!(f.regions.contains(p(0.5, 5.)));
    let c = CurvePath::from_polyline(&[p(0., 0.), p(10., 0.), p(0., 0.)], false).unwrap();
    approx(fp(&c, 2.0).area_m2, 20., 1e-4);
}
#[test]
fn holes_and_invalid_authors() {
    let r = Region2 {
        outer: ring(500000., 6000000., 20., 20.),
        holes: vec![ring(500003., 6000004., 5., 6.)],
    };
    r.validate().unwrap();
    let canonical = r.canonicalized().unwrap();
    assert!(signed(&canonical.outer) > 0.0 && signed(&canonical.holes[0]) < 0.0);
    let m = MultiRegion2 {
        regions: vec![canonical.clone()],
    };
    approx(mesh_area(&triangulate(&m).unwrap()), 370., 1e-6);
    assert!(!r.contains(p(500004., 6000005.)));
    assert!(!r.contains(p(500003., 6000005.)));
    assert!(r.contains(p(500001., 6000001.)));
    let outside = Region2 {
        outer: ring(0., 0., 10., 10.),
        holes: vec![ring(20., 20., 2., 2.)],
    };
    assert!(matches!(
        outside.validate(),
        Err(V2Error::HoleOutside { .. })
    ));
    let touching = Region2 {
        outer: ring(0., 0., 10., 10.),
        holes: vec![ring(0., 2., 2., 2.)],
    };
    assert!(matches!(
        touching.validate(),
        Err(V2Error::RingsTouch { .. })
    ));
    let nested = Region2 {
        outer: ring(0., 0., 10., 10.),
        holes: vec![ring(1., 1., 8., 8.), ring(2., 2., 2., 2.)],
    };
    assert!(matches!(
        nested.validate(),
        Err(V2Error::HolesOverlap { .. })
    ));
    let crossed = Region2 {
        outer: vec![p(0., 0.), p(6., 6.), p(0., 5.), p(5., 0.)],
        holes: vec![],
    };
    assert!(crossed.validate().is_err());
    let duplicate = Region2 {
        outer: vec![p(0., 0.), p(1., 0.), p(1., 1.), p(0., 0.)],
        holes: vec![],
    };
    assert!(matches!(
        duplicate.validate(),
        Err(V2Error::ShortEdge { .. })
    ));
    let tiny = Region2 {
        outer: ring(0., 0., 0.0002, 2.),
        holes: vec![],
    };
    assert!(tiny.validate().is_err());
    tiny.validate_topology().unwrap();
    approx(
        mesh_area(
            &triangulate(&MultiRegion2 {
                regions: vec![tiny],
            })
            .unwrap(),
        ),
        0.0004,
        1e-12,
    );
    let overlap = MultiRegion2 {
        regions: vec![
            rect(0., 0., 2., 2.).regions[0].clone(),
            rect(1., 1., 2., 2.).regions[0].clone(),
        ],
    };
    assert!(matches!(
        overlap.validate(),
        Err(V2Error::RegionsOverlap { .. })
    ));
}
fn signed(x: &[Point2]) -> f64 {
    super::super::polygon_area(x)
}
#[test]
fn arc_through_major_minor_full_and_split() {
    let center = p(500000., 6000000.);
    let r = 10.0;
    let a = center.offset(r, 0.0);
    let end = center.offset(0., r);
    let through = center.offset(-r, 0.);
    let s = CurveSegment::arc_through(a, through, end).unwrap();
    let CurveSegment::Arc { sweep_rad, .. } = s else {
        panic!("not arc")
    };
    approx(sweep_rad, -1.5 * PI, 1e-10);
    let (first, second) = s.split_at(a, 0.3).unwrap();
    let mid = first.end();
    approx(mid.distance(s.point_at(a, 0.3).unwrap()), 0., 1e-8);
    approx(
        second
            .point_at(mid, 0.5)
            .unwrap()
            .distance(s.point_at(a, 0.65).unwrap()),
        0.,
        1e-8,
    );
    let c = CurvePath {
        start: a,
        segments: vec![CurveSegment::Arc {
            center,
            sweep_rad: FRAC_PI_2,
            end,
        }],
        closed: false,
    };
    let f = flatten(&c, &GeometryPolicy::default()).unwrap();
    approx(f.length_upper_m, 10. * FRAC_PI_2, 1e-9);
    assert!(f.length_upper_m - f.sampled_length_m <= 0.00100001);
    for e in f.edges() {
        let mid = lerp(e.a, e.b, 0.5);
        assert!(r - center.distance(mid) <= 0.00050001);
    }
    let circle = CurvePath {
        start: a,
        segments: vec![CurveSegment::Arc {
            center,
            sweep_rad: TAU,
            end: a,
        }],
        closed: true,
    };
    let f = fp(&circle, 2.0);
    assert_eq!(f.regions.regions[0].holes.len(), 1);
    approx(f.area_m2, 40. * PI, 0.01);
    assert!(CurveSegment::arc_through(p(0., 0.), p(1., 0.), p(2., 0.)).is_err());
    let bad = CurvePath {
        start: a,
        segments: vec![CurveSegment::Arc {
            center,
            sweep_rad: FRAC_PI_2,
            end: a,
        }],
        closed: true,
    };
    assert!(bad.validate().is_err());
}
#[test]
fn cubic_bounds_station_and_nonuniform_nearest() {
    let a = p(500000., 6000000.);
    let b = a.offset(20., 0.);
    let c = CurvePath {
        start: a,
        segments: vec![
            CurveSegment::Cubic {
                c1: a.offset(0., 12.),
                c2: a.offset(20., -12.),
                end: b,
            },
            CurveSegment::Line {
                end: b.offset(10., 0.),
            },
        ],
        closed: false,
    };
    let policy = GeometryPolicy::default();
    let f = flatten(&c, &policy).unwrap();
    assert!(f.length_upper_m - f.sampled_length_m <= 0.00101);
    let mut last_station = 0.0;
    let mut witness = false;
    for e in f.edges() {
        assert_eq!(e.station0, last_station);
        assert!(e.station1 > e.station0);
        last_station = e.station1;
        if e.segment_index == 1 {
            assert_eq!(e.t0, 0.0);
            assert_eq!(e.t1, 1.0);
            witness = true;
        }
        for k in 0..=10 {
            let t = e.t0 + (e.t1 - e.t0) * k as f64 / 10.;
            let q = c.point_at(e.segment_index, t).unwrap();
            let nearest = super::super::closest_on_segment(q, e.a, e.b);
            assert!(q.distance(nearest) <= 0.00050001);
        }
    }
    assert!(witness);
    assert_eq!(last_station, 1.0);
    let f = fp(&c, 2.0);
    assert!(f.area_m2 > 60.0);
    approx(mesh_area(&f.triangles), f.area_m2, 1e-6);
    let c = CurvePath {
        start: p(0., 0.),
        segments: vec![CurveSegment::Cubic {
            c1: p(0., 0.),
            c2: p(0., 0.),
            end: p(10., 0.),
        }],
        closed: false,
    };
    let n = nearest_on_curve(&c, p(5., 2.), &policy).unwrap();
    approx(n.xy.x, 5., 0.001);
    approx(n.distance_m, 2., 0.001);
    approx(n.station, 0.5, 0.001);
    let (s1, s2) = c.segments[0].split_at(c.start, 0.4).unwrap();
    approx(
        s2.point_at(s1.end(), 0.5)
            .unwrap()
            .distance(c.point_at(0, 0.7).unwrap()),
        0.,
        1e-10,
    );
}
#[test]
fn bevel_miter_and_width_profile_validation() {
    let c = CurvePath::from_polyline(&[p(0., 0.), p(10., 0.), p(10., 10.)], false).unwrap();
    let f = fp(&c, 2.0);
    approx(f.area_m2, 40., 1e-4);
    let f = path_footprint(
        &c,
        &WidthProfile::constant(2.),
        &GeometryPolicy {
            miter_limit: 1.,
            ..Default::default()
        },
    )
    .unwrap();
    approx(f.area_m2, 39.5, 1e-4);
    let w = WidthProfile {
        knots: vec![
            WidthKnot {
                station: 0.,
                width_m: 2.,
            },
            WidthKnot {
                station: 1.,
                width_m: 3.,
            },
        ],
    };
    let c = CurvePath::from_polyline(&ring(0., 0., 10., 10.), true).unwrap();
    assert_eq!(
        path_footprint(&c, &w, &GeometryPolicy::default()),
        Err(V2Error::ClosedWidthMismatch)
    );
    assert!(WidthProfile::constant(0.0).validate().is_err());
    let mut w = WidthProfile::constant(2.0);
    w.knots.insert(
        1,
        WidthKnot {
            station: 0.,
            width_m: 2.,
        },
    );
    assert!(w.validate().is_err());
    assert!(
        flatten(
            &c,
            &GeometryPolicy {
                max_samples: 3,
                ..Default::default()
            }
        )
        .is_err()
    );
}
#[test]
fn robust_crossing_parameters_and_no_snap() {
    assert_eq!(
        segment_intersection(p(0., 0.), p(10., 0.), p(5., -1.), p(5., 1.)),
        Some(SegmentIntersection::Point {
            point: p(5., 0.),
            t: 0.5,
            u: 0.5
        })
    );
    assert_eq!(
        segment_intersection(p(0., 0.), p(10., 0.), p(8., 0.), p(4., 0.)),
        Some(SegmentIntersection::Overlap {
            start: p(4., 0.),
            end: p(8., 0.),
            t0: 0.4,
            t1: 0.8,
            u0: 1.,
            u1: 0.
        })
    );
    assert!(segment_intersection(p(0., 0.), p(10., 0.), p(5., 0.0001), p(5., 1.)).is_none());
    let a = p(500000., 6000000.);
    let b = a.offset(10., 0.);
    let c = a.offset(3., -4.);
    let d = a.offset(3., 4.);
    assert_eq!(
        segment_intersection(a, b, c, d),
        Some(SegmentIntersection::Point {
            point: a.offset(3., 0.),
            t: 0.3,
            u: 0.5
        })
    );
}
#[test]
fn disjoint_islands_and_exclusion() {
    let a = rect(0., 0., 10., 10.);
    let b = rect(500000., 6000000., 2., 2.);
    let combined = union(&[a.clone(), b.clone()]).unwrap();
    assert_eq!(combined.regions.len(), 2);
    approx(combined.area_m2(), 104., 1e-8);
    let cut = rect(3., 3., 4., 4.);
    let rest = difference(&combined, &cut).unwrap();
    approx(rest.area_m2(), 88., 1e-5);
    assert_eq!(rest.regions.iter().map(|r| r.holes.len()).sum::<usize>(), 1);
    assert!(!rest.contains(p(5., 5.)));
    assert!(rest.contains(p(500001., 6000001.)));
}

#[test]
fn mixed_curve_derived_short_edge_survives_overlay_at_local_and_far_origin() {
    // Reproduced from ordinary native authoring over P0 A, using a small
    // affine perturbation of the exact screen-to-world author input.
    for (ox, oy) in [(0., 0.), (500_000., 6_000_000.)] {
        let q = |x: f64, y: f64| p(ox + x, oy + y);
        let curve = CurvePath {
            start: q(4.64207, 34.436110000000006),
            segments: vec![
                CurveSegment::Line {
                    end: q(27.327531999999998, 34.436110000000006),
                },
                CurveSegment::Arc {
                    center: q(33.306336, 38.65307289032257),
                    sweep_rad: 1.913019214923275,
                    end: q(39.28514, 34.436110000000006),
                },
                CurveSegment::Cubic {
                    c1: q(45.253946000000006, 37.305536000000004),
                    c2: q(56.001796000000006, 35.855826),
                    end: q(69.149166, 34.436110000000006),
                },
            ],
            closed: false,
        };
        let footprint = fp(&curve, 3.);
        let original = footprint.regions.clone();
        let prior = [
            fp(&line(q(55., 15.), q(55., 30.)), 2.).regions,
            fp(
                &CurvePath::from_polyline(
                    &[
                        q(43., 61.),
                        q(43., 42.),
                        q(47., 39.),
                        q(51., 42.),
                        q(51., 61.),
                    ],
                    false,
                )
                .unwrap(),
                3.,
            )
            .regions,
        ];
        let occupied = union(&prior).unwrap();
        let remainder = difference(&original, &occupied).unwrap();
        let common = intersection(&original, &occupied).unwrap();
        assert!(common.area_m2() > 0.1 && common.area_m2() < 1.0);
        approx(
            remainder.area_m2() + common.area_m2(),
            original.area_m2(),
            1e-4,
        );
        approx(
            mesh_area(&triangulate(&remainder).unwrap()),
            remainder.area_m2(),
            1e-4,
        );
        assert_eq!(original, footprint.regions);
    }
}

#[test]
fn overlay_grid_rejects_collapsing_hole_but_not_disjoint_noop() {
    let source = MultiRegion2 {
        regions: vec![Region2 {
            outer: ring(0., 0., 100., 40.),
            holes: vec![ring(15., 15., 1e-9, 1e-9)],
        }],
    };
    source.validate().unwrap();
    let clip = rect(10., 10., 20., 20.);
    assert!(matches!(
        intersection(&source, &clip),
        Err(V2Error::Precision(_))
    ));
    assert!(matches!(
        difference(&source, &clip),
        Err(V2Error::Precision(_))
    ));
    // Bounding boxes touch, but no positive-area intersection: no need to
    // quantize the tiny valid source hole or mutate any source vertex.
    let exterior = rect(100., 0., 1., 1.);
    assert!(intersection(&source, &exterior).unwrap().regions.is_empty());
    assert_eq!(
        difference(&source, &exterior).unwrap(),
        source.canonicalized().unwrap()
    );
}
