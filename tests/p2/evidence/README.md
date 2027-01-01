# P2 independent actual-output evidence

These three JSON files are independent GEOS comparisons of real Rust diagnostic output, not synthetic substitutes for native UI acceptance. Reference: `../reference.json` SHA-256 `ba44f825c6412cd097b5d8bdb741074c8f6466aacf733ab6eb251a34f3224fcb`; Shapely 2.1.2 / GEOS 3.13.1, Python 3.13, NumPy 2.3.5. Reproduction commands and normalized schemas in [the oracle README](../README.md). No user project or physical GPU measurement included.

| Diagnostic | Actual output SHA-256 | Independent report SHA-256 | Scope |
|---|---|---|---|
| `geometry::v2` A (pure) | `adab0be1c6a213c5f69a487bf17ff319c40fd4c3f2e0704dd8673afe2ff5c9b6` | `4fe175de3ba95d563b749f4ee08d9e71c2a1b963ab3f341cff0e145abaede4ec` | 25 positive + 9 invalid PASS; 3 TIN not run by A |
| `project::geometry_v2` B (final, including safe delete change) | `4e33e2bcec415119c9b356c0bcca974ec2a888c100f3bf5c5351c7581356b6cf` | `6ef390d4cb21351c11fdd1d4239fb4d8c27e857f5b17e86209c4155f0b4c5824` | 33 PASS, 4 explicit bounded unsupported, 0 FAIL |
| Studio `DrapedFootprint` C f64 TIN export | `74b107bdb6743d4d5b6c3d2ca8c1047d51b5c96565d255bfbd176ee646d79f43` | `463271a912f95985939a55519b4f02adef01411ecf460480b9d4f41f2c06a1f0` | 3 terrain PASS; non-terrain cases not run by C |

A was compiled from exact pure kernel source (agent d08350b, unchanged on integration). The final B diagnostic after the unequal-width Y correction and safe deletion implementation was rerun from integrated source; its entire output was byte-identical to the independent corrected report input. The first independent B run correctly failed the Y case; the implementation was corrected, not the oracle/tolerances. C fixture exports actual f64 clip triangles with visual lift 0.025m before local f32 rendering. Test data synthetic and source P0 copies untouched. Native editor/UI and three-OS CI are separate gates; report counts above do not prove physical FPS or commercial CAD equivalence.
