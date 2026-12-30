# Sprint 3 — Terrain & Vegetation (development checkpoint)

## CPU domain and model

- Constrained Delaunay TIN from f64 survey points and indexed breaklines; invalid and crossing constraints rejected. Height and slope sampled from triangles.
- Path axis + width produces an elevation-draped triangulated surface. Plant exclusions refer to the same axis.
- Stable seeded cell IDs; changing density retains surviving plant positions. Polygon density masks, slope filtering, distance LOD and wind phase.
- Version 2 project stores terrain, planting and stable CAD entity references; version 1 loads without site settings. Terrain/density edits are commands with undo/redo. JSON enables exact float round-trip.

Verified: 13 domain tests across project, terrain and vegetation, and Clippy on those packages (all targets, warnings denied).

## CPU stress measurement

Intel Xeon Platinum 8370C @ 2.80 GHz, virtual environment reporting 9 available CPUs and 9.7 GiB RAM, Linux, Rust 1.101.0, optimized release, median of three trials. Synthetic instances, seed 42, distances 25/65/130 m, camera (0,15,0). Not a GPU render benchmark.

| Kind | Instances | Generate ms | Classify ms | Near / Mid / Far / Culled | Raw instance bytes |
|---|---:|---:|---:|---:|---:|
| Trees | 10,000 | 1.78 | 1.30 | 81 / 712 / 2496 / 6711 | 480000 |
| Trees | 100,000 | 26.77 | 35.78 | 80 / 708 / 2480 / 96732 | 4800000 |
| Trees | 1,000,000 | 58.39 | 43.43 | 81 / 712 / 2496 / 996711 | 48000000 |
| Grass | 10,000 | 0.28 | 0.21 | 3505 / 6495 / 0 / 0 | 480000 |
| Grass | 100,000 | 3.54 | 4.40 | 3480 / 31428 / 64812 / 280 | 4800000 |
| Grass | 1,000,000 | 65.45 | 46.13 | 3505 / 31412 / 110608 / 854475 | 48000000 |

Reproduce with `cargo run --release -p vegetation --example stress -- benchmarks/output/vegetation-cpu.csv`. These numbers exclude TIN scatter constraints, ECS transforms, instance upload, draw calls, GPU frame time and VRAM. A dedicated GPU run remains necessary for the 1080p 60 FPS gate.

Native scene adapter and visual demo are in progress.
