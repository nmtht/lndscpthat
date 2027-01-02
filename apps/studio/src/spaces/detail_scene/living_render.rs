//! P6 living scene, using only prepared native model records and A's exact
//! architecture/photometric study. Off-main mesh preparation, shared mesh
//! handles, same TIN/root and camera as the existing Detail workspace.
mod mesh;
use super::{
    DetailProjection, DetailRay, LAYER, TerrainView, asset_runtime::AssetRuntime, hardscape_render,
    terrain_adapter::ray_triangle,
};
use crate::{
    grove::{ProjectPlantModel, project_plant_materials},
    spaces::{Editor, visual::State},
};
use asset_format::AssetVersionIdentity;
use bevy::{
    camera::visibility::RenderLayers, math::DVec3, mesh::VertexAttributeValues, prelude::*,
};
use geometry::Point2;
use hardscape::CancelToken;
use project::{Artifact, EntityId, Project, living::PlantVisual};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};
use vegetation::{ArchitectureForm, ArchitectureInput, LeafKind, LivingLimits, PlantGeometry};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::spaces) enum LivingView {
    #[default]
    Scene,
    DirectLux,
}
#[derive(Clone, Debug, Default)]
pub(super) struct LivingStatus {
    pub pending: bool,
    pub issue: Option<String>,
    pub note: Option<String>,
}
#[derive(Clone, Debug)]
pub(super) struct Hit {
    transform: Transform,
    shape: Arc<Collision>,
}
#[derive(Debug, Default)]
struct Collision {
    min: DVec3,
    max: DVec3,
    triangles: Vec<[DVec3; 3]>,
}
impl Hit {
    pub(super) fn hit(&self, ray: DetailRay) -> Option<f64> {
        // Use the actual retained mesh triangles and exact displayed local
        // transform. The affine inverse preserves the world ray parameter.
        let t = &self.transform;
        let inv = t.rotation.inverse();
        let o = (inv * (ray.origin.as_vec3() - t.translation) / t.scale).as_dvec3();
        let d = (inv * ray.direction.as_vec3() / t.scale).as_dvec3();
        let mut lo = 0.0_f64;
        let mut hi = f64::INFINITY;
        for axis in 0..3 {
            if d[axis].abs() < 1e-12 {
                if o[axis] < self.shape.min[axis] || o[axis] > self.shape.max[axis] {
                    return None;
                }
            } else {
                let a = (self.shape.min[axis] - o[axis]) / d[axis];
                let b = (self.shape.max[axis] - o[axis]) / d[axis];
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
                if hi < lo {
                    return None;
                }
            }
        }
        let local = DetailRay {
            origin: o,
            direction: d,
        };
        self.shape
            .triangles
            .iter()
            .filter_map(|tri| ray_triangle(local, *tri))
            .min_by(f64::total_cmp)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    BirchWood,
    Wood,
    Leaf,
    Needle,
    Grass,
    Flower,
}
struct CpuPart {
    slot: Slot,
    mesh: Mesh,
}
struct CpuModel {
    lods: [Vec<CpuPart>; 3],
    branches: usize,
    leaves: usize,
    active: usize,
    h: f64,
    c: f64,
}
fn vec3(a: [f64; 3]) -> Vec3 {
    Vec3::from_array(a.map(|v| v as f32))
}
fn model(input: &ArchitectureInput, cancel: &CancelToken) -> Result<CpuModel, String> {
    let actual = vegetation::generate_architecture(input, LivingLimits::default(), cancel)
        .map_err(|e| e.to_string())?;
    let lods = std::array::from_fn(|lod| model_lod(input, &actual, lod));
    Ok(CpuModel {
        lods,
        branches: actual.branches.len(),
        leaves: actual.leaves.len(),
        active: actual.leaves.iter().filter(|l| l.active).count(),
        h: actual.height_m,
        c: actual.crown_m,
    })
}
fn model_lod(input: &ArchitectureInput, g: &PlantGeometry, lod: usize) -> Vec<CpuPart> {
    let mut parts: BTreeMap<Slot, mesh::Batch> = BTreeMap::new();
    let wood = if input.recipe.form == ArchitectureForm::Broadleaf {
        Slot::BirchWood
    } else {
        Slot::Wood
    };
    // Exact near model untouched. Medium keeps every main stem and
    // primary branch plus a stable third of fine secondary branches.
    // Far keeps stems and the complete primary silhouette, with fewer
    // original centerline samples and radial sides. Preserve every retained
    // parent attachment index (otherwise a twig could visually disconnect).
    let include = |b: &vegetation::Branch| match lod {
        0 => true,
        1 => b.key.secondary == 0 || b.key.secondary % 3 == 1,
        _ => b.key.secondary == 0,
    };
    let mut attachments: BTreeMap<vegetation::BranchKey, BTreeSet<usize>> = BTreeMap::new();
    for b in g.branches.iter().filter(|b| include(b)) {
        if let (Some(parent), Some(index)) = (b.parent, b.attach_index) {
            attachments
                .entry(parent)
                .or_default()
                .insert(usize::from(index));
        }
    }
    for b in g.branches.iter().filter(|b| include(b)) {
        let stride = match lod {
            0 => 1,
            1 => 2,
            _ => 4,
        };
        let attached = attachments.get(&b.key);
        let path = b
            .points
            .iter()
            .copied()
            .zip(b.radii_m.iter().copied())
            .enumerate()
            .filter(|(i, _)| {
                *i == 0
                    || *i + 1 == b.points.len()
                    || *i % stride == 0
                    || attached.is_some_and(|a| a.contains(i))
            })
            .map(|(_, (p, r))| (vec3(p), r as f32))
            .collect::<Vec<_>>();
        parts
            .entry(wood)
            .or_default()
            .tube(&path, [9, 5, 3][lod], [0.88, 0.88, 0.83, 1.]);
    }
    // One actual visible leaf per branch is always retained at reduced LOD,
    // then stable within-branch sampling (no new leaf positions). This keeps
    // outlying silhouette and winter structure rather than a fake billboard.
    let mut visible_branches = BTreeSet::new();
    for l in g.leaves.iter().filter(|l| l.active) {
        let first = visible_branches.insert(l.key.branch);
        let stride = [1, 2, 4][lod];
        if lod > 0 && !first && l.key.index % stride != 0 {
            continue;
        }
        let slot = match l.kind {
            LeafKind::Broadleaf => Slot::Leaf,
            LeafKind::Needle => Slot::Needle,
            LeafKind::Grass => Slot::Grass,
            LeafKind::Flower => Slot::Flower,
        };
        let [r, gg, b] = l.color;
        let p = vec3(l.position);
        let d = vec3(l.direction) * l.length_m as f32;
        let w = vec3(l.side) * l.half_width_m as f32;
        let ridge = w.cross(d).normalize_or(Vec3::Y) * w.length() * 0.18;
        let safe_fold = [
            p + ridge,
            p + d + ridge * 0.82,
            p + d - w - ridge * 0.18,
            p + d + w - ridge * 0.18,
        ]
        .into_iter()
        .all(|q| {
            q.y >= 0.
                && q.y <= g.height_m as f32 + 1e-6
                && q.x.hypot(q.z) <= g.crown_m as f32 * 0.5 + 1e-6
        });
        let batch = parts.entry(slot).or_default();
        match slot {
            Slot::Flower if lod == 0 => batch.flower(p, d, w, [r, gg, b, 1.]),
            Slot::Flower if lod == 1 => batch.flower_medium(p, d, w, [r, gg, b, 1.]),
            Slot::Flower => batch.flower_far(p, d, w, [r, gg, b, 1.]),
            Slot::Grass if lod == 0 => batch.blade(p, d, w, [r, gg, b, 1.]),
            Slot::Grass => batch.triangle([p - w, p + w, p + d], [r, gg, b, 1.]),
            _ => batch.leaf(p, d, w, [r, gg, b, 1.], lod > 0 || !safe_fold),
        }
    }
    parts
        .into_iter()
        .filter_map(|(slot, b)| {
            let _count = b.triangles();
            b.into_mesh().map(|mut mesh| {
                if matches!(slot, Slot::BirchWood | Slot::Wood)
                    && let Err(error) = mesh.generate_tangents()
                {
                    warn!("P6 bark tangent preparation: {error}");
                }
                CpuPart { slot, mesh }
            })
        })
        .collect()
}
#[derive(Clone)]
struct ModelPart {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
    triangles: usize,
}
#[derive(Clone)]
struct VisualModel {
    parts: Vec<ModelPart>,
    collision: Arc<Collision>,
}
struct SharedModel {
    lods: [VisualModel; 3],
    branches: usize,
    leaves: usize,
    active: usize,
    h: f64,
    c: f64,
}
fn collision(parts: &[ModelPart], meshes: &Assets<Mesh>) -> Arc<Collision> {
    let mut c = Collision {
        min: DVec3::splat(f64::INFINITY),
        max: DVec3::splat(f64::NEG_INFINITY),
        triangles: vec![],
    };
    for p in parts {
        let Some(m) = meshes.get(&p.mesh) else {
            continue;
        };
        let Some(VertexAttributeValues::Float32x3(pos)) = m.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            continue;
        };
        for p in pos {
            let p = DVec3::from_array(p.map(f64::from));
            c.min = c.min.min(p);
            c.max = c.max.max(p);
        }
        if let Some(idx) = m.indices() {
            let idx = idx.iter().collect::<Vec<_>>();
            for tri in idx.as_chunks::<3>().0 {
                c.triangles.push(
                    [tri[0], tri[1], tri[2]].map(|i| DVec3::from_array(pos[i].map(f64::from))),
                );
            }
        } else {
            for tri in pos.as_chunks::<3>().0 {
                c.triangles
                    .push([tri[0], tri[1], tri[2]].map(|p| DVec3::from_array(p.map(f64::from))));
            }
        }
    }
    Arc::new(c)
}
#[derive(Clone, PartialEq)]
struct Key {
    epoch: u64,
    rev: u64,
    request: Option<u64>,
    years: u32,
    day: u16,
    generation: u64,
    anchor: Point2,
    datum: f64,
    view: LivingView,
    terrain: TerrainView,
}
#[derive(Clone)]
enum Source {
    Procedural(String),
    Static(AssetVersionIdentity),
}
#[derive(Clone)]
struct Plant {
    id: EntityId,
    root: Vec3,
    yaw: f32,
    source: Source,
    height: f32,
    crown: f32,
}
struct Job {
    cancel: CancelToken,
    rx: Mutex<mpsc::Receiver<Result<BTreeMap<String, CpuModel>, String>>>,
}
#[derive(Component)]
pub(in crate::spaces) struct LivingPart {
    owner: EntityId,
    lod: usize,
    triangles: usize,
}
struct Instance {
    source: Plant,
    entities: Vec<Entity>,
    lod: usize,
    visual: VisualModel,
    transform: Transform,
    scale: Vec3,
    hidden: bool,
}
#[derive(Default)]
pub(in crate::spaces) struct Runtime {
    wanted: Option<Key>,
    job: Option<Job>,
    job_key: Option<Key>,
    descriptors: Vec<Plant>,
    shared: BTreeMap<String, SharedModel>,
    mats: BTreeMap<Slot, Handle<StandardMaterial>>,
    instances: BTreeMap<EntityId, Instance>,
    light_entities: Vec<Entity>,
    overlay_entities: Vec<Entity>,
    issue: Option<String>,
    unavailable: BTreeMap<EntityId, String>,
    geometry_ready: bool,
    light_ready: bool,
    overlay_ready: bool,
    light_note: Option<String>,
    overlay_note: Option<String>,
    static_cache: BTreeMap<(String, usize), VisualModel>,
    hits: Arc<BTreeMap<EntityId, Hit>>,
    last_log: Option<(Key, usize, usize)>,
    wind_tick: u64,
}
fn clear(cache: &mut Runtime, commands: &mut Commands) {
    for (_, i) in std::mem::take(&mut cache.instances) {
        for e in i.entities {
            commands.entity(e).despawn();
        }
    }
    for e in cache
        .light_entities
        .drain(..)
        .chain(cache.overlay_entities.drain(..))
    {
        commands.entity(e).despawn();
    }
    cache.hits = default();
    cache.geometry_ready = false;
    cache.light_ready = false;
    cache.overlay_ready = false;
    cache.issue = None;
    cache.unavailable.clear();
    cache.light_note = None;
    cache.overlay_note = None;
    cache.static_cache.clear();
}
fn collect(
    project: &Project,
    key: &Key,
    projection: &DetailProjection,
) -> Result<(Vec<Plant>, BTreeMap<String, ArchitectureInput>), String> {
    let mut out = vec![];
    let mut inputs = BTreeMap::new();
    let years = f64::from(f32::from_bits(key.years));
    for (id, record) in project.records() {
        let Artifact::Plant { plant } = record else {
            continue;
        };
        let Some(spec) = project.plant_spec(*id) else {
            continue;
        };
        if !project.plant_present(*id, years) {
            continue;
        }
        let Some(root) = projection
            .terrain
            .position(plant.position, projection.anchor)
            .map(|p| p.as_vec3())
        else {
            return Err(format!("Растение #{id} вне поверхности TIN"));
        };
        let (source, height, crown) = match &spec.visual {
            PlantVisual::Procedural { .. } => {
                let input = project
                    .effective_architecture(*id, years, key.day)
                    .ok_or("Нет фактического рецепта растения")?;
                let k = serde_json::to_string(&input).map_err(|e| e.to_string())?;
                let [height, crown] = input.growth.dimensions().map_err(|e| e.to_string())?;
                inputs.entry(k.clone()).or_insert(input);
                (Source::Procedural(k), height as f32, crown as f32)
            }
            PlantVisual::StaticPackage { identity } => (
                Source::Static(identity.clone()),
                plant.planting_height_m as f32,
                plant.planting_crown_m as f32,
            ),
        };
        out.push(Plant {
            id: *id,
            root,
            yaw: spec.yaw_deg.to_radians() as f32,
            source,
            height,
            crown,
        });
    }
    if inputs.len() > 128 {
        return Err(
            "Слишком много уникальных рецептов в одной визуальной сцене; максимум 128".into(),
        );
    }
    Ok((out, inputs))
}
fn slot_material(
    slot: Slot,
    mats: &mut BTreeMap<Slot, Handle<StandardMaterial>>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Handle<StandardMaterial> {
    if let Some(h) = mats.get(&slot) {
        return h.clone();
    }
    let mut m = match slot {
        Slot::BirchWood => project_plant_materials(ProjectPlantModel::Birch, images).remove(0),
        Slot::Wood => project_plant_materials(ProjectPlantModel::Shrub, images).remove(0),
        Slot::Leaf => project_plant_materials(ProjectPlantModel::Birch, images).remove(1),
        Slot::Needle => project_plant_materials(ProjectPlantModel::Spruce, images).remove(1),
        Slot::Grass | Slot::Flower => StandardMaterial {
            double_sided: true,
            cull_mode: None,
            diffuse_transmission: 0.25,
            perceptual_roughness: 0.86,
            ..default()
        },
    };
    if matches!(slot, Slot::Leaf | Slot::Needle | Slot::Grass | Slot::Flower) {
        m.base_color = Color::WHITE;
    }
    let h = materials.add(m);
    mats.insert(slot, h.clone());
    h
}
fn upload(
    cpu: CpuModel,
    cache: &mut Runtime,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> SharedModel {
    let lods = cpu.lods.map(|parts| {
        let parts = parts
            .into_iter()
            .map(|p| {
                let triangles = p
                    .mesh
                    .indices()
                    .map_or(p.mesh.count_vertices() / 3, |i| i.len() / 3);
                let mesh = meshes.add(p.mesh);
                let material = slot_material(p.slot, &mut cache.mats, materials, images);
                ModelPart {
                    mesh,
                    material,
                    triangles,
                }
            })
            .collect::<Vec<_>>();
        VisualModel {
            collision: collision(&parts, meshes),
            parts,
        }
    });
    SharedModel {
        lods,
        branches: cpu.branches,
        leaves: cpu.leaves,
        active: cpu.active,
        h: cpu.h,
        c: cpu.c,
    }
}
fn lod(p: &Plant, projection: &DetailProjection, prior: Option<usize>) -> usize {
    let size = p.height.max(p.crown);
    let span = projection.top.map_or_else(
        || {
            2. * (projection.camera.translation - p.root).length().max(0.01)
                * (projection.fov * 0.5).tan()
        },
        |top| top.height_m,
    );
    let fraction = size / span.max(0.01);
    let (near, medium) = if matches!(&p.source, Source::Procedural(_)) {
        (0.22, 0.08)
    } else {
        (0.15, 0.04)
    };
    match prior {
        Some(0) if fraction > near * 0.80 => 0,
        Some(1) if fraction > medium * 0.80 && fraction < near * 1.12 => 1,
        Some(2) if fraction < medium * 1.12 => 2,
        _ if fraction > near => 0,
        _ if fraction > medium => 1,
        _ => 2,
    }
}
fn spawn_instance(
    commands: &mut Commands,
    p: Plant,
    visual: VisualModel,
    lod: usize,
    scale: Vec3,
) -> Instance {
    let transform = Transform::from_translation(p.root)
        .with_rotation(Quat::from_rotation_y(p.yaw))
        .with_scale(scale);
    let entities = visual
        .parts
        .iter()
        .map(|part| {
            commands
                .spawn((
                    Name::new(format!("P6 фактическое растение #{}", p.id)),
                    LivingPart {
                        owner: p.id,
                        lod,
                        triangles: part.triangles,
                    },
                    Mesh3d(part.mesh.clone()),
                    MeshMaterial3d(part.material.clone()),
                    transform,
                    RenderLayers::layer(LAYER),
                ))
                .id()
        })
        .collect();
    Instance {
        source: p,
        entities,
        lod,
        visual,
        transform,
        scale,
        hidden: false,
    }
}
#[allow(clippy::too_many_arguments)]
fn static_model(
    id: &AssetVersionIdentity,
    p: &Plant,
    lod: usize,
    runtime: &mut AssetRuntime,
    cache: &mut BTreeMap<(String, usize), VisualModel>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Result<Option<(VisualModel, Vec3, usize)>, String> {
    let Some(package) = runtime.living_package(id)? else {
        return Ok(None);
    };
    let actual_lod = lod.min(package.models().len().saturating_sub(1));
    let Some(gpu) = runtime.living_model(&package, actual_lod, meshes, materials, images)? else {
        return Ok(None);
    };
    let spec = package
        .manifest()
        .model
        .as_ref()
        .ok_or("Нет паспорта статического растения")?;
    let dims = spec.dimensions_m;
    let span = Vec3::new(dims[0] as f32, dims[2] as f32, dims[1] as f32);
    let width = span.x.max(span.z);
    if !(span.y > 0. && width > 0.) {
        return Err("Некорректный размер статической модели".into());
    }
    let key = (id.package_sha256.clone(), actual_lod);
    let visual = cache
        .entry(key)
        .or_insert_with(|| {
            let parts = gpu
                .parts
                .into_iter()
                .map(|p| ModelPart {
                    mesh: p.mesh,
                    material: p.material,
                    triangles: p.triangles,
                })
                .collect::<Vec<_>>();
            VisualModel {
                collision: collision(&parts, meshes),
                parts,
            }
        })
        .clone();
    Ok(Some((
        visual,
        Vec3::new(p.crown / width, p.height / span.y, p.crown / width),
        actual_lod,
    )))
}
fn key(e: &Editor, s: &State, p: &DetailProjection, request: Option<u64>) -> Key {
    Key {
        epoch: e.load_epoch,
        rev: e.doc.model.revision(),
        request,
        years: s.living_design_years().to_bits(),
        day: s.detail_environment.season.rem_euclid(365) as u16,
        generation: s.asset_library_generation(),
        anchor: p.anchor,
        datum: p.terrain.datum,
        view: s.living_view(),
        terrain: p.terrain_view,
    }
}

mod lighting;
#[allow(clippy::too_many_arguments)]
pub(in crate::spaces) fn update(
    mut commands: Commands,
    e: Res<Editor>,
    s: Res<State>,
    time: Res<Time>,
    mut projection: ResMut<DetailProjection>,
    mut cache: Local<Runtime>,
    mut assets: ResMut<AssetRuntime>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    projection.living_status = LivingStatus::default();
    projection.living_hits = default();
    let prepared = hardscape_render::candidate(&e, &s);
    let project = hardscape_render::scene_project(&e, prepared.as_ref());
    if !projection.active
        || projection.terrain_view != TerrainView::Proposed
        || project.living_view().is_none()
    {
        if cache.wanted.is_some() {
            clear(&mut cache, &mut commands);
            cache.wanted = None;
            cache.shared.clear();
        }
        if let Some(job) = &cache.job {
            job.cancel.cancel();
        }
        return;
    }
    let wanted = key(&e, &s, &projection, prepared.as_ref().map(|(id, _)| *id));
    let mut inputs = BTreeMap::new();
    if cache.wanted.as_ref() != Some(&wanted) {
        clear(&mut cache, &mut commands);
        if let Some(job) = &cache.job {
            job.cancel.cancel();
        }
        cache.wanted = Some(wanted.clone());
        match collect(project, &wanted, &projection) {
            Ok((plants, recipes)) => {
                cache.descriptors = plants;
                let keys = recipes.keys().collect::<BTreeSet<_>>();
                cache.shared.retain(|k, _| keys.contains(k));
                inputs = recipes
                    .into_iter()
                    .filter(|(k, _)| !cache.shared.contains_key(k))
                    .collect();
                cache.geometry_ready = inputs.is_empty();
            }
            Err(problem) => {
                cache.issue = Some(problem);
                cache.descriptors.clear();
            }
        }
    }
    // Only one worker; old serial is cancelled and may never install.
    if let Some(job) = &cache.job {
        let result = job.rx.lock().unwrap_or_else(|p| p.into_inner()).try_recv();
        match result {
            Ok(out) => {
                let current = cache.job_key.as_ref() == Some(&wanted) && !job.cancel.is_cancelled();
                cache.job = None;
                cache.job_key = None;
                if current {
                    match out {
                        Ok(out) => {
                            for (k, cpu) in out {
                                let gpu = upload(
                                    cpu,
                                    &mut cache,
                                    &mut meshes,
                                    &mut materials,
                                    &mut images,
                                );
                                cache.shared.insert(k, gpu);
                            }
                            cache.geometry_ready = true;
                        }
                        Err(problem) => cache.issue = Some(problem),
                    }
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                let current = cache.job_key.as_ref() == Some(&wanted);
                cache.job = None;
                cache.job_key = None;
                if current {
                    cache.issue = Some("Рабочий поток архитектуры растения прерван".into());
                }
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    if !cache.geometry_ready && cache.issue.is_none() && cache.job.is_none() {
        if inputs.is_empty() {
            match collect(project, &wanted, &projection) {
                Ok((_, recipes)) => {
                    inputs = recipes
                        .into_iter()
                        .filter(|(k, _)| !cache.shared.contains_key(k))
                        .collect()
                }
                Err(problem) => cache.issue = Some(problem),
            }
        }
        if inputs.is_empty() && cache.issue.is_none() {
            cache.geometry_ready = true;
        } else if cache.issue.is_none() {
            let cancel = CancelToken::default();
            let worker_cancel = cancel.clone();
            let (tx, rx) = mpsc::channel();
            let already = cache
                .shared
                .values()
                .flat_map(|m| &m.lods)
                .flat_map(|m| &m.parts)
                .map(|p| p.triangles)
                .sum::<usize>();
            std::thread::spawn(move || {
                let mut budget = 3_000_000usize.saturating_sub(already);
                let start = Instant::now();
                let result = inputs
                    .into_iter()
                    .map(|(k, input)| {
                        if worker_cancel.is_cancelled() {
                            return Err("Отменено".into());
                        }
                        let m=model(&input,&worker_cancel)?;
                        let triangles=m.lods.iter().flatten().map(|p|p.mesh.indices().map_or(p.mesh.count_vertices()/3,|i|i.len()/3)).sum::<usize>();
                        if triangles>budget{return Err("Лимит общих визуальных мешей растений (3 млн треугольников); проект не изменён".into());}
                        budget-=triangles;
                        Ok((k,m))
                    })
                    .collect::<Result<BTreeMap<_, _>, String>>();
                info!(
                    "P6_ARCH_CPU_MS={:.3} exact architecture worker",
                    start.elapsed().as_secs_f64() * 1000.
                );
                let _ = tx.send(result);
            });
            cache.job = Some(Job {
                cancel,
                rx: Mutex::new(rx),
            });
            cache.job_key = Some(wanted.clone());
        }
    }
    let mut pending = !cache.geometry_ready;
    if cache.geometry_ready && cache.issue.is_none() {
        for p in cache.descriptors.clone() {
            if cache.unavailable.contains_key(&p.id) {
                continue;
            }
            let prior = cache.instances.get(&p.id).map(|i| i.lod);
            let target = lod(&p, &projection, prior);
            if prior == Some(target) {
                continue;
            }
            let visual = match &p.source {
                Source::Procedural(k) => cache
                    .shared
                    .get(k)
                    .map(|m| (m.lods[target].clone(), Vec3::ONE, target))
                    .ok_or_else(|| "Нет актуальной архитектуры".into())
                    .map(Some),
                Source::Static(identity) => static_model(
                    identity,
                    &p,
                    target,
                    &mut assets,
                    &mut cache.static_cache,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                ),
            };
            match visual {
                Ok(Some((visual, scale, _actual))) => {
                    if let Some(old) = cache.instances.remove(&p.id) {
                        for entity in old.entities {
                            commands.entity(entity).despawn();
                        }
                    }
                    if visual.parts.is_empty() {
                        continue;
                    }
                    let instance = spawn_instance(&mut commands, p, visual, target, scale);
                    cache.instances.insert(instance.source.id, instance);
                }
                Ok(None) => {
                    if prior.is_none() {
                        pending = true;
                    }
                }
                Err(problem) => {
                    let affected = prepared.is_some()
                        && (e.doc.model.record(p.id) != project.record(p.id)
                            || e.doc.model.plant_spec(p.id) != project.plant_spec(p.id));
                    if affected || !matches!(p.source, Source::Static(_)) {
                        cache.issue = Some(problem);
                        break;
                    }
                    // Exact pin is unavailable, no fake plant or invalid hit;
                    // other committed/unrelated candidate objects remain real.
                    cache.unavailable.insert(p.id, problem);
                }
            }
        }
    }
    if !cache.light_ready && cache.issue.is_none() {
        match lighting::install_lights(
            &mut commands,
            &mut cache,
            project,
            &projection,
            &assets,
            &mut meshes,
            &mut materials,
            wanted.view,
        ) {
            Ok((ready, note)) => {
                cache.light_ready = ready;
                cache.light_note = note;
                pending |= !ready;
            }
            Err(problem) => cache.issue = Some(problem),
        }
    }
    if !cache.overlay_ready && cache.issue.is_none() {
        match lighting::study_overlay(
            &mut commands,
            &mut cache,
            project,
            &projection,
            &mut meshes,
            &mut materials,
            wanted.view == LivingView::DirectLux,
        ) {
            Ok(note) => {
                cache.overlay_ready = true;
                cache.overlay_note = note;
            }
            Err(problem) => cache.issue = Some(problem),
        }
    }
    // Study provenance digest can include a very large terrain and domain;
    // calculate only once on a new exact source key, never per render frame.
    let note = cache.overlay_note.clone();
    // Small bounded visual root-pivot sway, no mesh re-generation. Only native
    // procedural forms near camera; static imported asset remains exactly fixed.
    let tick = (time.elapsed_secs() * 8.) as u64;
    let update_wind = tick != cache.wind_tick;
    if update_wind {
        cache.wind_tick = tick;
    }
    let strength = match s.detail_environment.weather {
        3 => 0.018,
        4 => 0.010,
        1 | 2 => 0.006,
        _ => 0.002,
    };
    let mut hits = BTreeMap::new();
    for (id, instance) in &mut cache.instances {
        let root = if let Some((owner, at)) = s.detail_preview_world
            && owner == *id
        {
            if let Some(root) = projection
                .terrain
                .position(at, projection.anchor)
                .map(|p| p.as_vec3())
            {
                root
            } else {
                if !instance.hidden {
                    for entity in &instance.entities {
                        commands.entity(*entity).insert(Visibility::Hidden);
                    }
                    instance.hidden = true;
                }
                continue;
            }
        } else {
            instance.source.root
        };
        if update_wind || root != instance.transform.translation {
            let phase = (*id as f32 * 0.618).fract() * std::f32::consts::TAU;
            let tilt =
                if matches!(instance.source.source, Source::Procedural(_)) && instance.lod == 0 {
                    strength * (time.elapsed_secs() * 1.25 + phase).sin()
                } else {
                    0.
                };
            let transform = Transform::from_translation(root)
                .with_rotation(
                    Quat::from_rotation_z(tilt) * Quat::from_rotation_y(instance.source.yaw),
                )
                .with_scale(instance.scale);
            if transform != instance.transform {
                for entity in &instance.entities {
                    commands.entity(*entity).insert(transform);
                }
                instance.transform = transform;
            }
        }
        if instance.hidden {
            for entity in &instance.entities {
                commands.entity(*entity).insert(Visibility::Inherited);
            }
            instance.hidden = false;
        }
        hits.insert(
            *id,
            Hit {
                transform: instance.transform,
                shape: instance.visual.collision.clone(),
            },
        );
    }
    cache.hits = Arc::new(hits);
    projection.living_hits = cache.hits.clone();
    let unresolved = cache.issue.clone();
    pending |= !cache.light_ready;
    let missing = (!cache.unavailable.is_empty()).then(|| {
        format!(
            "{} статических растений не показаны: {}",
            cache.unavailable.len(),
            cache
                .unavailable
                .iter()
                .take(3)
                .map(|(id, n)| format!("#{id} {n}"))
                .collect::<Vec<_>>()
                .join("; ")
        )
    });
    let note = note.or_else(|| cache.light_note.clone()).or_else(|| {
        project
            .living_view()
            .filter(|v| !v.lights.is_empty())
            .map(|_| {
                "Нативный свет — приближённая оптика; прямые люксы отдельно по проверенной КСС"
                    .into()
            })
    });
    let note = match (note, missing) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (a, b) => a.or(b),
    };
    projection.living_status = LivingStatus {
        pending: pending && unresolved.is_none(),
        issue: unresolved,
        note,
    };
    let log = (wanted.clone(), cache.instances.len(), cache.shared.len());
    if !projection.living_status.pending && cache.last_log.as_ref() != Some(&log) {
        let parts = cache
            .instances
            .values()
            .map(|i| i.visual.parts.len())
            .sum::<usize>();
        let triangles = cache
            .instances
            .values()
            .flat_map(|i| &i.visual.parts)
            .map(|p| p.triangles)
            .sum::<usize>();
        let unique = cache
            .instances
            .values()
            .flat_map(|i| &i.visual.parts)
            .map(|p| p.mesh.id())
            .collect::<BTreeSet<_>>()
            .len();
        let actual = cache
            .shared
            .values()
            .map(|m| (m.branches, m.leaves, m.active, m.h, m.c))
            .collect::<Vec<_>>();
        info!(
            "P6_NATIVE_LIVING request={:?} owners={} mesh_parts={parts} shared_meshes={unique} actual_triangles={triangles} variant_models={} actual_tin={} architecture={actual:?} issue={:?}",
            wanted.request,
            cache.instances.len(),
            cache.shared.len(),
            projection.terrain.tin.is_some(),
            projection.living_status.issue
        );
        cache.last_log = Some(log);
    }
}

pub(in crate::spaces) fn native_witness(
    projection: Res<DetailProjection>,
    parts: Query<(&LivingPart, &Mesh3d, &Transform)>,
    meshes: Res<Assets<Mesh>>,
    mut previous: Local<Option<(usize, usize)>>,
) {
    if std::env::var_os("P6_NATIVE_RENDER_QA").is_none()
        || projection.living_status.pending
        || projection.living_status.issue.is_some()
    {
        return;
    }
    let mut owners = BTreeSet::new();
    let mut count = 0usize;
    let mut shared = BTreeSet::new();
    let mut by_lod: [(BTreeSet<EntityId>, usize, BTreeSet<_>); 3] =
        std::array::from_fn(|_| (BTreeSet::new(), 0, BTreeSet::new()));
    for (part, mesh, transform) in &parts {
        let actual = meshes.get(&mesh.0).expect("actual living mesh");
        let tris = actual
            .indices()
            .map_or(actual.count_vertices() / 3, |i| i.len() / 3);
        assert_eq!(tris, part.triangles);
        assert!(part.lod < 3);
        assert!(transform.translation.is_finite());
        owners.insert(part.owner);
        shared.insert(mesh.0.id());
        count += tris;
        by_lod[part.lod].0.insert(part.owner);
        by_lod[part.lod].1 += tris;
        by_lod[part.lod].2.insert(mesh.0.id());
        let hit = projection
            .living_hits
            .get(&part.owner)
            .expect("actual native living hit shape");
        assert_eq!(hit.transform, *transform);
    }
    if *previous != Some((owners.len(), count)) {
        assert_eq!(owners.len(), projection.living_hits.len());
        let lod = by_lod.map(|(owners, triangles, meshes)| (owners.len(), triangles, meshes.len()));
        info!(
            "P6_NATIVE_MESH_WITNESS owners={} triangles={count} shared_meshes={} lod_owner_tri_mesh={lod:?} actual_native_parts_and_pick=true",
            owners.len(),
            shared.len()
        );
        *previous = Some((owners.len(), count));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vegetation::{ArchitectureRecipe, GrowthSpec, PhenologyKind, PhenologyRecipe};
    fn input(form: ArchitectureForm, day: u16, age: f64) -> ArchitectureInput {
        let phenology = PhenologyRecipe {
            kind: if form == ArchitectureForm::Conifer {
                PhenologyKind::Evergreen
            } else {
                PhenologyKind::Deciduous
            },
            ..default()
        };
        ArchitectureInput {
            recipe: ArchitectureRecipe::preset(form),
            growth: GrowthSpec {
                planting_height_m: 2.,
                planting_crown_m: 1.5,
                mature_height_m: 8.,
                mature_crown_m: 5.,
                growth_years: 12,
                age_years: age,
            },
            phenology,
            day_of_year: day,
        }
    }
    #[test]
    fn native_actual_vertices_remain_inside_authored_crown_and_growth_height() {
        for form in [
            ArchitectureForm::Broadleaf,
            ArchitectureForm::Conifer,
            ArchitectureForm::Shrub,
            ArchitectureForm::Herbaceous,
        ] {
            for day in [18, 175, 270] {
                let input = input(form, day, 12.);
                let geometry = vegetation::generate_architecture(
                    &input,
                    LivingLimits::default(),
                    &CancelToken::default(),
                )
                .unwrap();
                let native = model(&input, &CancelToken::default()).unwrap();
                assert_eq!(native.branches, geometry.branches.len());
                assert_eq!(
                    native.active,
                    geometry.leaves.iter().filter(|l| l.active).count()
                );
                let counts = native.lods.each_ref().map(|lod| {
                    lod.iter()
                        .map(|part| {
                            part.mesh
                                .indices()
                                .map_or(part.mesh.count_vertices() / 3, |i| i.len() / 3)
                        })
                        .sum::<usize>()
                });
                assert!(
                    counts[0] > counts[1] && counts[1] > counts[2],
                    "LOD triangle budgets {form:?}/{day}: {counts:?}"
                );
                for lod in native.lods {
                    for part in lod {
                        let Some(VertexAttributeValues::Float32x3(pos)) =
                            part.mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                        else {
                            panic!("actual mesh vertices")
                        };
                        assert!(
                            pos.iter().all(|p| f64::from(p[0]).hypot(f64::from(p[2]))
                                <= geometry.crown_m * 0.5 + 1e-5
                                && f64::from(p[1]) >= -1e-5
                                && f64::from(p[1]) <= geometry.height_m + 1e-5),
                            "native geometry outside actual author bounds {form:?}/{day}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn actual_native_age_and_leaf_season_change_geometry_not_author_positions() {
        let early = model(
            &input(ArchitectureForm::Broadleaf, 175, 0.),
            &CancelToken::default(),
        )
        .unwrap();
        let mature = model(
            &input(ArchitectureForm::Broadleaf, 175, 12.),
            &CancelToken::default(),
        )
        .unwrap();
        let winter = model(
            &input(ArchitectureForm::Broadleaf, 18, 12.),
            &CancelToken::default(),
        )
        .unwrap();
        assert!(mature.branches > early.branches && mature.h > early.h);
        assert!(mature.active > winter.active);
        assert_eq!(mature.branches, winter.branches);
        assert_eq!(mature.h, winter.h);
    }
}
