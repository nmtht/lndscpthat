//! Native Vision welcome, linked album and media presentation. Photos are
//! actual project attachments, not decorative placeholders.
use super::*;
use crate::spaces::vision_media::{Thumbnail, ThumbnailCache};

fn fit_image(p: &mut Painter, parent: Entity, area: Rect, image: Handle<Image>, size: Vec2) {
    let scale = (area.width() / size.x).min(area.height() / size.y).max(0.);
    let size = size * scale;
    let at = area.center() - size * 0.5;
    p.measure(parent, area.max.y);
    p.cmd.spawn((
        ChildOf(parent),
        rect(at.x, at.y, size.x, size.y),
        ImageNode::new(image),
    ));
}

pub(super) fn card_thumbnail(
    p: &mut Painter,
    parent: Entity,
    area: Rect,
    note: EntityId,
    cache: &ThumbnailCache,
) {
    if let Some(thumb) = cache.get(note) {
        p.panel(parent, area, BG, true);
        match thumb {
            Thumbnail::Ready { image, size } => fit_image(p, parent, area, image.clone(), *size),
            Thumbnail::Pending | Thumbnail::Invalid => p.text(
                parent,
                area.min.x + 5.,
                area.min.y + 4.,
                (area.width() - 10.).max(1.),
                (area.height() - 8.).max(1.),
                if matches!(thumb, Thumbnail::Pending) {
                    "Фото загружается…"
                } else {
                    "Фото недоступно"
                },
                12.,
                MUTE,
            ),
        }
    }
}

