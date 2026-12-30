# LNDSCPTHAT

**Procedural landscape architecture studio — from concept to construction.**

LNDSCPTHAT — самостоятельная desktop-среда для ландшафтной архитектуры, объединяющая выразительную графику уровня современных игровых движков, точное пространственное моделирование, процедурные инструменты и выпуск рабочей документации.

Статус: pre-alpha / technology validation. Первый прототип Render Lab — в разработке; архитектурный gate ещё не закрыт.

## Product vision
- Единая модель участка: геоданные, рельеф, покрытия, посадки, вода, освещение, инженерные сети.
- Прямое редактирование и реактивный граф операций в духе TouchDesigner.
- Фотореалистичный, концептуальный, технический и аналитический режимы одной модели.
- Ассоциативные планы, разрезы, ведомости, объемы и обмен со смежниками.
- Сценарии сезонности, роста растений и эксплуатации.

## Technical direction
Rust, native desktop, local-first. Основная геометрия CPU/f64, графические представления GPU/f32 в локальных координатах. Bevy/wgpu/WGSL — стартовый кандидат, UE5 — эталон визуального качества и альтернативный frontend. Решение принимается после сравнительного прототипа. ECS не является источником проектных данных.

## Documentation
- [Architecture and repository structure](docs/ARCHITECTURE.md)
- [Development strategy](docs/ROADMAP.md)
- [First five sprints](docs/FIVE_SPRINTS.md)

## Development
[CAD Lab / Sprint 2](docs/SPRINT_02.md): `cargo run --locked -p studio -- --cad project.lndscp.json`.

Первый этап — лаборатории рендеринга и геометрии, затем интегрированный вертикальный срез. Запуск: `cargo run --locked -p studio` (Rust 1.101.0 проверен локально). См. [Render Lab](benchmarks/README.md) для управления, headless-режима и протокола сравнения UE5. Связь с UrbanThat — через проверенные переиспользуемые модули, без обязательной зависимости от его репозитория.

Лицензия продукта пока не определена.
