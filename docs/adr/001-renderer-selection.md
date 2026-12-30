# ADR-001: Renderer selection

**Status: accepted for the current development stage (2026-12-30).**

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

## Decision (owner, 2026-12-30)

Proceed with Rust + Bevy as the selected frontend for the first five sprints. Defer Unreal Engine integration and comparison indefinitely for this stage. This is a product/implementation decision, not a claim that UE5 was benchmarked or that visual parity was demonstrated. Keep the CPU project model independent of Bevy and retain the reference glTF export, so a later comparison remains possible. Continue to Sprint 2. Hardware performance, input smoke tests and VRAM remain open validation work, not blockers to starting the CAD core.
