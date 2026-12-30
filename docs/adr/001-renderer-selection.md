# ADR-001: Renderer selection

**Status: provisional / gate open.**

Context: Sprint 1 tests native Rust rendering against UE5 as a visual standard. Both renderers must use the same scene, cameras and comparison conditions. Project data must remain independent of the renderer.

## Experiment

Bevy 0.20.1 / wgpu is the first adapter, pinned by Cargo.lock. `render-core` provides renderer-neutral fixture meshes; `render-3d` consumes them; `studio` is the application shell. Runtime graphics configurable through CLI; glTF export allows import to the second renderer. All fixture geometry is procedural, no downloaded art assets.

## Alternatives

- Retain Rust renderer if acceptable visuals, responsiveness and native editor integration are demonstrated.
- UE5 frontend with Rust core if its visual advantage materially exceeds integration and distribution cost.
- Limited additional spike if the comparison is inconclusive.

## Evidence to collect

| Test | Rust | UE5 |
|---|---|---|
| Reproducible build | See CI and sprint report | Not run |
| Camera captures | See sprint report | Not run |
| Desktop orbit/fly/top, user input | Not verified on target Windows | Not run |
| Hardware p50/p95 CPU & GPU | Not measured | Not measured |
| VRAM | Not measured | Not measured |
| Quality review on same machine | Pending | Pending |

Decision deferred: no unconditional claim of renderer selection. Complete the cross-engine measurement or record an explicit bounded follow-up spike before moving through the gate.
