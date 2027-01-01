# Grove ground material

Three small derived texture maps from [Forest Ground 01](https://polyhaven.com/a/forrest_ground_01), photography and material by **Rob Tuytel**, distributed under [Poly Haven's CC0 licence](https://polyhaven.com/license). Downloaded from the API listed on the asset page. Source 1K JPEGs, maps: Diffuse, Normal GL and ARM. Converted to 512 × 512 PNG, colour contrast normalized on diffuse and quantized to 64 levels/channel; mipmaps generated in Rust at load. Embedded in the executable to make the tech demo self-contained. No additional licence restriction is imposed by these texture maps.

## Scanned ferns

[Poly Haven Fern 02](https://polyhaven.com/a/fern_02), modelling by **Rico Cilliers**, scanning by **Rob Tuytel**, CC0. Source GLTF four local mesh primitives and accompanying 1K maps; mesh POSITION, NORMAL, TEXCOORD_0 and indices repacked losslessly to little-endian arrays, original positions remain local to each clump. Textures resized to 512 × 512 and RGB quantized to 64 levels/channel; original separate Alpha map merged into diffuse. The PNG files and meshbin are embedded in the binary. Alpha-coverage-preserving mipmaps are generated at load time. No additional licence restriction is imposed by these assets.

## Evergreen context twig

[Poly Haven Fir Tree 01](https://polyhaven.com/a/fir_tree_01), modelling by Rico Cilliers, photography by Rob Tuytel, CC0. Only the small branch atlas's central photographed twig uses source imagery; no high-poly fir model is included. Source 1K Twig Diffuse and Twig Alpha maps are combined, cropped to (307,403)–(668,807), flipped vertically and resized to 256 × 256 PNG. Each surrounding fir is a lightweight irregular procedural trunk and set of alpha-tested twig cards using that image. No additional licence restriction is imposed.

## Project vegetation polish (photographic maps only)

- [Shrub 02](https://polyhaven.com/a/shrub_02), modelling/scanning by Rico Cilliers,
  [CC0](https://polyhaven.com/license). Source 1K Diffuse JPEG and Alpha PNG,
  isolated photographed leaf rectangle (165,300)–(326,866), transparent
  padding clipped, rotated vertically for renderer UV convention and resized
  to 256²; partially desaturated to allow illustrative seasonal tint.
  No shrub model copied; native deterministic stems, folded leaves and
  project record dimensions are retained.
- [Grass Medium 01](https://polyhaven.com/a/grass_medium_01), Rico Cilliers
  (modelling), Rob Tuytel (photography), CC0. Four photographed clump
  crops from original 1K Diffuse JPEG and Alpha PNG, clipped, flipped,
  resized into a 512² RGBA atlas with eight-pixel safe margins; RGB-only
  midtone grade and nearest opaque foliage-colour padding preserve chroma
  under minification, original cutout alpha remains unchanged. Native
  grass fields sample the same authored points and use crossed, bent cards.
  The source mesh is not included.
- [Pine Bark](https://polyhaven.com/a/pine_bark), CC0. Source 1K Diffuse,
  Normal GL and ARM JPEGs resized to 512² RGB PNG and quantized in steps
  of 4 levels per channel. Used as illustrative woody surface, not a claim
  that all generic shrubs or conifers are this botanical species.

All assets were fetched through the official Poly Haven files API; source
file checksums were verified against its metadata. The derived maps are
embedded; foliage cutouts use alpha-coverage-preserving mipmaps. No
additional licence restriction is imposed.

Verified source MD5 values from the official files API (1K maps):

| Asset | Map / format | MD5 |
|---|---|---|
| shrub_02 | Diffuse JPEG | `3f4ae281928de030c7d4e41ad5b88a8b` |
| shrub_02 | Alpha PNG | `64a1f609d80ea076b43412498a3d2db5` |
| grass_medium_01 | Diffuse JPEG | `6b18ed50d776fd20c1304d9994bd764e` |
| grass_medium_01 | Alpha PNG | `6b5b251ef1ca9a69ab9f49def66d758a` |
| pine_bark | Diffuse JPEG | `7bb38cccfc647aeaf2f5b6488c815e75` |
| pine_bark | Normal GL JPEG | `7b971070fc986e517b5d2795cec0f4e0` |
| pine_bark | ARM JPEG | `8f47278dc2643509cd1f9d9268214097` |
