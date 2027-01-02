//! Transient view of the exact staged P3 project. The worker uses the same
//! canonical P2 terrain clipping/triangle path as the committed renderer.
//! No independent procedural solver, authoring, or provisional ID selection
//! happens here. Only superseded base meshes are hidden, never stacked.
use super::{
    DetailCanonicalFace, DetailMesh, LAYER, TerrainFrame, canonical, canonical_material_key,
    concept_render::{self, ConceptObject},
    material_color, surface_materials,
};
use crate::grove::ProjectWetSurface;
use bevy::{
    asset::RenderAssetUsages, camera::visibility::RenderLayers, mesh::Indices, prelude::*,
    render::render_resource::PrimitiveTopology,
};
use geometry::Point2;
use project::{EntityId, Project, composition::PreparedComposition};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::Instant,
};

const ZONE_PRECISION_BUDGET_M2: f64 = 1e-4;

#[derive(Clone, Debug)]
pub(in crate::spaces) struct CompositionPreviewStatus {
    pub request_id: u64,
    pub pending: bool,
    pub visible: bool,
    pub issue: Option<String>,
    pub plan_m2: f64,
    pub rendered_m2: f64,
    pub unrepresented_m2: f64,
    pub omitted_faces: usize,
    pub mesh_prepare_ms: f64,
    /// Actual main-thread asset insertion / entity enqueue CPU time, not GPU
    /// upload or time-to-display. Hardware performance is a separate test.
    pub mesh_enqueue_ms: f64,
}
impl CompositionPreviewStatus {
    fn pending(request_id: u64) -> Self {
        Self {
            request_id,
            pending: true,
            visible: false,
            issue: None,
            plan_m2: 0.,
            rendered_m2: 0.,
            unrepresented_m2: 0.,
            omitted_faces: 0,
            mesh_prepare_ms: 0.,
            mesh_enqueue_ms: 0.,
        }
    }
}

#[derive(Component)]
pub(in crate::spaces) struct PreviewMesh;
#[derive(Component)]
pub(super) struct DomainOutline(pub EntityId);
#[derive(Component)]
pub(in crate::spaces) struct WetPathOwner(pub EntityId);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Key {
    pub load_epoch: u64,
    pub revision: u64,
    pub request: u64,
    pub anchor: Point2,
}

pub(super) fn domains(project: &Project, frame: &canonical::Frame) -> BTreeSet<EntityId> {
    // Persisted active ownership carries exact source-domain/mask IDs.
    // Current draft recipe and deleted alternative snapshots are not the
    // authority: old retained/pinned outputs keep their original domains.
    project
        .composition_domain_ids()
        .into_iter()
        .filter_map(|id| frame.region(id).map(|r| r.owner))
        .collect()
}

pub(super) fn generated(project: &Project) -> BTreeSet<EntityId> {
    project
        .composition_view()
        .into_iter()
        .flat_map(|state| &state.compositions)
        .flat_map(|entry| &entry.ownership)
        .filter(|owner| owner.active)
        .map(|owner| owner.object_id)
        .collect()
}

/// Source domain is still an authoritative record; its outline replaces the
/// fill when generated residual zones occupy it. Keeping coincident full
/// fills at +14mm would cause z-fighting and conceal generated geometry.
pub(super) fn is_domain(
    frame: &canonical::Frame,
    domains: &BTreeSet<EntityId>,
    id: EntityId,
) -> bool {
    frame
        .region(id)
        .is_some_and(|region| domains.contains(&region.owner))
}

pub(super) fn tint(project: &Project, region: &canonical::Region, original: [u8; 3]) -> [u8; 3] {
    if matches!(
        &region.material,
        project::geometry_v2::MaterialRef::LegacyUnknown
    ) {
        original
    } else {
        let c = material_color(&canonical_material_key(project, &region.material)).to_srgba();
        [c.red, c.green, c.blue].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
    }
}

pub(super) fn zone_budget() -> f64 {
    ZONE_PRECISION_BUDGET_M2
}

/// Generated zones are a level-of-detail conceptual top, not a paving slab.
/// Use a single retained triangle set for render and committed picking.
/// The total discarded area across all generated zones is bounded.
pub(super) fn prepare_zone(
    region: &canonical::Region,
    remaining: &mut f64,
) -> Result<(Mesh, super::DrapedFootprint), String> {
    let mut footprint = region
        .footprint
        .clone()
        .ok_or_else(|| format!("Зона {}: отсутствует поверхность рельефа", region.owner))?;
    let (_, discarded) = footprint
        .discard_subresolution_tops(concept_render::SURFACE_HEIGHT, *remaining)
        .map_err(|(count, loss)| {
            format!(
                "Зона {}: {count} неразличимых треугольников, потеря {loss:.8} м²",
                region.owner
            )
        })?;
    let mesh = footprint
        .top_mesh(concept_render::SURFACE_HEIGHT, Vec2::ONE)
        .filter(|m| m.count_vertices() == footprint.tops.len() * 3)
        .ok_or_else(|| format!("Зона {}: не удалось построить точную сетку", region.owner))?;
    let missing = (region.expected_m2 - footprint.covered_m2()).max(0.);
    if missing > 1e-4 + 1e-8 * region.expected_m2.max(1.) {
        return Err(format!(
            "Зона {}: {missing:.6} м² вне визуальной поверхности",
            region.owner
        ));
    }
    *remaining = (*remaining - discarded).max(0.);
    Ok((mesh, footprint))
}

