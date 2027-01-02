//! Project-local asset browser. The illustrations are intentionally schematic:
//! every action targets a real catalog card or a real project object.
use super::*;
use crate::spaces::asset_editor::{self as lib, Category, Choice, Edit, Field, Row, Thumb};

fn action(edit: Edit) -> Action {
    Action::Library(edit)
}

fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() > limit {
        format!(
            "{}…",
            text.chars()
                .take(limit.saturating_sub(1))
                .collect::<String>()
        )
    } else {
        text.into()
    }
}

fn limit(width: f32, font: f32) -> usize {
    (width / (0.56 * font)).max(1.) as usize
}

fn full_edit(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    title: &str,
    edit: Edit,
    active: bool,
) {
    p.button(parent, 14., y, w - 28., 33., title, action(edit), active);
}

/// Small monochrome silhouettes instead of fabricated product photographs.
fn thumb(p: &mut Painter, parent: Entity, r: Rect, kind: Thumb) {
    let frame = p.panel(parent, r, BG, true);
    // Local 48×48 design units, scaled to the actual card.
    let sx = r.width() / 48.;
    let sy = r.height() / 48.;
    let v = |x: f32, y: f32| Vec2::new(x * sx, y * sy);
    let ink = Color::srgb(0.72, 0.72, 0.72);
    let muted = Color::srgb(0.35, 0.35, 0.35);
    let fill = Color::srgb(0.15, 0.15, 0.15);
    let line_w = 1.3 * sx.min(sy);
    match kind {
        Thumb::Birch => {
            p.line(frame, v(24., 42.), v(24., 14.), 2. * sx, ink);
            for (x, y, radius) in [
                (24., 11., 6.),
                (15., 19., 7.),
                (32., 18., 8.),
                (24., 25., 9.),
            ] {
                p.circle(frame, v(x, y), radius * sx.min(sy), fill, ink, line_w);
            }
        }
        Thumb::Spruce => {
            p.line(frame, v(24., 42.), v(24., 8.), 2. * sx, ink);
            for (y, spread) in [(7., 8.), (15., 13.), (24., 17.)] {
                let pts = [
                    v(24., y),
                    v(24. - spread, y + 15.),
                    v(24. + spread, y + 15.),
                ];
                p.outline(frame, &pts, true, line_w, ink);
            }
        }
        Thumb::Shrub => {
            for (x, y, radius) in [(13., 29., 8.), (24., 21., 11.), (34., 29., 8.)] {
                p.circle(frame, v(x, y), radius * sx.min(sy), fill, ink, line_w);
            }
            p.line(frame, v(8., 40.), v(40., 40.), line_w, muted);
        }
        Thumb::Fern => {
            for (tx, ty) in [(8., 18.), (12., 9.), (24., 5.), (36., 9.), (40., 18.)] {
                let base = v(24., 41.);
                let tip = v(tx, ty);
                p.line(frame, base, tip, line_w, ink);
                for i in 1..5 {
                    let t = i as f32 / 5.;
                    let a = base.lerp(tip, t);
                    let d = (tip - base).normalize_or_zero();
                    let perp = Vec2::new(-d.y, d.x) * ((1. - t) * 5. * sx);
                    let toward = d * 3. * sy;
                    p.line(frame, a, a + perp + toward, line_w, muted);
                    p.line(frame, a, a - perp + toward, line_w, muted);
                }
            }
        }
        Thumb::Stone | Thumb::Slab | Thumb::Deck => {
            let perimeter = [v(6., 8.), v(42., 8.), v(42., 40.), v(6., 40.)];
            p.outline(frame, &perimeter, true, line_w, ink);
            let rows = if kind == Thumb::Deck {
                5
            } else if kind == Thumb::Stone {
                4
            } else {
                2
            };
            for index in 1..rows {
                let y = 8. + 32. * index as f32 / rows as f32;
                p.line(frame, v(6., y), v(42., y), line_w, muted);
            }
            if kind != Thumb::Deck {
                let cols = if kind == Thumb::Stone { 3 } else { 2 };
                for row in 0..rows {
                    for col in 1..cols {
                        let shift = if kind == Thumb::Stone && row % 2 == 1 {
                            5.
                        } else {
                            0.
                        };
                        let x = 6. + 36. * col as f32 / cols as f32 + shift;
                        let y = 8. + 32. * row as f32 / rows as f32;
                        p.line(frame, v(x, y), v(x, y + 32. / rows as f32), line_w, muted);
                    }
                }
            }
        }
        Thumb::Gravel => {
            // Deterministic non-raster illustrative stipple.
            for i in 0..16 {
                let x = 7. + ((i * 13 + 5) % 34) as f32;
                let y = 7. + ((i * 19 + 7) % 34) as f32;
                p.circle(
                    frame,
                    v(x, y),
                    (1. + (i % 3) as f32 * 0.5) * sx.min(sy),
                    muted,
                    ink,
                    0.5,
                );
            }
        }
        Thumb::Bench => {
            p.line(frame, v(7., 16.), v(41., 16.), 5. * sy, ink);
            p.line(frame, v(7., 26.), v(41., 26.), 5. * sy, ink);
            for x in [12., 36.] {
                p.line(frame, v(x, 16.), v(x, 40.), 2. * sx, ink);
            }
            p.line(frame, v(7., 26.), v(12., 31.), line_w, muted);
            p.line(frame, v(41., 26.), v(36., 31.), line_w, muted);
        }
        Thumb::Lighting => {
            p.line(frame, v(24., 41.), v(24., 10.), 2. * sx, ink);
            p.line(frame, v(17., 41.), v(31., 41.), line_w, muted);
            p.line(frame, v(24., 10.), v(35., 10.), 2. * sy, ink);
            let hood = [v(33., 10.), v(40., 10.), v(42., 15.), v(31., 15.)];
            p.outline(frame, &hood, true, line_w, ink);
        }
        Thumb::Planter => {
            let top = [v(7., 16.), v(41., 16.), v(35., 39.), v(13., 39.)];
            p.outline(frame, &top, true, line_w, ink);
            p.line(frame, v(7., 20.), v(41., 20.), line_w, muted);
        }
        Thumb::Box => {
            let face = [v(9., 17.), v(24., 24.), v(24., 42.), v(9., 34.)];
            let top = [v(9., 17.), v(24., 9.), v(39., 17.), v(24., 24.)];
            let side = [v(24., 24.), v(39., 17.), v(39., 34.), v(24., 42.)];
            p.outline(frame, &face, true, line_w, ink);
            p.outline(frame, &top, true, line_w, ink);
            p.outline(frame, &side, true, line_w, muted);
        }
    }
}

