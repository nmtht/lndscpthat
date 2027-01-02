//! Native P4 interaction: independent immutable package library and author draft.
//! File validation stays on a worker; the project changes only by B's native
//! placement/attachment/upgrade commands after an exact visible preview.
use super::{Selection, State as Workspace, TextKind, Tool};
use crate::spaces::{Editor, Space};
use asset_format::{
    AssetKind, AssetVersionIdentity, License, LodSpec, MaterialSpec, ModelSpec, PackageManifestV1,
    PhotometrySpec, Price, ResourceRef, ResourceRole, ValidatedPackage, Version,
};
use geometry::Point2;
use project::{
    EntityId,
    asset_catalog::{OverrideChoice, PackageLibrary, PackageResolution, PreparedAssetUpgrade},
};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Field {
    Search,
    Root,
    Import,
    Model,
    ModelLod1,
    BaseColor,
    Normal,
    Orm,
    Occlusion,
    Emissive,
    Ies,
    Id,
    Variant,
    Version,
    Name,
    Manufacturer,
    Supplier,
    SupplierUrl,
    Sku,
    Description,
    Source,
    License,
    Author,
    LicenseUrl,
    Attribution,
    Price,
    Currency,
    Date,
    Unit,
    PriceSource,
    Export,
}
impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Search => "Поиск по названию, артикулу, производителю",
            Self::Root => "Папка независимой библиотеки",
            Self::Import => "Файл пакета .lta",
            Self::Model => "Основная модель GLB",
            Self::ModelLod1 => "Дополнительная модель LOD GLB",
            Self::BaseColor => "Текстура цвета",
            Self::Normal => "Карта нормалей",
            Self::Orm => "Металл / шероховатость",
            Self::Occlusion => "Карта окклюзии",
            Self::Emissive => "Карта свечения",
            Self::Ies => "Профиль IES",
            Self::Id => "ID ассета",
            Self::Variant => "ID варианта",
            Self::Version => "Версия (X.Y.Z)",
            Self::Name => "Название",
            Self::Manufacturer => "Производитель",
            Self::Supplier => "Поставщик",
            Self::SupplierUrl => "URL поставщика",
            Self::Sku => "Артикул",
            Self::Description => "Описание / характеристики",
            Self::Source => "URL источника",
            Self::License => "Название лицензии",
            Self::Author => "Автор",
            Self::LicenseUrl => "URL лицензии",
            Self::Attribution => "Атрибуция",
            Self::Price => "Цена",
            Self::Currency => "Валюта (RUB, EUR...)",
            Self::Date => "Дата цены (ГГГГ-ММ-ДД)",
            Self::Unit => "Единица цены",
            Self::PriceSource => "Источник цены",
            Self::Export => "Куда сохранить пакет .lta",
        }
    }
    fn file(self) -> bool {
        matches!(
            self,
            Self::Import
                | Self::Model
                | Self::ModelLod1
                | Self::BaseColor
                | Self::Normal
                | Self::Orm
                | Self::Occlusion
                | Self::Emissive
                | Self::Ies
                | Self::Export
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum Edit {
    Open,
    Close,
    Refresh,
    Legacy,
    New,
    NewVersion,
    Page(u8),
    Filter(u8),
    Choose(usize),
    Field(Field),
    Browse(Field),
    Kind(u8),
    Redistribution,
    Validate,
    Register,
    Place,
    Replace,
    Remove(EntityId),
    Upgrade(OverrideChoice),
    ConfirmAttach,
    CancelUpgrade,
    CancelPlacement,
    Rotate(i8),
    Zoom(i8),
    ResetView,
    Lod(usize),
    Photometry,
    Scroll(i8),
    Passport,
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct Entry {
    pub identity: AssetVersionIdentity,
    pub manifest: PackageManifestV1,
}
#[derive(Clone, Debug, Default)]
pub(in crate::spaces) struct EntryList(Arc<Vec<Entry>>);
impl PartialEq for EntryList {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl std::ops::Deref for EntryList {
    type Target = [Entry];
    fn deref(&self) -> &[Entry] {
        self.0.as_slice()
    }
}
/// Equality does not compare multi-megabyte mesh data on every Bevy draw key.
#[derive(Clone, Debug)]
pub(in crate::spaces) struct Verified(pub Arc<ValidatedPackage>);
impl PartialEq for Verified {
    fn eq(&self, other: &Self) -> bool {
        self.0.identity() == other.0.identity()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct Form {
    pub kind: u8,
    pub values: BTreeMap<u8, String>,
    pub redistribution: bool,
}
impl Default for Form {
    fn default() -> Self {
        let mut s = Self {
            kind: 0,
            values: BTreeMap::new(),
            redistribution: false,
        };
        s.set(Field::Version, "1.0.0".into());
        s.set(Field::Variant, "default".into());
        s
    }
}
impl Form {
    pub fn get(&self, f: Field) -> &str {
        self.values
            .get(&(f as u8))
            .map(String::as_str)
            .unwrap_or("")
    }
    pub fn set(&mut self, f: Field, v: String) {
        self.values.insert(f as u8, v);
    }
    fn opt(&self, f: Field) -> Option<String> {
        let v = self.get(f).trim();
        (!v.is_empty()).then(|| v.to_owned())
    }
    fn from_package(p: &ValidatedPackage) -> Self {
        let m = p.manifest();
        let mut form = Self {
            kind: kind_index(m.kind),
            ..Default::default()
        };
        for (f, v) in [
            (Field::Id, m.asset_id.clone()),
            (Field::Variant, m.variant_id.clone()),
            (Field::Version, version_label(&m.version)),
            (Field::Name, m.name.clone()),
            (Field::Description, m.description.clone()),
            (
                Field::Manufacturer,
                m.manufacturer.clone().unwrap_or_default(),
            ),
            (Field::Supplier, m.supplier.clone().unwrap_or_default()),
            (
                Field::SupplierUrl,
                m.supplier_url.clone().unwrap_or_default(),
            ),
            (Field::Sku, m.sku.clone().unwrap_or_default()),
            (Field::Source, m.source_url.clone().unwrap_or_default()),
        ] {
            form.set(f, v);
        }
        if let Some(l) = &m.license {
            form.redistribution = l.redistribution_permitted;
            for (f, v) in [
                (Field::License, l.name.clone()),
                (Field::Author, l.author.clone().unwrap_or_default()),
                (Field::LicenseUrl, l.url.clone().unwrap_or_default()),
                (
                    Field::Attribution,
                    l.attribution.clone().unwrap_or_default(),
                ),
            ] {
                form.set(f, v);
            }
        }
        if let Some(p) = &m.price {
            for (f, v) in [
                (Field::Price, p.amount.to_string()),
                (Field::Currency, p.currency.clone()),
                (Field::Date, p.as_of.clone()),
                (Field::Unit, p.unit.clone()),
                (Field::PriceSource, p.source.clone().unwrap_or_default()),
            ] {
                form.set(f, v);
            }
        }
        form
    }
}
pub fn version_label(v: &Version) -> String {
    format!("{}.{}.{}", v.major, v.minor, v.patch)
}
pub fn kind_index(k: AssetKind) -> u8 {
    match k {
        AssetKind::Maf => 0,
        AssetKind::Lamp => 1,
        AssetKind::Material => 2,
        AssetKind::Plant => 3,
        AssetKind::Other => 4,
    }
}
pub fn kind_label(k: AssetKind) -> &'static str {
    match k {
        AssetKind::Maf => "МАФ",
        AssetKind::Lamp => "Освещение",
        AssetKind::Material => "Материал",
        AssetKind::Plant => "Растения",
        AssetKind::Other => "Прочее",
    }
}
fn kind(i: u8) -> AssetKind {
    match i {
        1 => AssetKind::Lamp,
        2 => AssetKind::Material,
        3 => AssetKind::Plant,
        4 => AssetKind::Other,
        _ => AssetKind::Maf,
    }
}

pub fn default_asset_library_root() -> Option<PathBuf> {
    crate::spaces::project_session::asset_library_root().ok()
}

#[derive(Clone, Debug)]
struct UpgradeStage(Arc<PreparedAssetUpgrade>);
impl PartialEq for UpgradeStage {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
#[derive(Clone, Debug, PartialEq)]
enum Job {
    Scan,
    Choose(AssetVersionIdentity),
    Browse(Field),
    Import(PathBuf),
    Validate(Form, Option<Verified>),
    Register(Verified),
    Export(Verified, PathBuf),
}
#[derive(Clone, Debug, PartialEq)]
pub(in crate::spaces) struct State {
    pub open: bool,
    pub form: Option<Form>,
    pub form_base: Option<Verified>,
    pub page: u8,
    pub root: Option<PathBuf>,
    pub entries: EntryList,
    pub query: String,
    pub list_offset: usize,
    pub passport: bool,
    pub filter: u8,
    pub selected: Option<usize>,
    pub candidate: Option<Verified>,
    pub serial: u64,
    pub generation: u64,
    pub busy: bool,
    writing: bool,
    queued: Option<Job>,
    pub message: String,
    pub ready_serial: Option<u64>,
    pub preview_details: String,
    pub instance_status: String,
    pub orbit_yaw: f32,
    pub orbit_pitch: f32,
    pub distance_factor: f32,
    pub lod: usize,
    pub photometry: bool,
    pub registered: bool,
    pub armed: bool,
    arm_revision: Option<u64>,
    upgrade: Option<UpgradeStage>,
    pub attach_pending: Option<(EntityId, u64)>,
    pub upgrade_description: String,
    pub upgrade_conflict: bool,
    pub upgrade_keep_ok: bool,
    pub upgrade_catalog_ok: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            form: None,
            form_base: None,
            page: 0,
            root: default_asset_library_root(),
            entries: EntryList::default(),
            query: String::new(),
            list_offset: 0,
            passport: false,
            filter: 0,
            selected: None,
            candidate: None,
            serial: 0,
            generation: 0,
            busy: false,
            writing: false,
            queued: None,
            message: String::new(),
            ready_serial: None,
            preview_details: String::new(),
            instance_status: String::new(),
            orbit_yaw: 0.7,
            orbit_pitch: 0.35,
            distance_factor: 1.,
            lod: 0,
            photometry: false,
            registered: false,
            armed: false,
            arm_revision: None,
            upgrade: None,
            attach_pending: None,
            upgrade_description: String::new(),
            upgrade_conflict: false,
            upgrade_keep_ok: true,
            upgrade_catalog_ok: true,
        }
    }
}
impl State {
    fn advance(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.ready_serial = None;
        self.preview_details.clear();
    }
    fn clear_candidate(&mut self) {
        self.advance();
        self.candidate = None;
        self.registered = false;
        self.passport = false;
        self.upgrade = None;
        self.attach_pending = None;
        self.upgrade_description.clear();
        self.upgrade_conflict = false;
    }
    fn enqueue(&mut self, j: Job) {
        self.advance();
        self.busy = true;
        self.writing = matches!(j, Job::Register(_) | Job::Export(..));
        self.queued = Some(j);
        self.message = "Подготовка…".into();
    }
    pub fn invalidate_library(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.entries = EntryList::default();
        self.selected = None;
        if !self.open {
            self.clear_candidate();
        }
    }
    pub fn active(&self) -> bool {
        self.form.is_some() || self.armed || self.upgrade_pending() || self.writing
    }
    pub fn cancel(&mut self) {
        self.advance();
        self.open = false;
        self.form = None;
        self.form_base = None;
        self.candidate = None;
        self.registered = false;
        self.passport = false;
        self.selected = None;
        self.armed = false;
        self.arm_revision = None;
        self.upgrade = None;
        self.attach_pending = None;
        self.upgrade_description.clear();
        self.upgrade_conflict = false;
        self.busy = false;
        self.writing = false;
        self.queued = None;
    }
    pub fn ready(&self) -> bool {
        self.candidate.is_some() && self.ready_serial == Some(self.serial) && !self.busy
    }
    pub fn can_place(&self) -> bool {
        self.registered
            && self.ready()
            && !self.photometry
            && self.candidate.as_ref().is_some_and(|p| {
                matches!(p.0.manifest().kind, AssetKind::Maf | AssetKind::Lamp)
                    && p.0.manifest().model.is_some()
            })
    }
    pub fn upgrade_pending(&self) -> bool {
        self.upgrade.is_some() || self.attach_pending.is_some()
    }
    pub fn rows(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let m = &e.manifest;
                let filter = self.filter == 0 || self.filter == kind_index(m.kind) + 1;
                let matches = q.is_empty()
                    || [
                        Some(m.name.as_str()),
                        m.manufacturer.as_deref(),
                        m.supplier.as_deref(),
                        m.sku.as_deref(),
                        Some(&m.asset_id),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|x| x.to_lowercase().contains(&q));
                (filter && matches).then_some(i)
            })
            .collect()
    }
    pub fn value(&self, f: Field) -> String {
        match f {
            Field::Search => self.query.clone(),
            Field::Root => self
                .root
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            Field::Import | Field::Export => String::new(),
            _ => self
                .form
                .as_ref()
                .map(|a| a.get(f).to_owned())
                .unwrap_or_default(),
        }
    }
    pub fn write(&mut self, f: Field, v: String) -> Result<(), String> {
        match f {
            Field::Search => {
                self.query = v;
                self.list_offset = 0;
            }
            Field::Root => {
                if v.trim().is_empty() {
                    return Err("Укажите папку библиотеки".into());
                }
                self.root = Some(PathBuf::from(v.trim()));
                self.generation = self.generation.wrapping_add(1);
                self.clear_candidate();
                self.entries = EntryList::default();
                self.selected = None;
                self.enqueue(Job::Scan);
            }
            Field::Import => {
                if v.trim().is_empty() {
                    return Err("Укажите путь к пакету".into());
                }
                self.form = None;
                self.form_base = None;
                self.clear_candidate();
                self.enqueue(Job::Import(PathBuf::from(v.trim())));
            }
            Field::Export => {
                let p = self.candidate.clone().ok_or("Выберите проверенный пакет")?;
                if v.trim().is_empty() {
                    return Err("Укажите путь экспорта".into());
                }
                self.enqueue(Job::Export(p, PathBuf::from(v.trim())));
            }
            _ => {
                self.clear_candidate();
                let form = self.form.as_mut().ok_or("Откройте карточку ассета")?;
                form.set(f, v);
            }
        }
        Ok(())
    }
    pub fn preview(&self, epoch: u64) -> Option<crate::spaces::detail_scene::AssetPreviewRequest> {
        if !self.open || self.armed {
            return None;
        }
        let p = self.candidate.as_ref()?;
        Some(crate::spaces::detail_scene::AssetPreviewRequest {
            serial: self.serial,
            load_epoch: epoch,
            package: p.0.clone(),
            orbit_yaw: self.orbit_yaw,
            orbit_pitch: self.orbit_pitch,
            distance_factor: self.distance_factor,
            lod: self.lod,
            photometry: self.photometry,
        })
    }
}

fn file_bytes(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let metadata_before = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if metadata_before.file_type().is_symlink() {
        return Err("Выберите обычный файл вместо символической ссылки".into());
    }
    let file = std::fs::File::open(path)
        .map_err(|e| format!("Не удалось открыть {}: {e}", path.display()))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err("Не файл или превышен размер ресурса".into());
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() > limit || bytes.len() as u64 != metadata.len() {
        return Err("Пустой файл или превышен размер".into());
    }
    Ok(bytes)
}
fn add_resource(
    m: &mut PackageManifestV1,
    blobs: &mut BTreeMap<String, Vec<u8>>,
    name: String,
    role: ResourceRole,
    bytes: Vec<u8>,
) {
    m.resources.retain(|r| r.name != name);
    m.resources.push(ResourceRef {
        name: name.clone(),
        role,
        sha256: String::new(),
        bytes: 0,
    });
    blobs.insert(name, bytes);
}
fn version_from(s: &str) -> Result<Version, String> {
    let chunks = s
        .trim()
        .split('.')
        .map(str::parse::<u16>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Версия должна быть X.Y.Z")?;
    if chunks.len() != 3 {
        return Err("Версия должна быть X.Y.Z".into());
    }
    Ok(Version {
        major: chunks[0],
        minor: chunks[1],
        patch: chunks[2],
    })
}
fn build(form: Form, base: Option<Verified>) -> Result<Verified, String> {
    let mut m = base
        .as_ref()
        .map(|p| p.0.manifest().clone())
        .unwrap_or_default();
    let mut blobs = BTreeMap::new();
    if let Some(p) = base.as_ref() {
        for r in &m.resources {
            let bytes =
                p.0.resource_bytes(&r.name)
                    .ok_or("Нет исходного ресурса версии")?;
            blobs.insert(r.name.clone(), bytes.to_vec());
        }
    }
    m.kind = kind(form.kind);
    m.asset_id = form.get(Field::Id).trim().into();
    m.variant_id = form.get(Field::Variant).trim().into();
    m.version = version_from(form.get(Field::Version))?;
    m.name = form.get(Field::Name).trim().into();
    m.description = form.get(Field::Description).trim().into();
    m.manufacturer = form.opt(Field::Manufacturer);
    m.supplier = form.opt(Field::Supplier);
    m.supplier_url = form.opt(Field::SupplierUrl);
    m.sku = form.opt(Field::Sku);
    m.source_url = form.opt(Field::Source);
    m.license = form.opt(Field::License).map(|name| License {
        name,
        author: form.opt(Field::Author),
        url: form.opt(Field::LicenseUrl),
        attribution: form.opt(Field::Attribution),
        redistribution_permitted: form.redistribution,
    });
    if m.license.is_none()
        && (form.opt(Field::Author).is_some()
            || form.opt(Field::LicenseUrl).is_some()
            || form.opt(Field::Attribution).is_some())
    {
        return Err(
            "Укажите название лицензии для введённых сведений об авторе и источнике".into(),
        );
    }
    if m.license.is_none() && form.redistribution {
        return Err("Укажите лицензию перед подтверждением прав на распространение".into());
    }
    if form.opt(Field::Price).is_none()
        && [
            Field::Currency,
            Field::Date,
            Field::Unit,
            Field::PriceSource,
        ]
        .into_iter()
        .any(|f| form.opt(f).is_some())
    {
        return Err("Укажите сумму цены или очистите дополнительные поля цены".into());
    }
    m.price = if let Some(amount) = form.opt(Field::Price) {
        Some(Price {
            amount: amount
                .replace(',', ".")
                .parse()
                .map_err(|_| "Введите конечную числовую цену")?,
            currency: form.get(Field::Currency).trim().to_uppercase(),
            as_of: form.get(Field::Date).trim().into(),
            unit: form.get(Field::Unit).trim().into(),
            source: form.opt(Field::PriceSource),
        })
    } else {
        None
    };
    if let Some(path) = form.opt(Field::Model) {
        let bytes = file_bytes(Path::new(&path), asset_format::MAX_RESOURCE_BYTES)?;
        let bounds = asset_format::inspect_glb(&bytes).map_err(|e| e.to_string())?;
        let dims = bounds.dimensions_m();
        let pivot = bounds.base_pivot_m();
        let name = "model.glb".to_owned();
        add_resource(&mut m, &mut blobs, name.clone(), ResourceRole::Model, bytes);
        let overrides = m
            .model
            .as_ref()
            .map(|x| x.material_overrides.clone())
            .unwrap_or_default();
        m.model = Some(ModelSpec {
            dimensions_m: dims,
            pivot_m: pivot,
            lods: vec![LodSpec {
                resource: name,
                min_screen_fraction: 0.,
            }],
            material_overrides: overrides,
        });
    }
    if let Some(path) = form.opt(Field::ModelLod1) {
        let bytes = file_bytes(Path::new(&path), asset_format::MAX_RESOURCE_BYTES)?;
        let name = "lod1.glb".to_owned();
        add_resource(&mut m, &mut blobs, name.clone(), ResourceRole::Model, bytes);
        let model = m.model.as_mut().ok_or("Сначала выберите основную модель")?;
        model.lods.truncate(1);
        model.lods[0].min_screen_fraction = 0.20;
        model.lods.push(LodSpec {
            resource: name,
            min_screen_fraction: 0.,
        });
    }
    let mut material = if m.kind == AssetKind::Material {
        m.material.clone().unwrap_or_default()
    } else {
        m.model
            .as_ref()
            .and_then(|x| x.material_overrides.get(&0))
            .cloned()
            .unwrap_or_default()
    };
    let mut changed = false;
    for (field, role) in [
        (Field::BaseColor, "base_color"),
        (Field::Normal, "normal"),
        (Field::Orm, "metallic_roughness"),
        (Field::Occlusion, "occlusion"),
        (Field::Emissive, "emissive"),
    ] {
        if let Some(path) = form.opt(field) {
            let path = Path::new(&path);
            let ext = path
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
                return Err("Текстуры: PNG или JPEG".into());
            }
            let name = format!("{role}.{ext}");
            let bytes = file_bytes(path, asset_format::MAX_RESOURCE_BYTES)?;
            add_resource(
                &mut m,
                &mut blobs,
                name.clone(),
                ResourceRole::Texture,
                bytes,
            );
            match field {
                Field::BaseColor => material.base_color_texture = Some(name),
                Field::Normal => material.normal_texture = Some(name),
                Field::Orm => material.metallic_roughness_texture = Some(name),
                Field::Occlusion => material.occlusion_texture = Some(name),
                Field::Emissive => material.emissive_texture = Some(name),
                _ => unreachable!(),
            }
            changed = true;
        }
    }
    if m.kind == AssetKind::Material {
        m.material = Some(material);
    } else if changed {
        m.model
            .as_mut()
            .ok_or("Выберите модель для внешних карт материала")?
            .material_overrides
            .insert(0, material);
    }
    if let Some(path) = form.opt(Field::Ies) {
        let name = "distribution.ies".to_owned();
        add_resource(
            &mut m,
            &mut blobs,
            name.clone(),
            ResourceRole::Photometry,
            file_bytes(Path::new(&path), asset_format::MAX_RESOURCE_BYTES)?,
        );
        m.photometry = Some(PhotometrySpec { resource: name });
    }
    // Replacing resources must not keep orphan blobs from the previous version.
    let mut used = Vec::new();
    if let Some(x) = &m.model {
        used.extend(x.lods.iter().map(|l| l.resource.clone()));
        for mat in x.material_overrides.values() {
            used.extend(material_names(mat));
        }
    }
    if let Some(x) = &m.material {
        used.extend(material_names(x));
    }
    if let Some(x) = &m.photometry {
        used.push(x.resource.clone());
    }
    m.resources.retain(|r| used.contains(&r.name));
    blobs.retain(|n, _| used.contains(n));
    asset_format::build_package(m, blobs)
        .map(|p| Verified(Arc::new(p)))
        .map_err(|e| e.to_string())
}
fn material_names(m: &MaterialSpec) -> impl Iterator<Item = String> {
    [
        m.base_color_texture.clone(),
        m.normal_texture.clone(),
        m.metallic_roughness_texture.clone(),
        m.occlusion_texture.clone(),
        m.emissive_texture.clone(),
    ]
    .into_iter()
    .flatten()
}

enum ResultData {
    Scan(Vec<Entry>, Vec<String>),
    Selected(Verified),
    Candidate(Verified),
    Path(Field, Option<PathBuf>),
    Registered,
    Exported,
}
fn execute(root: Option<PathBuf>, job: Job) -> Result<ResultData, String> {
    match job {
        Job::Browse(field) => {
            let mut d = rfd::FileDialog::new();
            if field == Field::Root {
                return Ok(ResultData::Path(field, d.pick_folder()));
            }
            d = match field {
                Field::Model | Field::ModelLod1 => d.add_filter("GLB", &["glb"]),
                Field::Ies => d.add_filter("IES", &["ies"]),
                Field::Import | Field::Export => d.add_filter("landscapethat asset", &["lta"]),
                _ => d.add_filter("PNG / JPEG", &["png", "jpg", "jpeg"]),
            };
            Ok(ResultData::Path(
                field,
                if field == Field::Export {
                    d.save_file()
                } else {
                    d.pick_file()
                },
            ))
        }
        Job::Validate(form, base) => build(form, base).map(ResultData::Candidate),
        Job::Import(path) => {
            let b = file_bytes(&path, asset_format::MAX_PACKAGE_BYTES)?;
            asset_format::validate_package(&b)
                .map(|p| ResultData::Candidate(Verified(Arc::new(p))))
                .map_err(|e| e.to_string())
        }
        Job::Export(p, path) => {
            if !p
                .0
                .manifest()
                .license
                .as_ref()
                .is_some_and(|l| l.redistribution_permitted)
            {
                return Err("Экспорт запрещён: право распространения не указано".into());
            }
            crate::spaces::project_session::write_new_bytes(&path, p.0.bytes())?;
            Ok(ResultData::Exported)
        }
        j => {
            let lib = PackageLibrary::open(root.ok_or("Выберите папку библиотеки")?)
                .map_err(|e| e.to_string())?;
            match j {
                Job::Scan => {
                    let result = lib.scan().map_err(|e| e.to_string())?;
                    Ok(ResultData::Scan(
                        result
                            .manifests
                            .into_iter()
                            .map(|(identity, manifest)| Entry { identity, manifest })
                            .collect(),
                        result.issues,
                    ))
                }
                Job::Choose(id) => match lib.resolve(&id) {
                    PackageResolution::Ready(p) => Ok(ResultData::Selected(Verified(p))),
                    PackageResolution::Missing => Err("Точный пакет отсутствует".into()),
                    PackageResolution::Invalid(e) => Err(format!("Проверка пакета: {e}")),
                },
                Job::Register(p) => {
                    lib.import(&p.0).map_err(|e| e.to_string())?;
                    Ok(ResultData::Registered)
                }
                _ => unreachable!(),
            }
        }
    }
}
type PendingJob = (u64, u64, Receiver<Result<ResultData, String>>);
#[derive(Default)]
pub(in crate::spaces) struct Worker {
    pending: Option<PendingJob>,
}
impl Worker {
    pub fn poll(&mut self, e: &mut Editor, s: &mut Workspace) -> bool {
        if let Some((epoch, serial, rx)) = &self.pending {
            let current = *epoch == e.load_epoch && *serial == s.asset_studio.serial;
            {
                let response = match rx.try_recv() {
                    Ok(r) => Some(r),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err("Операция с файлами прервана".into()))
                    }
                    Err(mpsc::TryRecvError::Empty) => None,
                };
                if let Some(response) = response {
                    self.pending = None;
                    if !current {
                        return true;
                    }
                    let a = &mut s.asset_studio;
                    a.busy = false;
                    a.writing = false;
                    match response {
                        Err(err) => a.message = err,
                        Ok(ResultData::Scan(entries, issues)) => {
                            a.entries = EntryList(Arc::new(entries));
                            a.selected = a.candidate.as_ref().and_then(|p| {
                                a.entries.iter().position(|x| &x.identity == p.0.identity())
                            });
                            a.message = if issues.is_empty() {
                                format!("В библиотеке: {}", a.entries.len())
                            } else {
                                format!(
                                    "В библиотеке: {}. Проблемы: {}",
                                    a.entries.len(),
                                    issues.join("; ")
                                )
                            };
                        }
                        Ok(ResultData::Selected(p)) => {
                            a.candidate = Some(p);
                            a.registered = true;
                            a.photometry = false;
                            a.lod = 0;
                            a.message = "Пакет проверен · готовим 3D".into();
                        }
                        Ok(ResultData::Candidate(p)) => {
                            a.candidate = Some(p);
                            a.registered = false;
                            a.photometry = false;
                            a.lod = 0;
                            a.page = 2;
                            a.message = "Файлы проверены · откройте предпросмотр".into();
                        }
                        Ok(ResultData::Path(f, Some(path))) => {
                            if let Err(err) = a.write(f, path.to_string_lossy().into_owned()) {
                                a.message = err;
                            }
                        }
                        Ok(ResultData::Path(_, None)) => {
                            a.message = "Выбор не сделан; путь можно указать вручную".into()
                        }
                        Ok(ResultData::Registered) => {
                            a.registered = true;
                            a.form = None;
                            a.form_base = None;
                            a.generation = a.generation.wrapping_add(1);
                            a.enqueue(Job::Scan);
                        }
                        Ok(ResultData::Exported) => a.message = "Точный пакет сохранён".into(),
                    }
                    return true;
                }
            }
        }
        if self.pending.is_none()
            && let Some(job) = s.asset_studio.queued.take()
        {
            let (tx, rx) = mpsc::channel();
            let root = s.asset_studio.root.clone();
            let epoch = e.load_epoch;
            let serial = s.asset_studio.serial;
            std::thread::spawn(move || {
                let _ = tx.send(execute(root, job));
            });
            self.pending = Some((epoch, serial, rx));
        }
        false
    }
}

