# Actual frozen composition portability witness

`actual-frozen-variants.lndscp.json` is the exact, unedited **actual native project-model** save/reopen artifact from independent P3 QA fixture A (synthetic P0 flat-junction site). It is not a hand-authored approximation or a UI screenshot; the separate real GUI acceptance is outside this witness.

- Origin: optimized independent `p3_diagnostic` model transaction `final-full-v2/A-tx-reopened.json`.
- Exact diagnostic source: `79a5fa783a395bb357ecf7b018136e9fe1b99323`; optimized diagnostic executable SHA-256 `c8cca18515ffffde1606835b38c0cd6524665656b7acacfc4388a5b8b84bf33b`.
- Exact raw bytes: **1,967,346**; SHA-256 `caa817f7faef02b14bb4017f5716871f76829e6388bb4a9f5d631f1e530bdefc`. Actual transaction after/redo/reopened files have the same SHA-256. Preserve raw LF and no trailing newline (repository `-text` attributes).
- Schema 17 composition #1 on actual native boundary #3; selected variant #1, with three saved immutable alternatives:

| ID | Style | Seed | Outputs | Frozen result SHA-256 |
|---|---|---:|---:|---|
| 1 | Bioflow | 42 | 30 | `7c379fbdd31b251f20197a1953e2c3c7ab6ef3e761eb56476e28d0aec4da84ab` |
| 2 | Green Rooms | 43 | 28 | `a8d9ea0941c2589f8921d768c7da7ff520d3c9a26b0c3d5dce390a7c81913195` |
| 3 | Radial | 44 | 11 | `2b9b510b3052c3fed9b57946ed417660011ae8d03c9d2a5c9f7747439c0310d2` |

All three use actual source digest `2027e254d3f77f338c746ef36a34b99673ad8fdcba5eb9a5219f5a8275f8170d`, but distinct graph/style/seed input digests. The selected composition owns 30 actual path/region records (odd IDs 27–85); its canonical path network contains 41 nodes, 34 edges and 20 material faces, including existing source paths. No A or B/C procedural regeneration is required to open this saved result.

The `actual_frozen_v17_portable_readonly_roundtrip` project test checks raw fixture SHA, exact whole-project byte roundtrip, all recipe/result/ownership IDs and selected actual path/region geometry. CI on Linux/Windows/macOS verifies read portability of this exact Linux-generated snapshot, **not** identical fresh-generation floating-point bytes across operating systems. The existing P2 topology hydration verifies saved canonical topology, but the P3 evaluator is never invoked in this test.
