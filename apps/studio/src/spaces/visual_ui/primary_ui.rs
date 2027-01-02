//! Compact stage tool shelves and DNA dock onboarding for the primary editor.
//! All active controls dispatch real existing editor actions. The old 2D
//! generator is explicitly labelled until its scene-native replacement exists.
use super::*;
use crate::spaces::{graph_editor, guided_editor, project_session};

#[derive(Clone, Copy)]
struct Control {
    label: &'static str,
    action: Action,
    on: bool,
    enabled: bool,
}
impl Control {
    fn new(label: &'static str, action: Action, on: bool) -> Self {
        Self {
            label,
            action,
            on,
            enabled: true,
        }
    }
    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    fn nominal_width(self) -> f32 {
        (self.label.chars().count() as f32 * 7.6 + 22.).max(40.)
    }
}

/// The two shelves occupy distinct horizontal extents. At the minimum normal
/// window size all primary actions retain a readable label and no sibling or
/// inspector switch is overwritten. Narrower windows still clip only at the
/// outer window boundary, never overlap hit targets.
fn row_widths(row: &[Control], available: f32) -> Vec<f32> {
    let gap = 5. * row.len().saturating_sub(1) as f32;
    let natural = row.iter().map(|c| c.nominal_width()).sum::<f32>();
    let scale = ((available - gap).max(0.) / natural.max(1.)).min(1.);
    row.iter().map(|c| c.nominal_width() * scale).collect()
}
fn row(p: &mut Painter, root: Entity, controls: &[Control], y: f32, available: f32) -> f32 {
    let mut x = 12.;
    for (control, width) in controls.iter().zip(row_widths(controls, available)) {
        if control.enabled {
            p.button(
                root,
                x,
                y,
                width,
                28.,
                control.label,
                control.action,
                control.on,
            );
        } else {
            p.disabled_button(root, x, y, width, 28., control.label);
        }
        x += width + 5.;
    }
    x
}

