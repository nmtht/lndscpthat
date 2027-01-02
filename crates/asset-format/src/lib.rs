//! Independent bounded, immutable, content-addressed asset package format.
mod glb;
mod ies;
mod material;
mod wire;
pub use glb::*;
pub use ies::*;
pub use material::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, sync::Arc};
pub use wire::*;

pub const MAX_PACKAGE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_RESOURCE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_RESOURCES: usize = 64;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetError(pub String);
impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Ассет: {}", self.0)
    }
}
impl std::error::Error for AssetError {}
pub(crate) fn err(s: impl Into<String>) -> AssetError {
    AssetError(s.into())
}
pub(crate) type Result<T> = std::result::Result<T, AssetError>;
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetVersionIdentity {
    pub asset_id: String,
    pub variant_id: String,
    pub version: Version,
    pub package_sha256: String,
}
impl AssetVersionIdentity {
    pub fn valid(&self) -> bool {
        slug(&self.asset_id) && slug(&self.variant_id) && digest_valid(&self.package_sha256)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    #[default]
    Maf,
    Lamp,
    Material,
    Plant,
    Other,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct License {
    pub name: String,
    pub author: Option<String>,
    pub url: Option<String>,
    pub attribution: Option<String>,
    pub redistribution_permitted: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub amount: f64,
    pub currency: String,
    pub as_of: String,
    pub unit: String,
    pub source: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceRole {
    Model,
    Texture,
    Photometry,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceRef {
    pub name: String,
    pub role: ResourceRole,
    pub sha256: String,
    pub bytes: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LodSpec {
    pub resource: String,
    pub min_screen_fraction: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSpec {
    pub dimensions_m: [f64; 3],
    pub pivot_m: [f64; 3],
    pub lods: Vec<LodSpec>,
    #[serde(default)]
    pub material_overrides: BTreeMap<u32, MaterialSpec>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhotometrySpec {
    pub resource: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantSpec {
    pub species: Option<String>,
    pub planting_height_m: Option<f64>,
    pub mature_height_m: Option<f64>,
    pub mature_crown_width_m: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageManifestV1 {
    pub schema: u16,
    pub asset_id: String,
    pub variant_id: String,
    pub version: Version,
    pub kind: AssetKind,
    pub name: String,
    pub description: String,
    pub manufacturer: Option<String>,
    pub supplier: Option<String>,
    pub supplier_url: Option<String>,
    pub sku: Option<String>,
    pub source_url: Option<String>,
    pub license: Option<License>,
    pub price: Option<Price>,
    pub model: Option<ModelSpec>,
    pub material: Option<MaterialSpec>,
    pub photometry: Option<PhotometrySpec>,
    pub plant: Option<PlantSpec>,
    pub resources: Vec<ResourceRef>,
}
impl Default for PackageManifestV1 {
    fn default() -> Self {
        Self {
            schema: 1,
            asset_id: String::new(),
            variant_id: "default".into(),
            version: Version {
                major: 1,
                minor: 0,
                patch: 0,
            },
            kind: AssetKind::Maf,
            name: String::new(),
            description: String::new(),
            manufacturer: None,
            supplier: None,
            supplier_url: None,
            sku: None,
            source_url: None,
            license: None,
            price: None,
            model: None,
            material: None,
            photometry: None,
            plant: None,
            resources: vec![],
        }
    }
}
#[derive(Clone, Debug)]
pub struct ValidatedPackage {
    manifest: PackageManifestV1,
    identity: AssetVersionIdentity,
    bytes: Arc<[u8]>,
    models: Vec<DecodedModel>,
    material: Option<DecodedMaterial>,
    photometry: Option<PhotometryProfile>,
}
impl ValidatedPackage {
    pub fn manifest(&self) -> &PackageManifestV1 {
        &self.manifest
    }
    pub fn identity(&self) -> &AssetVersionIdentity {
        &self.identity
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn models(&self) -> &[DecodedModel] {
        &self.models
    }
    pub fn material(&self) -> Option<&DecodedMaterial> {
        self.material.as_ref()
    }
    pub fn photometry(&self) -> Option<&PhotometryProfile> {
        self.photometry.as_ref()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityStatus {
    Present,
    Missing,
    NotApplicable,
}
impl ValidatedPackage {
    pub fn model_status(&self) -> CapabilityStatus {
        if !self.models.is_empty() {
            CapabilityStatus::Present
        } else if self.manifest.kind == AssetKind::Material {
            CapabilityStatus::NotApplicable
        } else {
            CapabilityStatus::Missing
        }
    }
    pub fn photometry_status(&self) -> CapabilityStatus {
        if self.photometry.is_some() {
            CapabilityStatus::Present
        } else if self.manifest.kind == AssetKind::Lamp {
            CapabilityStatus::Missing
        } else {
            CapabilityStatus::NotApplicable
        }
    }
}
fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.as_bytes()[s.len() - 1].is_ascii_alphanumeric()
        && !s.contains("..")
}
fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= max
        && !s
            .chars()
            .any(|c| c.is_control() && !['\n', '\t'].contains(&c))
}
fn opt_text(s: &Option<String>, max: usize) -> bool {
    s.as_ref().is_none_or(|s| text(s, max))
}
fn url(s: &str) -> bool {
    s.len() <= 4096
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && s.split_once("://").is_some_and(|(scheme, rest)| {
            ["http", "https"].contains(&scheme)
                && rest
                    .split(['/', '?', '#'])
                    .next()
                    .is_some_and(|a| !a.is_empty() && !a.contains('@'))
        })
}
fn opt_url(s: &Option<String>) -> bool {
    s.as_ref().is_none_or(|s| url(s))
}
fn date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b
            .iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return false;
    }
    let y = s[..4].parse::<u32>().unwrap_or(0);
    let m = s[5..7].parse::<u32>().unwrap_or(0);
    let d = s[8..].parse::<u32>().unwrap_or(0);
    let max = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if y.is_multiple_of(400) || (y.is_multiple_of(4) && !y.is_multiple_of(100)) {
                29
            } else {
                28
            }
        }
        _ => 0,
    };
    y > 0 && d > 0 && d <= max
}
pub fn resource_name_valid(s: &str) -> bool {
    s.len() <= 240
        && s.split('/').all(|p| {
            let stem = p.split('.').next().unwrap_or("");
            let reserved = [
                "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
                "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8",
                "lpt9",
            ];
            slug(p) && !reserved.contains(&stem)
        })
}
fn digest_valid(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
impl PackageManifestV1 {
    pub fn validate_metadata(&self) -> Result<()> {
        if self.schema != 1
            || !slug(&self.asset_id)
            || !slug(&self.variant_id)
            || !text(&self.name, 256)
            || self.description.len() > 16384
            || self.description.contains('\0')
            || !opt_text(&self.manufacturer, 512)
            || !opt_text(&self.supplier, 512)
            || !opt_url(&self.supplier_url)
            || !opt_text(&self.sku, 256)
            || !opt_url(&self.source_url)
        {
            return Err(err("Некорректная карточка или версия формата"));
        }
        if let Some(l) = &self.license
            && (!text(&l.name, 256)
                || !opt_text(&l.author, 512)
                || !opt_url(&l.url)
                || !opt_text(&l.attribution, 4096))
        {
            return Err(err("Некорректная лицензия"));
        }
        if let Some(p) = &self.price
            && (!p.amount.is_finite()
                || p.amount < 0.
                || p.currency.len() != 3
                || !p.currency.bytes().all(|b| b.is_ascii_uppercase())
                || !date(&p.as_of)
                || !text(&p.unit, 64)
                || !opt_url(&p.source))
        {
            return Err(err("Некорректная цена, валюта или дата"));
        }
        if self.resources.len() > MAX_RESOURCES {
            return Err(err("Слишком много ресурсов"));
        }
        let mut known = BTreeMap::new();
        for r in &self.resources {
            if !resource_name_valid(&r.name)
                || !digest_valid(&r.sha256)
                || r.bytes == 0
                || r.bytes > MAX_RESOURCE_BYTES as u64
                || known.insert(r.name.as_str(), r.role).is_some()
            {
                return Err(err("Неверная запись ресурса или повтор имени"));
            }
            let ext = match r.role {
                ResourceRole::Model => r.name.ends_with(".glb"),
                ResourceRole::Texture => [".png", ".jpg", ".jpeg"]
                    .iter()
                    .any(|e| r.name.ends_with(e)),
                ResourceRole::Photometry => r.name.ends_with(".ies"),
            };
            if !ext {
                return Err(err("Расширение ресурса не соответствует роли"));
            }
        }
        if !self.resources.windows(2).all(|w| w[0].name < w[1].name) {
            return Err(err("Ресурсы должны быть упорядочены по имени"));
        }
        let mut refs = std::collections::BTreeSet::new();
        let mut binding = |name: &str, role: ResourceRole| -> Result<()> {
            if known.get(name) != Some(&role) {
                return Err(err(format!("Отсутствует ресурс {name}")));
            }
            refs.insert(name.to_owned());
            Ok(())
        };
        if let Some(m) = &self.model {
            if m.lods.is_empty()
                || m.lods.len() > 3
                || m.dimensions_m.iter().any(|x| !(0.01..=100.).contains(x))
                || m.pivot_m.iter().any(|x| !x.is_finite() || x.abs() > 1e6)
                || m.material_overrides.len() > 32
            {
                return Err(err("Некорректные габариты, pivot или LOD"));
            }
            if m.lods.last().is_none_or(|l| l.min_screen_fraction != 0.)
                || m.lods
                    .iter()
                    .any(|l| !(0. ..=1.).contains(&l.min_screen_fraction))
                || !m
                    .lods
                    .windows(2)
                    .all(|w| w[0].min_screen_fraction > w[1].min_screen_fraction)
            {
                return Err(err("LOD пороги должны убывать до нуля"));
            }
            let mut seen = std::collections::BTreeSet::new();
            for l in &m.lods {
                if !seen.insert(&l.resource) {
                    return Err(err("Повтор модели LOD"));
                }
                binding(&l.resource, ResourceRole::Model)?;
            }
            for s in m.material_overrides.values() {
                s.validate()?;
                for n in s.texture_names() {
                    binding(n, ResourceRole::Texture)?;
                }
            }
        }
        if let Some(m) = &self.material {
            m.validate()?;
            for n in m.texture_names() {
                binding(n, ResourceRole::Texture)?;
            }
        }
        if let Some(p) = &self.photometry {
            if self.kind != AssetKind::Lamp {
                return Err(err("IES только для светильника"));
            }
            binding(&p.resource, ResourceRole::Photometry)?
        }
        if let Some(p) = &self.plant
            && (self.kind != AssetKind::Plant
                || !opt_text(&p.species, 512)
                || [
                    p.planting_height_m,
                    p.mature_height_m,
                    p.mature_crown_width_m,
                ]
                .into_iter()
                .flatten()
                .any(|x| !(0.01..=100.).contains(&x))
                || p.planting_height_m
                    .zip(p.mature_height_m)
                    .is_some_and(|(a, b)| a > b))
        {
            return Err(err("Некорректные параметры растения"));
        }
        if refs.len() != known.len() {
            return Err(err("Неиспользуемые ресурсы в пакете"));
        }
        Ok(())
    }
}
impl ValidatedPackage {
    /// Exact immutable resource bytes; never extracts or resolves a filesystem path.
    pub fn resource_bytes(&self, name: &str) -> Option<&[u8]> {
        let selected = self.manifest.resources.iter().find(|r| r.name == name)?;
        let len = u32::from_le_bytes(self.bytes.get(4..8)?.try_into().ok()?) as usize;
        let mut offset = 8 + len;
        let mut sizes = BTreeMap::new();
        for r in &self.manifest.resources {
            sizes.insert(r.sha256.as_str(), r.bytes as usize);
        }
        for (hash, size) in sizes {
            let end = offset.checked_add(size)?;
            if hash == selected.sha256 {
                return self.bytes.get(offset..end);
            }
            offset = end;
        }
        None
    }
}
#[cfg(test)]
mod tests;
