//! A compact project-library panel. Editing a card and applying it are separate gestures.
use super::*;
use crate::spaces::catalog_editor::{self as cat, Edit, Field, Kind, MaterialTarget};
use project::catalog::{CatalogBinding, CatalogSnapshot};
fn action(e: Edit) -> Action {
    Action::Catalog(e)
}
fn btn(p: &mut Painter, parent: Entity, w: f32, y: f32, title: &str, e: Edit) {
    full(p, parent, w, y, title, action(e));
}
fn line_value(p: &mut Painter, parent: Entity, w: f32, y: f32, a: &Artifact, f: Field) {
    let value = cat::value(a, f).unwrap_or_default();
    let shown = if value.is_empty() {
        "—".to_owned()
    } else {
        let limit = 30;
        if value.chars().count() > limit {
            format!("{}…", value.chars().take(limit).collect::<String>())
        } else {
            value
        }
    };
    p.text(parent, 14., y, w - 28., 15., f.label(), 11., MUTE);
    p.button(
        parent,
        14.,
        y + 15.,
        w - 28.,
        26.,
        &shown,
        action(Edit::Field(f)),
        false,
    );
}
fn material_label(v: &project::catalog::MaterialSelection) -> String {
    v.catalog_revision
        .map_or_else(|| v.name.clone(), |rev| format!("{} · v{}", v.name, rev))
}
fn source_label(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    b: Option<&project::catalog::CatalogSource>,
) {
    label(
        p,
        parent,
        w,
        y,
        if b.is_some() {
            "Источник указан · не проверен"
        } else {
            "Нет подтверждённого источника"
        },
    );
}
fn row(p: &mut Painter, parent: Entity, w: f32, y: f32, targets: &[(&str, Edit)], current: usize) {
    let n = targets.len() as f32;
    for (i, (label, e)) in targets.iter().enumerate() {
        p.button(
            parent,
            14. + i as f32 * ((w - 28.) / n),
            y,
            (w - 28.) / n - 4.,
            30.,
            label,
            action(*e),
            i == current,
        );
    }
}
pub(super) fn default_kind(e: &Editor, s: &State) -> Kind {
    match s
        .choice_record(e.doc.active)
        .and_then(|id| e.doc.model.record(id))
    {
        Some(Artifact::Surface { .. } | Artifact::Paving { .. }) => Kind::Paving,
        _ => Kind::Plant,
    }
}
pub(super) fn binding_label(model: &Project, id: EntityId) -> String {
    let Some(b) = model.catalog_binding(id) else {
        return "Без карточки каталога · проектный экземпляр".into();
    };
    let (name, rev) = cat::binding_title(b);
    let name = name.chars().take(18).collect::<String>();
    let changed = model.catalog_overridden(id) == Some(true);
    format!(
        "{} · v{}{}",
        name,
        rev,
        if changed { " · изменён" } else { "" }
    )
}
fn snapshot_text(b: &CatalogBinding) -> String {
    match &b.snapshot {
        CatalogSnapshot::Plant { entry } => {
            let v = &entry.profile;
            format!(
                "Снимок v{} · ком {} см · контейнер {} л · шаг {} м",
                entry.revision,
                v.root_ball_diameter_cm
                    .map_or("—".into(), |n| n.to_string()),
                v.container_litres.map_or("—".into(), |n| n.to_string()),
                v.spacing_m.map_or("—".into(), |n| n.to_string())
            )
        }
        CatalogSnapshot::Paving { entry } => format!(
            "Снимок v{} · шов {} мм (проектный)",
            entry.revision, entry.profile.joint_mm
        ),
    }
}
fn selected_target(e: &Editor, s: &State) -> Option<&'static str> {
    match (
        s.catalog.kind,
        s.choice_record(e.doc.active)
            .and_then(|id| e.doc.model.record(id)),
    ) {
        (Kind::Plant, Some(Artifact::Symbol { .. })) => Some("Детализировать условное растение"),
        (Kind::Paving, Some(Artifact::Surface { .. })) => Some("Детализировать контур"),
        (Kind::Plant, Some(Artifact::Plant { .. })) => Some("Применить к выбранному растению"),
        (Kind::Paving, Some(Artifact::Paving { .. })) => Some("Применить к выбранному покрытию"),
        _ => None,
    }
}
pub(super) fn panel(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) {
    let m = &e.doc.model;
    let c = &s.catalog;
    p.text(
        parent,
        14.,
        12.,
        w - 112.,
        28.,
        "Каталог проекта",
        19.,
        LIGHT,
    );
    p.button(
        parent,
        w - 90.,
        10.,
        76.,
        30.,
        "Закрыть",
        action(Edit::Close),
        false,
    );
    if let Some(edit) = &s.editing
        && let TextKind::CatalogField(_, field) = edit.kind
    {
        label(p, parent, w, 54., field.label());
        let region = p.panel(parent, bounds(14., 82., w - 28., 123.), BG, true);
        p.text(
            region,
            8.,
            8.,
            w - 44.,
            107.,
            format!("{}▏", edit.buffer),
            16.,
            LIGHT,
        );
        full(p, parent, w, 220., "Сохранить версию", Action::ApplyText);
        full(p, parent, w, 262., "Отмена", Action::CancelText);
        p.text(
            parent,
            14.,
            310.,
            w - 28.,
            100.,
            if field.optional() {
                "Пустое поле — не задано. Сохранение карточки не изменяет уже размещённые объекты."
            } else {
                "Проверьте значения. Новая версия карточки не изменяет уже размещённые объекты."
            },
            13.,
            MUTE,
        );
        return;
    }
    if let Some(object) = c.snapshot_object
        && let Some(binding) = m.catalog_binding(object)
    {
        let (name, revision) = cat::binding_title(binding);
        p.text(
            parent,
            14.,
            52.,
            w - 28.,
            43.,
            format!("{} · версия {}", name, revision),
            18.,
            LIGHT,
        );
        label(
            p,
            parent,
            w,
            102.,
            if m.catalog_overridden(object) == Some(true) {
                "Объект изменён после применения"
            } else {
                "Замороженный применённый паспорт"
            },
        );
        match &binding.snapshot {
            CatalogSnapshot::Plant { entry } => {
                let v = &entry.profile;
                p.text(
                    parent,
                    14.,
                    132.,
                    w - 28.,
                    62.,
                    format!(
                        "{}\nСорт: {}",
                        v.species,
                        v.cultivar.as_deref().unwrap_or("—")
                    ),
                    15.,
                    LIGHT,
                );
                p.text(parent,14.,194.,w-28.,100.,format!("Посадка: {:.2} × {:.2} м\nЗрелость: {:.2} × {:.2} м · {} лет\nКом: {} см · контейнер: {} л\nШаг: {} м",v.planting_height_m,v.planting_crown_m,v.mature_height_m,v.mature_crown_m,v.growth_years,v.root_ball_diameter_cm.map_or("—".into(),|v|v.to_string()),v.container_litres.map_or("—".into(),|v|v.to_string()),v.spacing_m.map_or("—".into(),|v|v.to_string())),13.,LIGHT);
                let source = cat::source_text(v.source.as_ref());
                p.text(
                    parent,
                    14.,
                    300.,
                    w - 28.,
                    105.,
                    format!(
                        "{}\nИсточник (не проверен): {}",
                        v.specification,
                        if source.is_empty() {
                            "не указан"
                        } else {
                            &source
                        }
                    ),
                    12.,
                    MUTE,
                );
            }
            CatalogSnapshot::Paving { entry } => {
                let v = &entry.profile;
                p.text(parent,14.,132.,w-28.,104.,format!("{} · {}\nФормат {} × {} мм\nШов {} мм · верх {} мм\n{} · {} слоёв основания",paving_edit::kind_label(v.kind),v.material.name,v.format_mm[0],v.format_mm[1],v.joint_mm,v.thickness_mm,ru_pattern(&v.pattern),v.layers.len()),14.,LIGHT);
                let source = cat::source_text(v.source.as_ref());
                p.text(
                    parent,
                    14.,
                    250.,
                    w - 28.,
                    145.,
                    format!(
                        "{}\nИсточник (не проверен): {}",
                        v.specification,
                        if source.is_empty() {
                            "не указан"
                        } else {
                            &source
                        }
                    ),
                    13.,
                    MUTE,
                );
            }
        }
        btn(
            p,
            parent,
            w,
            430.,
            "Открыть текущую карточку",
            Edit::Select(binding.catalog_id),
        );
        return;
    }
    row(
        p,
        parent,
        w,
        45.,
        &[
            (Kind::Plant.label(), Edit::Tab(Kind::Plant)),
            (Kind::Material.label(), Edit::Tab(Kind::Material)),
            (Kind::Paving.label(), Edit::Tab(Kind::Paving)),
        ],
        match c.kind {
            Kind::Plant => 0,
            Kind::Material => 1,
            Kind::Paving => 2,
        },
    );
    if let Some(target) = c.material_pick {
        btn(p, parent, w, 83., "‹ Назад к конструкции", Edit::PickBack);
        label(
            p,
            parent,
            w,
            124.,
            match target {
                MaterialTarget::Top => "Выберите верхний материал".into(),
                MaterialTarget::Layer(i) => format!("Выберите материал слоя {}", i + 1),
            },
        );
        let entries = cat::entries(m, Kind::Material);
        let start = c.material_start.min(entries.len().saturating_sub(4));
        for (i, (id, a)) in entries.iter().skip(start).take(4).enumerate() {
            let (name, revision) = cat::title(a).unwrap();
            let y = 154. + i as f32 * 48.;
            p.button(
                parent,
                14.,
                y,
                w - 28.,
                40.,
                &format!("{} · v{}", name, revision),
                action(Edit::PickExisting(*id)),
                false,
            );
        }
        row(
            p,
            parent,
            w,
            354.,
            &[("‹", Edit::PickStep(-4)), ("›", Edit::PickStep(4))],
            usize::MAX,
        );
        if entries.is_empty() {
            p.text(parent,14.,154.,w-28.,110.,"Нет карточек материала. Создайте карточку в разделе «Материалы», затем вернитесь к конструкции.",14.,MUTE);
        }
        p.text(parent,14.,400.,w-28.,57.,"Выбранная версия сохраняется в составе; последующие изменения материала не меняют конструкцию.",12.,MUTE);
        return;
    }
    let Some((_id, a)) = c
        .selected
        .and_then(|id| m.record(id).map(|a| (id, a)))
        .filter(|(_, a)| c.kind.matches(a))
    else {
        let entries = cat::entries(m, c.kind);
        label(
            p,
            parent,
            w,
            84.,
            format!("{} карточек · не объекты проекта", entries.len()),
        );
        let start = c.start.min(entries.len().saturating_sub(4));
        for (i, (id, item)) in entries.iter().skip(start).take(4).enumerate() {
            let (title, revision) = cat::title(item).unwrap();
            let y = 112. + i as f32 * 48.;
            p.button(
                parent,
                14.,
                y,
                w - 28.,
                40.,
                &format!("{}  ·  v{}", title, revision),
                action(Edit::Select(*id)),
                false,
            );
        }
        if entries.is_empty() {
            p.text(parent,14.,120.,w-28.,84.,"Добавьте свою карточку. Начальные значения — редактируемый пример, не паспорт поставщика.",14.,MUTE);
        }
        row(
            p,
            parent,
            w,
            313.,
            &[("‹", Edit::ListStep(-4)), ("›", Edit::ListStep(4))],
            usize::MAX,
        );
        btn(p, parent, w, 355., "+ Новая карточка", Edit::New);
        if matches!(
            (
                c.kind,
                s.choice_record(Space::Detail).and_then(|id| m.record(id))
            ),
            (Kind::Plant, Some(Artifact::Plant { .. }))
                | (Kind::Paving, Some(Artifact::Paving { .. }))
        ) {
            btn(
                p,
                parent,
                w,
                399.,
                "Копировать выбранный объект",
                Edit::FromObject,
            );
        }
        if let Some(id) = s.choice_record(e.doc.active)
            && let Some(b) = m.catalog_binding(id)
        {
            p.text(parent, 14., 444., w - 28., 58., snapshot_text(b), 11., MUTE);
        }
        return;
    };
    let (title, revision) = cat::title(a).unwrap();
    p.button(
        parent,
        14.,
        82.,
        77.,
        28.,
        "‹ Список",
        action(Edit::Back),
        false,
    );
    p.text(
        parent,
        98.,
        84.,
        w - 112.,
        26.,
        format!("{}  ·  v{}", title, revision),
        13.,
        LIGHT,
    );
    match a {
        Artifact::PlantCatalog { entry } => {
            let v = &entry.profile;
            row(
                p,
                parent,
                w,
                118.,
                &[
                    ("Вид", Edit::Page(0)),
                    ("Рост", Edit::Page(1)),
                    ("Питомник", Edit::Page(2)),
                ],
                c.page as usize,
            );
            match c.page {
                1 => {
                    for (i, f) in [
                        Field::PlantHeight,
                        Field::PlantCrown,
                        Field::MatureHeight,
                        Field::MatureCrown,
                        Field::GrowthYears,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        line_value(p, parent, w, 156. + i as f32 * 49., a, f);
                    }
                }
                2 => {
                    for (i, f) in [
                        Field::RootBall,
                        Field::Container,
                        Field::Spacing,
                        Field::Source,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        line_value(p, parent, w, 156. + i as f32 * 49., a, f);
                    }
                    source_label(p, parent, w, 360., v.source.as_ref());
                }
                _ => {
                    for (i, f) in [
                        Field::Name,
                        Field::Species,
                        Field::Cultivar,
                        Field::Specification,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        line_value(p, parent, w, 156. + i as f32 * 49., a, f);
                    }
                    btn(
                        p,
                        parent,
                        w,
                        360.,
                        &format!("Визуальная модель: {} ›", cat::model_label(&v.model_key)),
                        Edit::CycleModel,
                    );
                    source_label(p, parent, w, 400., v.source.as_ref());
                }
            }
        }
        Artifact::MaterialCatalog { entry } => {
            let v = &entry.profile;
            for (i, f) in [Field::Name, Field::Specification, Field::Source]
                .into_iter()
                .enumerate()
            {
                line_value(p, parent, w, 128. + i as f32 * 56., a, f);
            }
            btn(
                p,
                parent,
                w,
                302.,
                &format!("Визуальная основа: {} ›", ru_material(&v.renderer_key)),
                Edit::CycleMaterialRenderer,
            );
            source_label(p, parent, w, 348., v.source.as_ref());
            p.text(parent,14.,376.,w-28.,67.,"Материал выбирается в карточке конструкции. Редактирование не меняет ранее применённые снимки.",13.,MUTE);
        }
        Artifact::PavingCatalog { entry } => {
            let v = &entry.profile;
            row(
                p,
                parent,
                w,
                118.,
                &[
                    ("Паспорт", Edit::Page(0)),
                    ("Верх", Edit::Page(1)),
                    ("Слои", Edit::Page(2)),
                ],
                c.page as usize,
            );
            match c.page {
                1 => {
                    btn(
                        p,
                        parent,
                        w,
                        156.,
                        &format!("{} ›", paving_edit::kind_label(v.kind)),
                        Edit::CyclePavingKind,
                    );
                    btn(
                        p,
                        parent,
                        w,
                        198.,
                        &format!("Материал: {} ›", material_label(&v.material)),
                        Edit::PickMaterial(MaterialTarget::Top),
                    );
                    for (i, f) in [
                        Field::FormatX,
                        Field::FormatY,
                        Field::Joint,
                        Field::Thickness,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let x = i % 2;
                        let y = i / 2;
                        let ww = (w - 34.) / 2.;
                        p.text(
                            parent,
                            14. + x as f32 * (ww + 6.),
                            242. + y as f32 * 48.,
                            ww,
                            15.,
                            f.label(),
                            11.,
                            MUTE,
                        );
                        p.button(
                            parent,
                            14. + x as f32 * (ww + 6.),
                            257. + y as f32 * 48.,
                            ww,
                            27.,
                            &cat::value(a, f).unwrap(),
                            action(Edit::Field(f)),
                            false,
                        );
                    }
                    btn(
                        p,
                        parent,
                        w,
                        350.,
                        &format!("Раскладка: {} ›", ru_pattern(&v.pattern)),
                        Edit::CyclePattern,
                    );
                }
                2 => {
                    let start = c.layer_start.min(v.layers.len().saturating_sub(2));
                    label(
                        p,
                        parent,
                        w,
                        156.,
                        format!("Основание · {} слоёв, сверху вниз", v.layers.len()),
                    );
                    for (i, l) in v.layers.iter().enumerate().skip(start).take(2) {
                        let y = 180. + (i - start) as f32 * 78.;
                        p.button(
                            parent,
                            14.,
                            y,
                            w - 68.,
                            28.,
                            &format!("{}. {} ›", i + 1, material_label(&l.material)),
                            action(Edit::PickMaterial(MaterialTarget::Layer(i))),
                            false,
                        );
                        p.button(
                            parent,
                            w - 48.,
                            y,
                            34.,
                            28.,
                            "×",
                            action(Edit::RemoveLayer(i)),
                            false,
                        );
                        p.button(
                            parent,
                            14.,
                            y + 33.,
                            w - 28.,
                            28.,
                            &format!("{:.1} мм", l.thickness_mm),
                            action(Edit::Field(Field::LayerThickness(i))),
                            false,
                        );
                    }
                    row(
                        p,
                        parent,
                        w,
                        337.,
                        &[
                            ("‹", Edit::LayerStep(-2)),
                            ("+ слой", Edit::AddLayer),
                            ("›", Edit::LayerStep(2)),
                        ],
                        usize::MAX,
                    );
                    label(
                        p,
                        parent,
                        w,
                        384.,
                        format!(
                            "Общая толщина: {:.1} мм",
                            v.thickness_mm + v.layers.iter().map(|l| l.thickness_mm).sum::<f64>()
                        ),
                    );
                }
                _ => {
                    for (i, f) in [Field::Name, Field::Specification, Field::Source]
                        .into_iter()
                        .enumerate()
                    {
                        line_value(p, parent, w, 156. + i as f32 * 55., a, f);
                    }
                    source_label(p, parent, w, 340., v.source.as_ref());
                    p.text(
                        parent,
                        14.,
                        366.,
                        w - 28.,
                        55.,
                        "Проектный состав, не инженерный расчёт. Объёмы по фактическому контуру.",
                        13.,
                        MUTE,
                    );
                }
            }
        }
        _ => {}
    }
    if let Some(label) = selected_target(e, s) {
        btn(p, parent, w, 430., label, Edit::Apply);
    } else if c.kind != Kind::Material {
        p.text(
            parent,
            14.,
            430.,
            w - 28.,
            50.,
            "Выберите соответствующий объект на плане, затем примените карточку.",
            12.,
            MUTE,
        );
    }
}
