# Sprint 1 — Render Lab

## Запуск

Rust 1.97.1+ (проверенная версия 1.101.0). Bevy 0.20.1 закреплён в Cargo.lock; этот выбор только для экспериментального frontend. Из корня репозитория:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --workspace
cargo run --locked -p studio
```

Окно 1920×1080. `1` orbit, `2` fly, `3` orthographic top. `R` возвращает исходную позицию текущей камеры. Правая кнопка мыши + движение — поворот; колесо — zoom в orbit/top; WASD навигация, Q/E вертикаль в перспективе, Shift ускоряет fly. F12 сохраняет текущий вид в `benchmarks/output/interactive.png`. Нормальный режим использует атмосферу, IBL и ACES; `--no-atmosphere` — диагностическая упрощённая графика, не сопоставимый production preset.

## Reference fixture v1

Участок 100×100 м, локальная система Y-up, шесть мешей (terrain, path, water placeholder, trunks, foliage, grass), детерминированная геометрия растений. Все объекты сгенерированы программно, сторонние модели/текстуры отсутствуют. Меши CPU f32 — только производные данные renderer lab, не точная CAD-модель; проектное ядро f64 появится в спринте 2. Графический тест использует пакетные статические меши, не моделирует инженерный рельеф, гидрологию, рост растений или LOD. Точные значения ширины/площади для документации здесь не заявлены.

## Воспроизводимый capture

На одной и той же эталонной машине, с фиксированным питанием/драйвером и разрешением:

```sh
cargo run --release --locked -p studio -- --benchmark 1 --output benchmarks/output/rust
cargo run --release --locked -p studio -- --benchmark 2 --output benchmarks/output/rust
cargo run --release --locked -p studio -- --benchmark 3 --output benchmarks/output/rust
cargo run --locked -p render-core --example export_reference -- benchmarks/output/reference
```

Benchmark отключает vsync, HUD и ввод камеры; 180 кадров прогрева, 600 отсчётов. Для автоматизированной проверки без окна передай `--headless`; меняй `--warmup N` / `--samples N` для диагностического smoke test. Не сравнивать headless/CPU smoke с интерактивным hardware benchmark. Используй новый каталог вывода для каждого прогона. CSV измеряет интервалы кадров по настенным часам (`wall_ms`), не GPU time. Для GPU clock и VRAM нужны profiler/OS GPU telemetry, и результаты записываются отдельно. PNG — захват рендера, не сгенерированная иллюстрация.

## UE5 comparison — ручной этап, пока не выполнен

1. Экспорт выше создаёт `reference.gltf`, `reference.bin` и `benchmark.json`, включая те же шесть мешей, материалы PBR и три одинаковых camera nodes. Импортируй glTF через Interchange в пустой уровень UE5, сохрани метры → сантиметры (контрольный размер площадки 10 000×10 000 см) и проверь ориентацию. Если импортёр не создаёт camera actors, используй матрицы camera nodes/manifest с официальным преобразованием координат импортёра. Не угадывай отражение осей.
2. На камерах 1–2: вертикальный FOV 50°, aspect 16:9; камера 3: ортографическая высота 115 м (ширина 204,44 м при 16:9). Источник солнца [-0.75, 0.8, 0.55] относительно начала координат; Rust использует raw sunlight 130 000 lux и физическую атмосферу, EV100 13, ACES fitted. Подбери соответствующие UE direction/sky atmosphere/skylight и фиксированную экспозицию, отключи автоэкспозицию. Отметь различия реализаций; это не гарантия одинакового света.
3. Для обоих движков сначала сопоставимый baseline без DLSS/FSR/upscaling и динамического разрешения, затем отдельный quality preset. Зафиксируй настройки AA/теней/Lumen/Nanite, версию движка и рендера. Не сравнивай debug Rust с packaged release UE.
4. 1920×1080, одинаковые камеры и прогрев. Сохрани изображения/видео, raw wall intervals, CPU/GPU timing (например, GPU profiler в UE), VRAM, GPU/CPU/RAM и driver. Сравни освещение, тени, листву, материалы и стабильность движения, затем median/p95. 16,7 ms — ориентир 60 FPS, не достигнутый результат.
5. Впиши реальные результаты в `docs/adr/001-renderer-selection.md` и реши gate. UE5, hardware GPU и интерактивная desktop-проверка не проверяются автоматически в текущей облачной среде.