fn card(p: &mut Painter, parent: Entity, w: f32, y: f32, row: &Row, selected: bool) {
    let r = bounds(14., y, w - 28., 63.);
    let card = p.panel(parent, r, if selected { ACTIVE } else { PANEL }, true);
    p.cmd.entity(card).insert((
        action(Edit::Choose(row.choice)),
        BorderColor::all(if selected {
            LIGHT
        } else {
            Color::srgb(0.27, 0.27, 0.27)
        }),
    ));
    thumb(p, card, bounds(8., 8., 46., 46.), row.thumb);
    let tw = r.width() - 70.;
    p.text(
        card,
        64.,
        7.,
        tw,
        21.,
        clip(&row.title, limit(tw, 14.)),
        14.,
        LIGHT,
    );
    p.text(
        card,
        64.,
        29.,
        tw,
        18.,
        clip(&row.subtitle, limit(tw, 12.)),
        12.,
        MUTE,
    );
    if row.builtin {
        p.text(card, 64., 44., tw, 15., "Шаблон", 11., MUTE);
    } else {
        p.text(card, 64., 44., tw, 15., "В проекте", 11., MUTE);
    }
}

fn search_field(p: &mut Painter, parent: Entity, s: &State, w: f32) {
    p.text(
        parent,
        14.,
        52.,
        w - 28.,
        24.,
        "Поиск по библиотеке",
        15.,
        LIGHT,
    );
    let f = p.panel(parent, bounds(14., 82., w - 28., 47.), BG, true);
    if let Some(edit) = &s.editing {
        p.text(
            f,
            10.,
            11.,
            w - 48.,
            30.,
            format!("{}|", edit.buffer),
            16.,
            LIGHT,
        );
    }
    full(p, parent, w, 142., "Найти", Action::ApplyText);
    full(p, parent, w, 184., "Отмена", Action::CancelText);
    p.text(
        parent,
        14.,
        233.,
        w - 28.,
        52.,
        "Введите часть названия. Пустой запрос показывает все карточки.",
        13.,
        MUTE,
    );
}

