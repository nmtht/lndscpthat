//! Native project lifecycle. The editor owns exactly one authoritative document;
//! file dialogs are asynchronous, and replacement is never implicit.
use super::{
    Editor,
    document::{Document, Space},
    visual::State,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Menu,
    New,
    Open,
    Save,
    SaveAs,
    ExportBundle,
    OpenBundle,
    Migrate,
    ConfirmMigration,
    Home,
    Reload,
    Close,
    Recent(usize),
    Browse,
    SubmitPath,
    Cancel,
    SaveThen,
    Discard,
    Overwrite,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum After {
    New,
    Open,
    OpenBundle,
    Home,
    Reload,
    Close,
    Recent(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Open,
    Save(Option<After>),
    Migrate,
    BundleExport,
    BundleSource,
    BundleDestination,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) enum Modal {
    #[default]
    None,
    Menu,
    Dirty(After),
    Migration {
        kind: MigrationKind,
        summary: String,
        source_digest: String,
    },
    Path {
        purpose: Purpose,
        text: String,
        select_all: bool,
        browsing: bool,
    },
    Overwrite {
        path: PathBuf,
        after: Option<After>,
    },
    BundleBusy {
        label: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}
fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some(Stamp {
        len: m.len(),
        modified: m.modified().ok(),
    })
}
#[derive(Clone, Debug, PartialEq)]
struct Request {
    epoch: u64,
    purpose: Purpose,
    suggested: PathBuf,
}
/// A distinct explicit copy step for each irreversible wire-format upgrade.
/// A source is never upgraded automatically by open or save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MigrationKind {
    Geometry,
    Composition,
    AssetStudio,
    Detail,
    Living,
}
impl MigrationKind {
    fn for_model(model: &project::Project) -> Result<Self, String> {
        if model.geometry_v2_view().is_none() {
            Ok(Self::Geometry)
        } else if model.composition_view().is_none() {
            Ok(Self::Composition)
        } else if model.asset_catalog_view().is_none() {
            Ok(Self::AssetStudio)
        } else if model.detail_view().is_none() {
            Ok(Self::Detail)
        } else if model.living_view().is_none() {
            Ok(Self::Living)
        } else {
            Err("Проект уже поддерживает Озеленение и свет".into())
        }
    }
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Geometry => "Geometry 2.0",
            Self::Composition => "Композиция 3D",
            Self::AssetStudio => "Студия ассетов",
            Self::Detail => "Детализация 3D",
            Self::Living => "Озеленение и свет",
        }
    }
    fn suffix(self) -> &'static str {
        match self {
            Self::Geometry => "geometry2",
            Self::Composition => "composition3d",
            Self::AssetStudio => "assetstudio",
            Self::Detail => "detail3d",
            Self::Living => "living3d",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
struct MigrationPlan {
    kind: MigrationKind,
    source: PathBuf,
    source_digest: [u8; 32],
    source_schema: u32,
    source_size_bytes: u64,
    revision: u64,
}
#[derive(Clone, Debug, PartialEq)]
enum BundleJob {
    Export {
        source: PathBuf,
        expected_json: String,
        destination: PathBuf,
        library: PathBuf,
    },
    Restore {
        source: PathBuf,
        destination: PathBuf,
        library: PathBuf,
    },
}
#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Session {
    pub home: bool,
    pub bound: bool,
    pub modal: Modal,
    pub recents: Vec<PathBuf>,
    pub saved_token: u64,
    pub exit_requested: bool,
    file_stamp: Option<Stamp>,
    config: Option<PathBuf>,
    epoch: u64,
    request: Option<Request>,
    migration: Option<MigrationPlan>,
    bundle_source: Option<PathBuf>,
    bundle_request: Option<BundleJob>,
}
fn config_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LANDSCAPETHAT_SESSION_CONFIG") {
        return Some(p.into());
    }
    if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("landscapethat"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|p| p.join("Library/Application Support/landscapethat"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join(".config"))
            })
            .map(|p| p.join("landscapethat"))
    }
}
/// The single independent user-local package library root shared by the
/// native browser, scene resolver and portable project session. It is never
/// derived from a model key or from a path stored in a project.
pub(in crate::spaces) fn asset_library_root() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("LANDSCAPETHAT_ASSET_LIBRARY") {
        let path = PathBuf::from(path);
        if path.as_os_str().is_empty() {
            return Err("Путь библиотеки ассетов пуст".into());
        }
        return absolute(&path);
    }
    config_dir()
        .map(|path| path.join("asset-library"))
        .ok_or_else(|| "Укажите папку библиотеки ассетов".into())
}
impl Session {
    pub fn start(home: bool, path: &Path, token: u64) -> Self {
        let config = config_dir().map(|p| p.join("recents.json"));
        let recents = config
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<Vec<PathBuf>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .take(8)
            .collect();
        Self {
            home,
            bound: !home,
            saved_token: token,
            file_stamp: if home { None } else { stamp(path) },
            config,
            recents,
            ..Default::default()
        }
    }
    pub fn dirty(&self, e: &Editor) -> bool {
        !self.home && e.doc.model.history_token() != self.saved_token
    }
    pub fn blocks_scene(&self) -> bool {
        self.home || !matches!(self.modal, Modal::None)
    }
    pub fn accepts(&self, action: Action) -> bool {
        match self.modal {
            Modal::None => {
                self.home
                    && matches!(
                        action,
                        Action::New | Action::Open | Action::OpenBundle | Action::Recent(_)
                    )
            }
            Modal::Menu => matches!(
                action,
                Action::New
                    | Action::Open
                    | Action::Save
                    | Action::SaveAs
                    | Action::ExportBundle
                    | Action::OpenBundle
                    | Action::Migrate
                    | Action::Home
                    | Action::Reload
                    | Action::Close
                    | Action::Cancel
            ),
            Modal::Dirty(_) => {
                matches!(action, Action::SaveThen | Action::Discard | Action::Cancel)
            }
            Modal::Migration { .. } => matches!(action, Action::ConfirmMigration | Action::Cancel),
            Modal::Path { browsing, .. } => {
                action == Action::Cancel
                    || (!browsing && matches!(action, Action::Browse | Action::SubmitPath))
            }
            Modal::Overwrite { .. } => matches!(action, Action::Overwrite | Action::Cancel),
            Modal::BundleBusy { .. } => false,
        }
    }
    pub fn path_editing(&self) -> bool {
        matches!(
            self.modal,
            Modal::Path {
                browsing: false,
                ..
            }
        )
    }
    pub fn append_path(&mut self, value: &str) {
        if let Modal::Path {
            text,
            select_all,
            browsing: false,
            ..
        } = &mut self.modal
        {
            if *select_all {
                text.clear();
                *select_all = false;
            }
            let n = 4096usize.saturating_sub(text.chars().count());
            text.extend(value.chars().filter(|c| !c.is_control()).take(n));
        }
    }
    pub fn path_key(&mut self, key: bevy::prelude::KeyCode, ctrl: bool, text: Option<&str>) {
        use bevy::prelude::KeyCode;
        if let Modal::Path {
            text: buf,
            select_all,
            browsing: false,
            ..
        } = &mut self.modal
        {
            if ctrl && key == KeyCode::KeyA {
                *select_all = true;
                return;
            }
            if key == KeyCode::Backspace {
                if *select_all {
                    buf.clear();
                    *select_all = false
                } else {
                    buf.pop();
                }
                return;
            }
        }
        if !ctrl && let Some(t) = text {
            self.append_path(t)
        }
    }
    fn cancel(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.request = None;
        self.migration = None;
        self.bundle_source = None;
        self.bundle_request = None;
        self.modal = Modal::None;
    }
    fn recent(&mut self, path: &Path) {
        let p = absolute(path).unwrap_or_else(|_| path.to_owned());
        self.recents.retain(|v| v != &p);
        self.recents.insert(0, p);
        self.recents.truncate(8);
        if let Some(dest) = &self.config {
            let _ = write_recents(dest, &self.recents);
        }
    }
    fn prompt(&mut self, purpose: Purpose, suggested: PathBuf, open_dialog: bool) {
        self.epoch = self.epoch.wrapping_add(1);
        let text = if matches!(purpose, Purpose::Open | Purpose::BundleSource) {
            String::new()
        } else {
            suggested.to_string_lossy().into_owned()
        };
        self.modal = Modal::Path {
            purpose,
            text,
            select_all: true,
            browsing: open_dialog,
        };
        self.request = open_dialog.then_some(Request {
            epoch: self.epoch,
            purpose,
            suggested,
        });
    }
}
fn write_recents(path: &Path, recents: &[PathBuf]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".recents-{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(&serde_json::to_vec(recents).map_err(std::io::Error::other)?)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}
fn absolute(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("Укажите путь к проекту".into());
    }
    if path.is_absolute() {
        Ok(path.to_owned())
    } else {
        std::env::current_dir()
            .map(|p| p.join(path))
            .map_err(|e| e.to_string())
    }
}
fn normalized_target(text: &str, purpose: Purpose) -> Result<PathBuf, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Укажите путь к проекту".into());
    }
    let mut path = absolute(Path::new(text))?;
    if path.extension().is_none() {
        if matches!(
            purpose,
            Purpose::Save(_) | Purpose::Migrate | Purpose::BundleDestination
        ) {
            path.set_extension("lndscp.json");
        } else if purpose == Purpose::BundleExport {
            path.set_extension("ltp");
        }
    }
    if path.is_dir() {
        return Err("Выберите файл, а не папку".into());
    }
    Ok(path)
}
fn read_document(path: &Path) -> Result<Document, String> {
    let raw =
        std::fs::read_to_string(path).map_err(|e| format!("Не удалось прочитать проект: {e}"))?;
    let model = project::Project::from_json(&raw)
        .map_err(|e| format!("Неверный или неподдерживаемый проект: {e}"))?;
    Ok(Document {
        model,
        active: Space::Vision,
        drafts: Default::default(),
    })
}
fn install(
    e: &mut Editor,
    s: &mut State,
    doc: Document,
    path: Option<PathBuf>,
    home: bool,
    status: &str,
) {
    let asset_root = s.asset_library_root().map(Path::to_owned);
    s.cancel_composition();
    s.cancel_asset_studio();
    s.cancel_detail_operation();
    let mut session = std::mem::take(&mut s.session);
    session.cancel();
    session.home = home;
    session.bound = path.is_some();
    session.saved_token = doc.model.history_token();
    session.file_stamp = path.as_deref().and_then(stamp);
    session.exit_requested = false;
    if let Some(path) = path {
        session.recent(&path);
        e.path = path;
    } else {
        e.path = PathBuf::from("project.lndscp.json");
    }
    e.doc = doc;
    e.offset = 0;
    e.load_epoch = e.load_epoch.wrapping_add(1);
    e.status = status.into();
    *s = State::default();
    if let Some(root) = asset_root {
        s.set_asset_library_root(root);
    }
    s.shared_scene = true;
    s.scene_primary = true;
    s.detail_3d = true;
    s.session = session;
    s.saved_revision = e.doc.model.revision();
}
fn suggested(e: &Editor, s: &State) -> PathBuf {
    if s.session.bound {
        e.path.clone()
    } else {
        s.session
            .recents
            .first()
            .and_then(|p| p.parent())
            .unwrap_or_else(|| Path::new("."))
            .join("Новый проект.lndscp.json")
    }
}
fn replace(e: &mut Editor, s: &mut State, after: After) -> Result<(), String> {
    s.session.cancel();
    match after {
        After::New => {
            install(
                e,
                s,
                Document::new_v6()?,
                None,
                false,
                "Новый проект · сохраните его в свою папку",
            );
        }
        After::Home => {
            install(
                e,
                s,
                Document::new()?,
                None,
                true,
                "Новый или существующий проект",
            );
        }
        After::Open => {
            s.session.prompt(Purpose::Open, suggested(e, s), true);
        }
        After::OpenBundle => {
            s.session
                .prompt(Purpose::BundleSource, suggested(e, s), true);
        }
        After::Recent(i) => {
            let p = s
                .session
                .recents
                .get(i)
                .cloned()
                .ok_or("Недавний файл не найден")?;
            let d = read_document(&p)?;
            install(e, s, d, Some(p), false, "Проект открыт");
        }
        After::Reload => {
            if !s.session.bound {
                return Err("Проект ещё не сохранён".into());
            }
            let p = e.path.clone();
            let d = read_document(&p)?;
            install(e, s, d, Some(p), false, "Проект заново открыт");
        }
        After::Close => {
            s.session.exit_requested = true;
        }
    }
    Ok(())
}
fn save(
    e: &mut Editor,
    s: &mut State,
    path: PathBuf,
    after: Option<After>,
    overwrite: bool,
) -> Result<(), String> {
    // Save As and out-of-process disk changes require explicit confirmation,
    // even if the platform file chooser has its own overwrite prompt.
    let current = s.session.bound && absolute(&e.path).is_ok_and(|v| v == path);
    if !overwrite
        && ((current && stamp(&path) != s.session.file_stamp) || (!current && path.exists()))
    {
        s.session.modal = Modal::Overwrite { path, after };
        return Ok(());
    }
    crate::cad::save_project(&e.doc.model, &path)
        .map_err(|err| format!("Не удалось сохранить проект: {err}"))?;
    e.path = path.clone();
    s.session.bound = true;
    s.session.home = false;
    s.session.saved_token = e.doc.model.history_token();
    s.saved_revision = e.doc.model.revision();
    s.session.file_stamp = stamp(&path);
    s.session.recent(&path);
    s.session.cancel();
    e.status = "Проект сохранён".into();
    if let Some(a) = after {
        replace(e, s, a)?
    }
    Ok(())
}
fn start_save(
    e: &mut Editor,
    s: &mut State,
    after: Option<After>,
    force_as: bool,
) -> Result<(), String> {
    if s.session.home {
        return Err("Сначала создайте или откройте проект".into());
    }
    if !s.session.bound || force_as {
        s.session
            .prompt(Purpose::Save(after), suggested(e, s), true);
        Ok(())
    } else {
        save(e, s, absolute(&e.path)?, after, false)
    }
}
fn digest(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}
fn digest_text(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn migration_source(e: &Editor, s: &State) -> Result<(PathBuf, Vec<u8>), String> {
    if s.session.home || !s.session.bound {
        return Err("Сначала сохраните исходный проект".into());
    }
    if s.session.dirty(e) {
        return Err("Сначала сохраните изменения в отдельной копии исходного формата".into());
    }
    MigrationKind::for_model(&e.doc.model)?;
    let source = absolute(&e.path)?;
    let bytes =
        std::fs::read(&source).map_err(|e| format!("Не удалось прочитать исходный файл: {e}"))?;
    let raw = std::str::from_utf8(&bytes).map_err(|_| "Исходный файл не UTF-8")?;
    // Do not convert a stale editor snapshot even if metadata/length happen to
    // match. Preserve actual on-disk bytes, including formatting and old header.
    let disk = project::Project::from_json(raw)
        .map_err(|e| format!("Исходник изменён или повреждён: {e}"))?;
    if disk.to_json().map_err(|e| e.to_string())?
        != e.doc.model.to_json().map_err(|e| e.to_string())?
    {
        return Err("Исходный файл изменился · откройте его заново".into());
    }
    Ok((source, bytes))
}
fn begin_migration(e: &Editor, s: &mut State) -> Result<(), String> {
    let (source, bytes) = migration_source(e, s)?;
    let raw: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let version = raw
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        .ok_or("У исходника нет версии формата")?;
    let source_schema = u32::try_from(version).map_err(|_| "Недопустимая версия исходника")?;
    let kind = MigrationKind::for_model(&e.doc.model)?;
    let sha = digest(&bytes);
    let (summary, warnings) = match kind {
        MigrationKind::Geometry => {
            let (_, report) = e
                .doc
                .model
                .migrate_geometry_copy()
                .map_err(|e| format!("Конвертация невозможна: {e}"))?;
            (
                format!(
                    "Формат {version} → {} · {} дорожек, {} областей\n{} узлов · {} рёбер · {} граней · {} ссылок\nСохраняются {} геометрий и {} записей.",
                    report.to_schema,
                    report.paths,
                    report.regions,
                    report.nodes,
                    report.edges,
                    report.faces,
                    report.alias_count,
                    report.preserved_entities,
                    report.preserved_records
                ),
                report.warnings,
            )
        }
        MigrationKind::Composition => {
            let (_, report) = e
                .doc
                .model
                .migrate_composition_copy_with_receipt(
                    project::composition::CompositionMigrationReceipt {
                        source_schema,
                        source_sha256: digest_text(&sha),
                        source_size_bytes: bytes.len() as u64,
                    },
                )
                .map_err(|e| format!("Конвертация невозможна: {e}"))?;
            (
                format!(
                    "Формат {version} → {} · {} дорожек, {} областей, {} записей.\nСтарый граф: {} узлов, {} связей сохранены.\nНовые композиции отдельно; старый граф не пересчитывается.",
                    report.to_schema,
                    report.preserved_paths,
                    report.preserved_regions,
                    report.preserved_records,
                    report.preserved_legacy_nodes,
                    report.preserved_legacy_edges
                ),
                report.warnings,
            )
        }
        MigrationKind::AssetStudio => {
            let (_, report) = e
                .doc
                .model
                .migrate_asset_catalog_copy_with_receipt(
                    project::asset_catalog::AssetCatalogMigrationReceipt {
                        source_schema,
                        source_sha256: digest_text(&sha),
                        source_size_bytes: bytes.len() as u64,
                    },
                )
                .map_err(|e| format!("Конвертация невозможна: {e}"))?;
            (
                format!(
                    "Формат {version} → {} · {} дорожек, {} областей, {} записей.\nСохранены {} композиций со всеми вариантами.\nСтарые каталоги сохранены как локальные, без выдуманных внешних версий.",
                    report.to_schema,
                    report.preserved_paths,
                    report.preserved_regions,
                    report.preserved_records,
                    report.preserved_compositions
                ),
                report.warnings,
            )
        }
        MigrationKind::Detail => {
            let (_, report) = e
                .doc
                .model
                .migrate_detail_copy_with_receipt(project::detail::DetailMigrationReceipt {
                    source_schema,
                    source_sha256: digest_text(&sha),
                    source_size_bytes: bytes.len() as u64,
                })
                .map_err(|e| format!("Конвертация невозможна: {e}"))?;
            (
                format!(
                    "Формат {version} → {} · {} дорожек, {} областей, {} записей.\nСохранены {} композиций, {} версий ассетов и {} привязок.\nИсходный рельеф и авторская геометрия сохраняются; новая детализация отдельно.",
                    report.to_schema,
                    report.preserved_paths,
                    report.preserved_regions,
                    report.preserved_records,
                    report.preserved_compositions,
                    report.preserved_asset_versions,
                    report.preserved_asset_bindings,
                ),
                report.warnings,
            )
        }
        MigrationKind::Living => {
            let (_, report) = e
                .doc
                .model
                .migrate_living_copy_with_receipt(project::living::LivingMigrationReceipt {
                    source_schema,
                    source_sha256: digest_text(&sha),
                    source_size_bytes: bytes.len() as u64,
                })
                .map_err(|e| format!("Конвертация невозможна: {e}"))?;
            (
                format!(
                    "Формат {version} → {} · {} дорожек, {} областей, {} записей.\nСохранены {} композиций, {} версий ассетов и {} привязок.\nРастения и свет P6 добавляются отдельно; исходная съёмка, рельеф, покрытия и авторские объекты не меняются.",
                    report.to_schema,
                    report.preserved_paths,
                    report.preserved_regions,
                    report.preserved_records,
                    report.preserved_compositions,
                    report.preserved_asset_versions,
                    report.preserved_asset_bindings
                ),
                report.warnings,
            )
        }
    };
    let summary = format!("{summary}\nПредупреждений: {}.", warnings.len());
    let summary = if warnings.is_empty() {
        summary
    } else {
        for warning in &warnings {
            eprintln!("{} migration warning: {warning}", kind.title());
        }
        format!("{summary}\nПервое: {}", warnings[0])
    };
    s.session.migration = Some(MigrationPlan {
        kind,
        source,
        source_digest: sha,
        source_schema,
        source_size_bytes: bytes.len() as u64,
        revision: e.doc.model.revision(),
    });
    s.session.modal = Modal::Migration {
        kind,
        summary,
        source_digest: digest_text(&sha),
    };
    Ok(())
}
fn migration_suggested(source: &Path, kind: MigrationKind) -> PathBuf {
    let file = source.file_name().unwrap_or_default().to_string_lossy();
    let stem = file
        .trim_end_matches(".lndscp.json")
        .trim_end_matches(".json");
    source.with_file_name(format!("{stem}-{}.lndscp.json", kind.suffix()))
}
fn write_migration_copy(path: &Path, json: &str, plan: &MigrationPlan) -> Result<(), String> {
    use std::{fs::OpenOptions, io::Write};
    // A rename may overwrite on Unix even after a prior existence check.
    // Install a fully synced temp via hard link: destination creation is
    // exclusive and atomic. If the filesystem lacks hard links, fail safely.
    let parent = path
        .parent()
        .filter(|p| p.is_dir())
        .ok_or("Выберите существующую папку")?;
    if std::fs::symlink_metadata(path).is_ok() {
        return Err("Копия должна быть новым файлом · существующий файл не заменяется".into());
    }
    let epoch = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let tmp = parent.join(format!(
        ".lndscp-migrate-{}-{epoch}.tmp",
        std::process::id()
    ));
    let mut created = false;
    let result = (|| -> Result<(), String> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        created = true;
        f.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        let current = std::fs::read(&plan.source).map_err(|e| e.to_string())?;
        if digest(&current) != plan.source_digest {
            return Err(
                "Исходный файл изменился после предпросмотра · начните конвертацию заново".into(),
            );
        }
        std::fs::hard_link(&tmp, path).map_err(|e| format!("Не удалось безопасно создать новый файл без перезаписи: {e}. Выберите новый файл на локальном диске."))?;
        Ok(())
    })();
    if created
        && let Err(e) = std::fs::remove_file(&tmp)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("Не удалось удалить временный файл миграции: {e}");
    }
    result
}
fn save_migration(e: &mut Editor, s: &mut State, path: PathBuf) -> Result<(), String> {
    let plan = s
        .session
        .migration
        .clone()
        .ok_or("Сначала просмотрите отчёт о конвертации")?;
    let (source, bytes) = migration_source(e, s)?;
    if source != plan.source
        || digest(&bytes) != plan.source_digest
        || e.doc.model.revision() != plan.revision
    {
        return Err("Исходник или модель изменились · начните конвертацию заново".into());
    }
    if MigrationKind::for_model(&e.doc.model)? != plan.kind {
        return Err("Формат проекта изменился · начните конвертацию заново".into());
    }
    let candidate = match plan.kind {
        MigrationKind::Geometry => e
            .doc
            .model
            .migrate_geometry_copy_with_receipt(project::geometry_v2::MigrationReceipt {
                source_schema: plan.source_schema,
                source_sha256: digest_text(&plan.source_digest),
                source_size_bytes: plan.source_size_bytes,
            })
            .map(|(project, _)| project),
        MigrationKind::Composition => e
            .doc
            .model
            .migrate_composition_copy_with_receipt(
                project::composition::CompositionMigrationReceipt {
                    source_schema: plan.source_schema,
                    source_sha256: digest_text(&plan.source_digest),
                    source_size_bytes: plan.source_size_bytes,
                },
            )
            .map(|(project, _)| project),
        MigrationKind::AssetStudio => e
            .doc
            .model
            .migrate_asset_catalog_copy_with_receipt(
                project::asset_catalog::AssetCatalogMigrationReceipt {
                    source_schema: plan.source_schema,
                    source_sha256: digest_text(&plan.source_digest),
                    source_size_bytes: plan.source_size_bytes,
                },
            )
            .map(|(project, _)| project),
        MigrationKind::Detail => e
            .doc
            .model
            .migrate_detail_copy_with_receipt(project::detail::DetailMigrationReceipt {
                source_schema: plan.source_schema,
                source_sha256: digest_text(&plan.source_digest),
                source_size_bytes: plan.source_size_bytes,
            })
            .map(|(project, _)| project),
        MigrationKind::Living => e
            .doc
            .model
            .migrate_living_copy_with_receipt(project::living::LivingMigrationReceipt {
                source_schema: plan.source_schema,
                source_sha256: digest_text(&plan.source_digest),
                source_size_bytes: plan.source_size_bytes,
            })
            .map(|(project, _)| project),
    }
    .map_err(|e| format!("Конвертация невозможна: {e}"))?;
    let json = candidate.to_json().map_err(|e| e.to_string())?;
    let reopened = project::Project::from_json(&json)
        .map_err(|e| format!("Проверка копии не пройдена: {e}"))?;
    if reopened.to_json().map_err(|e| e.to_string())? != json {
        return Err("Проверка копии не пройдена: нестабильная сериализация".into());
    }
    write_migration_copy(&path, &json, &plan)?;
    let actual = std::fs::read(&path)
        .map_err(|e| format!("Копия создана, но не удалось прочитать её для проверки: {e}"))?;
    if actual != json.as_bytes() {
        // Never install an unverified on-disk copy. Do not remove a path that
        // another process may have changed; the legacy source is still intact.
        return Err(
            "Копия создана, но проверка записанных байтов не пройдена. Исходник не изменён.".into(),
        );
    }
    let doc = Document {
        model: reopened,
        active: e.doc.active,
        drafts: Default::default(),
    };
    install(
        e,
        s,
        doc,
        Some(path),
        false,
        match plan.kind {
            MigrationKind::Geometry => "Копия Geometry 2.0 сохранена · исходник не изменён",
            MigrationKind::Composition => "Копия Композиция 3D сохранена · исходник не изменён",
            MigrationKind::AssetStudio => "Копия Студия ассетов сохранена · исходник не изменён",
            MigrationKind::Detail => "Копия Детализация 3D сохранена · исходник не изменён",
            MigrationKind::Living => "Копия Озеленение и свет сохранена · исходник не изменён",
        },
    );
    Ok(())
}
// Portable bundles are separate from .lndscp.json. Never overwrite either
// an existing bundle or a destination project, and never install a partial
// result. Heavy validation and IO run on the bundle worker, not the UI frame.
fn read_bounded(path: &Path, cap: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > cap {
        return Err("Выберите обычный файл допустимого размера · без символических ссылок".into());
    }
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let opened = f.metadata().map_err(|e| e.to_string())?;
    if !opened.is_file() || opened.len() != meta.len() {
        return Err("Файл изменился во время чтения".into());
    }
    let mut bytes = Vec::new();
    f.take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > cap || bytes.len() as u64 != meta.len() {
        return Err("Файл изменился или превышает допустимый размер".into());
    }
    Ok(bytes)
}
fn ensure_new_target(path: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(path).is_ok() {
        return Err("Требуется новый файл · перезапись запрещена".into());
    }
    if !path.parent().is_some_and(Path::is_dir) {
        return Err("Выберите существующую папку".into());
    }
    Ok(())
}
pub(in crate::spaces) fn write_new_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::{fs::OpenOptions, io::Write};
    ensure_new_target(path)?;
    let parent = path.parent().ok_or("Нет папки назначения")?;
    let epoch = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let tmp = parent.join(format!(
        ".lndscp-portable-{}-{epoch}.tmp",
        std::process::id()
    ));
    let mut created = false;
    let result = (|| {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        created = true;
        f.write_all(bytes).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        std::fs::hard_link(&tmp, path)
            .map_err(|e| format!("Не удалось безопасно создать новый файл: {e}"))?;
        let actual = read_bounded(path, bytes.len() as u64)?;
        if actual != bytes {
            return Err("Проверка записанного файла не пройдена".to_owned());
        }
        Ok(())
    })();
    if created {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}