pub(super) fn domain_mesh(region: &canonical::Region) -> Option<Mesh> {
    let segments = &region.footprint.as_ref()?.sides;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for [a, b] in segments {
        let a = a.as_vec3() + Vec3::Y * 0.038;
        let b = b.as_vec3() + Vec3::Y * 0.038;
        let side = Vec3::Y.cross(b - a).normalize_or_zero() * 0.045;
        if !side.is_finite() || side.length_squared() <= 1e-12 {
            continue;
        }
        let k = positions.len() as u32;
        positions.extend([a - side, b - side, b + side, a + side].map(|p| p.to_array()));
        normals.extend([[0., 1., 0.]; 4]);
        uvs.extend([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
        indices.extend([k, k + 2, k + 1, k, k + 3, k + 2]);
    }
    (!indices.is_empty()).then(|| {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(indices))
    })
}

pub(super) fn spawn_domain(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    shared: &mut Option<Handle<StandardMaterial>>,
    id: EntityId,
    mesh: Mesh,
    preview: bool,
) {
    let material = shared
        .get_or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(0.21, 0.42, 0.34),
                unlit: true,
                double_sided: true,
                cull_mode: None,
                ..default()
            })
        })
        .clone();
    let mut entity = commands.spawn((
        Name::new("Composition source boundary / canonical outline"),
        DetailMesh,
        DomainOutline(id),
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(material),
        Transform::IDENTITY,
        RenderLayers::layer(LAYER),
        bevy::light::NotShadowCaster,
    ));
    if preview {
        entity.insert(PreviewMesh);
    }
}

#[derive(Default)]
pub(super) struct Hidden {
    faces: BTreeSet<usize>,
    surfaces: BTreeSet<EntityId>,
    domains: BTreeSet<EntityId>,
    wet_paths: BTreeSet<EntityId>,
}

/// Deferred until the base scene's same-frame entity creation is completed.
/// RenderLayers, rather than Visibility, avoids fighting the weather/plant
/// systems that own their own visibility. Restoring never alters the model.
pub(super) fn set_hidden(commands: &mut Commands, hidden: Hidden) {
    commands.queue(move |world: &mut World| {
        let mut query = world.query_filtered::<(
            &mut RenderLayers,
            Option<&DetailCanonicalFace>,
            Option<&concept_render::ConceptPart>,
            Option<&DomainOutline>,
            Option<&WetPathOwner>,
        ), (With<DetailMesh>, Without<PreviewMesh>)>();
        for (mut layers, face, surface, domain, wet) in query.iter_mut(world) {
            if face.is_none() && surface.is_none() && domain.is_none() && wet.is_none() {
                continue;
            }
            let hide = face.is_some_and(|f| hidden.faces.contains(&f.0))
                || surface.is_some_and(|s| hidden.surfaces.contains(&s.id))
                || domain.is_some_and(|d| hidden.domains.contains(&d.0))
                || wet.is_some_and(|w| hidden.wet_paths.contains(&w.0));
            let target = if hide {
                RenderLayers::none()
            } else {
                RenderLayers::layer(LAYER)
            };
            if *layers != target {
                *layers = target;
            }
        }
    });
}

pub(super) struct Input {
    pub candidate: Arc<PreparedComposition>,
    pub base: Arc<canonical::Frame>,
    pub base_domains: BTreeSet<EntityId>,
    pub base_generated: BTreeSet<EntityId>,
    pub base_surfaces: BTreeMap<EntityId, ConceptObject>,
    pub terrain: TerrainFrame,
    pub anchor: Point2,
}
struct PathDraw {
    mesh: Mesh,
    material: String,
}
struct ZoneDraw {
    id: EntityId,
    mesh: Mesh,
    tint: [u8; 3],
    depth_bias: u8,
}
pub(super) struct Delta {
    hidden: Hidden,
    paths: Vec<PathDraw>,
    zones: Vec<ZoneDraw>,
    outlines: Vec<(EntityId, Mesh)>,
    status: CompositionPreviewStatus,
}
impl Delta {
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
        surfaces: &mut surface_materials::Library,
        concepts: &mut concept_render::Library,
        domain_material: &mut Option<Handle<StandardMaterial>>,
    ) -> CompositionPreviewStatus {
        let start = Instant::now();
        let mut status = self.status;
        let mut family_materials = BTreeMap::new();
        for draw in self.paths {
            let color = material_color(&draw.material);
            let material = family_materials
                .entry(draw.material)
                .or_insert_with(|| {
                    materials.add(surfaces.material(
                        images,
                        surface_materials::Style::MineralPath,
                        color,
                        0.91,
                    ))
                })
                .clone();
            commands.spawn((
                Name::new("Composition preview / exact native path partition"),
                DetailMesh,
                PreviewMesh,
                Mesh3d(meshes.add(draw.mesh)),
                MeshMaterial3d(material),
                ProjectWetSurface {
                    dry_color: color,
                    dry_roughness: 0.91,
                },
                Transform::IDENTITY,
                RenderLayers::layer(LAYER),
            ));
        }
        for draw in self.zones {
            concepts.spawn_surface_mesh(
                commands,
                meshes,
                materials,
                draw.id,
                draw.tint,
                draw.mesh,
                true,
                draw.depth_bias,
            );
        }
        for (id, mesh) in self.outlines {
            spawn_domain(commands, meshes, materials, domain_material, id, mesh, true);
        }
        let counts = (
            self.hidden.faces.len(),
            self.hidden.surfaces.len(),
            self.hidden.domains.len(),
        );
        set_hidden(commands, self.hidden);
        status.visible = true;
        status.mesh_enqueue_ms = start.elapsed().as_secs_f64() * 1000.;
        info!(
            "P3 composition preview request {}: {:.6} m² plan, {:.6} m² native retained, {:.9} m² missing ({} omitted faces); hide {} faces/{} surfaces/{} outlines, CPU prepare {:.2} ms, main asset enqueue {:.2} ms (not GPU timing)",
            status.request_id,
            status.plan_m2,
            status.rendered_m2,
            status.unrepresented_m2,
            status.omitted_faces,
            counts.0,
            counts.1,
            counts.2,
            status.mesh_prepare_ms,
            status.mesh_enqueue_ms
        );
        status
    }
}

fn same_face(a: &canonical::Face, b: &canonical::Face) -> bool {
    a.owner == b.owner
        && a.sources == b.sources
        && a.material == b.material
        && a.region == b.region
        && a.footprint.as_ref().map(|f| &f.tops) == b.footprint.as_ref().map(|f| &f.tops)
        && a.mesh.is_some() == b.mesh.is_some()
}

