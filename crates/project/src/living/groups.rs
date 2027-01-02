//! Explicit native planting layouts. Accepted actual candidates are baked in
//! one command; source changes leave a visible frozen/stale group, never
//! silently delete or regenerate manual/native members.
use super::*;
use geometry::v2::{self as kernel, CurvePath, MultiRegion2, Region2};
use vegetation::{
    FootprintPolicy, OccupiedPlant, PlacementPattern, PlantCandidateKey, PlantingInput,
    PlantingRecipe, PlantingResult, SpeciesMix,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlantGroupId(pub u64);
#[derive(Clone, Debug)]
pub struct PlantGroupSpecies {
    pub species_key: String,
    pub weight: f64,
    pub minimum_spacing_m: f64,
    pub draft: PlantSpecDraft,
}
#[derive(Clone, Debug)]
pub struct PlantGroupDraft {
    pub domain_owner: EntityId,
    pub guide_owner: Option<EntityId>,
    pub points: Vec<Point2>,
    pub recipe: PlantingRecipe,
    pub species: Vec<PlantGroupSpecies>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantGroupMember {
    pub key: PlantCandidateKey,
    pub plant_id: EntityId,
    pub source_symbol: EntityId,
    pub species_key: String,
    pub expected_sha256: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantGroup {
    pub id: PlantGroupId,
    pub domain_owner: EntityId,
    pub guide_owner: Option<EntityId>,
    pub points: Vec<Point2>,
    pub recipe: PlantingRecipe,
    pub species: Vec<SpeciesMix>,
    pub source_sha256: String,
    pub members: Vec<PlantGroupMember>,
    pub visual_variant_count: u8,
}
#[derive(Clone, Debug)]
pub struct PreparedPlantingGroup {
    base_revision: u64,
    base_sha256: String,
    staged: Project,
    group_id: PlantGroupId,
    result: PlantingResult,
    input: PlantingInput,
    member_ids: Vec<EntityId>,
    can_apply: bool,
}
impl PreparedPlantingGroup {
    pub fn base_revision(&self) -> u64 {
        self.base_revision
    }
    pub fn preview_project(&self) -> &Project {
        &self.staged
    }
    pub fn group_id(&self) -> PlantGroupId {
        self.group_id
    }
    pub fn result(&self) -> &PlantingResult {
        &self.result
    }
    pub fn input(&self) -> &PlantingInput {
        &self.input
    }
    pub fn member_ids(&self) -> &[EntityId] {
        &self.member_ids
    }
    pub fn can_apply(&self) -> bool {
        self.can_apply
    }
}
fn recipe_valid(r: &PlantingRecipe) -> bool {
    r.validate().is_ok()
}
impl LivingStateV1 {
    pub(super) fn validate_groups(&self, file: &ProjectFile) -> Result<(), ProjectError> {
        let mut prev = 0;
        let mut all_members = BTreeSet::new();
        for g in &self.groups {
            if g.id.0 <= prev
                || g.id.0 >= self.next_group_id
                || g.members.is_empty()
                || g.members.len() > 10000
                || g.visual_variant_count != 8
                || !recipe_valid(&g.recipe)
                || g.species.is_empty()
                || g.species.len() > 64
                || g.species
                    .iter()
                    .map(|s| &s.species_key)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != g.species.len()
                || g.species.iter().any(|s| {
                    s.species_key.trim().is_empty()
                        || s.species_key.len() > 128
                        || !(0.000001..=1e6).contains(&s.weight)
                        || !(0.01..=100.).contains(&s.planting_crown_m)
                        || !(s.planting_crown_m..=100.).contains(&s.mature_crown_m)
                        || !(0. ..=100.).contains(&s.minimum_spacing_m)
                })
                || !valid_sha(&g.source_sha256)
                || g.points.len() > 10000
                || g.points.iter().any(|p| !p.finite())
            {
                return Err(fail("Неверная посадочная группа"));
            }
            if let Some(geometry) = &file.geometry_v2 {
                if geometry.region(g.domain_owner).is_none()
                    && geometry.path(g.domain_owner).is_none()
                {
                    return Err(fail("У группы отсутствует авторская область"));
                }
                if g.guide_owner.is_some_and(|id| geometry.path(id).is_none()) {
                    return Err(fail("У группы отсутствует авторская направляющая"));
                }
            }
            let mut keys = BTreeSet::new();
            for member in &g.members {
                if !keys.insert(&member.key)
                    || !g
                        .species
                        .iter()
                        .any(|s| s.species_key == member.species_key)
                    || !all_members.insert(member.plant_id)
                    || !valid_sha(&member.expected_sha256)
                    || self
                        .plant_spec(member.plant_id)
                        .is_none_or(|s| s.source_concept != member.source_symbol)
                {
                    return Err(fail(
                        "Повреждена принадлежность экземпляра посадочной группе",
                    ));
                }
            }
            prev = g.id.0;
        }
        Ok(())
    }
}
struct GroupSources {
    domain: MultiRegion2,
    guide: Option<CurvePath>,
    terrain: terrain::TerrainSource,
    exclusions: Vec<MultiRegion2>,
}
fn footprint(points: [Point2; 4]) -> Result<MultiRegion2, ProjectError> {
    Ok(MultiRegion2 {
        regions: vec![
            Region2 {
                outer: points.to_vec(),
                holes: vec![],
            }
            .canonicalized()
            .map_err(|e| fail(e.to_string()))?,
        ],
    })
}
impl Project {
    fn group_sources(
        &self,
        domain_owner: EntityId,
        guide_owner: Option<EntityId>,
        cancel: &CancelToken,
    ) -> Result<GroupSources, ProjectError> {
        let geometry = self
            .geometry_v2_view()
            .ok_or_else(|| fail("Нет Geometry 2.0"))?;
        let site = self
            .site()
            .ok_or_else(|| fail("Для реальной посадки нужен участок с TIN"))?;
        let domain = self.construction_domain(domain_owner)?;
        if let Some(site_id) = geometry.site_region {
            let outside = kernel::difference(&domain, &self.construction_domain(site_id)?)
                .map_err(|e| fail(e.to_string()))?
                .area_m2();
            if outside > 1e-7 {
                return Err(fail("Посадочная область выходит за границу участка"));
            }
        }
        let guide = guide_owner
            .map(|id| {
                geometry
                    .path(id)
                    .map(|p| p.curve.clone())
                    .ok_or_else(|| fail("Выберите авторскую направляющую"))
            })
            .transpose()?;
        let guide_author = guide_owner
            .and_then(|id| geometry.path(id))
            .map(|p| p.object_id);
        let mut exclusions = vec![];
        for id in &geometry.exclusions {
            checkpoint(cancel)?;
            exclusions.push(self.construction_domain(*id)?);
        }
        for face in &geometry.network.faces {
            checkpoint(cancel)?;
            // A selected bare conceptual path may be a planting guide; a
            // physically specified P5 construction is always protected.
            if Some(face.owner_object_id) != guide_author
                || self.construction_assignment(face.owner_object_id).is_some()
            {
                exclusions.push(MultiRegion2 {
                    regions: vec![face.region.clone()],
                });
            }
        }
        if let Some(detail) = self.detail_view() {
            for a in &detail.assignments {
                checkpoint(cancel)?;
                if geometry.path(a.owner_id).is_none() {
                    exclusions.push(self.construction_domain(a.owner_id)?);
                }
            }
        }
        let actual_sources = self
            .detailed_assets()
            .map(|(_, a)| a.source_concept)
            .collect::<BTreeSet<_>>();
        for (_, a) in self.detailed_assets() {
            checkpoint(cancel)?;
            exclusions.push(footprint(a.footprint())?);
        }
        for (id, a) in self.concept_assets() {
            checkpoint(cancel)?;
            if !actual_sources.contains(&id) {
                exclusions.push(footprint(a.footprint())?);
            }
        }
        Ok(GroupSources {
            domain,
            guide,
            terrain: site.terrain.clone(),
            exclusions,
        })
    }
    fn group_source_digest(&self, g: &PlantGroup) -> Result<String, ProjectError> {
        let s = self.group_sources(g.domain_owner, g.guide_owner, &CancelToken::default())?;
        let member_ids = g
            .members
            .iter()
            .map(|m| m.plant_id)
            .collect::<BTreeSet<_>>();
        let occupied = self
            .group_occupied(g.recipe.footprint_policy)
            .into_iter()
            .filter(|o| !member_ids.contains(&o.owner_id))
            .collect::<Vec<_>>();
        digest(&(
            s.domain,
            s.guide,
            s.terrain,
            s.exclusions,
            &g.recipe,
            &g.points,
            &g.species,
            occupied,
        ))
    }
    pub fn plant_group(&self, id: PlantGroupId) -> Option<&PlantGroup> {
        self.living_view()?.group(id)
    }
    pub fn stale_plant_group_ids(&self) -> Vec<PlantGroupId> {
        self.living_view()
            .into_iter()
            .flat_map(|s| &s.groups)
            .filter(|g| !matches!(self.group_source_digest(g),Ok(d) if d==g.source_sha256))
            .map(|g| g.id)
            .collect()
    }
    pub fn group_member_manually_edited(&self, id: EntityId) -> bool {
        let Some(member) = self
            .living_view()
            .into_iter()
            .flat_map(|s| &s.groups)
            .flat_map(|g| &g.members)
            .find(|m| m.plant_id == id)
        else {
            return false;
        };
        let Some(Artifact::Plant { plant }) = self.record(id) else {
            return true;
        };
        let Some(spec) = self.plant_spec(id) else {
            return true;
        };
        !matches!(digest(&(plant,spec)),Ok(d) if d==member.expected_sha256)
    }
    fn group_occupied(&self, policy: FootprintPolicy) -> Vec<OccupiedPlant> {
        let sources = self
            .records()
            .iter()
            .filter_map(|(_, r)| match r {
                Artifact::Plant { plant } => Some(plant.source_concept),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        self.records()
            .iter()
            .filter_map(|(id, r)| match r {
                Artifact::Plant { plant } => Some(OccupiedPlant {
                    position: plant.position,
                    radius_m: 0.5
                        * match policy {
                            FootprintPolicy::Planting => plant.planting_crown_m,
                            FootprintPolicy::Mature => plant.mature_crown_m,
                        },
                    owner_id: *id,
                }),
                Artifact::Symbol { symbol } if !sources.contains(id) => Some(OccupiedPlant {
                    position: symbol.position,
                    radius_m: symbol.diameter_m * 0.5,
                    owner_id: *id,
                }),
                _ => None,
            })
            .collect()
    }
    /// Validates actual planted envelope, not an invented root clearance.
    pub(super) fn validate_single_plant_placement(
        &self,
        plant: &DetailedPlant,
        current: Option<EntityId>,
        source: EntityId,
        limits: LivingLimits,
        cancel: &CancelToken,
    ) -> Result<(), ProjectError> {
        let owner = self
            .geometry_v2_view()
            .and_then(|g| g.site_region)
            .ok_or_else(|| fail("Для новой посадки нужна авторская граница участка"))?;
        let resolved = self.group_sources(owner, None, cancel)?;
        let mut occupied = self.group_occupied(FootprintPolicy::Planting);
        occupied.retain(|p| Some(p.owner_id) != current && p.owner_id != source);
        let input = PlantingInput {
            domain: resolved.domain,
            recipe: PlantingRecipe {
                pattern: PlacementPattern::Single,
                spacing_m: 1.,
                max_slope_percent: 1000.,
                ..PlantingRecipe::default()
            },
            species: vec![SpeciesMix {
                species_key: "authored".into(),
                weight: 1.,
                planting_crown_m: plant.planting_crown_m,
                mature_crown_m: plant.mature_crown_m,
                minimum_spacing_m: 0.05,
            }],
            guide: None,
            points: vec![plant.position],
            exclusions: resolved.exclusions,
            occupied,
            terrain: resolved.terrain,
        };
        let result = vegetation::evaluate_planting(&input, limits, cancel)
            .map_err(|e| fail(e.to_string()))?;
        if result.accepted.len() != 1 {
            return Err(fail(format!(
                "Посадочный габарит недопустим: {:?}",
                result.rejected_counts
            )));
        }
        Ok(())
    }
    pub fn prepare_planting_group(
        &self,
        draft: PlantGroupDraft,
        limits: LivingLimits,
        cancel: &CancelToken,
    ) -> Result<PreparedPlantingGroup, ProjectError> {
        let (base_revision, base_sha256) = self.living_base()?;
        checkpoint(cancel)?;
        if !recipe_valid(&draft.recipe) || draft.species.is_empty() || draft.species.len() > 64 {
            return Err(fail("Проверьте параметры и смесь растений"));
        }
        if draft.recipe.pattern == PlacementPattern::Hedge && draft.guide_owner.is_none() {
            return Err(fail("Для изгороди нужна авторская направляющая"));
        }
        let sources = self.group_sources(draft.domain_owner, draft.guide_owner, cancel)?;
        let species = draft
            .species
            .iter()
            .map(|s| SpeciesMix {
                species_key: s.species_key.clone(),
                weight: s.weight,
                planting_crown_m: s.draft.plant.planting_crown_m,
                mature_crown_m: s.draft.plant.mature_crown_m,
                minimum_spacing_m: s.minimum_spacing_m,
            })
            .collect();
        let occupied = self.group_occupied(draft.recipe.footprint_policy);
        let source_sha256 = digest(&(
            &sources.domain,
            &sources.guide,
            &sources.terrain,
            &sources.exclusions,
            &draft.recipe,
            &draft.points,
            &species,
            &occupied,
        ))?;
        let input = PlantingInput {
            domain: sources.domain,
            recipe: draft.recipe.clone(),
            species,
            guide: sources.guide,
            points: draft.points.clone(),
            exclusions: sources.exclusions,
            occupied,
            terrain: sources.terrain,
        };
        let result = vegetation::evaluate_planting(&input, limits, cancel)
            .map_err(|e| fail(e.to_string()))?;
        checkpoint(cancel)?;
        let mut staged = self.composition_worker_snapshot();
        let mut state = self.living_state()?.clone();
        if result.accepted.len() > 10000
            || state
                .plant_specs
                .len()
                .saturating_add(result.accepted.len())
                > MAX_PLANTS
        {
            return Err(fail("Превышен лимит фактических экземпляров"));
        }
        let group_id = PlantGroupId(state.next_group_id);
        let can_apply = !result.accepted.is_empty();
        let mut member_ids = vec![];
        if can_apply {
            let mut keys = BTreeSet::new();
            for s in &draft.species {
                if !keys.insert(s.species_key.as_str()) {
                    return Err(fail("Повтор ключа вида"));
                }
                self.install_draft_pins(&mut state, &s.draft)?;
            }
            let original = staged.file.living_v1.take();
            let mut members = vec![];
            // At most eight exact authored visual seeds per prototype. This
            // is model data visible/persisted per actual plant, not renderer
            // quantization or a hidden change of an individual user's seed.
            let mut verified_arch = BTreeSet::new();
            for candidate in &result.accepted {
                checkpoint(cancel)?;
                let template = draft
                    .species
                    .iter()
                    .find(|s| s.species_key == candidate.species_key)
                    .ok_or_else(|| fail("Вид кандидата отсутствует"))?;
                let mut author = template.draft.clone();
                author.yaw_deg = candidate.yaw_deg;
                if let PlantVisual::Procedural { recipe } = &mut author.visual {
                    recipe.seed = recipe
                        .seed
                        .wrapping_add((candidate.seed % 8).wrapping_mul(0x9e3779b97f4a7c15));
                }
                author.plant.position = candidate.position;
                let source = staged.append_plant_symbol(&author, candidate.position)?;
                author.plant.source_concept = source;
                author.plant.model_key = visual_key(&author.visual);
                let id = staged
                    .execute(Command::Append(Artifact::Plant {
                        plant: author.plant.clone(),
                    }))?
                    .id;
                let spec = self.spec_for(id, source, &author)?;
                if let Some(i) = actual_plant_spec(&author.plant, &spec, 0., 175)
                    && verified_arch.insert(digest(&i)?)
                {
                    vegetation::generate_architecture(&i, limits, cancel)
                        .map_err(|e| fail(e.to_string()))?;
                }
                let expected_sha256 = digest(&(&author.plant, &spec))?;
                state.plant_specs.push(spec);
                member_ids.push(id);
                members.push(PlantGroupMember {
                    key: candidate.key,
                    plant_id: id,
                    source_symbol: source,
                    species_key: candidate.species_key.clone(),
                    expected_sha256,
                });
            }
            staged.file.living_v1 = original;
            staged.file.sync_schema();
            state.plant_specs.sort_by_key(|s| s.object_id);
            state.next_group_id = state
                .next_group_id
                .checked_add(1)
                .ok_or(ProjectError::IdExhausted)?;
            state.groups.push(PlantGroup {
                id: group_id,
                domain_owner: draft.domain_owner,
                guide_owner: draft.guide_owner,
                points: draft.points,
                recipe: draft.recipe,
                source_sha256,
                species: input.species.clone(),
                members,
                visual_variant_count: 8,
            });
            staged.stage_living_update(state)?;
        }
        checkpoint(cancel)?;
        Ok(PreparedPlantingGroup {
            base_revision,
            base_sha256,
            staged,
            group_id,
            result,
            input,
            member_ids,
            can_apply,
        })
    }
    pub fn apply_planting_group(
        &mut self,
        prepared: PreparedPlantingGroup,
    ) -> Result<Delta, ProjectError> {
        if !prepared.can_apply {
            return Err(fail("Нет допустимых фактических посадок"));
        }
        let id = prepared.member_ids[0];
        self.apply_living_prepared(
            prepared.staged,
            prepared.base_revision,
            &prepared.base_sha256,
            id,
        )
    }
}