fn selected_library_root(s: &State) -> Result<PathBuf, String> {
    s.asset_library_root()
        .map(Path::to_owned)
        .map_or_else(asset_library_root, Ok)
}
fn bundle_suggested(source: &Path) -> PathBuf {
    let file = source.file_name().unwrap_or_default().to_string_lossy();
    let stem = file
        .trim_end_matches(".lndscp.json")
        .trim_end_matches(".json");
    source.with_file_name(format!("{stem}.ltp"))
}
fn bundle_restore_suggested(source: &Path) -> PathBuf {
    let file = source.file_stem().unwrap_or_default().to_string_lossy();
    source.with_file_name(format!("{file}-portable.lndscp.json"))
}
fn start_export_bundle(e: &Editor, s: &mut State) -> Result<(), String> {
    if s.session.home || !s.session.bound || s.session.dirty(e) {
        return Err(
            "Сначала сохраните текущий проект · полный комплект использует точный сохранённый файл"
                .into(),
        );
    }
    if e.doc.model.asset_catalog_view().is_none() {
        return Err("Сначала создайте копию «Студия ассетов»".into());
    }
    s.session
        .prompt(Purpose::BundleExport, bundle_suggested(&e.path), true);
    Ok(())
}
#[derive(Debug)]
enum BundleDone {
    Export(PathBuf),
    Restore(PathBuf),
}
fn run_bundle(job: BundleJob) -> Result<BundleDone, String> {
    const CAP: u64 = 256 * 1024 * 1024;
    use project::asset_catalog::{PackageLibrary, build_project_bundle, read_project_bundle};
    match job {
        BundleJob::Export {
            source,
            expected_json,
            destination,
            library,
        } => {
            ensure_new_target(&destination)?;
            let original = read_bounded(&source, CAP)?;
            let raw = std::str::from_utf8(&original).map_err(|_| "Исходный файл не UTF-8")?;
            let parsed = project::Project::from_json(raw).map_err(|e| e.to_string())?;
            if parsed.to_json().map_err(|e| e.to_string())? != expected_json {
                return Err("Исходник изменился · откройте его заново".into());
            }
            let store = PackageLibrary::at(library);
            let bytes = build_project_bundle(raw, &store).map_err(|e| e.to_string())?;
            if read_bounded(&source, CAP)? != original {
                return Err("Исходник изменился во время экспорта".into());
            }
            write_new_bytes(&destination, &bytes)?;
            Ok(BundleDone::Export(destination))
        }
        BundleJob::Restore {
            source,
            destination,
            library,
        } => {
            ensure_new_target(&destination)?;
            let bytes = read_bounded(&source, CAP)?;
            // Pure complete closure/asset/license validation before a library
            // directory is created or any immutable package is installed.
            let verified = read_project_bundle(&bytes).map_err(|e| e.to_string())?;
            let store = PackageLibrary::open(library).map_err(|e| e.to_string())?;
            verified.install(&store).map_err(|e| e.to_string())?;
            write_new_bytes(&destination, verified.project_json().as_bytes())?;
            Ok(BundleDone::Restore(destination))
        }
    }
}
fn request_replace(e: &mut Editor, s: &mut State, a: After) -> Result<(), String> {
    if s.session.dirty(e) {
        s.session.modal = Modal::Dirty(a);
        Ok(())
    } else {
        replace(e, s, a)
    }
}
pub(super) fn dispatch(e: &mut Editor, s: &mut State, a: Action) -> Result<(), String> {
    if !e.native {
        return Ok(());
    }
    if matches!(s.session.modal, Modal::BundleBusy { .. }) {
        return Err("Дождитесь проверки полного комплекта проекта".into());
    }
    // Explicit drafts remain non-persistent until Apply/Finish; don't silently
    // lose them even if the underlying project currently has no changes.
    let draft = s.geometry_operation_active()
        || s.composition_operation_active()
        || s.asset_studio_operation_active()
        || s.detail_operation_active()
        || s.editing.is_some()
        || s.drawing
        || !s.draft.is_empty()
        || s.contour_drag.is_some()
        || s.brush_revision.is_some()
        || !s.brush_preview.is_empty()
        || s.library.armed.is_some()
        || s.drag.is_some()
        || s.design.drag.is_some()
        || s.source.job_active
        || s.guided.busy;
    if draft
        && matches!(
            a,
            Action::New
                | Action::Open
                | Action::Save
                | Action::SaveAs
                | Action::ExportBundle
                | Action::OpenBundle
                | Action::Migrate
                | Action::ConfirmMigration
                | Action::Home
                | Action::Reload
                | Action::Recent(_)
                | Action::Close
                | Action::SaveThen
                | Action::Discard
                | Action::Overwrite
                | Action::SubmitPath
        )
    {
        return Err("Завершите операцию или нажмите Esc перед работой с файлом".into());
    }
    match a {
        Action::Menu => {
            s.session.modal = Modal::Menu;
        }
        Action::New => request_replace(e, s, After::New)?,
        Action::Open => request_replace(e, s, After::Open)?,
        Action::OpenBundle => request_replace(e, s, After::OpenBundle)?,
        Action::ExportBundle => start_export_bundle(e, s)?,
        Action::Home => request_replace(e, s, After::Home)?,
        Action::Reload => request_replace(e, s, After::Reload)?,
        Action::Close => request_replace(e, s, After::Close)?,
        Action::Recent(i) => request_replace(e, s, After::Recent(i))?,
        Action::Save => start_save(e, s, None, false)?,
        Action::SaveAs => start_save(e, s, None, true)?,
        Action::Migrate => begin_migration(e, s)?,
        Action::ConfirmMigration => {
            if matches!(s.session.modal, Modal::Migration { .. }) {
                let plan = s
                    .session
                    .migration
                    .as_ref()
                    .ok_or("Сначала просмотрите отчёт")?;
                let proposed = migration_suggested(&plan.source, plan.kind);
                s.session.prompt(Purpose::Migrate, proposed, true);
            }
        }
        Action::Cancel => s.session.cancel(),
        Action::SaveThen => {
            if let Modal::Dirty(a) = s.session.modal {
                start_save(e, s, Some(a), false)?
            }
        }
        Action::Discard => {
            if let Modal::Dirty(a) = s.session.modal {
                replace(e, s, a)?
            }
        }
        Action::Overwrite => {
            if let Modal::Overwrite { path, after } = s.session.modal.clone() {
                save(e, s, path, after, true)?
            }
        }
        Action::Browse => {
            if let Modal::Path {
                purpose,
                text,
                browsing: false,
                ..
            } = s.session.modal.clone()
            {
                s.session.epoch = s.session.epoch.wrapping_add(1);
                s.session.request = Some(Request {
                    epoch: s.session.epoch,
                    purpose,
                    suggested: if text.is_empty() {
                        suggested(e, s)
                    } else {
                        PathBuf::from(text)
                    },
                });
                if let Modal::Path { browsing, .. } = &mut s.session.modal {
                    *browsing = true;
                }
            }
        }
        Action::SubmitPath => {
            if let Modal::Path {
                purpose,
                text,
                browsing: false,
                ..
            } = s.session.modal.clone()
            {
                let p = normalized_target(&text, purpose)?;
                match purpose {
                    Purpose::Open => {
                        let d = read_document(&p)?;
                        install(e, s, d, Some(p), false, "Проект открыт");
                    }
                    Purpose::Save(after) => save(e, s, p, after, false)?,
                    Purpose::Migrate => save_migration(e, s, p)?,
                    Purpose::BundleExport => {
                        if s.session.dirty(e) || !s.session.bound {
                            return Err("Сначала сохраните проект".into());
                        }
                        ensure_new_target(&p)?;
                        s.session.bundle_request = Some(BundleJob::Export {
                            source: absolute(&e.path)?,
                            expected_json: e.doc.model.to_json().map_err(|e| e.to_string())?,
                            destination: p,
                            library: selected_library_root(s)?,
                        });
                        s.session.modal = Modal::BundleBusy {
                            label: "Проверка и упаковка точных версий ассетов…".into(),
                        };
                    }
                    Purpose::BundleSource => {
                        if !p.is_file() {
                            return Err("Выберите существующий комплект .ltp".into());
                        }
                        let proposed = bundle_restore_suggested(&p);
                        s.session.bundle_source = Some(p);
                        s.session.prompt(Purpose::BundleDestination, proposed, true);
                    }
                    Purpose::BundleDestination => {
                        ensure_new_target(&p)?;
                        let source = s
                            .session
                            .bundle_source
                            .clone()
                            .ok_or("Сначала выберите комплект .ltp")?;
                        s.session.bundle_request = Some(BundleJob::Restore {
                            source,
                            destination: p,
                            library: selected_library_root(s)?,
                        });
                        s.session.modal = Modal::BundleBusy {
                            label: "Проверка полного комплекта и восстановление точных версий…"
                                .into(),
                        };
                    }
                }
            }
        }
    }
    Ok(())
}
#[derive(Default)]
pub(super) struct Worker {
    pending: Option<(u64, Receiver<Option<PathBuf>>)>,
    bundle_pending: Option<Receiver<Result<BundleDone, String>>>,
}
impl Worker {
    pub(super) fn poll(&mut self, e: &mut Editor, s: &mut State) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.bundle_pending {
            match rx.try_recv() {
                Ok(outcome) => {
                    self.bundle_pending = None;
                    s.session.cancel();
                    changed = true;
                    match outcome {
                        Ok(BundleDone::Export(path)) => {
                            e.status = format!("Полный комплект сохранён: {}", path.display())
                        }
                        Ok(BundleDone::Restore(path)) => match read_document(&path) {
                            Ok(doc) => {
                                install(
                                    e,
                                    s,
                                    doc,
                                    Some(path),
                                    false,
                                    "Полный комплект восстановлен · точные версии ассетов",
                                );
                                s.asset_library_changed();
                            }
                            Err(error) => e.status = error,
                        },
                        Err(error) => e.status = format!("Комплект не установлен: {error}"),
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.bundle_pending = None;
                    s.session.cancel();
                    e.status = "Проверка комплекта прервана".into();
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.bundle_pending.is_none()
            && let Some(job) = s.session.bundle_request.take()
        {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(run_bundle(job));
            });
            self.bundle_pending = Some(rx);
        }
        if let Some((epoch, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(path) => {
                    let active = *epoch == s.session.epoch;
                    self.pending = None;
                    if active {
                        changed = true;
                        if let Modal::Path {
                            text,
                            select_all,
                            browsing,
                            ..
                        } = &mut s.session.modal
                        {
                            *browsing = false;
                            if let Some(p) = path {
                                *text = p.to_string_lossy().into_owned();
                                *select_all = false;
                                if let Err(err) = dispatch(e, s, Action::SubmitPath) {
                                    e.status = err
                                }
                            } else {
                                e.status="Выбор отменён или диалог недоступен · можно ввести путь вручную".into();
                            }
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    let active = *epoch == s.session.epoch;
                    self.pending = None;
                    if active {
                        changed = true;
                        if let Modal::Path { browsing, .. } = &mut s.session.modal {
                            *browsing = false;
                        }
                        e.status = "Диалог недоступен · укажите путь вручную".into();
                    }
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none()
            && let Some(req) = s.session.request.take()
        {
            let (tx, rx) = std::sync::mpsc::channel();
            let epoch = req.epoch;
            std::thread::spawn(move || {
                let mut d = if matches!(req.purpose, Purpose::BundleSource | Purpose::BundleExport)
                {
                    rfd::FileDialog::new().add_filter("Полный комплект landscapethat", &["ltp"])
                } else {
                    rfd::FileDialog::new().add_filter("Проект landscapethat", &["json"])
                };
                if let Some(p) = req.suggested.parent().filter(|p| p.is_dir()) {
                    d = d.set_directory(p)
                }
                let result = match req.purpose {
                    Purpose::Open => d.set_title("Открыть проект landscapethat").pick_file(),
                    Purpose::BundleSource => {
                        d.set_title("Открыть полный комплект проекта").pick_file()
                    }
                    Purpose::Save(_)
                    | Purpose::Migrate
                    | Purpose::BundleExport
                    | Purpose::BundleDestination => {
                        if let Some(n) = req.suggested.file_name().and_then(|n| n.to_str()) {
                            d = d.set_file_name(n);
                        }
                        d.set_title(match req.purpose {
                            Purpose::Migrate => "Создать новую копию проекта",
                            Purpose::BundleExport => "Сохранить полный комплект проекта",
                            Purpose::BundleDestination => "Создать восстановленную копию проекта",
                            _ => "Сохранить проект landscapethat",
                        })
                        .save_file()
                    }
                };
                let _ = tx.send(result);
            });
            self.pending = Some((epoch, rx));
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::{Artifact, Command};
    fn fixture() -> (Editor, State, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "landscape-session-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let e = Editor {
            doc: Document::new().unwrap(),
            path: dir.join("placeholder.lndscp.json"),
            status: String::new(),
            offset: 0,
            load_epoch: 0,
            native: true,
        };
        let mut s = State::default();
        s.session.config = Some(dir.join("recents.json"));
        (e, s, dir)
    }
    fn path(e: &mut Editor, s: &mut State, purpose: Purpose, path: &Path) -> Result<(), String> {
        s.session.modal = Modal::Path {
            purpose,
            text: path.to_string_lossy().into_owned(),
            select_all: false,
            browsing: false,
        };
        dispatch(e, s, Action::SubmitPath)
    }
    fn append(e: &mut Editor, text: &str) {
        e.doc
            .model
            .execute(Command::Append(Artifact::Note { text: text.into() }))
            .unwrap();
    }
    #[test]
    fn p1_click_draft_blocks_file_replacement_and_save_then() {
        let (mut e, mut s, dir) = fixture();
        s.scene_primary = true;
        s.tool = super::super::visual::Tool::Path;
        s.draft = vec![geometry::Point2::new(1., 2.), geometry::Point2::new(3., 4.)];
        let draft = s.draft.clone();
        let original = e.doc.model.to_json().unwrap();
        let path = e.path.clone();
        let epoch = e.load_epoch;
        for action in [
            Action::New,
            Action::Open,
            Action::Home,
            Action::Close,
            Action::Reload,
            Action::Recent(0),
            Action::Save,
            Action::SaveAs,
            Action::Migrate,
            Action::ConfirmMigration,
            Action::SaveThen,
            Action::Discard,
            Action::Overwrite,
            Action::SubmitPath,
        ] {
            assert!(dispatch(&mut e, &mut s, action).is_err());
            assert_eq!(s.draft, draft);
            assert_eq!(e.doc.model.to_json().unwrap(), original);
            assert_eq!(e.path, path);
            assert_eq!(e.load_epoch, epoch);
            assert!(!s.session.exit_requested);
        }
        assert!(!path.exists());
        s.draft.clear();
        dispatch(&mut e, &mut s, Action::New).unwrap();
        assert!(s.draft.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn real_project_file_session_and_history_identity() {
        let (mut e, mut s, dir) = fixture();
        let a = dir.join("a.lndscp.json");
        let b = dir.join("b.lndscp.json");
        append(&mut e, "Первая идея");
        assert!(s.dirty(&e));
        path(&mut e, &mut s, Purpose::Save(None), &a).unwrap();
        assert!(!s.dirty(&e));
        assert!(s.session.bound);
        let saved = std::fs::read(&a).unwrap();
        append(&mut e, "Вторая идея");
        assert!(s.dirty(&e));
        e.doc.model.undo().unwrap();
        assert!(!s.dirty(&e));
        e.doc.model.redo().unwrap();
        assert!(s.dirty(&e));
        path(&mut e, &mut s, Purpose::Save(None), &b).unwrap();
        assert_eq!(e.path, b);
        assert_eq!(std::fs::read(&a).unwrap(), saved);
        assert!(!s.dirty(&e));
        append(&mut e, "Не сохранять");
        dispatch(&mut e, &mut s, Action::Recent(1)).unwrap();
        assert!(matches!(s.session.modal, Modal::Dirty(_)));
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert!(s.dirty(&e));
        assert_eq!(e.path, b);
        dispatch(&mut e, &mut s, Action::Recent(1)).unwrap();
        dispatch(&mut e, &mut s, Action::Discard).unwrap();
        assert_eq!(e.path, a);
        assert!(!s.dirty(&e));
        assert_eq!(e.doc.model.records().len(), 1);
        assert!(!e.doc.model.can_undo());
        let recent: Vec<PathBuf> =
            serde_json::from_slice(&std::fs::read(dir.join("recents.json")).unwrap()).unwrap();
        assert_eq!(recent, [a.clone(), b.clone()]);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn p2_migration_preview_cancel_exclusive_copy_and_reopen() {
        let (mut e, mut s, dir) = fixture();
        let source = dir.join("legacy.lndscp.json");
        let occupied = dir.join("occupied.lndscp.json");
        let target = dir.join("new-geometry2.lndscp.json");
        let raw = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/p0/P0-01-flat-junctions.lndscp.json"
        ));
        std::fs::write(&source, raw).unwrap();
        std::fs::write(&occupied, b"sentinel").unwrap();
        path(&mut e, &mut s, Purpose::Open, &source).unwrap();
        let before = e.doc.model.to_json().unwrap();
        let revision = e.doc.model.revision();
        assert!(e.doc.model.geometry_v2_view().is_none());
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        assert!(matches!(s.session.modal, Modal::Migration { .. }));
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        assert_eq!(e.doc.model.revision(), revision);
        assert!(!target.exists());
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert!(s.session.migration.is_none());
        assert_eq!(std::fs::read(&source).unwrap(), raw);
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        dispatch(&mut e, &mut s, Action::ConfirmMigration).unwrap();
        // Bypass the asynchronous native picker in this localized file-session
        // test; no original or existing destination may ever be overwritten.
        assert!(path(&mut e, &mut s, Purpose::Migrate, &source).is_err());
        assert!(path(&mut e, &mut s, Purpose::Migrate, &occupied).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), raw);
        assert_eq!(std::fs::read(&occupied).unwrap(), b"sentinel");
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        // Whitespace alone changes the exact source SHA-256 but not its model.
        let mut changed = raw.to_vec();
        changed.extend_from_slice(b"\n ");
        std::fs::write(&source, &changed).unwrap();
        assert!(path(&mut e, &mut s, Purpose::Migrate, &target).is_err());
        assert!(!target.exists());
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        std::fs::write(&source, raw).unwrap();
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        dispatch(&mut e, &mut s, Action::ConfirmMigration).unwrap();
        path(&mut e, &mut s, Purpose::Migrate, &target).unwrap();
        assert_eq!(e.path, target);
        assert_eq!(std::fs::read(&source).unwrap(), raw);
        assert_eq!(std::fs::read(&occupied).unwrap(), b"sentinel");
        assert!(e.doc.model.geometry_v2_view().is_some());
        assert_eq!(e.doc.model.schema_version(), 16);
        assert!(!s.dirty(&e));
        let migrated = std::fs::read_to_string(&target).unwrap();
        path(&mut e, &mut s, Purpose::Open, &target).unwrap();
        assert_eq!(e.doc.model.to_json().unwrap(), migrated);
        let receipt = e
            .doc
            .model
            .geometry_v2_view()
            .unwrap()
            .migration_receipt
            .as_ref()
            .unwrap();
        assert_eq!(receipt.source_schema, 13);
        assert_eq!(receipt.source_size_bytes, raw.len() as u64);
        assert_eq!(receipt.source_sha256, digest_text(&digest(raw)));
        assert_eq!(
            receipt.source_sha256,
            "aac2afb4b37134a112b74842662b0eaefe49d9c01d048416e338a8f4b7466194"
        );
        assert!(!s.dirty(&e));
        assert!(
            !std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(Result::ok)
                .any(|p| p
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".lndscp-migrate-"))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn p3_explicit_composition_copy_preserves_native_v16_geometry_and_raw_source() {
        let (mut e, mut s, dir) = fixture();
        let source = dir.join("native16.lndscp.json");
        let occupied = dir.join("occupied.lndscp.json");
        let target = dir.join("native17.lndscp.json");
        let raw = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/p2/evidence/native-width-hole.lndscp.json"
        ));
        std::fs::write(&source, raw).unwrap();
        std::fs::write(&occupied, b"sentinel").unwrap();
        path(&mut e, &mut s, Purpose::Open, &source).unwrap();
        let before = e.doc.model.to_json().unwrap();
        assert_eq!(e.doc.model.schema_version(), 16);
        assert!(e.doc.model.composition_view().is_none());
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        assert!(matches!(
            s.session.modal,
            Modal::Migration {
                kind: MigrationKind::Composition,
                ..
            }
        ));
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        assert!(!target.exists());
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        dispatch(&mut e, &mut s, Action::ConfirmMigration).unwrap();
        assert!(path(&mut e, &mut s, Purpose::Migrate, &source).is_err());
        assert!(path(&mut e, &mut s, Purpose::Migrate, &occupied).is_err());
        let mut changed = raw.to_vec();
        changed.push(b' ');
        std::fs::write(&source, changed).unwrap();
        assert!(path(&mut e, &mut s, Purpose::Migrate, &target).is_err());
        assert!(!target.exists());
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        std::fs::write(&source, raw).unwrap();
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        dispatch(&mut e, &mut s, Action::ConfirmMigration).unwrap();
        path(&mut e, &mut s, Purpose::Migrate, &target).unwrap();
        assert_eq!(e.doc.model.schema_version(), 17);
        let receipt = e
            .doc
            .model
            .composition_view()
            .unwrap()
            .migration_receipt
            .as_ref()
            .unwrap();
        assert_eq!(receipt.source_schema, 16);
        assert_eq!(receipt.source_size_bytes, raw.len() as u64);
        assert_eq!(receipt.source_sha256, digest_text(&digest(raw)));
        assert_eq!(
            receipt.source_sha256,
            "e704ab8adb91a5218bb5f6946ea97fa2524d647d1bd05baf0b228ee145b7a380"
        );
        assert_eq!(std::fs::read(&source).unwrap(), raw);
        assert_eq!(std::fs::read(&occupied).unwrap(), b"sentinel");
        let saved = std::fs::read_to_string(&target).unwrap();
        let previous: serde_json::Value = serde_json::from_str(&before).unwrap();
        let mut now: serde_json::Value = serde_json::from_str(&saved).unwrap();
        now.as_object_mut()
            .unwrap()
            .remove("composition_v1")
            .expect("schema 17 composition envelope");
        now["schema_version"] = serde_json::json!(16);
        assert_eq!(
            now, previous,
            "all P2 authored geometry, topology, source and legacy data preserved"
        );
        path(&mut e, &mut s, Purpose::Open, &target).unwrap();
        assert_eq!(e.doc.model.to_json().unwrap(), saved);
        assert!(!s.dirty(&e));
        assert_eq!(
            MigrationKind::for_model(&e.doc.model).unwrap(),
            MigrationKind::AssetStudio
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn p4_native_explicit_copy_preserves_actual_frozen_p3_project_and_receipts() {
        let (mut e, mut s, dir) = fixture();
        let source = dir.join("source17.lndscp.json");
        let target = dir.join("copy18.lndscp.json");
        let occupied = dir.join("occupied.lndscp.json");
        let raw =
            include_bytes!("../../../../tests/p3/evidence/actual-frozen-variants.lndscp.json");
        std::fs::write(&source, raw).unwrap();
        std::fs::write(&occupied, b"do not replace").unwrap();
        path(&mut e, &mut s, Purpose::Open, &source).unwrap();
        let previous = e.doc.model.to_json().unwrap();
        assert_eq!(previous.as_bytes(), raw);
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        assert!(matches!(
            s.session.modal,
            Modal::Migration {
                kind: MigrationKind::AssetStudio,
                ..
            }
        ));
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert!(!target.exists());
        assert_eq!(e.doc.model.to_json().unwrap(), previous);
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        dispatch(&mut e, &mut s, Action::ConfirmMigration).unwrap();
        assert!(path(&mut e, &mut s, Purpose::Migrate, &source).is_err());
        assert!(path(&mut e, &mut s, Purpose::Migrate, &occupied).is_err());
        path(&mut e, &mut s, Purpose::Migrate, &target).unwrap();
        let actual = std::fs::read_to_string(&target).unwrap();
        let mut old: serde_json::Value = serde_json::from_str(&actual).unwrap();
        let envelope = old
            .as_object_mut()
            .unwrap()
            .remove("asset_catalog_v1")
            .expect("schema18 envelope");
        assert_eq!(
            envelope["migration_receipt"]["source_sha256"],
            digest_text(&digest(raw))
        );
        assert_eq!(
            envelope["migration_receipt"]["source_size_bytes"],
            raw.len() as u64
        );
        old["schema_version"] = serde_json::json!(17);
        assert_eq!(
            old,
            serde_json::from_str::<serde_json::Value>(&previous).unwrap()
        );
        assert_eq!(std::fs::read(&source).unwrap(), raw);
        assert_eq!(std::fs::read(&occupied).unwrap(), b"do not replace");
        path(&mut e, &mut s, Purpose::Open, &target).unwrap();
        assert_eq!(e.doc.model.to_json().unwrap(), actual);
        assert_eq!(e.doc.model.schema_version(), 18);
        assert!(!s.dirty(&e));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn p5_native_explicit_copy_preserves_actual_frozen_p4_project_and_receipts() {
        let (mut e, mut s, dir) = fixture();
        let source = dir.join("source18.lndscp.json");
        let target = dir.join("copy19.lndscp.json");
        let occupied = dir.join("occupied.lndscp.json");
        let raw = include_bytes!("../../../../tests/p4/fixtures/portable-small.json");
        std::fs::write(&source, raw).unwrap();
        std::fs::write(&occupied, b"do not replace").unwrap();
        path(&mut e, &mut s, Purpose::Open, &source).unwrap();
        let previous = e.doc.model.to_json().unwrap();
        assert_eq!(previous.as_bytes(), raw);
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        assert!(matches!(
            s.session.modal,
            Modal::Migration {
                kind: MigrationKind::Detail,
                ..
            }
        ));
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert!(!target.exists());
        assert_eq!(e.doc.model.to_json().unwrap(), previous);
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        dispatch(&mut e, &mut s, Action::ConfirmMigration).unwrap();
        assert!(path(&mut e, &mut s, Purpose::Migrate, &source).is_err());
        assert!(path(&mut e, &mut s, Purpose::Migrate, &occupied).is_err());
        path(&mut e, &mut s, Purpose::Migrate, &target).unwrap();
        let actual = std::fs::read_to_string(&target).unwrap();
        let mut old: serde_json::Value = serde_json::from_str(&actual).unwrap();
        let envelope = old
            .as_object_mut()
            .unwrap()
            .remove("detail_v1")
            .expect("schema19 envelope");
        assert_eq!(envelope["migration_receipt"]["source_schema"], 18);
        assert_eq!(
            envelope["migration_receipt"]["source_sha256"],
            digest_text(&digest(raw))
        );
        assert_eq!(
            envelope["migration_receipt"]["source_size_bytes"],
            raw.len() as u64
        );
        old["schema_version"] = serde_json::json!(18);
        assert_eq!(
            old,
            serde_json::from_str::<serde_json::Value>(&previous).unwrap()
        );
        assert_eq!(std::fs::read(&source).unwrap(), raw);
        assert_eq!(std::fs::read(&occupied).unwrap(), b"do not replace");
        path(&mut e, &mut s, Purpose::Open, &target).unwrap();
        assert_eq!(e.doc.model.to_json().unwrap(), actual);
        assert_eq!(e.doc.model.schema_version(), 19);
        assert!(!s.dirty(&e));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn p6_migration_checks_source_and_preserves_every_v19_field() {
        let (mut e, mut s, dir) = fixture();
        let source = dir.join("source19.lndscp.json");
        let target = dir.join("copy20.lndscp.json");
        let occupied = dir.join("occupied.lndscp.json");
        let raw18 = include_bytes!("../../../../tests/p4/fixtures/portable-small.json");
        let old = project::Project::from_json(std::str::from_utf8(raw18).unwrap()).unwrap();
        let (old, _) = old
            .migrate_detail_copy_with_receipt(project::detail::DetailMigrationReceipt {
                source_schema: 18,
                source_sha256: digest_text(&digest(raw18)),
                source_size_bytes: raw18.len() as u64,
            })
            .unwrap();
        let raw = old.to_json().unwrap();
        std::fs::write(&source, &raw).unwrap();
        std::fs::write(&occupied, b"unchanged").unwrap();
        path(&mut e, &mut s, Purpose::Open, &source).unwrap();
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        assert!(matches!(
            s.session.modal,
            Modal::Migration {
                kind: MigrationKind::Living,
                ..
            }
        ));
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert_eq!(e.doc.model.to_json().unwrap(), raw);
        dispatch(&mut e, &mut s, Action::Migrate).unwrap();
        dispatch(&mut e, &mut s, Action::ConfirmMigration).unwrap();
        assert!(path(&mut e, &mut s, Purpose::Migrate, &source).is_err());
        assert!(path(&mut e, &mut s, Purpose::Migrate, &occupied).is_err());
        path(&mut e, &mut s, Purpose::Migrate, &target).unwrap();
        let actual = std::fs::read_to_string(&target).unwrap();
        let mut reduced: serde_json::Value = serde_json::from_str(&actual).unwrap();
        let living = reduced
            .as_object_mut()
            .unwrap()
            .remove("living_v1")
            .expect("schema20 envelope");
        assert_eq!(living["migration_receipt"]["source_schema"], 19);
        assert_eq!(
            living["migration_receipt"]["source_sha256"],
            digest_text(&digest(raw.as_bytes()))
        );
        reduced["schema_version"] = serde_json::json!(19);
        assert_eq!(
            reduced,
            serde_json::from_str::<serde_json::Value>(&raw).unwrap()
        );
        assert_eq!(std::fs::read_to_string(&source).unwrap(), raw);
        assert_eq!(std::fs::read(&occupied).unwrap(), b"unchanged");
        path(&mut e, &mut s, Purpose::Open, &target).unwrap();
        assert_eq!(e.doc.model.to_json().unwrap(), actual);
        assert_eq!(e.doc.model.schema_version(), 20);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn p5_complete_bundle_file_session_refuses_existing_destination_and_roundtrips_exact_saved_json()
     {
        let (mut e, mut s, dir) = fixture();
        dispatch(&mut e, &mut s, Action::New).unwrap();
        let source = dir.join("source.lndscp.json");
        let bundle = dir.join("source.ltp");
        let restored = dir.join("restored.lndscp.json");
        let occupied = dir.join("occupied.lndscp.json");
        let library = dir.join("library");
        std::fs::create_dir(&library).unwrap();
        path(&mut e, &mut s, Purpose::Save(None), &source).unwrap();
        let saved = std::fs::read(&source).unwrap();
        let expected = e.doc.model.to_json().unwrap();
        std::fs::write(&occupied, b"do not overwrite").unwrap();
        assert!(
            run_bundle(BundleJob::Export {
                source: source.clone(),
                expected_json: expected.clone(),
                destination: occupied.clone(),
                library: library.clone()
            })
            .is_err()
        );
        assert!(matches!(
            run_bundle(BundleJob::Export {
                source: source.clone(),
                expected_json: expected,
                destination: bundle.clone(),
                library: library.clone()
            })
            .unwrap(),
            BundleDone::Export(_)
        ));
        assert!(
            run_bundle(BundleJob::Restore {
                source: bundle.clone(),
                destination: occupied.clone(),
                library: library.clone()
            })
            .is_err()
        );
        assert!(matches!(
            run_bundle(BundleJob::Restore {
                source: bundle,
                destination: restored.clone(),
                library
            })
            .unwrap(),
            BundleDone::Restore(_)
        ));
        assert_eq!(std::fs::read(restored).unwrap(), saved);
        assert_eq!(std::fs::read(source).unwrap(), saved);
        assert_eq!(std::fs::read(occupied).unwrap(), b"do not overwrite");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn p6_native_new_creates_living_without_changing_legacy_constructor() {
        let (mut e, mut s, dir) = fixture();
        assert!(e.doc.model.geometry_v2_view().is_none());
        dispatch(&mut e, &mut s, Action::New).unwrap();
        assert_eq!(e.doc.model.schema_version(), 20);
        assert!(e.doc.model.living_view().is_some());
        assert!(e.doc.model.detail_view().is_some());
        assert!(e.doc.model.geometry_v2_view().is_some());
        assert!(e.doc.model.composition_view().is_some());
        assert!(e.doc.model.asset_catalog_view().is_some());
        assert!(!s.session.bound);
        assert!(!s.dirty(&e));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn invalid_open_and_overwrite_never_destroy_existing_data() {
        let (mut e, mut s, dir) = fixture();
        let a = dir.join("a.json");
        let bad = dir.join("bad.json");
        let occupied = dir.join("occupied.json");
        append(&mut e, "Сохраняемая идея");
        path(&mut e, &mut s, Purpose::Save(None), &a).unwrap();
        let before = e.doc.model.to_json().unwrap();
        std::fs::write(&bad, b"invalid").unwrap();
        assert!(path(&mut e, &mut s, Purpose::Open, &bad).is_err());
        assert_eq!(e.path, a);
        assert_eq!(e.doc.model.to_json().unwrap(), before);
        std::fs::write(&occupied, b"sentinel").unwrap();
        path(&mut e, &mut s, Purpose::Save(None), &occupied).unwrap();
        assert!(matches!(s.session.modal, Modal::Overwrite { .. }));
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert_eq!(std::fs::read(&occupied).unwrap(), b"sentinel");
        std::fs::write(&a, b"external edit").unwrap();
        dispatch(&mut e, &mut s, Action::Save).unwrap();
        assert!(matches!(s.session.modal, Modal::Overwrite { .. }));
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"external edit");
        dispatch(&mut e, &mut s, Action::Save).unwrap();
        dispatch(&mut e, &mut s, Action::Overwrite).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), before);
        append(&mut e, "Ещё идея");
        dispatch(&mut e, &mut s, Action::Close).unwrap();
        assert!(matches!(s.session.modal, Modal::Dirty(After::Close)));
        dispatch(&mut e, &mut s, Action::Cancel).unwrap();
        assert!(!s.session.exit_requested);
        dispatch(&mut e, &mut s, Action::Close).unwrap();
        dispatch(&mut e, &mut s, Action::SaveThen).unwrap();
        assert!(s.session.exit_requested);
        assert!(std::fs::read_to_string(&a).unwrap().contains("Ещё идея"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