fn edit_field(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    id: EntityId,
    field: Field,
) {
    let m = &e.doc.model;
    let title = m.asset_catalog(id).map_or("Карточка МАФ", |entry| {
        entry.profile.name.as_str()
    });
    label(p, parent, w, 52., clip(title, limit(w - 28., 13.)));
    p.text(parent, 14., 77., w - 28., 24., field.label(), 16., LIGHT);
    let f = p.panel(parent, bounds(14., 109., w - 28., 123.), BG, true);
    if let Some(edit) = &s.editing {
        p.text(
            f,
            8.,
            8.,
            w - 44.,
            107.,
            format!("{}|", edit.buffer),
            16.,
            LIGHT,
        );
    }
    full(p, parent, w, 245., "Сохранить версию", Action::ApplyText);
    full(p, parent, w, 287., "Отмена", Action::CancelText);
    p.text(parent, 14., 335., w - 28., 74., if field.optional() {
        "Пустое поле — не задано. Ссылка хранится как сведения об источнике; файл не загружается автоматически."
    } else {
        "Новая версия карточки не меняет уже размещённые экземпляры. Размеры задаются в метрах."
    }, 13., MUTE);
}

fn edit_maf(p: &mut Painter, parent: Entity, w: f32, e: &Editor, id: EntityId) {
    let Some(entry) = e.doc.model.asset_catalog(id) else {
        return;
    };
    full_edit(p, parent, w, 51., "‹ К библиотеке", Edit::Back, false);
    p.text(
        parent,
        14.,
        94.,
        w - 28.,
        42.,
        entry.profile.name.clone(),
        17.,
        LIGHT,
    );
    label(
        p,
        parent,
        w,
        140.,
        format!(
            "{} · версия {}",
            entry.profile.category.label_ru(),
            entry.revision
        ),
    );
    let mut y = 168.;
    for field in Field::ALL {
        p.text(parent, 14., y, w - 28., 16., field.label(), 12., MUTE);
        let value = lib::asset_field(&entry.profile, field);
        let shown = if value.is_empty() {
            "—".into()
        } else {
            clip(&value, limit(w - 42., 13.))
        };
        p.button(
            parent,
            14.,
            y + 17.,
            w - 28.,
            31.,
            &shown,
            action(Edit::Field(field)),
            false,
        );
        y += 57.;
    }
    p.text(parent, 14., y + 4., w - 28., 74., "Метаданные введены автором проекта, не проверены. Привязка к файлу не импортирует внешнюю модель автоматически.", 13., MUTE);
}

fn card_kind(model: &Project, choice: Choice) -> Option<Category> {
    match choice {
        Choice::Plant(_) => Some(Category::Plants),
        Choice::Paving(_) => Some(Category::Surfaces),
        Choice::Maf(_) => Some(Category::Maf),
        Choice::Catalog(id) => match model.record(id)? {
            Artifact::PlantCatalog { .. } => Some(Category::Plants),
            Artifact::PavingCatalog { .. } | Artifact::MaterialCatalog { .. } => {
                Some(Category::Surfaces)
            }
            Artifact::AssetCatalog { .. } => Some(Category::Maf),
            _ => None,
        },
    }
}

fn apply_label(
    model: &Project,
    choice: Choice,
    selected: Option<EntityId>,
) -> Option<&'static str> {
    let record = model.record(selected?)?;
    let detail = card_kind(model, choice)?;
    let material_only = matches!(choice, Choice::Catalog(id) if matches!(model.record(id), Some(Artifact::MaterialCatalog{..})));
    match (detail, record) {
        (Category::Plants, Artifact::Symbol { .. }) => Some("Детализировать растение"),
        (Category::Plants, Artifact::Plant { .. }) => Some("Заменить карточку растения"),
        (Category::Surfaces, Artifact::Surface { .. }) if material_only => {
            Some("Применить к контуру")
        }
        (Category::Surfaces, Artifact::Surface { .. }) => Some("Детализировать контур"),
        (Category::Surfaces, Artifact::Paving { .. }) => Some("Применить к покрытию"),
        (Category::Maf, Artifact::ConceptAsset { .. } | Artifact::DetailedAsset { .. }) => {
            Some("Заменить карточку МАФ")
        }
        _ => None,
    }
}

