//! Real P4 lamp instance + exact IES reference and user authored optical
//! frame. Preliminary direct-only samples are separate from visual rendering.
use super::*;
use vegetation::{
    LightStudyInput, LightStudyResult, PhotometricFrame, PhotometricLight, ReceiverNormal,
};
const MAX_STUDY_CONTRIBUTIONS: usize = 250_000;
const MAX_STUDY_RESULT_BYTES: usize = 32 * 1024 * 1024;
fn study_size_error() -> ProjectError {
    fail(
        "Расчёт слишком большой: увеличьте шаг сетки, сократите число светильников или сохранённых расчётов",
    )
}
fn contribution_count(result: &LightStudyResult) -> Result<usize, ProjectError> {
    result.samples.iter().try_fold(0usize, |n, s| {
        n.checked_add(s.contributions.len())
            .filter(|n| *n <= MAX_STUDY_CONTRIBUTIONS)
            .ok_or_else(study_size_error)
    })
}

#[derive(Clone, Debug)]
pub struct LightSpecDraft {
    pub emitter_local_m: [f64; 3],
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub roll_deg: f64,
    pub enabled: bool,
    pub dimmer: f64,
    pub cct_kelvin: Option<f64>,
    pub declared_power_w: Option<f64>,
    pub declared_flux_lm: Option<f64>,
    pub minimum_distance_m: Option<f64>,
    pub package: ValidatedPackage,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightSpec {
    pub object_id: EntityId,
    pub identity: AssetVersionIdentity,
    pub ies_sha256: Option<String>,
    pub mount_dimensions_m: [f64; 3],
    pub emitter_local_m: [f64; 3],
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub roll_deg: f64,
    pub enabled: bool,
    pub dimmer: f64,
    pub cct_kelvin: Option<f64>,
    pub declared_power_w: Option<f64>,
    pub declared_flux_lm: Option<f64>,
    pub minimum_distance_m: Option<f64>,
}
fn dims(a: &DetailedAsset) -> [f64; 3] {
    [a.width_m, a.depth_m, a.height_m]
}
fn ies_digest(manifest: &PackageManifestV1) -> Option<String> {
    let p = manifest.photometry.as_ref()?;
    manifest
        .resources
        .iter()
        .find(|r| r.name == p.resource && r.role == asset_format::ResourceRole::Photometry)
        .map(|r| r.sha256.clone())
}
impl LightSpec {
    fn valid(&self) -> bool {
        self.identity.valid()
            && self.ies_sha256.as_ref().is_none_or(|d| valid_sha(d))
            && self
                .mount_dimensions_m
                .into_iter()
                .all(|d| (0.01..=100.).contains(&d))
            && self
                .emitter_local_m
                .into_iter()
                .all(|x| (-100. ..=100.).contains(&x))
            && (-360. ..=360.).contains(&self.yaw_deg)
            && [self.pitch_deg, self.roll_deg]
                .into_iter()
                .all(|x| (-180. ..=180.).contains(&x))
            && (0. ..=1.).contains(&self.dimmer)
            && self
                .cct_kelvin
                .is_none_or(|x| (1000. ..=20000.).contains(&x))
            && self
                .declared_power_w
                .is_none_or(|x| (0. ..=100_000.).contains(&x))
            && self
                .declared_flux_lm
                .is_none_or(|x| (0. ..=1e9).contains(&x))
            && self
                .minimum_distance_m
                .is_none_or(|x| (0.001..=10_000.).contains(&x))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LightingStudyId(pub u64);
#[derive(Clone, Debug)]
pub struct LightingStudyDraft {
    pub domain_owner: EntityId,
    pub light_ids: Vec<EntityId>,
    pub origin: Point2,
    pub spacing_m: f64,
    pub normal_mode: ReceiverNormal,
    pub terrain_occlusion: bool,
    pub packages: Vec<ValidatedPackage>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightingStudy {
    pub id: LightingStudyId,
    pub domain_owner: EntityId,
    pub light_ids: Vec<EntityId>,
    pub origin: Point2,
    pub spacing_m: f64,
    pub normal_mode: ReceiverNormal,
    pub terrain_occlusion: bool,
    pub source_sha256: String,
    pub result_sha256: String,
    pub result: LightStudyResult,
    pub algorithm_version: u32,
    /// Exact IES identities and native pose/spec as actually used, so historic
    /// results remain auditable even after a fixture or terrain change.
    pub sources: Vec<LightStudySource>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightStudySource {
    pub spec: LightSpec,
    pub position: Point2,
    pub asset_yaw_deg: f64,
    pub frame: PhotometricFrame,
}
#[derive(Clone, Debug)]
pub struct PreparedLightEdit {
    base_revision: u64,
    base_sha256: String,
    staged: Project,
    object_id: EntityId,
}
impl PreparedLightEdit {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn preview_project(&self) -> &Project {
        &self.staged
    }
    pub fn object_id(&self) -> EntityId {
        self.object_id
    }
}
#[derive(Clone, Debug)]
pub struct PreparedLightingStudy {
    base_revision: u64,
    base_sha256: String,
    staged: Project,
    study_id: LightingStudyId,
    result: LightStudyResult,
    input: LightStudyInput,
    can_apply: bool,
}
impl PreparedLightingStudy {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn preview_project(&self) -> &Project {
        &self.staged
    }
    pub fn study_id(&self) -> LightingStudyId {
        self.study_id
    }
    pub fn result(&self) -> &LightStudyResult {
        &self.result
    }
    pub fn input(&self) -> &LightStudyInput {
        &self.input
    }
    pub fn can_apply(&self) -> bool {
        self.can_apply
    }
}
impl LivingStateV1 {
    pub(super) fn validate_lighting(&self, file: &ProjectFile) -> Result<(), ProjectError> {
        let mut last = 0;
        for light in &self.lights {
            if light.object_id <= last
                || !light.valid()
                || !matches!(
                    file.record(light.object_id),
                    Some(Artifact::DetailedAsset { .. })
                )
            {
                return Err(fail("Неверный источник света"));
            }
            let pin = file
                .asset_catalog_v1
                .as_ref()
                .and_then(|s| s.version(&light.identity.package_sha256))
                .ok_or_else(|| fail("Паспорт светильника отсутствует"))?;
            if pin.identity != light.identity
                || pin.manifest.kind != AssetKind::Lamp
                || ies_digest(&pin.manifest) != light.ies_sha256
            {
                return Err(fail("Профиль IES не совпадает с закреплённым пакетом"));
            }
            last = light.object_id;
        }
        let mut last = 0;
        let mut total = 0usize;
        let mut contributions = 0usize;
        let mut bytes = 0usize;
        for study in &self.studies {
            contributions = contributions
                .checked_add(contribution_count(&study.result)?)
                .filter(|n| *n <= MAX_STUDY_CONTRIBUTIONS)
                .ok_or_else(study_size_error)?;
            let result_bytes = serde_json::to_vec(&study.result)?;
            bytes = bytes
                .checked_add(result_bytes.len())
                .filter(|n| *n <= MAX_STUDY_RESULT_BYTES)
                .ok_or_else(study_size_error)?;
            let n = study.result.samples.len();
            total = total
                .checked_add(n)
                .ok_or_else(|| fail("Превышен размер расчётов"))?;
            if study.id.0 <= last
                || study.id.0 >= self.next_study_id
                || study.algorithm_version != 1
                || study.light_ids.is_empty()
                || study.light_ids.len() > 256
                || !study.origin.finite()
                || !study.spacing_m.is_finite()
                || study.spacing_m <= 0.
                || !valid_sha(&study.source_sha256)
                || sha(&result_bytes) != study.result_sha256
                || study.sources.len() != study.light_ids.len()
                || study.light_ids.iter().zip(&study.sources).any(|(id, s)| {
                    *id != s.spec.object_id
                        || !s.spec.valid()
                        || !s.position.finite()
                        || !s.asset_yaw_deg.is_finite()
                        || !file
                            .asset_catalog_v1
                            .as_ref()
                            .and_then(|a| a.version(&s.spec.identity.package_sha256))
                            .is_some_and(|p| {
                                p.identity == s.spec.identity
                                    && p.manifest.kind == AssetKind::Lamp
                                    && ies_digest(&p.manifest) == s.spec.ies_sha256
                            })
                        || !source_frame_valid(s)
                })
                || total > 100_000
            {
                return Err(fail("Повреждён предварительный расчёт света"));
            }
            last = study.id.0;
        }
        Ok(())
    }
}
fn source_frame_valid(s: &LightStudySource) -> bool {
    let Ok(expected) = vegetation::photometric_frame(
        s.frame.origin_xyz,
        s.asset_yaw_deg + s.spec.yaw_deg,
        s.spec.pitch_deg,
        s.spec.roll_deg,
    ) else {
        return false;
    };
    let [x, _, z] = s.spec.emitter_local_m;
    let (sin, cos) = s.asset_yaw_deg.to_radians().sin_cos();
    if (s.frame.origin_xyz[0] - (s.position.x + x * cos + z * sin)).abs() > 1e-7
        || (s.frame.origin_xyz[1] - (s.position.y + x * sin - z * cos)).abs() > 1e-7
    {
        return false;
    }
    [s.frame.c0, s.frame.c90, s.frame.down]
        .into_iter()
        .zip([expected.c0, expected.c90, expected.down])
        .all(|(a, b)| a.into_iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9))
}
fn frame_at(
    asset: &DetailedAsset,
    light: &LightSpec,
    elevation: f64,
) -> Result<PhotometricFrame, ProjectError> {
    let [x, up, z] = light.emitter_local_m;
    let (s, c) = asset.yaw_deg.to_radians().sin_cos();
    // Native renderer's GLB +Z maps to project -Y; plan yaw positive CCW.
    let dx = x * c + z * s;
    let dy = x * s - z * c;
    vegetation::photometric_frame(
        [asset.position.x + dx, asset.position.y + dy, elevation + up],
        asset.yaw_deg + light.yaw_deg,
        light.pitch_deg,
        light.roll_deg,
    )
    .map_err(|e| fail(e.to_string()))
}
impl Project {
    pub fn light_spec(&self, id: EntityId) -> Option<&LightSpec> {
        self.living_view()?.light_spec(id)
    }
    pub fn light_spec_needs_review(&self, id: EntityId) -> bool {
        self.light_spec(id).is_some_and(|s| {
            self.pinned_asset(id)
                .is_none_or(|p| p.identity != s.identity)
                || self
                    .detailed_asset(id)
                    .is_none_or(|a| dims(a) != s.mount_dimensions_m)
        })
    }
    pub fn light_frame(&self, id: EntityId) -> Option<PhotometricFrame> {
        let s = self.light_spec(id)?;
        if self.light_spec_needs_review(id) {
            return None;
        }
        let asset = self.detailed_asset(id)?;
        let z = self
            .site()?
            .terrain
            .build()
            .ok()?
            .sample(asset.position)?
            .elevation;
        frame_at(asset, s, z).ok()
    }
    pub fn light_spec_draft(
        &self,
        owner: EntityId,
        package: &ValidatedPackage,
    ) -> Result<LightSpecDraft, ProjectError> {
        self.living_state()?;
        let pin = self
            .pinned_asset(owner)
            .ok_or_else(|| fail("Выберите закреплённый светильник"))?;
        if &pin.identity != package.identity()
            || &pin.manifest != package.manifest()
            || pin.manifest.kind != AssetKind::Lamp
        {
            return Err(fail("Нужен точный проверенный пакет светильника"));
        }
        let asset = self
            .detailed_asset(owner)
            .ok_or_else(|| fail("Светильник отсутствует"))?;
        if let Some(s) = self.light_spec(owner) {
            Ok(LightSpecDraft {
                emitter_local_m: s.emitter_local_m,
                yaw_deg: s.yaw_deg,
                pitch_deg: s.pitch_deg,
                roll_deg: s.roll_deg,
                enabled: s.enabled,
                dimmer: s.dimmer,
                cct_kelvin: s.cct_kelvin,
                declared_power_w: s.declared_power_w,
                declared_flux_lm: s.declared_flux_lm,
                minimum_distance_m: s.minimum_distance_m,
                package: package.clone(),
            })
        } else {
            // User-editable initial suggestion, never claimed as a measured
            // emission center; no invented CCT, rated flux or near-field limit.
            Ok(LightSpecDraft {
                emitter_local_m: [0., asset.height_m, 0.],
                yaw_deg: 0.,
                pitch_deg: 0.,
                roll_deg: 0.,
                enabled: false,
                dimmer: 1.,
                cct_kelvin: None,
                declared_power_w: None,
                declared_flux_lm: None,
                minimum_distance_m: None,
                package: package.clone(),
            })
        }
    }
    pub fn prepare_light_spec(
        &self,
        owner: EntityId,
        draft: LightSpecDraft,
    ) -> Result<PreparedLightEdit, ProjectError> {
        let (base_revision, base_sha256) = self.living_base()?;
        let pin = self
            .pinned_asset(owner)
            .ok_or_else(|| fail("Выберите закреплённый светильник"))?;
        let asset = self
            .detailed_asset(owner)
            .ok_or_else(|| fail("Светильник отсутствует"))?;
        if &pin.identity != draft.package.identity()
            || &pin.manifest != draft.package.manifest()
            || pin.manifest.kind != AssetKind::Lamp
        {
            return Err(fail("Нужен точный проверенный пакет светильника"));
        }
        let spec = LightSpec {
            object_id: owner,
            identity: pin.identity.clone(),
            ies_sha256: ies_digest(&pin.manifest),
            mount_dimensions_m: dims(asset),
            emitter_local_m: draft.emitter_local_m,
            yaw_deg: draft.yaw_deg,
            pitch_deg: draft.pitch_deg,
            roll_deg: draft.roll_deg,
            enabled: draft.enabled,
            dimmer: draft.dimmer,
            cct_kelvin: draft.cct_kelvin,
            declared_power_w: draft.declared_power_w,
            declared_flux_lm: draft.declared_flux_lm,
            minimum_distance_m: draft.minimum_distance_m,
        };
        if !spec.valid() {
            return Err(fail(
                "Проверьте положение излучателя, углы, диммер и единицы",
            ));
        }
        if spec.ies_sha256.is_some() && draft.package.photometry().is_none() {
            return Err(fail("Заявленный IES не проверен"));
        }
        let mut staged = self.composition_worker_snapshot();
        let mut state = staged.living_state()?.clone();
        match state.lights.binary_search_by_key(&owner, |s| s.object_id) {
            Ok(i) => state.lights[i] = spec,
            Err(i) => state.lights.insert(i, spec),
        }
        staged.stage_living_update(state)?;
        Ok(PreparedLightEdit {
            base_revision,
            base_sha256,
            staged,
            object_id: owner,
        })
    }
    pub fn apply_light_spec(&mut self, prepared: PreparedLightEdit) -> Result<Delta, ProjectError> {
        self.apply_living_prepared(
            prepared.staged,
            prepared.base_revision,
            &prepared.base_sha256,
            prepared.object_id,
        )
    }
    pub fn remove_light_spec(&mut self, id: EntityId) -> Result<Delta, ProjectError> {
        let mut state = self.living_state()?.clone();
        let i = state
            .lights
            .binary_search_by_key(&id, |s| s.object_id)
            .map_err(|_| fail("Источник света отсутствует"))?;
        state.lights.remove(i);
        self.stage_living_update(state)?;
        Ok(Delta {
            revision: self.revision(),
            id,
            entity: None,
            site_changed: false,
        })
    }
    fn study_sources(&self, ids: &[EntityId]) -> Result<Vec<LightStudySource>, ProjectError> {
        let terrain = self
            .site()
            .ok_or_else(|| fail("Для расчёта нужен реальный TIN"))?
            .terrain
            .build()
            .map_err(|e| fail(e.to_string()))?;
        let mut seen = BTreeSet::new();
        let mut out = vec![];
        for id in ids {
            if !seen.insert(*id) {
                return Err(fail("Светильник указан дважды"));
            }
            let s = self
                .light_spec(*id)
                .ok_or_else(|| fail("Укажите параметры излучателя"))?;
            if self.light_spec_needs_review(*id) {
                return Err(fail(
                    "Размер или пакет светильника изменён; подтвердите излучатель",
                ));
            }
            let a = self
                .detailed_asset(*id)
                .ok_or_else(|| fail("Светильник отсутствует"))?;
            let z = terrain
                .sample(a.position)
                .ok_or_else(|| fail("Светильник вне TIN"))?
                .elevation;
            out.push(LightStudySource {
                spec: s.clone(),
                position: a.position,
                asset_yaw_deg: a.yaw_deg,
                frame: frame_at(a, s, z)?,
            });
        }
        Ok(out)
    }
    fn study_source_digest(
        &self,
        study: &LightingStudy,
        sources: &[LightStudySource],
    ) -> Result<String, ProjectError> {
        let site = self.site().ok_or_else(|| fail("Нет TIN"))?;
        digest(&(
            self.construction_domain(study.domain_owner)?,
            &site.terrain,
            sources,
            study.origin,
            study.spacing_m,
            study.normal_mode,
            study.terrain_occlusion,
            self.grade_baseline().map(|b| &b.datum),
            self.crs(),
            self.frame(),
            study.algorithm_version,
        ))
    }
    pub fn lighting_study(&self, id: LightingStudyId) -> Option<&LightingStudy> {
        self.living_view()?.study(id)
    }
    pub fn stale_lighting_study_ids(&self) -> Vec<LightingStudyId> {
        self.living_view().into_iter().flat_map(|s|&s.studies).filter(|s|!matches!(self.study_sources(&s.light_ids).and_then(|v|self.study_source_digest(s,&v)),Ok(d) if d==s.source_sha256)).map(|s|s.id).collect()
    }
    pub fn prepare_lighting_study(
        &self,
        draft: LightingStudyDraft,
        limits: LivingLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedLightingStudy, ProjectError> {
        let (base_revision, base_sha256) = self.living_base()?;
        checkpoint(cancel)?;
        if draft.light_ids.is_empty() || draft.light_ids.len() > limits.max_lights {
            return Err(fail("Выберите реальные светильники"));
        }
        let sources = self.study_sources(&draft.light_ids)?;
        let mut lights = vec![];
        for s in &sources {
            checkpoint(cancel)?;
            if !s.spec.enabled {
                continue;
            }
            let package = draft
                .packages
                .iter()
                .find(|p| p.identity() == &s.spec.identity)
                .ok_or_else(|| fail("Точный пакет IES недоступен"))?;
            let pin = self.pinned_asset(s.spec.object_id).expect("checked source");
            if package.manifest() != &pin.manifest
                || ies_digest(package.manifest()) != s.spec.ies_sha256
            {
                return Err(fail("Паспорт IES отличается"));
            }
            let profile = package
                .photometry()
                .ok_or_else(|| fail("Нет действительной фотометрии; освещённость недоступна"))?;
            lights.push(PhotometricLight {
                owner_id: s.spec.object_id,
                profile: profile.clone(),
                frame: s.frame.clone(),
                dimmer: s.spec.dimmer,
                minimum_distance_m: s.spec.minimum_distance_m,
            });
        }
        if lights.is_empty() {
            return Err(fail("Нет включённых источников с проверенным IES"));
        }
        let terrain = self.site().ok_or_else(|| fail("Нет TIN"))?.terrain.clone();
        let input = LightStudyInput {
            domain: self.construction_domain(draft.domain_owner)?,
            terrain,
            origin: draft.origin,
            spacing_m: draft.spacing_m,
            normal_mode: draft.normal_mode,
            lights,
            terrain_occlusion: draft.terrain_occlusion,
        };
        // Bound exact intermediate grid before allocation; no result is ever
        // silently truncated. Persisted aggregate is verified again at Apply.
        let existing = self
            .living_state()?
            .studies
            .iter()
            .try_fold(0usize, |n, s| {
                n.checked_add(contribution_count(&s.result)?)
                    .filter(|n| *n <= MAX_STUDY_CONTRIBUTIONS)
                    .ok_or_else(study_size_error)
            })?;
        let mut bounded = limits;
        bounded.max_samples = bounded
            .max_samples
            .min((MAX_STUDY_CONTRIBUTIONS - existing) / input.lights.len());
        if bounded.max_samples == 0 {
            return Err(study_size_error());
        }
        let result = vegetation::evaluate_light_grid(&input, bounded, cancel).map_err(|e| {
            if matches!(e, vegetation::LivingError::Budget)
                && bounded.max_samples < limits.max_samples
            {
                study_size_error()
            } else {
                fail(e.to_string())
            }
        })?;
        checkpoint(cancel)?;
        let mut staged = self.composition_worker_snapshot();
        let mut state = staged.living_state()?.clone();
        let study_id = LightingStudyId(state.next_study_id);
        let can_apply = !result.samples.is_empty();
        if can_apply {
            let mut study = LightingStudy {
                id: study_id,
                domain_owner: draft.domain_owner,
                light_ids: draft.light_ids,
                origin: draft.origin,
                spacing_m: draft.spacing_m,
                normal_mode: draft.normal_mode,
                terrain_occlusion: draft.terrain_occlusion,
                source_sha256: String::new(),
                result_sha256: digest(&result)?,
                result: result.clone(),
                algorithm_version: 1,
                sources,
            };
            study.source_sha256 = self.study_source_digest(&study, &study.sources)?;
            state.next_study_id = state
                .next_study_id
                .checked_add(1)
                .ok_or(ProjectError::IdExhausted)?;
            state.studies.push(study);
            staged.stage_living_update(state)?;
        }
        Ok(PreparedLightingStudy {
            base_revision,
            base_sha256,
            staged,
            study_id,
            result,
            input,
            can_apply,
        })
    }
    pub fn apply_lighting_study(
        &mut self,
        prepared: PreparedLightingStudy,
    ) -> Result<Delta, ProjectError> {
        if !prepared.can_apply {
            return Err(fail("Нет действительных точек расчёта"));
        }
        self.apply_living_prepared(
            prepared.staged,
            prepared.base_revision,
            &prepared.base_sha256,
            0,
        )
    }
}