fn shelves(e: &Editor, s: &State) -> (Vec<Control>, Vec<Control>, &'static str) {
    let c = Control::new;
    let tool = |label, t| c(label, Action::Tool(t), s.tool == t);
    let typed = e.doc.model.geometry_v2_view().is_some();
    let composable = e.doc.model.composition_view().is_some();
    let finish = c("Готово", Action::Finish, false).enabled(match s.tool {
        Tool::Path | Tool::Area | Tool::Mask if typed => visual::geometry_author::can_finish(s),
        Tool::Path => s.draft.len() >= 2,
        Tool::Area | Tool::Mask => s.draft.len() >= 3,
        Tool::Brush => !s.brush_preview.is_empty() && !s.drawing,
        _ => false,
    });
    let camera = || {
        vec![
            c("3D", Action::DetailView(true), s.detail_3d),
            c("Сверху", Action::DetailView(false), !s.detail_3d),
            c("Вписать", Action::Fit, false),
        ]
    };
    match e.doc.active {
        Space::Vision => {
            let board = s.dna_dock && !s.source.open && !s.vision.album;
            let sources = s.dna_dock && s.source.open;
            let album = s.dna_dock && s.vision.album;
            let mut work = vec![
                c("Исходники", Action::VisionSources(true), sources),
                c("Доска", Action::VisionSources(false), board),
                c("Альбом", Action::VisionAlbum(true), album),
                c("Заметка +", Action::NewNote, false),
            ];
            if sources {
                work.extend([
                    c("Импорт DWG", Action::SourceBrowse, false),
                    c("Путь", Action::SourceImport, false),
                    c("Выгрузка", Action::SourceExport, false),
                ]);
            } else if board {
                work.extend([tool("Выбор", Tool::Pick), tool("Связь", Tool::Connect)]);
            }
            let mut nav = camera();
            if s.dna_dock {
                nav.push(c("Скрыть панель", Action::DnaDock(false), false));
                if board {
                    nav.extend([c("←", Action::Previous, false), c("→", Action::Next, false)]);
                }
            } else {
                nav.push(c("Открыть панель ДНК", Action::DnaDock(true), false));
            }
            (work, nav, "ДНК · источники, идеи и альбом")
        }
        Space::Concept if s.composition.open => {
            use visual::composition_author::Edit as C;
            let mut nav = camera();
            nav.push(c("Привязки", Action::Snap, s.snap_on));
            nav.push(c(
                if s.composition.advanced {
                    "Параметры"
                } else {
                    "Узлы"
                },
                Action::Composition(C::Advanced),
                s.composition.advanced,
            ));
            (
                vec![
                    c("Композиция", Action::Composition(C::Open), true),
                    c("Рассчитать", Action::Composition(C::Preview), false).enabled(
                        s.composition.ready() && !s.composition.busy && !s.composition.requested,
                    ),
                    c(
                        "Применить",
                        Action::Composition(C::Apply),
                        s.composition.can_apply(e),
                    )
                    .enabled(s.composition.can_apply(e)),
                    c("Отмена", Action::Composition(C::Close), false),
                ],
                nav,
                "Композиция · дорожки и зоны в 3D",
            )
        }
        Space::Concept if s.guided.open => {
            use guided_editor::Edit as G;
            let can_apply = !s.guided.busy
                && s.guided.preview.as_ref().is_some_and(|v| {
                    v.revision == e.doc.model.revision()
                        && (v.graph_changed
                            || v.aggregate.diff.added
                                + v.aggregate.diff.updated
                                + v.aggregate.diff.removed
                                > 0)
                });
            (
                vec![
                    c(
                        "Предпросмотр",
                        Action::Guided(G::Preview),
                        s.guided.preview.is_some(),
                    )
                    .enabled(s.guided.ready() && !s.guided.busy),
                    c("Применить", Action::Guided(G::Apply), can_apply).enabled(can_apply),
                    c("Вернуться в сцену", Action::Guided(G::Close), false),
                ],
                vec![c("Вписать", Action::Fit, false)],
                "Расширенные · прежняя композиция 2D",
            )
        }
        Space::Concept if s.design.open => {
            use graph_editor::Edit as G;
            let flow_preview = s
                .design
                .preview
                .as_ref()
                .map(|p| p.output)
                .or(s.design.selected)
                .and_then(|id| e.doc.model.design_graph().node(id))
                .is_some_and(|n| n.kind.output() == project::design_graph::GraphPort::FlowField);
            let can_apply = s.design.preview.as_ref().is_some_and(|p| {
                p.revision == e.doc.model.revision()
                    && p.diff.added + p.diff.updated + p.diff.removed > 0
            });
            let mut work = vec![
                c("Граф", Action::DesignGraph(G::Plan(false)), !s.design.plan),
                c("План 2D", Action::DesignGraph(G::Plan(true)), s.design.plan),
                c(
                    "Узлы +",
                    Action::DesignGraph(G::AddPalette(true)),
                    s.design.adding,
                ),
                c(
                    if flow_preview {
                        "Общий предпросмотр"
                    } else {
                        "Предпросмотр"
                    },
                    Action::DesignGraph(G::Preview),
                    s.design.preview.is_some(),
                ),
            ];
            if !flow_preview {
                work.push(
                    c("Применить", Action::DesignGraph(G::Apply), can_apply).enabled(can_apply),
                );
            }
            (
                work,
                vec![
                    c("Вписать граф", Action::DesignGraph(G::Fit), false),
                    c("Вернуться в сцену", Action::DesignGraph(G::Toggle), false),
                ],
                "Расширенные · прежний граф",
            )
        }
        Space::Concept => {
            let mut work = vec![
                tool("Выбор", Tool::Pick),
                tool("Дорожка", Tool::Path).enabled(typed || !e.native),
                tool("Область", Tool::Area).enabled(typed || !e.native),
                tool("Посадка", Tool::Mask).enabled(typed || !e.native),
                tool("Дерево", Tool::Tree),
                tool("Куст", Tool::Shrub),
                tool("Массив", Tool::Mass),
                tool("Кисть", Tool::Brush),
                c(
                    "Библиотека",
                    Action::Library(super::super::asset_editor::Edit::Open),
                    s.library.open,
                ),
            ];
            if e.native && !typed {
                work.push(c(
                    "Копия Geometry 2.0",
                    Action::Project(project_session::Action::Migrate),
                    false,
                ));
            }
            let mut nav = camera();
            if typed && s.tool == Tool::Path {
                use visual::geometry_author::{Action as G, Mode};
                nav.extend([
                    c("Привязки", Action::Snap, s.snap_on),
                    c(
                        "Прямая",
                        Action::Geometry(G::Mode(Mode::Line)),
                        s.author.mode == Mode::Line,
                    ),
                    c(
                        "Дуга",
                        Action::Geometry(G::Mode(Mode::Arc)),
                        s.author.mode == Mode::Arc,
                    ),
                    c(
                        "Кривая",
                        Action::Geometry(G::Mode(Mode::Cubic)),
                        s.author.mode == Mode::Cubic,
                    ),
                    finish,
                ]);
                return (work, nav, "Дорожка · линия, дуга, кубическая кривая");
            }
            nav.extend([c("Привязки", Action::Snap, s.snap_on), finish]);
            if composable {
                use visual::composition_author::Edit as C;
                nav.push(c("Композиция", Action::Composition(C::Open), false));
                if let Some((id, index, pinned)) = visual::composition_author::owned_selection(s, e)
                {
                    nav.push(c(
                        if pinned {
                            "Снять закрепление"
                        } else {
                            "Закрепить результат"
                        },
                        Action::Composition(C::Pin(id, index, !pinned)),
                        pinned,
                    ));
                    nav.push(c(
                        "Править композицию",
                        Action::Composition(C::Load(id)),
                        false,
                    ));
                }
            } else if e.native && typed {
                nav.push(c(
                    "Копия для композиции",
                    Action::Project(project_session::Action::Migrate),
                    false,
                ));
                if !e.doc.model.design_graph().nodes.is_empty() {
                    nav.push(c(
                        "Прежний граф",
                        Action::DesignGraph(graph_editor::Edit::Toggle),
                        false,
                    ));
                }
            } else {
                nav.extend([
                    c(
                        "Композиция (2D)",
                        Action::Guided(guided_editor::Edit::Open),
                        false,
                    ),
                    c(
                        "Граф",
                        Action::DesignGraph(graph_editor::Edit::Toggle),
                        false,
                    ),
                ]);
            }
            (work, nav, "Форма · функции · условные объекты")
        }
        Space::Detail if e.native && e.doc.model.detail_view().is_some() => {
            use visual::detail_author::{Discipline as D, Edit as E};
            let current = s.detail_author.mode;
            let available = !s.detail_operation_active();
            let mut work = vec![
                c(
                    "Рельеф",
                    Action::DetailAuthor(E::Mode(D::Terrain)),
                    current == D::Terrain,
                )
                .enabled(available),
                c(
                    "Покрытия",
                    Action::DetailAuthor(E::Mode(D::Paving)),
                    current == D::Paving,
                )
                .enabled(available),
                c(
                    "МАФ",
                    Action::DetailAuthor(E::Mode(D::Maf)),
                    current == D::Maf,
                )
                .enabled(available),
                c(
                    "Обзор",
                    Action::DetailAuthor(E::Mode(D::Overview)),
                    current == D::Overview,
                )
                .enabled(available),
            ];
            if e.doc.model.living_view().is_some() {
                work.insert(
                    3,
                    c(
                        "Озеленение",
                        Action::DetailAuthor(E::Mode(D::Planting)),
                        current == D::Planting,
                    )
                    .enabled(available),
                );
                work.insert(
                    4,
                    c(
                        "Освещение",
                        Action::DetailAuthor(E::Mode(D::Lighting)),
                        current == D::Lighting,
                    )
                    .enabled(available),
                );
            } else {
                work.push(
                    c(
                        "Копия для растений и света",
                        Action::Project(project_session::Action::Migrate),
                        false,
                    )
                    .enabled(available),
                );
            }
            let selected = s.choice_record(Space::Detail);
            if current == D::Maf || current == D::Overview {
                work.push(
                    c(
                        "Библиотека",
                        Action::AssetStudio(visual::asset_studio::Edit::Open),
                        s.asset_studio.open,
                    )
                    .enabled(available),
                );
            }
            if current == D::Maf {
                work.push(c("Группа МАФ", Action::GroupMode, s.group_mode).enabled(available));
                work.push(
                    c(
                        "Массив вдоль",
                        Action::DetailAuthor(E::BeginArray),
                        s.detail_author.array.is_some(),
                    )
                    .enabled(
                        available
                            && selected.is_some_and(|id| e.doc.model.pinned_asset(id).is_some()),
                    ),
                );
                work.push(
                    c("Выравнять", Action::DetailAuthor(E::BeginAlign), false)
                        .enabled(available && s.maf_group_ready(&e.doc.model)),
                );
            }
            if current == D::Overview {
                let source = s.source(e).and_then(|id| e.doc.model.record(id));
                if e.doc.model.living_view().is_none() {
                    work.push(c("Берёза",Action::DetailBirch,false).enabled(matches!(source,Some(Artifact::Symbol{symbol}) if symbol.kind!=ConceptKind::Shrub)));
                }
                work.push(c("Ведомость", Action::ScheduleExport, false));
            }
            let mut nav = camera();
            nav.push(c("Ракурс", Action::DetailCamera, false));
            (work, nav, "Детальная · одна 3D-сцена")
        }
        Space::Detail => {
            let source = s.source(e).and_then(|id| e.doc.model.record(id));
            let mut work = vec![
                tool("Выбор", Tool::Pick),
                c(
                    "Библиотека",
                    if e.native {
                        Action::AssetStudio(super::super::visual::asset_studio::Edit::Open)
                    } else {
                        Action::Library(super::super::asset_editor::Edit::Open)
                    },
                    s.asset_studio.open || s.library.open,
                ),
                c("Берёза", Action::DetailBirch, false).enabled(matches!(
                    source, Some(Artifact::Symbol { symbol }) if symbol.kind != ConceptKind::Shrub
                )),
                c("Покрытие", Action::DetailPaving, false)
                    .enabled(matches!(source, Some(Artifact::Surface { .. }))),
                c("К замыслу", Action::GoSource, false).enabled(source.is_some()),
                c("Ведомость", Action::ScheduleExport, false),
            ];
            if e.native && e.doc.model.asset_catalog_view().is_some() {
                work.push(c(
                    "Копия Детализация 3D",
                    Action::Project(project_session::Action::Migrate),
                    false,
                ));
            }
            let mut nav = camera();
            if s.author.hole.is_some() {
                nav.push(finish);
            }
            nav.push(c(
                "Ракурс",
                Action::DetailCamera,
                s.detail_camera_preset > 0,
            ));
            (work, nav, "Детальная · свойства выбранного объекта")
        }
    }
}
pub(super) fn header(p: &mut Painter, root: Entity, e: &Editor, s: &State, size: Vec2) {
    p.block(root, 0., 0., size.x, 116., PANEL);
    p.block(root, 0., 47., size.x, 1., Color::srgb(0.18, 0.18, 0.18));
    let title_w = if size.x < 970. { 124. } else { 200. };
    p.text(
        root,
        16.,
        5.,
        title_w,
        24.,
        "landscapethat!",
        if size.x < 970. { 15. } else { 18. },
        LIGHT,
    );
    let project_name = if e.native && !s.session.bound {
        std::borrow::Cow::Borrowed("Без названия")
    } else {
        e.path.file_name().unwrap_or_default().to_string_lossy()
    };
    let name = project_name
        .trim_end_matches(".lndscp.json")
        .trim_end_matches(".json");
    let max = (title_w / 7.).floor() as usize;
    let title = if name.chars().count() > max {
        format!("{}…", name.chars().take(max - 1).collect::<String>())
    } else {
        name.into()
    };
    p.text(
        root,
        16.,
        27.,
        title_w,
        18.,
        format!("{title}{}", if s.dirty(e) { " •" } else { "" }),
        11.5,
        MUTE,
    );
    let action_widths = if size.x < 970. {
        [52., 64., 67., 50., 74.]
    } else {
        [68., 77., 72., 60., 84.]
    };
    let actions_total: f32 = action_widths.iter().sum::<f32>() + 3. * 4.;
    let right = size.x - actions_total - 12.;
    let tab_w = ((right - (title_w + 32.)).min(318.) / 3.).max(42.);
    let tab_span = tab_w * 3.;
    let tab_x = ((size.x - tab_span) * 0.5)
        .clamp(title_w + 16., (right - tab_span - 6.).max(title_w + 16.));
    for (i, (name, space)) in [
        ("ДНК", Space::Vision),
        ("Концепция", Space::Concept),
        ("Детальная", Space::Detail),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            root,
            tab_x + i as f32 * tab_w,
            7.,
            tab_w - 3.,
            34.,
            name,
            Action::Tab(space),
            e.doc.active == space,
        );
    }
    let history_available = s.draft.is_empty()
        && !s.drawing
        && s.contour_drag.is_none()
        && s.brush_preview.is_empty()
        && !s.geometry_operation_active()
        && !s.composition_operation_active();
    let actions = [
        Control::new(
            "Файл",
            Action::Project(project_session::Action::Menu),
            false,
        ),
        Control::new("Отменить", Action::Undo, false)
            .enabled(history_available && e.doc.model.can_undo()),
        Control::new("Повторить", Action::Redo, false)
            .enabled(history_available && e.doc.model.can_redo()),
        Control::new("Поиск", Action::PaletteOpen, false)
            .enabled(!s.composition_operation_active()),
        Control::new("Сохранить", Action::Save, s.dirty(e))
            .enabled(!s.composition_operation_active()),
    ];
    let mut x = right;
    for (action, width) in actions.into_iter().zip(action_widths) {
        if action.enabled {
            p.button(
                root,
                x,
                7.,
                width,
                34.,
                action.label,
                action.action,
                action.on,
            );
        } else {
            p.disabled_button(root, x, 7., width, 34., action.label);
        }
        x += width + 3.;
    }
    let (work, nav, cue) = shelves(e, s);
    row(p, root, &work, 55., (size.x - 156.).max(40.));
    let end = row(p, root, &nav, 87., (size.x - 24.).max(40.));
    if size.x - end > 240. {
        p.text(root, end + 5., 92., size.x - end - 17., 20., cue, 12., MUTE);
    }
    p.button(
        root,
        size.x - 126.,
        55.,
        114.,
        28.,
        if s.inspector_collapsed {
            "Свойства  ›"
        } else {
            "Скрыть  ‹"
        },
        Action::ToggleInspector,
        s.inspector_collapsed,
    );
}

