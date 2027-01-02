//! Native graphical workspace presentation. The primary editor shares a scene; legacy demos retain their layout.
mod asset_library_ui;
mod asset_studio_ui;
mod catalog_ui;
mod composition_ui;
mod design_graph_ui;
mod detail_author_ui;
mod guided_ui;
mod primary_ui;
mod vision_ui;
mod zone_ui;
use super::vision_media::ThumbnailCache;
mod project_ui;
use super::{
    Editor, Space,
    concept_pattern::{self, Pattern},
    contour_edit::{Grip, GripKind},
    detail_scene::DetailImage,
    paving_edit::{self, Edit as PavingEdit, Field as PavingField, Page as PavingPage},
    source_workspace::{self, CoordinatesChoice},
    visual::{self, Action, Layout, PlantField, Selection, State, TextKind, Tool},
};
use bevy::{prelude::*, window::PrimaryWindow};
use geometry::Shape;
use project::{
    Artifact, ConceptKind, EntityId, Project, ReferencePreview, SourceCoordinates, SourceKind,
    SourceLayer,
    planting::{GroundCoverKind, PlantType},
};

const BG: Color = Color::srgb(0.025, 0.025, 0.025);
const PANEL: Color = Color::srgb(0.063, 0.063, 0.063);
const ACTIVE: Color = Color::srgb(0.20, 0.20, 0.20);
const LIGHT: Color = Color::srgb(0.965, 0.965, 0.965);
const MUTE: Color = Color::srgb(0.73, 0.73, 0.73);
const LIME: Color = Color::srgb(0.86, 0.86, 0.86);
const AMBER: Color = Color::WHITE;
const TEAL: Color = Color::srgb(0.63, 0.63, 0.63);
#[derive(Component)]
pub(super) struct WorkspaceRoot;
#[derive(Resource)]
pub(super) struct StudioFont(Handle<Font>, Handle<Font>, Handle<Font>);
#[derive(Clone, PartialEq)]
pub(super) struct RenderKey {
    state: State,
    terrain_info: (bool, usize),
    coverage: (f64, f64, f64),
    navigation_free: bool,
    space: Space,
    revision: u64,
    load_epoch: u64,
    status: String,
    size: Vec2,
}

pub(super) fn setup_font(commands: &mut Commands, fonts: &mut Assets<Font>) {
    let (regular, medium, semibold) = crate::ui_font::inter(fonts);
    commands.insert_resource(StudioFont(regular, medium, semibold));
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(x),
        top: px(y),
        width: px(w.max(1.)),
        height: px(h.max(1.)),
        ..default()
    }
}
struct Painter<'a, 'b, 'c> {
    cmd: &'a mut Commands<'b, 'c>,
    font: Handle<Font>,
    medium: Handle<Font>,
    semibold: Handle<Font>,
    measured_parent: Option<Entity>,
    measured_bottom: f32,
}
impl Painter<'_, '_, '_> {
    fn measure(&mut self, parent: Entity, bottom: f32) {
        if self.measured_parent == Some(parent) && bottom.is_finite() {
            self.measured_bottom = self.measured_bottom.max(bottom);
        }
    }
    fn panel(&mut self, parent: Entity, r: Rect, color: Color, clip: bool) -> Entity {
        self.measure(parent, r.max.y);
        self.cmd
            .spawn((
                ChildOf(parent),
                Node {
                    border_radius: BorderRadius::all(px(6.)),
                    border: UiRect::all(px(1.)),
                    overflow: if clip {
                        Overflow::clip()
                    } else {
                        Overflow::visible()
                    },
                    ..rect(r.min.x, r.min.y, r.width(), r.height())
                },
                BackgroundColor(color),
                BorderColor::all(Color::srgb(0.18, 0.18, 0.18)),
            ))
            .id()
    }
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        parent: Entity,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: impl Into<String>,
        size: f32,
        color: Color,
    ) {
        self.measure(parent, y + h);
        let font = if size >= 19. {
            self.semibold.clone()
        } else if size >= 16. {
            self.medium.clone()
        } else {
            self.font.clone()
        };
        self.cmd.spawn((
            ChildOf(parent),
            rect(x, y, w, h),
            Text::new(text),
            TextFont {
                font: font.into(),
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
        ));
    }
    #[allow(clippy::too_many_arguments)]
    fn button(
        &mut self,
        parent: Entity,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        action: Action,
        on: bool,
    ) {
        self.measure(parent, y + h);
        let prominent = matches!(
            action,
            Action::ApplyText
                | Action::Guided(super::guided_editor::Edit::Apply)
                | Action::Composition(visual::composition_author::Edit::Apply)
                | Action::PlantingConfirm
                | Action::BrushApply
                | Action::SourceCreateSite
                | Action::Catalog(super::catalog_editor::Edit::Apply)
        ) || on
            && matches!(
                action,
                Action::Save | Action::DesignGraph(super::graph_editor::Edit::Apply)
            );
        let p = self
            .cmd
            .spawn((
                ChildOf(parent),
                Node {
                    border_radius: BorderRadius::all(px(6.)),
                    border: UiRect::all(px(1.)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..rect(x, y, w, h)
                },
                BackgroundColor(if prominent {
                    LIGHT
                } else if on {
                    ACTIVE
                } else {
                    PANEL
                }),
                BorderColor::all(if prominent {
                    LIGHT
                } else if on {
                    Color::srgb(0.58, 0.58, 0.58)
                } else {
                    Color::srgb(0.21, 0.21, 0.21)
                }),
                action,
            ))
            .id();
        self.cmd.spawn((
            ChildOf(p),
            Text::new(label),
            TextFont {
                font: self.medium.clone().into(),
                font_size: FontSize::Px(
                    ((w - 10.) / (label.chars().count().max(1) as f32 * 0.56)).clamp(11.5, 14.),
                ),
                ..default()
            },
            TextColor(if prominent { BG } else { LIGHT }),
        ));
    }
    #[allow(clippy::too_many_arguments)]
    fn disabled_button(&mut self, parent: Entity, x: f32, y: f32, w: f32, h: f32, label: &str) {
        self.measure(parent, y + h);
        let b = self
            .cmd
            .spawn((
                ChildOf(parent),
                Node {
                    border_radius: BorderRadius::all(px(6.)),
                    border: UiRect::all(px(1.)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..rect(x, y, w, h)
                },
                BackgroundColor(BG),
                BorderColor::all(Color::srgb(0.16, 0.16, 0.16)),
            ))
            .id();
        self.cmd.spawn((
            ChildOf(b),
            Text::new(label),
            TextFont {
                font: self.medium.clone().into(),
                font_size: FontSize::Px(13.),
                ..default()
            },
            TextColor(Color::srgb(0.48, 0.48, 0.48)),
        ));
    }
    fn block(&mut self, parent: Entity, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.measure(parent, y + h);
        self.cmd
            .spawn((ChildOf(parent), rect(x, y, w, h), BackgroundColor(color)));
    }
    fn line(&mut self, parent: Entity, a: Vec2, b: Vec2, width: f32, color: Color) {
        let d = b - a;
        let len = d.length();
        if !len.is_finite() || len < 0.2 {
            return;
        }
        let c = (a + b) * 0.5;
        self.cmd.spawn((
            ChildOf(parent),
            rect(c.x - len / 2., c.y - width / 2., len, width),
            UiTransform::from_rotation(Rot2::radians(d.y.atan2(d.x))),
            BackgroundColor(color),
        ));
    }
    fn circle(
        &mut self,
        parent: Entity,
        center: Vec2,
        r: f32,
        fill: Color,
        border: Color,
        width: f32,
    ) {
        if !r.is_finite() || r < 0.5 {
            return;
        }
        self.cmd.spawn((
            ChildOf(parent),
            Node {
                border_radius: BorderRadius::MAX,
                border: UiRect::all(px(width)),
                ..rect(center.x - r, center.y - r, r * 2., r * 2.)
            },
            BackgroundColor(fill),
            BorderColor::all(border),
        ));
    }
    fn wire(&mut self, parent: Entity, a: Vec2, b: Vec2, width: f32, color: Color) {
        let c1 = a + Vec2::new(65., 0.);
        let c2 = b - Vec2::new(65., 0.);
        let mut prev = a;
        for i in 1..=16 {
            let t = i as f32 / 16.;
            let u = 1. - t;
            let q = a * u * u * u + c1 * 3. * u * u * t + c2 * 3. * u * t * t + b * t * t * t;
            self.line(parent, prev, q, width, color);
            prev = q;
        }
    }
    fn grid(&mut self, parent: Entity, size: Vec2, pan: Vec2, step: f32) {
        let step = step.max(14.);
        let color = Color::srgb(0.15, 0.15, 0.15);
        let mut x = pan.x.rem_euclid(step);
        while x < size.x {
            self.block(parent, x, 0., 0.7, size.y, color);
            x += step;
        }
        let mut y = pan.y.rem_euclid(step);
        while y < size.y {
            self.block(parent, 0., y, size.x, 0.7, color);
            y += step;
        }
    }
    fn fill_polygon(&mut self, parent: Entity, points: &[Vec2], size: Vec2, color: Color) {
        if points.len() < 3 {
            return;
        }
        let low = points
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min)
            .clamp(0., size.y);
        let high = points
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max)
            .clamp(0., size.y);
        let mut y = low;
        while y < high {
            let h = (high - y).min(5.);
            let cy = y + h / 2.;
            let mut xs = vec![];
            let mut a = points[points.len() - 1];
            for &b in points {
                if (a.y > cy) != (b.y > cy) {
                    xs.push(a.x + (b.x - a.x) * (cy - a.y) / (b.y - a.y));
                }
                a = b;
            }
            xs.sort_by(f32::total_cmp);
            for pair in xs.as_chunks::<2>().0 {
                let x = pair[0].clamp(0., size.x);
                let end = pair[1].clamp(0., size.x);
                if end > x {
                    self.block(parent, x, y, end - x, h + 0.15, color);
                }
            }
            y += 5.;
        }
    }
    fn outline(&mut self, parent: Entity, p: &[Vec2], closed: bool, width: f32, color: Color) {
        for q in p.windows(2) {
            self.line(parent, q[0], q[1], width, color);
        }
        if closed && let (Some(a), Some(b)) = (p.last(), p.first()) {
            self.line(parent, *a, *b, width, color);
        }
    }
}
fn bounds(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_corners(Vec2::new(x, y), Vec2::new(x + w, y + h))
}
fn ru_material(v: &str) -> &str {
    match v {
        "Stone pavers" => "Каменная брусчатка",
        "Granite pavers" => "Гранитная брусчатка",
        "Clay brick" => "Клинкер",
        "Granite slab" => "Гранитная плита",
        "Concrete slab" => "Бетонная плита",
        "Sandstone slab" => "Песчаник",
        "Gravel" => "Гравий",
        "Sand" => "Песок",
        "Crushed stone" => "Щебень",
        "Timber deck" => "Деревянный настил",
        "Thermowood" => "Термодревесина",
        "Wood composite" => "ДПК",
        "Bedding" => "Подстилающий слой",
        "Base" => "Основание",
        "Gravel base" => "Щебёночное основание",
        "Concrete base" => "Бетонное основание",
        "Drainage aggregate" => "Дренажный щебень",
        "Subbase" => "Подоснование",
        "Mulch" => "Мульча",
        "granite" => "Гранит",
        "stone" => "Камень",
        _ => v,
    }
}
fn ru_pattern(v: &str) -> &str {
    match v {
        "Running bond" => "Вразбежку",
        "Stacked bond" => "Шов в шов",
        "Loose scatter" => "Насыпь",
        "Parallel boards" => "Параллельные доски",
        _ => v,
    }
}
fn ru_species(v: &str) -> &str {
    match v {
        "Betula pendula" => "Берёза повислая",
        _ => v,
    }
}
fn ru_symbol(v: &str) -> &str {
    match v {
        "Tree" => "Дерево",
        "Shrub" => "Куст",
        "Planting mass" => "Посадочный массив",
        "Surface sketch" => "Эскиз покрытия",
        _ => v,
    }
}
fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn rgb(t: [u8; 3], a: f32) -> Color {
    Color::srgba(
        f32::from(t[0]) / 255.,
        f32::from(t[1]) / 255.,
        f32::from(t[2]) / 255.,
        a,
    )
}

