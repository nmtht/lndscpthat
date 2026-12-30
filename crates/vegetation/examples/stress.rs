//! CPU-only synthetic stress benchmark; generation, LOD culling and instance memory, not GPU FPS.
use std::{io::Write, path::PathBuf, time::Instant};
use vegetation::{Lod, LodThresholds, PlantInstance, PlantKind, stress_instances};
fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "benchmarks/output/vegetation-cpu.csv".into()),
    );
    if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p)?;
    }
    let mut out = std::fs::File::create(path)?;
    writeln!(
        out,
        "kind,count,median_generation_ms,median_classify_ms,near,medium,far,culled,instance_bytes"
    )?;
    let thresholds = LodThresholds {
        near: 25.0,
        medium: 65.0,
        far: 130.0,
    };
    for kind in [PlantKind::Tree, PlantKind::Grass] {
        for count in [10_000, 100_000, 1_000_000] {
            let mut generation = vec![];
            let mut classify = vec![];
            let mut counts = [0usize; 4];
            for _ in 0..3 {
                let start = Instant::now();
                let instances = stress_instances(kind, count, 42)?;
                generation.push(start.elapsed().as_secs_f64() * 1000.0);
                let t = Instant::now();
                counts = [0; 4];
                for p in &instances {
                    let i = match thresholds.classify(p, [0.0, 15.0, 0.0]) {
                        Lod::Near => 0,
                        Lod::Medium => 1,
                        Lod::Far => 2,
                        Lod::Culled => 3,
                    };
                    counts[i] += 1;
                }
                std::hint::black_box(&counts);
                classify.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            writeln!(
                out,
                "{:?},{count},{:.4},{:.4},{},{},{},{},{}",
                kind,
                median(generation),
                median(classify),
                counts[0],
                counts[1],
                counts[2],
                counts[3],
                count * std::mem::size_of::<PlantInstance>()
            )?;
        }
    }
    Ok(())
}
