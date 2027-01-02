use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Artifact {
    Note { text: String },
    Sheet { note: EntityId, title: String },
    Concept { note: EntityId, geometry: EntityId },
    Detail { concept: EntityId, material: String },
    Symbol { symbol: ConceptSymbol },
    Plant { plant: DetailedPlant },
    Surface { surface: ConceptSurface },
    ConceptPath { path: ConceptPath },
    Paving { paving: DetailedPaving },
    GroundCover { cover: planting::GroundCover },
    SourceLayer { layer: SourceLayer },
    PlantCatalog { entry: PlantCatalogEntry },
    MaterialCatalog { entry: MaterialCatalogEntry },
    PavingCatalog { entry: PavingCatalogEntry },
    CatalogBinding { binding: CatalogBinding },
    AssetCatalog { entry: AssetCatalogEntry },
    ConceptAsset { asset: ConceptAsset },
    DetailedAsset { asset: DetailedAsset },
}

impl Artifact {
    fn valid(&self, file: &ProjectFile) -> bool {
        let note_exists = |id| matches!(file.record(id), Some(Self::Note { .. }));
        match self {
            Self::Note { text } => !text.trim().is_empty(),
            Self::Sheet { note, title } => note_exists(*note) && !title.trim().is_empty(),
            Self::Concept { note, geometry } => {
                note_exists(*note) && file.entities.contains_key(geometry)
            }
            Self::Detail { concept, material } => {
                matches!(file.record(*concept), Some(Self::Concept { .. }))
                    && !material.trim().is_empty()
            }
            Self::Symbol { symbol } => symbol.valid(file),
            Self::Plant { plant } => plant.valid(file),
            Self::Surface { surface } => surface.valid(file),
            Self::ConceptPath { path } => path.valid(file),
            Self::Paving { paving } => paving.valid(file),
            Self::GroundCover { cover } => cover.valid(file),
            Self::SourceLayer { layer } => layer.valid(),
            Self::PlantCatalog { entry } => entry.revision > 0 && entry.profile.valid(),
            Self::MaterialCatalog { entry } => entry.revision > 0 && entry.profile.valid(),
            Self::PavingCatalog { entry } => entry.revision > 0 && entry.profile.valid_in(file),
            Self::CatalogBinding { binding } => binding.valid(file),
            Self::AssetCatalog { entry } => entry.valid(),
            Self::ConceptAsset { asset } => asset.valid(file),
            Self::DetailedAsset { asset } => asset.valid(file),
        }
    }
    pub(super) fn requires_v6(&self) -> bool {
        matches!(
            self,
            Self::Symbol { .. } | Self::Plant { .. } | Self::Surface { .. } | Self::Paving { .. }
        )
    }
    fn requires_v15(&self) -> bool {
        matches!(
            self,
            Self::AssetCatalog { .. } | Self::ConceptAsset { .. } | Self::DetailedAsset { .. }
        ) || matches!(self, Self::Surface { surface } if surface.functional.is_some())
    }
    /// A geometry edit may not invalidate the kind of boundary referenced by a semantic surface.
    pub(super) fn accepts_geometry(&self, id: EntityId, shape: Option<&Shape>) -> bool {
        match self {
            Self::Concept { geometry, .. } if *geometry == id => shape.is_some(),
            Self::ConceptPath { path } if path.axis == id => {
                matches!(shape, Some(Shape::Polyline { .. }))
            }
            Self::Surface { surface } if surface.boundary == id => {
                matches!(shape, Some(Shape::Polygon { .. }))
            }
            Self::GroundCover { cover } if cover.boundary == id => {
                matches!(shape, Some(Shape::Polygon { .. }))
            }
            Self::Paving { paving } if paving.boundary == id => {
                matches!(shape, Some(Shape::Polygon { .. }))
            }
            _ => true,
        }
    }
    fn same_identity(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::SourceLayer { layer: a }, Self::SourceLayer { layer: b }) => a.same_source(b),
            (Self::Symbol { symbol: a }, Self::Symbol { symbol: b }) => {
                a.generation == b.generation
            }
            (Self::Plant { plant: a }, Self::Plant { plant: b }) => {
                a.source_concept == b.source_concept
            }
            (Self::GroundCover { cover: a }, Self::GroundCover { cover: b }) => {
                a.source_surface == b.source_surface && a.boundary == b.boundary
            }
            (Self::Paving { paving: a }, Self::Paving { paving: b }) => {
                a.source_surface == b.source_surface && a.boundary == b.boundary
            }
            (Self::ConceptPath { path: a }, Self::ConceptPath { path: b }) => a.axis == b.axis,
            (Self::Surface { surface: a }, Self::Surface { surface: b }) => {
                a.boundary == b.boundary
            }
            (
                Self::Concept {
                    note: a,
                    geometry: ga,
                },
                Self::Concept {
                    note: b,
                    geometry: gb,
                },
            ) => a == b && ga == gb,
            (Self::Detail { concept: a, .. }, Self::Detail { concept: b, .. }) => a == b,
            (Self::Sheet { note: a, .. }, Self::Sheet { note: b, .. }) => a == b,
            (Self::PlantCatalog { entry: a }, Self::PlantCatalog { entry: b }) => {
                a.revision.checked_add(1) == Some(b.revision)
            }
            (Self::MaterialCatalog { entry: a }, Self::MaterialCatalog { entry: b }) => {
                a.revision.checked_add(1) == Some(b.revision)
            }
            (Self::PavingCatalog { entry: a }, Self::PavingCatalog { entry: b }) => {
                a.revision.checked_add(1) == Some(b.revision)
            }
            (Self::AssetCatalog { entry: a }, Self::AssetCatalog { entry: b }) => {
                a.revision.checked_add(1) == Some(b.revision)
            }
            (Self::DetailedAsset { asset: a }, Self::DetailedAsset { asset: b }) => {
                a.source_concept == b.source_concept
            }
            (Self::CatalogBinding { binding: a }, Self::CatalogBinding { binding: b }) => {
                a.object_id == b.object_id
            }
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}
impl ProjectFile {
    pub(super) fn record(&self, id: EntityId) -> Option<&Artifact> {
        self.records
            .binary_search_by_key(&id, |r| r.0)
            .ok()
            .map(|i| &self.records[i].1)
    }
    pub(super) fn polygon(&self, id: EntityId) -> bool {
        matches!(
            self.entities.get(&id).map(|e| &e.shape),
            Some(Shape::Polygon { .. })
        )
    }
    pub(super) fn needs_v6(&self) -> bool {
        !self.vision.is_empty() || self.records.iter().any(|(_, a)| a.requires_v6())
    }
    pub(super) fn needs_v7(&self) -> bool {
        self.records
            .iter()
            .any(|(_, a)| matches!(a, Artifact::SourceLayer { .. }))
    }
    pub(super) fn needs_v8(&self) -> bool {
        self.records
            .iter()
            .any(|(_, a)| matches!(a,Artifact::SourceLayer{layer} if layer.native_dwg.is_some()))
    }
    pub(super) fn needs_v9(&self) -> bool {
        !self.vision.source_notes.is_empty() || self.site.as_ref().is_some_and(|s| s.survey.is_some()) || self.records.iter().any(|(_,a)|matches!(a,Artifact::Symbol{symbol} if symbol.generation.is_some()))
            || self.records.iter().any(|(_, a)| matches!(a, Artifact::SourceLayer { layer } if layer.dwg_setup.is_some() || layer.native_dwg.as_ref().is_some_and(|d| d.paths.iter().any(|p| p.handle.is_some() || p.survey_z.is_some() || !p.insert_handles.is_empty()))))
    }
    pub(super) fn needs_v10(&self) -> bool {
        self.records
            .iter()
            .any(|(_, a)| matches!(a, Artifact::GroundCover { .. }))
    }
    pub(super) fn needs_v11(&self) -> bool {
        self.records.iter().any(|(_, a)| {
            matches!(
                a,
                Artifact::PlantCatalog { .. }
                    | Artifact::MaterialCatalog { .. }
                    | Artifact::PavingCatalog { .. }
                    | Artifact::CatalogBinding { .. }
            )
        })
    }
    pub(super) fn needs_v13(&self) -> bool {
        self.design_graph.needs_v13()
            || self
                .records
                .iter()
                .any(|(_, a)| matches!(a, Artifact::ConceptPath { .. }))
    }
    pub(super) fn needs_v15(&self) -> bool {
        !self.vision.media.is_empty()
            || self.records.iter().any(|(_, a)| a.requires_v15())
            || self
                .design_graph
                .generated
                .iter()
                .flat_map(|r| &r.expected)
                .any(|(_, a)| a.requires_v15())
    }
    // Preserve older wire formats for projects not using the new semantic/layout data.
    pub(super) fn sync_schema(&mut self) {
        self.schema_version = if self.living_v1.is_some()
            && self.detail_v1.is_some()
            && self.asset_catalog_v1.is_some()
            && self.geometry_v2.is_some()
            && self.composition_v1.is_some()
        {
            LIVING_SCHEMA
        } else if self.detail_v1.is_some()
            && self.asset_catalog_v1.is_some()
            && self.geometry_v2.is_some()
            && self.composition_v1.is_some()
        {
            DETAIL_SCHEMA
        } else if self.asset_catalog_v1.is_some()
            && self.geometry_v2.is_some()
            && self.composition_v1.is_some()
        {
            ASSET_CATALOG_SCHEMA
        } else if self.geometry_v2.is_some() && self.composition_v1.is_some() {
            COMPOSITION_SCHEMA
        } else if self.geometry_v2.is_some() {
            GEOMETRY_SCHEMA
        } else if self.needs_v15() {
            LEGACY_SCHEMA_MAX
        } else if self.design_graph.needs_v14() {
            14
        } else if self.needs_v13() {
            13
        } else if !self.design_graph.is_empty() {
            12
        } else if self.needs_v11() {
            11
        } else if self.needs_v10() {
            10
        } else if self.needs_v9() {
            9
        } else if self.needs_v8() {
            8
        } else if self.needs_v7() {
            7
        } else if self.needs_v6() {
            6
        } else if self.records.is_empty() {
            4
        } else {
            5
        };
    }
    pub(super) fn validate_records(&self) -> Result<(), ProjectError> {
        let mut last = 0;
        for (id, item) in &self.records {
            if *id <= last
                || *id >= self.next_id
                || self.entities.contains_key(id)
                || !item.valid(self)
            {
                return Err(ProjectError::InvalidMetadata);
            }
            last = *id;
        }
        let generated = self
            .records
            .iter()
            .filter_map(|(_, item)| match item {
                Artifact::Symbol { symbol } => symbol.generation.as_ref(),
                _ => None,
            })
            .collect::<Vec<_>>();
        let mut keys = std::collections::BTreeSet::new();
        if generated.iter().any(|g| !keys.insert(g.key())) {
            return Err(ProjectError::InvalidMetadata);
        }
        let mut path_axes = std::collections::BTreeSet::new();
        if self
            .records
            .iter()
            .any(|(_, a)| matches!(a,Artifact::ConceptPath{path} if !path_axes.insert(path.axis)))
        {
            return Err(ProjectError::InvalidMetadata);
        }
        let mut detailed_assets = std::collections::BTreeSet::new();
        if self.records.iter().any(|(_, a)| matches!(a, Artifact::DetailedAsset { asset } if !detailed_assets.insert(asset.source_concept))) {
            return Err(ProjectError::InvalidMetadata);
        }
        let mut bound = std::collections::BTreeSet::new();
        if self.records.iter().any(|(_, a)| matches!(a, Artifact::CatalogBinding{binding} if !bound.insert(binding.object_id))) {
            return Err(ProjectError::InvalidMetadata);
        }
        if let Some(state) = &self.asset_catalog_v1 {
            state.validate_in(self)?;
        }
        if let Some(state) = &self.detail_v1 {
            state.validate_in(self)?;
        }
        if let Some(state) = &self.living_v1 {
            state.validate_in(self)?;
        }
        if !self.vision.valid(self) {
            return Err(ProjectError::InvalidMetadata);
        }
        Ok(())
    }
}
impl Project {
    pub fn records(&self) -> &[(EntityId, Artifact)] {
        &self.file.records
    }
    pub fn record(&self, id: EntityId) -> Option<&Artifact> {
        self.file.record(id)
    }
    pub fn vision(&self) -> &VisionLayout {
        &self.file.vision
    }
    /// Replace semantic intent only; the source polygon, primary note,
    /// appearance, identity and detail relations are preserved.
    pub fn set_functional_zone(
        &mut self,
        surface_id: EntityId,
        functional: Option<FunctionalZone>,
    ) -> Result<Delta, ProjectError> {
        let Some(Artifact::Surface { surface }) = self.record(surface_id) else {
            return Err(ProjectError::Missing(surface_id));
        };
        if surface.functional == functional {
            return Ok(self.unchanged_delta(surface_id));
        }
        let mut surface = surface.clone();
        surface.functional = functional;
        self.execute(Command::ReplaceRecord {
            id: surface_id,
            item: Artifact::Surface { surface },
        })
    }
    /// Modify secondary functional links, leaving the existing primary note
    /// untouched. Linking a non-semantic surface creates Custom intent.
    pub fn set_zone_idea(
        &mut self,
        surface_id: EntityId,
        note_id: EntityId,
        linked: bool,
    ) -> Result<Delta, ProjectError> {
        if !matches!(self.record(note_id), Some(Artifact::Note { .. })) {
            return Err(ProjectError::InvalidMetadata);
        }
        let Some(Artifact::Surface { surface }) = self.record(surface_id) else {
            return Err(ProjectError::Missing(surface_id));
        };
        let mut functional = match surface.functional.clone() {
            Some(zone) => zone,
            None if linked => FunctionalZone {
                kind: ZoneKind::Custom,
                name: surface.label.clone(),
                description: String::new(),
                idea_ids: Vec::new(),
            },
            None => return Ok(self.unchanged_delta(surface_id)),
        };
        if linked && !functional.idea_ids.contains(&note_id) {
            functional.idea_ids.push(note_id);
        } else if !linked {
            functional.idea_ids.retain(|id| *id != note_id);
        }
        self.set_functional_zone(surface_id, Some(functional))
    }
    /// One unique surface ID per idea, whether the association is the legacy
    /// primary note, a functional secondary link, or both.
    pub fn zones_for_idea(&self, note_id: EntityId) -> Vec<EntityId> {
        if !matches!(self.record(note_id), Some(Artifact::Note { .. })) {
            return Vec::new();
        }
        self.records()
            .iter()
            .filter_map(|(id, artifact)| match artifact {
                Artifact::Surface { surface }
                    if surface.note == Some(note_id)
                        || surface
                            .functional
                            .as_ref()
                            .is_some_and(|z| z.idea_ids.contains(&note_id)) =>
                {
                    Some(*id)
                }
                _ => None,
            })
            .collect()
    }
    pub fn set_vision_media(
        &mut self,
        note_id: EntityId,
        media: Option<VisionMedia>,
    ) -> Result<Delta, ProjectError> {
        if !matches!(self.record(note_id), Some(Artifact::Note { .. })) {
            return Err(ProjectError::InvalidMetadata);
        }
        if self.vision().media.get(&note_id) == media.as_ref() {
            return Ok(self.unchanged_delta(note_id));
        }
        let mut layout = self.vision().clone();
        if let Some(media) = media {
            layout.media.insert(note_id, media);
        } else {
            layout.media.remove(&note_id);
        }
        self.execute(Command::SetVision(Box::new(layout)))
    }
    fn unchanged_delta(&self, id: EntityId) -> Delta {
        Delta {
            revision: self.revision(),
            id,
            entity: None,
            site_changed: false,
        }
    }
    fn pair_ids(&self) -> Result<(EntityId, EntityId, EntityId), ProjectError> {
        let boundary = self.file.next_id;
        let record = boundary.checked_add(1).ok_or(ProjectError::IdExhausted)?;
        let next = record.checked_add(1).ok_or(ProjectError::IdExhausted)?;
        Ok((boundary, record, next))
    }
    pub(super) fn create_surface(&mut self, draft: SurfaceDraft) -> Result<Edit, ProjectError> {
        let shape = Shape::Polygon {
            vertices: draft.vertices,
        };
        shape.validate()?;
        let (boundary, record_id, next) = self.pair_ids()?;
        let surface = ConceptSurface {
            boundary,
            label: draft.label,
            note: draft.note,
            tint: draft.tint,
            texture_ref: draft.texture_ref,
            functional: None,
        };
        if !surface.valid_fields(&self.file) {
            return Err(ProjectError::InvalidMetadata);
        }
        self.file.next_id = next;
        Ok(Edit::EntityRecord {
            geometry_id: boundary,
            geometry: Entity { shape },
            record_id,
            item: Box::new(Artifact::Surface { surface }),
        })
    }
    pub(super) fn detail_surface(&mut self, draft: PavingDraft) -> Result<Edit, ProjectError> {
        let Some(Artifact::Surface { surface }) = self.record(draft.source_surface) else {
            return Err(ProjectError::InvalidMetadata);
        };
        let shape = self
            .get(surface.boundary)
            .ok_or(ProjectError::Missing(surface.boundary))?
            .shape
            .clone();
        let (boundary, record_id, next) = self.pair_ids()?;
        let paving = DetailedPaving {
            source_surface: draft.source_surface,
            boundary,
            kind: draft.kind,
            material: draft.material,
            format_mm: draft.format_mm,
            pattern: draft.pattern,
            thickness_mm: draft.thickness_mm,
            layers: draft.layers,
            specification: draft.specification,
        };
        if !paving.valid_fields(&self.file) {
            return Err(ProjectError::InvalidMetadata);
        }
        self.file.next_id = next;
        Ok(Edit::EntityRecord {
            geometry_id: boundary,
            geometry: Entity { shape },
            record_id,
            item: Box::new(Artifact::Paving { paving }),
        })
    }
    pub(super) fn create_ground_cover(
        &mut self,
        draft: planting::GroundCoverDraft,
    ) -> Result<Edit, ProjectError> {
        let Some(Artifact::Surface { surface }) = self.record(draft.source_surface) else {
            return Err(ProjectError::InvalidMetadata);
        };
        let shape = self
            .get(surface.boundary)
            .ok_or(ProjectError::Missing(surface.boundary))?
            .shape
            .clone();
        let (boundary, record_id, next) = self.pair_ids()?;
        let cover = planting::GroundCover {
            source_surface: draft.source_surface,
            boundary,
            kind: draft.kind,
            density: draft.density,
            height_m: draft.height_m,
            seed: draft.seed,
            spacing_m: draft.spacing_m,
            visible: true,
        };
        if !cover.valid_fields(&self.file) {
            return Err(ProjectError::InvalidMetadata);
        }
        self.file.next_id = next;
        Ok(Edit::EntityRecord {
            geometry_id: boundary,
            geometry: Entity { shape },
            record_id,
            item: Box::new(Artifact::GroundCover { cover }),
        })
    }
    pub(super) fn append_record(&mut self, item: Artifact) -> Result<Edit, ProjectError> {
        if !item.valid(&self.file) {
            return Err(ProjectError::InvalidMetadata);
        }
        if matches!(&item,Artifact::ConceptPath{path} if self.concept_path(path.axis).is_some()) {
            return Err(ProjectError::InvalidMetadata);
        }
        if matches!(&item, Artifact::PlantCatalog{entry} if entry.revision != 1)
            || matches!(&item, Artifact::MaterialCatalog{entry} if entry.revision != 1)
            || matches!(&item, Artifact::PavingCatalog{entry} if entry.revision != 1)
            || matches!(&item, Artifact::AssetCatalog{entry} if entry.revision != 1)
            || matches!(&item, Artifact::DetailedAsset{asset: candidate} if self.records().iter().any(|(_, a)| matches!(a, Artifact::DetailedAsset{asset} if asset.source_concept == candidate.source_concept)))
            || matches!(&item, Artifact::CatalogBinding{binding} if self.catalog_binding(binding.object_id).is_some())
        {
            return Err(ProjectError::InvalidMetadata);
        }
        if let Artifact::Symbol{symbol}=&item
            && let Some(origin)=&symbol.generation
            && self.records().iter().any(|(_,a)|matches!(a,Artifact::Symbol{symbol} if symbol.generation.as_ref().is_some_and(|g|g.key()==origin.key()))) {
            return Err(ProjectError::InvalidMetadata);
        }
        let id = self.file.next_id;
        self.file.next_id = id.checked_add(1).ok_or(ProjectError::IdExhausted)?;
        Ok(Edit::Record(id, Box::new(item)))
    }
    pub(super) fn replace_record(
        &self,
        id: EntityId,
        item: Artifact,
    ) -> Result<Edit, ProjectError> {
        let before = self.record(id).ok_or(ProjectError::Missing(id))?;
        if !before.same_identity(&item) || !item.valid(&self.file) {
            return Err(ProjectError::InvalidMetadata);
        }
        Ok(Edit::RecordReplace {
            id,
            before: Box::new(before.clone()),
            after: Box::new(item),
        })
    }
    pub(super) fn set_vision(&self, layout: VisionLayout) -> Result<Edit, ProjectError> {
        if !layout.valid(&self.file) {
            return Err(ProjectError::InvalidMetadata);
        }
        Ok(Edit::Vision {
            before: Box::new(self.file.vision.clone()),
            after: Box::new(layout),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asset_low_level_identity_and_duplicate_import_guards() {
        let mut p = Project::new(
            Crs::Local {
                name: "Assets".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let old = p.to_json().unwrap();
        assert!(
            p.execute(Command::Append(Artifact::AssetCatalog {
                entry: AssetCatalogEntry {
                    revision: 2,
                    profile: AssetProfile::bench()
                }
            }))
            .is_err()
        );
        assert_eq!(p.to_json().unwrap(), old);
        let cat = p.create_asset_catalog(AssetProfile::bench()).unwrap().id;
        let a = p
            .place_concept_asset(cat, Point2::new(1., 2.), 0., None, None)
            .unwrap()
            .id;
        let b = p
            .place_concept_asset(cat, Point2::new(3., 4.), 0., None, None)
            .unwrap()
            .id;
        let detail = p.detail_asset(a).unwrap().id;
        let saved = p.to_json().unwrap();
        let mut other_source = p.detailed_asset(detail).unwrap().clone();
        other_source.source_concept = b;
        assert!(
            p.execute(Command::ReplaceRecord {
                id: detail,
                item: Artifact::DetailedAsset {
                    asset: other_source
                }
            })
            .is_err()
        );
        assert_eq!(p.to_json().unwrap(), saved);
        let mut wire: serde_json::Value = serde_json::from_str(&saved).unwrap();
        let duplicate = wire["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0] == detail)
            .unwrap()[1]
            .clone();
        let id = wire["next_id"].as_u64().unwrap();
        wire["next_id"] = (id + 1).into();
        wire["records"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!([id, duplicate]));
        assert!(Project::from_json(&wire.to_string()).is_err());
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
    }
    #[test]
    fn shared_ids_links_and_history() {
        let mut p = Project::new(
            Crs::Local {
                name: "site".into(),
            },
            Point2::default(),
        )
        .unwrap();
        let legacy = p.to_json().unwrap();
        for version in 1..=4 {
            let json = legacy.replace(
                "\"schema_version\": 4",
                &format!("\"schema_version\": {version}"),
            );
            assert_eq!(
                Project::from_json(&json).unwrap().to_json().unwrap(),
                legacy
            );
        }
        let note = p
            .execute(Command::Append(Artifact::Note {
                text: "Shade".into(),
            }))
            .unwrap()
            .id;
        let geometry = p
            .execute(Command::Add(Shape::Point {
                at: Point2::default(),
            }))
            .unwrap()
            .id;
        assert!(
            p.execute(Command::Append(Artifact::Detail {
                concept: note,
                material: "ash".into()
            }))
            .is_err()
        );
        let concept = p
            .execute(Command::Append(Artifact::Concept { note, geometry }))
            .unwrap()
            .id;
        assert_eq!((note, geometry, concept), (1, 2, 3));
        assert!(p.execute(Command::Delete(geometry)).is_err());
        let saved = p.to_json().unwrap();
        assert!(Project::from_json(&saved.replace("\"geometry\": 2", "\"geometry\": 1")).is_err());
        assert_eq!(Project::from_json(&saved).unwrap().records(), p.records());
        p.undo().unwrap();
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
        p.undo().unwrap();
        p.execute(Command::Delete(geometry)).unwrap();
        assert_eq!(
            p.execute(Command::Append(Artifact::Sheet {
                note,
                title: "Plan".into()
            }))
            .unwrap()
            .id,
            4
        );
    }
}