fn header(p: &mut Painter, root: Entity, e: &Editor, s: &State, size: Vec2) {
    if s.scene_primary {
        primary_ui::header(p, root, e, s, size);
        return;
    }
    p.block(root, 0., 0., size.x, 116., PANEL);
    p.block(root, 0., 47., size.x, 1., Color::srgb(0.18, 0.18, 0.18));
    p.text(root, 16., 5., 200., 24., "landscapethat!", 18., LIGHT);
    let project_name = if e.native && !s.session.bound {
        std::borrow::Cow::Borrowed("Без названия")
    } else {
        e.path.file_name().unwrap_or_default().to_string_lossy()
    };
    let display = project_name
        .trim_end_matches(".lndscp.json")
        .trim_end_matches(".json");
    let title = if display.chars().count() > 24 {
        format!("{}…", display.chars().take(23).collect::<String>())
    } else {
        display.to_owned()
    };
    p.text(
        root,
        17.,
        27.,
        195.,
        18.,
        format!("{}{}", title, if s.dirty(e) { "  •" } else { "" }),
        11.5,
        MUTE,
    );
    let right = size.x - 388.;
    let tab_x = ((size.x - 306.) * 0.5).min(right - 318.).max(228.);
    let tabs = p.panel(root, bounds(tab_x, 7., 306., 34.), BG, true);
    for (i, (name, space)) in [
        ("Видение", Space::Vision),
        ("Концепция", Space::Concept),
        ("Детали", Space::Detail),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            tabs,
            3. + 100. * i as f32,
            3.,
            98.,
            28.,
            name,
            Action::Tab(space),
            e.doc.active == space,
        );
    }
    let mut x = right;
    for (label, action, w) in [
        (
            if e.native {
                "Файл"
            } else {
                "Открыть"
            },
            if e.native {
                Action::Project(super::project_session::Action::Menu)
            } else {
                Action::Open
            },
            72.,
        ),
        ("Отменить", Action::Undo, 77.),
        ("Вернуть", Action::Redo, 70.),
        ("Поиск", Action::PaletteOpen, 65.),
        ("Сохранить", Action::Save, 84.),
    ] {
        let disabled = e.native
            && ((action == Action::Undo && !e.doc.model.can_undo())
                || (action == Action::Redo && !e.doc.model.can_redo()));
        if disabled {
            p.block(root, x, 7., w, 34., Color::srgb(0.04, 0.04, 0.04));
            p.text(
                root,
                x + 6.,
                15.,
                w - 12.,
                22.,
                label,
                12.,
                Color::srgb(0.39, 0.39, 0.39),
            );
        } else {
            p.button(
                root,
                x,
                7.,
                w,
                34.,
                label,
                action,
                action == Action::Save && s.dirty(e),
            );
        }
        x += w + 3.;
    }
    let mut tools: Vec<(&str, Action, bool)> = match e.doc.active {
        Space::Concept if s.guided.open => vec![
            (
                "Генерация",
                Action::Guided(super::guided_editor::Edit::Open),
                true,
            ),
            (
                "Предпросмотр",
                Action::Guided(super::guided_editor::Edit::Preview),
                s.guided.ready() && !s.guided.busy,
            ),
            (
                "Применить",
                Action::Guided(super::guided_editor::Edit::Apply),
                !s.guided.busy
                    && s.guided.preview.as_ref().is_some_and(|v| {
                        v.revision == e.doc.model.revision()
                            && (v.graph_changed
                                || v.aggregate.diff.added
                                    + v.aggregate.diff.updated
                                    + v.aggregate.diff.removed
                                    > 0)
                    }),
            ),
            ("Вписать", Action::Fit, false),
            (
                "Закрыть",
                Action::Guided(super::guided_editor::Edit::Close),
                false,
            ),
        ],
        Space::Vision if s.source.open => vec![
            ("Идеи", Action::VisionSources(false), false),
            ("Исходные данные", Action::VisionSources(true), true),
            ("Файл…", Action::SourceBrowse, false),
            ("Путь", Action::SourceImport, false),
            ("Выгрузка", Action::SourceExport, false),
            ("Вписать", Action::Fit, false),
        ],
        Space::Vision => vec![
            ("Идеи", Action::VisionSources(false), !s.vision.album),
            ("Исходные данные", Action::VisionSources(true), false),
            ("Заметка", Action::NewNote, false),
            if e.native {
                ("Альбом", Action::VisionAlbum(true), s.vision.album)
            } else {
                ("Лист", Action::NewSheet, false)
            },
            (
                "Связь",
                Action::Tool(Tool::Connect),
                s.tool == Tool::Connect,
            ),
            ("Выбор", Action::Tool(Tool::Pick), s.tool == Tool::Pick),
            ("Вписать", Action::Fit, false),
            ("←", Action::Previous, false),
            ("→", Action::Next, false),
        ],
        Space::Concept if s.design.open => vec![
            (
                "Граф",
                Action::DesignGraph(super::graph_editor::Edit::Plan(false)),
                !s.design.plan,
            ),
            (
                "План",
                Action::DesignGraph(super::graph_editor::Edit::Plan(true)),
                s.design.plan,
            ),
            (
                "Узлы",
                Action::DesignGraph(super::graph_editor::Edit::AddPalette(true)),
                s.design.adding,
            ),
            (
                "Вписать",
                Action::DesignGraph(super::graph_editor::Edit::Fit),
                false,
            ),
            (
                "Предпросмотр",
                Action::DesignGraph(super::graph_editor::Edit::Preview),
                s.design.preview.is_some(),
            ),
            (
                "Применить",
                Action::DesignGraph(super::graph_editor::Edit::Apply),
                s.design.preview.as_ref().is_some_and(|p| {
                    p.revision == e.doc.model.revision()
                        && p.diff.added + p.diff.updated + p.diff.removed > 0
                }),
            ),
            (
                "Закрыть граф",
                Action::DesignGraph(super::graph_editor::Edit::Toggle),
                false,
            ),
        ],
        Space::Concept => vec![
            (
                "Генерация",
                Action::Guided(super::guided_editor::Edit::Open),
                false,
            ),
            ("Выбор", Action::Tool(Tool::Pick), s.tool == Tool::Pick),
            ("Дерево", Action::Tool(Tool::Tree), s.tool == Tool::Tree),
            ("Куст", Action::Tool(Tool::Shrub), s.tool == Tool::Shrub),
            ("Массив", Action::Tool(Tool::Mass), s.tool == Tool::Mass),
            ("Кисть", Action::Tool(Tool::Brush), s.tool == Tool::Brush),
            ("Группа", Action::GroupMode, s.group_mode),
            ("Привязки", Action::Snap, s.snap_on),
            ("Эскиз", Action::Tool(Tool::Sketch), s.tool == Tool::Sketch),
            ("Дорожка", Action::Tool(Tool::Path), s.tool == Tool::Path),
            ("Контур", Action::Tool(Tool::Area), s.tool == Tool::Area),
            ("Маска", Action::Tool(Tool::Mask), s.tool == Tool::Mask),
            ("Готово", Action::Finish, false),
            ("Вписать", Action::Fit, false),
            ("План", Action::DetailView(false), !s.detail_3d),
            ("3D", Action::DetailView(true), s.detail_3d),
            (
                "Граф +",
                Action::DesignGraph(super::graph_editor::Edit::Toggle),
                false,
            ),
        ],
        Space::Detail => vec![
            ("Выбор", Action::Tool(Tool::Pick), s.tool == Tool::Pick),
            ("Группа", Action::GroupMode, s.group_mode),
            ("Берёза", Action::DetailBirch, false),
            ("Покрытие", Action::DetailPaving, false),
            ("Источник", Action::GoSource, false),
            ("Ведомость", Action::ScheduleExport, false),
            ("Вписать", Action::Fit, false),
            ("План", Action::DetailView(false), !s.detail_3d),
            ("3D", Action::DetailView(true), s.detail_3d),
            ("Ракурс", Action::DetailCamera, s.detail_camera_preset > 0),
            (
                "Участок",
                Action::DetailOverview,
                s.detail_3d && s.detail_focus.is_none(),
            ),
        ],
    };
    if e.native
        && matches!(e.doc.active, Space::Concept | Space::Detail)
        && !s.guided.open
        && !s.design.open
    {
        tools.insert(
            1,
            (
                "Библиотека",
                Action::Library(super::asset_editor::Edit::Open),
                s.library.open,
            ),
        );
    }
    if !s.shared_scene && e.doc.active == Space::Concept {
        tools.retain(|(_, a, _)| !matches!(a, Action::DetailView(_) | Action::Guided(_)));
    }
    let flow_preview = e.doc.active == Space::Concept
        && s.design.open
        && s.design
            .preview
            .as_ref()
            .map(|p| p.output)
            .or(s.design.selected)
            .and_then(|id| e.doc.model.design_graph().node(id))
            .is_some_and(|n| n.kind.output() == project::design_graph::GraphPort::FlowField);
    if flow_preview {
        tools.retain(|(_, action, _)| {
            *action != Action::DesignGraph(super::graph_editor::Edit::Apply)
        });
        for (label, action, _) in &mut tools {
            if *action == Action::DesignGraph(super::graph_editor::Edit::Preview) {
                *label = "Общий предпросмотр";
            }
        }
    }
    // Separate creation/editing from navigation and commit actions: a quiet
    // two-line shelf with predictable tool size rather than squeezing labels.
    let secondary = |action: Action| {
        matches!(
            action,
            Action::Fit
                | Action::GroupMode
                | Action::Snap
                | Action::Finish
                | Action::Previous
                | Action::Next
                | Action::DetailView(_)
                | Action::DetailCamera
                | Action::DetailOverview
                | Action::ScheduleExport
                | Action::DesignGraph(
                    super::graph_editor::Edit::Fit
                        | super::graph_editor::Edit::Plan(_)
                        | super::graph_editor::Edit::Preview
                        | super::graph_editor::Edit::Apply
                        | super::graph_editor::Edit::Toggle
                )
        )
    };
    let (mut primary, mut secondary): (Vec<_>, Vec<_>) =
        tools.into_iter().partition(|(_, a, _)| !secondary(*a));
    // The inspector toggle reserves a distinct trailing slot on the first row.
    let width = |label: &str| (label.chars().count() as f32 * 7.6 + 22.).max(38.) + 5.;
    while primary
        .iter()
        .map(|(label, _, _)| width(label))
        .sum::<f32>()
        > size.x - 144.
        && primary.len() > 1
    {
        if let Some(tool) = primary.pop() {
            secondary.insert(0, tool);
        }
    }
    let mut end_x = 12.;
    for (row, items) in [primary, secondary].into_iter().enumerate() {
        let mut x = 12.;
        for (label, action, on) in items {
            let w = width(label) - 5.;
            if matches!(
                action,
                Action::DesignGraph(super::graph_editor::Edit::Apply)
                    | Action::Guided(
                        super::guided_editor::Edit::Apply | super::guided_editor::Edit::Preview
                    )
            ) && !on
            {
                p.disabled_button(root, x, 55. + 32. * row as f32, w, 28., label);
            } else {
                p.button(root, x, 55. + 32. * row as f32, w, 28., label, action, on);
            }
            x += w + 5.;
        }
        if row == 1 {
            end_x = x;
        }
    }
    // A short contextual cue uses remaining space; never displaces tools.
    if size.x - end_x > 220. {
        let cue = match e.doc.active {
            Space::Vision if s.source.open => "Исходные данные · DWG",
            Space::Vision => "Идеи · связи · альбом",
            Space::Concept if s.design.open => "Узлы · правила · результат",
            Space::Concept => "Эскиз · композиция",
            Space::Detail if s.detail_3d => "3D · окружение",
            Space::Detail => "Объекты · спецификации",
        };
        p.text(
            root,
            end_x + 8.,
            92.,
            size.x - end_x - 20.,
            20.,
            cue,
            12.,
            MUTE,
        );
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
fn draw_vision(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    size: Vec2,
    cache: &ThumbnailCache,
) {
    let model = &e.doc.model;
    if e.native && visual::vision_ids(model).is_empty() && s.editing.is_none() {
        vision_ui::welcome(p, parent, size);
        return;
    }
    let v = s.view(Space::Vision);
    p.grid(parent, size, v.pan, 48. * v.zoom);
    let cs = s.card_size();
    for &l in &model.vision().links {
        let a = s.card_position(model, l.from) + Vec2::new(cs.x, cs.y * 0.5);
        let b = s.card_position(model, l.to) + Vec2::new(0., cs.y * 0.5);
        let active =
            matches!(s.selected(Space::Vision),Some(Selection::Record(id))if id==l.from||id==l.to);
        p.wire(
            parent,
            a,
            b,
            if active { 2.8 } else { 2. },
            if active { LIME } else { TEAL },
        );
    }
    for (id, a) in model.records() {
        if let Artifact::Sheet { note, .. } = a {
            let a = s.card_position(model, *note) + Vec2::new(cs.x, cs.y * 0.5);
            let b = s.card_position(model, *id) + Vec2::new(0., cs.y * 0.5);
            p.wire(parent, a, b, 1.8, AMBER);
        }
    }
    if let Some(from) = s.wire
        && let Some(cursor) = s.cursor
    {
        p.wire(
            parent,
            s.card_position(model, from) + Vec2::new(cs.x, cs.y * 0.5),
            cursor,
            2.5,
            AMBER,
        );
    }
    for id in visual::vision_ids(model) {
        let pos = s.card_position(model, id);
        let selected = s.selected(Space::Vision) == Some(Selection::Record(id));
        let sheet = matches!(model.record(id), Some(Artifact::Sheet { .. }));
        let border = if selected {
            LIME
        } else if sheet {
            AMBER
        } else {
            Color::srgb(0.38, 0.38, 0.38)
        };
        let card = p
            .cmd
            .spawn((
                ChildOf(parent),
                Node {
                    border_radius: BorderRadius::all(px(9.)),
                    border: UiRect::all(px(if selected { 2. } else { 1. })),
                    overflow: Overflow::clip(),
                    ..rect(pos.x, pos.y, cs.x, cs.y)
                },
                BackgroundColor(if selected {
                    Color::srgb(0.18, 0.18, 0.18)
                } else {
                    PANEL
                }),
                BorderColor::all(border),
            ))
            .id();
        let z = v.zoom;
        let title = visual::note_title(model, id);
        let media_note = match model.record(id) {
            Some(Artifact::Sheet { note, .. }) => *note,
            _ => id,
        };
        let text_w = cs.x
            - if cache.get(media_note).is_some() {
                88. * z
            } else {
                24. * z
            };
        p.text(
            card,
            12. * z,
            9. * z,
            cs.x - 24. * z,
            20. * z,
            if sheet {
                "ЛИСТ АЛЬБОМА"
            } else {
                "ИДЕЯ"
            },
            (10. * z).clamp(8., 18.),
            if sheet { AMBER } else { LIME },
        );
        // Cyrillic captions can be wider than Latin. Keep card title on a single
        // readable line; the complete title remains in the editable inspector.
        let headline = short(
            &title,
            if cache.get(media_note).is_some() {
                16
            } else {
                24
            },
        );
        let title_size = (18. * z)
            .min((text_w - 2. * z) / (headline.chars().count().max(1) as f32 * 0.78))
            .clamp(8., 27.);
        p.text(
            card,
            12. * z,
            31. * z,
            text_w,
            37. * z,
            headline,
            title_size,
            LIGHT,
        );
        let body = match model.record(id) {
            Some(Artifact::Note { text }) => {
                let rest = text.lines().skip(1).collect::<Vec<_>>().join(" ");
                if rest.is_empty() {
                    short(text, 80)
                } else {
                    short(&rest, 100)
                }
            }
            Some(Artifact::Sheet { note, .. }) => {
                format!("Из идеи: {}", visual::note_title(model, *note))
            }
            _ => String::new(),
        };
        p.text(
            card,
            12. * z,
            68. * z,
            text_w,
            42. * z,
            body,
            (12. * z).clamp(8., 18.),
            MUTE,
        );
        if cache.get(media_note).is_some() {
            vision_ui::card_thumbnail(
                p,
                card,
                bounds(cs.x - 77. * z, 31. * z, 65. * z, 75. * z),
                media_note,
                cache,
            );
        }
        if !sheet {
            p.circle(
                parent,
                pos + Vec2::new(0., cs.y / 2.),
                6. * z.max(0.7),
                PANEL,
                TEAL,
                1.5,
            );
            p.circle(
                parent,
                pos + Vec2::new(cs.x, cs.y / 2.),
                6.5 * z.max(0.7),
                if selected { LIME } else { TEAL },
                LIGHT,
                1.,
            );
        }
    }
    if visual::vision_ids(model).is_empty() {
        p.text(
            parent,
            32.,
            55.,
            size.x - 64.,
            80.,
            "Начните с идеи. Добавьте заметку и соедините её с другой идеей.",
            23.,
            MUTE,
        );
    }
}
fn shape_record(p: &Project, space: Space, id: EntityId) -> Option<EntityId> {
    if space == Space::Detail
        && let Some((r, _)) = p.records().iter().find(|(_, a)| {
            matches!(a,Artifact::Paving{paving}if paving.boundary==id)
                || matches!(a,Artifact::GroundCover{cover}if cover.boundary==id)
        })
    {
        return Some(*r);
    }
    p.records().iter().find_map(|(r, a)| {
        (matches!(a,Artifact::Surface{surface}if surface.boundary==id)
            || matches!(a,Artifact::ConceptPath{path}if path.axis==id))
        .then_some(*r)
    })
}
#[derive(Default)]
pub(super) struct ReferenceCache {
    revision: Option<(u64, u64)>,
    paths: Vec<(EntityId, ReferencePreview)>,
    site: Option<project::site::SiteGeometry>,
}
impl ReferenceCache {
    fn update(&mut self, model: &Project, epoch: u64) {
        if self.revision == Some((model.revision(), epoch)) {
            return;
        }
        self.paths = source_workspace::layers(model)
            .filter_map(|(id, l)| l.preview().ok().map(|p| (id, p)))
            .collect();
        self.site = model
            .site()
            .and_then(|site| site.geometry(|id| model.get(id).map(|e| &e.shape)).ok());
        self.revision = Some((model.revision(), epoch));
    }
    fn get(&self, id: EntityId) -> Option<&ReferencePreview> {
        self.paths.iter().find(|(i, _)| *i == id).map(|(_, p)| p)
    }
}
/// Clip strokes to canvas bounds before creating UI nodes (large coordinates remain safe).
fn clip_stroke(a: Vec2, b: Vec2, size: Vec2) -> Option<(Vec2, Vec2)> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let d = b - a;
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for (q, r) in [
        (-d.x, a.x),
        (d.x, size.x - a.x),
        (-d.y, a.y),
        (d.y, size.y - a.y),
    ] {
        if q.abs() < 1e-8 {
            if r < 0. {
                return None;
            }
        } else {
            let t = r / q;
            if q < 0. {
                lo = lo.max(t)
            } else {
                hi = hi.min(t)
            }
            if lo > hi {
                return None;
            }
        }
    }
    Some((a + d * lo, a + d * hi))
}
fn reference_strokes(
    p: &mut Painter,
    parent: Entity,
    preview: &ReferencePreview,
    layer: &SourceLayer,
    size: Vec2,
    project: impl Fn(geometry::Point2) -> Vec2,
    selected: bool,
) -> bool {
    const BUDGET: usize = 3500;
    let mut drawn = 0;
    for (index, path) in preview.paths.iter().enumerate() {
        let role = preview.roles.get(index).copied().flatten();
        let kind = match role {
            Some(project::survey::LayerRole::Boundary) => SourceKind::Boundary,
            Some(project::survey::LayerRole::Buildings) => SourceKind::Buildings,
            Some(
                project::survey::LayerRole::Utilities | project::survey::LayerRole::Breaklines,
            ) => SourceKind::Utilities,
            _ => layer.kind,
        };
        let color = match kind {
            SourceKind::Boundary => Color::srgba(1., 1., 1., if selected { 1. } else { 0.8 }),
            SourceKind::Buildings => Color::srgba(0.8, 0.8, 0.8, 0.82),
            SourceKind::Utilities => Color::srgba(0.62, 0.62, 0.62, 0.85),
        };
        let width = if selected {
            2.8
        } else if kind == SourceKind::Boundary {
            2.
        } else {
            1.5
        };

        if path.points.len() == 1 {
            let q = project(path.points[0]);
            if q.is_finite() && Rect::from_corners(Vec2::ZERO, size).contains(q) {
                p.circle(parent, q, 3., color, color, 1.);
                drawn += 1;
            }
        } else {
            let n = path.points.len();
            let count = if path.closed { n } else { n - 1 };
            for i in 0..count {
                if let Some((a, b)) = clip_stroke(
                    project(path.points[i]),
                    project(path.points[(i + 1) % n]),
                    size,
                ) {
                    if kind == SourceKind::Utilities {
                        let len = (b - a).length();
                        let steps = (len / 12.).ceil().clamp(1., 128.) as usize;
                        for j in 0..steps {
                            let f = j as f32 / steps as f32;
                            let g = (j as f32 + 0.65) / steps as f32;
                            p.line(parent, a.lerp(b, f), a.lerp(b, g), width, color);
                            drawn += 1;
                            if drawn >= BUDGET {
                                return true;
                            }
                        }
                    } else {
                        p.line(parent, a, b, width, color);
                        drawn += 1;
                    }
                    if drawn >= BUDGET {
                        return true;
                    }
                }
            }
        }
    }
    false
}
fn draw_sources(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    size: Vec2,
    cache: &ReferenceCache,
) {
    p.grid(parent, size, s.source.pan, 80.);
    let group = s.source.group(&e.doc.model);
    let mut any = false;
    let mut limited = false;
    for (id, l) in source_workspace::layers(&e.doc.model).filter(|(_, l)| {
        l.visible && group.is_some_and(|g| source_workspace::same_group(g, &l.coordinates))
    }) {
        if let Some(v) = cache.get(id) {
            any = true;
            limited |= reference_strokes(
                p,
                parent,
                v,
                l,
                size,
                |q| s.source.local(q),
                s.source.selected == Some(id),
            );
        }
    }
    if !any {
        p.text(
            parent,
            24.,
            size.y * 0.42,
            size.x - 48.,
            70.,
            "Исходные слои не загружены.\nПеретащите DWG или нажмите «Импорт DWG».",
            21.,
            LIGHT,
        );
    }
    let info = match group {
        Some(SourceCoordinates::Wgs84) => {
            "WGS84 · долгота / широта, градусы · без перепроецирования"
        }
        Some(SourceCoordinates::Declared { .. } | SourceCoordinates::Cad { .. }) => {
            "Объявленная система источника · метры · без перепроецирования"
        }
        None => "ИСХОДНЫЕ ДАННЫЕ / только чтение",
    };
    let box_ = p.panel(parent, bounds(10., 10., size.x - 20., 34.), PANEL, true);
    p.text(box_, 8., 8., size.x - 36., 24., info, 13., LIGHT);
    if limited {
        p.text(
            parent,
            16.,
            size.y - 30.,
            size.x - 32.,
            24.,
            "На экране часть большой геометрии; выгрузка сохраняет весь оригинал.",
            13.,
            LIGHT,
        );
    }
}
fn source_inspector(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    cache: &ReferenceCache,
) {
    p.text(
        parent,
        14.,
        12.,
        w - 28.,
        30.,
        "Исходные данные",
        20.,
        LIGHT,
    );
    if s.source.job_active {
        label(p, parent, w, 54., "Работа с исходным файлом…");
        full(
            p,
            parent,
            w,
            90.,
            "Отменить операцию",
            Action::SourceCancelJob,
        );
        p.text(
            parent,
            14.,
            140.,
            w - 28.,
            100.,
            "Исходный проект не меняется до завершения чтения. Отмена не устанавливает результат.",
            14.,
            MUTE,
        );
        return;
    }
    if let Some(edit) = &s.editing
        && matches!(
            edit.kind,
            TextKind::SourceImport | TextKind::SourceExport(_) | TextKind::SourceAlignment(..)
        )
    {
        let title = if matches!(edit.kind, TextKind::SourceImport) {
            "Импорт DWG — путь к файлу"
        } else if matches!(edit.kind, TextKind::SourceAlignment(..)) {
            "Совмещение · метры или градусы"
        } else {
            "Выгрузка оригинала — новый путь"
        };
        label(p, parent, w, 51., title);
        let field = p.panel(parent, bounds(14., 84., w - 28., 105.), BG, true);
        p.text(
            field,
            8.,
            8.,
            w - 44.,
            89.,
            format!("{}|", edit.buffer),
            15.,
            LIGHT,
        );
        p.button(
            parent,
            14.,
            201.,
            (w - 34.) / 2.,
            34.,
            "Готово",
            Action::ApplyText,
            true,
        );
        p.button(
            parent,
            20. + (w - 34.) / 2.,
            201.,
            (w - 34.) / 2.,
            34.,
            "Отмена",
            Action::CancelText,
            false,
        );
        if matches!(edit.kind, TextKind::SourceImport) {
            full(p, parent, w, 250., "Выбрать файл…", Action::SourceBrowse);
            p.text(
                parent,
                14.,
                294.,
                w - 28.,
                80.,
                "Или вставьте путь (Ctrl/Cmd+V). Исходная геометрия только для чтения.",
                14.,
                MUTE,
            );
        } else if matches!(edit.kind, TextKind::SourceAlignment(..)) {
            p.text(
                parent,
                14.,
                250.,
                w - 28.,
                80.,
                "Ручное плоское совмещение, без перепроецирования CRS. Дробные значения разрешены.",
                14.,
                MUTE,
            );
        } else {
            p.text(parent,14.,250.,w-28.,80.,"Введите новый путь к файлу. Исходный DWG выгружается точно, существующий файл не заменяется.",14.,MUTE);
        }
        return;
    }
    if s.source.setup_open
        && let Some(Artifact::SourceLayer { layer }) =
            s.source.selected.and_then(|id| e.doc.model.record(id))
        && let Some(dwg) = &layer.native_dwg
    {
        let setup = layer
            .dwg_setup
            .clone()
            .unwrap_or_else(|| project::survey::DwgSetup::for_dwg(dwg));
        full(
            p,
            parent,
            w,
            47.,
            "← Исходные файлы",
            Action::SourceSetup(false),
        );
        label(
            p,
            parent,
            w,
            85.,
            format!("{} · роли слоёв", short(&layer.name, 22)),
        );
        let start = s.source.native_page.min(dwg.layers.len().saturating_sub(4));
        for (i, l) in dwg.layers.iter().enumerate().skip(start).take(4) {
            let y = 108. + (i - start) as f32 * 42.;
            let rule = setup.rule(&l.name);
            p.text(
                parent,
                14.,
                y,
                w - 150.,
                36.,
                format!("{} · {}", short(&l.name, 13), l.paths),
                12.,
                LIGHT,
            );
            p.button(
                parent,
                w - 142.,
                y,
                91.,
                32.,
                rule.role.label(),
                Action::NativeLayerRole(i),
                rule.role != project::survey::LayerRole::Reference,
            );
            p.button(
                parent,
                w - 47.,
                y,
                33.,
                32.,
                if rule.visible { "●" } else { "○" },
                Action::NativeLayerVisibility(i),
                rule.visible,
            );
        }
        p.button(
            parent,
            14.,
            277.,
            44.,
            26.,
            "←",
            Action::NativeLayerScroll(-4),
            false,
        );
        p.button(
            parent,
            w - 58.,
            277.,
            44.,
            26.,
            "→",
            Action::NativeLayerScroll(4),
            false,
        );
        p.text(
            parent,
            65.,
            277.,
            w - 130.,
            26.,
            format!("{} / {}", start + 1, dwg.layers.len()),
            13.,
            LIGHT,
        );
        label(
            p,
            parent,
            w,
            309.,
            format!("Совмещение · {} · без геопроекции", dwg.input_units.label()),
        );
        let half = (w - 34.) / 2.;
        for (i, (name, n)) in [
            ("X, м", setup.offset.x),
            ("Y, м", setup.offset.y),
            ("Угол, °", setup.rotation_deg),
            ("Z, м", setup.elevation_offset_m),
        ]
        .into_iter()
        .enumerate()
        {
            p.button(
                parent,
                14. + (i % 2) as f32 * (half + 6.),
                332. + (i / 2) as f32 * 36.,
                half,
                32.,
                &format!("{name}: {n:.3}"),
                Action::SourceAlignment(i as u8),
                false,
            );
        }
        full(
            p,
            parent,
            w,
            410.,
            "Создать участок из DWG",
            Action::SourceCreateSite,
        );
        p.text(
            parent,
            14.,
            449.,
            w - 28.,
            48.,
            "Одна замкнутая граница, POINT XYZ и линии 3D. Оригинал сохраняется.",
            12.,
            MUTE,
        );
        return;
    }
    label(p, parent, w, 47., "Категория нового слоя");
    for (i, k) in source_workspace::kinds().into_iter().enumerate() {
        p.button(
            parent,
            14. + i as f32 * ((w - 28.) / 3.),
            68.,
            (w - 40.) / 3.,
            30.,
            source_workspace::kind_label(k),
            Action::SourceKind(k),
            s.source.kind == k,
        );
    }
    label(p, parent, w, 104., "Единицы исходного чертежа");
    for (i, c) in CoordinatesChoice::choices().into_iter().enumerate() {
        p.button(
            parent,
            14. + i as f32 * ((w - 28.) / 4.),
            126.,
            (w - 43.) / 4.,
            30.,
            c.label(),
            Action::SourceCoordinates(c),
            s.source.coordinates == c,
        );
    }
    p.button(
        parent,
        14.,
        163.,
        (w - 34.) / 2.,
        34.,
        "Файл DWG…",
        Action::SourceBrowse,
        false,
    );
    p.button(
        parent,
        20. + (w - 34.) / 2.,
        163.,
        (w - 34.) / 2.,
        34.,
        "Выгрузка",
        Action::SourceExport,
        false,
    );
    p.text(
        parent,
        14.,
        205.,
        w - 28.,
        45.,
        "DWG: выберите или перетащите файл.\nGeoJSON дополнительно. Только чтение.",
        13.,
        MUTE,
    );
    let all = source_workspace::layers(&e.doc.model).collect::<Vec<_>>();
    let start = s.source.page.min(all.len().saturating_sub(3));
    for (i, (id, l)) in all.into_iter().skip(start).take(3).enumerate() {
        let y = 250. + i as f32 * 36.;
        p.button(
            parent,
            14.,
            y,
            w - 86.,
            32.,
            &format!(
                "{} · {}",
                source_workspace::kind_label(l.kind),
                short(&l.name, 13)
            ),
            Action::SourceSelect(id),
            s.source.selected == Some(id),
        );
        p.button(
            parent,
            w - 64.,
            y,
            50.,
            32.,
            if l.visible { "Вкл" } else { "Выкл" },
            Action::SourceToggle(id),
            l.visible,
        );
    }
    p.button(
        parent,
        14.,
        361.,
        50.,
        28.,
        "←",
        Action::SourceScroll(-3),
        false,
    );
    p.button(
        parent,
        w - 64.,
        361.,
        50.,
        28.,
        "→",
        Action::SourceScroll(3),
        false,
    );
    if !s
        .source
        .selected
        .and_then(|id| e.doc.model.record(id))
        .is_some_and(|a| matches!(a,Artifact::SourceLayer{layer} if layer.native_dwg.is_some()))
    {
        label(p, parent, w, 398., "Выбранный слой");
    }
    if let Some(id) = s.source.selected
        && let Some(Artifact::SourceLayer { layer }) = e.doc.model.record(id)
    {
        let n = cache.get(id).map(|v| v.features).unwrap_or_default();
        let mode = if layer.overlays(e.doc.model.crs()) {
            if cache
                .get(id)
                .is_some_and(|v| source_workspace::overlay_safe(layer, &e.doc.model, v))
            {
                if layer.dwg_setup.is_some() {
                    "Ручное совмещение · без геопроекции"
                } else {
                    "CRS проекта · совпадает"
                }
            } else {
                "CRS проекта, но далеко от локального начала · отдельно"
            }
        } else if layer.coordinates == SourceCoordinates::Wgs84 {
            "WGS84 · градусы, показывается отдельно"
        } else {
            "Отдельная система, не совмещено"
        };
        let detail = if let Some(dwg) = &layer.native_dwg {
            let skipped =
                dwg.report.unsupported.values().sum::<usize>() + dwg.report.decoder_skipped;
            let names = dwg
                .layers
                .iter()
                .filter(|l| l.paths > 0)
                .map(|l| short(&l.name, 12))
                .take(3)
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{} · {} · {}\nЕдиницы: {}{} · {} сл. / {} бл.\nСлои: {}\nПропущено: {} · замечаний: {}\n{}",
                short(&layer.name, 18),
                dwg.version,
                n,
                dwg.input_units.label(),
                if dwg.unit_override {
                    " (явно)"
                } else {
                    " (DWG)"
                },
                dwg.layers.len(),
                dwg.blocks.len(),
                names,
                skipped,
                dwg.report.decoder_diagnostics,
                mode
            )
        } else {
            format!(
                "{} · {} объектов\n{}\n{}",
                short(&layer.name, 24),
                n,
                source_workspace::coordinate_label(&layer.coordinates),
                mode
            )
        };
        if layer.native_dwg.is_some() {
            p.button(
                parent,
                14.,
                397.,
                (w - 34.) / 2.,
                34.,
                "Слои · участок",
                Action::SourceSetup(true),
                false,
            );
            p.button(
                parent,
                20. + (w - 34.) / 2.,
                397.,
                (w - 34.) / 2.,
                34.,
                "В альбом",
                Action::SourceAlbum,
                false,
            );
            p.text(parent, 14., 437., w - 28., 85., detail, 12., LIGHT);
        } else {
            p.text(parent, 14., 420., w - 28., 100., detail, 12., LIGHT);
        }
    }
}
fn draw_plan(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    size: Vec2,
    cache: &ReferenceCache,
) {
    let model = &e.doc.model;
    let space = e.doc.active;
    let v = s.view(space);
    p.grid(
        parent,
        size,
        v.pan,
        if v.zoom < 12. { v.zoom * 5. } else { v.zoom },
    );
    for (id, l) in
        source_workspace::layers(model).filter(|(_, l)| l.visible && l.overlays(model.crs()))
    {
        if let Some(v) = cache.get(id)
            && source_workspace::overlay_safe(l, model, v)
        {
            reference_strokes(
                p,
                parent,
                v,
                l,
                size,
                |q| s.local_position(model, space, q),
                false,
            );
        }
    }
    if let Some(site) = &cache.site {
        for surface in &site.draped_paths {
            let points = surface
                .vertices
                .iter()
                .step_by(2)
                .chain(surface.vertices.iter().skip(1).step_by(2).rev())
                .map(|q| s.local_position(model, space, q.at))
                .collect::<Vec<_>>();
            p.fill_polygon(parent, &points, size, Color::srgba(0.7, 0.65, 0.56, 0.75));
            p.outline(parent, &points, true, 1.3, Color::srgb(0.86, 0.8, 0.68));
        }
    }
    let flow_zones = model
        .design_graph()
        .generated
        .iter()
        .filter(|r| {
            r.active
                && matches!(
                    r.key.token,
                    project::design_graph::GeneratedToken::FlowZone { .. }
                )
        })
        .map(|r| r.object_id)
        .collect::<std::collections::BTreeSet<_>>();
    // A planted island remains legible at site overview. Catalog-linked
    // generated labels appear on selection, not as a pile of overlapping text.
    let mut flow_generated_labels = std::collections::BTreeSet::new();
    if !flow_zones.is_empty() {
        for r in &model.design_graph().generated {
            if r.active
                && flow_zones.contains(&r.key.surface)
                && matches!(
                    r.key.token,
                    project::design_graph::GeneratedToken::Cell { .. }
                )
            {
                flow_generated_labels.insert(r.object_id);
                flow_generated_labels.extend(r.concept_id);
            }
        }
    }
    let native_axes = model
        .concept_paths()
        .map(|(_, p)| p.axis)
        .collect::<std::collections::BTreeSet<_>>();
    for (id, shape) in model.shapes() {
        // Native semantic paths are drawn above the zones as width-aware
        // authored axes, not as duplicate anonymous CAD strokes.
        if native_axes.contains(&id) {
            continue;
        }
        if space == Space::Concept
            && model.records().iter().any(|(_, a)| {
                matches!(a,Artifact::Paving{paving}if paving.boundary==id)
                    || matches!(a,Artifact::GroundCover{cover}if cover.boundary==id)
            })
        {
            continue;
        }
        let target =
            shape_record(model, space, id).map_or(Selection::Geometry(id), Selection::Record);
        let chosen = s.is_selected(space, target);
        let color = if chosen { AMBER } else { TEAL };
        let project = |q| s.local_position(model, space, s.preview_world(q, target, space));
        let shape = s.valid_contour_preview(id).unwrap_or(shape);
        match shape {
            Shape::Point { at } => {
                let q = project(*at);
                p.circle(parent, q, 5., if chosen { AMBER } else { TEAL }, LIGHT, 1.);
            }
            Shape::Polygon { vertices } => {
                let points = vertices.iter().copied().map(project).collect::<Vec<_>>();
                let appearance = match target {
                    Selection::Record(r) => match model.record(r) {
                        Some(Artifact::Surface { surface }) => {
                            if space == Space::Detail {
                                Color::srgba(0.38, 0.52, 0.39, 0.12)
                            } else if e.native
                                && !s.zone_style
                                && let Some(zone) = &surface.functional
                            {
                                zone_ui::kind_color(zone.kind)
                            } else if flow_zones.contains(&r) {
                                rgb(surface.tint, 1.)
                            } else {
                                rgb(surface.tint, 0.55)
                            }
                        }
                        Some(Artifact::Paving { .. }) => Color::srgba(0.70, 0.73, 0.68, 0.72),
                        Some(Artifact::GroundCover { cover }) => {
                            if cover.visible {
                                Color::srgba(0.25, 0.55, 0.23, 0.35)
                            } else {
                                Color::srgba(0., 0., 0., 0.)
                            }
                        }
                        _ => Color::srgba(0.20, 0.44, 0.35, 0.30),
                    },
                    _ => Color::srgba(0.20, 0.44, 0.35, 0.30),
                };
                p.fill_polygon(parent, &points, size, appearance);
                if space == Space::Concept
                    && let Selection::Record(r) = target
                    && let Some(Artifact::Surface { surface }) = model.record(r)
                {
                    let pattern = Pattern::from_key(surface.texture_ref.as_deref());
                    for (a, b) in concept_pattern::strokes(
                        pattern,
                        &points,
                        size,
                        v.pan + s.preview_delta(target, space),
                        v.zoom,
                    ) {
                        p.line(parent, a, b, 1.3, Color::srgba(0.94, 0.96, 0.76, 0.48));
                    }
                }
                p.outline(parent, &points, true, if chosen { 3. } else { 1.8 }, color);
                if e.native
                    && space == Space::Concept
                    && !s.zone_style
                    && let Selection::Record(r) = target
                    && let Some(Artifact::Surface { surface }) = model.record(r)
                    && let Some(zone) = &surface.functional
                    && let Some(area) = shape.area()
                    && (chosen || area * f64::from(v.zoom).powi(2) > 14000.)
                    && let Ok(triangles) = geometry::triangulate(vertices)
                    && let Some(tri) = triangles.as_chunks::<3>().0.iter().max_by(|a, b| {
                        let area = |t: &[usize; 3]| {
                            geometry::polygon_area(&[
                                vertices[t[0]],
                                vertices[t[1]],
                                vertices[t[2]],
                            ])
                            .abs()
                        };
                        area(a).total_cmp(&area(b))
                    })
                {
                    // A largest valid triangle centroid lies inside concave contours.
                    let a = points[tri[0]];
                    let b = points[tri[1]];
                    let c = points[tri[2]];
                    let center = (a + b + c) / 3.;
                    let name = short(&zone.name, 22);
                    let width = (name.chars().count() as f32 * 7.0 + 20.).clamp(80., 180.);
                    let tag = p.panel(
                        parent,
                        bounds(center.x - width * 0.5, center.y - 13., width, 26.),
                        Color::srgba(0.06, 0.06, 0.06, 0.78),
                        true,
                    );
                    p.text(tag, 7., 4., width - 14., 22., name, 12., LIGHT);
                }
            }
            _ => {
                if let Ok(points) = shape.contour(0.05) {
                    let pts = points.into_iter().map(project).collect::<Vec<_>>();
                    p.outline(parent, &pts, false, if chosen { 3. } else { 2. }, color);
                }
            }
        }
    }
    for (id, path) in model.concept_paths() {
        let Some(Shape::Polyline { vertices }) = s
            .valid_contour_preview(path.axis)
            .or_else(|| model.get(path.axis).map(|e| &e.shape))
        else {
            continue;
        };
        let chosen = s.is_selected(space, Selection::Record(id));
        let closing_index = (vertices.len() >= 4 && vertices.first() == vertices.last())
            .then_some(vertices.len() - 1);
        let axis = vertices
            .iter()
            .enumerate()
            .map(|(index, pt)| s.preview_path_vertex(*pt, id, index, closing_index, space))
            .collect::<Vec<_>>();
        let points = axis
            .iter()
            .map(|pt| s.local_position(model, space, *pt))
            .collect::<Vec<_>>();
        // Width is measured in actual project metres. Use a band per edge and
        // round visible joins (plan glyph only, exact ribbon mesh is 3D).
        // Avoid scanline-fill allocation for thousands of network axes.
        let width = (path.width_m as f32 * v.zoom).max(1.);
        let edge = if chosen {
            AMBER
        } else {
            Color::srgb(0.86, 0.8, 0.68)
        };
        let fill = Color::srgb(0.71, 0.67, 0.57);
        for segment in points.windows(2) {
            if let Some((a, b)) = clip_stroke(segment[0], segment[1], size) {
                p.line(parent, a, b, width + if chosen { 3. } else { 1.5 }, edge);
                p.line(parent, a, b, width, fill);
            }
        }
        for pt in points.iter().skip(1).take(points.len().saturating_sub(2)) {
            if Rect::from_corners(Vec2::ZERO, size).contains(*pt) {
                p.circle(parent, *pt, width * 0.5, fill, fill, 0.);
            }
        }
        for segment in points.windows(2) {
            if let Some((a, b)) = clip_stroke(segment[0], segment[1], size) {
                p.line(
                    parent,
                    a,
                    b,
                    if chosen { 2. } else { 1. },
                    if chosen {
                        AMBER
                    } else {
                        Color::srgba(0.9, 0.9, 0.9, 0.65)
                    },
                );
            }
        }
    }
    for (id, record) in model.records() {
        let (footprint, position, name) = match record {
            Artifact::ConceptAsset { asset } if space == Space::Concept => (
                asset.footprint(),
                asset.position,
                model
                    .asset_catalog(asset.catalog_id)
                    .map_or("МАФ", |e| e.profile.name.as_str()),
            ),
            Artifact::DetailedAsset { asset } if space == Space::Detail => (
                asset.footprint(),
                asset.position,
                asset.snapshot.name.as_str(),
            ),
            _ => continue,
        };
        let target = Selection::Record(*id);
        let pts = footprint
            .iter()
            .map(|&q| s.local_position(model, space, s.preview_world(q, target, space)))
            .collect::<Vec<_>>();
        if pts.len() == 4 {
            p.fill_polygon(parent, &pts, size, Color::srgba(0.60, 0.62, 0.67, 0.48));
            p.outline(
                parent,
                &pts,
                true,
                if s.is_selected(space, target) {
                    2.5
                } else {
                    1.5
                },
                if s.is_selected(space, target) {
                    AMBER
                } else {
                    LIGHT
                },
            );
            let c = s.local_position(model, space, s.preview_world(position, target, space));
            p.circle(parent, c, 2., LIGHT, LIGHT, 0.);
            if pts[0].distance(pts[1]).max(pts[0].distance(pts[3])) > 50.
                || s.is_selected(space, target)
            {
                p.text(
                    parent,
                    c.x + 5.,
                    c.y + 5.,
                    120.,
                    24.,
                    short(name, 16),
                    12.,
                    LIGHT,
                );
            }
        }
    }
    let dense_plan = model
        .records()
        .iter()
        .filter(|(_, a)| matches!(a, Artifact::Symbol { .. }))
        .count()
        > 60;
    for (id, a) in model.records() {
        if let Artifact::Symbol { symbol } = a {
            let target = Selection::Record(*id);
            let q = s.local_position(
                model,
                space,
                s.preview_world(symbol.position, target, space),
            );
            let radius = (symbol.diameter_m as f32 * v.zoom / 2.).max(7.);
            let selected = s.is_selected(space, target);
            let fill = if space == Space::Detail {
                Color::srgba(0.35, 0.59, 0.35, 0.08)
            } else {
                match symbol.kind {
                    ConceptKind::Tree => Color::srgba(0.30, 0.67, 0.33, 0.70),
                    ConceptKind::Shrub => Color::srgba(0.52, 0.70, 0.28, 0.72),
                    ConceptKind::PlantingMass => Color::srgba(0.38, 0.58, 0.42, 0.50),
                }
            };
            p.circle(
                parent,
                q,
                radius,
                fill,
                if selected { AMBER } else { LIME },
                if selected { 3. } else { 1.5 },
            );
            if space == Space::Concept {
                // Sketch canopy glyphs are visual intentions, not detailed model geometry.
                // A fixed radial layout keeps them stable under pan/zoom and cheap to repaint.
                let (lobes, offset, lobe) = match symbol.kind {
                    ConceptKind::Tree => (7,0.43,0.40),
                    ConceptKind::Shrub => (5,0.34,0.43),
                    ConceptKind::PlantingMass => (10,0.52,0.26),
                };
                if radius>13. {
                    for i in 0..lobes {
                        let angle=(i as f32/lobes as f32)*std::f32::consts::TAU + *id as f32*0.17;
                        let center=q+Vec2::from_angle(angle)*radius*offset;
                        let green=if i%3==0 {Color::srgba(0.75,0.83,0.37,0.30)} else {Color::srgba(0.13,0.38,0.22,0.33)};
                        p.circle(parent,center,radius*lobe,green,Color::srgba(0.75,0.91,0.62,0.25),1.);
                    }
                }
                if symbol.kind!=ConceptKind::PlantingMass {p.circle(parent, q, (radius * 0.11).max(2.), PANEL, TEAL, 1.);}
                if selected || (!dense_plan&&!flow_generated_labels.contains(id)) {
                p.text(
                    parent,
                    q.x - 65.,
                    q.y + radius + 2.,
                    130.,
                    24.,
                    ru_symbol(&symbol.label).to_owned(),
                    13.,
                    if selected { AMBER } else { LIGHT },
                );
                }
            } else if (selected || (!dense_plan&&!flow_generated_labels.contains(id))) && !model.records().iter().any(|(_,a)|matches!(a,Artifact::Plant{plant}if plant.source_concept==*id&&plant.position.distance(symbol.position)<0.1)) {
                p.text(
                    parent,
                    q.x - 75.,
                    q.y + radius + 1.,
                    144.,
                    22.,
                    format!("Идея: {}", ru_symbol(&symbol.label)),
                    12.,
                    MUTE,
                );
            }
        }
    }
    if space == Space::Concept && s.tool == Tool::Brush {
        let radius = (if s.brush_kind == ConceptKind::Tree {
            2.5
        } else {
            1.0
        }) * v.zoom;
        for at in &s.brush_preview {
            p.circle(
                parent,
                s.local_position(model, space, *at),
                radius.max(4.),
                Color::srgba(0.45, 0.75, 0.25, 0.2),
                LIGHT,
                1.5,
            );
        }
    }
    if space == Space::Concept
        && let Some(proposal) = &s.proposal
        && proposal.revision == model.revision()
    {
        let radius = (proposal.settings.plant.dimensions()[3] as f32 * v.zoom / 2.).max(4.);
        for candidate in &proposal.plants {
            let q = s.local_position(model, space, candidate.at);
            p.circle(
                parent,
                q,
                radius,
                Color::srgba(0.6, 0.86, 0.31, 0.17),
                Color::srgba(0.9, 1., 0.6, 0.92),
                1.2,
            );
            p.circle(parent, q, 2., LIGHT, LIGHT, 0.);
        }
        let badge = p.panel(
            parent,
            bounds(10., 10., (size.x - 20.).min(430.), 31.),
            PANEL,
            true,
        );
        p.text(
            badge,
            8.,
            6.,
            (size.x - 36.).min(410.),
            24.,
            format!(
                "ПРЕДПРОСМОТР · {} растений · не в ведомости",
                proposal.plants.len()
            ),
            13.,
            LIGHT,
        );
    }
    if space == Space::Detail {
        for (id, a) in model.records() {
            if let Artifact::Plant { plant } = a {
                let target = Selection::Record(*id);
                let q =
                    s.local_position(model, space, s.preview_world(plant.position, target, space));
                let mature = (plant.mature_crown_m as f32 * v.zoom / 2.).max(5.);
                let planting = (plant.planting_crown_m as f32 * v.zoom / 2.).max(3.);
                let selected = s.is_selected(space, target);
                p.circle(
                    parent,
                    q,
                    mature,
                    Color::srgba(0.30, 0.66, 0.35, 0.20),
                    if selected { AMBER } else { LIME },
                    if selected { 3. } else { 1.5 },
                );
                p.circle(
                    parent,
                    q,
                    planting,
                    Color::srgb(0.23, 0.66, 0.34),
                    TEAL,
                    1.5,
                );
                p.circle(parent, q, 3., LIGHT, TEAL, 1.);
                if selected || (!dense_plan && !flow_generated_labels.contains(id)) {
                    p.text(
                        parent,
                        q.x - 75.,
                        q.y + mature + 3.,
                        160.,
                        38.,
                        short(ru_species(&plant.species), 35),
                        13.,
                        if selected { AMBER } else { LIGHT },
                    );
                }
            }
        }
    }
    if !s.draft.is_empty() {
        let mut points = s
            .draft
            .iter()
            .map(|p| s.local_position(model, space, *p))
            .collect::<Vec<_>>();
        if matches!(s.tool, Tool::Area | Tool::Mask | Tool::Path)
            && let Some(cursor) = s.cursor
        {
            let snapped = if s.snap_on && matches!(s.tool, Tool::Mask | Tool::Path) {
                spatial::snap(
                    model.shapes(),
                    s.world(model, space, cursor),
                    (if s.tool == Tool::Path { 8. } else { 6. }) / f64::from(v.zoom),
                )
                .map(|snap| s.local_position(model, space, snap.at))
            } else {
                None
            };
            let cursor = snapped.unwrap_or(cursor);
            if snapped.is_some() {
                p.circle(parent, cursor, 8., Color::srgba(0., 0., 0., 0.), LIGHT, 2.);
                p.line(
                    parent,
                    cursor + Vec2::new(-11., 0.),
                    cursor + Vec2::new(11., 0.),
                    1.,
                    LIGHT,
                );
                p.line(
                    parent,
                    cursor + Vec2::new(0., -11.),
                    cursor + Vec2::new(0., 11.),
                    1.,
                    LIGHT,
                );
            }
            points.push(cursor);
        }
        p.outline(
            parent,
            &points,
            matches!(s.tool, Tool::Area | Tool::Mask) && points.len() > 2,
            2.5,
            AMBER,
        );
        for q in points {
            p.circle(parent, q, 3., AMBER, LIGHT, 1.);
        }
    }
    if s.library.armed.is_some()
        && let Some(cursor) = s.cursor
    {
        p.circle(parent, cursor, 11., Color::NONE, LIGHT, 1.5);
        p.line(
            parent,
            cursor - Vec2::X * 16.,
            cursor + Vec2::X * 16.,
            1.,
            LIGHT,
        );
        p.line(
            parent,
            cursor - Vec2::Y * 16.,
            cursor + Vec2::Y * 16.,
            1.,
            LIGHT,
        );
    }
    let invalid = Color::srgb(0.96, 0.27, 0.28);
    if let Some(d) = &s.contour_drag {
        if d.error.is_some() {
            let points = d
                .points
                .iter()
                .map(|pt| s.local_position(model, space, *pt))
                .collect::<Vec<_>>();
            p.outline(parent, &points, d.contour.closed, 2.8, invalid);
        }
        if let Some(world) = d.snap {
            let at = s.local_position(model, space, world);
            p.circle(parent, at, 9., Color::srgba(0., 0., 0., 0.), LIGHT, 1.6);
            p.line(parent, at - Vec2::X * 12., at + Vec2::X * 12., 1., LIGHT);
            p.line(parent, at - Vec2::Y * 12., at + Vec2::Y * 12., 1., LIGHT);
        }
    }
    if let Some((target, _)) = s.plan_contour(model, space) {
        for (grip, at) in s.plan_grips(model, space) {
            if !Rect::from_corners(Vec2::ZERO, size).contains(at) {
                continue;
            }
            let chosen = s.contour_grip == Some((target, grip));
            let color = if s.contour_drag.as_ref().is_some_and(|d| d.error.is_some()) {
                invalid
            } else {
                LIGHT
            };
            let fill = if chosen { color } else { PANEL };
            match grip.kind {
                GripKind::Vertex => {
                    p.circle(parent, at, if chosen { 7. } else { 5. }, fill, color, 1.8);
                }
                GripKind::Edge => {
                    let ink = if chosen { PANEL } else { color };
                    p.circle(parent, at, 6.2, fill, color, 1.4);
                    p.line(parent, at - Vec2::X * 3.5, at + Vec2::X * 3.5, 1.6, ink);
                    p.line(parent, at - Vec2::Y * 3.5, at + Vec2::Y * 3.5, 1.6, ink);
                }
            }
        }
    }
    let scale = if v.zoom >= 12. { 5. } else { 10. };
    let x = 18.;
    let y = size.y - 24.;
    p.line(
        parent,
        Vec2::new(x, y),
        Vec2::new(x + v.zoom * scale, y),
        2.5,
        LIGHT,
    );
    p.text(
        parent,
        x,
        y - 20.,
        80.,
        20.,
        format!("{scale:.0} м"),
        12.,
        LIGHT,
    );
}
fn label(p: &mut Painter, parent: Entity, w: f32, y: f32, text: impl Into<String>) {
    p.text(parent, 14., y, w - 28., 20., text, 13., MUTE);
}
fn full(p: &mut Painter, parent: Entity, w: f32, y: f32, name: &str, a: Action) {
    p.button(parent, 14., y, w - 28., 34., name, a, false);
}
fn vision_inspector(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    w: f32,
    h: f32,
    cache: &ThumbnailCache,
) {
    let m = &e.doc.model;
    let heading = match s.editing.as_ref().map(|edit| edit.kind) {
        Some(
            TextKind::LibrarySearch | TextKind::AssetField(..) | TextKind::AssetInstanceSize(..),
        ) => "Библиотека",
        Some(TextKind::GuidedParam(..)) => "Генерация",
        Some(TextKind::Composition(..)) => "Композиция",
        Some(_) if e.doc.active != Space::Vision => "Свойства объекта",
        _ => "Карточка идеи",
    };
    p.text(parent, 14., 12., w - 28., 28., heading, 20., LIGHT);
    if let Some(edit) = &s.editing {
        let title = match edit.kind {
            TextKind::NewNote => "Новая идея",
            TextKind::NewSheet(_) => "Новый лист альбома",
            TextKind::Edit(_) => "Редактировать карточку",
            TextKind::PavingNumber(..) => "Размер покрытия",
            TextKind::SourceImport | TextKind::SourceExport(_) => "Путь к файлу",
            TextKind::SourceAlignment(..) => "Совмещение DWG",
            TextKind::ScheduleExport => "Путь ведомости",
            TextKind::PathWidthNumber => "Ширина дорожки",
            TextKind::ContourCoordinate(..) => "Координаты контура",
            TextKind::Geometry(..) => "Geometry 2.0",
            TextKind::PathLabel(..) => "Название дорожки",
            TextKind::PlantText(..) => "Свойства растения",
            TextKind::CatalogField(..) => "Свойства карточки",
            TextKind::GraphParam(..) => "Параметр узла",
            TextKind::GuidedParam(..) => "Параметр генерации",
            TextKind::Composition(field) => field.label(),
            TextKind::VisionMediaPath(_) => "Путь к фото PNG/JPEG",
            TextKind::ZoneName(_) => "Название функциональной зоны",
            TextKind::ZoneDescription(_) => "Описание назначения",
            TextKind::LibrarySearch => "Поиск в библиотеке",
            TextKind::AssetStudio(field) => field.label(),
            TextKind::DetailAuthor(field) => field.label(),
            TextKind::AssetField(_, field) => field.label(),
            TextKind::AssetInstanceSize(_, _) => "Размер экземпляра (м, см, мм)",
        };
        label(p, parent, w, 43., title);
        let box_h = (h - 210.).clamp(130., 310.);
        let field = p.panel(parent, bounds(14., 70., w - 28., box_h), BG, true);
        p.text(
            field,
            10.,
            10.,
            w - 48.,
            box_h - 20.,
            if edit.select_all {
                format!("[выделено] {}", edit.buffer)
            } else {
                format!("{}_", edit.buffer)
            },
            16.,
            LIGHT,
        );
        p.button(
            parent,
            14.,
            80. + box_h,
            (w - 34.) / 2.,
            34.,
            "Применить",
            Action::ApplyText,
            true,
        );
        p.button(
            parent,
            20. + (w - 34.) / 2.,
            80. + box_h,
            (w - 34.) / 2.,
            34.,
            "Отмена",
            Action::CancelText,
            false,
        );
        label(
            p,
            parent,
            w,
            123. + box_h,
            "Enter: применить · Shift+Enter: строка",
        );
        return;
    }
    if let Some(id) = s.choice_record(Space::Vision) {
        match m.record(id) {
            Some(Artifact::Note { text }) => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    62.,
                    visual::note_title(m, id),
                    22.,
                    LIGHT,
                );
                p.text(
                    parent,
                    14.,
                    118.,
                    w - 28.,
                    107.,
                    short(text, 500),
                    15.,
                    MUTE,
                );
                full(p, parent, w, 232., "Изменить заметку", Action::EditText);
                full(
                    p,
                    parent,
                    w,
                    272.,
                    "Добавить лист альбома",
                    Action::NewSheet,
                );
                if let Some((&source, _)) = m
                    .vision()
                    .source_notes
                    .iter()
                    .find(|(_, note)| **note == id)
                {
                    full(
                        p,
                        parent,
                        w,
                        312.,
                        "Открыть исходный DWG / слой",
                        Action::SourceFromNote(source),
                    );
                }
                let start = if m.vision().source_notes.values().any(|n| *n == id) {
                    352.
                } else {
                    318.
                };
                label(p, parent, w, start, "Связанные идеи");
                let mut y = start + 24.;
                for l in m
                    .vision()
                    .links
                    .iter()
                    .filter(|l| l.from == id || l.to == id)
                    .take(4)
                {
                    let other = if l.from == id { l.to } else { l.from };
                    p.button(
                        parent,
                        14.,
                        y,
                        w - 78.,
                        27.,
                        &short(&visual::note_title(m, other), 24),
                        Action::GoRecord(other),
                        false,
                    );
                    p.button(
                        parent,
                        w - 58.,
                        y,
                        44.,
                        27.,
                        "x",
                        Action::LinkRemove(*l),
                        false,
                    );
                    y += 32.;
                }
                if e.native {
                    vision_ui::note_extras(p, parent, e, s, w, y + 8., id, cache);
                }
            }
            Some(Artifact::Sheet { note, title }) => {
                p.text(parent, 14., 48., w - 28., 65., title, 22., LIGHT);
                label(
                    p,
                    parent,
                    w,
                    125.,
                    format!("Из идеи: {}", visual::note_title(m, *note)),
                );
                full(
                    p,
                    parent,
                    w,
                    155.,
                    "Открыть исходную идею",
                    Action::GoNote(*note),
                );
                full(p, parent, w, 195., "Изменить название", Action::EditText);
            }
            _ => {}
        }
    } else {
        p.text(
            parent,
            14.,
            55.,
            w - 28.,
            95.,
            "Создайте заметку. Соедините правый порт с другой идеей. Перемещайте карточки мышью.",
            16.,
            MUTE,
        );
        full(p, parent, w, 165., "Добавить идею", Action::NewNote);
    }
    if e.native {
        return;
    }
    let y = (h - 124.).max(435.);
    if y < h - 30. {
        label(p, parent, w, y, "Листы альбома");
        let mut at = y + 23.;
        for (id, a) in m
            .records()
            .iter()
            .filter(|(_, r)| matches!(r, Artifact::Sheet { .. }))
            .take(2)
        {
            if at + 25. > h {
                break;
            }
            if let Artifact::Sheet { title, .. } = a {
                p.button(
                    parent,
                    14.,
                    at,
                    w - 28.,
                    26.,
                    &short(title, 30),
                    Action::GoRecord(*id),
                    false,
                );
                at += 30.;
            }
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn adjust_row(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    name: &str,
    val: String,
    f: PlantField,
    step: f64,
) {
    p.text(
        parent,
        14.,
        y + 4.,
        w - 115.,
        23.,
        format!("{name}  {val}"),
        14.,
        LIGHT,
    );
    p.button(
        parent,
        w - 98.,
        y,
        38.,
        30.,
        "-",
        Action::AdjustPlant(f, -step),
        false,
    );
    p.button(
        parent,
        w - 54.,
        y,
        38.,
        30.,
        "+",
        Action::AdjustPlant(f, step),
        false,
    );
}
/// Numeric stepping is optional; the value itself is editable with mm/cm/m input.
#[allow(clippy::too_many_arguments)]
fn paving_number(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    name: &str,
    field: PavingField,
    val: f64,
    step: f64,
) {
    p.button(
        parent,
        14.,
        y,
        w - 116.,
        30.,
        &format!("{name}  {val:.1} мм"),
        Action::EditPavingNumber(field),
        false,
    );
    p.button(
        parent,
        w - 98.,
        y,
        38.,
        30.,
        "-",
        Action::Paving(PavingEdit::Step(field, -step)),
        false,
    );
    p.button(
        parent,
        w - 54.,
        y,
        38.,
        30.,
        "+",
        Action::Paving(PavingEdit::Step(field, step)),
        false,
    );
}
fn paving_inspector(
    p: &mut Painter,
    parent: Entity,
    s: &State,
    w: f32,
    paving: &project::DetailedPaving,
    model: &Project,
    id: EntityId,
) {
    if model.catalog_binding(id).is_some() {
        p.button(
            parent,
            14.,
            48.,
            w - 28.,
            40.,
            &catalog_ui::binding_label(model, id),
            Action::Catalog(super::catalog_editor::Edit::ShowSnapshot(id)),
            false,
        );
    } else {
        p.text(
            parent,
            14.,
            48.,
            w - 28.,
            43.,
            ru_material(&paving.material).to_owned(),
            22.,
            LIGHT,
        );
    }
    for (i, (name, page)) in [
        ("Покрытие", PavingPage::Surface),
        ("Конструкция", PavingPage::Assembly),
        ("Объёмы", PavingPage::Quantities),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            parent,
            14. + i as f32 * ((w - 28.) / 3.),
            92.,
            (w - 40.) / 3.,
            30.,
            name,
            Action::PavingPage(page),
            s.paving_page == page,
        );
    }
    match s.paving_page {
        PavingPage::Surface => {
            label(p, parent, w, 128., "Тип покрытия");
            for (i, k) in paving_edit::kinds().into_iter().enumerate() {
                p.button(
                    parent,
                    14. + i as f32 * ((w - 28.) / 4.),
                    148.,
                    (w - 44.) / 4.,
                    30.,
                    paving_edit::kind_label(k),
                    Action::Paving(PavingEdit::Kind(k)),
                    paving.kind == k,
                );
            }
            full(
                p,
                parent,
                w,
                184.,
                &format!("Материал: {}  ›", ru_material(&paving.material)),
                Action::Paving(PavingEdit::MaterialNext),
            );
            for (i, f) in paving_edit::formats(paving.kind).into_iter().enumerate() {
                p.button(
                    parent,
                    14. + i as f32 * ((w - 28.) / 3.),
                    224.,
                    (w - 40.) / 3.,
                    30.,
                    &format!("{}×{}", f[0], f[1]),
                    Action::Paving(PavingEdit::Format(f)),
                    paving.format_mm == f,
                );
            }
            paving_number(
                p,
                parent,
                w,
                260.,
                "Формат X",
                PavingField::Width,
                paving.format_mm[0],
                10.,
            );
            paving_number(
                p,
                parent,
                w,
                294.,
                "Формат Y",
                PavingField::Length,
                paving.format_mm[1],
                10.,
            );
            full(
                p,
                parent,
                w,
                330.,
                &format!("Раскладка: {}  ›", ru_pattern(&paving.pattern)),
                Action::Paving(PavingEdit::PatternNext),
            );
            paving_number(
                p,
                parent,
                w,
                370.,
                "Верх",
                PavingField::Thickness,
                paving.thickness_mm,
                5.,
            );
            label(p, parent, w, 406., "Нажмите размер для точного ввода, мм");
            full(p, parent, w, 430., "Исходный контур", Action::GoSource);
        }
        PavingPage::Assembly => {
            let total =
                paving.thickness_mm + paving.layers.iter().map(|l| l.thickness_mm).sum::<f64>();
            label(
                p,
                parent,
                w,
                129.,
                format!("Всего {total:.1} мм | верх {:.1} мм", paving.thickness_mm),
            );
            let start = s
                .paving_layer_start
                .min(paving.layers.len().saturating_sub(3));
            for (i, l) in paving.layers.iter().enumerate().skip(start).take(3) {
                let y = 155. + (i - start) as f32 * 68.;
                p.button(
                    parent,
                    14.,
                    y,
                    w - 78.,
                    27.,
                    &format!("{}. {}  ›", i + 1, ru_material(&l.material)),
                    Action::Paving(PavingEdit::LayerMaterial(i)),
                    false,
                );
                p.button(
                    parent,
                    w - 56.,
                    y,
                    40.,
                    27.,
                    "×",
                    Action::Paving(PavingEdit::LayerRemove(i)),
                    false,
                );
                paving_number(
                    p,
                    parent,
                    w,
                    y + 30.,
                    "Слой",
                    PavingField::Layer(i),
                    l.thickness_mm,
                    10.,
                );
            }
            p.button(
                parent,
                14.,
                368.,
                50.,
                30.,
                "‹",
                Action::PavingLayerScroll(-3),
                false,
            );
            p.button(
                parent,
                68.,
                368.,
                w - 136.,
                30.,
                "Добавить слой",
                Action::Paving(PavingEdit::LayerAdd),
                false,
            );
            p.button(
                parent,
                w - 64.,
                368.,
                50.,
                30.,
                "›",
                Action::PavingLayerScroll(3),
                false,
            );
            label(p, parent, w, 406., "Эскиз конструкции · без расчёта");
            full(p, parent, w, 430., "Исходный контур", Action::GoSource);
        }
        PavingPage::Quantities => {
            if let Some(q) = model.paving_quantities(id) {
                p.text(
                    parent,
                    14.,
                    130.,
                    w - 28.,
                    54.,
                    format!(
                        "Площадь: {:.2} м²\nОбъём: {:.3} м³",
                        q.area_m2, q.total_volume_m3
                    ),
                    19.,
                    LIGHT,
                );
                label(
                    p,
                    parent,
                    w,
                    192.,
                    format!(
                        "Толщина {:.1} мм · шов паспорта {}",
                        q.total_thickness_mm,
                        q.joint_mm
                            .map_or("не задан".into(), |v| format!("{v:.1} мм"))
                    ),
                );
                let start = s.paving_layer_start.min(q.layers.len().saturating_sub(3));
                for (i, l) in q.layers.iter().enumerate().skip(start).take(3) {
                    let y = 224. + (i - start) as f32 * 48.;
                    label(
                        p,
                        parent,
                        w,
                        y,
                        format!("{}. {}", i + 1, ru_material(&l.material)),
                    );
                    label(
                        p,
                        parent,
                        w,
                        y + 21.,
                        format!("{:.1} мм · {:.3} м³", l.thickness_mm, l.volume_m3),
                    );
                }
                p.button(
                    parent,
                    14.,
                    370.,
                    (w - 34.) / 2.,
                    28.,
                    "‹",
                    Action::PavingLayerScroll(-3),
                    false,
                );
                p.button(
                    parent,
                    20. + (w - 34.) / 2.,
                    370.,
                    (w - 34.) / 2.,
                    28.,
                    "›",
                    Action::PavingLayerScroll(3),
                    false,
                );
                p.text(parent,14.,410.,w-28.,65.,"По площади проекции. Без вычета швов, отходов, уплотнения и инженерного расчёта.",12.,MUTE);
            }
        }
    }
}
fn p2_inspector(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32) -> bool {
    use visual::geometry_author::{self as ga, Action as G, Field, Handle};
    if !ga::enabled(s, e)
        || e.doc.active == Space::Vision
        || s.library.open
        || s.catalog.open
        || s.design.open
        || s.guided.open
    {
        return false;
    }
    let edit = |p: &mut Painter, y, label, a| full(p, parent, w, y, label, Action::Geometry(a));
    if let Some(t) = &s.editing
        && let TextKind::Geometry(field) = t.kind
    {
        p.text(
            parent,
            14.,
            12.,
            w - 28.,
            30.,
            "Геометрия · точный ввод",
            20.,
            LIGHT,
        );
        label(
            p,
            parent,
            w,
            52.,
            match field {
                Field::Width(..) => "Ширина (м, см, мм)",
                Field::Coordinates(..) => "X;Y, м · @dx;dy",
                Field::Material(..) => "Концептуальный материал",
            },
        );
        let field = p.panel(parent, bounds(14., 82., w - 28., 105.), BG, true);
        p.text(
            field,
            8.,
            8.,
            w - 44.,
            90.,
            format!("{}|", t.buffer),
            16.,
            LIGHT,
        );
        full(p, parent, w, 200., "Применить", Action::ApplyText);
        full(p, parent, w, 242., "Отмена", Action::CancelText);
        return true;
    }
    if s.editing.is_some() {
        return false;
    }
    if matches!(s.tool, Tool::Path | Tool::Area | Tool::Mask) {
        p.text(
            parent,
            14.,
            12.,
            w - 28.,
            30.,
            if s.author.hole.is_some() {
                "Отверстие"
            } else if s.tool == Tool::Path {
                "Дорожка"
            } else {
                "Область"
            },
            20.,
            LIGHT,
        );
        if s.tool == Tool::Path {
            label(
                p,
                parent,
                w,
                54.,
                format!("Сегмент: {}", ga::mode_label(s.author.mode)),
            );
            label(p, parent, w, 82., format!("Ширина: {:.2} м", s.path_width));
            full(p, parent, w, 112., "Точная ширина…", Action::EditPathWidth);
            p.text(
                parent,
                14.,
                160.,
                w - 28.,
                100.,
                match s.author.mode {
                    ga::Mode::Line => {
                        "Клик: конец прямой. Можно переключить тип следующего сегмента."
                    }
                    ga::Mode::Arc => "После начала: точка на дуге, затем конец.",
                    ga::Mode::Cubic => "После начала: первая ручка, вторая ручка, затем конец.",
                },
                14.,
                MUTE,
            );
        } else {
            p.text(parent,14.,54.,w-28.,95.,if s.author.hole.is_some(){"Задайте кольцо целиком внутри области. Касание границы и других отверстий запрещено."}else{"Кликайте вершины границы по участку. Замыкание прямым ребром выполняется при подтверждении."},14.,MUTE);
        }
        let y = if s.tool == Tool::Path { 270. } else { 160. };
        p.text(parent,14.,y,w-28.,120.,s.author.error.as_deref().unwrap_or("Enter — готово · Backspace — последняя точка/сегмент · Esc — отмена. Камера свободна."),14.,if s.author.error.is_some(){Color::srgb(0.96,0.27,0.28)}else{MUTE});
        return true;
    }
    let Some(v) = e.doc.model.geometry_v2_view() else {
        return false;
    };
    let Some(id) = ga::selected(v, s, e.doc.active) else {
        return false;
    };
    if s.tool != Tool::Pick {
        return false;
    }
    p.text(
        parent,
        14.,
        12.,
        w - 28.,
        30.,
        if v.path(id).is_some() {
            "Дорожка · Geometry 2.0"
        } else {
            "Область · Geometry 2.0"
        },
        19.,
        LIGHT,
    );
    if let Some((_, h)) = s.author.selected.filter(|(i, _)| *i == id) {
        label(p, parent, w, 52., ga::handle_name(h));
        if let Some(at) = ga::handle_at(v, id, h) {
            label(p, parent, w, 80., format!("X {:.3} м", at.x));
            label(p, parent, w, 104., format!("Y {:.3} м", at.y));
        }
        let mut y = 138.;
        if matches!(h, Handle::Width(_)) {
            edit(p, y, "Ширина…", G::Width);
            y += 42.;
        } else if !matches!(h, Handle::Mid(_) | Handle::RingMid(..)) {
            edit(p, y, "Координаты…", G::Coordinates);
            y += 42.;
        }
        if matches!(
            h,
            Handle::Mid(_) | Handle::ArcBulge(_) | Handle::RingMid(..)
        ) {
            edit(p, y, "Вставить вершину", G::Insert);
            y += 42.;
        }
        if ga::can_delete(v, id, h) {
            edit(p, y, "Удалить вершину", G::Delete);
            y += 42.;
        }
        edit(p, y, "← Свойства объекта", G::Back);
        let err = s
            .author
            .drag
            .as_ref()
            .and_then(|d| d.ghost.error.as_deref());
        p.text(
            parent,
            14.,
            y + 52.,
            w - 28.,
            100.,
            err.unwrap_or(
                "Ручка относится к авторской геометрии, а не к вершинам визуальной сетки.",
            ),
            13.,
            if err.is_some() {
                Color::srgb(0.96, 0.27, 0.28)
            } else {
                MUTE
            },
        );
        return true;
    }
    let mut y = 54.;
    let material = if let Some(path) = v.path(id) {
        let flat =
            geometry::v2::flatten(&path.curve, &geometry::v2::GeometryPolicy::default()).ok();
        let area: f64 = v
            .network
            .faces
            .iter()
            .filter(|f| f.owner_object_id == id)
            .map(|f| f.area_m2)
            .sum();
        label(
            p,
            parent,
            w,
            y,
            format!(
                "Длина оси: {:.2} м",
                flat.as_ref().map_or(0., |f| f.sampled_length_m)
            ),
        );
        y += 26.;
        label(p, parent, w, y, format!("Площадь доли: {:.2} м²", area));
        y += 28.;
        label(
            p,
            parent,
            w,
            y,
            format!("Ширина: {} сеч.", path.width.knots.len()),
        );
        y += 26.;
        edit(p, y, "Ширина начала…", G::Width);
        y += 42.;
        if !path.width.knots.iter().any(|k| k.station == 0.5) {
            edit(p, y, "Среднее сечение +", G::AddWidth);
            y += 42.;
        }
        label(p, parent, w, y, format!("Приоритет: {}", path.priority));
        y += 28.;
        p.button(
            parent,
            14.,
            y,
            (w - 32.) / 2.,
            32.,
            "−",
            Action::Geometry(G::Priority(-1)),
            false,
        );
        p.button(
            parent,
            w / 2. + 2.,
            y,
            (w - 32.) / 2.,
            32.,
            "+",
            Action::Geometry(G::Priority(1)),
            false,
        );
        y += 42.;
        &path.material
    } else {
        let r = v.region(id).unwrap();
        label(p, parent, w, y, format!("Площадь: {:.2} м²", r.area_m2));
        y += 26.;
        label(
            p,
            parent,
            w,
            y,
            format!("Отверстий: {}", r.region.holes.len()),
        );
        y += 28.;
        edit(p, y, "Добавить отверстие", G::Hole);
        y += 42.;
        edit(
            p,
            y,
            if v.site_region == Some(id) {
                "Снять границу участка"
            } else {
                "Назначить границей"
            },
            G::Site,
        );
        y += 42.;
        edit(
            p,
            y,
            if v.exclusions.contains(&id) {
                "Снять исключение"
            } else {
                "Исключить из дорожек"
            },
            G::Exclusion,
        );
        y += 42.;
        &r.material
    };
    let material_name = match material {
        project::geometry_v2::MaterialRef::LegacyUnknown => "Не задан".into(),
        project::geometry_v2::MaterialRef::Conceptual { name } => name.clone(),
        project::geometry_v2::MaterialRef::Catalog { id } => format!("Каталог №{id}"),
    };
    p.text(
        parent,
        14.,
        y,
        w - 28.,
        34.,
        format!("Материал: {material_name}"),
        14.,
        LIGHT,
    );
    y += 38.;
    edit(p, y, "Материал…", G::Material);
    y += 42.;
    if s.author.pick_revision == Some(e.doc.model.revision())
        && s.author.pick_candidates.len() > 1
        && s.author.pick_candidates.contains(&id)
    {
        edit(p, y, "Другой объект стыка", G::NextCandidate);
        y += 42.;
    }
    if ga::can_delete_author(s, e) {
        edit(p, y, "Удалить объект", G::DeleteAuthor);
        y += 42.;
    }
    p.text(parent,14.,y,w-28.,90.,"Выберите ручку в 3D или сверху. Материал концептуальный; приоритет определяет пересечение дорожек.",13.,MUTE);
    true
}
fn plan_inspector(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32, _h: f32) {
    let space = e.doc.active;
    let m = &e.doc.model;
    if p2_inspector(p, parent, e, s, w) {
        return;
    }
    if s.library.open {
        asset_library_ui::panel(p, parent, e, s, w);
        return;
    }
    if s.catalog.open {
        catalog_ui::panel(p, parent, e, s, w);
        return;
    }
    p.button(
        parent,
        w - 92.,
        10.,
        78.,
        30.,
        if e.native {
            "Библиотека"
        } else {
            "Каталог"
        },
        if e.native {
            if space == Space::Detail {
                Action::AssetStudio(visual::asset_studio::Edit::Open)
            } else {
                Action::Library(super::asset_editor::Edit::Open)
            }
        } else {
            Action::Catalog(super::catalog_editor::Edit::Open(catalog_ui::default_kind(
                e, s,
            )))
        },
        false,
    );
    let selected = s.choice_record(space).and_then(|id| m.record(id));
    if let Some(id) = s.choice_record(space)
        && matches!(
            selected,
            Some(Artifact::ConceptAsset { .. } | Artifact::DetailedAsset { .. })
        )
    {
        p.text(parent, 14., 12., w - 112., 30., "МАФ", 20., LIGHT);
        if let Some(pin) = m.pinned_asset(id) {
            p.text(
                parent,
                14.,
                50.,
                w - 28.,
                24.,
                format!("{} · v{}", pin.manifest.name, pin.identity.version),
                14.,
                LIGHT,
            );
            p.text(
                parent,
                14.,
                75.,
                w - 28.,
                25.,
                format!("SHA256 {}…", &pin.identity.package_sha256[..12]),
                12.,
                MUTE,
            );
            p.text(
                parent,
                14.,
                101.,
                w - 28.,
                42.,
                s.asset_studio.instance_status.clone(),
                12.,
                LIGHT,
            );
            let y = if m.detail_view().is_some() {
                p.text(
                    parent,
                    14.,
                    145.,
                    w - 28.,
                    48.,
                    "Горизонтально по отметке центра. Опоры и подготовка площадки не рассчитаны.",
                    12.,
                    MUTE,
                );
                198.
            } else {
                145.
            };
            asset_library_ui::instance(p, parent, e, s, w, y, id);
        } else {
            asset_library_ui::instance(p, parent, e, s, w, 50., id);
        }
        return;
    }

    let heading = if space == Space::Concept && s.tool != Tool::Pick {
        match s.tool {
            Tool::Tree => "Деревья",
            Tool::Shrub => "Кустарники",
            Tool::Mass => "Массив",
            Tool::Sketch => "Эскиз",
            Tool::Path => "Дорожки",
            Tool::Area => "Контуры",
            Tool::Mask => "Маски",
            Tool::Brush => "Кисть",
            _ => "Инструмент",
        }
    } else {
        match selected {
            Some(Artifact::Symbol { .. }) => "Условный объект",
            Some(Artifact::Surface { .. }) => "Область",
            Some(Artifact::ConceptPath { .. }) => "Дорожка",
            Some(Artifact::Plant { .. }) => "Растение",
            Some(Artifact::Paving { .. }) => "Покрытие",
            Some(Artifact::GroundCover { .. }) => "Почвопокровные",
            Some(Artifact::ConceptAsset { .. } | Artifact::DetailedAsset { .. }) => "МАФ",
            _ => {
                if space == Space::Concept {
                    "Замысел"
                } else {
                    "Детали"
                }
            }
        }
    };
    p.text(parent, 14., 12., w - 112., 30., heading, 17., LIGHT);
    if let Some(edit) = &s.editing
        && edit.kind == TextKind::ScheduleExport
    {
        label(p, parent, w, 51., "Ведомость реальных объектов · CSV");
        let field = p.panel(parent, bounds(14., 84., w - 28., 105.), BG, true);
        p.text(
            field,
            8.,
            8.,
            w - 44.,
            89.,
            format!("{}|", edit.buffer),
            15.,
            LIGHT,
        );
        p.button(
            parent,
            14.,
            201.,
            (w - 34.) / 2.,
            34.,
            "Сохранить",
            Action::ApplyText,
            true,
        );
        p.button(
            parent,
            20. + (w - 34.) / 2.,
            201.,
            (w - 34.) / 2.,
            34.,
            "Отмена",
            Action::CancelText,
            false,
        );
        p.text(parent,14.,250.,w-28.,90.,"Введите новый путь .csv. Только реальные растения, покрытия и эскизные дорожки; предложения не учитываются.",14.,MUTE);
        return;
    }
    if let Some(edit) = &s.editing
        && matches!(
            edit.kind,
            TextKind::PathWidthNumber
                | TextKind::PathLabel(..)
                | TextKind::PlantText(..)
                | TextKind::ZoneName(_)
                | TextKind::ZoneDescription(_)
                | TextKind::ContourCoordinate(..)
        )
    {
        let title = match edit.kind {
            TextKind::PathWidthNumber => "Ширина (м, см, мм)",
            TextKind::ContourCoordinate(..) => "X;Y, м · @dx;dy",
            TextKind::PathLabel(..) => "Название дорожки",
            TextKind::PlantText(_, 0) => "Вид растения",
            TextKind::PlantText(_, 1) => "Сорт (необязательно)",
            TextKind::ZoneName(_) => "Название зоны",
            TextKind::ZoneDescription(_) => "Описание назначения",
            _ => "Спецификация",
        };
        label(p, parent, w, 52., title);
        let field = p.panel(parent, bounds(14., 82., w - 28., 105.), BG, true);
        p.text(
            field,
            8.,
            8.,
            w - 44.,
            90.,
            format!("{}|", edit.buffer),
            16.,
            LIGHT,
        );
        full(p, parent, w, 200., "Применить", Action::ApplyText);
        full(p, parent, w, 242., "Отмена", Action::CancelText);
        return;
    }
    if let Some((target, grip)) = s.contour_grip
        && let Some((current, contour)) = s.plan_contour(m, space)
        && target == current
        && let Some(at) = contour.grip_position(grip)
    {
        label(
            p,
            parent,
            w,
            52.,
            format!(
                "{} №{}",
                if grip.kind == GripKind::Vertex {
                    "Вершина"
                } else {
                    "Ребро"
                },
                grip.index + 1
            ),
        );
        label(p, parent, w, 82., format!("X {:.3} м", at.x));
        label(p, parent, w, 104., format!("Y {:.3} м", at.y));
        full(
            p,
            parent,
            w,
            136.,
            "Координаты…",
            Action::ContourCoordinates,
        );
        if grip.kind == GripKind::Vertex {
            full(
                p,
                parent,
                w,
                178.,
                "Удалить вершину · Del",
                Action::ContourDelete,
            );
        } else {
            full(
                p,
                parent,
                w,
                178.,
                "Вставить вершину",
                Action::ContourInsert,
            );
        }
        full(
            p,
            parent,
            w,
            220.,
            if s.snap_on {
                "Привязки: вкл."
            } else {
                "Привязки: выкл."
            },
            Action::Snap,
        );
        full(
            p,
            parent,
            w,
            262.,
            "← Свойства объекта",
            Action::ContourBack,
        );
        let error = s
            .contour_drag
            .as_ref()
            .and_then(|drag| drag.error.as_deref());
        p.text(parent, 14., 314., w - 28., 120., error.unwrap_or("Тяните вершину или ребро. Клик по плюсу вставляет вершину. Esc отменяет перенос. X;Y — точные координаты, @dx;dy — смещение (м)."), 13., if error.is_some() { Color::srgb(0.96, 0.27, 0.28) } else { MUTE });
        return;
    }
    if space == Space::Concept && s.tool == Tool::Brush {
        label(p, parent, w, 52., "Кисть условных растений");
        full(
            p,
            parent,
            w,
            82.,
            "Деревья",
            Action::BrushKind(ConceptKind::Tree),
        );
        full(
            p,
            parent,
            w,
            124.,
            "Кусты",
            Action::BrushKind(ConceptKind::Shrub),
        );
        label(
            p,
            parent,
            w,
            166.,
            format!(
                "Шаг {:.1} м · {}",
                s.brush_spacing,
                if s.brush_kind == ConceptKind::Tree {
                    "дерево"
                } else {
                    "куст"
                }
            ),
        );
        p.button(
            parent,
            14.,
            194.,
            (w - 34.) / 2.,
            32.,
            "− 0,5 м",
            Action::BrushSpacing(-0.5),
            false,
        );
        p.button(
            parent,
            20. + (w - 34.) / 2.,
            194.,
            (w - 34.) / 2.,
            32.,
            "+ 0,5 м",
            Action::BrushSpacing(0.5),
            false,
        );
        full(
            p,
            parent,
            w,
            236.,
            &format!("Применить: {} шт.", s.brush_preview.len()),
            Action::BrushApply,
        );
        full(p, parent, w, 278., "Отмена", Action::BrushCancel);
        p.text(
            parent,
            14.,
            324.,
            w - 28.,
            96.,
            if s.scene_primary {
                "Проведите кистью по поверхности в 3D. Точки — предпросмотр; примените одним действием."
            } else {
                "Проведите мышью по плану. До применения это только эскиз; один шаг отмены."
            },
            14.,
            MUTE,
        );
        return;
    }
    let n = s.group_ids(space).len();
    if n > 1 {
        label(p, parent, w, 52., format!("Группа: {n} объектов"));
        full(
            p,
            parent,
            w,
            82.,
            if s.group_mode {
                "Закончить набор"
            } else {
                "Добавить / убрать"
            },
            Action::GroupMode,
        );
        full(p, parent, w, 124., "Снять выбор", Action::GroupClear);
        if space == Space::Concept {
            label(p, parent, w, 166., "Условный размер");
            p.button(
                parent,
                14.,
                194.,
                (w - 34.) / 2.,
                32.,
                "− 0,5 м",
                Action::Resize(-0.5),
                false,
            );
            p.button(
                parent,
                20. + (w - 34.) / 2.,
                194.,
                (w - 34.) / 2.,
                32.,
                "+ 0,5 м",
                Action::Resize(0.5),
                false,
            );
            label(p, parent, w, 237., "Детализировать весь набор");
            for (i, t) in PlantType::ALL.into_iter().enumerate() {
                full(
                    p,
                    parent,
                    w,
                    268. + i as f32 * 39.,
                    t.label(),
                    Action::DetailTypology(t),
                );
            }
        } else {
            adjust_row(
                p,
                parent,
                w,
                174.,
                "Зрелая высота",
                "Δ".into(),
                PlantField::MatureHeight,
                1.,
            );
            adjust_row(
                p,
                parent,
                w,
                214.,
                "Зрелая крона",
                "Δ".into(),
                PlantField::MatureCrown,
                0.5,
            );
            adjust_row(
                p,
                parent,
                w,
                254.,
                "Рост",
                "Δ".into(),
                PlantField::Growth,
                1.,
            );
        }
        p.text(
            parent,
            14.,
            444.,
            w - 28.,
            58.,
            "Shift+клик · перенос мышью после окончания набора.",
            12.,
            MUTE,
        );
        return;
    }
    if space == Space::Concept && s.tool == Tool::Path {
        label(
            p,
            parent,
            w,
            52.,
            if s.scene_visible(space) {
                "Дорожка по оси · точки в 3D"
            } else {
                "Дорожка по оси · точки на плане"
            },
        );
        full(
            p,
            parent,
            w,
            78.,
            &format!("Ширина: {:.1} м", s.path_width),
            Action::EditPathWidth,
        );
        p.button(
            parent,
            14.,
            113.,
            (w - 34.) / 2.,
            32.,
            "− 0,5 м",
            Action::PathWidth(-0.5),
            false,
        );
        p.button(
            parent,
            20. + (w - 34.) / 2.,
            113.,
            (w - 34.) / 2.,
            32.,
            "+ 0,5 м",
            Action::PathWidth(0.5),
            false,
        );
        p.text(parent,14.,165.,w-28.,90.,"Укажите вершины оси. Привязка к ближайшей геометрии. При наличии съёмки — по проектному рельефу. Иначе — плоская отметка.",14.,MUTE);
        full(p, parent, w, 260., "Готово", Action::Finish);
        return;
    }
    if space == Space::Concept
        && s.planting_open
        && matches!(
            s.choice_record(space).and_then(|id| m.record(id)),
            Some(Artifact::Surface { .. })
        )
    {
        full(
            p,
            parent,
            w,
            46.,
            "← Назад к области",
            Action::PlantingOpen(false),
        );
        label(p, parent, w, 85., "Типовые модели · не каталог питомника");
        for (i, t) in project::planting::PlantType::ALL.into_iter().enumerate() {
            p.button(
                parent,
                14. + (i % 2) as f32 * ((w - 28.) / 2.),
                111. + (i / 2) as f32 * 36.,
                (w - 34.) / 2.,
                32.,
                t.label(),
                Action::PlantingType(t),
                s.planting.plant == t,
            );
        }
        label(
            p,
            parent,
            w,
            187.,
            format!("Шаг: {:.1} м", s.planting.spacing_m),
        );
        let half = (w - 34.) / 2.;
        p.button(
            parent,
            14.,
            209.,
            half,
            29.,
            "− 1 м",
            Action::PlantingStep(-1.),
            false,
        );
        p.button(
            parent,
            20. + half,
            209.,
            half,
            29.,
            "+ 1 м",
            Action::PlantingStep(1.),
            false,
        );
        label(
            p,
            parent,
            w,
            246.,
            format!("Плотность: {:.0}%", s.planting.density * 100.),
        );
        p.button(
            parent,
            14.,
            267.,
            half,
            29.,
            "− 10%",
            Action::PlantingDensity(-0.1),
            false,
        );
        p.button(
            parent,
            20. + half,
            267.,
            half,
            29.,
            "+ 10%",
            Action::PlantingDensity(0.1),
            false,
        );
        full(
            p,
            parent,
            w,
            303.,
            &format!("Вариант рисунка: {}", s.planting.seed),
            Action::PlantingSeed,
        );
        full(p, parent, w, 344., "Предпросмотр", Action::PlantingPreview);
        let count = s
            .proposal
            .as_ref()
            .filter(|x| x.revision == m.revision())
            .map_or(0, |x| x.plants.len());
        full(
            p,
            parent,
            w,
            385.,
            &format!("Применить: {count} шт."),
            Action::PlantingConfirm,
        );
        p.text(parent,14.,427.,w-28.,70.,"Повторяемый рисунок; исключены дорожки, покрытия и пересечения крон. В проекте только после применения.",12.,MUTE);
        return;
    }
    if let Some(edit) = &s.editing
        && let TextKind::PavingNumber(_, field) = edit.kind
    {
        label(p, parent, w, 52., field.label());
        let box_ = p.panel(parent, bounds(14., 82., w - 28., 64.), BG, true);
        p.text(
            box_,
            10.,
            14.,
            w - 48.,
            43.,
            if edit.select_all {
                format!("[выделено] {}", edit.buffer)
            } else {
                format!("{}_", edit.buffer)
            },
            22.,
            LIGHT,
        );
        p.button(
            parent,
            14.,
            158.,
            (w - 34.) / 2.,
            34.,
            "Применить",
            Action::ApplyText,
            true,
        );
        p.button(
            parent,
            20. + (w - 34.) / 2.,
            158.,
            (w - 34.) / 2.,
            34.,
            "Отмена",
            Action::CancelText,
            false,
        );
        label(p, parent, w, 204., "мм, см или м · Enter: применить");
        return;
    }
    let item = s
        .choice_record(space)
        .and_then(|id| m.record(id).map(|a| (id, a)));
    if let Some((id, a)) = item {
        match a {
            Artifact::Symbol { symbol } => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    34.,
                    ru_symbol(&symbol.label).to_owned(),
                    24.,
                    LIGHT,
                );
                label(p, parent, w, 90., "Примерный диаметр кроны / объёма");
                p.text(
                    parent,
                    14.,
                    117.,
                    w - 116.,
                    27.,
                    format!("{:.1} м", symbol.diameter_m),
                    20.,
                    LIGHT,
                );
                if space == Space::Concept {
                    p.button(
                        parent,
                        w - 98.,
                        112.,
                        38.,
                        33.,
                        "-",
                        Action::Resize(-0.5),
                        false,
                    );
                    p.button(
                        parent,
                        w - 54.,
                        112.,
                        38.,
                        33.,
                        "+",
                        Action::Resize(0.5),
                        false,
                    );
                }
                p.text(
                    parent,
                    14.,
                    160.,
                    w - 28.,
                    62.,
                    "Условный символ — идея, а не посадочная спецификация. Детализируйте, когда будете готовы.",
                    14.,
                    MUTE,
                );
                if let Some(note) = symbol.note {
                    label(
                        p,
                        parent,
                        w,
                        234.,
                        format!("Идея: {}", visual::note_title(m, note)),
                    );
                    full(p, parent, w, 258., "Открыть идею", Action::GoNote(note));
                }
                if symbol.kind != ConceptKind::Shrub {
                    full(
                        p,
                        parent,
                        w,
                        310.,
                        "Детализировать берёзу",
                        Action::DetailBirch,
                    );
                } else {
                    full(
                        p,
                        parent,
                        w,
                        310.,
                        "Детализировать куст",
                        Action::DetailTypology(project::planting::PlantType::Shrub),
                    );
                }
                let types = if symbol.kind == ConceptKind::Shrub {
                    [
                        project::planting::PlantType::Shrub,
                        project::planting::PlantType::Fern,
                    ]
                } else {
                    [
                        project::planting::PlantType::Spruce,
                        project::planting::PlantType::Birch,
                    ]
                };
                for (i, t) in types.into_iter().enumerate() {
                    p.button(
                        parent,
                        14. + i as f32 * ((w - 28.) / 2.),
                        350.,
                        (w - 34.) / 2.,
                        32.,
                        t.label(),
                        Action::DetailTypology(t),
                        false,
                    );
                }
            }
            Artifact::Plant { plant } => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    35.,
                    ru_species(&plant.species).to_owned(),
                    22.,
                    LIGHT,
                );
                if m.catalog_binding(id).is_some() {
                    p.button(
                        parent,
                        14.,
                        84.,
                        w - 28.,
                        23.,
                        &catalog_ui::binding_label(m, id),
                        Action::Catalog(super::catalog_editor::Edit::ShowSnapshot(id)),
                        false,
                    );
                } else {
                    label(p, parent, w, 87., "Без карточки · проектный экземпляр");
                }
                label(
                    p,
                    parent,
                    w,
                    109.,
                    if !super::detail_scene::model_resolved(plant) {
                        "Модель не найдена · условный объём"
                    } else if s.detail_3d {
                        "Модель · проектный размер"
                    } else {
                        "Модель · смотреть в 3D"
                    },
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    141.,
                    "Пос. высота",
                    format!("{:.1} м", plant.planting_height_m),
                    PlantField::PlantingHeight,
                    0.5,
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    176.,
                    "Пос. крона",
                    format!("{:.1} м", plant.planting_crown_m),
                    PlantField::PlantingCrown,
                    0.2,
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    211.,
                    "Зрел. высота",
                    format!("{:.1} м", plant.mature_height_m),
                    PlantField::MatureHeight,
                    1.,
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    246.,
                    "Зрел. крона",
                    format!("{:.1} м", plant.mature_crown_m),
                    PlantField::MatureCrown,
                    0.5,
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    281.,
                    "Рост",
                    format!("{} лет", plant.growth_years),
                    PlantField::Growth,
                    1.,
                );
                full(
                    p,
                    parent,
                    w,
                    328.,
                    "Вид растения…",
                    Action::EditPlantText(0),
                );
                full(
                    p,
                    parent,
                    w,
                    370.,
                    &format!("Сорт: {}", plant.cultivar.as_deref().unwrap_or("—")),
                    Action::EditPlantText(1),
                );
                full(
                    p,
                    parent,
                    w,
                    412.,
                    "Спецификация…",
                    Action::EditPlantText(2),
                );
                full(p, parent, w, 454., "Исходный замысел", Action::GoSource);
            }
            Artifact::ConceptPath { path } => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    46.,
                    path.label.clone(),
                    22.,
                    LIGHT,
                );
                let axis = m.path_design(id).map_or_else(Vec::new, |p| p.axis);
                let length = axis.windows(2).map(|v| v[0].distance(v[1])).sum::<f64>();
                label(
                    p,
                    parent,
                    w,
                    104.,
                    format!("Ось · {} вершин · {:.2} м", axis.len(), length),
                );
                full(
                    p,
                    parent,
                    w,
                    140.,
                    "Изменить название…",
                    Action::EditPathLabel(id),
                );
                full(
                    p,
                    parent,
                    w,
                    182.,
                    &format!("Ширина: {:.2} м", path.width_m),
                    Action::EditPathWidth,
                );
                p.button(
                    parent,
                    14.,
                    224.,
                    (w - 34.) / 2.,
                    32.,
                    "− 0,5 м",
                    Action::PathWidth(-0.5),
                    false,
                );
                p.button(
                    parent,
                    20. + (w - 34.) / 2.,
                    224.,
                    (w - 34.) / 2.,
                    32.,
                    "+ 0,5 м",
                    Action::PathWidth(0.5),
                    false,
                );
                p.text(parent,14.,276.,w-28.,90.,"Тяните белые вершины или рёбра. Клик по плюсу добавляет вершину. Ручные изменения защищены от пересчёта графа.",14.,MUTE);
                p.text(
                    parent,
                    14.,
                    375.,
                    w - 28.,
                    90.,
                    if m.site().is_some() {
                        "3D · по реальному рельефу. Полоса за пределами съёмки не отображается."
                    } else {
                        "3D · плоская отметка без топосъёмки."
                    },
                    13.,
                    MUTE,
                );
                full(
                    p,
                    parent,
                    w,
                    465.,
                    "Удалить дорожку",
                    Action::DeleteConceptPath(id),
                );
            }
            Artifact::Surface { surface } => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    45.,
                    surface.functional.as_ref().map_or_else(
                        || ru_symbol(&surface.label).to_owned(),
                        |zone| zone.name.clone(),
                    ),
                    22.,
                    LIGHT,
                );
                let area = m
                    .get(surface.boundary)
                    .and_then(|x| x.shape.area())
                    .unwrap_or_default();
                label(
                    p,
                    parent,
                    w,
                    102.,
                    format!("Свободный контур · {:.2} м²", area),
                );
                if e.native && space == Space::Concept && !s.zone_style {
                    full(
                        p,
                        parent,
                        w,
                        132.,
                        "Внешний вид / покрытие",
                        Action::ZoneStyle(true),
                    );
                    zone_ui::inspector(p, parent, e, w, 177., id);
                    return;
                }
                p.text(
                    parent,
                    14.,
                    132.,
                    w - 28.,
                    78.,
                    "Выберите вид и рисунок эскиза. Материал и конструкция задаются при детализации.",
                    15.,
                    MUTE,
                );
                if space == Space::Concept {
                    for (i, (name, t)) in [
                        ("Песок", [165, 150, 115]),
                        ("Мох", [80, 135, 86]),
                        ("Камень", [155, 166, 171]),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        p.button(
                            parent,
                            14. + i as f32 * ((w - 28.) / 3.),
                            225.,
                            (w - 34.) / 3.,
                            32.,
                            name,
                            Action::Tint(t),
                            surface.tint == t,
                        );
                    }
                }
                if space == Space::Concept {
                    label(p, parent, w, 270., "Рисунок эскиза (условный)");
                    for (i, pattern) in Pattern::ALL.into_iter().enumerate() {
                        p.button(
                            parent,
                            14. + i as f32 * ((w - 28.) / 4.),
                            292.,
                            (w - 44.) / 4.,
                            32.,
                            pattern.label(),
                            Action::SurfacePattern(pattern),
                            pattern == Pattern::from_key(surface.texture_ref.as_deref()),
                        );
                    }
                }
                full(
                    p,
                    parent,
                    w,
                    340.,
                    "Детализировать покрытие",
                    Action::DetailPaving,
                );
                if space == Space::Concept && m.site().is_some() {
                    full(
                        p,
                        parent,
                        w,
                        381.,
                        "Маска посадки · кисть",
                        Action::PlantingOpen(true),
                    );
                }
                if space == Space::Concept {
                    p.button(
                        parent,
                        14.,
                        423.,
                        (w - 34.) / 2.,
                        32.,
                        "Газон",
                        Action::CreateCover(GroundCoverKind::Grass),
                        false,
                    );
                    p.button(
                        parent,
                        20. + (w - 34.) / 2.,
                        423.,
                        (w - 34.) / 2.,
                        32.,
                        "Луг",
                        Action::CreateCover(GroundCoverKind::Meadow),
                        false,
                    );
                }
                if e.native && space == Space::Concept {
                    full(
                        p,
                        parent,
                        w,
                        465.,
                        "Назначение и идеи",
                        Action::ZoneStyle(false),
                    );
                }
            }
            Artifact::GroundCover { cover } => {
                label(
                    p,
                    parent,
                    w,
                    52.,
                    format!(
                        "{} · {:.1} м²",
                        cover.kind.label(),
                        m.get(cover.boundary)
                            .and_then(|x| x.shape.area())
                            .unwrap_or_default()
                    ),
                );
                p.button(
                    parent,
                    14.,
                    82.,
                    (w - 34.) / 2.,
                    32.,
                    "Газон",
                    Action::CoverKind(GroundCoverKind::Grass),
                    cover.kind == GroundCoverKind::Grass,
                );
                p.button(
                    parent,
                    20. + (w - 34.) / 2.,
                    82.,
                    (w - 34.) / 2.,
                    32.,
                    "Луг",
                    Action::CoverKind(GroundCoverKind::Meadow),
                    cover.kind == GroundCoverKind::Meadow,
                );
                for (i, (title, value, minus, plus)) in [
                    (
                        "Плотность",
                        format!("{:.0}%", cover.density * 100.),
                        Action::CoverDensity(-0.1),
                        Action::CoverDensity(0.1),
                    ),
                    (
                        "Высота",
                        format!("{:.2} м", cover.height_m),
                        Action::CoverHeight(-0.02),
                        Action::CoverHeight(0.02),
                    ),
                    (
                        "Шаг",
                        format!("{:.2} м", cover.spacing_m),
                        Action::CoverSpacing(-0.02),
                        Action::CoverSpacing(0.02),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let y = 127. + i as f32 * 48.;
                    label(p, parent, w, y, format!("{title}: {value}"));
                    p.button(parent, w - 91., y, 34., 30., "−", minus, false);
                    p.button(parent, w - 51., y, 34., 30., "+", plus, false);
                }
                full(
                    p,
                    parent,
                    w,
                    272.,
                    &format!("Рисунок: {}", cover.seed),
                    Action::CoverSeed,
                );
                full(
                    p,
                    parent,
                    w,
                    314.,
                    if cover.visible {
                        "Скрыть растительность"
                    } else {
                        "Показать растительность"
                    },
                    Action::CoverVisible,
                );
                full(p, parent, w, 356., "Исходный контур", Action::GoSource);
                p.text(parent,14.,402.,w-28.,82.,"Площадной объект. Геометрия редактируется в плане; травинки — визуальные детали, не отдельные позиции.",12.,MUTE);
            }
            Artifact::Paving { paving } => paving_inspector(p, parent, s, w, paving, m, id),
            _ => {}
        }
    } else if let Some(Selection::Geometry(id)) = s.selected(space) {
        let text = m.get(id).map_or("Эскиз".into(), |x| match &x.shape {
            Shape::Point { at } => format!("Точка\nX {:.3} м\nY {:.3} м", at.x, at.y),
            Shape::Polygon { .. } => {
                format!("Площадь {:.3} м²", x.shape.area().unwrap_or_default())
            }
            Shape::Polyline { vertices } => format!("Линия эскиза · {} вершин", vertices.len()),
            Shape::Arc { radius, .. } => format!("Радиус дуги {:.3} м", radius),
        });
        p.text(parent, 14., 50., w - 28., 96., text, 19., LIGHT);
        if let Some((concept, note)) = m.records().iter().find_map(|(r, a)| {
            if let Artifact::Concept { note, geometry } = a
                && *geometry == id
            {
                Some((*r, *note))
            } else {
                None
            }
        }) {
            label(
                p,
                parent,
                w,
                155.,
                format!("Идея: {}", visual::note_title(m, note)),
            );
            full(p, parent, w, 181., "Открыть идею", Action::GoNote(note));
            if let Some(material) = m.records().iter().rev().find_map(|(_, a)| {
                if let Artifact::Detail {
                    concept: c,
                    material,
                } = a
                    && *c == concept
                {
                    Some(material)
                } else {
                    None
                }
            }) {
                label(
                    p,
                    parent,
                    w,
                    230.,
                    format!("Материал: {}", ru_material(material)),
                );
            }
        }
        if space == Space::Concept
            && let Some(site) = m.site()
        {
            if let Some(path) = site.paths.iter().find(|p| p.entity == id) {
                full(
                    p,
                    parent,
                    w,
                    259.,
                    &format!("Дорожка · {:.2} м", path.width),
                    Action::EditPathWidth,
                );
                p.button(
                    parent,
                    14.,
                    298.,
                    (w - 34.) / 2.,
                    32.,
                    "− 0,5 м",
                    Action::PathWidth(-0.5),
                    false,
                );
                p.button(
                    parent,
                    20. + (w - 34.) / 2.,
                    298.,
                    (w - 34.) / 2.,
                    32.,
                    "+ 0,5 м",
                    Action::PathWidth(0.5),
                    false,
                );
                return;
            }
            if site.boundary == id
                && let Some(survey) = &site.survey
            {
                label(
                    p,
                    parent,
                    w,
                    260.,
                    format!("Топосъёмка · {} отметок", survey.original.samples.len()),
                );
                label(
                    p,
                    parent,
                    w,
                    282.,
                    if site.terrain == survey.original {
                        "Исходный рельеф"
                    } else {
                        "Проектный рельеф"
                    },
                );
                p.button(
                    parent,
                    14.,
                    305.,
                    (w - 34.) / 2.,
                    32.,
                    "− 0,10 м",
                    Action::DesignHeight(-0.1),
                    false,
                );
                p.button(
                    parent,
                    20. + (w - 34.) / 2.,
                    305.,
                    (w - 34.) / 2.,
                    32.,
                    "+ 0,10 м",
                    Action::DesignHeight(0.1),
                    false,
                );
                full(
                    p,
                    parent,
                    w,
                    344.,
                    "Вернуть исходные отметки",
                    Action::DesignReset,
                );
                p.text(
                    parent,
                    14.,
                    385.,
                    w - 28.,
                    65.,
                    "Равномерное смещение проектной поверхности; исходный DWG неизменен.",
                    13.,
                    MUTE,
                );
                return;
            }
        }
        p.text(parent,14.,275.,w-28.,82.,"Связанная геометрия редактируется. Точные числовые параметры доступны в CAD того же проекта.",14.,MUTE);
    } else {
        p.text(
            parent, 14., 55., w - 28., 160.,
            if space == Space::Concept {
                if s.scene_primary { "Выберите инструмент и рисуйте прямо в 3D. Перемещайте и редактируйте замыслы, не меняя вида проекта. Конструкцию определите позже." }
                else { "Разместите дерево или нарисуйте область прямо на плане. Перемещайте замыслы мышью, а конструкцию определите позже." }
            } else { "Выберите замысел или детальный объект. Добавляйте растения и покрытия отдельно; исходная идея сохраняется." },
            17., MUTE,
        );
        if space == Space::Concept
            && let Some(note) = s.note(m)
        {
            label(
                p,
                parent,
                w,
                218.,
                format!("Рабочая идея: {}", visual::note_title(m, note)),
            );
        }
    }
}

