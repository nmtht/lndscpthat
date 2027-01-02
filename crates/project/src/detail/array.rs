//! Exact native P4 prototype copies or existing-ID alignment from actual
//! canonical curve stations. No hidden skips, displacement or source deletion.
use super::*;
use hardscape::{StationArrayInput, StationPose};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssetArrayRequest {
    pub spacing_m: f64,
    pub start_m: f64,
    pub end_offset_m: f64,
    pub lateral_m: f64,
    pub yaw_offset_deg: f64,
    pub align_tangent: bool,
}
impl Default for AssetArrayRequest {
    fn default() -> Self {
        Self {
            spacing_m: 3.,
            start_m: 0.,
            end_offset_m: 0.,
            lateral_m: 0.,
            yaw_offset_deg: 0.,
            align_tangent: true,
        }
    }
}
/// Conservative circular canopy/conditional planting envelope diagnostic.
/// The area is the exact intersection of the candidate footprint with the
/// circumscribed 32-gon, not a measured trunk/root footprint or engineering
/// clearance. It does not silently prohibit a deliberate under-canopy bench.
#[derive(Clone, Debug, PartialEq)]
pub struct PlantingEnvelopeWarning {
    pub station_index: u32,
    pub plant_id: EntityId,
    pub planting_overlap_m2: f64,
    pub mature_overlap_m2: f64,
    pub conceptual: bool,
}
#[derive(Clone, Debug)]
pub struct PreparedAssetArray {
    base_revision: u64,
    base_sha256: String,
    staged: Project,
    poses: Vec<StationPose>,
    planting_warnings: Vec<PlantingEnvelopeWarning>,
    inserted_ids: Vec<EntityId>,
    can_apply: bool,
}
impl PreparedAssetArray {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn preview_project(&self) -> &Project {
        &self.staged
    }
    pub fn poses(&self) -> &[StationPose] {
        &self.poses
    }
    pub fn planting_warnings(&self) -> &[PlantingEnvelopeWarning] {
        &self.planting_warnings
    }
    pub fn inserted_ids(&self) -> &[EntityId] {
        &self.inserted_ids
    }
    pub fn can_apply(&self) -> bool {
        self.can_apply
    }
}
#[derive(Clone, Debug)]
pub struct PreparedAssetAlignment {
    base_revision: u64,
    base_sha256: String,
    staged: Project,
    poses: Vec<StationPose>,
    planting_warnings: Vec<PlantingEnvelopeWarning>,
    owner_ids: Vec<EntityId>,
    can_apply: bool,
}
impl PreparedAssetAlignment {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn preview_project(&self) -> &Project {
        &self.staged
    }
    pub fn poses(&self) -> &[StationPose] {
        &self.poses
    }
    pub fn planting_warnings(&self) -> &[PlantingEnvelopeWarning] {
        &self.planting_warnings
    }
    pub fn owner_ids(&self) -> &[EntityId] {
        &self.owner_ids
    }
    pub fn can_apply(&self) -> bool {
        self.can_apply
    }
}
fn footprint_region(points: [Point2; 4]) -> Result<MultiRegion2, ProjectError> {
    let region = Region2 {
        outer: points.to_vec(),
        holes: vec![],
    }
    .canonicalized()
    .map_err(|e| fail(e.to_string()))?;
    Ok(MultiRegion2 {
        regions: vec![region],
    })
}
impl Project {
    fn array_stations(
        &self,
        path_id: EntityId,
        request: AssetArrayRequest,
        footprint_m: [f64; 2],
        moving: &BTreeSet<EntityId>,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<Vec<StationPose>, ProjectError> {
        let [width_m, depth_m] = footprint_m;
        let g = self
            .geometry_v2_view()
            .ok_or_else(|| fail("Нет Geometry 2.0"))?;
        let path = g
            .path(path_id)
            .ok_or_else(|| fail("Выберите реальную авторскую дорожку"))?;
        let site = self
            .site()
            .ok_or_else(|| fail("Для расстановки нужен участок с TIN"))?;
        let domain = g
            .site_region
            .map(|id| self.construction_domain(id))
            .transpose()?;
        let mut exclusions = vec![];
        for id in &g.exclusions {
            checkpoint(cancel)?;
            if let Some(r) = g.region(*id) {
                exclusions.push(MultiRegion2 {
                    regions: vec![r.region.clone()],
                });
            } else {
                return Err(fail("Отсутствует запретная область"));
            }
        }
        // Actual obstacle footprints, not crowns or blanket pavement area.
        // A conceptual footprint with an existing Detail instance is not
        // double-counted (the actual object's current pose is authoritative).
        for (id, asset) in self.detailed_assets() {
            checkpoint(cancel)?;
            if !moving.contains(&id) {
                exclusions.push(footprint_region(asset.footprint())?);
            }
        }
        for (id, asset) in self.concept_assets() {
            checkpoint(cancel)?;
            if self.asset_detail_for_concept(id).is_none() {
                exclusions.push(footprint_region(asset.footprint())?);
            }
        }
        if exclusions.len() > 10_000 {
            return Err(fail("Превышен бюджет препятствий расстановки"));
        }
        hardscape::station_array(
            &StationArrayInput {
                path: path.curve.clone(),
                spacing_m: request.spacing_m,
                start_m: request.start_m,
                end_offset_m: request.end_offset_m,
                lateral_m: request.lateral_m,
                yaw_offset_deg: request.yaw_offset_deg,
                align_tangent: request.align_tangent,
                width_m,
                depth_m,
                domain,
                exclusions,
                terrain: Some(site.terrain.clone()),
            },
            limits,
            cancel,
        )
        .map_err(|e| fail(e.to_string()))
    }
    fn array_planting_warnings(
        &self,
        poses: &[StationPose],
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<Vec<PlantingEnvelopeWarning>, ProjectError> {
        if poses.is_empty() {
            return Ok(vec![]);
        }
        let mut min = Point2::new(f64::INFINITY, f64::INFINITY);
        let mut max = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in poses.iter().flat_map(|p| &p.footprint.outer) {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
        }
        let sources = self
            .records()
            .iter()
            .filter_map(|(_, r)| match r {
                Artifact::Plant { plant } => Some(plant.source_concept),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let mut envelopes = vec![];
        for (id, r) in self.records() {
            checkpoint(cancel)?;
            let (at, planting, mature, conceptual) = match r {
                Artifact::Plant { plant } => (
                    plant.position,
                    plant.planting_crown_m,
                    plant.mature_crown_m,
                    false,
                ),
                Artifact::Symbol { symbol } if !sources.contains(id) => {
                    (symbol.position, symbol.diameter_m, symbol.diameter_m, true)
                }
                _ => continue,
            };
            let radius = mature * 0.5 / (std::f64::consts::PI / 32.).cos();
            if at.x + radius < min.x
                || at.x - radius > max.x
                || at.y + radius < min.y
                || at.y - radius > max.y
            {
                continue;
            }
            if envelopes.len() >= 20_000 {
                return Err(fail("Превышен бюджет проверяемых посадок"));
            }
            let first = composition::crown(at, planting)?;
            let future = if mature == planting {
                first.clone()
            } else {
                composition::crown(at, mature)?
            };
            envelopes.push((*id, first, future, conceptual));
        }
        let mut warnings = vec![];
        let mut checked = 0usize;
        for pose in poses {
            checkpoint(cancel)?;
            let footprint = MultiRegion2 {
                regions: vec![pose.footprint.clone()],
            };
            for (plant_id, planting, mature, conceptual) in &envelopes {
                checked = checked
                    .checked_add(1)
                    .ok_or_else(|| fail("Превышен бюджет предупреждений"))?;
                if checked > limits.max_tests {
                    return Err(fail("Превышен бюджет предупреждений о посадках"));
                }
                if checked.is_multiple_of(256) {
                    checkpoint(cancel)?
                }
                if !composition::overlaps_bbox(&footprint, mature) {
                    continue;
                }
                // Both candidate rectangle and conservative crown polygon
                // are strictly convex. Use the independently tested local
                // convex clip, not a general overlay at a tangential seam.
                let mature_overlap_m2 =
                    hardscape::convex_overlap_area(&pose.footprint, &mature.regions[0])
                        .map_err(|e| fail(e.to_string()))?;
                if mature_overlap_m2 <= 1e-7 {
                    continue;
                }
                let planting_overlap_m2 = if composition::overlaps_bbox(&footprint, planting) {
                    hardscape::convex_overlap_area(&pose.footprint, &planting.regions[0])
                        .map_err(|e| fail(e.to_string()))?
                } else {
                    0.
                };
                if warnings.len() >= 20_000 {
                    return Err(fail("Слишком много пересечений с посадками"));
                }
                warnings.push(PlantingEnvelopeWarning {
                    station_index: pose.index,
                    plant_id: *plant_id,
                    planting_overlap_m2,
                    mature_overlap_m2,
                    conceptual: *conceptual,
                });
            }
        }
        Ok(warnings)
    }
    /// Stage actual native instances only when every candidate has valid TIN,
    /// boundary and collision diagnostics. A bad preview still exposes exact
    /// stations/footprints/issues but cannot apply a hidden valid subset.
    pub fn prepare_asset_array(
        &self,
        prototype: EntityId,
        path: EntityId,
        request: AssetArrayRequest,
        package: &ValidatedPackage,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedAssetArray, ProjectError> {
        let (base_revision, base_sha256) = self.prepared_base()?;
        checkpoint(cancel)?;
        let pin = self
            .pinned_asset(prototype)
            .ok_or_else(|| fail("Выберите действительный закреплённый МАФ"))?;
        if pin.identity != *package.identity()
            || pin.manifest != *package.manifest()
            || package.models().is_empty()
        {
            return Err(fail("Нет совпадающего валидированного пакета МАФ"));
        }
        let asset = self
            .detailed_asset(prototype)
            .ok_or_else(|| fail("Исходный объект отсутствует"))?
            .clone();
        let source = self
            .concept_asset(asset.source_concept)
            .ok_or_else(|| fail("Исходный эскиз отсутствует"))?
            .clone();
        let poses = self.array_stations(
            path,
            request,
            [asset.width_m, asset.depth_m],
            &BTreeSet::new(),
            limits,
            cancel,
        )?;
        if poses.len() > 1024 {
            return Err(fail("Лимит одной группы: 1024 объекта"));
        }
        let planting_warnings = self.array_planting_warnings(&poses, limits, cancel)?;
        let can_apply = !poses.is_empty()
            && poses
                .iter()
                .all(|p| p.issues.is_empty() && p.elevation_m.is_some());
        let mut staged = self.composition_worker_snapshot();
        let mut inserted_ids = vec![];
        if can_apply {
            let (mut candidate, mut state) = self.stage_package()?;
            for pose in &poses {
                checkpoint(cancel)?;
                let concept = candidate
                    .place_concept_asset(
                        asset.catalog_id,
                        pose.position,
                        pose.yaw_deg,
                        source.note,
                        source.zone,
                    )?
                    .id;
                candidate.resize_concept_asset(concept, source.width_m, source.depth_m)?;
                let mut copy = asset.clone();
                copy.source_concept = concept;
                copy.position = pose.position;
                copy.yaw_deg = candidate
                    .concept_asset(concept)
                    .expect("new concept")
                    .yaw_deg;
                let detail = candidate
                    .execute(Command::Append(Artifact::DetailedAsset { asset: copy }))?
                    .id;
                asset_catalog::insert_binding(&mut state, detail, pin.identity.clone());
                inserted_ids.push(detail);
            }
            staged.finish_package(candidate, state, inserted_ids[0])?;
        }
        checkpoint(cancel)?;
        Ok(PreparedAssetArray {
            base_revision,
            base_sha256,
            staged,
            poses,
            planting_warnings,
            inserted_ids,
            can_apply,
        })
    }
    pub fn apply_asset_array(
        &mut self,
        prepared: PreparedAssetArray,
    ) -> Result<Delta, ProjectError> {
        if !prepared.can_apply {
            return Err(fail(
                "Расстановка содержит неподдерживаемые положения: измените параметры",
            ));
        }
        let id = prepared.inserted_ids[0];
        self.apply_detail_prepared(
            prepared.staged,
            prepared.base_revision,
            &prepared.base_sha256,
            id,
        )
    }
    /// Align selected actual instances in explicit selection order. P5 exact
    /// station solver accepts one footprint type; mixed extents must be
    /// aligned separately rather than silently testing an invented rectangle.
    pub fn prepare_asset_alignment(
        &self,
        owners: Vec<EntityId>,
        path: EntityId,
        request: AssetArrayRequest,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedAssetAlignment, ProjectError> {
        let (base_revision, base_sha256) = self.prepared_base()?;
        checkpoint(cancel)?;
        let set = owners.iter().copied().collect::<BTreeSet<_>>();
        if owners.is_empty() || set.len() != owners.len() || owners.len() > 512 {
            return Err(fail("Выберите уникальные детальные объекты (до 512)"));
        }
        let first = self
            .detailed_asset(owners[0])
            .ok_or_else(|| fail("Нет исходного объекта"))?;
        let (width, depth) = (first.width_m, first.depth_m);
        for id in &owners {
            let a = self
                .detailed_asset(*id)
                .ok_or_else(|| fail("Объект отсутствует"))?;
            if self.pinned_asset(*id).is_none() || a.width_m != width || a.depth_m != depth {
                return Err(fail(
                    "Для выравнивания нужны закреплённые МАФ с одинаковой шириной и глубиной",
                ));
            }
        }
        let poses = self.array_stations(path, request, [width, depth], &set, limits, cancel)?;
        let planting_warnings = self.array_planting_warnings(&poses, limits, cancel)?;
        let can_apply = poses.len() == owners.len()
            && poses
                .iter()
                .all(|p| p.issues.is_empty() && p.elevation_m.is_some());
        let mut staged = self.composition_worker_snapshot();
        if can_apply {
            // Group edit keeps existing Concept/source and exact package pin;
            // only current Detail pose is authored by this alignment.
            let (mut candidate, state) = self.stage_package()?;
            for (id, pose) in owners.iter().zip(&poses) {
                checkpoint(cancel)?;
                candidate.set_asset_pose(*id, pose.position, pose.yaw_deg)?;
            }
            staged.finish_package(candidate, state, owners[0])?;
        }
        checkpoint(cancel)?;
        Ok(PreparedAssetAlignment {
            base_revision,
            base_sha256,
            staged,
            poses,
            planting_warnings,
            owner_ids: owners,
            can_apply,
        })
    }
    pub fn apply_asset_alignment(
        &mut self,
        prepared: PreparedAssetAlignment,
    ) -> Result<Delta, ProjectError> {
        if !prepared.can_apply {
            return Err(fail(
                "Число станций или положения не соответствуют выбранным объектам",
            ));
        }
        self.apply_detail_prepared(
            prepared.staged,
            prepared.base_revision,
            &prepared.base_sha256,
            prepared.owner_ids[0],
        )
    }
}
