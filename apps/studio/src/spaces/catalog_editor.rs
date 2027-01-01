//! Project-local catalogue editing. Reusable recipes are not placed objects.
//! Each explicit edit produces a new revision; applying a recipe is a separate undoable action.
use project::{
    Artifact, EntityId, Project,
    catalog::{
        CatalogBinding, CatalogLayer, CatalogSnapshot, CatalogSource, MaterialCatalogEntry,
        MaterialSelection, PavingCatalogEntry, PlantCatalogEntry,
    },
    planting::PlantType,
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    Plant,
    Material,
    Paving,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Plant => "Растения",
            Self::Material => "Материалы",
            Self::Paving => "Конструкции",
        }
    }
    pub fn matches(self, a: &Artifact) -> bool {
        matches!(
            (self, a),
            (Self::Plant, Artifact::PlantCatalog { .. })
                | (Self::Material, Artifact::MaterialCatalog { .. })
                | (Self::Paving, Artifact::PavingCatalog { .. })
        )
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct State {
    pub open: bool,
    pub kind: Kind,
    pub selected: Option<EntityId>,
    pub snapshot_object: Option<EntityId>,
    pub material_pick: Option<MaterialTarget>,
    pub material_start: usize,
    pub page: u8,
    pub start: usize,
    pub layer_start: usize,
}
impl State {
    pub fn prune(&mut self, p: &Project) {
        if self
            .snapshot_object
            .is_some_and(|id| p.catalog_binding(id).is_none())
        {
            self.snapshot_object = None;
        }
        if self
            .selected
            .is_some_and(|id| p.record(id).is_none_or(|a| !self.kind.matches(a)))
        {
            self.selected = None;
            self.material_pick = None;
            self.page = 0;
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Name,
    Species,
    Cultivar,
    Specification,
    Source,
    PlantHeight,
    PlantCrown,
    MatureHeight,
    MatureCrown,
    GrowthYears,
    RootBall,
    Container,
    Spacing,
    FormatX,
    FormatY,
    Joint,
    Thickness,
    LayerThickness(usize),
}
impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Название карточки",
            Self::Species => "Вид (ботаническое имя)",
            Self::Cultivar => "Сорт · необязательно",
            Self::Specification => "Спецификация",
            Self::Source => "Источник | дата (ГГГГ-ММ-ДД)",
            Self::PlantHeight => "Посадочная высота, м",
            Self::PlantCrown => "Посадочная крона, м",
            Self::MatureHeight => "Зрелая высота, м",
            Self::MatureCrown => "Зрелая крона, м",
            Self::GrowthYears => "Лет до зрелости",
            Self::RootBall => "Диаметр кома, см (необязательно)",
            Self::Container => "Контейнер, л (необязательно)",
            Self::Spacing => "Шаг посадки, м (необязательно)",
            Self::FormatX => "Формат X, мм",
            Self::FormatY => "Формат Y, мм",
            Self::Joint => "Шов, мм",
            Self::Thickness => "Толщина верха, мм",
            Self::LayerThickness(_) => "Толщина слоя, мм",
        }
    }
    pub fn optional(self) -> bool {
        matches!(
            self,
            Self::Cultivar | Self::Source | Self::RootBall | Self::Container | Self::Spacing
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MaterialTarget {
    Top,
    Layer(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    Open(Kind),
    Close,
    Tab(Kind),
    Select(EntityId),
    ShowSnapshot(EntityId),
    Back,
    Page(u8),
    ListStep(i32),
    LayerStep(i32),
    New,
    FromObject,
    Field(Field),
    CycleModel,
    CycleMaterialRenderer,
    CyclePavingKind,
    CyclePattern,
    PickMaterial(MaterialTarget),
    PickBack,
    PickStep(i32),
    PickExisting(EntityId),
    AddLayer,
    RemoveLayer(usize),
    Apply,
}
pub(super) fn entries(p: &Project, kind: Kind) -> Vec<(EntityId, &Artifact)> {
    p.records()
        .iter()
        .filter(|(_, a)| kind.matches(a))
        .map(|(id, a)| (*id, a))
        .collect()
}
pub(super) fn title(a: &Artifact) -> Option<(&str, u32)> {
    match a {
        Artifact::PlantCatalog { entry } => Some((&entry.profile.name, entry.revision)),
        Artifact::MaterialCatalog { entry } => Some((&entry.profile.name, entry.revision)),
        Artifact::PavingCatalog { entry } => Some((&entry.profile.name, entry.revision)),
        _ => None,
    }
}
pub(super) fn new_entry(kind: Kind) -> Artifact {
    match kind {
        Kind::Plant => Artifact::PlantCatalog {
            entry: PlantCatalogEntry::default(),
        },
        Kind::Material => Artifact::MaterialCatalog {
            entry: MaterialCatalogEntry::default(),
        },
        Kind::Paving => Artifact::PavingCatalog {
            entry: PavingCatalogEntry::default(),
        },
    }
}
pub(super) fn source_text(s: Option<&CatalogSource>) -> String {
    s.map(|v| format!("{} | {}", v.reference, v.date))
        .unwrap_or_default()
}
fn source_value(s: &str) -> Result<Option<CatalogSource>, String> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    let (reference, date) = s.split_once('|').unwrap_or((s, ""));
    Ok(Some(CatalogSource {
        reference: reference.trim().into(),
        date: date.trim().into(),
    }))
}
fn number(s: &str) -> Result<f64, String> {
    let v = s
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .map_err(|_| "Введите число в указанных единицах")?;
    if !v.is_finite() {
        return Err("Введите конечное число".into());
    }
    Ok(v)
}
fn optional_number(s: &str) -> Result<Option<f64>, String> {
    if s.trim().is_empty() {
        Ok(None)
    } else {
        number(s).map(Some)
    }
}
fn opt_num(v: Option<f64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}
pub(super) fn value(a: &Artifact, f: Field) -> Option<String> {
    let v = match a {
        Artifact::PlantCatalog { entry } => {
            let p = &entry.profile;
            match f {
                Field::Name => p.name.clone(),
                Field::Species => p.species.clone(),
                Field::Cultivar => p.cultivar.clone().unwrap_or_default(),
                Field::Specification => p.specification.clone(),
                Field::Source => source_text(p.source.as_ref()),
                Field::PlantHeight => p.planting_height_m.to_string(),
                Field::PlantCrown => p.planting_crown_m.to_string(),
                Field::MatureHeight => p.mature_height_m.to_string(),
                Field::MatureCrown => p.mature_crown_m.to_string(),
                Field::GrowthYears => p.growth_years.to_string(),
                Field::RootBall => opt_num(p.root_ball_diameter_cm),
                Field::Container => opt_num(p.container_litres),
                Field::Spacing => opt_num(p.spacing_m),
                _ => return None,
            }
        }
        Artifact::MaterialCatalog { entry } => {
            let p = &entry.profile;
            match f {
                Field::Name => p.name.clone(),
                Field::Specification => p.specification.clone(),
                Field::Source => source_text(p.source.as_ref()),
                _ => return None,
            }
        }
        Artifact::PavingCatalog { entry } => {
            let p = &entry.profile;
            match f {
                Field::Name => p.name.clone(),
                Field::Specification => p.specification.clone(),
                Field::Source => source_text(p.source.as_ref()),
                Field::FormatX => p.format_mm[0].to_string(),
                Field::FormatY => p.format_mm[1].to_string(),
                Field::Joint => p.joint_mm.to_string(),
                Field::Thickness => p.thickness_mm.to_string(),
                Field::LayerThickness(i) => p.layers.get(i)?.thickness_mm.to_string(),
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(v)
}
pub(super) fn set_field(a: &Artifact, f: Field, s: &str) -> Result<Artifact, String> {
    if s.trim().is_empty() && !f.optional() {
        return Err("Заполните обязательное поле".into());
    }
    let mut next = a.clone();
    match &mut next {
        Artifact::PlantCatalog { entry } => {
            let p = &mut entry.profile;
            match f {
                Field::Name => p.name = s.into(),
                Field::Species => p.species = s.into(),
                Field::Cultivar => p.cultivar = (!s.is_empty()).then(|| s.into()),
                Field::Specification => p.specification = s.into(),
                Field::Source => p.source = source_value(s)?,
                Field::PlantHeight => p.planting_height_m = number(s)?,
                Field::PlantCrown => p.planting_crown_m = number(s)?,
                Field::MatureHeight => p.mature_height_m = number(s)?,
                Field::MatureCrown => p.mature_crown_m = number(s)?,
                Field::GrowthYears => {
                    p.growth_years = s.parse().map_err(|_| "Введите целое число лет")?
                }
                Field::RootBall => p.root_ball_diameter_cm = optional_number(s)?,
                Field::Container => p.container_litres = optional_number(s)?,
                Field::Spacing => p.spacing_m = optional_number(s)?,
                _ => return Err("Поле отсутствует".into()),
            }
            entry.revision = entry.revision.checked_add(1).ok_or("Исчерпаны версии")?;
        }
        Artifact::MaterialCatalog { entry } => {
            let p = &mut entry.profile;
            match f {
                Field::Name => p.name = s.into(),
                Field::Specification => p.specification = s.into(),
                Field::Source => p.source = source_value(s)?,
                _ => return Err("Поле отсутствует".into()),
            }
            entry.revision = entry.revision.checked_add(1).ok_or("Исчерпаны версии")?;
        }
        Artifact::PavingCatalog { entry } => {
            let p = &mut entry.profile;
            match f {
                Field::Name => p.name = s.into(),
                Field::Specification => p.specification = s.into(),
                Field::Source => p.source = source_value(s)?,
                Field::FormatX => p.format_mm[0] = number(s)?,
                Field::FormatY => p.format_mm[1] = number(s)?,
                Field::Joint => p.joint_mm = number(s)?,
                Field::Thickness => p.thickness_mm = number(s)?,
                Field::LayerThickness(i) => {
                    p.layers.get_mut(i).ok_or("Слой не найден")?.thickness_mm = number(s)?
                }
                _ => return Err("Поле отсутствует".into()),
            }
            entry.revision = entry.revision.checked_add(1).ok_or("Исчерпаны версии")?;
        }
        _ => return Err("Карточка не найдена".into()),
    };
    validate_profile(&next)?;
    Ok(next)
}
fn validate_profile(item: &Artifact) -> Result<(), String> {
    match item {
        Artifact::PlantCatalog { entry } if !entry.profile.valid() => Err(
            "Проверьте положительные размеры, зрелые ≥ посадочных, 1–500 лет и дату источника"
                .into(),
        ),
        Artifact::MaterialCatalog { entry } if !entry.profile.valid() => {
            Err("Проверьте название, спецификацию и дату источника".into())
        }
        Artifact::PavingCatalog { entry } if !entry.profile.valid() => Err(
            "Проверьте положительный формат, допустимый шов, толщины слоёв и дату источника".into(),
        ),
        _ => Ok(()),
    }
}
pub(super) const MATERIAL_KEYS: &[&str] = &[
    "Stone pavers",
    "Granite pavers",
    "Clay brick",
    "Granite slab",
    "Concrete slab",
    "Sandstone slab",
    "Gravel",
    "Sand",
    "Crushed stone",
    "Timber deck",
    "Thermowood",
    "Wood composite",
    "Bedding",
    "Gravel base",
    "Concrete base",
    "Drainage aggregate",
    "Subbase",
];
pub(super) fn model_label(key: &str) -> &str {
    PlantType::ALL
        .into_iter()
        .find(|t| t.model() == key)
        .map_or("Условная модель", |t| t.label())
}
fn cycle<T: Copy + PartialEq>(items: &[T], current: T) -> T {
    items[(items
        .iter()
        .position(|v| *v == current)
        .map_or(0, |i| i + 1))
        % items.len()]
}
pub(super) fn assign_material(
    a: &Artifact,
    target: MaterialTarget,
    p: &Project,
    id: EntityId,
) -> Result<Artifact, String> {
    let Artifact::PavingCatalog { entry } = a else {
        return Err("Выберите конструкцию".into());
    };
    let mut entry = entry.clone();
    let selection = p.material_selection(id).ok_or("Материал не найден")?;
    match target {
        MaterialTarget::Top => entry.profile.material = selection,
        MaterialTarget::Layer(i) => {
            entry
                .profile
                .layers
                .get_mut(i)
                .ok_or("Слой не найден")?
                .material = selection;
        }
    }
    entry.revision = entry.revision.checked_add(1).ok_or("Исчерпаны версии")?;
    Ok(Artifact::PavingCatalog { entry })
}
pub(super) fn mutate(a: &Artifact, edit: Edit) -> Result<Artifact, String> {
    let mut next = a.clone();
    match &mut next {
        Artifact::PlantCatalog { entry } => {
            if edit != Edit::CycleModel {
                return Err("Действие недоступно".into());
            }
            let current = PlantType::ALL
                .into_iter()
                .find(|t| t.model() == entry.profile.model_key)
                .unwrap_or_default();
            entry.profile.model_key = cycle(&PlantType::ALL, current).model().into();
            entry.revision = entry.revision.checked_add(1).ok_or("Исчерпаны версии")?;
        }
        Artifact::MaterialCatalog { entry } => {
            if edit != Edit::CycleMaterialRenderer {
                return Err("Действие недоступно".into());
            }
            entry.profile.renderer_key =
                cycle(MATERIAL_KEYS, entry.profile.renderer_key.as_str()).into();
            entry.revision = entry.revision.checked_add(1).ok_or("Исчерпаны версии")?;
        }
        Artifact::PavingCatalog { entry } => {
            let v = &mut entry.profile;
            match edit {
                Edit::CyclePavingKind => {
                    v.kind = cycle(&super::paving_edit::kinds(), v.kind);
                    v.pattern = match v.kind {
                        project::PavingKind::UnitPaving | project::PavingKind::Slab => {
                            "Running bond"
                        }
                        project::PavingKind::LooseAggregate => "Loose scatter",
                        project::PavingKind::Deck => "Parallel boards",
                    }
                    .into();
                }
                Edit::CyclePattern => {
                    let list = match v.kind {
                        project::PavingKind::UnitPaving | project::PavingKind::Slab => {
                            &["Running bond", "Stacked bond"][..]
                        }
                        project::PavingKind::LooseAggregate => &["Loose scatter"][..],
                        project::PavingKind::Deck => &["Parallel boards"][..],
                    };
                    v.pattern = cycle(list, v.pattern.as_str()).into();
                }
                Edit::AddLayer => {
                    if v.layers.len() >= 12 {
                        return Err("Максимум 12 слоёв".into());
                    }
                    let material = v
                        .layers
                        .last()
                        .map(|l| l.material.clone())
                        .unwrap_or_else(|| v.material.clone());
                    v.layers.push(CatalogLayer {
                        material,
                        thickness_mm: 100.,
                    });
                }
                Edit::RemoveLayer(i) => {
                    if v.layers.len() <= 1 || i >= v.layers.len() {
                        return Err("Оставьте хотя бы один слой основания".into());
                    }
                    v.layers.remove(i);
                }
                _ => return Err("Действие недоступно".into()),
            }
            entry.revision = entry.revision.checked_add(1).ok_or("Исчерпаны версии")?;
        }
        _ => return Err("Карточка не найдена".into()),
    };
    validate_profile(&next)?;
    Ok(next)
}
pub(super) fn copy_from_object(p: &Project, id: EntityId) -> Result<Artifact, String> {
    let binding = p.catalog_binding(id);
    match p.record(id) {
        Some(Artifact::Plant { plant }) => {
            let mut entry = match binding.map(|b| &b.snapshot) {
                Some(CatalogSnapshot::Plant { entry }) => entry.clone(),
                _ => PlantCatalogEntry::default(),
            };
            entry.revision = 1;
            let v = &mut entry.profile;
            v.name = format!("{} · копия", plant.species);
            v.species = plant.species.clone();
            v.cultivar = plant.cultivar.clone();
            v.model_key = plant.model_key.clone();
            v.planting_height_m = plant.planting_height_m;
            v.planting_crown_m = plant.planting_crown_m;
            v.mature_height_m = plant.mature_height_m;
            v.mature_crown_m = plant.mature_crown_m;
            v.growth_years = plant.growth_years;
            v.specification = plant.specification.clone();
            v.source = None;
            Ok(Artifact::PlantCatalog { entry })
        }
        Some(Artifact::Paving { paving }) => {
            let mut entry = match binding.map(|b| &b.snapshot) {
                Some(CatalogSnapshot::Paving { entry }) => entry.clone(),
                _ => PavingCatalogEntry::default(),
            };
            entry.revision = 1;
            let v = &mut entry.profile;
            if binding.is_none() {
                v.joint_mm = 0.;
            }
            v.name = format!("{} · копия", paving.material);
            v.kind = paving.kind;
            v.format_mm = paving.format_mm;
            v.pattern = paving.pattern.clone();
            v.thickness_mm = paving.thickness_mm;
            v.specification = paving.specification.clone();
            v.source = None;
            let material = |name: &str| MaterialSelection {
                catalog_id: None,
                catalog_revision: None,
                specification: None,
                source: None,
                name: name.into(),
                renderer_key: name.into(),
            };
            if v.material.renderer_key != paving.material {
                v.material = material(&paving.material);
            }
            let same_layer_count = v.layers.len() == paving.layers.len();
            v.layers = paving
                .layers
                .iter()
                .enumerate()
                .map(|(i, l)| CatalogLayer {
                    material: v
                        .layers
                        .get(i)
                        .filter(|old| same_layer_count && old.material.renderer_key == l.material)
                        .map(|old| old.material.clone())
                        .unwrap_or_else(|| material(&l.material)),
                    thickness_mm: l.thickness_mm,
                })
                .collect();
            Ok(Artifact::PavingCatalog { entry })
        }
        _ => Err("Выберите детальный объект".into()),
    }
}
pub(super) fn binding_title(b: &CatalogBinding) -> (&str, u32) {
    match &b.snapshot {
        CatalogSnapshot::Plant { entry } => (&entry.profile.name, entry.revision),
        CatalogSnapshot::Paving { entry } => (&entry.profile.name, entry.revision),
    }
}
