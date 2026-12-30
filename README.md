# LNDSCPTHAT

**Procedural landscape architecture studio — from concept to construction.**

LNDSCPTHAT — самостоятельная desktop-среда для ландшафтной архитектуры, объединяющая выразительную графику уровня современных игровых движков, точное пространственное моделирование, процедурные инструменты и выпуск рабочей документации.

Статус: pre-alpha / technology validation. В ветке first-five-sprints реализован единый вертикальный прототип; не готовая коммерческая BIM/CAD-система.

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

[CAD Lab / Sprint 2](docs/SPRINT_02.md): `cargo run --locked -p studio -- --cad project.lndscp.json`.

Первый этап — лаборатории рендеринга и геометрии, затем интегрированный вертикальный срез. Запуск: `cargo run --locked -p studio` (Rust 1.101.0 проверен локально). См. [Render Lab](benchmarks/README.md) для управления, headless-режима и протокола сравнения UE5. Связь с UrbanThat — через проверенные переиспользуемые модули, без обязательной зависимости от его репозитория.

Лицензия продукта пока не определена.