/// Native scene viewport. Image is aspect-fit to its fixed render target, never stretched.
// The two measured status inputs are independent of editor UI state.
#[allow(clippy::too_many_arguments)]
fn draw_detail_preview(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    size: Vec2,
    image: Handle<Image>,
    terrain_info: (bool, usize),
    coverage: (f64, f64, f64),
) {
    let viewport = visual::scene_rect(s, size);
    let width = viewport.width();
    let height = viewport.height();
    let x = viewport.min.x;
    // In a primary DNA split, controls live strictly in the camera column.
    // Legacy aspect-fit scenes retain their historical canvas controls.
    let controls_width = if s.scene_primary { width } else { size.x };
    let compact = s.scene_primary && controls_width < 560.;
    p.cmd.spawn((
        ChildOf(parent),
        rect(x, viewport.min.y, width, height),
        ImageNode::new(image),
    ));
    let badge = p.panel(
        parent,
        bounds(10., 7., (controls_width - 20.).min(480.), 30.),
        Color::srgba(0., 0., 0., 0.90),
        true,
    );
    p.text(
        badge,
        8.,
        6.,
        (controls_width - 36.).min(460.),
        24.,
        format!(
            "{} · {}{}",
            if s.scene_primary && !s.detail_3d {
                "СВЕРХУ"
            } else {
                "ПРОЕКТ 3D"
            },
            if terrain_info.0 {
                "рельеф участка"
            } else {
                "без съёмки · плоскость"
            },
            if terrain_info.1 > 0 {
                if !terrain_info.0 {
                    format!(" · не отображено: {}", terrain_info.1)
                } else if compact {
                    format!(" · вне TIN: {}", terrain_info.1)
                } else {
                    format!(" · вне поверхности: {}", terrain_info.1)
                }
            } else {
                String::new()
            }
        ),
        13.,
        LIGHT,
    );
    if s.scene_primary && e.doc.model.geometry_v2_view().is_some() && coverage.0 > 0. {
        let warning = coverage.2 > 0.0001;
        let width = (controls_width - 20.).min(480.);
        let badge = p.panel(
            parent,
            bounds(10., 40., width, 28.),
            if warning {
                Color::srgba(0.25, 0.07, 0.035, 0.95)
            } else {
                Color::srgba(0., 0., 0., 0.84)
            },
            true,
        );
        let text = if warning {
            format!(
                "Не отображено: {:.3} м² · план {:.2} м²",
                coverage.2, coverage.0
            )
        } else {
            format!("Сеть дорожек: {:.2} м² · без двойного учёта", coverage.0)
        };
        p.text(
            badge,
            8.,
            5.,
            width - 16.,
            23.,
            text,
            if compact { 12. } else { 13. },
            if warning {
                Color::srgb(1., 0.82, 0.66)
            } else {
                LIGHT
            },
        );
    }
    if s.shared_scene {
        let hint_w = (controls_width - 20.).min(580.);
        let hint_y = viewport.max.y - 32.;
        let hint = p.panel(
            parent,
            bounds(10., hint_y, hint_w, 28.),
            Color::srgba(0., 0., 0., 0.84),
            true,
        );
        p.text(
            hint,
            8.,
            5.,
            hint_w - 16.,
            22.,
            if s.composition.open {
                if s.composition.pick.is_some() {
                    "ЛКМ: выбрать исходник · ПКМ: камера · Esc отменяет выбор"
                } else {
                    "Композиция · выбирайте исходники справа · камера свободна"
                }
            } else if s.scene_primary && s.tool == Tool::Brush {
                if compact {
                    "ЛКМ: кисть · применить/отмена в свойствах"
                } else {
                    "ЛКМ: кисть · применить/отмена в свойствах · ПКМ: камера"
                }
            } else if matches!(s.tool, Tool::Path | Tool::Area | Tool::Mask)
                || s.scene_primary && s.tool == Tool::Sketch
            {
                if compact {
                    "ЛКМ: точка · Enter: готово · Esc: отмена"
                } else {
                    "ЛКМ: точка · Enter: готово · Esc: отмена · ПКМ/WASD: камера"
                }
            } else if s.contour_grip.is_some() {
                "Тяните ручку · + вставить · ПКМ/WASD: камера · Esc: отмена"
            } else if compact {
                "ПКМ / WASD · СКМ сдвиг · F фокус"
            } else if s.navigation.is_free() {
                "Свободная камера · ПКМ обзор · WASD/QE · СКМ панорама · F фокус"
            } else {
                "ПКМ обзор · WASD/QE движение · СКМ панорама · F фокус"
            },
            12.,
            LIGHT,
        );
    }
    // Actual project viewport, not a separate demo scene. Controls cycle
    // session environment; authored geometry and design specifications remain unchanged.
    let env = s.detail_environment;
    let labels = [
        format!("Время {:02}:{:02}", env.minutes / 60, env.minutes % 60),
        format!(
            "Сезон: {}",
            match env.season {
                18 => "зима",
                127 => "весна",
                278 => "осень",
                _ => "лето",
            }
        ),
        format!(
            "Погода: {}",
            ["солнце", "облака", "пасмурно", "дождь", "снег"][env.weather as usize]
        ),
        format!(
            "Графика: {}",
            match env.quality {
                Some(0) => "низкая",
                Some(1) => "средняя",
                Some(2) => "высокая",
                _ => "общая",
            }
        ),
    ];
    let short_labels = [
        format!("{:02}:{:02}", env.minutes / 60, env.minutes % 60),
        match env.season {
            18 => "Зима",
            127 => "Весна",
            278 => "Осень",
            _ => "Лето",
        }
        .into(),
        ["Солнце", "Облака", "Пасмурно", "Дождь", "Снег"][env.weather as usize].into(),
        match env.quality {
            Some(0) => "Низкая",
            Some(1) => "Средняя",
            Some(2) => "Высокая",
            _ => "Графика",
        }
        .into(),
    ];
    let labels = if compact { &short_labels } else { &labels };
    let w = ((controls_width - 32.) / 4. - 4.).clamp(40., 156.);
    for (i, label) in labels.iter().enumerate() {
        p.button(
            parent,
            10. + i as f32 * (w + 4.),
            42.,
            w,
            30.,
            label,
            Action::DetailEnvironment(i as u8),
            false,
        );
    }
    let y = size.y - 58.;
    p.block(parent, 0., y - 6., controls_width, 66., PANEL);
    let selected_id = s.scene_choice_record(e.doc.active);
    let selected = e.doc.model.record(selected_id.unwrap_or_default());
    if e.doc.model.detail_view().is_some()
        && (matches!(selected, Some(Artifact::Paving { .. }))
            || selected_id.is_some_and(|id| e.doc.model.construction_assignment(id).is_some()))
    {
        // The legacy gross boundary area and catalog key are not the P5 net
        // canonical domain (with holes/face ownership). Its inspector owns
        // exact quantities and layout/layer tabs; avoid the duplicate summary.
        p.text(
            parent,
            12.,
            y,
            controls_width - 24.,
            20.,
            "Покрытие · раскладка и точные количества — в инспекторе",
            13.,
            MUTE,
        );
        return;
    }
    if let Some(id) = selected_id
        && let Some(spec) = e.doc.model.plant_spec(id)
    {
        let age = spec.age_at_reference_years + f64::from(s.living_design_years());
        let caption = match &spec.visual {
            project::living::PlantVisual::StaticPackage { .. } => format!(
                "Возраст {:.1} лет · статическая модель, без сезонного роста",
                age
            ),
            project::living::PlantVisual::Procedural { .. } => e
                .doc
                .model
                .effective_architecture(
                    id,
                    f64::from(s.living_design_years()),
                    env.season.clamp(0, 364) as u16,
                )
                .and_then(|a| a.growth.dimensions().ok())
                .map_or_else(
                    || format!("Возраст {:.1} лет · визуальные габариты недоступны", age),
                    |[h, c]| {
                        format!(
                            "Возраст {:.1} лет · высота {:.2} м · крона {:.2} м (сценарий)",
                            age, h, c
                        )
                    },
                ),
        };
        p.text(
            parent,
            12.,
            y,
            controls_width - 24.,
            20.,
            caption,
            13.,
            MUTE,
        );
        if s.detail_operation_active() {
            p.disabled_button(parent, 12., y + 20., 150., 30., "Возраст / форма");
        } else {
            p.button(
                parent,
                12.,
                y + 20.,
                150.,
                30.,
                "Возраст / форма",
                Action::DetailAuthor(visual::detail_author::Edit::Mode(
                    visual::detail_author::Discipline::Planting,
                )),
                false,
            );
        }
        return;
    }
    let heading = match selected {
        Some(Artifact::Plant { plant }) => format!(
            "{} · рост: {:.0} лет",
            ru_species(&plant.species),
            plant.growth_years as f32 * s.detail_age
        ),
        Some(Artifact::Paving { paving }) => {
            let total =
                paving.thickness_mm + paving.layers.iter().map(|l| l.thickness_mm).sum::<f64>();
            let area = e
                .doc
                .model
                .get(paving.boundary)
                .and_then(|b| b.shape.area())
                .unwrap_or_default();
            format!(
                "{} · {:.2} м² · конструкция {:.1} мм",
                ru_material(&paving.material),
                area,
                total
            )
        }
        _ => "Клик по объекту: выбор · свободная камера не изменяет проект".into(),
    };
    p.text(
        parent,
        12.,
        y,
        controls_width - 24.,
        20.,
        heading,
        13.,
        MUTE,
    );
    if matches!(selected, Some(Artifact::Paving { .. })) {
        p.button(
            parent,
            12.,
            y + 20.,
            136.,
            30.,
            "Покрытие",
            Action::PavingPage(PavingPage::Surface),
            s.paving_page == PavingPage::Surface,
        );
        p.button(
            parent,
            154.,
            y + 20.,
            136.,
            30.,
            "Конструкция",
            Action::PavingPage(PavingPage::Assembly),
            s.paving_page == PavingPage::Assembly,
        );
        return;
    }
    if !matches!(selected, Some(Artifact::Plant { .. })) {
        return;
    }
    let w = ((controls_width - 40.) / 5.).min(150.);
    for (i, (name, age)) in [
        ("Посадка", 0.),
        ("25%", 0.25),
        ("50%", 0.5),
        ("75%", 0.75),
        ("Зрелость", 1.),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            parent,
            12. + i as f32 * (w + 3.),
            y + 20.,
            w,
            30.,
            name,
            Action::DetailAge(age),
            (s.detail_age - age).abs() < 0.001,
        );
    }
}

