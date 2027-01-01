# Geometry 2.0 dependencies

Existing pinned open-source geometry/overlay/triangulation packages reused by P2, no proprietary kernel or new licensed asset:

- `geo` 0.32.0, MIT or Apache-2.0, MIT option here. Exact source revision reported in the crate's `.cargo_vcs_info.json`: [240f203818c978a87f3fe3376aa5e4155caf6634](https://github.com/georust/geo/tree/240f203818c978a87f3fe3376aa5e4155caf6634). License from that exact revision.
- `i_overlay` 4.0.7, MIT, [a071220dfc6095edb82426b880a4019db3ea67b5](https://github.com/iShape-Rust/iOverlay/tree/a071220dfc6095edb82426b880a4019db3ea67b5). License from that exact revision.
- `earcutr` 0.5.0, ISC, [c1897dd01de3c3d3d43631b6d36d283969804321](https://github.com/frewsxcv/earcutr/tree/c1897dd01de3c3d3d43631b6d36d283969804321). License from the locked registry package.

The exact Rust registry checksums and dependency graph are in `Cargo.lock`.
