//! Deterministic, editable render acceptance projects. These are synthetic
//! designs; not survey measurements, nursery forecasts, or unmanaged demo ECS.
use geometry::{Point2, Shape, closest_on_segment};
use project::{
    Artifact, AssemblyLayer, Command, ConceptSymbol, Crs, EntityId, PavingDraft, PavingKind,
    Project, SurfaceDraft,
    planting::{GroundCoverDraft, GroundCoverKind, PlantType},
    site::SiteSettings,
};
use terrain::{Sample, TerrainSource};
use vegetation::{PlantKind, ScatterSettings};

fn execute(project: &mut Project, cmd: Command) -> Result<EntityId, String> {
    project
        .execute(cmd)
        .map(|d| d.id)
        .map_err(|e| e.to_string())
}
fn rect(a: f64, b: f64, c: f64, d: f64) -> Vec<Point2> {
    [
        Point2::new(a, b),
        Point2::new(c, b),
        Point2::new(c, d),
        Point2::new(a, d),
    ]
    .to_vec()
}
fn rng(seed: &mut u64) -> f64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*seed >> 11) as f64 / (1_u64 << 53) as f64
}
fn distance(a: Point2, b: Point2) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}
fn add_plant(
    project: &mut Project,
    note: EntityId,
    kind: PlantType,
    at: Point2,
    scale: f64,
) -> Result<(), String> {
    let dim = kind.dimensions();
    let source = execute(
        project,
        Command::Append(Artifact::Symbol {
            symbol: ConceptSymbol {
                generation: None,
                kind: kind.kind(),
                label: kind.label().into(),
                position: at,
                diameter_m: dim[3] * scale,
                note: Some(note),
            },
        }),
    )?;
    let mut plant = kind.detail(source, at);
    plant.planting_height_m *= scale;
    plant.planting_crown_m *= scale;
    plant.mature_height_m *= scale;
    plant.mature_crown_m *= scale;
    execute(project, Command::Append(Artifact::Plant { plant }))?;
    Ok(())
}
fn mask(
    project: &mut Project,
    note: EntityId,
    vertices: Vec<Point2>,
    kind: GroundCoverKind,
    spacing: f64,
    height: f64,
    seed: u64,
) -> Result<(), String> {
    execute(
        project,
        Command::CreateConceptSurface(SurfaceDraft {
            vertices,
            label: kind.label().into(),
            note: Some(note),
            tint: [85, 140, 88],
            texture_ref: None,
        }),
    )?;
    let source = project.records().last().ok_or("Маска отсутствует")?.0;
    execute(
        project,
        Command::CreateGroundCover(GroundCoverDraft {
            source_surface: source,
            kind,
            density: 0.90,
            height_m: height,
            seed,
            spacing_m: spacing,
        }),
    )?;
    Ok(())
}
/// Standard 30m dense design: exactly 34 trees, 300 smaller plants, 2 editable
/// ground-cover fields. 100m stress scene has independent denser-than-normal
/// model workload, no fabricated vegetation instances or hidden polygons.
pub(in crate::spaces) fn dense_project(side: f64) -> Result<Project, String> {
    if !(side == 30. || side == 100.) {
        return Err("Поддерживаются участки 30 и 100 м".into());
    }
    let small = side == 30.;
    let mut p = Project::new(
        Crs::Local {
            name: "Демонстрационный участок · локальные метры".into(),
        },
        Point2::default(),
    )
    .map_err(|e| e.to_string())?;
    let note = execute(
        &mut p,
        Command::Append(Artifact::Note {
            text: format!(
                "Синтетический ландшафт {side}×{side} м · растения, покрытия, дорожки и поля принадлежат проекту. Не топосъёмка и не каталог питомника."
            ),
        }),
    )?;
    let boundary = execute(
        &mut p,
        Command::Add(Shape::Polygon {
            vertices: rect(0., 0., side, side),
        }),
    )?;
    let n = if small { 12 } else { 20 };
    // Authoritative design TIN. Gentle relief makes real shadows, plant bases
    // and path slopes legible. No hidden procedural world outside the site.
    let mut samples = Vec::new();
    for iy in 0..=n {
        for ix in 0..=n {
            let x = side * ix as f64 / n as f64;
            let y = side * iy as f64 / n as f64;
            let z = 100.
                + 0.44 * (x * 0.24 + y * 0.10).sin()
                + 0.36 * (y * 0.24).cos()
                + 0.018 * x
                + 0.3 * (x * 0.11 - y * 0.17).sin();
            samples.push(Sample {
                at: Point2::new(x, y),
                elevation: z,
            });
        }
    }
    let scatter = |kind| ScatterSettings {
        seed: 15,
        kind,
        spacing: 5.,
        density: 0.,
        max_slope: 45.,
        patches: vec![],
    };
    execute(
        &mut p,
        Command::SetSite(Some(Box::new(SiteSettings {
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
        }))),
    )?;
    let axis = (0..=8)
        .map(|i| {
            let y = 1. + (side - 2.) * i as f64 / 8.;
            Point2::new(side * 0.5 + 2.2 * (y * 0.21).sin(), y)
        })
        .collect::<Vec<_>>();
    p.add_site_path(axis.clone(), 2.4)
        .map_err(|e| e.to_string())?;
    // A small seating/arrival terrace next to the route; authored separate
    // concept and Detail paving outlines with real layer dimensions.
    let x = side * 0.5 + 3.;
    let terrace = rect(x, 2., (x + 4.5).min(side - 1.), 7.5);
    execute(
        &mut p,
        Command::CreateConceptSurface(SurfaceDraft {
            vertices: terrace.clone(),
            label: "Терраса".into(),
            note: Some(note),
            tint: [145, 134, 112],
            texture_ref: None,
        }),
    )?;
    let source_surface = p.records().last().ok_or("Терраса отсутствует")?.0;
    execute(
        &mut p,
        Command::CreateDetailedPaving(PavingDraft {
            source_surface,
            kind: PavingKind::UnitPaving,
            material: "Granite pavers".into(),
            format_mm: [300., 150.],
            pattern: "Running bond".into(),
            thickness_mm: 60.,
            layers: vec![
                AssemblyLayer {
                    material: "Bedding".into(),
                    thickness_mm: 30.,
                },
                AssemblyLayer {
                    material: "Gravel base".into(),
                    thickness_mm: 150.,
                },
            ],
            specification: "Визуальная конструкция демонстрации; не инженерный расчёт".into(),
        }),
    )?;
    let allowed = |a: Point2, margin: f64| {
        a.x > margin
            && a.x < side - margin
            && a.y > margin
            && a.y < side - margin
            && !axis
                .windows(2)
                .any(|b| distance(a, closest_on_segment(a, b[0], b[1])) < 1.2 + margin)
            && !(a.x > terrace[0].x - margin
                && a.x < terrace[2].x + margin
                && a.y > terrace[0].y - margin
                && a.y < terrace[2].y + margin)
    };
    let mut seed = 912u64;
    let mut trees: Vec<Point2> = vec![];
    let wanted = if small { 34 } else { 120 };
    for _ in 0..25_000 {
        if trees.len() == wanted {
            break;
        }
        let at = Point2::new(
            1.1 + (side - 2.2) * rng(&mut seed),
            1.1 + (side - 2.2) * rng(&mut seed),
        );
        if !allowed(at, 1.0)
            || trees
                .iter()
                .any(|t| distance(*t, at) < if small { 3.45 } else { 5.2 })
        {
            continue;
        }
        let kind = if trees.len() % 4 == 0 {
            PlantType::Spruce
        } else {
            PlantType::Birch
        };
        add_plant(&mut p, note, kind, at, 0.70 + 0.42 * rng(&mut seed))?;
        trees.push(at);
    }
    if trees.len() != wanted {
        return Err(format!("Не удалось поставить все деревья: {}", trees.len()));
    }
    let mut under: Vec<Point2> = vec![];
    let wanted = if small { 300 } else { 1000 };
    for _ in 0..100_000 {
        if under.len() == wanted {
            break;
        }
        let at = Point2::new(
            0.35 + (side - 0.7) * rng(&mut seed),
            0.35 + (side - 0.7) * rng(&mut seed),
        );
        // Avoid routes, construction and trunks; intentionally allow layered
        // underplanting below the tree crowns. Spacing allows dense natural clumps.
        if !allowed(at, 0.35)
            || trees.iter().any(|t| distance(*t, at) < 0.48)
            || under.iter().any(|q| distance(*q, at) < 0.72)
        {
            continue;
        }
        let kind = if under.len() % 3 == 0 {
            PlantType::Shrub
        } else {
            PlantType::Fern
        };
        add_plant(&mut p, note, kind, at, 0.56 + 0.48 * rng(&mut seed))?;
        under.push(at);
    }
    if under.len() != wanted {
        return Err(format!(
            "Не удалось поставить все нижние растения: {}",
            under.len()
        ));
    }
    mask(
        &mut p,
        note,
        rect(0.1, 0.1, side * 0.5, side - 0.1),
        GroundCoverKind::Meadow,
        if small { 0.32 } else { 0.52 },
        0.42,
        1207,
    )?;
    mask(
        &mut p,
        note,
        rect(side * 0.5, 0.1, side - 0.1, side - 0.1),
        GroundCoverKind::Grass,
        if small { 0.32 } else { 0.52 },
        0.19,
        7204,
    )?;
    // Return a validated save/reopen copy, not a special scene or seed history.
    Project::from_json(&p.to_json().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dense_fixture_is_authoritative_and_bounded() {
        let p = dense_project(30.).unwrap();
        let mut trees = 0;
        let mut under = 0;
        let mut fields = 0;
        for (_, r) in p.records() {
            match r {
                Artifact::Plant { plant } => {
                    assert!(matches!(
                        p.record(plant.source_concept),
                        Some(Artifact::Symbol { .. })
                    ));
                    if plant.mature_height_m > 3. {
                        trees += 1
                    } else {
                        under += 1
                    }
                }
                Artifact::GroundCover { .. } => fields += 1,
                _ => {}
            }
        }
        assert_eq!((trees, under, fields), (34, 300, 2));
        assert_eq!(p.site().unwrap().paths.len(), 1);
    }
}