fn chosen_controls(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    y: f32,
    row: &Row,
) -> f32 {
    let m = &e.doc.model;
    let selected = s.choice_record(e.doc.active);
    let mut y = y;
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        24.,
        clip(&row.title, limit(w - 28., 17.)),
        17.,
        LIGHT,
    );
    y += 28.;
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        33.,
        clip(&row.subtitle, limit(w - 28., 13.) * 2),
        13.,
        MUTE,
    );
    y += 37.;
    if let Some(kind) = card_kind(m, row.choice) {
        if matches!(kind, Category::Plants | Category::Maf) {
            full_edit(p, parent, w, y, "Разместить в сцене", Edit::Arm, true);
            y += 39.;
        }
        if let Some(title) = apply_label(m, row.choice, selected) {
            full_edit(p, parent, w, y, title, Edit::ApplySelected, true);
            y += 39.;
        } else if kind == Category::Surfaces {
            p.text(
                parent,
                14.,
                y,
                w - 28.,
                40.,
                "Выберите контур или покрытие в сцене, затем примените карточку.",
                13.,
                MUTE,
            );
            y += 46.;
        }
    }
    if row.builtin {
        full_edit(
            p,
            parent,
            w,
            y,
            "Добавить карточку в проект",
            Edit::AddBuiltin,
            false,
        );
    } else {
        full_edit(
            p,
            parent,
            w,
            y,
            "Редактировать карточку",
            Edit::CardDetails,
            false,
        );
    }
    y + 43.
}

pub(super) fn panel(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) {
    let m = &e.doc.model;
    let l = &s.library;
    p.text(parent, 14., 12., w - 105., 28., "Библиотека", 19., LIGHT);
    p.button(
        parent,
        w - 86.,
        10.,
        72.,
        30.,
        "Закрыть",
        action(Edit::Close),
        false,
    );
    if let Some(edit) = &s.editing {
        match edit.kind {
            TextKind::LibrarySearch => {
                search_field(p, parent, s, w);
                return;
            }
            TextKind::AssetField(id, f) => {
                edit_field(p, parent, e, s, w, id, f);
                return;
            }
            _ => {}
        }
    }
    if l.edit_card
        && let Some(id) = l.card()
        && m.asset_catalog(id).is_some()
    {
        edit_maf(p, parent, w, e, id);
        return;
    }
    let gap = 4.;
    let bw = (w - 28. - 2. * gap) / 3.;
    for (i, category) in [Category::Plants, Category::Surfaces, Category::Maf]
        .into_iter()
        .enumerate()
    {
        p.button(
            parent,
            14. + i as f32 * (bw + gap),
            51.,
            bw,
            31.,
            category.label(),
            action(Edit::Category(category)),
            l.category == category,
        );
    }
    let search = if l.query.is_empty() {
        "Поиск…".into()
    } else {
        format!("Поиск: {}", clip(&l.query, limit(w - 100., 14.)))
    };
    p.button(
        parent,
        14.,
        90.,
        w - 28.,
        33.,
        &search,
        action(Edit::Search),
        false,
    );
    let mut y = 134.;
    if let Some(id) = l.armed {
        let title =
            lib::row(m, Choice::Catalog(id)).map_or("Карточка".into(), |row| row.title);
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            42.,
            format!(
                "Размещение: {}. Щёлкните в сцене.",
                clip(&title, limit(w - 28., 14.))
            ),
            14.,
            LIGHT,
        );
        y += 46.;
        full_edit(p, parent, w, y, "Завершить размещение", Edit::Disarm, true);
        y += 45.;
    } else if let Some(row) = l.selected.and_then(|choice| lib::row(m, choice)) {
        y = chosen_controls(p, parent, e, s, w, y, &row);
    } else {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            42.,
            "Выберите карточку. Шаблоны условные; паспорта производителей не включены.",
            13.,
            MUTE,
        );
        y += 46.;
    }
    p.block(parent, 14., y, w - 28., 1., Color::srgb(0.23, 0.23, 0.23));
    y += 10.;
    let rows = lib::rows(m, l);
    label(
        p,
        parent,
        w,
        y,
        format!("{} · {}", l.category.label(), rows.len()),
    );
    y += 25.;
    if rows.is_empty() {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            47.,
            "Ничего не найдено. Измените запрос или категорию.",
            14.,
            MUTE,
        );
        return;
    }
    // Bounded native nodes even for large projects. Searching narrows the
    // entire actual library, not just the visible subset.
    let shown = 80;
    for row in rows.iter().take(shown) {
        card(p, parent, w, y, row, l.selected == Some(row.choice));
        y += 69.;
    }
    if rows.len() > shown {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            44.,
            "Показаны первые 80 карточек. Уточните запрос, чтобы найти остальные.",
            13.,
            MUTE,
        );
    }
}

