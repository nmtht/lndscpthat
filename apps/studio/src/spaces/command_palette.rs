//! Contextual command search. Entries carry the very same native Action used
//! by toolbar/inspector; search never mutates the project or invents commands.
use super::{
    Editor, Space,
    catalog_editor::{Edit as CatalogEdit, Kind as CatalogKind},
    graph_editor::{self, Edit as DesignEdit, NodeType},
    visual::{Action, Selection, State as Workspace, Tool},
};
use project::{
    Artifact,
    design_graph::GraphNodeKind,
    design_patterns::{PathPattern, ZonePattern},
    planting::{GroundCoverKind, PlantType},
};

pub(super) const ROWS: usize = 7;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct State {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub scroll: usize,
    pub select_all: bool,
}
impl State {
    pub fn show(&mut self) {
        *self = Self {
            open: true,
            ..Default::default()
        };
    }
    pub fn close(&mut self) {
        *self = Self::default();
    }
    pub fn push(&mut self, text: &str) {
        if self.select_all {
            self.query.clear();
            self.select_all = false;
        }
        let capacity = 160usize.saturating_sub(self.query.chars().count());
        self.query
            .extend(text.chars().filter(|c| !c.is_control()).take(capacity));
        self.selected = 0;
        self.scroll = 0;
    }
    pub fn backspace(&mut self) {
        if self.select_all {
            self.query.clear();
            self.select_all = false;
        } else {
            self.query.pop();
        }
        self.selected = 0;
        self.scroll = 0;
    }
    pub fn normalize(&mut self, results: &[Entry]) {
        if results.is_empty() {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        self.selected = self.selected.min(results.len() - 1);
        if !results[self.selected].enabled
            && let Some(index) = results.iter().position(|r| r.enabled)
        {
            self.selected = index;
        }
        self.reveal(results.len());
    }
    pub fn step(&mut self, results: &[Entry], direction: i32) {
        self.normalize(results);
        if results.is_empty() {
            return;
        }
        let available = if direction >= 0 {
            (self.selected + 1..results.len()).find(|&i| results[i].enabled)
        } else {
            (0..self.selected).rev().find(|&i| results[i].enabled)
        };
        if let Some(i) = available {
            self.selected = i;
        }
        self.reveal(results.len());
    }
    pub fn reveal(&mut self, count: usize) {
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if self.selected >= self.scroll + ROWS {
            self.scroll = self.selected + 1 - ROWS;
        }
        self.scroll = self.scroll.min(count.saturating_sub(ROWS));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Entry {
    pub label: &'static str,
    pub detail: &'static str,
    pub shortcut: &'static str,
    pub action: Action,
    pub enabled: bool,
    aliases: &'static str,
}
fn normalize_text(text: &str) -> String {
    text.to_lowercase().replace('ё', "е")
}

pub(super) fn entries(s: &Workspace, e: &Editor) -> Vec<Entry> {
    let space = e.doc.active;
    let model = &e.doc.model;
    let record = s.choice_record(space).and_then(|id| model.record(id));
    let source = s.source(e).and_then(|id| model.record(id));
    let symbol = matches!(source, Some(Artifact::Symbol { .. }));
    let surface = matches!(source, Some(Artifact::Surface { .. }));
    let path_id = s.selected(space).map(|x| match x {
        Selection::Record(id) | Selection::Geometry(id) => id,
    });
    let path = path_id.is_some_and(|id| model.path_design(id).is_some());
    let no_draft = !s.drawing && s.brush_preview.is_empty();
    let mut rows = Vec::with_capacity(64);
    let mut add = |label, detail, shortcut, aliases, action, enabled| {
        rows.push(Entry {
            label,
            detail,
            shortcut,
            aliases,
            action,
            enabled,
        })
    };
    // Primary actions stay at the top when the search is empty.
    if e.native {
        if matches!(space, Space::Concept | Space::Detail) {
            add(
                "Библиотека объектов",
                "Растения, покрытия и МАФ",
                "",
                "library assets растения маф каталог",
                if space == Space::Detail {
                    Action::AssetStudio(super::visual::asset_studio::Edit::Open)
                } else {
                    Action::Library(super::asset_editor::Edit::Open)
                },
                no_draft,
            );
        } else {
            add(
                "Альбом проекта",
                "Листы и фотографии идей",
                "",
                "album photo видение лист альбом",
                Action::VisionAlbum(true),
                true,
            );
            add(
                "Импорт исходных данных",
                "DWG · границы, здания, сети",
                "",
                "dwg import импорт",
                Action::VisionStartImport,
                true,
            );
        }
    }

    if e.native && space == Space::Detail && model.detail_view().is_some() {
        use super::visual::detail_author::{Discipline as D, Edit as E};
        let available = !s.detail_operation_active();
        for (name, detail, mode, aliases) in [
            (
                "Проектный рельеф",
                "Исходный TIN, отметки, земляные работы",
                D::Terrain,
                "terrain grade elevation рельеф профиль выемка насыпь",
            ),
            (
                "Покрытия 3D",
                "Формат, швы, раскладка, конструкция",
                D::Paving,
                "paving tiles layout мощение плитка швы",
            ),
            (
                "Расстановка МАФ",
                "Реальные объекты и закреплённая библиотека",
                D::Maf,
                "asset array маф массив выравнивание",
            ),
        ] {
            add(
                name,
                detail,
                "",
                aliases,
                Action::DetailAuthor(E::Mode(mode)),
                available,
            );
        }
        if model.living_view().is_some() {
            add(
                "Озеленение 3D",
                "Растения, смесь, изгородь и фактические посадки",
                "",
                "vegetation plant hedge flower озеленение растения",
                Action::DetailAuthor(E::Mode(D::Planting)),
                available,
            );
            add(
                "Освещение 3D",
                "Закреплённый IES, направление и прямой свет",
                "",
                "light lamp ies lux освещение свет",
                Action::DetailAuthor(E::Mode(D::Lighting)),
                available,
            );
        }
        if s.detail_author.mode == D::Maf {
            add(
                "Массив вдоль дорожки",
                "Точный закреплённый прототип",
                "",
                "array spacing массив шаг",
                Action::DetailAuthor(E::BeginArray),
                available
                    && s.choice_record(Space::Detail)
                        .is_some_and(|id| model.pinned_asset(id).is_some()),
            );
        }
    }
    if e.native && e.doc.active == Space::Concept {
        add(
            "Создать композицию",
            "Готовые узоры, дорожки и биопоток",
            "",
            "генерация паттерн узор биопоток",
            if model.composition_view().is_some() {
                Action::Composition(super::visual::composition_author::Edit::Open)
            } else if model.geometry_v2_view().is_some() {
                Action::Project(super::project_session::Action::Migrate)
            } else {
                Action::Guided(super::guided_editor::Edit::Open)
            },
            true,
        );
    }

    add(
        "Сохранить проект",
        "Файл текущего проекта",
        "Ctrl/⌘ S",
        "save сохранить запись",
        Action::Save,
        true,
    );
    add(
        "Открыть проект",
        if e.native {
            "Выбрать другой файл проекта"
        } else {
            "Перечитать текущий файл"
        },
        "Ctrl/⌘ O",
        "open load reload файл",
        Action::Open,
        true,
    );
    if e.native {
        use super::project_session::Action as P;
        add(
            "Новый проект",
            "Создать пустой проект",
            "Ctrl/⌘ N",
            "new создать",
            Action::Project(P::New),
            true,
        );
        add(
            "Сохранить как…",
            "Сохранить новый файл",
            "Ctrl/⌘ ⇧ S",
            "save as копия",
            Action::Project(P::SaveAs),
            true,
        );
        add(
            "Главный экран",
            "Недавние проекты",
            "",
            "home недавние",
            Action::Project(P::Home),
            true,
        );
    }
    add(
        "Отменить действие",
        "История проекта",
        "Ctrl/⌘ Z",
        "undo назад отмена",
        Action::Undo,
        e.doc.model.can_undo(),
    );
    add(
        "Повторить действие",
        "История проекта",
        "Ctrl/⌘ ⇧ Z",
        "redo вперед вернуть",
        Action::Redo,
        e.doc.model.can_redo(),
    );
    add(
        "Видение",
        "Рабочее пространство",
        "F1",
        "vision идеи альбом",
        Action::Tab(Space::Vision),
        space != Space::Vision,
    );
    add(
        "Концепция",
        "Рабочее пространство",
        "F2",
        "concept эскиз план",
        Action::Tab(Space::Concept),
        space != Space::Concept,
    );
    add(
        "Детали",
        "Рабочее пространство",
        "F3",
        "detail спецификация",
        Action::Tab(Space::Detail),
        space != Space::Detail,
    );
    add(
        if s.inspector_collapsed {
            "Показать инспектор"
        } else {
            "Скрыть инспектор"
        },
        "Свойства и рабочее поле",
        "Ctrl/⌘ .",
        "focus inspector панель свойства полноэкранный",
        Action::ToggleInspector,
        true,
    );
    let graph_open = space == Space::Concept && s.design.open;
    add(
        "Вписать в рабочее поле",
        "Масштаб и центр",
        "F",
        "fit view zoom масштаб центр",
        if graph_open {
            Action::DesignGraph(DesignEdit::Fit)
        } else {
            Action::Fit
        },
        true,
    );
    if space == Space::Vision {
        if s.source.open {
            add(
                "Вернуться к идеям",
                "Видение",
                "",
                "vision notes альбом заметка",
                Action::VisionSources(false),
                true,
            );
            add(
                "Импортировать исходный файл",
                if s.source.job_active {
                    "Импорт уже выполняется"
                } else {
                    "Путь DWG / GeoJSON"
                },
                "",
                "import dwg dxf geojson загрузить исходные",
                Action::SourceImport,
                !s.source.job_active,
            );
            add(
                "Выбрать файл DWG…",
                "Нативный выбор файла",
                "",
                "browse import dwg файл",
                Action::SourceBrowse,
                e.native && !s.source.job_active,
            );
            add(
                "Выгрузить исходный файл",
                "Выбранный слой",
                "",
                "export dwg выгрузка",
                Action::SourceExport,
                s.source.selected.is_some(),
            );
            add("Настроить слои и участок", "Роли исходного DWG", "", "layers survey слои рельеф", Action::SourceSetup(true), s.source.selected.and_then(|id| model.record(id)).is_some_and(|a| matches!(a, Artifact::SourceLayer { layer } if layer.native_dwg.is_some())));
            add("Создать участок из DWG", "Проверка ролей и отметок", "", "site terrain tin участок рельеф", Action::SourceCreateSite, s.source.setup_open && s.source.selected.and_then(|id| model.record(id)).is_some_and(|a| matches!(a,Artifact::SourceLayer { layer } if layer.native_dwg.is_some())));
        } else {
            add(
                "Новая идея",
                "Заметка на холсте",
                "N",
                "note vision мысль заметка",
                Action::NewNote,
                true,
            );
            add(
                "Редактировать карточку",
                "Выберите идею или лист",
                "E",
                "edit текст карточка",
                Action::EditText,
                matches!(record, Some(Artifact::Note { .. } | Artifact::Sheet { .. })),
            );
            add(
                "Новый лист альбома",
                "Лист связан с выбранной идеей",
                "",
                "album sheet лист",
                Action::NewSheet,
                s.note(model).is_some(),
            );
            add(
                "Связать идеи",
                "Выбрать две карточки",
                "",
                "connect link связь",
                Action::Tool(Tool::Connect),
                true,
            );
            add(
                "Исходные данные",
                "DWG / GeoJSON",
                "",
                "sources import dwg рельеф",
                Action::VisionSources(true),
                true,
            );
        }
    }
    if space == Space::Concept && model.composition_view().is_none() {
        add(
            if graph_open {
                "Закрыть граф"
            } else {
                "Открыть процедурный граф"
            },
            "Настоящие узлы проекта",
            "",
            "graph nodes генерация узор паттерн правила",
            Action::DesignGraph(DesignEdit::Toggle),
            graph_open || no_draft,
        );
        if graph_open {
            add(
                if s.design.plan {
                    "Вернуться к графу"
                } else {
                    "План результатов"
                },
                "Граф / план",
                "",
                "graph plan preview",
                Action::DesignGraph(DesignEdit::Plan(!s.design.plan)),
                true,
            );
            add(
                "Добавить узел",
                "Каталог узлов",
                "N",
                "node add паттерн правило",
                Action::DesignGraph(DesignEdit::AddPalette(true)),
                true,
            );
            let g = model.design_graph();
            let selected = s.design.selected.and_then(|id| g.node(id));
            let output = selected.is_some_and(|n| graph_editor::is_previewable(n.kind.output()))
                || s.design
                    .output
                    .and_then(|id| g.node(id))
                    .is_some_and(|n| graph_editor::is_previewable(n.kind.output()));
            add(
                "Предпросмотр графа",
                "Без изменения объектов",
                "",
                "preview generate расчет предложение",
                Action::DesignGraph(DesignEdit::Preview),
                output,
            );
            let ready = s.design.preview.as_ref().is_some_and(|v| {
                v.revision == model.revision() && v.diff.added + v.diff.updated + v.diff.removed > 0
            });
            add(
                "Применить результат графа",
                if ready {
                    "Одно отменяемое действие"
                } else {
                    "Нужен актуальный предпросмотр с изменениями"
                },
                "",
                "apply bake обновить создать",
                Action::DesignGraph(DesignEdit::Apply),
                ready,
            );
            add(
                "Дублировать узел",
                "Выбранная карточка",
                "",
                "duplicate copy копия",
                Action::DesignGraph(DesignEdit::Duplicate),
                selected.is_some(),
            );
            add(
                "Удалить узел",
                "Выбранная карточка, без удаления ручных объектов",
                "Del",
                "delete remove",
                Action::DesignGraph(DesignEdit::Delete),
                selected.is_some(),
            );
            for kind in NodeType::ALL {
                add(
                    kind.label(),
                    "Добавить узел графа",
                    "",
                    "node add добавить новый",
                    Action::DesignGraph(DesignEdit::Add(kind)),
                    true,
                );
            }
            if matches!(
                selected.map(|n| &n.kind),
                Some(GraphNodeKind::ZonePattern { .. })
            ) {
                add(
                    "Галерея зон",
                    "Алгоритмы выбранного узла",
                    "",
                    "patterns gallery узоры",
                    Action::DesignGraph(DesignEdit::PatternGallery(true)),
                    true,
                );
                for pattern in [
                    ZonePattern::Voronoi,
                    ZonePattern::Hexagonal,
                    ZonePattern::Rectangular,
                    ZonePattern::Staggered,
                    ZonePattern::Triangular,
                ] {
                    let aliases = match pattern {
                        ZonePattern::Voronoi => "voronoi вороной",
                        ZonePattern::Hexagonal => "hex honeycomb соты",
                        ZonePattern::Rectangular => "grid rectangle прямоугольный",
                        ZonePattern::Staggered => "staggered кирпичный",
                        ZonePattern::Triangular => "triangle треугольный",
                    };
                    add(
                        graph_editor::zone_label(pattern),
                        "Алгоритм зон",
                        "",
                        aliases,
                        Action::DesignGraph(DesignEdit::ZoneAlgorithm(pattern)),
                        true,
                    );
                }
            }
            if matches!(
                selected.map(|n| &n.kind),
                Some(GraphNodeKind::FlowField { .. })
            ) {
                add(
                    "Галерея биопотока",
                    "Три направленных сценария",
                    "",
                    "organic flow bionic органика бионика узор",
                    Action::DesignGraph(DesignEdit::PatternGallery(true)),
                    true,
                );
                add(
                    "Новый вариант биопотока",
                    "Изменить сохранённое зерно, без применения",
                    "",
                    "randomize seed variation рандомизация зерно",
                    Action::DesignGraph(DesignEdit::FlowVariant),
                    true,
                );
                for preset in graph_editor::FLOW_PRESETS {
                    add(
                        graph_editor::flow_label(preset),
                        graph_editor::flow_description(preset),
                        "",
                        "organic bionic flow islands veins meadow бионический поток остров",
                        Action::DesignGraph(DesignEdit::FlowPreset(preset)),
                        true,
                    );
                }
            }
            if matches!(
                selected.map(|n| &n.kind),
                Some(GraphNodeKind::PathPattern { .. })
            ) {
                add(
                    "Галерея дорожек",
                    "Алгоритмы выбранного узла",
                    "",
                    "patterns gallery узоры",
                    Action::DesignGraph(DesignEdit::PatternGallery(true)),
                    true,
                );
                for pattern in [
                    PathPattern::Voronoi,
                    PathPattern::Hexagonal,
                    PathPattern::Triangular,
                    PathPattern::Chladni,
                    PathPattern::Noise,
                    PathPattern::Wave,
                    PathPattern::Radial,
                    PathPattern::Concentric,
                    PathPattern::Branching,
                ] {
                    let aliases = match pattern {
                        PathPattern::Voronoi => "voronoi вороной",
                        PathPattern::Chladni => "chladni хладни nodal",
                        PathPattern::Noise => "noise органический шум",
                        PathPattern::Wave => "wave волна",
                        PathPattern::Radial => "radial радиальный",
                        PathPattern::Concentric => "rings concentric кольца",
                        PathPattern::Branching => "branching ветвление",
                        PathPattern::Hexagonal => "hex honeycomb соты",
                        PathPattern::Triangular => "triangle треугольный",
                    };
                    add(
                        graph_editor::path_label(pattern),
                        "Алгоритм дорожек",
                        "",
                        aliases,
                        Action::DesignGraph(DesignEdit::PathAlgorithm(pattern)),
                        true,
                    );
                }
            }
        } else {
            add(
                "Выбор объектов",
                "Перемещение мышью",
                "V",
                "select pick move выбрать",
                Action::Tool(Tool::Pick),
                true,
            );
            add(
                "Дорожка по оси",
                "Новый путь",
                "P",
                "path road линия тропа",
                Action::Tool(Tool::Path),
                true,
            );
            add(
                "Свободный контур",
                "Новая зона",
                "",
                "area polygon зона покрытие",
                Action::Tool(Tool::Area),
                true,
            );
            add(
                "Посадочная область",
                "Маска посадки",
                "M",
                "mask planting зона",
                Action::Tool(Tool::Mask),
                true,
            );
            if !s.scene_primary {
                add(
                    "Свободный эскиз",
                    "Рисовать линию",
                    "",
                    "sketch draw линия карандаш",
                    Action::Tool(Tool::Sketch),
                    true,
                );
            }
            add(
                "Условное дерево",
                "Разместить замысел",
                "",
                "tree дерево",
                Action::Tool(Tool::Tree),
                true,
            );
            add(
                "Условный куст",
                "Разместить замысел",
                "",
                "shrub куст",
                Action::Tool(Tool::Shrub),
                true,
            );
            add(
                "Посадочная масса",
                "Разместить замысел",
                "",
                "mass посадки",
                Action::Tool(Tool::Mass),
                true,
            );
            add(
                "Кисть растений",
                "Разместить несколько замыслов",
                "B",
                "brush растения",
                Action::Tool(Tool::Brush),
                true,
            );
            add(
                "Завершить контур или ось",
                "Текущий эскиз",
                "Enter",
                "finish done готово",
                Action::Finish,
                matches!(s.tool, Tool::Path | Tool::Area | Tool::Mask)
                    && s.draft.len() >= if s.tool == Tool::Path { 2 } else { 3 },
            );
            add(
                "Применить кисть",
                "Разместить предложенные растения",
                "Enter",
                "brush apply",
                Action::BrushApply,
                s.tool == Tool::Brush && !s.brush_preview.is_empty(),
            );
            add(
                "Переключить привязки",
                "Привязка к геометрии",
                "S",
                "snap точность",
                Action::Snap,
                true,
            );
            add(
                "Группа объектов",
                "Множественный выбор",
                "G",
                "group multi группа",
                Action::GroupMode,
                true,
            );
            add(
                "Ширина дорожки",
                "Выбранная дорожка или инструмент",
                "",
                "path width ширина",
                Action::EditPathWidth,
                path || s.tool == Tool::Path,
            );
            if let Some(id) = path_id.filter(|id| model.concept_path(*id).is_some()) {
                add(
                    "Название дорожки",
                    "Выбранная ось",
                    "",
                    "rename label path",
                    Action::EditPathLabel(id),
                    true,
                );
            }
        }
    }
    if matches!(space, Space::Concept | Space::Detail) && !graph_open {
        for typology in PlantType::ALL {
            add(
                typology.label(),
                if symbol {
                    "Детализировать выбранный замысел"
                } else {
                    "Выберите условное растение"
                },
                "",
                "detail plant растение детализация",
                Action::DetailTypology(typology),
                symbol,
            );
        }
        add(
            "Детализировать покрытие",
            "Выбранный концептуальный контур",
            "",
            "paving material покрытие мощение",
            Action::DetailPaving,
            surface,
        );
        if space == Space::Concept {
            add(
                "Создать газон",
                "Выбранный контур",
                "",
                "grass lawn поле",
                Action::CreateCover(GroundCoverKind::Grass),
                matches!(record, Some(Artifact::Surface { .. })),
            );
            add(
                "Создать луг",
                "Выбранный контур",
                "",
                "meadow cover поле",
                Action::CreateCover(GroundCoverKind::Meadow),
                matches!(record, Some(Artifact::Surface { .. })),
            );
        }
        for (kind, label, aliases) in [
            (
                CatalogKind::Plant,
                "Каталог растений",
                "catalog plant species питомник",
            ),
            (
                CatalogKind::Paving,
                "Каталог конструкций",
                "catalog paving слои",
            ),
            (
                CatalogKind::Material,
                "Каталог материалов",
                "catalog material текстура",
            ),
        ] {
            add(
                label,
                "Карточки текущего проекта",
                "",
                aliases,
                Action::Catalog(CatalogEdit::Open(kind)),
                no_draft,
            );
        }
        if s.catalog.open {
            add(
                "Закрыть каталог",
                "Вернуться к свойствам",
                "",
                "close catalog",
                Action::Catalog(CatalogEdit::Close),
                true,
            );
            add(
                "Новая карточка каталога",
                "Текущая категория",
                "",
                "new catalog card",
                Action::Catalog(CatalogEdit::New),
                true,
            );
        }
    }
    if space == Space::Detail {
        add(
            "План",
            "Двумерный вид",
            "",
            "plan 2d карта",
            Action::DetailView(false),
            s.detail_3d,
        );
        add(
            "3D-сцена",
            "Проектное окружение",
            "",
            "3d render view сцена графика",
            Action::DetailView(true),
            !s.detail_3d,
        );
        add(
            "Общий вид участка",
            "Камера 3D",
            "",
            "overview fit участок",
            Action::DetailOverview,
            true,
        );
        add(
            "Сменить ракурс",
            "Камера 3D",
            "",
            "camera orbit ракурс",
            Action::DetailCamera,
            true,
        );
        add(
            "Ведомость объектов",
            "Экспорт проектной ведомости",
            "",
            "schedule csv export спецификация ведомость",
            Action::ScheduleExport,
            true,
        );
        add(
            "Перейти к замыслу",
            "Исходный объект",
            "",
            "source concept связь",
            Action::GoSource,
            symbol || surface,
        );
        add(
            "Вид растения",
            "Выбранный детальный экземпляр",
            "",
            "species plant edit",
            Action::EditPlantText(0),
            matches!(record, Some(Artifact::Plant { .. })),
        );
    }
    // All strings case-insensitive, with ё/е normalization; terms may match
    // label, context help, alias, or keyboard shortcut. Prefer exact label
    // prefix to broad context matches, preserving registry order for ties.
    let query = normalize_text(s.palette.query.trim());
    if query.is_empty() {
        return rows;
    }
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut ranked = rows
        .into_iter()
        .enumerate()
        .filter_map(|(order, row)| {
            let label = normalize_text(row.label);
            let aliases = normalize_text(row.aliases);
            let context = normalize_text(&format!("{} {}", row.detail, row.shortcut));
            if !terms
                .iter()
                .all(|t| label.contains(t) || aliases.contains(t) || context.contains(t))
            {
                return None;
            }
            let score = if label == query {
                0
            } else if label.starts_with(&query) {
                1
            } else if label.contains(&query) {
                2
            } else if terms
                .iter()
                .all(|t| label.contains(t) || aliases.contains(t))
            {
                3
            } else {
                4
            };
            Some(((score, !row.enabled, order), row))
        })
        .collect::<Vec<_>>();
    ranked.sort_by_key(|(key, _)| *key);
    ranked.into_iter().map(|(_, row)| row).collect()
}