pub(in crate::spaces) fn dispatch(
    e: &mut Editor,
    s: &mut Workspace,
    edit: Edit,
) -> Result<(), String> {
    if s.asset_studio.writing && !matches!(edit, Edit::Rotate(_) | Edit::Zoom(_) | Edit::ResetView)
    {
        return Err("Дождитесь завершения записи пакета".into());
    }
    let a = &mut s.asset_studio;
    match edit {
        Edit::Open => {
            if s.composition_operation_active() || s.geometry_operation_active() {
                return Err("Сначала завершите текущий инструмент".into());
            }
            s.library.close();
            s.catalog.open = false;
            s.inspector_collapsed = false;
            s.clear_drag();
            s.asset_studio.open = true;
            if s.asset_studio.entries.is_empty() && !s.asset_studio.busy {
                s.asset_studio.enqueue(Job::Scan);
            }
        }
        Edit::Close => a.cancel(),
        Edit::Refresh => {
            a.generation = a.generation.wrapping_add(1);
            a.clear_candidate();
            a.selected = None;
            a.enqueue(Job::Scan);
        }
        Edit::Legacy => {
            if e.doc.active != Space::Detail || s.session.home {
                return Err("Локальные карточки доступны внутри проекта".into());
            }
            a.cancel();
            return crate::spaces::asset_editor::dispatch(
                e,
                s,
                crate::spaces::asset_editor::Edit::Open,
                bevy::prelude::Vec2::ZERO,
            );
        }
        Edit::New => {
            a.list_offset = 0;
            a.clear_candidate();
            a.form_base = None;
            a.form = Some(Form::default());
            a.page = 0;
            a.message.clear();
        }
        Edit::NewVersion => {
            a.list_offset = 0;
            let p = a.candidate.clone().ok_or("Выберите проверенный пакет")?;
            if !a.registered {
                return Err("Сначала сохраните исходную версию".into());
            }
            let mut form = Form::from_package(&p.0);
            let v = p.0.manifest().version;
            let patch = v
                .patch
                .checked_add(1)
                .ok_or("Укажите новую версию вручную")?;
            form.set(Field::Version, version_label(&Version { patch, ..v }));
            a.clear_candidate();
            a.form = Some(form);
            a.form_base = Some(p);
            a.page = 0;
            a.message = "Новая версия · исходные ресурсы сохранены, замените нужные".into();
        }
        Edit::Page(page) => {
            a.page = page.min(2);
            a.list_offset = 0;
        }
        Edit::Filter(i) => {
            a.filter = i.min(5);
            a.list_offset = 0;
        }
        Edit::Choose(i) => {
            let id = a
                .entries
                .get(i)
                .ok_or("Карточка больше не доступна")?
                .identity
                .clone();
            a.clear_candidate();
            a.selected = Some(i);
            a.form = None;
            a.form_base = None;
            a.enqueue(Job::Choose(id));
        }
        Edit::Field(f) => s.open_editor(e, TextKind::AssetStudio(f)),
        Edit::Browse(f) => {
            if !f.file() && f != Field::Root {
                return Err("Это не путь к файлу".into());
            }
            a.enqueue(Job::Browse(f));
        }
        Edit::Kind(i) => {
            a.clear_candidate();
            a.form.as_mut().ok_or("Откройте редактор ассета")?.kind = i.min(4);
        }
        Edit::Redistribution => {
            a.clear_candidate();
            let f = a.form.as_mut().ok_or("Откройте редактор ассета")?;
            f.redistribution = !f.redistribution;
        }
        Edit::Validate => {
            let f = a.form.clone().ok_or("Откройте редактор ассета")?;
            let base = a.form_base.clone();
            a.clear_candidate();
            a.enqueue(Job::Validate(f, base));
        }
        Edit::Register => {
            let p = a.candidate.clone().ok_or("Сначала проверьте пакет")?;
            if a.busy || a.registered {
                return Err("Пакет ещё подготавливается или уже сохранён".into());
            }
            a.enqueue(Job::Register(p));
        }
        Edit::Place => {
            if s.session.home || e.doc.active != Space::Detail {
                return Err("Откройте детальную концепцию".into());
            }
            if e.doc.model.asset_catalog_view().is_none() {
                return Err(
                    "Создайте копию проекта для библиотеки ассетов (Файл → Миграция)".into(),
                );
            }
            if !a.can_place() {
                return Err("Нужна сохранённая и проверенная 3D-модель".into());
            }
            if e.doc.model.site().is_none() {
                return Err("Сначала создайте участок с обследованным рельефом".into());
            }
            a.armed = true;
            a.arm_revision = Some(e.doc.model.revision());
            a.open = false;
            s.tool = Tool::Pick;
            e.status = "Размещение ассета · выберите точку на поверхности 3D · Esc отмена".into();
        }
        Edit::CancelPlacement => {
            a.armed = false;
            a.arm_revision = None;
            a.open = true;
            e.status = "Размещение отменено".into();
        }
        Edit::Replace => {
            if !a.can_place() {
                return Err("Выберите сохранённую 3D-модель".into());
            }
            let id = s
                .choice_record(e.doc.active)
                .ok_or("Выберите детальный объект в сцене")?;
            let package = s
                .asset_studio
                .candidate
                .as_ref()
                .ok_or("Пакет не выбран")?
                .0
                .clone();
            if e.doc.model.asset_binding(id).is_some() {
                let prepared = e
                    .doc
                    .model
                    .prepare_asset_upgrade(id, &package)
                    .map_err(|x| x.to_string())?;
                // Exact diff fields are populated from B's prepared transaction.
                let d = prepared.diff();
                s.asset_studio.upgrade_description = format!(
                    "v{} → v{} · размеры (Ш×Г×В): {:.2?} → {:.2?} м · текущие {:.2?} м · изменено ресурсов: {}{}",
                    d.old_identity.version,
                    d.new_identity.version,
                    d.old_defaults,
                    d.new_defaults,
                    d.actual_dims,
                    d.changed_resources.len(),
                    if d.has_conflict {
                        " · ручные размеры конфликтуют"
                    } else {
                        ""
                    }
                );
                s.asset_studio.upgrade_conflict = d.has_conflict;
                s.asset_studio.upgrade_keep_ok = d.merged_terrain_supported;
                s.asset_studio.upgrade_catalog_ok = d.new_defaults_terrain_supported;
                if !d.merged_terrain_supported || !d.new_defaults_terrain_supported {
                    s.asset_studio
                        .upgrade_description
                        .push_str(" · вариант выходит за границы рельефа");
                }
                s.asset_studio.upgrade = Some(UpgradeStage(Arc::new(prepared)));
            } else {
                let current = e
                    .doc
                    .model
                    .detailed_asset(id)
                    .map(|a| [a.width_m, a.depth_m, a.height_m]);
                if current.is_none() && e.doc.model.concept_asset(id).is_none() {
                    return Err("Выберите существующий МАФ или условный объект".into());
                }
                let size = package
                    .manifest()
                    .model
                    .as_ref()
                    .ok_or("Нет модели")?
                    .dimensions_m;
                s.asset_studio.upgrade_description = format!(
                    "Назначение v{} · габариты каталога {:.2?} м · {}",
                    package.identity().version,
                    size,
                    current
                        .map(|d| format!("сохранить текущие {:.2?} м", d))
                        .unwrap_or_else(|| "создать детальный объект, сохранить замысел".into())
                );
                s.asset_studio.attach_pending = Some((id, e.doc.model.revision()));
                s.asset_studio.upgrade_keep_ok = true;
                s.asset_studio.upgrade_catalog_ok = false;
            }
        }
        Edit::ConfirmAttach => {
            let (id, revision) = a.attach_pending.ok_or("Сначала проверьте назначение")?;
            if revision != e.doc.model.revision() || !a.can_place() {
                return Err("Проект или пакет изменились; повторите сравнение".into());
            }
            let p = a.candidate.as_ref().ok_or("Пакет не выбран")?;
            let delta = e
                .doc
                .model
                .attach_package_asset(id, &p.0)
                .map_err(|x| x.to_string())?;
            a.cancel();
            s.selections[Space::Detail as usize] = Some(Selection::Record(delta.id));
            s.scene_selection = Some(Selection::Record(delta.id));
            e.status = "Точная версия назначена · исходный объект сохранён".into();
        }
        Edit::CancelUpgrade => {
            a.upgrade = None;
            a.attach_pending = None;
            a.upgrade_description.clear();
            a.upgrade_conflict = false;
        }
        Edit::Remove(id) => {
            e.doc
                .model
                .remove_package_asset(id)
                .map_err(|x| x.to_string())?;
            s.selections[Space::Detail as usize] = None;
            s.scene_selection = None;
            e.status =
                "Детальный ассет удалён · замысел и библиотека сохранены · Ctrl/⌘ Z отменить"
                    .into();
        }
        Edit::Upgrade(choice) => {
            if !a.can_place()
                || match choice {
                    OverrideChoice::KeepMine => !a.upgrade_keep_ok,
                    OverrideChoice::UseCatalog => !a.upgrade_catalog_ok,
                }
            {
                return Err("Вариант не подтверждён или выходит за рельеф".into());
            }
            let prepared = a
                .upgrade
                .as_ref()
                .ok_or("Сначала проверьте замену")?
                .0
                .as_ref()
                .clone();
            let delta = e
                .doc
                .model
                .apply_asset_upgrade(prepared, Some(choice))
                .map_err(|x| x.to_string())?;
            a.cancel();
            s.selections[Space::Detail as usize] = Some(Selection::Record(delta.id));
            e.status = "Версия заменена · можно отменить одной операцией".into();
        }
        Edit::Rotate(d) => a.orbit_yaw += f32::from(d) * 0.30,
        Edit::Zoom(d) => {
            a.distance_factor = (a.distance_factor * 1.15f32.powi(i32::from(d))).clamp(0.5, 3.0)
        }
        Edit::ResetView => {
            a.orbit_yaw = 0.7;
            a.orbit_pitch = 0.35;
            a.distance_factor = 1.;
        }
        Edit::Lod(n) => {
            if a.candidate.as_ref().is_some_and(|p| n < p.0.models().len()) {
                a.lod = n;
                a.photometry = false;
                a.advance();
            }
        }
        Edit::Passport => {
            a.passport = !a.passport;
            a.list_offset = 0;
        }
        Edit::Scroll(d) => {
            a.list_offset = if d < 0 {
                a.list_offset.saturating_sub(usize::from(d.unsigned_abs()))
            } else {
                a.list_offset.saturating_add(d as usize)
            };
        }
        Edit::Photometry => {
            if a.candidate
                .as_ref()
                .is_some_and(|p| p.0.photometry().is_some())
            {
                a.photometry = !a.photometry;
                a.advance();
            }
        }
    }
    Ok(())
}
pub(in crate::spaces) fn place(
    e: &mut Editor,
    s: &mut Workspace,
    point: Point2,
) -> Result<(), String> {
    let a = &mut s.asset_studio;
    if !a.armed || a.arm_revision != Some(e.doc.model.revision()) {
        a.armed = false;
        return Err("Проект изменился; выберите ассет заново".into());
    }
    let p = a.candidate.as_ref().ok_or("Пакет не выбран")?;
    if e.doc.model.site().is_none() {
        return Err("Нет обследованного рельефа".into());
    }
    if let Some(site) = e.doc.model.site() {
        let tin = site
            .terrain
            .build()
            .map_err(|_| "Проектный рельеф недоступен")?;
        let [w, d, _] =
            p.0.manifest()
                .model
                .as_ref()
                .ok_or("Нет габаритов модели")?
                .dimensions_m;
        if tin.sample(point).is_none()
            || [
                (-w / 2., -d / 2.),
                (w / 2., -d / 2.),
                (w / 2., d / 2.),
                (-w / 2., d / 2.),
            ]
            .into_iter()
            .any(|(x, y)| tin.sample(point.offset(x, y)).is_none())
        {
            return Err("Габариты выходят за пределы обследованного рельефа".into());
        }
    }
    let delta = e
        .doc
        .model
        .place_package_asset(&p.0, point, 0., None, None)
        .map_err(|x| x.to_string())?;
    a.cancel();
    s.selections[Space::Detail as usize] = Some(Selection::Record(delta.id));
    s.scene_selection = Some(Selection::Record(delta.id));
    e.status = "Ассет размещён · точная версия сохранена · Ctrl/⌘ Z отменить".into();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn form() -> Form {
        let mut f = Form {
            kind: 2,
            ..Default::default()
        };
        f.set(Field::Id, "test-material".into());
        f.set(Field::Name, "Материал QA (условный)".into());
        f
    }
    #[test]
    fn draft_validates_real_manifest_and_preserves_missing_fields() {
        let mut f = form();
        let p = build(f.clone(), None).expect("real material package");
        assert_eq!(p.0.manifest().kind, AssetKind::Material);
        assert!(p.0.manifest().manufacturer.is_none());
        assert!(p.0.manifest().supplier.is_none());
        assert!(p.0.manifest().price.is_none());
        assert!(p.0.material().is_some());
        f.set(Field::Currency, "RUB".into());
        assert!(build(f.clone(), None).is_err());
        f.set(Field::Price, "100,25".into());
        f.set(Field::Date, "2026-12-31".into());
        f.set(Field::Unit, "м²".into());
        let first = build(f, None).expect("dated declared price");
        let mut v2 = Form::from_package(&first.0);
        v2.set(Field::Version, "1.0.1".into());
        let second = build(v2, Some(first.clone())).expect("immutable version");
        assert_ne!(first.0.identity(), second.0.identity());
        assert_eq!(first.0.manifest().price, second.0.manifest().price);
        assert_eq!(first.0.manifest().material, second.0.manifest().material);
    }
    #[test]
    fn stale_result_cannot_replace_latest_candidate_or_mutate_document() {
        let mut e = Editor {
            doc: crate::spaces::document::Document::new().unwrap(),
            path: PathBuf::new(),
            status: String::new(),
            offset: 0,
            load_epoch: 12,
            native: true,
        };
        let initial = e.doc.model.to_json().unwrap();
        let mut s = Workspace::default();
        s.asset_studio.open = true;
        let p = build(form(), None).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut worker = Worker {
            pending: Some((12, 5, rx)),
        };
        s.asset_studio.serial = 6;
        // Old reply remains pending until it finishes, never launches a second decoder.
        assert!(!worker.poll(&mut e, &mut s));
        tx.send(Ok(ResultData::Candidate(p.clone()))).unwrap();
        assert!(worker.poll(&mut e, &mut s));
        assert!(s.asset_studio.candidate.is_none());
        assert_eq!(e.doc.model.to_json().unwrap(), initial);
        s.asset_studio.candidate = Some(p);
        s.asset_studio.ready_serial = Some(5);
        assert!(!s.asset_studio.ready());
        s.asset_studio.ready_serial = Some(6);
        assert!(s.asset_studio.ready());
        assert!(!s.asset_studio.can_place()); // real material preview, not a placeable MAF
        s.asset_studio.cancel();
        assert!(!s.asset_studio.open);
        assert!(!s.asset_studio.ready());
    }
}
