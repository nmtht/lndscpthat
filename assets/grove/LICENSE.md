# Grove ground material

Three small derived texture maps from [Forest Ground 01](https://polyhaven.com/a/forrest_ground_01), photography and material by **Rob Tuytel**, distributed under [Poly Haven's CC0 licence](https://polyhaven.com/license). Downloaded from the API listed on the asset page. Source 1K JPEGs, maps: Diffuse, Normal GL and ARM. Converted to 512 × 512 PNG, colour contrast normalized on diffuse and quantized to 64 levels/channel; mipmaps generated in Rust at load. Embedded in the executable to make the tech demo self-contained. No additional licence restriction is imposed by these texture maps.

## Scanned ferns

[Poly Haven Fern 02](https://polyhaven.com/a/fern_02), modelling by **Rico Cilliers**, scanning by **Rob Tuytel**, CC0. Source GLTF four local mesh primitives and accompanying 1K maps; mesh POSITION, NORMAL, TEXCOORD_0 and indices repacked losslessly to little-endian arrays, original positions remain local to each clump. Textures resized to 512 × 512 and RGB quantized to 64 levels/channel; original separate Alpha map merged into diffuse. The PNG files and meshbin are embedded in the binary. Alpha-coverage-preserving mipmaps are generated at load time. No additional licence restriction is imposed by these assets.

## Evergreen context twig

[Poly Haven Fir Tree 01](https://polyhaven.com/a/fir_tree_01), modelling by Rico Cilliers, photography by Rob Tuytel, CC0. Only the small branch atlas's central photographed twig uses source imagery; no high-poly fir model is included. Source 1K Twig Diffuse and Twig Alpha maps are combined, cropped to (307,403)–(668,807), flipped vertically and resized to 256 × 256 PNG. Each surrounding fir is a lightweight irregular procedural trunk and set of alpha-tested twig cards using that image. No additional licence restriction is imposed.
