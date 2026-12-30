# Sprint 4 — Procedural graph

## Domain

The procedural crate owns stable node IDs, typed ports (boundary, terrain, path axis, draped surface, scalar density settings, plants), edge and graph validation, deterministic topological evaluation, source fingerprints by exact typed equality, dirty propagation and a transactional cache. PlantSet verifies site topology against the source path IDs; no conflicting output paths or missing exclusion geometry. All graph computation is derived from the project source records, including deterministic seeds. Node duplication, deletion of unused nodes and input rewiring are transactional; explicit manual overrides retain stable plant IDs and are persisted. A manual move must pass exact CPU terrain/boundary/slope/path validation before a model edit is committed. A removed plant stays removed when it reappears after a seed/density change.

Schema 3 adds the graph to site settings; version 1 (no site) and version 2 (default implicit graph) migrate. The same model edit/undo/redo handles graph topology and overrides. The graph engine returns new results only for the matching revision and publishes the cache only after success. The native graph view requests immutable source snapshots on a worker; superseded requests are cancelled, late outputs ignored, and stale render entities hidden while recomputing. Cooperative cancellation is checked between nodes and per scatter cell; TIN construction itself is not interruptible inside the dependency.

## Interactive native prototype

Run `cargo run -p studio -- --graph [project.json]`. The dock displays graph nodes with IDs, typed outputs and incoming IDs. Click a node (or Tab), I select input, C select compatible upstream, Enter connect. N duplicates a node, Delete removes an unused node. Selected Path: WASD shifts it in the source CAD model, comma/period changes width. Offset: comma/period sets sample step. DensityField: K/L changes seed; regular landscape density keys remain. Select a survey point then PlantSet, R removes nearest tree; U clears overrides. CPU validates every committed edit. Ctrl+S/Ctrl+O and undo/redo retain source and graph.

F toggles a GPU world-space approximate field preview: a WESL fragment shader evaluates polygon-boundary inclusion and distances to path segments with the current tree/grass density values; limit 32 boundary edges and 32 path segments. Does not account for every CPU slope/density-patch/seed/override rule and **must not** be used for exact geometry or quantities. Its role is fast visual feedback only. The dock is a compact node/port list inspector rather than a freeform draggable network canvas.

## Reproduction and latency

`cargo run --release -p project --example graph_bench`: 100×100 m reference, 441 survey points, one 3.2 m path. 5 warmup iterations, 30 measured alternating ±0.5 m path translation operations, including model validation, input snapshot and cached CPU evaluation (not GPU frame latency). Each recomputes 5 nodes and reuses 4; asserts plant exclusion and exact reproducibility in unit tests. Linux virtual Xeon Platinum 8370C @ 2.80 GHz, 9 available CPU, 9.7 GiB RAM, Rust 1.101.0: median 9.030 ms, p95 21.854 ms. Under 100 ms for this defined CPU operation; hardware/UI/GPU latency is not measured.

14 domain tests passed across procedural/vegetation/project, including cycle/type validation, transactional rewiring, dirty propagation (path vs seed), cancelled evaluation cannot install a result, override persistence and schema migrations. Strict Clippy passed those crates all targets.

`cargo run -p studio -- --graph-demo benchmarks/output/graph-demo.json` renders before/after moving the source path 5 m, verifies no plants inside the updated path, saves and reloads the project, and captures the actual GPU shader preview. Full workspace CI and visual review pending.
