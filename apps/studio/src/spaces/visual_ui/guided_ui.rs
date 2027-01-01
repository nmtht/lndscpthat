//! Direct generative workflow: a contour, a visual preset, controls, a real
//! preview and an explicit Apply. Advanced graph remains optional.
use super::*;
use crate::spaces::{
    graph_editor as graph,
    guided_editor::{self as guided, Edit as G, Mode, Pick},
};
use project::design_graph::GraphNodeKind;
fn a(edit: G) -> Action {
    Action::Guided(edit)
}
fn txt(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    text: impl Into<String>,
    size: f32,
    color: Color,
) {
    p.text(parent, 14., y, w - 28., 30., text, size, color)
}
fn btn(p: &mut Painter, parent: Entity, w: f32, y: f32, text: &str, edit: G, on: bool) {
    p.button(parent, 14., y, w - 28., 32., text, a(edit), on)
}
fn shortened(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.into()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}
#[allow(clippy::too_many_arguments)]
fn choose_row(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    e: &Editor,
    s: &State,
    kind: Pick,
    title: &str,
    id: Option<EntityId>,
) {
    txt(
        p,
        parent,
        w,
        y,
        format!(
            "{title}: {}",
            id.map(|id| shortened(&guided::label(&e.doc.model, id), 26))
                .unwrap_or_else(|| "не выбрано".into())
        ),
        14.,
        LIGHT,
    );
    let half = (w - 34.) / 2.;
    p.button(
        parent,
        14.,
        y + 29.,
        half,
        31.,
        if s.guided.pick == Some(kind) {
            "Кликните на плане"
        } else {
            "Указать на плане"
        },
        a(G::Pick(kind)),
        s.guided.pick == Some(kind),
    );
    p.button(
        parent,
        20. + half,
        y + 29.,
        half,
        31.,
        "Нарисовать",
        a(G::Draw(kind)),
        false,
    );
}
pub(super) fn inspector(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) {
    let g = &s.guided;
    txt(
        p,
        parent,
        w,
        12.,
        if g.existing.is_some() {
            "Редактировать композицию"
        } else {
            "Создать композицию"
        },
        20.,
        LIGHT,
    );
    let third = (w - 40.) / 3.;
    for (i, (name, m)) in [
        ("Зоны", Mode::Zones),
        ("Дорожки", Mode::Paths),
        ("Биопоток", Mode::Flow),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            parent,
            14. + i as f32 * (third + 6.),
            50.,
            third,
            33.,
            name,
            a(G::Mode(m)),
            g.mode() == m,
        );
    }
    let half = (w - 34.) / 2.;
    if g.ready() && !g.busy {
        p.button(
            parent,
            14.,
            94.,
            half,
            36.,
            "Предпросмотр",
            a(G::Preview),
            g.preview.is_some(),
        );
    } else {
        p.disabled_button(
            parent,
            14.,
            94.,
            half,
            36.,
            if g.busy {
                "Вычисляется…"
            } else {
                "Предпросмотр"
            },
        );
    }
    let applicable = !g.busy
        && g.preview.as_ref().is_some_and(|v| {
            v.revision == e.doc.model.revision()
                && (v.graph_changed
                    || v.aggregate.diff.added + v.aggregate.diff.updated + v.aggregate.diff.removed
                        > 0)
        });
    if applicable {
        p.button(
            parent,
            20. + half,
            94.,
            half,
            36.,
            "Применить",
            a(G::Apply),
            true,
        );
    } else {
        p.disabled_button(parent, 20. + half, 94., half, 36., "Применить");
    }
    if let Some(preview) = &g.preview {
        let v = &preview.aggregate;
        txt(
            p,
            parent,
            w,
            139.,
            format!(
                "{} дорожек · {} зон · {:.1} м²",
                v.paths.len(),
                v.zones.len(),
                v.zones.iter().map(|x| x.area_m2).sum::<f64>()
            ),
            13.,
            LIGHT,
        );
        txt(
            p,
            parent,
            w,
            164.,
            format!(
                "+{} · изменить {} · убрать {} · защитить {}",
                v.diff.added, v.diff.updated, v.diff.removed, v.diff.protected
            ),
            12.,
            MUTE,
        );
        btn(
            p,
            parent,
            w,
            189.,
            "Убрать предпросмотр",
            G::ClearPreview,
            false,
        );
    } else if g.busy {
        txt(
            p,
            parent,
            w,
            139.,
            "Вычисляем настоящую геометрию…",
            14.,
            LIGHT,
        );
        btn(
            p,
            parent,
            w,
            189.,
            "Отменить вычисление",
            G::ClearPreview,
            false,
        );
    } else {
        txt(
            p,
            parent,
            w,
            139.,
            "1. Область  →  2. Узор  →  3. Предпросмотр",
            12.,
            MUTE,
        );
        txt(
            p,
            parent,
            w,
            165.,
            "Ничего не создаётся до применения",
            12.,
            MUTE,
        );
    }
    let mut y = 233.;
    choose_row(p, parent, w, y, e, s, Pick::Boundary, "Область", g.boundary);
    y += 68.;
    if e.doc.model.site().is_some() && g.boundary.is_none() {
        btn(p, parent, w, y, "Взять границу участка", G::UseSite, false);
        y += 39.;
    }
    if g.mode() == Mode::Flow {
        choose_row(p, parent, w, y, e, s, Pick::Guide, "Направляющая", g.guide);
        y += 68.;
        choose_row(
            p,
            parent,
            w,
            y,
            e,
            s,
            Pick::Obstacle,
            "Запрет (не обязателен)",
            g.obstacle,
        );
        y += 68.;
        if g.obstacle.is_some() {
            btn(p, parent, w, y, "Убрать запрет", G::ClearObstacle, false);
            y += 39.;
        }
    }
    p.block(parent, 14., y, w - 28., 1., Color::srgb(0.24, 0.24, 0.24));
    y += 14.;
    txt(p, parent, w, y, "2. Выберите узор", 17., LIGHT);
    y += 35.;
    match &g.kind {
        GraphNodeKind::ZonePattern { pattern, .. } => {
            for (i, m) in graph::ZONE_PATTERNS.into_iter().enumerate() {
                p.button(
                    parent,
                    14. + (i % 2) as f32 * (half + 6.),
                    y + (i / 2) as f32 * 37.,
                    half,
                    31.,
                    shortened(graph::zone_label(m), 19).as_str(),
                    a(G::Zone(m)),
                    *pattern == m,
                );
            }
            y += 3. * 37.;
        }
        GraphNodeKind::PathPattern { pattern, .. } => {
            for (i, m) in graph::PATH_PATTERNS.into_iter().enumerate() {
                p.button(
                    parent,
                    14. + (i % 2) as f32 * (half + 6.),
                    y + (i / 2) as f32 * 37.,
                    half,
                    31.,
                    shortened(graph::path_label(m), 19).as_str(),
                    a(G::Path(m)),
                    *pattern == m,
                );
            }
            y += 5. * 37.;
        }
        GraphNodeKind::FlowField { options } => {
            for m in graph::FLOW_PRESETS {
                btn(
                    p,
                    parent,
                    w,
                    y,
                    graph::flow_label(m),
                    G::Flow(m),
                    options.preset == m,
                );
                p.text(
                    parent,
                    17.,
                    y + 36.,
                    w - 34.,
                    33.,
                    graph::flow_description(m),
                    12.,
                    MUTE,
                );
                p.measure(parent, y + 70.);
                y += 77.;
            }
        }
        _ => {}
    }
    if let GraphNodeKind::PathPattern { safe_boundary, .. } = &g.kind {
        btn(
            p,
            parent,
            w,
            y,
            if *safe_boundary {
                "✓ Отступ ширины от края"
            } else {
                "○ Ось до границы"
            },
            G::Safe(!*safe_boundary),
            *safe_boundary,
        );
        y += 39.;
    }
    if graph::node_params(&g.kind).contains(&graph::Param::Seed) {
        btn(
            p,
            parent,
            w,
            y,
            "Новый случайный вариант",
            G::Variant,
            false,
        );
        y += 40.;
    }
    txt(p, parent, w, y, "Параметры", 16., LIGHT);
    y += 34.;
    for param in graph::node_params(&g.kind) {
        if let Some(value) = graph::param_value(&g.kind, param) {
            let left = (w * 0.48).max(95.);
            p.text(
                parent,
                14.,
                y + 5.,
                left - 10.,
                29.,
                shortened(graph::param_label_for(&g.kind, param), 19),
                12.5,
                MUTE,
            );
            let x = 14. + left;
            let remaining = w - x - 14.;
            p.button(parent, x, y, 30., 31., "−", a(G::Nudge(param, -1)), false);
            p.button(
                parent,
                x + 34.,
                y,
                remaining - 68.,
                31.,
                shortened(&value, 11).as_str(),
                a(G::Parameter(param)),
                false,
            );
            p.button(
                parent,
                w - 44.,
                y,
                30.,
                31.,
                "+",
                a(G::Nudge(param, 1)),
                false,
            );
            y += 37.;
        }
    }
    if g.existing.is_some() {
        btn(p, parent, w, y, "Новый независимый набор", G::New, false);
        y += 40.;
        btn(
            p,
            parent,
            w,
            y,
            "Открыть граф (расширенный)",
            G::Advanced,
            false,
        );
        y += 40.;
    } else {
        let recipes = guided::recipes(&e.doc.model);
        if !recipes.is_empty() {
            txt(p, parent, w, y, "Ранее созданные наборы", 15., LIGHT);
            y += 34.;
            for (id, req) in recipes.into_iter().take(6) {
                btn(
                    p,
                    parent,
                    w,
                    y,
                    &shortened(
                        &format!(
                            "{} · {}",
                            guided::recipe_label(&req),
                            guided::label(&e.doc.model, req.boundary)
                        ),
                        36,
                    ),
                    G::Load(id),
                    false,
                );
                y += 38.;
            }
        }
    }
    btn(p, parent, w, y, "Закрыть генерацию", G::Close, false);
}