pub(super) fn empty_board(p: &mut Painter, parent: Entity, size: Vec2) {
    let w = (size.x - 28.).max(1.);
    p.text(parent, 14., 18., w, 44., "Доска проекта", 21., LIGHT);
    p.text(
        parent,
        14.,
        68.,
        w,
        76.,
        "Запишите наблюдение, идею или вопрос. Свяжите карточки и добавьте фото.",
        14.,
        MUTE,
    );
    full(p, parent, size.x, 154., "Добавить заметку", Action::NewNote);
    full(
        p,
        parent,
        size.x,
        198.,
        "Исходные данные",
        Action::VisionSources(true),
    );
    full(
        p,
        parent,
        size.x,
        242.,
        "Открыть альбом",
        Action::VisionAlbum(true),
    );
}

pub(super) fn dna_inspector(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) {
    p.text(parent, 14., 14., w - 28., 30., "ДНК проекта", 20., LIGHT);
    p.text(
        parent,
        14.,
        52.,
        w - 28.,
        74.,
        "Изучите участок и соберите материалы. Доска и альбом открываются рядом с 3D.",
        15.,
        MUTE,
    );
    full(
        p,
        parent,
        w,
        134.,
        "Исходные данные",
        Action::VisionSources(true),
    );
    full(p, parent, w, 176., "Добавить заметку", Action::NewNote);
    full(
        p,
        parent,
        w,
        218.,
        "Открыть доску",
        Action::VisionSources(false),
    );
    full(
        p,
        parent,
        w,
        260.,
        "Открыть альбом",
        Action::VisionAlbum(true),
    );
    let selected = s.scene_selection.and_then(|selected| match selected {
        Selection::Record(id) => e.doc.model.record(id).map(|artifact| match artifact {
            Artifact::ConceptPath { path } => format!("Дорожка · {}", path.label),
            Artifact::Surface { surface } => format!("Область · {}", surface.label),
            Artifact::Plant { .. } => "Растение".into(),
            Artifact::Symbol { .. } => "Условный объект".into(),
            Artifact::Paving { .. } => "Покрытие".into(),
            Artifact::GroundCover { .. } => "Посадочная область".into(),
            Artifact::ConceptAsset { .. } | Artifact::DetailedAsset { .. } => "МАФ".into(),
            _ => "Объект проекта".into(),
        }),
        Selection::Geometry(id) => e.doc.model.get(id).map(|_| "Геометрия проекта".into()),
    });
    if let Some(name) = selected {
        label(p, parent, w, 318., "Выбрано в сцене");
        p.text(parent, 14., 346., w - 28., 48., name, 16., LIGHT);
        p.text(
            parent,
            14.,
            395.,
            w - 28.,
            80.,
            "Правка геометрии доступна в Концепции. Выбор и камера сохраняются при переходе.",
            13.,
            MUTE,
        );
    }
}

