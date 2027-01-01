# landscapethat

**Единый участок Studio (L0–L2):** [сценарий DWG → топосъёмка → концепция → реальные растения и покрытия](docs/L0_L2_SITE_WORKFLOW.md).


**Procedural landscape architecture studio — from concept to construction.**

landscapethat — самостоятельная desktop-среда для ландшафтной архитектуры, объединяющая выразительную графику уровня современных игровых движков, точное пространственное моделирование, процедурные инструменты и выпуск рабочей документации.

Статус: pre-alpha / technology validation. В ветке first-five-sprints реализован единый вертикальный прототип; не готовая коммерческая BIM/CAD-система.

## Стартовый вид • общий проект

`cargo run --locked --release -p studio` открывает главный экран с новым и
недавними проектами. [Работа с файлами и редактор L4-R](docs/L4R_EDITOR_WORKFLOW.md). Для явного пути используйте
`-- --spaces garden.lndscp.json`. Реальные растения и покрытия проектируются в
«Детали»; кнопка «Участок» показывает их в общем 3D с HDR/PBR, погодой,
временем суток и сезонностью. Это [графический режим проекта](docs/PROJECT_GROVE.md),
а не отдельная роща.

## Графическая лаборатория • Grove

`cargo run --locked --release -p studio -- --grove` открывает технодемку 30 × 30 м:
берёзовая роща, травы, папоротники, кустарники, рельеф и тропа; HDR/PBR,
реальные ползунки времени суток, погоды и сезонности. ПКМ вращает камеру,
колесо меняет масштаб, WASD перемещает её центр, Tab скрывает панели.
F10 открывает сохраняемую вкладку качества графики; облака движутся по ветру,
осадки постепенно изменяют поверхность и создают рябь в лужах.

[Графическая лаборатория Sprint 1](docs/SPRINT_01_GROVE.md) — описание,
параметры, снимки, измерения и критерии дальнейшей графической доработки.
[Погода и качество графики](docs/GROVE_WEATHER_GRAPHICS.md) — движение облаков,
дождь, графические пресеты и воспроизводимые тесты.
Для снимка без окна: `-- --grove-shot summer grove-summer.png ground`.

## Product vision
- Единая модель участка: геоданные, рельеф, покрытия, посадки, вода, освещение, инженерные сети.
- Прямое редактирование и реактивный граф операций в духе TouchDesigner.
- Фотореалистичный, концептуальный, технический и аналитический режимы одной модели.
- Ассоциативные планы, разрезы, ведомости, объемы и обмен со смежниками.
- Сценарии сезонности, роста растений и эксплуатации.

## Technical direction
Rust, native desktop, local-first. Основная геометрия CPU/f64, графические представления GPU/f32 в локальных координатах. Для первых пяти спринтов выбран Rust + Bevy/wgpu/WGSL (ADR-001); Unreal Engine отложен. ECS не является источником проектных данных.

## Documentation
- [Architecture and repository structure](docs/ARCHITECTURE.md)
- [Development strategy](docs/ROADMAP.md)
- [First five sprints](docs/FIVE_SPRINTS.md)
- [Terrain & vegetation](docs/SPRINT_03.md)
- [Procedural graph](docs/SPRINT_04.md)
- [Integrated prototype and exports](docs/SPRINT_05.md)
- [Verified build and demo artifacts](https://github.com/nmtht/lndscpthat/actions/runs/52859050463)

## Development
[Integrated prototype / Sprint 5](docs/SPRINT_05.md): `cargo run --locked -p studio -- --integrated`.

[Три визуальных рабочих пространства](docs/SPRINT_02.md): `cargo run --locked -p studio -- --spaces project.lndscp.json`. Vision — доска идей, Concept — рисовать и размещать намерения, Detail — самостоятельные детализированные объекты. [UX и типы объектов](docs/adr/003-casual-workspaces.md). Точный CAD — дополнительный режим того же проекта; переходить после сохранения/закрытия текущего режима.

[CAD Lab / Sprint 2](docs/SPRINT_02.md): `cargo run --locked -p studio -- --cad project.lndscp.json`.

[Визуальный процедурный граф (L4)](docs/L4_DESIGN_GRAPH.md): реальные контуры, правила посадки и мощения, явный предпросмотр и обновление без потери ручных работ.
- [L4.1 — библиотека узоров зон и дорожек](docs/L41_PATTERNS.md): 14 алгоритмов, реальные редактируемые контуры и оси.
- [UX1 — нативный интерфейс Studio](docs/UX_SYSTEM.md): Inter, рабочие пространства, контекстные инструменты, поиск команд, прокрутка и режим фокуса.
- [L4.2 — биопоток](docs/L42_ORGANIC_FLOW.md): природные направленные кривые, ветвление, острова и воспроизводимые варианты.

[Каталоги и спецификации (L3)](docs/L3_CATALOGS.md): карточки растений и материалов, проектные конструкции, версии, применение и реальные количественные ведомости.

[Диагностика аппаратного GPU (Medium 1080p)](docs/GPU_BENCHMARK.md): отдельный тест реальной Detail-сцены, без изменения проекта.

Прежний [Render Lab](benchmarks/README.md) доступен через параметры бенчмарка.

Лицензия продукта пока не определена.
