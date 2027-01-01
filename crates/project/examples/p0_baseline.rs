//! P0 baseline only: create synthetic native L4-R projects (automatic wire version) and measure
//! the unchanged L4-R model/algorithm. No change to production code.
use geo::{Area, BooleanOps, Coord, LineString, Polygon};
use geometry::{Point2, Shape};
use project::{
    Artifact, Command, ConceptPathDraft, ConceptSymbol, Crs, EntityId, Project, SurfaceDraft,
    guided_generator::{GuidedKind, GuidedRequest},
    organic_patterns::{FlowOptions, FlowPreset},
    planting::PlantType,
    site::SiteSettings,
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Instant};
use terrain::{Sample, TerrainSource};
use vegetation::{PlantKind, ScatterSettings};
fn pts(a: &[(f64, f64)]) -> Vec<Point2> {
    a.iter().map(|&(x, y)| Point2::new(x, y)).collect()
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<Point2> {
    pts(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])
}
fn run(p: &mut Project, c: Command) -> EntityId {
    p.execute(c).unwrap().id
}
fn surface(p: &mut Project, n: EntityId, v: Vec<Point2>, label: &str, tint: [u8; 3]) -> EntityId {
    run(
        p,
        Command::CreateConceptSurface(SurfaceDraft {
            vertices: v,
            label: label.into(),
            note: Some(n),
            tint,
            texture_ref: None,
        }),
    );
    p.records().last().unwrap().0
}
fn path(p: &mut Project, v: Vec<Point2>, w: f64, label: &str) -> EntityId {
    p.add_concept_path(ConceptPathDraft {
        points: v,
        width_m: w,
        label: label.into(),
    })
    .unwrap()
    .id
}
fn tree(p: &mut Project, n: EntityId, x: f64, y: f64, k: PlantType) {
    let at = Point2::new(x, y);
    let s = run(
        p,
        Command::Append(Artifact::Symbol {
            symbol: ConceptSymbol {
                generation: None,
                kind: k.kind(),
                label: k.label().into(),
                position: at,
                diameter_m: k.dimensions()[3],
                note: Some(n),
            },
        }),
    );
    run(
        p,
        Command::Append(Artifact::Plant {
            plant: k.detail(s, at),
        }),
    );
}
fn new_project(title: &str) -> (Project, EntityId) {
    let mut p = Project::new(
        Crs::Local {
            name: "P0 · synthetic · metres".into(),
        },
        Point2::default(),
    )
    .unwrap();
    let n = run(
        &mut p,
        Command::Append(Artifact::Note {
            text: format!(
                "P0 synthetic baseline: {title}. Не топосъёмка и не проект для строительства."
            ),
        }),
    );
    (p, n)
}
fn poly(v: &[Point2]) -> Polygon<f64> {
    let mut a = v
        .iter()
        .map(|p| Coord { x: p.x, y: p.y })
        .collect::<Vec<_>>();
    a.push(a[0]);
    Polygon::new(LineString(a), vec![])
}
fn overlap(p: &Project) -> Value {
    let mut entries = Vec::new();
    let mut sum = 0.;
    let mut all = geo::MultiPolygon(vec![]);
    for (id, d) in p.all_path_designs() {
        let tri = terrain::native_path_triangles(&d).unwrap();
        let area: f64 = tri.iter().map(|t| poly(t).unsigned_area()).sum();
        sum += area;
        for t in &tri {
            all = all.union(&poly(t));
        }
        entries.push(json!({"id":id,"width_m":d.width,"triangle_count":tri.len(),"area_m2":area}));
    }
    json!({"individual_paths":entries,"sum_individual_area_m2":sum,"union_area_m2":all.unsigned_area(),"duplicated_coverage_m2":sum-all.unsigned_area()})
}
fn flow(
    p: &Project,
    b: EntityId,
    g: EntityId,
    o: Option<EntityId>,
    spacing: f64,
    seed: u64,
    preset: FlowPreset,
) -> Value {
    let options = FlowOptions {
        spacing_m: spacing,
        seed,
        preset,
        ..Default::default()
    };
    let req = GuidedRequest {
        boundary: b,
        existing: None,
        kind: GuidedKind::Flow {
            options,
            guide: g,
            obstacle: o,
        },
    };
    let before = p.to_json().unwrap();
    let start = Instant::now();
    let result = p.preview_guided(&req);
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(before, p.to_json().unwrap());
    match result {
        Ok(v) => {
            let mut q = p.clone();
            let applied = q.apply_guided(&v);
            let history_roundtrip = if applied.is_ok() {
                let after = q.to_json().unwrap();
                let _ = q.undo().unwrap().expect("guided transaction");
                assert_eq!(q.records(), p.records());
                assert!(q.entities().eq(p.entities()));
                let _ = q.redo().unwrap().expect("guided redo");
                assert_eq!(q.to_json().unwrap(), after);
                true
            } else {
                false
            };
            json!({"boundary":b,"guide":g,"obstacle":o,"seed":seed,"spacing_m":spacing,"preset":format!("{preset:?}"),"preview_ms":elapsed,"preview_nonmutating":true,"paths":v.aggregate.paths.len(),"zones":v.aggregate.zones.len(),"history_roundtrip":history_roundtrip,"apply":applied.map(|_|"ok".to_string()).unwrap_or_else(|e|e.to_string())})
        }
        Err(e) => {
            json!({"boundary":b,"guide":g,"obstacle":o,"seed":seed,"spacing_m":spacing,"preset":format!("{preset:?}"),"preview_ms":elapsed,"preview_nonmutating":true,"error":e})
        }
    }
}
fn save(p: &Project, dir: &Path, name: &str, aliases: Value, flows: Vec<Value>) -> Value {
    let s = p.to_json().unwrap();
    let q = Project::from_json(&s).unwrap();
    assert_eq!(s, q.to_json().unwrap());
    fs::write(dir.join(name), &s).unwrap();
    json!({"name":name,"aliases":aliases,"record_count":p.records().len(),"entity_count":p.entities().count(),"serde_roundtrip":true,"path_coverage":overlap(p),"flow_runs":flows})
}
fn main() {
    let a = std::env::args().nth(1).unwrap_or("tests/p0".into());
    let dir = Path::new(&a);
    fs::create_dir_all(dir).unwrap();
    let mut manifest = Vec::new();
    let (mut p, n) = new_project("A: плоские узлы 100 × 70");
    let b = surface(
        &mut p,
        n,
        rect(0., 0., 100., 70.),
        "Граница A",
        [77, 100, 76],
    );
    let x1 = path(&mut p, pts(&[(5., 15.), (36., 15.)]), 4., "X - ось 1");
    let x2 = path(&mut p, pts(&[(20., 4.), (20., 27.)]), 3., "X - ось 2");
    let t1 = path(&mut p, pts(&[(43., 15.), (67., 15.)]), 4., "T - ось 1");
    let t2 = path(&mut p, pts(&[(55., 15.), (55., 30.)]), 2., "T - ось 2");
    let y1 = path(
        &mut p,
        pts(&[(82., 5.), (82., 15.), (94., 28.)]),
        3.,
        "Y - ветвь 1",
    );
    let y2 = path(&mut p, pts(&[(82., 15.), (71., 28.)]), 2., "Y - ветвь 2");
    let ring = path(
        &mut p,
        pts(&[(10., 42.), (30., 42.), (30., 60.), (10., 60.), (10., 42.)]),
        2.,
        "Кольцо",
    );
    let u = path(
        &mut p,
        pts(&[(43., 61.), (43., 42.), (47., 39.), (51., 42.), (51., 61.)]),
        3.,
        "U - поворот",
    );
    let tangent = path(
        &mut p,
        pts(&[(61., 62.), (69., 48.), (79., 41.), (92., 39.)]),
        2.,
        "Изломы",
    );
    let short = path(
        &mut p,
        pts(&[(90., 57.), (97., 58.)]),
        1.,
        "Короткая Bioflow направляющая",
    );
    let fa = vec![
        flow(&p, b, short, None, 9., 42, FlowPreset::FlowIslands),
        flow(&p, b, tangent, None, 9., 42, FlowPreset::FlowIslands),
    ];
    manifest.push(save(&p,dir,"P0-01-flat-junctions.lndscp.json",json!({"boundary":b,"x1":x1,"x2":x2,"t1":t1,"t2":t2,"y1":y1,"y2":y2,"ring":ring,"u":u,"tangent":tangent,"short_guide":short}),fa));
    let (mut p, n) = new_project("B: двор 120 × 65, вогнутый контур и запретный двор");
    let b = surface(
        &mut p,
        n,
        pts(&[
            (0., 0.),
            (120., 0.),
            (120., 65.),
            (86., 65.),
            (86., 43.),
            (40., 43.),
            (40., 65.),
            (0., 65.),
        ]),
        "Граница B",
        [77, 100, 76],
    );
    let o = surface(
        &mut p,
        n,
        rect(48., 17., 24., 16.),
        "Запретный контур · отверстие, отдельная зона",
        [120, 90, 90],
    );
    let g = path(
        &mut p,
        pts(&[
            (3., 10.),
            (22., 15.),
            (40., 10.),
            (65., 8.),
            (85., 12.),
            (116., 20.),
        ]),
        3.,
        "Главная направляющая",
    );
    let e2 = path(
        &mut p,
        pts(&[(9., 61.), (15., 43.), (22., 15.)]),
        2.,
        "Вход северо-запад",
    );
    let e3 = path(
        &mut p,
        pts(&[(111., 62.), (107., 44.), (116., 20.)]),
        2.,
        "Вход северо-восток",
    );
    for (x, y, k) in [
        (12., 30., PlantType::Birch),
        (28., 50., PlantType::Spruce),
        (92., 30., PlantType::Birch),
        (106., 50., PlantType::Spruce),
        (32., 30., PlantType::Shrub),
        (80., 28., PlantType::Shrub),
    ] {
        tree(&mut p, n, x, y, k);
    }
    let mut fb = Vec::new();
    for seed in [42, 43, 44] {
        for preset in [
            FlowPreset::FlowIslands,
            FlowPreset::BranchingVeins,
            FlowPreset::MeadowPods,
        ] {
            fb.push(flow(&p, b, g, Some(o), 9., seed, preset));
        }
    }
    manifest.push(save(&p,dir,"P0-02-courtyard.lndscp.json",json!({"boundary":b,"obstacle":o,"guide":g,"entrance_nw":e2,"entrance_ne":e3,"hole_encoding":"separate no-go Surface; schema15 cannot represent polygon holes"}),fb));
    let (mut p, n) = new_project("C: синтетический парк 100 × 100, TIN");
    let verts = rect(0., 0., 100., 100.);
    let e = run(
        &mut p,
        Command::Add(Shape::Polygon {
            vertices: verts.clone(),
        }),
    );
    let b = surface(&mut p, n, verts, "Граница C", [77, 100, 76]);
    let mut samples = Vec::new();
    for ix in 0..=20 {
        for iy in 0..=20 {
            let x = ix as f64 * 5.;
            let y = iy as f64 * 5.;
            let z = 100. + 0.035 * x + 0.02 * y + 2.0 * (x * 0.075).sin() * (y * 0.04).cos();
            samples.push(Sample {
                at: Point2::new(x, y),
                elevation: z,
            });
        }
    }
    let scatter = |kind| ScatterSettings {
        seed: 42,
        kind,
        spacing: 5.,
        density: 0.,
        max_slope: 45.,
        patches: vec![],
    };
    run(
        &mut p,
        Command::SetSite(Some(Box::new(SiteSettings {
            terrain: TerrainSource {
                samples,
                breaklines: vec![],
            },
            survey: None,
            boundary: e,
            paths: vec![],
            trees: scatter(PlantKind::Tree),
            grass: scatter(PlantKind::Grass),
            graph: None,
            import: None,
        }))),
    );
    let g = path(
        &mut p,
        pts(&[
            (5., 8.),
            (24., 20.),
            (42., 35.),
            (63., 40.),
            (77., 62.),
            (94., 92.),
        ]),
        3.,
        "Дорожка подъём",
    );
    let e2 = path(
        &mut p,
        pts(&[(5., 90.), (25., 69.), (42., 35.)]),
        2.,
        "Связь с северным входом",
    );
    let o = surface(
        &mut p,
        n,
        rect(54., 60., 12., 16.),
        "Запретный контур",
        [120, 90, 90],
    );
    for ix in 0..8 {
        for iy in 0..6 {
            let x = 8. + ix as f64 * 12.;
            let y = 8. + iy as f64 * 15.;
            let at = Point2::new(x, y);
            if p.all_path_designs()
                .iter()
                .any(|(_, d)| d.excludes(at, 2.0))
            {
                continue;
            }
            if x > 54. && x < 66. && y > 60. && y < 76. {
                continue;
            }
            tree(
                &mut p,
                n,
                x,
                y,
                if (ix + iy) % 2 == 0 {
                    PlantType::Birch
                } else {
                    PlantType::Spruce
                },
            );
        }
    }
    let fc = vec![
        flow(&p, b, g, Some(o), 9., 42, FlowPreset::FlowIslands),
        flow(&p, b, g, Some(o), 9., 43, FlowPreset::BranchingVeins),
    ];
    manifest.push(save(&p,dir,"P0-03-terrain-park.lndscp.json",json!({"boundary":b,"site_boundary_geometry":e,"guide":g,"entrance_nw":e2,"obstacle":o,"terrain_samples":441,"z_formula":"100+0.035*x+0.02*y+2*sin(0.075*x)*cos(0.04*y)"}),fc));
    fs::write(
        dir.join("baseline-model.json"),
        serde_json::to_string_pretty(
            &json!({"engine":"L4-R 1a187c88", "synthetic":true,"projects":manifest}),
        )
        .unwrap(),
    )
    .unwrap();
}