fn draw_command_palette(p: &mut Painter, root: Entity, e: &Editor, s: &State, size: Vec2) {
    p.block(root, 0., 0., size.x, size.y, Color::srgba(0., 0., 0., 0.68));
    let w = size.x.min(580.) - 24.;
    let h = 454.;
    let modal = p.panel(
        root,
        bounds((size.x - w) * 0.5, ((size.y - h) * 0.5).max(24.), w, h),
        PANEL,
        true,
    );
    p.text(modal, 18., 13., w - 120., 30., "Команды", 21., LIGHT);
    p.button(
        modal,
        w - 94.,
        10.,
        76.,
        32.,
        "Закрыть",
        Action::PaletteClose,
        false,
    );
    let query = p.panel(modal, bounds(16., 55., w - 32., 44.), BG, true);
    if s.palette.query.is_empty() {
        p.text(
            query,
            12.,
            11.,
            w - 58.,
            25.,
            "Найдите инструмент или действие…",
            15.,
            MUTE,
        );
    } else {
        if s.palette.select_all {
            p.block(query, 8., 7., w - 48., 29., ACTIVE);
        }
        p.text(
            query,
            12.,
            11.,
            w - 58.,
            25.,
            format!("{}|", s.palette.query),
            15.,
            LIGHT,
        );
    }
    let entries = super::command_palette::entries(s, e);
    if entries.is_empty() {
        p.text(
            modal,
            18.,
            121.,
            w - 36.,
            52.,
            "Ничего не найдено. Попробуйте другое слово.",
            15.,
            MUTE,
        );
    }
    for (i, entry) in entries.iter().enumerate().skip(s.palette.scroll).take(7) {
        let y = 108. + (i - s.palette.scroll) as f32 * 43.;
        let row = p.panel(
            modal,
            bounds(16., y, w - 32., 40.),
            if s.palette.selected == i {
                ACTIVE
            } else {
                PANEL
            },
            true,
        );
        if entry.enabled {
            p.cmd.entity(row).insert(Action::PaletteChoose(i));
        }
        let fg = if entry.enabled { LIGHT } else { MUTE };
        p.text(row, 10., 2., w - 148., 21., entry.label, 14., fg);
        p.text(row, 10., 22., w - 148., 17., entry.detail, 11., MUTE);
        p.text(row, w - 137., 10., 92., 22., entry.shortcut, 12., MUTE);
    }
    p.text(
        modal,
        18.,
        417.,
        w - 36.,
        20.,
        format!(
            "{} команд  ·  ↑ ↓ выбор   Enter выполнить   Esc закрыть",
            entries.len()
        ),
        12.,
        MUTE,
    );
}

