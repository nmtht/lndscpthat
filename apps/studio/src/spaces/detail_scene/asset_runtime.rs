//! P4 native renderer. Only a verified content-addressed package DTO reaches
//! this module. Library I/O and parsing run off the frame thread; both the
//! preview and placed scene share the same actual GPU asset handles.
use super::{DetailProjection, LAYER, preview_point};
use crate::spaces::{Editor, visual::State};
use asset_format::{
    AssetVersionIdentity, DecodedMaterial, DecodedMesh, DecodedTexture, PackageManifestV1,
    ValidatedPackage,
};
use bevy::{
    asset::RenderAssetUsages,
    camera::{Exposure, Hdr, RenderTarget, visibility::RenderLayers},
    core_pipeline::tonemapping::Tonemapping,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::Indices,
    prelude::*,
    render::render_resource::{Extent3d, PrimitiveTopology, TextureDimension, TextureFormat},
};
use project::{
    EntityId,
    asset_catalog::{PackageLibrary, PackageResolution},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

const PREVIEW_LAYER: usize = 24;
const MAX_LIVE_PACKAGES: usize = 32;
const MAX_DECODED_BYTES: usize = 512 * 1024 * 1024;
const MAX_CACHE_LODS: usize = 48;
const MAX_GPU_CACHE_BYTES: usize = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::spaces) enum AssetAvailability {
    Pending,
    Ready,
    Missing,
    Invalid(String),
    Unsupported(String),
}

