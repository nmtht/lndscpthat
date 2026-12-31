# LNDSCPTHAT

**Procedural landscape architecture studio — from concept to construction.**

LNDSCPTHAT — самостоятельная desktop-среда для ландшафтной архитектуры, объединяющая выразительную графику уровня современных игровых движков, точное пространственное моделирование, процедурные инструменты и выпуск рабочей документации.

Статус: pre-alpha / technology validation. В ветке first-five-sprints реализован единый вертикальный прототип; не готовая коммерческая BIM/CAD-система.

## Стартовый вид • Betula pendula

`cargo run --locked --release -p studio` открывает одну поверхность и процедурную берёзу. ПКМ вращает камеру, колесо меняет масштаб, Tab скрывает панели. Для снимка без окна с графическим адаптером добавьте `-- --birch-shot`. Команда записывает birch.png в текущем каталоге.

![Кадр из Bevy с панелями](docs/birch.png)

Время управляет положением солнца по условной дневной дуге. Пресеты погоды меняют облачность и туман. HDRI регулирует освещение от синтетической карты неба RGBA16F. Радиус AO задаётся в метрах, ноль отключает SSAO. Для коры и грунта генерируются карты цвета, нормалей и ORM 256 × 256. Загрузка внешних HDR, объёмные облака и осадки пока не реализованы.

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

Прежний [Render Lab](benchmarks/README.md) доступен через параметры бенчмарка.

Лицензия продукта пока не определена.
