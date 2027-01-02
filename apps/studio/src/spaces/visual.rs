//! Native graphical workspace interaction. The project is the only persistent model;
//! view state, selection, drags and drafts never create parallel copies of it.
use super::{
    Editor, Space, asset_editor,
    catalog_editor::{self, Edit as CatalogEdit, Field as CatalogField, Kind as CatalogKind},
    command_palette,
    concept_pattern::Pattern,
    contour_edit::{self, Contour, Edit as ContourEdit, Grip, GripKind},
    detail_scene::DetailProjection,
    graph_editor::{self, Edit as DesignEdit, Param as DesignParam},
    guided_editor::{self, Edit as GuidedEdit, Pick as GuidedPick},
    paving_edit::{self, Edit as PavingEdit, Field as PavingField, Page as PavingPage},
    source_workspace::{self, CoordinatesChoice, SourceState},
};
use bevy::{
    input::mouse::MouseScrollUnit,
    prelude::*,
    ui::{CalculatedClip, ComputedStackIndex},
    window::{CursorGrabMode, CursorOptions, PrimaryWindow, WindowEvent},
};
use geometry::{Point2, Shape, Similarity2};
#[path = "asset_studio.rs"]
pub(in crate::spaces) mod asset_studio;
#[path = "composition_author.rs"]
pub(super) mod composition_author;
#[path = "detail_author.rs"]
pub(in crate::spaces) mod detail_author;
#[path = "geometry_author.rs"]
pub(super) mod geometry_author;
#[path = "living_author.rs"]
pub(in crate::spaces) mod living_author;
use geometry_author::{Action as GeometryAction, Field as GeometryField};
use project::{
    Artifact, AssemblyLayer, CanvasPoint, Command, ConceptKind, ConceptSymbol, DetailedPlant,
    EntityId, PavingDraft, PavingKind, Project, SurfaceDraft, VisionLink,
};

pub(super) const CARD: Vec2 = Vec2::new(220., 116.);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Selection {
    Record(EntityId),
    Geometry(EntityId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Pick,
    Connect,
    Tree,
    Shrub,
    Mass,
    Sketch,
    Path,
    Area,
    Mask,
    Brush,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextKind {
    NewNote,
    NewSheet(EntityId),
    Edit(EntityId),
    PavingNumber(EntityId, PavingField),
    SourceImport,
    SourceExport(EntityId),
    SourceAlignment(EntityId, u8),
    ScheduleExport,
    PathWidthNumber,
    PathLabel(EntityId),
    PlantText(EntityId, u8),
    CatalogField(EntityId, CatalogField),
    GraphParam(project::design_graph::NodeId, DesignParam),
    GuidedParam(DesignParam),
    VisionMediaPath(EntityId),
    ZoneName(EntityId),
    ZoneDescription(EntityId),
    LibrarySearch,
    AssetStudio(asset_studio::Field),
    DetailAuthor(detail_author::Field),
    AssetField(EntityId, asset_editor::Field),
    AssetInstanceSize(EntityId, u8),
    ContourCoordinate(Selection, Grip, u64),
    Geometry(GeometryField),
    Composition(composition_author::Field),
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextEdit {
    pub kind: TextKind,
    pub buffer: String,
    pub select_all: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub pan: Vec2,
    pub zoom: f32,
    pub initialized: bool,
}
impl View {
    fn initial(space: Space) -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: if space == Space::Vision { 1. } else { 18. },
            initialized: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    pub canvas: Rect,
    pub inspector: Rect,
    pub size: Vec2,
}
impl Layout {
    pub fn new(size: Vec2) -> Self {
        Self::with_inspector(size, false)
    }
    pub fn with_inspector(size: Vec2, collapsed: bool) -> Self {
        let right = (size.x * 0.28).clamp(292., 340.);
        let max_x = if collapsed {
            size.x - 12.
        } else {
            size.x - right - 24.
        };
        let canvas = Rect::from_corners(
            Vec2::new(12., 124.),
            Vec2::new(max_x.max(200.), (size.y - 36.).max(200.)),
        );
        let inspector = if collapsed {
            let at = Vec2::new(size.x - 12., 124.);
            Rect::from_corners(at, at)
        } else {
            Rect::from_corners(
                Vec2::new(canvas.max.x + 12., 124.),
                Vec2::new(size.x - 12., canvas.max.y),
            )
        };
        Self {
            canvas,
            inspector,
            size,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Drag {
    pub target: Selection,
    pub start: Vec2,
    pub delta: Vec2,
    pub space: Space,
    pub vertex: Option<usize>,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ContourDrag {
    pub target: Selection,
    pub space: Space,
    pub contour: Contour,
    pub grip: Grip,
    start: Vec2,
    pub points: Vec<Point2>,
    pub preview: Option<Shape>,
    pub error: Option<String>,
    pub snap: Option<Point2>,
    edit: Option<ContourEdit>,
}
#[derive(Resource, Clone, Debug, PartialEq)]
pub(super) struct State {
    pub selections: [Option<Selection>; 3],
    pub views: [View; 3],
    pub tool: Tool,
    pub editing: Option<TextEdit>,
    pub drag: Option<Drag>,
    pub contour_drag: Option<ContourDrag>,
    pub contour_grip: Option<(Selection, Grip)>,
    pub wire: Option<EntityId>,
    pub draft: Vec<Point2>,
    pub author: geometry_author::Author,
    pub composition: composition_author::Draft,
    pub drawing: bool,
    pub cursor: Option<Vec2>,
    pub saved_revision: u64,
    pub session: super::project_session::Session,
    pub confirm_reload: bool,
    pub detail_3d: bool,
    pub shared_scene: bool,
    /// Real native editor uses one persistent scene; diagnostic demos retain legacy views.
    pub scene_primary: bool,
    pub in_dna: bool,
    pub dna_dock: bool,
    pub top_view: Option<super::detail_scene::TopView>,
    pub top_fit_epoch: u64,
    /// Spatial selection survives DNA card selection and stage changes.
    pub scene_selection: Option<Selection>,
    pub navigation: super::navigation::State,
    pub detail_camera_preset: u8,
    pub detail_age: f32,
    pub detail_environment: crate::grove::Environment,
    pub detail_orbit: Vec2,
    pub detail_distance: f32,
    pub detail_focus: Option<EntityId>,
    pub detail_focus_epoch: u64,
    pub detail_preview_world: Option<(EntityId, Point2)>,
    pub catalog: catalog_editor::State,
    pub library: asset_editor::State,
    pub asset_studio: asset_studio::State,
    pub detail_author: detail_author::State,
    pub design: graph_editor::State,
    pub guided: guided_editor::State,
    pub vision: super::vision_media::State,
    pub zone_style: bool,
    pub paving_page: PavingPage,
    pub paving_layer_start: usize,
    pub source: SourceState,
    pub planting_open: bool,
    pub planting: project::planting::ProposalSettings,
    pub proposal: Option<project::planting::PlantingProposal>,
    pub path_width: f64,
    pub group: [Vec<Selection>; 3],
    pub group_mode: bool,
    pub snap_on: bool,
    pub brush_kind: ConceptKind,
    pub brush_spacing: f64,
    pub brush_revision: Option<u64>,
    pub brush_preview: Vec<Point2>,
    pub palette: command_palette::State,
    pub inspector_collapsed: bool,
    pub inspector_scroll: f32,
    pub inspector_scroll_max: f32,
}
impl Default for State {
    fn default() -> Self {
        Self {
            selections: [None; 3],
            views: [
                View::initial(Space::Vision),
                View::initial(Space::Concept),
                View::initial(Space::Detail),
            ],
            tool: Tool::Pick,
            editing: None,
            drag: None,
            contour_drag: None,
            contour_grip: None,
            wire: None,
            draft: vec![],
            author: Default::default(),
            composition: Default::default(),
            drawing: false,
            cursor: None,
            saved_revision: 0,
            session: Default::default(),
            confirm_reload: false,
            detail_3d: false,
            shared_scene: false,
            scene_primary: false,
            in_dna: true,
            dna_dock: false,
            top_view: None,
            top_fit_epoch: 0,
            scene_selection: None,
            navigation: Default::default(),
            detail_camera_preset: 0,
            detail_age: 1.,
            detail_environment: default(),
            detail_orbit: Vec2::new(0.65, 0.48),
            detail_distance: 1.,
            detail_focus: None,
            detail_focus_epoch: 0,
            detail_preview_world: None,
            catalog: catalog_editor::State::default(),
            library: Default::default(),
            asset_studio: Default::default(),
            detail_author: Default::default(),
            design: graph_editor::State::default(),
            guided: Default::default(),
            vision: Default::default(),
            zone_style: false,
            paving_page: PavingPage::Surface,
            paving_layer_start: 0,
            source: SourceState::default(),
            planting_open: false,
            planting: Default::default(),
            proposal: None,
            path_width: 3.,
            group: Default::default(),
            group_mode: false,
            snap_on: true,
            brush_kind: ConceptKind::Tree,
            brush_spacing: 5.,
            brush_revision: None,
            brush_preview: vec![],
            palette: Default::default(),
            inspector_collapsed: false,
            inspector_scroll: 0.,
            inspector_scroll_max: 0.,
        }
    }
}
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Project(super::project_session::Action),
    Guided(GuidedEdit),
    Geometry(GeometryAction),
    Composition(composition_author::Edit),
    ContourCoordinates,
    ContourInsert,
    ContourDelete,
    ContourBack,
    PaletteOpen,
    PaletteClose,
    PaletteChoose(usize),
    ToggleInspector,
    Tab(Space),
    Tool(Tool),
    Save,
    Open,
    Undo,
    Redo,
    Fit,
    Previous,
    Next,
    NewNote,
    NewSheet,
    EditText,
    ApplyText,
    CancelText,
    GoNote(EntityId),
    GoRecord(EntityId),
    LinkRemove(VisionLink),
    Finish,
    Resize(f64),
    DetailBirch,
    DetailPaving,
    GoSource,
    AdjustPlant(PlantField, f64),
    Tint([u8; 3]),
    SurfacePattern(Pattern),
    DetailView(bool),
    DetailOverview,
    DetailCamera,
    DetailAge(f32),
    DetailEnvironment(u8),
    PavingPage(PavingPage),
    PavingLayerScroll(i32),
    Paving(PavingEdit),
    EditPavingNumber(PavingField),
    DnaDock(bool),
    VisionSources(bool),
    VisionAlbum(bool),
    VisionAlbumPage(EntityId),
    VisionPhotoBrowse(EntityId),
    VisionPhotoPath(EntityId),
    VisionPhotoRemove(EntityId),
    VisionStartImport,
    GoZone(EntityId),
    ZoneType(project::ZoneKind),
    ZoneEditName,
    ZoneEditDescription,
    ZoneIdeaToggle(EntityId),
    ZoneClear,
    ZoneStyle(bool),
    SourceKind(project::SourceKind),
    SourceCoordinates(CoordinatesChoice),
    SourceImport,
    SourceExport,
    SourceSelect(EntityId),
    SourceToggle(EntityId),
    SourceScroll(i32),
    SourceBrowse,
    SourceCancelJob,
    SourceSetup(bool),
    NativeLayerScroll(i32),
    NativeLayerRole(usize),
    NativeLayerVisibility(usize),
    SourceAlignment(u8),
    SourceCreateSite,
    SourceAlbum,
    SourceFromNote(EntityId),
    PlantingOpen(bool),
    PlantingType(project::planting::PlantType),
    PlantingStep(f64),
    PlantingDensity(f64),
    PlantingSeed,
    PlantingPreview,
    PlantingConfirm,
    PathWidth(f64),
    DesignHeight(f64),
    DesignReset,
    DetailTypology(project::planting::PlantType),
    ScheduleExport,
    GroupMode,
    GroupClear,
    Snap,
    BrushKind(ConceptKind),
    BrushSpacing(f64),
    BrushApply,
    BrushCancel,
    CreateCover(project::planting::GroundCoverKind),
    CoverKind(project::planting::GroundCoverKind),
    CoverDensity(f64),
    CoverHeight(f64),
    CoverSpacing(f64),
    CoverSeed,
    CoverVisible,
    EditPathWidth,
    EditPathLabel(EntityId),
    DeleteConceptPath(EntityId),
    EditPlantText(u8),
    Catalog(CatalogEdit),
    Library(asset_editor::Edit),
    AssetStudio(asset_studio::Edit),
    DetailAuthor(detail_author::Edit),
    DesignGraph(DesignEdit),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlantField {
    PlantingHeight,
    PlantingCrown,
    MatureHeight,
    MatureCrown,
    Growth,
}

fn operation_error(context: &str, error: project::ProjectError) -> String {
    if let project::ProjectError::InvalidSite(reason) = &error
        && reason.chars().any(|c| ('А'..='я').contains(&c))
    {
        return format!("{context}: {reason}");
    }
    eprintln!("{context}: {error}");
    format!("{context}. Проверьте геометрию и значения.")
}
fn proposal_error(reason: String) -> String {
    if reason.chars().any(|c| ('А'..='я').contains(&c)) {
        reason
    } else {
        eprintln!("Plant proposal: {reason}");
        "Не удалось построить предложение. Проверьте рельеф, область и параметры.".into()
    }
}
fn cycle_setting(current: i32, choices: &[i32]) -> i32 {
    let next = choices
        .iter()
        .position(|v| *v == current)
        .map_or(0, |i| (i + 1) % choices.len());
    choices[next]
}

impl State {
    pub fn selected(&self, space: Space) -> Option<Selection> {
        self.selections[space as usize]
    }
    pub fn is_selected(&self, space: Space, target: Selection) -> bool {
        self.selected(space) == Some(target) || self.group[space as usize].contains(&target)
    }
    pub fn group_ids(&self, space: Space) -> Vec<EntityId> {
        self.group[space as usize]
            .iter()
            .filter_map(|s| match s {
                Selection::Record(id) => Some(*id),
                _ => None,
            })
            .collect()
    }
    fn maf_group_mode(&self, model: &Project, space: Space) -> bool {
        space == Space::Detail
            && model.detail_view().is_some()
            && self.detail_author.mode == detail_author::Discipline::Maf
    }
    fn groupable(&self, model: &Project, space: Space, id: EntityId) -> bool {
        if self.maf_group_mode(model, space) {
            matches!(model.record(id), Some(Artifact::DetailedAsset { .. }))
                && model.pinned_asset(id).is_some()
        } else {
            matches!(
                (space, model.record(id)),
                (Space::Concept, Some(Artifact::Symbol { .. }))
                    | (Space::Detail, Some(Artifact::Plant { .. }))
            )
        }
    }
    pub(super) fn maf_group_ready(&self, model: &Project) -> bool {
        let ids = self.group_ids(Space::Detail);
        self.maf_group_mode(model, Space::Detail)
            && ids.len() >= 2
            && ids
                .iter()
                .all(|id| self.groupable(model, Space::Detail, *id))
    }
    fn toggle_group(&mut self, e: &mut Editor, at: Vec2) -> Result<(), String> {
        let space = e.doc.active;
        if !matches!(space, Space::Concept | Space::Detail) {
            return Err("Группы доступны на плане концепции и деталей".into());
        }
        let Some(Selection::Record(id)) = self.plan_at(&e.doc.model, space, at) else {
            return Err("Выберите растение или условный объект".into());
        };
        self.toggle_group_id(e, id)
    }
    pub(super) fn toggle_group_id(&mut self, e: &mut Editor, id: EntityId) -> Result<(), String> {
        let space = e.doc.active;
        if self.detail_operation_active() {
            return Err("Сначала завершите текущий инструмент".into());
        }
        if !self.groupable(&e.doc.model, space, id) {
            return Err(if self.maf_group_mode(&e.doc.model, space) {
                "В эту группу входят только закреплённые МАФ из библиотеки"
            } else {
                "В эту группу входят только условные или детальные растения"
            }
            .into());
        }
        if self
            .group_ids(space)
            .iter()
            .any(|id| !self.groupable(&e.doc.model, space, *id))
        {
            return Err("Сначала снимите неоднородную группу".into());
        }
        let group = &mut self.group[space as usize];
        if let Some(i) = group.iter().position(|s| *s == Selection::Record(id)) {
            group.remove(i);
        } else if group.len() < 256 {
            group.push(Selection::Record(id));
        } else {
            return Err("Максимум 256 объектов в группе".into());
        }
        let primary = group.last().copied();
        self.choose(space, primary);
        e.status = format!(
            "Выбрано: {} · Shift+клик: добавить/убрать",
            self.group[space as usize].len()
        );
        Ok(())
    }
    fn update_brush(&mut self, e: &Editor) {
        match project::planting::brush_points(&self.draft, self.brush_spacing) {
            Ok(points) => self.brush_preview = points,
            Err(_) => self.brush_preview.clear(),
        }
        if let Some(site) = e.doc.model.site()
            && let Some(Shape::Polygon { vertices }) =
                e.doc.model.get(site.boundary).map(|e| &e.shape)
        {
            self.brush_preview
                .retain(|p| spatial::contains_polygon(vertices, *p));
        }
    }
    pub fn view(&self, space: Space) -> View {
        self.views[space as usize]
    }
    pub(in crate::spaces) fn asset_library_root(&self) -> Option<&std::path::Path> {
        self.asset_studio.root.as_deref()
    }
    pub(in crate::spaces) fn set_asset_library_root(&mut self, path: std::path::PathBuf) {
        self.asset_studio.root = Some(path);
        self.asset_library_changed();
    }
    pub(in crate::spaces) fn asset_library_generation(&self) -> u64 {
        self.asset_studio.generation
    }
    pub(in crate::spaces) fn asset_library_changed(&mut self) {
        self.asset_studio.invalidate_library();
    }
    pub(in crate::spaces) fn asset_preview_request(
        &self,
        epoch: u64,
    ) -> Option<super::detail_scene::AssetPreviewRequest> {
        self.asset_studio.preview(epoch)
    }
    pub(in crate::spaces) fn asset_studio_operation_active(&self) -> bool {
        self.asset_studio.active()
    }
    pub(in crate::spaces) fn cancel_asset_studio(&mut self) {
        self.asset_studio.cancel();
    }
    pub(in crate::spaces) fn detail_operation_active(&self) -> bool {
        self.detail_author.active()
    }
    pub(in crate::spaces) fn cancel_detail_operation(&mut self) {
        self.detail_author.cancel();
    }
    pub(in crate::spaces) fn detail_prepared_preview(
        &self,
        epoch: u64,
        revision: u64,
    ) -> Option<(u64, detail_author::PreviewCandidate)> {
        self.detail_author.preview(epoch, revision)
    }
    pub(in crate::spaces) fn living_design_years(&self) -> f32 {
        self.detail_author.living.design_years
    }
    pub(in crate::spaces) fn living_view(&self) -> super::detail_scene::LivingView {
        self.detail_author.living.view
    }
    pub(in crate::spaces) fn terrain_view(&self) -> super::detail_scene::TerrainView {
        self.detail_author.terrain_view
    }
    pub(super) fn geometry_operation_active(&self) -> bool {
        self.author.active()
    }
    pub(super) fn composition_operation_active(&self) -> bool {
        self.composition.open
    }
    pub(super) fn cancel_composition(&mut self) {
        self.composition.cancel();
    }
    pub(super) fn preview_candidate(
        &self,
        load_epoch: u64,
        revision: u64,
    ) -> Option<(
        u64,
        std::sync::Arc<project::composition::PreparedComposition>,
    )> {
        self.composition.preview(load_epoch, revision)
    }
    pub(super) fn clear_drag(&mut self) {
        self.author.drag = None;
        self.drag = None;
        self.contour_drag = None;
    }
    pub(super) fn choose(&mut self, space: Space, s: Option<Selection>) {
        if self.selections[space as usize] != s {
            self.inspector_scroll = 0.;
            self.contour_grip = None;
            self.author.selected = None;
            if !s.is_some_and(|sel| self.author.pick_candidates.contains(&contour_id(sel))) {
                self.author.pick_candidates.clear();
                self.author.pick_revision = None;
            }
            self.zone_style = false;
            self.clear_drag();
        }
        if space == Space::Concept && self.selections[space as usize] != s {
            self.planting_open = false;
            self.proposal = None;
        }
        if space == Space::Detail && self.selections[space as usize] != s {
            self.paving_layer_start = 0;
            self.paving_page = PavingPage::Surface;
        }
        self.selections[space as usize] = s;
        if self.scene_primary && space != Space::Vision {
            self.scene_selection = s;
        }
    }
    pub fn note(&self, project: &Project) -> Option<EntityId> {
        match self.selected(Space::Vision) {
            Some(Selection::Record(id)) => match project.record(id) {
                Some(Artifact::Note { .. }) => Some(id),
                Some(Artifact::Sheet { note, .. }) => Some(*note),
                _ => None,
            },
            _ => None,
        }
    }
    pub fn choice_record(&self, space: Space) -> Option<EntityId> {
        match self.selected(space) {
            Some(Selection::Record(id)) => Some(id),
            _ => None,
        }
    }
    pub fn scene_choice_record(&self, space: Space) -> Option<EntityId> {
        if self.scene_primary {
            let selected = if space == Space::Vision {
                self.scene_selection
            } else {
                self.selected(space)
            };
            return selected.map(contour_id);
        }
        self.choice_record(space)
    }
    pub fn prune(&mut self, project: &Project) {
        if self.author.pick_revision != Some(project.revision()) {
            self.author.pick_candidates.clear();
            self.author.pick_revision = None;
        }
        if self.author.selected.is_some_and(|(id, _)| {
            project
                .geometry_v2_view()
                .is_none_or(|v| !v.owns_object(id))
        }) {
            self.author.selected = None;
        }
        if self.scene_selection.is_some_and(|s| match s {
            Selection::Record(id) => project.record(id).is_none(),
            Selection::Geometry(id) => project.get(id).is_none(),
        }) {
            self.scene_selection = None;
        }
        self.library.prune(project);
        self.design.prune(project);
        self.guided.prune(project);
        self.catalog.prune(project);
        for group in &mut self.group {
            group.retain(|s| match s {
                Selection::Record(id) => project.record(*id).is_some(),
                Selection::Geometry(id) => project.get(*id).is_some(),
            });
        }
        for item in &mut self.selections {
            if item.is_some_and(|s| match s {
                Selection::Record(id) => project.record(id).is_none(),
                Selection::Geometry(id) => project.get(id).is_none(),
            }) {
                *item = None;
            }
        }
    }
    pub fn local_position(&self, project: &Project, space: Space, p: Point2) -> Vec2 {
        let v = self.view(space);
        let o = project.frame().origin;
        v.pan + Vec2::new((p.x - o.x) as f32, -(p.y - o.y) as f32) * v.zoom
    }
    pub fn world(&self, project: &Project, space: Space, p: Vec2) -> Point2 {
        let v = self.view(space);
        let xy = (p - v.pan) / v.zoom;
        project
            .frame()
            .origin
            .offset(f64::from(xy.x), -f64::from(xy.y))
    }
    pub fn card_position(&self, p: &Project, id: EntityId) -> Vec2 {
        let v = self.view(Space::Vision);
        let point = vision_position(p, id);
        let offset = self.preview_delta(Selection::Record(id), Space::Vision);
        v.pan + Vec2::new(point.x as f32, point.y as f32) * v.zoom + offset
    }
    pub fn card_size(&self) -> Vec2 {
        CARD * self.view(Space::Vision).zoom
    }
    pub fn preview_delta(&self, s: Selection, space: Space) -> Vec2 {
        if self
            .contour_drag
            .as_ref()
            .is_some_and(|d| d.target == s && d.space == space)
        {
            return Vec2::ZERO;
        }
        self.drag
            .filter(|d| {
                d.space == space
                    && d.vertex.is_none()
                    && (d.target == s
                        || (self.group[space as usize].contains(&d.target)
                            && self.group[space as usize].contains(&s)))
            })
            .map_or(Vec2::ZERO, |d| d.delta)
    }
    pub fn preview_world(&self, p: Point2, s: Selection, space: Space) -> Point2 {
        let shift = self.preview_delta(s, space) / self.view(space).zoom;
        p.offset(f64::from(shift.x), -f64::from(shift.y))
    }
    pub fn preview_path_vertex(
        &self,
        p: Point2,
        id: EntityId,
        index: usize,
        closing_index: Option<usize>,
        space: Space,
    ) -> Point2 {
        if self
            .contour_drag
            .as_ref()
            .is_some_and(|d| d.target == Selection::Record(id) && d.space == space)
        {
            return p;
        }
        if let Some(d) = self.drag
            && d.space == space
            && d.target == Selection::Record(id)
            && (d.vertex == Some(index)
                || closing_index.is_some_and(|last| {
                    (d.vertex == Some(0) && index == last) || (d.vertex == Some(last) && index == 0)
                }))
        {
            let shift = d.delta / self.view(space).zoom;
            return p.offset(f64::from(shift.x), -f64::from(shift.y));
        }
        self.preview_world(p, Selection::Record(id), space)
    }
    pub fn fit(&mut self, p: &Project, space: Space, size: Vec2) {
        let (lo, hi) = if space == Space::Vision {
            let list = vision_ids(p);
            if list.is_empty() {
                (Vec2::ZERO, Vec2::new(600., 300.))
            } else {
                list.into_iter().fold(
                    (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
                    |(lo, hi), id| {
                        let a = vision_position(p, id);
                        let a = Vec2::new(a.x as f32, a.y as f32);
                        (lo.min(a), hi.max(a + CARD))
                    },
                )
            }
        } else {
            let o = p.frame().origin;
            let convert = |q: Point2| Vec2::new((q.x - o.x) as f32, -(q.y - o.y) as f32);
            let mut list = p
                .shapes()
                .flat_map(|(_, s)| s.snap_points())
                .map(convert)
                .collect::<Vec<_>>();
            for (_, l) in
                source_workspace::layers(p).filter(|(_, l)| l.visible && l.overlays(p.crs()))
            {
                if let Ok(v) = l.preview()
                    && source_workspace::overlay_safe(l, p, &v)
                {
                    list.extend(
                        v.paths
                            .iter()
                            .flat_map(|r| r.points.iter().copied())
                            .map(convert),
                    );
                }
            }
            for (_, a) in p.records() {
                match a {
                    Artifact::Symbol { symbol } => {
                        let q = convert(symbol.position);
                        let r = Vec2::splat(symbol.diameter_m as f32 / 2.);
                        list.extend([q - r, q + r]);
                    }
                    Artifact::Plant { plant } if space == Space::Detail => {
                        let q = convert(plant.position);
                        let r = Vec2::splat(plant.mature_crown_m as f32 / 2.);
                        list.extend([q - r, q + r]);
                    }
                    Artifact::ConceptAsset { asset } if space == Space::Concept => {
                        list.extend(asset.footprint().into_iter().map(convert));
                    }
                    Artifact::DetailedAsset { asset } if space == Space::Detail => {
                        list.extend(asset.footprint().into_iter().map(convert));
                    }
                    Artifact::ConceptPath { path } => {
                        let half = Vec2::splat(path.width_m as f32 / 2.);
                        if let Some(Shape::Polyline { vertices }) =
                            p.get(path.axis).map(|e| &e.shape)
                        {
                            for pt in vertices {
                                let q = convert(*pt);
                                list.extend([q - half, q + half]);
                            }
                        }
                    }
                    _ => {}
                }
            }
            if list.is_empty() {
                (Vec2::new(-15., -15.), Vec2::new(15., 15.))
            } else {
                list.into_iter().fold(
                    (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
                    |(lo, hi), q| (lo.min(q), hi.max(q)),
                )
            }
        };
        let minimum = if space == Space::Vision {
            Vec2::new(280., 160.)
        } else {
            Vec2::splat(12.)
        };
        let extent = (hi - lo).max(minimum);
        let margin = if space == Space::Vision { 70. } else { 90. };
        let zoom = ((size.x - margin).max(100.) / extent.x)
            .min((size.y - margin).max(100.) / extent.y)
            .clamp(
                if space == Space::Vision { 0.25 } else { 0.4 },
                if space == Space::Vision { 1.25 } else { 60. },
            );
        self.views[space as usize] = View {
            pan: size * 0.5 - (lo + hi) * 0.5 * zoom,
            zoom,
            initialized: true,
        };
    }
    fn zoom(&mut self, space: Space, at: Vec2, amount: f32) {
        let v = &mut self.views[space as usize];
        let old = v.zoom;
        let new = (old * (amount * 0.10).exp()).clamp(
            if space == Space::Vision { 0.25 } else { 0.4 },
            if space == Space::Vision { 2.0 } else { 100. },
        );
        v.pan = at - (at - v.pan) * (new / old);
        v.zoom = new;
    }
    fn jump_note(&mut self, e: &mut Editor, id: EntityId, size: Vec2) {
        if self.editing.is_some() {
            e.status = "Сначала примените или отмените редактирование".into();
            return;
        }
        if e.doc.model.record(id).is_none() {
            return;
        }
        self.switch(e, Space::Vision, size);
        if e.doc.active != Space::Vision {
            return;
        }
        if self.scene_primary {
            self.dna_dock = true;
        }
        self.source.open = false;
        self.vision.album = false;
        self.choose(Space::Vision, Some(Selection::Record(id)));
        let p = vision_position(&e.doc.model, id);
        let board_size = dna_dock_rect(self, size).map_or(size, |r| r.size());
        let v = &mut self.views[0];
        v.initialized = true;
        v.pan = board_size * 0.5 - (Vec2::new(p.x as f32, p.y as f32) + CARD / 2.) * v.zoom;
    }
    fn cycle(&mut self, e: &mut Editor, forward: bool, size: Vec2) {
        let ids = vision_ids(&e.doc.model);
        if ids.is_empty() {
            return;
        }
        let i = self
            .choice_record(Space::Vision)
            .and_then(|id| ids.iter().position(|x| *x == id))
            .map_or(0, |i| {
                if forward {
                    (i + 1) % ids.len()
                } else {
                    (i + ids.len() - 1) % ids.len()
                }
            });
        self.jump_note(e, ids[i], size);
    }
    pub fn switch(&mut self, e: &mut Editor, space: Space, size: Vec2) {
        if e.doc.active != space {
            self.inspector_scroll = 0.;
        }
        if self.editing.is_some() {
            e.status = "Сначала примените или отмените редактирование".into();
            return;
        }
        let old = e.doc.active;
        if old == space {
            return;
        }
        if self.scene_primary
            && (!self.draft.is_empty()
                || self.drawing
                || self.contour_drag.is_some()
                || self.geometry_operation_active()
                || self.library.armed.is_some())
        {
            e.status =
                "Завершите текущую форму (Enter) или отмените (Esc), затем смените стадию".into();
            return;
        }
        self.author.pick_candidates.clear();
        self.author.pick_revision = None;
        self.author.selected = None;
        let global_selection = self.scene_selection;
        self.catalog.open = false;
        self.library.close();
        self.guided.open = false;
        self.guided.resume = None;
        self.guided.cancel_job();
        self.design.open = false;
        self.design.drag = None;
        if self.scene_primary {
            if space != Space::Vision {
                let selected = match global_selection {
                    Some(Selection::Record(id)) if space == Space::Concept => {
                        let source = match e.doc.model.record(id) {
                            Some(Artifact::Plant { plant }) => plant.source_concept,
                            Some(Artifact::Paving { paving }) => paving.source_surface,
                            Some(Artifact::GroundCover { cover }) => cover.source_surface,
                            Some(Artifact::DetailedAsset { asset }) => asset.source_concept,
                            _ => id,
                        };
                        Some(Selection::Record(source))
                    }
                    Some(Selection::Record(id)) if space == Space::Detail => {
                        // Switch only where the relationship is one-to-one. Multiple planting
                        // instances keep the source selection until an explicit actual pick.
                        let mut linked =
                            e.doc
                                .model
                                .records()
                                .iter()
                                .filter_map(|(actual, a)| match a {
                                    Artifact::Plant { plant } if plant.source_concept == id => {
                                        Some(*actual)
                                    }
                                    Artifact::Paving { paving } if paving.source_surface == id => {
                                        Some(*actual)
                                    }
                                    Artifact::GroundCover { cover }
                                        if cover.source_surface == id =>
                                    {
                                        Some(*actual)
                                    }
                                    Artifact::DetailedAsset { asset }
                                        if asset.source_concept == id =>
                                    {
                                        Some(*actual)
                                    }
                                    _ => None,
                                });
                        let first = linked.next();
                        Some(Selection::Record(if linked.next().is_none() {
                            first.unwrap_or(id)
                        } else {
                            id
                        }))
                    }
                    other => other,
                };
                self.choose(space, selected);
            }
        } else {
            if old == Space::Concept
                && space == Space::Detail
                && let Some(s) = self.selected(Space::Concept)
            {
                let chosen = match s {
                    Selection::Record(id) => e
                        .doc
                        .model
                        .asset_detail_for_concept(id)
                        .map_or(s, |(actual, _)| Selection::Record(actual)),
                    _ => s,
                };
                self.choose(space, Some(chosen));
            }
            if old == Space::Detail
                && space == Space::Concept
                && let Some(Selection::Record(id)) = self.selected(old)
            {
                let source = match e.doc.model.record(id) {
                    Some(Artifact::Plant { plant }) => Some(plant.source_concept),
                    Some(Artifact::Paving { paving }) => Some(paving.source_surface),
                    Some(Artifact::GroundCover { cover }) => Some(cover.source_surface),
                    Some(Artifact::DetailedAsset { asset }) => Some(asset.source_concept),
                    _ => None,
                };
                if let Some(id) = source {
                    self.choose(space, Some(Selection::Record(id)));
                }
            }
        }
        self.in_dna = space == Space::Vision;
        e.doc.active = space;
        self.contour_grip = None;
        self.group_mode = false;
        self.brush_revision = None;
        self.brush_preview.clear();
        self.detail_preview_world = None;
        if !self.scene_primary && space == Space::Detail && !self.navigation.is_free() {
            self.detail_focus = self.choice_record(space);
            self.detail_focus_epoch = self.detail_focus_epoch.wrapping_add(1);
        }
        self.tool = Tool::Pick;
        self.clear_drag();
        self.wire = None;
        self.draft.clear();
        self.author.clear_draft();
        self.drawing = false;
        self.cursor = None;
        if !self.views[space as usize].initialized {
            self.fit(&e.doc.model, space, size);
        }
        e.status = match space {
            Space::Vision => "Создавайте идеи, связи и листы альбома".into(),
            Space::Concept => "Рисуйте эскиз и размещайте замыслы".into(),
            Space::Detail => "Детализируйте идеи отдельными объектами".into(),
        };
    }
    pub(super) fn change(&mut self, e: &mut Editor, cmd: Command) -> Result<EntityId, String> {
        let d = e.doc.model.execute(cmd).map_err(|x| {
            eprintln!("Project edit: {x}");
            "Не удалось изменить проект: проверьте геометрию и значения".to_owned()
        })?;
        self.confirm_reload = false;
        self.design.prune(&e.doc.model);
        self.guided.prune(&e.doc.model);
        Ok(d.id)
    }
    pub(super) fn install_source(
        &mut self,
        e: &mut Editor,
        layer: project::SourceLayer,
    ) -> Result<(), String> {
        let id = self.change(e, Command::Append(Artifact::SourceLayer { layer }))?;
        self.source.selected = Some(id);
        self.source.page = source_workspace::layers(&e.doc.model)
            .count()
            .saturating_sub(3);
        self.source.data_ready = false;
        self.source.setup_open = false;
        self.source.native_page = 0;
        e.status = "Исходный слой загружен, геометрия проекта не изменена".into();
        Ok(())
    }
    fn update_source_setup(
        &mut self,
        e: &mut Editor,
        id: EntityId,
        change: impl FnOnce(
            &mut project::survey::DwgSetup,
            &project::dwg::DwgSource,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(Artifact::SourceLayer { layer }) = e.doc.model.record(id) else {
            return Err("Выберите DWG".into());
        };
        let mut layer = layer.clone();
        let dwg = layer
            .native_dwg
            .as_ref()
            .ok_or("Настройка слоёв доступна для DWG")?;
        let mut setup = layer
            .dwg_setup
            .take()
            .unwrap_or_else(|| project::survey::DwgSetup::for_dwg(dwg));
        change(&mut setup, dwg)?;
        setup.validate(dwg)?;
        layer.dwg_setup = Some(setup);
        self.change(
            e,
            Command::ReplaceRecord {
                id,
                item: Artifact::SourceLayer { layer },
            },
        )?;
        self.source.data_ready = false;
        e.status = "Настройки подложки сохранены. Оригинал и участок не изменены.".into();
        Ok(())
    }
    pub(super) fn open_editor(&mut self, e: &mut Editor, kind: TextKind) {
        if self.editing.is_some() {
            e.status = "Сначала примените или отмените редактирование".into();
            return;
        }
        self.inspector_collapsed = false;
        self.inspector_scroll = 0.;
        let buffer = match kind {
            TextKind::NewNote => String::new(),
            TextKind::NewSheet(id) => note_title(&e.doc.model, id),
            TextKind::Edit(id) => match e.doc.model.record(id) {
                Some(Artifact::Note { text }) => text.clone(),
                Some(Artifact::Sheet { title, .. }) => title.clone(),
                _ => return,
            },
            TextKind::AssetStudio(field) => self.asset_studio.value(field),
            TextKind::DetailAuthor(field) => self.detail_author.value(field),
            TextKind::LibrarySearch
            | TextKind::AssetField(..)
            | TextKind::AssetInstanceSize(..) => {
                asset_editor::initial_text(e, self, kind).unwrap_or_default()
            }
            TextKind::VisionMediaPath(_) | TextKind::SourceImport => String::new(),
            TextKind::ZoneName(id) | TextKind::ZoneDescription(id) => {
                match e.doc.model.record(id) {
                    Some(Artifact::Surface { surface }) => {
                        surface.functional.as_ref().map_or_else(String::new, |z| {
                            if matches!(kind, TextKind::ZoneName(_)) {
                                z.name.clone()
                            } else {
                                z.description.clone()
                            }
                        })
                    }
                    _ => return,
                }
            }
            TextKind::SourceExport(_) | TextKind::ScheduleExport => String::new(),
            TextKind::PathWidthNumber => {
                let width = if self.tool != Tool::Path {
                    self.selected(e.doc.active)
                        .and_then(|sel| match sel {
                            Selection::Record(id) | Selection::Geometry(id) => {
                                e.doc.model.path_design(id).map(|p| p.width)
                            }
                        })
                        .unwrap_or(self.path_width)
                } else {
                    self.path_width
                };
                format!("{width} м")
            }
            TextKind::Composition(field) => match self.composition.value(field) {
                Some(value) => value,
                None => return,
            },
            TextKind::Geometry(field) => {
                geometry_author::text_initial(self, e, field).unwrap_or_default()
            }
            TextKind::ContourCoordinate(target, grip, _) => {
                let Some(contour) = Contour::from_record(&e.doc.model, contour_id(target)) else {
                    return;
                };
                let Some(at) = contour.grip_position(grip) else {
                    return;
                };
                format!("{};{}", at.x, at.y)
            }
            TextKind::PathLabel(id) => match e.doc.model.concept_path(id) {
                Some((_, path)) => path.label.clone(),
                None => return,
            },
            TextKind::GuidedParam(param) => {
                match graph_editor::param_value(&self.guided.kind, param) {
                    Some(v) => v,
                    None => return,
                }
            }
            TextKind::GraphParam(id, param) => match e
                .doc
                .model
                .design_graph()
                .nodes
                .iter()
                .find(|n| n.id == id)
                .and_then(|n| graph_editor::param_value(&n.kind, param))
            {
                Some(v) => v,
                None => return,
            },
            TextKind::CatalogField(id, field) => match e
                .doc
                .model
                .record(id)
                .and_then(|a| catalog_editor::value(a, field))
            {
                Some(v) => v,
                None => return,
            },
            TextKind::PlantText(id, field) => match e.doc.model.record(id) {
                Some(Artifact::Plant { plant }) => match field {
                    0 => plant.species.clone(),
                    1 => plant.cultivar.clone().unwrap_or_default(),
                    _ => plant.specification.clone(),
                },
                _ => return,
            },
            TextKind::SourceAlignment(id, field) => match e.doc.model.record(id) {
                Some(Artifact::SourceLayer { layer }) => {
                    let Some(setup) = layer.dwg_setup.clone().or_else(|| {
                        layer
                            .native_dwg
                            .as_ref()
                            .map(|d| project::survey::DwgSetup::for_dwg(d))
                    }) else {
                        return;
                    };
                    match field {
                        0 => setup.offset.x,
                        1 => setup.offset.y,
                        2 => setup.rotation_deg,
                        _ => setup.elevation_offset_m,
                    }
                    .to_string()
                }
                _ => return,
            },
            TextKind::PavingNumber(id, field) => match e.doc.model.record(id) {
                Some(Artifact::Paving { paving }) => match field.get(paving) {
                    Some(n) => format!("{n}"),
                    None => return,
                },
                _ => return,
            },
        };
        self.editing = Some(TextEdit {
            kind,
            buffer,
            select_all: matches!(
                kind,
                TextKind::PavingNumber(..)
                    | TextKind::SourceExport(_)
                    | TextKind::SourceAlignment(..)
                    | TextKind::PathWidthNumber
                    | TextKind::PathLabel(..)
                    | TextKind::PlantText(..)
                    | TextKind::CatalogField(..)
                    | TextKind::GraphParam(..)
                    | TextKind::GuidedParam(..)
                    | TextKind::ContourCoordinate(..)
                    | TextKind::Geometry(..)
                    | TextKind::Composition(..)
                    | TextKind::AssetStudio(..)
                    | TextKind::DetailAuthor(..)
            ),
        });
        e.status = if matches!(kind, TextKind::PavingNumber(..)) {
            "Введите размер в мм, см или м · Enter: применить".into()
        } else if matches!(kind, TextKind::ContourCoordinate(..)) {
            "X;Y в метрах либо @dx;dy · Enter: применить".into()
        } else {
            "Введите текст · Enter: применить · Shift+Enter: новая строка".into()
        };
    }
    pub(super) fn open_geometry_text(&mut self, e: &mut Editor, f: GeometryField) {
        self.open_editor(e, TextKind::Geometry(f));
    }
    fn apply_text(&mut self, e: &mut Editor) -> Result<(), String> {
        let edit = self
            .editing
            .clone()
            .ok_or("Поле редактирования не открыто")?;
        let value = edit.buffer.trim().to_owned();
        if let TextKind::DetailAuthor(field) = edit.kind {
            detail_author::text(self, field, &value)?;
            self.editing = None;
            self.inspector_scroll = self.detail_author.text_scroll.take().unwrap_or_default();
            return Ok(());
        }
        if let TextKind::AssetStudio(field) = edit.kind {
            self.asset_studio.write(field, value)?;
            self.editing = None;
            return Ok(());
        }
        if let TextKind::Composition(field) = edit.kind {
            composition_author::text(self, e, field, &value)?;
            self.editing = None;
            self.inspector_scroll = self.composition.text_scroll.take().unwrap_or_default();
            e.status = "Параметр композиции изменён · исходники не менялись".into();
            return Ok(());
        }
        if let TextKind::Geometry(field) = edit.kind {
            geometry_author::apply_text(self, e, field, &value)?;
            self.editing = None;
            return Ok(());
        }
        if asset_editor::apply_text(e, self, edit.kind, &value)? {
            self.editing = None;
            return Ok(());
        }
        if value.is_empty()
            && !matches!(
                edit.kind,
                TextKind::PlantText(_, 1) | TextKind::ZoneDescription(_)
            )
            && !matches!(edit.kind,TextKind::CatalogField(_,f) if f.optional())
        {
            return Err("Введите текст или значение".into());
        }
        if let TextKind::VisionMediaPath(id) = edit.kind {
            self.vision.import(id, value);
            self.editing = None;
            e.status = "Читаем фото…".into();
            return Ok(());
        }
        if let TextKind::ZoneName(id) | TextKind::ZoneDescription(id) = edit.kind {
            let Some(Artifact::Surface { surface }) = e.doc.model.record(id) else {
                return Err("Зона не найдена".into());
            };
            let Some(mut info) = surface.functional.clone() else {
                return Err("Сначала выберите назначение зоны".into());
            };
            if matches!(edit.kind, TextKind::ZoneName(_)) {
                info.name = value;
            } else {
                info.description = value;
            }
            e.doc
                .model
                .set_functional_zone(id, Some(info))
                .map_err(|err| operation_error("Не удалось изменить зону", err))?;
            self.editing = None;
            return Ok(());
        }
        if matches!(
            edit.kind,
            TextKind::SourceImport | TextKind::SourceExport(_)
        ) {
            match edit.kind {
                TextKind::SourceImport => {
                    if e.native {
                        if self.source.job_active {
                            return Err("Дождитесь завершения операции или отмените её".into());
                        }
                        self.catalog = catalog_editor::State::default();
                        self.source.job_epoch = self.source.job_epoch.wrapping_add(1);
                        self.source.job_active = true;
                        self.source.request = Some(source_workspace::Request::Import {
                            path: value,
                            kind: self.source.kind,
                            coordinates: self.source.coordinates,
                        });
                        e.status = "Читаю исходный файл в фоне…".into();
                    } else {
                        let layer = source_workspace::import_path(
                            &value,
                            self.source.kind,
                            self.source.coordinates,
                            e.doc.model.crs(),
                        )?;
                        self.install_source(e, layer)?;
                    }
                }
                TextKind::SourceExport(id) => {
                    let Some(Artifact::SourceLayer { layer }) = e.doc.model.record(id) else {
                        return Err("Выберите исходный слой".into());
                    };
                    source_workspace::export_path(&value, layer)?;
                    e.status = format!("Исходный {} выгружен без изменений", layer.format());
                }
                _ => unreachable!(),
            }
            self.editing = None;
            return Ok(());
        }
        if let TextKind::ContourCoordinate(target, grip, revision) = edit.kind {
            if revision != e.doc.model.revision() || self.contour_grip != Some((target, grip)) {
                return Err("Контур изменился · отмените ввод и выберите ручку снова".into());
            }
            let contour =
                Contour::from_record(&e.doc.model, contour_id(target)).ok_or("Контур не найден")?;
            let base = contour.grip_position(grip).ok_or("Нет выбранной ручки")?;
            let at = crate::cad::precision::coordinate(&value, base)?;
            let change = match grip.kind {
                GripKind::Vertex => ContourEdit::MoveVertex {
                    index: grip.index,
                    at,
                },
                GripKind::Edge => ContourEdit::MoveEdge {
                    edge: grip.index,
                    delta: Point2::new(at.x - base.x, at.y - base.y),
                },
            };
            self.commit_contour(e, &contour, change)?;
            self.editing = None;
            e.status = "Точные координаты сохранены · одна команда".into();
            return Ok(());
        }
        if edit.kind == TextKind::PathWidthNumber {
            let input = if value.chars().any(char::is_alphabetic) {
                value
            } else {
                format!("{value} м")
            };
            let width = paving_edit::parse_mm(&input)? / 1000.;
            if !(0.5..=20.).contains(&width) {
                return Err("Ширина дорожки от 0,5 до 20 м".into());
            }
            let selected = self.selected(e.doc.active).map(|sel| match sel {
                Selection::Record(id) | Selection::Geometry(id) => id,
            });
            if self.tool != Tool::Path
                && let Some(id) = selected
                && e.doc.model.path_design(id).is_some()
            {
                let result = if e.doc.model.concept_path(id).is_some() {
                    e.doc.model.set_concept_path_width(id, width)
                } else {
                    e.doc.model.set_site_path_width(id, width)
                };
                result.map_err(|x| operation_error("Ширина не изменена", x))?;
            } else {
                self.path_width = width;
                self.author.error = None;
            }
            self.editing = None;
            self.confirm_reload = false;
            e.status = "Точная ширина сохранена".into();
            return Ok(());
        }
        if let TextKind::PathLabel(id) = edit.kind {
            let (record, path) = e.doc.model.concept_path(id).ok_or("Дорожка не найдена")?;
            let mut path = path.clone();
            path.label = value;
            self.change(
                e,
                Command::ReplaceRecord {
                    id: record,
                    item: Artifact::ConceptPath { path },
                },
            )?;
            self.editing = None;
            e.status = "Название дорожки сохранено".into();
            return Ok(());
        }
        if let TextKind::GuidedParam(param) = edit.kind {
            self.guided.set_param(&e.doc.model, param, &value)?;
            self.editing = None;
            e.status = "Параметр композиции изменён · объекты не меняются до применения".into();
            return Ok(());
        }
        if let TextKind::GraphParam(id, param) = edit.kind {
            let mut g = e.doc.model.design_graph().clone();
            let kind = g
                .nodes
                .iter()
                .find(|n| n.id == id)
                .ok_or("Узел не найден")?
                .kind
                .clone();
            g.set_kind(id, graph_editor::set_param(&kind, param, &value)?)?;
            self.commit_design(e, g)?;
            self.editing = None;
            e.status = "Параметр графа записан; выполните новый предпросмотр".into();
            return Ok(());
        }
        if let TextKind::CatalogField(id, field) = edit.kind {
            let a = e.doc.model.record(id).ok_or("Карточка не найдена")?;
            let next = catalog_editor::set_field(a, field, &value)?;
            self.change(e, Command::ReplaceRecord { id, item: next })?;
            self.editing = None;
            e.status = "Версия карточки сохранена; размещённые объекты не изменены".into();
            return Ok(());
        }
        if let TextKind::PlantText(id, field) = edit.kind {
            let Some(Artifact::Plant { plant }) = e.doc.model.record(id) else {
                return Err("Растение не найдено".into());
            };
            let mut plant = plant.clone();
            match field {
                0 => plant.species = value,
                1 => plant.cultivar = (!value.is_empty()).then_some(value),
                _ => plant.specification = value,
            };
            self.change(
                e,
                Command::ReplaceRecord {
                    id,
                    item: Artifact::Plant { plant },
                },
            )?;
            self.editing = None;
            e.status = "Характеристики растения сохранены; модель и связь не изменены".into();
            return Ok(());
        }
        if edit.kind == TextKind::ScheduleExport {
            let schedule = documentation::DetailSchedule::from_project(&e.doc.model)?;
            schedule.write_csv(std::path::Path::new(&value))?;
            e.status = format!(
                "Ведомость сохранена: {} растений, {} покрытий; предложения не учтены.",
                schedule.plants, schedule.paving_objects
            );
            self.editing = None;
            return Ok(());
        }
        if let TextKind::SourceAlignment(id, field) = edit.kind {
            let number = value
                .replace(',', ".")
                .parse::<f64>()
                .map_err(|_| "Введите число")?;
            self.update_source_setup(e, id, |setup, _| {
                match field {
                    0 => setup.offset.x = number,
                    1 => setup.offset.y = number,
                    2 => setup.rotation_deg = number,
                    _ => setup.elevation_offset_m = number,
                };
                Ok(())
            })?;
            self.editing = None;
            return Ok(());
        }
        if let TextKind::PavingNumber(id, field) = edit.kind {
            self.edit_paving(
                e,
                id,
                PavingEdit::Set(field, paving_edit::parse_mm(&value)?),
            )?;
            self.editing = None;
            return Ok(());
        }
        let cmd = match edit.kind {
            TextKind::NewNote => Command::Append(Artifact::Note { text: value }),
            TextKind::NewSheet(note) => Command::Append(Artifact::Sheet { note, title: value }),
            TextKind::PavingNumber(..)
            | TextKind::SourceImport
            | TextKind::SourceExport(_)
            | TextKind::SourceAlignment(..)
            | TextKind::ScheduleExport
            | TextKind::PathWidthNumber
            | TextKind::PathLabel(..)
            | TextKind::PlantText(..)
            | TextKind::CatalogField(..)
            | TextKind::GraphParam(..)
            | TextKind::GuidedParam(..)
            | TextKind::LibrarySearch
            | TextKind::AssetField(..)
            | TextKind::AssetInstanceSize(..)
            | TextKind::VisionMediaPath(_)
            | TextKind::ZoneName(_)
            | TextKind::ZoneDescription(_)
            | TextKind::ContourCoordinate(..)
            | TextKind::Geometry(..)
            | TextKind::Composition(..)
            | TextKind::AssetStudio(..)
            | TextKind::DetailAuthor(..) => {
                unreachable!("handled above")
            }
            TextKind::Edit(id) => {
                let item = match e.doc.model.record(id) {
                    Some(Artifact::Note { .. }) => Artifact::Note { text: value },
                    Some(Artifact::Sheet { note, .. }) => Artifact::Sheet {
                        note: *note,
                        title: value,
                    },
                    _ => return Err("Карточка не найдена".into()),
                };
                Command::ReplaceRecord { id, item }
            }
        };
        let id = self.change(e, cmd)?;
        self.editing = None;
        self.choose(Space::Vision, Some(Selection::Record(id)));
        e.status = "Карточка сохранена в истории проекта".into();
        Ok(())
    }
    fn link(
        &mut self,
        e: &mut Editor,
        from: EntityId,
        to: EntityId,
        remove: bool,
    ) -> Result<(), String> {
        let link = VisionLink { from, to };
        let mut layout = e.doc.model.vision().clone();
        let existing = layout.links.iter().position(|l| *l == link);
        if from == to {
            return Err("Соедините две разные идеи".into());
        }
        if let Some(i) = existing {
            if remove {
                layout.links.remove(i);
            } else {
                return Err("Эти идеи уже связаны".into());
            }
        } else if remove {
            return Err("Связь не найдена".into());
        } else {
            layout.links.push(link);
            layout.links.sort_unstable();
        }
        self.change(e, Command::SetVision(Box::new(layout)))?;
        e.status = if remove {
            "Связь удалена".into()
        } else {
            "Идеи связаны".into()
        };
        Ok(())
    }
    fn pick_guided(&self, p: &Project, at: Vec2) -> Option<EntityId> {
        let world = self.world(p, Space::Concept, at);
        let aperture = 9. / f64::from(self.view(Space::Concept).zoom);
        match self.guided.pick? {
            GuidedPick::Guide => p
                .concept_paths()
                .filter_map(|(id, path)| {
                    let Shape::Polyline { vertices } = &p.get(path.axis)?.shape else {
                        return None;
                    };
                    let d = vertices
                        .windows(2)
                        .map(|q| geometry::closest_on_segment(world, q[0], q[1]).distance(world))
                        .min_by(f64::total_cmp)?;
                    (d <= path.width_m / 2. + aperture).then_some((id, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(id, _)| id),
            GuidedPick::Boundary | GuidedPick::Obstacle => p
                .records()
                .iter()
                .filter_map(|(id, item)| {
                    let Artifact::Surface { surface } = item else {
                        return None;
                    };
                    if self.guided.pick == Some(GuidedPick::Obstacle)
                        && self.guided.boundary == Some(*id)
                    {
                        return None;
                    }
                    let Shape::Polygon { vertices } = &p.get(surface.boundary)?.shape else {
                        return None;
                    };
                    let d = vertices
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            geometry::closest_on_segment(
                                world,
                                *v,
                                vertices[(i + 1) % vertices.len()],
                            )
                            .distance(world)
                        })
                        .min_by(f64::total_cmp)?;
                    let area = p.get(surface.boundary)?.shape.area()?;
                    if d <= aperture {
                        Some((*id, 0_f64, d))
                    } else if spatial::contains_polygon(vertices, world) {
                        Some((*id, 1_f64, area))
                    } else {
                        None
                    }
                })
                .min_by(|a, b| {
                    a.1.total_cmp(&b.1)
                        .then(a.2.total_cmp(&b.2))
                        .then(a.0.cmp(&b.0))
                })
                .map(|v| v.0),
        }
    }
    fn edit_guided(&mut self, e: &mut Editor, edit: GuidedEdit, size: Vec2) -> Result<(), String> {
        use guided_editor::Edit as G;
        use project::design_graph::GraphNodeKind as K;
        if e.doc.active != Space::Concept {
            return Err("Генерация находится в рабочем пространстве «Концепция»".into());
        }
        match edit {
            G::Open => {
                if self.drawing || !self.draft.is_empty() {
                    return Err("Завершите текущий контур или нажмите Esc".into());
                }
                let selected = self.choice_record(Space::Concept);
                self.guided.show(&e.doc.model, selected);
                self.design.open = false;
                self.catalog.open = false;
                self.planting_open = false;
                if !self.scene_primary {
                    self.detail_3d = false;
                }
                self.tool = Tool::Pick;
                self.inspector_collapsed = false;
                self.inspector_scroll = 0.;
                e.status = "Выберите область и узор. Предпросмотр не изменяет проект".into();
            }
            G::Close => {
                self.guided.open = false;
                self.guided.pick = None;
                self.guided.cancel_job();
                self.guided.resume = None;
                e.status = "Генерация закрыта · незавершённый предпросмотр отброшен".into();
            }
            G::New => {
                self.guided.new_recipe();
                e.status = "Новый независимый набор · прежние объекты сохранены".into();
            }
            G::Mode(m) => {
                self.guided.set_mode(m);
                self.inspector_scroll = 0.;
                e.status = "Выберите пресет композиции".into();
            }
            G::Pick(p) => {
                self.guided.pick = Some(p);
                self.guided.cancel_job();
                e.status = match p {
                    GuidedPick::Boundary => "Кликните замкнутый контур на плане",
                    GuidedPick::Guide => "Кликните дорожку-направляющую на плане",
                    GuidedPick::Obstacle => "Кликните отдельный запретный контур",
                }
                .into();
            }
            G::Draw(p) => {
                self.guided.cancel_job();
                self.guided.resume = Some(p);
                self.guided.open = false;
                self.apply(
                    e,
                    Action::Tool(if p == GuidedPick::Guide {
                        Tool::Path
                    } else {
                        Tool::Area
                    }),
                    size,
                )?;
                e.status = if p == GuidedPick::Guide {
                    "Нарисуйте дорожку-направляющую · Готово/Enter"
                } else {
                    "Нарисуйте замкнутую область · Готово/Enter"
                }
                .into();
            }
            G::UseSite => {
                let site = e
                    .doc
                    .model
                    .site()
                    .ok_or("Сначала импортируйте границы участка")?;
                let Shape::Polygon { vertices } = &e
                    .doc
                    .model
                    .get(site.boundary)
                    .ok_or("Контур участка не найден")?
                    .shape
                else {
                    return Err("Нет замкнутой границы участка".into());
                };
                let vertices = vertices.clone();
                let note = self.note(&e.doc.model);
                self.change(
                    e,
                    Command::CreateConceptSurface(SurfaceDraft {
                        vertices,
                        label: "Область генерации участка".into(),
                        note,
                        tint: [105, 130, 105],
                        texture_ref: None,
                    }),
                )?;
                let id = e.doc.model.records().last().ok_or("Область не создана")?.0;
                self.guided.pick = Some(GuidedPick::Boundary);
                self.guided.choose(&e.doc.model, id)?;
                self.choose(Space::Concept, Some(Selection::Record(id)));
                e.status="Создан редактируемый замысел по границе участка · исходная граница не изменена".into();
            }
            G::ClearObstacle => self.guided.clear_obstacle(),
            G::Zone(pattern) => {
                let K::ZonePattern { options, .. } = &self.guided.kind else {
                    return Err("Выберите зоны".into());
                };
                self.guided.change_kind(
                    &e.doc.model,
                    K::ZonePattern {
                        pattern,
                        options: options.clone(),
                    },
                )?;
            }
            G::Path(pattern) => {
                let K::PathPattern {
                    options,
                    width_m,
                    safe_boundary,
                    ..
                } = &self.guided.kind
                else {
                    return Err("Выберите дорожки".into());
                };
                self.guided.change_kind(
                    &e.doc.model,
                    K::PathPattern {
                        pattern,
                        options: options.clone(),
                        width_m: *width_m,
                        safe_boundary: *safe_boundary,
                    },
                )?;
            }
            G::Flow(preset) => {
                let k = graph_editor::set_flow_preset(&self.guided.kind, preset)?;
                self.guided.change_kind(&e.doc.model, k)?;
            }
            G::Safe(value) => {
                let K::PathPattern {
                    pattern,
                    options,
                    width_m,
                    ..
                } = &self.guided.kind
                else {
                    return Err("Выберите дорожки".into());
                };
                self.guided.change_kind(
                    &e.doc.model,
                    K::PathPattern {
                        pattern: *pattern,
                        options: options.clone(),
                        width_m: *width_m,
                        safe_boundary: value,
                    },
                )?;
            }
            G::Parameter(param) => self.open_editor(e, TextKind::GuidedParam(param)),
            G::Nudge(param, d) => self.guided.nudge(&e.doc.model, param, d)?,
            G::Variant => {
                self.guided.variant(&e.doc.model)?;
                e.status = "Новый воспроизводимый вариант · примените явно".into();
            }
            G::Preview => {
                self.guided.refresh(&e.doc.model)?;
                e.status = "Вычисление настоящей геометрии в фоне…".into();
            }
            G::Apply => {
                self.guided.apply(&e.doc.model)?;
                e.status = "Проверка и применение композиции в фоне…".into();
            }
            G::ClearPreview => {
                self.guided.cancel_job();
                e.status = "Предпросмотр отменён · проект не изменён".into();
            }
            G::Load(id) => {
                self.guided.load(&e.doc.model, id)?;
                self.inspector_scroll = 0.;
                e.status = "Загружен существующий набор · сохранены его ID".into();
            }
            G::Advanced => {
                let id = self.guided.existing.ok_or("Сначала примените композицию")?;
                self.guided.open = false;
                self.guided.cancel_job();
                self.design.open = true;
                self.design.plan = false;
                self.design.select(e.doc.model.design_graph(), id);
                self.design.fit(e.doc.model.design_graph(), size);
                e.status = "Расширенный граф той же композиции".into();
            }
        }
        Ok(())
    }
    fn place_symbol(
        &mut self,
        e: &mut Editor,
        kind: ConceptKind,
        at: Point2,
    ) -> Result<(), String> {
        let (label, diameter) = match kind {
            ConceptKind::Tree => ("Дерево", 5.),
            ConceptKind::Shrub => ("Куст", 2.),
            ConceptKind::PlantingMass => ("Посадочный массив", 8.),
        };
        let note = self.note(&e.doc.model);
        let id = self.change(
            e,
            Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind,
                    label: label.into(),
                    position: at,
                    diameter_m: diameter,
                    note,
                },
            }),
        )?;
        self.choose(Space::Concept, Some(Selection::Record(id)));
        e.status = "Замысел размещён · перемещайте мышью".into();
        Ok(())
    }
    fn finish_draft(&mut self, e: &mut Editor) -> Result<(), String> {
        if geometry_author::enabled(self, e)
            && matches!(self.tool, Tool::Path | Tool::Area | Tool::Mask)
        {
            return geometry_author::finish(self, e);
        }
        if !matches!(
            self.tool,
            Tool::Path | Tool::Area | Tool::Mask | Tool::Sketch
        ) {
            return Err("Текущий инструмент не создаёт контур".into());
        }
        let points = self.draft.clone();
        if self.scene_visible(e.doc.active)
            && let Some(site) = e.doc.model.site()
        {
            let tin = site.terrain.build().map_err(|err| {
                format!("Рельеф недоступен: {}", contour_edit::terrain_reason(err))
            })?;
            if points.iter().any(|&p| tin.sample(p).is_none()) {
                return Err("Контур выходит за пределы рельефа".into());
            }
            if self.tool == Tool::Path {
                let tris = terrain::native_path_triangles(&terrain::PathDesign {
                    axis: points.clone(),
                    width: self.path_width,
                })
                .map_err(|err| {
                    format!(
                        "Полоса дорожки некорректна: {}",
                        contour_edit::terrain_reason(err)
                    )
                })?;
                if tris.iter().flatten().any(|&p| tin.sample(p).is_none()) {
                    return Err("Полоса дорожки выходит за границу рельефа".into());
                }
            }
        }
        let id = if self.tool == Tool::Path {
            if e.doc.model.site().is_some() && !e.native && self.guided.resume.is_none() {
                let id = e
                    .doc
                    .model
                    .add_site_path(points, self.path_width)
                    .map_err(|x| operation_error("Дорожка не создана", x))?
                    .id;
                self.choose(Space::Concept, Some(Selection::Geometry(id)));
                id
            } else {
                let id = e
                    .doc
                    .model
                    .add_concept_path(project::ConceptPathDraft {
                        points,
                        width_m: self.path_width,
                        label: "Дорожка".into(),
                    })
                    .map_err(|x| operation_error("Дорожка не создана", x))?
                    .id;
                self.choose(Space::Concept, Some(Selection::Record(id)));
                id
            }
        } else if matches!(self.tool, Tool::Area | Tool::Mask) {
            let mask = self.tool == Tool::Mask;
            let note = self.note(&e.doc.model);
            self.change(
                e,
                Command::CreateConceptSurface(SurfaceDraft {
                    vertices: points,
                    label: match self.guided.resume {
                        Some(GuidedPick::Boundary) => "Область генерации".into(),
                        Some(GuidedPick::Obstacle) => "Запретная область".into(),
                        _ if mask => "Посадочная область".into(),
                        _ => "Эскиз покрытия".into(),
                    },
                    note,
                    tint: if mask { [80, 135, 86] } else { [165, 150, 115] },
                    texture_ref: None,
                }),
            )?;
            let id = e
                .doc
                .model
                .records()
                .last()
                .ok_or("Контур покрытия не найден")?
                .0;
            self.choose(Space::Concept, Some(Selection::Record(id)));
            if mask {
                self.planting_open = e.doc.model.site().is_some();
                self.tool = Tool::Pick;
            }
            id
        } else {
            let id = self.change(e, Command::Add(Shape::Polyline { vertices: points }))?;
            self.choose(Space::Concept, Some(Selection::Geometry(id)));
            id
        };
        self.draft.clear();
        self.author.clear_draft();
        self.drawing = false;
        if self.tool == Tool::Path {
            self.tool = Tool::Pick;
            e.status = if e.doc.model.site().is_some() {
                "Дорожка сохранена, следует проектному рельефу"
            } else {
                "Дорожка сохранена · плоская отметка без съёмки"
            }
            .into();
        } else {
            e.status = format!("Эскиз сохранён одним действием (№{id})");
        }
        Ok(())
    }
    pub(super) fn source(&self, e: &Editor) -> Option<EntityId> {
        let record = self
            .choice_record(e.doc.active)
            .or_else(|| self.choice_record(Space::Concept))?;
        match e.doc.model.record(record) {
            Some(Artifact::Symbol { .. } | Artifact::Surface { .. }) => Some(record),
            Some(Artifact::Plant { plant }) => Some(plant.source_concept),
            Some(Artifact::Paving { paving }) => Some(paving.source_surface),
            Some(Artifact::GroundCover { cover }) => Some(cover.source_surface),
            _ => None,
        }
    }
    fn detail_birch(&mut self, e: &mut Editor, size: Vec2) -> Result<(), String> {
        let source = self.source(e).ok_or("Сначала выберите условное дерево")?;
        let Some(Artifact::Symbol { symbol }) = e.doc.model.record(source) else {
            return Err("Выберите условное дерево".into());
        };
        if symbol.kind == ConceptKind::Shrub {
            return Err("Этот тип детализации — берёза, не куст".into());
        }
        let position = symbol.position;
        let plant = DetailedPlant {
            source_concept: source,
            position,
            species: "Betula pendula".into(),
            cultivar: None,
            model_key: "grove/birch/procedural".into(),
            planting_height_m: 2.5,
            planting_crown_m: 1.2,
            mature_height_m: 12.,
            mature_crown_m: 5.,
            growth_years: 15,
            specification: "Эскизные габариты; уточните параметры посадочного материала".into(),
            associated_material: Some("Mulch".into()),
        };
        let id = self.change(e, Command::Append(Artifact::Plant { plant }))?;
        self.switch(e, Space::Detail, size);
        self.choose(Space::Detail, Some(Selection::Record(id)));
        self.choose(Space::Concept, Some(Selection::Record(source)));
        e.status = "Берёза добавлена отдельно; концепция сохранена".into();
        Ok(())
    }
    fn detail_paving(&mut self, e: &mut Editor, size: Vec2) -> Result<(), String> {
        let source = self.source(e).ok_or("Выберите эскиз покрытия")?;
        let draft = PavingDraft {
            source_surface: source,
            kind: PavingKind::UnitPaving,
            material: "Stone pavers".into(),
            format_mm: [200., 100.],
            pattern: "Running bond".into(),
            thickness_mm: 60.,
            layers: vec![
                AssemblyLayer {
                    material: "Bedding".into(),
                    thickness_mm: 30.,
                },
                AssemblyLayer {
                    material: "Base".into(),
                    thickness_mm: 150.,
                },
            ],
            specification: "Эскиз конструкции; инженерный расчёт не выполнен".into(),
        };
        self.change(e, Command::CreateDetailedPaving(draft))?;
        let id = e
            .doc
            .model
            .records()
            .last()
            .ok_or("Детальное покрытие не найдено")?
            .0;
        self.switch(e, Space::Detail, size);
        self.choose(Space::Detail, Some(Selection::Record(id)));
        self.choose(Space::Concept, Some(Selection::Record(source)));
        e.status = "Покрытие создано с отдельным контуром и эскизной конструкцией".into();
        Ok(())
    }
    fn adjust_plant(
        &mut self,
        e: &mut Editor,
        field: PlantField,
        delta: f64,
    ) -> Result<(), String> {
        let mut ids = self.group_ids(Space::Detail);
        if ids.len() < 2 {
            ids = vec![
                self.choice_record(Space::Detail)
                    .ok_or("Выберите растение")?,
            ];
        }
        let mut commands = Vec::new();
        for id in ids {
            let Some(Artifact::Plant { plant }) = e.doc.model.record(id) else {
                return Err("Выберите детальное растение".into());
            };
            let mut plant = plant.clone();
            match field {
                PlantField::PlantingHeight => {
                    plant.planting_height_m =
                        (plant.planting_height_m + delta).clamp(0.1, plant.mature_height_m)
                }
                PlantField::PlantingCrown => {
                    plant.planting_crown_m =
                        (plant.planting_crown_m + delta).clamp(0.1, plant.mature_crown_m)
                }
                PlantField::MatureHeight => {
                    plant.mature_height_m =
                        (plant.mature_height_m + delta).max(plant.planting_height_m)
                }
                PlantField::MatureCrown => {
                    plant.mature_crown_m =
                        (plant.mature_crown_m + delta).max(plant.planting_crown_m)
                }
                PlantField::Growth => {
                    plant.growth_years =
                        (i32::from(plant.growth_years) + delta as i32).clamp(1, 500) as u16
                }
            };
            commands.push(Command::ReplaceRecord {
                id,
                item: Artifact::Plant { plant },
            });
        }
        self.change(e, Command::Batch(commands))?;
        e.status = "Параметры выбранных растений обновлены".into();
        Ok(())
    }
    fn commit_design(
        &mut self,
        e: &mut Editor,
        g: project::design_graph::DesignGraph,
    ) -> Result<(), String> {
        e.doc
            .model
            .set_design_graph(g)
            .map_err(|x| operation_error("Граф не изменён", x))?;
        self.design.prune(&e.doc.model);
        self.design.preview = None;
        self.confirm_reload = false;
        Ok(())
    }
    fn edit_design(
        &mut self,
        e: &mut Editor,
        action: DesignEdit,
        size: Vec2,
    ) -> Result<(), String> {
        match action {
            DesignEdit::Toggle => {
                if !self.design.open
                    && (self.drawing
                        || !self.draft.is_empty()
                        || !self.brush_preview.is_empty()
                        || self.contour_drag.is_some()
                        || self.geometry_operation_active())
                {
                    return Err(
                        "Сначала завершите форму (Enter) или отмените (Esc), затем откройте граф"
                            .into(),
                    );
                }
                if !self.design.open {
                    self.guided.open = false;
                    self.guided.cancel_job();
                }
                if self.design.open {
                    self.design.open = false;
                    self.design.drag = None;
                    self.design.pending = None;
                } else {
                    self.switch(e, Space::Concept, size);
                    if e.doc.active != Space::Concept {
                        return Ok(());
                    }
                    self.tool = Tool::Pick;
                    self.group_mode = false;
                    self.catalog.open = false;
                    self.design.prune(&e.doc.model);
                    self.design.open = true;
                    self.inspector_collapsed = false;
                    self.inspector_scroll = 0.;
                    self.design.plan = false;
                    self.design.fit(e.doc.model.design_graph(), size);
                    e.status = "Граф проекта · выход → вход, перетаскивайте карточки".into();
                }
            }
            DesignEdit::Plan(plan) => {
                self.design.plan = plan;
                self.design.drag = None;
                self.tool = Tool::Pick;
                if plan {
                    self.fit(&e.doc.model, Space::Concept, size);
                }
            }
            DesignEdit::Fit => {
                if self.design.plan {
                    self.fit(&e.doc.model, Space::Concept, size);
                } else {
                    self.design.fit(e.doc.model.design_graph(), size);
                }
            }
            DesignEdit::AddPalette(on) => {
                self.design.adding = on;
                if on {
                    self.design.preview = None;
                    self.design.pending = None;
                }
                self.design.picker = None;
                self.design.pattern_gallery = false;
                self.design.plan = false;
            }
            DesignEdit::Add(t) => {
                let mut g = e.doc.model.design_graph().clone();
                let selected = match self.selected(Space::Concept) {
                    Some(Selection::Record(id) | Selection::Geometry(id)) => Some(id),
                    None => None,
                };
                let id =
                    g.add_node(t.kind(selected, &e.doc.model), self.design.add_position(&g))?;
                self.commit_design(e, g)?;
                self.design.select(e.doc.model.design_graph(), id);
                self.design.plan = false;
                self.design.fit(e.doc.model.design_graph(), size);
                e.status = format!(
                    "Добавлен узел «{}» · соедините типизированные порты",
                    t.label()
                );
            }
            DesignEdit::Select(id) => self.design.select(e.doc.model.design_graph(), id),
            DesignEdit::Output(id) => {
                let n = e
                    .doc
                    .model
                    .design_graph()
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .ok_or("Узел не найден")?;
                self.design.pending = if self.design.pending == Some(id) {
                    None
                } else {
                    Some(id)
                };
                e.status = if self.design.pending.is_some() {
                    format!(
                        "Выход: {} · нажмите совместимый вход",
                        graph_editor::port_label(n.kind.output())
                    )
                } else {
                    "Выбор выхода отменён".into()
                };
            }
            DesignEdit::Input(target, slot) => {
                let source = self
                    .design
                    .pending
                    .ok_or("Сначала нажмите выход другого узла")?;
                let mut g = e.doc.model.design_graph().clone();
                g.connect(target, slot, source)
                    .map_err(|x| format!("Связь отклонена: {x}"))?;
                self.commit_design(e, g)?;
                self.design.pending = None;
                self.design.select(e.doc.model.design_graph(), target);
                e.status =
                    "Порты соединены; прежняя связь на этом входе заменена одним действием".into();
            }
            DesignEdit::Disconnect(target, slot) => {
                let mut g = e.doc.model.design_graph().clone();
                g.disconnect(target, slot)?;
                self.commit_design(e, g)?;
                self.design.pending = None;
                e.status = "Связь разорвана; объекты проекта без изменений".into();
            }
            DesignEdit::Delete => {
                let id = self.design.selected.ok_or("Выберите узел")?;
                let mut g = e.doc.model.design_graph().clone();
                g.remove_node(id)?;
                self.commit_design(e, g)?;
                e.status = "Узел удалён · размещённые объекты не изменены".into();
            }
            DesignEdit::Duplicate => {
                let id = self.design.selected.ok_or("Выберите узел")?;
                let mut g = e.doc.model.design_graph().clone();
                let n = g
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .ok_or("Узел не найден")?
                    .clone();
                let new = g.add_node(n.kind, [n.position[0] + 34., n.position[1] + 45.])?;
                self.commit_design(e, g)?;
                self.design.select(e.doc.model.design_graph(), new);
                self.design.fit(e.doc.model.design_graph(), size);
                e.status = "Скопированы параметры узла; связи не скопированы".into();
            }
            DesignEdit::Parameter(param) => {
                let id = self.design.selected.ok_or("Выберите узел")?;
                self.open_editor(e, TextKind::GraphParam(id, param));
            }
            DesignEdit::PatternGallery(open) => {
                let id = self.design.selected.ok_or("Выберите узел узора")?;
                let node = e
                    .doc
                    .model
                    .design_graph()
                    .node(id)
                    .ok_or("Узел не найден")?;
                if graph_editor::pattern_label(&node.kind).is_none()
                    && !matches!(
                        node.kind,
                        project::design_graph::GraphNodeKind::FlowField { .. }
                    )
                {
                    return Err("Выберите узел узора или биопотока".into());
                }
                self.design.pattern_gallery = open;
                self.design.picker = None;
                self.design.preview = None;
                self.design.plan = false;
            }
            DesignEdit::ZoneAlgorithm(pattern) => {
                let id = self.design.selected.ok_or("Выберите узел зон")?;
                let mut g = e.doc.model.design_graph().clone();
                let Some(project::design_graph::GraphNodeKind::ZonePattern { options, .. }) =
                    g.node(id).map(|n| &n.kind)
                else {
                    return Err("Выберите узел зон".into());
                };
                let kind = project::design_graph::GraphNodeKind::ZonePattern {
                    pattern,
                    options: options.clone(),
                };
                if g.node(id).is_some_and(|n| n.kind == kind) {
                    self.design.pattern_gallery = false;
                    return Ok(());
                }
                g.set_kind(id, kind)?;
                self.commit_design(e, g)?;
                self.design.pattern_gallery = false;
                e.status = "Алгоритм зон выбран · объекты изменятся только после применения".into();
            }
            DesignEdit::PathAlgorithm(pattern) => {
                let id = self.design.selected.ok_or("Выберите узел дорожек")?;
                let mut g = e.doc.model.design_graph().clone();
                let Some(project::design_graph::GraphNodeKind::PathPattern {
                    options,
                    width_m,
                    safe_boundary,
                    ..
                }) = g.node(id).map(|n| &n.kind)
                else {
                    return Err("Выберите узел дорожек".into());
                };
                let kind = project::design_graph::GraphNodeKind::PathPattern {
                    pattern,
                    options: options.clone(),
                    width_m: *width_m,
                    safe_boundary: *safe_boundary,
                };
                if g.node(id).is_some_and(|n| n.kind == kind) {
                    self.design.pattern_gallery = false;
                    return Ok(());
                }
                g.set_kind(id, kind)?;
                self.commit_design(e, g)?;
                self.design.pattern_gallery = false;
                e.status =
                    "Алгоритм дорожек выбран · объекты изменятся только после применения".into();
            }
            DesignEdit::FlowPreset(preset) => {
                let id = self.design.selected.ok_or("Выберите узел биопотока")?;
                let mut g = e.doc.model.design_graph().clone();
                let kind = graph_editor::set_flow_preset(
                    &g.node(id).ok_or("Узел не найден")?.kind,
                    preset,
                )?;
                if g.node(id).is_some_and(|n| n.kind == kind) {
                    self.design.pattern_gallery = false;
                    return Ok(());
                }
                g.set_kind(id, kind)?;
                self.commit_design(e, g)?;
                self.design.pattern_gallery = false;
                e.status = "Сценарий биопотока выбран · рассчитайте общий предпросмотр".into();
            }
            DesignEdit::FlowVariant => {
                let id = self.design.selected.ok_or("Выберите узел биопотока")?;
                let mut g = e.doc.model.design_graph().clone();
                let kind = graph_editor::flow_variant(&g.node(id).ok_or("Узел не найден")?.kind)?;
                g.set_kind(id, kind)?;
                self.commit_design(e, g)?;
                e.status = "Новое зерно сохранено · прежние объекты не изменились".into();
            }
            DesignEdit::BoundarySetback(enabled) => {
                let id = self.design.selected.ok_or("Выберите узел дорожек")?;
                let mut g = e.doc.model.design_graph().clone();
                let Some(mut kind) = g.node(id).map(|n| n.kind.clone()) else {
                    return Err("Узел не найден".into());
                };
                let project::design_graph::GraphNodeKind::PathPattern { safe_boundary, .. } =
                    &mut kind
                else {
                    return Err("Выберите узел дорожек".into());
                };
                if *safe_boundary == enabled {
                    return Ok(());
                }
                *safe_boundary = enabled;
                g.set_kind(id, kind)?;
                self.commit_design(e, g)?;
                e.status = if enabled {
                    "Отступ осей на ширину дорожки · рассчитайте предпросмотр"
                } else {
                    "Оси до границы · полоса может выступать за контур"
                }
                .into();
            }
            DesignEdit::Pick(choice) => {
                let id = self.design.selected.ok_or("Выберите узел")?;
                let n = e
                    .doc
                    .model
                    .design_graph()
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .ok_or("Узел не найден")?;
                if graph_editor::node_choice(&n.kind) != Some(choice) {
                    return Err("Выбран неверный тип источника".into());
                }
                self.design.picker = Some(choice);
                self.design.list_start = 0;
            }
            DesignEdit::Choose(object) => {
                let id = self.design.selected.ok_or("Выберите узел")?;
                let mut g = e.doc.model.design_graph().clone();
                let n = g
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .ok_or("Узел не найден")?;
                let kind = graph_editor::set_choice(&n.kind, object, &e.doc.model)?;
                g.set_kind(id, kind)?;
                self.commit_design(e, g)?;
                self.design.picker = None;
                e.status = "Реальный источник привязан по ID; данные не скопированы".into();
            }
            DesignEdit::ListStep(delta) => {
                let count = self
                    .design
                    .picker
                    .map_or(0, |c| graph_editor::choice_entries(&e.doc.model, c).len());
                self.design.list_start = self
                    .design
                    .list_start
                    .saturating_add_signed(delta as isize)
                    .min(count.saturating_sub(4));
            }
            DesignEdit::BackChoice => self.design.picker = None,
            DesignEdit::Preview => {
                let output =
                    self.design
                        .selected
                        .filter(|id| {
                            e.doc.model.design_graph().nodes.iter().any(|n| {
                                n.id == *id && graph_editor::is_previewable(n.kind.output())
                            })
                        })
                        .or(self.design.output)
                        .ok_or(
                            "Выберите узел биопотока или выход посадок, мощения, зон, дорожек",
                        )?;
                self.design.preview = None;
                let preview = e
                    .doc
                    .model
                    .preview_design_graph(output)
                    .map_err(|x| format!("Предпросмотр отклонён: {x}"))?;
                self.design.output = Some(output);
                self.design.selected = Some(output);
                e.status =
                    if e.doc.model.design_graph().node(output).is_some_and(|n| {
                        n.kind.output() == project::design_graph::GraphPort::FlowField
                    }) {
                        format!(
                            "Общий предпросмотр · {} дорожек · {} островов · без применения",
                            preview.paths.len(),
                            preview.zones.len()
                        )
                    } else {
                        format!(
                            "Предпросмотр · +{} ~{} −{} ={} · защищено {}",
                            preview.diff.added,
                            preview.diff.updated,
                            preview.diff.removed,
                            preview.diff.retained,
                            preview.diff.protected
                        )
                    };
                self.design.preview = Some(preview);
            }
            DesignEdit::Apply => {
                let preview = self
                    .design
                    .preview
                    .clone()
                    .ok_or("Сначала рассчитайте и проверьте предпросмотр")?;
                if preview.revision != e.doc.model.revision() {
                    self.design.preview = None;
                    return Err("Проект изменился; повторите предпросмотр".into());
                }
                if e.doc
                    .model
                    .design_graph()
                    .node(preview.output)
                    .is_some_and(|n| n.kind.output() == project::design_graph::GraphPort::FlowField)
                {
                    return Err("Общий предпросмотр только для сравнения. Применяйте выходы дорожек и зон отдельно".into());
                }
                let diff = preview.diff;
                if diff.added + diff.updated + diff.removed == 0 {
                    e.status = "Нет изменений для применения".into();
                    return Ok(());
                }
                e.doc
                    .model
                    .apply_design_graph(&preview)
                    .map_err(|x| operation_error("Граф не применён", x))?;
                self.prune(&e.doc.model);
                self.design.preview = None;
                self.design.plan = true;
                self.confirm_reload = false;
                self.fit(&e.doc.model, Space::Concept, size);
                e.status = format!(
                    "Граф применён одной операцией · +{} ~{} −{} · защищено {}",
                    diff.added, diff.updated, diff.removed, diff.protected
                );
            }
            DesignEdit::ClearPreview => {
                self.design.preview = None;
                e.status = "Предпросмотр очищен · проект не изменён".into();
            }
            DesignEdit::Lock(object, locked) => {
                let record = e
                    .doc
                    .model
                    .design_graph()
                    .generated
                    .iter()
                    .find(|r| r.object_id == object && r.active)
                    .ok_or("Нет активного сгенерированного объекта")?;
                let output = record.key.output;
                e.doc
                    .model
                    .set_generated_lock(output, object, locked)
                    .map_err(|x| operation_error("Защита не изменена", x))?;
                self.prune(&e.doc.model);
                self.confirm_reload = false;
                e.status = if locked {
                    "Объект защищён от обновлений графа"
                } else {
                    "Явная защита снята; ручные изменения по-прежнему защищены"
                }
                .into();
            }
            DesignEdit::Detach(object) => {
                let record = e
                    .doc
                    .model
                    .design_graph()
                    .generated
                    .iter()
                    .find(|r| r.object_id == object && r.active)
                    .ok_or("Нет активного результата")?;
                let output = record.key.output;
                e.doc
                    .model
                    .detach_generated(output, object)
                    .map_err(|x| operation_error("Объект не отвязан", x))?;
                self.prune(&e.doc.model);
                self.confirm_reload = false;
                e.status =
                    "Объект отвязан от графа; замысел, экземпляр, геометрия и паспорт сохранены"
                        .into();
            }
            DesignEdit::LockStep(delta) => {
                let n = e
                    .doc
                    .model
                    .design_graph()
                    .generated
                    .iter()
                    .filter(|r| Some(r.key.output) == self.design.output && r.active)
                    .count();
                self.design.lock_start = self
                    .design
                    .lock_start
                    .saturating_add_signed(delta as isize)
                    .min(n.saturating_sub(3));
            }
        }
        Ok(())
    }
    fn release_design_drag(&mut self, e: &mut Editor, at: Vec2) -> Result<(), String> {
        self.design.motion(at);
        if let Some((id, pos)) = self.design.finish_drag() {
            let mut g = e.doc.model.design_graph().clone();
            g.move_node(id, pos)?;
            self.commit_design(e, g)?;
            self.design.selected = Some(id);
            e.status = "Положение узла сохранено одним действием".into();
        }
        Ok(())
    }
    fn edit_catalog(
        &mut self,
        e: &mut Editor,
        action: CatalogEdit,
        size: Vec2,
    ) -> Result<(), String> {
        match action {
            CatalogEdit::Open(kind) | CatalogEdit::Tab(kind) => {
                if self.drawing
                    || !self.draft.is_empty()
                    || !self.brush_preview.is_empty()
                    || self.contour_drag.is_some()
                    || self.geometry_operation_active()
                {
                    return Err("Сначала завершите или отмените эскиз".into());
                }
                self.tool = Tool::Pick;
                self.group_mode = false;
                self.clear_drag();
                self.catalog.open = true;
                self.inspector_collapsed = false;
                self.inspector_scroll = 0.;
                self.catalog.kind = kind;
                self.catalog.selected = None;
                self.catalog.snapshot_object = None;
                self.catalog.material_pick = None;
                self.catalog.page = 0;
                self.catalog.start = 0;
                self.catalog.layer_start = 0;
                e.status =
                    "Каталог текущего проекта · карточки не считаются размещёнными объектами"
                        .into();
            }
            CatalogEdit::Close => {
                self.catalog.open = false;
                self.catalog.material_pick = None;
            }
            CatalogEdit::Back => {
                self.catalog.material_pick = None;
                self.catalog.selected = None;
                self.catalog.snapshot_object = None;
                self.catalog.page = 0;
            }
            CatalogEdit::Select(id) => {
                if !e
                    .doc
                    .model
                    .record(id)
                    .is_some_and(|a| self.catalog.kind.matches(a))
                {
                    return Err("Карточка не найдена".into());
                }
                self.catalog.selected = Some(id);
                self.catalog.snapshot_object = None;
                self.catalog.page = 0;
                self.catalog.layer_start = 0;
            }
            CatalogEdit::ShowSnapshot(id) => {
                let binding = e
                    .doc
                    .model
                    .catalog_binding(id)
                    .ok_or("Снимок отсутствует")?;
                self.catalog.kind = match &binding.snapshot {
                    project::catalog::CatalogSnapshot::Plant { .. } => CatalogKind::Plant,
                    project::catalog::CatalogSnapshot::Paving { .. } => CatalogKind::Paving,
                };
                self.catalog.open = true;
                self.catalog.snapshot_object = Some(id);
                self.catalog.selected = None;
            }
            CatalogEdit::PickMaterial(target) => {
                let id = self.catalog.selected.ok_or("Выберите конструкцию")?;
                if !matches!(e.doc.model.record(id), Some(Artifact::PavingCatalog { .. })) {
                    return Err("Выберите конструкцию".into());
                }
                self.catalog.material_pick = Some(target);
                self.catalog.material_start = 0;
            }
            CatalogEdit::PickBack => self.catalog.material_pick = None,
            CatalogEdit::PickStep(delta) => {
                let len = catalog_editor::entries(&e.doc.model, CatalogKind::Material).len();
                self.catalog.material_start = self
                    .catalog
                    .material_start
                    .saturating_add_signed(delta as isize)
                    .min(len.saturating_sub(4));
            }
            CatalogEdit::PickExisting(material) => {
                let id = self.catalog.selected.ok_or("Выберите конструкцию")?;
                let target = self.catalog.material_pick.ok_or("Выбор материала закрыт")?;
                let a = e.doc.model.record(id).ok_or("Конструкция не найдена")?;
                let next = catalog_editor::assign_material(a, target, &e.doc.model, material)?;
                self.change(e, Command::ReplaceRecord { id, item: next })?;
                self.catalog.material_pick = None;
                e.status = "Материал зафиксирован в новой версии конструкции".into();
            }
            CatalogEdit::Page(page) => {
                self.catalog.page = page;
                self.catalog.layer_start = 0;
            }
            CatalogEdit::ListStep(delta) => {
                let len = catalog_editor::entries(&e.doc.model, self.catalog.kind).len();
                self.catalog.start = (self.catalog.start as i32 + delta).max(0) as usize;
                self.catalog.start = self.catalog.start.min(len.saturating_sub(4));
            }
            CatalogEdit::LayerStep(delta) => {
                let Some(Artifact::PavingCatalog { entry }) =
                    self.catalog.selected.and_then(|id| e.doc.model.record(id))
                else {
                    return Err("Выберите конструкцию".into());
                };
                self.catalog.layer_start = ((self.catalog.layer_start as i32 + delta).max(0)
                    as usize)
                    .min(entry.profile.layers.len().saturating_sub(2));
            }
            CatalogEdit::New | CatalogEdit::FromObject => {
                let item = if action == CatalogEdit::New {
                    catalog_editor::new_entry(self.catalog.kind)
                } else {
                    let id = self
                        .choice_record(Space::Detail)
                        .ok_or("Выберите детальный объект")?;
                    catalog_editor::copy_from_object(&e.doc.model, id)?
                };
                self.catalog.kind = if matches!(&item, Artifact::PlantCatalog { .. }) {
                    CatalogKind::Plant
                } else if matches!(&item, Artifact::MaterialCatalog { .. }) {
                    CatalogKind::Material
                } else {
                    CatalogKind::Paving
                };
                let id = self.change(e, Command::Append(item))?;
                self.catalog.selected = Some(id);
                self.catalog.page = 0;
                self.catalog.layer_start = 0;
                e.status =
                    "Создана карточка · пример/ввод пользователя, источник не подтверждён".into();
            }
            CatalogEdit::Field(field) => {
                let id = self.catalog.selected.ok_or("Выберите карточку")?;
                self.open_editor(e, TextKind::CatalogField(id, field));
            }
            CatalogEdit::Apply => {
                let catalog = self.catalog.selected.ok_or("Выберите карточку")?;
                let target = self
                    .choice_record(e.doc.active)
                    .ok_or("Выберите замысел или детальный объект на плане")?;
                let (concept, actual) = match e.doc.model.record(target) {
                    Some(Artifact::Symbol { .. } | Artifact::Surface { .. }) => (target, None),
                    Some(Artifact::Plant { plant }) => (plant.source_concept, Some(target)),
                    Some(Artifact::Paving { paving }) => (paving.source_surface, Some(target)),
                    _ => return Err("Карточка применима к замыслу или детальному объекту".into()),
                };
                let delta = if let Some(id) = actual {
                    e.doc.model.apply_catalog(id, catalog)
                } else {
                    e.doc.model.detail_from_catalog(concept, catalog)
                }
                .map_err(|x| {
                    operation_error("Карточка не применена: проверьте тип и значения", x)
                })?;
                self.switch(e, Space::Detail, size);
                self.catalog.open = false;
                self.choose(Space::Detail, Some(Selection::Record(delta.id)));
                self.detail_focus = Some(delta.id);
                self.detail_focus_epoch = self.detail_focus_epoch.wrapping_add(1);
                self.choose(Space::Concept, Some(Selection::Record(concept)));
                self.group[Space::Detail as usize].clear();
                self.confirm_reload = false;
                e.status =
                    "Карточка применена одним действием; замысел и геометрия сохранены".into();
            }
            other => {
                let id = self.catalog.selected.ok_or("Выберите карточку")?;
                let a = e.doc.model.record(id).ok_or("Карточка не найдена")?;
                let next = catalog_editor::mutate(a, other)?;
                self.change(e, Command::ReplaceRecord { id, item: next })?;
                if let Some(Artifact::PavingCatalog { entry }) = e.doc.model.record(id) {
                    self.catalog.layer_start = self
                        .catalog
                        .layer_start
                        .min(entry.profile.layers.len().saturating_sub(2));
                }
                e.status =
                    "Новая версия карточки сохранена; размещённые объекты не менялись".into();
            }
        }
        Ok(())
    }
    fn edit_paving(
        &mut self,
        e: &mut Editor,
        id: EntityId,
        action: PavingEdit,
    ) -> Result<(), String> {
        let Some(Artifact::Paving { paving }) = e.doc.model.record(id) else {
            return Err("Сначала выберите детальное покрытие".into());
        };
        let mut next = paving.clone();
        paving_edit::edit(&mut next, action)?;
        if &next != paving {
            self.change(
                e,
                Command::ReplaceRecord {
                    id,
                    item: Artifact::Paving { paving: next },
                },
            )?;
        }
        e.status = "Параметры покрытия обновлены · без инженерного расчёта".into();
        Ok(())
    }
    pub(super) fn move_detail_world(
        &mut self,
        e: &mut Editor,
        id: EntityId,
        delta: Point2,
    ) -> Result<(), String> {
        if !delta.finite() || delta.x.hypot(delta.y) > 10000. {
            return Err("Недопустимое расстояние переноса в 3D".into());
        }
        if delta.x.hypot(delta.y) < 0.001 {
            return Ok(());
        }
        if let Some((position, footprint)) = match e.doc.model.record(id) {
            Some(Artifact::ConceptAsset { asset }) => Some((asset.position, asset.footprint())),
            Some(Artifact::DetailedAsset { asset }) => Some((asset.position, asset.footprint())),
            _ => None,
        } {
            let moved = position.offset(delta.x, delta.y);
            if let Some(site) = e.doc.model.site() {
                let tin = site
                    .terrain
                    .build()
                    .map_err(|_| "Проектный рельеф недоступен")?;
                if tin.sample(moved).is_none()
                    || footprint
                        .iter()
                        .any(|p| tin.sample(p.offset(delta.x, delta.y)).is_none())
                {
                    return Err("Перенос за пределы рельефа отменён".into());
                }
            }
            e.doc
                .model
                .move_asset(id, moved)
                .map_err(|err| operation_error("Не удалось переместить МАФ", err))?;
            e.status = "МАФ перенесён · исходные связи сохранены".into();
            return Ok(());
        }
        if let Some(site) = e.doc.model.site() {
            let tin = site
                .terrain
                .build()
                .map_err(|_| "Проектный рельеф недоступен")?;
            let covered = match e.doc.model.record(id) {
                Some(Artifact::Plant { plant }) => tin
                    .sample(plant.position.offset(delta.x, delta.y))
                    .is_some(),
                Some(Artifact::Symbol { symbol }) if self.scene_primary => tin
                    .sample(symbol.position.offset(delta.x, delta.y))
                    .is_some(),
                Some(Artifact::Paving { paving }) => {
                    matches!(e.doc.model.get(paving.boundary).map(|g|&g.shape),Some(Shape::Polygon{vertices}) if vertices.iter().all(|p|tin.sample(p.offset(delta.x,delta.y)).is_some()))
                }
                _ => false,
            };
            if !covered {
                return Err("Перенос за пределы обследованной поверхности отменён".into());
            }
        }
        let cmd = match e.doc.model.record(id) {
            Some(Artifact::Symbol { symbol }) if self.scene_primary => {
                let mut symbol = symbol.clone();
                symbol.position = symbol.position.offset(delta.x, delta.y);
                Command::ReplaceRecord {
                    id,
                    item: Artifact::Symbol { symbol },
                }
            }
            Some(Artifact::Plant { plant }) => {
                let mut plant = plant.clone();
                plant.position = plant.position.offset(delta.x, delta.y);
                Command::ReplaceRecord {
                    id,
                    item: Artifact::Plant { plant },
                }
            }
            Some(Artifact::Paving { paving }) => Command::Transform {
                id: paving.boundary,
                transform: Similarity2::translation(delta.x, delta.y),
            },
            _ => return Err("В 3D перемещаются только детальные объекты".into()),
        };
        self.change(e, cmd)?;
        e.status = "Объект перенесён · исходная идея сохранена".into();
        Ok(())
    }
    pub(super) fn scene_visible(&self, space: Space) -> bool {
        if self.scene_primary {
            return !self.session.home
                && !(space == Space::Concept && (self.guided.open || self.design.open));
        }
        !self.session.home
            && self.detail_3d
            && (space == Space::Detail
                || (self.shared_scene && space == Space::Concept && !self.design.open))
    }
    fn engage_camera(&mut self, p: &DetailProjection) {
        if !self.navigation.is_free()
            && let Some(pose) = p.camera_pose()
        {
            self.navigation.engage(pose);
        }
    }
    pub fn dirty(&self, e: &Editor) -> bool {
        if e.native {
            self.session.dirty(e)
        } else {
            e.doc.model.revision() != self.saved_revision
        }
    }
    pub fn action(&mut self, e: &mut Editor, a: Action, size: Vec2) {
        if let Err(err) = self.apply(e, a, size) {
            if self.asset_studio.open && matches!(a, Action::AssetStudio(_) | Action::ApplyText) {
                self.asset_studio.message = err.clone();
            }
            if matches!(a, Action::DetailAuthor(_))
                || self
                    .editing
                    .as_ref()
                    .is_some_and(|edit| matches!(edit.kind, TextKind::DetailAuthor(_)))
            {
                self.detail_author.issue = Some(err.clone());
            }
            e.status = err;
        }
    }
    pub(super) fn apply(&mut self, e: &mut Editor, a: Action, size: Vec2) -> Result<(), String> {
        if let Action::Project(action) = a {
            return super::project_session::dispatch(e, self, action);
        }
        if let Action::DetailAuthor(edit) = a {
            if self.session.blocks_scene() || self.palette.open || self.editing.is_some() {
                return Ok(());
            }
            if self.asset_studio.open
                && !matches!(
                    edit,
                    detail_author::Edit::AssignMaterial
                        | detail_author::Edit::Living(living_author::Edit::AssignPackage)
                )
            {
                return Ok(());
            }
            return detail_author::dispatch(e, self, edit);
        }
        if let Action::AssetStudio(edit) = a {
            if !matches!(self.session.modal, super::project_session::Modal::None) {
                return Ok(());
            }
            if self.editing.is_some() {
                return Err("Сначала примените или отмените ввод".into());
            }
            if self.detail_operation_active()
                && self.detail_author.material_target.is_none()
                && !self.detail_author.living.package_picker
            {
                return Err("Завершите или отмените детализацию".into());
            }
            if (self.detail_author.material_target.is_some()
                || self.detail_author.living.package_picker)
                && matches!(
                    edit,
                    asset_studio::Edit::Place
                        | asset_studio::Edit::Replace
                        | asset_studio::Edit::Remove(_)
                        | asset_studio::Edit::Upgrade(_)
                        | asset_studio::Edit::ConfirmAttach
                        | asset_studio::Edit::Legacy
                )
            {
                return Err("Сейчас выбирается ресурс в черновик".into());
            }
            let result = asset_studio::dispatch(e, self, edit);
            if result.is_ok() && matches!(edit, asset_studio::Edit::Close) {
                self.detail_author.material_target = None;
                self.detail_author.living.package_picker = false;
            }
            return result;
        }
        if self.asset_studio.armed
            && !matches!(
                a,
                Action::DetailView(_) | Action::Fit | Action::ToggleInspector
            )
        {
            return Err("Выберите место размещения или нажмите Esc".into());
        }
        if self.asset_studio.open {
            return match a {
                Action::ApplyText => self.apply_text(e),
                Action::CancelText => {
                    self.editing = None;
                    Ok(())
                }
                _ => Ok(()),
            };
        }
        if e.native && self.session.blocks_scene() {
            return Ok(());
        }
        if e.native && matches!(a, Action::Save | Action::Open) {
            return super::project_session::dispatch(
                e,
                self,
                if a == Action::Save {
                    super::project_session::Action::Save
                } else {
                    super::project_session::Action::Open
                },
            );
        }
        if (self.detail_operation_active()
            || self.terrain_view() != super::detail_scene::TerrainView::Proposed)
            && !matches!(
                a,
                Action::DetailView(_)
                    | Action::Fit
                    | Action::ToggleInspector
                    | Action::ApplyText
                    | Action::CancelText
                    | Action::DetailCamera
            )
        {
            return Err(
                "Сначала примените или отмените детализацию или вернитесь к проектному рельефу"
                    .into(),
            );
        }
        if self.composition_operation_active()
            && !matches!(
                a,
                Action::Composition(_)
                    | Action::DetailView(_)
                    | Action::Fit
                    | Action::ToggleInspector
                    | Action::Snap
                    | Action::ApplyText
                    | Action::CancelText
            )
        {
            return Err("Сначала примените или отмените композицию".into());
        }
        // Old 2D composition is not a fallback for canonical v17.
        if e.doc.model.composition_view().is_some()
            && self.scene_primary
            && matches!(a, Action::Guided(_) | Action::DesignGraph(_))
            && !self.guided.open
            && !self.design.open
        {
            return Err("Используйте инструмент «Композиция» в общей 3D-сцене".into());
        }
        // One modal input scope. No background commands may be dispatched
        // while search is open, even if their old UI nodes still exist.
        match a {
            Action::PaletteOpen => {
                if self.geometry_operation_active() {
                    return Err("Завершите или отмените форму перед поиском команд".into());
                }
                if self.editing.is_some() {
                    return Err("Сначала завершите или отмените ввод".into());
                }
                if self.palette.open {
                    self.palette.close();
                } else {
                    self.clear_drag();
                    self.design.drag = None;
                    self.detail_preview_world = None;
                    if self.scene_primary {
                        self.drawing = false;
                    } else if self.drawing {
                        self.drawing = false;
                        self.draft.clear();
                        self.author.clear_draft();
                        self.brush_preview.clear();
                        self.brush_revision = None;
                    }
                    self.palette.show();
                    let results = command_palette::entries(self, e);
                    self.palette.normalize(&results);
                }
                return Ok(());
            }
            Action::PaletteClose => {
                self.palette.close();
                return Ok(());
            }
            Action::PaletteChoose(index) => {
                if !self.palette.open {
                    return Ok(());
                }
                let results = command_palette::entries(self, e);
                let Some(entry) = results.get(index) else {
                    return Ok(());
                };
                if !entry.enabled {
                    return Ok(());
                }
                let command = entry.action;
                self.palette.close();
                return self.apply(e, command, size);
            }
            _ if self.palette.open => return Ok(()),
            _ => {}
        }
        let space = e.doc.active;
        if self.geometry_operation_active()
            && !matches!(
                a,
                Action::Finish
                    | Action::ToggleInspector
                    | Action::Snap
                    | Action::DetailView(_)
                    | Action::Fit
                    | Action::EditPathWidth
                    | Action::PathWidth(_)
                    | Action::ApplyText
                    | Action::CancelText
                    | Action::Geometry(GeometryAction::Mode(_))
            )
        {
            return Err("Завершите форму (Enter) или отмените (Esc)".into());
        }
        self.detail_preview_world = None;
        if self.editing.is_some()
            && !matches!(
                a,
                Action::ApplyText
                    | Action::CancelText
                    | Action::SourceBrowse
                    | Action::SourceCancelJob
            )
        {
            return Err("Сначала примените или отмените ввод".into());
        }
        if geometry_author::canonical(&e.doc.model, self.selected(space)).is_some()
            && matches!(
                a,
                Action::ContourCoordinates
                    | Action::ContourInsert
                    | Action::ContourDelete
                    | Action::EditPathWidth
                    | Action::PathWidth(_)
                    | Action::Resize(_)
            )
            && (!matches!(a, Action::PathWidth(_) | Action::EditPathWidth)
                || self.tool != Tool::Path)
        {
            return Err("Используйте авторские ручки Geometry 2.0".into());
        }
        match a {
            Action::Project(_)
            | Action::AssetStudio(_)
            | Action::DetailAuthor(_)
            | Action::PaletteOpen
            | Action::PaletteClose
            | Action::PaletteChoose(_) => unreachable!(),
            Action::ToggleInspector => {
                if self.author.drag.is_some() {
                    return Err("Сначала завершите перетаскивание".into());
                }
                self.inspector_collapsed = !self.inspector_collapsed;
                self.clear_drag();
                self.design.drag = None;
                e.status = if self.inspector_collapsed {
                    "Рабочее поле · инспектор скрыт"
                } else {
                    "Инспектор открыт"
                }
                .into();
            }
            Action::Tab(s) => self.switch(e, s, size),
            Action::Guided(edit) => {
                self.library.close();
                self.edit_guided(e, edit, size)?;
            }
            Action::Library(edit) => asset_editor::dispatch(e, self, edit, size)?,
            Action::Geometry(a) => geometry_author::action(self, e, a)?,
            Action::Composition(edit) => composition_author::action(self, e, edit)?,
            Action::ContourBack => {
                self.clear_drag();
                self.contour_grip = None;
                self.inspector_scroll = 0.;
                e.status = "Свойства объекта".into();
            }
            Action::ContourCoordinates | Action::ContourInsert | Action::ContourDelete => {
                if self.contour_drag.is_some() || self.author.drag.is_some() {
                    return Err("Завершите перетаскивание".into());
                }
                let (target, grip) = self.contour_grip.ok_or("Выберите ручку контура")?;
                let (selected, contour) = self
                    .plan_contour(&e.doc.model, space)
                    .ok_or("Выберите контур")?;
                if selected != target {
                    return Err("Ручка больше не выбрана".into());
                }
                match a {
                    Action::ContourCoordinates => {
                        let revision = e.doc.model.revision();
                        self.open_editor(e, TextKind::ContourCoordinate(target, grip, revision));
                    }
                    Action::ContourInsert if grip.kind == GripKind::Edge => {
                        let at = contour.edge_midpoint(grip.index).ok_or("Нет ребра")?;
                        self.commit_contour(
                            e,
                            &contour,
                            ContourEdit::InsertAfter {
                                edge: grip.index,
                                at,
                            },
                        )?;
                        self.contour_grip = Some((
                            target,
                            Grip {
                                kind: GripKind::Vertex,
                                index: grip.index + 1,
                            },
                        ));
                        e.status = "Вершина добавлена · одна команда".into();
                    }
                    Action::ContourDelete if grip.kind == GripKind::Vertex => {
                        self.commit_contour(
                            e,
                            &contour,
                            ContourEdit::DeleteVertex { index: grip.index },
                        )?;
                        self.contour_grip = None;
                        e.status = "Вершина удалена · одна команда".into();
                    }
                    _ => return Err("Выберите подходящую ручку".into()),
                }
            }

            Action::Tool(t) => {
                if e.native
                    && self.scene_primary
                    && e.doc.model.geometry_v2_view().is_none()
                    && matches!(t, Tool::Path | Tool::Area | Tool::Mask)
                {
                    return Err("Создайте отдельную копию Geometry 2.0 через меню «Файл»".into());
                }
                if self.geometry_operation_active() && self.tool != t {
                    return Err("Завершите или отмените форму".into());
                }

                if self.scene_primary && t == Tool::Sketch && self.scene_visible(space) {
                    return Err("Свободный нетипизированный эскиз доступен только в прежнем 2D виде; в общей сцене выберите дорожку или область".into());
                }
                if self.scene_primary && self.tool != t && (!self.draft.is_empty() || self.drawing)
                {
                    return Err("Сначала завершите форму (Enter) или отмените (Esc)".into());
                }
                if self.scene_primary && self.tool == t && (!self.draft.is_empty() || self.drawing)
                {
                    return Ok(());
                }
                self.library.armed = None;
                if self.guided.open {
                    self.guided.open = false;
                    self.guided.cancel_job();
                }
                if !self.scene_primary
                    && !matches!(t, Tool::Pick | Tool::Path | Tool::Area | Tool::Mask)
                    && self.scene_visible(space)
                {
                    self.detail_3d = false;
                }
                self.tool = t;
                self.contour_grip = None;
                self.group_mode = false;
                self.brush_revision = None;
                self.brush_preview.clear();
                self.clear_drag();
                self.wire = None;
                self.draft.clear();
                self.author.clear_draft();
                self.drawing = false;
                e.status = match t {
                    Tool::Pick => "Клик: выбрать · перетаскивание: переместить",
                    Tool::Connect => "Выберите две идеи или протяните связь из порта",
                    Tool::Tree | Tool::Shrub | Tool::Mass => {
                        "Кликните на поверхности для размещения замысла"
                    }
                    Tool::Sketch => "Нажмите и рисуйте свободную линию",
                    Tool::Path => "Клик: вершины оси дорожки · Готово: ширина и рельеф",
                    Tool::Area => "Задайте вершины контура и нажмите «Готово»",
                    Tool::Mask => "Задайте область посадки на плане и нажмите «Готово»",
                    Tool::Brush => "Протяните кисть · затем примените условные объекты",
                }
                .into();
            }
            Action::Save => {
                if self.editing.is_some() {
                    return Err("Перед сохранением примените или отмените ввод".into());
                }
                e.status = e.key(KeyCode::KeyS, true, None)?;
                self.saved_revision = e.doc.model.revision();
                self.confirm_reload = false;
            }
            Action::Open => {
                if self.editing.is_some() {
                    return Err("Перед открытием примените или отмените ввод".into());
                }
                if e.doc.model.revision() != self.saved_revision && !self.confirm_reload {
                    self.confirm_reload = true;
                    return Err("Есть несохранённые изменения. Нажмите «Открыть» повторно или сначала сохраните.".into());
                }
                e.status = e.key(KeyCode::KeyO, true, None)?;
                self.design = graph_editor::State::default();
                self.source.job_epoch = self.source.job_epoch.wrapping_add(1);
                self.source.job_active = false;
                self.source.request = None;
                self.group = Default::default();
                self.group_mode = false;
                self.brush_revision = None;
                self.brush_preview.clear();
                self.draft.clear();
                self.author.clear_draft();
                self.drawing = false;
                self.planting_open = false;
                self.proposal = None;
                self.saved_revision = e.doc.model.revision();
                self.confirm_reload = false;
                self.prune(&e.doc.model);
                self.source.prune(&e.doc.model);
                self.source.data_ready = false;
                self.views[Space::Concept as usize].initialized = false;
                self.views[Space::Detail as usize].initialized = false;
                self.source.data_ready = false;
                for s in [Space::Vision, Space::Concept, Space::Detail] {
                    self.views[s as usize].initialized = false;
                }
                self.fit(&e.doc.model, space, size);
                if space == Space::Detail && self.detail_3d {
                    self.detail_focus = self.choice_record(space);
                    self.detail_focus_epoch = self.detail_focus_epoch.wrapping_add(1);
                }
            }
            Action::Undo | Action::Redo => {
                if self.scene_primary
                    && (self.geometry_operation_active()
                        || !self.draft.is_empty()
                        || self.drawing
                        || self.contour_drag.is_some()
                        || !self.brush_preview.is_empty())
                {
                    return Err("Сначала завершите форму (Enter), удалите последнюю точку (Backspace) или отмените (Esc), затем изменяйте историю проекта".into());
                }
                if self.editing.is_some() {
                    return Err("Сначала примените или отмените редактирование".into());
                }
                let before_frame = e.doc.model.frame();
                e.status = e.key(
                    if a == Action::Undo {
                        KeyCode::KeyZ
                    } else {
                        KeyCode::KeyY
                    },
                    true,
                    None,
                )?;
                self.clear_drag();
                self.contour_grip = None;
                self.author.selected = None;
                self.author.pick_candidates.clear();
                self.author.pick_revision = None;
                self.wire = None;
                self.draft.clear();
                self.author.clear_draft();
                self.prune(&e.doc.model);
                self.source.prune(&e.doc.model);
                self.source.data_ready = false;
                if e.doc.model.frame() != before_frame {
                    self.views[Space::Concept as usize].initialized = false;
                    self.views[Space::Detail as usize].initialized = false;
                }
                self.proposal = None;
                self.confirm_reload = false;
            }
            Action::Fit => {
                if self.author.drag.is_some() {
                    return Err("Сначала завершите перетаскивание".into());
                }
                self.clear_drag();
                if self.scene_primary && self.scene_visible(space) && !self.detail_3d {
                    self.top_view = None;
                    self.top_fit_epoch = self.top_fit_epoch.wrapping_add(1);
                    e.status = "Верхний вид · участок вписан".into();
                    return Ok(());
                }
                let fit_size = dna_dock_rect(self, size).map_or(size, |r| r.size());
                if space == Space::Vision && self.source.open {
                    self.source.fit(&e.doc.model, fit_size);
                } else {
                    self.fit(&e.doc.model, space, fit_size);
                }
                if self.scene_visible(space) || space == Space::Detail {
                    self.navigation.reset();
                    self.detail_camera_preset = 0;
                    self.detail_distance = 1.;
                    self.detail_orbit = Vec2::new(0.65, 0.48);
                    self.detail_focus = self.scene_choice_record(space);
                    self.detail_focus_epoch = self.detail_focus_epoch.wrapping_add(1);
                }
            }
            Action::DnaDock(on) => {
                if self.scene_primary && space == Space::Vision {
                    self.dna_dock = on;
                    self.views[Space::Vision as usize].initialized = false;
                    self.source.data_ready = false;
                    self.drag = None;
                    self.wire = None;
                }
            }
            Action::VisionSources(on) => {
                if self.scene_primary {
                    self.dna_dock = true;
                    self.views[Space::Vision as usize].initialized = false;
                }
                self.vision.album = false;
                self.source.open = on;
                self.source.data_ready = false;
                self.clear_drag();
                self.wire = None;
                e.status = if on {
                    "Исходные данные · DWG · только чтение"
                } else {
                    "Видение · идеи, связи и альбом"
                }
                .into();
            }
            Action::VisionAlbum(on) => {
                if self.scene_primary {
                    self.dna_dock = true;
                }
                self.source.open = false;
                self.vision.album = on;
                self.drag = None;
                self.wire = None;
                self.inspector_scroll = 0.;
            }
            Action::VisionAlbumPage(id) => {
                if matches!(e.doc.model.record(id), Some(Artifact::Sheet { .. })) {
                    self.vision.page = Some(id);
                    self.choose(Space::Vision, Some(Selection::Record(id)));
                }
            }
            Action::VisionStartImport => {
                self.apply(e, Action::VisionSources(true), size)?;
                self.apply(e, Action::SourceBrowse, size)?;
            }
            Action::VisionPhotoBrowse(id) => {
                if !self.vision.busy {
                    self.vision.browse(id);
                    e.status = "Выберите фото PNG или JPEG".into();
                }
            }
            Action::VisionPhotoPath(id) => self.open_editor(e, TextKind::VisionMediaPath(id)),
            Action::VisionPhotoRemove(id) => {
                e.doc
                    .model
                    .set_vision_media(id, None)
                    .map_err(|err| operation_error("Не удалось удалить фото", err))?;
                e.status = "Фото удалено из идеи".into();
            }
            Action::GoZone(id) => {
                if matches!(e.doc.model.record(id), Some(Artifact::Surface { .. })) {
                    self.switch(e, Space::Concept, size);
                    if e.doc.active != Space::Concept {
                        return Ok(());
                    }
                    self.choose(Space::Concept, Some(Selection::Record(id)));
                    if !self.scene_primary {
                        self.detail_3d = false;
                        self.fit(&e.doc.model, Space::Concept, size);
                    }
                }
            }
            Action::ZoneStyle(on) => {
                self.zone_style = on;
                self.inspector_scroll = 0.;
            }
            Action::ZoneType(_) | Action::ZoneClear => {
                let id = self.choice_record(space).ok_or("Выберите область")?;
                let Some(Artifact::Surface { surface }) = e.doc.model.record(id) else {
                    return Err("Выберите область".into());
                };
                let value = if let Action::ZoneType(kind) = a {
                    let mut zone = surface
                        .functional
                        .clone()
                        .unwrap_or(project::FunctionalZone {
                            kind,
                            name: surface.label.clone(),
                            description: String::new(),
                            idea_ids: Vec::new(),
                        });
                    zone.kind = kind;
                    Some(zone)
                } else {
                    None
                };
                e.doc
                    .model
                    .set_functional_zone(id, value)
                    .map_err(|err| operation_error("Не удалось изменить назначение", err))?;
            }
            Action::ZoneEditName | Action::ZoneEditDescription => {
                let id = self.choice_record(space).ok_or("Выберите область")?;
                self.open_editor(
                    e,
                    if a == Action::ZoneEditName {
                        TextKind::ZoneName(id)
                    } else {
                        TextKind::ZoneDescription(id)
                    },
                );
            }
            Action::ZoneIdeaToggle(note) => {
                let id = self.choice_record(space).ok_or("Выберите область")?;
                let Some(Artifact::Surface { surface }) = e.doc.model.record(id) else {
                    return Err("Выберите область".into());
                };
                let linked = surface
                    .functional
                    .as_ref()
                    .is_some_and(|zone| zone.idea_ids.contains(&note));
                e.doc
                    .model
                    .set_zone_idea(id, note, !linked)
                    .map_err(|err| operation_error("Не удалось связать идею", err))?;
            }
            Action::SourceKind(kind) => self.source.kind = kind,
            Action::SourceCoordinates(mode) => self.source.coordinates = mode,
            Action::SourceImport => {
                if self.source.job_active {
                    return Err("Операция уже выполняется".into());
                }
                self.open_editor(e, TextKind::SourceImport);
            }
            Action::SourceBrowse => {
                if !e.native || self.source.job_active {
                    return Err("Нативный выбор сейчас недоступен".into());
                }
                if self.editing.is_none() {
                    self.open_editor(e, TextKind::SourceImport);
                }
                if self
                    .editing
                    .as_ref()
                    .is_some_and(|x| x.kind == TextKind::SourceImport)
                {
                    self.source.job_epoch = self.source.job_epoch.wrapping_add(1);
                    self.source.job_active = true;
                    self.source.request = Some(source_workspace::Request::Browse);
                    e.status = "Выберите исходный файл".into();
                }
            }
            Action::SourceCancelJob => {
                self.source.job_epoch = self.source.job_epoch.wrapping_add(1);
                self.source.job_active = false;
                self.source.request = None;
                self.editing = None;
                e.status = "Импорт отменён. Проект не изменён.".into();
            }
            Action::SourceSetup(on) => {
                self.source.setup_open = on;
                self.source.native_page = 0;
            }
            Action::NativeLayerScroll(step) => {
                let Some(Artifact::SourceLayer { layer }) =
                    self.source.selected.and_then(|id| e.doc.model.record(id))
                else {
                    return Err("Выберите DWG".into());
                };
                let n = layer.native_dwg.as_ref().map_or(0, |d| d.layers.len());
                self.source.native_page = self
                    .source
                    .native_page
                    .saturating_add_signed(step as isize)
                    .min(n.saturating_sub(4));
            }
            Action::NativeLayerRole(index) | Action::NativeLayerVisibility(index) => {
                let id = self.source.selected.ok_or("Выберите DWG")?;
                self.update_source_setup(e, id, |setup, dwg| {
                    let name = &dwg.layers.get(index).ok_or("Слой не найден")?.name;
                    let mut rule = setup.rule(name);
                    if matches!(a, Action::NativeLayerRole(_)) {
                        let all = project::survey::LayerRole::all();
                        let current = all.iter().position(|v| *v == rule.role).unwrap_or_default();
                        rule.role = all[(current + 1) % all.len()];
                    } else {
                        if dwg.layers[index].off || dwg.layers[index].frozen {
                            return Err("Исходный слой выключен или заморожен в DWG. Оригинал не изменяется.".into());
                        }
                        rule.visible = !rule.visible;
                    }
                    setup.rules.insert(name.clone(), rule);
                    Ok(())
                })?;
            }
            Action::SourceAlignment(field) => {
                let id = self.source.selected.ok_or("Выберите DWG")?;
                self.open_editor(e, TextKind::SourceAlignment(id, field));
            }
            Action::SourceAlbum => {
                let id = self.source.selected.ok_or("Выберите исходные данные")?;
                let note = e
                    .doc
                    .model
                    .source_album(id)
                    .map_err(|x| operation_error("Не удалось связать источник", x))?;
                self.source.open = false;
                self.jump_note(e, note, size);
                e.status = "Создан лист альбома со ссылкой на сохранённый источник".into();
            }
            Action::SourceFromNote(id) => {
                self.source.open = true;
                self.source.select(&e.doc.model, id, size);
                e.status = "Исходник открыт из альбома".into();
            }
            Action::SourceCreateSite => {
                let id = self.source.selected.ok_or("Выберите DWG")?;
                e.doc
                    .model
                    .create_survey_site(id)
                    .map_err(|err| match err {
                        project::ProjectError::InvalidSite(reason) => reason,
                        other => {
                            eprintln!("Create site: {other}");
                            "Не удалось создать участок".into()
                        }
                    })?;
                self.views[Space::Concept as usize].initialized = false;
                self.views[Space::Detail as usize].initialized = false;
                self.detail_focus_epoch = self.detail_focus_epoch.wrapping_add(1);
                self.confirm_reload = false;
                e.status="Создан участок и исходный рельеф. Оригинал DWG сохранён. Откройте «Концепция».".into();
            }
            Action::PlantingOpen(on) => {
                self.planting_open = on;
                self.proposal = None;
            }
            Action::PlantingType(plant) => {
                self.planting.plant = plant;
                self.planting.spacing_m = (plant.dimensions()[3] + 1.).clamp(1., 30.);
                self.proposal = None;
            }
            Action::PlantingStep(delta) => {
                self.planting.spacing_m = (self.planting.spacing_m + delta).clamp(1., 30.);
                self.proposal = None;
            }
            Action::PlantingDensity(delta) => {
                self.planting.density = (self.planting.density + delta).clamp(0., 1.);
                self.proposal = None;
            }
            Action::PlantingSeed => {
                self.planting.seed = self.planting.seed.wrapping_add(1);
                self.proposal = None;
            }
            Action::PlantingPreview => {
                let id = self
                    .choice_record(Space::Concept)
                    .ok_or("Выберите область посадки")?;
                let proposal = e
                    .doc
                    .model
                    .propose_planting(id, self.planting)
                    .map_err(proposal_error)?;
                e.status = format!(
                    "Предложение: {} растений. Пока это только предпросмотр.",
                    proposal.plants.len()
                );
                self.proposal = Some(proposal);
            }
            Action::PlantingConfirm => {
                let proposal = self
                    .proposal
                    .as_ref()
                    .ok_or("Сначала постройте предпросмотр")?;
                let n = proposal.plants.len();
                e.doc
                    .model
                    .bake_planting(proposal)
                    .map_err(|x| operation_error("Не удалось применить", x))?;
                self.proposal = None;
                self.planting_open = false;
                self.confirm_reload = false;
                e.status =
                    format!("Добавлено {n} реальных растений. Отменить можно одним действием.");
            }
            Action::PathWidth(delta) => {
                let selected = self.selected(space).map(|sel| match sel {
                    Selection::Record(id) | Selection::Geometry(id) => id,
                });
                if self.tool != Tool::Path
                    && let Some(id) = selected
                    && let Some(path) = e.doc.model.path_design(id)
                {
                    let width = (path.width + delta).clamp(0.5, 20.);
                    let result = if e.doc.model.concept_path(id).is_some() {
                        e.doc.model.set_concept_path_width(id, width)
                    } else {
                        e.doc.model.set_site_path_width(id, width)
                    };
                    result.map_err(|x| operation_error("Ширина не изменена", x))?;
                    self.confirm_reload = false;
                } else {
                    self.path_width = (self.path_width + delta).clamp(0.5, 20.);
                }
            }
            Action::DesignHeight(delta) => {
                e.doc
                    .model
                    .offset_design_height(delta, false)
                    .map_err(|x| operation_error("Рельеф не изменён", x))?;
                self.confirm_reload = false;
                e.status = "Проектный рельеф изменён; исходные отметки сохранены".into();
            }
            Action::DesignReset => {
                e.doc
                    .model
                    .offset_design_height(0., true)
                    .map_err(|x| operation_error("Рельеф не изменён", x))?;
                self.confirm_reload = false;
                e.status = "Проектный рельеф возвращён к исходным отметкам".into();
            }
            Action::GroupMode => {
                if !self.draft.is_empty()
                    || self.drawing
                    || self.contour_drag.is_some()
                    || self.geometry_operation_active()
                {
                    return Err(
                        "Сначала завершите форму (Enter) или отмените (Esc), затем выберите группу"
                            .into(),
                    );
                }
                if space == Space::Vision {
                    return Err("Группы растений доступны в концепции и деталях".into());
                }
                if space == Space::Detail && !self.scene_primary {
                    self.detail_3d = false;
                }
                self.tool = Tool::Pick;
                self.group_mode = !self.group_mode;
                self.clear_drag();
                if self.group_mode
                    && self.group[space as usize].is_empty()
                    && let Some(Selection::Record(id)) = self.selected(space)
                    && self.groupable(&e.doc.model, space, id)
                {
                    self.group[space as usize].push(Selection::Record(id));
                }
                e.status = if self.maf_group_mode(&e.doc.model, space) {
                    if self.group_mode {
                        "Кликайте закреплённые МАФ; Shift+клик добавляет или убирает".into()
                    } else {
                        "Набор МАФ готов · выравнивание вдоль дорожки".into()
                    }
                } else if self.group_mode {
                    "Кликайте растения для добавления в группу".into()
                } else {
                    "Перетащите любой выбранный объект, чтобы переместить всю группу".into()
                };
            }
            Action::GroupClear => {
                self.group[space as usize].clear();
                self.group_mode = false;
                self.choose(space, None);
            }
            Action::Snap => {
                self.snap_on = !self.snap_on;
                e.status = if self.snap_on {
                    "Привязки включены"
                } else {
                    "Свободное рисование"
                }
                .into();
            }
            Action::BrushKind(kind) => {
                self.brush_kind = kind;
                self.brush_spacing = if kind == ConceptKind::Tree { 5. } else { 2. };
                self.update_brush(e);
            }
            Action::BrushSpacing(delta) => {
                self.brush_spacing = (self.brush_spacing + delta).clamp(0.5, 30.);
                self.update_brush(e);
            }
            Action::BrushCancel => {
                self.draft.clear();
                self.author.clear_draft();
                self.brush_preview.clear();
                self.brush_revision = None;
                self.drawing = false;
                e.status = "Штрих отменён".into();
            }
            Action::BrushApply => {
                if self.brush_revision != Some(e.doc.model.revision()) {
                    return Err("Нарисуйте новый штрих: проект изменился".into());
                }
                let note = self.note(&e.doc.model);
                let ids = e
                    .doc
                    .model
                    .apply_symbol_brush(&self.brush_preview, self.brush_kind, note)
                    .map_err(|x| operation_error("Кисть не применена", x))?;
                self.group[Space::Concept as usize] =
                    ids.iter().copied().map(Selection::Record).collect();
                self.choose(Space::Concept, ids.last().copied().map(Selection::Record));
                self.tool = Tool::Pick;
                self.group_mode = false;
                self.brush_revision = None;
                self.brush_preview.clear();
                self.draft.clear();
                self.author.clear_draft();
                self.confirm_reload = false;
                e.status = format!("Создано {} условных объектов одной операцией", ids.len());
            }
            Action::CreateCover(kind) => {
                let source = self.source(e).ok_or("Выберите концептуальную область")?;
                let (height_m, spacing_m) = if kind == project::planting::GroundCoverKind::Grass {
                    (0.09, 0.16)
                } else {
                    (0.35, 0.25)
                };
                self.change(
                    e,
                    Command::CreateGroundCover(project::planting::GroundCoverDraft {
                        source_surface: source,
                        kind,
                        density: 0.8,
                        height_m,
                        seed: 42,
                        spacing_m,
                    }),
                )?;
                let id = e.doc.model.records().last().ok_or("Область не создана")?.0;
                self.switch(e, Space::Detail, size);
                self.choose(Space::Detail, Some(Selection::Record(id)));
                self.group[Space::Detail as usize].clear();
                e.status =
                    "Создана самостоятельная почвопокровная область · исходный эскиз сохранён"
                        .into();
            }
            Action::CoverKind(_)
            | Action::CoverDensity(_)
            | Action::CoverHeight(_)
            | Action::CoverSpacing(_)
            | Action::CoverSeed
            | Action::CoverVisible => {
                let id = self
                    .choice_record(Space::Detail)
                    .ok_or("Выберите почвопокровную область")?;
                let Some(Artifact::GroundCover { cover }) = e.doc.model.record(id) else {
                    return Err("Выберите почвопокровную область".into());
                };
                let mut cover = cover.clone();
                match a {
                    Action::CoverKind(kind) => cover.kind = kind,
                    Action::CoverDensity(v) => cover.density = (cover.density + v).clamp(0., 1.),
                    Action::CoverHeight(v) => {
                        cover.height_m = (cover.height_m + v).clamp(0.02, 1.2)
                    }
                    Action::CoverSpacing(v) => {
                        cover.spacing_m = (cover.spacing_m + v).clamp(0.08, 2.)
                    }
                    Action::CoverSeed => cover.seed = cover.seed.wrapping_add(1),
                    Action::CoverVisible => cover.visible = !cover.visible,
                    _ => unreachable!(),
                }
                self.change(
                    e,
                    Command::ReplaceRecord {
                        id,
                        item: Artifact::GroundCover { cover },
                    },
                )?;
                e.status="Площадная спецификация обновлена; декоративные травинки не являются отдельными объектами".into();
            }
            Action::Catalog(action) => {
                if matches!(action, CatalogEdit::Open(_)) {
                    self.library.close();
                }
                self.edit_catalog(e, action, size)?;
            }
            Action::DesignGraph(action) => self.edit_design(e, action, size)?,
            Action::EditPathWidth => self.open_editor(e, TextKind::PathWidthNumber),
            Action::EditPathLabel(id) => self.open_editor(e, TextKind::PathLabel(id)),
            Action::DeleteConceptPath(id) => {
                e.doc.model.delete_concept_path(id).map_err(|x| {
                    operation_error(
                        "Дорожка не удалена; сначала отвяжите её от графа и ссылок",
                        x,
                    )
                })?;
                self.choose(space, None);
                self.confirm_reload = false;
                e.status = "Дорожка удалена · Ctrl+Z отменяет".into();
            }
            Action::EditPlantText(field) => {
                let id = self
                    .choice_record(Space::Detail)
                    .ok_or("Выберите растение")?;
                self.open_editor(e, TextKind::PlantText(id, field));
            }
            Action::DetailTypology(typology) => {
                let group = self.group_ids(Space::Concept);
                if space == Space::Concept && group.len() > 1 {
                    let ids = e
                        .doc
                        .model
                        .detail_symbol_group(&group, typology)
                        .map_err(|x| operation_error("Группа не детализирована", x))?;
                    self.switch(e, Space::Detail, size);
                    self.group[Space::Detail as usize] =
                        ids.iter().copied().map(Selection::Record).collect();
                    self.choose(Space::Detail, ids.last().copied().map(Selection::Record));
                    if !self.scene_primary {
                        self.detail_3d = false;
                    }
                    self.confirm_reload = false;
                    e.status = format!(
                        "Создано {} отдельных связанных растений одной операцией",
                        ids.len()
                    );
                    return Ok(());
                }
                let source = self
                    .source(e)
                    .ok_or("Выберите условный посадочный объект")?;
                let Some(Artifact::Symbol { symbol }) = e.doc.model.record(source) else {
                    return Err("Выберите условное растение".into());
                };
                let plant = typology.detail(source, symbol.position);
                let id = self.change(e, Command::Append(Artifact::Plant { plant }))?;
                self.switch(e, Space::Detail, size);
                self.choose(Space::Detail, Some(Selection::Record(id)));
                e.status = "Отдельный проектный экземпляр · вид и размер уточняются".into();
            }
            Action::ScheduleExport => self.open_editor(e, TextKind::ScheduleExport),
            Action::SourceExport => {
                let id = self
                    .source
                    .selected
                    .ok_or("Выберите исходный слой для выгрузки")?;
                self.open_editor(e, TextKind::SourceExport(id));
            }
            Action::SourceSelect(id) => {
                let size = dna_dock_rect(self, size).map_or(size, |r| r.size());
                self.source.select(&e.doc.model, id, size);
            }
            Action::SourceToggle(id) => {
                let Some(Artifact::SourceLayer { layer }) = e.doc.model.record(id) else {
                    return Err("Исходный слой не найден".into());
                };
                let mut layer = layer.clone();
                layer.visible = !layer.visible;
                self.change(
                    e,
                    Command::ReplaceRecord {
                        id,
                        item: Artifact::SourceLayer { layer },
                    },
                )?;
                self.source.data_ready = false;
            }
            Action::SourceScroll(d) => {
                self.source.page = self.source.page.saturating_add_signed(d as isize).min(
                    source_workspace::layers(&e.doc.model)
                        .count()
                        .saturating_sub(3),
                );
            }
            Action::Previous => self.cycle(e, false, size),
            Action::Next => self.cycle(e, true, size),
            Action::NewNote => {
                if self.scene_primary {
                    self.dna_dock = true;
                    self.views[Space::Vision as usize].initialized = false;
                }
                self.vision.album = false;
                self.source.open = false;
                self.open_editor(e, TextKind::NewNote);
            }
            Action::NewSheet => {
                if self.scene_primary {
                    self.dna_dock = true;
                }
                let id = self
                    .note(&e.doc.model)
                    .ok_or("Выберите идею для листа альбома")?;
                self.open_editor(e, TextKind::NewSheet(id));
            }
            Action::EditText => {
                let id = self
                    .choice_record(Space::Vision)
                    .ok_or("Сначала выберите карточку")?;
                self.open_editor(e, TextKind::Edit(id));
            }
            Action::ApplyText => self.apply_text(e)?,
            Action::CancelText => {
                if matches!(
                    self.editing.as_ref().map(|x| x.kind),
                    Some(TextKind::DetailAuthor(_))
                ) {
                    self.inspector_scroll =
                        self.detail_author.text_scroll.take().unwrap_or_default();
                }
                if matches!(
                    self.editing.as_ref().map(|x| x.kind),
                    Some(TextKind::Composition(_))
                ) {
                    self.inspector_scroll = self.composition.text_scroll.take().unwrap_or_default();
                }
                if matches!(
                    self.editing.as_ref().map(|x| x.kind),
                    Some(TextKind::VisionMediaPath(_))
                ) {
                    self.vision.cancel();
                }
                self.editing = None;
                e.status = "Редактирование отменено".into();
            }
            Action::GoNote(id) | Action::GoRecord(id) => self.jump_note(e, id, size),
            Action::LinkRemove(l) => self.link(e, l.from, l.to, true)?,
            Action::Finish if self.tool == Tool::Brush => {
                self.apply(e, Action::BrushApply, size)?
            }
            Action::Finish => {
                self.finish_draft(e)?;
                if let Some(pick) = self.guided.resume.take()
                    && let Some(id) = self.choice_record(Space::Concept)
                {
                    self.guided.open = true;
                    self.guided.pick = Some(pick);
                    self.guided.choose(&e.doc.model, id)?;
                    self.tool = Tool::Pick;
                    self.inspector_scroll = 0.;
                    e.status = "Исходная геометрия готова · выберите узор и предпросмотр".into();
                }
            }
            Action::Resize(delta) => {
                let mut ids = self.group_ids(Space::Concept);
                if ids.len() < 2 {
                    ids = vec![
                        self.choice_record(Space::Concept)
                            .ok_or("Выберите условный символ")?,
                    ];
                }
                let mut commands = Vec::new();
                for id in ids {
                    let Some(Artifact::Symbol { symbol }) = e.doc.model.record(id) else {
                        return Err("Выберите условный символ".into());
                    };
                    let mut symbol = symbol.clone();
                    symbol.diameter_m = (symbol.diameter_m + delta).max(0.3);
                    commands.push(Command::ReplaceRecord {
                        id,
                        item: Artifact::Symbol { symbol },
                    });
                }
                self.change(e, Command::Batch(commands))?;
                e.status = "Размер выбранных замыслов изменён".into();
            }
            Action::DetailBirch => self.detail_birch(e, size)?,
            Action::DetailPaving if e.native && e.doc.model.detail_view().is_some() => {
                self.switch(e, Space::Detail, size);
                detail_author::dispatch(e, self, detail_author::Edit::BeginConstruction)?;
            }
            Action::DetailPaving => self.detail_paving(e, size)?,
            Action::GoSource => {
                let id = self
                    .source(e)
                    .ok_or("Выберите объект со связанным замыслом")?;
                self.switch(e, Space::Concept, size);
                self.choose(Space::Concept, Some(Selection::Record(id)));
            }
            Action::AdjustPlant(f, delta) => self.adjust_plant(e, f, delta)?,
            Action::DetailView(on) => {
                if self.author.drag.is_some() {
                    return Err("Сначала завершите перетаскивание".into());
                }
                self.detail_3d = on;
                self.cursor = None;
                self.clear_drag();
                if on && !self.scene_primary && !self.navigation.is_free() {
                    self.detail_focus = self.choice_record(space);
                    self.detail_focus_epoch = self.detail_focus_epoch.wrapping_add(1);
                }
                e.status = if on {
                    "3D · ПКМ обзор · WASD/QE свободное движение · СКМ панорама · F фокус"
                } else {
                    "Сверху · прежний ракурс 3D и незавершённый контур сохранены"
                }
                .into();
            }
            Action::DetailCamera => {
                self.navigation.reset();
                self.detail_camera_preset = (self.detail_camera_preset + 1) % 3;
                self.detail_3d = true;
                self.detail_focus = None;
                self.detail_focus_epoch = self.detail_focus_epoch.wrapping_add(1);
                e.status = "Вид участка · смена ракурса".into();
            }
            Action::DetailOverview => {
                self.navigation.reset();
                self.detail_camera_preset = 0;
                self.detail_3d = true;
                self.clear_drag();
                self.detail_focus = None;
                self.detail_focus_epoch = self.detail_focus_epoch.wrapping_add(1);
                self.detail_distance = 1.;
                e.status = "Общий 3D-вид участка · реальные объекты проекта".into();
            }
            Action::PavingPage(page) => {
                self.paving_page = page;
                self.paving_layer_start = 0;
            }
            Action::PavingLayerScroll(delta) => {
                let n = self
                    .choice_record(Space::Detail)
                    .and_then(|id| e.doc.model.record(id))
                    .and_then(|a| match a {
                        Artifact::Paving { paving } => Some(
                            paving.layers.len()
                                + usize::from(self.paving_page == PavingPage::Quantities),
                        ),
                        _ => None,
                    })
                    .unwrap_or_default();
                self.paving_layer_start = self
                    .paving_layer_start
                    .saturating_add_signed(delta as isize)
                    .min(n.saturating_sub(3));
            }
            Action::Paving(action) => {
                let id = self
                    .choice_record(Space::Detail)
                    .ok_or("Выберите детальное покрытие")?;
                self.edit_paving(e, id, action)?;
            }
            Action::EditPavingNumber(field) => {
                let id = self
                    .choice_record(Space::Detail)
                    .ok_or("Выберите детальное покрытие")?;
                self.open_editor(e, TextKind::PavingNumber(id, field));
            }
            Action::DetailAge(age) => {
                self.detail_age = age.clamp(0., 1.);
            }
            Action::DetailEnvironment(field) => {
                let env = &mut self.detail_environment;
                match field {
                    0 => env.minutes = cycle_setting(env.minutes, &[480, 720, 960, 1140, 1320]),
                    1 => env.season = cycle_setting(env.season, &[127, 175, 278, 18]),
                    2 => env.weather = (env.weather + 1) % 5,
                    _ => env.quality = Some(env.quality.map_or(0, |q| (q + 1) % 3)),
                }
            }
            Action::SurfacePattern(pattern) => {
                let id = self
                    .choice_record(Space::Concept)
                    .ok_or("Выберите эскиз покрытия")?;
                let Some(Artifact::Surface { surface }) = e.doc.model.record(id) else {
                    return Err("Выберите эскиз покрытия".into());
                };
                let mut surface = surface.clone();
                surface.texture_ref = pattern.key();
                self.change(
                    e,
                    Command::ReplaceRecord {
                        id,
                        item: Artifact::Surface { surface },
                    },
                )?;
                e.status = "Рисунок эскиза изменён; технические параметры не назначены".into();
            }
            Action::Tint(tint) => {
                let id = self
                    .choice_record(Space::Concept)
                    .ok_or("Выберите эскиз покрытия")?;
                let Some(Artifact::Surface { surface }) = e.doc.model.record(id) else {
                    return Err("Выберите эскиз покрытия".into());
                };
                let mut surface = surface.clone();
                surface.tint = tint;
                self.change(
                    e,
                    Command::ReplaceRecord {
                        id,
                        item: Artifact::Surface { surface },
                    },
                )?;
                e.status = "Вид эскиза изменён; конструктивные параметры не назначены".into();
            }
        }
        Ok(())
    }
    fn card_at(&self, p: &Project, at: Vec2) -> Option<EntityId> {
        let size = self.card_size();
        vision_ids(p).into_iter().rev().find(|&id| {
            Rect::from_corners(self.card_position(p, id), self.card_position(p, id) + size)
                .contains(at)
        })
    }
    fn port_at(&self, p: &Project, at: Vec2) -> Option<EntityId> {
        let size = self.card_size();
        vision_ids(p).into_iter().rev().find(|&id| {
            matches!(p.record(id), Some(Artifact::Note { .. }))
                && (self.card_position(p, id) + Vec2::new(size.x, size.y * 0.5)).distance(at) < 14.
        })
    }
    fn plan_at(&self, p: &Project, space: Space, at: Vec2) -> Option<Selection> {
        let world = self.world(p, space, at);
        let aperture = 10. / f64::from(self.view(space).zoom);
        for (id, record) in p.records().iter().rev() {
            let points = match record {
                Artifact::ConceptAsset { asset } if space == Space::Concept => {
                    Some(asset.footprint())
                }
                Artifact::DetailedAsset { asset } if space == Space::Detail => {
                    Some(asset.footprint())
                }
                _ => None,
            };
            if let Some(points) = points
                && (spatial::contains_polygon(&points, world)
                    || points
                        .iter()
                        .zip(points.iter().cycle().skip(1))
                        .any(|(a, b)| {
                            geometry::closest_on_segment(world, *a, *b).distance(world) < aperture
                        }))
            {
                return Some(Selection::Record(*id));
            }
        }
        if space == Space::Detail {
            for (id, a) in p.records().iter().rev() {
                if let Artifact::Plant { plant } = a
                    && world.distance(plant.position) <= plant.mature_crown_m / 2. + aperture
                {
                    return Some(Selection::Record(*id));
                }
            }
        }
        for (id, a) in p.records().iter().rev() {
            if let Artifact::Symbol { symbol } = a
                && world.distance(symbol.position) <= symbol.diameter_m / 2. + aperture
            {
                return Some(Selection::Record(*id));
            }
        }
        if matches!(space, Space::Concept | Space::Detail) {
            // Pick native paths by the nearest authored axis inside its actual
            // width. At crossings choose the nearer axis, not insertion order.
            if let Some((id, _)) = p
                .concept_paths()
                .filter_map(|(id, path)| {
                    let Shape::Polyline { vertices } = &p.get(path.axis)?.shape else {
                        return None;
                    };
                    let distance = vertices
                        .windows(2)
                        .map(|line| {
                            geometry::closest_on_segment(world, line[0], line[1]).distance(world)
                        })
                        .min_by(f64::total_cmp)?;
                    (distance <= path.width_m / 2. + aperture).then_some((id, distance))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            {
                return Some(Selection::Record(id));
            }
        }
        if space == Space::Concept
            && let Some(site) = p.site()
        {
            for path in site.paths.iter().rev() {
                if let Some(Shape::Polyline { vertices }) = p.get(path.entity).map(|e| &e.shape)
                    && vertices.windows(2).any(|line| {
                        geometry::closest_on_segment(world, line[0], line[1]).distance(world)
                            <= path.width / 2. + aperture
                    })
                {
                    return Some(Selection::Geometry(path.entity));
                }
            }
        }
        if space == Space::Detail {
            for (id, a) in p.records().iter().rev() {
                if let Artifact::Paving { paving } = a
                    && let Some(Shape::Polygon { vertices }) =
                        p.get(paving.boundary).map(|e| &e.shape)
                    && spatial::contains_polygon(vertices, world)
                {
                    return Some(Selection::Record(*id));
                }
            }
        }
        let geometry = spatial::pick(
            p.shapes().filter(|(id, _)| {
                space != Space::Concept
                    || !p.records().iter().any(|(_, a)| {
                        matches!(a,Artifact::Paving{paving}if paving.boundary==*id)
                            || matches!(a,Artifact::GroundCover{cover}if cover.boundary==*id)
                    })
            }),
            world,
            aperture,
        )?;
        if space == Space::Detail
            && let Some((id, _)) = p
                .records()
                .iter()
                .rev()
                .find(|(_, a)| matches!(a,Artifact::Paving{paving}if paving.boundary==geometry))
        {
            return Some(Selection::Record(*id));
        }
        if space == Space::Detail
            && let Some((id, _)) =
                p.records().iter().rev().find(
                    |(_, a)| matches!(a,Artifact::GroundCover{cover} if cover.boundary==geometry),
                )
        {
            return Some(Selection::Record(*id));
        }
        if let Some((id, _)) = p
            .records()
            .iter()
            .rev()
            .find(|(_, a)| matches!(a,Artifact::Surface{surface} if surface.boundary==geometry))
        {
            return Some(Selection::Record(*id));
        }
        Some(Selection::Geometry(geometry))
    }
    pub(super) fn plan_contour(
        &self,
        model: &Project,
        space: Space,
    ) -> Option<(Selection, Contour)> {
        if space == Space::Vision
            || self.tool != Tool::Pick
            || self.group_mode
            || self.group[space as usize].len() > 1
            || self.catalog.open
            || self.library.open
            || self.guided.open
            || self.design.open
            || self.planting_open
        {
            return None;
        }
        let target = self.selected(space)?;
        if geometry_author::canonical(model, Some(target)).is_some() {
            return None;
        }
        // Detail's concept ghosts are not actual detail geometry; never edit an
        // independent concept boundary by mistake in the Detail workspace.
        if space == Space::Detail
            && matches!(target, Selection::Record(id) if matches!(model.record(id), Some(Artifact::Surface { .. })))
        {
            return None;
        }
        if space == Space::Concept
            && matches!(target, Selection::Record(id) if matches!(model.record(id), Some(Artifact::Paving { .. } | Artifact::GroundCover { .. })))
        {
            return None;
        }
        Some((target, Contour::from_record(model, contour_id(target))?))
    }
    pub(super) fn valid_contour_preview(&self, geometry_id: EntityId) -> Option<&Shape> {
        self.contour_drag
            .as_ref()
            .filter(|d| d.contour.geometry_id == geometry_id)?
            .preview
            .as_ref()
    }
    /// Ordered screen grips, culled into small screen buckets to keep dense
    /// generated networks responsive while remaining precise at higher zoom.
    /// The same list is used for hit-testing and drawing.
    fn contour_world_grips(&self, model: &Project, space: Space) -> Vec<(Grip, Point2)> {
        let Some((target, contour)) = self.plan_contour(model, space) else {
            return Vec::new();
        };
        let mut points = contour.grips();
        if let Some(d) = &self.contour_drag
            && d.target == target
        {
            points.clear();
            points.extend(d.points.iter().enumerate().map(|(index, &at)| {
                (
                    Grip {
                        kind: GripKind::Vertex,
                        index,
                    },
                    at,
                )
            }));
            for edge in 0..d.points.len().saturating_sub(usize::from(!contour.closed)) {
                let a = d.points[edge];
                let b = d.points[(edge + 1) % d.points.len()];
                points.push((
                    Grip {
                        kind: GripKind::Edge,
                        index: edge,
                    },
                    a.offset((b.x - a.x) * 0.5, (b.y - a.y) * 0.5),
                ));
            }
        }
        if let Some((selected, grip)) = self.contour_grip
            && selected == target
            && let Some(i) = points.iter().position(|(g, _)| *g == grip)
        {
            points.swap(0, i);
        }
        points
    }
    pub(super) fn plan_grips(&self, model: &Project, space: Space) -> Vec<(Grip, Vec2)> {
        if self.scene_visible(space) {
            return Vec::new();
        }
        cull_grips(
            self.contour_world_grips(model, space)
                .into_iter()
                .map(|(grip, point)| (grip, self.local_position(model, space, point))),
        )
    }
    pub(super) fn scene_grips(
        &self,
        model: &Project,
        space: Space,
        projection: &DetailProjection,
        viewport: Rect,
    ) -> Vec<(Grip, Vec2)> {
        if !self.scene_visible(space) {
            return Vec::new();
        }
        cull_grips(
            self.contour_world_grips(model, space)
                .into_iter()
                .filter_map(|(grip, point)| {
                    scene_point(projection, viewport, point).map(|at| (grip, at))
                }),
        )
    }
    fn start_contour_drag(&mut self, e: &mut Editor, at: Vec2) -> bool {
        let space = e.doc.active;
        let Some((target, contour)) = self.plan_contour(&e.doc.model, space) else {
            return false;
        };
        let Some((grip, _)) = self
            .plan_grips(&e.doc.model, space)
            .into_iter()
            .map(|(g, p)| (g, p.distance(at)))
            .filter(|(_, d)| *d <= 9.)
            .min_by(|a, b| {
                a.1.total_cmp(&b.1)
                    .then_with(|| match (a.0.kind, b.0.kind) {
                        (GripKind::Vertex, GripKind::Edge) => std::cmp::Ordering::Less,
                        (GripKind::Edge, GripKind::Vertex) => std::cmp::Ordering::Greater,
                        _ => a.0.index.cmp(&b.0.index),
                    })
            })
        else {
            return false;
        };
        self.begin_contour_drag(e, at, target, contour, grip);
        true
    }
    fn begin_contour_drag(
        &mut self,
        e: &mut Editor,
        at: Vec2,
        target: Selection,
        contour: Contour,
        grip: Grip,
    ) {
        let space = e.doc.active;
        self.contour_grip = Some((target, grip));
        self.inspector_scroll = 0.;
        self.drag = Some(Drag {
            target,
            start: at,
            delta: Vec2::ZERO,
            space,
            vertex: (grip.kind == GripKind::Vertex).then_some(grip.index),
        });
        self.contour_drag = Some(ContourDrag {
            target,
            space,
            grip,
            start: at,
            points: contour.points().to_vec(),
            contour,
            preview: None,
            error: None,
            snap: None,
            edit: None,
        });
        e.status = if grip.kind == GripKind::Vertex {
            "Перетащите вершину · Delete удаляет · точный ввод справа"
        } else {
            "Клик по плюсу вставляет вершину · перетаскивание сдвигает ребро"
        }
        .into();
    }
    fn update_contour_drag(&mut self, model: &Project, at: Vec2) {
        let Some(mut d) = self.contour_drag.take() else {
            return;
        };
        let delta = at - d.start;
        d.error = None;
        d.preview = None;
        d.snap = None;
        d.edit = None;
        d.points = d.contour.points().to_vec();
        if delta.length() >= 3. {
            let shift = delta / self.view(d.space).zoom;
            if let Some(base) = d.contour.grip_position(d.grip) {
                let mut dest = base.offset(f64::from(shift.x), -f64::from(shift.y));
                if self.snap_on {
                    let hidden: std::collections::BTreeSet<_> = if d.space == Space::Concept {
                        model
                            .records()
                            .iter()
                            .filter_map(|(_, r)| match r {
                                Artifact::Paving { paving } => Some(paving.boundary),
                                Artifact::GroundCover { cover } => Some(cover.boundary),
                                _ => None,
                            })
                            .collect()
                    } else {
                        Default::default()
                    };
                    if let Some(snap) = spatial::snap(
                        model
                            .shapes()
                            .filter(|(id, _)| *id != d.contour.geometry_id && !hidden.contains(id)),
                        dest,
                        8. / f64::from(self.view(d.space).zoom),
                    ) {
                        dest = snap.at;
                        d.snap = Some(dest);
                    }
                }
                let edit = match d.grip.kind {
                    GripKind::Vertex => ContourEdit::MoveVertex {
                        index: d.grip.index,
                        at: dest,
                    },
                    GripKind::Edge => ContourEdit::MoveEdge {
                        edge: d.grip.index,
                        delta: Point2::new(dest.x - base.x, dest.y - base.y),
                    },
                };
                d.edit = Some(edit);
                if let Ok(points) = d.contour.candidate_points(edit) {
                    d.points = points;
                }
                match d.contour.candidate(edit) {
                    Ok(shape) => d.preview = Some(shape),
                    Err(error) => d.error = Some(error),
                }
            }
        }
        self.contour_drag = Some(d);
    }
    fn start_scene_contour(
        &mut self,
        e: &mut Editor,
        projection: &DetailProjection,
        viewport: Rect,
        local: Vec2,
    ) -> Option<SceneDrag> {
        let space = e.doc.active;
        let (target, contour) = self.plan_contour(&e.doc.model, space)?;
        let grip = self
            .scene_grips(&e.doc.model, space, projection, viewport)
            .into_iter()
            .map(|(g, p)| (g, p.distance(local)))
            .filter(|(_, d)| *d <= 9.)
            .min_by(|a, b| {
                a.1.total_cmp(&b.1)
                    .then_with(|| match (a.0.kind, b.0.kind) {
                        (GripKind::Vertex, GripKind::Edge) => std::cmp::Ordering::Less,
                        (GripKind::Edge, GripKind::Vertex) => std::cmp::Ordering::Greater,
                        _ => a.0.index.cmp(&b.0.index),
                    })
            })?
            .0;
        let start = projection.ground(detail_uv(viewport, local)?)?;
        // Do not drag a screen-overlapping grip on the far side of a ridge:
        // the frozen ray must actually meet the selected grip's neighbourhood.
        if start.distance(contour.grip_position(grip)?)
            > ground_aperture(projection, viewport, local) * 1.5
        {
            return None;
        }
        let drag = SceneDrag {
            projection: projection.clone(),
            viewport,
            id: contour.record_id,
            start,
            screen: local,
            revision: e.doc.model.revision(),
        };
        self.begin_contour_drag(e, local, target, contour, grip);
        Some(drag)
    }
    fn update_scene_contour(
        &mut self,
        model: &Project,
        drag: &SceneDrag,
        local: Vec2,
        viewport: Rect,
    ) {
        let Some(mut d) = self.contour_drag.take() else {
            return;
        };
        d.error = None;
        d.preview = None;
        d.snap = None;
        d.edit = None;
        d.points = d.contour.points().to_vec();
        if local.distance(drag.screen) >= 3. {
            let delta = drag.delta(local, viewport, model.revision());
            if let (Some(delta), Some(base)) = (delta, d.contour.grip_position(d.grip)) {
                let mut dest = base.offset(delta.x, delta.y);
                if self.snap_on {
                    let hidden: std::collections::BTreeSet<_> = if d.space == Space::Concept {
                        model
                            .records()
                            .iter()
                            .filter_map(|(_, r)| match r {
                                Artifact::Paving { paving } => Some(paving.boundary),
                                Artifact::GroundCover { cover } => Some(cover.boundary),
                                _ => None,
                            })
                            .collect()
                    } else {
                        Default::default()
                    };
                    // World aperture derived from the actual ray footprint, with
                    // a screen distance guard against grazing-angle jumps.
                    let aperture = ground_aperture(&drag.projection, viewport, local);
                    if let Some(snap) = spatial::snap(
                        model
                            .shapes()
                            .filter(|(id, _)| *id != d.contour.geometry_id && !hidden.contains(id)),
                        dest,
                        aperture,
                    ) && let (Some(a), Some(b)) = (
                        scene_point(&drag.projection, viewport, dest),
                        scene_point(&drag.projection, viewport, snap.at),
                    ) && a.distance(b) <= 9.
                    {
                        dest = snap.at;
                        d.snap = Some(dest);
                    }
                }
                let edit = match d.grip.kind {
                    GripKind::Vertex => ContourEdit::MoveVertex {
                        index: d.grip.index,
                        at: dest,
                    },
                    GripKind::Edge => ContourEdit::MoveEdge {
                        edge: d.grip.index,
                        delta: Point2::new(dest.x - base.x, dest.y - base.y),
                    },
                };
                d.edit = Some(edit);
                if let Ok(points) = d.contour.candidate_points(edit) {
                    d.points = points;
                }
                match d.contour.candidate(edit).and_then(|shape| {
                    if let Some(tin) = drag.projection.tin() {
                        d.contour.validate_tin(&shape, tin)?;
                    }
                    Ok(shape)
                }) {
                    Ok(shape) => d.preview = Some(shape),
                    Err(error) => d.error = Some(error),
                }
            } else {
                d.error = Some("Указатель вне видимого рельефа или сцена изменилась".into());
            }
        }
        self.contour_drag = Some(d);
    }
    pub(super) fn scene_draft_point(
        &self,
        model: &Project,
        projection: &DetailProjection,
        viewport: Rect,
        local: Vec2,
    ) -> Option<(Point2, bool)> {
        let world = projection.ground(detail_uv(viewport, local)?)?;
        if self.snap_on {
            let hidden: std::collections::BTreeSet<_> = model
                .records()
                .iter()
                .filter_map(|(_, r)| match r {
                    Artifact::Paving { paving } => Some(paving.boundary),
                    Artifact::GroundCover { cover } => Some(cover.boundary),
                    _ => None,
                })
                .collect();
            if let Some(snap) = spatial::snap(
                model.shapes().filter(|(id, _)| !hidden.contains(id)),
                world,
                ground_aperture(projection, viewport, local),
            ) && scene_point(projection, viewport, snap.at)
                .is_some_and(|at| at.distance(local) <= 9.)
            {
                return Some((snap.at, true));
            }
        }
        Some((world, false))
    }
    fn press_scene_draft(
        &mut self,
        e: &mut Editor,
        projection: &DetailProjection,
        viewport: Rect,
        local: Vec2,
    ) -> Result<(), String> {
        if geometry_author::enabled(self, e) {
            let (point, _) =
                geometry_author::snapped(self, &e.doc.model, projection, viewport, local, None)
                    .ok_or("Нет точки на рельефе")?;
            self.cursor = Some(local);
            return geometry_author::press(self, e, point);
        }
        let (point, _) = self
            .scene_draft_point(&e.doc.model, projection, viewport, local)
            .ok_or("Нет точки на видимом рельефе")?;
        if self.draft.len() >= 4096 {
            return Err("Слишком много вершин".into());
        }
        if self
            .draft
            .last()
            .is_some_and(|last| last.distance(point) < geometry::TOLERANCE_M)
        {
            return Err("Выберите отличающуюся точку".into());
        }
        self.draft.push(point);
        self.cursor = Some(local);
        e.status = format!(
            "{} вершин · Enter: закончить · Esc: отменить · камера свободна",
            self.draft.len()
        );
        Ok(())
    }
    fn commit_contour(
        &mut self,
        e: &mut Editor,
        contour: &Contour,
        edit: ContourEdit,
    ) -> Result<(), String> {
        if self.scene_visible(e.doc.active)
            && let Some(site) = e.doc.model.site()
        {
            let tin = site.terrain.build().map_err(|err| {
                format!("Рельеф недоступен: {}", contour_edit::terrain_reason(err))
            })?;
            contour.commit_on_tin(&mut e.doc.model, edit, &tin)?;
        } else {
            contour.commit(&mut e.doc.model, edit)?;
        }
        self.confirm_reload = false;
        self.design.prune(&e.doc.model);
        self.guided.prune(&e.doc.model);
        self.proposal = None;
        Ok(())
    }
    fn release_contour(&mut self, e: &mut Editor, at: Vec2) -> Result<(), String> {
        self.update_contour_drag(&e.doc.model, at);
        self.finish_contour_drag(e)
    }
    fn finish_contour_drag(&mut self, e: &mut Editor) -> Result<(), String> {
        let d = self
            .contour_drag
            .take()
            .ok_or("Нет перетаскивания контура")?;
        self.drag = None;
        if let Some(error) = d.error {
            return Err(error);
        }
        if let Some(edit) = d.edit {
            self.commit_contour(e, &d.contour, edit)?;
            e.status = "Контур изменён · одна отменяемая команда".into();
        } else if d.grip.kind == GripKind::Edge {
            let at = d.contour.edge_midpoint(d.grip.index).ok_or("Нет ребра")?;
            self.commit_contour(
                e,
                &d.contour,
                ContourEdit::InsertAfter {
                    edge: d.grip.index,
                    at,
                },
            )?;
            self.contour_grip = Some((
                d.target,
                Grip {
                    kind: GripKind::Vertex,
                    index: d.grip.index + 1,
                },
            ));
            e.status = "Вершина добавлена · одна отменяемая команда".into();
        } else {
            e.status = "Выбрана вершина · точные координаты справа".into();
        }
        Ok(())
    }
    pub fn press(&mut self, e: &mut Editor, at: Vec2) -> Result<(), String> {
        if self.editing.is_some() {
            return Err("Сначала примените или отмените редактирование".into());
        }
        let space = e.doc.active;
        if self.library.armed.is_some() && space != Space::Vision {
            let world = self.world(&e.doc.model, space, at);
            if asset_editor::place(e, self, world, Vec2::ZERO)? {
                return Ok(());
            }
        }
        if space == Space::Concept && self.guided.open {
            if self.guided.pick.is_some() {
                if let Some(id) = self.pick_guided(&e.doc.model, at) {
                    self.guided.choose(&e.doc.model, id)?;
                    self.choose(space, Some(Selection::Record(id)));
                    e.status = "Источник выбран".into();
                } else {
                    e.status = "Кликните подходящий видимый контур или дорожку".into();
                }
            } else {
                let selected = self.plan_at(&e.doc.model, space, at);
                self.choose(space, selected);
            }
            return Ok(());
        }
        if space == Space::Vision {
            if self.vision.album {
                return Ok(());
            }
            if let Some(id) = self.port_at(&e.doc.model, at) {
                self.wire = Some(id);
                self.cursor = Some(at);
                e.status = "Протяните связь к другой идее".into();
                return Ok(());
            }
            if let Some(id) = self.card_at(&e.doc.model, at) {
                if self.tool == Tool::Connect {
                    if let Some(from) = self.wire.take() {
                        self.link(e, from, id, false)?;
                    } else if matches!(e.doc.model.record(id), Some(Artifact::Note { .. })) {
                        self.wire = Some(id);
                        self.cursor = Some(at);
                        e.status = "Выберите другую идею для связи".into();
                    }
                    return Ok(());
                }
                self.choose(space, Some(Selection::Record(id)));
                self.drag = Some(Drag {
                    target: Selection::Record(id),
                    start: at,
                    delta: Vec2::ZERO,
                    space,
                    vertex: None,
                });
            } else {
                self.choose(space, None);
            }
        } else if space == Space::Concept && self.tool != Tool::Pick {
            let world = self.world(&e.doc.model, space, at);
            match self.tool {
                Tool::Tree => self.place_symbol(e, ConceptKind::Tree, world)?,
                Tool::Shrub => self.place_symbol(e, ConceptKind::Shrub, world)?,
                Tool::Mass => self.place_symbol(e, ConceptKind::PlantingMass, world)?,
                Tool::Brush => {
                    self.draft = vec![world];
                    self.drawing = true;
                    self.brush_revision = Some(e.doc.model.revision());
                    self.update_brush(e);
                }
                Tool::Sketch => {
                    self.draft = vec![world];
                    self.drawing = true;
                }
                Tool::Path => {
                    let radius = 8. / f64::from(self.view(space).zoom);
                    let world = if self.snap_on {
                        spatial::snap(e.doc.model.shapes(), world, radius)
                            .map_or(world, |snap| snap.at)
                    } else {
                        world
                    };
                    self.draft.push(world);
                    self.cursor = Some(at);
                }
                Tool::Area | Tool::Mask => {
                    let world = if self.snap_on && self.tool == Tool::Mask {
                        spatial::snap(
                            e.doc.model.shapes(),
                            world,
                            6. / f64::from(self.view(space).zoom),
                        )
                        .map_or(world, |snap| snap.at)
                    } else {
                        world
                    };
                    self.draft.push(world);
                    self.cursor = Some(at);
                }
                _ => {}
            }
        } else {
            if self.group_mode {
                return self.toggle_group(e, at);
            }
            if self.start_contour_drag(e, at) {
                return Ok(());
            }
            self.contour_grip = None;
            let selected = self.plan_at(&e.doc.model, space, at);
            if selected.is_none_or(|target| !self.group[space as usize].contains(&target)) {
                self.group[space as usize].clear();
            }
            self.choose(space, selected);
            if let Some(target) = selected {
                let ghost = space == Space::Detail
                    && matches!(target,Selection::Record(id) if matches!(e.doc.model.record(id),Some(Artifact::Symbol{..}|Artifact::Surface{..})));
                if !ghost {
                    self.drag = Some(Drag {
                        target,
                        start: at,
                        delta: Vec2::ZERO,
                        space,
                        vertex: None,
                    });
                }
            }
        }
        Ok(())
    }
    pub fn motion(&mut self, e: &Editor, at: Vec2) {
        if let Some(d) = &mut self.drag {
            d.delta = at - d.start;
        }
        if self.contour_drag.is_some() {
            self.update_contour_drag(&e.doc.model, at);
            return;
        }
        if self.wire.is_some() || matches!(self.tool, Tool::Area | Tool::Mask | Tool::Path) {
            self.cursor = Some(at);
        }
        if self.drawing {
            let world = self.world(&e.doc.model, e.doc.active, at);
            if self
                .draft
                .last()
                .is_none_or(|p| p.distance(world) > 6. / f64::from(self.view(e.doc.active).zoom))
            {
                if self.draft.len() < 4096 {
                    self.draft.push(world);
                }
                if self.tool == Tool::Brush {
                    self.update_brush(e);
                }
            }
        }
    }
    fn move_target(&mut self, e: &mut Editor, d: Drag) -> Result<(), String> {
        if d.delta.length() < 3. {
            return Ok(());
        }
        let shift = d.delta / self.view(d.space).zoom;
        if d.space == Space::Vision {
            let Selection::Record(id) = d.target else {
                return Ok(());
            };
            let p = vision_position(&e.doc.model, id);
            let mut layout = e.doc.model.vision().clone();
            layout.positions.insert(
                id,
                CanvasPoint::new(p.x + f64::from(shift.x), p.y + f64::from(shift.y)),
            );
            self.change(e, Command::SetVision(Box::new(layout)))?;
            e.status = "Положение карточки сохранено".into();
            return Ok(());
        }
        let dx = f64::from(shift.x);
        let dy = -f64::from(shift.y);
        if let Selection::Record(id) = d.target
            && matches!(
                e.doc.model.record(id),
                Some(Artifact::ConceptAsset { .. } | Artifact::DetailedAsset { .. })
            )
        {
            return self.move_detail_world(e, id, Point2::new(dx, dy));
        }
        if d.vertex.is_none() {
            let id = match d.target {
                Selection::Record(id) | Selection::Geometry(id) => id,
            };
            if let Some(contour) = Contour::from_record(&e.doc.model, id) {
                self.commit_contour(
                    e,
                    &contour,
                    ContourEdit::Translate {
                        delta: Point2::new(dx, dy),
                    },
                )?;
                e.status = "Контур перенесён · одна отменяемая команда".into();
                return Ok(());
            }
        }
        if let Some(index) = d.vertex
            && let Selection::Record(id) = d.target
            && let Some((_, path)) = e.doc.model.concept_path(id)
        {
            let axis = path.axis;
            let mut vertices = match e.doc.model.get(axis).map(|e| &e.shape) {
                Some(Shape::Polyline { vertices }) => vertices.clone(),
                _ => return Err("Ось дорожки не найдена".into()),
            };
            let last = vertices.len().saturating_sub(1);
            let closed = last >= 3 && vertices.first() == vertices.last();
            let pt = vertices.get_mut(index).ok_or("Вершина не найдена")?;
            *pt = pt.offset(dx, dy);
            if closed && index == 0 {
                vertices[last] = vertices[0];
            } else if closed && index == last {
                vertices[0] = vertices[last];
            }

            self.change(
                e,
                Command::Replace {
                    id: axis,
                    shape: Shape::Polyline { vertices },
                },
            )?;
            e.status = "Вершина оси изменена · одна отменяемая команда".into();
            return Ok(());
        }
        if self.group[d.space as usize].len() > 1
            && self.group[d.space as usize].contains(&d.target)
        {
            if self.maf_group_mode(&e.doc.model, d.space) {
                return Err("Для набора МАФ используйте выравнивание вдоль дорожки".into());
            }
            let mut commands = vec![];
            let terrain = e
                .doc
                .model
                .site()
                .map(|s| s.terrain.build())
                .transpose()
                .map_err(|_| "Проектный рельеф недоступен")?;
            for id in self.group_ids(d.space) {
                match e.doc.model.record(id) {
                    Some(Artifact::Symbol { symbol }) if d.space == Space::Concept => {
                        let mut symbol = symbol.clone();
                        symbol.position = symbol.position.offset(dx, dy);
                        commands.push(Command::ReplaceRecord {
                            id,
                            item: Artifact::Symbol { symbol },
                        });
                    }
                    Some(Artifact::Plant { plant }) if d.space == Space::Detail => {
                        let mut plant = plant.clone();
                        plant.position = plant.position.offset(dx, dy);
                        if terrain
                            .as_ref()
                            .is_some_and(|t| t.sample(plant.position).is_none())
                        {
                            return Err("Группа не перенесена: часть растений вне рельефа".into());
                        }
                        commands.push(Command::ReplaceRecord {
                            id,
                            item: Artifact::Plant { plant },
                        });
                    }
                    _ => return Err("Неоднородная группа; перемещение отменено".into()),
                }
            }
            let n = commands.len();
            self.change(e, Command::Batch(commands))?;
            e.status = format!("Перемещено {n} объектов одной операцией");
            return Ok(());
        }
        if d.space == Space::Detail
            && let Selection::Record(id) = d.target
            && matches!(
                e.doc.model.record(id),
                Some(Artifact::Plant { .. } | Artifact::Paving { .. })
            )
        {
            return self.move_detail_world(e, id, Point2::new(dx, dy));
        }
        let cmd = match d.target {
            Selection::Geometry(id) => Command::Transform {
                id,
                transform: Similarity2::translation(dx, dy),
            },
            Selection::Record(id) => match e.doc.model.record(id) {
                Some(Artifact::Symbol { symbol }) if d.space == Space::Concept => {
                    let mut symbol = symbol.clone();
                    symbol.position = symbol.position.offset(dx, dy);
                    Command::ReplaceRecord {
                        id,
                        item: Artifact::Symbol { symbol },
                    }
                }
                Some(Artifact::Plant { plant }) if d.space == Space::Detail => {
                    let mut plant = plant.clone();
                    plant.position = plant.position.offset(dx, dy);
                    Command::ReplaceRecord {
                        id,
                        item: Artifact::Plant { plant },
                    }
                }
                Some(Artifact::ConceptPath { path })
                    if matches!(d.space, Space::Concept | Space::Detail) =>
                {
                    Command::Transform {
                        id: path.axis,
                        transform: Similarity2::translation(dx, dy),
                    }
                }
                Some(Artifact::Surface { surface }) if d.space == Space::Concept => {
                    Command::Transform {
                        id: surface.boundary,
                        transform: Similarity2::translation(dx, dy),
                    }
                }
                Some(Artifact::GroundCover { cover }) if d.space == Space::Detail => {
                    Command::Transform {
                        id: cover.boundary,
                        transform: Similarity2::translation(dx, dy),
                    }
                }
                Some(Artifact::Paving { paving }) if d.space == Space::Detail => {
                    Command::Transform {
                        id: paving.boundary,
                        transform: Similarity2::translation(dx, dy),
                    }
                }
                _ => return Ok(()),
            },
        };
        self.change(e, cmd)?;
        e.status = "Объект перенесён в своём пространстве".into();
        Ok(())
    }
    pub fn release(&mut self, e: &mut Editor, at: Vec2) -> Result<(), String> {
        if self.contour_drag.is_some() {
            return self.release_contour(e, at);
        }
        if let Some(from) = self.wire
            && self.tool != Tool::Connect
        {
            self.wire = None;
            self.cursor = None;
            if let Some(to) = self.card_at(&e.doc.model, at)
                && from != to
            {
                self.link(e, from, to, false)?;
            }
        }
        if let Some(d) = self.drag.take() {
            self.move_target(e, d)?;
        }
        if self.drawing {
            self.drawing = false;
            if self.tool == Tool::Brush {
                self.update_brush(e);
                e.status = format!(
                    "Предпросмотр кисти: {} · Enter: применить",
                    self.brush_preview.len()
                );
                return Ok(());
            }
            if self.draft.len() >= 2 {
                self.finish_draft(e)?;
            } else {
                self.draft.clear();
                self.author.clear_draft();
            }
        }
        Ok(())
    }
    fn key(
        &mut self,
        e: &mut Editor,
        key: KeyCode,
        ctrl: bool,
        shift: bool,
        text: Option<&str>,
        size: Vec2,
    ) {
        if e.native && self.session.blocks_scene() && !self.asset_studio.open {
            use super::project_session::Action as P;
            if key == KeyCode::Escape {
                self.action(e, Action::Project(P::Cancel), size);
            } else if self.session.path_editing() {
                if matches!(key, KeyCode::Enter | KeyCode::NumpadEnter) {
                    self.action(e, Action::Project(P::SubmitPath), size)
                } else {
                    self.session.path_key(key, ctrl, text);
                }
            } else if self.session.home && ctrl && key == KeyCode::KeyN {
                self.action(e, Action::Project(P::New), size);
            } else if self.session.home && ctrl && key == KeyCode::KeyO {
                self.action(e, Action::Project(P::Open), size);
            }
            return;
        }
        if ctrl && key == KeyCode::KeyK && !self.asset_studio.open {
            self.action(e, Action::PaletteOpen, size);
            return;
        }
        if self.palette.open {
            if key == KeyCode::Escape {
                self.palette.close();
                return;
            }
            if ctrl && key == KeyCode::KeyA {
                self.palette.select_all = true;
                return;
            }
            if key == KeyCode::Backspace {
                self.palette.backspace();
            } else if !ctrl
                && !matches!(
                    key,
                    KeyCode::Enter
                        | KeyCode::NumpadEnter
                        | KeyCode::ArrowUp
                        | KeyCode::ArrowDown
                        | KeyCode::Tab
                        | KeyCode::Home
                        | KeyCode::End
                )
                && let Some(t) = text
            {
                self.palette.push(t);
            }
            let results = command_palette::entries(self, e);
            self.palette.normalize(&results);
            match key {
                KeyCode::ArrowUp => self.palette.step(&results, -1),
                KeyCode::ArrowDown => self.palette.step(&results, 1),
                KeyCode::Tab => self.palette.step(&results, if shift { -1 } else { 1 }),
                KeyCode::Home => {
                    if let Some(i) = results.iter().position(|r| r.enabled) {
                        self.palette.selected = i;
                        self.palette.reveal(results.len());
                    }
                }
                KeyCode::End => {
                    if let Some(i) = results.iter().rposition(|r| r.enabled) {
                        self.palette.selected = i;
                        self.palette.reveal(results.len());
                    }
                }
                KeyCode::Enter | KeyCode::NumpadEnter => {
                    self.action(e, Action::PaletteChoose(self.palette.selected), size)
                }
                _ => {}
            }
            return;
        }
        if let Some(edit) = &mut self.editing {
            if key == KeyCode::Escape {
                self.action(e, Action::CancelText, size);
                return;
            }
            if matches!(key, KeyCode::Enter | KeyCode::NumpadEnter) {
                if shift
                    && !ctrl
                    && matches!(
                        edit.kind,
                        TextKind::NewNote | TextKind::NewSheet(_) | TextKind::Edit(_)
                    )
                {
                    edit.buffer.push('\n');
                } else {
                    self.action(e, Action::ApplyText, size);
                }
                return;
            }
            if ctrl && key == KeyCode::KeyA {
                edit.select_all = true;
                return;
            }
            if key == KeyCode::Backspace {
                if edit.select_all {
                    edit.buffer.clear();
                    edit.select_all = false;
                } else {
                    edit.buffer.pop();
                }
                return;
            }
            if !ctrl && let Some(t) = text {
                if edit.select_all {
                    edit.buffer.clear();
                    edit.select_all = false;
                }
                edit.buffer.extend(
                    t.chars()
                        .filter(|c| !c.is_control())
                        .take(8192usize.saturating_sub(edit.buffer.len())),
                );
            }
            return;
        }
        if !self.asset_studio.open && key == KeyCode::Escape && self.detail_operation_active() {
            self.action(e, Action::DetailAuthor(detail_author::Edit::Cancel), size);
            return;
        }
        if self.asset_studio.open {
            if key == KeyCode::Escape {
                self.action(e, Action::AssetStudio(asset_studio::Edit::Close), size);
            }
            return;
        }
        if self.asset_studio.armed && key == KeyCode::Escape {
            self.action(
                e,
                Action::AssetStudio(asset_studio::Edit::CancelPlacement),
                size,
            );
            return;
        }
        if ctrl && key == KeyCode::Period {
            self.action(e, Action::ToggleInspector, size);
            return;
        }
        if self.composition.open && !ctrl {
            if key == KeyCode::Escape {
                if self.composition.pick.take().is_some() {
                    e.status = "Выбор источника отменён".into();
                } else {
                    self.action(
                        e,
                        Action::Composition(composition_author::Edit::Close),
                        size,
                    );
                }
            } else {
                let view = match key {
                    KeyCode::Digit1 => Some(Action::DetailView(true)),
                    KeyCode::Digit2 => Some(Action::DetailView(false)),
                    KeyCode::KeyF => Some(Action::Fit),
                    _ => None,
                };
                if let Some(action) = view {
                    self.action(e, action, size);
                }
            }
            return;
        }
        if key == KeyCode::Escape {
            if self.library.armed.take().is_some() {
                e.status = "Размещение отменено".into();
                return;
            }
            if self.contour_drag.is_some() {
                self.clear_drag();
                e.status = "Изменение контура отменено".into();
                return;
            }
            if self.contour_grip.take().is_some()
                && self.plan_contour(&e.doc.model, e.doc.active).is_some()
            {
                e.status = "Свойства объекта".into();
                return;
            }
            if self.guided.open {
                if self.guided.pick.take().is_some() {
                    return;
                }
                if self.guided.preview.is_some() || self.guided.busy {
                    self.action(e, Action::Guided(GuidedEdit::ClearPreview), size);
                } else {
                    self.action(e, Action::Guided(GuidedEdit::Close), size);
                }
                return;
            }
            if self.guided.resume.take().is_some() {
                self.draft.clear();
                self.author.clear_draft();
                self.drawing = false;
                self.tool = Tool::Pick;
                self.guided.open = true;
                e.status = "Рисование отменено".into();
                return;
            }
            if self.catalog.open {
                let action = if self.catalog.material_pick.is_some() {
                    CatalogEdit::PickBack
                } else if self.catalog.selected.is_some() || self.catalog.snapshot_object.is_some()
                {
                    CatalogEdit::Back
                } else {
                    CatalogEdit::Close
                };
                self.action(e, Action::Catalog(action), size);
                return;
            }
            if e.doc.active == Space::Vision && self.source.open {
                if self.source.setup_open {
                    self.action(e, Action::SourceSetup(false), size);
                } else {
                    self.action(e, Action::VisionSources(false), size);
                }
                return;
            }
        }
        if self.design.open
            && e.doc.active == Space::Concept
            && !ctrl
            && !matches!(key, KeyCode::F1 | KeyCode::F2 | KeyCode::F3)
        {
            let action = match key {
                KeyCode::Delete if !self.design.plan => Some(DesignEdit::Delete),
                KeyCode::KeyN if !self.design.plan => Some(DesignEdit::AddPalette(true)),
                KeyCode::KeyF => Some(DesignEdit::Fit),
                KeyCode::Escape => {
                    let transient = self.design.pending.is_some()
                        || self.design.drag.is_some()
                        || self.design.picker.is_some()
                        || self.design.pattern_gallery
                        || self.design.adding;
                    self.design.pending = None;
                    self.design.drag = None;
                    self.design.picker = None;
                    self.design.pattern_gallery = false;
                    self.design.adding = false;
                    if transient {
                        None
                    } else if self.design.preview.is_some() {
                        Some(DesignEdit::ClearPreview)
                    } else if self.design.plan {
                        Some(DesignEdit::Plan(false))
                    } else {
                        Some(DesignEdit::Toggle)
                    }
                }
                _ => None,
            };
            if let Some(action) = action {
                self.action(e, Action::DesignGraph(action), size);
            }
            return;
        }
        let action = if ctrl {
            match key {
                KeyCode::KeyN if e.native => {
                    Some(Action::Project(super::project_session::Action::New))
                }
                KeyCode::KeyS if shift && e.native => {
                    Some(Action::Project(super::project_session::Action::SaveAs))
                }
                KeyCode::KeyS => Some(Action::Save),
                KeyCode::KeyO => Some(Action::Open),
                KeyCode::KeyZ => Some(if shift { Action::Redo } else { Action::Undo }),
                KeyCode::KeyY => Some(Action::Redo),
                _ => None,
            }
        } else {
            match key {
                KeyCode::F1 => Some(Action::Tab(Space::Vision)),
                KeyCode::F2 => Some(Action::Tab(Space::Concept)),
                KeyCode::F3 => Some(Action::Tab(Space::Detail)),
                KeyCode::Digit1 if self.scene_primary => Some(Action::DetailView(true)),
                KeyCode::Digit2 if self.scene_primary => Some(Action::DetailView(false)),
                KeyCode::KeyF => Some(Action::Fit),
                KeyCode::KeyV if e.doc.active != Space::Vision => Some(Action::Tool(Tool::Pick)),
                KeyCode::KeyB if e.doc.active == Space::Concept => Some(Action::Tool(Tool::Brush)),
                KeyCode::KeyG if e.doc.active != Space::Vision => Some(Action::GroupMode),
                KeyCode::KeyP if e.doc.active == Space::Concept => Some(Action::Tool(Tool::Path)),
                KeyCode::KeyM if e.doc.active == Space::Concept => Some(Action::Tool(Tool::Mask)),
                KeyCode::KeyS if e.doc.active == Space::Concept => Some(Action::Snap),
                KeyCode::Backspace
                    if self.scene_primary
                        && !self.draft.is_empty()
                        && matches!(self.tool, Tool::Path | Tool::Area | Tool::Mask) =>
                {
                    if geometry_author::enabled(self, e) && self.tool == Tool::Path {
                        self.author.backspace();
                        self.draft = self.author.click_points();
                    } else {
                        self.draft.pop();
                    }
                    self.author.error = None;
                    e.status = format!(
                        "{} точек черновика · история проекта не менялась",
                        self.draft.len()
                    );
                    None
                }
                KeyCode::Delete | KeyCode::Backspace
                    if self.author.selected.is_some() && !self.geometry_operation_active() =>
                {
                    Some(Action::Geometry(GeometryAction::Delete))
                }
                KeyCode::Delete
                    if geometry_author::enabled(self, e)
                        && e.doc.active == Space::Concept
                        && self.tool == Tool::Pick
                        && !self.geometry_operation_active()
                        && self.author.selected.is_none()
                        && geometry_author::canonical(
                            &e.doc.model,
                            self.selected(e.doc.active),
                        )
                        .is_some() =>
                {
                    Some(Action::Geometry(GeometryAction::DeleteAuthor))
                }
                KeyCode::Delete | KeyCode::Backspace
                    if self
                        .contour_grip
                        .is_some_and(|(_, grip)| grip.kind == GripKind::Vertex)
                        && self.plan_contour(&e.doc.model, e.doc.active).is_some() =>
                {
                    Some(Action::ContourDelete)
                }
                KeyCode::Enter if self.tool == Tool::Brush => Some(Action::BrushApply),
                KeyCode::Tab if e.doc.active == Space::Vision => Some(if shift {
                    Action::Previous
                } else {
                    Action::Next
                }),
                KeyCode::KeyN if e.doc.active == Space::Vision => Some(Action::NewNote),
                KeyCode::KeyE if e.doc.active == Space::Vision => Some(Action::EditText),
                KeyCode::Enter if matches!(self.tool, Tool::Area | Tool::Mask | Tool::Path) => {
                    Some(Action::Finish)
                }
                KeyCode::Escape => {
                    let active = self.geometry_operation_active()
                        || self.drag.is_some()
                        || self.wire.is_some()
                        || !self.draft.is_empty()
                        || self.drawing
                        || self.tool != Tool::Pick
                        || self.group_mode
                        || !self.group[e.doc.active as usize].is_empty();
                    self.clear_drag();
                    self.wire = None;
                    self.draft.clear();
                    self.author.clear_draft();
                    self.drawing = false;
                    self.tool = Tool::Pick;
                    self.brush_revision = None;
                    self.brush_preview.clear();
                    self.group_mode = false;
                    self.group[e.doc.active as usize].clear();
                    if !active {
                        if self.scene_primary
                            && e.doc.active == Space::Vision
                            && self.scene_selection.is_some()
                        {
                            self.scene_selection = None;
                            e.status = "Выделение сцены снято".into();
                        } else if self.selected(e.doc.active).is_some() {
                            self.choose(e.doc.active, None);
                        } else if self.inspector_collapsed {
                            self.inspector_collapsed = false;
                        }
                    }
                    None
                }
                _ => None,
            }
        };
        if let Some(a) = action {
            self.action(e, a, size);
        }
    }
}

fn contour_id(selection: Selection) -> EntityId {
    match selection {
        Selection::Geometry(id) | Selection::Record(id) => id,
    }
}

pub(super) fn vision_ids(p: &Project) -> Vec<EntityId> {
    p.records()
        .iter()
        .filter_map(|(id, r)| {
            matches!(r, Artifact::Note { .. } | Artifact::Sheet { .. }).then_some(*id)
        })
        .collect()
}
pub(super) fn vision_position(p: &Project, id: EntityId) -> CanvasPoint {
    p.vision().positions.get(&id).copied().unwrap_or_else(|| {
        let i = vision_ids(p)
            .iter()
            .position(|x| *x == id)
            .unwrap_or_default();
        CanvasPoint::new(35. + (i % 3) as f64 * 275., 35. + (i / 3) as f64 * 160.)
    })
}
pub(super) fn note_title(p: &Project, id: EntityId) -> String {
    match p.record(id) {
        Some(Artifact::Note { text }) => text
            .lines()
            .next()
            .unwrap_or("Идея без названия")
            .trim()
            .chars()
            .take(40)
            .collect(),
        Some(Artifact::Sheet { title, .. }) => title.clone(),
        _ => "Идея".into(),
    }
}

/// Common aspect-fit render rectangle for image display and ray picking.
pub(super) fn detail_image_rect(size: Vec2) -> Rect {
    let w = size.x.min((size.y - 65.).max(40.) * 4. / 3.);
    let h = w * 3. / 4.;
    let x = (size.x - w) * 0.5;
    Rect::from_corners(Vec2::new(x, 0.), Vec2::new(x + w, h))
}
pub(super) fn dna_dock_rect(state: &State, size: Vec2) -> Option<Rect> {
    if !state.scene_primary || !state.in_dna || !state.dna_dock {
        return None;
    }
    let width = (size.x * 0.44)
        .clamp(260., 440.)
        .min((size.x - 320. - 8.).max(40.));
    Some(Rect::from_corners(Vec2::new(size.x - width, 0.), size))
}
pub(super) fn scene_rect(state: &State, size: Vec2) -> Rect {
    if state.shared_scene {
        let width = dna_dock_rect(state, size).map_or(size.x, |dock| dock.min.x - 8.);
        Rect::from_corners(
            Vec2::ZERO,
            Vec2::new(width.max(40.), (size.y - 65.).max(40.)),
        )
    } else {
        detail_image_rect(size)
    }
}
fn detail_uv(rect: Rect, p: Vec2) -> Option<Vec2> {
    rect.contains(p).then(|| (p - rect.min) / rect.size())
}
fn cull_grips(points: impl Iterator<Item = (Grip, Vec2)>) -> Vec<(Grip, Vec2)> {
    let mut occupied = std::collections::BTreeSet::new();
    points
        .filter(|(_, at)| {
            at.is_finite()
                && occupied.insert(((at.x / 14.).floor() as i32, (at.y / 14.).floor() as i32))
        })
        .collect()
}
pub(super) fn scene_point(
    projection: &DetailProjection,
    viewport: Rect,
    point: Point2,
) -> Option<Vec2> {
    let uv = projection.project(point, 0.)?;
    let at = viewport.min + uv * viewport.size();
    viewport.contains(at).then_some(at)
}
fn ground_aperture(projection: &DetailProjection, viewport: Rect, at: Vec2) -> f64 {
    let Some(base) = detail_uv(viewport, at).and_then(|uv| projection.ground(uv)) else {
        return 0.;
    };
    [
        Vec2::X * 8.,
        Vec2::Y * 8.,
        Vec2::NEG_X * 8.,
        Vec2::NEG_Y * 8.,
    ]
    .into_iter()
    .filter_map(|delta| {
        detail_uv(viewport, at + delta)
            .and_then(|uv| projection.ground(uv))
            .map(|p| p.distance(base))
    })
    .fold(0.01_f64, f64::max)
    .min(5.)
}
#[derive(Clone)]
struct SceneDrag {
    projection: DetailProjection,
    viewport: Rect,
    id: EntityId,
    start: Point2,
    screen: Vec2,
    revision: u64,
}
impl SceneDrag {
    fn delta(&self, local: Vec2, viewport: Rect, revision: u64) -> Option<Point2> {
        if viewport != self.viewport
            || revision != self.revision
            || local.distance(self.screen) < 3.
        {
            return None;
        }
        let at = self.projection.ground(detail_uv(viewport, local)?)?;
        let delta = Point2::new(at.x - self.start.x, at.y - self.start.y);
        (delta.finite() && delta.x.hypot(delta.y) <= 10000.).then_some(delta)
    }
}
#[derive(Clone, Copy, PartialEq)]
struct InspectorContext {
    space: Space,
    selected: Option<Selection>,
    contour_grip: Option<(Selection, Grip)>,
    tool: Tool,
    editing: Option<TextKind>,
    graph: (
        bool,
        bool,
        Option<project::design_graph::NodeId>,
        bool,
        bool,
        bool,
        bool,
    ),
    catalog: (
        bool,
        CatalogKind,
        Option<EntityId>,
        Option<EntityId>,
        bool,
        u8,
    ),
    source: (bool, Option<EntityId>, bool),
    paving_page: PavingPage,
    planting: bool,
    guided: (bool, guided_editor::Mode, Option<GuidedPick>),
    composition: (bool, bool),
    detail_3d: bool,
    library: (
        bool,
        asset_editor::Category,
        Option<asset_editor::Choice>,
        bool,
    ),
}
impl InspectorContext {
    fn of(s: &State, e: &Editor) -> Self {
        Self {
            space: e.doc.active,
            selected: s.selected(e.doc.active),
            contour_grip: s.contour_grip,
            tool: s.tool,
            editing: s.editing.as_ref().map(|v| v.kind),
            graph: (
                s.design.open,
                s.design.plan,
                s.design.selected,
                s.design.adding,
                s.design.picker.is_some(),
                s.design.pattern_gallery,
                s.design.preview.is_some(),
            ),
            catalog: (
                s.catalog.open,
                s.catalog.kind,
                s.catalog.selected,
                s.catalog.snapshot_object,
                s.catalog.material_pick.is_some(),
                s.catalog.page,
            ),
            source: (s.source.open, s.source.selected, s.source.setup_open),
            paving_page: s.paving_page,
            planting: s.planting_open,
            guided: (s.guided.open, s.guided.mode(), s.guided.pick),
            composition: (s.composition.open, s.composition.advanced),
            detail_3d: s.detail_3d,
            library: (
                s.library.open,
                s.library.category,
                s.library.selected,
                s.library.edit_card,
            ),
        }
    }
}
/// Retain the pointer at each event, not the last cursor position of a slow frame.
#[derive(Default)]
pub(super) struct PointerState {
    cursor: Option<Vec2>,
    pan: bool,
    canvas_press: bool,
    living_brush_down: bool,
    dna_press: bool,
    dna_pan: bool,
    scene_drag: Option<SceneDrag>,
    mods: [bool; 6],
    layout: Option<Layout>,
    inspector_context: Option<InspectorContext>,
    source_worker: source_workspace::Worker,
    project_worker: super::project_session::Worker,
    guided_worker: guided_editor::Worker,
    composition_worker: composition_author::Worker,
    asset_worker: asset_studio::Worker,
    detail_worker: detail_author::Worker,
    living_status_worker: living_author::StatusWorker,
    vision_worker: super::vision_media::Worker,
    scene_fly: bool,
    scene_pan: bool,
    scene_focus: bool,
    fly_keys: [bool; 6],
    window_focused: Option<bool>,
    require_scene_rearm: bool,
}
fn nav_index(key: KeyCode) -> Option<usize> {
    [
        KeyCode::KeyA,
        KeyCode::KeyD,
        KeyCode::KeyQ,
        KeyCode::KeyE,
        KeyCode::KeyS,
        KeyCode::KeyW,
    ]
    .iter()
    .position(|k| *k == key)
}
fn stop_camera_input(pointer: &mut PointerState) {
    pointer.scene_fly = false;
    pointer.scene_pan = false;
    pointer.fly_keys = [false; 6];
}
fn picked_path(p: &Project, at: Point2) -> Option<EntityId> {
    p.concept_paths()
        .filter_map(|(id, path)| {
            if p.geometry_v2_view().is_some_and(|v| v.path(id).is_some()) {
                return None;
            }
            let Shape::Polyline { vertices } = &p.get(path.axis)?.shape else {
                return None;
            };
            let d = vertices
                .windows(2)
                .map(|q| geometry::closest_on_segment(at, q[0], q[1]).distance(at))
                .min_by(f64::total_cmp)?;
            (d <= path.width_m / 2.).then_some((id, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .map(|(id, _)| id)
}
fn sync_layout(s: &mut State, pointer: &mut PointerState, size: Vec2) -> (Layout, bool) {
    let next = Layout::with_inspector(size, s.inspector_collapsed);
    let changed = pointer.layout.is_some_and(|old| old != next);
    if let Some(old) = pointer.layout.filter(|old| *old != next) {
        // All camera/pan coordinates are local to the canvas. Moving its
        // centre must not move the world point previously under the centre.
        let shift = (next.canvas.size() - old.canvas.size()) * 0.5;
        for view in &mut s.views {
            if view.initialized {
                view.pan += shift;
            }
        }
        s.design.pan += shift;
        if s.source.data_ready {
            s.source.pan += shift;
        }
        pointer.pan = false;
        pointer.canvas_press = false;
        pointer.dna_press = false;
        pointer.dna_pan = false;
        pointer.scene_drag = None;
        stop_camera_input(pointer);
        s.clear_drag();
        s.design.drag = None;
        s.detail_preview_world = None;
        if s.scene_primary {
            s.drawing = false;
        } else if s.drawing {
            s.drawing = false;
            s.draft.clear();
            s.author.clear_draft();
            s.brush_preview.clear();
            s.brush_revision = None;
        }
    }
    pointer.layout = Some(next);
    (next, changed)
}
fn sync_inspector(s: &mut State, e: &Editor, pointer: &mut PointerState) {
    let context = InspectorContext::of(s, e);
    if pointer.inspector_context.is_some_and(|old| {
        old != context
            && !(old.composition.0
                && context.composition.0
                && matches!(old.editing, Some(TextKind::Composition(_)))
                && context.editing.is_none())
            && !(matches!(old.editing, Some(TextKind::DetailAuthor(_)))
                && context.editing.is_none())
    }) {
        s.inspector_scroll = 0.;
        s.inspector_scroll_max = 0.;
    }
    pointer.inspector_context = Some(context);
}
fn palette_action(a: Action) -> bool {
    matches!(a, Action::PaletteClose | Action::PaletteChoose(_))
}
fn text_action(a: Action) -> bool {
    matches!(
        a,
        Action::ApplyText | Action::CancelText | Action::SourceBrowse | Action::SourceCancelJob
    )
}
type ActionHit<'a> = (
    &'a Action,
    &'a ComputedNode,
    &'a UiGlobalTransform,
    Option<&'a CalculatedClip>,
    Option<&'a ComputedStackIndex>,
);
#[allow(clippy::too_many_arguments)]
pub(super) fn input(
    mut e: ResMut<Editor>,
    mut state: ResMut<State>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    mut events: MessageReader<WindowEvent>,
    actions: Query<ActionHit<'_>>,
    projection: Res<DetailProjection>,
    asset_preview: Res<super::detail_scene::AssetPreviewStatus>,
    asset_runtime: Res<super::detail_scene::AssetRuntime>,
    mut clipboard: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut pointer: Local<PointerState>,
    mut exit: MessageWriter<AppExit>,
    time: Res<Time<Real>>,
    mut cursor_options: Option<Single<&mut CursorOptions, With<PrimaryWindow>>>,
) {
    let project_changed = pointer.project_worker.poll(&mut e, &mut state)
        | pointer.guided_worker.poll(&mut e, &mut state)
        | pointer.vision_worker.poll(&mut e, &mut state);
    pointer.source_worker.poll(&mut e, &mut state);
    let composition_changed = pointer.composition_worker.poll(&mut e, &mut state);
    let asset_changed = pointer.asset_worker.poll(&mut e, &mut state);
    let detail_changed = pointer.detail_worker.poll(&e, &mut state);
    if let Some(update) = pointer.living_status_worker.poll(&e, &state) {
        if let Some(revisions) = update.revisions {
            state.detail_author.living.revisions = Some(revisions);
        }
        if let Some(selection) = update.selection {
            state.detail_author.living.selected_group = Some(selection);
        }
    }
    let current_detail = state
        .detail_prepared_preview(e.load_epoch, e.doc.model.revision())
        .map(|(serial, _)| serial);
    let rendered = projection
        .detail_preview_status()
        .filter(|status| Some(status.request_id) == current_detail);
    let detail_ready = rendered
        .filter(|status| status.visible && !status.pending && status.issue.is_none())
        .map(|status| status.request_id);
    let detail_issue = rendered.and_then(|status| status.issue.as_ref());
    if state.detail_author.rendered_serial != detail_ready {
        state.detail_author.rendered_serial = detail_ready;
    }
    if state.detail_author.render_issue.as_ref() != detail_issue {
        state.detail_author.render_issue = detail_issue.cloned();
    }
    let detail_note = projection.detail_render_note();
    if state.detail_author.render_note.as_deref() != detail_note {
        state.detail_author.render_note = detail_note.map(str::to_owned);
    }
    let exact_asset = state
        .asset_studio
        .candidate
        .as_ref()
        .is_some_and(|p| p.0.identity().package_sha256 == asset_preview.package_sha256)
        && asset_preview.serial == state.asset_studio.serial
        && asset_preview.load_epoch == e.load_epoch;
    let asset_ready = (exact_asset
        && asset_preview.state == super::detail_scene::AssetPreviewState::Ready)
        .then_some(asset_preview.serial);
    let asset_details = if exact_asset {
        match asset_preview.state {
            super::detail_scene::AssetPreviewState::Ready => format!(
                "{} мешей · {} треугольников · {} текстур{}{}",
                asset_preview.mesh_count,
                asset_preview.triangle_count,
                asset_preview.texture_count,
                if asset_preview.ies_available {
                    " · IES"
                } else {
                    ""
                },
                asset_preview
                    .measured_bounds_m
                    .map(|[lo, hi]| format!(
                        " · измерено {:.3}×{:.3}×{:.3} м",
                        hi[0] - lo[0],
                        hi[2] - lo[2],
                        hi[1] - lo[1]
                    ))
                    .unwrap_or_default()
            ),
            super::detail_scene::AssetPreviewState::Failed => asset_preview
                .error
                .clone()
                .unwrap_or_else(|| "Предпросмотр не доступен".into()),
            _ => "Подготовка 3D…".into(),
        }
    } else {
        String::new()
    };
    if state.asset_studio.ready_serial != asset_ready {
        state.asset_studio.ready_serial = asset_ready;
    }
    if state.asset_studio.preview_details != asset_details {
        state.asset_studio.preview_details = asset_details;
    }
    let instance_status = state
        .choice_record(Space::Detail)
        .and_then(|id| e.doc.model.pinned_asset(id).map(|p| (id, p)))
        .map_or_else(String::new, |(id, p)| {
            use super::detail_scene::AssetAvailability as S;
            match asset_runtime.availability(id, &p.identity.package_sha256) {
                S::Pending => "Проверка точной версии…".into(),
                S::Ready => "Точная версия пакета проверена".into(),
                S::Missing => "Пакет отсутствует · только диагностический контур".into(),
                S::Invalid(reason) => format!("Пакет не прошёл проверку: {reason}"),
                S::Unsupported(reason) => format!("Ресурс не поддержан: {reason}"),
            }
        });
    if state.asset_studio.instance_status != instance_status {
        state.asset_studio.instance_status = instance_status;
    }
    let visible = state
        .preview_candidate(e.load_epoch, e.doc.model.revision())
        .map(|(id, _)| id);
    let rendered = projection
        .composition_preview_status()
        .filter(|status| Some(status.request_id) == visible);
    let rendered_serial = rendered
        .filter(|status| status.visible && !status.pending)
        .map(|status| status.request_id);
    let render_issue = rendered.and_then(|status| status.issue.as_ref());
    if state.composition.rendered_serial != rendered_serial {
        state.composition.rendered_serial = rendered_serial;
    }
    if state.composition.render_issue.as_ref() != render_issue {
        state.composition.render_issue = render_issue.cloned();
    }
    let Some(w) = window else {
        events.read().for_each(drop);
        return;
    };
    let window_size = Vec2::new(w.width(), w.height());
    let (layout, mut stale_actions) = sync_layout(&mut state, &mut pointer, window_size);
    stale_actions |= project_changed || composition_changed || asset_changed || detail_changed;
    sync_inspector(&mut state, &e, &mut pointer);
    let space = e.doc.active;
    let canvas_size = layout.canvas.size();
    let dock = dna_dock_rect(&state, canvas_size);
    if !state.views[space as usize].initialized
        && (!state.scene_primary || space != Space::Vision || dock.is_some())
    {
        state.fit(&e.doc.model, space, dock.map_or(canvas_size, |r| r.size()));
    }
    const MODS: [KeyCode; 6] = [
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
        KeyCode::ShiftLeft,
        KeyCode::ShiftRight,
    ];
    // Bevy forwards the combined WindowEvent stream in OS event order. This matters when
    // several real mouse/keyboard events arrive during one slow software-rendered frame.
    for ev in events.read() {
        if !matches!(
            state.detail_author.pick,
            Some(detail_author::Pick::Living(living_author::Pick::Point))
        ) {
            pointer.living_brush_down = false;
        }
        let (layout, changed) = sync_layout(&mut state, &mut pointer, window_size);
        stale_actions |= changed;
        sync_inspector(&mut state, &e, &mut pointer);
        let size = layout.canvas.size();
        let viewport = scene_rect(&state, size);
        let dock = dna_dock_rect(&state, size);
        match ev {
            WindowEvent::KeyboardInput(ev) => {
                if let Some(i) = MODS.iter().position(|k| *k == ev.key_code) {
                    pointer.mods[i] = ev.state.is_pressed();
                    continue;
                }
                if let Some(i) =
                    nav_index(ev.key_code).filter(|_| !state.scene_primary || state.detail_3d)
                {
                    if !ev.state.is_pressed() {
                        pointer.fly_keys[i] = false;
                    } else if (pointer.require_scene_rearm || (ev.repeat && !pointer.fly_keys[i]))
                        && state.scene_visible(e.doc.active)
                        && !state.session.blocks_scene()
                        && !state.palette.open
                        && !state.asset_studio.open
                        && state.editing.is_none()
                    {
                        // X11 and other backends may synthesize a fresh-looking
                        // key press after focus regain. Require an explicit
                        // viewport pointer gesture before rearming movement.
                        continue;
                    } else if !pointer.require_scene_rearm
                        && pointer.window_focused.unwrap_or(w.focused)
                        && state.scene_visible(e.doc.active)
                        && !state.session.blocks_scene()
                        && !state.palette.open
                        && !state.asset_studio.open
                        && state.editing.is_none()
                        && pointer.scene_drag.is_none()
                        && !pointer.mods[..4].iter().any(|b| *b)
                        && (pointer.scene_focus
                            || pointer.scene_fly
                            || pointer
                                .cursor
                                .or_else(|| w.cursor_position())
                                .is_some_and(|p| viewport.contains(p - layout.canvas.min)))
                    {
                        pointer.fly_keys[i] = true;
                        state.engage_camera(&projection);
                        continue;
                    }
                }
                if ev.state.is_pressed() {
                    if ev.key_code == KeyCode::KeyV
                        && pointer.mods[..4].iter().any(|b| *b)
                        && (state.editing.is_some()
                            || state.palette.open
                            || state.session.path_editing())
                    {
                        if let Some(value) = clipboard
                            .as_mut()
                            .and_then(|clip| clip.fetch_text().poll_result())
                            .and_then(Result::ok)
                        {
                            if state.session.path_editing() {
                                state.session.append_path(&value);
                            } else if state.palette.open {
                                state.palette.push(&value);
                                let results = command_palette::entries(&state, &e);
                                state.palette.normalize(&results);
                                stale_actions = true;
                            } else if let Some(edit) = &mut state.editing {
                                if edit.select_all {
                                    edit.buffer.clear();
                                    edit.select_all = false;
                                }
                                let remaining = 8192usize.saturating_sub(edit.buffer.len());
                                edit.buffer.extend(
                                    value
                                        .chars()
                                        .filter(|c| {
                                            !c.is_control()
                                                || (*c == '\n'
                                                    && matches!(
                                                        edit.kind,
                                                        TextKind::NewNote | TextKind::Edit(_)
                                                    ))
                                        })
                                        .take(remaining),
                                );
                            }
                            e.status = "Текст вставлен".into();
                        } else {
                            e.status = "Буфер обмена недоступен — введите путь вручную".into();
                        }
                        continue;
                    }
                    if pointer.scene_drag.take().is_some() {
                        state.clear_drag();
                        state.detail_preview_world = None;
                        pointer.canvas_press = false;
                    }
                    let palette_before = state.palette.clone();
                    let session_before = state.session.clone();
                    state.key(
                        &mut e,
                        ev.key_code,
                        pointer.mods[..4].iter().any(|b| *b),
                        pointer.mods[4..].iter().any(|b| *b),
                        ev.text.as_deref(),
                        size,
                    );
                    if state.palette != palette_before || state.session != session_before {
                        stop_camera_input(&mut pointer);
                        stale_actions = true;
                        pointer.pan = false;
                        pointer.canvas_press = false;
                        pointer.scene_drag = None;
                    } else if ev.key_code == KeyCode::Escape {
                        stop_camera_input(&mut pointer);
                        pointer.require_scene_rearm = true;
                        pointer.pan = false;
                        pointer.canvas_press = false;
                        pointer.scene_drag = None;
                    }
                }
            }
            WindowEvent::MouseMotion(ev)
                if pointer.window_focused.unwrap_or(w.focused)
                    && pointer.scene_fly
                    && state.scene_visible(e.doc.active)
                    && !state.session.blocks_scene()
                    && !state.palette.open
                    && !state.asset_studio.open
                    && state.editing.is_none() =>
            {
                state.engage_camera(&projection);
                state.navigation.look(ev.delta);
            }
            WindowEvent::CursorMoved(ev) => {
                let prev = pointer.cursor.replace(ev.position);
                let local = ev.position - layout.canvas.min;
                if state.session.blocks_scene()
                    || state.palette.open
                    || state.asset_studio.open
                    || state.editing.is_some()
                {
                    continue;
                }
                if e.doc.active == Space::Concept && state.design.open && !state.design.plan {
                    if pointer.pan
                        && let Some(prev) = prev
                    {
                        state.design.pan_by(ev.position - prev);
                    }
                    if pointer.canvas_press {
                        state.design.motion(local);
                    }
                    continue;
                }
                if let Some(dock) = dock
                    && (dock.contains(local) || pointer.dna_press || pointer.dna_pan)
                    && !pointer.scene_pan
                    && !pointer.scene_fly
                    && pointer.scene_drag.is_none()
                {
                    let at = local - dock.min;
                    if pointer.dna_pan
                        && let Some(prev) = prev
                    {
                        if state.source.open {
                            state.source.pan += ev.position - prev;
                        } else {
                            state.views[Space::Vision as usize].pan += ev.position - prev;
                        }
                    }
                    if pointer.dna_press && !state.source.open && !state.vision.album {
                        state.motion(&e, at);
                    }
                    continue;
                }
                if e.doc.active == Space::Vision && state.source.open && !state.scene_primary {
                    if (pointer.pan || pointer.canvas_press)
                        && let Some(prev) = prev
                    {
                        state.source.pan += ev.position - prev;
                    }
                    continue;
                }
                if state.scene_visible(e.doc.active) {
                    if state.asset_studio.armed && !pointer.scene_pan && !pointer.scene_fly {
                        state.cursor = viewport.contains(local).then_some(local);
                    }
                    if let Some(drag) = &pointer.scene_drag {
                        if state.author.drag.is_some() {
                            let delta = drag.delta(local, viewport, e.doc.model.revision());
                            geometry_author::motion(
                                &mut state,
                                &e,
                                &drag.projection,
                                viewport,
                                local,
                                delta,
                            );
                            continue;
                        }
                        if state.contour_drag.is_some() {
                            state.update_scene_contour(&e.doc.model, drag, local, viewport);
                            continue;
                        }
                        state.detail_preview_world = drag
                            .delta(local, viewport, e.doc.model.revision())
                            .map(|d| (drag.id, d));
                    } else if pointer.scene_pan
                        && let Some(prev) = prev
                    {
                        if state.scene_primary && !state.detail_3d {
                            if let Some(mut top) = state.top_view.or_else(|| projection.top_view())
                            {
                                top.pan(ev.position - prev, viewport.height());
                                state.top_view = Some(top);
                            }
                        } else {
                            state.engage_camera(&projection);
                            state.navigation.pan(ev.position - prev);
                        }
                    }
                    if pointer.living_brush_down
                        && e.doc.active == Space::Detail
                        && state.detail_author.pick
                            == Some(detail_author::Pick::Living(living_author::Pick::Point))
                        && let Some(world) =
                            detail_uv(viewport, local).and_then(|uv| projection.ground(uv))
                        && let Some(living_author::Draft::Group(g)) =
                            &state.detail_author.living.draft
                        && g.recipe.pattern == vegetation::PlacementPattern::Brush
                        && g.points.len() < 256
                        && g.points.last().is_none_or(|last| {
                            last.distance(world) >= (g.recipe.spacing_m * 0.25).clamp(0.05, 0.5)
                        })
                    {
                        if let Err(err) =
                            detail_author::pick_scene(&mut state, &mut e, vec![], Some(world))
                        {
                            state.detail_author.issue = Some(err.clone());
                            e.status = err;
                        }
                        continue;
                    }
                    if state.scene_primary
                        && e.doc.active == Space::Concept
                        && state.drawing
                        && pointer.canvas_press
                        && matches!(state.tool, Tool::Sketch | Tool::Brush)
                        && let Some(world) =
                            detail_uv(viewport, local).and_then(|uv| projection.ground(uv))
                        && state.draft.len() < 4096
                        && state
                            .draft
                            .last()
                            .is_none_or(|last| last.distance(world) >= 0.05)
                    {
                        state.draft.push(world);
                        if state.tool == Tool::Brush {
                            state.update_brush(&e);
                        }
                    }
                    if e.doc.active == Space::Concept
                        && matches!(
                            state.tool,
                            Tool::Path | Tool::Area | Tool::Mask | Tool::Sketch | Tool::Brush
                        )
                    {
                        state.cursor = viewport.contains(local).then_some(local);
                    }
                    continue;
                }
                if pointer.pan
                    && let Some(prev) = prev
                {
                    state.views[e.doc.active as usize].pan += ev.position - prev;
                }
                if layout.canvas.contains(ev.position)
                    || pointer.canvas_press
                    || state.wire.is_some()
                {
                    state.motion(&e, local);
                }
            }
            WindowEvent::MouseButtonInput(ev) => {
                if ev.button == MouseButton::Left && !ev.state.is_pressed() {
                    pointer.living_brush_down = false;
                }
                let cursor = pointer.cursor.or_else(|| w.cursor_position());
                let Some(cursor) = cursor else {
                    continue;
                };
                let local = cursor - layout.canvas.min;
                if state.asset_studio.open {
                    pointer.pan = false;
                    pointer.canvas_press = false;
                    pointer.scene_drag = None;
                    stop_camera_input(&mut pointer);
                    if !stale_actions && ev.button == MouseButton::Left && ev.state.is_pressed() {
                        let physical = cursor * w.scale_factor();
                        if let Some((a, _, _, _, _)) = actions
                            .iter()
                            .filter(|(a, n, t, clip, _)| {
                                (matches!(
                                    **a,
                                    Action::AssetStudio(_)
                                        | Action::DetailAuthor(detail_author::Edit::AssignMaterial)
                                        | Action::DetailAuthor(detail_author::Edit::Living(
                                            living_author::Edit::AssignPackage
                                        ))
                                ) && state.editing.is_none()
                                    || matches!(**a, Action::ApplyText | Action::CancelText)
                                        && state.editing.is_some())
                                    && n.contains_point(**t, physical)
                                    && clip.is_none_or(|c| c.contains_point(physical))
                            })
                            .max_by_key(|(_, _, _, _, stack)| stack.map_or(0, |s| s.0))
                        {
                            state.action(&mut e, *a, size);
                            stale_actions = true;
                        }
                    }
                    continue;
                }
                if e.native && state.session.blocks_scene() {
                    pointer.pan = false;
                    pointer.canvas_press = false;
                    pointer.scene_drag = None;
                    if !stale_actions && ev.button == MouseButton::Left && ev.state.is_pressed() {
                        let physical = cursor * w.scale_factor();
                        if let Some((a, _, _, _, _)) = actions
                            .iter()
                            .filter(|(a, n, t, clip, _)| {
                                (matches!(**a, Action::Project(action) if state.session.accepts(action)) || matches!(**a, Action::AssetStudio(asset_studio::Edit::Open))&&state.session.home&&matches!(state.session.modal,super::project_session::Modal::None))
                                    && n.contains_point(**t, physical)
                                    && clip.is_none_or(|c| c.contains_point(physical))
                            })
                            .max_by_key(|(_, _, _, _, stack)| stack.map_or(0, |s| s.0))
                        {
                            state.action(&mut e, *a, size);
                            stale_actions = true;
                        }
                    }
                    continue;
                }
                if state.palette.open {
                    // Modal owns *all* mouse events. Stale nodes from an
                    // earlier search/layout cannot trigger a different result.
                    pointer.pan = false;
                    pointer.canvas_press = false;
                    pointer.scene_drag = None;
                    if !stale_actions && ev.button == MouseButton::Left && ev.state.is_pressed() {
                        let physical = cursor * w.scale_factor();
                        if let Some((a, _, _, _, _)) = actions
                            .iter()
                            .filter(|(a, n, t, clip, _)| {
                                palette_action(**a)
                                    && n.contains_point(**t, physical)
                                    && clip.is_none_or(|c| c.contains_point(physical))
                            })
                            .max_by_key(|(_, _, _, _, stack)| stack.map_or(0, |s| s.0))
                        {
                            state.action(&mut e, *a, size);
                            stale_actions = true;
                        }
                    }
                    continue;
                }
                if !ev.state.is_pressed() {
                    match ev.button {
                        MouseButton::Right => {
                            pointer.scene_fly = false;
                            pointer.scene_pan = false;
                            pointer.dna_pan = false;
                        }
                        MouseButton::Middle => {
                            pointer.scene_pan = false;
                            pointer.dna_pan = false;
                        }
                        _ => {}
                    }
                }
                if stale_actions && ev.state.is_pressed() {
                    continue;
                }
                if matches!(ev.button, MouseButton::Right | MouseButton::Middle)
                    && dock.is_some_and(|r| r.contains(local))
                    && state.editing.is_none()
                {
                    pointer.dna_pan = ev.state.is_pressed();
                    continue;
                }
                if state.scene_visible(e.doc.active)
                    && matches!(ev.button, MouseButton::Right | MouseButton::Middle)
                {
                    if ev.state.is_pressed()
                        && viewport.contains(local)
                        && pointer.scene_drag.is_none()
                        && state.editing.is_none()
                    {
                        pointer.scene_focus = true;
                        pointer.require_scene_rearm = false;
                        pointer.canvas_press = false;
                        if !state.scene_primary || state.detail_3d {
                            state.engage_camera(&projection);
                        }
                        if ev.button == MouseButton::Right
                            && (!state.scene_primary || state.detail_3d)
                        {
                            pointer.scene_fly = true;
                        } else {
                            pointer.scene_pan = true;
                        }
                    }
                    continue;
                }
                if matches!(ev.button, MouseButton::Right | MouseButton::Middle) {
                    if pointer.scene_drag.is_none()
                        && state.editing.is_none()
                        && state.contour_drag.is_none()
                        && state.author.drag.is_none()
                    {
                        pointer.pan = ev.state.is_pressed()
                            && if e.doc.active == Space::Detail && state.detail_3d {
                                viewport.contains(local)
                            } else {
                                layout.canvas.contains(cursor)
                            };
                    }
                    continue;
                }
                if ev.button != MouseButton::Left || pointer.scene_fly || pointer.scene_pan {
                    continue;
                }
                if ev.state.is_pressed() {
                    let physical = cursor * w.scale_factor();
                    if let Some((a, _, _, _, _)) = actions
                        .iter()
                        .filter(|(a, n, t, clip, _)| {
                            !matches!(**a, Action::PaletteClose | Action::PaletteChoose(_))
                                && (state.editing.is_none() || text_action(**a))
                                && (!matches!(**a, Action::Undo) || e.doc.model.can_undo())
                                && (!matches!(**a, Action::Redo) || e.doc.model.can_redo())
                                && n.contains_point(**t, physical)
                                && clip.is_none_or(|c| c.contains_point(physical))
                        })
                        .max_by_key(|(_, _, _, _, stack)| stack.map_or(0, |s| s.0))
                    {
                        pointer.canvas_press = false;
                        pointer.scene_drag = None;
                        state.clear_drag();
                        pointer.scene_focus = false;
                        stop_camera_input(&mut pointer);
                        state.detail_preview_world = None;
                        let session_before = state.session.clone();
                        state.action(&mut e, *a, size);
                        if state.session != session_before
                            || matches!(
                                *a,
                                Action::ToggleInspector
                                    | Action::PaletteOpen
                                    | Action::DnaDock(_)
                                    | Action::VisionSources(_)
                                    | Action::VisionAlbum(_)
                                    | Action::Tab(_)
                                    | Action::AssetStudio(_)
                                    | Action::DetailAuthor(_)
                            )
                        {
                            stale_actions = true;
                        }
                        continue;
                    }
                    if state.editing.is_some() {
                        pointer.canvas_press = false;
                        continue;
                    }
                    if e.doc.active == Space::Concept && state.design.open && !state.design.plan {
                        pointer.canvas_press =
                            layout.canvas.contains(cursor) && state.editing.is_none();
                        if pointer.canvas_press {
                            state.design.press(e.doc.model.design_graph(), local);
                        }
                        continue;
                    }
                    if let Some(dock) = dock
                        && dock.contains(local)
                    {
                        pointer.dna_press = true;
                        pointer.scene_focus = false;
                        stop_camera_input(&mut pointer);
                        if !state.source.open
                            && !state.vision.album
                            && let Err(err) = state.press(&mut e, local - dock.min)
                        {
                            e.status = err;
                        }
                        continue;
                    }
                    if e.doc.active == Space::Vision && state.source.open && !state.scene_primary {
                        pointer.canvas_press =
                            layout.canvas.contains(cursor) && state.editing.is_none();
                        continue;
                    }
                    if state.scene_visible(e.doc.active) {
                        pointer.scene_focus = viewport.contains(local);
                        if pointer.scene_focus {
                            pointer.require_scene_rearm = false;
                        }
                        if state.editing.is_some() {
                            continue;
                        }
                        pointer.canvas_press = false;
                        pointer.scene_drag = None;
                        state.detail_preview_world = None;
                        if let Some(uv) = detail_uv(viewport, local) {
                            if e.doc.active == Space::Detail && state.detail_author.pick.is_some() {
                                let candidates =
                                    projection.pick_candidates(uv, &e.doc.model, state.detail_age);
                                let world = projection.ground(uv);
                                let brush = state.detail_author.pick
                                    == Some(detail_author::Pick::Living(
                                        living_author::Pick::Point,
                                    ))
                                    && matches!(&state.detail_author.living.draft,Some(living_author::Draft::Group(g)) if g.recipe.pattern==vegetation::PlacementPattern::Brush);
                                if let Err(err) =
                                    detail_author::pick_scene(&mut state, &mut e, candidates, world)
                                {
                                    state.detail_author.issue = Some(err.clone());
                                    e.status = err;
                                } else {
                                    pointer.living_brush_down = brush;
                                }
                                continue;
                            }
                            if e.doc.active == Space::Detail
                                && (state.detail_operation_active()
                                    || state.terrain_view()
                                        != super::detail_scene::TerrainView::Proposed)
                            {
                                continue;
                            }
                            if state.asset_studio.armed {
                                if let Some(world) = projection.ground(uv) {
                                    if let Err(err) = asset_studio::place(&mut e, &mut state, world)
                                    {
                                        e.status = err;
                                    }
                                } else {
                                    e.status =
                                        "Выберите точку на фактической поверхности участка".into();
                                }
                                continue;
                            }
                            if state.composition.open {
                                let candidates =
                                    projection.pick_candidates(uv, &e.doc.model, state.detail_age);
                                let world = projection.ground(uv);
                                if let Err(err) = composition_author::pick_scene(
                                    &mut state, &mut e, candidates, world,
                                ) {
                                    e.status = err;
                                }
                                continue;
                            }
                            if state.scene_primary
                                && e.doc.active == Space::Concept
                                && matches!(
                                    state.tool,
                                    Tool::Tree
                                        | Tool::Shrub
                                        | Tool::Mass
                                        | Tool::Sketch
                                        | Tool::Brush
                                )
                                && state.library.armed.is_none()
                            {
                                if let Some(world) = projection.ground(uv) {
                                    let result = match state.tool {
                                        Tool::Tree => {
                                            state.place_symbol(&mut e, ConceptKind::Tree, world)
                                        }
                                        Tool::Shrub => {
                                            state.place_symbol(&mut e, ConceptKind::Shrub, world)
                                        }
                                        Tool::Mass => state.place_symbol(
                                            &mut e,
                                            ConceptKind::PlantingMass,
                                            world,
                                        ),
                                        Tool::Sketch | Tool::Brush => {
                                            state.draft = vec![world];
                                            state.drawing = true;
                                            pointer.canvas_press = true;
                                            if state.tool == Tool::Brush {
                                                state.brush_revision = Some(e.doc.model.revision());
                                                state.update_brush(&e);
                                            }
                                            Ok(())
                                        }
                                        _ => unreachable!(),
                                    };
                                    if let Err(err) = result {
                                        e.status = err;
                                    }
                                } else {
                                    e.status = "Выберите точку на поверхности участка".into();
                                }
                                continue;
                            }
                            if state.scene_primary && e.doc.active == Space::Vision {
                                state.scene_selection = projection
                                    .pick(uv, &e.doc.model, state.detail_age)
                                    .or_else(|| {
                                        projection
                                            .ground(uv)
                                            .and_then(|p| picked_path(&e.doc.model, p))
                                    })
                                    .and_then(|id| {
                                        geometry_author::selection_for_id(&e.doc.model, id)
                                    });
                                e.status = "ДНК · пространственный выбор сохранён, исходники не редактируются здесь".into();
                                continue;
                            }
                            if (e.doc.active == Space::Concept || state.author.hole.is_some())
                                && matches!(state.tool, Tool::Path | Tool::Area | Tool::Mask)
                            {
                                if let Err(error) =
                                    state.press_scene_draft(&mut e, &projection, viewport, local)
                                {
                                    e.status = error;
                                }
                                continue;
                            }
                            if geometry_author::begin_drag(
                                &mut state,
                                &mut e,
                                &projection,
                                viewport,
                                local,
                            ) && let Some(d) = state.author.drag.as_ref()
                                && let Some(start) = projection.ground(uv)
                            {
                                let drag = SceneDrag {
                                    projection: projection.clone(),
                                    viewport,
                                    id: d.id,
                                    start,
                                    screen: local,
                                    revision: e.doc.model.revision(),
                                };
                                stop_camera_input(&mut pointer);
                                pointer.scene_drag = Some(drag);
                                pointer.canvas_press = true;
                                continue;
                            }
                            if let Some(drag) =
                                state.start_scene_contour(&mut e, &projection, viewport, local)
                            {
                                stop_camera_input(&mut pointer);
                                pointer.scene_drag = Some(drag);
                                pointer.canvas_press = true;
                                continue;
                            }
                            pointer.canvas_press = true;
                            let at = projection.ground(uv);
                            if state.library.armed.is_some() {
                                pointer.canvas_press = false;
                                if let Some(world) = at {
                                    if let Err(err) =
                                        asset_editor::place(&mut e, &mut state, world, size)
                                    {
                                        e.status = err;
                                    }
                                } else {
                                    e.status = "Выберите точку на поверхности участка".into();
                                }
                                continue;
                            }
                            let object = if e.doc.model.geometry_v2_view().is_some() {
                                state.author.pick_candidates =
                                    projection.pick_candidates(uv, &e.doc.model, state.detail_age);
                                state.author.pick_revision = Some(e.doc.model.revision());
                                state.author.pick_candidates.first().copied()
                            } else {
                                projection.pick(uv, &e.doc.model, state.detail_age)
                            };
                            let id = if e.doc.active == Space::Concept {
                                object
                                    .and_then(|id| match e.doc.model.record(id) {
                                        Some(Artifact::Plant { plant }) => {
                                            Some(plant.source_concept)
                                        }
                                        Some(Artifact::Paving { paving }) => {
                                            Some(paving.source_surface)
                                        }
                                        Some(Artifact::GroundCover { cover }) => {
                                            Some(cover.source_surface)
                                        }
                                        Some(Artifact::ConceptAsset { .. }) => Some(id),
                                        Some(Artifact::DetailedAsset { asset }) => {
                                            Some(asset.source_concept)
                                        }
                                        Some(
                                            Artifact::Surface { .. }
                                            | Artifact::Symbol { .. }
                                            | Artifact::ConceptPath { .. },
                                        ) => Some(id),
                                        _ if e
                                            .doc
                                            .model
                                            .geometry_v2_view()
                                            .is_some_and(|v| v.owns_object(id)) =>
                                        {
                                            Some(id)
                                        }
                                        _ => None,
                                    })
                                    .or_else(|| at.and_then(|p| picked_path(&e.doc.model, p)))
                            } else {
                                object.or_else(|| at.and_then(|p| picked_path(&e.doc.model, p)))
                            };
                            if let Some(id) = id {
                                let space = e.doc.active;
                                if state.scene_primary
                                    && (state.group_mode || pointer.mods[4..].iter().any(|b| *b))
                                {
                                    pointer.canvas_press = false;
                                    if let Err(err) = state.toggle_group_id(&mut e, id) {
                                        e.status = err;
                                    }
                                    continue;
                                }
                                let selection = geometry_author::selection_for_id(&e.doc.model, id)
                                    .unwrap_or(Selection::Record(id));
                                state.choose(space, Some(selection));
                                state.group[space as usize].clear();
                                if geometry_author::canonical(&e.doc.model, Some(selection))
                                    .is_some()
                                {
                                    pointer.canvas_press = false;
                                    e.status="Авторская геометрия выбрана · ручки контура и свойства справа".into();
                                    continue;
                                }
                                if (space == Space::Concept
                                    && (!matches!(
                                        e.doc.model.record(id),
                                        Some(
                                            Artifact::ConceptAsset { .. } | Artifact::Symbol { .. }
                                        )
                                    ) || e.doc.model.asset_detail_for_concept(id).is_some()
                                        || (!state.scene_primary
                                            && matches!(
                                                e.doc.model.record(id),
                                                Some(Artifact::Symbol { .. })
                                            ))))
                                    || matches!(
                                        e.doc.model.record(id),
                                        Some(Artifact::ConceptPath { .. })
                                    )
                                {
                                    pointer.canvas_press = false;
                                    e.status="Объект общей сцены выбран · белые ручки контура · свойства справа".into();
                                    continue;
                                }
                                if matches!(
                                    e.doc.model.record(id),
                                    Some(Artifact::GroundCover { .. })
                                ) {
                                    pointer.canvas_press = false;
                                    e.status="Почвопокровная область выбрана · белые ручки контура · свойства справа".into();
                                    continue;
                                }
                                if let Some(start) = projection.ground(uv) {
                                    pointer.scene_drag = Some(SceneDrag {
                                        projection: projection.as_ref().clone(),
                                        viewport,
                                        id,
                                        start,
                                        screen: local,
                                        revision: e.doc.model.revision(),
                                    });
                                } else {
                                    pointer.canvas_press = false;
                                }
                                e.status = if pointer.scene_drag.is_some() {
                                    "Детальный объект выбран · перемещайте мышью"
                                } else {
                                    "Объект выбран · для переноса захватите у основания"
                                }
                                .into();
                            } else {
                                let space = e.doc.active;
                                state.choose(space, None);
                                pointer.canvas_press = false;
                                e.status =
                                    "ПКМ обзор · WASD/QE движение · клик по объекту для выбора"
                                        .into();
                            }
                        }
                        continue;
                    }
                    if layout.canvas.contains(cursor)
                        && pointer.mods[4..].iter().any(|b| *b)
                        && state.tool == Tool::Pick
                        && e.doc.active != Space::Vision
                    {
                        if let Err(err) = state.toggle_group(&mut e, local) {
                            e.status = err;
                        }
                        pointer.canvas_press = false;
                        continue;
                    }
                    pointer.canvas_press = layout.canvas.contains(cursor);
                    if pointer.canvas_press
                        && !state.scene_visible(e.doc.active)
                        && let Err(err) = state.press(&mut e, local)
                    {
                        e.status = err;
                    }
                } else if pointer.dna_press {
                    pointer.dna_press = false;
                    if let Some(dock) = dock
                        && !state.source.open
                        && !state.vision.album
                        && let Err(err) = state.release(&mut e, local - dock.min)
                    {
                        e.status = err;
                    }
                } else if pointer.canvas_press {
                    if e.doc.active == Space::Concept && state.design.open && !state.design.plan {
                        pointer.canvas_press = false;
                        if let Err(error) = state.release_design_drag(&mut e, local) {
                            e.status = error;
                        }
                        continue;
                    }

                    if e.doc.active == Space::Vision && state.source.open && !state.scene_primary {
                        pointer.canvas_press = false;
                        continue;
                    }
                    if state.scene_visible(e.doc.active) {
                        pointer.canvas_press = false;
                        state.detail_preview_world = None;
                        if state.scene_primary
                            && state.drawing
                            && matches!(state.tool, Tool::Sketch | Tool::Brush)
                        {
                            if let Err(err) = state.release(&mut e, local) {
                                e.status = err;
                            }
                            continue;
                        }
                        if state.author.drag.is_some()
                            && let Some(drag) = pointer.scene_drag.take()
                        {
                            let delta = drag.delta(local, viewport, e.doc.model.revision());
                            geometry_author::motion(
                                &mut state,
                                &e,
                                &drag.projection,
                                viewport,
                                local,
                                delta,
                            );
                            if let Err(err) = geometry_author::release(&mut state, &mut e) {
                                e.status = err;
                            }
                            continue;
                        }
                        if state.contour_drag.is_some()
                            && let Some(drag) = pointer.scene_drag.take()
                        {
                            state.update_scene_contour(&e.doc.model, &drag, local, viewport);
                            if let Err(error) = state.finish_contour_drag(&mut e) {
                                e.status = error;
                            }
                            continue;
                        }
                        if let Some(drag) = pointer.scene_drag.take()
                            && let Some(delta) = drag.delta(local, viewport, e.doc.model.revision())
                            && let Err(err) = state.move_detail_world(&mut e, drag.id, delta)
                        {
                            e.status = err;
                        }
                        continue;
                    }
                    state.motion(&e, local);
                    if let Err(err) = state.release(&mut e, local) {
                        e.status = err;
                    }
                    pointer.canvas_press = false;
                }
            }
            WindowEvent::MouseWheel(ev) => {
                if state.asset_studio.open {
                    if ev.y.is_finite() && ev.y != 0. {
                        state.asset_studio.list_offset = if ev.y > 0. {
                            state.asset_studio.list_offset.saturating_sub(1)
                        } else {
                            state.asset_studio.list_offset.saturating_add(1)
                        };
                    }
                    continue;
                }
                if e.native && state.session.blocks_scene() {
                    continue;
                }
                if state.palette.open {
                    let results = command_palette::entries(&state, &e);
                    if ev.y.is_finite() && ev.y != 0. {
                        state.palette.step(&results, if ev.y > 0. { -1 } else { 1 });
                        stale_actions = true;
                    }
                    continue;
                }
                if let Some(cursor) = pointer.cursor.or_else(|| w.cursor_position())
                    && !state.inspector_collapsed
                    && layout.inspector.contains(cursor)
                {
                    let dy = if ev.unit == MouseScrollUnit::Pixel {
                        ev.y
                    } else {
                        ev.y * 44.
                    };
                    if dy.is_finite() {
                        let next = (state.inspector_scroll - dy)
                            .clamp(0., state.inspector_scroll_max.max(0.));
                        if next != state.inspector_scroll {
                            state.inspector_scroll = next;
                            stale_actions = true;
                            pointer.pan = false;
                            pointer.canvas_press = false;
                            pointer.scene_drag = None;
                            state.clear_drag();
                            state.design.drag = None;
                            state.detail_preview_world = None;
                        }
                    }
                    continue;
                }
                if state.editing.is_some()
                    || state.contour_drag.is_some()
                    || state.author.drag.is_some()
                {
                    continue;
                }
                if let Some(cursor) = pointer.cursor.or_else(|| w.cursor_position())
                    && layout.canvas.contains(cursor)
                {
                    let amount = if ev.unit == MouseScrollUnit::Pixel {
                        ev.y / 48.
                    } else {
                        ev.y
                    };
                    if e.doc.active == Space::Concept && state.design.open && !state.design.plan {
                        state.design.zoom_at(cursor - layout.canvas.min, amount);
                        continue;
                    }
                    if let Some(dock) = dock
                        && dock.contains(cursor - layout.canvas.min)
                    {
                        let local = cursor - layout.canvas.min - dock.min;
                        if state.source.open {
                            state.source.zoom_at(local, amount);
                        } else if !state.vision.album {
                            state.zoom(Space::Vision, local, amount);
                        }
                        continue;
                    }
                    if e.doc.active == Space::Vision && state.source.open && !state.scene_primary {
                        state.source.zoom_at(cursor - layout.canvas.min, amount);
                        continue;
                    }
                    if state.scene_visible(e.doc.active) {
                        if pointer.scene_drag.is_some()
                            || !viewport.contains(cursor - layout.canvas.min)
                        {
                            continue;
                        }
                        pointer.scene_focus = true;
                        pointer.require_scene_rearm = false;
                        if state.scene_primary && !state.detail_3d {
                            if let Some(mut top) = state.top_view.or_else(|| projection.top_view())
                                && let Some(uv) = detail_uv(viewport, cursor - layout.canvas.min)
                            {
                                top.zoom(amount, uv, projection.aspect_ratio());
                                state.top_view = Some(top);
                            }
                        } else {
                            state.engage_camera(&projection);
                            state.navigation.dolly(amount);
                        }
                    } else {
                        state.zoom(e.doc.active, cursor - layout.canvas.min, amount);
                    }
                }
            }
            WindowEvent::FileDragAndDrop(bevy::window::FileDragAndDrop::DroppedFile {
                path_buf,
                ..
            }) if !state.session.blocks_scene()
                && !state.palette.open
                && !state.asset_studio.open
                && !stale_actions
                && e.doc.active == Space::Vision
                && state.source.open
                && state
                    .editing
                    .as_ref()
                    .is_none_or(|edit| matches!(edit.kind, TextKind::SourceImport)) =>
            {
                if let Some(path) = path_buf.to_str() {
                    if state.editing.is_none() {
                        state.open_editor(&mut e, TextKind::SourceImport);
                    }
                    if let Some(edit) = &mut state.editing {
                        edit.buffer = path.into();
                        e.status =
                            "Проверьте выбранные категорию и координаты, затем импортируйте".into();
                    }
                }
            }
            WindowEvent::WindowCloseRequested(_) if e.native => {
                state.action(
                    &mut e,
                    Action::Project(super::project_session::Action::Close),
                    size,
                );
            }
            WindowEvent::KeyboardFocusLost(_) => {
                stop_camera_input(&mut pointer);
                pointer.require_scene_rearm = true;
                pointer.mods = [false; 6];
            }
            WindowEvent::WindowFocused(ev) if ev.focused => {
                pointer.living_brush_down = false;
                pointer.window_focused = Some(true);
            }
            WindowEvent::WindowFocused(ev) if !ev.focused => {
                pointer.window_focused = Some(false);
                stop_camera_input(&mut pointer);
                pointer.require_scene_rearm = true;
                pointer.scene_focus = false;
                pointer.mods = [false; 6];
                pointer.pan = false;
                pointer.canvas_press = false;
                pointer.dna_press = false;
                pointer.dna_pan = false;
                pointer.scene_drag = None;
                state.detail_preview_world = None;
                state.clear_drag();
                state.design.drag = None;
                state.wire = None;
                if state.scene_primary {
                    state.drawing = false;
                } else if state.drawing {
                    state.drawing = false;
                    state.draft.clear();
                    state.author.clear_draft();
                    state.brush_preview.clear();
                    state.brush_revision = None;
                }
            }
            _ => {}
        }
    }
    let navigating = !pointer.require_scene_rearm
        && pointer.window_focused.unwrap_or(w.focused)
        && state.scene_visible(e.doc.active)
        && !state.session.blocks_scene()
        && !state.palette.open
        && !state.asset_studio.open
        && state.editing.is_none()
        && pointer.scene_drag.is_none();
    if !navigating {
        stop_camera_input(&mut pointer);
    } else if (!state.scene_primary || state.detail_3d) && pointer.fly_keys.iter().any(|v| *v) {
        let k = pointer.fly_keys.map(|v| if v { 1. } else { 0. });
        let v = Vec3::new(k[1] - k[0], k[3] - k[2], k[5] - k[4]);
        state.engage_camera(&projection);
        state
            .navigation
            .move_local(v, time.delta_secs(), pointer.mods[4..].iter().any(|b| *b));
    }
    if let Some(options) = &mut cursor_options {
        let grab = if pointer.scene_fly && navigating {
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        };
        if options.grab_mode != grab {
            options.grab_mode = grab;
            options.visible = grab == CursorGrabMode::None;
        }
    }
    sync_inspector(&mut state, &e, &mut pointer);
    sync_layout(&mut state, &mut pointer, window_size);
    if state.session.exit_requested {
        exit.write(AppExit::Success);
    }
}

/// Reproducible import/export workflow through the same editable source panel actions.
pub(super) fn seed_sources(e: &mut Editor, s: &mut State, size: Vec2) -> Result<(), String> {
    use project::SourceKind;
    s.apply(e, Action::VisionSources(true), size)?;
    let records = [
        (
            "boundary.geojson",
            SourceKind::Boundary,
            CoordinatesChoice::Wgs84,
            r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"name":"Граница"},"geometry":{"type":"Polygon","coordinates":[[[48.000,54.000],[48.004,54.000],[48.004,54.003],[48.000,54.003],[48.000,54.000]]]}}]}"#,
        ),
        (
            "buildings.geojson",
            SourceKind::Buildings,
            CoordinatesChoice::Metres,
            r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"source":"Обмер"},"geometry":{"type":"MultiPolygon","coordinates":[[[[0,0],[12,0],[12,8],[0,8],[0,0]],[[2,2],[5,2],[5,4],[2,4],[2,2]]],[[[17,4],[23,4],[23,10],[17,10],[17,4]]]]}}]}"#,
        ),
        (
            "utilities.geojson",
            SourceKind::Utilities,
            CoordinatesChoice::Millimetres,
            r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"network":"Вода"},"geometry":{"type":"MultiLineString","coordinates":[[[0,12000],[26000,12000]],[[8000,12000],[8000,-5000]]]}}]}"#,
        ),
    ];
    for (name, kind, coords, json) in records {
        let path = e.path.with_extension(name);
        std::fs::write(&path, json).map_err(|e| e.to_string())?;
        s.apply(e, Action::SourceKind(kind), size)?;
        s.apply(e, Action::SourceCoordinates(coords), size)?;
        s.apply(e, Action::SourceImport, size)?;
        s.editing.as_mut().unwrap().buffer = path.to_string_lossy().into_owned();
        s.apply(e, Action::ApplyText, size)?;
    }
    s.apply(e, Action::SourceExport, size)?;
    let export = e.path.with_extension("export.geojson");
    s.editing.as_mut().unwrap().buffer = export.to_string_lossy().into_owned();
    s.apply(e, Action::ApplyText, size)?;
    if std::fs::read(&export).map_err(|e| e.to_string())?
        != std::fs::read(e.path.with_extension("utilities.geojson")).map_err(|e| e.to_string())?
    {
        return Err("Выгрузка отличается от исходного файла".into());
    }
    s.apply(e, Action::SourceToggle(2), size)?;
    s.apply(e, Action::Undo, size)?;
    s.apply(e, Action::Tab(Space::Concept), size)?;
    s.fit(&e.doc.model, Space::Concept, size);
    s.apply(e, Action::Tool(Tool::Tree), size)?;
    let q = s.local_position(&e.doc.model, Space::Concept, Point2::new(8., 16.));
    s.press(e, q)?;
    s.apply(e, Action::Save, size)?;
    let saved = e.doc.model.to_json().map_err(|x| x.to_string())?;
    e.key(KeyCode::KeyO, true, None)?;
    if e.doc.model.to_json().map_err(|x| x.to_string())? != saved {
        return Err("Исходный слой изменился после открытия".into());
    }
    s.saved_revision = e.doc.model.revision();
    Ok(())
}
/// Genuine binary DWG through the same path editor and source actions as the desktop window.
pub(super) fn seed_dwg(e: &mut Editor, s: &mut State, size: Vec2) -> Result<(), String> {
    let bytes = project::dwg::demo_dwg()?;
    let input = e.path.with_extension("source.dwg");
    let output = e.path.with_extension("export.dwg");
    std::fs::write(&input, &bytes).map_err(|x| x.to_string())?;
    s.apply(e, Action::VisionSources(true), size)?;
    s.apply(
        e,
        Action::SourceCoordinates(CoordinatesChoice::DwgHeader),
        size,
    )?;
    s.apply(e, Action::SourceImport, size)?;
    s.editing.as_mut().unwrap().buffer = input.to_string_lossy().into_owned();
    s.apply(e, Action::ApplyText, size)?;
    s.apply(e, Action::SourceExport, size)?;
    s.editing.as_mut().unwrap().buffer = output.to_string_lossy().into_owned();
    s.apply(e, Action::ApplyText, size)?;
    if std::fs::read(&output).map_err(|x| x.to_string())? != bytes {
        return Err("Исходный DWG изменился при выгрузке".into());
    }
    s.apply(e, Action::SourceToggle(1), size)?;
    s.apply(e, Action::Undo, size)?;
    s.apply(e, Action::Tab(Space::Concept), size)?;
    s.fit(&e.doc.model, Space::Concept, size);
    s.apply(e, Action::Tool(Tool::Tree), size)?;
    let q = s.local_position(&e.doc.model, Space::Concept, Point2::new(8., 16.));
    s.press(e, q)?;
    let source = s
        .choice_record(Space::Concept)
        .ok_or("Не создан условный символ над DWG")?;
    s.apply(e, Action::DetailBirch, size)?;
    let plant = s
        .choice_record(Space::Detail)
        .ok_or("Не создан детальный экземпляр над DWG")?;
    if !matches!(e.doc.model.record(plant),Some(Artifact::Plant{plant}) if plant.source_concept==source)
    {
        return Err("Потеряна связь растения с замыслом над DWG".into());
    }
    s.apply(e, Action::Save, size)?;
    let saved = e.doc.model.to_json().map_err(|x| x.to_string())?;
    e.key(KeyCode::KeyO, true, None)?;
    if saved != e.doc.model.to_json().map_err(|x| x.to_string())? {
        return Err("DWG изменился после открытия проекта".into());
    }
    s.saved_revision = e.doc.model.revision();
    Ok(())
}
/// The same native actions and pointer gestures on a physically encoded surveyed DWG.
pub(super) fn seed_site(e: &mut Editor, s: &mut State, size: Vec2) -> Result<(), String> {
    use project::planting::PlantType;
    use project::survey::LayerRole;
    let input = e.path.with_extension("source.dwg");
    let output = e.path.with_extension("export.dwg");
    let schedule_path = e.path.with_extension("schedule.csv");
    let bytes = project::dwg::surveyed_dwg()?;
    std::fs::write(&input, &bytes).map_err(|x| x.to_string())?;
    s.apply(e, Action::VisionSources(true), size)?;
    s.apply(e, Action::SourceImport, size)?;
    s.editing.as_mut().unwrap().buffer = input.to_string_lossy().into_owned();
    s.apply(e, Action::ApplyText, size)?;
    s.apply(e, Action::SourceSetup(true), size)?;
    let roles = {
        let Some(Artifact::SourceLayer { layer }) = e.doc.model.record(1) else {
            return Err("Нет DWG".into());
        };
        let dwg = layer.native_dwg.as_ref().unwrap();
        dwg.layers
            .iter()
            .enumerate()
            .filter_map(|(i, l)| match l.name.as_str() {
                "Граница" => Some((i, LayerRole::Boundary)),
                "Отметки" => Some((i, LayerRole::SurveyPoints)),
                "Бровка" => Some((i, LayerRole::Breaklines)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for (index, role) in roles {
        let steps = LayerRole::all().iter().position(|r| *r == role).unwrap();
        for _ in 0..steps {
            s.apply(e, Action::NativeLayerRole(index), size)?;
        }
    }
    s.apply(e, Action::SourceCreateSite, size)?;
    let first = e.doc.model.to_json().map_err(|x| x.to_string())?;
    s.apply(e, Action::Undo, size)?;
    if e.doc.model.site().is_some() {
        return Err("Отмена участка не сработала".into());
    }
    s.apply(e, Action::Redo, size)?;
    if e.doc.model.to_json().map_err(|x| x.to_string())? != first {
        return Err("Повтор создания участка изменил исходные данные".into());
    }
    s.apply(e, Action::SourceExport, size)?;
    s.editing.as_mut().unwrap().buffer = output.to_string_lossy().into_owned();
    s.apply(e, Action::ApplyText, size)?;
    if std::fs::read(&output).map_err(|x| x.to_string())? != bytes {
        return Err("Оригинал DWG изменился".into());
    }
    s.apply(e, Action::SourceAlbum, size)?;
    s.apply(e, Action::SourceFromNote(1), size)?;
    s.apply(e, Action::Tab(Space::Concept), size)?;
    s.fit(&e.doc.model, Space::Concept, size);
    let at = |x, y| Point2::new(500_000. + x, 6_000_000. + y);
    s.apply(e, Action::Tool(Tool::Path), size)?;
    for (x, y) in [(0., 15.), (30., 15.)] {
        let q = s.local_position(&e.doc.model, Space::Concept, at(x, y));
        s.press(e, q)?;
    }
    s.apply(e, Action::Finish, size)?;
    s.apply(e, Action::Tool(Tool::Mask), size)?;
    for (x, y) in [(2., 19.), (15., 19.), (15., 28.), (2., 28.)] {
        let q = s.local_position(&e.doc.model, Space::Concept, at(x, y));
        s.press(e, q)?;
    }
    s.apply(e, Action::Finish, size)?;
    s.apply(e, Action::PlantingOpen(true), size)?;
    s.apply(e, Action::PlantingType(PlantType::Shrub), size)?;
    s.apply(e, Action::PlantingDensity(0.3), size)?;
    s.apply(e, Action::PlantingPreview, size)?;
    if s.proposal.as_ref().is_none_or(|p| p.plants.is_empty()) {
        return Err("Предложение не содержит растений".into());
    }
    s.apply(e, Action::PlantingConfirm, size)?;
    for (x, y, kind, tool) in [
        (23., 22., PlantType::Birch, Tool::Tree),
        (23., 7., PlantType::Spruce, Tool::Tree),
        (8., 7., PlantType::Fern, Tool::Shrub),
    ] {
        s.apply(e, Action::Tab(Space::Concept), size)?;
        s.apply(e, Action::Tool(tool), size)?;
        let q = s.local_position(&e.doc.model, Space::Concept, at(x, y));
        s.press(e, q)?;
        s.apply(e, Action::DetailTypology(kind), size)?;
    }
    s.apply(e, Action::Tab(Space::Concept), size)?;
    s.apply(e, Action::Tool(Tool::Area), size)?;
    for (x, y) in [(11., 4.), (15., 4.), (15., 8.), (11., 8.)] {
        let q = s.local_position(&e.doc.model, Space::Concept, at(x, y));
        s.press(e, q)?;
    }
    s.apply(e, Action::Finish, size)?;
    s.apply(e, Action::DetailPaving, size)?;
    s.apply(e, Action::ScheduleExport, size)?;
    s.editing.as_mut().unwrap().buffer = schedule_path.to_string_lossy().into_owned();
    s.apply(e, Action::ApplyText, size)?;
    s.choose(Space::Detail, None);
    s.choose(Space::Concept, None);
    s.apply(e, Action::Save, size)?;
    let saved = e.doc.model.to_json().map_err(|x| x.to_string())?;
    e.key(KeyCode::KeyO, true, None)?;
    if e.doc.model.to_json().map_err(|x| x.to_string())? != saved {
        return Err("Проект изменился после открытия".into());
    }
    s.saved_revision = e.doc.model.revision();
    Ok(())
}
/// Reproducible vertical scenario through the same visual actions and pointer gestures as the window.
/// Scripted native action path for CI; the same right-panel catalogue and project commands
/// used by pointer interaction create authoritative records and four real screen captures.
/// Actual native-design-graph action sequence; seed fixture is saved before any graph.
pub(super) fn seed_design_graph(e: &mut Editor, s: &mut State, size: Vec2) -> Result<(), String> {
    use graph_editor::{Choice, NodeType};
    use project::design_graph::{GeneratedKey, GraphTerrain, NodeId};
    let act =
        |s: &mut State, e: &mut Editor, a: DesignEdit| s.apply(e, Action::DesignGraph(a), size);
    let add = |s: &mut State, e: &mut Editor, t: NodeType| -> Result<NodeId, String> {
        act(s, e, DesignEdit::Add(t))?;
        s.design.selected.ok_or("Нет созданного узла".into())
    };
    let bind = |s: &mut State,
                e: &mut Editor,
                node: NodeId,
                c: Choice,
                id: EntityId|
     -> Result<(), String> {
        act(s, e, DesignEdit::Select(node))?;
        act(s, e, DesignEdit::Pick(c))?;
        act(s, e, DesignEdit::Choose(id))
    };
    let link = |s: &mut State,
                e: &mut Editor,
                src: NodeId,
                dst: NodeId,
                slot: usize|
     -> Result<(), String> {
        act(s, e, DesignEdit::Output(src))?;
        act(s, e, DesignEdit::Input(dst, slot))
    };
    let param = |s: &mut State,
                 e: &mut Editor,
                 id: NodeId,
                 p: DesignParam,
                 value: &str|
     -> Result<(), String> {
        act(s, e, DesignEdit::Select(id))?;
        act(s, e, DesignEdit::Parameter(p))?;
        s.editing.as_mut().ok_or("Нет поля графа")?.buffer = value.into();
        s.apply(e, Action::ApplyText, size)
    };
    s.apply(e, Action::Tab(Space::Concept), size)?;
    let make_surface = |s: &mut State,
                        e: &mut Editor,
                        label: &str,
                        x: f64,
                        y: f64,
                        w: f64,
                        h: f64|
     -> Result<EntityId, String> {
        s.change(
            e,
            Command::CreateConceptSurface(SurfaceDraft {
                vertices: vec![
                    Point2::new(x, y),
                    Point2::new(x + w, y),
                    Point2::new(x + w, y + h),
                    Point2::new(x, y + h),
                ],
                label: label.into(),
                note: None,
                tint: [165, 150, 115],
                texture_ref: None,
            }),
        )?;
        e.doc
            .model
            .records()
            .iter()
            .rev()
            .find_map(|(id, a)| matches!(a, Artifact::Surface { .. }).then_some(*id))
            .ok_or("Нет контура".into())
    };
    let mask = make_surface(s, e, "Поле посадки · 400 м²", 0., 0., 20., 20.)?;
    let paving_source = make_surface(s, e, "Терраса · 100 м²", 24., 0., 10., 10.)?;
    let mut birch = project::catalog::PlantCatalogEntry::default();
    birch.profile.name = "Пример · берёза".into();
    let birch_id = s.change(e, Command::Append(Artifact::PlantCatalog { entry: birch }))?;
    let mut shrub = project::catalog::PlantCatalogEntry::default();
    shrub.profile.name = "Пример · куст".into();
    shrub.profile.species = "Куст условный".into();
    shrub.profile.model_key = project::planting::PlantType::Shrub.model().into();
    shrub.profile.planting_height_m = 0.5;
    shrub.profile.planting_crown_m = 0.5;
    shrub.profile.mature_height_m = 1.8;
    shrub.profile.mature_crown_m = 2.;
    shrub.profile.growth_years = 5;
    let shrub_id = s.change(e, Command::Append(Artifact::PlantCatalog { entry: shrub }))?;
    let mut construction = project::catalog::PavingCatalogEntry::default();
    construction.profile.name = "Пример · терраса".into();
    let paving_catalog = s.change(
        e,
        Command::Append(Artifact::PavingCatalog {
            entry: construction,
        }),
    )?;
    let manual_symbol = s.change(
        e,
        Command::Append(Artifact::Symbol {
            symbol: ConceptSymbol {
                generation: None,
                kind: ConceptKind::Tree,
                label: "Ручной экземпляр".into(),
                position: Point2::new(10., 10.),
                diameter_m: 5.,
                note: None,
            },
        }),
    )?;
    let manual = e
        .doc
        .model
        .detail_from_catalog(manual_symbol, birch_id)
        .map_err(|x| x.to_string())?
        .id;
    let manual_before = e.doc.model.record(manual).cloned();
    let mask_before = e.doc.model.record(mask).cloned();
    let paving_source_before = e.doc.model.record(paving_source).cloned();
    let seed = e.doc.model.to_json().map_err(|x| x.to_string())?;
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(e.path.with_extension("seed.json"))
        .and_then(|mut f| f.write_all(seed.as_bytes()))
        .map_err(|x| x.to_string())?;
    act(s, e, DesignEdit::Toggle)?;
    let contour = add(s, e, NodeType::Contour)?;
    bind(s, e, contour, Choice::Contour, mask)?;
    let field = add(s, e, NodeType::Field)?;
    let a = add(s, e, NodeType::PlantCatalog)?;
    bind(s, e, a, Choice::PlantCatalog, birch_id)?;
    let b = add(s, e, NodeType::PlantCatalog)?;
    bind(s, e, b, Choice::PlantCatalog, shrub_id)?;
    let mix = add(s, e, NodeType::Mix)?;
    let out = add(s, e, NodeType::Planting)?;
    link(s, e, contour, field, 0)?;
    link(s, e, a, mix, 0)?;
    link(s, e, b, mix, 1)?;
    // Wrong type and self-cycle must not alter topology or history.
    let before_err = e.doc.model.design_graph().clone();
    let revision = e.doc.model.revision();
    act(s, e, DesignEdit::Output(contour))?;
    if act(s, e, DesignEdit::Input(out, 1)).is_ok() {
        return Err("Принят неверный тип".into());
    }
    s.design.pending = None;
    act(s, e, DesignEdit::Output(mix))?;
    if act(s, e, DesignEdit::Input(mix, 0)).is_ok() {
        return Err("Принят цикл".into());
    }
    s.design.pending = None;
    if e.doc.model.design_graph() != &before_err || e.doc.model.revision() != revision {
        return Err("Отказ изменил граф".into());
    }
    link(s, e, field, out, 0)?;
    link(s, e, mix, out, 1)?;
    param(s, e, field, DesignParam::Spacing, "4")?;
    param(s, e, field, DesignParam::Density, "1")?;
    param(s, e, mix, DesignParam::Weight, "0.65")?;
    // Node body drag is the same native gesture, persisted independently.
    let n = e
        .doc
        .model
        .design_graph()
        .node(mix)
        .ok_or("Нет узла Mix")?
        .clone();
    let at = graph_editor::node_rect(&s.design, &n).center();
    s.design.press(e.doc.model.design_graph(), at);
    s.release_design_drag(e, at + Vec2::new(32., 24.))?;
    if e.doc.model.design_graph().node(mix).unwrap().position == n.position {
        return Err("Не сохранено положение узла".into());
    }
    act(s, e, DesignEdit::Select(out))?;
    let count = e.doc.model.records().len();
    act(s, e, DesignEdit::Preview)?;
    let first = s.design.preview.as_ref().ok_or("Нет предложения")?;
    if first.terrain != GraphTerrain::FlatDatum
        || first.diff.added == 0
        || e.doc.model.records().len() != count
    {
        return Err("Предпросмотр изменил проект или нет посадок".into());
    }
    act(s, e, DesignEdit::Apply)?;
    let first_ids = e
        .doc
        .model
        .design_graph()
        .generated
        .iter()
        .filter(|r| r.active && r.key.output == out)
        .map(|r| (r.key, r.object_id))
        .collect::<std::collections::BTreeMap<GeneratedKey, EntityId>>();
    let edited = *first_ids.values().next().ok_or("Нет результата посадки")?;
    let Some(Artifact::Plant { plant }) = e.doc.model.record(edited) else {
        return Err("Нет реального растения".into());
    };
    let mut plant = plant.clone();
    plant.specification = "Отредактировано вручную · сохранить".into();
    s.change(
        e,
        Command::ReplaceRecord {
            id: edited,
            item: Artifact::Plant { plant },
        },
    )?;
    let edited_before = e.doc.model.record(edited).cloned();
    // Change seed and density; protect manual adjustment, keep unchanged cell IDs.
    param(s, e, field, DesignParam::Seed, "73")?;
    param(s, e, field, DesignParam::Density, "0.65")?;
    act(s, e, DesignEdit::Select(out))?;
    act(s, e, DesignEdit::Preview)?;
    let update = s.design.preview.as_ref().ok_or("Нет обновления")?;
    if update.diff.protected == 0 {
        return Err("Ручной объект не защищён".into());
    }
    let before = e.doc.model.to_json().map_err(|x| x.to_string())?;
    act(s, e, DesignEdit::Apply)?;
    let after = e.doc.model.to_json().map_err(|x| x.to_string())?;
    if e.doc.model.record(edited).cloned() != edited_before
        || e.doc.model.record(manual).cloned() != manual_before
        || e.doc.model.record(mask).cloned() != mask_before
    {
        return Err("Ручная работа или контур изменились".into());
    }
    for r in e
        .doc
        .model
        .design_graph()
        .generated
        .iter()
        .filter(|r| r.active && r.key.output == out)
    {
        if let Some(old) = first_ids.get(&r.key)
            && *old != r.object_id
        {
            return Err("Потеряна стабильная идентичность ячейки".into());
        }
    }
    let semantic = |v: &str| -> Result<serde_json::Value, String> {
        let mut v: serde_json::Value = serde_json::from_str(v).map_err(|x| x.to_string())?;
        v.as_object_mut().ok_or("Нет проекта")?.remove("next_id");
        Ok(v)
    };
    s.apply(e, Action::Undo, size)?;
    if semantic(&e.doc.model.to_json().map_err(|x| x.to_string())?)? != semantic(&before)? {
        return Err("Отмена графа не атомарна".into());
    }
    s.apply(e, Action::Redo, size)?;
    if semantic(&e.doc.model.to_json().map_err(|x| x.to_string())?)? != semantic(&after)? {
        return Err("Повтор графа не атомарен".into());
    }
    let region = add(s, e, NodeType::Contour)?;
    bind(s, e, region, Choice::Contour, paving_source)?;
    let recipe = add(s, e, NodeType::PavingCatalog)?;
    bind(s, e, recipe, Choice::PavingCatalog, paving_catalog)?;
    let paving = add(s, e, NodeType::PavingLayout)?;
    link(s, e, region, paving, 0)?;
    link(s, e, recipe, paving, 1)?;
    act(s, e, DesignEdit::Select(paving))?;
    act(s, e, DesignEdit::Preview)?;
    let p = s
        .design
        .preview
        .as_ref()
        .and_then(|v| v.paving.as_ref())
        .ok_or("Нет предложения мощения")?;
    if (p.area_m2 - 100.).abs() > 1e-8 || (p.volume_m3 - 24.).abs() > 1e-8 {
        return Err("Неверная площадь или объём".into());
    }
    act(s, e, DesignEdit::Apply)?;
    if e.doc.model.record(paving_source).cloned() != paving_source_before {
        return Err("Концепция мощения изменена".into());
    }
    s.apply(e, Action::Save, size)?;
    let saved = e.doc.model.to_json().map_err(|x| x.to_string())?;
    e.key(KeyCode::KeyO, true, None)?;
    if e.doc.model.to_json().map_err(|x| x.to_string())? != saved {
        return Err("Граф изменился при открытии".into());
    }
    s.saved_revision = e.doc.model.revision();
    Ok(())
}
pub(super) fn design_capture_phase(
    e: &mut Editor,
    s: &mut State,
    phase: usize,
    size: Vec2,
) -> Result<(), String> {
    use project::design_graph::GraphPort;
    let find = |port| {
        e.doc
            .model
            .design_graph()
            .nodes
            .iter()
            .find(|n| n.kind.output() == port)
            .map(|n| n.id)
            .ok_or("Нет выхода")
    };
    let plant = find(GraphPort::Plants)?;
    let paving = find(GraphPort::Paving)?;
    let act =
        |s: &mut State, e: &mut Editor, a: DesignEdit| s.apply(e, Action::DesignGraph(a), size);
    if phase < 3 {
        e.doc.active = Space::Concept;
        s.design.open = true;
        s.design.plan = false;
        s.design.fit(e.doc.model.design_graph(), size);
        act(
            s,
            e,
            DesignEdit::Select(if phase == 2 { paving } else { plant }),
        )?;
        act(s, e, DesignEdit::Preview)?;
        if phase == 1 {
            act(s, e, DesignEdit::Plan(true))?;
        }
    } else {
        s.design.open = false;
        e.doc.active = Space::Detail;
        s.choose(Space::Detail, None);
        s.fit(&e.doc.model, Space::Detail, size);
        if phase == 4 {
            s.apply(e, Action::DetailOverview, size)?;
        }
    }
    Ok(())
}

/// Exercise the same native graph actions in CI and produce comparison frames of
/// every available algorithm on one concave source. The seed file is usable by
/// the independent actual pointer/keyboard test via `--spaces`.
pub(super) fn seed_pattern_graph(e: &mut Editor, s: &mut State, size: Vec2) -> Result<(), String> {
    use graph_editor::{Choice, NodeType};
    s.apply(e, Action::Tab(Space::Concept), size)?;
    s.change(
        e,
        Command::CreateConceptSurface(SurfaceDraft {
            vertices: [
                (0., 0.),
                (30., 0.),
                (30., 30.),
                (20., 30.),
                (20., 20.),
                (10., 20.),
                (10., 30.),
                (0., 30.),
            ]
            .into_iter()
            .map(|(x, y)| Point2::new(x, y))
            .collect(),
            label: "Участок 800 м² · вогнутая граница".into(),
            note: None,
            tint: [116, 120, 112],
            texture_ref: None,
        }),
    )?;
    let source = e
        .doc
        .model
        .records()
        .iter()
        .find_map(|(id, a)| matches!(a, Artifact::Surface { .. }).then_some(*id))
        .ok_or("Нет контура")?;
    let mut paving = project::catalog::PavingCatalogEntry::default();
    paving.profile.name = "Пример · покрытие узора".into();
    s.change(
        e,
        Command::Append(Artifact::PavingCatalog { entry: paving }),
    )?;
    let mut plant = project::catalog::PlantCatalogEntry::default();
    plant.profile.name = "Пример · растение узора".into();
    let plant_id = s.change(e, Command::Append(Artifact::PlantCatalog { entry: plant }))?;
    let manual = s.change(
        e,
        Command::Append(Artifact::Symbol {
            symbol: ConceptSymbol {
                generation: None,
                kind: ConceptKind::Tree,
                label: "Ручное дерево вне узора".into(),
                position: Point2::new(-4., 4.),
                diameter_m: 3.,
                note: None,
            },
        }),
    )?;
    e.doc
        .model
        .detail_from_catalog(manual, plant_id)
        .map_err(|x| x.to_string())?;
    let seed = e.doc.model.to_json().map_err(|x| x.to_string())?;
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(e.path.with_extension("seed.json"))
        .and_then(|mut f| f.write_all(seed.as_bytes()))
        .map_err(|x| x.to_string())?;
    let act = |s: &mut State, e: &mut Editor, a| s.apply(e, Action::DesignGraph(a), size);
    act(s, e, DesignEdit::Toggle)?;
    act(s, e, DesignEdit::Add(NodeType::Contour))?;
    let contour = s.design.selected.ok_or("Нет узла контура")?;
    act(s, e, DesignEdit::Pick(Choice::Contour))?;
    act(s, e, DesignEdit::Choose(source))?;
    for t in [NodeType::ZonePattern, NodeType::PathPattern] {
        act(s, e, DesignEdit::Add(t))?;
        let id = s.design.selected.ok_or("Нет узла узора")?;
        act(s, e, DesignEdit::Output(contour))?;
        act(s, e, DesignEdit::Input(id, 0))?;
    }
    Ok(())
}

pub(super) fn pattern_capture_phase(
    e: &mut Editor,
    s: &mut State,
    phase: usize,
    size: Vec2,
) -> Result<(), String> {
    use graph_editor::{Choice, NodeType};
    use project::design_graph::{GraphPort, GraphTerrain};
    use project::design_patterns::{PathPattern, ZonePattern};
    let find = |port| {
        e.doc
            .model
            .design_graph()
            .nodes
            .iter()
            .find(|n| n.kind.output() == port)
            .map(|n| n.id)
            .ok_or("Нет выхода узора")
    };
    let zone = find(GraphPort::Zones)?;
    let path = find(GraphPort::Paths)?;
    let act = |s: &mut State, e: &mut Editor, a| s.apply(e, Action::DesignGraph(a), size);
    if phase <= 15 {
        e.doc.active = Space::Concept;
        s.design.open = true;
        s.design.plan = false;
        s.design.fit(e.doc.model.design_graph(), size);
        let id = if (1..=5).contains(&phase) { zone } else { path };
        act(s, e, DesignEdit::Select(id))?;
        if phase == 0 {
            act(s, e, DesignEdit::PatternGallery(true))?;
            return Ok(());
        }
        let before = e.doc.model.records().len();
        if phase <= 5 {
            act(
                s,
                e,
                DesignEdit::ZoneAlgorithm(graph_editor::ZONE_PATTERNS[phase - 1]),
            )?;
        } else if phase == 15 {
            act(s, e, DesignEdit::PathAlgorithm(PathPattern::Chladni))?;
            act(s, e, DesignEdit::BoundarySetback(true))?;
        } else {
            act(
                s,
                e,
                DesignEdit::PathAlgorithm(graph_editor::PATH_PATTERNS[phase - 6]),
            )?;
        }
        act(s, e, DesignEdit::Preview)?;
        if phase == 15 {
            e.status = "Хладни · проверенный отступ осей на ширину дорожки".into();
        }
        let p = s.design.preview.as_ref().ok_or("Нет предпросмотра узора")?;
        if p.terrain != GraphTerrain::FlatDatum
            || e.doc.model.records().len() != before
            || p.diff.added == 0
        {
            return Err("Предпросмотр не должен менять объекты или быть пустым".into());
        }
        if phase <= 5
            && ((p.zones.iter().map(|z| z.area_m2).sum::<f64>() - 800.).abs() > 0.02
                || p.zones.len() < 2)
        {
            return Err("Разбиение не сохраняет площадь участка".into());
        }
        if phase >= 6 && (p.paths.is_empty() || !p.zones.is_empty()) {
            return Err("Дорожки не являются зонами".into());
        }
        println!(
            "Actual pattern preview phase {phase}: {} zones / {} paths, exact model unchanged",
            p.zones.len(),
            p.paths.len()
        );
        act(s, e, DesignEdit::Plan(true))?;
        return Ok(());
    }
    if phase == 16 {
        let source_before = e.doc.model.records().to_vec();
        act(s, e, DesignEdit::Select(zone))?;
        act(s, e, DesignEdit::ZoneAlgorithm(ZonePattern::Voronoi))?;
        act(s, e, DesignEdit::Preview)?;
        act(s, e, DesignEdit::Apply)?;
        act(s, e, DesignEdit::Select(path))?;
        act(s, e, DesignEdit::PathAlgorithm(PathPattern::Chladni))?;
        act(s, e, DesignEdit::BoundarySetback(false))?;
        act(s, e, DesignEdit::Preview)?;
        let before = e.doc.model.to_json().map_err(|x| x.to_string())?;
        act(s, e, DesignEdit::Apply)?;
        let semantic = |v: &str| -> Result<serde_json::Value, String> {
            let mut v: serde_json::Value = serde_json::from_str(v).map_err(|x| x.to_string())?;
            v.as_object_mut().ok_or("Нет проекта")?.remove("next_id");
            Ok(v)
        };
        let after = e.doc.model.to_json().map_err(|x| x.to_string())?;
        s.apply(e, Action::Undo, size)?;
        if semantic(&e.doc.model.to_json().map_err(|x| x.to_string())?)? != semantic(&before)? {
            return Err("Отмена дорожек не атомарна".into());
        }
        s.apply(e, Action::Redo, size)?;
        if semantic(&e.doc.model.to_json().map_err(|x| x.to_string())?)? != semantic(&after)? {
            return Err("Повтор дорожек не атомарен".into());
        }
        let ids = e
            .doc
            .model
            .design_graph()
            .generated
            .iter()
            .filter(|r| r.active && r.key.output == path)
            .map(|r| (r.key, r.object_id))
            .collect::<std::collections::BTreeMap<_, _>>();
        let edited = *ids.values().next().ok_or("Нет реальной дорожки")?;
        e.doc
            .model
            .set_concept_path_width(edited, 0.8)
            .map_err(|x| x.to_string())?;
        let saved_path = e.doc.model.record(edited).cloned();
        act(s, e, DesignEdit::Select(path))?;
        act(s, e, DesignEdit::Parameter(DesignParam::Width))?;
        s.editing.as_mut().ok_or("Нет ширины")?.buffer = "1.5".into();
        s.apply(e, Action::ApplyText, size)?;
        act(s, e, DesignEdit::Preview)?;
        if s.design
            .preview
            .as_ref()
            .is_none_or(|p| p.diff.protected != 1 || p.diff.updated == 0)
        {
            return Err("Ручная ширина не защищена или нет обновления".into());
        }
        act(s, e, DesignEdit::Apply)?;
        if e.doc.model.record(edited).cloned() != saved_path
            || e.doc
                .model
                .design_graph()
                .generated
                .iter()
                .filter(|r| r.active && r.key.output == path)
                .any(|r| ids.get(&r.key) != Some(&r.object_id))
        {
            return Err("Потеря стабильных ID/ручного пути".into());
        }
        // Compose an actual generated zone into the existing L3 paving graph.
        let zone_id = e
            .doc
            .model
            .design_graph()
            .generated
            .iter()
            .find(|r| r.active && r.key.output == zone)
            .map(|r| r.object_id)
            .ok_or("Нет реальной зоны")?;
        let catalog = e
            .doc
            .model
            .records()
            .iter()
            .find_map(|(id, a)| matches!(a, Artifact::PavingCatalog { .. }).then_some(*id))
            .ok_or("Нет конструкции")?;
        act(s, e, DesignEdit::Add(NodeType::Contour))?;
        let region = s.design.selected.ok_or("Нет контура зоны")?;
        act(s, e, DesignEdit::Pick(Choice::Contour))?;
        act(s, e, DesignEdit::Choose(zone_id))?;
        act(s, e, DesignEdit::Add(NodeType::PavingCatalog))?;
        let recipe = s.design.selected.ok_or("Нет узла конструкции")?;
        act(s, e, DesignEdit::Pick(Choice::PavingCatalog))?;
        act(s, e, DesignEdit::Choose(catalog))?;
        act(s, e, DesignEdit::Add(NodeType::PavingLayout))?;
        let paving = s.design.selected.ok_or("Нет выхода мощения")?;
        act(s, e, DesignEdit::Output(region))?;
        act(s, e, DesignEdit::Input(paving, 0))?;
        act(s, e, DesignEdit::Output(recipe))?;
        act(s, e, DesignEdit::Input(paving, 1))?;
        act(s, e, DesignEdit::Preview)?;
        act(s, e, DesignEdit::Apply)?;
        for (id, item) in source_before.iter() {
            if e.doc.model.record(*id) != Some(item) {
                return Err("Исходная или ручная запись изменена".into());
            }
        }
        s.apply(e, Action::Save, size)?;
        let saved = e.doc.model.to_json().map_err(|x| x.to_string())?;
        e.key(KeyCode::KeyO, true, None)?;
        if e.doc.model.to_json().map_err(|x| x.to_string())? != saved {
            return Err("Узор изменился при открытии".into());
        }
        s.saved_revision = e.doc.model.revision();
        s.design.open = false;
        e.doc.active = Space::Concept;
        s.fit(&e.doc.model, Space::Concept, size);
        s.choose(Space::Concept, None);
        return Ok(());
    }
    s.design.open = false;
    e.doc.active = Space::Detail;
    s.choose(Space::Detail, None);
    s.fit(&e.doc.model, Space::Detail, size);
    s.apply(e, Action::DetailOverview, size)?;
    Ok(())
}

/// Reproducible organic study in the same native project, on an irregular
/// design envelope with a real hand-authored guide and independent no-go zone.
pub(super) fn seed_organic_graph(e: &mut Editor, s: &mut State, size: Vec2) -> Result<(), String> {
    use graph_editor::{Choice, NodeType};
    s.apply(e, Action::Tab(Space::Concept), size)?;
    let surface = |s: &mut State,
                   e: &mut Editor,
                   label: &str,
                   tint: [u8; 3],
                   vertices: &[(f64, f64)]|
     -> Result<EntityId, String> {
        s.change(
            e,
            Command::CreateConceptSurface(SurfaceDraft {
                vertices: vertices.iter().map(|&(x, y)| Point2::new(x, y)).collect(),
                label: label.into(),
                note: None,
                tint,
                texture_ref: None,
            }),
        )?;
        e.doc
            .model
            .records()
            .iter()
            .rev()
            .find_map(|(id, a)| matches!(a, Artifact::Surface { .. }).then_some(*id))
            .ok_or("Не создан контур".into())
    };
    let boundary = surface(
        s,
        e,
        "Участок · эскизная граница",
        [104, 117, 108],
        &[
            (0., 8.),
            (25., 0.),
            (74., 3.),
            (97., 20.),
            (91., 59.),
            (67., 68.),
            (29., 58.),
            (2., 48.),
        ],
    )?;
    let obstacle = surface(
        s,
        e,
        "Запретная зона · сохранить",
        [129, 102, 87],
        &[(46., 11.), (55., 11.), (58., 20.), (46., 21.)],
    )?;
    let guide = e
        .doc
        .model
        .add_concept_path(project::ConceptPathDraft {
            points: [
                (3., 27.),
                (10., 25.5),
                (17., 25.),
                (24., 27.),
                (30., 31.),
                (36., 36.5),
                (43., 41.5),
                (50., 44.),
                (57., 43.7),
                (64., 40.),
                (72., 33.5),
                (79., 27.5),
                (86., 23.8),
                (94., 22.),
            ]
            .into_iter()
            .map(|(x, y)| Point2::new(x, y))
            .collect(),
            width_m: 3.,
            label: "Основная направляющая · вручную".into(),
        })
        .map_err(|x| x.to_string())?
        .id;
    let mut shrubs = project::catalog::PlantCatalogEntry::default();
    shrubs.profile.name = "Пример · низкий куст для острова".into();
    shrubs.profile.species = "Куст условный".into();
    shrubs.profile.model_key = project::planting::PlantType::Shrub.model().into();
    shrubs.profile.planting_height_m = 0.4;
    shrubs.profile.planting_crown_m = 0.5;
    shrubs.profile.mature_height_m = 1.5;
    shrubs.profile.mature_crown_m = 1.8;
    shrubs.profile.growth_years = 5;
    s.change(e, Command::Append(Artifact::PlantCatalog { entry: shrubs }))?;
    let seed = e.doc.model.to_json().map_err(|x| x.to_string())?;
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(e.path.with_extension("seed.json"))
        .and_then(|mut f| f.write_all(seed.as_bytes()))
        .map_err(|x| x.to_string())?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(e.path.with_extension("previews.jsonl"))
        .map_err(|x| x.to_string())?;
    let act = |s: &mut State, e: &mut Editor, a| s.apply(e, Action::DesignGraph(a), size);
    let add = |s: &mut State, e: &mut Editor, t: NodeType| -> Result<u64, String> {
        act(s, e, DesignEdit::Add(t))?;
        s.design.selected.ok_or("Нет узла".into())
    };
    let bind = |s: &mut State, e: &mut Editor, node, c, id| -> Result<(), String> {
        act(s, e, DesignEdit::Select(node))?;
        act(s, e, DesignEdit::Pick(c))?;
        act(s, e, DesignEdit::Choose(id))
    };
    let link = |s: &mut State, e: &mut Editor, src, dst, slot| -> Result<(), String> {
        act(s, e, DesignEdit::Output(src))?;
        act(s, e, DesignEdit::Input(dst, slot))
    };
    act(s, e, DesignEdit::Toggle)?;
    let a = add(s, e, NodeType::Contour)?;
    bind(s, e, a, Choice::Contour, boundary)?;
    let b = add(s, e, NodeType::Axis)?;
    bind(s, e, b, Choice::Axis, guide)?;
    let c = add(s, e, NodeType::Contour)?;
    bind(s, e, c, Choice::Contour, obstacle)?;
    let flow = add(s, e, NodeType::FlowField)?;
    let paths = add(s, e, NodeType::FlowPaths)?;
    let zones = add(s, e, NodeType::FlowZones)?;
    link(s, e, a, flow, 0)?;
    link(s, e, b, flow, 1)?;
    link(s, e, c, flow, 2)?;
    link(s, e, flow, paths, 0)?;
    link(s, e, flow, zones, 0)?;
    Ok(())
}

pub(super) fn organic_capture_phase(
    e: &mut Editor,
    s: &mut State,
    phase: usize,
    size: Vec2,
) -> Result<(), String> {
    use graph_editor::{Choice, NodeType};
    use project::design_graph::GraphNodeKind;
    use project::organic_patterns::FlowPreset;
    let find = |f: fn(&GraphNodeKind) -> bool| {
        e.doc
            .model
            .design_graph()
            .nodes
            .iter()
            .find(|n| f(&n.kind))
            .map(|n| n.id)
            .ok_or("Нет узла биопотока")
    };
    let flow = find(|k| matches!(k, GraphNodeKind::FlowField { .. }))?;
    let paths = find(|k| matches!(k, GraphNodeKind::FlowPaths))?;
    let zones = find(|k| matches!(k, GraphNodeKind::FlowZones))?;
    let act = |s: &mut State, e: &mut Editor, a| s.apply(e, Action::DesignGraph(a), size);
    if phase <= 4 {
        e.doc.active = Space::Concept;
        s.design.open = true;
        s.design.plan = false;
        s.design.fit(e.doc.model.design_graph(), size);
        act(s, e, DesignEdit::Select(flow))?;
        if phase == 0 {
            act(s, e, DesignEdit::PatternGallery(true))?;
            return Ok(());
        }
        if phase <= 3 {
            act(
                s,
                e,
                DesignEdit::FlowPreset(graph_editor::FLOW_PRESETS[phase - 1]),
            )?;
        } else {
            act(s, e, DesignEdit::FlowPreset(FlowPreset::FlowIslands))?;
            act(s, e, DesignEdit::FlowVariant)?;
        }
        let before = e.doc.model.to_json().map_err(|x| x.to_string())?;
        let rev = e.doc.model.revision();
        act(s, e, DesignEdit::Preview)?;
        let p = s
            .design
            .preview
            .as_ref()
            .ok_or("Нет общего предпросмотра")?;
        if p.paths.len() < 2 || p.zones.len() < 4 || p.diff != Default::default() {
            return Err(
                "Недостаточно реальных кривых/островов либо предпросмотр пометил изменение".into(),
            );
        }
        println!(
            "Actual organic preview phase {phase}: {} paths, {} zones / {:.2} m², shared immutable field",
            p.paths.len(),
            p.zones.len(),
            p.zones.iter().map(|v| v.area_m2).sum::<f64>()
        );
        let options = match &e
            .doc
            .model
            .design_graph()
            .node(flow)
            .ok_or("Нет поля")?
            .kind
        {
            GraphNodeKind::FlowField { options } => options,
            _ => return Err("Нет опций потока".into()),
        };
        let manifest = serde_json::json!({"phase":phase,"options":options,"paths":p.paths.iter().map(|v|serde_json::json!({"points":v.points,"width_m":v.width_m})).collect::<Vec<_>>(),"zones":p.zones.iter().map(|v|serde_json::json!({"vertices":v.vertices,"area_m2":v.area_m2})).collect::<Vec<_>>()});
        use std::io::Write as _;
        writeln!(
            std::fs::OpenOptions::new()
                .append(true)
                .open(e.path.with_extension("previews.jsonl"))
                .map_err(|x| x.to_string())?,
            "{manifest}"
        )
        .map_err(|x| x.to_string())?;
        if e.doc.model.revision() != rev
            || e.doc.model.to_json().map_err(|x| x.to_string())? != before
        {
            return Err("Общий предпросмотр изменил проект".into());
        }
        if act(s, e, DesignEdit::Apply).is_ok() {
            return Err("Применён промежуточный узел".into());
        }
        act(s, e, DesignEdit::Plan(true))?;
        return Ok(());
    }
    if phase == 5 {
        // A richer branching result on the same guide, using a stored seed and
        // explicit branch probability rather than perturbing arbitrary pixels.
        let sources = e.doc.model.records().to_vec();
        act(s, e, DesignEdit::Select(flow))?;
        act(s, e, DesignEdit::FlowPreset(FlowPreset::BranchingVeins))?;
        for (param, value) in [
            (DesignParam::Seed, "42"),
            (DesignParam::BranchProbability, "0.8"),
        ] {
            act(s, e, DesignEdit::Parameter(param))?;
            s.editing.as_mut().ok_or("Нет параметра")?.buffer = value.into();
            s.apply(e, Action::ApplyText, size)?;
        }
        act(s, e, DesignEdit::Preview)?;
        let both = s.design.preview.clone().ok_or("Нет потока")?;
        act(s, e, DesignEdit::Select(paths))?;
        act(s, e, DesignEdit::Preview)?;
        let pp = s.design.preview.as_ref().ok_or("Нет дорожек")?;
        if pp
            .paths
            .iter()
            .map(|p| (&p.points, p.width_m))
            .collect::<Vec<_>>()
            != both
                .paths
                .iter()
                .map(|p| (&p.points, p.width_m))
                .collect::<Vec<_>>()
        {
            return Err("Дорожки разошлись с общим полем".into());
        }
        act(s, e, DesignEdit::Apply)?;
        act(s, e, DesignEdit::Select(zones))?;
        act(s, e, DesignEdit::Preview)?;
        let zz = s.design.preview.as_ref().ok_or("Нет островов")?;
        if zz.zones.iter().map(|z| &z.vertices).collect::<Vec<_>>()
            != both.zones.iter().map(|z| &z.vertices).collect::<Vec<_>>()
        {
            return Err("Острова разошлись с общим полем".into());
        }
        act(s, e, DesignEdit::Apply)?;
        for (id, item) in &sources {
            if e.doc.model.record(*id) != Some(item) {
                return Err("Источник изменён".into());
            }
        }
        // Actual catalog-linked plants on the largest generated island through
        // the same existing contour/field/palette/planting pipeline.
        let island = e
            .doc
            .model
            .design_graph()
            .generated
            .iter()
            .filter(|r| r.active && r.key.output == zones)
            .filter_map(|r| {
                let Some(Artifact::Surface { surface }) = e.doc.model.record(r.object_id) else {
                    return None;
                };
                Some((
                    r.object_id,
                    e.doc.model.get(surface.boundary)?.shape.area()?,
                ))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|r| r.0)
            .ok_or("Нет острова")?;
        let catalog = e
            .doc
            .model
            .records()
            .iter()
            .find_map(|(id, a)| matches!(a, Artifact::PlantCatalog { .. }).then_some(*id))
            .ok_or("Нет каталога")?;
        act(s, e, DesignEdit::Add(NodeType::Contour))?;
        let contour = s.design.selected.ok_or("Нет контура")?;
        act(s, e, DesignEdit::Pick(Choice::Contour))?;
        act(s, e, DesignEdit::Choose(island))?;
        act(s, e, DesignEdit::Add(NodeType::Field))?;
        let field = s.design.selected.ok_or("Нет поля")?;
        act(s, e, DesignEdit::Parameter(DesignParam::Spacing))?;
        s.editing.as_mut().ok_or("Нет шага")?.buffer = "3".into();
        s.apply(e, Action::ApplyText, size)?;
        act(s, e, DesignEdit::Add(NodeType::PlantCatalog))?;
        let palette = s.design.selected.ok_or("Нет палитры")?;
        act(s, e, DesignEdit::Pick(Choice::PlantCatalog))?;
        act(s, e, DesignEdit::Choose(catalog))?;
        act(s, e, DesignEdit::Add(NodeType::Planting))?;
        let planting = s.design.selected.ok_or("Нет посадок")?;
        for (a, b, slot) in [
            (contour, field, 0),
            (field, planting, 0),
            (palette, planting, 1),
        ] {
            act(s, e, DesignEdit::Output(a))?;
            act(s, e, DesignEdit::Input(b, slot))?;
        }
        act(s, e, DesignEdit::Preview)?;
        if s.design.preview.as_ref().is_some_and(|p| p.diff.added > 0) {
            act(s, e, DesignEdit::Apply)?;
        }
        s.apply(e, Action::Save, size)?;
        let saved = e.doc.model.to_json().map_err(|x| x.to_string())?;
        e.key(KeyCode::KeyO, true, None)?;
        if e.doc.model.to_json().map_err(|x| x.to_string())? != saved {
            return Err("Биопоток изменился при открытии".into());
        }
        s.saved_revision = e.doc.model.revision();
        s.design.open = false;
        e.doc.active = Space::Concept;
        s.choose(Space::Concept, None);
        s.fit(&e.doc.model, Space::Concept, size);
        e.status = "Биопоток · реальные острова и дорожки · связи L3".into();
        return Ok(());
    }
    s.design.open = false;
    e.doc.active = Space::Detail;
    s.choose(Space::Detail, None);
    s.fit(&e.doc.model, Space::Detail, size);
    s.apply(e, Action::DetailOverview, size)?;
    Ok(())
}

pub(super) fn seed_catalog(e: &mut Editor, s: &mut State, size: Vec2) -> Result<(), String> {
    let catalog =
        |s: &mut State, e: &mut Editor, a: CatalogEdit| s.apply(e, Action::Catalog(a), size);
    let field =
        |s: &mut State, e: &mut Editor, f: CatalogField, value: &str| -> Result<(), String> {
            catalog(s, e, CatalogEdit::Field(f))?;
            s.editing.as_mut().ok_or("Поле не открыто")?.buffer = value.into();
            s.apply(e, Action::ApplyText, size)
        };
    s.apply(e, Action::Tab(Space::Concept), size)?;
    let source = s.change(
        e,
        Command::Append(Artifact::Symbol {
            symbol: ConceptSymbol {
                generation: None,
                kind: ConceptKind::Tree,
                label: "Условное дерево".into(),
                position: Point2::new(-5., 5.),
                diameter_m: 5.,
                note: None,
            },
        }),
    )?;
    s.choose(Space::Concept, Some(Selection::Record(source)));
    let original = e.doc.model.record(source).cloned();
    catalog(s, e, CatalogEdit::Open(CatalogKind::Plant))?;
    catalog(s, e, CatalogEdit::New)?;
    let plant_card = s.catalog.selected.ok_or("Нет карточки")?;
    for (f, v) in [
        (CatalogField::Name, "Проектная берёза"),
        (CatalogField::Cultivar, "Пример сорта"),
        (CatalogField::RootBall, "50"),
        (CatalogField::Container, "60"),
        (CatalogField::Spacing, "4.5"),
        (CatalogField::Source, "Синтетический ввод QA | 2027-01-01"),
    ] {
        field(s, e, f, v)?;
    }
    catalog(s, e, CatalogEdit::Apply)?;
    let plant = s.choice_record(Space::Detail).ok_or("Нет экземпляра")?;
    let frozen = e
        .doc
        .model
        .catalog_binding(plant)
        .ok_or("Нет паспорта")?
        .clone();
    catalog(s, e, CatalogEdit::ShowSnapshot(plant))?;
    catalog(s, e, CatalogEdit::Select(plant_card))?;
    field(s, e, CatalogField::Cultivar, "Новый пример сорта")?;
    if e.doc.model.catalog_binding(plant) != Some(&frozen) {
        return Err("Редактирование карточки изменило паспорт".into());
    }
    catalog(s, e, CatalogEdit::Apply)?;
    s.apply(e, Action::Undo, size)?;
    if e.doc.model.catalog_binding(plant) != Some(&frozen) {
        return Err("Отмена не вернула паспорт".into());
    }
    s.apply(e, Action::Redo, size)?;
    if e.doc.model.record(source).cloned() != original {
        return Err("Замысел растения изменился".into());
    }
    s.apply(e, Action::Tab(Space::Concept), size)?;
    let surface = s.change(
        e,
        Command::CreateConceptSurface(SurfaceDraft {
            vertices: vec![
                Point2::new(0., 0.),
                Point2::new(10., 0.),
                Point2::new(10., 10.),
                Point2::new(0., 10.),
            ],
            label: "Эскиз покрытия · 100 м²".into(),
            note: None,
            tint: [165, 150, 115],
            texture_ref: None,
        }),
    )?;
    // Creation of a paired geometry+record returns the record identity.
    let surface = if matches!(e.doc.model.record(surface), Some(Artifact::Surface { .. })) {
        surface
    } else {
        e.doc
            .model
            .records()
            .iter()
            .rev()
            .find_map(|(id, a)| matches!(a, Artifact::Surface { .. }).then_some(*id))
            .ok_or("Нет контура")?
    };
    s.choose(Space::Concept, Some(Selection::Record(surface)));
    catalog(s, e, CatalogEdit::Open(CatalogKind::Material))?;
    catalog(s, e, CatalogEdit::New)?;
    let material = s.catalog.selected.ok_or("Нет карточки материала")?;
    field(s, e, CatalogField::Name, "Камень · проектный образец")?;
    field(
        s,
        e,
        CatalogField::Specification,
        "Иллюстративный материал, без паспорта поставщика",
    )?;
    catalog(s, e, CatalogEdit::Tab(CatalogKind::Paving))?;
    catalog(s, e, CatalogEdit::New)?;
    for (f, v) in [
        (CatalogField::Name, "Конструкция · пример"),
        (CatalogField::FormatX, "300"),
        (CatalogField::FormatY, "150"),
        (CatalogField::Joint, "5"),
        (CatalogField::Thickness, "65"),
        (CatalogField::LayerThickness(0), "40"),
        (CatalogField::LayerThickness(1), "160"),
    ] {
        field(s, e, f, v)?;
    }
    catalog(
        s,
        e,
        CatalogEdit::PickMaterial(catalog_editor::MaterialTarget::Top),
    )?;
    catalog(s, e, CatalogEdit::PickExisting(material))?;
    catalog(s, e, CatalogEdit::CyclePattern)?;
    catalog(s, e, CatalogEdit::Apply)?;
    let paving = s.choice_record(Space::Detail).ok_or("Нет покрытия")?;
    let q = e.doc.model.paving_quantities(paving).ok_or("Нет объёмов")?;
    if (q.area_m2 - 100.).abs() > 1e-8
        || (q.total_volume_m3 - 26.5).abs() > 1e-8
        || q.joint_mm != Some(5.)
    {
        return Err("Неверные объёмы".into());
    }
    s.apply(e, Action::Save, size)?;
    let saved = e.doc.model.to_json().map_err(|x| x.to_string())?;
    e.key(KeyCode::KeyO, true, None)?;
    if e.doc.model.to_json().map_err(|x| x.to_string())? != saved {
        return Err("Каталог изменился при открытии".into());
    }
    s.saved_revision = e.doc.model.revision();
    s.apply(e, Action::ScheduleExport, size)?;
    s.editing.as_mut().ok_or("Нет поля ведомости")?.buffer = e
        .path
        .with_extension("schedule.csv")
        .to_string_lossy()
        .into_owned();
    s.apply(e, Action::ApplyText, size)?;
    Ok(())
}
pub(super) fn catalog_capture_phase(
    e: &mut Editor,
    s: &mut State,
    phase: usize,
    size: Vec2,
) -> Result<(), String> {
    let (plant, plant_card, paving, paving_card) = {
        let find = |predicate: fn(&Artifact) -> bool| {
            e.doc
                .model
                .records()
                .iter()
                .find_map(|(id, a)| predicate(a).then_some(*id))
                .ok_or("Нет записи каталога")
        };
        (
            find(|a| matches!(a, Artifact::Plant { .. }))?,
            find(|a| matches!(a, Artifact::PlantCatalog { .. }))?,
            find(|a| matches!(a, Artifact::Paving { .. }))?,
            find(|a| matches!(a, Artifact::PavingCatalog { .. }))?,
        )
    };
    let action =
        |s: &mut State, e: &mut Editor, a: CatalogEdit| s.apply(e, Action::Catalog(a), size);
    match phase {
        0 => {
            s.choose(Space::Detail, Some(Selection::Record(plant)));
            action(s, e, CatalogEdit::Open(CatalogKind::Plant))?;
            action(s, e, CatalogEdit::Select(plant_card))?;
            action(s, e, CatalogEdit::Page(2))?;
        }
        1 => {
            s.choose(Space::Detail, Some(Selection::Record(plant)));
            action(s, e, CatalogEdit::ShowSnapshot(plant))?;
        }
        2 => {
            s.choose(Space::Detail, Some(Selection::Record(paving)));
            action(s, e, CatalogEdit::Open(CatalogKind::Paving))?;
            action(s, e, CatalogEdit::Select(paving_card))?;
            action(s, e, CatalogEdit::Page(2))?;
        }
        3 => {
            s.choose(Space::Detail, Some(Selection::Record(paving)));
            action(s, e, CatalogEdit::Close)?;
            s.apply(e, Action::PavingPage(PavingPage::Quantities), size)?;
        }
        _ => return Err("Неизвестный кадр каталога".into()),
    };
    Ok(())
}

pub(super) fn seed(e: &mut Editor, s: &mut State, size: Vec2) -> Result<(), String> {
    s.fit(&e.doc.model, Space::Vision, size);
    for text in [
        "Теневой сад\nСохранить кроны и создать прохладное место для отдыха.",
        "Дождевой сад\nСобирать воду в мягкой посадочной зоне.",
        "Тихая терраса\nТёплое каменное покрытие и ясный маршрут.",
    ] {
        s.apply(e, Action::NewNote, size)?;
        s.editing.as_mut().unwrap().buffer = text.into();
        s.apply(e, Action::ApplyText, size)?;
    }
    let (a, b, c) = (1, 2, 3);
    s.fit(&e.doc.model, Space::Vision, size);
    let port = s.card_position(&e.doc.model, a) + Vec2::new(s.card_size().x, s.card_size().y * 0.5);
    let target = s.card_position(&e.doc.model, b) + s.card_size() / 2.;
    s.press(e, port)?;
    s.motion(e, target);
    s.release(e, target)?;
    s.link(e, a, c, false)?;
    let start = s.card_position(&e.doc.model, b) + s.card_size() / 2.;
    s.press(e, start)?;
    let moved = start + Vec2::new(0., 145.);
    s.motion(e, moved);
    s.release(e, moved)?;
    s.choose(Space::Vision, Some(Selection::Record(a)));
    s.apply(e, Action::EditText, size)?;
    s.editing.as_mut().unwrap().buffer =
        "Теневой сад\nСохранить кроны и создать два яруса посадок.".into();
    s.apply(e, Action::ApplyText, size)?;
    s.apply(e, Action::NewSheet, size)?;
    s.editing.as_mut().unwrap().buffer = "Лист концепции двора".into();
    s.apply(e, Action::ApplyText, size)?;
    s.choose(Space::Vision, Some(Selection::Record(a)));
    s.apply(e, Action::Tab(Space::Concept), size)?;
    s.fit(&e.doc.model, Space::Concept, size);
    let p = Point2::new(-5., 4.);
    let q = s.local_position(&e.doc.model, Space::Concept, p);
    s.apply(e, Action::Tool(Tool::Tree), size)?;
    s.press(e, q)?;
    let source = s
        .choice_record(Space::Concept)
        .ok_or("Не удалось разместить условное дерево")?;
    let q = s.local_position(&e.doc.model, Space::Concept, Point2::new(7., 4.));
    s.apply(e, Action::Tool(Tool::Shrub), size)?;
    s.press(e, q)?;
    s.apply(e, Action::Tool(Tool::Area), size)?;
    for (x, y) in [(-11., -8.), (11., -8.), (11., -1.), (-11., -1.)] {
        let p = s.local_position(&e.doc.model, Space::Concept, Point2::new(x, y));
        s.press(e, p)?;
    }
    s.apply(e, Action::Finish, size)?;
    let surface = s
        .choice_record(Space::Concept)
        .ok_or("Не найден эскиз покрытия")?;
    s.apply(e, Action::SurfacePattern(Pattern::Meadow), size)?;
    s.choose(Space::Concept, Some(Selection::Record(source)));
    s.apply(e, Action::DetailBirch, size)?;
    let first = s
        .choice_record(Space::Detail)
        .ok_or("Не найден первый детальный объект")?;
    s.apply(e, Action::DetailBirch, size)?;
    let second = s
        .choice_record(Space::Detail)
        .ok_or("Не найден второй детальный объект")?;
    if first == second {
        return Err("Повторный идентификатор детального объекта".into());
    }
    let at = s.local_position(&e.doc.model, Space::Detail, p);
    s.press(e, at)?;
    let offset = Vec2::new(
        s.view(Space::Detail).zoom * 4.,
        -s.view(Space::Detail).zoom * 2.,
    );
    s.motion(e, at + offset);
    s.release(e, at + offset)?;
    s.apply(e, Action::AdjustPlant(PlantField::MatureHeight, 1.), size)?;
    s.choose(Space::Detail, Some(Selection::Record(surface)));
    s.apply(e, Action::DetailPaving, size)?;
    s.choose(Space::Detail, Some(Selection::Record(second)));
    s.choose(Space::Concept, Some(Selection::Record(source)));
    s.apply(e, Action::Save, size)?;
    let saved = e.doc.model.to_json().map_err(|x| x.to_string())?;
    e.key(KeyCode::KeyO, true, None)?;
    if e.doc.model.to_json().map_err(|x| x.to_string())? != saved {
        return Err("Данные проекта изменились после повторного открытия".into());
    }
    s.saved_revision = e.doc.model.revision();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spaces::document::Document;
    fn editor() -> Editor {
        Editor {
            doc: Document::new().unwrap(),
            path: "unused.json".into(),
            status: String::new(),
            offset: 0,
            load_epoch: 0,
            native: false,
        }
    }
    #[test]
    fn native_p5_maf_group_selects_real_pins_and_preserves_alignment_order() {
        use detail_author::{Discipline, Edit, Pick};
        let mut e = editor();
        e.doc = Document::new_v5().unwrap();
        e.doc.active = Space::Detail;
        e.native = true;
        let package = asset_format::validate_package(include_bytes!(
            "../../../../tests/p4/fixtures/bench-v1.lta"
        ))
        .unwrap();
        let a = e
            .doc
            .model
            .place_package_asset(&package, Point2::new(2., 2.), 0., None, None)
            .unwrap()
            .id;
        let b = e
            .doc
            .model
            .place_package_asset(&package, Point2::new(8., 2.), 0., None, None)
            .unwrap()
            .id;
        let Some(Artifact::DetailedAsset { asset }) = e.doc.model.record(a) else {
            panic!("Expected real placed asset")
        };
        let unpinned_concept = asset.source_concept;
        let before = e.doc.model.to_json().unwrap();
        let mut v = State::default();
        detail_author::dispatch(&mut e, &mut v, Edit::Mode(Discipline::Maf)).unwrap();
        v.toggle_group_id(&mut e, b).unwrap();
        v.toggle_group_id(&mut e, a).unwrap();
        assert!(v.toggle_group_id(&mut e, unpinned_concept).is_err());
        assert_eq!(v.group_ids(Space::Detail), vec![b, a]);
        assert!(v.maf_group_ready(&e.doc.model));
        detail_author::dispatch(&mut e, &mut v, Edit::BeginAlign).unwrap();
        assert_eq!(
            v.detail_author.array.as_ref().unwrap().align_owners,
            vec![b, a]
        );
        assert_eq!(v.detail_author.pick, Some(Pick::ArrayPath));
        assert_eq!(before, e.doc.model.to_json().unwrap());
        detail_author::dispatch(&mut e, &mut v, Edit::Cancel).unwrap();
        detail_author::dispatch(&mut e, &mut v, Edit::Mode(Discipline::Overview)).unwrap();
        assert!(v.group_ids(Space::Detail).is_empty());
        assert!(v.toggle_group_id(&mut e, a).is_err());
    }
    #[test]
    fn p3_native_source_draft_guard_and_cancel_preserve_exact_document() {
        use composition_author::{Edit as C, Pick};
        use project::geometry_v2::{GeometryCommand, MaterialRef, RegionDraft};
        let mut e = editor();
        e.doc = Document::new_v3().unwrap();
        e.doc.active = Space::Concept;
        e.native = true;
        let region = geometry::v2::Region2 {
            outer: vec![
                Point2::new(0., 0.),
                Point2::new(50., 0.),
                Point2::new(50., 40.),
                Point2::new(0., 40.),
            ],
            holes: vec![],
        };
        let revision = e.doc.model.revision();
        let id = e
            .doc
            .model
            .commit_geometry(
                revision,
                GeometryCommand::CreateRegion(RegionDraft {
                    label: "Двор".into(),
                    note: None,
                    tint: [90, 140, 100],
                    region,
                    material: MaterialRef::Conceptual {
                        name: "Газон".into(),
                    },
                }),
            )
            .unwrap()
            .id;
        let untouched = e.doc.model.to_json().unwrap();
        let history = e.doc.model.history_token();
        let size = Vec2::new(1024., 640.);
        let mut s = State {
            scene_primary: true,
            shared_scene: true,
            detail_3d: true,
            ..Default::default()
        };
        s.choose(Space::Concept, Some(Selection::Record(id)));
        s.apply(&mut e, Action::Composition(C::Open), size).unwrap();
        assert!(s.composition_operation_active());
        assert!(s.scene_visible(Space::Concept));
        assert_eq!(s.composition.boundary, Some(id));
        assert!(!s.composition.ready());
        assert!(s.apply(&mut e, Action::Undo, size).is_err());
        assert!(
            s.apply(
                &mut e,
                Action::Project(super::super::project_session::Action::SaveAs),
                size
            )
            .is_err()
        );
        assert!(s.apply(&mut e, Action::Tab(Space::Detail), size).is_err());
        s.apply(&mut e, Action::DetailView(false), size).unwrap();
        assert!(s.scene_visible(Space::Concept));
        s.apply(&mut e, Action::Composition(C::Pick(Pick::Entrance)), size)
            .unwrap();
        assert!(
            composition_author::pick_scene(&mut s, &mut e, vec![], Some(Point2::new(0.1, 0.1)))
                .is_err()
        );
        composition_author::pick_scene(&mut s, &mut e, vec![], Some(Point2::new(5., 5.))).unwrap();
        assert!(!s.composition.ready());
        s.apply(&mut e, Action::Composition(C::Pick(Pick::Entrance)), size)
            .unwrap();
        composition_author::pick_scene(&mut s, &mut e, vec![], Some(Point2::new(45., 35.)))
            .unwrap();
        assert!(s.composition.ready());
        assert!(s.composition.requested);
        assert!(
            s.apply(&mut e, Action::Composition(C::Apply), size)
                .is_err()
        );
        assert!(
            s.preview_candidate(e.load_epoch, e.doc.model.revision())
                .is_none()
        );
        s.apply(&mut e, Action::Composition(C::Close), size)
            .unwrap();
        assert!(!s.composition_operation_active());
        assert_eq!(e.doc.model.to_json().unwrap(), untouched);
        assert_eq!(e.doc.model.history_token(), history);
    }
    #[test]
    fn p1_stage_projection_and_dna_dock_preserve_author_state() {
        let size = Vec2::new(1024., 640.);
        let (mut e, mut s) = (editor(), State::default());
        s.scene_primary = true;
        s.shared_scene = true;
        s.detail_3d = true;
        assert!(s.scene_visible(Space::Vision));
        let old = scene_rect(&s, size);
        s.apply(&mut e, Action::VisionSources(false), size).unwrap();
        assert!(s.dna_dock && dna_dock_rect(&s, size).is_some());
        assert!(scene_rect(&s, size).width() < old.width());
        assert!(s.scene_visible(Space::Vision));
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        assert!(dna_dock_rect(&s, size).is_none());
        s.apply(&mut e, Action::Tool(Tool::Path), size).unwrap();
        s.draft = vec![Point2::new(1., 2.), Point2::new(9., 2.)];
        let points = s.draft.clone();
        let token = e.doc.model.history_token();
        let pose = super::super::detail_scene::TopView {
            center: Point2::new(3., 4.),
            height_m: 20.,
        };
        s.top_view = Some(pose);
        s.apply(&mut e, Action::DetailView(false), size).unwrap();
        assert!(s.scene_visible(Space::Concept));
        assert_eq!(s.draft, points);
        let mut pointer = PointerState::default();
        sync_layout(&mut s, &mut pointer, size);
        sync_layout(&mut s, &mut pointer, Vec2::new(1440., 900.));
        assert_eq!(s.draft, points);
        s.apply(&mut e, Action::Tab(Space::Detail), size).unwrap();
        assert_eq!(e.doc.active, Space::Concept);
        assert_eq!(s.draft, points);
        assert_eq!(e.doc.model.history_token(), token);
        s.apply(&mut e, Action::DetailView(true), size).unwrap();
        assert_eq!(s.top_view, Some(pose));
        assert_eq!(s.draft, points);
        s.apply(&mut e, Action::Finish, size).unwrap();
        let id = s.choice_record(Space::Concept).unwrap();
        assert_eq!(e.doc.model.path_design(id).unwrap().axis, points);
        s.apply(&mut e, Action::Tab(Space::Detail), size).unwrap();
        assert!(s.scene_visible(Space::Detail));
        assert_eq!(s.scene_choice_record(Space::Detail), Some(id));
        s.apply(&mut e, Action::Tab(Space::Vision), size).unwrap();
        assert_eq!(s.scene_choice_record(Space::Vision), Some(id));
        assert!(s.scene_visible(Space::Vision));
        assert_eq!(s.top_view, Some(pose));
    }
    #[test]
    fn p1_graph_transition_cannot_orphan_draft_and_dna_escape_clears_scene_selection() {
        let size = Vec2::new(1024., 640.);
        let (mut e, mut s) = (editor(), State::default());
        s.scene_primary = true;
        s.shared_scene = true;
        s.detail_3d = true;
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        s.apply(&mut e, Action::Tool(Tool::Path), size).unwrap();
        s.draft = vec![Point2::new(1., 1.), Point2::new(5., 2.)];
        let before = s.draft.clone();
        assert!(
            s.apply(&mut e, Action::DesignGraph(DesignEdit::Toggle), size)
                .is_err()
        );
        assert_eq!(s.tool, Tool::Path);
        assert_eq!(s.draft, before);
        assert!(s.scene_visible(Space::Concept));
        assert!(s.apply(&mut e, Action::GroupMode, size).is_err());
        assert_eq!(s.tool, Tool::Path);
        assert_eq!(s.draft, before);
        let token = e.doc.model.history_token();
        assert!(s.apply(&mut e, Action::Undo, size).is_err());
        assert!(s.apply(&mut e, Action::Redo, size).is_err());
        assert_eq!(s.draft, before);
        assert_eq!(e.doc.model.history_token(), token);
        assert!(s.apply(&mut e, Action::Tool(Tool::Sketch), size).is_err());
        s.apply(&mut e, Action::Finish, size).unwrap();
        assert!(s.draft.is_empty());
        s.apply(&mut e, Action::Tab(Space::Vision), size).unwrap();
        assert!(s.scene_selection.is_some());
        s.key(&mut e, KeyCode::Escape, false, false, None, size);
        assert!(s.scene_selection.is_none());
    }
    #[test]
    fn command_palette_real_actions_modal_disabled_and_alias_search() {
        let size = Vec2::new(900., 660.);
        let (mut e, mut s) = (editor(), State::default());
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        let before = e.doc.model.to_json().unwrap();
        s.key(&mut e, KeyCode::KeyK, true, false, None, size);
        assert!(s.palette.open);
        s.apply(&mut e, Action::Tab(Space::Detail), size).unwrap();
        assert_eq!(
            e.doc.active,
            Space::Concept,
            "background action leaked into modal"
        );
        s.key(&mut e, KeyCode::KeyD, false, false, Some("дорожка"), size);
        let results = command_palette::entries(&s, &e);
        assert_eq!(results[s.palette.selected].action, Action::Tool(Tool::Path));
        s.key(&mut e, KeyCode::Enter, false, false, None, size);
        assert!(!s.palette.open);
        assert_eq!(s.tool, Tool::Path);
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        s.draft = vec![Point2::new(1., 1.)];
        s.key(&mut e, KeyCode::KeyK, true, false, None, size);
        s.key(
            &mut e,
            KeyCode::KeyP,
            false,
            false,
            Some("детализировать покрытие"),
            size,
        );
        let results = command_palette::entries(&s, &e);
        let i = results
            .iter()
            .position(|r| r.action == Action::DetailPaving)
            .unwrap();
        assert!(!results[i].enabled);
        s.apply(&mut e, Action::PaletteChoose(i), size).unwrap();
        assert!(s.palette.open);
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        s.key(&mut e, KeyCode::Escape, false, false, None, size);
        assert_eq!(s.draft.len(), 1, "canceling search must not consume draft");
        s.key(&mut e, KeyCode::Escape, false, false, None, size);
        assert!(s.draft.is_empty());
        s.key(&mut e, KeyCode::KeyK, true, false, None, size);
        s.key(
            &mut e,
            KeyCode::KeyG,
            false,
            false,
            Some("процедурный граф"),
            size,
        );
        s.key(&mut e, KeyCode::Enter, false, false, None, size);
        assert!(s.design.open);
        s.key(&mut e, KeyCode::KeyK, true, false, None, size);
        s.key(
            &mut e,
            KeyCode::KeyU,
            false,
            false,
            Some("узор дорожек"),
            size,
        );
        s.key(&mut e, KeyCode::Enter, false, false, None, size);
        assert_eq!(e.doc.model.design_graph().nodes.len(), 1);
        s.key(&mut e, KeyCode::KeyK, true, false, None, size);
        s.key(&mut e, KeyCode::KeyC, false, false, Some("chladni"), size);
        s.key(&mut e, KeyCode::Enter, false, false, None, size);
        let node = &e.doc.model.design_graph().nodes[0];
        assert!(matches!(
            node.kind,
            project::design_graph::GraphNodeKind::PathPattern {
                pattern: project::design_patterns::PathPattern::Chladni,
                ..
            }
        ));
        assert!(palette_action(Action::PaletteChoose(0)));
        assert!(!palette_action(Action::Tab(Space::Detail)));
        assert!(
            !palette_action(Action::PaletteOpen),
            "toolbar must not respond behind modal"
        );
    }
    #[test]
    fn inspector_resize_preserves_canvas_center_and_camera() {
        let mut s = State::default();
        let mut p = PointerState::default();
        let e = editor();
        let size = Vec2::new(1024., 640.);
        let (old, _) = sync_layout(&mut s, &mut p, size);
        s.fit(&e.doc.model, Space::Concept, old.canvas.size());
        let center = s.world(&e.doc.model, Space::Concept, old.canvas.size() * 0.5);
        let orbit = s.detail_orbit;
        let distance = s.detail_distance;
        s.inspector_collapsed = true;
        let (new, changed) = sync_layout(&mut s, &mut p, size);
        assert!(changed && new.canvas.size().x > old.canvas.size().x);
        assert!(
            s.world(&e.doc.model, Space::Concept, new.canvas.size() * 0.5)
                .distance(center)
                < 1e-5
        );
        let (larger, changed) = sync_layout(&mut s, &mut p, Vec2::new(1440., 900.));
        assert!(changed);
        assert!(
            s.world(&e.doc.model, Space::Concept, larger.canvas.size() * 0.5)
                .distance(center)
                < 1e-5
        );
        assert_eq!(s.detail_orbit, orbit);
        assert_eq!(s.detail_distance, distance);
        sync_inspector(&mut s, &e, &mut p);
        s.inspector_scroll = 300.;
        s.inspector_scroll_max = 500.;
        sync_inspector(&mut s, &e, &mut p);
        assert_eq!(s.inspector_scroll, 300.);
        s.tool = Tool::Path;
        sync_inspector(&mut s, &e, &mut p);
        assert_eq!(s.inspector_scroll, 0.);
    }
    #[test]
    fn scene_draft_tools_do_not_switch_to_plan_and_keep_native_points() {
        let size = Vec2::new(900., 660.);
        let (mut e, mut s) = (editor(), State::default());
        s.shared_scene = true;
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        s.apply(&mut e, Action::DetailView(true), size).unwrap();
        s.apply(&mut e, Action::Tool(Tool::Path), size).unwrap();
        assert!(s.scene_visible(Space::Concept));
        s.draft = vec![Point2::new(1., 2.), Point2::new(9., 2.)];
        s.apply(&mut e, Action::DetailView(false), size).unwrap();
        assert_eq!(s.draft.len(), 2);
        s.apply(&mut e, Action::DetailView(true), size).unwrap();
        assert_eq!(s.draft.len(), 2);
        let token = e.doc.model.history_token();
        s.apply(&mut e, Action::Finish, size).unwrap();
        assert!(s.scene_visible(Space::Concept));
        assert_ne!(e.doc.model.history_token(), token);
        let id = s.choice_record(Space::Concept).unwrap();
        assert_eq!(
            e.doc.model.path_design(id).unwrap().axis,
            vec![Point2::new(1., 2.), Point2::new(9., 2.)]
        );
        assert!(s.plan_contour(&e.doc.model, Space::Concept).is_some());
    }
    #[test]
    fn native_contour_midpoint_insert_delete_and_precise_edit() {
        let size = Vec2::new(900., 660.);
        let (mut e, mut s) = (editor(), State::default());
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        let id = e
            .doc
            .model
            .add_concept_path(project::ConceptPathDraft {
                points: vec![Point2::new(0., 0.), Point2::new(10., 0.)],
                width_m: 2.,
                label: "Дорожка".into(),
            })
            .unwrap()
            .id;
        s.choose(Space::Concept, Some(Selection::Record(id)));
        let click = s.local_position(&e.doc.model, Space::Concept, Point2::new(5., 0.));
        let history = e.doc.model.history_token();
        s.press(&mut e, click).unwrap();
        assert_eq!(e.doc.model.history_token(), history);
        s.release(&mut e, click).unwrap();
        assert_eq!(
            e.doc.model.path_design(id).unwrap().axis,
            vec![
                Point2::new(0., 0.),
                Point2::new(5., 0.),
                Point2::new(10., 0.)
            ]
        );
        s.apply(&mut e, Action::ContourCoordinates, size).unwrap();
        s.editing.as_mut().unwrap().buffer = "@0;2".into();
        s.apply(&mut e, Action::ApplyText, size).unwrap();
        assert_eq!(
            e.doc.model.path_design(id).unwrap().axis[1],
            Point2::new(5., 2.)
        );
        s.apply(&mut e, Action::ContourDelete, size).unwrap();
        assert_eq!(e.doc.model.path_design(id).unwrap().axis.len(), 2);
        s.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(
            e.doc.model.path_design(id).unwrap().axis[1],
            Point2::new(5., 2.)
        );
        s.apply(&mut e, Action::Redo, size).unwrap();
        assert_eq!(e.doc.model.path_design(id).unwrap().axis.len(), 2);
    }
    #[test]
    fn native_closed_path_seam_vertex_move_preserves_closure() {
        let size = Vec2::new(900., 660.);
        let (mut e, mut s) = (editor(), State::default());
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        let id = e
            .doc
            .model
            .add_concept_path(project::ConceptPathDraft {
                points: vec![
                    Point2::new(0., 0.),
                    Point2::new(10., 0.),
                    Point2::new(10., 10.),
                    Point2::new(0., 10.),
                    Point2::new(0., 0.),
                ],
                width_m: 2.,
                label: "Кольцо".into(),
            })
            .unwrap()
            .id;
        s.choose(Space::Concept, Some(Selection::Record(id)));
        let first = s.local_position(&e.doc.model, Space::Concept, Point2::new(0., 0.));
        s.press(&mut e, first).unwrap();
        let end = first + Vec2::new(s.view(Space::Concept).zoom, 0.);
        s.motion(&e, end);
        s.release(&mut e, end).unwrap();
        let path = e.doc.model.path_design(id).unwrap();
        assert_eq!(path.axis.first(), path.axis.last());
        assert!(path.axis[0].distance(Point2::new(1., 0.)) < 1e-5);
        assert_eq!(path.axis[1], Point2::new(10., 0.));
        s.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(
            e.doc.model.path_design(id).unwrap().axis[0],
            Point2::new(0., 0.)
        );
    }
    #[test]
    fn native_path_manual_width_label_axis_and_vertex_undo() {
        let size = Vec2::new(900., 660.);
        let (mut e, mut s) = (editor(), State::default());
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        s.apply(&mut e, Action::Tool(Tool::Path), size).unwrap();
        s.draft = vec![Point2::new(0., 0.), Point2::new(10., 0.)];
        s.finish_draft(&mut e).unwrap();
        let id = s.choice_record(Space::Concept).unwrap();
        assert!(e.doc.model.site().is_none());
        assert_eq!(e.doc.model.path_design(id).unwrap().width, 3.);
        s.apply(&mut e, Action::Tool(Tool::Pick), size).unwrap();
        s.apply(&mut e, Action::EditPathWidth, size).unwrap();
        s.editing.as_mut().unwrap().buffer = "175 см".into();
        s.apply(&mut e, Action::ApplyText, size).unwrap();
        assert_eq!(e.doc.model.path_design(id).unwrap().width, 1.75);
        s.apply(&mut e, Action::EditPathLabel(id), size).unwrap();
        s.editing.as_mut().unwrap().buffer = "Тропа в парке".into();
        s.apply(&mut e, Action::ApplyText, size).unwrap();
        assert_eq!(
            e.doc.model.concept_path(id).unwrap().1.label,
            "Тропа в парке"
        );
        let zoom = s.view(Space::Concept).zoom;
        let at = s.local_position(&e.doc.model, Space::Concept, Point2::new(5., 0.));
        s.press(&mut e, at).unwrap();
        assert_eq!(s.drag.unwrap().vertex, None);
        let next = at + Vec2::new(zoom, -zoom);
        s.motion(&e, next);
        s.release(&mut e, next).unwrap();
        let moved = e.doc.model.path_design(id).unwrap().axis;
        assert!(moved[0].distance(Point2::new(1., 1.)) < 1e-5);
        let vertex = s.local_position(&e.doc.model, Space::Concept, moved[0]);
        s.press(&mut e, vertex).unwrap();
        assert_eq!(s.drag.unwrap().vertex, Some(0));
        let next = vertex + Vec2::new(0., -2. * zoom);
        s.motion(&e, next);
        s.release(&mut e, next).unwrap();
        let edited = e.doc.model.path_design(id).unwrap().axis;
        assert!(edited[0].distance(Point2::new(1., 3.)) < 1e-5);
        assert_eq!(edited[1], moved[1]);
        s.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(e.doc.model.path_design(id).unwrap().axis, moved);
        s.apply(&mut e, Action::Redo, size).unwrap();
        assert_eq!(e.doc.model.path_design(id).unwrap().axis, edited);
        s.apply(&mut e, Action::DeleteConceptPath(id), size)
            .unwrap();
        assert!(e.doc.model.concept_path(id).is_none());
        s.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(e.doc.model.path_design(id).unwrap().axis, edited);
    }
    #[test]
    fn native_flow_gallery_preset_and_variant_are_real_graph_actions() {
        let (mut e, mut s) = (editor(), State::default());
        let size = Vec2::new(900., 660.);
        let a = |s: &mut State, e: &mut Editor, edit| s.apply(e, Action::DesignGraph(edit), size);
        a(&mut s, &mut e, DesignEdit::Toggle).unwrap();
        a(
            &mut s,
            &mut e,
            DesignEdit::Add(graph_editor::NodeType::FlowField),
        )
        .unwrap();
        let id = s.design.selected.unwrap();
        let records = e.doc.model.records().to_vec();
        a(&mut s, &mut e, DesignEdit::PatternGallery(true)).unwrap();
        assert!(s.design.pattern_gallery);
        a(
            &mut s,
            &mut e,
            DesignEdit::FlowPreset(project::organic_patterns::FlowPreset::BranchingVeins),
        )
        .unwrap();
        assert!(!s.design.pattern_gallery);
        let old = e.doc.model.design_graph().node(id).unwrap().kind.clone();
        a(&mut s, &mut e, DesignEdit::FlowVariant).unwrap();
        assert_ne!(e.doc.model.design_graph().node(id).unwrap().kind, old);
        assert_eq!(e.doc.model.records(), records);
        s.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(e.doc.model.design_graph().node(id).unwrap().kind, old);
    }
    #[test]
    fn design_graph_native_actions_reject_types_drag_disconnect_and_undo() {
        use graph_editor::NodeType;
        let size = Vec2::new(900., 660.);
        let (mut e, mut s) = (editor(), State::default());
        let action =
            |s: &mut State, e: &mut Editor, a: DesignEdit| s.apply(e, Action::DesignGraph(a), size);
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        action(&mut s, &mut e, DesignEdit::Toggle).unwrap();
        action(&mut s, &mut e, DesignEdit::Add(NodeType::Contour)).unwrap();
        let contour = s.design.selected.unwrap();
        action(&mut s, &mut e, DesignEdit::Add(NodeType::Field)).unwrap();
        let field = s.design.selected.unwrap();
        action(&mut s, &mut e, DesignEdit::Output(contour)).unwrap();
        action(&mut s, &mut e, DesignEdit::Input(field, 0)).unwrap();
        action(&mut s, &mut e, DesignEdit::Add(NodeType::Mix)).unwrap();
        let mix = s.design.selected.unwrap();
        let revision = e.doc.model.revision();
        let before = e.doc.model.design_graph().clone();
        action(&mut s, &mut e, DesignEdit::Output(mix)).unwrap();
        assert!(action(&mut s, &mut e, DesignEdit::Input(mix, 0)).is_err());
        assert_eq!(e.doc.model.design_graph(), &before);
        assert_eq!(e.doc.model.revision(), revision);
        s.design.pending = None;
        action(&mut s, &mut e, DesignEdit::Output(contour)).unwrap();
        assert!(action(&mut s, &mut e, DesignEdit::Input(mix, 1)).is_err());
        assert_eq!(e.doc.model.design_graph(), &before);
        s.design.pending = None;
        let node = e.doc.model.design_graph().node(mix).unwrap().clone();
        let at = graph_editor::node_rect(&s.design, &node).center();
        s.design.press(e.doc.model.design_graph(), at);
        s.release_design_drag(&mut e, at + Vec2::new(40., 20.))
            .unwrap();
        assert_ne!(
            e.doc.model.design_graph().node(mix).unwrap().position,
            node.position
        );
        s.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(
            e.doc.model.design_graph().node(mix).unwrap().position,
            node.position
        );
        action(&mut s, &mut e, DesignEdit::Disconnect(field, 0)).unwrap();
        assert_eq!(
            e.doc.model.design_graph().node(field).unwrap().inputs[0],
            None
        );
        s.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(
            e.doc.model.design_graph().node(field).unwrap().inputs[0],
            Some(contour)
        );
        assert!(e.doc.model.records().is_empty());
        assert!(e.doc.model.design_graph().generated.is_empty());
    }
    #[test]
    fn catalog_native_actions_apply_frozen_revision_and_undo_atomically() {
        let size = Vec2::new(1440., 900.);
        let (mut e, mut s) = (editor(), State::default());
        s.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        s.apply(&mut e, Action::Tool(Tool::Tree), size).unwrap();
        s.press(&mut e, size * 0.4).unwrap();
        let source = s.choice_record(Space::Concept).unwrap();
        let original = e.doc.model.record(source).cloned();
        let edit = |s: &mut State, e: &mut Editor, field: CatalogField, value: &str| {
            s.apply(e, Action::Catalog(CatalogEdit::Field(field)), size)
                .unwrap();
            s.editing.as_mut().unwrap().buffer = value.into();
            s.apply(e, Action::ApplyText, size).unwrap();
        };
        s.apply(
            &mut e,
            Action::Catalog(CatalogEdit::Open(CatalogKind::Plant)),
            size,
        )
        .unwrap();
        s.apply(&mut e, Action::Catalog(CatalogEdit::New), size)
            .unwrap();
        let card = s.catalog.selected.unwrap();
        edit(&mut s, &mut e, CatalogField::Name, "Питомник · проект");
        edit(&mut s, &mut e, CatalogField::Cultivar, "Example");
        edit(&mut s, &mut e, CatalogField::RootBall, "50,5");
        edit(&mut s, &mut e, CatalogField::Container, "60");
        let revision = match e.doc.model.record(card).unwrap() {
            Artifact::PlantCatalog { entry } => entry.revision,
            _ => panic!(),
        };
        assert!(
            !e.doc
                .model
                .records()
                .iter()
                .any(|(_, a)| matches!(a, Artifact::Plant { .. }))
        );
        s.apply(&mut e, Action::Catalog(CatalogEdit::Apply), size)
            .unwrap();
        let object = s.choice_record(Space::Detail).unwrap();
        let binding = e.doc.model.catalog_binding(object).unwrap().clone();
        assert!(
            matches!(&binding.snapshot, project::catalog::CatalogSnapshot::Plant{entry} if entry.revision==revision&&entry.profile.root_ball_diameter_cm==Some(50.5)&&entry.profile.container_litres==Some(60.))
        );
        assert_eq!(e.doc.model.record(source).cloned(), original);
        s.apply(
            &mut e,
            Action::Catalog(CatalogEdit::ShowSnapshot(object)),
            size,
        )
        .unwrap();
        s.apply(&mut e, Action::Catalog(CatalogEdit::Select(card)), size)
            .unwrap();
        edit(&mut s, &mut e, CatalogField::Cultivar, "Edited");
        assert_eq!(e.doc.model.catalog_binding(object), Some(&binding));
        s.apply(&mut e, Action::Catalog(CatalogEdit::Apply), size)
            .unwrap();
        assert_eq!(s.choice_record(Space::Detail), Some(object));
        assert!(
            matches!(e.doc.model.record(object),Some(Artifact::Plant{plant}) if plant.cultivar.as_deref()==Some("Edited"))
        );
        s.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(e.doc.model.catalog_binding(object), Some(&binding));
        s.apply(&mut e, Action::Redo, size).unwrap();
        assert!(
            matches!(e.doc.model.record(object),Some(Artifact::Plant{plant}) if plant.cultivar.as_deref()==Some("Edited"))
        );
        let json = e.doc.model.to_json().unwrap();
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
    }
    #[test]
    fn direct_graph_and_semantic_detail_workflow() {
        let size = Vec2::new(880., 660.);
        let (mut e, mut v) = (editor(), State::default());
        v.fit(&e.doc.model, Space::Vision, size);
        for text in ["Shade\nProtect existing canopy", "Rain garden"] {
            v.action(&mut e, Action::NewNote, size);
            v.editing.as_mut().unwrap().buffer = text.into();
            v.action(&mut e, Action::ApplyText, size);
        }
        let a = 1;
        let b = 2;
        v.link(&mut e, a, b, false).unwrap();
        v.choose(Space::Vision, Some(Selection::Record(a)));
        v.move_target(
            &mut e,
            Drag {
                target: Selection::Record(a),
                start: Vec2::ZERO,
                delta: Vec2::new(40., 20.),
                space: Space::Vision,
                vertex: None,
            },
        )
        .unwrap();
        assert!(e.doc.model.vision().positions.contains_key(&a));
        v.action(&mut e, Action::EditText, size);
        v.editing.as_mut().unwrap().buffer = "Shade\nKeep canopy".into();
        v.action(&mut e, Action::ApplyText, size);
        assert_eq!(e.doc.model.vision().links.len(), 1);
        v.action(&mut e, Action::Tab(Space::Concept), size);
        v.action(&mut e, Action::Tool(Tool::Tree), size);
        v.press(&mut e, size * 0.5).unwrap();
        let source = v.choice_record(Space::Concept).unwrap();
        let original = e.doc.model.record(source).cloned();
        v.action(&mut e, Action::DetailBirch, size);
        let first = v.choice_record(Space::Detail).unwrap();
        v.action(&mut e, Action::DetailBirch, size);
        let second = v.choice_record(Space::Detail).unwrap();
        assert_ne!(first, second);
        v.move_target(
            &mut e,
            Drag {
                target: Selection::Record(second),
                start: Vec2::ZERO,
                delta: Vec2::new(60., 0.),
                space: Space::Detail,
                vertex: None,
            },
        )
        .unwrap();
        assert_eq!(e.doc.model.record(source).cloned(), original);
        v.action(&mut e, Action::GoSource, size);
        assert_eq!(e.doc.active, Space::Concept);
        assert_eq!(v.choice_record(Space::Concept), Some(source));
        let json = e.doc.model.to_json().unwrap();
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
    }
    #[test]
    fn brush_group_and_detail_fields_are_one_transaction() {
        let size = Vec2::new(880., 660.);
        let (mut e, mut v) = (editor(), State::default());
        v.apply(&mut e, Action::Tab(Space::Concept), size).unwrap();
        v.apply(&mut e, Action::Tool(Tool::Brush), size).unwrap();
        let a = v.local_position(&e.doc.model, Space::Concept, Point2::new(0., 0.));
        let b = v.local_position(&e.doc.model, Space::Concept, Point2::new(16., 0.));
        v.press(&mut e, a).unwrap();
        v.motion(&e, b);
        v.release(&mut e, b).unwrap();
        assert!(e.doc.model.records().is_empty());
        assert_eq!(v.brush_preview.len(), 4);
        v.apply(&mut e, Action::BrushApply, size).unwrap();
        let ids = v.group_ids(Space::Concept);
        assert_eq!(ids.len(), 4);
        v.apply(&mut e, Action::Resize(1.), size).unwrap();
        for id in &ids {
            assert!(
                matches!(e.doc.model.record(*id),Some(Artifact::Symbol{symbol}) if (symbol.diameter_m-6.).abs()<1e-8)
            );
        }
        v.apply(&mut e, Action::Undo, size).unwrap();
        let before: Vec<_> = ids
            .iter()
            .map(|id| e.doc.model.record(*id).unwrap().clone())
            .collect();
        v.apply(
            &mut e,
            Action::DetailTypology(project::planting::PlantType::Birch),
            size,
        )
        .unwrap();
        let detail = v.group_ids(Space::Detail);
        assert_eq!(detail.len(), 4);
        v.apply(
            &mut e,
            Action::AdjustPlant(PlantField::MatureHeight, 1.),
            size,
        )
        .unwrap();
        for (id, original) in ids.iter().zip(&before) {
            assert_eq!(e.doc.model.record(*id), Some(original));
        }
        assert_eq!(
            Project::from_json(&e.doc.model.to_json().unwrap())
                .unwrap()
                .records()
                .len(),
            8
        );
        v.apply(&mut e, Action::Undo, size).unwrap();
        v.apply(&mut e, Action::Undo, size).unwrap();
        assert_eq!(e.doc.model.records().len(), 4);
    }
    #[test]
    fn detailed_3d_move_and_paving_edits_are_atomic_and_preserve_sources() {
        let size = Vec2::new(880., 660.);
        let (mut e, mut v) = (editor(), State::default());
        v.action(&mut e, Action::Tab(Space::Concept), size);
        v.action(&mut e, Action::Tool(Tool::Area), size);
        for (x, y) in [(0., 0.), (30., 0.), (30., 30.), (0., 30.)] {
            let p = v.local_position(&e.doc.model, Space::Concept, Point2::new(x, y));
            v.press(&mut e, p).unwrap();
        }
        v.action(&mut e, Action::Finish, size);
        let source = v.choice_record(Space::Concept).unwrap();
        let source_boundary = match e.doc.model.record(source).unwrap() {
            Artifact::Surface { surface } => surface.boundary,
            _ => panic!(),
        };
        let original = e.doc.model.get(source_boundary).unwrap().clone();
        v.action(&mut e, Action::DetailPaving, size);
        let id = v.choice_record(Space::Detail).unwrap();
        let before = e.doc.model.record(id).unwrap().clone();
        let boundary = match &before {
            Artifact::Paving { paving } => paving.boundary,
            _ => panic!(),
        };
        assert_ne!(boundary, source_boundary);
        v.action(
            &mut e,
            Action::Paving(PavingEdit::Kind(PavingKind::Slab)),
            size,
        );
        v.action(&mut e, Action::Paving(PavingEdit::PatternNext), size);
        v.action(&mut e, Action::EditPavingNumber(PavingField::Width), size);
        v.key(&mut e, KeyCode::Digit6, false, false, Some("62.5 cm"), size);
        v.key(&mut e, KeyCode::Enter, false, false, None, size);
        v.action(&mut e, Action::Paving(PavingEdit::LayerAdd), size);
        v.action(
            &mut e,
            Action::Paving(PavingEdit::Step(PavingField::Layer(2), 15.)),
            size,
        );
        let Artifact::Paving { paving } = e.doc.model.record(id).unwrap() else {
            panic!()
        };
        assert_eq!(paving.kind, PavingKind::Slab);
        assert_eq!(paving.format_mm[0], 625.);
        assert_eq!(paving.pattern, "Stacked bond");
        assert_eq!(paving.layers[2].thickness_mm, 115.);
        let rev = e.doc.model.revision();
        assert!(
            v.edit_paving(&mut e, id, PavingEdit::Set(PavingField::Width, -1.))
                .is_err()
        );
        assert_eq!(e.doc.model.revision(), rev);
        assert_eq!(e.doc.model.get(source_boundary).unwrap(), &original);
        assert!(
            v.move_detail_world(&mut e, source, Point2::new(2., 3.))
                .is_err()
        );
        v.move_detail_world(&mut e, id, Point2::new(2., 3.))
            .unwrap();
        assert_eq!(e.doc.model.get(source_boundary).unwrap(), &original);
        assert!((e.doc.model.get(boundary).unwrap().shape.area().unwrap() - 900.).abs() < 1e-4);
        assert_ne!(e.doc.model.get(boundary).unwrap(), &original);
        v.action(&mut e, Action::Undo, size);
        assert_eq!(e.doc.model.get(boundary).unwrap(), &original);
        v.action(&mut e, Action::Redo, size);
        assert_ne!(e.doc.model.get(boundary).unwrap(), &original);
        let json = e.doc.model.to_json().unwrap();
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
        v.action(&mut e, Action::Tab(Space::Concept), size);
        v.action(&mut e, Action::Tool(Tool::Tree), size);
        v.press(&mut e, size * 0.5).unwrap();
        let source = v.choice_record(Space::Concept).unwrap();
        let orig = e.doc.model.record(source).cloned();
        v.action(&mut e, Action::DetailBirch, size);
        let id = v.choice_record(Space::Detail).unwrap();
        let before = e.doc.model.record(id).cloned();
        v.move_detail_world(&mut e, id, Point2::new(0.125, -2.5))
            .unwrap();
        assert_eq!(orig, e.doc.model.record(source).cloned());
        assert_ne!(before, e.doc.model.record(id).cloned());
        v.action(&mut e, Action::Undo, size);
        assert_eq!(before, e.doc.model.record(id).cloned());
    }
    #[test]
    fn edit_text_select_all_replaces_instead_of_appending() {
        let size = Vec2::new(880., 660.);
        let (mut e, mut v) = (editor(), State::default());
        v.action(&mut e, Action::NewNote, size);
        v.editing.as_mut().unwrap().buffer = "Water".into();
        v.action(&mut e, Action::ApplyText, size);
        v.action(&mut e, Action::EditText, size);
        v.key(&mut e, KeyCode::KeyA, true, false, None, size);
        v.key(
            &mut e,
            KeyCode::KeyW,
            false,
            false,
            Some("Water meadow"),
            size,
        );
        v.key(&mut e, KeyCode::Enter, false, false, None, size);
        assert_eq!(
            e.doc.model.record(1),
            Some(&Artifact::Note {
                text: "Water meadow".into()
            })
        );
    }
}