// The screen-projected native contour overlay is isolated from the expensive
// workspace UI rebuild. Moving the camera updates just these few glyphs.
#[derive(Clone, PartialEq)]
pub(super) struct SceneOverlayKey {
    frame: Rect,
    grips: Vec<(Grip, Vec2)>,
    typed_grips: Vec<(visual::geometry_author::Handle, Vec2)>,
    composition_markers: Vec<(Vec2, &'static str, Color)>,
    typed_selected: Option<visual::geometry_author::Handle>,
    selected: Option<Grip>,
    segments: Vec<(Vec2, Vec2)>,
    dots: Vec<Vec2>,
    snap: Option<Vec2>,
    snap_label: Option<&'static str>,
    invalid: bool,
    error: Option<String>,
}
#[derive(Default)]
pub(super) struct SceneMemo {
    geometry: visual::geometry_author::GhostMemo,
    composition: visual::composition_author::RingMemo,
}
fn scene_overlay_key(
    e: &Editor,
    s: &State,
    projection: &super::detail_scene::DetailProjection,
    layout: Layout,
    memo: &mut SceneMemo,
) -> Option<SceneOverlayKey> {
    if !s.scene_visible(e.doc.active)
        || s.session.blocks_scene()
        || s.palette.open
        || s.asset_studio.open
    {
        return None;
    }
    let viewport = visual::scene_rect(s, layout.canvas.size());
    let frame = Rect::from_corners(
        layout.canvas.min + viewport.min,
        layout.canvas.min + viewport.max,
    );
    let to_screen = |pt| visual::scene_point(projection, viewport, pt).map(|at| at - viewport.min);
    let mut key = SceneOverlayKey {
        frame,
        grips: if s.composition.open
            || s.detail_operation_active()
            || s.terrain_view() != super::detail_scene::TerrainView::Proposed
        {
            vec![]
        } else {
            s.scene_grips(&e.doc.model, e.doc.active, projection, viewport)
                .into_iter()
                .map(|(g, pt)| (g, pt - viewport.min))
                .collect()
        },
        typed_grips: vec![],
        composition_markers: vec![],
        typed_selected: None,
        selected: s.contour_grip.map(|(_, g)| g),
        segments: vec![],
        dots: vec![],
        snap: None,
        snap_label: None,
        invalid: false,
        error: None,
    };
    if s.detail_author.mode == visual::detail_author::Discipline::Terrain {
        if let Some(pt) = s
            .detail_author
            .grade
            .as_ref()
            .and_then(|g| g.point)
            .and_then(to_screen)
        {
            key.composition_markers
                .push((pt, "Проектная отметка", Color::srgb(0.35, 0.83, 1.)));
        }
        if let Some(g) = &s.detail_author.grade {
            let a = g.line[0].and_then(|p| to_screen(p.at));
            let b = g.line[1].and_then(|p| to_screen(p.at));
            if let Some(a) = a {
                key.composition_markers
                    .push((a, "Начало перелома", Color::srgb(0.35, 0.83, 1.)));
            }
            if let Some(b) = b {
                key.composition_markers
                    .push((b, "Конец перелома", Color::srgb(0.35, 0.83, 1.)));
            }
            if let (Some(a), Some(b)) = (a, b) {
                key.segments.push((a, b));
            }
        }
        if let Some((_, a, b)) = s.detail_author.profile()
            && let (Some(a), Some(b)) = (to_screen(a), to_screen(b))
        {
            key.segments.push((a, b));
            key.composition_markers
                .push((a, "Начало профиля", Color::srgb(0.35, 0.83, 1.)));
            key.composition_markers
                .push((b, "Конец профиля", Color::srgb(0.35, 0.83, 1.)));
        }
        if !key.segments.is_empty() || !key.composition_markers.is_empty() {
            return Some(key);
        }
    }
    if let Some(visual::living_author::Draft::Group(g)) = &s.detail_author.living.draft {
        let color = Color::srgb(0.35, 0.83, 1.);
        for point in g.points.iter().take(128) {
            if let Some(at) = to_screen(*point) {
                key.composition_markers.push((at, "Посадка / штрих", color));
            }
        }
        for pair in g.points.windows(2).take(127) {
            if let (Some(a), Some(b)) = (to_screen(pair[0]), to_screen(pair[1])) {
                key.segments.push((a, b));
            }
        }
        if !key.composition_markers.is_empty() {
            return Some(key);
        }
    }
    if s.detail_operation_active() {
        use visual::detail_author::PreviewCandidate;
        let poses = match s.detail_author.candidate.as_ref() {
            Some(PreviewCandidate::Array(p)) if !p.can_apply() => Some(p.poses()),
            Some(PreviewCandidate::Alignment(p)) if !p.can_apply() => Some(p.poses()),
            _ => None,
        };
        if let Some(poses) = poses {
            key.invalid = true;
            for pose in poses.iter().filter(|p| !p.issues.is_empty()).take(128) {
                let ring = &pose.footprint.outer;
                for (a, b) in ring
                    .iter()
                    .zip(ring.iter().cycle().skip(1))
                    .take(ring.len())
                {
                    if let (Some(a), Some(b)) = (to_screen(*a), to_screen(*b)) {
                        key.segments.push((a, b));
                    }
                }
            }
            if !key.segments.is_empty() {
                return Some(key);
            }
        }
        return None;
    }
    if s.terrain_view() != super::detail_scene::TerrainView::Proposed {
        return None;
    }
    if s.asset_studio.armed {
        key.grips.clear();
        let cursor = s.cursor.filter(|at| viewport.contains(*at))?;
        let center = projection.ground((cursor - viewport.min) / viewport.size())?;
        let [w, d, h] = s
            .asset_studio
            .candidate
            .as_ref()?
            .0
            .manifest()
            .model
            .as_ref()?
            .dimensions_m;
        let corners = [
            (-w / 2., -d / 2.),
            (w / 2., -d / 2.),
            (w / 2., d / 2.),
            (-w / 2., d / 2.),
        ]
        .map(|(x, y)| center.offset(x, y));
        let z = projection
            .tin()
            .and_then(|tin| tin.sample(center))
            .map_or(0., |sample| sample.elevation);
        let screen = |at: geometry::Point2, height: f64| {
            let base = projection
                .tin()
                .and_then(|tin| tin.sample(at))
                .map_or(z, |sample| sample.elevation);
            projection
                .project(at, (z - base + height) as f32)
                .map(|uv| uv * viewport.size())
        };
        let bottom = corners.map(|pt| screen(pt, 0.));
        let top = corners.map(|pt| screen(pt, h));
        key.invalid = bottom.iter().any(Option::is_none);
        for i in 0..4 {
            let j = (i + 1) % 4;
            for (a, b) in [
                (bottom[i], bottom[j]),
                (top[i], top[j]),
                (bottom[i], top[i]),
            ] {
                if let (Some(a), Some(b)) = (a, b) {
                    key.segments.push((a, b));
                }
            }
        }
        key.composition_markers.push((
            cursor - viewport.min,
            "Габариты ассета",
            Color::srgb(0.72, 0.9, 0.85),
        ));
        return Some(key);
    }
    if s.composition.open {
        key.grips.clear();
        use procedural::composition::AnchorRole;
        for anchor in &s.composition.anchors {
            if let Some(at) = to_screen(anchor.at) {
                let (label, tone) = match anchor.role {
                    AnchorRole::Entrance => ("Вход", Color::srgb(0.4, 0.9, 0.7)),
                    AnchorRole::Attractor => ("Притяжение", Color::srgb(0.4, 0.75, 1.)),
                    AnchorRole::Repulsor => ("Отталкивание", Color::srgb(1., 0.62, 0.4)),
                };
                key.composition_markers.push((at, label, tone));
            }
        }
        for (points, closed) in memo
            .composition
            .get(&s.composition, &e.doc.model, e.load_epoch)
        {
            let mut line = |a, b| {
                if let (Some(a), Some(b)) = (to_screen(a), to_screen(b))
                    && a.distance(b) > 0.5
                {
                    key.segments.push((a, b));
                }
            };
            for pair in points.windows(2) {
                line(pair[0], pair[1]);
            }
            if *closed && points.len() > 2 {
                line(*points.last().unwrap(), points[0]);
            }
        }
        return (!key.segments.is_empty() || !key.composition_markers.is_empty()).then_some(key);
    }
    if visual::geometry_author::enabled(s, e) {
        use visual::geometry_author as ga;
        key.typed_grips = ga::screen_grips(s, e, projection, viewport)
            .into_iter()
            .map(|(h, pt)| (h, pt - viewport.min))
            .collect();
        key.typed_selected = s.author.selected.map(|(_, h)| h);
        if s.author.active() && matches!(s.tool, Tool::Path | Tool::Area | Tool::Mask | Tool::Pick)
        {
            let ghost = memo.geometry.get(s, e, projection, viewport);
            key.error = ghost.error.clone().or_else(|| s.author.error.clone());
            key.invalid = key.error.is_some();
            key.snap = ghost.snap.and_then(to_screen);
            key.snap_label = ghost.snap_label;
            key.dots = ghost.dots.into_iter().filter_map(to_screen).collect();
            for (points, closed) in ghost.rings {
                // Accumulate tiny screen edges instead of dropping disconnected chords.
                let mut last: Option<Vec2> = None;
                let mut previous: Option<Vec2> = None;
                for pt in &points {
                    if let Some(at) = to_screen(*pt) {
                        if let Some(a) = last {
                            if a.distance(at) >= 0.65 {
                                key.segments.push((a, at));
                                last = Some(at);
                            }
                        } else {
                            last = Some(at);
                        }
                        previous = Some(at);
                    } else {
                        if let (Some(a), Some(b)) = (last, previous)
                            && a != b
                        {
                            key.segments.push((a, b));
                        }
                        last = None;
                        previous = None;
                    }
                }
                if let (Some(a), Some(b)) = (last, previous)
                    && a != b
                {
                    key.segments.push((a, b));
                }
                if closed
                    && points.len() >= 3
                    && let (Some(a), Some(b)) =
                        (to_screen(*points.last().unwrap()), to_screen(points[0]))
                {
                    key.segments.push((a, b));
                }
            }
            return Some(key);
        }
    }
    let mut points = Vec::new();
    let mut closed = false;
    if let Some(d) = &s.contour_drag {
        points = d.points.clone();
        closed = d.contour.closed;
        key.invalid = d.error.is_some();
        key.snap = d.snap.and_then(to_screen);
    } else if !s.draft.is_empty()
        && (matches!(s.tool, Tool::Path | Tool::Area | Tool::Mask)
            || s.scene_primary && matches!(s.tool, Tool::Sketch | Tool::Brush))
    {
        points = s.draft.clone();
        key.dots = if s.scene_primary && s.tool == Tool::Brush {
            // Preview the actual computed placements, not a decorative brush.
            // Keep screen overlays bounded even with a large planting stroke.
            let step = s.brush_preview.len().div_ceil(512).max(1);
            s.brush_preview
                .iter()
                .step_by(step)
                .copied()
                .filter_map(to_screen)
                .collect()
        } else {
            points.iter().copied().filter_map(to_screen).collect()
        };
        if let Some(cursor) = s.cursor.filter(|p| viewport.contains(*p))
            && let Some((world, snapped)) =
                s.scene_draft_point(&e.doc.model, projection, viewport, cursor)
        {
            points.push(world);
            if snapped {
                key.snap = to_screen(world);
            }
        }
        closed = matches!(s.tool, Tool::Area | Tool::Mask) && points.len() > 2;
        key.invalid = if closed {
            Shape::Polygon {
                vertices: points.clone(),
            }
            .validate()
            .is_err()
        } else {
            false
        };
    }
    for pair in points.windows(2) {
        if let (Some(a), Some(b)) = (to_screen(pair[0]), to_screen(pair[1])) {
            key.segments.push((a, b));
        }
    }
    if closed
        && points.len() >= 3
        && let (Some(a), Some(b)) = (to_screen(*points.last().unwrap()), to_screen(points[0]))
    {
        key.segments.push((a, b));
    }
    if key.grips.is_empty()
        && key.typed_grips.is_empty()
        && key.segments.is_empty()
        && key.dots.is_empty()
    {
        return None;
    }
    Some(key)
}
fn sync_scene_overlay(
    commands: &mut Commands,
    cache: &mut Option<(Entity, SceneOverlayKey)>,
    next: Option<SceneOverlayKey>,
    camera: Entity,
    font: &StudioFont,
) {
    if cache.as_ref().map(|(_, key)| key) == next.as_ref() {
        return;
    }
    if let Some((old, _)) = cache.take() {
        commands.entity(old).despawn();
    }
    let Some(key) = next else {
        return;
    };
    let root = commands
        .spawn((
            UiTargetCamera(camera),
            GlobalZIndex(5),
            Node {
                overflow: Overflow::clip(),
                ..rect(
                    key.frame.min.x,
                    key.frame.min.y,
                    key.frame.width(),
                    key.frame.height(),
                )
            },
        ))
        .id();
    let color = if key.invalid {
        Color::srgb(0.96, 0.27, 0.28)
    } else {
        LIGHT
    };
    let mut p = Painter {
        cmd: commands,
        font: font.0.clone(),
        medium: font.1.clone(),
        semibold: font.2.clone(),
        measured_parent: None,
        measured_bottom: 0.,
    };
    if let Some(error) = &key.error {
        let width = (key.frame.width() - 32.).min(420.);
        let panel = p.panel(
            root,
            bounds(16., 16., width, 52.),
            Color::srgba(0.16, 0.035, 0.035, 0.93),
            true,
        );
        p.text(
            panel,
            10.,
            6.,
            width - 20.,
            40.,
            error,
            13.,
            Color::srgb(1., 0.75, 0.75),
        );
    }
    for &(a, b) in &key.segments {
        p.line(root, a, b, 4.5, Color::srgba(0., 0., 0., 0.75));
        p.line(root, a, b, 2.3, color);
    }
    for &at in &key.dots {
        p.circle(root, at, 4.5, color, PANEL, 1.5);
    }
    for &(at, label, tone) in &key.composition_markers {
        p.circle(root, at, 7., tone, PANEL, 2.);
        p.text(root, at.x + 10., at.y - 10., 118., 20., label, 12., LIGHT);
    }
    if let Some(at) = key.snap {
        p.circle(root, at, 10., Color::srgba(0., 0., 0., 0.), color, 2.);
        if let Some(label) = key.snap_label {
            p.text(root, at.x + 13., at.y - 15., 120., 24., label, 12., color);
        }
    }
    for &(grip, at) in &key.grips {
        let chosen = key.selected == Some(grip);
        let fill = if chosen { color } else { PANEL };
        let ink = if chosen { PANEL } else { color };
        p.circle(root, at, if chosen { 7.4 } else { 6. }, fill, color, 1.8);
        if grip.kind == GripKind::Edge {
            p.line(root, at - Vec2::X * 3.5, at + Vec2::X * 3.5, 1.6, ink);
            p.line(root, at - Vec2::Y * 3.5, at + Vec2::Y * 3.5, 1.6, ink);
        }
    }
    for &(grip, at) in &key.typed_grips {
        use visual::geometry_author::Handle;
        let chosen = key.typed_selected == Some(grip);
        let tone = match grip {
            Handle::Width(_) => Color::srgb(0.33, 0.80, 0.95),
            Handle::Tangent(..) | Handle::ArcBulge(_) => Color::srgb(0.95, 0.74, 0.38),
            Handle::Junction(_) => Color::srgb(0.38, 0.90, 0.60),
            _ => color,
        };
        p.circle(
            root,
            at,
            if chosen { 7.5 } else { 6. },
            if chosen { tone } else { PANEL },
            tone,
            1.8,
        );
        if matches!(grip, Handle::Mid(_) | Handle::RingMid(..)) {
            p.line(root, at - Vec2::X * 3.5, at + Vec2::X * 3.5, 1.6, tone);
            p.line(root, at - Vec2::Y * 3.5, at + Vec2::Y * 3.5, 1.6, tone);
        }
    }
    *cache = Some((root, key));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    e: Res<Editor>,
    mut state: ResMut<State>,
    font: Res<StudioFont>,
    detail_image: Res<DetailImage>,
    asset_preview_image: Res<super::detail_scene::AssetPreviewImage>,
    projection: Res<super::detail_scene::DetailProjection>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    camera: Single<Entity, With<Camera2d>>,
    old: Query<Entity, With<WorkspaceRoot>>,
    mut previous: Local<Option<RenderKey>>,
    mut references: Local<ReferenceCache>,
    mut thumbnails: Local<ThumbnailCache>,
    mut images: ResMut<Assets<Image>>,
    mut scene_overlay: Local<Option<(Entity, SceneOverlayKey)>>,
    mut ghost_memo: Local<SceneMemo>,
) {
    let size = window.map_or(Vec2::new(1280., 800.), |w| Vec2::new(w.width(), w.height()));
    let layout = Layout::with_inspector(size, state.inspector_collapsed);
    let overlay = scene_overlay_key(&e, &state, &projection, layout, &mut ghost_memo);
    sync_scene_overlay(&mut commands, &mut scene_overlay, overlay, *camera, &font);
    let dna_dock = visual::dna_dock_rect(&state, layout.canvas.size());
    let dna_primary = state.scene_primary && e.doc.active == Space::Vision;
    let work_size = dna_dock.map_or(layout.canvas.size(), |dock| dock.size());
    if !state.views[e.doc.active as usize].initialized && (!dna_primary || dna_dock.is_some()) {
        state.fit(&e.doc.model, e.doc.active, work_size);
    }
    references.update(&e.doc.model, e.load_epoch);
    let images_changed = thumbnails.sync(&e.doc.model, e.load_epoch, &mut images);
    if e.doc.active == Space::Vision
        && state.source.open
        && !state.source.data_ready
        && (!dna_primary || dna_dock.is_some())
    {
        state.source.fit(&e.doc.model, work_size);
    }
    let mut render_state = state.clone();
    // Orbit/distance belong to the offscreen camera; keep the UI tree stable during drag.
    let navigation_free = render_state.navigation.is_free();
    render_state.navigation.reset();
    // Top-view pan/zoom is camera state as well, not a UI-layout revision.
    render_state.top_view = None;
    render_state.detail_orbit = Vec2::ZERO;
    render_state.detail_distance = 0.;
    render_state.detail_preview_world = None;
    render_state.author.drag = None;
    if state.scene_visible(e.doc.active) && !(dna_primary && state.wire.is_some()) {
        render_state.cursor = None;
    }
    render_state.detail_focus_epoch = 0;
    let key = RenderKey {
        state: render_state,
        terrain_info: (projection.has_terrain(), projection.omitted_count()),
        coverage: projection.canonical_coverage(),
        navigation_free,
        space: e.doc.active,
        revision: e.doc.model.revision(),
        load_epoch: e.load_epoch,
        status: e.status.clone(),
        size,
    };
    if !images_changed && previous.as_ref() == Some(&key) {
        return;
    }
    *previous = Some(key);
    for root in &old {
        commands.entity(root).despawn();
    }
    let root = commands
        .spawn((
            WorkspaceRoot,
            UiTargetCamera(*camera),
            Node {
                width: px(size.x),
                height: px(size.y),
                position_type: PositionType::Absolute,
                ..default()
            },
            BackgroundColor(BG),
        ))
        .id();
    let mut p = Painter {
        cmd: &mut commands,
        font: font.0.clone(),
        medium: font.1.clone(),
        semibold: font.2.clone(),
        measured_parent: None,
        measured_bottom: 0.,
    };
    if e.native && state.session.home {
        project_ui::home(&mut p, root, &e, &state, size);
        asset_studio_ui::draw(&mut p, root, &e, &state, size, &asset_preview_image.0);
        project_ui::modal(&mut p, root, &e, &state, size);
        return;
    }
    header(&mut p, root, &e, &state, size);
    let canvas = p.panel(root, layout.canvas, BG, true);
    let composition_panel = state.composition.open && e.doc.active == Space::Concept;
    let detail_panel = e.native
        && e.doc.active == Space::Detail
        && e.doc.model.detail_view().is_some()
        && state.detail_operation_active();
    let fixed_footer = (composition_panel || detail_panel) && state.editing.is_none();
    let inspector_height = (layout.inspector.height()
        - if fixed_footer {
            if detail_panel { 124. } else { 146. }
        } else {
            0.
        })
    .max(1.);
    let inspector = if state.inspector_collapsed {
        None
    } else {
        let outer = p.panel(root, layout.inspector, PANEL, true);
        let body = if fixed_footer {
            p.cmd
                .spawn((
                    ChildOf(outer),
                    Node {
                        overflow: Overflow::clip(),
                        ..rect(0., 0., layout.inspector.width(), inspector_height)
                    },
                ))
                .id()
        } else {
            outer
        };
        // Only the inspector body scrolls. Clipped controls are excluded by input.
        let inner = p
            .cmd
            .spawn((
                ChildOf(body),
                rect(0., -state.inspector_scroll, layout.inspector.width(), 1.),
            ))
            .id();
        p.measured_parent = Some(inner);
        Some((outer, inner))
    };
    if composition_panel {
        draw_detail_preview(
            &mut p,
            canvas,
            &e,
            &state,
            layout.canvas.size(),
            detail_image.0.clone(),
            (projection.has_terrain(), projection.omitted_count()),
            projection.canonical_coverage(),
        );
        if let Some((_, inner)) = inspector {
            composition_ui::inspector(
                &mut p,
                inner,
                &e,
                &state,
                layout.inspector.width(),
                inspector_height,
                &thumbnails,
            );
        }
    } else if e.doc.active == Space::Concept && state.guided.open {
        draw_plan(
            &mut p,
            canvas,
            &e,
            &state,
            layout.canvas.size(),
            &references,
        );
        if let Some(v) = &state.guided.preview {
            let a = &v.aggregate;
            design_graph_ui::draw_result(
                &mut p,
                canvas,
                &e,
                &state,
                layout.canvas.size(),
                a,
                state.guided.mode() == super::guided_editor::Mode::Flow,
                format!("{} дорожек · {} зон", a.paths.len(), a.zones.len()),
            );
        }
        if let Some((_, inner)) = inspector {
            if state.editing.is_some() {
                vision_inspector(
                    &mut p,
                    inner,
                    &e,
                    &state,
                    layout.inspector.width(),
                    layout.inspector.height(),
                    &thumbnails,
                );
            } else {
                guided_ui::inspector(&mut p, inner, &e, &state, layout.inspector.width());
            }
        }
    } else if e.doc.active == Space::Concept && state.design.open {
        if state.design.plan {
            draw_plan(
                &mut p,
                canvas,
                &e,
                &state,
                layout.canvas.size(),
                &references,
            );
            design_graph_ui::draw_preview(&mut p, canvas, &e, &state, layout.canvas.size());
        } else {
            design_graph_ui::draw_graph(&mut p, canvas, &e, &state, layout.canvas.size());
        }
        if let Some((_, inner)) = inspector {
            design_graph_ui::inspector(
                &mut p,
                inner,
                &e,
                &state,
                layout.inspector.width(),
                layout.inspector.height(),
            );
        }
    } else if dna_primary {
        // Scene uses the same camera and geometry as Concept/Detail. The DNA
        // dock is a clipped sibling, not a switch to an alternate viewport.
        draw_detail_preview(
            &mut p,
            canvas,
            &e,
            &state,
            layout.canvas.size(),
            detail_image.0.clone(),
            (projection.has_terrain(), projection.omitted_count()),
            projection.canonical_coverage(),
        );
        if let Some(dock) = dna_dock {
            let panel = p.panel(canvas, dock, BG, true);
            if state.source.open {
                draw_sources(&mut p, panel, &e, &state, dock.size(), &references);
            } else if state.vision.album {
                vision_ui::album(&mut p, panel, &e, &state, dock.size(), &thumbnails);
            } else if visual::vision_ids(&e.doc.model).is_empty() && state.editing.is_none() {
                primary_ui::empty_board(&mut p, panel, dock.size());
            } else {
                draw_vision(&mut p, panel, &e, &state, dock.size(), &thumbnails);
            }
        }
        if let Some((_, inner)) = inspector {
            if dna_dock.is_some() && state.source.open {
                source_inspector(
                    &mut p,
                    inner,
                    &e,
                    &state,
                    layout.inspector.width(),
                    &references,
                );
            } else if dna_dock.is_some() || state.editing.is_some() {
                vision_inspector(
                    &mut p,
                    inner,
                    &e,
                    &state,
                    layout.inspector.width(),
                    layout.inspector.height(),
                    &thumbnails,
                );
            } else {
                primary_ui::dna_inspector(&mut p, inner, &e, &state, layout.inspector.width());
            }
        }
    } else if e.doc.active == Space::Vision && state.source.open {
        draw_sources(
            &mut p,
            canvas,
            &e,
            &state,
            layout.canvas.size(),
            &references,
        );
        if let Some((_, inner)) = inspector {
            source_inspector(
                &mut p,
                inner,
                &e,
                &state,
                layout.inspector.width(),
                &references,
            );
        }
    } else if e.doc.active == Space::Vision {
        if state.vision.album {
            vision_ui::album(
                &mut p,
                canvas,
                &e,
                &state,
                layout.canvas.size(),
                &thumbnails,
            );
        } else {
            draw_vision(
                &mut p,
                canvas,
                &e,
                &state,
                layout.canvas.size(),
                &thumbnails,
            );
        }
        if let Some((_, inner)) = inspector {
            vision_inspector(
                &mut p,
                inner,
                &e,
                &state,
                layout.inspector.width(),
                layout.inspector.height(),
                &thumbnails,
            );
        }
    } else {
        if state.scene_visible(e.doc.active) {
            draw_detail_preview(
                &mut p,
                canvas,
                &e,
                &state,
                layout.canvas.size(),
                detail_image.0.clone(),
                (projection.has_terrain(), projection.omitted_count()),
                projection.canonical_coverage(),
            );
        } else {
            draw_plan(
                &mut p,
                canvas,
                &e,
                &state,
                layout.canvas.size(),
                &references,
            );
        }
        if let Some((_, inner)) = inspector {
            if detail_author_ui::panel(&mut p, inner, &e, &state, layout.inspector.width()) {
                // Native P5 contextual inspector owns this body.
            } else if state.editing.as_ref().is_some_and(|v| {
                matches!(
                    v.kind,
                    TextKind::LibrarySearch
                        | TextKind::AssetField(..)
                        | TextKind::AssetInstanceSize(..)
                )
            }) {
                vision_inspector(
                    &mut p,
                    inner,
                    &e,
                    &state,
                    layout.inspector.width(),
                    layout.inspector.height(),
                    &thumbnails,
                );
            } else if state.scene_primary
                && e.doc.active == Space::Detail
                && state.selected(Space::Detail).is_none()
                && state.editing.is_none()
                && !state.library.open
                && !state.catalog.open
                && !state.planting_open
            {
                primary_ui::detail_inspector(&mut p, inner, layout.inspector.width());
            } else {
                plan_inspector(
                    &mut p,
                    inner,
                    &e,
                    &state,
                    layout.inspector.width(),
                    layout.inspector.height(),
                );
            }
        }
    }
    if let Some((outer, inner)) = inspector {
        let max = (p.measured_bottom + 12. - inspector_height).max(0.);
        state.inspector_scroll_max = max;
        state.inspector_scroll = state.inspector_scroll.clamp(0., max);
        p.cmd.entity(inner).insert(rect(
            0.,
            -state.inspector_scroll,
            layout.inspector.width(),
            (p.measured_bottom + 12.).max(inspector_height),
        ));
        p.measured_parent = None;
        if max > 0. {
            let h = inspector_height;
            let thumb = (h * h / (h + max)).max(24.);
            let top = (h - thumb - 8.).max(0.) * (state.inspector_scroll / max);
            p.block(
                outer,
                layout.inspector.width() - 5.,
                4. + top,
                2.,
                thumb,
                Color::srgb(0.43, 0.43, 0.43),
            );
        }
        if fixed_footer && detail_panel {
            detail_author_ui::footer(
                &mut p,
                outer,
                &state,
                layout.inspector.width(),
                layout.inspector.height(),
            );
        } else if fixed_footer {
            composition_ui::footer(
                &mut p,
                outer,
                &e,
                &state,
                layout.inspector.width(),
                layout.inspector.height(),
            );
        }
    } else {
        state.inspector_scroll_max = 0.;
    }
    let footer = p.panel(root, bounds(0., size.y - 28., size.x, 28.), PANEL, true);
    p.text(
        footer,
        12.,
        3.,
        size.x - 224.,
        24.,
        e.status.clone(),
        12.,
        LIGHT,
    );
    p.text(
        footer,
        size.x - 204.,
        5.,
        192.,
        20.,
        format!(
            "Версия {}{}   ·   Ctrl/⌘ K",
            e.doc.model.revision(),
            if state.dirty(&e) { " •" } else { "" }
        ),
        12.,
        MUTE,
    );
    asset_studio_ui::draw(&mut p, root, &e, &state, size, &asset_preview_image.0);
    if state.palette.open {
        draw_command_palette(&mut p, root, &e, &state, size);
    }
    if e.native {
        project_ui::modal(&mut p, root, &e, &state, size);
    }
}
