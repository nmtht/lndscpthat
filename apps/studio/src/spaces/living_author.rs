//! P6 planting/lighting authoring. The single P5 Detail worker owns revision,
//! cancellation, visible-scene readiness and the final one-history transaction.
use super::{
    State as Workspace, asset_studio,
    detail_author::{self as detail, Discipline},
};
use crate::spaces::{Editor, detail_scene::LivingView};
use asset_format::{AssetKind, AssetVersionIdentity, ValidatedPackage};
use geometry::Point2;
use project::{
    Artifact, EntityId, Project,
    asset_catalog::{PackageLibrary, PackageResolution},
    living::{
        LightSpecDraft, LightingStudyDraft, LightingStudyId, PassportSource, PlantGroupDraft,
        PlantGroupId, PlantGroupSpecies, PlantSpecDraft, PlantVisual, PreparedLightEdit,
        PreparedLightingStudy, PreparedPlantEdit, PreparedPlantingGroup,
    },
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};
use vegetation::{
    ArchitectureForm, ArchitectureRecipe, CrownForm, FootprintPolicy, LivingLimits, PhenologyKind,
    PhenologyRecipe, PlacementPattern, PlantingRecipe, ReceiverNormal,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Pick {
    Domain,
    Guide,
    Point,
    Origin,
    StudyDomain,
    StudyLight,
}
impl Pick {
    pub fn label(self) -> &'static str {
        match self {
            Self::Domain => "Выберите область посадки в 3D",
            Self::Guide => "Выберите авторскую дорожку",
            Self::Point => "Укажите точку посадки / штриха",
            Self::Origin => "Укажите начало раскладки",
            Self::StudyDomain => "Выберите область расчёта освещения",
            Self::StudyLight => "Выберите закреплённый светильник",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Field {
    Species,
    Cultivar,
    PlantingHeight,
    PlantingCrown,
    MatureHeight,
    MatureCrown,
    GrowthYears,
    AgeAtReference,
    DesignYears,
    PlantYaw,
    Rootball,
    Container,
    Spec,
    StemCount,
    PrimaryBranches,
    SecondaryBranches,
    BranchAngle,
    ClearTrunk,
    Taper,
    Asymmetry,
    LeafSize,
    LeafDensity,
    ArchitectureSeed,
    LeafOn,
    LeafOnEnd,
    LeafFallEnd,
    Autumn,
    BloomStart,
    BloomEnd,
    Spacing,
    Density,
    Seed,
    Rotation,
    MaxSlope,
    Weight,
    MinSpacing,
    EmitterX,
    EmitterY,
    EmitterZ,
    Yaw,
    Pitch,
    Roll,
    Dimmer,
    Cct,
    Power,
    Flux,
    NearLimit,
    GridSpacing,
}
impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Species => "Вид / таксон",
            Self::Cultivar => "Сорт",
            Self::PlantingHeight => "Высота посадки, м",
            Self::PlantingCrown => "Крона при посадке, м",
            Self::MatureHeight => "Зрелая высота, м",
            Self::MatureCrown => "Зрелая крона, м",
            Self::GrowthYears => "До зрелости, лет",
            Self::AgeAtReference => "Возраст при отсчёте, лет",
            Self::DesignYears => "Лет после отсчёта",
            Self::PlantYaw => "Поворот экземпляра, °",
            Self::Rootball => "Ком, см (если известно)",
            Self::Container => "Контейнер, л (если известно)",
            Self::Spec => "Спецификация",
            Self::StemCount => "Стволы",
            Self::PrimaryBranches => "Основные ветви",
            Self::SecondaryBranches => "Боковые ветви",
            Self::BranchAngle => "Угол ветвей, °",
            Self::ClearTrunk => "Чистый ствол, доля",
            Self::Taper => "Сбег, доля",
            Self::Asymmetry => "Асимметрия, доля",
            Self::LeafSize => "Размер листа, м",
            Self::LeafDensity => "Плотность листвы",
            Self::ArchitectureSeed => "Семя формы",
            Self::LeafOn => "Начало листвы, день",
            Self::LeafOnEnd => "Конец весенней листвы, день",
            Self::LeafFallEnd => "Конец листопада, день",
            Self::Autumn => "Осенняя окраска, день",
            Self::BloomStart => "Цветение, начало (день)",
            Self::BloomEnd => "Цветение, конец (день)",
            Self::Spacing => "Шаг посадки, м",
            Self::Density => "Плотность, доля",
            Self::Seed => "Семя раскладки",
            Self::Rotation => "Угол раскладки / поворот, °",
            Self::MaxSlope => "Макс. уклон, %",
            Self::Weight => "Вес в смеси",
            Self::MinSpacing => "Мин. шаг вида, м",
            Self::EmitterX => "Излучатель X, м",
            Self::EmitterY => "Излучатель Y, м",
            Self::EmitterZ => "Излучатель Z, м",
            Self::Yaw => "Азимут, °",
            Self::Pitch => "Наклон, °",
            Self::Roll => "Крен, °",
            Self::Dimmer => "Диммер, доля",
            Self::Cct => "Температура, K (визуал)",
            Self::Power => "Заявленная мощность, Вт",
            Self::Flux => "Заявленный поток, лм",
            Self::NearLimit => "Мин. достоверное расстояние, м",
            Self::GridSpacing => "Шаг сетки, м",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Edit {
    BeginSpec,
    BeginGroup(PlacementPattern),
    BeginLight,
    BeginStudy,
    Form(ArchitectureForm),
    AddSpecies(ArchitectureForm),
    SpeciesRow(usize),
    RemoveSpecies,
    Crown(CrownForm),
    Phenology(PhenologyKind),
    Footprint,
    Overlap,
    Pick(Pick),
    FinishPoints,
    OpenPackage,
    OpenLampLibrary,
    AssignPackage,
    Day,
    Night,
    ViewScene,
    ViewLux,
    LightEnabled,
    Normal,
    TerrainOcclusion,
    ResetStudyLights,
}
#[derive(Clone, Debug)]
pub(in crate::spaces) struct PlantForm {
    pub owner: Option<EntityId>,
    pub draft: Arc<PlantSpecDraft>,
}
impl PartialEq for PlantForm {
    fn eq(&self, o: &Self) -> bool {
        self.owner == o.owner && Arc::ptr_eq(&self.draft, &o.draft)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct Row {
    pub key: String,
    pub weight: f64,
    pub min_spacing: f64,
    pub plant: PlantForm,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct Group {
    pub domain: Option<EntityId>,
    pub guide: Option<EntityId>,
    pub points: Vec<Point2>,
    pub recipe: PlantingRecipe,
    pub rows: Vec<Row>,
    pub selected: usize,
    pub next_key: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct Light {
    pub owner: EntityId,
    pub identity: AssetVersionIdentity,
    pub emitter: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub enabled: bool,
    pub dimmer: f64,
    pub cct: Option<f64>,
    pub power: Option<f64>,
    pub flux: Option<f64>,
    pub near: Option<f64>,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct Study {
    pub domain: Option<EntityId>,
    pub lights: Vec<EntityId>,
    pub origin: Point2,
    pub spacing: f64,
    pub normal: ReceiverNormal,
    pub terrain_occlusion: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) enum Draft {
    Spec(PlantForm),
    Group(Group),
    Light(Light),
    Study(Study),
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct State {
    pub draft: Option<Draft>,
    pub design_years: f32,
    pub view: LivingView,
    pub package_picker: bool,
    pub package_notice: Option<String>,
    pub revisions: Option<RevisionStatus>,
    pub selected_group: Option<SelectedStatus>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            draft: None,
            design_years: 0.,
            view: LivingView::Scene,
            package_picker: false,
            package_notice: None,
            revisions: None,
            selected_group: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::spaces) struct RevisionStatus {
    pub key: (u64, u64),
    pub stale_groups: Vec<PlantGroupId>,
    pub stale_studies: Vec<LightingStudyId>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::spaces) struct MemberStatus {
    pub group: PlantGroupId,
    pub domain: EntityId,
    pub baked: usize,
    pub manual: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::spaces) struct SelectedStatus {
    pub key: (u64, u64, Option<EntityId>),
    pub member: Option<MemberStatus>,
}
#[derive(Default)]
pub(super) struct StatusWorker {
    pending: Option<Receiver<RevisionStatus>>,
    attempt: Option<(u64, u64)>,
}
#[derive(Default)]
pub(super) struct StatusUpdate {
    pub revisions: Option<RevisionStatus>,
    pub selection: Option<SelectedStatus>,
}
impl StatusWorker {
    // At most one immutable revision check in flight. UI never recalculates
    // group geometry/terrain fingerprints per frame; obsolete results ignored.
    pub(super) fn poll(&mut self, e: &Editor, s: &Workspace) -> Option<StatusUpdate> {
        let living = e.doc.model.living_view()?;
        let key = (e.load_epoch, e.doc.model.revision());
        let mut update = StatusUpdate::default();
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    if result.key == key {
                        update.revisions = Some(result);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none()
            && update.revisions.is_none()
            && s.detail_author
                .living
                .revisions
                .as_ref()
                .is_none_or(|r| r.key != key)
            && self.attempt != Some(key)
        {
            self.attempt = Some(key);
            if living.groups.is_empty() && living.studies.is_empty() {
                update.revisions = Some(RevisionStatus {
                    key,
                    stale_groups: vec![],
                    stale_studies: vec![],
                });
            } else {
                let model = e.doc.model.composition_worker_snapshot();
                let (tx, rx) = mpsc::channel();
                self.pending = Some(rx);
                std::thread::spawn(move || {
                    let result = RevisionStatus {
                        key,
                        stale_groups: model.stale_plant_group_ids(),
                        stale_studies: model.stale_lighting_study_ids(),
                    };
                    let _ = tx.send(result);
                });
            }
        }
        let id = if e.doc.active == crate::spaces::Space::Detail {
            s.scene_choice_record(crate::spaces::Space::Detail)
        } else {
            None
        };
        let skey = (key.0, key.1, id);
        if s.detail_author
            .living
            .selected_group
            .as_ref()
            .is_none_or(|g| g.key != skey)
        {
            let member = id.and_then(|id| {
                living
                    .groups
                    .iter()
                    .find(|g| g.members.iter().any(|m| m.plant_id == id))
                    .map(|g| MemberStatus {
                        group: g.id,
                        domain: g.domain_owner,
                        baked: g.members.len(),
                        manual: e.doc.model.group_member_manually_edited(id),
                    })
            });
            update.selection = Some(SelectedStatus { key: skey, member });
        }
        (update.revisions.is_some() || update.selection.is_some()).then_some(update)
    }
}
impl State {
    pub fn revision_status(&self, e: &Editor) -> Option<&RevisionStatus> {
        self.revisions
            .as_ref()
            .filter(|r| r.key == (e.load_epoch, e.doc.model.revision()))
    }
    pub fn selected_member(&self, e: &Editor, id: EntityId) -> Option<&MemberStatus> {
        self.selected_group
            .as_ref()
            .filter(|q| q.key == (e.load_epoch, e.doc.model.revision(), Some(id)))
            .and_then(|q| q.member.as_ref())
    }
    pub fn active(&self) -> bool {
        self.draft.is_some() || self.package_picker
    }
    pub fn cancel(&mut self) {
        self.draft = None;
        self.package_picker = false;
        self.package_notice = None;
    }
    pub fn scene_view(&mut self) {
        self.view = LivingView::Scene;
    }
    pub fn prototype(&self) -> Option<&PlantSpecDraft> {
        match self.draft.as_ref()? {
            Draft::Spec(p) => Some(&p.draft),
            Draft::Group(g) => g.rows.get(g.selected).map(|r| r.plant.draft.as_ref()),
            _ => None,
        }
    }
    fn prototype_mut(&mut self) -> Result<&mut PlantSpecDraft, String> {
        match self.draft.as_mut().ok_or("Выберите растение")? {
            Draft::Spec(p) => Ok(Arc::make_mut(&mut p.draft)),
            Draft::Group(g) => Ok(Arc::make_mut(
                &mut g
                    .rows
                    .get_mut(g.selected)
                    .ok_or("Вид отсутствует")?
                    .plant
                    .draft,
            )),
            _ => Err("Выберите растение".into()),
        }
    }
    pub fn value(&self, f: Field) -> String {
        if f == Field::DesignYears {
            return self.design_years.to_string();
        }
        let n = |x: f64| x.to_string();
        let opt = |x: Option<f64>| x.map(|v| v.to_string()).unwrap_or_default();
        if let Some(Draft::Group(g)) = &self.draft {
            match f {
                Field::Spacing => return n(g.recipe.spacing_m),
                Field::Density => return n(g.recipe.density),
                Field::Seed => return g.recipe.seed.to_string(),
                Field::Rotation => return n(g.recipe.rotation_deg),
                Field::MaxSlope => return n(g.recipe.max_slope_percent),
                Field::Weight => return n(g.rows[g.selected].weight),
                Field::MinSpacing => return n(g.rows[g.selected].min_spacing),
                _ => {}
            }
        }
        if let Some(Draft::Light(l)) = &self.draft {
            return match f {
                Field::EmitterX => n(l.emitter[0]),
                Field::EmitterY => n(l.emitter[1]),
                Field::EmitterZ => n(l.emitter[2]),
                Field::Yaw => n(l.yaw),
                Field::Pitch => n(l.pitch),
                Field::Roll => n(l.roll),
                Field::Dimmer => n(l.dimmer),
                Field::Cct => opt(l.cct),
                Field::Power => opt(l.power),
                Field::Flux => opt(l.flux),
                Field::NearLimit => opt(l.near),
                _ => String::new(),
            };
        }
        if let Some(Draft::Study(g)) = &self.draft {
            return if f == Field::GridSpacing {
                n(g.spacing)
            } else {
                String::new()
            };
        }
        let Some(p) = self.prototype() else {
            return String::new();
        };
        let a = match &p.visual {
            PlantVisual::Procedural { recipe } => Some(recipe),
            _ => None,
        };
        let s = &p.plant;
        match f {
            Field::Species => s.species.clone(),
            Field::Cultivar => s.cultivar.clone().unwrap_or_default(),
            Field::Spec => s.specification.clone(),
            Field::PlantingHeight => n(s.planting_height_m),
            Field::PlantingCrown => n(s.planting_crown_m),
            Field::MatureHeight => n(s.mature_height_m),
            Field::MatureCrown => n(s.mature_crown_m),
            Field::GrowthYears => s.growth_years.to_string(),
            Field::AgeAtReference => n(p.age_at_reference_years),
            Field::PlantYaw => n(p.yaw_deg),
            Field::Rootball => opt(p.passport.profile.root_ball_diameter_cm),
            Field::Container => opt(p.passport.profile.container_litres),
            Field::StemCount => a.map(|a| a.stem_count.to_string()).unwrap_or_default(),
            Field::PrimaryBranches => a
                .map(|a| a.primary_branches.to_string())
                .unwrap_or_default(),
            Field::SecondaryBranches => a
                .map(|a| a.secondary_branches.to_string())
                .unwrap_or_default(),
            Field::BranchAngle => opt(a.map(|a| a.branch_angle_deg)),
            Field::ClearTrunk => opt(a.map(|a| a.clear_trunk_fraction)),
            Field::Taper => opt(a.map(|a| a.taper)),
            Field::Asymmetry => opt(a.map(|a| a.asymmetry)),
            Field::LeafSize => opt(a.map(|a| a.leaf_size_m)),
            Field::LeafDensity => opt(a.map(|a| a.leaf_density)),
            Field::ArchitectureSeed => a.map(|a| a.seed.to_string()).unwrap_or_default(),
            Field::LeafOn => p.phenology.leaf_on_start.to_string(),
            Field::LeafOnEnd => p.phenology.leaf_on_end.to_string(),
            Field::LeafFallEnd => p.phenology.leaf_off_end.to_string(),
            Field::Autumn => p.phenology.autumn_start.to_string(),
            Field::BloomStart => p
                .phenology
                .bloom_start
                .map(|v| v.to_string())
                .unwrap_or_default(),
            Field::BloomEnd => p
                .phenology
                .bloom_end
                .map(|v| v.to_string())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
    pub fn text(&mut self, f: Field, v: &str) -> Result<(), String> {
        let v = v.trim();
        let number = || {
            v.replace(',', ".")
                .parse::<f64>()
                .map_err(|_| "Введите число".to_string())
                .and_then(|x| {
                    if x.is_finite() {
                        Ok(x)
                    } else {
                        Err("Введите конечное число".into())
                    }
                })
        };
        let optional = || {
            if v.is_empty() {
                Ok(None)
            } else {
                number().map(Some)
            }
        };
        let integer = || {
            v.parse::<u16>()
                .map_err(|_| "Введите целое неотрицательное число".to_string())
        };
        let seed = || {
            v.parse::<u64>()
                .map_err(|_| "Введите целое семя".to_string())
        };
        if f == Field::DesignYears {
            let x = number()?;
            if !(0. ..=500.).contains(&x) {
                return Err("Возраст просмотра 0–500 лет".into());
            }
            self.design_years = x as f32;
            return Ok(());
        }
        if let Some(Draft::Group(g)) = &mut self.draft {
            match f {
                Field::Spacing => {
                    g.recipe.spacing_m = number()?;
                    return Ok(());
                }
                Field::Density => {
                    g.recipe.density = number()?;
                    return Ok(());
                }
                Field::Seed => {
                    g.recipe.seed = seed()?;
                    return Ok(());
                }
                Field::Rotation => {
                    g.recipe.rotation_deg = number()?;
                    return Ok(());
                }
                Field::MaxSlope => {
                    g.recipe.max_slope_percent = number()?;
                    return Ok(());
                }
                Field::Weight => {
                    g.rows[g.selected].weight = number()?;
                    return Ok(());
                }
                Field::MinSpacing => {
                    g.rows[g.selected].min_spacing = number()?;
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Some(Draft::Light(l)) = &mut self.draft {
            match f {
                Field::EmitterX => l.emitter[0] = number()?,
                Field::EmitterY => l.emitter[1] = number()?,
                Field::EmitterZ => l.emitter[2] = number()?,
                Field::Yaw => l.yaw = number()?,
                Field::Pitch => l.pitch = number()?,
                Field::Roll => l.roll = number()?,
                Field::Dimmer => l.dimmer = number()?,
                Field::Cct => l.cct = optional()?,
                Field::Power => l.power = optional()?,
                Field::Flux => l.flux = optional()?,
                Field::NearLimit => l.near = optional()?,
                _ => return Err("Неверное поле светильника".into()),
            };
            return Ok(());
        }
        if let Some(Draft::Study(g)) = &mut self.draft {
            if f == Field::GridSpacing {
                g.spacing = number()?;
                return Ok(());
            }
            return Err("Неверное поле расчёта".into());
        }
        let p = self.prototype_mut()?;
        match f {
            Field::Species => {
                if v.is_empty() {
                    return Err("Укажите вид".into());
                }
                p.plant.species = v.into()
            }
            Field::Cultivar => p.plant.cultivar = (!v.is_empty()).then(|| v.into()),
            Field::Spec => p.plant.specification = v.into(),
            Field::PlantingHeight => p.plant.planting_height_m = number()?,
            Field::PlantingCrown => p.plant.planting_crown_m = number()?,
            Field::MatureHeight => p.plant.mature_height_m = number()?,
            Field::MatureCrown => p.plant.mature_crown_m = number()?,
            Field::GrowthYears => p.plant.growth_years = integer()?,
            Field::AgeAtReference => p.age_at_reference_years = number()?,
            Field::PlantYaw => p.yaw_deg = number()?,
            Field::Rootball => p.passport.profile.root_ball_diameter_cm = optional()?,
            Field::Container => p.passport.profile.container_litres = optional()?,
            Field::LeafOn => p.phenology.leaf_on_start = integer()?,
            Field::LeafOnEnd => p.phenology.leaf_on_end = integer()?,
            Field::LeafFallEnd => p.phenology.leaf_off_end = integer()?,
            Field::Autumn => p.phenology.autumn_start = integer()?,
            Field::BloomStart => {
                p.phenology.bloom_start = if v.is_empty() { None } else { Some(integer()?) }
            }
            Field::BloomEnd => {
                p.phenology.bloom_end = if v.is_empty() { None } else { Some(integer()?) }
            }
            _ => {
                let PlantVisual::Procedural { recipe } = &mut p.visual else {
                    return Err("У импортированной модели фиксированная геометрия".into());
                };
                match f {
                    Field::StemCount => recipe.stem_count = integer()?,
                    Field::PrimaryBranches => recipe.primary_branches = integer()?,
                    Field::SecondaryBranches => recipe.secondary_branches = integer()?,
                    Field::BranchAngle => recipe.branch_angle_deg = number()?,
                    Field::ClearTrunk => recipe.clear_trunk_fraction = number()?,
                    Field::Taper => recipe.taper = number()?,
                    Field::Asymmetry => recipe.asymmetry = number()?,
                    Field::LeafSize => recipe.leaf_size_m = number()?,
                    Field::LeafDensity => recipe.leaf_density = number()?,
                    Field::ArchitectureSeed => recipe.seed = seed()?,
                    _ => return Err("Неверное поле растения".into()),
                }
            }
        }
        Ok(())
    }
    pub(super) fn prepare_job(&self, s: &Workspace) -> Result<Option<Job>, String> {
        let Some(draft) = &self.draft else {
            return Ok(None);
        };
        if self.package_picker {
            return Err("Завершите выбор пакета".into());
        }
        Ok(Some(Job {
            draft: draft.clone(),
            root: s.asset_library_root().map(|p| p.to_path_buf()),
        }))
    }
}
fn merge_declared<T: Clone + PartialEq>(effective: &mut T, frozen: &mut T, new: T) -> bool {
    let manually_changed = *effective != *frozen;
    if !manually_changed {
        *effective = new.clone();
    }
    *frozen = new;
    manually_changed
}
fn local(form: ArchitectureForm) -> PlantSpecDraft {
    let mut d = PlantSpecDraft::new_local(Point2::default());
    apply_form(&mut d, form);
    d
}
fn apply_form(d: &mut PlantSpecDraft, form: ArchitectureForm) {
    d.visual = PlantVisual::Procedural {
        recipe: ArchitectureRecipe::preset(form),
    };
    let (species, ph, pc, mh, mc, years, kind) = match form {
        ArchitectureForm::Broadleaf => (
            "Лиственное · условный вид",
            2.5,
            1.2,
            12.,
            5.,
            15,
            PhenologyKind::Deciduous,
        ),
        ArchitectureForm::Conifer => (
            "Хвойное · условный вид",
            1.8,
            1.,
            12.,
            4.,
            20,
            PhenologyKind::Evergreen,
        ),
        ArchitectureForm::Shrub => (
            "Кустарник · условный вид",
            0.5,
            0.5,
            1.8,
            2.,
            5,
            PhenologyKind::Deciduous,
        ),
        ArchitectureForm::Herbaceous => (
            "Травянистое · условный вид",
            0.2,
            0.2,
            0.7,
            0.5,
            3,
            PhenologyKind::Herbaceous,
        ),
    };
    d.plant.species = species.into();
    d.plant.planting_height_m = ph;
    d.plant.planting_crown_m = pc;
    d.plant.mature_height_m = mh;
    d.plant.mature_crown_m = mc;
    d.plant.growth_years = years;
    d.passport.profile.name = species.into();
    d.passport.profile.species = species.into();
    d.passport.profile.planting_height_m = ph;
    d.passport.profile.planting_crown_m = pc;
    d.passport.profile.mature_height_m = mh;
    d.passport.profile.mature_crown_m = mc;
    d.passport.profile.growth_years = years;
    d.passport.source = PassportSource::UserAssumption;
    d.phenology = PhenologyRecipe::preset(form);
    debug_assert_eq!(d.phenology.kind, kind);
    d.packages.clear();
}
fn recipe(pattern: PlacementPattern) -> PlantingRecipe {
    PlantingRecipe {
        pattern,
        origin: Point2::default(),
        rotation_deg: 0.,
        spacing_m: 4.,
        density: 1.,
        seed: 42,
        max_slope_percent: 35.,
        footprint_policy: FootprintPolicy::Planting,
        allow_group_crown_overlap: false,
    }
}
fn set_pick(s: &mut Workspace, p: Pick) {
    s.detail_author.pick = Some(detail::Pick::Living(p));
    s.detail_author.living.scene_view();
}
fn selected(s: &Workspace, e: &Editor) -> Result<EntityId, String> {
    s.scene_choice_record(e.doc.active)
        .ok_or("Выберите объект в 3D".into())
}
fn region(e: &Editor, id: EntityId) -> Option<EntityId> {
    e.doc
        .model
        .geometry_v2_view()?
        .region(id)
        .map(|r| r.object_id)
}
fn path(e: &Editor, id: EntityId) -> Option<EntityId> {
    e.doc
        .model
        .geometry_v2_view()?
        .path(id)
        .map(|p| p.object_id)
}
fn resolve(
    root: Option<&std::path::Path>,
    id: &AssetVersionIdentity,
) -> Result<Arc<ValidatedPackage>, String> {
    let root = root.ok_or("Папка библиотеки не задана")?;
    match PackageLibrary::at(root).resolve(id) {
        PackageResolution::Ready(p) => Ok(p),
        PackageResolution::Missing => Err("Точный пакет отсутствует".into()),
        PackageResolution::Invalid(e) => Err(e),
    }
}
fn resolve_plant(d: &mut PlantSpecDraft, root: Option<&std::path::Path>) -> Result<(), String> {
    let mut ids = vec![];
    if let PlantVisual::StaticPackage { identity } = &d.visual {
        ids.push(identity.clone())
    }
    if let PassportSource::Package { identity, .. } = &d.passport.source
        && !ids.contains(identity)
    {
        ids.push(identity.clone());
    }
    for id in ids {
        if !d.packages.iter().any(|p| p.identity() == &id) {
            d.packages.push(resolve(root, &id)?.as_ref().clone())
        }
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Job {
    draft: Draft,
    root: Option<PathBuf>,
}
#[derive(Clone, Debug)]
pub(in crate::spaces) enum Prepared {
    Plant(PreparedPlantEdit),
    Group(PreparedPlantingGroup),
    Light(PreparedLightEdit),
    Study(PreparedLightingStudy),
}
impl Prepared {
    pub fn base_revision(&self) -> u64 {
        match self {
            Self::Plant(p) => p.base_revision(),
            Self::Group(p) => p.base_revision(),
            Self::Light(p) => p.base_revision(),
            Self::Study(p) => p.base_revision(),
        }
    }
    pub fn preview_project(&self) -> &Project {
        match self {
            Self::Plant(p) => p.preview_project(),
            Self::Group(p) => p.preview_project(),
            Self::Light(p) => p.preview_project(),
            Self::Study(p) => p.preview_project(),
        }
    }
    pub fn can_apply(&self) -> bool {
        match self {
            Self::Group(p) => p.can_apply(),
            Self::Study(p) => p.can_apply(),
            _ => true,
        }
    }
    pub fn apply(&self, p: &mut Project) -> Result<EntityId, String> {
        match self {
            Self::Plant(q) => p.apply_plant_spec(q.clone()),
            Self::Group(q) => p.apply_planting_group(q.clone()),
            Self::Light(q) => p.apply_light_spec(q.clone()),
            Self::Study(q) => p.apply_lighting_study(q.clone()),
        }
        .map(|d| d.id)
        .map_err(|e| e.to_string())
    }
}
pub(super) fn execute(
    project: &Project,
    job: Job,
    cancel: &hardscape::CancelToken,
) -> Result<Prepared, String> {
    let limits = LivingLimits::default();
    let root = job.root.as_deref();
    match job.draft {
        Draft::Spec(p) => {
            let mut draft = p.draft.as_ref().clone();
            resolve_plant(&mut draft, root)?;
            project
                .prepare_plant_spec(
                    p.owner.ok_or("Нет выбранного растения")?,
                    draft,
                    limits,
                    cancel,
                )
                .map(Prepared::Plant)
                .map_err(|e| e.to_string())
        }
        Draft::Group(g) => {
            let mut species = vec![];
            for r in g.rows {
                let mut draft = r.plant.draft.as_ref().clone();
                resolve_plant(&mut draft, root)?;
                species.push(PlantGroupSpecies {
                    species_key: r.key,
                    weight: r.weight,
                    minimum_spacing_m: r.min_spacing,
                    draft,
                })
            }
            project
                .prepare_planting_group(
                    PlantGroupDraft {
                        domain_owner: g.domain.ok_or("Выберите область")?,
                        guide_owner: g.guide,
                        points: g.points,
                        recipe: g.recipe,
                        species,
                    },
                    limits,
                    cancel,
                )
                .map(Prepared::Group)
                .map_err(|e| e.to_string())
        }
        Draft::Light(l) => {
            let package = resolve(root, &l.identity)?;
            project
                .prepare_light_spec(
                    l.owner,
                    LightSpecDraft {
                        emitter_local_m: l.emitter,
                        yaw_deg: l.yaw,
                        pitch_deg: l.pitch,
                        roll_deg: l.roll,
                        enabled: l.enabled,
                        dimmer: l.dimmer,
                        cct_kelvin: l.cct,
                        declared_power_w: l.power,
                        declared_flux_lm: l.flux,
                        minimum_distance_m: l.near,
                        package: package.as_ref().clone(),
                    },
                )
                .map(Prepared::Light)
                .map_err(|e| e.to_string())
        }
        Draft::Study(g) => {
            let packages = g
                .lights
                .iter()
                .filter_map(|id| project.pinned_asset(*id))
                .filter_map(|pin| resolve(root, &pin.identity).ok())
                .map(|p| p.as_ref().clone())
                .collect();
            project
                .prepare_lighting_study(
                    LightingStudyDraft {
                        domain_owner: g.domain.ok_or("Выберите расчётную область")?,
                        light_ids: g.lights,
                        origin: g.origin,
                        spacing_m: g.spacing,
                        normal_mode: g.normal,
                        terrain_occlusion: g.terrain_occlusion,
                        packages,
                    },
                    limits,
                    cancel,
                )
                .map(Prepared::Study)
                .map_err(|e| e.to_string())
        }
    }
}

pub(in crate::spaces) fn dispatch(
    e: &mut Editor,
    s: &mut Workspace,
    edit: Edit,
) -> Result<(), String> {
    if e.doc.model.living_view().is_none() {
        return Err("Создайте копию для озеленения и освещения".into());
    }
    match edit {
        Edit::BeginSpec | Edit::BeginGroup(_) | Edit::BeginLight | Edit::BeginStudy
            if s.detail_operation_active() =>
        {
            return Err("Сначала завершите текущий черновик".into());
        }
        _ => {}
    }
    match edit {
        Edit::Day => {
            s.detail_environment.minutes = 14 * 60;
            return Ok(());
        }
        Edit::Night => {
            s.detail_environment.minutes = 23 * 60;
            return Ok(());
        }
        Edit::ViewScene => {
            s.detail_author.living.view = LivingView::Scene;
            return Ok(());
        }
        Edit::ViewLux => {
            if !e
                .doc
                .model
                .living_view()
                .is_some_and(|v| !v.studies.is_empty())
                && !matches!(&s.detail_author.candidate,Some(detail::PreviewCandidate::Living(p)) if matches!(p.as_ref(),Prepared::Study(_)))
            {
                return Err("Сначала рассчитайте прямой свет".into());
            }
            s.detail_author.living.view = LivingView::DirectLux;
            return Ok(());
        }
        _ => {}
    }
    let id = || selected(s, e); // read selected native owner before mutating the draft
    match edit {
        Edit::BeginSpec => {
            let owner = id()?;
            let draft = e
                .doc
                .model
                .plant_spec_draft(owner)
                .map_err(|e| e.to_string())?;
            s.detail_author.mode = Discipline::Planting;
            s.detail_author.living.draft = Some(Draft::Spec(PlantForm {
                owner: Some(owner),
                draft: Arc::new(draft),
            }));
            s.detail_author.living.scene_view();
            s.detail_author.page = 0;
        }
        Edit::BeginGroup(pattern) => {
            s.detail_author.mode = Discipline::Planting;
            s.detail_author.living.draft = Some(Draft::Group(Group {
                domain: None,
                guide: None,
                points: vec![],
                recipe: recipe(pattern),
                rows: vec![Row {
                    key: "species-1".into(),
                    weight: 1.,
                    min_spacing: 1.,
                    plant: PlantForm {
                        owner: None,
                        draft: Arc::new(local(ArchitectureForm::Broadleaf)),
                    },
                }],
                selected: 0,
                next_key: 2,
            }));
            set_pick(s, Pick::Domain);
            s.detail_author.page = 0;
        }
        Edit::BeginLight => {
            let owner = id()?;
            let pin = e
                .doc
                .model
                .pinned_asset(owner)
                .ok_or("Выберите закреплённый светильник")?;
            if pin.manifest.kind != AssetKind::Lamp {
                return Err("Выбран не светильник".into());
            }
            let height = match e.doc.model.record(owner) {
                Some(Artifact::DetailedAsset { asset }) => asset.height_m,
                _ => return Err("Нужен детальный объект".into()),
            };
            let old = e.doc.model.light_spec(owner);
            let form = Light {
                owner,
                identity: pin.identity.clone(),
                emitter: old.map_or([0., height, 0.], |q| q.emitter_local_m),
                yaw: old.map_or(0., |q| q.yaw_deg),
                pitch: old.map_or(0., |q| q.pitch_deg),
                roll: old.map_or(0., |q| q.roll_deg),
                enabled: old.is_some_and(|q| q.enabled),
                dimmer: old.map_or(1., |q| q.dimmer),
                cct: old.and_then(|q| q.cct_kelvin),
                power: old.and_then(|q| q.declared_power_w),
                flux: old.and_then(|q| q.declared_flux_lm),
                near: old.and_then(|q| q.minimum_distance_m),
            };
            s.detail_author.mode = Discipline::Lighting;
            s.detail_author.living.draft = Some(Draft::Light(form));
            s.detail_author.living.scene_view();
            s.detail_author.page = 0;
        }
        Edit::BeginStudy => {
            let owner = id()?;
            if e.doc.model.light_spec(owner).is_none() {
                return Err("Сначала настройте выбранный светильник".into());
            }
            s.detail_author.mode = Discipline::Lighting;
            s.detail_author.living.draft = Some(Draft::Study(Study {
                domain: None,
                lights: vec![owner],
                origin: Point2::default(),
                spacing: 2.,
                normal: ReceiverNormal::Horizontal,
                terrain_occlusion: false,
            }));
            set_pick(s, Pick::StudyDomain);
            s.detail_author.page = 0;
        }
        Edit::Pick(p) => {
            s.detail_author.invalidate();
            set_pick(s, p);
        }
        Edit::FinishPoints => {
            if !matches!(s.detail_author.living.draft,Some(Draft::Group(ref g)) if !g.points.is_empty())
            {
                return Err("Укажите хотя бы одну точку".into());
            }
            s.detail_author.pick = None;
        }
        Edit::OpenPackage => {
            if s.detail_author.living.prototype().is_none() {
                return Err("Выберите профиль растения".into());
            }
            s.detail_author.living.package_picker = true;
            asset_studio::dispatch(e, s, asset_studio::Edit::Open)?;
            s.asset_studio.filter = 4;
        }
        Edit::AssignPackage => {
            let package = s
                .asset_studio
                .candidate
                .as_ref()
                .ok_or("Выберите пакет растения")?
                .0
                .clone();
            if !s.asset_studio.registered || package.manifest().kind != AssetKind::Plant {
                return Err("Выберите проверенный пакет растения из библиотеки".into());
            }
            let static_model = package.manifest().model.is_some();
            if static_model && !s.asset_studio.ready() {
                return Err("Дождитесь фактического 3D предпросмотра модели".into());
            }
            s.detail_author.invalidate();
            let p = s.detail_author.living.prototype_mut()?;
            let m = package.manifest();
            p.passport.source = PassportSource::Package {
                identity: package.identity().clone(),
                user_supplemented: true,
            };
            p.passport.profile.name = m.name.clone();
            let mut kept = 0usize;
            if let Some(plant) = &m.plant {
                if let Some(species) = &plant.species {
                    kept += usize::from(merge_declared(
                        &mut p.plant.species,
                        &mut p.passport.profile.species,
                        species.clone(),
                    ));
                }
                if let Some(v) = plant.planting_height_m {
                    kept += usize::from(merge_declared(
                        &mut p.plant.planting_height_m,
                        &mut p.passport.profile.planting_height_m,
                        v,
                    ));
                }
                if let Some(v) = plant.mature_height_m {
                    kept += usize::from(merge_declared(
                        &mut p.plant.mature_height_m,
                        &mut p.passport.profile.mature_height_m,
                        v,
                    ));
                }
                if let Some(v) = plant.mature_crown_width_m {
                    kept += usize::from(merge_declared(
                        &mut p.plant.mature_crown_m,
                        &mut p.passport.profile.mature_crown_m,
                        v,
                    ));
                }
            }
            if static_model {
                p.visual = PlantVisual::StaticPackage {
                    identity: package.identity().clone(),
                };
            }
            let keep_visual = match &p.visual {
                PlantVisual::StaticPackage { identity } => Some(identity.clone()),
                _ => None,
            };
            p.packages.retain(|q| {
                keep_visual.as_ref() == Some(q.identity()) && q.identity() != package.identity()
            });
            p.packages.push(package.as_ref().clone());
            let notice = format!(
                "Паспорт выбран · сохранено ручных отличий: {kept}. {}",
                if static_model {
                    "Модель заменена в черновике."
                } else {
                    "Геометрия сохранена."
                }
            );
            s.detail_author.living.package_notice = Some(notice.clone());
            e.status = notice;
            s.detail_author.living.package_picker = false;
            s.asset_studio.cancel();
        }
        Edit::OpenLampLibrary => {
            if s.detail_operation_active() {
                return Err("Сначала завершите черновик".into());
            }
            asset_studio::dispatch(e, s, asset_studio::Edit::Open)?;
            s.asset_studio.filter = 2;
        }
        Edit::Day | Edit::Night | Edit::ViewScene | Edit::ViewLux => unreachable!(),
        _ => {
            s.detail_author.invalidate();
            let d = &mut s.detail_author.living;
            match edit {
                Edit::Form(form) => {
                    let group = matches!(d.draft, Some(Draft::Group(_)));
                    let p = d.prototype_mut()?;
                    if !matches!(p.visual, PlantVisual::Procedural { .. }) {
                        return Err("Импортированная модель имеет фиксированную геометрию".into());
                    }
                    if group && matches!(p.passport.source, PassportSource::UserAssumption) {
                        apply_form(p, form);
                    } else {
                        p.visual = PlantVisual::Procedural {
                            recipe: ArchitectureRecipe::preset(form),
                        };
                    }
                }
                Edit::Crown(crown) => {
                    let p = d.prototype_mut()?;
                    let PlantVisual::Procedural { recipe } = &mut p.visual else {
                        return Err("Форма доступна только процедурной модели".into());
                    };
                    recipe.crown = crown;
                }
                Edit::Phenology(kind) => {
                    let p = d.prototype_mut()?;
                    if !matches!(p.visual, PlantVisual::Procedural { .. }) {
                        return Err("Фенология доступна только процедурной модели".into());
                    }
                    p.phenology.kind = kind;
                }
                Edit::AddSpecies(form) => {
                    let Some(Draft::Group(g)) = &mut d.draft else {
                        return Err("Нет групповой посадки".into());
                    };
                    if g.rows.len() >= 8 {
                        return Err("До 8 видов в смеси".into());
                    }
                    let key = format!("species-{}", g.next_key);
                    g.next_key += 1;
                    g.rows.push(Row {
                        key,
                        weight: 1.,
                        min_spacing: 0.5,
                        plant: PlantForm {
                            owner: None,
                            draft: Arc::new(local(form)),
                        },
                    });
                    g.selected = g.rows.len() - 1;
                }
                Edit::SpeciesRow(i) => {
                    let Some(Draft::Group(g)) = &mut d.draft else {
                        return Err("Нет групповой посадки".into());
                    };
                    if i >= g.rows.len() {
                        return Err("Вид отсутствует".into());
                    }
                    g.selected = i;
                }
                Edit::RemoveSpecies => {
                    let Some(Draft::Group(g)) = &mut d.draft else {
                        return Err("Нет групповой посадки".into());
                    };
                    if g.rows.len() < 2 {
                        return Err("Оставьте один вид".into());
                    }
                    g.rows.remove(g.selected);
                    g.selected = g.selected.min(g.rows.len() - 1);
                }
                Edit::Footprint => {
                    let Some(Draft::Group(g)) = &mut d.draft else {
                        return Err("Нет групповой посадки".into());
                    };
                    g.recipe.footprint_policy =
                        if g.recipe.footprint_policy == FootprintPolicy::Planting {
                            FootprintPolicy::Mature
                        } else {
                            FootprintPolicy::Planting
                        };
                }
                Edit::Overlap => {
                    let Some(Draft::Group(g)) = &mut d.draft else {
                        return Err("Нет групповой посадки".into());
                    };
                    g.recipe.allow_group_crown_overlap = !g.recipe.allow_group_crown_overlap;
                }
                Edit::LightEnabled => {
                    let Some(Draft::Light(l)) = &mut d.draft else {
                        return Err("Нет светильника".into());
                    };
                    l.enabled = !l.enabled;
                }
                Edit::Normal => {
                    let Some(Draft::Study(g)) = &mut d.draft else {
                        return Err("Нет расчёта".into());
                    };
                    g.normal = if g.normal == ReceiverNormal::Horizontal {
                        ReceiverNormal::Terrain
                    } else {
                        ReceiverNormal::Horizontal
                    };
                }
                Edit::TerrainOcclusion => {
                    let Some(Draft::Study(g)) = &mut d.draft else {
                        return Err("Нет расчёта".into());
                    };
                    g.terrain_occlusion = !g.terrain_occlusion;
                }
                Edit::ResetStudyLights => {
                    let Some(Draft::Study(g)) = &mut d.draft else {
                        return Err("Нет расчёта".into());
                    };
                    g.lights.clear();
                    set_pick(s, Pick::StudyLight);
                }
                _ => unreachable!(),
            }
        }
    }
    if matches!(
        edit,
        Edit::BeginSpec | Edit::BeginGroup(_) | Edit::BeginLight | Edit::BeginStudy
    ) {
        s.inspector_scroll = 0.;
    }
    Ok(())
}

pub(in crate::spaces) fn pick_scene(
    s: &mut Workspace,
    e: &mut Editor,
    pick: Pick,
    candidates: Vec<EntityId>,
    world: Option<Point2>,
) -> Result<(), String> {
    let d = &mut s.detail_author;
    d.invalidate();
    match pick {
        Pick::Domain => {
            let id = candidates
                .into_iter()
                .find_map(|id| region(e, id))
                .ok_or("Выберите каноническую область")?;
            let Some(Draft::Group(g)) = &mut d.living.draft else {
                return Err("Нет групповой посадки".into());
            };
            g.domain = Some(id);
            g.guide = None;
            g.points.clear();
            g.recipe.origin = e
                .doc
                .model
                .geometry_v2_view()
                .and_then(|v| v.region(id))
                .and_then(|r| r.region.outer.first())
                .copied()
                .unwrap_or_default();
            d.pick = match g.recipe.pattern {
                PlacementPattern::Hedge => Some(detail::Pick::Living(Pick::Guide)),
                PlacementPattern::Single | PlacementPattern::Brush => {
                    Some(detail::Pick::Living(Pick::Point))
                }
                _ => None,
            };
        }
        Pick::Guide => {
            let id = candidates
                .into_iter()
                .find_map(|id| path(e, id))
                .ok_or("Выберите авторскую дорожку")?;
            let Some(Draft::Group(g)) = &mut d.living.draft else {
                return Err("Нет групповой посадки".into());
            };
            g.guide = Some(id);
            d.pick = None;
        }
        Pick::Point => {
            let p = world.ok_or("Выберите точку на поверхности")?;
            let Some(Draft::Group(g)) = &mut d.living.draft else {
                return Err("Нет групповой посадки".into());
            };
            let owner = g.domain.ok_or("Нет области посадки")?;
            if !e
                .doc
                .model
                .geometry_v2_view()
                .and_then(|v| v.region(owner))
                .is_some_and(|r| r.region.contains(p))
            {
                return Err("Точка должна быть внутри области посадки".into());
            }
            if g.recipe.pattern == PlacementPattern::Single {
                g.points = vec![p];
                g.recipe.origin = p;
                d.pick = None;
            } else {
                if g.points.len() >= 256 {
                    return Err("До 256 точек штриха".into());
                }
                g.points.push(p);
                d.pick = Some(detail::Pick::Living(Pick::Point));
            }
        }
        Pick::Origin => {
            let p = world.ok_or("Укажите начало раскладки")?;
            let Some(Draft::Group(g)) = &mut d.living.draft else {
                return Err("Нет групповой посадки".into());
            };
            g.recipe.origin = p;
            d.pick = None;
        }
        Pick::StudyDomain => {
            let id = candidates
                .into_iter()
                .find_map(|id| region(e, id))
                .ok_or("Выберите каноническую область")?;
            let Some(Draft::Study(g)) = &mut d.living.draft else {
                return Err("Нет расчёта освещения".into());
            };
            g.domain = Some(id);
            g.origin = e
                .doc
                .model
                .geometry_v2_view()
                .and_then(|v| v.region(id))
                .and_then(|r| r.region.outer.first())
                .copied()
                .unwrap_or_default();
            d.pick = None;
        }
        Pick::StudyLight => {
            let id = candidates
                .into_iter()
                .find(|id| e.doc.model.light_spec(*id).is_some())
                .ok_or("Выберите настроенный светильник")?;
            let Some(Draft::Study(g)) = &mut d.living.draft else {
                return Err("Нет расчёта освещения".into());
            };
            if !g.lights.contains(&id) {
                g.lights.push(id)
            }
            d.pick = None;
        }
    }
    if matches!(pick, Pick::Domain | Pick::StudyDomain) {
        // The exact role is held in the draft, not in ordinary selection.
        // An opaque selected-region highlight would obscure its new plants.
        s.choose(crate::spaces::Space::Detail, None);
    }
    e.status = "Источник выбран · проект не изменён".into();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spaces::{Space, document::Document};
    use project::geometry_v2::{GeometryCommand, MaterialRef, RegionDraft};
    fn editor() -> Editor {
        let mut doc = Document::new_v6().unwrap();
        doc.active = Space::Detail;
        Editor {
            doc,
            path: PathBuf::new(),
            status: String::new(),
            offset: 0,
            load_epoch: 1,
            native: true,
        }
    }
    #[test]
    fn source_package_defaults_merge_without_overwriting_manual_fields() {
        let mut effective = 3.;
        let mut passport = 2.;
        assert!(merge_declared(&mut effective, &mut passport, 5.));
        assert_eq!((effective, passport), (3., 5.));
        let mut effective = 2.;
        let mut passport = 2.;
        assert!(!merge_declared(&mut effective, &mut passport, 5.));
        assert_eq!((effective, passport), (5., 5.));
    }
    #[test]
    fn native_group_draft_roles_forms_and_session_age_do_not_write_project() {
        let mut e = editor();
        let revision = e.doc.model.revision();
        let domain = e
            .doc
            .model
            .commit_geometry(
                revision,
                GeometryCommand::CreateRegion(RegionDraft {
                    label: "Посадочная область".into(),
                    note: None,
                    tint: [40, 80, 40],
                    region: geometry::v2::Region2 {
                        outer: vec![
                            Point2::new(0., 0.),
                            Point2::new(20., 0.),
                            Point2::new(20., 20.),
                            Point2::new(0., 20.),
                        ],
                        holes: vec![],
                    },
                    material: MaterialRef::Conceptual {
                        name: "Озеленение".into(),
                    },
                }),
            )
            .unwrap()
            .id;
        let before = e.doc.model.to_json().unwrap();
        let mut s = Workspace::default();
        detail::dispatch(&mut e, &mut s, detail::Edit::Mode(Discipline::Planting)).unwrap();
        dispatch(&mut e, &mut s, Edit::BeginGroup(PlacementPattern::Single)).unwrap();
        assert_eq!(
            s.detail_author.pick,
            Some(detail::Pick::Living(Pick::Domain))
        );
        detail::pick_scene(&mut s, &mut e, vec![domain], None).unwrap();
        assert_eq!(
            s.detail_author.pick,
            Some(detail::Pick::Living(Pick::Point))
        );
        detail::pick_scene(&mut s, &mut e, vec![], Some(Point2::new(8., 8.))).unwrap();
        dispatch(&mut e, &mut s, Edit::Form(ArchitectureForm::Shrub)).unwrap();
        detail::text(&mut s, detail::Field::Living(Field::MatureHeight), "1.9").unwrap();
        detail::text(&mut s, detail::Field::Living(Field::DesignYears), "12").unwrap();
        let Some(Draft::Group(g)) = &s.detail_author.living.draft else {
            panic!("missing actual group draft")
        };
        assert_eq!(g.domain, Some(domain));
        assert_eq!(g.points, vec![Point2::new(8., 8.)]);
        let spec = &g.rows[0].plant.draft;
        assert!(
            matches!(&spec.visual,PlantVisual::Procedural{recipe} if recipe.form==ArchitectureForm::Shrub)
        );
        assert_eq!(spec.plant.mature_height_m, 1.9);
        assert_eq!(s.detail_author.living.design_years, 12.);
        assert_eq!(before, e.doc.model.to_json().unwrap());
        detail::dispatch(&mut e, &mut s, detail::Edit::Cancel).unwrap();
        assert!(!s.detail_operation_active());
    }
    #[test]
    fn pinned_light_native_draft_uses_real_package_identity_without_mutation() {
        let mut e = editor();
        let package = asset_format::validate_package(include_bytes!(
            "../../../../tests/p4/fixtures/qa-lamp.lta"
        ))
        .unwrap();
        let id = e
            .doc
            .model
            .place_package_asset(&package, Point2::new(3., 4.), 0., None, None)
            .unwrap()
            .id;
        let before = e.doc.model.to_json().unwrap();
        let mut s = Workspace::default();
        s.choose(Space::Detail, Some(super::super::Selection::Record(id)));
        detail::dispatch(&mut e, &mut s, detail::Edit::Mode(Discipline::Lighting)).unwrap();
        dispatch(&mut e, &mut s, Edit::BeginLight).unwrap();
        dispatch(&mut e, &mut s, Edit::LightEnabled).unwrap();
        detail::text(&mut s, detail::Field::Living(Field::Pitch), "22").unwrap();
        detail::text(&mut s, detail::Field::Living(Field::Dimmer), "0.8").unwrap();
        let Some(Draft::Light(l)) = &s.detail_author.living.draft else {
            panic!("missing lamp draft")
        };
        assert_eq!(&l.identity, package.identity());
        assert!(l.enabled);
        assert_eq!(l.pitch, 22.);
        assert_eq!(l.dimmer, 0.8);
        assert_eq!(l.near, None);
        assert_eq!(before, e.doc.model.to_json().unwrap());
    }
}
