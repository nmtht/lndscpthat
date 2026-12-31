# First five sprints — Technology validation & vertical slice

**Итог на 30.12.2026:** пять спринтов реализованы как R&D-прототип в `first-five-sprints`; [проверенный интеграционный CI](https://github.com/nmtht/lndscpthat/actions/runs/52859050463) (34 теста, Linux/Windows/macOS ARM64). Rust + Bevy выбран по решению владельца, Unreal отложен. Аппаратные GPU-пороги, фотореализм и полноценные рабочие чертежи не подтверждены. Детали реализации и оставшийся backlog: [Sprint 5](SPRINT_05.md). Ниже исходный план, не утверждение о выполнении каждого исследовательского gate.

Плановая длительность: 2 недели на спринт (10 недель), предположение для небольшой команды; объем пересматривается после первого спринта. Это R&D, не обещание коммерческого MVP.

## Sprint 1 — Foundation & Render Lab
**Goal:** запустить нативный редактор и воспроизводимый графический benchmark.
- [ ] Cargo workspace, studio, render-core, render-3d; CI fmt/clippy/test/build.
- [ ] Камера orbit/fly/top, viewport, HDR/PBR, солнце, тени, IBL, tone mapping.
- [ ] Эталонный участок 1 га: рельеф, дорожка, вода как placeholder, деревья и трава; лицензированные ассеты.
- [ ] Та же сцена в UE5 с фиксированными камерами, временем суток и разрешением.
- [ ] Зафиксировать GPU/CPU/RAM, версии, драйвер, frame time, VRAM и скриншоты.
**Demo:** интерактивный проход по участку.
**Gate:** воспроизводимая сборка и сравнение; ADR-001 выбирает Rust renderer либо UE5 frontend, либо ограниченный дополнительный spike.

## Sprint 2 — CAD & Spatial Core

В Sprint 2 включены [три пространства одного проекта](adr/002-spaces.md). Первый срез и проверки описаны в [лаборатории](SPRINT_02.md).

**Goal:** точная редактируемая модель, независимая от рендера.
- [ ] Project entities, stable IDs, f64, units/CRS metadata, local origin.
- [ ] Point/polyline/arc/polygon, snapping, selection, transform, undo/redo.
- [ ] Триангуляция, контуры, площади, проверка самопересечений.
- [ ] Синхронный top/3D viewport, picking, render deltas.
- [ ] Сохранение/загрузка версионированного проекта; DXF subset spike.
**Demo:** нарисовать контур и дорожку, изменить, отменить, сохранить, открыть.
**Gate:** тесты на большие координаты, round-trip и вырожденные случаи; целевой допуск 1 мм для контролируемых локальных fixtures, не гарантия геодезической точности.

**Визуальный шаг Sprint 2:** [ADR-003](adr/003-casual-workspaces.md) вводит три нативных рабочих пространства одного документа, граф идей, свободный план Concept и явное разворачивание отдельных Detail-объектов. Схема 6 хранит provenance; 3D-asset library, генеративные паттерны и полноразмерный редактор Detail остаются последующими задачами.

## Sprint 3 — Terrain & Vegetation
**Goal:** визуально убедительный живой участок.
- [ ] TIN из точек/линий, редактирование высот, slope overlay, terrain material blending.
- [ ] Дорожка из оси и ширины, привязка к поверхности.
- [ ] Instanced trees/grass, deterministic scatter, density masks, LOD/culling, wind.
- [ ] PBR foliage, контактные тени, улучшение AA и экспозиции.
- [ ] Stress tests 10k/100k/1M instances, отдельно деревья и трава; фиксировать качество LOD.
**Demo:** изменение рельефа и плотности посадок в 3D.
**Gate:** отчет производительности; цель 60 FPS при 1080p на согласованной машине для основной сцены, 1M — исследовательский stress target, не обязательный результат.

## Sprint 4 — Procedural Graph & Design Tools
**Goal:** доказать реактивное проектирование в духе TouchDesigner.
- [ ] Typed DAG, cycle validation, dirty propagation, cache, cancellation, seeds.
- [ ] Nodes: SiteBoundary, Terrain, Path, Offset, DensityField, Scatter, PlantSet.
- [ ] Node editor, inspector, direct manipulation, manual overrides.
- [ ] GPU field preview; CPU validation перед записью точной геометрии.
- [ ] Тесты повторяемости и частичного пересчета.
**Demo:** перемещение дорожки обновляет покрытие и исключает растения из ее контура.
**Gate:** отсутствие stale outputs, воспроизводимый результат; целевой preview p95 ≤100 мс на заранее определенной небольшой операции, тяжелые задачи асинхронны.

## Sprint 5 — Integrated Landscape Prototype
**Goal:** один связный проект, не набор лабораторий.
- [ ] Импорт простого DXF/CSV участка с явными единицами и CRS.
- [ ] Рельеф, дорожки, покрытия, посадки; концептуальный, реалистичный и технический режимы.
- [ ] План с масштабом, легендой, размерами; ведомость площадей и растений.
- [ ] PDF/DXF subset и CSV export; сверка с моделью.
- [ ] Save/reopen, undo/redo, regression tests, packaged build, demo recording.
**Demo:** исходные данные → редактируемая концепция → план и ведомость → экспорт.
**Gate:** повторяемый сценарий без ручной правки экспортов; проверка геометрии и ведомостей, визуальный review, backlog следующего этапа.

## Common definition of done
Работающий код, review, CI green, тесты критических операций, документация, измерения на одной эталонной машине, лицензии ассетов, известные ограничения. Бюджет 60 FPS = 16.7 ms/frame; измерять median/p95 после прогрева. Сравнивать визуальное качество по освещению, листве, теням, стабильности движения и материалам, а не одному FPS.

## Out of scope
Полноценные DWG/IFC, нормативный дренаж, инженерные сети, multi-user, AI, marketplace, production-ready рабочая документация. Их архитектурные границы учитываются, реализация позже.