fn same_surface(
    a: &canonical::Frame,
    b: &canonical::Frame,
    id: EntityId,
    old: Option<&ConceptObject>,
    new: &ConceptObject,
) -> bool {
    old == Some(new)
        && match (a.region(id), b.region(id)) {
            (Some(a), Some(b)) => {
                a.region == b.region && a.material == b.material && a.role == b.role
            }
            (None, None) => true,
            _ => false,
        }
}

struct WorkerFailure {
    issue: String,
    plan_m2: f64,
    rendered_m2: f64,
    omitted_faces: usize,
}
impl From<String> for WorkerFailure {
    fn from(issue: String) -> Self {
        Self {
            issue,
            plan_m2: 0.,
            rendered_m2: 0.,
            omitted_faces: 0,
        }
    }
}
impl From<&str> for WorkerFailure {
    fn from(issue: &str) -> Self {
        issue.to_owned().into()
    }
}
fn prepare(input: Input, request: u64, cancel: &AtomicBool) -> Result<Delta, WorkerFailure> {
    let start = Instant::now();
    let candidate = input.candidate.preview_project();
    let cancelled = || cancel.load(Ordering::Relaxed);
    let next = canonical::Frame::from_project_cancellable(
        candidate,
        input.anchor,
        &input.terrain,
        cancelled,
    )
    .ok_or("Подготовка 3D отменена")?;
    if !next.active {
        return Err("Нет канонической геометрии композиции".into());
    }
    let next_domains = domains(candidate, &next);
    let next_generated = generated(candidate);
    let mut hidden = Hidden::default();
    let mut status = CompositionPreviewStatus::pending(request);
    status.pending = false;
    let mut paths = Vec::new();
    let mut zones = Vec::new();
    let mut outlines = Vec::new();

    // Match exact unchanged material faces independently of incidental
    // topology ID allocation. Ownership / triangle identity must also match.
    let mut by_owner: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (i, f) in input.base.faces.iter().enumerate() {
        by_owner.entry(f.owner).or_default().push(i);
    }
    let mut matched = BTreeSet::new();
    for face in &next.faces {
        if cancelled() {
            return Err("Подготовка 3D отменена".into());
        }
        if let Some(i) = by_owner
            .get(&face.owner)
            .into_iter()
            .flatten()
            .copied()
            .find(|i| !matched.contains(i) && same_face(&input.base.faces[*i], face))
        {
            matched.insert(i);
            continue;
        }
        let covered = face
            .footprint
            .as_ref()
            .map_or(0., super::DrapedFootprint::covered_m2);
        if (face.expected_m2 - covered).max(0.) > 1e-4 + 1e-8 * face.expected_m2.max(1.) {
            return Err(WorkerFailure {
                issue: format!(
                    "Новая грань {:?}: {:.6} м² из {:.6} м² не отображается",
                    face.id,
                    face.expected_m2 - covered,
                    face.expected_m2
                ),
                plan_m2: face.expected_m2,
                rendered_m2: covered,
                omitted_faces: usize::from(face.mesh.is_none()),
            });
        }
        let mesh = face.mesh.clone().ok_or_else(|| WorkerFailure {
            issue: format!("Новая грань {:?}: нет точной сетки", face.id),
            plan_m2: face.expected_m2,
            rendered_m2: 0.,
            omitted_faces: 1,
        })?;
        status.plan_m2 += face.expected_m2;
        status.rendered_m2 += covered;
        paths.push(PathDraw {
            mesh,
            material: canonical_material_key(candidate, &face.material),
        });
    }
    for (i, face) in input.base.faces.iter().enumerate() {
        if !matched.contains(&i) {
            hidden.faces.insert(i);
            hidden.wet_paths.extend(face.sources.iter().copied());
        }
    }
    // Weather parts are tagged with the base canonical owner. Removed
    // owners' decorative puddles cannot hover outside the new geometry.
    let next_surfaces = concept_render::objects(candidate)
        .filter_map(|(id, object)| {
            matches!(&object, ConceptObject::Surface { .. }).then_some((id, object))
        })
        .collect::<BTreeMap<_, _>>();
    // A successful staged graph must have actual visual geometry for every
    // proposed output, not only a count from its recipe or source ID. Existing
    // protected Detail-linked authors are not proposed/replaced by this job.
    for (_, id) in input.candidate.owners() {
        if !next_generated.contains(id) {
            return Err(format!("Результат №{id}: нет активного владельца").into());
        }
        if next.is_path(*id) {
            if !next
                .faces
                .iter()
                .any(|face| face.sources.contains(id) && face.mesh.is_some())
            {
                return Err(format!("Дорожка №{id}: нет нативных граней").into());
            }
        } else if !next_surfaces.contains_key(id)
            || next.region(*id).is_none()
            || is_domain(&next, &next_domains, *id)
        {
            return Err(format!("Зона №{id}: нет нативной поверхности результата").into());
        }
    }
    for (&id, old) in &input.base_surfaces {
        let old_outline = is_domain(&input.base, &input.base_domains, id);
        let retained = next_surfaces.get(&id).is_some_and(|new| {
            same_surface(&input.base, &next, id, Some(old), new)
                && old_outline == is_domain(&next, &next_domains, id)
                && input.base_generated.contains(&id) == next_generated.contains(&id)
        });
        if !retained && !old_outline {
            hidden.surfaces.insert(id);
        }
    }
    let mut budget = zone_budget();
    for (&id, new) in &next_surfaces {
        if cancelled() {
            return Err("Подготовка 3D отменена".into());
        }
        if is_domain(&next, &next_domains, id) {
            continue;
        }
        let ConceptObject::Surface { tint: original, .. } = new else {
            continue;
        };
        let is_generated = next_generated.contains(&id);
        let old_outline = is_domain(&input.base, &input.base_domains, id);
        let retained = !old_outline
            && input.base_generated.contains(&id) == is_generated
            && same_surface(&input.base, &next, id, input.base_surfaces.get(&id), new);
        let Some(region) = next.region(id) else {
            if retained {
                continue;
            }
            return Err(format!("Зона {id}: нет канонической поверхности").into());
        };
        if is_generated {
            let (mesh, footprint) = prepare_zone(region, &mut budget)?;
            status.plan_m2 += region.expected_m2;
            status.rendered_m2 += footprint.covered_m2();
            if !retained {
                zones.push(ZoneDraw {
                    id,
                    mesh,
                    tint: tint(candidate, region, *original),
                    depth_bias: 0,
                });
            }
        } else if !retained {
            // A formerly generated domain may revert to its full original
            // schematic surface. Render the same original mesh, never
            // reconstruct holes from compatibility Shape.
            let mesh = region
                .footprint
                .as_ref()
                .and_then(|f| f.mesh(0., concept_render::SURFACE_HEIGHT, Vec2::ONE, true))
                .ok_or_else(|| format!("Исходная зона {id}: нет сетки"))?;
            zones.push(ZoneDraw {
                id,
                mesh,
                tint: tint(candidate, region, *original),
                depth_bias: concept_render::authored_depth_bias(region.expected_m2),
            });
        }
    }
    for &id in &input.base_domains {
        if !next_domains.contains(&id) {
            hidden.domains.insert(id);
        }
    }
    for &id in &next_domains {
        let Some(region) = next.region(id) else {
            continue;
        };
        if input.base_domains.contains(&id)
            && input
                .base
                .region(id)
                .is_some_and(|r| r.region == region.region)
        {
            continue;
        }
        if input.base_domains.contains(&id) {
            hidden.domains.insert(id);
        }
        if let Some(mesh) = domain_mesh(region) {
            outlines.push((id, mesh));
        }
    }
    if cancelled() {
        return Err("Подготовка 3D отменена".into());
    }
    status.unrepresented_m2 = (status.plan_m2 - status.rendered_m2).max(0.);
    // Both bounded precision budgets (network and generated zone totals)
    // plus tiny geometric relative tolerance. A series of individually
    // small outside-TIN omissions cannot become a large aggregate.
    if status.unrepresented_m2 > 2e-4 + 1e-8 * status.plan_m2.max(1.) {
        return Err(WorkerFailure {
            issue: format!(
                "Суммарно {:.6} м² композиции не отображается",
                status.unrepresented_m2
            ),
            plan_m2: status.plan_m2,
            rendered_m2: status.rendered_m2,
            omitted_faces: 0,
        });
    }
    status.mesh_prepare_ms = start.elapsed().as_secs_f64() * 1000.;
    Ok(Delta {
        hidden,
        paths,
        zones,
        outlines,
        status,
    })
}

