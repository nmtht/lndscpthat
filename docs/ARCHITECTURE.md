# Architecture

## Invariants
1. Project model — единственный источник истины: стабильные ID, единицы SI, CRS, версии схемы, транзакции, undo/redo.
2. CPU f64 хранит кривые, контуры, TIN и семантические объекты; GPU meshes, LOD, поля и ECS — производные кэши. Точность определяется тестами и допусками, а не только типом числа.
3. Typed DAG: порты с единицами и типами, проверка циклов, dirty propagation, отмена вычислений, детерминированные seed, явные ручные overrides. GPU-превью не является инженерным результатом без проверки.
4. Renderer получает snapshots/deltas; проектное ядро не импортирует Bevy. Все изменения проходят через команды.
5. Векторный план и печать не зависят от растрового 3D-кадра. Геодезические координаты преобразуются в локальные относительно камеры/участка.
6. Импорт сохраняет CRS, единицы, происхождение и предупреждения; обмен со смежниками через версионированные ссылки и отчеты о коллизиях.

## Proposed stack
Rust stable + Cargo; Bevy/wgpu/WGSL (проверить совместимость версий), egui с собственной дизайн-системой, Vello/lyon для 2D (проверить интеграцию), geo/i_overlay/kurbo/spade/rstar для геометрии, GDAL/PROJ для GIS, serde + SQLite/rusqlite для хранения. OpenCascade, ODA DWG SDK, Python/PyO3, Wasmtime — позднее, после проверки необходимости и лицензий. DXF, GeoPackage, LandXML, IFC, PDF, CSV — по этапам, не обещание полной поддержки.

## Target workspace
```text
apps/studio/          # desktop shell, tools, viewport
crates/project/       # entities, commands, history, persistence boundary
crates/geometry/      # curves, polygons, topology, tessellation
crates/spatial/       # CRS, indices, queries
crates/terrain/       # TIN, grading, profiles
crates/procedural/    # typed graph and scheduler
crates/fields/        # scalar/vector fields and masks
crates/vegetation/    # species, placement, growth
crates/render-core/   # render snapshots and contracts
crates/render-3d/     # PBR, shadows, terrain, vegetation
crates/render-2d/     # vector plans and overlays
crates/gpu-compute/   # WGSL kernels
crates/ui/            # design system and panels
crates/io/            # CAD/GIS interchange
crates/documentation/ # sheets, schedules, quantities
crates/storage/       # project packages and migrations
shaders/
assets/
labs/
benchmarks/
tests/
docs/adr/
```
Создавать Cargo crates только при появлении реальной ответственности; не генерировать десятки пустых пакетов. Первые модули: project, geometry, render-core, render-3d, studio. Остальные — по мере вертикальных срезов.

## Rendering
PBR/HDR, tone mapping, IBL, shadows, AO, anti-aliasing; terrain chunks, instancing, GPU culling, LOD/impostors, wind, seasonal materials. Затем water, atmosphere, GI и художественные режимы. Не копировать весь UE5. Сравнить одну сцену в UE5 и Rust-кандидате, включая изменение геометрии и выбор объектов. При провале графического gate рассмотреть UE5 frontend через C ABI, сохранив Rust core.

## Quality
CI: fmt, clippy, tests, build; fixtures для геометрии, golden images с допусками, GPU benchmarks на фиксированном железе. ADR фиксирует решение, альтернативы, последствия. Лицензии кода и ассетов проверяются до включения. Windows как предварительная первая платформа; macOS/Linux после проверки GPU backend.