pub(super) fn detail_inspector(p: &mut Painter, parent: Entity, w: f32) {
    p.text(
        parent,
        14.,
        14.,
        w - 28.,
        30.,
        "Детальная концепция",
        19.,
        LIGHT,
    );
    p.text(
        parent,
        14.,
        52.,
        w - 28.,
        94.,
        "Выберите объект в сцене. Здесь появятся его параметры, связанные с замыслом.",
        15.,
        MUTE,
    );
    // These are informational sections, NOT interactive dummy controls.
    let groups = [
        ("Рельеф", "Выберите проектную поверхность"),
        ("Покрытия", "Назначьте покрытие на область"),
        ("Озеленение", "Выберите замысел растения"),
        ("МАФ", "Объекты из библиотеки"),
        ("Освещение", "Светильники из библиотеки · расчёт позже"),
        ("Автополив", "Проектный раздел · позже"),
    ];
    for (i, (name, hint)) in groups.into_iter().enumerate() {
        let y = 154. + i as f32 * 48.;
        p.text(
            parent,
            14.,
            y,
            w - 28.,
            22.,
            name,
            16.,
            if i < 5 { LIGHT } else { MUTE },
        );
        p.text(parent, 14., y + 23., w - 28., 23., hint, 12., MUTE);
    }
    full(
        p,
        parent,
        w,
        456.,
        "Открыть библиотеку",
        Action::AssetStudio(super::super::visual::asset_studio::Edit::Open),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primary_shelf_widths_fit_reserved_extent() {
        let mut editor = Editor {
            doc: crate::spaces::document::Document::new().unwrap(),
            path: "test.lndscp.json".into(),
            status: String::new(),
            offset: 0,
            load_epoch: 0,
            native: true,
        };
        let mut state = State {
            scene_primary: true,
            shared_scene: true,
            ..Default::default()
        };
        // Test actual controls, not synthetic button labels. Source/board/album
        // have different shelves; the explicitly legacy graph has its own row.
        for (stage, dock, sources, album, guided, graph) in [
            (Space::Vision, false, false, false, false, false),
            (Space::Vision, true, true, false, false, false),
            (Space::Vision, true, false, false, false, false),
            (Space::Vision, true, false, true, false, false),
            (Space::Concept, false, false, false, false, false),
            (Space::Concept, false, false, false, true, false),
            (Space::Concept, false, false, false, false, true),
            (Space::Detail, false, false, false, false, false),
        ] {
            editor.doc.active = stage;
            state.dna_dock = dock;
            state.source.open = sources;
            state.vision.album = album;
            state.guided.open = guided;
            state.design.open = graph;
            let (work, nav, _) = shelves(&editor, &state);
            for window in [1024., 1440.] {
                for (controls, available) in [(&work, window - 156.), (&nav, window - 24.)] {
                    let widths = row_widths(controls, available);
                    let gaps = 5. * controls.len().saturating_sub(1) as f32;
                    assert!(widths.iter().sum::<f32>() + gaps <= available + 0.001);
                    assert!(widths.iter().all(|w| *w >= 32.));
                }
            }
            if stage == Space::Concept && !guided && !graph {
                assert!(!work.iter().any(|c| c.action == Action::Tool(Tool::Sketch)));
            }
            if stage == Space::Detail {
                assert!(
                    work.iter()
                        .any(|c| c.action == Action::DetailBirch && !c.enabled)
                );
                assert!(
                    work.iter()
                        .any(|c| c.action == Action::DetailPaving && !c.enabled)
                );
            }
        }
    }
}
