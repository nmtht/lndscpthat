//! Native contextual Detail inspector; one scene, one active draft and fixed footer.
#[path = "living_author_ui.rs"]
mod living_ui;
use super::*;
use crate::spaces::{
    detail_scene::TerrainView,
    visual::detail_author::{
        Discipline, EarthworkSummary, Edit, Field, GradeMode, MaterialTarget, Pick,
        PreviewCandidate,
    },
};
use hardscape::{ArrayIssue, LayPattern, LayoutKind, LayoutMetrics, StationPose};
use project::detail::{
    BaselineOrigin, ConstructionMaterial, ElevationReference, LayerRole, PlantingEnvelopeWarning,
    ScaleProvenance,
};
fn act(e: Edit) -> Action {
    Action::DetailAuthor(e)
}
fn cut(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!(
            "{}…",
            s.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    } else {
        s.into()
    }
}
#[allow(clippy::too_many_arguments)]
fn btn(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    label: &str,
    e: Edit,
    enabled: bool,
    active: bool,
) {
    if enabled {
        p.button(parent, 14., y, w - 28., 32., label, act(e), active);
    } else {
        p.disabled_button(parent, 14., y, w - 28., 32., label);
    }
}
fn pair(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    a: (&str, Edit, bool),
    b: (&str, Edit, bool),
) {
    let half = (w - 34.) / 2.;
    p.button(parent, 14., y, half, 32., a.0, act(a.1), a.2);
    p.button(parent, 20. + half, y, half, 32., b.0, act(b.1), b.2);
}
fn section(p: &mut Painter, parent: Entity, w: f32, y: f32, title: &str) {
    p.block(parent, 14., y, w - 28., 1., Color::srgb(0.22, 0.22, 0.22));
    p.text(parent, 14., y + 9., w - 28., 24., title, 16., LIGHT);
}
fn line(p: &mut Painter, parent: Entity, w: f32, y: f32, text: impl Into<String>) {
    p.text(parent, 14., y, w - 28., 23., text, 13., MUTE);
}
fn field(p: &mut Painter, parent: Entity, s: &State, w: f32, y: f32, f: Field) {
    let v = s.detail_author.value(f);
    let v = if v.is_empty() {
        "Не указано".into()
    } else {
        cut(&v, 24)
    };
    let half = (w - 32.) * 0.48;
    p.text(parent, 14., y + 5., half, 30., f.label(), 12.5, MUTE);
    p.button(
        parent,
        20. + half,
        y,
        w - 34. - half,
        31.,
        &v,
        act(Edit::Field(f)),
        false,
    );
}
fn headline(p: &mut Painter, parent: Entity, w: f32, title: &str) {
    p.text(parent, 14., 13., w - 28., 34., title, 20., LIGHT);
}
fn editing(p: &mut Painter, parent: Entity, s: &State, w: f32) -> bool {
    let Some(edit) = s.editing.as_ref() else {
        return false;
    };
    let TextKind::DetailAuthor(f) = edit.kind else {
        return false;
    };
    headline(p, parent, w, f.label());
    let bx = p.panel(parent, bounds(14., 60., w - 28., 128.), BG, true);
    p.text(
        bx,
        9.,
        8.,
        w - 46.,
        108.,
        format!(
            "{}{}",
            if edit.select_all {
                "[выделено] "
            } else {
                ""
            },
            edit.buffer
        ),
        15.,
        LIGHT,
    );
    p.button(
        parent,
        14.,
        200.,
        w - 28.,
        34.,
        "Применить",
        Action::ApplyText,
        true,
    );
    p.button(
        parent,
        14.,
        242.,
        w - 28.,
        34.,
        "Отмена",
        Action::CancelText,
        false,
    );
    p.text(
        parent,
        14.,
        287.,
        w - 28.,
        60.,
        "Enter применить · Ctrl/⌘ A выделить · Ctrl/⌘ V вставить",
        13.,
        MUTE,
    );
    true
}
fn role(r: LayerRole) -> &'static str {
    match r {
        LayerRole::Finish => "Финиш",
        LayerRole::Bedding => "Подстилающий",
        LayerRole::Base => "Основание",
        LayerRole::Subbase => "Подоснование",
        LayerRole::Custom => "Свой слой",
    }
}
fn material_name(m: &ConstructionMaterial, e: &Editor) -> String {
    match m {
        ConstructionMaterial::Legacy { name, .. } => name.clone(),
        ConstructionMaterial::Package { identity, .. } => e
            .doc
            .model
            .pinned_material(identity)
            .map(|p| format!("{} · v{}", p.manifest.name, identity.version))
            .unwrap_or_else(|| format!("{} · v{}", identity.asset_id, identity.version)),
    }
}
#[allow(clippy::too_many_arguments)]
fn material_controls(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    mut y: f32,
    target: MaterialTarget,
    m: Option<&ConstructionMaterial>,
) -> f32 {
    line(
        p,
        parent,
        w,
        y,
        cut(
            &m.map_or_else(|| "Материал не указан".into(), |m| material_name(m, e)),
            47,
        ),
    );
    y += 24.;
    btn(
        p,
        parent,
        w,
        y,
        "Выбрать материал из библиотеки",
        Edit::Material(target),
        true,
        false,
    );
    y += 38.;
    if let Some(ConstructionMaterial::Package { mapping, .. }) = m {
        line(
            p,
            parent,
            w,
            y,
            match &mapping.scale_provenance {
                ScaleProvenance::UserAssumption => "Масштаб: допущение пользователя",
                ScaleProvenance::DeclaredSource(_) => "Масштаб: указанный источник",
            },
        );
        y += 24.;
        for field_id in [
            Field::RepeatX(target),
            Field::RepeatY(target),
            Field::MaterialRotation(target),
            Field::MaterialOriginX(target),
            Field::MaterialOriginY(target),
            Field::MaterialSource(target),
        ] {
            field(p, parent, s, w, y, field_id);
            y += 36.;
        }
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            36.,
            "Повтор текстуры в плане, не длина по уклону.",
            12.,
            MUTE,
        );
        y += 38.;
        btn(
            p,
            parent,
            w,
            y,
            "Локальный материал вместо пакета",
            Edit::ClearMaterial(target),
            true,
            false,
        );
        y += 38.;
    } else if let MaterialTarget::Layer(i) = target {
        field(p, parent, s, w, y, Field::LayerName(i));
        y += 36.;
        field(p, parent, s, w, y, Field::LayerSpec(i));
        y += 36.;
    }
    y
}
fn quantities(p: &mut Painter, parent: Entity, w: f32, mut y: f32, q: &LayoutMetrics) -> f32 {
    for t in [
        format!("Площадь в плане: {:.3} м²", q.domain_area_m2),
        format!(
            "Ядро: {:.3} · кромка {:.3} м²",
            q.core_area_m2, q.edge_area_m2
        ),
        format!("Длина кромки: {:.3} м", q.edge_length_m),
    ] {
        line(p, parent, w, y, t);
        y += 24.;
    }
    if let Some(area) = q.tile_area_m2 {
        let unit = |v: Option<u64>| v.map_or("—".into(), |x| x.to_string());
        let area_fmt = |v: Option<f64>| v.map_or("—".into(), |x| format!("{x:.3}"));
        for t in [
            format!(
                "Плитка: {:.3} м² · швы: {} м²",
                area,
                area_fmt(q.joint_area_m2)
            ),
            format!(
                "Целые: {} · подрезанные: {}",
                unit(q.full_units),
                unit(q.cut_units)
            ),
            format!("Фрагменты подрезки: {}", unit(q.cut_pieces)),
            format!("Заготовки: {}", unit(q.blank_units)),
            format!("Площадь заготовок: {} м²", area_fmt(q.blank_area_m2)),
            format!("Теоретический остаток: {} м²", area_fmt(q.offcut_area_m2)),
        ] {
            line(p, parent, w, y, t);
            y += 24.;
        }
        line(
            p,
            parent,
            w,
            y,
            q.spare_units.map_or("Доп. запас: не указан".into(), |n| {
                format!("Доп. запас: {n} шт.")
            }),
        );
        y += 24.;
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            38.,
            "Остаток без оптимизации повторного использования и пропила.",
            12.,
            MUTE,
        );
        y += 42.;
    } else {
        line(p, parent, w, y, "Сыпучее: штучные количества не применимы");
        y += 24.;
    }
    line(
        p,
        parent,
        w,
        y,
        format!("Верхний слой нетто: {:.4} м³", q.top_net_volume_m3),
    );
    y += 24.;
    if let Some(v) = q.top_joint_void_m3 {
        line(p, parent, w, y, format!("Пустоты швов: {:.4} м³", v));
        y += 24.;
    }
    for (i, v) in q.gross_layer_volumes_m3.iter().enumerate() {
        line(
            p,
            parent,
            w,
            y,
            format!("Нижний слой {} · брутто {:.4} м³", i + 1, v),
        );
        y += 24.;
    }
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        44.,
        "Объёмы проектные: площадь в плане × толщина. Не закупка и не уплотнение.",
        12.,
        MUTE,
    );
    y + 46.
}
fn paving_panel(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) {
    let d = &s.detail_author;
    headline(p, parent, w, "Покрытия");
    let Some(c) = &d.construction else {
        if let Some(id) = s.scene_choice_record(Space::Detail) {
            line(p, parent, w, 52., format!("Выбран объект #{id}"));
            btn(
                p,
                parent,
                w,
                83.,
                "Детализировать выбранный",
                Edit::BeginConstruction,
                true,
                true,
            );
            if let Some(a) = e
                .doc
                .model
                .construction_assignment(id)
                .or_else(|| e.doc.model.detail_construction_for_source(id))
            {
                line(
                    p,
                    parent,
                    w,
                    127.,
                    format!("Источник #{} → покрытие #{}", a.source_id, a.owner_id),
                );
                btn(
                    p,
                    parent,
                    w,
                    152.,
                    "Рассчитать количества",
                    Edit::InspectQuantities,
                    !d.busy,
                    false,
                );
                if let Some((owner, rev, q)) = &d.quantities {
                    if *owner == a.owner_id && *rev == e.doc.model.revision() {
                        quantities(p, parent, w, 198., q);
                    } else {
                        line(p, parent, w, 198., "Количества требуют нового расчёта");
                    }
                }
            }
        } else {
            p.text(
                parent,
                14.,
                55.,
                w - 28.,
                64.,
                "Выберите область или дорожку в 3D. Контур остаётся связанным с замыслом.",
                14.,
                MUTE,
            );
        }
        return;
    };
    line(
        p,
        parent,
        w,
        49.,
        format!("Выбран объект #{} · черновик", c.owner),
    );
    let tabs = ["Раскладка", "Слои", "Объёмы"];
    let tw = (w - 40.) / 3.;
    for (i, t) in tabs.into_iter().enumerate() {
        p.button(
            parent,
            14. + i as f32 * (tw + 6.),
            76.,
            tw,
            32.,
            t,
            act(Edit::Page(i as u8)),
            d.page == i as u8,
        );
    }
    let recipe = &c.draft.layout;
    match d.page {
        0 => {
            pair(
                p,
                parent,
                w,
                122.,
                (
                    "Брусчатка",
                    Edit::Layout(LayoutKind::Unit),
                    recipe.kind == LayoutKind::Unit,
                ),
                (
                    "Плиты",
                    Edit::Layout(LayoutKind::Slab),
                    recipe.kind == LayoutKind::Slab,
                ),
            );
            btn(
                p,
                parent,
                w,
                160.,
                "Сыпучее",
                Edit::Layout(LayoutKind::Loose),
                true,
                recipe.kind == LayoutKind::Loose,
            );
            let mut y = 201.;
            if matches!(recipe.kind, LayoutKind::Unit | LayoutKind::Slab) {
                pair(
                    p,
                    parent,
                    w,
                    y,
                    (
                        "Сетка",
                        Edit::Pattern(LayPattern::Stack),
                        recipe.pattern == Some(LayPattern::Stack),
                    ),
                    (
                        "Со смещением",
                        Edit::Pattern(LayPattern::RunningBond),
                        recipe.pattern == Some(LayPattern::RunningBond),
                    ),
                );
                y += 38.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    "Ёлочка 2:1",
                    Edit::Pattern(LayPattern::Herringbone),
                    true,
                    recipe.pattern == Some(LayPattern::Herringbone),
                );
                y += 38.;
                if recipe.pattern == Some(LayPattern::Herringbone) {
                    p.text(
                        parent,
                        14.,
                        y,
                        w - 28.,
                        36.,
                        "Пример: 203×100 мм, шов 3 мм. Модули L+j=2(W+j).",
                        12.,
                        MUTE,
                    );
                    y += 40.;
                }
                for f in [Field::Length, Field::Width, Field::Joint] {
                    field(p, parent, s, w, y, f);
                    y += 36.;
                }
                if recipe.pattern == Some(LayPattern::RunningBond) {
                    field(p, parent, s, w, y, Field::Bond);
                    y += 36.;
                }
                field(p, parent, s, w, y, Field::Spare);
                y += 36.;
            } else if recipe.kind == LayoutKind::Deck {
                line(p, parent, w, y, "Настил: раскладка пока не поддерживается");
                y += 24.;
            }
            for f in [Field::Rotation, Field::OriginX, Field::OriginY] {
                field(p, parent, s, w, y, f);
                y += 36.;
            }
            btn(
                p,
                parent,
                w,
                y,
                "Начало раскладки в 3D",
                Edit::Pick(Pick::PavingOrigin),
                true,
                d.pick == Some(Pick::PavingOrigin),
            );
            y += 40.;
            btn(
                p,
                parent,
                w,
                y,
                if recipe.edging.is_some() {
                    "Кромка включена"
                } else {
                    "Добавить кромку"
                },
                Edit::Edge,
                true,
                recipe.edging.is_some(),
            );
            y += 38.;
            if let Some(edge) = &recipe.edging {
                field(p, parent, s, w, y, Field::EdgeWidth);
                y += 36.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    if edge.include_holes {
                        "Кромка по отверстиям включена"
                    } else {
                        "Кромка только снаружи"
                    },
                    Edit::EdgeHoles,
                    true,
                    edge.include_holes,
                );
                y += 38.;
                material_controls(
                    p,
                    parent,
                    e,
                    s,
                    w,
                    y,
                    MaterialTarget::Edge,
                    c.draft.edge_material.as_ref(),
                );
            }
        }
        1 => {
            let mut y = 122.;
            pair(
                p,
                parent,
                w,
                y,
                (
                    "Верх на отметке",
                    Edit::Elevation(ElevationReference::FinishedGrade),
                    c.draft.elevation_reference == ElevationReference::FinishedGrade,
                ),
                (
                    "Основание на отметке",
                    Edit::Elevation(ElevationReference::BaseAtGrade),
                    c.draft.elevation_reference == ElevationReference::BaseAtGrade,
                ),
            );
            y += 42.;
            let total = c
                .draft
                .layers
                .iter()
                .map(|l| l.thickness_mm)
                .sum::<f64>()
                .max(1.);
            let diagram = p.panel(parent, bounds(14., y, w - 28., 100.), BG, true);
            let mut yy = 4.;
            for (i, l) in c.draft.layers.iter().enumerate() {
                let h = (l.thickness_mm / total * 90.) as f32;
                let tone = 0.22 + 0.10 * (i % 3) as f32;
                p.block(diagram, 4., yy, w - 36., h, Color::srgb(tone, tone, tone));
                yy += h;
            }
            y += 106.;
            line(
                p,
                parent,
                w,
                y,
                format!("Заявленная толщина: {:.1} мм", total),
            );
            y += 28.;
            for (i, l) in c.draft.layers.iter().enumerate() {
                section(p, parent, w, y, &format!("{} · {}", i + 1, role(l.role)));
                y += 37.;
                field(p, parent, s, w, y, Field::LayerThickness(i));
                y += 36.;
                if i > 0 {
                    let roles = [
                        LayerRole::Bedding,
                        LayerRole::Base,
                        LayerRole::Subbase,
                        LayerRole::Custom,
                    ];
                    for (j, r) in roles.into_iter().enumerate() {
                        let ww = (w - 34.) / 2.;
                        p.button(
                            parent,
                            14. + (j % 2) as f32 * (ww + 6.),
                            y + (j / 2) as f32 * 35.,
                            ww,
                            31.,
                            role(r),
                            act(Edit::Role(i, r)),
                            l.role == r,
                        );
                    }
                    y += 73.;
                    pair(
                        p,
                        parent,
                        w,
                        y,
                        ("Выше", Edit::MoveLayer(i, -1), false),
                        ("Ниже", Edit::MoveLayer(i, 1), false),
                    );
                    y += 38.;
                    btn(
                        p,
                        parent,
                        w,
                        y,
                        "Удалить слой",
                        Edit::RemoveLayer(i),
                        true,
                        false,
                    );
                    y += 38.;
                }
                y = material_controls(
                    p,
                    parent,
                    e,
                    s,
                    w,
                    y,
                    MaterialTarget::Layer(i),
                    Some(&l.material),
                );
            }
            btn(
                p,
                parent,
                w,
                y + 6.,
                "Добавить слой",
                Edit::AddLayer,
                true,
                false,
            );
        }
        _ => {
            if let Some(PreviewCandidate::Construction(prepared)) = &d.candidate {
                let mut ypos = quantities(p, parent, w, 124., &prepared.layout().metrics);
                if prepared.layout().preview_truncated {
                    p.text(
                        parent,
                        14.,
                        ypos,
                        w - 28.,
                        20.,
                        "Вид упрощён, количества точные",
                        12.,
                        MUTE,
                    );
                    ypos += 24.;
                }
                if let Some(note) = &d.render_note {
                    p.text(parent, 14., ypos, w - 28., 60., cut(note, 160), 12., MUTE);
                    ypos += 64.;
                }
                if prepared.conceptual_path_overlap_m2() > 0.000001 {
                    p.text(parent,14.,ypos,w-28.,64.,format!("Концептуальная дорожка под покрытием: {:.3} м². Деталь заменяет только вид; авторская геометрия сохранена.",prepared.conceptual_path_overlap_m2()),12.,MUTE);
                }
            } else {
                p.text(parent,14.,125.,w-28.,80.,"Нажмите «Рассчитать». Количества будут получены из реальной раскладки и обрезки, не из оценки по площади.",14.,MUTE);
            }
        }
    }
}
fn earthwork(p: &mut Painter, parent: Entity, w: f32, mut y: f32, q: &EarthworkSummary) -> f32 {
    for t in [
        format!("Выемка: {:.4} м³", q.cut),
        format!("Насыпь: {:.4} м³", q.fill),
        format!("Баланс (насыпь − выемка): {:.4} м³", q.net),
        format!("Общая область: {:.3} м²", q.covered),
        format!("Не покрыто: {:.3} м²", q.uncovered),
        format!("Макс. уклон: {:.2}%", q.grade),
    ] {
        line(p, parent, w, y, t);
        y += 24.;
    }
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        44.,
        if q.complete {
            "Общий TIN, знак объёма разделён. Проектные объёмы без уплотнения."
        } else {
            "Неполное покрытие: результат только для общей области TIN."
        },
        12.,
        MUTE,
    );
    y + 46.
}
fn profile_chart(p: &mut Painter, parent: Entity, s: &State, w: f32, y: f32) -> f32 {
    let Some((points, _, _)) = s.detail_author.profile() else {
        return y;
    };
    if points.len() < 2 {
        return y;
    }
    let maxdist = points.last().map_or(1., |v| v.0).max(0.001);
    let (lo, hi) = points
        .iter()
        .flat_map(|v| [v.1, v.2])
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    if !lo.is_finite() || !hi.is_finite() {
        line(p, parent, w, y, "Профиль вне обеих поверхностей");
        return y + 26.;
    }
    section(p, parent, w, y, "Профиль по граням TIN");
    let cw = w - 28.;
    let ch = 126.;
    let chart = p.panel(parent, bounds(14., y + 38., cw, ch), BG, true);
    let span = (hi - lo).max(0.001);
    let screen = |dist: f64, z: f64| {
        Vec2::new(
            8. + ((cw - 16.) * dist as f32 / maxdist as f32),
            8. + ((ch - 16.) * (hi - z) as f32 / span as f32),
        )
    };
    let stride = points.len().div_ceil(512).max(1);
    for (i, pair) in points.windows(2).enumerate() {
        if i % stride != 0 && stride > 1 {
            continue;
        }
        for (a, b, col) in [
            (pair[0].1, pair[1].1, Color::srgb(0.73, 0.73, 0.73)),
            (pair[0].2, pair[1].2, Color::srgb(0.40, 0.80, 0.98)),
        ] {
            if let (Some(a), Some(b)) = (a, b) {
                p.line(chart, screen(pair[0].0, a), screen(pair[1].0, b), 1.6, col);
            }
        }
    }
    line(
        p,
        parent,
        w,
        y + 171.,
        format!("Длина {:.2} м · отметки {:.2}…{:.2} м", maxdist, lo, hi),
    );
    p.text(
        parent,
        14.,
        y + 195.,
        w - 28.,
        44.,
        format!(
            "Серый — исходный; голубой — проектный. {} станций{}",
            points.len(),
            if stride > 1 {
                "; показ прорежен"
            } else {
                ""
            }
        ),
        12.,
        MUTE,
    );
    y + 240.
}
fn stale_grade_notice(p: &mut Painter, parent: Entity, e: &Editor, w: f32, y: f32) -> f32 {
    let stale = e.doc.model.stale_grade_control_ids();
    if stale.is_empty() {
        return y;
    }
    p.text(
        parent, 14., y, w - 28., 68.,
        format!("Границы изменены: {} площадок. Рельеф зафиксирован, автоматически не перестраивается. Объёмы относятся к текущему TIN.", stale.len()),
        12., LIGHT,
    );
    y + 72.
}
fn terrain_panel(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) {
    let d = &s.detail_author;
    headline(p, parent, w, "Проектный рельеф");
    let Some(base) = e.doc.model.grade_baseline() else {
        p.text(parent,14.,52.,w-28.,75.,"Зафиксируйте исходную поверхность для расчёта земляных работ. Топосъёмка сохраняется, текущий проектный TIN не меняется.",13.,MUTE);
        field(p, parent, s, w, 133., Field::Datum);
        btn(
            p,
            parent,
            w,
            175.,
            if e.doc.model.site().is_some_and(|site| site.survey.is_some()) {
                "Зафиксировать топосъёмку"
            } else {
                "Снимок текущего рельефа"
            },
            Edit::CaptureBaseline,
            e.doc.model.site().is_some(),
            true,
        );
        p.text(parent,14.,218.,w-28.,70.,"Снимок проектной поверхности не считается топосъёмкой. Высотная система не преобразуется.",12.,MUTE);
        return;
    };
    line(
        p,
        parent,
        w,
        50.,
        match base.origin {
            BaselineOrigin::Survey { .. } => "Исходный: реальная топосъёмка",
            BaselineOrigin::UserDesignSnapshot => "Исходный: снимок проекта (не съёмка)",
        },
    );
    let tw = (w - 40.) / 3.;
    for (i, (t, v)) in [
        ("Исходный", TerrainView::Existing),
        ("Проектный", TerrainView::Proposed),
        ("Разница", TerrainView::Delta),
    ]
    .into_iter()
    .enumerate()
    {
        let grade_candidate = matches!(d.candidate, Some(PreviewCandidate::Grade(_)));
        if d.busy
            || d.active()
                && (v == TerrainView::Existing || (!grade_candidate && v != TerrainView::Proposed))
        {
            p.disabled_button(parent, 14. + i as f32 * (tw + 6.), 77., tw, 32., t);
        } else {
            p.button(
                parent,
                14. + i as f32 * (tw + 6.),
                77.,
                tw,
                32.,
                t,
                act(Edit::View(v)),
                d.terrain_view == v,
            );
        }
    }
    let Some(g) = &d.grade else {
        btn(
            p,
            parent,
            w,
            124.,
            "Проектная отметка",
            Edit::BeginGrade,
            true,
            true,
        );
        btn(
            p,
            parent,
            w,
            164.,
            "Профиль по двум точкам",
            Edit::Profile,
            true,
            false,
        );
        btn(
            p,
            parent,
            w,
            204.,
            "Объёмы выбранной области",
            Edit::InspectEarthwork,
            s.scene_choice_record(Space::Detail).is_some() && !d.busy,
            false,
        );
        let mut y = stale_grade_notice(p, parent, e, w, 250.);
        if let Some(note) = &d.render_note {
            p.text(parent, 14., y, w - 28., 64., cut(note, 160), 12., MUTE);
            y += 68.;
        }
        if let Some((id, rev, q)) = &d.earthwork {
            if *rev == e.doc.model.revision() {
                line(p, parent, w, y, format!("Область #{id} · текущий проект"));
                y = earthwork(p, parent, w, y + 24., q);
            } else {
                line(p, parent, w, y, "Объёмы требуют нового расчёта");
                y += 26.;
            }
        }
        profile_chart(p, parent, s, w, y);
        return;
    };
    let mut y = stale_grade_notice(p, parent, e, w, 124.);
    if let Some(note) = &d.render_note {
        p.text(parent, 14., y, w - 28., 64., cut(note, 160), 12., MUTE);
        y += 68.;
    }
    let tw = (w - 40.) / 3.;
    for (i, (label, mode)) in [
        ("Отметка", GradeMode::Spot),
        ("Перелом", GradeMode::Breakline),
        ("Площадка", GradeMode::Platform),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            parent,
            14. + i as f32 * (tw + 6.),
            y,
            tw,
            32.,
            label,
            act(Edit::GradeMode(mode)),
            g.mode == mode,
        );
    }
    y += 38.;
    line(
        p,
        parent,
        w,
        y,
        g.domain.map_or(
            "Область расчёта не выбрана".into(),
            |i| format!("Область расчёта #{i}"),
        ),
    );
    y += 24.;
    btn(
        p,
        parent,
        w,
        y,
        "Выбрать расчётную область",
        Edit::Pick(Pick::GradeDomain),
        true,
        d.pick == Some(Pick::GradeDomain),
    );
    y += 39.;
    btn(
        p,
        parent,
        w,
        y,
        "Граница всего участка",
        Edit::GradeSiteDomain,
        e.doc
            .model
            .geometry_v2_view()
            .is_some_and(|g| g.site_region.is_some()),
        false,
    );
    y += 39.;
    if g.mode == GradeMode::Platform {
        line(
            p,
            parent,
            w,
            y,
            g.platform_owner.map_or("Площадка не выбрана".into(), |i| {
                format!("Площадка #{i}")
            }),
        );
        y += 24.;
        btn(
            p,
            parent,
            w,
            y,
            "Выбрать площадку в области",
            Edit::Pick(Pick::GradePlatform),
            true,
            d.pick == Some(Pick::GradePlatform),
        );
        y += 39.;
    }
    if g.mode == GradeMode::Breakline {
        for (i, (label, pick, field_id)) in [
            ("Начало", Pick::GradeLineStart, Field::GradeStartElevation),
            ("Конец", Pick::GradeLineEnd, Field::GradeEndElevation),
        ]
        .into_iter()
        .enumerate()
        {
            line(
                p,
                parent,
                w,
                y,
                g.line[i].map_or(format!("{label}: не указано"), |p| {
                    format!("{label}: X {:.2} · Y {:.2} м", p.at.x, p.at.y)
                }),
            );
            y += 24.;
            btn(
                p,
                parent,
                w,
                y,
                if i == 0 {
                    "Выбрать начало в 3D"
                } else {
                    "Выбрать конец в 3D"
                },
                Edit::Pick(pick),
                i == 0 || g.line[0].is_some(),
                d.pick == Some(pick),
            );
            y += 39.;
            if g.line[i].is_some() {
                field(p, parent, s, w, y, field_id);
                y += 36.;
            }
        }
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            44.,
            "Линия перелома TIN. Начальные высоты взяты с рельефа; задайте обе проектные отметки.",
            12.,
            MUTE,
        );
        y += 48.;
    } else {
        line(
            p,
            parent,
            w,
            y,
            g.point.map_or("Точка не выбрана".into(), |p| {
                format!("X {:.2} · Y {:.2} м", p.x, p.y)
            }),
        );
        y += 24.;
        btn(
            p,
            parent,
            w,
            y,
            "Указать точку в 3D",
            Edit::Pick(Pick::GradePoint),
            true,
            d.pick == Some(Pick::GradePoint),
        );
        y += 39.;
        field(p, parent, s, w, y, Field::GradeElevation);
        y += 36.;
        if g.mode == GradeMode::Platform {
            for f in [Field::GradeSlopeX, Field::GradeSlopeY, Field::GradeApron] {
                field(p, parent, s, w, y, f);
                y += 36.;
            }
        }
    }
    if let Some(PreviewCandidate::Grade(pv)) = &d.candidate {
        section(p, parent, w, y + 5., "Земляные работы");
        earthwork(p, parent, w, y + 43., &pv.earthwork().into());
    }
}
// Actual measured differences at the center and four footprint corners only.
// Missing support samples never become a zero or a statement of foundation design.
fn support_relief_text(values: impl IntoIterator<Item = Option<f64>>) -> String {
    let mut maximum: Option<f64> = None;
    let mut missing = 0;
    for sample in values {
        if let Some(v) = sample {
            maximum = Some(maximum.map_or(v, |m| m.max(v)));
        } else {
            missing += 1;
        }
    }
    match (maximum, missing) {
        (Some(m), 0) => format!("макс. {m:.3} м"),
        (Some(m), n) => format!("макс. {m:.3} м; без данных: {n}"),
        (None, _) => "нет данных".into(),
    }
}
fn support_relief(poses: &[StationPose]) -> String {
    support_relief_text(poses.iter().map(|p| p.footprint_sample_relief_m))
}
fn pose_summary(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    mut y: f32,
    poses: &[StationPose],
    can_apply: bool,
    expected: Option<usize>,
) -> f32 {
    let valid = poses
        .iter()
        .filter(|p| p.issues.is_empty() && p.elevation_m.is_some())
        .count();
    line(
        p,
        parent,
        w,
        y,
        format!("Станций: {} · допустимо: {valid}", poses.len()),
    );
    y += 24.;
    if let Some(n) = expected {
        line(
            p,
            parent,
            w,
            y,
            format!("Выбрано существующих объектов: {n}"),
        );
        y += 24.;
    }
    for (issue, name) in [
        (ArrayIssue::OutsideBoundary, "Вне границы"),
        (ArrayIssue::OutsideTerrain, "Вне TIN"),
        (ArrayIssue::Collision, "Столкновение с объектом"),
        (ArrayIssue::OverlapCandidate, "Перекрытие кандидатов"),
    ] {
        let count = poses.iter().filter(|p| p.issues.contains(&issue)).count();
        if count > 0 {
            line(p, parent, w, y, format!("{name}: {count}"));
            y += 24.;
        }
    }
    if !can_apply {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            55.,
            "Весь набор заблокирован. Измените параметры; скрытого пропуска объектов не будет.",
            12.,
            LIGHT,
        );
        y += 58.;
    }
    p.text(parent, 14., y, w - 28., 92., format!("Горизонтально по отметке центра. Перепад отметок в 5 точках опоры (центр и 4 угла): {}. Опоры и выравнивание площадки не рассчитаны; при необходимости подготовьте площадку.", support_relief(poses)), 12., MUTE);
    y += 96.;
    for pose in poses.iter().take(5) {
        line(
            p,
            parent,
            w,
            y,
            format!(
                "{:.2} м · X {:.2} Y {:.2} · {:.1}°",
                pose.station_m, pose.position.x, pose.position.y, pose.yaw_deg
            ),
        );
        y += 24.;
    }
    y
}
fn planting_notice(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    warnings: &[PlantingEnvelopeWarning],
) -> f32 {
    if warnings.is_empty() {
        return y;
    }
    let planting = warnings
        .iter()
        .filter(|a| a.planting_overlap_m2 > 0.)
        .count();
    let mature = warnings.iter().filter(|a| a.mature_overlap_m2 > 0.).count();
    p.text(parent, 14., y, w - 28., 78., format!("Пересечения с условными кронами: при посадке {planting}, во взрослом состоянии {mature}. Не оценка стволов или корней; размещение допустимо по вашему решению."), 12., LIGHT);
    y + 82.
}
fn maf_panel(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) -> bool {
    let d = &s.detail_author;
    let Some(a) = &d.array else {
        let n = s.group_ids(Space::Detail).len();
        if n < 2 && !s.group_mode {
            return false;
        }
        headline(p, parent, w, "Группа МАФ");
        line(p, parent, w, 52., format!("Выбрано объектов: {n}"));
        p.button(
            parent,
            14.,
            82.,
            w - 28.,
            32.,
            if s.group_mode {
                "Закончить набор"
            } else {
                "Добавить / убрать"
            },
            Action::GroupMode,
            s.group_mode,
        );
        p.button(
            parent,
            14.,
            122.,
            w - 28.,
            32.,
            "Снять выбор",
            Action::GroupClear,
            false,
        );
        btn(
            p,
            parent,
            w,
            169.,
            "Выравнять вдоль дорожки",
            Edit::BeginAlign,
            s.maf_group_ready(&e.doc.model),
            false,
        );
        p.text(parent, 14., 212., w - 28., 70., "Shift+клик добавляет или убирает закреплённые МАФ. Порядок выбора определяет порядок расстановки. Свободный перенос группы не выполняется.", 12., MUTE);
        return true;
    };
    headline(
        p,
        parent,
        w,
        if a.align_owners.is_empty() {
            "Расстановка вдоль"
        } else {
            "Выравнивание МАФ"
        },
    );
    let mut y = 50.;
    line(
        p,
        parent,
        w,
        y,
        if a.align_owners.is_empty() {
            format!("Закреплённый прототип #{}", a.prototype)
        } else {
            format!("Выбрано {} существующих объектов", a.align_owners.len())
        },
    );
    y += 26.;
    line(
        p,
        parent,
        w,
        y,
        a.path.map_or("Ось не выбрана".into(), |id| {
            format!("Авторская дорожка #{id}")
        }),
    );
    y += 24.;
    btn(
        p,
        parent,
        w,
        y,
        "Выбрать дорожку в 3D",
        Edit::Pick(Pick::ArrayPath),
        true,
        d.pick == Some(Pick::ArrayPath),
    );
    y += 42.;
    for f in [
        Field::ArraySpacing,
        Field::ArrayStart,
        Field::ArrayEnd,
        Field::ArrayLateral,
        Field::ArrayYaw,
    ] {
        field(p, parent, s, w, y, f);
        y += 36.;
    }
    btn(
        p,
        parent,
        w,
        y,
        if a.align_tangent {
            "Ориентация по касательной"
        } else {
            "Фиксированный мировой угол"
        },
        Edit::ArrayTangent,
        true,
        a.align_tangent,
    );
    y += 44.;
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        38.,
        "Положительный отступ слева от направления оси. Прототип и исходные связи сохраняются.",
        12.,
        MUTE,
    );
    y += 40.;
    match &d.candidate {
        Some(PreviewCandidate::Array(pv)) => {
            let y = planting_notice(p, parent, w, y, pv.planting_warnings());
            pose_summary(p, parent, w, y, pv.poses(), pv.can_apply(), None);
        }
        Some(PreviewCandidate::Alignment(pv)) => {
            let y = planting_notice(p, parent, w, y, pv.planting_warnings());
            pose_summary(
                p,
                parent,
                w,
                y,
                pv.poses(),
                pv.can_apply(),
                Some(pv.owner_ids().len()),
            );
        }
        _ => {}
    }
    true
}
pub(super) fn panel(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) -> bool {
    if !e.native || e.doc.active != Space::Detail || e.doc.model.detail_view().is_none() {
        return false;
    }
    if editing(p, parent, s, w) {
        return true;
    }
    match s.detail_author.mode {
        Discipline::Terrain => {
            terrain_panel(p, parent, e, s, w);
            true
        }
        Discipline::Paving => {
            paving_panel(p, parent, e, s, w);
            true
        }
        Discipline::Maf => maf_panel(p, parent, e, s, w),
        Discipline::Planting | Discipline::Lighting => {
            living_ui::panel(p, parent, e, s, w);
            true
        }
        Discipline::Overview => {
            if living_ui::overview(p, parent, e, s, w) {
                return true;
            }
            if s.scene_choice_record(Space::Detail).is_some_and(|id| {
                matches!(e.doc.model.record(id), Some(Artifact::Paving { .. }))
                    || e.doc.model.construction_assignment(id).is_some()
            }) {
                paving_panel(p, parent, e, s, w);
                true
            } else {
                false
            }
        }
    }
}
pub(super) fn footer(p: &mut Painter, parent: Entity, s: &State, w: f32, h: f32) {
    let d = &s.detail_author;
    let y = h - 124.;
    p.block(parent, 0., y, w, 124., PANEL);
    p.block(parent, 0., y, w, 1., Color::srgb(0.25, 0.25, 0.25));
    let message = d
        .issue
        .as_ref()
        .or(d.render_issue.as_ref())
        .cloned()
        .unwrap_or_else(|| {
            if let Some(pick) = d.pick {
                match pick {
                    Pick::PavingOrigin => "Выберите начало раскладки в 3D",
                    Pick::GradePoint => "Выберите точку на рельефе",
                    Pick::GradeLineStart => "Выберите начало линии перелома",
                    Pick::GradeLineEnd => "Выберите конец линии перелома",
                    Pick::GradeDomain => "Выберите область расчёта",
                    Pick::GradePlatform => "Выберите площадку",
                    Pick::ArrayPath => "Выберите авторскую дорожку",
                    Pick::ProfileStart => "Выберите начало профиля",
                    Pick::ProfileEnd => "Выберите конец профиля",
                    Pick::Living(p) => p.label(),
                }
                .into()
            } else if d.busy {
                "Вычисление… · исходники не меняются".into()
            } else if d.candidate.as_ref().is_some_and(|p| !p.can_apply()) {
                "Конфликт геометрии · применить нельзя".into()
            } else if d.ready() {
                if let Some(PreviewCandidate::Construction(p)) = &d.candidate
                    && p.conceptual_path_overlap_m2() > 0.000001
                {
                    format!(
                        "3D с дальним LOD · {:.3} м² концептуальной дорожки под покрытием; источник сохранён",
                        p.conceptual_path_overlap_m2()
                    )
                } else if matches!(d.candidate, Some(PreviewCandidate::Construction(_))) {
                    "Расчёт готов · детали 3D упрощаются вдали".into()
                } else if let Some(PreviewCandidate::Living(q))=&d.candidate {
                    match q.as_ref() {
                        visual::living_author::Prepared::Group(g) => format!("Посадка: {} принято · {} отклонено",g.result().accepted.len(),g.result().rejected_counts.values().sum::<u64>()),
                        visual::living_author::Prepared::Study(st) => format!("Прямой свет: {} полных / {} неполных · не норматив",st.result().complete_count,st.result().incomplete_count),
                        _=> "3D предпросмотр готов".into(),
                    }
                } else if let Some(poses) = match &d.candidate {
                    Some(PreviewCandidate::Array(p)) => Some(p.poses()),
                    Some(PreviewCandidate::Alignment(p)) => Some(p.poses()),
                    _ => None,
                } {
                    format!("Горизонтально · перепад в 5 точках: {}. Опоры не рассчитаны.", support_relief(poses))
                } else {
                    "3D предпросмотр готов".into()
                }
            } else if d.candidate.is_some() {
                "Подготовка видимой 3D геометрии…".into()
            } else {
                "Черновик · подтвердите расчёт".into()
            }
        });
    p.text(
        parent,
        14.,
        y + 8.,
        w - 28.,
        40.,
        cut(&message, 140),
        12.5,
        LIGHT,
    );
    let half = (w - 34.) / 2.;
    let has_draft = d.construction.is_some()
        || d.grade.is_some()
        || d.array.is_some()
        || d.living.draft.is_some();
    if has_draft && !d.busy && d.pick.is_none() {
        p.button(
            parent,
            14.,
            y + 50.,
            half,
            31.,
            "Рассчитать",
            act(Edit::Prepare),
            false,
        );
    } else {
        p.disabled_button(parent, 14., y + 50., half, 31., "Рассчитать");
    }
    p.button(
        parent,
        20. + half,
        y + 50.,
        half,
        31.,
        "Отмена",
        act(Edit::Cancel),
        false,
    );
    if d.ready() {
        p.button(
            parent,
            14.,
            y + 87.,
            w - 28.,
            31.,
            "Применить",
            act(Edit::Apply),
            true,
        );
    } else {
        p.disabled_button(parent, 14., y + 87., w - 28., 31., "Применить");
    }
}

#[cfg(test)]
mod support_tests {
    use super::support_relief_text;
    #[test]
    fn support_summary_discloses_missing_samples_and_uses_actual_max() {
        assert_eq!(
            support_relief_text([Some(0.04), Some(0.12), None]),
            "макс. 0.120 м; без данных: 1"
        );
        assert_eq!(support_relief_text([None, None]), "нет данных");
        assert_eq!(support_relief_text([Some(0.)]), "макс. 0.000 м");
    }
}
