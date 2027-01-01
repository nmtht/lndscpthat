//! Searchable, extensible project-local library. Starter profiles are explicitly
//! illustrative. Actual objects and catalog snapshots remain separate records.
use super::{
    Editor, Space, catalog_editor,
    visual::{self, Action, Selection, TextKind, Tool},
};
use bevy::prelude::Vec2;
use geometry::{Point2, Shape};
use project::{
    Artifact, AssetProfile, Command, ConceptKind, ConceptSymbol, EntityId, PavingCatalogEntry,
    PavingKind, PavingProfile, PlantCatalogEntry, PlantProfile, Project, planting::PlantType,
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Category {
    #[default]
    Plants,
    Surfaces,
    Maf,
}
impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Plants => "Растения",
            Self::Surfaces => "Покрытия",
            Self::Maf => "МАФ",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Plant(PlantType),
    Paving(u8),
    Maf(u8),
    Catalog(EntityId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Thumb {
    Birch,
    Spruce,
    Shrub,
    Fern,
    Stone,
    Slab,
    Gravel,
    Deck,
    Bench,
    Lighting,
    Planter,
    Box,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Name,
    Description,
    Specification,
    Model,
    Width,
    Depth,
    Height,
    Manufacturer,
    Sku,
    Source,
    License,
    Version,
    AssetRef,
}
impl Field {
    pub const ALL: [Self; 13] = [
        Self::Name,
        Self::Description,
        Self::Specification,
        Self::Model,
        Self::Width,
        Self::Depth,
        Self::Height,
        Self::Manufacturer,
        Self::Sku,
        Self::Source,
        Self::License,
        Self::Version,
        Self::AssetRef,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Название",
            Self::Description => "Описание",
            Self::Specification => "Спецификация",
            Self::Model => "Ключ модели",
            Self::Width => "Ширина, м",
            Self::Depth => "Глубина, м",
            Self::Height => "Высота, м",
            Self::Manufacturer => "Производитель",
            Self::Sku => "Артикул",
            Self::Source => "URL источника",
            Self::License => "Лицензия",
            Self::Version => "Версия изделия",
            Self::AssetRef => "Ссылка на ассет",
        }
    }
    pub fn optional(self) -> bool {
        matches!(
            self,
            Self::Manufacturer
                | Self::Sku
                | Self::Source
                | Self::License
                | Self::Version
                | Self::AssetRef
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    Open,
    Close,
    Category(Category),
    Search,
    Choose(Choice),
    AddBuiltin,
    Arm,
    Disarm,
    ApplySelected,
    DetailSelected,
    CardDetails,
    Back,
    Field(Field),
    Rotate(EntityId, i8),
    InstanceSize(EntityId, u8),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct State {
    pub open: bool,
    pub category: Category,
    pub query: String,
    pub selected: Option<Choice>,
    pub armed: Option<EntityId>,
    pub edit_card: bool,
}
impl State {
    pub fn prune(&mut self, p: &Project) {
        if self
            .selected
            .is_some_and(|v| matches!(v,Choice::Catalog(id) if p.record(id).is_none()))
        {
            self.selected = None;
            self.edit_card = false;
        }
        if self.armed.is_some_and(|id| p.record(id).is_none()) {
            self.armed = None;
        }
    }
    pub fn card(&self) -> Option<EntityId> {
        if let Some(Choice::Catalog(id)) = self.selected {
            Some(id)
        } else {
            None
        }
    }
    pub fn close(&mut self) {
        self.open = false;
        self.armed = None;
        self.edit_card = false;
    }
}
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub choice: Choice,
    pub title: String,
    pub subtitle: String,
    pub thumb: Thumb,
    pub builtin: bool,
}
fn plant_thumb(key: &str) -> Thumb {
    match key {
        "grove/birch/procedural" => Thumb::Birch,
        "grove/spruce/procedural" => Thumb::Spruce,
        "grove/shrub/procedural" => Thumb::Shrub,
        "grove/fern/scanned" => Thumb::Fern,
        _ => Thumb::Box,
    }
}
fn paving_thumb(kind: PavingKind) -> Thumb {
    match kind {
        PavingKind::UnitPaving => Thumb::Stone,
        PavingKind::Slab => Thumb::Slab,
        PavingKind::LooseAggregate => Thumb::Gravel,
        PavingKind::Deck => Thumb::Deck,
    }
}
fn maf_thumb(key: &str) -> Thumb {
    match key {
        "generic/bench" => Thumb::Bench,
        "generic/lighting" => Thumb::Lighting,
        "generic/planter" => Thumb::Planter,
        _ => Thumb::Box,
    }
}
pub(super) fn builtin_plant(plant: PlantType) -> PlantProfile {
    let d = plant.detail(1, geometry::Point2::default());
    PlantProfile {
        name: format!("Пример · {}", plant.label()),
        species: d.species,
        cultivar: d.cultivar,
        model_key: d.model_key,
        planting_height_m: d.planting_height_m,
        planting_crown_m: d.planting_crown_m,
        mature_height_m: d.mature_height_m,
        mature_crown_m: d.mature_crown_m,
        growth_years: d.growth_years,
        root_ball_diameter_cm: None,
        container_litres: None,
        spacing_m: None,
        specification: d.specification,
        source: None,
    }
}
pub(super) fn builtin_paving(index: u8) -> Option<PavingProfile> {
    let mut p = PavingProfile::default();
    match index {
        0 => {}
        1 => {
            p.name = "Пример · плиты".into();
            p.kind = PavingKind::Slab;
            p.material.name = "Условная плита".into();
            p.material.renderer_key = "Concrete slab".into();
            p.format_mm = [600., 400.];
            p.thickness_mm = 70.;
            p.pattern = "Stacked bond".into();
        }
        2 => {
            p.name = "Пример · гравий".into();
            p.kind = PavingKind::LooseAggregate;
            p.material.name = "Условный гравий".into();
            p.material.renderer_key = "Gravel".into();
            p.format_mm = [20., 20.];
            p.joint_mm = 0.;
            p.thickness_mm = 50.;
            p.pattern = "Loose scatter".into();
        }
        3 => {
            p.name = "Пример · настил".into();
            p.kind = PavingKind::Deck;
            p.material.name = "Условная доска".into();
            p.material.renderer_key = "Timber deck".into();
            p.format_mm = [140., 2400.];
            p.joint_mm = 4.;
            p.thickness_mm = 30.;
            p.pattern = "Parallel boards".into();
        }
        _ => return None,
    }
    Some(p)
}
pub(super) fn builtin_maf(i: u8) -> Option<AssetProfile> {
    AssetProfile::builtins().get(i as usize).cloned()
}
pub(super) fn row(p: &Project, c: Choice) -> Option<Row> {
    let (title, subtitle, thumb, builtin) = match c {
        Choice::Plant(t) => {
            let p = builtin_plant(t);
            (
                p.name,
                format!("Условный вид · {:.1} м", p.mature_height_m),
                plant_thumb(&p.model_key),
                true,
            )
        }
        Choice::Paving(i) => {
            let p = builtin_paving(i)?;
            (
                p.name,
                format!("Условная конструкция · {:.0} мм", p.thickness_mm),
                paving_thumb(p.kind),
                true,
            )
        }
        Choice::Maf(i) => {
            let p = builtin_maf(i)?;
            (
                p.name,
                format!("Условный МАФ · {:.1} × {:.1} м", p.width_m, p.depth_m),
                maf_thumb(&p.model_key),
                true,
            )
        }
        Choice::Catalog(id) => match p.record(id)? {
            Artifact::PlantCatalog { entry } => (
                entry.profile.name.clone(),
                format!("{} · v{}", entry.profile.species, entry.revision),
                plant_thumb(&entry.profile.model_key),
                false,
            ),
            Artifact::PavingCatalog { entry } => (
                entry.profile.name.clone(),
                format!("{} · v{}", entry.profile.material.name, entry.revision),
                paving_thumb(entry.profile.kind),
                false,
            ),
            Artifact::MaterialCatalog { entry } => (
                entry.profile.name.clone(),
                format!("Материал · v{}", entry.revision),
                Thumb::Stone,
                false,
            ),
            Artifact::AssetCatalog { entry } => (
                entry.profile.name.clone(),
                format!(
                    "{} · v{}",
                    entry.profile.category.label_ru(),
                    entry.revision
                ),
                maf_thumb(&entry.profile.model_key),
                false,
            ),
            _ => return None,
        },
    };
    Some(Row {
        choice: c,
        title,
        subtitle,
        thumb,
        builtin,
    })
}
pub(super) fn rows(p: &Project, s: &State) -> Vec<Row> {
    let mut rows = Vec::new();
    for (id, a) in p.records() {
        if matches!(
            (s.category, a),
            (Category::Plants, Artifact::PlantCatalog { .. })
                | (
                    Category::Surfaces,
                    Artifact::PavingCatalog { .. } | Artifact::MaterialCatalog { .. }
                )
                | (Category::Maf, Artifact::AssetCatalog { .. })
        ) && let Some(r) = row(p, Choice::Catalog(*id))
        {
            rows.push(r);
        }
    }
    let choices: Vec<Choice> = match s.category {
        Category::Plants => PlantType::ALL.into_iter().map(Choice::Plant).collect(),
        Category::Surfaces => (0..4).map(Choice::Paving).collect(),
        Category::Maf => (0..3).map(Choice::Maf).collect(),
    };
    rows.extend(choices.into_iter().filter_map(|c| row(p, c)));
    let q = s.query.trim().to_lowercase();
    if !q.is_empty() {
        rows.retain(|r| {
            if format!("{} {}", r.title, r.subtitle)
                .to_lowercase()
                .contains(&q)
            {
                return true;
            }
            let Choice::Catalog(id) = r.choice else {
                return false;
            };
            match p.record(id) {
                Some(Artifact::AssetCatalog { entry }) => {
                    let profile = &entry.profile;
                    [
                        profile.manufacturer.as_deref(),
                        profile.product_sku.as_deref(),
                        Some(profile.description.as_str()),
                        Some(profile.specification.as_str()),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|text| text.to_lowercase().contains(&q))
                }
                Some(Artifact::PlantCatalog { entry }) => entry
                    .profile
                    .cultivar
                    .as_ref()
                    .is_some_and(|value| value.to_lowercase().contains(&q)),
                Some(Artifact::PavingCatalog { entry }) => {
                    entry.profile.specification.to_lowercase().contains(&q)
                }
                Some(Artifact::MaterialCatalog { entry }) => {
                    entry.profile.specification.to_lowercase().contains(&q)
                }
                _ => false,
            }
        })
    }
    rows
}
pub(super) fn create_builtin(p: &mut Project, c: Choice) -> Result<EntityId, String> {
    let item = match c {
        Choice::Plant(t) => {
            let profile = builtin_plant(t);
            if let Some(id) = p.records().iter().find_map(|(id, a)| {
                matches!(a,Artifact::PlantCatalog{entry}if entry.profile==profile).then_some(*id)
            }) {
                return Ok(id);
            }
            Artifact::PlantCatalog {
                entry: PlantCatalogEntry {
                    revision: 1,
                    profile,
                },
            }
        }
        Choice::Paving(i) => {
            let profile = builtin_paving(i).ok_or("Неизвестная конструкция")?;
            if let Some(id) = p.records().iter().find_map(|(id, a)| {
                matches!(a,Artifact::PavingCatalog{entry}if entry.profile==profile).then_some(*id)
            }) {
                return Ok(id);
            }
            Artifact::PavingCatalog {
                entry: PavingCatalogEntry {
                    revision: 1,
                    profile,
                },
            }
        }
        Choice::Maf(i) => {
            let profile = builtin_maf(i).ok_or("Неизвестный МАФ")?;
            if let Some(id) = p.records().iter().find_map(|(id, a)| {
                matches!(a,Artifact::AssetCatalog{entry}if entry.profile==profile).then_some(*id)
            }) {
                return Ok(id);
            }
            return p
                .create_asset_catalog(profile)
                .map(|d| d.id)
                .map_err(|e| e.to_string());
        }
        Choice::Catalog(id) => {
            if matches!(
                p.record(id),
                Some(
                    Artifact::PlantCatalog { .. }
                        | Artifact::PavingCatalog { .. }
                        | Artifact::MaterialCatalog { .. }
                        | Artifact::AssetCatalog { .. }
                )
            ) {
                return Ok(id);
            }
            return Err("Карточка проекта не найдена".into());
        }
    };
    p.execute(project::Command::Append(item))
        .map(|d| d.id)
        .map_err(|e| e.to_string())
}
pub(super) fn plant_kind(profile: &PlantProfile) -> ConceptKind {
    match plant_thumb(&profile.model_key) {
        Thumb::Birch | Thumb::Spruce => ConceptKind::Tree,
        Thumb::Shrub | Thumb::Fern => ConceptKind::Shrub,
        _ => ConceptKind::PlantingMass,
    }
}
pub(super) fn asset_field(p: &AssetProfile, f: Field) -> String {
    match f {
        Field::Name => p.name.clone(),
        Field::Description => p.description.clone(),
        Field::Specification => p.specification.clone(),
        Field::Model => p.model_key.clone(),
        Field::Width => p.width_m.to_string(),
        Field::Depth => p.depth_m.to_string(),
        Field::Height => p.height_m.to_string(),
        Field::Manufacturer => p.manufacturer.clone().unwrap_or_default(),
        Field::Sku => p.product_sku.clone().unwrap_or_default(),
        Field::Source => p.source_url.clone().unwrap_or_default(),
        Field::License => p.license.clone().unwrap_or_default(),
        Field::Version => p.version.clone().unwrap_or_default(),
        Field::AssetRef => p.asset_reference.clone().unwrap_or_default(),
    }
}
pub(super) fn set_asset_field(
    p: &AssetProfile,
    f: Field,
    text: &str,
) -> Result<AssetProfile, String> {
    let mut p = p.clone();
    let text = text.trim();
    let v = || {
        let value = if text.chars().any(char::is_alphabetic) {
            text.to_owned()
        } else {
            format!("{text} м")
        };
        super::paving_edit::parse_mm(&value).map(|n| n / 1000.)
    };
    let opt = || (!text.is_empty()).then(|| text.to_owned());
    match f {
        Field::Name => p.name = text.into(),
        Field::Description => p.description = text.into(),
        Field::Specification => p.specification = text.into(),
        Field::Model => p.model_key = text.into(),
        Field::Width => p.width_m = v()?,
        Field::Depth => p.depth_m = v()?,
        Field::Height => p.height_m = v()?,
        Field::Manufacturer => p.manufacturer = opt(),
        Field::Sku => p.product_sku = opt(),
        Field::Source => p.source_url = opt(),
        Field::License => p.license = opt(),
        Field::Version => p.version = opt(),
        Field::AssetRef => p.asset_reference = opt(),
    }
    if p.valid() {
        Ok(p)
    } else {
        Err("Проверьте размер 0,01–100 м, название, ключ, спецификацию и URL источника".into())
    }
}
pub(super) fn surface_visual(a: &Artifact) -> Option<([u8; 3], String)> {
    let key = match a {
        Artifact::PavingCatalog { entry } => entry.profile.material.renderer_key.as_str(),
        Artifact::MaterialCatalog { entry } => entry.profile.renderer_key.as_str(),
        _ => return None,
    };
    let (tint, sketch) = match key {
        "Gravel" | "Crushed stone" => ([154, 148, 122], "sketch:meadow"),
        "Timber" | "Timber deck" | "Thermowood" => ([151, 111, 78], "sketch:hatch"),
        "Clay brick" => ([155, 91, 70], "sketch:mosaic"),
        _ => ([164, 158, 142], "sketch:mosaic"),
    };
    Some((tint, sketch.into()))
}

fn category_for(a: &Artifact) -> Option<Category> {
    match a {
        Artifact::PlantCatalog { .. } | Artifact::Symbol { .. } | Artifact::Plant { .. } => {
            Some(Category::Plants)
        }
        Artifact::MaterialCatalog { .. }
        | Artifact::PavingCatalog { .. }
        | Artifact::Surface { .. }
        | Artifact::Paving { .. } => Some(Category::Surfaces),
        Artifact::AssetCatalog { .. }
        | Artifact::ConceptAsset { .. }
        | Artifact::DetailedAsset { .. } => Some(Category::Maf),
        _ => None,
    }
}
fn category(p: &Project, c: Choice) -> Option<Category> {
    match c {
        Choice::Plant(_) => Some(Category::Plants),
        Choice::Paving(_) => Some(Category::Surfaces),
        Choice::Maf(_) => Some(Category::Maf),
        Choice::Catalog(id) => category_for(p.record(id)?),
    }
}
fn project_error(err: project::ProjectError) -> String {
    eprintln!("Asset operation rejected: {err}");
    "Изменение не выполнено: проверьте параметры и связи объекта".into()
}
fn changed(e: &mut Editor, s: &mut visual::State, status: impl Into<String>) {
    s.confirm_reload = false;
    s.prune(&e.doc.model);
    e.status = status.into();
}
fn chosen(s: &visual::State) -> Result<Choice, String> {
    s.library
        .selected
        .ok_or_else(|| "Выберите карточку библиотеки".into())
}
fn resolve(e: &mut Editor, s: &mut visual::State, c: Choice) -> Result<(EntityId, bool), String> {
    let token = e.doc.model.history_token();
    let id = create_builtin(&mut e.doc.model, c)?;
    let created = token != e.doc.model.history_token();
    s.library.selected = Some(Choice::Catalog(id));
    s.library.edit_card = false;
    s.confirm_reload = false;
    Ok((id, created))
}
fn selected(e: &Editor, s: &visual::State) -> Result<EntityId, String> {
    s.choice_record(e.doc.active)
        .ok_or_else(|| "Выберите объект в сцене".into())
}
fn exit_modes(s: &mut visual::State) -> Result<(), String> {
    if s.drawing || !s.draft.is_empty() || !s.brush_preview.is_empty() {
        return Err("Сначала завершите или отмените текущий эскиз".into());
    }
    if s.editing.is_some() {
        return Err("Сначала примените или отмените поле ввода".into());
    }
    s.tool = Tool::Pick;
    s.clear_drag();
    s.contour_grip = None;
    s.group_mode = false;
    s.catalog.open = false;
    s.design.open = false;
    s.guided.open = false;
    s.guided.resume = None;
    s.guided.cancel_job();
    s.inspector_collapsed = false;
    s.inspector_scroll = 0.;
    Ok(())
}

fn terrain_points(p: &Project, points: &[Point2]) -> Result<(), String> {
    if points.iter().any(|at| !at.finite()) {
        return Err("Некорректная координата".into());
    }
    if let Some(site) = p.site() {
        let tin = site.terrain.build().map_err(|x| {
            format!(
                "Рельеф недоступен: {}",
                super::contour_edit::terrain_reason(x)
            )
        })?;
        if points.iter().any(|&at| tin.sample(at).is_none()) {
            return Err("Объект находится за пределами поверхности рельефа".into());
        }
    }
    Ok(())
}
fn footprint(at: Point2, yaw_deg: f64, w: f64, d: f64) -> [Point2; 4] {
    let (sin, cos) = yaw_deg.to_radians().sin_cos();
    [
        (-w / 2., -d / 2.),
        (w / 2., -d / 2.),
        (w / 2., d / 2.),
        (-w / 2., d / 2.),
    ]
    .map(|(x, y)| at.offset(x * cos - y * sin, x * sin + y * cos))
}
fn instance_pose(model: &Project, id: EntityId) -> Option<(Point2, f64, [f64; 3], bool)> {
    match model.record(id)? {
        Artifact::ConceptAsset { asset } => Some((
            asset.position,
            asset.yaw_deg,
            [asset.width_m, asset.depth_m, 0.],
            false,
        )),
        Artifact::DetailedAsset { asset } => Some((
            asset.position,
            asset.yaw_deg,
            [asset.width_m, asset.depth_m, asset.height_m],
            true,
        )),
        _ => None,
    }
}
fn check_instance(model: &Project, at: Point2, yaw: f64, dims: [f64; 3]) -> Result<(), String> {
    let corners = footprint(at, yaw, dims[0], dims[1]);
    terrain_points(model, &[at, corners[0], corners[1], corners[2], corners[3]])
}

/// Pick an existing link, rather than silently creating duplicate actual
/// records on repeated use. Multiple actual plants on a single concept symbol
/// are intentional in the core: the user must choose the particular instance.
fn single_linked(
    model: &Project,
    source: EntityId,
    kind: Category,
) -> Result<Option<EntityId>, String> {
    let mut matches = model
        .records()
        .iter()
        .filter_map(|(id, a)| match (kind, a) {
            (Category::Plants, Artifact::Plant { plant }) if plant.source_concept == source => {
                Some(*id)
            }
            (Category::Surfaces, Artifact::Paving { paving })
                if paving.source_surface == source =>
            {
                Some(*id)
            }
            _ => None,
        });
    let first = matches.next();
    if matches.next().is_some() {
        return Err(
            "С замыслом связаны несколько детальных объектов. Выберите нужный в Деталях".into(),
        );
    }
    Ok(first)
}

fn pick_zone(model: &Project, at: Point2, selected: Option<EntityId>) -> Option<EntityId> {
    let contains = |id| {
        let Artifact::Surface { surface } = model.record(id)? else {
            return None;
        };
        surface.functional.as_ref()?;
        // Validation guarantees a real polygon. Explicitly selected zone
        // wins; otherwise pick the smallest containing semantic footprint.
        let Shape::Polygon { vertices } = &model.get(surface.boundary)?.shape else {
            return None;
        };
        spatial::contains_polygon(vertices, at).then(|| geometry::polygon_area(vertices))
    };
    if let Some(id) = selected
        && contains(id).is_some()
    {
        return Some(id);
    }
    model
        .records()
        .iter()
        .filter_map(|(id, _)| contains(*id).map(|area| (*id, area)))
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .map(|(id, _)| id)
}
fn zone_idea(model: &Project, zone: Option<EntityId>) -> Option<EntityId> {
    match model.record(zone?)? {
        Artifact::Surface { surface } => surface
            .note
            .or_else(|| surface.functional.as_ref()?.idea_ids.first().copied()),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Placed {
    source: EntityId,
    actual: Option<EntityId>,
}

/// A direct Detail placement allocates the same separate conceptual/source
/// and actual object identities as the established workflow; it is one undo.
/// The cloned model is used *only* to ask validated core commands for exact
/// next IDs and frozen records. Replay of those exact appends into a Batch is
/// synchronous against the unchanged authoritative model.
fn place_catalog(
    model: &mut Project,
    catalog_id: EntityId,
    at: Point2,
    note: Option<EntityId>,
    zone: Option<EntityId>,
    detail: bool,
) -> Result<Placed, String> {
    match model.record(catalog_id).cloned() {
        Some(Artifact::PlantCatalog { entry }) => {
            terrain_points(model, &[at])?;
            let concept = Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind: plant_kind(&entry.profile),
                    label: entry.profile.name.clone(),
                    position: at,
                    diameter_m: entry.profile.mature_crown_m,
                    note,
                },
            };
            if !detail {
                let source = model
                    .execute(Command::Append(concept))
                    .map_err(project_error)?
                    .id;
                return Ok(Placed {
                    source,
                    actual: None,
                });
            }
            let mut staged = model.clone();
            let source = staged
                .execute(Command::Append(concept.clone()))
                .map_err(project_error)?
                .id;
            let actual = staged
                .detail_from_catalog(source, catalog_id)
                .map_err(project_error)?
                .id;
            let record = staged
                .record(actual)
                .cloned()
                .ok_or("Растение не создано")?;
            let binding = staged
                .catalog_binding(actual)
                .cloned()
                .ok_or("Не удалось зафиксировать карточку")?;
            model
                .execute(Command::Batch(vec![
                    Command::Append(concept),
                    Command::Append(record),
                    Command::Append(Artifact::CatalogBinding { binding }),
                ]))
                .map_err(project_error)?;
            Ok(Placed {
                source,
                actual: Some(actual),
            })
        }
        Some(Artifact::AssetCatalog { entry }) => {
            check_instance(
                model,
                at,
                0.,
                [
                    entry.profile.width_m,
                    entry.profile.depth_m,
                    entry.profile.height_m,
                ],
            )?;
            if !detail {
                let source = model
                    .place_concept_asset(catalog_id, at, 0., note, zone)
                    .map_err(project_error)?
                    .id;
                return Ok(Placed {
                    source,
                    actual: None,
                });
            }
            let mut staged = model.clone();
            let source = staged
                .place_concept_asset(catalog_id, at, 0., note, zone)
                .map_err(project_error)?
                .id;
            let actual = staged.detail_asset(source).map_err(project_error)?.id;
            let concept = staged
                .record(source)
                .cloned()
                .ok_or("Замысел МАФ не создан")?;
            let record = staged
                .record(actual)
                .cloned()
                .ok_or("Детальный МАФ не создан")?;
            model
                .execute(Command::Batch(vec![
                    Command::Append(concept),
                    Command::Append(record),
                ]))
                .map_err(project_error)?;
            Ok(Placed {
                source,
                actual: Some(actual),
            })
        }
        _ => Err("Выберите карточку растения или МАФ".into()),
    }
}
fn choose_placed(_e: &mut Editor, s: &mut visual::State, result: Placed) {
    s.choose(Space::Concept, Some(Selection::Record(result.source)));
    if let Some(actual) = result.actual {
        s.choose(Space::Detail, Some(Selection::Record(actual)));
        // Do not pull the camera away from the pointer during repeated placement.
        if !s.detail_3d {
            s.detail_focus = Some(actual);
            s.detail_focus_epoch = s.detail_focus_epoch.wrapping_add(1);
        }
    }
}

/// Native plan and 3D pointer paths both pass the actual world point to this
/// method. Return true only if the library consumed the click.
pub(super) fn place(
    e: &mut Editor,
    s: &mut visual::State,
    world: Point2,
    _size: Vec2,
) -> Result<bool, String> {
    let Some(catalog) = s.library.armed else {
        return Ok(false);
    };
    if e.doc.active == Space::Vision {
        return Err("Перейдите к Концепции или Деталям для размещения".into());
    }
    let zone = pick_zone(&e.doc.model, world, s.choice_record(Space::Concept));
    let note = s
        .note(&e.doc.model)
        .or_else(|| zone_idea(&e.doc.model, zone));
    let detail = e.doc.active == Space::Detail;
    let result = place_catalog(&mut e.doc.model, catalog, world, note, zone, detail)?;
    choose_placed(e, s, result);
    changed(
        e,
        s,
        if result.actual.is_some() {
            "Размещён детальный объект и его замысел · одна отмена · щёлкните для следующего"
        } else {
            "Размещён условный объект в Концепции · щёлкните для следующего"
        },
    );
    Ok(true)
}

fn select_actual(
    e: &mut Editor,
    s: &mut visual::State,
    source: EntityId,
    actual: EntityId,
    size: Vec2,
) {
    s.library.armed = None;
    s.choose(Space::Concept, Some(Selection::Record(source)));
    s.switch(e, Space::Detail, size);
    s.choose(Space::Detail, Some(Selection::Record(actual)));
    if !s.detail_3d {
        s.detail_focus = Some(actual);
        s.detail_focus_epoch = s.detail_focus_epoch.wrapping_add(1);
    }
    s.catalog.open = false;
    // Keep the new selection's inspector unobstructed.
    s.library.close();
    s.inspector_scroll = 0.;
}

fn apply_card(e: &mut Editor, s: &mut visual::State, size: Vec2) -> Result<(), String> {
    let choice = chosen(s)?;
    let target = selected(e, s)?;
    let kind = category(&e.doc.model, choice).ok_or("Неизвестная карточка")?;
    let record = e
        .doc
        .model
        .record(target)
        .cloned()
        .ok_or("Объект не найден")?;
    if category_for(&record) != Some(kind) {
        return Err("Карточка не соответствует выбранному объекту".into());
    }
    if matches!(&record, Artifact::Symbol { .. }) {
        single_linked(&e.doc.model, target, Category::Plants)?;
    }
    if matches!(&record, Artifact::Surface { .. })
        && !matches!(choice, Choice::Catalog(id) if matches!(e.doc.model.record(id), Some(Artifact::MaterialCatalog{..})))
    {
        single_linked(&e.doc.model, target, Category::Surfaces)?;
    }
    let (catalog, created) = resolve(e, s, choice)?;
    let item = e
        .doc
        .model
        .record(catalog)
        .cloned()
        .ok_or("Карточка не найдена")?;
    let suffix = if created {
        " · карточка добавлена отдельным действием"
    } else {
        ""
    };
    match (record, item) {
        (Artifact::Symbol { .. }, Artifact::PlantCatalog { .. }) => {
            let actual = match single_linked(&e.doc.model, target, Category::Plants)? {
                Some(actual) => e.doc.model.apply_catalog(actual, catalog),
                None => e.doc.model.detail_from_catalog(target, catalog),
            }
            .map_err(project_error)?
            .id;
            select_actual(e, s, target, actual, size);
        }
        (Artifact::Plant { plant }, Artifact::PlantCatalog { .. }) => {
            let actual = e
                .doc
                .model
                .apply_catalog(target, catalog)
                .map_err(project_error)?
                .id;
            select_actual(e, s, plant.source_concept, actual, size);
        }
        (Artifact::Surface { .. }, Artifact::PavingCatalog { .. }) => {
            let actual = match single_linked(&e.doc.model, target, Category::Surfaces)? {
                Some(actual) => e.doc.model.apply_catalog(actual, catalog),
                None => e.doc.model.detail_from_catalog(target, catalog),
            }
            .map_err(project_error)?
            .id;
            select_actual(e, s, target, actual, size);
        }
        (Artifact::Paving { paving }, Artifact::PavingCatalog { .. }) => {
            let actual = e
                .doc
                .model
                .apply_catalog(target, catalog)
                .map_err(project_error)?
                .id;
            select_actual(e, s, paving.source_surface, actual, size);
        }
        (Artifact::Surface { mut surface }, material @ Artifact::MaterialCatalog { .. }) => {
            let (tint, pattern) = surface_visual(&material).ok_or("Материал не найден")?;
            if surface.tint != tint || surface.texture_ref.as_deref() != Some(pattern.as_str()) {
                surface.tint = tint;
                surface.texture_ref = Some(pattern);
                s.change(
                    e,
                    Command::ReplaceRecord {
                        id: target,
                        item: Artifact::Surface { surface },
                    },
                )?;
            }
            changed(
                e,
                s,
                format!(
                    "Материал применён как условная графика контура, не конструктивный паспорт{suffix}"
                ),
            );
            return Ok(());
        }
        (Artifact::Paving { mut paving }, Artifact::MaterialCatalog { entry }) => {
            if paving.material != entry.profile.renderer_key {
                paving.material = entry.profile.renderer_key;
                s.change(
                    e,
                    Command::ReplaceRecord {
                        id: target,
                        item: Artifact::Paving { paving },
                    },
                )?;
            }
            changed(
                e,
                s,
                format!("Верхний материал изменён вручную; контур и слои сохранены{suffix}"),
            );
            return Ok(());
        }
        (Artifact::ConceptAsset { asset }, Artifact::AssetCatalog { entry }) => {
            check_instance(
                &e.doc.model,
                asset.position,
                asset.yaw_deg,
                [
                    entry.profile.width_m,
                    entry.profile.depth_m,
                    entry.profile.height_m,
                ],
            )?;
            e.doc
                .model
                .assign_asset_catalog(target, catalog)
                .map_err(project_error)?;
            changed(
                e,
                s,
                format!(
                    "Карточка замысла заменена; позиция, угол, связи и детальный экземпляр сохранены{suffix}"
                ),
            );
            return Ok(());
        }
        (Artifact::DetailedAsset { asset }, Artifact::AssetCatalog { entry }) => {
            check_instance(
                &e.doc.model,
                asset.position,
                asset.yaw_deg,
                [
                    entry.profile.width_m,
                    entry.profile.depth_m,
                    entry.profile.height_m,
                ],
            )?;
            e.doc
                .model
                .assign_asset_catalog(target, catalog)
                .map_err(project_error)?;
            changed(
                e,
                s,
                format!(
                    "Паспорт экземпляра заменён; его ID, позиция, угол и замысел сохранены{suffix}"
                ),
            );
            return Ok(());
        }
        _ => return Err("Карточка не соответствует типу объекта".into()),
    }
    changed(
        e,
        s,
        format!("Карточка применена к реальному детальному объекту; замысел сохранён{suffix}"),
    );
    Ok(())
}

pub(super) fn dispatch(
    e: &mut Editor,
    s: &mut visual::State,
    edit: Edit,
    size: Vec2,
) -> Result<(), String> {
    match edit {
        Edit::Open => {
            exit_modes(s)?;
            if e.doc.active == Space::Vision {
                s.switch(e, Space::Concept, size);
            }
            if let Some(a) = s
                .choice_record(e.doc.active)
                .and_then(|id| e.doc.model.record(id))
            {
                if let Some(category) = category_for(a) {
                    s.library.category = category;
                }
                let card = match a {
                    Artifact::ConceptAsset { asset } => Some(asset.catalog_id),
                    Artifact::DetailedAsset { asset } => Some(asset.catalog_id),
                    _ => s
                        .choice_record(e.doc.active)
                        .and_then(|id| e.doc.model.catalog_binding(id))
                        .map(|b| b.catalog_id),
                };
                s.library.selected = card.map(Choice::Catalog);
            }
            s.library.open = true;
            s.library.edit_card = false;
            s.library.armed = None;
            e.status =
                "Библиотека проекта · выберите карточку, разместите или примените к объекту".into();
        }
        Edit::Close => s.library.close(),
        Edit::Category(c) => {
            s.library.category = c;
            s.library.query.clear();
            s.library.selected = None;
            s.library.armed = None;
            s.library.edit_card = false;
            s.inspector_scroll = 0.;
        }
        Edit::Search => {
            s.library.armed = None;
            s.open_editor(e, TextKind::LibrarySearch);
        }
        Edit::Choose(c) => {
            if category(&e.doc.model, c) != Some(s.library.category)
                || row(&e.doc.model, c).is_none()
            {
                return Err("Карточка не найдена".into());
            }
            s.library.selected = Some(c);
            s.library.edit_card = false;
            s.library.armed = None;
            s.inspector_scroll = 0.;
        }
        Edit::AddBuiltin => {
            let choice = chosen(s)?;
            let (_, created) = resolve(e, s, choice)?;
            changed(
                e,
                s,
                if created {
                    "Условная карточка добавлена отдельным действием · теперь её можно редактировать"
                } else {
                    "Используется существующая карточка проекта"
                },
            );
            s.inspector_scroll = 0.;
        }
        Edit::Arm => {
            let choice = chosen(s)?;
            if !matches!(
                category(&e.doc.model, choice),
                Some(Category::Plants | Category::Maf)
            ) {
                return Err("Размещать можно растения и МАФ; покрытие примените к контуру".into());
            }
            exit_modes(s)?;
            let (id, created) = resolve(e, s, choice)?;
            s.library.open = true;
            s.library.armed = Some(id);
            changed(
                e,
                s,
                if created {
                    "Карточка добавлена отдельным действием · щёлкните в сцене для размещения"
                } else {
                    "Щёлкните в плане или 3D для размещения · Esc завершает"
                },
            );
        }
        Edit::Disarm => {
            s.library.armed = None;
            e.status = "Размещение завершено".into();
        }
        Edit::ApplySelected => apply_card(e, s, size)?,
        Edit::DetailSelected => {
            let source = selected(e, s)?;
            let asset = e
                .doc
                .model
                .concept_asset(source)
                .ok_or("Выберите условный МАФ")?;
            let actual = if let Some((id, _)) = e.doc.model.asset_detail_for_concept(source) {
                id
            } else {
                let profile = &e
                    .doc
                    .model
                    .asset_catalog(asset.catalog_id)
                    .ok_or("Карточка не найдена")?
                    .profile;
                check_instance(
                    &e.doc.model,
                    asset.position,
                    asset.yaw_deg,
                    [profile.width_m, profile.depth_m, profile.height_m],
                )?;
                e.doc.model.detail_asset(source).map_err(project_error)?.id
            };
            select_actual(e, s, source, actual, size);
            changed(e, s, "Детальный МАФ выбран · исходный замысел сохранён");
        }
        Edit::CardDetails => {
            let id = s
                .library
                .card()
                .ok_or("Сначала добавьте карточку в проект")?;
            if e.doc.model.asset_catalog(id).is_some() {
                s.library.armed = None;
                s.library.edit_card = true;
                s.inspector_scroll = 0.;
            } else {
                let kind = match e.doc.model.record(id) {
                    Some(Artifact::PlantCatalog { .. }) => catalog_editor::Kind::Plant,
                    Some(Artifact::PavingCatalog { .. }) => catalog_editor::Kind::Paving,
                    Some(Artifact::MaterialCatalog { .. }) => catalog_editor::Kind::Material,
                    _ => return Err("Карточка не найдена".into()),
                };
                s.apply(e, Action::Catalog(catalog_editor::Edit::Open(kind)), size)?;
                s.apply(e, Action::Catalog(catalog_editor::Edit::Select(id)), size)?;
                s.library.close();
            }
        }
        Edit::Back => {
            s.library.edit_card = false;
            s.inspector_scroll = 0.;
        }
        Edit::Field(field) => {
            let id = s.library.card().ok_or("Карточка не выбрана")?;
            if e.doc.model.asset_catalog(id).is_none() {
                return Err("Карточка не найдена".into());
            }
            s.open_editor(e, TextKind::AssetField(id, field));
        }
        Edit::Rotate(id, direction) => {
            let (at, yaw, dims, _) = instance_pose(&e.doc.model, id).ok_or("МАФ не найден")?;
            let angle = yaw + 15. * f64::from(direction.signum());
            check_instance(&e.doc.model, at, angle, dims)?;
            e.doc.model.rotate_asset(id, angle).map_err(project_error)?;
            changed(e, s, "Угол экземпляра изменён · позиция и связи сохранены");
        }
        Edit::InstanceSize(id, index) => {
            let (_, _, _, actual) = instance_pose(&e.doc.model, id).ok_or("МАФ не найден")?;
            if index > 2 || (index == 2 && !actual) {
                return Err("Неизвестный размер экземпляра".into());
            }
            s.open_editor(e, TextKind::AssetInstanceSize(id, index));
        }
    }
    Ok(())
}

pub(super) fn initial_text(e: &Editor, s: &visual::State, kind: TextKind) -> Option<String> {
    match kind {
        TextKind::LibrarySearch => Some(s.library.query.clone()),
        TextKind::AssetField(id, f) => {
            Some(asset_field(&e.doc.model.asset_catalog(id)?.profile, f))
        }
        TextKind::AssetInstanceSize(id, i) => {
            let (_, _, dims, actual) = instance_pose(&e.doc.model, id)?;
            if i > 2 || (i == 2 && !actual) {
                return None;
            }
            Some(format!("{} м", dims[usize::from(i)]))
        }
        _ => None,
    }
}

pub(super) fn apply_text(
    e: &mut Editor,
    s: &mut visual::State,
    kind: TextKind,
    value: &str,
) -> Result<bool, String> {
    match kind {
        TextKind::LibrarySearch => {
            if value.chars().count() > 256 {
                return Err("Запрос не должен превышать 256 символов".into());
            }
            s.library.query = value.trim().to_owned();
            s.library.selected = None;
            s.library.armed = None;
            s.library.edit_card = false;
            s.inspector_scroll = 0.;
            e.status = "Результаты поиска в библиотеке".into();
        }
        TextKind::AssetField(id, f) => {
            let entry = e.doc.model.asset_catalog(id).ok_or("Карточка не найдена")?;
            let profile = set_asset_field(&entry.profile, f, value)?;
            e.doc
                .model
                .update_asset_catalog(id, profile)
                .map_err(project_error)?;
            changed(
                e,
                s,
                "Новая версия карточки сохранена; размещённые объекты не изменены",
            );
        }
        TextKind::AssetInstanceSize(id, i) => {
            let (at, yaw, mut dims, actual) =
                instance_pose(&e.doc.model, id).ok_or("МАФ не найден")?;
            if i > 2 || (i == 2 && !actual) {
                return Err("Неизвестный размер экземпляра".into());
            }
            let input = if value.chars().any(char::is_alphabetic) {
                value.trim().to_owned()
            } else {
                format!("{} м", value.trim())
            };
            let dim = super::paving_edit::parse_mm(&input)? / 1000.;
            if !(0.01..=100.).contains(&dim) {
                return Err("Размер от 0,01 до 100 м".into());
            }
            dims[usize::from(i)] = dim;
            check_instance(&e.doc.model, at, yaw, dims)?;
            if actual {
                e.doc
                    .model
                    .resize_detailed_asset(id, dims[0], dims[1], dims[2])
            } else {
                e.doc.model.resize_concept_asset(id, dims[0], dims[1])
            }
            .map_err(project_error)?;
            changed(
                e,
                s,
                "Размер экземпляра изменён; исходная карточка не изменена",
            );
        }
        _ => return Ok(false),
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn model() -> Project {
        Project::new(
            project::Crs::Local {
                name: "metres".into(),
            },
            Point2::default(),
        )
        .unwrap()
    }

    #[test]
    fn starter_catalogs_are_valid_idempotent_and_searchable() {
        let mut p = model();
        for kind in PlantType::ALL {
            let c = Choice::Plant(kind);
            let id = create_builtin(&mut p, c).unwrap();
            let token = p.history_token();
            assert_eq!(create_builtin(&mut p, c).unwrap(), id);
            assert_eq!(p.history_token(), token);
        }
        for i in 0..4 {
            let id = create_builtin(&mut p, Choice::Paving(i)).unwrap();
            assert!(matches!(p.record(id), Some(Artifact::PavingCatalog { .. })));
        }
        for i in 0..3 {
            let id = create_builtin(&mut p, Choice::Maf(i)).unwrap();
            assert!(p.asset_catalog(id).is_some());
        }
        let mut s = State {
            category: Category::Maf,
            query: "СКАМЕЙКА".into(),
            ..State::default()
        };
        assert_eq!(rows(&p, &s).len(), 2);
        s.query = "no-result".into();
        assert!(rows(&p, &s).is_empty());
    }

    #[test]
    fn direct_plant_and_maf_detail_placement_is_one_undo_and_frozen() {
        let mut p = model();
        let plant = create_builtin(&mut p, Choice::Plant(PlantType::ALL[0])).unwrap();
        let maf = create_builtin(&mut p, Choice::Maf(0)).unwrap();
        let initial = p.history_token();
        let at = Point2 {
            x: 500_003.125,
            y: 6_000_007.25,
        };
        let a = place_catalog(&mut p, plant, at, None, None, true).unwrap();
        let actual = a.actual.unwrap();
        assert!(
            matches!(p.record(a.source), Some(Artifact::Symbol{symbol}) if symbol.position==at)
        );
        assert!(
            matches!(p.record(actual), Some(Artifact::Plant{plant}) if plant.source_concept==a.source && plant.position==at)
        );
        assert_eq!(p.catalog_binding(actual).unwrap().catalog_id, plant);
        p.undo().unwrap();
        assert_eq!(p.history_token(), initial);
        assert!(p.record(a.source).is_none() && p.record(actual).is_none());
        p.redo().unwrap();
        assert_eq!(p.catalog_binding(actual).unwrap().catalog_id, plant);
        let b = place_catalog(&mut p, maf, at, None, None, true).unwrap();
        let actual_maf = b.actual.unwrap();
        assert_eq!(p.concept_asset(b.source).unwrap().position, at);
        assert_eq!(
            p.detailed_asset(actual_maf).unwrap().source_concept,
            b.source
        );
        p.undo().unwrap();
        assert!(p.concept_asset(b.source).is_none() && p.detailed_asset(actual_maf).is_none());
        assert!(p.record(actual).is_some());
        p.redo().unwrap();
        assert_eq!(p.detailed_asset(actual_maf).unwrap().catalog_id, maf);
    }

    #[test]
    fn concept_starter_is_conditional_and_does_not_create_duplicate_detail() {
        let mut p = model();
        let card = create_builtin(&mut p, Choice::Plant(PlantType::ALL[0])).unwrap();
        let at = Point2 { x: 1., y: 2. };
        let a = place_catalog(&mut p, card, at, None, None, false).unwrap();
        assert!(a.actual.is_none());
        assert!(
            single_linked(&p, a.source, Category::Plants)
                .unwrap()
                .is_none()
        );
        let actual = p.detail_from_catalog(a.source, card).unwrap().id;
        assert_eq!(
            single_linked(&p, a.source, Category::Plants).unwrap(),
            Some(actual)
        );
        p.detail_from_catalog(a.source, card).unwrap();
        assert!(single_linked(&p, a.source, Category::Plants).is_err());
    }
}
