//! Functional meaning of a Concept surface: semantic role and actual links to
//! Vision notes. This editor does not change the authoritative polygon,
//! its tint, or already-linked Detail construction records.
use super::*;
use project::ZoneKind;

pub(super) fn kind_label(kind: ZoneKind) -> &'static str {
    match kind {
        ZoneKind::Activity => "Активность",
        ZoneKind::Recreation => "Отдых",
        ZoneKind::Circulation => "Движение",
        ZoneKind::Planting => "Озеленение",
        ZoneKind::Service => "Сервис",
        ZoneKind::Mixed => "Смешанная",
        ZoneKind::Custom => "Другая",
    }
}

/// Semantic plan colors are an overlay; never overwrite the authored tint or construction.
pub(super) fn kind_color(kind: ZoneKind) -> Color {
    let (r, g, b) = match kind {
        ZoneKind::Activity => (0.79, 0.44, 0.25),
        ZoneKind::Recreation => (0.35, 0.55, 0.73),
        ZoneKind::Circulation => (0.68, 0.65, 0.53),
        ZoneKind::Planting => (0.30, 0.57, 0.34),
        ZoneKind::Service => (0.62, 0.43, 0.55),
        ZoneKind::Mixed => (0.65, 0.54, 0.36),
        ZoneKind::Custom => (0.45, 0.49, 0.55),
    };
    Color::srgba(r, g, b, 0.78)
}

/// Append to the selected Concept surface inspector; returns the end y for
/// subsequent construction/tint controls in its existing scroll container.
pub(super) fn inspector(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    w: f32,
    mut y: f32,
    surface_id: EntityId,
) -> f32 {
    let model = &e.doc.model;
    let Some(Artifact::Surface { surface }) = model.record(surface_id) else {
        return y;
    };
    p.text(parent, 14., y, w - 28., 26., "Назначение зоны", 18., LIGHT);
    y += 32.;
    if let Some(zone) = &surface.functional {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            22.,
            format!("{} · {}", kind_label(zone.kind), short(&zone.name, 30)),
            14.,
            LIGHT,
        );
        y += 27.;
    } else {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            40.,
            "Сейчас это свободный эскиз. Выберите назначение зоны.",
            13.,
            MUTE,
        );
        y += 45.;
    }
    let half = (w - 34.) * 0.5;
    for (i, kind) in [
        ZoneKind::Activity,
        ZoneKind::Recreation,
        ZoneKind::Circulation,
        ZoneKind::Planting,
        ZoneKind::Service,
        ZoneKind::Mixed,
        ZoneKind::Custom,
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            parent,
            14. + (i % 2) as f32 * (half + 6.),
            y + (i / 2) as f32 * 36.,
            half,
            31.,
            kind_label(kind),
            Action::ZoneType(kind),
            surface
                .functional
                .as_ref()
                .is_some_and(|zone| zone.kind == kind),
        );
    }
    y += 146.;
    if let Some(zone) = &surface.functional {
        full(p, parent, w, y, "Название зоны…", Action::ZoneEditName);
        y += 40.;
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            56.,
            if zone.description.trim().is_empty() {
                "Опишите назначение, характер и сценарии использования.".into()
            } else {
                short(&zone.description, 160)
            },
            13.,
            MUTE,
        );
        y += 60.;
        full(p, parent, w, y, "Описание…", Action::ZoneEditDescription);
        y += 40.;
    }
    let secondary = surface
        .functional
        .as_ref()
        .map_or(&[][..], |zone| zone.idea_ids.as_slice());
    let n = secondary.len() + usize::from(surface.note.is_some_and(|id| !secondary.contains(&id)));
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        25.,
        format!("Идеи Видения · {n}"),
        16.,
        LIGHT,
    );
    y += 30.;
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        38.,
        "Отметьте связанные идеи или откройте карточку стрелкой.",
        13.,
        MUTE,
    );
    y += 43.;
    // Linked ideas first, including the original primary note. Each other
    // existing note remains reachable through the inspector's scroll.
    let mut notes = model
        .records()
        .iter()
        .filter_map(|(id, record)| matches!(record, Artifact::Note { .. }).then_some(*id))
        .collect::<Vec<_>>();
    notes.sort_by_key(|id| (!secondary.contains(id) && surface.note != Some(*id), *id));
    if notes.is_empty() {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            48.,
            "Сначала создайте идею в пространстве «Видение».",
            13.,
            MUTE,
        );
        y += 53.;
    }
    for id in notes {
        let primary = surface.note == Some(id);
        let linked = primary || secondary.contains(&id);
        let title = short(&visual::note_title(model, id), 21);
        let label = if primary {
            format!("Основная: {title}")
        } else if linked {
            format!("✓ {title}")
        } else {
            format!("+ {title}")
        };
        if primary {
            // The old primary association is immutable in this semantic
            // editor; do not show a removable button that does nothing.
            p.text(parent, 15., y + 6., w - 72., 27., label, 13., LIGHT);
        } else {
            p.button(
                parent,
                14.,
                y,
                w - 73.,
                31.,
                &label,
                Action::ZoneIdeaToggle(id),
                linked,
            );
        }
        p.button(parent, w - 53., y, 39., 31., "→", Action::GoNote(id), false);
        y += 36.;
    }
    if surface.functional.is_some() {
        y += 8.;
        full(
            p,
            parent,
            w,
            y,
            "Сбросить назначение зоны",
            Action::ZoneClear,
        );
        y += 42.;
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            52.,
            "Контур, цвет и исходная основная идея сохранятся. Дополнительные связи будут удалены.",
            12.,
            MUTE,
        );
        y += 57.;
    }
    y
}