pub(super) fn instance(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    y: f32,
    id: EntityId,
) -> f32 {
    if let Some(edit) = &s.editing
        && let TextKind::AssetInstanceSize(edit_id, index) = edit.kind
        && edit_id == id
    {
        let field = ["Ширина", "Глубина", "Высота"]
            .get(usize::from(index))
            .copied()
            .unwrap_or("Размер");
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            27.,
            format!("{field} экземпляра"),
            17.,
            LIGHT,
        );
        let box_node = p.panel(parent, bounds(14., y + 35., w - 28., 46.), BG, true);
        p.text(
            box_node,
            8.,
            10.,
            w - 44.,
            28.,
            format!("{}|", edit.buffer),
            16.,
            LIGHT,
        );
        full(p, parent, w, y + 94., "Применить размер", Action::ApplyText);
        full(p, parent, w, y + 136., "Отмена", Action::CancelText);
        p.text(
            parent,
            14.,
            y + 182.,
            w - 28.,
            52.,
            "Введите метры, сантиметры или миллиметры. Карточка и другие объекты не изменятся.",
            13.,
            MUTE,
        );
        return y + 240.;
    }
    let m = &e.doc.model;
    let (name, dims, yaw, pos, detail_id, revision) = match m.record(id) {
        Some(Artifact::ConceptAsset { asset }) => (
            m.asset_catalog(asset.catalog_id)
                .map_or("Условный МАФ", |entry| {
                    entry.profile.name.as_str()
                }),
            [Some(asset.width_m), Some(asset.depth_m), None],
            asset.yaw_deg,
            asset.position,
            m.asset_detail_for_concept(id).map(|(detail, _)| detail),
            None,
        ),
        Some(Artifact::DetailedAsset { asset }) => (
            asset.snapshot.name.as_str(),
            [
                Some(asset.width_m),
                Some(asset.depth_m),
                Some(asset.height_m),
            ],
            asset.yaw_deg,
            asset.position,
            Some(id),
            Some(asset.catalog_revision),
        ),
        _ => return y,
    };
    let mut y = y;
    p.text(parent, 14., y, w - 28., 38., name, 17., LIGHT);
    y += 43.;
    label(
        p,
        parent,
        w,
        y,
        match revision {
            Some(rev) => format!("Детальный объект · снимок v{rev}"),
            None => {
                if detail_id.is_some() {
                    "Замысел · детальный объект связан".into()
                } else {
                    "Условный объект · замысел".into()
                }
            }
        },
    );
    y += 24.;
    label(
        p,
        parent,
        w,
        y,
        format!("X {:.2}   Y {:.2} м", pos.x, pos.y),
    );
    y += 26.;
    label(p, parent, w, y, format!("Угол {:.1}°", yaw));
    y += 22.;
    let bw = (w - 34.) / 2.;
    p.button(
        parent,
        14.,
        y,
        bw,
        33.,
        "Повернуть влево",
        action(Edit::Rotate(id, -1)),
        false,
    );
    p.button(
        parent,
        20. + bw,
        y,
        bw,
        33.,
        "Повернуть вправо",
        action(Edit::Rotate(id, 1)),
        false,
    );
    y += 43.;
    for (i, (label, value)) in ["Ширина", "Глубина", "Высота"]
        .into_iter()
        .zip(dims)
        .enumerate()
    {
        if let Some(value) = value {
            p.text(parent, 14., y + 8., (w - 28.) * 0.47, 27., label, 13., MUTE);
            let x = 14. + (w - 28.) * 0.48;
            p.button(
                parent,
                x,
                y,
                w - 14. - x,
                32.,
                &format!("{value:.2} м"),
                action(Edit::InstanceSize(id, i as u8)),
                false,
            );
            y += 39.;
        }
    }
    if detail_id.is_none() {
        full_edit(
            p,
            parent,
            w,
            y,
            "Детализировать МАФ",
            Edit::DetailSelected,
            true,
        );
        y += 41.;
    }
    if m.pinned_asset(id).is_some() {
        full(
            p,
            parent,
            w,
            y,
            "Заменить из библиотеки",
            Action::AssetStudio(visual::asset_studio::Edit::Open),
        );
        full(
            p,
            parent,
            w,
            y + 42.,
            "Удалить детальный ассет",
            Action::AssetStudio(visual::asset_studio::Edit::Remove(id)),
        );
        y + 88.
    } else {
        full_edit(
            p,
            parent,
            w,
            y,
            "Открыть библиотеку МАФ",
            Edit::Open,
            s.library.open,
        );
        y + 44.
    }
}
