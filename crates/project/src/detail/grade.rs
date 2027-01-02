//! Non-destructive grade baseline, explicit provenance and exact detached
//! terrain/earthwork transactions. No inferred vertical CRS or extrapolation.
use super::*;
use hardscape::{EarthworkInput, EarthworkResult, GradeInput, GradeOperation, GradeResult};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum VerticalDatum {
    #[default]
    Unspecified,
    Local {
        label: String,
    },
    Declared {
        name: String,
        authority: Option<String>,
        code: Option<String>,
        source: String,
    },
}
impl VerticalDatum {
    fn valid(&self) -> bool {
        match self {
            Self::Unspecified => true,
            Self::Local { label } => text(label, 1024),
            Self::Declared {
                name,
                authority,
                code,
                source,
            } => {
                text(name, 1024)
                    && text(source, 4096)
                    && authority.as_ref().is_none_or(|s| text(s, 128))
                    && code.as_ref().is_none_or(|s| text(s, 128))
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BaselineOrigin {
    Survey {
        source_id: EntityId,
        survey_sha256: String,
    },
    UserDesignSnapshot,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradeBaseline {
    pub label: String,
    pub datum: VerticalDatum,
    pub origin: BaselineOrigin,
    pub terrain: TerrainSource,
    pub terrain_sha256: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GradeControlId(pub u64);
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradeControl {
    pub id: GradeControlId,
    pub domain_owner: EntityId,
    pub platform_owner: Option<EntityId>,
    pub operation: GradeOperation,
    pub source_sha256: String,
    pub proposed_sha256: String,
}
fn valid_operation(op: &GradeOperation) -> bool {
    op.validate().is_ok()
}
impl DetailStateV1 {
    pub(super) fn validate_grade(&self, file: &ProjectFile) -> Result<(), ProjectError> {
        let Some(base) = &self.baseline else {
            if !self.grade_controls.is_empty() {
                return Err(fail("Нет исходной поверхности для контролей рельефа"));
            }
            return Ok(());
        };
        let site = file
            .site
            .as_ref()
            .ok_or_else(|| fail("Участок с исходной поверхностью отсутствует"))?;
        if !text(&base.label, 1024)
            || !base.datum.valid()
            || base.terrain.samples.len() > 250_000
            || digest(&base.terrain)? != base.terrain_sha256
        {
            return Err(fail("Исходная поверхность изменена или некорректна"));
        }
        // Survey origin is not a user label: the immutable exact Survey and
        // source record must actually exist and match its original surface.
        if let BaselineOrigin::Survey {
            source_id,
            survey_sha256,
        } = &base.origin
        {
            let survey = site
                .survey
                .as_ref()
                .ok_or_else(|| fail("Отсутствует реальная топосъёмка"))?;
            if survey.source != *source_id
                || digest(survey)? != *survey_sha256
                || survey.original != base.terrain
            {
                return Err(fail("Исходная топосъёмка не совпадает"));
            }
        }
        base.terrain.build().map_err(|e| fail(e.to_string()))?;
        let mut last_id = 0;
        let mut previous: Option<&str> = None;
        for c in &self.grade_controls {
            if c.id.0 <= last_id
                || c.id.0 >= self.next_grade_control_id
                || !valid_sha(&c.source_sha256)
                || !valid_sha(&c.proposed_sha256)
                || previous.is_some_and(|d| d != c.source_sha256)
                || !valid_operation(&c.operation)
            {
                return Err(fail("Повреждены контроли рельефа"));
            }
            if let Some(g) = &file.geometry_v2 {
                if g.region(c.domain_owner).is_none() && g.path(c.domain_owner).is_none() {
                    return Err(fail("Область расчёта рельефа удалена"));
                }
                if c.platform_owner.is_some_and(|id| g.region(id).is_none()) {
                    return Err(fail("Источник площадки рельефа удалён"));
                }
            }
            if matches!(c.operation, GradeOperation::Platform { .. }) != c.platform_owner.is_some()
            {
                return Err(fail("Источник площадки отсутствует"));
            }
            last_id = c.id.0;
            previous = Some(&c.proposed_sha256);
        }
        if let Some(last) = previous
            && digest(&site.terrain)? != last
        {
            return Err(fail("Проектный TIN не соответствует последнему контролю"));
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct PreparedGrade {
    base_revision: u64,
    base_sha256: String,
    staged: Project,
    domain_owner: EntityId,
    result: GradeResult,
    earthwork: EarthworkResult,
}
impl PreparedGrade {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn preview_project(&self) -> &Project {
        &self.staged
    }
    pub fn domain_owner(&self) -> EntityId {
        self.domain_owner
    }
    pub fn grade_result(&self) -> &GradeResult {
        &self.result
    }
    pub fn earthwork(&self) -> &EarthworkResult {
        &self.earthwork
    }
}
impl Project {
    pub fn grade_baseline(&self) -> Option<&GradeBaseline> {
        self.detail_view()?.baseline.as_ref()
    }
    /// Applied terrain is a frozen authored state, not a live parametric
    /// modifier of a changing Concept outline. Flag changed Platform sources
    /// explicitly without shifting terrain or its true current earthwork.
    pub fn stale_grade_control_ids(&self) -> Vec<GradeControlId> {
        let Some(state) = self.detail_view() else {
            return vec![];
        };
        let Some(g) = self.geometry_v2_view() else {
            return vec![];
        };
        state
            .grade_controls
            .iter()
            .filter_map(|control| {
                if let (Some(id), GradeOperation::Platform { region, .. }) =
                    (control.platform_owner, &control.operation)
                    && g.region(id).is_none_or(|r| &r.region != region)
                {
                    Some(control.id)
                } else {
                    None
                }
            })
            .collect()
    }
    /// Explicitly opt in to either the real immutable Survey or the current
    /// authored design as a measured local comparison baseline. No synthetic
    /// terrain ever becomes a claimed survey.
    pub fn capture_grade_baseline(
        &mut self,
        label: String,
        datum: VerticalDatum,
    ) -> Result<Delta, ProjectError> {
        let mut s = self.detail_state()?.clone();
        if s.baseline.is_some() {
            return Err(fail("Исходная поверхность уже зафиксирована"));
        }
        if !text(&label, 1024) || !datum.valid() {
            return Err(fail("Проверьте название и вертикальную систему"));
        }
        let site = self
            .site()
            .ok_or_else(|| fail("Сначала создайте участок с рельефом"))?;
        let (terrain, origin) = if let Some(survey) = &site.survey {
            (
                survey.original.clone(),
                BaselineOrigin::Survey {
                    source_id: survey.source,
                    survey_sha256: digest(survey)?,
                },
            )
        } else {
            (site.terrain.clone(), BaselineOrigin::UserDesignSnapshot)
        };
        terrain.build().map_err(|e| fail(e.to_string()))?;
        s.baseline = Some(GradeBaseline {
            label,
            datum,
            origin,
            terrain_sha256: digest(&terrain)?,
            terrain,
        });
        self.stage_detail_update(s)?;
        Ok(Delta {
            revision: self.revision(),
            id: 0,
            entity: None,
            site_changed: false,
        })
    }
    pub fn earthwork(
        &self,
        domain_owner: EntityId,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<EarthworkResult, ProjectError> {
        let baseline = self
            .grade_baseline()
            .ok_or_else(|| fail("Зафиксируйте исходную поверхность"))?;
        let proposed = self
            .site()
            .ok_or_else(|| fail("Нет проектного рельефа"))?
            .terrain
            .clone();
        hardscape::evaluate_earthwork(
            &EarthworkInput {
                existing: baseline.terrain.clone(),
                proposed,
                domain: self.construction_domain(domain_owner)?,
            },
            limits,
            cancel,
        )
        .map_err(|e| fail(e.to_string()))
    }
    pub fn prepare_grade(
        &self,
        operation: GradeOperation,
        domain_owner: EntityId,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedGrade, ProjectError> {
        self.prepare_grade_for_region(operation, domain_owner, None, limits, cancel)
    }
    /// When identical Concept/Detail outlines exist, the actual selected
    /// platform owner must be supplied; never infer one by iteration order.
    pub fn prepare_grade_for_region(
        &self,
        operation: GradeOperation,
        domain_owner: EntityId,
        platform_owner: Option<EntityId>,
        limits: WorkLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedGrade, ProjectError> {
        let (base_revision, base_sha256) = self.prepared_base()?;
        checkpoint(cancel)?;
        let baseline = self
            .grade_baseline()
            .ok_or_else(|| fail("Зафиксируйте исходную поверхность"))?;
        let site = self.site().ok_or_else(|| fail("Нет проектного рельефа"))?;
        if !valid_operation(&operation) {
            return Err(fail("Некорректные параметры рельефа"));
        }
        let platform_owner = if let GradeOperation::Platform { region, .. } = &operation {
            let g = self
                .geometry_v2_view()
                .ok_or_else(|| fail("Нет Geometry 2.0"))?;
            if let Some(id) = platform_owner {
                let r = g
                    .region(id)
                    .ok_or_else(|| fail("Область площадки отсутствует"))?;
                if &r.region != region {
                    return Err(fail("Геометрия выбранной площадки изменилась"));
                }
                Some(r.object_id)
            } else {
                let mut matches = g.regions.values().filter(|r| &r.region == region);
                let r = matches.next().ok_or_else(|| {
                    fail("Площадка должна использовать реальную авторскую область")
                })?;
                if matches.next().is_some() {
                    return Err(fail(
                        "Совпадающие контуры: выберите точный идентификатор площадки",
                    ));
                }
                Some(r.object_id)
            }
        } else {
            if platform_owner.is_some() {
                return Err(fail("Идентификатор площадки указан для другой операции"));
            }
            None
        };
        let domain = self.construction_domain(domain_owner)?;
        let result = hardscape::grade(
            &GradeInput {
                source: site.terrain.clone(),
                domain: domain.clone(),
                operation: operation.clone(),
            },
            limits,
            cancel,
        )
        .map_err(|e| fail(e.to_string()))?;
        checkpoint(cancel)?;
        let earthwork = hardscape::evaluate_earthwork(
            &EarthworkInput {
                existing: baseline.terrain.clone(),
                proposed: result.proposed.clone(),
                domain,
            },
            limits,
            cancel,
        )
        .map_err(|e| fail(e.to_string()))?;
        if !earthwork.complete || !result.earthwork.complete {
            return Err(fail(
                "Не полностью покрыта область расчёта; применение запрещено",
            ));
        }
        let mut staged = self.composition_worker_snapshot();
        let mut next_site = site.clone();
        next_site.terrain = result.proposed.clone();
        let before = staged.detail_state()?.clone();
        // Existing SetSite validates the actual native design TIN and all
        // source survey protections. Temporarily suspend only P5 terrain guard
        // within this private exact worker candidate.
        staged.file.detail_v1 = None;
        staged.execute(Command::SetSite(Some(Box::new(next_site))))?;
        staged.file.detail_v1 = Some(before.clone());
        staged.file.sync_schema();
        let mut state = before;
        let id = GradeControlId(state.next_grade_control_id);
        state.next_grade_control_id = state
            .next_grade_control_id
            .checked_add(1)
            .ok_or(ProjectError::IdExhausted)?;
        state.grade_controls.push(GradeControl {
            id,
            domain_owner,
            platform_owner,
            operation,
            source_sha256: digest(&site.terrain)?,
            proposed_sha256: digest(&result.proposed)?,
        });
        staged.stage_detail_update(state)?;
        checkpoint(cancel)?;
        Ok(PreparedGrade {
            base_revision,
            base_sha256,
            staged,
            domain_owner,
            result,
            earthwork,
        })
    }
    pub fn apply_grade(&mut self, prepared: PreparedGrade) -> Result<Delta, ProjectError> {
        self.apply_detail_prepared(
            prepared.staged,
            prepared.base_revision,
            &prepared.base_sha256,
            prepared.domain_owner,
        )
    }
}
