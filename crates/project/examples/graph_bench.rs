//! CPU preview latency: move a 3.2m path on 1 hectare (441 survey points) using a warm graph cache.
use geometry::Similarity2;
use procedural::{CancelToken, Engine};
use project::{Command, site::reference_project};
use std::time::Instant;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut model = reference_project()?;
    let path = model.site().unwrap().paths[0].entity;
    let mut engine = Engine::default();
    let token = CancelToken::default();
    let mut samples = vec![];
    for i in 0..35 {
        let start = Instant::now();
        if i != 0 {
            let dx = if i % 2 == 0 { -0.5 } else { 0.5 };
            model.execute(Command::Transform {
                id: path,
                transform: Similarity2::translation(dx, 0.),
            })?;
        }
        let site = model.site().unwrap();
        let sources = site.sources(|id| model.get(id).map(|e| &e.shape), model.frame().origin)?;
        let value = engine.evaluate(model.revision(), &site.graph(), &sources, &token)?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        if i >= 5 {
            assert_eq!(value.recomputed.len(), 5);
            assert_eq!(value.reused.len(), 4);
            samples.push(elapsed);
        }
        assert!(
            value
                .plants
                .iter()
                .all(|p| value.paths.iter().all(|path| !path.excludes(p.at, 0.)))
        );
    }
    samples.sort_by(f64::total_cmp);
    let median = samples[samples.len() / 2];
    let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
    println!(
        "operation,samples,median_ms,p95_ms\npath_translation_0.5m,{}, {:.3}, {:.3}",
        samples.len(),
        median,
        p95
    );
    Ok(())
}