#[derive(Clone)]
enum Resolved {
    Ready(Arc<ValidatedPackage>),
    Unavailable(AssetAvailability),
}
impl Resolved {
    fn availability(&self) -> AssetAvailability {
        match self {
            Self::Ready(package) if !package.models().is_empty() => AssetAvailability::Ready,
            Self::Ready(_) => AssetAvailability::Unsupported("Нет 3D-модели для размещения".into()),
            Self::Unavailable(status) => status.clone(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct ResolveKey {
    root: Option<PathBuf>,
    epoch: u64,
    generation: u64,
    pins: BTreeMap<EntityId, AssetVersionIdentity>,
    manifests: BTreeMap<AssetVersionIdentity, PackageManifestV1>,
}
struct ResolveJob {
    key: ResolveKey,
    cancel: Arc<AtomicBool>,
    rx: Mutex<mpsc::Receiver<BTreeMap<AssetVersionIdentity, Resolved>>>,
}

type SyncStamp = (Option<PathBuf>, u64, u64, u64, Option<u64>);

#[derive(Resource, Default)]
pub(in crate::spaces) struct AssetRuntime {
    wanted: Option<ResolveKey>,
    job: Option<ResolveJob>,
    resolved: BTreeMap<AssetVersionIdentity, Resolved>,
    gpu: GpuCache,
    placed_status: BTreeMap<EntityId, (String, AssetAvailability)>,
    needs_poll: bool,
    sync_stamp: Option<SyncStamp>,
}
impl AssetRuntime {
    pub(in crate::spaces) fn availability(
        &self,
        id: EntityId,
        expected_sha: &str,
    ) -> AssetAvailability {
        self.placed_status
            .get(&id)
            .filter(|(sha, _)| sha == expected_sha)
            .map_or_else(
                || self.resolution_availability(id, expected_sha),
                |(_, state)| state.clone(),
            )
    }
    fn resolution_availability(&self, id: EntityId, expected_sha: &str) -> AssetAvailability {
        let Some(identity) = self
            .wanted
            .as_ref()
            .and_then(|key| key.pins.get(&id))
            .filter(|identity| identity.package_sha256 == expected_sha)
        else {
            return AssetAvailability::Pending;
        };
        self.resolved
            .get(identity)
            .map_or(AssetAvailability::Pending, Resolved::availability)
    }
    /// Immutable resolved P4 package for P6 static vegetation and photometry.
    pub(super) fn living_package(
        &self,
        id: &AssetVersionIdentity,
    ) -> Result<Option<Arc<ValidatedPackage>>, String> {
        match self.resolved.get(id) {
            Some(Resolved::Ready(package)) => Ok(Some(package.clone())),
            Some(Resolved::Unavailable(status)) => {
                Err(format!("Пакет {} · {status:?}", id.asset_id))
            }
            None => Ok(None),
        }
    }
    pub(super) fn living_model(
        &mut self,
        package: &Arc<ValidatedPackage>,
        lod: usize,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Result<Option<GpuModel>, String> {
        if package.models().get(lod).is_none() {
            return Err("Нет проверенной 3D модели растения".into());
        }
        if !self.gpu.request_textures(package, lod) {
            return Ok(None);
        }
        self.gpu
            .prepare(package, lod, meshes, materials, images)
            .map(Some)
            .ok_or_else(|| "Не удалось подготовить закреплённую модель растения".into())
    }
    /// Exact material-only P4 pin. The immutable dry library material is
    /// shared by native paving; no weather mutation of this handle.
    pub(super) fn construction_material(
        &mut self,
        id: &AssetVersionIdentity,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Result<Option<Handle<StandardMaterial>>, String> {
        let Some(resolved) = self.resolved.get(id) else {
            return Ok(None);
        };
        let package = match resolved {
            Resolved::Ready(package) => package.clone(),
            Resolved::Unavailable(status) => {
                return Err(format!("Материал {} · {status:?}", id.asset_id));
            }
        };
        let Some(source) = package.material() else {
            return Err("Пакет не содержит проверенного материала".into());
        };
        if source.alpha_mode != asset_format::AlphaMode::Opaque {
            return Err("Для покрытия поддерживается непрозрачный PBR-материал".into());
        }
        if !self.gpu.request_textures(&package, 0) {
            return Ok(None);
        }
        let model = self
            .gpu
            .prepare(&package, 0, meshes, materials, images)
            .ok_or("Не удалось подготовить закреплённый PBR-материал")?;
        Ok(Some(
            model
                .parts
                .first()
                .ok_or("Нет материала поверхности")?
                .material
                .clone(),
        ))
    }
    pub(super) fn construction_texture_witness(
        &self,
        id: &AssetVersionIdentity,
    ) -> serde_json::Value {
        let Some(Resolved::Ready(package)) = self.resolved.get(id) else {
            return serde_json::Value::Null;
        };
        let Some(material) = package.material() else {
            return serde_json::Value::Null;
        };
        serde_json::Value::Array([
            ("base_color",material.base_color_texture.as_ref()),
            ("metallic_roughness",material.metallic_roughness_texture.as_ref()),
            ("normal",material.normal_texture.as_ref()),
            ("occlusion",material.occlusion_texture.as_ref()),
            ("emissive",material.emissive_texture.as_ref()),
        ].into_iter().filter_map(|(role,texture)|texture.map(|t|serde_json::json!({"role":role,"source_sha256":t.sha256,"width":t.width,"height":t.height,"srgb":t.srgb}))).collect())
    }
    pub(super) fn verify_construction_material(
        &self,
        id: &AssetVersionIdentity,
        material: &StandardMaterial,
        images: &Assets<Image>,
    ) {
        let Some(Resolved::Ready(package)) = self.resolved.get(id) else {
            panic!("P5 unresolved real material")
        };
        verify_material(
            material,
            package.material().expect("P5 verified PBR material"),
            images,
        );
    }
    fn select(&mut self, key: ResolveKey) {
        if self.wanted.as_ref() == Some(&key) {
            return;
        }
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
        // Only exact previously verified identities in the SAME library
        // generation may survive an unrelated document edit or new placement.
        let previous = self.wanted.as_ref();
        if previous.is_none_or(|p| {
            p.root != key.root || p.generation != key.generation || p.epoch != key.epoch
        }) {
            self.resolved.clear();
        } else {
            let identities: BTreeSet<_> = key.manifests.keys().collect();
            self.resolved.retain(|identity, _| {
                identities.contains(identity)
                    && previous.and_then(|p| p.manifests.get(identity))
                        == key.manifests.get(identity)
            });
        }
        self.wanted = Some(key);
        self.placed_status.clear();
        self.needs_poll = true;
    }
    fn poll(&mut self) {
        if self.job.is_none() && !self.needs_poll {
            return;
        }
        if let Some(job) = &self.job {
            let result = job
                .rx
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .try_recv();
            match result {
                Ok(result) => {
                    if self.wanted.as_ref() == Some(&job.key) && !job.cancel.load(Ordering::Relaxed)
                    {
                        self.resolved.extend(result);
                        self.needs_poll = true;
                    }
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.wanted.as_ref() == Some(&job.key) && !job.cancel.load(Ordering::Relaxed)
                    {
                        for id in job.key.manifests.keys() {
                            self.resolved.entry(id.clone()).or_insert_with(|| {
                                Resolved::Unavailable(AssetAvailability::Invalid(
                                    "Проверка пакета прервана".into(),
                                ))
                            });
                        }
                        self.needs_poll = true;
                    }
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        let Some(key) = self.wanted.clone() else {
            return;
        };
        let unique: BTreeSet<_> = key.manifests.keys().cloned().collect();
        let mut remaining = Vec::new();
        let mut reserved_bytes = 0usize;
        let mut reserved = 0usize;
        for (i, identity) in unique.into_iter().enumerate() {
            if let Some(Resolved::Ready(p)) = self.resolved.get(&identity) {
                reserved_bytes = reserved_bytes.saturating_add(decoded_bytes(p));
                reserved += 1;
                continue;
            }
            if self.resolved.contains_key(&identity) {
                continue;
            }
            if i >= MAX_LIVE_PACKAGES {
                self.resolved.insert(
                    identity,
                    Resolved::Unavailable(AssetAvailability::Unsupported(
                        "Лимит одновременно загруженных версий библиотеки".into(),
                    )),
                );
            } else {
                remaining.push(identity);
            }
        }
        if remaining.is_empty() {
            self.needs_poll = false;
            return;
        }
        let Some(root) = key.root.clone() else {
            for identity in remaining {
                self.resolved
                    .insert(identity, Resolved::Unavailable(AssetAvailability::Missing));
            }
            self.needs_poll = false;
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let manifests = key.manifests.clone();
        std::thread::spawn(move || {
            let library = PackageLibrary::at(root);
            let mut out = BTreeMap::new();
            for identity in remaining {
                if worker_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let status = if reserved >= MAX_LIVE_PACKAGES || reserved_bytes >= MAX_DECODED_BYTES
                {
                    Resolved::Unavailable(AssetAvailability::Unsupported(
                        "Лимит памяти ресурсов сцены".into(),
                    ))
                } else {
                    match library.resolve(&identity) {
                        PackageResolution::Ready(package)
                            if package.identity() == &identity
                                && manifests.get(&identity) == Some(package.manifest()) =>
                        {
                            let bytes = decoded_bytes(&package);
                            if bytes > MAX_DECODED_BYTES.saturating_sub(reserved_bytes) {
                                Resolved::Unavailable(AssetAvailability::Unsupported(
                                    "Лимит памяти ресурсов сцены".into(),
                                ))
                            } else {
                                reserved += 1;
                                reserved_bytes += bytes;
                                Resolved::Ready(package)
                            }
                        }
                        PackageResolution::Ready(_) => {
                            Resolved::Unavailable(AssetAvailability::Invalid(
                                "Версия пакета не совпала с закреплённой".into(),
                            ))
                        }
                        PackageResolution::Missing => {
                            Resolved::Unavailable(AssetAvailability::Missing)
                        }
                        PackageResolution::Invalid(issue) => {
                            Resolved::Unavailable(AssetAvailability::Invalid(issue))
                        }
                    }
                };
                out.insert(identity, status);
            }
            let _ = tx.send(out);
        });
        self.job = Some(ResolveJob {
            key,
            cancel,
            rx: Mutex::new(rx),
        });
    }
}

impl Drop for AssetRuntime {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
}
fn decoded_bytes(package: &ValidatedPackage) -> usize {
    let mut textures = BTreeMap::<(&str, bool), usize>::new();
    let mut bytes = package.bytes().len();
    for model in package.models() {
        for mesh in &model.primitives {
            bytes = bytes
                .saturating_add(mesh.positions.len().saturating_mul(48))
                .saturating_add(mesh.indices.len().saturating_mul(4));
        }
        for material in &model.materials {
            for tex in textures_of(material) {
                textures
                    .entry((&tex.sha256, tex.srgb))
                    .or_insert(tex.rgba8.len());
            }
        }
    }
    if let Some(material) = package.material() {
        for tex in textures_of(material) {
            textures
                .entry((&tex.sha256, tex.srgb))
                .or_insert(tex.rgba8.len());
        }
    }
    textures
        .values()
        .fold(bytes, |bytes, tex| bytes.saturating_add(*tex))
}

pub(in crate::spaces) fn sync(
    e: Res<Editor>,
    state: Res<State>,
    mut runtime: ResMut<AssetRuntime>,
) {
    runtime.gpu.poll_mips();
    let root = state.asset_library_root().map(PathBuf::from);
    let prepared = super::hardscape_render::candidate(&e, &state);
    let staged = prepared.as_ref().map(|(_, c)| c.preview_project());
    let stamp = (
        root.clone(),
        e.load_epoch,
        e.doc.model.revision(),
        state.asset_library_generation(),
        prepared.as_ref().map(|(id, _)| *id),
    );
    if runtime.sync_stamp.as_ref() == Some(&stamp) {
        runtime.poll();
        return;
    }
    runtime.sync_stamp = Some(stamp);
    let mut pins = BTreeMap::new();
    let mut manifests = BTreeMap::new();
    for project in std::iter::once(&e.doc.model).chain(staged) {
        for (id, _) in project.detailed_assets() {
            if let Some(pin) = project.pinned_asset(id) {
                pins.insert(id, pin.identity.clone());
                manifests
                    .entry(pin.identity.clone())
                    .or_insert_with(|| pin.manifest.clone());
            }
        }
        for (id, artifact) in project.records() {
            if !matches!(artifact, project::Artifact::Plant { .. }) {
                continue;
            }
            if let Some(spec) = project.plant_spec(*id)
                && let project::living::PlantVisual::StaticPackage { identity } = &spec.visual
                && let Some(pin) = project.pinned_plant(identity)
            {
                pins.insert(*id, pin.identity.clone());
                manifests
                    .entry(pin.identity.clone())
                    .or_insert_with(|| pin.manifest.clone());
            }
        }
        if let Some(detail) = project.detail_view() {
            for assignment in &detail.assignments {
                for material in assignment
                    .layers
                    .iter()
                    .map(|l| &l.material)
                    .chain(assignment.edge_material.iter())
                {
                    if let Some(identity) = material.package_identity()
                        && let Some(pin) = project.pinned_material(identity)
                    {
                        manifests
                            .entry(pin.identity.clone())
                            .or_insert_with(|| pin.manifest.clone());
                    }
                }
            }
        }
    }
    runtime.select(ResolveKey {
        root,
        epoch: e.load_epoch,
        generation: state.asset_library_generation(),
        pins,
        manifests,
    });
    runtime.poll();
}

#[derive(Clone)]
pub(super) struct GpuPart {
    pub(super) mesh: Handle<Mesh>,
    pub(super) material: Handle<StandardMaterial>,
    pub(super) triangles: usize,
}
#[derive(Clone)]
pub(super) struct GpuModel {
    pub(super) parts: Vec<GpuPart>,
    pub(super) bounds: [[f32; 3]; 2],
    texture_keys: BTreeSet<(String, bool)>,
    bytes: usize,
}
type TextureKey = (String, bool);
type ModelKey = (String, usize);
struct MipJob {
    group: ModelKey,
    stop: Arc<AtomicBool>,
    rx: Mutex<mpsc::Receiver<BTreeMap<TextureKey, Image>>>,
}
impl Drop for MipJob {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
#[derive(Default)]
struct GpuCache {
    models: BTreeMap<(String, usize), (u64, GpuModel)>,
    textures: BTreeMap<TextureKey, Handle<Image>>,
    mip_demand: BTreeMap<ModelKey, BTreeMap<TextureKey, DecodedTexture>>,
    mip_ready: BTreeMap<TextureKey, Image>,
    mip_job: Option<MipJob>,
    mip_failed: BTreeSet<ModelKey>,
    stamp: u64,
    material_sample: Option<Handle<Mesh>>,
    diagnostic: Option<(Handle<Mesh>, Handle<StandardMaterial>)>,
}
fn textures_of(material: &DecodedMaterial) -> impl Iterator<Item = &DecodedTexture> {
    [
        material.base_color_texture.as_ref(),
        material.metallic_roughness_texture.as_ref(),
        material.normal_texture.as_ref(),
        material.occlusion_texture.as_ref(),
        material.emissive_texture.as_ref(),
    ]
    .into_iter()
    .flatten()
}
fn actual_mesh(source: &DecodedMesh) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, source.positions.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, source.normals.clone())
    .with_inserted_indices(Indices::U32(source.indices.clone()));
    if let Some(uv) = &source.uv0 {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv.clone());
    }
    if let Some(tangents) = &source.tangents {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents.clone());
    }
    mesh
}
/// Rectangular, non-power-of-two mip chain with exact source mip 0, sRGB
/// RGB filtered in linear light and alpha/PBR channels linearly. No vegetation
/// silhouette manipulation, no normal/AO/specular channel substitution.
fn pbr_mips(image: &mut Image, srgb: bool, stop: Option<&AtomicBool>) -> bool {
    let mut w = image.texture_descriptor.size.width as usize;
    let mut h = image.texture_descriptor.size.height as usize;
    let Some(data) = image.data.as_mut() else {
        return false;
    };
    if data.len() != w * h * 4 || w == 0 || h == 0 {
        return false;
    }
    let linear: [f32; 256] = std::array::from_fn(|i| {
        let x = i as f32 / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    let mut previous = data.clone();
    let mut levels = 1;
    while w > 1 || h > 1 {
        let nw = (w / 2).max(1);
        let nh = (h / 2).max(1);
        let mut next = Vec::with_capacity(nw * nh * 4);
        for y in 0..nh {
            if stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
                return false;
            }
            for x in 0..nw {
                let x0 = x * w / nw;
                let x1 = (x + 1) * w / nw;
                let y0 = y * h / nh;
                let y1 = (y + 1) * h / nh;
                let count = (x1 - x0) * (y1 - y0);
                for c in 0..4 {
                    let encoded = if srgb && c < 3 {
                        let mut sum = 0.;
                        for sy in y0..y1 {
                            for sx in x0..x1 {
                                sum += linear[previous[(sy * w + sx) * 4 + c] as usize];
                            }
                        }
                        let v = sum / count as f32;
                        // Nearest exact LUT value has bounded one-byte error.
                        let i = linear.partition_point(|x| *x < v).min(255);
                        if i > 0 && (linear[i - 1] - v).abs() < (linear[i] - v).abs() {
                            (i - 1) as u8
                        } else {
                            i as u8
                        }
                    } else {
                        // Exact byte-domain mean, round half up. Avoid
                        // converting alpha/linear data to f32 fractions:
                        // 495 / 6 = 82.5 must round to 83, not 82.49999.
                        let mut sum = 0usize;
                        for sy in y0..y1 {
                            for sx in x0..x1 {
                                sum += usize::from(previous[(sy * w + sx) * 4 + c]);
                            }
                        }
                        ((sum + count / 2) / count) as u8
                    };
                    next.push(encoded);
                }
            }
        }
        data.extend_from_slice(&next);
        previous = next;
        w = nw;
        h = nh;
        levels += 1;
    }
    image.texture_descriptor.mip_level_count = levels;
    true
}

fn make_texture_image(tex: &DecodedTexture, stop: Option<&AtomicBool>) -> Option<Image> {
    let mut image = Image::new(
        Extent3d {
            width: tex.width,
            height: tex.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        tex.rgba8.to_vec(),
        if tex.srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    pbr_mips(&mut image, tex.srgb, stop).then_some(image)
}
fn package_textures(
    package: &ValidatedPackage,
    lod: usize,
) -> BTreeMap<TextureKey, DecodedTexture> {
    let mut textures = BTreeMap::new();
    let materials = if let Some(model) = package.models().get(lod) {
        model.materials.as_slice()
    } else if package.models().is_empty() && lod == 0 {
        package.material().map_or(&[][..], std::slice::from_ref)
    } else {
        &[]
    };
    for texture in materials.iter().flat_map(textures_of) {
        textures
            .entry((texture.sha256.clone(), texture.srgb))
            .or_insert_with(|| texture.clone());
    }
    textures
}

impl GpuCache {
    /// The previous native frame declares only exact still-wanted packages.
    /// One bounded worker at a time computes all semantic texture mip bytes
    /// for one model key. Stale work is cancelled and never presented as the
    /// current preview. No Assets/Image handle mutation occurs on the worker.
    fn poll_mips(&mut self) {
        let demand = std::mem::take(&mut self.mip_demand);
        let wanted: BTreeSet<_> = demand
            .values()
            .flat_map(|group| group.keys().cloned())
            .collect();
        self.mip_ready.retain(|key, _| wanted.contains(key));
        if let Some(job) = &self.mip_job {
            if !demand.contains_key(&job.group) {
                job.stop.store(true, Ordering::Relaxed);
            }
            let result = job
                .rx
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .try_recv();
            match result {
                Ok(images) => {
                    if !job.stop.load(Ordering::Relaxed) && demand.contains_key(&job.group) {
                        self.mip_ready
                            .extend(images.into_iter().filter(|(key, _)| wanted.contains(key)));
                    }
                    self.mip_job = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    if !job.stop.load(Ordering::Relaxed) && demand.contains_key(&job.group) {
                        self.mip_failed.insert(job.group.clone());
                    }
                    self.mip_job = None;
                }
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        self.mip_failed
            .retain(|group| demand.contains_key(group) || self.models.contains_key(group));
        let Some((group, textures)) = demand.into_iter().find_map(|(group, entries)| {
            if self.mip_failed.contains(&group) {
                return None;
            }
            let pending = entries
                .into_iter()
                .filter(|(key, _)| {
                    !self.textures.contains_key(key) && !self.mip_ready.contains_key(key)
                })
                .collect::<Vec<_>>();
            (!pending.is_empty()).then_some((group, pending))
        }) else {
            return;
        };
        // A bounds decoded source bytes by 128MiB; a digest may occur in both
        // sRGB and linear roles. At most one validated model's semantic maps
        // are staged (<256MiB source, <~342MiB complete mip bytes), no queue of
        // decoded image copies. Keep only pending content currently requested.
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let worker_group = group.clone();
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            let mut images = BTreeMap::new();
            for (key, texture) in textures {
                if worker_stop.load(Ordering::Relaxed) {
                    return;
                }
                let Some(image) = make_texture_image(&texture, Some(&worker_stop)) else {
                    return;
                };
                images.insert(key, image);
            }
            info!(
                "P4_MIP_WORKER_MS={:.3} sha={} lod={} image_maps={} (off-main CPU mip preparation)",
                start.elapsed().as_secs_f64() * 1000.,
                worker_group.0,
                worker_group.1,
                images.len()
            );
            let _ = tx.send(images);
        });
        self.mip_job = Some(MipJob {
            group,
            stop,
            rx: Mutex::new(rx),
        });
    }
    fn request_textures(&mut self, package: &ValidatedPackage, lod: usize) -> bool {
        let group = (package.identity().package_sha256.clone(), lod);
        if self.models.contains_key(&group) || self.mip_failed.contains(&group) {
            return true;
        }
        let pending: BTreeMap<_, _> = package_textures(package, lod)
            .into_iter()
            .filter(|(key, _)| !self.textures.contains_key(key))
            .collect();
        if pending.keys().all(|key| self.mip_ready.contains_key(key)) {
            return true;
        }
        self.mip_demand.insert(group, pending);
        false
    }
    fn texture(&mut self, tex: &DecodedTexture, images: &mut Assets<Image>) -> Handle<Image> {
        let key = (tex.sha256.clone(), tex.srgb);
        if let Some(handle) = self.textures.get(&key) {
            return handle.clone();
        }
        let image = self
            .mip_ready
            .remove(&key)
            .expect("complete exact staged texture set before enqueue");
        let handle = images.add(image);
        self.textures.insert(key, handle.clone());
        handle
    }
    fn material(
        &mut self,
        source: &DecodedMaterial,
        images: &mut Assets<Image>,
    ) -> StandardMaterial {
        let mut tex = |t: Option<&DecodedTexture>| t.map(|t| self.texture(t, images));
        StandardMaterial {
            base_color: Color::linear_rgba(
                source.base_color[0],
                source.base_color[1],
                source.base_color[2],
                source.base_color[3],
            ),
            metallic: source.metallic,
            perceptual_roughness: source.roughness,
            emissive: LinearRgba::new(
                source.emissive[0],
                source.emissive[1],
                source.emissive[2],
                1.,
            ),
            alpha_mode: match source.alpha_mode {
                asset_format::AlphaMode::Opaque => AlphaMode::Opaque,
                asset_format::AlphaMode::Mask => AlphaMode::Mask(source.alpha_cutoff),
                asset_format::AlphaMode::Blend => AlphaMode::Blend,
            },
            double_sided: source.double_sided,
            cull_mode: if source.double_sided {
                None
            } else {
                Some(bevy::render::render_resource::Face::Back)
            },
            base_color_texture: tex(source.base_color_texture.as_ref()),
            metallic_roughness_texture: tex(source.metallic_roughness_texture.as_ref()),
            normal_map_texture: tex(source.normal_texture.as_ref()),
            occlusion_texture: tex(source.occlusion_texture.as_ref()),
            emissive_texture: tex(source.emissive_texture.as_ref()),
            ..default()
        }
    }
    fn prepare(
        &mut self,
        package: &ValidatedPackage,
        lod: usize,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<GpuModel> {
        let key = (package.identity().package_sha256.clone(), lod);
        self.stamp = self.stamp.wrapping_add(1);
        if let Some((stamp, model)) = self.models.get_mut(&key) {
            *stamp = self.stamp;
            return Some(model.clone());
        }
        if self.mip_failed.contains(&key) || !self.request_textures(package, lod) {
            return None;
        }
        let preparation_started = std::time::Instant::now();
        let model = if let Some(source) = package.models().get(lod) {
            let mut texture_keys = BTreeSet::new();
            let material_handles = source
                .materials
                .iter()
                .map(|source| {
                    for texture in textures_of(source) {
                        texture_keys.insert((texture.sha256.clone(), texture.srgb));
                    }
                    materials.add(self.material(source, images))
                })
                .collect::<Vec<_>>();
            let parts = source
                .primitives
                .iter()
                .map(|source| {
                    Some(GpuPart {
                        mesh: meshes.add(actual_mesh(source)),
                        material: material_handles.get(source.material_index)?.clone(),
                        triangles: source.indices.len() / 3,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            if parts.is_empty() {
                return None;
            }
            GpuModel {
                parts,
                bounds: [source.aabb.min, source.aabb.max],
                bytes: source
                    .primitives
                    .iter()
                    .map(|m| m.positions.len() * 48 + m.indices.len() * 4)
                    .sum::<usize>()
                    + source
                        .materials
                        .iter()
                        .flat_map(textures_of)
                        .map(|t| t.rgba8.len() * 2)
                        .sum::<usize>(),
                texture_keys,
            }
        } else if package.models().is_empty() && lod == 0 {
            let source = package.material()?;
            let material = materials.add(self.material(source, images));
            let mesh = self
                .material_sample
                .get_or_insert_with(|| {
                    // Clearly labelled 1m sample plane, not an imported model.
                    let mesh = Mesh::new(
                        PrimitiveTopology::TriangleList,
                        RenderAssetUsages::default(),
                    )
                    .with_inserted_attribute(
                        Mesh::ATTRIBUTE_POSITION,
                        vec![
                            [-0.5, 0., 0.5],
                            [0.5, 0., 0.5],
                            [0.5, 0., -0.5],
                            [-0.5, 0., -0.5],
                        ],
                    )
                    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; 4])
                    .with_inserted_attribute(
                        Mesh::ATTRIBUTE_UV_0,
                        vec![[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                    )
                    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1., 0., 0., -1.]; 4])
                    .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
                    meshes.add(mesh)
                })
                .clone();
            GpuModel {
                parts: vec![GpuPart {
                    mesh,
                    material,
                    triangles: 2,
                }],
                bounds: [[-0.5, 0., -0.5], [0.5, 0., 0.5]],
                texture_keys: textures_of(source)
                    .map(|t| (t.sha256.clone(), t.srgb))
                    .collect(),
                bytes: textures_of(source).map(|t| t.rgba8.len() * 2).sum(),
            }
        } else {
            return None;
        };
        self.models.insert(key, (self.stamp, model.clone()));
        while self.models.len() > MAX_CACHE_LODS
            || (self.models.len() > 1
                && self.models.values().map(|(_, m)| m.bytes).sum::<usize>() > MAX_GPU_CACHE_BYTES)
        {
            if let Some(key) = self
                .models
                .iter()
                .min_by_key(|(_, (stamp, _))| *stamp)
                .map(|(key, _)| key.clone())
            {
                self.models.remove(&key);
            } else {
                break;
            }
        }
        // Evict cache lookup handles only. Native entities retain their own
        // material/image references even when an inactive library item is evicted.
        self.textures.retain(|key, _| {
            self.models
                .values()
                .any(|(_, model)| model.texture_keys.contains(key))
        });
        info!(
            "P4_RENDER_PREPARE_MS={:.3} sha={} lod={} parts={} maps={} (main-thread CPU mesh/material/image creation; not GPU frame time)",
            preparation_started.elapsed().as_secs_f64() * 1000.,
            package.identity().package_sha256,
            lod,
            model.parts.len(),
            model.texture_keys.len()
        );
        Some(model)
    }
    fn diagnostic(
        &mut self,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) -> (Handle<Mesh>, Handle<StandardMaterial>) {
        self.diagnostic
            .get_or_insert_with(|| {
                // Visible wire dimensions only; never a resolved surrogate model.
                let mut positions = Vec::new();
                let corners = [
                    [-0.5, 0., -0.5],
                    [0.5, 0., -0.5],
                    [0.5, 0., 0.5],
                    [-0.5, 0., 0.5],
                    [-0.5, 1., -0.5],
                    [0.5, 1., -0.5],
                    [0.5, 1., 0.5],
                    [-0.5, 1., 0.5],
                ];
                for (a, b) in [
                    (0, 1),
                    (1, 2),
                    (2, 3),
                    (3, 0),
                    (4, 5),
                    (5, 6),
                    (6, 7),
                    (7, 4),
                    (0, 4),
                    (1, 5),
                    (2, 6),
                    (3, 7),
                ] {
                    positions.extend([corners[a], corners[b]]);
                }
                let mesh = Mesh::new(PrimitiveTopology::LineList, RenderAssetUsages::default())
                    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
                    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; 24]);
                (
                    meshes.add(mesh),
                    materials.add(StandardMaterial {
                        base_color: Color::srgb(1., 0.15, 0.82),
                        unlit: true,
                        ..default()
                    }),
                )
            })
            .clone()
    }
}

/// Descending thresholds, hysteresis prevents frame-by-frame toggling at edge.
fn lod_for(thresholds: &[f32], fraction: f32, previous: Option<usize>) -> usize {
    let target = thresholds
        .iter()
        .position(|&t| fraction >= t)
        .unwrap_or(thresholds.len().saturating_sub(1));
    let Some(old) = previous.filter(|&old| old < thresholds.len()) else {
        return target;
    };
    if (target < old && fraction < thresholds[target] * 1.12)
        || (target > old && fraction > thresholds[old] * 0.88)
    {
        old
    } else {
        target
    }
}

#[derive(Component)]
pub(in crate::spaces) struct P4PlacedPart {
    pub id: EntityId,
    pub package_sha256: String,
    pub lod: usize,
    pub triangles: usize,
    pub primitive: usize,
    pub diagnostic: bool,
}
#[derive(Clone, PartialEq)]
struct PlacedKey {
    identity: AssetVersionIdentity,
    lod: usize,
    available: AssetAvailability,
    position: geometry::Point2,
    anchor: geometry::Point2,
    datum: f64,
    yaw: f64,
    dims: [f64; 3],
    base: [f32; 3],
}
struct PlacedEntry {
    key: PlacedKey,
    entities: Vec<Entity>,
}
#[derive(Default)]
pub(in crate::spaces) struct PlacedCache {
    epoch: Option<u64>,
    entries: BTreeMap<EntityId, PlacedEntry>,
}
#[allow(clippy::too_many_arguments)]
pub(in crate::spaces) fn update_placed(
    mut commands: Commands,
    e: Res<Editor>,
    state: Res<State>,
    projection: Res<DetailProjection>,
    mut runtime: ResMut<AssetRuntime>,
    mut cache: Local<PlacedCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    if cache.epoch != Some(e.load_epoch) || !projection.active {
        for (_, entry) in std::mem::take(&mut cache.entries) {
            for entity in entry.entities {
                commands.entity(entity).despawn();
            }
        }
        cache.epoch = Some(e.load_epoch);
        if !projection.active {
            runtime.placed_status.clear();
            return;
        }
    }
    let prepared = super::hardscape_render::candidate(&e, &state);
    let project = super::hardscape_render::scene_project(&e, prepared.as_ref());
    let mut live = BTreeSet::new();
    for (id, asset) in project.detailed_assets() {
        let Some(pin) = project.pinned_asset(id) else {
            continue;
        };
        live.insert(id);
        // DetailProjection contains actual terrain and the same current drag
        // pose bounds used by picking, rather than independently inventing grade.
        let Some((object, base)) = projection.asset_bounds.get(&id) else {
            if let Some(entry) = cache.entries.remove(&id) {
                for entity in entry.entities {
                    commands.entity(entity).despawn();
                }
            }
            continue;
        };
        let identity = pin.identity.clone();
        let mut available = runtime.resolution_availability(id, &identity.package_sha256);
        let dims = [asset.width_m, asset.height_m, asset.depth_m];
        let Some(spec) = pin.manifest.model.as_ref() else {
            continue;
        };
        let original = Vec3::new(
            spec.dimensions_m[0] as f32,
            spec.dimensions_m[2] as f32,
            spec.dimensions_m[1] as f32,
        );
        let actual = Vec3::new(dims[0] as f32, dims[1] as f32, dims[2] as f32);
        let scaled = actual / original;
        let base = base.as_vec3();
        let position = preview_point(&state, id, object.position);
        let package = runtime.resolved.get(&identity).and_then(|resolved| {
            if let Resolved::Ready(p) = resolved {
                Some(p.clone())
            } else {
                None
            }
        });
        let fraction = if let Some(top) = projection.top {
            actual.max_element() / top.height_m
        } else {
            let distance = (projection.camera.translation - (base + Vec3::Y * actual.y * 0.5))
                .length()
                .max(0.01);
            actual.max_element() / (2. * distance * (projection.fov * 0.5).tan())
        };
        let mut lod = package.as_ref().map_or(0, |p| {
            let thresholds = p
                .models()
                .iter()
                .map(|m| m.min_screen_fraction)
                .collect::<Vec<_>>();
            lod_for(
                &thresholds,
                fraction,
                cache
                    .entries
                    .get(&id)
                    .filter(|entry| entry.key.identity == identity)
                    .map(|entry| entry.key.lod),
            )
        });
        if available == AssetAvailability::Ready
            && let Some(package) = &package
        {
            let previous = cache
                .entries
                .get(&id)
                .filter(|entry| {
                    entry.key.identity == identity
                        && entry.key.available == AssetAvailability::Ready
                })
                .map(|entry| entry.key.lod);
            if previous != Some(lod) && !runtime.gpu.request_textures(package, lod) {
                // Keep the already rendered exact same immutable package at
                // its previous LOD until the new LOD maps are complete.
                if let Some(previous) = previous {
                    lod = previous;
                } else {
                    available = AssetAvailability::Pending;
                }
            }
        }
        runtime
            .placed_status
            .insert(id, (identity.package_sha256.clone(), available.clone()));
        let key = PlacedKey {
            identity: identity.clone(),
            lod,
            available: available.clone(),
            position,
            anchor: projection.anchor,
            datum: projection.terrain.datum,
            yaw: asset.yaw_deg,
            dims,
            base: base.to_array(),
        };
        if cache.entries.get(&id).is_some_and(|entry| entry.key == key) {
            continue;
        }
        let rotation = Quat::from_rotation_y(asset.yaw_deg.to_radians() as f32);
        // Drag/rotation and explicit dimension overrides retain actual mesh and
        // material handles, rather than recreating every primitive each frame.
        if let Some(entry) = cache.entries.get_mut(&id)
            && entry.key.identity == identity
            && entry.key.lod == lod
            && entry.key.available == available
        {
            let scale = if available == AssetAvailability::Ready {
                scaled
            } else {
                actual
            };
            let transform = Transform::from_translation(base)
                .with_rotation(rotation)
                .with_scale(scale);
            for entity in &entry.entities {
                commands.entity(*entity).insert(transform);
            }
            entry.key = key;
            continue;
        }
        if let Some(entry) = cache.entries.remove(&id) {
            for entity in entry.entities {
                commands.entity(entity).despawn();
            }
        }
        let model = package
            .as_ref()
            .filter(|_| available == AssetAvailability::Ready)
            .and_then(|p| {
                runtime
                    .gpu
                    .prepare(p, lod, &mut meshes, &mut materials, &mut images)
            });
        let mut entities = Vec::new();
        if let Some(model) = model {
            for (primitive, part) in model.parts.into_iter().enumerate() {
                entities.push(
                    commands
                        .spawn((
                            Name::new(format!("P4 native asset {id} LOD {lod}")),
                            P4PlacedPart {
                                id,
                                package_sha256: identity.package_sha256.clone(),
                                lod,
                                triangles: part.triangles,
                                primitive,
                                diagnostic: false,
                            },
                            Mesh3d(part.mesh),
                            MeshMaterial3d(part.material),
                            Transform::from_translation(base)
                                .with_rotation(rotation)
                                .with_scale(scaled),
                            RenderLayers::layer(LAYER),
                        ))
                        .id(),
                );
            }
        } else {
            if available == AssetAvailability::Ready {
                let invalid = AssetAvailability::Invalid(
                    "Не удалось подготовить нативную сетку или текстуры".into(),
                );
                runtime
                    .resolved
                    .insert(identity.clone(), Resolved::Unavailable(invalid.clone()));
                runtime
                    .placed_status
                    .insert(id, (identity.package_sha256.clone(), invalid));
            }
            let (mesh, material) = runtime.gpu.diagnostic(&mut meshes, &mut materials);
            entities.push(
                commands
                    .spawn((
                        Name::new(format!(
                            "P4 unresolved asset dimensions {id}: {available:?}"
                        )),
                        P4PlacedPart {
                            id,
                            package_sha256: identity.package_sha256.clone(),
                            lod,
                            triangles: 0,
                            primitive: 0,
                            diagnostic: true,
                        },
                        Mesh3d(mesh),
                        MeshMaterial3d(material),
                        Transform::from_translation(base)
                            .with_rotation(rotation)
                            .with_scale(actual),
                        RenderLayers::layer(LAYER),
                        bevy::light::NotShadowCaster,
                    ))
                    .id(),
            );
        }
        info!(
            "P4 placed asset id={id}, sha={}, lod={lod}, parts={}, availability={available:?}",
            identity.package_sha256,
            entities.len()
        );
        cache.entries.insert(id, PlacedEntry { key, entities });
    }
    runtime.placed_status.retain(|id, _| live.contains(id));
    cache.entries.retain(|id, entry| {
        if live.contains(id) {
            true
        } else {
            for entity in &entry.entities {
                commands.entity(*entity).despawn();
            }
            false
        }
    });
}

#[derive(Clone)]
pub(in crate::spaces) struct AssetPreviewRequest {
    pub serial: u64,
    pub load_epoch: u64,
    pub package: Arc<ValidatedPackage>,
    pub orbit_yaw: f32,
    pub orbit_pitch: f32,
    pub distance_factor: f32,
    pub lod: usize,
    pub photometry: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::spaces) enum AssetPreviewState {
    #[default]
    Idle,
    Pending,
    Ready,
    Failed,
}
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub(in crate::spaces) struct AssetPreviewStatus {
    pub serial: u64,
    pub load_epoch: u64,
    pub package_sha256: String,
    pub state: AssetPreviewState,
    pub mesh_count: usize,
    pub triangle_count: usize,
    pub measured_bounds_m: Option<[[f32; 3]; 2]>,
    pub texture_count: usize,
    pub ies_available: bool,
    pub error: Option<String>,
}
#[derive(Resource)]
pub(in crate::spaces) struct AssetPreviewImage(pub Handle<Image>);
#[derive(Component)]
pub(in crate::spaces) struct AssetPreviewCamera;
#[derive(Component)]
pub(in crate::spaces) struct AssetPreviewLamp(bool);
#[derive(Component)]
pub(in crate::spaces) struct AssetPreviewPart;
#[derive(Clone, PartialEq, Eq)]
struct PreviewKey {
    epoch: u64,
    serial: u64,
    sha: String,
    lod: usize,
    photometry: bool,
}
#[derive(Default)]
pub(in crate::spaces) struct PreviewCache {
    key: Option<PreviewKey>,
    bounds: Option<[[f32; 3]; 2]>,
}

pub(in crate::spaces) fn setup(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = images.add(Image::new_target_texture(
        512,
        512,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.insert_resource(AssetPreviewImage(image.clone()));
    commands.init_resource::<AssetPreviewStatus>();
    commands.init_resource::<AssetRuntime>();
    commands.spawn((
        Name::new("Independent asset preview camera"),
        AssetPreviewCamera,
        crate::grove::NonProjectCamera,
        Camera3d::default(),
        Camera {
            is_active: false,
            order: -2,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.32, 0.34, 0.36)),
            ..default()
        },
        RenderTarget::Image(image.into()),
        Projection::Perspective(PerspectiveProjection {
            aspect_ratio: 1.,
            ..default()
        }),
        Transform::from_xyz(3., 2., 3.).looking_at(Vec3::ZERO, Vec3::Y),
        RenderLayers::layer(PREVIEW_LAYER),
        Hdr,
        bevy::light::AmbientLight {
            color: Color::WHITE,
            brightness: 180.,
            ..default()
        },
        Msaa::Off,
        Tonemapping::AcesFitted,
        Exposure { ev100: 10. },
    ));
    commands.spawn((
        Name::new("Independent asset preview key light"),
        AssetPreviewLamp(true),
        PointLight {
            intensity: 100_000.,
            range: 10.,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(2., 5., 3.).looking_at(Vec3::ZERO, Vec3::Y),
        RenderLayers::layer(PREVIEW_LAYER),
    ));
    commands.spawn((
        Name::new("Independent asset preview fill light"),
        AssetPreviewLamp(false),
        PointLight {
            intensity: 35_000.,
            range: 10.,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(-3., 2., -1.).looking_at(Vec3::ZERO, Vec3::Y),
        RenderLayers::layer(PREVIEW_LAYER),
    ));
}

/// Real Type-C candela table -> normalized three-dimensional polar lobe.
/// Its magnitude is a display scale, not a visible light distribution or lux.
fn ies_lobe(profile: &asset_format::PhotometryProfile) -> Option<(Mesh, [[f32; 3]; 2])> {
    let hsteps = 72usize;
    let vsteps = 36usize;
    let peak = (0..=hsteps)
        .flat_map(|h| (0..=vsteps).map(move |v| (h, v)))
        .filter_map(|(h, v)| {
            profile.sample_candela(
                h as f64 * 360. / hsteps as f64,
                v as f64 * 180. / vsteps as f64,
            )
        })
        .fold(0., f64::max);
    if !peak.is_finite() || peak <= 0. {
        return None;
    }
    let mut positions = Vec::new();
    for h in 0..=hsteps {
        let az = h as f64 * std::f64::consts::TAU / hsteps as f64;
        for v in 0..=vsteps {
            let polar = v as f64 * std::f64::consts::PI / vsteps as f64;
            let radius = profile
                .sample_candela(
                    h as f64 * 360. / hsteps as f64,
                    v as f64 * 180. / vsteps as f64,
                )
                .unwrap_or(0.)
                / peak;
            positions.push([
                (radius * polar.sin() * az.cos()) as f32,
                (-radius * polar.cos()) as f32,
                (radius * polar.sin() * az.sin()) as f32,
            ]);
        }
    }
    let mut lines = Vec::new();
    for h in 0..hsteps {
        for v in 0..vsteps {
            let a = (h * (vsteps + 1) + v) as u32;
            if h.is_multiple_of(6) {
                lines.extend([a, a + 1]);
            }
            if v.is_multiple_of(4) {
                lines.extend([a, a + (vsteps + 1) as u32]);
            }
        }
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in &positions {
        let p = Vec3::from_array(*p);
        min = min.min(p);
        max = max.max(p);
    }
    let bounds = [min.to_array(), max.to_array()];
    let normals = vec![[0., 1., 0.]; positions.len()];
    Some((
        Mesh::new(PrimitiveTopology::LineList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_indices(Indices::U32(lines)),
        bounds,
    ))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::spaces) fn update_preview(
    mut commands: Commands,
    e: Res<Editor>,
    state: Res<State>,
    mut runtime: ResMut<AssetRuntime>,
    mut status: ResMut<AssetPreviewStatus>,
    mut cache: Local<PreviewCache>,
    mut camera: Single<(&mut Camera, &mut Transform), With<AssetPreviewCamera>>,
    old: Query<Entity, With<AssetPreviewPart>>,
    mut lights: Query<
        (&AssetPreviewLamp, &mut PointLight, &mut Transform),
        Without<AssetPreviewCamera>,
    >,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let request = state.asset_preview_request(e.load_epoch);
    let Some(request) = request.filter(|request| request.load_epoch == e.load_epoch) else {
        if cache.key.take().is_some() {
            for id in &old {
                commands.entity(id).despawn();
            }
            cache.bounds = None;
        }
        if camera.0.is_active {
            camera.0.is_active = false;
        }
        if status.state != AssetPreviewState::Idle {
            *status = default();
        }
        return;
    };
    let sha = request.package.identity().package_sha256.clone();
    let photometry = request.photometry
        || (request.package.models().is_empty()
            && request.package.material().is_none()
            && request.package.photometry().is_some());
    let key = PreviewKey {
        serial: request.serial,
        epoch: request.load_epoch,
        sha: sha.clone(),
        lod: request.lod,
        photometry,
    };
    let changed = cache.key.as_ref() != Some(&key);
    if changed {
        for id in &old {
            commands.entity(id).despawn();
        }
        cache.key = Some(key);
        cache.bounds = None;
        *status = AssetPreviewStatus {
            serial: request.serial,
            load_epoch: request.load_epoch,
            package_sha256: sha,
            state: AssetPreviewState::Pending,
            ies_available: request.package.photometry().is_some(),
            ..default()
        };
    }
    if status.state == AssetPreviewState::Pending && cache.bounds.is_none() {
        if photometry {
            if let Some((mesh, bounds)) = request.package.photometry().and_then(ies_lobe) {
                commands.spawn((
                    Name::new("Actual normalized IES candela lobe; not lighting calculation"),
                    AssetPreviewPart,
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(materials.add(StandardMaterial {
                        base_color: Color::srgb(0.95, 0.83, 0.36),
                        unlit: true,
                        ..default()
                    })),
                    Transform::IDENTITY,
                    RenderLayers::layer(PREVIEW_LAYER),
                ));
                cache.bounds = Some(bounds);
                status.mesh_count = 1;
            } else {
                status.state = AssetPreviewState::Failed;
                status.error = Some("Нет ненулевой проверенной КСС".into());
            }
        } else if !runtime.gpu.request_textures(&request.package, request.lod) {
            // Verified source, but semantic mip images are still computing.
            // Do not show prior preview or enable Save/Place early.
        } else if let Some(model) = runtime.gpu.prepare(
            &request.package,
            request.lod,
            &mut meshes,
            &mut materials,
            &mut images,
        ) {
            cache.bounds = Some(model.bounds);
            status.mesh_count = model.parts.len();
            status.triangle_count = model.parts.iter().map(|p| p.triangles).sum();
            status.texture_count = model.texture_keys.len();
            if !request.package.models().is_empty() {
                status.measured_bounds_m = Some(model.bounds);
            }
            for part in model.parts {
                commands.spawn((
                    Name::new("Verified asset preview primitive"),
                    AssetPreviewPart,
                    Mesh3d(part.mesh),
                    MeshMaterial3d(part.material),
                    Transform::IDENTITY,
                    RenderLayers::layer(PREVIEW_LAYER),
                ));
            }
        } else {
            status.state = AssetPreviewState::Failed;
            status.error = Some(
                if runtime.gpu.mip_failed.contains(&(
                    request.package.identity().package_sha256.clone(),
                    request.lod,
                )) {
                    "Подготовка текстур прервана; повторите предпросмотр".into()
                } else {
                    "Нет поддерживаемой модели или материала".into()
                },
            );
        }
    } else if status.state == AssetPreviewState::Pending
        && old.iter().count() == status.mesh_count
        && status.mesh_count > 0
    {
        // ECS witness: the exact preview primitives are actually installed.
        // GPU raster and actual output are separately tested with native image.
        status.state = AssetPreviewState::Ready;
        info!(
            "P4 actual native preview ready serial={} sha={} meshes={} tris={} texture_maps={} physical_bounds={:?} ies={}",
            status.serial,
            status.package_sha256,
            status.mesh_count,
            status.triangle_count,
            status.texture_count,
            status.measured_bounds_m,
            status.ies_available
        );
    }
    camera.0.is_active = cache.bounds.is_some();
    if let Some([min, max]) = cache.bounds {
        let min = Vec3::from_array(min);
        let max = Vec3::from_array(max);
        let center = (min + max) * 0.5;
        let radius = (max - min).length().max(0.05) * 0.5;
        let yaw = if request.orbit_yaw.is_finite() {
            request.orbit_yaw
        } else {
            0.7
        };
        let pitch = if request.orbit_pitch.is_finite() {
            request.orbit_pitch.clamp(0.05, 1.45)
        } else {
            0.5
        };
        let distance = radius
            * 2.65
            * if request.distance_factor.is_finite() {
                request.distance_factor.clamp(0.35, 4.)
            } else {
                1.
            };
        let offset = Vec3::new(
            yaw.cos() * pitch.cos(),
            pitch.sin(),
            yaw.sin() * pitch.cos(),
        ) * distance;
        *camera.1 = Transform::from_translation(center + offset).looking_at(center, Vec3::Y);
        for (role, mut light, mut transform) in &mut lights {
            let (direction, power) = if role.0 {
                (Vec3::new(0.6, 1.3, 1.).normalize(), 100_000.)
            } else {
                (Vec3::new(-1., 0.7, -0.6).normalize(), 35_000.)
            };
            transform.translation = center + direction * radius * 2.;
            light.intensity = power * radius * radius;
            light.range = radius * 8.;
        }
    }
}

/// Verify real native mesh/material payload against the independent validated
/// byte DTO. Used by focused package tests and actual opt-in native scene QA.
fn verify_mesh(mesh: &Mesh, expected: &DecodedMesh) {
    use bevy::mesh::VertexAttributeValues as V;
    assert!(
        matches!(mesh.attribute(Mesh::ATTRIBUTE_POSITION),Some(V::Float32x3(v)) if v==&expected.positions)
    );
    assert!(
        matches!(mesh.attribute(Mesh::ATTRIBUTE_NORMAL),Some(V::Float32x3(v)) if v==&expected.normals)
    );
    assert!(matches!(mesh.indices(),Some(Indices::U32(v)) if v==&expected.indices));
    match &expected.uv0 {
        Some(expected) => assert!(
            matches!(mesh.attribute(Mesh::ATTRIBUTE_UV_0),Some(V::Float32x2(v)) if v==expected)
        ),
        None => assert!(mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_none()),
    }
    match &expected.tangents {
        Some(expected) => assert!(
            matches!(mesh.attribute(Mesh::ATTRIBUTE_TANGENT),Some(V::Float32x4(v)) if v==expected)
        ),
        None => assert!(mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_none()),
    }
}
fn verify_material(
    material: &StandardMaterial,
    expected: &DecodedMaterial,
    images: &Assets<Image>,
) {
    let c = material.base_color.to_linear();
    assert!((c.red - expected.base_color[0]).abs() < 1e-6);
    assert!((c.green - expected.base_color[1]).abs() < 1e-6);
    assert!((c.blue - expected.base_color[2]).abs() < 1e-6);
    assert!((c.alpha - expected.base_color[3]).abs() < 1e-6);
    assert_eq!(material.metallic, expected.metallic);
    assert_eq!(material.perceptual_roughness, expected.roughness);
    assert_eq!(material.double_sided, expected.double_sided);
    assert!((material.emissive.red - expected.emissive[0]).abs() < 1e-6);
    assert!((material.emissive.green - expected.emissive[1]).abs() < 1e-6);
    assert!((material.emissive.blue - expected.emissive[2]).abs() < 1e-6);
    for (handle, source) in [
        (&material.base_color_texture, &expected.base_color_texture),
        (
            &material.metallic_roughness_texture,
            &expected.metallic_roughness_texture,
        ),
        (&material.normal_map_texture, &expected.normal_texture),
        (&material.occlusion_texture, &expected.occlusion_texture),
        (&material.emissive_texture, &expected.emissive_texture),
    ] {
        match (handle, source) {
            (None, None) => {}
            (Some(handle), Some(source)) => {
                let image = images.get(handle).expect("actual native image");
                assert_eq!(image.texture_descriptor.size.width, source.width);
                assert_eq!(image.texture_descriptor.size.height, source.height);
                assert_eq!(
                    image.texture_descriptor.format,
                    if source.srgb {
                        TextureFormat::Rgba8UnormSrgb
                    } else {
                        TextureFormat::Rgba8Unorm
                    }
                );
                assert_eq!(
                    image.data.as_ref().unwrap().get(..source.rgba8.len()),
                    Some(source.rgba8.as_ref())
                );
            }
            _ => panic!("PBR texture role missing or fabricated"),
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(in crate::spaces) fn native_witness(
    e: Res<Editor>,
    runtime: Res<AssetRuntime>,
    projection: Res<DetailProjection>,
    parts: Query<(
        &P4PlacedPart,
        &Transform,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    meshes: Res<Assets<Mesh>>,
    materials: Res<Assets<StandardMaterial>>,
    images: Res<Assets<Image>>,
    mut last: Local<
        Option<
            Vec<(
                EntityId,
                String,
                usize,
                usize,
                bool,
                [f32; 3],
                [f32; 3],
                [f32; 4],
            )>,
        >,
    >,
) {
    if std::env::var_os("P4_NATIVE_RENDER_QA").is_none()
        || !projection.active
        || projection.detail_request.is_some()
    {
        *last = None;
        return;
    }
    let mut now = parts
        .iter()
        .map(|(part, t, _, _)| {
            (
                part.id,
                part.package_sha256.clone(),
                part.lod,
                part.primitive,
                part.diagnostic,
                t.translation.to_array(),
                t.scale.to_array(),
                t.rotation.to_array(),
            )
        })
        .collect::<Vec<_>>();
    now.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
    if last.as_ref() == Some(&now) {
        return;
    }
    // Deferred changes may settle after this system in some scheduling modes.
    // Only inspect complete current pins, never a prior document.
    if parts.iter().any(|(part, _, _, _)| {
        e.doc
            .model
            .pinned_asset(part.id)
            .is_none_or(|pin| pin.identity.package_sha256 != part.package_sha256)
    }) {
        return;
    }
    let mut unique = BTreeSet::new();
    let mut render_triangles = 0;
    let mut diagnostics = 0;
    let mut instances = BTreeSet::new();
    for (part, transform, mesh, material) in &parts {
        let pin = e.doc.model.pinned_asset(part.id).unwrap();
        let asset = e
            .doc
            .model
            .detailed_assets()
            .find(|(id, _)| *id == part.id)
            .unwrap()
            .1;
        let (_, base) = projection
            .asset_bounds
            .get(&part.id)
            .expect("real terrain placement");
        assert!(transform.translation.distance(base.as_vec3()) < 1e-4);
        if part.diagnostic {
            diagnostics += 1;
            assert_eq!(part.triangles, 0);
            continue;
        }
        let Some(Resolved::Ready(package)) = runtime.resolved.get(&pin.identity) else {
            panic!("Real native geometry without exact verified pin")
        };
        let source = &package.models()[part.lod];
        let primitive = &source.primitives[part.primitive];
        verify_mesh(meshes.get(&mesh.0).unwrap(), primitive);
        verify_material(
            materials.get(&material.0).unwrap(),
            &source.materials[primitive.material_index],
            &images,
        );
        let spec = pin.manifest.model.as_ref().unwrap();
        let expected = Vec3::new(
            (asset.width_m / spec.dimensions_m[0]) as f32,
            (asset.height_m / spec.dimensions_m[2]) as f32,
            (asset.depth_m / spec.dimensions_m[1]) as f32,
        );
        assert!(transform.scale.distance(expected) < 1e-5);
        assert!(
            transform
                .rotation
                .dot(Quat::from_rotation_y(asset.yaw_deg.to_radians() as f32))
                .abs()
                > 1. - 1e-5
        );
        assert_eq!(part.triangles, primitive.indices.len() / 3);
        render_triangles += part.triangles;
        instances.insert(part.id);
        unique.insert((
            format!("{:?}", mesh.0.id()),
            format!("{:?}", material.0.id()),
        ));
    }
    info!(
        "P4_NATIVE_WITNESS instances={} shared_mesh_material_pairs={} triangles={} diagnostic_bounds={} actual_tin={}",
        instances.len(),
        unique.len(),
        render_triangles,
        diagnostics,
        projection.terrain.tin.is_some()
    );
    *last = Some(now);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wait_for_mips(cache: &mut GpuCache, package: &ValidatedPackage, lod: usize) {
        let start = std::time::Instant::now();
        while !cache.request_textures(package, lod) {
            cache.poll_mips();
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "bounded texture worker did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[test]
    fn actual_thresholds_use_hysteresis() {
        let thresholds = [0.5, 0.2, 0.];
        assert_eq!(lod_for(&thresholds, 0.7, None), 0);
        assert_eq!(lod_for(&thresholds, 0.48, Some(0)), 0);
        assert_eq!(lod_for(&thresholds, 0.4, Some(0)), 1);
        assert_eq!(lod_for(&thresholds, 0.51, Some(1)), 1);
        assert_eq!(lod_for(&thresholds, 0.6, Some(1)), 0);
        assert_eq!(lod_for(&thresholds, 0.08, Some(1)), 2);
    }
    #[test]
    fn exact_rectangular_semantic_mip_zero_and_alpha() {
        let bytes = vec![
            255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 255, 128, 255, 255, 255, 64, 30, 70, 90, 32, 100,
            50, 20, 16,
        ];
        let mut image = Image::new(
            Extent3d {
                width: 3,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            bytes.clone(),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        assert!(pbr_mips(&mut image, true, None));
        assert_eq!(image.texture_descriptor.mip_level_count, 2);
        assert_eq!(&image.data.as_ref().unwrap()[..bytes.len()], bytes);
        assert_eq!(image.data.as_ref().unwrap().len(), bytes.len() + 4);
        assert_eq!(image.data.as_ref().unwrap()[bytes.len() + 3], 83);
    }
    #[test]
    fn linear_mips_use_exact_odd_and_even_byte_means() {
        for (pixels, expected) in [
            (vec![0u8, 1], 1u8),
            (vec![0, 1, 1], 1),
            (vec![0, 0, 1], 0),
            (vec![81, 82, 82, 83], 82),
        ] {
            let n = pixels.len() as u32;
            let bytes = pixels.into_iter().flat_map(|v| [v; 4]).collect::<Vec<_>>();
            let mut image = Image::new(
                Extent3d {
                    width: n,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                bytes.clone(),
                TextureFormat::Rgba8Unorm,
                RenderAssetUsages::default(),
            );
            assert!(pbr_mips(&mut image, false, None));
            let data = image.data.as_ref().unwrap();
            assert_eq!(&data[..bytes.len()], bytes);
            // For width4 this case has pair means82/83, then 83; choose
            // the first reduced level rather than a recursive whole mean.
            if n < 4 {
                assert_eq!(&data[bytes.len()..], &[expected; 4]);
            } else {
                assert_eq!(&data[bytes.len()..bytes.len() + 4], &[expected; 4]);
            }
        }
    }
    #[test]
    fn cancelled_mip_preparation_never_publishes_partial_image() {
        let bytes = vec![127u8; 64 * 32 * 4];
        let tex = DecodedTexture {
            sha256: "fixture".into(),
            width: 64,
            height: 32,
            rgba8: Arc::from(bytes),
            srgb: true,
        };
        let stop = AtomicBool::new(true);
        assert!(make_texture_image(&tex, Some(&stop)).is_none());
        stop.store(false, Ordering::Relaxed);
        let completed = make_texture_image(&tex, Some(&stop)).unwrap();
        assert_eq!(
            completed.data.as_ref().unwrap().get(..tex.rgba8.len()),
            Some(tex.rgba8.as_ref())
        );
        assert_eq!(completed.texture_descriptor.mip_level_count, 7);
    }
    #[test]
    fn actual_p4_package_native_mesh_texture_handle_witness() {
        let Some(path) = std::env::var_os("P4_RENDER_QA_PACKAGE") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let package = asset_format::validate_package(&bytes).unwrap();
        let mut cache = GpuCache::default();
        let mut meshes = Assets::<Mesh>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let mut images = Assets::<Image>::default();
        for (lod, source) in package.models().iter().enumerate() {
            wait_for_mips(&mut cache, &package, lod);
            let gpu = cache
                .prepare(&package, lod, &mut meshes, &mut materials, &mut images)
                .unwrap();
            assert_eq!(gpu.parts.len(), source.primitives.len());
            assert_eq!(gpu.bounds, [source.aabb.min, source.aabb.max]);
            for (part, primitive) in gpu.parts.iter().zip(&source.primitives) {
                verify_mesh(meshes.get(&part.mesh).unwrap(), primitive);
                verify_material(
                    materials.get(&part.material).unwrap(),
                    &source.materials[primitive.material_index],
                    &images,
                );
            }
            for _ in 0..100 {
                let reused = cache
                    .prepare(&package, lod, &mut meshes, &mut materials, &mut images)
                    .unwrap();
                assert!(
                    gpu.parts
                        .iter()
                        .zip(reused.parts)
                        .all(|(a, b)| a.mesh == b.mesh && a.material == b.material)
                );
            }
            println!(
                "P4 package {} LOD {lod}: {} actual meshes, {} triangles, {} texture channels; 100 shared placements exact",
                package.identity().package_sha256,
                gpu.parts.len(),
                gpu.parts.iter().map(|p| p.triangles).sum::<usize>(),
                gpu.texture_keys.len()
            );
        }
        if package.models().is_empty()
            && let Some(source) = package.material()
        {
            wait_for_mips(&mut cache, &package, 0);
            let gpu = cache
                .prepare(&package, 0, &mut meshes, &mut materials, &mut images)
                .unwrap();
            verify_material(
                materials.get(&gpu.parts[0].material).unwrap(),
                source,
                &images,
            );
        }
        if let Some(profile) = package.photometry() {
            let (lobe, bounds) = ies_lobe(profile).expect("nonzero actual IES lobe");
            assert!(lobe.count_vertices() > 100);
            assert!(bounds[0].iter().zip(bounds[1]).all(|(a, b)| *a <= b));
            assert!(
                bounds[0]
                    .iter()
                    .chain(bounds[1].iter())
                    .all(|x| x.abs() <= 1.01)
            );
            assert!(lobe.indices().unwrap().len() < 72 * 36 * 4);
        }
    }
}
