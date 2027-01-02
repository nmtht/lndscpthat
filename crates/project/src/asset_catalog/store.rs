//! User-selected local immutable package store and bounded complete project
//! bundle. No archives, extraction paths, network, or implicit latest version.
use super::*;
use asset_format::{MAX_PACKAGE_BYTES, validate_package};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub const MAX_BUNDLE_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_BUNDLE_PROJECT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_BUNDLE_DEPENDENCIES: usize = 4096;
const MAX_LIBRARY_ENTRIES: usize = 8192;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub struct PackageStoreError(pub String);
impl fmt::Display for PackageStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Библиотека: {}", self.0)
    }
}
impl Error for PackageStoreError {}
impl From<io::Error> for PackageStoreError {
    fn from(e: io::Error) -> Self {
        Self(e.to_string())
    }
}
impl From<ProjectError> for PackageStoreError {
    fn from(e: ProjectError) -> Self {
        Self(e.to_string())
    }
}
impl From<asset_format::AssetError> for PackageStoreError {
    fn from(e: asset_format::AssetError) -> Self {
        Self(e.to_string())
    }
}
fn err(message: impl Into<String>) -> PackageStoreError {
    PackageStoreError(message.into())
}
type Result<T> = std::result::Result<T, PackageStoreError>;
#[derive(Clone, Debug)]
pub struct PackageLibrary {
    root: PathBuf,
}
#[derive(Clone, Debug)]
pub enum PackageResolution {
    Ready(Arc<ValidatedPackage>),
    Missing,
    Invalid(String),
}
#[derive(Clone, Debug, Default)]
pub struct LibraryScan {
    pub packages: Vec<AssetVersionIdentity>,
    pub manifests: Vec<(AssetVersionIdentity, PackageManifestV1)>,
    pub issues: Vec<String>,
}
fn version_key(id: &AssetVersionIdentity) -> String {
    // IDs validated as canonical ASCII slug, version numbers explicit. This
    // key is not a path derived from supplier metadata.
    sha(format!(
        "{}\0{}\0{}.{}.{}",
        id.asset_id, id.variant_id, id.version.major, id.version.minor, id.version.patch
    )
    .as_bytes())
}
fn filename(id: &AssetVersionIdentity) -> String {
    format!("{}-{}.lta", version_key(id), id.package_sha256)
}
fn safe_filename(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".lta") else {
        return false;
    };
    let Some((version, digest)) = stem.split_once('-') else {
        return false;
    };
    valid_sha(version) && valid_sha(digest)
}
fn normal_dir(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        Err(err("Корень библиотеки должен быть обычным каталогом"))
    } else {
        Ok(())
    }
}
fn read_regular_bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > limit as u64 {
        return Err(err("Недопустимый файл или превышен размер"));
    }
    let mut out = Vec::with_capacity(meta.len() as usize);
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut out)?;
    if out.len() > limit || out.len() as u64 != meta.len() {
        return Err(err("Файл изменился или превышен размер"));
    }
    Ok(out)
}
struct RemoveOnDrop(PathBuf);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl PackageLibrary {
    /// Choose a library root explicitly. Does not read anything or create it.
    pub fn at(path: impl AsRef<Path>) -> Self {
        Self {
            root: path.as_ref().to_path_buf(),
        }
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let s = Self::at(path);
        fs::create_dir_all(&s.root)?;
        normal_dir(&s.root)?;
        Ok(s)
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    fn entries(&self) -> Result<Vec<(String, PathBuf)>> {
        normal_dir(&self.root)?;
        let mut out = vec![];
        for entry in fs::read_dir(&self.root)? {
            let e = entry?;
            let name = e.file_name().to_string_lossy().into_owned();
            // Ignore unrelated files, including private staged temp names.
            // Any .lta filename must have the canonical safe form.
            if !name.ends_with(".lta") {
                continue;
            }
            if out.len() >= MAX_LIBRARY_ENTRIES {
                return Err(err("Слишком много пакетов в библиотеке"));
            }
            out.push((name, e.path()));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }
    pub fn scan(&self) -> Result<LibraryScan> {
        let mut report = LibraryScan::default();
        let entries = self.entries()?;
        let mut version_counts = BTreeMap::<String, usize>::new();
        for (name, _) in &entries {
            if safe_filename(name) {
                *version_counts.entry(name[..64].to_owned()).or_default() += 1;
            }
        }
        for (name, path) in entries {
            let result = (|| {
                if !safe_filename(&name) {
                    return Err(err("Неверное имя файла пакета"));
                }
                if version_counts[&name[..64]] != 1 {
                    return Err(err("Коллизия версий в библиотеке"));
                }
                let bytes = read_regular_bounded(&path, MAX_PACKAGE_BYTES)?;
                let package = validate_package(&bytes)?;
                let id = package.identity();
                if filename(id) != name {
                    return Err(err("Имя, хэш или версия пакета не совпадают"));
                }
                Ok((id.clone(), package.manifest().clone()))
            })();
            match result {
                Ok((id, manifest)) => {
                    report.packages.push(id.clone());
                    report.manifests.push((id, manifest));
                }
                Err(e) => report.issues.push(format!("{name}: {e}")),
            }
        }
        report.packages.sort();
        report.manifests.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(report)
    }
    pub fn resolve(&self, id: &AssetVersionIdentity) -> PackageResolution {
        if !id.valid() {
            return PackageResolution::Invalid("Некорректная идентичность ассета".into());
        }
        match fs::symlink_metadata(&self.root) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return PackageResolution::Missing,
            Err(e) => return PackageResolution::Invalid(e.to_string()),
            Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
                return PackageResolution::Invalid("Недопустимый корень библиотеки".into());
            }
            _ => {}
        }
        let path = self.root.join(filename(id));
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return PackageResolution::Missing,
            Err(e) => return PackageResolution::Invalid(e.to_string()),
            _ => {}
        }
        let result = (|| {
            let bytes = read_regular_bounded(&path, MAX_PACKAGE_BYTES)?;
            if sha(&bytes) != id.package_sha256 {
                return Err(err("SHA-256 пакета не совпадает"));
            }
            let package = validate_package(&bytes)?;
            if package.identity() != id {
                return Err(err("Идентичность пакета не совпадает"));
            }
            Ok(Arc::new(package))
        })();
        match result {
            Ok(p) => PackageResolution::Ready(p),
            Err(e) => PackageResolution::Invalid(e.to_string()),
        }
    }
    /// One immutable package install; exact byte-identical version is no-op.
    /// An existing same-version/different-SHA entry is a conflict; no overwrite.
    pub fn import(&self, package: &ValidatedPackage) -> Result<bool> {
        self.install_raw_batch(&[(package.identity().clone(), package.bytes())])
            .map(|n| n > 0)
    }
    fn lock(&self) -> Result<RemoveOnDrop> {
        normal_dir(&self.root)?;
        let path = self.root.join(".lta-import.lock");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| err(format!("Не удалось получить блокировку импорта: {e}")))?;
        let guard = RemoveOnDrop(path);
        writeln!(file, "{}", std::process::id())?;
        file.sync_all()?;
        Ok(guard)
    }
    /// All packages already independently validated before entry. Recheck
    /// identities, full byte digests and collisions under a single exclusive
    /// store lock before creating anything. Stage each new file, then use
    /// hard_link as atomic no-clobber publication. On any failure remove only
    /// files this transaction actually created, never existing library data.
    fn install_raw_batch(&self, packages: &[(AssetVersionIdentity, &[u8])]) -> Result<usize> {
        let _lock = self.lock()?;
        let entries = self.entries()?;
        let mut installed_keys = BTreeMap::<String, String>::new();
        for (name, _) in &entries {
            if safe_filename(name) {
                let key = name[..64].to_owned();
                if installed_keys.insert(key, name.clone()).is_some() {
                    return Err(err("Коллизия версий в библиотеке"));
                }
            }
        }
        let mut incoming = BTreeSet::new();
        let mut to_install = vec![];
        for (id, bytes) in packages {
            if !id.valid()
                || bytes.len() > MAX_PACKAGE_BYTES
                || sha(bytes) != id.package_sha256
                || !incoming.insert(version_key(id))
            {
                return Err(err("Некорректный или повторный пакет"));
            }
            let name = filename(id);
            match installed_keys.get(&version_key(id)) {
                Some(existing) if existing != &name => {
                    return Err(err(
                        "Та же версия имеет другой SHA-256; создайте новую версию",
                    ));
                }
                Some(_) => {
                    let raw = read_regular_bounded(&self.root.join(&name), MAX_PACKAGE_BYTES)?;
                    if raw.as_slice() != *bytes {
                        return Err(err("Существующий пакет повреждён; не перезаписывается"));
                    }
                }
                None => to_install.push((name, *bytes)),
            }
        }
        if entries.len().saturating_add(to_install.len()) > MAX_LIBRARY_ENTRIES {
            return Err(err("Превышен лимит библиотеки"));
        }
        let mut staged = vec![];
        for (name, bytes) in to_install {
            let mut pair = None;
            for _ in 0..100 {
                let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
                let path = self
                    .root
                    .join(format!(".lta-stage-{}-{seq}", std::process::id()));
                match OpenOptions::new().write(true).create_new(true).open(&path) {
                    Ok(file) => {
                        pair = Some((RemoveOnDrop(path), file));
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            let (guard, mut file) =
                pair.ok_or_else(|| err("Не удалось создать временный пакет"))?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            staged.push((guard, self.root.join(name)));
        }
        let mut published = vec![];
        for (temp, target) in &staged {
            if let Err(e) = fs::hard_link(&temp.0, target) {
                for path in &published {
                    let _ = fs::remove_file(path);
                }
                return Err(err(format!("Не удалось атомарно установить пакет: {e}")));
            }
            published.push(target.clone());
        }
        Ok(published.len())
    }
}

/// Exact plain JSON string plus complete, sorted dependency closure. The
/// private bytes are validated sequentially so a bundle cannot hold hundreds
/// of already-decoded meshes/textures in memory at verification time.
#[derive(Clone, Debug)]
pub struct VerifiedProjectBundle {
    project_json: String,
    dependencies: Vec<(AssetVersionIdentity, Vec<u8>)>,
}
impl VerifiedProjectBundle {
    pub fn project_json(&self) -> &str {
        &self.project_json
    }
    pub fn dependencies(&self) -> impl Iterator<Item = (&AssetVersionIdentity, &[u8])> {
        self.dependencies.iter().map(|(id, b)| (id, b.as_slice()))
    }
    pub fn install(&self, library: &PackageLibrary) -> Result<usize> {
        let refs = self
            .dependencies
            .iter()
            .map(|(id, b)| (id.clone(), b.as_slice()))
            .collect::<Vec<_>>();
        library.install_raw_batch(&refs)
    }
}
fn check_license(pin: &crate::detail::PackageDependencyRef<'_>) -> Result<()> {
    if !pin
        .manifest
        .license
        .as_ref()
        .is_some_and(|l| l.redistribution_permitted)
    {
        return Err(err(format!(
            "Нет разрешения на перенос пакета {}",
            pin.manifest.name
        )));
    }
    Ok(())
}
fn check_project(json: &str) -> Result<Project> {
    if json.len() > MAX_BUNDLE_PROJECT_BYTES {
        return Err(err("Превышен размер проекта"));
    }
    let p = Project::from_json(json)?;
    if !matches!(
        p.schema_version(),
        ASSET_CATALOG_SCHEMA | DETAIL_SCHEMA | LIVING_SCHEMA
    ) {
        return Err(err(
            "Для комплекта нужна сохранённая копия формата 18, 19 или 20",
        ));
    }
    Ok(p)
}
/// LTP1 | little-endian JSON length u64 | SHA-256 hex [64] | exact JSON |
/// little-endian count u32 | repeated SHA-256 hex [64], length u64, exact LTA.
pub fn build_project_bundle(project_json: &str, library: &PackageLibrary) -> Result<Vec<u8>> {
    let project = check_project(project_json)?;
    let deps = project.package_dependency_refs();
    if deps.len() > MAX_BUNDLE_DEPENDENCIES {
        return Err(err("Слишком много зависимостей"));
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"LTP1");
    out.extend_from_slice(&(project_json.len() as u64).to_le_bytes());
    out.extend_from_slice(sha(project_json.as_bytes()).as_bytes());
    out.extend_from_slice(project_json.as_bytes());
    out.extend_from_slice(&(deps.len() as u32).to_le_bytes());
    for pin in deps {
        check_license(&pin)?;
        let package = match library.resolve(pin.identity) {
            PackageResolution::Ready(package) => package,
            PackageResolution::Missing => {
                return Err(err(format!(
                    "Отсутствует точный пакет {}",
                    pin.manifest.name
                )));
            }
            PackageResolution::Invalid(e) => return Err(err(e)),
        };
        if package.manifest() != pin.manifest {
            return Err(err("Замороженный паспорт и пакет различаются"));
        }
        let bytes = package.bytes();
        if out
            .len()
            .checked_add(72 + bytes.len())
            .is_none_or(|n| n > MAX_BUNDLE_BYTES)
        {
            return Err(err("Превышен размер комплекта"));
        }
        out.extend_from_slice(pin.identity.package_sha256.as_bytes());
        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    Ok(out)
}
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(|| err("Переполнение длины"))?;
        let b = self
            .data
            .get(self.at..end)
            .ok_or_else(|| err("Комплект обрезан"))?;
        self.at = end;
        Ok(b)
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("length"),
        ))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("length"),
        ))
    }
    fn digest(&mut self) -> Result<&'a str> {
        let d = std::str::from_utf8(self.take(64)?).map_err(|_| err("Неверный SHA-256"))?;
        if !valid_sha(d) {
            return Err(err("Неверный SHA-256"));
        }
        Ok(d)
    }
}
pub fn read_project_bundle(bytes: &[u8]) -> Result<VerifiedProjectBundle> {
    if bytes.len() > MAX_BUNDLE_BYTES {
        return Err(err("Превышен размер комплекта"));
    }
    let mut r = Reader { data: bytes, at: 0 };
    if r.take(4)? != b"LTP1" {
        return Err(err("Неизвестный формат комплекта"));
    }
    let n = r.u64()?;
    if n == 0 || n > MAX_BUNDLE_PROJECT_BYTES as u64 {
        return Err(err("Неверный размер проекта"));
    }
    let hash = r.digest()?;
    let json = r.take(n as usize)?;
    if sha(json) != hash {
        return Err(err("SHA-256 проекта не совпадает"));
    }
    let json = std::str::from_utf8(json).map_err(|_| err("Проект не UTF-8"))?;
    let project = check_project(json)?;
    let deps = project.package_dependency_refs();
    let count = r.u32()? as usize;
    if count != deps.len() || count > MAX_BUNDLE_DEPENDENCIES {
        return Err(err("Неполный или избыточный комплект"));
    }
    let mut verified = vec![];
    for pin in deps {
        check_license(&pin)?;
        let digest = r.digest()?;
        if digest != pin.identity.package_sha256 {
            return Err(err("Неверный порядок или хэш зависимости"));
        }
        let n = r.u64()?;
        if n == 0 || n > MAX_PACKAGE_BYTES as u64 {
            return Err(err("Неверный размер зависимости"));
        }
        let data = r.take(n as usize)?;
        if sha(data) != digest {
            return Err(err("SHA-256 зависимости не совпадает"));
        }
        let package = validate_package(data)?;
        if package.identity() != pin.identity || package.manifest() != pin.manifest {
            return Err(err("Зависимость не соответствует паспорту"));
        }
        verified.push((pin.identity.clone(), data.to_vec()));
    }
    if r.at != bytes.len() {
        return Err(err("Лишние байты комплекта"));
    }
    Ok(VerifiedProjectBundle {
        project_json: json.to_owned(),
        dependencies: verified,
    })
}
/// Verifies the complete bundle before library writes. The destination
/// project file is chosen separately; returning raw bytes never overwrites it.
pub fn restore_project_bundle(bytes: &[u8], library: &PackageLibrary) -> Result<String> {
    let bundle = read_project_bundle(bytes)?;
    bundle.install(library)?;
    Ok(bundle.project_json)
}