/// First-run empty board; direct actions also remain available in the toolbar.
pub(super) fn welcome(p: &mut Painter, parent: Entity, size: Vec2) {
    let w = (size.x - 36.).clamp(220., 620.);
    let x = (size.x - w) * 0.5;
    let y = ((size.y - 310.) * 0.38).max(10.);
    p.text(parent, x, y, w, 36., "С чего начнём?", 26., LIGHT);
    p.text(parent,x,y+44.,w,54.,"Соберите исходные данные, идеи и изображения. Свяжите их на доске и оформите листы альбома.",15.,MUTE);
    for (i, (title, subtitle, action, button)) in [
        (
            "Исходные данные",
            "Границы, здания и сети из DWG",
            Action::VisionStartImport,
            "Импорт DWG",
        ),
        (
            "Идеи",
            "Заметки, фото и связи между карточками",
            Action::NewNote,
            "Добавить идею",
        ),
        (
            "Альбом",
            "Листы с изображениями и идеями",
            Action::VisionAlbum(true),
            "Открыть альбом",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let at = y + 106. + i as f32 * 68.;
        let card = p.panel(parent, bounds(x, at, w, 60.), PANEL, true);
        let button_w = (w * 0.40).clamp(108., 165.);
        p.text(card, 12., 8., w - button_w - 28., 23., title, 16., LIGHT);
        p.text(card, 12., 31., w - button_w - 28., 22., subtitle, 12., MUTE);
        p.button(
            card,
            w - button_w - 10.,
            12.,
            button_w,
            36.,
            button,
            action,
            i == 0,
        );
    }
}

fn sheets(project: &Project) -> Vec<(EntityId, EntityId, &str)> {
    project
        .records()
        .iter()
        .filter_map(|(id, artifact)| match artifact {
            Artifact::Sheet { note, title } => Some((*id, *note, title.as_str())),
            _ => None,
        })
        .collect()
}
pub(super) fn album(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    size: Vec2,
    cache: &ThumbnailCache,
) {
    let pages = sheets(&e.doc.model);
    let w = (size.x - 28.).max(1.);
    p.text(
        parent,
        14.,
        10.,
        (w - 130.).max(1.),
        34.,
        "Альбом проекта",
        22.,
        LIGHT,
    );
    p.button(
        parent,
        (size.x - 126.).max(2.),
        10.,
        112.,
        32.,
        "На доску",
        Action::VisionAlbum(false),
        false,
    );
    if pages.is_empty() {
        let x = (size.x - ((size.x - 36.).min(480.))) * 0.5;
        let w = (size.x - 36.).clamp(1., 480.);
        let y = (size.y * 0.30).max(60.);
        p.text(parent, x, y, w, 30., "Пока нет листов", 20., LIGHT);
        p.text(parent,x,y+40.,w,80.,"Создайте идею на доске, добавьте фото и нажмите «Добавить лист альбома» в карточке. Лист сохранит связь с исходной идеей.",15.,MUTE);
        p.button(
            parent,
            x,
            y + 130.,
            (w * 0.48).max(1.),
            34.,
            "На доску",
            Action::VisionAlbum(false),
            true,
        );
        p.button(
            parent,
            x + w * 0.52,
            y + 130.,
            (w * 0.48).max(1.),
            34.,
            "Добавить идею",
            Action::NewNote,
            false,
        );
        return;
    }
    let index = s
        .vision
        .page
        .and_then(|id| pages.iter().position(|p| p.0 == id))
        .unwrap_or(0);
    let (id, note, title) = pages[index];
    let nav_y = 52.;
    p.text(
        parent,
        14.,
        nav_y + 4.,
        w - 110.,
        28.,
        format!("Лист {} / {}", index + 1, pages.len()),
        14.,
        MUTE,
    );
    if index > 0 {
        p.button(
            parent,
            size.x - 116.,
            nav_y,
            48.,
            31.,
            "←",
            Action::VisionAlbumPage(pages[index - 1].0),
            false,
        );
    } else {
        p.disabled_button(parent, size.x - 116., nav_y, 48., 31., "←");
    }
    if index + 1 < pages.len() {
        p.button(
            parent,
            size.x - 62.,
            nav_y,
            48.,
            31.,
            "→",
            Action::VisionAlbumPage(pages[index + 1].0),
            false,
        );
    } else {
        p.disabled_button(parent, size.x - 62., nav_y, 48., 31., "→");
    }
    // At most five visible neighboring page buttons; arrows reach every page.
    let start = index.saturating_sub(2).min(pages.len().saturating_sub(5));
    let visible = &pages[start..(start + 5).min(pages.len())];
    let cell = (w - (visible.len().saturating_sub(1) as f32) * 6.) / visible.len() as f32;
    for (i, (page, _, title)) in visible.iter().enumerate() {
        p.button(
            parent,
            14. + i as f32 * (cell + 6.),
            90.,
            cell,
            32.,
            &short(title, 18),
            Action::VisionAlbumPage(*page),
            *page == id,
        );
    }
    let top = 133.;
    let page = p.panel(
        parent,
        bounds(14., top, w, (size.y - top - 12.).max(1.)),
        PANEL,
        true,
    );
    let h = (size.y - top - 12.).max(1.);
    p.text(page, 14., 12., w - 28., 40., title, 22., LIGHT);
    p.text(
        page,
        14.,
        55.,
        w - 28.,
        24.,
        format!("Идея: {}", visual::note_title(&e.doc.model, note)),
        14.,
        MUTE,
    );
    let media_y = 84.;
    let photo_h = (h - media_y - 110.).max(30.);
    if cache.get(note).is_some() {
        card_thumbnail(p, page, bounds(14., media_y, w - 28., photo_h), note, cache);
    } else {
        let blank = p.panel(page, bounds(14., media_y, w - 28., photo_h), BG, true);
        p.text(
            blank,
            12.,
            10.,
            w - 52.,
            (photo_h - 16.).max(1.),
            "Фото можно добавить в исходной идее.",
            14.,
            MUTE,
        );
    }
    let text_y = media_y + photo_h + 6.;
    if let Some(Artifact::Note { text }) = e.doc.model.record(note) {
        p.text(
            page,
            14.,
            text_y,
            w - 28.,
            48.,
            short(text, 240),
            14.,
            LIGHT,
        );
    }
    p.button(
        page,
        14.,
        h - 40.,
        (w - 28.).min(180.),
        30.,
        "Открыть идею",
        Action::GoNote(note),
        false,
    );
}

/// Supplement to the note inspector. Returns the next available y coordinate;
/// the existing inspector can continue with links or other controls there.
#[allow(clippy::too_many_arguments)]
pub(super) fn note_extras(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    mut y: f32,
    note: EntityId,
    cache: &ThumbnailCache,
) -> f32 {
    let project = &e.doc.model;
    p.text(parent, 14., y, w - 28., 25., "Фото идеи", 16., LIGHT);
    y += 28.;
    if let Some(media) = project.vision().media.get(&note) {
        card_thumbnail(p, parent, bounds(14., y, w - 28., 126.), note, cache);
        y += 132.;
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            20.,
            short(&media.source_basename, 35),
            12.,
            MUTE,
        );
        y += 24.;
    } else {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            38.,
            "Один PNG или JPEG · до 8 МиБ",
            13.,
            MUTE,
        );
        y += 42.;
    }
    let half = (w - 34.) * 0.5;
    if s.vision.busy {
        p.disabled_button(parent, 14., y, w - 28., 34., "Читаем фото…");
    } else {
        p.button(
            parent,
            14.,
            y,
            half,
            34.,
            if project.vision().media.contains_key(&note) {
                "Заменить фото"
            } else {
                "Выбрать фото"
            },
            Action::VisionPhotoBrowse(note),
            false,
        );
        p.button(
            parent,
            20. + half,
            y,
            half,
            34.,
            "Путь к файлу",
            Action::VisionPhotoPath(note),
            false,
        );
    }
    y += 40.;
    if project.vision().media.contains_key(&note) && !s.vision.busy {
        full(
            p,
            parent,
            w,
            y,
            "Удалить вложение",
            Action::VisionPhotoRemove(note),
        );
        y += 40.;
    }
    let zones = project.zones_for_idea(note);
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        26.,
        format!("Функциональные зоны · {}", zones.len()),
        16.,
        LIGHT,
    );
    y += 30.;
    if zones.is_empty() {
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            48.,
            "Свяжите зону с этой идеей в Концепции.",
            13.,
            MUTE,
        );
        y += 52.;
    }
    for zone in zones {
        if let Some(Artifact::Surface { surface }) = project.record(zone) {
            let name = surface
                .functional
                .as_ref()
                .map_or(surface.label.as_str(), |f| f.name.as_str());
            full(p, parent, w, y, &short(name, 30), Action::GoZone(zone));
            y += 39.;
        }
    }
    y
}
