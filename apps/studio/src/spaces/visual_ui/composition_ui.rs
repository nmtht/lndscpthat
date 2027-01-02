//! Contextual P3 composition inspector. Uses exactly the draft graph and the
//! one prepared candidate from the renderer; never constructs preview geometry.
use super::*;
use crate::spaces::visual::composition_author::{self as author, Edit, Field, Pick, SLOT_LABELS};
use procedural::composition::{AnchorRole, Operator, RecipeStyle};

#[allow(clippy::too_many_arguments)]
fn btn(
    p: &mut Painter,
    parent: Entity,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    edit: Edit,
    active: bool,
) {
    p.button(
        parent,
        x,
        y,
        w,
        28.,
        label,
        Action::Composition(edit),
        active,
    );
}
fn heading(p: &mut Painter, parent: Entity, w: f32, y: f32, value: &str) {
    p.text(parent, 14., y, w - 28., 22., value, 15., LIGHT);
}
fn caption(p: &mut Painter, parent: Entity, w: f32, y: f32, value: impl Into<String>) {
    p.text(parent, 14., y, w - 28., 20., value, 12., MUTE);
}
fn param(p: &mut Painter, parent: Entity, d: &author::Draft, w: f32, y: f32, field: Field) -> f32 {
    let Some(value) = d.value(field) else {
        return y;
    };
    caption(p, parent, w, y, field.label());
    let ww = w - 28.;
    btn(
        p,
        parent,
        14.,
        y + 21.,
        32.,
        "−",
        Edit::Nudge(field, -1),
        false,
    );
    btn(
        p,
        parent,
        51.,
        y + 21.,
        ww - 74.,
        &value,
        Edit::Field(field),
        false,
    );
    btn(
        p,
        parent,
        w - 46.,
        y + 21.,
        32.,
        "+",
        Edit::Nudge(field, 1),
        false,
    );
    y + 55.
}
fn input_row(
    p: &mut Painter,
    parent: Entity,
    d: &author::Draft,
    w: f32,
    y: f32,
    kind: Pick,
    count: usize,
) -> f32 {
    caption(
        p,
        parent,
        w,
        y + 4.,
        format!("{} · {}", kind.label(), count),
    );
    let label = if d.pick == Some(kind) {
        "Выбор…"
    } else {
        "+"
    };
    btn(
        p,
        parent,
        w - 88.,
        y,
        74.,
        label,
        Edit::Pick(kind),
        d.pick == Some(kind),
    );
    y + 31.
}
fn source(p: &mut Painter, parent: Entity, w: f32, y: f32, name: &str, action: Edit) -> f32 {
    p.text(
        parent,
        22.,
        y + 5.,
        w - 80.,
        20.,
        short(name, 35),
        12.,
        MUTE,
    );
    btn(p, parent, w - 46., y, 32., "×", action, false);
    y + 30.
}
fn styles(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    current: Option<RecipeStyle>,
    node: Option<procedural::composition::GraphNodeId>,
) -> f32 {
    let styles = [
        (RecipeStyle::Bioflow, "Биопоток"),
        (RecipeStyle::GreenRooms, "Комнаты"),
        (RecipeStyle::Radial, "Лучевая"),
    ];
    let ww = (w - 38.) / 3.;
    for (i, (style, label)) in styles.into_iter().enumerate() {
        btn(
            p,
            parent,
            14. + i as f32 * (ww + 5.),
            y,
            ww,
            label,
            node.map_or(Edit::Recipe(style), |id| Edit::NodeRecipe(id, style)),
            current == Some(style),
        );
    }
    let info = match current {
        Some(RecipeStyle::Bioflow) => "Плавные, ветвящиеся траектории",
        Some(RecipeStyle::GreenRooms) => "Вытянутые острова и коридоры",
        Some(RecipeStyle::Radial) => "Главные лучи и связи",
        None => "Выберите характер сети",
    };
    caption(p, parent, w, y + 31., info);
    y + 53.
}
pub(super) fn inspector(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    h: f32,
    thumbnails: &ThumbnailCache,
) {
    let d = &s.composition;
    if s.editing.is_some() {
        // Existing native text-entry route, same keyboard and focus semantics.
        super::vision_inspector(p, parent, e, s, w, h, thumbnails);
        return;
    }
    p.text(
        parent,
        14.,
        12.,
        w - 28.,
        30.,
        if d.id.is_some() {
            "Правка композиции"
        } else {
            "Композиция"
        },
        20.,
        LIGHT,
    );
    caption(
        p,
        parent,
        w,
        45.,
        format!("Вариант {} · дорожки + зоны", SLOT_LABELS[d.selected_slot]),
    );
    let mut y = 72.;
    if d.advanced {
        advanced(p, parent, e, s, w, y);
        return;
    }
    let choices = e
        .doc
        .model
        .composition_view()
        .map_or(&[][..], |q| q.compositions.as_slice());
    if d.id.is_none() && !choices.is_empty() {
        // Existing generated content can be reopened without selecting a child.
        heading(p, parent, w, y, "Сохранённые композиции");
        y += 24.;
        for c in choices.iter().rev().take(4) {
            let msg = format!("{} · {}", c.label, c.id.0);
            btn(
                p,
                parent,
                14.,
                y,
                w - 28.,
                &short(&msg, 32),
                Edit::Load(c.id),
                false,
            );
            y += 31.;
        }
        y += 7.;
    }
    heading(p, parent, w, y, "1 · Исходная область");
    y += 24.;
    let boundary = d.boundary.map_or_else(
        || "Выберите область".to_string(),
        |id| author::label(&e.doc.model, id),
    );
    btn(
        p,
        parent,
        14.,
        y,
        w - 28.,
        &short(&boundary, 34),
        Edit::Pick(Pick::Boundary),
        d.pick == Some(Pick::Boundary),
    );
    y += 31.;
    if e.doc
        .model
        .geometry_v2_view()
        .is_some_and(|v| v.site_region.is_some() && v.site_region != d.boundary)
    {
        btn(
            p,
            parent,
            14.,
            y,
            w - 28.,
            "Весь участок",
            Edit::UseSite,
            false,
        );
        y += 31.;
    }
    if d.boundary.is_none() {
        caption(p, parent, w, y + 4., "Кликните замкнутую область в сцене");
        return;
    }
    y += 6.;
    heading(p, parent, w, y, "2 · Характер композиции");
    y += 26.;
    if d.style().is_some() {
        y = styles(p, parent, w, y, d.style(), None);
    } else {
        caption(p, parent, w, y, "Нестандартный граф · параметры в узлах");
        y += 24.;
    }
    let role_count = |role| d.anchors.iter().filter(|a| a.role == role).count();
    heading(p, parent, w, y, "3 · Ограничения и связи");
    y += 24.;
    y = input_row(
        p,
        parent,
        d,
        w,
        y,
        Pick::Entrance,
        role_count(AnchorRole::Entrance),
    );
    if d.entrance_count() < 2 {
        caption(p, parent, w, y, "Минимум 2 точки входа, с отступом");
        y += 23.;
    }
    y = input_row(p, parent, d, w, y, Pick::Guide, d.guides.len());
    y = input_row(p, parent, d, w, y, Pick::Exclusion, d.exclusions.len());
    y = input_row(
        p,
        parent,
        d,
        w,
        y,
        Pick::Attractor,
        role_count(AnchorRole::Attractor),
    );
    y = input_row(
        p,
        parent,
        d,
        w,
        y,
        Pick::Repulsor,
        role_count(AnchorRole::Repulsor),
    );
    if d.id.is_some() {
        y = input_row(
            p,
            parent,
            d,
            w,
            y,
            Pick::LocalMask,
            usize::from(d.local_mask.is_some()),
        );
    }
    btn(
        p,
        parent,
        14.,
        y,
        w - 28.,
        if d.show_inputs {
            "Скрыть список источников"
        } else {
            "Показать выбранные источники"
        },
        Edit::Inputs,
        d.show_inputs,
    );
    y += 34.;
    if d.show_inputs {
        for &id in &d.guides {
            y = source(
                p,
                parent,
                w,
                y,
                &author::label(&e.doc.model, id),
                Edit::RemoveGuide(id),
            );
        }
        for &id in &d.exclusions {
            y = source(
                p,
                parent,
                w,
                y,
                &format!("Не занимать: {}", author::label(&e.doc.model, id)),
                Edit::RemoveExclusion(id),
            );
        }
        for a in &d.anchors {
            let role = match a.role {
                AnchorRole::Entrance => "Вход",
                AnchorRole::Attractor => "Притяжение",
                AnchorRole::Repulsor => "Отталкивание",
            };
            let name = format!("{role} {}: {:.1}; {:.1}", a.id.0, a.at.x, a.at.y);
            y = source(p, parent, w, y, &name, Edit::RemoveAnchor(a.id));
        }
        if let Some(id) = d.local_mask {
            y = source(
                p,
                parent,
                w,
                y,
                &format!("Локально: {}", author::label(&e.doc.model, id)),
                Edit::ClearMask,
            );
        }
    }
    if d.pick.is_some() {
        caption(p, parent, w, y, "Кликните сцену · Esc отменяет выбор");
        y += 24.;
    }
    y += 6.;
    heading(p, parent, w, y, "4 · Форма и масштаб");
    y += 26.;
    for field in d.fields() {
        y = param(p, parent, d, w, y, field);
    }
    y = param(p, parent, d, w, y, Field::Seed);
    btn(
        p,
        parent,
        14.,
        y,
        w - 28.,
        "Новая вариация seed",
        Edit::NewSeed,
        false,
    );
    y += 34.;
    btn(
        p,
        parent,
        14.,
        y,
        w - 28.,
        "Узлы · дополнительная настройка",
        Edit::Advanced,
        false,
    );
    y += 36.;
    caption(p, parent, w, y, "Применение создаёт реальные объекты.");
    y += 24.;
    caption(p, parent, w, y, "Подробные метрики и варианты — внизу.");
}
fn advanced(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32, mut y: f32) {
    let d = &s.composition;
    btn(
        p,
        parent,
        14.,
        y,
        w - 28.,
        "← К параметрам",
        Edit::Advanced,
        true,
    );
    y += 34.;
    heading(p, parent, w, y, "Граф композиции");
    y += 24.;
    caption(p, parent, w, y, "Структура общая · параметры по вариантам");
    y += 24.;
    caption(p, parent, w, y, "Новые связи сбрасывают сравнение");
    y += 24.;
    let legacy = e.doc.model.design_graph();
    if !legacy.nodes.is_empty() {
        btn(
            p,
            parent,
            14.,
            y,
            w - 28.,
            if d.show_legacy {
                "Скрыть прежний граф"
            } else {
                "Прежний граф · только чтение"
            },
            Edit::LegacyGraph,
            d.show_legacy,
        );
        y += 34.;
        if d.show_legacy {
            use crate::spaces::graph_editor as old;
            caption(p, parent, w, y, "Исходные узлы сохранены без изменений");
            y += 24.;
            for n in &legacy.nodes {
                heading(
                    p,
                    parent,
                    w,
                    y,
                    &format!("{} · {}", n.id, old::node_label(&n.kind)),
                );
                y += 24.;
                let links = n
                    .inputs
                    .iter()
                    .flatten()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                if !links.is_empty() {
                    caption(p, parent, w, y, format!("Входы: {links}"));
                    y += 22.;
                }
                for param in old::node_params(&n.kind) {
                    if let Some(value) = old::param_value(&n.kind, param) {
                        caption(
                            p,
                            parent,
                            w,
                            y,
                            format!("{}: {}", old::param_label_for(&n.kind, param), value),
                        );
                        y += 22.;
                    }
                }
            }
            caption(p, parent, w, y, "Новые узлы ниже");
            y += 26.;
        }
    }
    let mut nodes = d.graph.nodes.iter().collect::<Vec<_>>();
    nodes.sort_by_key(|n| n.id);
    // Each node shows its actual incoming wire source IDs. Clicking opens ports;
    // adding a duplicate copies inputs, then users rewire a compatible port.
    for n in nodes {
        let label = format!("{} · {}", n.id.0, author::operator_label(&n.operator));
        btn(
            p,
            parent,
            14.,
            y,
            w - 28.,
            &label,
            Edit::SelectNode(n.id),
            d.selected_node == Some(n.id),
        );
        y += 30.;
        let from = d
            .graph
            .edges
            .iter()
            .filter(|edge| edge.to == n.id)
            .map(|edge| format!("{}←{}", author::port_label(edge.port), edge.from.0))
            .collect::<Vec<_>>()
            .join("  ");
        if !from.is_empty() {
            caption(p, parent, w, y, short(&from, 45));
            y += 24.;
        }
        if d.selected_node != Some(n.id) {
            continue;
        }
        if let Operator::Field { style, .. } = n.operator {
            y = styles(p, parent, w, y, Some(style), Some(n.id));
        }
        for field in d.advanced_fields(n.id) {
            y = param(p, parent, d, w, y, field);
        }
        if matches!(
            n.operator,
            Operator::Field { .. } | Operator::Network { .. } | Operator::ResidualZones { .. }
        ) {
            btn(
                p,
                parent,
                14.,
                y,
                w - 28.,
                "Копировать узел с его входами",
                Edit::CloneNode(n.id),
                false,
            );
            y += 34.;
        }
        if d.can_delete_node(n.id) {
            btn(
                p,
                parent,
                14.,
                y,
                w - 28.,
                "Удалить несвязанный узел",
                Edit::DeleteNode(n.id),
                false,
            );
            y += 34.;
        }
        for &(port, _) in n.operator.inputs() {
            let current = d
                .graph
                .edges
                .iter()
                .find(|edge| edge.to == n.id && edge.port == port)
                .map(|edge| edge.from);
            let label = format!(
                "{} ← {}",
                author::port_label(port),
                current.map_or("—".into(), |v| v.0.to_string())
            );
            btn(
                p,
                parent,
                14.,
                y,
                w - 28.,
                &label,
                Edit::SelectPort(n.id, port),
                d.selected_port == Some((n.id, port)),
            );
            y += 31.;
            if d.selected_port == Some((n.id, port)) {
                let candidates = d.compatible_sources(n.id, port);
                if candidates.len() <= 1 {
                    caption(p, parent, w, y, "Нет других узлов того же типа");
                    y += 23.;
                }
                for id in candidates {
                    let label = d
                        .graph
                        .nodes
                        .iter()
                        .find(|n| n.id == id)
                        .map(|n| format!("{} · {}", id.0, author::operator_label(&n.operator)))
                        .unwrap_or_default();
                    btn(
                        p,
                        parent,
                        28.,
                        y,
                        w - 42.,
                        &label,
                        Edit::Rewire(id),
                        current == Some(id),
                    );
                    y += 30.;
                }
            }
        }
        y += 5.;
    }
}
/// Fixed footer outside the scrolling body; variants, result and Apply remain
/// reachable even at the minimum window size.
pub(super) fn footer(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32, h: f32) {
    let d = &s.composition;
    let split = (w - 38.) / 3.;
    let footer = p.panel(parent, bounds(0., h - 146., w, 146.), PANEL, true);
    for (i, label) in SLOT_LABELS.iter().enumerate() {
        let style = match d.slot_style(i) {
            Some(RecipeStyle::Bioflow) => " · Био",
            Some(RecipeStyle::GreenRooms) => " · Ком",
            Some(RecipeStyle::Radial) => " · Луч",
            None => "",
        };
        let state = if d.has_slot(i) {
            " ✓"
        } else if d.saved_slots[i].is_some() {
            " *"
        } else {
            ""
        };
        let name = format!("{label}{style}{state}");
        btn(
            p,
            footer,
            14. + i as f32 * (split + 5.),
            9.,
            split,
            &name,
            Edit::Variant(i as u8),
            d.selected_slot == i,
        );
    }
    let mut status = if d.busy || d.requested {
        "Расчёт · можно двигать камеру".to_string()
    } else if d.pick.is_some() {
        "Выбор исходника в сцене".into()
    } else if let Some(err) = &d.error {
        format!("Не построено: {err}")
    } else if let Some((serial, value)) = d.preview(e.load_epoch, e.doc.model.revision()) {
        let m = &value.result().metrics;
        let prefix = if d.rendered_serial == Some(serial) {
            "Готово"
        } else {
            "Подготовка 3D…"
        };
        let attraction = m
            .max_attractor_distance_m
            .map_or(String::new(), |v| format!(" · макс. до притяж. {v:.1} м"));
        format!(
            "{prefix} · {:.1} м дорожек · {:.0} м² зон
Входы {}/{}{attraction}",
            m.path_length_m, m.zone_area_m2, m.reachable_entrances, m.required_entrances
        )
    } else if d.entrance_count() < 2 {
        "Отметьте минимум два входа".into()
    } else {
        "Выберите вариант или рассчитайте".into()
    };
    if let Some(issue) = &d.render_issue {
        status = issue.clone();
    }
    p.text(
        footer,
        14.,
        42.,
        w - 28.,
        41.,
        short(&status, 130),
        12.,
        if d.error.is_some() || d.render_issue.is_some() {
            Color::srgb(1., 0.67, 0.67)
        } else {
            MUTE
        },
    );
    let half = (w - 34.) / 2.;
    if d.ready() && !d.busy && !d.requested {
        btn(
            p,
            footer,
            14.,
            88.,
            half,
            "Рассчитать",
            Edit::Preview,
            false,
        );
    } else {
        p.disabled_button(footer, 14., 88., half, 28., "Рассчитать");
    }
    btn(
        p,
        footer,
        20. + half,
        88.,
        half,
        "Отмена",
        Edit::Close,
        false,
    );
    if d.can_apply(e) {
        btn(
            p,
            footer,
            14.,
            116.,
            w - 28.,
            "Применить",
            Edit::Apply,
            true,
        );
    } else {
        p.disabled_button(footer, 14., 116., w - 28., 28., "Применить");
    }
}