type WorkerResult = (u64, Result<Delta, WorkerFailure>, f64);
struct Running {
    receiver: Receiver<WorkerResult>,
    cancel: Arc<AtomicBool>,
}

/// At most one renderer worker and one coalesced pending request. Superseded
/// work may finish, but never reaches the scene. A changed document/revision,
/// request, camera anchor, cancel, or stage invalidates the visible candidate.
#[derive(Default)]
pub(super) struct Coordinator {
    key: Option<Key>,
    serial: u64,
    pending: Option<(u64, u64, Input)>,
    running: Option<Running>,
    pub status: Option<CompositionPreviewStatus>,
}
impl Coordinator {
    pub fn changed(&self, key: Option<Key>, scene_rebuild: bool) -> bool {
        self.key != key || (key.is_some() && scene_rebuild)
    }
    pub fn select(&mut self, key: Option<Key>, input: Option<Input>) {
        if let Some(running) = &self.running {
            running.cancel.store(true, Ordering::Relaxed);
        }
        self.serial = self.serial.wrapping_add(1);
        self.key = key;
        self.status = key.map(|k| CompositionPreviewStatus::pending(k.request));
        self.pending = key
            .zip(input)
            .map(|(key, input)| (self.serial, key.request, input));
    }
    pub fn poll(&mut self) -> Option<Delta> {
        let mut ready = None;
        if let Some(running) = &self.running {
            match running.receiver.try_recv() {
                Ok((serial, result, elapsed)) => {
                    self.running = None;
                    if serial == self.serial
                        && let Some(status) = &mut self.status
                    {
                        match result {
                            Ok(delta) => ready = Some(delta),
                            Err(failure) => {
                                status.pending = false;
                                status.mesh_prepare_ms = elapsed;
                                status.plan_m2 = failure.plan_m2;
                                status.rendered_m2 = failure.rendered_m2;
                                status.unrepresented_m2 =
                                    (failure.plan_m2 - failure.rendered_m2).max(0.);
                                status.omitted_faces = failure.omitted_faces;
                                status.issue = Some(failure.issue);
                            }
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.running = None;
                    if self.pending.is_none()
                        && let Some(status) = &mut self.status
                    {
                        status.pending = false;
                        status.issue = Some("Поток подготовки 3D завершился с ошибкой".into());
                    }
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.running.is_none()
            && let Some((serial, request, input)) = self.pending.take()
        {
            let (tx, rx) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let worker_cancel = cancel.clone();
            match std::thread::Builder::new()
                .name("composition-preview-mesh".into())
                .spawn(move || {
                    let start = Instant::now();
                    let result = prepare(input, request, &worker_cancel);
                    let _ = tx.send((serial, result, start.elapsed().as_secs_f64() * 1000.));
                }) {
                Ok(_) => {
                    self.running = Some(Running {
                        receiver: rx,
                        cancel,
                    })
                }
                Err(err) => {
                    if let Some(status) = &mut self.status {
                        status.pending = false;
                        status.issue = Some(format!("Не удалось запустить подготовку 3D: {err}"));
                    }
                }
            }
        }
        ready
    }
}

impl Drop for Coordinator {
    fn drop(&mut self) {
        if let Some(running) = &self.running {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::DVec3;
    use geometry::v2::{MultiRegion2, Region2};
    use project::{
        Crs,
        geometry_v2::{MaterialRef, RegionRole, TopologyFaceId},
    };
    use terrain::{Sample, TerrainSource};

    fn tinned_zone() -> (canonical::Region, TerrainFrame, Point2) {
        let anchor = Point2::new(500_000., 6_000_000.);
        let source = TerrainSource {
            samples: [
                (0., 0., 111.),
                (10., 0., 114.),
                (10., 10., 117.),
                (0., 10., 110.),
            ]
            .map(|(x, y, elevation)| Sample {
                at: anchor.offset(x, y),
                elevation,
            })
            .to_vec(),
            breaklines: vec![vec![0, 2]],
        };
        let terrain = TerrainFrame::from_tin(Arc::new(source.build().unwrap()));
        let ring = |xy: &[(f64, f64)]| xy.iter().map(|&(x, y)| anchor.offset(x, y)).collect();
        let region = Region2 {
            outer: ring(&[(1., 1.), (9., 1.), (9., 9.), (1., 9.)]),
            holes: vec![ring(&[(3., 3.), (3., 7.), (7., 7.), (7., 3.)])],
        };
        let triangles = geometry::v2::triangulate(&MultiRegion2 {
            regions: vec![region.clone()],
        })
        .unwrap();
        let expected_m2 = region.area_m2();
        let faces = terrain.faces(anchor).collect::<Vec<_>>();
        let footprint = super::super::DrapedFootprint::from_cached_region(
            &region,
            &triangles,
            expected_m2,
            anchor,
            anchor,
            &terrain,
            &faces,
            false,
        );
        (
            canonical::Region {
                owner: 81,
                role: RegionRole::Surface,
                material: MaterialRef::Conceptual {
                    name: "composition:planting".into(),
                },
                region,
                footprint,
                expected_m2,
            },
            terrain,
            anchor,
        )
    }

    #[test]
    fn generated_zone_exact_tin_mesh_and_pick_share_retained_top_triangles() {
        let (zone, terrain, anchor) = tinned_zone();
        let (mesh, footprint) = prepare_zone(&zone, &mut zone_budget()).unwrap();
        assert!((footprint.covered_m2() - 48.).abs() < 1e-8);
        assert_eq!(mesh.count_vertices(), footprint.tops.len() * 3);
        for triangle in &footprint.tops {
            let middle = triangle.iter().copied().sum::<DVec3>() / 3.;
            let pos = anchor.offset(middle.x, -middle.z);
            let height = terrain.elevation(pos).unwrap();
            assert!((height - middle.y).abs() < 1e-7);
            let ray = super::super::DetailRay {
                origin: middle + DVec3::Y * 30.,
                direction: DVec3::NEG_Y,
            };
            let hit = footprint
                .hit_top(ray, concept_render::SURFACE_HEIGHT)
                .unwrap();
            assert!((30. - hit - concept_render::SURFACE_HEIGHT).abs() < 1e-7);
        }
        let bounds = concept_render::Bounds::CanonicalSurface(footprint);
        assert!(
            bounds
                .hit(super::super::DetailRay {
                    origin: DVec3::new(5., 50., -5.),
                    direction: DVec3::NEG_Y,
                })
                .is_none(),
            "no fill in the canonical hole"
        );
        assert!(domain_mesh(&zone).is_some());
    }

    #[test]
    fn incomplete_generated_zone_is_rejected_not_filled_with_flat_geometry() {
        let (mut zone, terrain, anchor) = tinned_zone();
        zone.region = Region2 {
            outer: [(7., 1.), (12., 1.), (12., 9.), (7., 9.)]
                .map(|(x, y)| anchor.offset(x, y))
                .to_vec(),
            holes: vec![],
        };
        zone.expected_m2 = zone.region.area_m2();
        let triangles = geometry::v2::triangulate(&MultiRegion2 {
            regions: vec![zone.region.clone()],
        })
        .unwrap();
        let faces = terrain.faces(anchor).collect::<Vec<_>>();
        zone.footprint = super::super::DrapedFootprint::from_cached_region(
            &zone.region,
            &triangles,
            zone.expected_m2,
            anchor,
            anchor,
            &terrain,
            &faces,
            true,
        );
        assert!((zone.footprint.as_ref().unwrap().covered_m2() - 24.).abs() < 1e-8);
        assert!((zone.expected_m2 - 40.).abs() < 1e-8);
        assert!(prepare_zone(&zone, &mut zone_budget()).is_err());
    }

    #[test]
    fn unaffected_face_reuse_requires_exact_owner_material_and_surface() {
        let (zone, _, _) = tinned_zone();
        let footprint = zone.footprint;
        let mesh = footprint
            .as_ref()
            .unwrap()
            .top_mesh(canonical::PATH_LIFT, Vec2::ONE);
        let old = canonical::Face {
            id: TopologyFaceId(20),
            owner: 81,
            sources: vec![81, 82],
            material: zone.material,
            region: zone.region,
            footprint,
            mesh,
            expected_m2: zone.expected_m2,
        };
        let mut exact = old.clone();
        exact.id = TopologyFaceId(44);
        assert!(
            same_face(&old, &exact),
            "incidental face ID is not geometry"
        );
        exact.material = MaterialRef::Conceptual {
            name: "composition:path".into(),
        };
        assert!(!same_face(&old, &exact));
        exact.material = old.material.clone();
        exact.sources = vec![81];
        assert!(!same_face(&old, &exact));
        exact.sources = old.sources.clone();
        assert!(exact.footprint.as_mut().unwrap().tops.pop().is_some());
        assert!(!same_face(&old, &exact));
    }

    #[test]
    fn preview_hide_restores_only_controlled_base_render_layers() {
        let mut world = World::new();
        let face = world
            .spawn((
                DetailMesh,
                DetailCanonicalFace(3),
                RenderLayers::layer(LAYER),
            ))
            .id();
        let preserved = world
            .spawn((
                DetailMesh,
                DetailCanonicalFace(8),
                RenderLayers::layer(LAYER),
            ))
            .id();
        let surface = world
            .spawn((
                DetailMesh,
                concept_render::ConceptPart { id: 10, slot: 0 },
                RenderLayers::layer(LAYER),
            ))
            .id();
        let wet = world
            .spawn((DetailMesh, WetPathOwner(20), RenderLayers::layer(LAYER)))
            .id();
        let outline = world
            .spawn((DetailMesh, DomainOutline(10), RenderLayers::layer(LAYER)))
            .id();
        let candidate = world
            .spawn((DetailMesh, PreviewMesh, RenderLayers::layer(LAYER)))
            .id();
        let unrelated = world.spawn((DetailMesh, RenderLayers::layer(7))).id();
        set_hidden(
            &mut world.commands(),
            Hidden {
                faces: BTreeSet::from([3]),
                surfaces: BTreeSet::from([10]),
                domains: BTreeSet::from([10]),
                wet_paths: BTreeSet::from([20]),
            },
        );
        world.flush();
        for e in [face, surface, wet, outline] {
            assert_eq!(*world.get::<RenderLayers>(e).unwrap(), RenderLayers::none());
        }
        for e in [preserved, candidate] {
            assert_eq!(
                *world.get::<RenderLayers>(e).unwrap(),
                RenderLayers::layer(LAYER)
            );
        }
        assert_eq!(
            *world.get::<RenderLayers>(unrelated).unwrap(),
            RenderLayers::layer(7)
        );
        set_hidden(&mut world.commands(), Hidden::default());
        world.flush();
        for e in [face, surface, wet, outline, preserved, candidate] {
            assert_eq!(
                *world.get::<RenderLayers>(e).unwrap(),
                RenderLayers::layer(LAYER)
            );
        }
        assert_eq!(
            *world.get::<RenderLayers>(unrelated).unwrap(),
            RenderLayers::layer(7)
        );
    }

    #[test]
    fn stale_request_and_cancel_do_not_replace_current_scene() {
        let old = Key {
            load_epoch: 1,
            revision: 3,
            request: 7,
            anchor: Point2::default(),
        };
        let current = Key {
            load_epoch: 2,
            ..old
        };
        let (tx, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut controller = Coordinator {
            key: Some(old),
            serial: 10,
            pending: None,
            running: Some(Running {
                receiver,
                cancel: cancel.clone(),
            }),
            status: Some(CompositionPreviewStatus::pending(old.request)),
        };
        assert!(controller.changed(Some(current), false));
        controller.select(Some(current), None);
        assert!(cancel.load(Ordering::Relaxed));
        tx.send((10, Err("stale result".into()), 17.)).unwrap();
        assert!(controller.poll().is_none());
        assert!(controller.status.as_ref().unwrap().issue.is_none());
        controller.select(None, None);
        assert!(controller.status.is_none());
        assert!(!controller.changed(None, false));
    }

    /// Exact render-cache audit of real E-generated saved staged projects.
    /// Optional so ordinary CI remains bounded; an explicit directory must
    /// contain actual candidate files. No generator, draw stub, or software
    /// GPU involved here: use the actual project/TIN/native Mesh creation
    /// and the retained triangles used by ray picking.
    #[test]
    fn actual_p3_generated_canonical_render_coverage() {
        use bevy::mesh::VertexAttributeValues;
        use std::{fs, path::PathBuf};

        fn xy_area(tri: [DVec3; 3]) -> f64 {
            let u = tri[1] - tri[0];
            let v = tri[2] - tri[0];
            (u.x * v.z - u.z * v.x).abs() * 0.5
        }

        fn audit_mesh(
            mesh: &Mesh,
            footprint: &super::super::DrapedFootprint,
            lift: f64,
            anchor: Point2,
            terrain: &TerrainFrame,
            name: &str,
        ) -> Vec<super::super::DetailRay> {
            let Some(VertexAttributeValues::Float32x3(positions)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!("{name}: native position attribute absent");
            };
            assert!(!positions.is_empty(), "{name}: empty native mesh");
            assert_eq!(positions.len(), footprint.tops.len() * 3, "{name}");
            assert_eq!(mesh.count_vertices(), positions.len(), "{name}");
            let mut actual_area = 0.;
            for (gpu, exact) in positions.as_chunks::<3>().0.iter().zip(&footprint.tops) {
                let expected = exact.map(|p| (p + DVec3::Y * lift).as_vec3().to_array());
                // Up-facing mesh creation may reverse winding, but must use
                // the exact same retained/rebased coordinates, not a second
                // polygon approximation (e.g. compatibility Shape outer).
                assert!(
                    gpu.iter().all(|p| expected.contains(p)),
                    "{name}: triangle positions changed"
                );
                let gpu = gpu.map(|p| DVec3::from_array(p.map(f64::from)));
                let area = xy_area(gpu);
                assert!(
                    gpu.iter().all(|p| p.is_finite()) && area.is_finite() && area > 0.,
                    "{name}: collapsed native triangle"
                );
                actual_area += area;
            }
            let covered = footprint.covered_m2();
            assert!(
                (actual_area - covered).abs() < 0.0001 * covered.max(1.),
                "{name}: actual f32 area {actual_area:.9} differs from retained {covered:.9}"
            );

            // A few deterministic, non-negligible triangles per face/zone.
            // Full triangle coordinate/area audit above is linear; sampling
            // ray hits avoids quadratic brute-force scans over deep TIN cuts.
            // Largest triangle guarantees an interior sample for every
            // meaningful owner even if the first samples are micro-slivers.
            let (largest, _) = footprint
                .tops
                .iter()
                .enumerate()
                .map(|(i, t)| (i, xy_area(*t)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .expect("non-empty retained footprint");
            let mut indices = vec![largest];
            for i in 0..5 {
                let index = (footprint.tops.len() - 1) * i / 4;
                if !indices.contains(&index) {
                    indices.push(index);
                }
            }
            let mut rays = Vec::new();
            for index in indices {
                let tri = footprint.tops[index];
                // Avoid asserting a semantic ray on a numerical boundary
                // fragment too narrow to hit reliably. Largest meaningful
                // triangle is always checked first, then stable samples.
                let threshold = if index == largest { 1e-8 } else { 1e-6 };
                if xy_area(tri) < threshold {
                    continue;
                }
                let middle = (tri[0] + tri[1] + tri[2]) / 3.;
                let world = anchor.offset(middle.x, -middle.z);
                let ground = terrain
                    .elevation(world)
                    .expect("retained triangle outside TIN coverage");
                assert!(
                    (middle.y - ground).abs() < 2e-5,
                    "{name}: actual exact triangle not on TIN/datum at {world:?}"
                );
                let ray = super::super::DetailRay {
                    origin: middle + DVec3::Y * 100.,
                    direction: DVec3::NEG_Y,
                };
                let t = footprint
                    .hit_top(ray, lift)
                    .unwrap_or_else(|| panic!("{name}: sampled actual triangle cannot be picked"));
                assert!(
                    (t - (100. - lift)).abs() < 2e-5,
                    "{name}: pick height mismatch"
                );
                rays.push(ray);
            }
            rays
        }

        let mut files = if let Some(dir) = std::env::var_os("P3_RENDER_QA_DIR") {
            fs::read_dir(PathBuf::from(dir))
                .expect("actual P3 candidate directory")
                .map(|p| p.unwrap().path())
                .filter(|p| {
                    p.is_file()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|s| s.ends_with("-candidate.json"))
                })
                .collect::<Vec<_>>()
        } else if let Some(file) = std::env::var_os("P3_RENDER_QA_PROJECT") {
            vec![PathBuf::from(file)]
        } else {
            return;
        };
        files.sort();
        assert!(
            !files.is_empty(),
            "explicit P3 render QA requires actual staged candidate JSON"
        );
        let audited_projects = files.len();
        for path in files {
            let raw = fs::read_to_string(&path).expect("actual staged candidate");
            let project = Project::from_json(&raw).unwrap_or_else(|e| {
                panic!(
                    "{}: cannot reopen actual staged native project: {e}",
                    path.display()
                )
            });
            assert_eq!(project.schema_version(), 17);
            let authored = project.geometry_v2_view().expect("Geometry 2.0 required");
            let generated_ids = generated(&project);
            assert!(
                !generated_ids.is_empty(),
                "{}: no active composition owners",
                path.display()
            );
            let expected_paths = authored
                .paths
                .keys()
                .copied()
                .filter(|id| generated_ids.contains(id))
                .collect::<BTreeSet<_>>();
            let expected_zones = authored
                .regions
                .keys()
                .copied()
                .filter(|id| generated_ids.contains(id))
                .collect::<BTreeSet<_>>();
            assert!(
                !expected_paths.is_empty() && !expected_zones.is_empty(),
                "missing actual generated output"
            );
            assert_eq!(
                generated_ids,
                expected_paths
                    .union(&expected_zones)
                    .copied()
                    .collect::<BTreeSet<_>>()
            );
            let terrain = project.site().map_or_else(TerrainFrame::default, |site| {
                TerrainFrame::from_tin(Arc::new(site.terrain.build().expect("actual project TIN")))
            });
            // Follow actual initial native scene anchor policy, including
            // survey first sample and prospective Concept/Detail focus.
            let mut anchors = vec![project.frame().origin];
            for concept in [true, false] {
                let anchor = terrain
                    .tin
                    .as_ref()
                    .and_then(|t| t.samples.first().map(|s| s.at))
                    .or_else(|| {
                        super::super::objects(&project, concept)
                            .first()
                            .and_then(|o| o.points().first().copied())
                    })
                    .or_else(|| {
                        project
                            .all_path_designs()
                            .first()
                            .and_then(|(_, p)| p.axis.first().copied())
                    })
                    .unwrap_or(project.frame().origin);
                if !anchors.contains(&anchor) {
                    anchors.push(anchor);
                }
            }
            for anchor in anchors {
                let frame = canonical::Frame::from_project(&project, anchor, &terrain);
                assert!(frame.active);
                // All real source IDs and author aliases are retained in
                // the cache, not only generated objects selected for render.
                let expected_path_ids = authored
                    .paths
                    .values()
                    .flat_map(|p| [p.object_id, p.axis_id])
                    .collect::<BTreeSet<_>>();
                assert_eq!(frame.path_ids, expected_path_ids);
                assert_eq!(
                    frame.regions.keys().copied().collect::<BTreeSet<_>>(),
                    authored.regions.keys().copied().collect::<BTreeSet<_>>()
                );
                for region in authored.regions.values() {
                    for id in
                        std::iter::once(region.boundary_id).chain(region.aliases.iter().copied())
                    {
                        assert_eq!(frame.region(id).map(|r| r.owner), Some(region.object_id));
                    }
                }

                let network = project
                    .network_snapshot()
                    .expect("actual canonical network");
                assert_eq!(frame.faces.len(), network.faces.len());
                let label = format!("{} at {anchor:?}", path.display());
                println!("P3 actual pre-audit {label}: {:?}", frame.coverage);
                assert_eq!(
                    frame.coverage.omitted_faces, 0,
                    "{label}: native path omission"
                );
                assert!(
                    frame.coverage.precision_discarded_m2 <= 1e-4,
                    "{label}: network precision budget"
                );
                assert!(
                    frame.coverage.missing_m2 <= 1e-4 + 1e-8 * frame.coverage.plan_m2.max(1.),
                    "{label}: meaningful canonical path area missing: {:?}",
                    frame.coverage
                );
                let mut picked_paths = BTreeSet::new();
                let mut path_triangles = 0usize;
                let mut path_samples = 0usize;
                for (visual, actual) in frame.faces.iter().zip(&network.faces) {
                    let face_name = format!("{label}: canonical face {:?}", actual.id);
                    assert_eq!(visual.id, actual.id, "{face_name}");
                    assert_eq!(visual.owner, actual.owner_object_id, "{face_name}");
                    assert_eq!(visual.material, actual.material, "{face_name}");
                    assert_eq!(visual.region, actual.region, "{face_name}");
                    assert_eq!(visual.sources.first(), Some(&actual.owner_object_id));
                    let mut sources = BTreeSet::from([actual.owner_object_id]);
                    sources.extend(actual.source_objects.iter().copied());
                    assert_eq!(
                        visual.sources.iter().copied().collect::<BTreeSet<_>>(),
                        sources
                    );
                    let mesh = visual
                        .mesh
                        .as_ref()
                        .unwrap_or_else(|| panic!("{face_name}: no native mesh"));
                    let footprint = visual
                        .footprint
                        .as_ref()
                        .unwrap_or_else(|| panic!("{face_name}: no retained pick geometry"));
                    // Audit all native face meshes, including unchanged
                    // authored objects; count generated semantic picks
                    // separately via the actual partition membership.
                    let rays = audit_mesh(
                        mesh,
                        footprint,
                        canonical::PATH_LIFT,
                        anchor,
                        &terrain,
                        &face_name,
                    );
                    path_triangles += footprint.tops.len();
                    path_samples += rays.len();
                    if sources.iter().any(|id| expected_paths.contains(id))
                        && let Some(ray) = rays.first().copied()
                    {
                        let (_, picks) = frame.path_hit(ray).unwrap_or_else(|| {
                            panic!("{face_name}: canonical partition ray missed")
                        });
                        assert!(
                            picks.contains(&actual.owner_object_id),
                            "{face_name}: wrong visible owner"
                        );
                        for id in picks {
                            if expected_paths.contains(&id) {
                                picked_paths.insert(id);
                            }
                        }
                    }
                }
                assert_eq!(
                    picked_paths, expected_paths,
                    "{label}: generated semantic path IDs without actual pick coverage"
                );

                let mut remaining = zone_budget();
                let mut zone_plan = 0.;
                let mut zone_rendered = 0.;
                let mut zone_triangles = 0usize;
                let mut zone_samples = 0usize;
                let mut picked_zones = BTreeSet::new();
                for &id in &expected_zones {
                    let region = frame.region(id).expect("generated zone canonical owner");
                    assert_eq!(
                        region.role,
                        RegionRole::Surface,
                        "{label}: generated zone role"
                    );
                    assert!(
                        matches!(project.record(id), Some(project::Artifact::Surface { .. })),
                        "{label}: generated region is not an actual Concept surface record"
                    );
                    let name = format!("{label}: native generated zone {id}");
                    let (mesh, footprint) = prepare_zone(region, &mut remaining)
                        .unwrap_or_else(|e| panic!("{name}: {e}"));
                    let rays = audit_mesh(
                        &mesh,
                        &footprint,
                        concept_render::SURFACE_HEIGHT,
                        anchor,
                        &terrain,
                        &name,
                    );
                    assert!(!rays.is_empty(), "{name}: no meaningful native pick sample");
                    zone_plan += region.expected_m2;
                    zone_rendered += footprint.covered_m2();
                    zone_triangles += footprint.tops.len();
                    zone_samples += rays.len();
                    let bounds = concept_render::Bounds::CanonicalSurface(footprint);
                    for ray in rays {
                        assert!(
                            bounds.hit(ray).is_some(),
                            "{name}: native zone picker missed"
                        );
                    }
                    for hole in &region.region.holes {
                        let hole_region = Region2 {
                            outer: hole.clone(),
                            holes: vec![],
                        }
                        .canonicalized()
                        .expect("canonical hole");
                        let triangles = geometry::v2::triangulate(&MultiRegion2 {
                            regions: vec![hole_region],
                        })
                        .expect("hole interior sampling");
                        let tri = triangles
                            .iter()
                            .max_by(|a, b| {
                                let area = |t: &&[Point2; 3]| {
                                    ((t[1].x - t[0].x) * (t[2].y - t[0].y)
                                        - (t[1].y - t[0].y) * (t[2].x - t[0].x))
                                        .abs()
                                };
                                area(a).total_cmp(&area(b))
                            })
                            .expect("non-empty hole interior");
                        let at = Point2::new(
                            (tri[0].x + tri[1].x + tri[2].x) / 3.,
                            (tri[0].y + tri[1].y + tri[2].y) / 3.,
                        );
                        let ray = super::super::DetailRay {
                            origin: DVec3::new(at.x - anchor.x, 1e4, anchor.y - at.y),
                            direction: DVec3::NEG_Y,
                        };
                        assert!(
                            bounds.hit(ray).is_none(),
                            "{name}: generated hole unexpectedly pickable"
                        );
                    }
                    picked_zones.insert(id);
                }
                assert_eq!(picked_zones, expected_zones);
                assert!(
                    zone_plan - zone_rendered <= 1e-4 + 1e-8 * zone_plan.max(1.),
                    "{label}: generated zone meaningful area missing {:.9} m²",
                    zone_plan - zone_rendered
                );
                assert!(remaining >= 0. && zone_budget() - remaining <= 1e-4);
                println!(
                    "P3 actual render audit PASS {label}: source paths {}, regions {}, native faces {}; generated paths {} zones {}; path/zone retained triangles {path_triangles}/{zone_triangles}; tested interior rays {path_samples}/{zone_samples}; zone plan/rendered {:.9}/{:.9} m²; precision discarded {:.12} m² path / {:.12} m² zone; actual TIN={}",
                    authored.paths.len(),
                    authored.regions.len(),
                    frame.faces.len(),
                    picked_paths.len(),
                    picked_zones.len(),
                    zone_plan,
                    zone_rendered,
                    frame.coverage.precision_discarded_m2,
                    zone_budget() - remaining,
                    terrain.tin.is_some()
                );
            }
            // Read-only test must leave actual staged raw evidence unchanged.
            assert_eq!(fs::read_to_string(&path).unwrap(), raw);
        }
        println!(
            "P3 actual canonical render coverage: {audited_projects} real staged projects PASS (CPU mesh/ray, not GPU rendering)"
        );
    }

    #[test]
    fn cancelled_canonical_worker_never_creates_an_active_snapshot() {
        let project = Project::new_v2(
            Crs::Local {
                name: "renderer cancellation".into(),
            },
            Point2::default(),
        )
        .unwrap();
        assert!(
            canonical::Frame::from_project_cancellable(
                &project,
                Point2::default(),
                &TerrainFrame::default(),
                || true,
            )
            .is_none()
        );
        assert!(
            canonical::Frame::from_project_cancellable(
                &project,
                Point2::default(),
                &TerrainFrame::default(),
                || false,
            )
            .unwrap()
            .active
        );
    }
}
