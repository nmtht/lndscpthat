# Sprint 5 — Integrated landscape prototype

The reference workflow is one source project, not a combination of unrelated labs. The source fixture is **synthetic**, 100×100 m in declared EPSG:32638 coordinates, with 441 survey points, one closed CAD boundary and a path axis.

## Run

Use Rust 1.101.0, or download the platform-specific executable ZIP from the green GitHub Actions run. The shipped executable is an unsigned development build; it may require OS-specific approval to run. The source fixtures and this guide are included in the CI artifacts.

```sh
cargo run --locked -p studio -- --integrated
cargo run --locked -p studio -- --import-site crates/project/fixtures/site.dxf crates/project/fixtures/survey.csv m m EPSG:32638 3.2 project.json
cargo run --locked -p studio -- --integrated project.json
cargo run --locked -p studio -- --export-site project.json output
cargo run --locked -p studio -- --integrated-demo benchmarks/output/integrated-demo.json
```

The two unit arguments specify source DXF and CSV units separately (`m` or `mm`). The declared CRS is shared by both files; no reprojection is performed. DXF must contain exactly one closed boundary and at least one path axis polyline. XYZ CSV must use the exact `x,y,z` header and decimal point. The path width is in metres. Additional supported CAD shapes are retained as source entities; skipped unsupported DXF entities become recorded warnings. Source file names, units, warnings and CRS are preserved; schema version 4 migrates v1–v3.

## Integrated editor

- 3 = conceptual flat-color composition; 4 = PBR realistic-mode preview; 5 = technical top view with simplified canopy symbols. These all derive from the same authoritative model, not separate files. The PBR representation is still schematic, not photorealistic foliage.
- Graph inspector: click/select Path, WASD translates by 1 m, comma/period changes width; changed outputs update automatically. Other controls in [Sprint 4](SPRINT_04.md). Click survey sample and use arrows to edit elevation; T/G and Y/H adjust planting densities.
- Ctrl/Cmd+S and +O save/open; Ctrl/Cmd+Z and +Y undo/redo; Ctrl/Cmd+E exports the current model to a sibling documentation directory. Exports never rely on the GPU preview.
- Headless scenario imports the DXF and CSV, captures conceptual composition, shifts path +5 m through the CAD command, verifies undo/redo, captures PBR and technical views, saves and reopens the model and exports the vector documents. CI verifies the saved source entity, exported record counts and quantities and creates a silent 12 s step recording from real captures and the rendered PDF.

## Output contract

- `plan.pdf`: A3 landscape, vector plan with exact model tree positions, symbolic canopy, north arrow, bounding dimensions, 1:500 fixture scale, graphic scale, legend, quantities. Print at 100%. Grass is quantified, not individually drawn on this sheet.
- `plan.dxf`: explicit metres, boundary/path axes, clipped paving polygons and tree points with layers. 2D ASCII subset only, not DWG or IFC. CRS lives in manifest.
- `quantities.csv`: site, union of path footprints clipped to boundary, remainder, path-axis length, planting counts. XY planimetric areas, not sloped surface area. Geo 0.32 BooleanOps (MIT OR Apache-2.0) avoids double counting overlap; regression checks 0.001 m² tolerance for repeated identical path union on fixture.
- `plants.csv`: every derived tree/grass instance, stable cell ID, world XY, elevation, scale.
- `manifest.json`: CRS, units, local origin, import warnings and provenance, quantities, printed scale.
- `integrated-demo.mp4`: silent sequence of model-generated captures and the rendered plan, not a synthetic rendering or real-time performance recording.

Local verification: 12 unit tests across project/documentation, strict Clippy all targets passed; imported fixture moved 5 m, save/open/undo/redo verified, export re-parsed, source and CSV/PDF/DXF validated. Poppler rendered/inspected one page A3 and extracted matching quantities: 10,000.00 m² site, 366.96 m² paving, 9,633.04 m² meadow, 114.68 m axis, 299 trees, 8,695 grass instances. Final verification: [CI run 52859050463](https://github.com/nmtht/lndscpthat/actions/runs/52859050463) on source commit `1c6b792067768fe5887ff43ce9d97e2310d1f33d`. All 34 workspace tests, strict lint, build and DXF/XYZ import/export passed for Linux x64, Windows x64, and macOS ARM64. Linux headless software Vulkan passed all three older demos plus the integrated conceptual / PBR / technical captures; the actual A3 PDF preview and 12 s silent H.264 recording were visually inspected. Actual saved project, CSV/DXF and manifest agreed: 8,994 unique plant records, clipped paving area 366.961110 m², scale 1:500. Artifacts include per-platform development builds, fixture and exported documents. Hardware GPU, signed installers and physical UI smoke tests remain open.

## Remaining research/backlog (not part of this prototype)

1. Hardware measurements: 1080p 60 FPS median/p95 frame time, VRAM and 1M-instance rendering on agreed GPU/OS; assess LOD transitions and foliage quality. CPU-only stress and Mesa screenshots are not hardware certification.
2. Professional CAD tools, curved paths, constrained grading, terrain/source boundary clipping, spatial indexes, DPI-aware inspector and graph canvas, multi-path UX, contour/level labels and full technical dimensioning.
3. Survey breakline import, GIS/CRS reproject, units/provenance warnings UI, robust complex DXF, external reference management, DWG/IFC later.
4. Production vegetation assets/species metadata, detailed materials/lighting, culling and chunked GPU instancing; licensed asset pipeline (all current tree/grass meshes procedural).
5. PDF multi-sheet/title blocks, symbols/species areas, sections, grading and quantity checking with specialists, signed/notarized platform packages and native input/GPU smoke tests.

This is a research vertical slice; no construction-ready deliverables or production performance guarantees.
