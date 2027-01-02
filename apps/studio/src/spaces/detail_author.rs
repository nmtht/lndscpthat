//! One native Detail interaction context. Drafts and worker previews never write
//! project geometry or package pins until an exact, visible candidate is applied.
use super::{State as Workspace, TextKind, Tool, living_author as living};
use crate::spaces::{Editor, Space, detail_scene::TerrainView};
use asset_format::{AssetKind, ValidatedPackage};
use geometry::Point2;
use hardscape::{CancelToken, EdgeSpec, GradeOperation, LayPattern, LayoutKind, WorkLimits};
use project::{
    EntityId, Project,
    asset_catalog::{PackageLibrary, PackageResolution},
    detail::{
        AssetArrayRequest, ConstructionDraft, ConstructionLayer, ConstructionMaterial,
        ElevationReference, LayerId, LayerRole, MaterialMapping, PreparedAssetAlignment,
        PreparedAssetArray, PreparedConstruction, PreparedGrade, ScaleProvenance, VerticalDatum,
    },
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::spaces) enum Discipline {
    #[default]
    Overview,
    Terrain,
    Paving,
    Maf,
    Planting,
    Lighting,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum MaterialTarget {
    Layer(usize),
    Edge,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Pick {
    PavingOrigin,
    GradePoint,
    GradeLineStart,
    GradeLineEnd,
    GradeDomain,
    GradePlatform,
    ArrayPath,
    ProfileStart,
    ProfileEnd,
    Living(living::Pick),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Field {
    Width,
    Length,
    Joint,
    Rotation,
    Bond,
    OriginX,
    OriginY,
    EdgeWidth,
    Spare,
    LayerThickness(usize),
    LayerName(usize),
    LayerSpec(usize),
    RepeatX(MaterialTarget),
    RepeatY(MaterialTarget),
    MaterialRotation(MaterialTarget),
    MaterialOriginX(MaterialTarget),
    MaterialOriginY(MaterialTarget),
    MaterialSource(MaterialTarget),
    GradeElevation,
    GradeStartElevation,
    GradeEndElevation,
    GradeSlopeX,
    GradeSlopeY,
    GradeApron,
    Datum,
    ArraySpacing,
    ArrayStart,
    ArrayEnd,
    ArrayLateral,
    ArrayYaw,
    Living(living::Field),
}
impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Width => "Ширина модуля, мм",
            Self::Length => "Длина модуля, мм",
            Self::Joint => "Шов, мм",
            Self::Rotation => "Угол раскладки, °",
            Self::Bond => "Смещение ряда, доля",
            Self::OriginX => "Начало раскладки X, м",
            Self::OriginY => "Начало раскладки Y, м",
            Self::EdgeWidth => "Ширина кромки, мм",
            Self::Spare => "Запас, % (отдельно)",
            Self::LayerThickness(_) => "Толщина слоя, мм",
            Self::LayerName(_) => "Наименование материала",
            Self::LayerSpec(_) => "Спецификация",
            Self::RepeatX(_) => "Повтор текстуры X, м",
            Self::RepeatY(_) => "Повтор текстуры Y, м",
            Self::MaterialRotation(_) => "Поворот текстуры, °",
            Self::MaterialOriginX(_) => "Начало текстуры X, м",
            Self::MaterialOriginY(_) => "Начало текстуры Y, м",
            Self::MaterialSource(_) => "Источник масштаба (пусто — допущение пользователя)",
            Self::GradeElevation => "Проектная отметка, м",
            Self::GradeStartElevation => "Отметка начала, м",
            Self::GradeEndElevation => "Отметка конца, м",
            Self::GradeSlopeX => "Продольный уклон X, %",
            Self::GradeSlopeY => "Поперечный уклон Y, %",
            Self::GradeApron => "Полоса сопряжения, м",
            Self::Datum => "Название местной системы высот (необязательно)",
            Self::ArraySpacing => "Шаг вдоль оси, м",
            Self::ArrayStart => "Отступ от начала, м",
            Self::ArrayEnd => "Отступ от конца, м",
            Self::ArrayLateral => "Боковой отступ, ±м",
            Self::ArrayYaw => "Дополнительный поворот, °",
            Self::Living(f) => f.label(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Edit {
    Mode(Discipline),
    View(TerrainView),
    BeginConstruction,
    BeginGrade,
    BeginArray,
    BeginAlign,
    Cancel,
    Prepare,
    Apply,
    Pick(Pick),
    Field(Field),
    Page(u8),
    Layout(LayoutKind),
    Pattern(LayPattern),
    Edge,
    EdgeHoles,
    AddLayer,
    RemoveLayer(usize),
    MoveLayer(usize, i8),
    Role(usize, LayerRole),
    Material(MaterialTarget),
    AssignMaterial,
    ClearMaterial(MaterialTarget),
    Elevation(ElevationReference),
    GradeMode(GradeMode),
    GradeSiteDomain,
    CaptureBaseline,
    ArrayTangent,
    Profile,
    InspectQuantities,
    InspectEarthwork,
    Living(living::Edit),
}

#[derive(Clone, Debug)]
pub(in crate::spaces) enum PreviewCandidate {
    Construction(Arc<PreparedConstruction>),
    Grade(Arc<PreparedGrade>),
    Array(Arc<PreparedAssetArray>),
    Alignment(Arc<PreparedAssetAlignment>),
    Living(Arc<living::Prepared>),
}
impl PartialEq for PreviewCandidate {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Construction(a), Self::Construction(b)) => Arc::ptr_eq(a, b),
            (Self::Grade(a), Self::Grade(b)) => Arc::ptr_eq(a, b),
            (Self::Array(a), Self::Array(b)) => Arc::ptr_eq(a, b),
            (Self::Alignment(a), Self::Alignment(b)) => Arc::ptr_eq(a, b),
            (Self::Living(a), Self::Living(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl PreviewCandidate {
    pub fn base_revision(&self) -> u64 {
        match self {
            Self::Construction(p) => p.base_revision(),
            Self::Grade(p) => p.base_revision(),
            Self::Array(p) => p.base_revision(),
            Self::Alignment(p) => p.base_revision(),
            Self::Living(p) => p.base_revision(),
        }
    }
    pub fn preview_project(&self) -> &Project {
        match self {
            Self::Construction(p) => p.preview_project(),
            Self::Grade(p) => p.preview_project(),
            Self::Array(p) => p.preview_project(),
            Self::Alignment(p) => p.preview_project(),
            Self::Living(p) => p.preview_project(),
        }
    }
    pub fn can_apply(&self) -> bool {
        match self {
            Self::Array(p) => p.can_apply(),
            Self::Alignment(p) => p.can_apply(),
            Self::Living(p) => p.can_apply(),
            _ => true,
        }
    }
}
#[derive(Clone, Debug)]
pub(in crate::spaces) struct ConstructionForm {
    pub owner: EntityId,
    pub draft: Arc<ConstructionDraft>,
    packages: Vec<Arc<ValidatedPackage>>,
}
impl PartialEq for ConstructionForm {
    fn eq(&self, other: &Self) -> bool {
        self.owner == other.owner
            && Arc::ptr_eq(&self.draft, &other.draft)
            && self.packages.len() == other.packages.len()
            && self
                .packages
                .iter()
                .zip(&other.packages)
                .all(|(a, b)| a.identity() == b.identity())
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::spaces) enum GradeMode {
    #[default]
    Spot,
    Breakline,
    Platform,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct GradeForm {
    pub mode: GradeMode,
    pub line: [Option<terrain::Sample>; 2],
    pub domain: Option<EntityId>,
    pub platform_owner: Option<EntityId>,
    pub point: Option<Point2>,
    pub elevation: Option<f64>,
    pub slope: [f64; 2],
    pub apron: f64,
}
impl Default for GradeForm {
    fn default() -> Self {
        Self {
            mode: GradeMode::Spot,
            line: [None, None],
            domain: None,
            platform_owner: None,
            point: None,
            elevation: None,
            slope: [0., 0.],
            apron: 1.,
        }
    }
}
impl GradeForm {
    fn next_pick(&self) -> Pick {
        if self.domain.is_none() {
            return Pick::GradeDomain;
        }
        match self.mode {
            GradeMode::Spot => Pick::GradePoint,
            GradeMode::Breakline => Pick::GradeLineStart,
            GradeMode::Platform => Pick::GradePlatform,
        }
    }
    fn reset_points(&mut self) {
        self.platform_owner = None;
        self.point = None;
        self.elevation = None;
        self.line = [None, None];
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct ArrayForm {
    pub prototype: EntityId,
    pub align_owners: Vec<EntityId>,
    pub path: Option<EntityId>,
    pub spacing: f64,
    pub start: f64,
    pub end: f64,
    pub lateral: f64,
    pub yaw: f64,
    pub align_tangent: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct EarthworkSummary {
    pub cut: f64,
    pub fill: f64,
    pub net: f64,
    pub covered: f64,
    pub uncovered: f64,
    pub grade: f64,
    pub complete: bool,
}
impl From<&hardscape::EarthworkResult> for EarthworkSummary {
    fn from(e: &hardscape::EarthworkResult) -> Self {
        Self {
            cut: e.cut_m3,
            fill: e.fill_m3,
            net: e.net_m3,
            covered: e.covered_m2,
            uncovered: e.uncovered_m2,
            grade: e.max_grade_percent,
            complete: e.complete,
        }
    }
}
pub(in crate::spaces) type ProfileSample = (f64, Option<f64>, Option<f64>);
pub(in crate::spaces) type ProfileView<'a> = (&'a [ProfileSample], Point2, Point2);
#[derive(Clone, Debug, PartialEq)]
struct Profile {
    start: Point2,
    end: Point2,
    /// Station, actual baseline and proposed terrain samples. None denotes no coverage.
    samples: Arc<Vec<ProfileSample>>,
}
#[derive(Clone, Debug, PartialEq)]
enum Job {
    Construction(ConstructionForm),
    Grade(GradeOperation, EntityId, Option<EntityId>),
    Array(ArrayForm, PathBuf),
    Profile(Point2, Point2),
    InspectConstruction(EntityId),
    InspectEarthwork(EntityId),
    Living(living::Job),
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct State {
    pub mode: Discipline,
    pub living: living::State,
    pub terrain_view: TerrainView,
    pub construction: Option<ConstructionForm>,
    pub grade: Option<GradeForm>,
    pub array: Option<ArrayForm>,
    pub pick: Option<Pick>,
    pub material_target: Option<MaterialTarget>,
    pub page: u8,
    pub text_scroll: Option<f32>,
    pub datum: String,
    pub serial: u64,
    pub busy: bool,
    pub issue: Option<String>,
    queued: Option<Job>,
    pub candidate: Option<PreviewCandidate>,
    candidate_epoch: Option<u64>,
    pub rendered_serial: Option<u64>,
    pub render_issue: Option<String>,
    pub render_note: Option<String>,
    pub quantities: Option<(EntityId, u64, hardscape::LayoutMetrics)>,
    pub earthwork: Option<(EntityId, u64, EarthworkSummary)>,
    profile_start: Option<Point2>,
    profile: Option<Profile>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            mode: Discipline::Overview,
            living: Default::default(),
            terrain_view: TerrainView::Proposed,
            construction: None,
            grade: None,
            array: None,
            pick: None,
            material_target: None,
            page: 0,
            text_scroll: None,
            datum: String::new(),
            serial: 0,
            busy: false,
            issue: None,
            queued: None,
            candidate: None,
            candidate_epoch: None,
            rendered_serial: None,
            render_issue: None,
            render_note: None,
            quantities: None,
            earthwork: None,
            profile_start: None,
            profile: None,
        }
    }
}
impl State {
    pub fn active(&self) -> bool {
        self.living.active()
            || self.construction.is_some()
            || self.grade.is_some()
            || self.array.is_some()
            || self.pick.is_some()
            || self.material_target.is_some()
            || self.busy
            || self.candidate.is_some()
    }
    pub fn cancel(&mut self) {
        self.invalidate();
        self.living.cancel();
        self.construction = None;
        self.grade = None;
        self.array = None;
        self.pick = None;
        self.material_target = None;
        self.terrain_view = TerrainView::Proposed;
        self.profile_start = None;
        self.profile = None;
        self.issue = None;
        self.page = 0;
        self.text_scroll = None;
    }
    pub(super) fn invalidate(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.busy = false;
        self.queued = None;
        self.candidate = None;
        self.candidate_epoch = None;
        self.rendered_serial = None;
        self.render_issue = None;
        self.issue = None;
    }
    fn queue(&mut self, j: Job) {
        self.invalidate();
        if matches!(j, Job::Construction(_) | Job::Grade(..) | Job::Array(..)) {
            self.terrain_view = TerrainView::Proposed;
        }
        self.queued = Some(j);
        self.busy = true;
    }
    pub fn ready(&self) -> bool {
        self.candidate
            .as_ref()
            .is_some_and(PreviewCandidate::can_apply)
            && !self.busy
            && self.rendered_serial == Some(self.serial)
            && self.render_issue.is_none()
    }
    pub fn preview(&self, epoch: u64, revision: u64) -> Option<(u64, PreviewCandidate)> {
        let p = self.candidate.as_ref()?;
        (self.candidate_epoch == Some(epoch) && p.base_revision() == revision)
            .then(|| (self.serial, p.clone()))
    }
    pub fn profile(&self) -> Option<ProfileView<'_>> {
        self.profile
            .as_ref()
            .map(|p| (p.samples.as_slice(), p.start, p.end))
    }
    fn construction_mut(&mut self) -> Result<&mut ConstructionDraft, String> {
        self.invalidate();
        Ok(Arc::make_mut(
            &mut self
                .construction
                .as_mut()
                .ok_or("Сначала выберите покрытие")?
                .draft,
        ))
    }
    fn material(&self, target: MaterialTarget) -> Option<&ConstructionMaterial> {
        let d = &self.construction.as_ref()?.draft;
        match target {
            MaterialTarget::Layer(i) => d.layers.get(i).map(|l| &l.material),
            MaterialTarget::Edge => d.edge_material.as_ref(),
        }
    }
    fn material_mut(
        &mut self,
        target: MaterialTarget,
    ) -> Result<&mut ConstructionMaterial, String> {
        let d = self.construction_mut()?;
        match target {
            MaterialTarget::Layer(i) => d
                .layers
                .get_mut(i)
                .map(|l| &mut l.material)
                .ok_or("Слой не найден".into()),
            MaterialTarget::Edge => d
                .edge_material
                .as_mut()
                .ok_or("Материал кромки не задан".into()),
        }
    }
    pub fn value(&self, f: Field) -> String {
        let format = |v: Option<f64>| v.map_or_else(String::new, |x| x.to_string());
        let layout = self.construction.as_ref().map(|c| &c.draft.layout);
        let layer = |i: usize| {
            self.construction
                .as_ref()
                .and_then(|c| c.draft.layers.get(i))
        };
        let mapping = |target: MaterialTarget| match self.material(target) {
            Some(ConstructionMaterial::Package { mapping, .. }) => Some(mapping),
            _ => None,
        };
        match f {
            Field::Living(f) => self.living.value(f),
            Field::Width => format(layout.and_then(|l| l.format_mm.map(|x| x[1]))),
            Field::Length => format(layout.and_then(|l| l.format_mm.map(|x| x[0]))),
            Field::Joint => format(layout.and_then(|l| l.joint_mm)),
            Field::Rotation => format(layout.map(|l| l.rotation_deg)),
            Field::Bond => format(layout.map(|l| l.bond_fraction)),
            Field::OriginX => format(layout.map(|l| l.origin.x)),
            Field::OriginY => format(layout.map(|l| l.origin.y)),
            Field::EdgeWidth => format(layout.and_then(|l| l.edging.as_ref().map(|e| e.width_mm))),
            Field::Spare => format(
                self.construction
                    .as_ref()
                    .and_then(|c| c.draft.spare_percent),
            ),
            Field::LayerThickness(i) => format(layer(i).map(|l| l.thickness_mm)),
            Field::LayerName(i) => match layer(i).map(|l| &l.material) {
                Some(ConstructionMaterial::Legacy { name, .. }) => name.clone(),
                _ => String::new(),
            },
            Field::LayerSpec(i) => match layer(i).map(|l| &l.material) {
                Some(ConstructionMaterial::Legacy { specification, .. }) => {
                    specification.clone().unwrap_or_default()
                }
                _ => String::new(),
            },
            Field::RepeatX(t) => format(mapping(t).map(|m| m.repeat_m[0]).filter(|v| *v > 0.)),
            Field::RepeatY(t) => format(mapping(t).map(|m| m.repeat_m[1]).filter(|v| *v > 0.)),
            Field::MaterialRotation(t) => format(mapping(t).map(|m| m.rotation_deg)),
            Field::MaterialOriginX(t) => format(mapping(t).map(|m| m.origin_xy.x)),
            Field::MaterialOriginY(t) => format(mapping(t).map(|m| m.origin_xy.y)),
            Field::MaterialSource(t) => mapping(t)
                .and_then(|m| match &m.scale_provenance {
                    ScaleProvenance::DeclaredSource(v) => Some(v.clone()),
                    _ => None,
                })
                .unwrap_or_default(),
            Field::GradeElevation => format(self.grade.as_ref().and_then(|g| g.elevation)),
            Field::GradeStartElevation => format(
                self.grade
                    .as_ref()
                    .and_then(|g| g.line[0])
                    .map(|p| p.elevation),
            ),
            Field::GradeEndElevation => format(
                self.grade
                    .as_ref()
                    .and_then(|g| g.line[1])
                    .map(|p| p.elevation),
            ),
            Field::GradeSlopeX => format(self.grade.as_ref().map(|g| g.slope[0])),
            Field::GradeSlopeY => format(self.grade.as_ref().map(|g| g.slope[1])),
            Field::GradeApron => format(self.grade.as_ref().map(|g| g.apron)),
            Field::Datum => self.datum.clone(),
            Field::ArraySpacing => format(self.array.as_ref().map(|a| a.spacing)),
            Field::ArrayStart => format(self.array.as_ref().map(|a| a.start)),
            Field::ArrayEnd => format(self.array.as_ref().map(|a| a.end)),
            Field::ArrayLateral => format(self.array.as_ref().map(|a| a.lateral)),
            Field::ArrayYaw => format(self.array.as_ref().map(|a| a.yaw)),
        }
    }
}

fn number(s: &str) -> Result<f64, String> {
    let x = s
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .map_err(|_| "Введите число в указанных единицах")?;
    if !x.is_finite() {
        return Err("Введите конечное значение".into());
    }
    Ok(x)
}
fn mm(s: &str) -> Result<f64, String> {
    crate::spaces::paving_edit::parse_mm(s)
}
pub(in crate::spaces) fn text(s: &mut Workspace, f: Field, value: &str) -> Result<(), String> {
    let d = &mut s.detail_author;
    match f {
        Field::Living(f) => {
            if f != living::Field::DesignYears {
                d.invalidate();
            }
            d.living.text(f, value)?;
        }
        Field::LayerName(i) | Field::LayerSpec(i) => {
            let layer = d
                .construction_mut()?
                .layers
                .get_mut(i)
                .ok_or("Слой не найден")?;
            if let ConstructionMaterial::Legacy {
                name,
                specification,
            } = &mut layer.material
            {
                if matches!(f, Field::LayerName(_)) {
                    *name = value.trim().into();
                } else {
                    *specification = (!value.trim().is_empty()).then(|| value.trim().to_owned());
                }
            } else {
                return Err(
                    "Закреплённый пакет нельзя переписывать; выберите локальный материал явно"
                        .into(),
                );
            }
        }
        Field::MaterialSource(t) => {
            let ConstructionMaterial::Package { mapping, .. } = d.material_mut(t)? else {
                return Err("Сначала выберите пакет материала".into());
            };
            mapping.scale_provenance = if value.trim().is_empty() {
                ScaleProvenance::UserAssumption
            } else {
                ScaleProvenance::DeclaredSource(value.trim().into())
            };
        }
        Field::Datum => {
            d.datum = value.trim().into();
        }
        Field::Spare if value.trim().is_empty() => d.construction_mut()?.spare_percent = None,
        Field::Spare => d.construction_mut()?.spare_percent = Some(number(value)?),
        Field::Width | Field::Length => {
            let n = mm(value)?;
            let l = &mut d.construction_mut()?.layout;
            let mut dims = l.format_mm.unwrap_or([200., 100.]);
            dims[usize::from(f == Field::Width)] = n;
            l.format_mm = Some(dims);
        }
        Field::Joint => d.construction_mut()?.layout.joint_mm = Some(mm(value)?),
        Field::Rotation => d.construction_mut()?.layout.rotation_deg = number(value)?,
        Field::Bond => d.construction_mut()?.layout.bond_fraction = number(value)?,
        Field::OriginX => d.construction_mut()?.layout.origin.x = number(value)?,
        Field::OriginY => d.construction_mut()?.layout.origin.y = number(value)?,
        Field::EdgeWidth => {
            let n = mm(value)?;
            let l = &mut d.construction_mut()?.layout;
            l.edging.as_mut().ok_or("Включите кромку")?.width_mm = n;
        }
        Field::LayerThickness(i) => {
            d.construction_mut()?
                .layers
                .get_mut(i)
                .ok_or("Слой не найден")?
                .thickness_mm = mm(value)?
        }
        Field::RepeatX(t)
        | Field::RepeatY(t)
        | Field::MaterialRotation(t)
        | Field::MaterialOriginX(t)
        | Field::MaterialOriginY(t) => {
            let n = number(value)?;
            let ConstructionMaterial::Package { mapping, .. } = d.material_mut(t)? else {
                return Err("Сначала выберите пакет материала".into());
            };
            match f {
                Field::RepeatX(_) => mapping.repeat_m[0] = n,
                Field::RepeatY(_) => mapping.repeat_m[1] = n,
                Field::MaterialRotation(_) => mapping.rotation_deg = n,
                Field::MaterialOriginX(_) => mapping.origin_xy.x = n,
                Field::MaterialOriginY(_) => mapping.origin_xy.y = n,
                _ => unreachable!(),
            }
        }
        Field::GradeElevation
        | Field::GradeStartElevation
        | Field::GradeEndElevation
        | Field::GradeSlopeX
        | Field::GradeSlopeY
        | Field::GradeApron => {
            let n = number(value)?;
            d.invalidate();
            let g = d.grade.as_mut().ok_or("Выберите инструмент рельефа")?;
            match f {
                Field::GradeElevation => g.elevation = Some(n),
                Field::GradeStartElevation => {
                    g.line[0].as_mut().ok_or("Укажите начало линии")?.elevation = n
                }
                Field::GradeEndElevation => {
                    g.line[1].as_mut().ok_or("Укажите конец линии")?.elevation = n
                }
                Field::GradeSlopeX => g.slope[0] = n,
                Field::GradeSlopeY => g.slope[1] = n,
                Field::GradeApron => g.apron = n,
                _ => unreachable!(),
            }
        }
        Field::ArraySpacing
        | Field::ArrayStart
        | Field::ArrayEnd
        | Field::ArrayLateral
        | Field::ArrayYaw => {
            let n = number(value)?;
            d.invalidate();
            let a = d.array.as_mut().ok_or("Выберите прототип массива")?;
            match f {
                Field::ArraySpacing => a.spacing = n,
                Field::ArrayStart => a.start = n,
                Field::ArrayEnd => a.end = n,
                Field::ArrayLateral => a.lateral = n,
                Field::ArrayYaw => a.yaw = n,
                _ => unreachable!(),
            }
        }
    }
    Ok(())
}
fn selected(s: &Workspace, e: &Editor) -> Result<EntityId, String> {
    s.scene_choice_record(e.doc.active)
        .ok_or("Выберите объект в сцене".into())
}
fn local_material(name: &str) -> ConstructionMaterial {
    ConstructionMaterial::Legacy {
        name: name.into(),
        specification: None,
    }
}
fn region_id(e: &Editor, id: EntityId) -> Option<EntityId> {
    e.doc
        .model
        .geometry_v2_view()
        .and_then(|g| g.region(id))
        .map(|r| r.object_id)
}
fn path_id(e: &Editor, id: EntityId) -> Option<EntityId> {
    e.doc
        .model
        .geometry_v2_view()
        .and_then(|g| g.path(id))
        .map(|p| p.object_id)
}
fn prepare_job(e: &Editor, s: &Workspace) -> Result<Job, String> {
    let d = &s.detail_author;
    if let Some(job) = d.living.prepare_job(s)? {
        return Ok(Job::Living(job));
    }
    if let Some(c) = &d.construction {
        return Ok(Job::Construction(c.clone()));
    }
    if let Some(g) = &d.grade {
        let domain = g.domain.ok_or("Выберите каноническую область расчёта")?;
        let op = match g.mode {
            GradeMode::Breakline => GradeOperation::Breakline {
                points: vec![
                    g.line[0].ok_or("Укажите начало линии")?,
                    g.line[1].ok_or("Укажите конец линии")?,
                ],
            },
            GradeMode::Platform => {
                let region = e
                    .doc
                    .model
                    .geometry_v2_view()
                    .and_then(|v| v.region(g.platform_owner?))
                    .ok_or("Выберите каноническую площадку")?
                    .region
                    .clone();
                GradeOperation::Platform {
                    region,
                    elevation_at: terrain::Sample {
                        at: g.point.ok_or("Выберите точку на рельефе")?,
                        elevation: g.elevation.ok_or("Введите проектную отметку")?,
                    },
                    slope_x_percent: g.slope[0],
                    slope_y_percent: g.slope[1],
                    apron_m: g.apron,
                }
            }
            GradeMode::Spot => GradeOperation::Spot {
                at: g.point.ok_or("Выберите точку на рельефе")?,
                elevation_m: g.elevation.ok_or("Введите проектную отметку")?,
            },
        };
        return Ok(Job::Grade(op, domain, g.platform_owner));
    }
    if let Some(a) = &d.array {
        a.path.ok_or("Выберите ось дорожки")?;
        return Ok(Job::Array(
            a.clone(),
            s.asset_library_root()
                .ok_or("Папка библиотеки не задана")?
                .to_path_buf(),
        ));
    }
    Err("Выберите инструмент детализации".into())
}
pub(in crate::spaces) fn dispatch(
    e: &mut Editor,
    s: &mut Workspace,
    edit: Edit,
) -> Result<(), String> {
    if e.doc.active != Space::Detail || !e.native || e.doc.model.detail_view().is_none() {
        return Err("Создайте копию для Детализации 3D".into());
    }
    if s.composition_operation_active() || s.geometry_operation_active() || s.asset_studio.armed {
        return Err("Сначала завершите предыдущий инструмент".into());
    }
    if let Edit::Living(edit) = edit {
        return living::dispatch(e, s, edit);
    }
    let d = &mut s.detail_author;
    match edit {
        Edit::Living(_) => unreachable!(),
        Edit::Mode(mode) => {
            if matches!(mode, Discipline::Planting | Discipline::Lighting)
                && e.doc.model.living_view().is_none()
            {
                return Err("Создайте копию для озеленения и освещения".into());
            }
            if d.active() {
                return Err("Сначала примените или отмените текущий инструмент".into());
            }
            // Plant groups and exact package-backed MAF groups are different
            // selection kinds. Switching discipline intentionally ends the old group.
            if (d.mode == Discipline::Maf) != (mode == Discipline::Maf) {
                s.group[Space::Detail as usize].clear();
                s.group_mode = false;
            }
            d.mode = mode;
            d.living.scene_view();
            d.page = 0;
            d.terrain_view = TerrainView::Proposed;
            d.profile = None;
            s.library.close();
            s.catalog.open = false;
            s.inspector_collapsed = false;
            s.inspector_scroll = 0.;
            s.tool = Tool::Pick;
            s.clear_drag();
        }
        Edit::View(view) => {
            if d.busy {
                return Err("Дождитесь расчёта или отмените его".into());
            }
            let grade_candidate = matches!(d.candidate, Some(PreviewCandidate::Grade(_)));
            if d.active()
                && (d.candidate.is_some() && !grade_candidate
                    || view == TerrainView::Existing
                    || (!grade_candidate && view != TerrainView::Proposed))
            {
                return Err("Сначала примените или отмените черновик".into());
            }
            if view != TerrainView::Proposed && e.doc.model.grade_baseline().is_none() {
                return Err("Сначала зафиксируйте исходную поверхность".into());
            }
            if view != d.terrain_view {
                d.terrain_view = view;
                if grade_candidate {
                    // Same prepared terrain, new exact renderer request identity.
                    d.serial = d.serial.wrapping_add(1);
                    d.rendered_serial = None;
                    d.render_issue = None;
                }
            }
        }
        Edit::BeginConstruction => {
            if d.active() {
                return Err("Сначала завершите текущую операцию".into());
            }
            let owner = selected(s, e)?;
            let draft = e
                .doc
                .model
                .construction_draft(owner)
                .map_err(|x| x.to_string())?;
            s.detail_author.mode = Discipline::Paving;
            s.detail_author.terrain_view = TerrainView::Proposed;
            s.detail_author.construction = Some(ConstructionForm {
                owner,
                draft: Arc::new(draft),
                packages: vec![],
            });
            s.inspector_scroll = 0.;
        }
        Edit::BeginGrade => {
            if d.active() {
                return Err("Сначала завершите текущую операцию".into());
            }
            if e.doc.model.site().is_none() {
                return Err("Нет TIN участка".into());
            }
            if e.doc.model.grade_baseline().is_none() {
                return Err("Зафиксируйте исходную поверхность перед проектированием".into());
            }
            d.mode = Discipline::Terrain;
            d.terrain_view = TerrainView::Proposed;
            d.grade = Some(GradeForm::default());
            d.pick = Some(Pick::GradeDomain);
        }
        Edit::BeginArray => {
            if d.active() {
                return Err("Сначала завершите текущую операцию".into());
            }
            let id = selected(s, e)?;
            if e.doc.model.pinned_asset(id).is_none() {
                return Err("Выберите детальный объект из реальной библиотеки".into());
            }
            s.detail_author.mode = Discipline::Maf;
            s.detail_author.terrain_view = TerrainView::Proposed;
            s.detail_author.array = Some(ArrayForm {
                prototype: id,
                align_owners: vec![],
                path: None,
                spacing: 3.,
                start: 0.,
                end: 0.,
                lateral: 1.5,
                yaw: 0.,
                align_tangent: true,
            });
            s.detail_author.pick = Some(Pick::ArrayPath);
        }
        Edit::BeginAlign => {
            if d.active() {
                return Err("Сначала завершите текущую операцию".into());
            }
            let ids = s.group_ids(Space::Detail);
            if !s.maf_group_ready(&e.doc.model) {
                return Err(
                    "Выберите Shift-кликом минимум два закреплённых МАФ одинакового размера".into(),
                );
            }
            let id = ids[0];
            s.group_mode = false;
            s.detail_author.mode = Discipline::Maf;
            s.detail_author.terrain_view = TerrainView::Proposed;
            s.detail_author.array = Some(ArrayForm {
                prototype: id,
                align_owners: ids,
                path: None,
                spacing: 3.,
                start: 0.,
                end: 0.,
                lateral: 1.5,
                yaw: 0.,
                align_tangent: true,
            });
            s.detail_author.pick = Some(Pick::ArrayPath);
        }
        Edit::Cancel => {
            d.cancel();
            s.inspector_scroll = 0.;
            e.status = "Черновик отменён · проект не изменён".into();
        }
        Edit::Prepare => {
            let job = prepare_job(e, s)?;
            s.detail_author.pick = None;
            if matches!(&s.detail_author.living.draft, Some(living::Draft::Study(_))) {
                s.detail_author.living.view = crate::spaces::detail_scene::LivingView::DirectLux;
            }
            s.detail_author.queue(job);
        }
        Edit::Apply => {
            if !d.ready() {
                return Err("Дождитесь точного 3D предпросмотра".into());
            }
            let (_, p) = d
                .preview(e.load_epoch, e.doc.model.revision())
                .ok_or("Предпросмотр устарел")?;
            let id = match p {
                PreviewCandidate::Construction(p) => {
                    let delta = e
                        .doc
                        .model
                        .apply_construction(p.as_ref().clone())
                        .map_err(|x| x.to_string())?;
                    d.quantities =
                        Some((delta.id, e.doc.model.revision(), p.layout().metrics.clone()));
                    delta.id
                }
                PreviewCandidate::Grade(p) => {
                    let delta = e
                        .doc
                        .model
                        .apply_grade(p.as_ref().clone())
                        .map_err(|x| x.to_string())?;
                    d.earthwork = Some((
                        p.domain_owner(),
                        e.doc.model.revision(),
                        p.earthwork().into(),
                    ));
                    delta.id
                }
                PreviewCandidate::Array(p) => {
                    e.doc
                        .model
                        .apply_asset_array(p.as_ref().clone())
                        .map_err(|x| x.to_string())?
                        .id
                }
                PreviewCandidate::Alignment(p) => {
                    e.doc
                        .model
                        .apply_asset_alignment(p.as_ref().clone())
                        .map_err(|x| x.to_string())?
                        .id
                }
                PreviewCandidate::Living(p) => p.apply(&mut e.doc.model)?,
            };
            d.cancel();
            s.choose(
                Space::Detail,
                super::geometry_author::selection_for_id(&e.doc.model, id),
            );
            e.status = "Детализация применена одной операцией · Ctrl/⌘ Z отмена".into();
        }
        Edit::Pick(p) => {
            d.invalidate();
            d.terrain_view = TerrainView::Proposed;
            d.pick = Some(p);
        }
        Edit::Field(f) => {
            d.text_scroll = Some(s.inspector_scroll);
            s.open_editor(e, TextKind::DetailAuthor(f));
        }
        Edit::Page(p) => {
            d.page = p.min(2);
            s.inspector_scroll = 0.;
        }
        Edit::Layout(kind) => {
            let l = &mut d.construction_mut()?.layout;
            l.kind = kind;
            if kind == LayoutKind::Loose {
                l.pattern = None;
                l.format_mm = None;
                l.joint_mm = None;
            } else if kind != LayoutKind::Deck {
                if l.format_mm.is_none() {
                    l.format_mm = Some([200., 100.]);
                }
                if l.joint_mm.is_none() {
                    l.joint_mm = Some(3.);
                }
                if l.pattern.is_none() {
                    l.pattern = Some(LayPattern::Stack);
                }
            }
        }
        Edit::Pattern(p) => d.construction_mut()?.layout.pattern = Some(p),
        Edit::Edge => {
            let c = d.construction_mut()?;
            if c.layout.edging.is_some() {
                c.layout.edging = None;
                c.edge_material = None;
            } else {
                c.layout.edging = Some(EdgeSpec {
                    width_mm: 100.,
                    include_holes: true,
                });
                c.edge_material = Some(local_material("Условная кромка"));
            }
        }
        Edit::EdgeHoles => {
            let e = d
                .construction_mut()?
                .layout
                .edging
                .as_mut()
                .ok_or("Включите кромку")?;
            e.include_holes = !e.include_holes;
        }
        Edit::AddLayer => {
            let c = d.construction_mut()?;
            if c.layers.len() >= 12 {
                return Err("Допускается до 12 слоёв".into());
            }
            c.layers.push(ConstructionLayer {
                id: LayerId(0),
                role: LayerRole::Custom,
                thickness_mm: 100.,
                material: local_material("Новый слой · уточнить материал"),
            });
        }
        Edit::RemoveLayer(i) => {
            let c = d.construction_mut()?;
            if c.layers.len() <= 1 || i == 0 || i >= c.layers.len() {
                return Err("Оставьте хотя бы один слой".into());
            }
            c.layers.remove(i);
        }
        Edit::MoveLayer(i, dir) => {
            let c = d.construction_mut()?;
            let j = (i as isize + isize::from(dir)).max(0) as usize;
            if i > 0 && j > 0 && i < c.layers.len() && j < c.layers.len() {
                c.layers.swap(i, j);
            }
        }
        Edit::Role(i, role) => {
            if i == 0 || role == LayerRole::Finish {
                return Err("Верхний слой сохраняет роль финиша".into());
            }
            d.construction_mut()?
                .layers
                .get_mut(i)
                .ok_or("Слой не найден")?
                .role = role;
        }
        Edit::Elevation(ref_kind) => d.construction_mut()?.elevation_reference = ref_kind,
        Edit::Material(target) => {
            if d.construction.is_none() {
                return Err("Сначала выберите покрытие".into());
            }
            d.material_target = Some(target);
            crate::spaces::visual::asset_studio::dispatch(
                e,
                s,
                crate::spaces::visual::asset_studio::Edit::Open,
            )?;
            s.asset_studio.filter = 3;
        }
        Edit::AssignMaterial => {
            let target = d.material_target.ok_or("Материал не выбирается")?;
            let package = s
                .asset_studio
                .candidate
                .as_ref()
                .ok_or("Выберите материал")?
                .0
                .clone();
            if !s.asset_studio.registered
                || !s.asset_studio.ready()
                || package.manifest().kind != AssetKind::Material
            {
                return Err("Выберите проверенный пакет материала из библиотеки".into());
            }
            let material = ConstructionMaterial::Package {
                identity: package.identity().clone(),
                mapping: MaterialMapping {
                    repeat_m: [0., 0.],
                    origin_xy: Point2::default(),
                    rotation_deg: 0.,
                    scale_provenance: ScaleProvenance::UserAssumption,
                },
            };
            let c = d.construction_mut()?;
            match target {
                MaterialTarget::Layer(i) => {
                    c.layers.get_mut(i).ok_or("Слой не найден")?.material = material
                }
                MaterialTarget::Edge => c.edge_material = Some(material),
            }
            let c = d.construction.as_mut().unwrap();
            if !c
                .packages
                .iter()
                .any(|p| p.identity() == package.identity())
            {
                c.packages.push(package);
            }
            d.material_target = None;
            s.asset_studio.cancel();
            e.status =
                "Материал выбран; задайте физический повтор текстуры и примените покрытие".into();
        }
        Edit::ClearMaterial(target) => {
            let c = d.construction_mut()?;
            match target {
                MaterialTarget::Layer(i) => {
                    c.layers.get_mut(i).ok_or("Слой не найден")?.material =
                        local_material("Локальный материал · уточнить")
                }
                MaterialTarget::Edge => c.edge_material = Some(local_material("Условная кромка")),
            }
        }
        Edit::GradeMode(mode) => {
            d.invalidate();
            let g = d.grade.as_mut().ok_or("Начните проектирование рельефа")?;
            g.mode = mode;
            g.reset_points();
            d.pick = Some(g.next_pick());
        }
        Edit::GradeSiteDomain => {
            let id = e
                .doc
                .model
                .geometry_v2_view()
                .and_then(|g| g.site_region)
                .ok_or("Нет канонической границы участка")?;
            d.invalidate();
            let g = d.grade.as_mut().ok_or("Начните проектирование рельефа")?;
            g.domain = Some(id);
            g.reset_points();
            d.pick = Some(g.next_pick());
        }
        Edit::CaptureBaseline => {
            if d.active() {
                return Err("Сначала завершите черновик".into());
            }
            let datum = if d.datum.trim().is_empty() {
                VerticalDatum::Unspecified
            } else {
                VerticalDatum::Local {
                    label: d.datum.trim().into(),
                }
            };
            e.doc
                .model
                .capture_grade_baseline("Исходная поверхность".into(), datum)
                .map_err(|x| x.to_string())?;
            e.status = "Исходная поверхность зафиксирована · её данные не изменяются".into();
        }
        Edit::ArrayTangent => {
            d.invalidate();
            let a = d.array.as_mut().ok_or("Выберите массив")?;
            a.align_tangent = !a.align_tangent;
        }
        Edit::InspectQuantities => {
            if d.active() {
                return Err("Сначала завершите черновик".into());
            }
            let selected = selected(s, e)?;
            let owner = e
                .doc
                .model
                .construction_assignment(selected)
                .or_else(|| e.doc.model.detail_construction_for_source(selected))
                .map(|v| v.owner_id)
                .ok_or("Нет детальной конструкции")?;
            s.detail_author.queue(Job::InspectConstruction(owner));
        }
        Edit::InspectEarthwork => {
            if d.active() {
                return Err("Сначала завершите черновик".into());
            }
            let owner = selected(s, e)?;
            s.detail_author.queue(Job::InspectEarthwork(owner));
        }
        Edit::Profile => {
            if d.active() {
                return Err("Примените или отмените черновик перед построением профиля".into());
            }
            d.profile = None;
            d.profile_start = None;
            d.pick = Some(Pick::ProfileStart);
        }
    }
    Ok(())
}

pub(in crate::spaces) fn pick_scene(
    s: &mut Workspace,
    e: &mut Editor,
    candidates: Vec<EntityId>,
    world: Option<Point2>,
) -> Result<(), String> {
    if let Some(Pick::Living(pick)) = s.detail_author.pick {
        return living::pick_scene(s, e, pick, candidates, world);
    }
    let d = &mut s.detail_author;
    let Some(pick) = d.pick else {
        return Err("Выбор не активен".into());
    };
    match pick {
        Pick::Living(_) => unreachable!(),
        Pick::PavingOrigin => {
            let p = world.ok_or("Выберите точку на поверхности")?;
            d.construction_mut()?.layout.origin = p;
            d.pick = None;
        }
        Pick::GradePoint => {
            let p = world.ok_or("Выберите точку на TIN")?;
            let z = e
                .doc
                .model
                .site()
                .and_then(|s| s.terrain.build().ok())
                .and_then(|tin| tin.sample(p))
                .ok_or("Точка вне TIN")?
                .elevation;
            d.invalidate();
            let g = d.grade.as_mut().ok_or("Нет черновика")?;
            g.point = Some(p);
            g.elevation = Some(z);
            d.pick = None;
        }
        Pick::GradeLineStart | Pick::GradeLineEnd => {
            let p = world.ok_or("Выберите точку на TIN")?;
            let g = d.grade.as_ref().ok_or("Нет черновика")?;
            let domain = g.domain.ok_or("Выберите область расчёта")?;
            let region = e
                .doc
                .model
                .geometry_v2_view()
                .and_then(|v| v.region(domain))
                .ok_or("Нет выбранной области")?;
            if !region.region.contains(p) {
                return Err("Точка линии должна быть внутри области расчёта".into());
            }
            let z = e
                .doc
                .model
                .site()
                .and_then(|s| s.terrain.build().ok())
                .and_then(|tin| tin.sample(p))
                .ok_or("Точка вне TIN")?
                .elevation;
            let i = usize::from(pick == Pick::GradeLineEnd);
            if i == 1 && g.line[0].ok_or("Укажите начало линии")?.at.distance(p) < 0.001
            {
                return Err("Выберите другую точку конца линии".into());
            }
            d.invalidate();
            let g = d.grade.as_mut().ok_or("Нет черновика")?;
            g.line[i] = Some(terrain::Sample {
                at: p,
                elevation: z,
            });
            if i == 0 {
                g.line[1] = None;
                d.pick = Some(Pick::GradeLineEnd);
            } else {
                d.pick = None;
            }
        }
        Pick::GradeDomain => {
            let id = candidates
                .into_iter()
                .find_map(|id| region_id(e, id))
                .ok_or("Выберите каноническую область")?;
            d.invalidate();
            let g = d.grade.as_mut().ok_or("Нет черновика")?;
            g.domain = Some(id);
            g.reset_points();
            d.pick = Some(g.next_pick());
        }
        Pick::GradePlatform => {
            let id = candidates
                .into_iter()
                .find_map(|id| region_id(e, id))
                .ok_or("Выберите каноническую площадку")?;
            d.invalidate();
            d.grade.as_mut().ok_or("Нет черновика")?.platform_owner = Some(id);
            d.pick = Some(Pick::GradePoint);
        }
        Pick::ArrayPath => {
            let id = candidates
                .into_iter()
                .find_map(|id| path_id(e, id))
                .ok_or("Выберите каноническую дорожку")?;
            d.invalidate();
            d.array.as_mut().ok_or("Нет черновика")?.path = Some(id);
            d.pick = None;
        }
        Pick::ProfileStart => {
            d.profile_start = Some(world.ok_or("Выберите точку начала профиля")?);
            d.pick = Some(Pick::ProfileEnd);
        }
        Pick::ProfileEnd => {
            let a = d.profile_start.ok_or("Выберите начало")?;
            let b = world.ok_or("Выберите конец профиля")?;
            if a.distance(b) < 0.1 {
                return Err("Длина профиля должна быть не менее 0.1 м".into());
            }
            d.pick = None;
            d.queue(Job::Profile(a, b));
        }
    }
    e.status = "Выбор сделан · исходники не менялись".into();
    Ok(())
}

enum Reply {
    Candidate(PreviewCandidate),
    Profile(Profile),
    Quantities(EntityId, hardscape::LayoutMetrics),
    Earthwork(EntityId, EarthworkSummary),
}
fn execute(project: Project, job: Job, cancel: &CancelToken) -> Result<Reply, String> {
    let limits = WorkLimits::default();
    match job {
        Job::Living(job) => living::execute(&project, job, cancel)
            .map(|p| Reply::Candidate(PreviewCandidate::Living(Arc::new(p)))),
        Job::Construction(c) => {
            let mut draft = c.draft.as_ref().clone();
            draft.material_packages = c
                .packages
                .iter()
                .filter(|p| {
                    draft
                        .layers
                        .iter()
                        .map(|l| &l.material)
                        .chain(draft.edge_material.iter())
                        .any(|m| m.package_identity() == Some(p.identity()))
                })
                .map(|p| p.as_ref().clone())
                .collect();
            project
                .prepare_construction(c.owner, draft, limits, cancel)
                .map(|p| Reply::Candidate(PreviewCandidate::Construction(Arc::new(p))))
                .map_err(|x| x.to_string())
        }
        Job::Grade(op, owner, platform_owner) => project
            .prepare_grade_for_region(op, owner, platform_owner, limits, cancel)
            .map(|p| Reply::Candidate(PreviewCandidate::Grade(Arc::new(p))))
            .map_err(|x| x.to_string()),
        Job::Array(a, root) => {
            let path = a.path.ok_or("Нет выбранной оси")?;
            let request = AssetArrayRequest {
                spacing_m: a.spacing,
                start_m: a.start,
                end_offset_m: a.end,
                lateral_m: a.lateral,
                yaw_offset_deg: a.yaw,
                align_tangent: a.align_tangent,
            };
            if !a.align_owners.is_empty() {
                return project
                    .prepare_asset_alignment(a.align_owners, path, request, limits, cancel)
                    .map(|p| Reply::Candidate(PreviewCandidate::Alignment(Arc::new(p))))
                    .map_err(|x| x.to_string());
            }
            let pin = project
                .pinned_asset(a.prototype)
                .ok_or("Закреплённый прототип отсутствует")?;
            let package = match PackageLibrary::at(root).resolve(&pin.identity) {
                PackageResolution::Ready(p) => p,
                PackageResolution::Missing => {
                    return Err("Точный пакет прототипа отсутствует".into());
                }
                PackageResolution::Invalid(e) => return Err(e),
            };
            project
                .prepare_asset_array(a.prototype, path, request, &package, limits, cancel)
                .map(|p| Reply::Candidate(PreviewCandidate::Array(Arc::new(p))))
                .map_err(|x| x.to_string())
        }
        Job::Profile(a, b) => {
            let old = &project
                .grade_baseline()
                .ok_or("Нет исходного рельефа")?
                .terrain;
            let new = &project.site().ok_or("Нет проектного рельефа")?.terrain;
            let values = hardscape::profile_line(old, new, a, b, limits, cancel)
                .map_err(|x| x.to_string())?
                .into_iter()
                .map(|p| (p.distance_m, p.existing_z, p.proposed_z))
                .collect();
            Ok(Reply::Profile(Profile {
                start: a,
                end: b,
                samples: Arc::new(values),
            }))
        }
        Job::InspectConstruction(owner) => project
            .evaluate_construction(owner, None, limits, cancel)
            .map(|p| Reply::Quantities(owner, p.metrics))
            .map_err(|x| x.to_string()),
        Job::InspectEarthwork(owner) => project
            .earthwork(owner, limits, cancel)
            .map(|p| Reply::Earthwork(owner, (&p).into()))
            .map_err(|x| x.to_string()),
    }
}
struct Pending {
    epoch: u64,
    revision: u64,
    serial: u64,
    cancel: CancelToken,
    rx: Receiver<Result<Reply, String>>,
}
#[derive(Default)]
pub(in crate::spaces) struct Worker {
    pending: Option<Pending>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(job) = &self.pending {
            job.cancel.cancel();
        }
    }
}
impl Worker {
    pub fn poll(&mut self, e: &Editor, s: &mut Workspace) -> bool {
        let d = &mut s.detail_author;
        if let Some(p) = &self.pending {
            let current = p.epoch == e.load_epoch
                && p.revision == e.doc.model.revision()
                && p.serial == d.serial;
            if !current {
                p.cancel.cancel();
            }
            let response = match p.rx.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Фоновая операция прервана".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(r) = response {
                self.pending = None;
                if current {
                    d.busy = false;
                    match r {
                        Ok(Reply::Candidate(c)) => {
                            d.candidate = Some(c);
                            d.candidate_epoch = Some(e.load_epoch);
                        }
                        Ok(Reply::Profile(p)) => {
                            d.profile = Some(p);
                        }
                        Ok(Reply::Quantities(id, q)) => {
                            d.quantities = Some((id, e.doc.model.revision(), q));
                        }
                        Ok(Reply::Earthwork(id, q)) => {
                            d.earthwork = Some((id, e.doc.model.revision(), q));
                        }
                        Err(err) => d.issue = Some(err),
                    }
                } else if d.queued.is_none() && d.busy {
                    d.busy = false;
                    d.issue = Some("Проект изменился · рассчитайте заново".into());
                }
                return true;
            }
        }
        if self.pending.is_none()
            && let Some(job) = d.queued.take()
        {
            let cancel = CancelToken::default();
            let token = cancel.clone();
            let (tx, rx) = mpsc::channel();
            let p = e.doc.model.composition_worker_snapshot();
            self.pending = Some(Pending {
                epoch: e.load_epoch,
                revision: e.doc.model.revision(),
                serial: d.serial,
                cancel,
                rx,
            });
            std::thread::spawn(move || {
                let _ = tx.send(execute(p, job, &token));
            });
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_changes_are_local_and_preview_invalidated() {
        let mut s = Workspace::default();
        s.detail_author.construction = Some(ConstructionForm {
            owner: 42,
            draft: Arc::new(ConstructionDraft::default()),
            packages: vec![],
        });
        s.detail_author.serial = 7;
        s.detail_author.rendered_serial = Some(7);
        text(&mut s, Field::Joint, "0.5 см").unwrap();
        assert_eq!(
            s.detail_author
                .construction
                .as_ref()
                .unwrap()
                .draft
                .layout
                .joint_mm,
            Some(5.)
        );
        assert!(s.detail_author.serial > 7);
        assert!(s.detail_author.rendered_serial.is_none());
        assert!(!s.detail_author.ready());
        assert!(text(&mut s, Field::Joint, "NaN").is_err());
        text(&mut s, Field::Length, "203").unwrap();
        text(&mut s, Field::Width, "100").unwrap();
        text(&mut s, Field::Joint, "3").unwrap();
        s.detail_author.construction_mut().unwrap().layout.pattern = Some(LayPattern::Herringbone);
        let recipe = &s.detail_author.construction.as_ref().unwrap().draft.layout;
        assert_eq!(recipe.format_mm, Some([203., 100.]));
        assert!(recipe.validate().is_ok());
        assert_eq!(s.detail_author.value(Field::Length), "203");
        assert_eq!(s.detail_author.value(Field::Width), "100");
        assert_eq!(
            s.detail_author
                .construction
                .as_ref()
                .unwrap()
                .draft
                .layout
                .joint_mm,
            Some(3.)
        );
        s.detail_author.cancel();
        assert!(!s.detail_operation_active());
    }
    #[test]
    fn breakline_draft_uses_two_authored_elevations_without_model_write() {
        let e = Editor {
            doc: crate::spaces::document::Document::new().unwrap(),
            path: PathBuf::new(),
            status: String::new(),
            offset: 0,
            load_epoch: 11,
            native: true,
        };
        let before = e.doc.model.to_json().unwrap();
        let mut s = Workspace::default();
        let a = terrain::Sample {
            at: Point2::new(20., 20.),
            elevation: 102.,
        };
        let b = terrain::Sample {
            at: Point2::new(30., 25.),
            elevation: 103.,
        };
        s.detail_author.grade = Some(GradeForm {
            mode: GradeMode::Breakline,
            domain: Some(4),
            line: [Some(a), Some(b)],
            ..Default::default()
        });
        text(&mut s, Field::GradeStartElevation, "102.689").unwrap();
        text(&mut s, Field::GradeEndElevation, "102.190").unwrap();
        let Job::Grade(GradeOperation::Breakline { points }, 4, None) =
            prepare_job(&e, &s).unwrap()
        else {
            panic!("Not an authored breakline")
        };
        assert_eq!(
            points,
            vec![
                terrain::Sample {
                    at: a.at,
                    elevation: 102.689
                },
                terrain::Sample {
                    at: b.at,
                    elevation: 102.190
                }
            ]
        );
        assert_eq!(before, e.doc.model.to_json().unwrap());
    }
    #[test]
    fn read_only_inspection_preserves_terrain_comparison() {
        let mut d = State {
            terrain_view: TerrainView::Delta,
            ..Default::default()
        };
        d.queue(Job::InspectEarthwork(10));
        assert_eq!(d.terrain_view, TerrainView::Delta);
        d.terrain_view = TerrainView::Existing;
        d.queue(Job::InspectConstruction(42));
        assert_eq!(d.terrain_view, TerrainView::Existing);
        d.queue(Job::Profile(Point2::new(0., 0.), Point2::new(1., 0.)));
        assert_eq!(d.terrain_view, TerrainView::Existing);
    }
    #[test]
    fn obsolete_worker_cannot_install_profile_or_candidate() {
        let e = Editor {
            doc: crate::spaces::document::Document::new().unwrap(),
            path: PathBuf::new(),
            status: String::new(),
            offset: 0,
            load_epoch: 11,
            native: true,
        };
        let before = e.doc.model.to_json().unwrap();
        let mut s = Workspace::default();
        s.detail_author.serial = 9;
        let (tx, rx) = mpsc::channel();
        let mut w = Worker {
            pending: Some(Pending {
                epoch: 11,
                revision: e.doc.model.revision(),
                serial: 8,
                cancel: CancelToken::default(),
                rx,
            }),
        };
        tx.send(Ok(Reply::Profile(Profile {
            start: Point2::default(),
            end: Point2::new(1., 0.),
            samples: Arc::new(vec![(0., Some(1.), Some(2.))]),
        })))
        .unwrap();
        assert!(w.poll(&e, &mut s));
        assert!(s.detail_author.profile().is_none());
        assert!(s.detail_author.candidate.is_none());
        assert_eq!(before, e.doc.model.to_json().unwrap());
    }
}
