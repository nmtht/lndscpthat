# P3 independent acceptance (E)

These scripts do not implement the generator. They exercise its actual public
Project API and check its persisted GeometryV2 authors, footprints, topology
and rendered mesh separately from the generator's own validity predicates.

* Sources: immutable P0 A/B/C reference projects; source SHA-256 and size fixed
  in `reference.json`. C retains all actual terrain samples and breaklines.
* Explicit test author assumptions: added A hole and no-go; existing B/C
  exclusions by owner ID; actual plants protected using conservative mature
  crown radius; existing paths retained as protected, including selected
  guide paths. Entrances moved *before first evaluation* off old protected
  corridors, and independently certified to belong to one free component
  after 2.5 m width plus 0.5 m clearance erosion. Existing B overlap between
  old path and mature crown is recorded separately; it is not counted as new.
* 20 baseline seeds × three sites, cycling Bioflow/Green Rooms/Radial (three
  actual different recipes). Six extra same-seed cross-style comparisons (seed 42 all three styles),
  repeated exact same seed/source digest, and one impossible across-site
  barrier fixture. No successful result can bypass
  independent GEOS tests; explicit rejected outcomes are retained, not counted
  as success. Require one pairwise-distinct valid triplet, one each recipe,
  per site: route union symmetric difference ≥5% of smaller path area,
  **or** internal subdivision boundary buffer difference ≥10% with actual
  unlabelled zone partition correspondence loss ≥10% (no mere recolor).
* Schema13 → 16 → 17 explicit copied bytes and receipts; P2 original invariants.
  Actual existing/candidate persisted source records; candidate GeometryV2
  raw author curves, actual flattened samples/footprint, actual partition faces
  and native graph. GEOS uses f64 and never reconstructs from render pixels.
  Native generated-only node-ID BFS (not merely intersecting lines), and
  independent longitudinal percent-grade along actual TIN triangle crossings.
  Requires 0 invalid accepted outputs, 0 orphan paths/required entrances,
  clearances within 1 mm, pair overlap ≤0.0001 m², outside ≤0.001 m², canonical
  area tolerance max(1e-4 m², 1e-6 relative).
* Transaction witnesses are separate actual saved JSON files: cancel and stale
  after recipe edit, apply one of three alternatives, one Undo/Redo, reopen and
  variant immutability, successful regeneration with pinned and separately
  manually edited actual region hole and material author; local strict
  partial refusal and positive A inset 1m. The initial supplemental 2m
  inset disconnected required gates at full-width erosion (independent GEOS
  proof), so only this auxiliary positive mask was corrected to connected
  1m inset; all original 60 baseline fixtures and constraints unchanged. Undo ignores monotonic allocator counters
  only, never authors/geometry/records/graph.
* Native no-args UI scenario and human visual gate are separate, mandatory;
  this script does **not** represent software-rendered screenshots as a
  hardware performance claim.

## Run on an exact integrated tree

Python 3 with NumPy and Shapely 2.1 (independent environment used GEOS 3.13.1).
The QA exporter is a normal Cargo example linked to the integrated model.
Choose a new output folder on each run (raw source projects never overwritten).
Each completed native row is preserved separately, progress.json updates after
completion, and actual.json is the final index. For targeted debugging only,
add --case A (repeat for multiple sites), --subset, or --baseline-only; targeted
outputs are explicitly incomplete and are NOT final acceptance. Optimized
CPU runs may use cargo run --release; phase timings are not UI/GPU FPS.

```sh
python -B -m unittest discover -s tests/p3 -p test_oracle.py
cargo run --locked -p project --example p3_diagnostic -- tests/p3/reference.json tests/p0 /tmp/p3-actual-subset --subset
python -B tests/p3/check_runs.py --actual /tmp/p3-actual-subset/actual.json --subset > /tmp/p3-subset-review.json

cargo run --locked -p project --example p3_diagnostic -- tests/p3/reference.json tests/p0 /tmp/p3-actual-full
python -B tests/p3/check_runs.py --actual /tmp/p3-actual-full/actual.json > /tmp/p3-full-review.json
```

The six unit tests of the checker itself are sensitivity checks on deliberately
constructed data and independently frozen source fixture assumptions; they are
**not** positive product acceptance, which requires real exported output.
