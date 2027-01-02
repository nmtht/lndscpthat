use super::*;
use geometry::v2::{CurvePath, MultiRegion2, Region2};
use hardscape::CancelToken;
use terrain::{Sample, TerrainSource};
fn pt(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> Region2 {
    Region2 {
        outer: vec![pt(x, y), pt(x + w, y), pt(x + w, y + h), pt(x, y + h)],
        holes: vec![],
    }
}
fn domain(r: Region2) -> MultiRegion2 {
    MultiRegion2 { regions: vec![r] }
}
fn grid(n: usize, f: impl Fn(f64, f64) -> f64) -> TerrainSource {
    TerrainSource {
        samples: (0..=n)
            .flat_map(|y| (0..=n).map(move |x| (x, y)))
            .map(|(x, y)| Sample {
                at: pt(x as f64, y as f64),
                elevation: f(x as f64, y as f64),
            })
            .collect(),
        breaklines: vec![],
    }
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7_f64.max(b.abs() * 1e-8), "{a} != {b}")
}
fn arch(form: ArchitectureForm, age: f64, day: u16) -> ArchitectureInput {
    ArchitectureInput {
        recipe: ArchitectureRecipe::preset(form),
        growth: GrowthSpec {
            planting_height_m: 1.,
            planting_crown_m: 0.7,
            mature_height_m: 8.,
            mature_crown_m: 5.,
            growth_years: 20,
            age_years: age,
        },
        phenology: PhenologyRecipe::preset(form),
        day_of_year: day,
    }
}
#[test]
fn real_forms_lineage_growth_and_seasons() {
    for form in [
        ArchitectureForm::Broadleaf,
        ArchitectureForm::Conifer,
        ArchitectureForm::Shrub,
        ArchitectureForm::Herbaceous,
    ] {
        let i = arch(form, 20., 175);
        let g =
            generate_architecture(&i, LivingLimits::default(), &CancelToken::default()).unwrap();
        assert_eq!(
            g,
            generate_architecture(&i, LivingLimits::default(), &CancelToken::default()).unwrap()
        );
        assert!(!g.branches.is_empty() && !g.leaves.is_empty());
        for b in &g.branches {
            if let Some(parent) = b.parent {
                let p = g.branches.iter().find(|x| x.key == parent).unwrap();
                assert_eq!(b.points[0], p.points[b.attach_index.unwrap() as usize]);
                assert!(b.radii_m[0] < p.radii_m[b.attach_index.unwrap() as usize]);
            } else {
                assert_eq!(b.points[0], [0.; 3]);
            }
            for (p, r) in b.points.iter().zip(&b.radii_m) {
                assert!(p[0].hypot(p[2]) + r <= g.crown_m / 2. + 1e-9);
            }
        }
        for l in &g.leaves {
            let d = l.direction;
            let s = l.side;
            near(d.iter().map(|x| x * x).sum::<f64>(), 1.);
            near(s.iter().map(|x| x * x).sum::<f64>(), 1.);
            near(d.into_iter().zip(s).map(|(x, y)| x * y).sum(), 0.);
            for t in [0., 1.] {
                for sign in [-1., 1.] {
                    let x = l.position[0] + d[0] * l.length_m * t + s[0] * l.half_width_m * sign;
                    let z = l.position[2] + d[2] * l.length_m * t + s[2] * l.half_width_m * sign;
                    assert!(x.hypot(z) <= g.crown_m / 2. + 1e-9)
                }
            }
        }
        let young = generate_architecture(
            &arch(form, 0., 175),
            LivingLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
        assert!(young.branches.len() < g.branches.len());
        assert!(
            young
                .branches
                .iter()
                .all(|b| g.branches.iter().any(|m| m.key == b.key))
        );
        let winter = generate_architecture(
            &arch(form, 20., 15),
            LivingLimits::default(),
            &CancelToken::default(),
        )
        .unwrap();
        assert_eq!(winter.branches, g.branches);
        assert_eq!(
            winter.leaves.iter().map(|l| l.key).collect::<Vec<_>>(),
            g.leaves.iter().map(|l| l.key).collect::<Vec<_>>()
        );
        if form == ArchitectureForm::Conifer {
            assert!(winter.leaves.iter().any(|l| l.active))
        } else {
            assert!(winter.leaves.iter().all(|l| !l.active))
        }
    }
}
fn plant_input() -> PlantingInput {
    let mut region = rect(0., 0., 8., 8.);
    region.holes.push(rect(3., 3., 2., 2.).outer);
    PlantingInput {
        domain: domain(region),
        recipe: PlantingRecipe {
            pattern: PlacementPattern::Rows,
            spacing_m: 1.,
            ..Default::default()
        },
        species: vec![
            SpeciesMix {
                species_key: "a".into(),
                weight: 2.,
                planting_crown_m: 0.5,
                mature_crown_m: 1.,
                minimum_spacing_m: 0.3,
            },
            SpeciesMix {
                species_key: "b".into(),
                weight: 1.,
                planting_crown_m: 0.6,
                mature_crown_m: 1.2,
                minimum_spacing_m: 0.3,
            },
        ],
        guide: None,
        points: vec![],
        exclusions: vec![domain(rect(1., 1., 1., 1.))],
        occupied: vec![OccupiedPlant {
            position: pt(6., 6.),
            radius_m: 0.8,
            owner_id: 1,
        }],
        terrain: grid(8, |_, _| 0.),
    }
}
#[test]
fn real_canonical_mix_and_hedge() {
    let i = plant_input();
    let result = evaluate_planting(&i, LivingLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(
        result,
        evaluate_planting(&i, LivingLimits::default(), &CancelToken::default()).unwrap()
    );
    assert!(result.accepted.len() > 20);
    assert_eq!(
        result.examined,
        result.accepted.len() as u64 + result.rejected_counts.values().sum::<u64>()
    );
    for p in &result.accepted {
        assert!(i.domain.regions.iter().any(|r| r.contains(p.position)
            && r.nearest(p.position).unwrap().distance(p.position) >= p.radius_m));
        assert!(p.position.distance(i.occupied[0].position) >= p.radius_m + i.occupied[0].radius_m);
        assert!(
            result
                .accepted
                .iter()
                .all(|q| p.key == q.key || p.position.distance(q.position) >= 1.)
        );
    }
    let mut h = plant_input();
    h.recipe.pattern = PlacementPattern::Hedge;
    h.recipe.spacing_m = 0.5;
    h.recipe.allow_group_crown_overlap = true;
    h.guide = Some(CurvePath::from_polyline(&[pt(2.5, 1.), pt(2.5, 7.)], false).unwrap());
    let r = evaluate_planting(&h, LivingLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(r.accepted.len(), 13);
    assert!(r.accepted.iter().all(|p| (p.position.x - 2.5).abs() < 1e-8));
}
fn profile() -> asset_format::PhotometryProfile {
    asset_format::parse_ies(b"IESNA:LM-63-2002\n[TEST] Own analytic\nTILT=NONE\n1 -1 1 3 1 1 2 .2 .2 .2\n1 1 5\n0 90 180\n0\n100 100 100\n").unwrap()
}
fn light(origin: [f64; 3]) -> PhotometricLight {
    PhotometricLight {
        owner_id: 1,
        profile: profile(),
        frame: photometric_frame(origin, 0., 0., 0.).unwrap(),
        dimmer: 1.,
        minimum_distance_m: None,
    }
}
#[test]
fn real_absolute_direct_ies_and_near_field() {
    let l = light([0., 0., 5.]);
    let r = sample_direct(
        std::slice::from_ref(&l),
        [0., 0., 0.],
        [0., 0., 1.],
        None,
        false,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    near(r.lux.unwrap(), 4.);
    near(r.contributions[0].vertical_deg.unwrap(), 0.);
    let r = sample_direct(
        std::slice::from_ref(&l),
        [0., 0., 4.8],
        [0., 0., 1.],
        None,
        false,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    assert_eq!(r.contributions[0].status, LightStatus::NearField);
    assert!(r.lux.is_none());
    let mut l = l;
    l.profile.lumens_per_lamp = 1000.;
    let r = sample_direct(
        &[l],
        [0., 0., 0.],
        [0., 0., 1.],
        None,
        false,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    assert_eq!(r.contributions[0].status, LightStatus::RelativeProfile);
    assert!(r.lux.is_none());
    let f = photometric_frame([0.; 3], 90., 30., 0.).unwrap();
    near(f.down[0], 0.);
    near(f.down[1], 0.5);
    near(f.down[2], -3f64.sqrt() / 2.);
}
#[test]
fn actual_terrain_occlusion_and_grid() {
    let terrain = grid(4, |x, _| if x == 2. { 3. } else { 0. });
    let l = light([0.5, 2., 1.5]);
    let p = [3.5, 2., 0.];
    let r = sample_direct(
        std::slice::from_ref(&l),
        p,
        [0., 0., 1.],
        Some(&terrain),
        true,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    assert_eq!(r.contributions[0].status, LightStatus::OccludedTerrain);
    near(r.lux.unwrap(), 0.);
    let r = sample_direct(
        std::slice::from_ref(&l),
        p,
        [0., 0., 1.],
        Some(&terrain),
        false,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    assert!(r.lux.unwrap() > 0.);
    let i = LightStudyInput {
        domain: domain(rect(0., 0., 4., 4.)),
        terrain,
        origin: pt(0.5, 0.5),
        spacing_m: 1.,
        normal_mode: ReceiverNormal::Horizontal,
        lights: vec![l],
        terrain_occlusion: true,
    };
    let r = evaluate_light_grid(&i, LivingLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(r.samples.len(), 16);
    assert_eq!(r.complete_count + r.incomplete_count, 16);
}

#[test]
fn ten_thousand_actual_canonical_plants_and_budget() {
    let terrain = TerrainSource {
        samples: vec![
            Sample {
                at: pt(0., 0.),
                elevation: 0.,
            },
            Sample {
                at: pt(100., 0.),
                elevation: 0.,
            },
            Sample {
                at: pt(100., 100.),
                elevation: 0.,
            },
            Sample {
                at: pt(0., 100.),
                elevation: 0.,
            },
        ],
        breaklines: vec![],
    };
    let input = PlantingInput {
        domain: domain(rect(0., 0., 100., 100.)),
        recipe: PlantingRecipe {
            pattern: PlacementPattern::Rows,
            origin: pt(0.5, 0.5),
            spacing_m: 1.,
            ..Default::default()
        },
        species: vec![SpeciesMix {
            species_key: "herb".into(),
            weight: 1.,
            planting_crown_m: 0.2,
            mature_crown_m: 0.3,
            minimum_spacing_m: 0.3,
        }],
        guide: None,
        points: vec![],
        exclusions: vec![],
        occupied: vec![],
        terrain,
    };
    let q = evaluate_planting(&input, LivingLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(q.accepted.len(), 10_000);
    assert_eq!(
        q.accepted
            .iter()
            .map(|p| p.key)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        10_000
    );
    assert!(matches!(
        evaluate_planting(
            &input,
            LivingLimits {
                max_candidates: 100,
                ..Default::default()
            },
            &CancelToken::default()
        ),
        Err(LivingError::Budget)
    ));
    let c = CancelToken::default();
    c.cancel();
    assert_eq!(
        evaluate_planting(&input, LivingLimits::default(), &c).unwrap_err(),
        LivingError::Cancelled
    );
}
#[test]
fn asymmetric_actual_ies_orientation_and_cosine() {
    let p=asset_format::parse_ies(b"IESNA:LM-63-2002\n[TEST] Own asym\nTILT=NONE\n1 -1 1 3 5 1 2 .1 .1 .1\n1 1 5\n0 90 180\n0 90 180 270 360\n100 100 100\n100 200 100\n100 300 100\n100 400 100\n100 100 100\n").unwrap();
    let mut l = PhotometricLight {
        owner_id: 1,
        profile: p,
        frame: photometric_frame([0.; 3], 0., 0., 0.).unwrap(),
        dimmer: 1.,
        minimum_distance_m: None,
    };
    let p = [5., 0., 0.];
    let n = [-1., 0., 0.];
    let r = sample_direct(
        std::slice::from_ref(&l),
        p,
        n,
        None,
        false,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    near(r.lux.unwrap(), 4.);
    near(r.contributions[0].horizontal_deg.unwrap(), 0.);
    l.frame = photometric_frame([0.; 3], 90., 0., 0.).unwrap();
    l.dimmer = 0.5;
    let r = sample_direct(
        &[l],
        p,
        n,
        None,
        false,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    near(r.lux.unwrap(), 8.);
    near(r.contributions[0].horizontal_deg.unwrap(), 270.);
    let r = sample_direct(
        &[light([0., 0., 4.])],
        [3., 0., 0.],
        [0., 0., 1.],
        None,
        false,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    near(r.lux.unwrap(), 3.2);
    let mut l = light([0., 0., 5.]);
    l.profile.dimensions_m = [0.; 3];
    let r = sample_direct(
        &[l],
        [0., 0., 0.],
        [0., 0., 1.],
        None,
        false,
        LivingLimits::default(),
        &CancelToken::default(),
    )
    .unwrap();
    assert_eq!(r.contributions[0].status, LightStatus::UnknownNearLimit);
    assert!(r.lux.is_none());
}

#[test]
fn rotated_nominal_spacing_is_not_false_collision() {
    let o = pt(6_000_000., 5_000_000.);
    let r = rect(o.x, o.y, 40., 40.);
    let terrain = TerrainSource {
        samples: r
            .outer
            .iter()
            .map(|p| Sample {
                at: *p,
                elevation: 0.,
            })
            .collect(),
        breaklines: vec![],
    };
    let mut i = PlantingInput {
        domain: domain(r),
        recipe: PlantingRecipe {
            pattern: PlacementPattern::Rows,
            origin: o,
            spacing_m: 1.1,
            rotation_deg: 19.,
            ..Default::default()
        },
        species: vec![SpeciesMix {
            species_key: "far grid".into(),
            weight: 1.,
            planting_crown_m: 0.2,
            mature_crown_m: 0.3,
            minimum_spacing_m: 1.1,
        }],
        guide: None,
        points: vec![],
        exclusions: vec![],
        occupied: vec![],
        terrain,
    };
    for pattern in [PlacementPattern::Rows, PlacementPattern::Staggered] {
        i.recipe.pattern = pattern;
        let a = evaluate_planting(&i, LivingLimits::default(), &CancelToken::default()).unwrap();
        assert!(a.accepted.len() > 1000);
        assert_eq!(
            a.rejected_counts
                .get(&PlacementIssue::Spacing)
                .copied()
                .unwrap_or(0),
            0,
            "{pattern:?}"
        );
    }
    i.recipe.pattern = PlacementPattern::Brush;
    i.guide = None;
    i.points = vec![o.offset(10., 10.), o.offset(11.1 - 0.00001, 10.)];
    let a = evaluate_planting(&i, LivingLimits::default(), &CancelToken::default()).unwrap();
    assert_eq!(a.accepted.len(), 1);
    assert_eq!(a.rejected_counts[&PlacementIssue::Spacing], 1);
}
