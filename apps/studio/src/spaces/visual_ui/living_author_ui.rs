//! Native planting/light controls in the same shared Detail inspector.
use super::*;
use crate::spaces::detail_scene::LivingView;
use crate::spaces::visual::living_author::{Draft, Edit as L, Field as F, Pick as LP, Prepared};
use project::living::{PassportSource, PlantVisual};
use vegetation::{
    ArchitectureForm, CrownForm, FootprintPolicy, PhenologyKind, PlacementIssue, PlacementPattern,
    ReceiverNormal,
};
fn l(e: L) -> Edit {
    Edit::Living(e)
}
fn lf(p: &mut Painter, parent: Entity, s: &State, w: f32, y: f32, f: F) {
    field(p, parent, s, w, y, Field::Living(f))
}
fn controls(p: &mut Painter, parent: Entity, w: f32, y: f32, values: &[(&str, L, bool)]) {
    let n = values.len();
    let ww = (w - 28. - 6. * (n - 1) as f32) / n as f32;
    for (i, (label, e, active)) in values.iter().enumerate() {
        p.button(
            parent,
            14. + i as f32 * (ww + 6.),
            y,
            ww,
            32.,
            label,
            act(l(*e)),
            *active,
        );
    }
}
fn selected(e: &Editor, s: &State) -> Option<EntityId> {
    s.scene_choice_record(e.doc.active)
}
fn pattern_label(p: PlacementPattern) -> &'static str {
    match p {
        PlacementPattern::Single => "Одиночное",
        PlacementPattern::Brush => "Кисть",
        PlacementPattern::Rows => "Ряды",
        PlacementPattern::Staggered => "Шахматно",
        PlacementPattern::Organic => "Органика",
        PlacementPattern::Hedge => "Изгородь по оси",
    }
}
fn form_label(f: ArchitectureForm) -> &'static str {
    match f {
        ArchitectureForm::Broadleaf => "Лиственное",
        ArchitectureForm::Conifer => "Хвойное",
        ArchitectureForm::Shrub => "Кустарник",
        ArchitectureForm::Herbaceous => "Травы / цветы",
    }
}
fn prototype(p: &mut Painter, parent: Entity, s: &State, w: f32, mut y: f32) -> f32 {
    let d = &s.detail_author;
    let Some(spec) = d.living.prototype() else {
        return y;
    };
    let title = match &spec.passport.source {
        PassportSource::UserAssumption => "Проектное допущение, не паспорт питомника",
        PassportSource::LocalCatalog { .. } => "Паспорт локального каталога (зафиксирован)",
        PassportSource::Package { .. } => "Паспорт точного пакета (зафиксирован)",
    };
    p.text(parent, 14., y, w - 28., 44., title, 12., MUTE);
    y += 46.;
    if let Some(notice) = &d.living.package_notice {
        p.text(parent, 14., y, w - 28., 48., notice, 12., LIGHT);
        y += 51.;
    }
    btn(
        p,
        parent,
        w,
        y,
        "Из независимой библиотеки",
        l(L::OpenPackage),
        true,
        false,
    );
    y += 40.;
    let tabs = [("Размеры", 0), ("Форма", 1), ("Сезоны", 2)];
    let ww = (w - 40.) / 3.;
    for (i, (name, page)) in tabs.into_iter().enumerate() {
        p.button(
            parent,
            14. + i as f32 * (ww + 6.),
            y,
            ww,
            32.,
            name,
            act(Edit::Page(page)),
            d.page == page,
        );
    }
    y += 40.;
    if d.page == 0 {
        for f in [
            F::Species,
            F::Cultivar,
            F::PlantingHeight,
            F::PlantingCrown,
            F::MatureHeight,
            F::MatureCrown,
            F::GrowthYears,
            F::AgeAtReference,
            F::PlantYaw,
            F::Spec,
        ] {
            if f == F::PlantYaw && matches!(d.living.draft, Some(Draft::Group(_))) {
                continue;
            }
            lf(p, parent, s, w, y, f);
            y += 36.;
        }
        if !matches!(spec.passport.source, PassportSource::LocalCatalog { .. }) {
            for f in [F::Rootball, F::Container] {
                lf(p, parent, s, w, y, f);
                y += 36.;
            }
        }
    } else if let PlantVisual::Procedural { recipe } = &spec.visual {
        if d.page == 1 {
            for forms in [
                [ArchitectureForm::Broadleaf, ArchitectureForm::Conifer],
                [ArchitectureForm::Shrub, ArchitectureForm::Herbaceous],
            ] {
                controls(
                    p,
                    parent,
                    w,
                    y,
                    &forms.map(|f| (form_label(f), L::Form(f), recipe.form == f)),
                );
                y += 38.;
            }
            for crowns in [
                [("Овал", CrownForm::Oval), ("Конус", CrownForm::Conical)],
                [
                    ("Колонна", CrownForm::Columnar),
                    ("Зонт", CrownForm::Umbrella),
                ],
            ] {
                controls(
                    p,
                    parent,
                    w,
                    y,
                    &crowns.map(|(name, f)| (name, L::Crown(f), recipe.crown == f)),
                );
                y += 38.;
            }
            for f in [
                F::StemCount,
                F::PrimaryBranches,
                F::SecondaryBranches,
                F::BranchAngle,
                F::ClearTrunk,
                F::Taper,
                F::Asymmetry,
                F::LeafSize,
                F::LeafDensity,
                F::ArchitectureSeed,
            ] {
                lf(p, parent, s, w, y, f);
                y += 36.;
            }
        } else {
            controls(
                p,
                parent,
                w,
                y,
                &[
                    (
                        "Листопад",
                        L::Phenology(PhenologyKind::Deciduous),
                        spec.phenology.kind == PhenologyKind::Deciduous,
                    ),
                    (
                        "Вечнозел.",
                        L::Phenology(PhenologyKind::Evergreen),
                        spec.phenology.kind == PhenologyKind::Evergreen,
                    ),
                    (
                        "Травы",
                        L::Phenology(PhenologyKind::Herbaceous),
                        spec.phenology.kind == PhenologyKind::Herbaceous,
                    ),
                ],
            );
            y += 38.;
            for f in [
                F::LeafOn,
                F::LeafOnEnd,
                F::LeafFallEnd,
                F::Autumn,
                F::BloomStart,
                F::BloomEnd,
            ] {
                lf(p, parent, s, w, y, f);
                y += 36.;
            }
            p.text(
                parent,
                14.,
                y,
                w - 28.,
                54.,
                "Дни года задают визуальный сценарий, а не прогноз развития или цветения.",
                12.,
                MUTE,
            );
            y += 60.;
        }
    } else {
        p.text(parent,14.,y,w-28.,58.,"Точный импортированный GLB: фиксированная геометрия. Форма ветвей и сезонная морфология недоступны.",12.,MUTE);
        y += 64.;
    }
    y
}
fn group_result(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    mut y: f32,
    g: &project::living::PreparedPlantingGroup,
    rows: &[visual::living_author::Row],
) -> f32 {
    let r = g.result();
    section(p, parent, w, y, "Фактическая посадка");
    y += 38.;
    line(
        p,
        parent,
        w,
        y,
        format!("Принято {} из {} кандидатов", r.accepted.len(), r.examined),
    );
    y += 24.;
    line(p, parent, w, y, format!("Область: {:.2} м²", r.area_m2));
    y += 24.;
    let mut counts = std::collections::BTreeMap::new();
    for a in &r.accepted {
        *counts.entry(a.species_key.as_str()).or_insert(0usize) += 1;
    }
    for (name, n) in counts {
        let label = rows
            .iter()
            .find(|r| r.key == name)
            .map_or(name, |r| r.plant.draft.plant.species.as_str());
        line(p, parent, w, y, format!("{}: {n} шт.", cut(label, 24)));
        y += 24.;
    }
    for (issue, name) in [
        (PlacementIssue::Density, "Прорежено"),
        (PlacementIssue::OutsideMask, "Вне границы"),
        (PlacementIssue::Exclusion, "Запретная зона"),
        (PlacementIssue::Occupied, "Занято"),
        (PlacementIssue::Spacing, "Расстояние"),
        (PlacementIssue::OutsideTerrain, "Вне TIN"),
        (PlacementIssue::Slope, "Уклон"),
    ] {
        if let Some(n) = r.rejected_counts.get(&issue) {
            line(p, parent, w, y, format!("{name}: {n}"));
            y += 24.;
        }
    }
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        46.,
        "Применяются только показанные принятые экземпляры. Отклонённые не входят в ведомость.",
        12.,
        MUTE,
    );
    y + 50.
}
fn study_result(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    mut y: f32,
    r: &vegetation::LightStudyResult,
) {
    section(p, parent, w, y, "Прямая освещённость");
    y += 39.;
    line(
        p,
        parent,
        w,
        y,
        format!(
            "Полных: {} · неполных: {}",
            r.complete_count, r.incomplete_count
        ),
    );
    y += 24.;
    for (n, v) in [
        ("Минимум", r.min_lux),
        ("Максимум", r.max_lux),
        ("Среднее", r.mean_lux),
    ] {
        line(
            p,
            parent,
            w,
            y,
            format!(
                "{n}: {}",
                v.map_or("нет данных".into(), |v| format!("{v:.3} лк"))
            ),
        );
        y += 24.;
    }
    if let Some(sample) = r.samples.iter().find(|s| s.lux.is_none()) {
        let reason = if sample.receiver_status != vegetation::LightStatus::Known {
            sample.receiver_status
        } else {
            sample
                .contributions
                .iter()
                .find(|c| c.lux.is_none())
                .map_or(vegetation::LightStatus::Known, |c| c.status)
        };
        let reason = match reason {
            vegetation::LightStatus::Known => "Нет полного результата",
            vegetation::LightStatus::OccludedTerrain => "Перекрытие TIN",
            vegetation::LightStatus::RelativeProfile => "Относительный IES",
            vegetation::LightStatus::UnsupportedFactors => "Неподдержанные коэффициенты IES",
            vegetation::LightStatus::UnknownAngular => "Нет значения для угла IES",
            vegetation::LightStatus::NearField => "Ближнее поле",
            vegetation::LightStatus::UnknownNearLimit => "Не задана минимальная дистанция",
            vegetation::LightStatus::OutsideTerrain => "Вне TIN",
            vegetation::LightStatus::AmbiguousNormal => "Неоднозначная нормаль TIN",
        };
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            42.,
            format!("Пример неполной точки: {reason}"),
            12.,
            LIGHT,
        );
        y += 46.;
    }
    for sample in r.samples.iter().take(5) {
        line(
            p,
            parent,
            w,
            y,
            format!(
                "X {:.1} Y {:.1}: {}",
                sample.position.x,
                sample.position.y,
                sample
                    .lux
                    .map_or("нет данных".into(), |v| format!("{v:.3} лк"))
            ),
        );
        y += 24.;
    }
    p.text(parent,14.,y,w-28.,70.,"Только прямая компонента, без отражений и дневного света. Произвольные GLB и растения не учтены как препятствия; не проверка нормативов.",12.,MUTE);
}
fn group_notice(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    y: f32,
    id: Option<EntityId>,
) -> f32 {
    let living = &s.detail_author.living;
    let Some(member) = id.and_then(|id| living.selected_member(e, id)) else {
        return y;
    };
    line(
        p,
        parent,
        w,
        y,
        format!(
            "Группа #{} · зафиксировано {} шт.",
            member.group.0, member.baked
        ),
    );
    line(
        p,
        parent,
        w,
        y + 24.,
        format!(
            "Источник #{} · {}",
            member.domain,
            if member.manual {
                "ручная правка сохранена"
            } else {
                "исходный экземпляр"
            }
        ),
    );
    let status = living.revision_status(e).map_or(
        "Актуальность источника проверяется",
        |r| {
            if r.stale_groups.contains(&member.group) {
                "Источник изменён · посадки зафиксированы, без автозамены"
            } else {
                "Источник соответствует зафиксированной посадке"
            }
        },
    );
    p.text(parent, 14., y + 48., w - 28., 44., status, 12., LIGHT);
    y + 96.
}
pub(super) fn panel(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) {
    let d = &s.detail_author;
    let living = &d.living;
    if d.mode == Discipline::Planting {
        headline(p, parent, w, "Озеленение");
        let mut y = 50.;
        lf(p, parent, s, w, y, F::DesignYears);
        y += 40.;
        line(p, parent, w, y, "Просмотр возраста · не меняет проект");
        y += 27.;
        let Some(draft) = &living.draft else {
            y = group_notice(p, parent, e, s, w, y, selected(e, s));
            btn(
                p,
                parent,
                w,
                y,
                "Редактировать выбранное растение",
                l(L::BeginSpec),
                selected(e, s).is_some_and(|id| {
                    matches!(
                        e.doc.model.record(id),
                        Some(Artifact::Plant { .. } | Artifact::Symbol { .. })
                    )
                }),
                false,
            );
            y += 44.;
            section(p, parent, w, y, "Посадка в 3D");
            y += 35.;
            for pair in [
                [PlacementPattern::Single, PlacementPattern::Brush],
                [PlacementPattern::Rows, PlacementPattern::Staggered],
                [PlacementPattern::Organic, PlacementPattern::Hedge],
            ] {
                controls(
                    p,
                    parent,
                    w,
                    y,
                    &pair.map(|mode| (pattern_label(mode), L::BeginGroup(mode), false)),
                );
                y += 40.;
            }
            p.text(parent,14.,y,w-28.,58.,"Выберите область и реальный профиль. Для цветника смешайте травянистые виды; изгородь идёт по дорожке.",12.,MUTE);
            return;
        };
        match draft {
            Draft::Spec(f) => {
                line(
                    p,
                    parent,
                    w,
                    y,
                    format!("Объект #{} · черновик", f.owner.unwrap_or(0)),
                );
                y += 30.;
                y = group_notice(p, parent, e, s, w, y, f.owner);
                prototype(p, parent, s, w, y);
            }
            Draft::Group(g) => {
                section(p, parent, w, y, pattern_label(g.recipe.pattern));
                y += 34.;
                line(
                    p,
                    parent,
                    w,
                    y,
                    g.domain.map_or("Область не выбрана".into(), |x| {
                        format!("Область #{x}")
                    }),
                );
                y += 25.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    "Выбрать область",
                    l(L::Pick(LP::Domain)),
                    true,
                    d.pick == Some(Pick::Living(LP::Domain)),
                );
                y += 40.;
                match g.recipe.pattern {
                    PlacementPattern::Hedge => {
                        line(
                            p,
                            parent,
                            w,
                            y,
                            g.guide.map_or("Дорожка не выбрана".into(), |x| {
                                format!("Дорожка #{x}")
                            }),
                        );
                        y += 25.;
                        btn(
                            p,
                            parent,
                            w,
                            y,
                            "Выбрать дорожку",
                            l(L::Pick(LP::Guide)),
                            g.domain.is_some(),
                            d.pick == Some(Pick::Living(LP::Guide)),
                        );
                        y += 40.;
                    }
                    PlacementPattern::Single | PlacementPattern::Brush => {
                        line(p, parent, w, y, format!("Точек: {}", g.points.len()));
                        y += 25.;
                        btn(
                            p,
                            parent,
                            w,
                            y,
                            "Указать точку в 3D",
                            l(L::Pick(LP::Point)),
                            g.domain.is_some(),
                            d.pick == Some(Pick::Living(LP::Point)),
                        );
                        y += 40.;
                        if g.recipe.pattern == PlacementPattern::Brush {
                            btn(
                                p,
                                parent,
                                w,
                                y,
                                "Завершить штрих",
                                l(L::FinishPoints),
                                !g.points.is_empty(),
                                false,
                            );
                            y += 40.;
                        }
                    }
                    _ => {
                        btn(
                            p,
                            parent,
                            w,
                            y,
                            "Начало раскладки в 3D",
                            l(L::Pick(LP::Origin)),
                            g.domain.is_some(),
                            false,
                        );
                        y += 40.;
                    }
                }
                if g.recipe.pattern == PlacementPattern::Hedge {
                    p.text(parent,14.,y,w-28.,58.,"Изгородь по оси непокрытой направляющей. Покрытия защищены; боковой отступ не рассчитывается.",12.,MUTE);
                    y += 62.;
                }
                if g.recipe.pattern == PlacementPattern::Brush {
                    p.text(parent,14.,y,w-28.,46.,"Проведите ЛКМ или укажите штрих точками. Экземпляры рассчитываются с равным шагом по длине.",12.,MUTE);
                    y += 50.;
                }
                let single = g.recipe.pattern == PlacementPattern::Single;
                if !single {
                    lf(p, parent, s, w, y, F::Spacing);
                    y += 36.;
                }
                if matches!(
                    g.recipe.pattern,
                    PlacementPattern::Rows
                        | PlacementPattern::Staggered
                        | PlacementPattern::Organic
                ) {
                    lf(p, parent, s, w, y, F::Density);
                    y += 36.;
                }
                for f in [F::Seed, F::Rotation, F::MaxSlope] {
                    lf(p, parent, s, w, y, f);
                    y += 36.;
                }
                btn(
                    p,
                    parent,
                    w,
                    y,
                    if g.recipe.footprint_policy == FootprintPolicy::Planting {
                        "Габарит при посадке"
                    } else {
                        "Зрелый габарит"
                    },
                    l(L::Footprint),
                    true,
                    true,
                );
                y += 40.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    if g.recipe.allow_group_crown_overlap {
                        "Перекрытие крон разрешено"
                    } else {
                        "Без перекрытия крон"
                    },
                    l(L::Overlap),
                    true,
                    g.recipe.allow_group_crown_overlap,
                );
                y += 40.;
                section(p, parent, w, y, "Смесь растений");
                y += 38.;
                for (i, row) in g.rows.iter().enumerate() {
                    btn(
                        p,
                        parent,
                        w,
                        y,
                        &cut(
                            &format!("{} · {}", row.key, row.plant.draft.plant.species),
                            34,
                        ),
                        l(L::SpeciesRow(i)),
                        true,
                        g.selected == i,
                    );
                    y += 38.;
                }
                for f in [F::Weight, F::MinSpacing] {
                    lf(p, parent, s, w, y, f);
                    y += 36.;
                }
                for forms in [
                    [ArchitectureForm::Broadleaf, ArchitectureForm::Conifer],
                    [ArchitectureForm::Shrub, ArchitectureForm::Herbaceous],
                ] {
                    controls(
                        p,
                        parent,
                        w,
                        y,
                        &forms.map(|f| (form_label(f), L::AddSpecies(f), false)),
                    );
                    y += 38.;
                }
                btn(
                    p,
                    parent,
                    w,
                    y,
                    "Удалить вид из смеси",
                    l(L::RemoveSpecies),
                    g.rows.len() > 1,
                    false,
                );
                y += 43.;
                if let Some(PreviewCandidate::Living(q)) = &d.candidate
                    && let Prepared::Group(result) = q.as_ref()
                {
                    y = group_result(p, parent, w, y, result, &g.rows);
                }
                prototype(p, parent, s, w, y);
            }
            _ => {}
        }
    } else {
        headline(p, parent, w, "Освещение");
        let mut y = 50.;
        controls(
            p,
            parent,
            w,
            y,
            &[("День", L::Day, false), ("Ночь", L::Night, false)],
        );
        y += 39.;
        controls(
            p,
            parent,
            w,
            y,
            &[
                ("Сцена", L::ViewScene, living.view == LivingView::Scene),
                (
                    "Прямой свет, лк",
                    L::ViewLux,
                    living.view == LivingView::DirectLux,
                ),
            ],
        );
        y += 42.;
        match &living.draft {
            None => {
                let id = selected(e, s);
                let lamp = id
                    .and_then(|id| e.doc.model.pinned_asset(id))
                    .is_some_and(|pin| pin.manifest.kind == asset_format::AssetKind::Lamp);
                btn(
                    p,
                    parent,
                    w,
                    y,
                    "Настроить выбранный светильник",
                    l(L::BeginLight),
                    lamp,
                    false,
                );
                y += 41.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    "Расчёт прямого света",
                    l(L::BeginStudy),
                    id.is_some_and(|id| e.doc.model.light_spec(id).is_some()),
                    false,
                );
                y += 44.;
                p.button(
                    parent,
                    14.,
                    y,
                    w - 28.,
                    32.,
                    "Библиотека светильников",
                    act(l(L::OpenLampLibrary)),
                    false,
                );
                y += 40.;
                if let Some(id) = id
                    && let Some(pin) = e.doc.model.pinned_asset(id)
                {
                    line(
                        p,
                        parent,
                        w,
                        y,
                        format!(
                            "{} · v{}",
                            cut(&pin.manifest.name, 25),
                            pin.identity.version
                        ),
                    );
                    y += 26.;
                    line(
                        p,
                        parent,
                        w,
                        y,
                        if pin.manifest.photometry.is_some() {
                            "IES: есть в закреплённом пакете"
                        } else {
                            "IES: отсутствует"
                        },
                    );
                    y += 24.;
                    if e.doc.model.light_spec_needs_review(id) {
                        line(p, parent, w, y, "Положение излучателя требует проверки");
                        y += 26.;
                    }
                }
                if living.view == LivingView::DirectLux
                    && let Some(study) = e.doc.model.living_view().and_then(|v| v.studies.last())
                {
                    let status = living.revision_status(e).map_or(
                        "Актуальность расчёта проверяется",
                        |r| {
                            if r.stale_studies.contains(&study.id) {
                                "Сохранённый расчёт устарел; нужен пересчёт"
                            } else {
                                "Сохранённый расчёт соответствует источникам"
                            }
                        },
                    );
                    line(p, parent, w, y, status);
                    y += 26.;
                    study_result(p, parent, w, y, &study.result);
                    return;
                }
                p.text(parent,14.,y,w-28.,64.,"Излучатель настраивается на реальном закреплённом объекте. Расчёт использует IES, не яркость пикселей.",12.,MUTE);
            }
            Some(Draft::Light(q)) => {
                line(
                    p,
                    parent,
                    w,
                    y,
                    format!(
                        "Светильник #{} · SHA {}…",
                        q.owner,
                        &q.identity.package_sha256[..12]
                    ),
                );
                y += 27.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    if q.enabled {
                        "Источник включён"
                    } else {
                        "Источник выключен"
                    },
                    l(L::LightEnabled),
                    true,
                    q.enabled,
                );
                y += 40.;
                p.text(parent,14.,y,w-28.,52.,"XYZ излучателя относительно GLB pivot, Y вверх. Азимут против часовой, наклон к C0, крен к C90. Положение требует проверки.",12.,MUTE);
                y += 56.;
                if q.near.is_none() {
                    p.text(
                        parent,
                        14.,
                        y,
                        w - 28.,
                        44.,
                        "Без достоверной минимальной дистанции расчёт прямого света неполон.",
                        12.,
                        LIGHT,
                    );
                    y += 48.;
                }
                for f in [
                    F::EmitterX,
                    F::EmitterY,
                    F::EmitterZ,
                    F::Yaw,
                    F::Pitch,
                    F::Roll,
                    F::Dimmer,
                    F::Cct,
                    F::NearLimit,
                    F::Power,
                    F::Flux,
                ] {
                    lf(p, parent, s, w, y, f);
                    y += 36.;
                }
                p.text(parent,14.,y,w-28.,70.,"Candela из проверенного IES. Диммер меняет интенсивность; CCT влияет на визуал. Ватты/люмены — заявленные данные, не коэффициент расчёта.",12.,MUTE);
            }
            Some(Draft::Study(g)) => {
                line(
                    p,
                    parent,
                    w,
                    y,
                    g.domain.map_or("Область не выбрана".into(), |x| {
                        format!("Область #{x}")
                    }),
                );
                y += 24.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    "Выбрать область",
                    l(L::Pick(LP::StudyDomain)),
                    true,
                    false,
                );
                y += 39.;
                line(p, parent, w, y, format!("Светильников: {}", g.lights.len()));
                y += 24.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    "Добавить светильник в 3D",
                    l(L::Pick(LP::StudyLight)),
                    true,
                    false,
                );
                y += 39.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    "Очистить список",
                    l(L::ResetStudyLights),
                    true,
                    false,
                );
                y += 40.;
                lf(p, parent, s, w, y, F::GridSpacing);
                y += 37.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    if g.normal == ReceiverNormal::Horizontal {
                        "Горизонтальная плоскость"
                    } else {
                        "Нормаль TIN"
                    },
                    l(L::Normal),
                    true,
                    true,
                );
                y += 39.;
                btn(
                    p,
                    parent,
                    w,
                    y,
                    if g.terrain_occlusion {
                        "Учитывать перекрытие TIN"
                    } else {
                        "Без перекрытия TIN"
                    },
                    l(L::TerrainOcclusion),
                    true,
                    g.terrain_occlusion,
                );
                y += 40.;
                if let Some(PreviewCandidate::Living(q)) = &d.candidate
                    && let Prepared::Study(st) = q.as_ref()
                {
                    study_result(p, parent, w, y, st.result());
                }
            }
            _ => {}
        }
    }
}

pub(super) fn overview(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) -> bool {
    if e.doc.model.living_view().is_none() {
        return false;
    }
    let Some(id) = selected(e, s) else {
        return false;
    };
    if matches!(
        e.doc.model.record(id),
        Some(Artifact::Plant { .. } | Artifact::Symbol { .. })
    ) {
        headline(p, parent, w, "Растение");
        line(p, parent, w, 52., format!("Объект #{id}"));
        if let Some(Artifact::Plant { plant }) = e.doc.model.record(id) {
            line(p, parent, w, 80., cut(&plant.species, 32));
        }
        let y = group_notice(p, parent, e, s, w, 116., Some(id));
        btn(
            p,
            parent,
            w,
            y + 6.,
            "Открыть детальное озеленение",
            Edit::Mode(Discipline::Planting),
            true,
            true,
        );
        p.text(
            parent,
            14.,
            y + 49.,
            w - 28.,
            55.,
            "Паспорт, возраст, размеры и настоящая форма редактируются в озеленении.",
            12.,
            MUTE,
        );
        return true;
    }
    false
}
