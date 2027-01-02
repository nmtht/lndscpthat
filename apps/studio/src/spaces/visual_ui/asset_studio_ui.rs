//! Native independent Asset Studio. Actual C render target; no fabricated
//! product thumbnail. The modal owns input, with project scene behind it.
use super::*;
use crate::spaces::visual::asset_studio::{self as a, Edit, Field};
fn act(edit: Edit) -> Action {
    Action::AssetStudio(edit)
}
fn clip(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!(
            "{}…",
            s.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    } else {
        s.to_owned()
    }
}
#[allow(clippy::too_many_arguments)]
fn button(
    p: &mut Painter,
    parent: Entity,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    edit: Edit,
    enabled: bool,
    on: bool,
) {
    if enabled {
        p.button(parent, x, y, w, 32., label, act(edit), on);
    } else {
        p.disabled_button(parent, x, y, w, 32., label);
    }
}
fn field(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    state: &a::State,
    f: Field,
    browse: bool,
) {
    let value = state.value(f);
    let display = if value.is_empty() {
        "Не указано".into()
    } else {
        clip(&value, ((w - 24.) / 7.).max(10.) as usize)
    };
    p.text(parent, 0., y, w, 18., f.label(), 12., MUTE);
    let width = if browse { w - 66. } else { w };
    button(
        p,
        parent,
        0.,
        y + 19.,
        width,
        &display,
        Edit::Field(f),
        !state.busy,
        false,
    );
    if browse {
        button(
            p,
            parent,
            w - 60.,
            y + 19.,
            60.,
            "Обзор…",
            Edit::Browse(f),
            !state.busy,
            false,
        );
    }
}
fn list_page(p: &mut Painter, parent: Entity, s: &State, w: f32, h: f32) {
    let a = &s.asset_studio;
    let rw = w - 2.;
    button(
        p,
        parent,
        0.,
        0.,
        rw,
        &if a.query.is_empty() {
            "Поиск по библиотеке".into()
        } else {
            clip(&a.query, 50)
        },
        Edit::Field(Field::Search),
        !a.busy,
        false,
    );
    let filters = ["Все", "МАФ", "Свет", "Материалы", "Растения", "Прочее"];
    for (i, label) in filters.into_iter().enumerate() {
        let col = i % 3;
        let row = i / 3;
        let cw = (rw - 12.) / 3.;
        button(
            p,
            parent,
            col as f32 * (cw + 6.),
            40. + row as f32 * 38.,
            cw,
            label,
            Edit::Filter(i as u8),
            true,
            a.filter == i as u8,
        );
    }
    let rows = a.rows();
    let max = ((h - 270.) / 56.).floor().max(1.) as usize;
    let offset = a.list_offset.min(rows.len().saturating_sub(max));
    if rows.is_empty() {
        p.text(
            parent,
            0.,
            132.,
            rw,
            70.,
            if a.entries.is_empty() {
                "Библиотека пока пуста. Импортируйте .lta или создайте ассет."
            } else {
                "Ничего не найдено. Измените поиск или фильтр."
            },
            14.,
            MUTE,
        );
    }
    for (row, i) in rows.iter().skip(offset).take(max).copied().enumerate() {
        let e = &a.entries[i];
        let top = 123. + row as f32 * 56.;
        let r = p.panel(
            parent,
            bounds(0., top, rw, 50.),
            if a.selected == Some(i) { ACTIVE } else { PANEL },
            true,
        );
        p.cmd.entity(r).insert(act(Edit::Choose(i)));
        p.text(
            r,
            10.,
            5.,
            rw - 24.,
            22.,
            clip(&e.manifest.name, 42),
            15.,
            LIGHT,
        );
        p.text(
            r,
            10.,
            28.,
            rw - 24.,
            19.,
            clip(
                &format!(
                    "{} · v{} · {}",
                    a::kind_label(e.manifest.kind),
                    a::version_label(&e.identity.version),
                    e.manifest
                        .manufacturer
                        .as_deref()
                        .unwrap_or("производитель не указан")
                ),
                58,
            ),
            11.5,
            MUTE,
        );
    }
    let footer = h - 103.;
    if rows.len() > max {
        button(
            p,
            parent,
            0.,
            footer - 39.,
            (rw - 7.) / 2.,
            "Предыдущие",
            Edit::Scroll(-1),
            offset > 0,
            false,
        );
        button(
            p,
            parent,
            (rw + 7.) / 2.,
            footer - 39.,
            (rw - 7.) / 2.,
            "Следующие",
            Edit::Scroll(1),
            offset + max < rows.len(),
            false,
        );
    }
    let half = (rw - 6.) / 2.;
    button(
        p,
        parent,
        0.,
        footer,
        half,
        "Импорт .lta…",
        Edit::Browse(Field::Import),
        !a.busy,
        false,
    );
    button(
        p,
        parent,
        half + 6.,
        footer,
        half,
        "Ввести путь…",
        Edit::Field(Field::Import),
        !a.busy,
        false,
    );
    button(
        p,
        parent,
        0.,
        footer + 40.,
        half,
        "Создать ассет",
        Edit::New,
        !a.busy,
        true,
    );
    button(
        p,
        parent,
        half + 6.,
        footer + 40.,
        half,
        "Обновить",
        Edit::Refresh,
        !a.busy,
        false,
    );
    p.text(
        parent,
        0.,
        footer + 80.,
        rw,
        20.,
        format!("{} из {} · версии неизменяемы", rows.len(), a.entries.len()),
        12.,
        MUTE,
    );
}
fn form_page(p: &mut Painter, parent: Entity, s: &State, w: f32, h: f32) {
    let a = &s.asset_studio;
    let Some(f) = &a.form else {
        return;
    };
    let tab = (w - 12.) / 3.;
    for (i, name) in ["1. Файлы", "2. Карточка", "3. Проверка"]
        .into_iter()
        .enumerate()
    {
        button(
            p,
            parent,
            i as f32 * (tab + 6.),
            0.,
            tab,
            name,
            Edit::Page(i as u8),
            !a.busy,
            a.page == i as u8,
        );
    }
    let available = h - 113.;
    match a.page {
        0 => {
            p.text(
                parent,
                0.,
                46.,
                w,
                20.,
                "Файлы · внешние карты заменяют материал 0",
                14.,
                LIGHT,
            );
            let half = (w - 6.) / 2.;
            for (i, name) in ["МАФ", "Светильник", "Материал", "Растение"]
                .into_iter()
                .enumerate()
            {
                button(
                    p,
                    parent,
                    (i % 2) as f32 * (half + 6.),
                    71. + (i / 2) as f32 * 38.,
                    half,
                    name,
                    Edit::Kind(i as u8),
                    !a.busy,
                    f.kind == i as u8,
                );
            }
            let files = [
                Field::Model,
                Field::ModelLod1,
                Field::BaseColor,
                Field::Normal,
                Field::Orm,
                Field::Occlusion,
                Field::Emissive,
                Field::Ies,
            ];
            let max = ((available - 147.) / 59.).floor().max(1.) as usize;
            let offset = a.list_offset.min(files.len().saturating_sub(max));
            for (i, field_id) in files.iter().skip(offset).take(max).enumerate() {
                field(p, parent, w, 151. + i as f32 * 59., a, *field_id, true);
            }
            if a.form_base.is_some() {
                p.text(
                    parent,
                    0.,
                    available + 1.,
                    w,
                    36.,
                    "Незаполненные пути сохраняют файлы исходной версии.",
                    12.,
                    MUTE,
                );
            }
            if files.len() > max {
                button(
                    p,
                    parent,
                    0.,
                    h - 86.,
                    (w - 6.) / 2.,
                    "Выше",
                    Edit::Scroll(-1),
                    offset > 0,
                    false,
                );
                button(
                    p,
                    parent,
                    (w + 6.) / 2.,
                    h - 86.,
                    (w - 6.) / 2.,
                    "Ниже",
                    Edit::Scroll(1),
                    offset + max < files.len(),
                    false,
                );
            }
            button(
                p,
                parent,
                0.,
                h - 46.,
                w,
                "Далее · карточка",
                Edit::Page(1),
                !a.busy,
                true,
            );
        }
        1 => {
            let fields = [
                Field::Name,
                Field::Id,
                Field::Variant,
                Field::Version,
                Field::Manufacturer,
                Field::Supplier,
                Field::SupplierUrl,
                Field::Sku,
                Field::Description,
                Field::Source,
                Field::License,
                Field::Author,
                Field::LicenseUrl,
                Field::Attribution,
                Field::Price,
                Field::Currency,
                Field::Date,
                Field::Unit,
                Field::PriceSource,
            ];
            let max = ((available - 48.) / 58.).floor().max(1.) as usize;
            let offset = a.list_offset.min(fields.len().saturating_sub(max));
            for (i, f) in fields.iter().skip(offset).take(max).enumerate() {
                field(p, parent, w, 47. + i as f32 * 58., a, *f, false);
            }
            button(
                p,
                parent,
                0.,
                h - 123.,
                w,
                if f.redistribution {
                    "Право на распространение подтверждено"
                } else {
                    "Право на распространение не указано"
                },
                Edit::Redistribution,
                !a.busy,
                f.redistribution,
            );
            button(
                p,
                parent,
                0.,
                h - 83.,
                (w - 6.) / 2.,
                "Выше",
                Edit::Scroll(-1),
                offset > 0,
                false,
            );
            button(
                p,
                parent,
                (w + 6.) / 2.,
                h - 83.,
                (w - 6.) / 2.,
                "Ниже",
                Edit::Scroll(1),
                offset + max < fields.len(),
                false,
            );
            button(
                p,
                parent,
                0.,
                h - 43.,
                w,
                "Проверить пакет",
                Edit::Validate,
                !a.busy,
                true,
            );
        }
        _ => {
            p.text(
                parent,
                0.,
                48.,
                w,
                52.,
                "Проверка точных файлов, размеров и ресурсов пакета.",
                16.,
                LIGHT,
            );
            p.text(parent,0.,108.,w,100.,if a.candidate.is_some(){"Пакет сформирован и проверен общим валидатором. До записи ни проект, ни библиотека не изменяются."}else{"Проверьте карточку и выбранные файлы. Ошибки покажутся в строке состояния."},14.,MUTE);
            button(
                p,
                parent,
                0.,
                215.,
                w,
                "Повторная проверка",
                Edit::Validate,
                !a.busy,
                false,
            );
            button(
                p,
                parent,
                0.,
                h - 43.,
                w,
                "Сохранить в библиотеку",
                Edit::Register,
                a.candidate.is_some() && !a.busy && !a.registered,
                true,
            );
        }
    }
}
fn preview(
    p: &mut Painter,
    parent: Entity,
    s: &State,
    e: &Editor,
    w: f32,
    h: f32,
    image: &Handle<Image>,
) {
    let a = &s.asset_studio;
    let Some(v) = &a.candidate else {
        p.text(parent, 0., 16., w, 30., "Просмотр ассета", 20., LIGHT);
        p.text(parent,0.,56.,w,90.,"Выберите карточку или проверьте файлы. Здесь будет реальная модель, а не условная иллюстрация.",14.,MUTE);
        return;
    };
    let package = &v.0;
    let m = package.manifest();
    let title_w = if a.form.is_none() && !a.upgrade_pending() {
        (w - 118.).max(80.)
    } else {
        w
    };
    p.text(
        parent,
        0.,
        0.,
        title_w,
        30.,
        clip(&m.name, (title_w / 12.5).floor().max(5.) as usize),
        20.,
        LIGHT,
    );
    p.text(
        parent,
        0.,
        31.,
        w,
        24.,
        format!(
            "{} · {} / v{} · {}",
            a::kind_label(m.kind),
            m.variant_id,
            a::version_label(&m.version),
            if a.registered {
                "В библиотеке"
            } else {
                "Не сохранён"
            }
        ),
        13.,
        MUTE,
    );
    let side = (h * if h < 590. { 0.28 } else { 0.34 })
        .min(w - 4.)
        .max(120.);
    let frame = p.panel(parent, bounds((w - side) * 0.5, 61., side, side), BG, true);
    if a.ready() {
        p.cmd.spawn((
            ChildOf(frame),
            rect(1., 1., side - 2., side - 2.),
            ImageNode::new(image.clone()),
        ));
    } else {
        p.text(
            frame,
            12.,
            16.,
            side - 24.,
            75.,
            if a.preview_details.is_empty() {
                "Подготовка предпросмотра…"
            } else {
                &a.preview_details
            },
            14.,
            MUTE,
        );
    }
    let y = side + 67.;
    let cw = (w - 24.) / 5.;
    for (i, (label, action)) in [
        ("Влево", Edit::Rotate(-1)),
        ("Вправо", Edit::Rotate(1)),
        ("−", Edit::Zoom(1)),
        ("+", Edit::Zoom(-1)),
        ("Сброс", Edit::ResetView),
    ]
    .into_iter()
    .enumerate()
    {
        button(
            p,
            parent,
            i as f32 * (cw + 6.),
            y,
            cw,
            label,
            action,
            !a.busy,
            false,
        );
    }
    let mut info_y = y + 40.;
    if package.models().len() > 1 || package.photometry().is_some() {
        let cols = package.models().len() + (usize::from(package.photometry().is_some()));
        let width = (w - 6. * cols.saturating_sub(1) as f32) / cols.max(1) as f32;
        for i in 0..package.models().len() {
            button(
                p,
                parent,
                i as f32 * (width + 6.),
                info_y,
                width,
                &format!("LOD {i}"),
                Edit::Lod(i),
                !a.busy,
                !a.photometry && a.lod == i,
            );
        }
        if package.photometry().is_some() {
            button(
                p,
                parent,
                package.models().len() as f32 * (width + 6.),
                info_y,
                width,
                "КСС IES",
                Edit::Photometry,
                !a.busy,
                a.photometry,
            );
        }
        info_y += 36.;
    }
    if a.photometry {
        p.text(
            parent,
            0.,
            info_y,
            w,
            21.,
            "Нормированная КСС · не расчёт освещённости",
            12.,
            MUTE,
        );
        info_y += 22.;
    }
    let dims = m
        .model
        .as_ref()
        .map(|v| {
            format!(
                "{:.3} × {:.3} × {:.3} м",
                v.dimensions_m[0], v.dimensions_m[1], v.dimensions_m[2]
            )
        })
        .unwrap_or_else(|| "Модель не указана".into());
    let price = m
        .price
        .as_ref()
        .map(|v| format!("{} {} / {} · {}", v.amount, v.currency, v.unit, v.as_of))
        .unwrap_or_else(|| "Не указана".into());
    let license = m
        .license
        .as_ref()
        .map(|l| {
            format!(
                "{}{}",
                l.name,
                if l.redistribution_permitted {
                    " · экспорт разрешён пользователем"
                } else {
                    " · право экспорта не указано"
                }
            )
        })
        .unwrap_or_else(|| "Не указана · только локально".into());
    let lines = [
        format!("Габариты: {dims}"),
        format!(
            "{} · {} · {}",
            m.manufacturer.as_deref().unwrap_or("Произв. не указан"),
            m.supplier.as_deref().unwrap_or("Поставщик не указан"),
            m.sku.as_deref().unwrap_or("артикул не указан")
        ),
        format!("Цена: {price}"),
        format!("Лицензия: {license}"),
        format!("SHA256: {}…", &package.identity().package_sha256[..12]),
    ];
    let compact = h < 590.;
    for (i, t) in lines.into_iter().enumerate() {
        p.text(
            parent,
            0.,
            info_y + i as f32 * 19.,
            w,
            19.,
            clip(&t, ((w - 8.) / 6.1) as usize),
            11.5,
            MUTE,
        );
    }
    let foot = h - 77.;
    if a.form.is_none() && !a.upgrade_pending() {
        button(
            p,
            parent,
            w - 110.,
            0.,
            110.,
            if a.passport {
                "К списку"
            } else {
                "Паспорт…"
            },
            Edit::Passport,
            !a.busy,
            a.passport,
        );
    }
    if !compact || a.ready() {
        p.text(
            parent,
            0.,
            info_y + 98.,
            w,
            36.,
            clip(&a.preview_details, 120),
            12.,
            MUTE,
        );
    }
    if a.upgrade_pending() {
        p.text(
            parent,
            0.,
            foot - 63.,
            w,
            62.,
            clip(&a.upgrade_description, 240),
            12.,
            LIGHT,
        );
        if a.attach_pending.is_some() {
            button(
                p,
                parent,
                0.,
                foot,
                w,
                "Назначить точную версию",
                Edit::ConfirmAttach,
                a.can_place(),
                true,
            );
        } else {
            let half = (w - 6.) / 2.;
            button(
                p,
                parent,
                0.,
                foot,
                half,
                if a.upgrade_conflict {
                    "Сохранить мои размеры"
                } else {
                    "Обновить безопасно"
                },
                Edit::Upgrade(project::asset_catalog::OverrideChoice::KeepMine),
                a.can_place() && a.upgrade_keep_ok,
                true,
            );
            button(
                p,
                parent,
                half + 6.,
                foot,
                half,
                "Размеры каталога",
                Edit::Upgrade(project::asset_catalog::OverrideChoice::UseCatalog),
                a.can_place() && a.upgrade_catalog_ok,
                false,
            );
        }
        button(
            p,
            parent,
            0.,
            foot + 38.,
            w,
            "Отмена сравнения",
            Edit::CancelUpgrade,
            true,
            false,
        );
        return;
    }
    if !a.registered && a.form.is_none() {
        button(
            p,
            parent,
            0.,
            foot,
            w,
            "Сохранить проверенный пакет",
            Edit::Register,
            !a.busy,
            true,
        );
    } else if a.registered {
        let half = (w - 6.) / 2.;
        let detail = !s.session.home
            && e.doc.active == Space::Detail
            && e.doc.model.asset_catalog_view().is_some();
        if !s.session.home && e.doc.model.asset_catalog_view().is_none() {
            p.text(
                parent,
                0.,
                foot - 20.,
                w,
                18.,
                "Файл → создайте копию проекта для ассетов",
                11.5,
                MUTE,
            );
        } else if m.model.is_none()
            || !matches!(
                m.kind,
                asset_format::AssetKind::Maf | asset_format::AssetKind::Lamp
            )
        {
            p.text(
                parent,
                0.,
                foot - 20.,
                w,
                18.,
                if s.detail_author.living.package_picker && m.kind == asset_format::AssetKind::Plant
                {
                    "Растение · назначение в черновик"
                } else {
                    "Карточка / материал · размещение пока недоступно"
                },
                11.5,
                MUTE,
            );
        }
        if s.detail_author.living.package_picker {
            let ready = a.registered
                && m.kind == asset_format::AssetKind::Plant
                && (m.model.is_none() || a.ready());
            if ready {
                p.button(
                    parent,
                    0.,
                    foot,
                    w,
                    32.,
                    "Выбрать растение в черновик",
                    Action::DetailAuthor(visual::detail_author::Edit::Living(
                        visual::living_author::Edit::AssignPackage,
                    )),
                    true,
                );
            } else {
                p.disabled_button(parent, 0., foot, w, 32., "Выберите проверенное растение");
            }
        } else if s.detail_author.material_target.is_some() {
            let ready = a.ready() && m.kind == asset_format::AssetKind::Material;
            if ready {
                p.button(
                    parent,
                    0.,
                    foot,
                    w,
                    32.,
                    "Назначить материал в черновик",
                    Action::DetailAuthor(visual::detail_author::Edit::AssignMaterial),
                    true,
                );
            } else {
                p.disabled_button(parent, 0., foot, w, 32., "Выберите проверенный материал");
            }
        } else {
            button(
                p,
                parent,
                0.,
                foot,
                half,
                "Разместить в 3D",
                Edit::Place,
                detail && a.can_place(),
                true,
            );
            button(
                p,
                parent,
                half + 6.,
                foot,
                half,
                "Заменить выбранный",
                Edit::Replace,
                detail && a.can_place() && s.choice_record(Space::Detail).is_some(),
                false,
            );
        }
        button(
            p,
            parent,
            0.,
            foot + 38.,
            half,
            "Новая версия",
            Edit::NewVersion,
            !a.busy,
            false,
        );
        button(
            p,
            parent,
            half + 6.,
            foot + 38.,
            half,
            "Экспорт .lta…",
            Edit::Field(Field::Export),
            !a.busy
                && m.license
                    .as_ref()
                    .is_some_and(|l| l.redistribution_permitted),
            false,
        );
    }
}
fn passport(p: &mut Painter, parent: Entity, s: &State, w: f32, h: f32) {
    let a = &s.asset_studio;
    let Some(pck) = &a.candidate else {
        return;
    };
    let m = pck.0.manifest();
    button(
        p,
        parent,
        0.,
        0.,
        w,
        "К списку",
        Edit::Passport,
        true,
        false,
    );
    let price = m.price.as_ref();
    let license = m.license.as_ref();
    let values = [
        ("Название", m.name.clone()),
        ("Идентификатор", m.asset_id.clone()),
        (
            "Вариант / версия",
            format!("{} / {}", m.variant_id, m.version),
        ),
        ("Описание / характеристики", m.description.clone()),
        ("Производитель", m.manufacturer.clone().unwrap_or_default()),
        ("Поставщик", m.supplier.clone().unwrap_or_default()),
        ("Артикул", m.sku.clone().unwrap_or_default()),
        ("Источник", m.source_url.clone().unwrap_or_default()),
        ("URL поставщика", m.supplier_url.clone().unwrap_or_default()),
        (
            "Лицензия",
            license.map_or(String::new(), |l| l.name.clone()),
        ),
        (
            "Автор",
            license.and_then(|l| l.author.clone()).unwrap_or_default(),
        ),
        (
            "URL лицензии",
            license.and_then(|l| l.url.clone()).unwrap_or_default(),
        ),
        (
            "Атрибуция",
            license
                .and_then(|l| l.attribution.clone())
                .unwrap_or_default(),
        ),
        (
            "Цена",
            price.map_or(String::new(), |p| {
                format!("{} {} / {} · {}", p.amount, p.currency, p.unit, p.as_of)
            }),
        ),
        (
            "Источник цены",
            price.and_then(|p| p.source.clone()).unwrap_or_default(),
        ),
        ("SHA256 пакета", pck.0.identity().package_sha256.clone()),
        (
            "Ресурсы",
            m.resources
                .iter()
                .map(|r| format!("{} · {} байт · {}…", r.name, r.bytes, &r.sha256[..12]))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    ];
    let max = ((h - 87.) / 67.).floor().max(1.) as usize;
    let offset = a.list_offset.min(values.len().saturating_sub(max));
    for (i, (label, value)) in values.iter().skip(offset).take(max).enumerate() {
        let y = 45. + i as f32 * 67.;
        p.text(parent, 0., y, w, 19., *label, 12., MUTE);
        p.text(
            parent,
            0.,
            y + 19.,
            w,
            44.,
            if value.is_empty() {
                "Не указано".into()
            } else {
                clip(value, ((w - 4.) / 6. * 2.) as usize)
            },
            13.,
            LIGHT,
        );
    }
    button(
        p,
        parent,
        0.,
        h - 38.,
        (w - 6.) / 2.,
        "Выше",
        Edit::Scroll(-1),
        offset > 0,
        false,
    );
    button(
        p,
        parent,
        (w + 6.) / 2.,
        h - 38.,
        (w - 6.) / 2.,
        "Ниже",
        Edit::Scroll(1),
        offset + max < values.len(),
        false,
    );
}
pub(super) fn draw(
    p: &mut Painter,
    root: Entity,
    e: &Editor,
    s: &State,
    size: Vec2,
    image: &Handle<Image>,
) {
    let a = &s.asset_studio;
    if !a.open {
        return;
    }
    let overlay = p.panel(
        root,
        bounds(0., 0., size.x, size.y),
        Color::srgba(0., 0., 0., 0.75),
        true,
    );
    p.cmd.entity(overlay).insert(GlobalZIndex(900));
    let w = (size.x - 28.).clamp(480., 1100.);
    let h = (size.y - 28.).clamp(420., 830.);
    let panel = p.panel(
        overlay,
        bounds((size.x - w) * 0.5, (size.y - h) * 0.5, w, h),
        Color::srgb(0.055, 0.055, 0.055),
        true,
    );
    p.text(
        panel,
        20.,
        12.,
        w - 290.,
        36.,
        if a.form.is_some() {
            "Студия ассетов"
        } else {
            "Библиотека ассетов"
        },
        23.,
        LIGHT,
    );
    p.text(
        panel,
        20.,
        51.,
        w - 40.,
        22.,
        clip(
            &a.root
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Папка не выбрана".into()),
            100,
        ),
        11.5,
        MUTE,
    );
    button(
        p,
        panel,
        w - 246.,
        12.,
        100.,
        "Папка сеанса…",
        Edit::Browse(Field::Root),
        !a.busy,
        false,
    );
    button(
        p,
        panel,
        w - 140.,
        12.,
        82.,
        "Путь…",
        Edit::Field(Field::Root),
        !a.busy,
        false,
    );
    button(p, panel, w - 52., 12., 34., "×", Edit::Close, true, false);
    let left = (w * 0.43).max(290.);
    let body_h = h - 138.;
    let left_panel = p.panel(panel, bounds(20., 80., left, body_h), BG, true);
    let lp = p.panel(
        left_panel,
        bounds(10., 10., left - 20., body_h - 20.),
        BG,
        false,
    );
    let right = w - left - 54.;
    let rp = p.panel(panel, bounds(left + 32., 80., right, body_h), PANEL, true);
    let inner = p.panel(
        rp,
        bounds(12., 10., right - 24., body_h - 20.),
        PANEL,
        false,
    );
    if let Some(edit) = s.editing.as_ref()
        && let TextKind::AssetStudio(f) = edit.kind
    {
        p.text(lp, 0., 0., left - 20., 55., f.label(), 20., LIGHT);
        let value = if edit.select_all {
            format!("[выделено] {}", edit.buffer)
        } else {
            format!("{}_", edit.buffer)
        };
        p.text(lp, 0., 64., left - 20., 140., value, 15., LIGHT);
        p.button(
            lp,
            0.,
            218.,
            left - 20.,
            34.,
            "Применить",
            Action::ApplyText,
            true,
        );
        p.button(
            lp,
            0.,
            260.,
            left - 20.,
            34.,
            "Отмена",
            Action::CancelText,
            false,
        );
        p.text(
            lp,
            0.,
            310.,
            left - 20.,
            68.,
            "Ctrl/⌘ A · выделить всё\nCtrl/⌘ V · вставить · Enter применить",
            13.,
            MUTE,
        );
    } else if a.form.is_some() {
        form_page(p, lp, s, left - 20., body_h - 20.);
    } else if a.passport {
        passport(p, lp, s, left - 20., body_h - 20.);
    } else {
        list_page(p, lp, s, left - 20., body_h - 20.);
    }
    preview(p, inner, s, e, right - 24., body_h - 20., image);
    p.text(
        panel,
        20.,
        h - 48.,
        w - 190.,
        42.,
        clip(&a.message, 160),
        12.,
        LIGHT,
    );
    if !s.session.home
        && a.form.is_none()
        && s.detail_author.material_target.is_none()
        && !s.detail_author.living.package_picker
    {
        button(
            p,
            panel,
            w - 164.,
            h - 46.,
            144.,
            "Локальные карточки",
            Edit::Legacy,
            !a.busy,
            false,
        );
    }
}
