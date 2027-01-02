//! Semantic landscape objects, deliberately separate from freeform drawings and CAD geometry.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasPoint {
    pub x: f64,
    pub y: f64,
}
impl CanvasPoint {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    fn valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.x.abs() <= 1_000_000.
            && self.y.abs() <= 1_000_000.
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisionLink {
    pub from: EntityId,
    pub to: EntityId,
}
/// One embedded, local photo attached to an existing idea card. The byte
/// payload is the original encoded file, not a re-encoded thumbnail.
pub const MAX_VISION_MEDIA_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_VISION_MEDIA_TOTAL_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_VISION_MEDIA_COUNT: usize = 64;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisionMediaMime {
    Png,
    Jpeg,
}
impl VisionMediaMime {
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        // Check signatures, not extension or user-supplied MIME. PNG must
        // include its mandatory initial IHDR; JPEG must have SOI and a marker.
        if bytes.len() >= 33
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            && &bytes[8..16] == b"\0\0\0\rIHDR"
        {
            Some(Self::Png)
        } else if bytes.len() >= 4 && bytes.starts_with(b"\xff\xd8\xff") {
            Some(Self::Jpeg)
        } else {
            None
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisionMedia {
    pub source_basename: String,
    pub mime: VisionMediaMime,
    #[serde(with = "vision_media_base64")]
    pub bytes: std::sync::Arc<[u8]>,
}
impl VisionMedia {
    pub fn new(source_basename: String, bytes: Vec<u8>) -> Result<Self, ProjectError> {
        let mime = VisionMediaMime::detect(&bytes).ok_or(ProjectError::InvalidMetadata)?;
        let media = Self {
            source_basename,
            mime,
            bytes: bytes.into(),
        };
        media
            .valid()
            .then_some(media)
            .ok_or(ProjectError::InvalidMetadata)
    }
    pub fn valid(&self) -> bool {
        !self.source_basename.trim().is_empty()
            && self.source_basename.len() <= 1024
            && !matches!(self.source_basename.as_str(), "." | "..")
            && !self.source_basename.contains(['/', '\\', ':'])
            && !self.source_basename.chars().any(char::is_control)
            && self.bytes.len() <= MAX_VISION_MEDIA_BYTES
            && VisionMediaMime::detect(&self.bytes) == Some(self.mime)
    }
}
mod vision_media_base64 {
    use super::MAX_VISION_MEDIA_BYTES;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<std::sync::Arc<[u8]>, D::Error> {
        let encoded = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        if encoded.len() > MAX_VISION_MEDIA_BYTES.div_ceil(3) * 4 {
            return Err(D::Error::custom("vision media too large"));
        }
        let bytes = STANDARD
            .decode(encoded.as_bytes())
            .map_err(D::Error::custom)?;
        if bytes.len() > MAX_VISION_MEDIA_BYTES {
            return Err(D::Error::custom("vision media too large"));
        }
        Ok(bytes.into())
    }
}
fn unique_vision_media<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<EntityId, VisionMedia>, D::Error> {
    struct UniqueMedia;
    impl<'de> serde::de::Visitor<'de> for UniqueMedia {
        type Value = BTreeMap<EntityId, VisionMedia>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("bounded photos with distinct note IDs")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut result = BTreeMap::new();
            let mut total = 0usize;
            while let Some(id) = map.next_key::<EntityId>()? {
                if result.len() >= MAX_VISION_MEDIA_COUNT || result.contains_key(&id) {
                    return Err(serde::de::Error::custom(
                        "too many or duplicate vision media",
                    ));
                }
                let item: VisionMedia = map.next_value()?;
                total = total.saturating_add(item.bytes.len());
                if !item.valid() || total > MAX_VISION_MEDIA_TOTAL_BYTES {
                    return Err(serde::de::Error::custom(
                        "invalid or oversized vision media",
                    ));
                }
                result.insert(id, item);
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(UniqueMedia)
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisionLayout {
    pub positions: BTreeMap<EntityId, CanvasPoint>,
    pub links: Vec<VisionLink>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_notes: BTreeMap<EntityId, EntityId>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_vision_media"
    )]
    pub media: BTreeMap<EntityId, VisionMedia>,
}
impl VisionLayout {
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
            && self.links.is_empty()
            && self.source_notes.is_empty()
            && self.media.is_empty()
    }
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        let note = |id| matches!(file.record(id), Some(Artifact::Note { .. }));
        let mut unique = std::collections::BTreeSet::new();
        self.media.len() <= MAX_VISION_MEDIA_COUNT
            && self
                .media
                .values()
                .fold(0usize, |sum, m| sum.saturating_add(m.bytes.len()))
                <= MAX_VISION_MEDIA_TOTAL_BYTES
            && self
                .media
                .iter()
                .all(|(&id, media)| note(id) && media.valid())
            && self.source_notes.iter().all(|(&source, &n)| {
                matches!(file.record(source), Some(Artifact::SourceLayer { .. })) && note(n)
            })
            && self.positions.iter().all(|(&id, p)| {
                p.valid()
                    && matches!(
                        file.record(id),
                        Some(Artifact::Note { .. } | Artifact::Sheet { .. })
                    )
            })
            && self
                .links
                .iter()
                .all(|l| l.from != l.to && note(l.from) && note(l.to) && unique.insert(*l))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConceptKind {
    Tree,
    Shrub,
    PlantingMass,
}
/// A design intention, not a half-populated nursery/model specification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptSymbol {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<crate::planting::GeneratedOrigin>,
    pub kind: ConceptKind,
    pub label: String,
    pub position: Point2,
    pub diameter_m: f64,
    pub note: Option<EntityId>,
}
impl ConceptSymbol {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        self.generation.as_ref().is_none_or(|g| g.valid(file))
            && self.position.finite()
            && positive(self.diameter_m)
            && !self.label.trim().is_empty()
            && self
                .note
                .is_none_or(|id| matches!(file.record(id), Some(Artifact::Note { .. })))
    }
}
/// A separate designed planting instance. Several can intentionally reference the same symbol.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailedPlant {
    pub source_concept: EntityId,
    pub position: Point2,
    pub species: String,
    pub cultivar: Option<String>,
    pub model_key: String,
    pub planting_height_m: f64,
    pub planting_crown_m: f64,
    pub mature_height_m: f64,
    pub mature_crown_m: f64,
    pub growth_years: u16,
    pub specification: String,
    pub associated_material: Option<String>,
}
impl DetailedPlant {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        matches!(
            file.record(self.source_concept),
            Some(Artifact::Symbol { .. })
        ) && self.position.finite()
            && !self.species.trim().is_empty()
            && !self.model_key.trim().is_empty()
            && !self.specification.trim().is_empty()
            && self.cultivar.as_ref().is_none_or(|s| !s.trim().is_empty())
            && self
                .associated_material
                .as_ref()
                .is_none_or(|s| !s.trim().is_empty())
            && positive(self.planting_height_m)
            && positive(self.planting_crown_m)
            && positive(self.mature_height_m)
            && positive(self.mature_crown_m)
            && self.mature_height_m >= self.planting_height_m
            && self.mature_crown_m >= self.planting_crown_m
            && (1..=500).contains(&self.growth_years)
    }
}
/// Functional intent augments a conceptual surface without creating another geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneKind {
    Activity,
    Recreation,
    Circulation,
    Planting,
    Service,
    Mixed,
    Custom,
}
pub const MAX_ZONE_IDEAS: usize = 64;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionalZone {
    pub kind: ZoneKind,
    pub name: String,
    pub description: String,
    pub idea_ids: Vec<EntityId>,
}
impl FunctionalZone {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        !self.name.trim().is_empty()
            && self.name.len() <= 1024
            && self.description.len() <= 16_384
            && self.idea_ids.len() <= MAX_ZONE_IDEAS
            && self.idea_ids.iter().all(|&id| {
                seen.insert(id) && matches!(file.record(id), Some(Artifact::Note { .. }))
            })
    }
}
/// A conceptual sketch surface. Its exact source polygon is a stable geometry ID.

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptSurface {
    pub boundary: EntityId,
    pub label: String,
    pub note: Option<EntityId>,
    pub tint: [u8; 3],
    pub texture_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub functional: Option<FunctionalZone>,
}
impl ConceptSurface {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        file.polygon(self.boundary) && self.valid_fields(file)
    }
    pub(super) fn valid_fields(&self, file: &ProjectFile) -> bool {
        !self.label.trim().is_empty()
            && self.functional.as_ref().is_none_or(|zone| zone.valid(file))
            && self
                .note
                .is_none_or(|id| matches!(file.record(id), Some(Artifact::Note { .. })))
            && self
                .texture_ref
                .as_ref()
                .is_none_or(|s| !s.trim().is_empty())
    }
}
/// A drawing gesture becomes a polygon and its conceptual surface record in one undoable command.
#[derive(Clone, Debug)]
pub struct SurfaceDraft {
    pub vertices: Vec<Point2>,
    pub label: String,
    pub note: Option<EntityId>,
    pub tint: [u8; 3],
    pub texture_ref: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PavingKind {
    UnitPaving,
    Slab,
    LooseAggregate,
    Deck,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssemblyLayer {
    pub material: String,
    pub thickness_mm: f64,
}
/// A detailed construction object owns a different outline; the sketch is not overwritten.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailedPaving {
    pub source_surface: EntityId,
    pub boundary: EntityId,
    pub kind: PavingKind,
    pub material: String,
    pub format_mm: [f64; 2],
    pub pattern: String,
    pub thickness_mm: f64,
    pub layers: Vec<AssemblyLayer>,
    pub specification: String,
}
impl DetailedPaving {
    pub(super) fn valid(&self, file: &ProjectFile) -> bool {
        file.polygon(self.boundary) && self.valid_fields(file)
    }
    pub(super) fn valid_fields(&self, file: &ProjectFile) -> bool {
        matches!(file.record(self.source_surface),Some(Artifact::Surface{surface}) if surface.boundary!=self.boundary)
            && !self.material.trim().is_empty()
            && !self.pattern.trim().is_empty()
            && !self.specification.trim().is_empty()
            && self.format_mm.into_iter().all(positive)
            && positive(self.thickness_mm)
            // Schema19 may explicitly describe a finish-only assembly.
            // Older wire formats retain their original nonempty-base rule.
            && (!self.layers.is_empty() || file.detail_v1.is_some())
            && self
                .layers
                .iter()
                .all(|l| !l.material.trim().is_empty() && positive(l.thickness_mm))
    }
}
/// Explicit detailing copies a source outline to a new geometry ID, with design assumptions.
#[derive(Clone, Debug)]
pub struct PavingDraft {
    pub source_surface: EntityId,
    pub kind: PavingKind,
    pub material: String,
    pub format_mm: [f64; 2],
    pub pattern: String,
    pub thickness_mm: f64,
    pub layers: Vec<AssemblyLayer>,
    pub specification: String,
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        Project::new(
            Crs::Local {
                name: "garden".into(),
            },
            Point2::default(),
        )
        .unwrap()
    }
    fn add(p: &mut Project, item: Artifact) -> EntityId {
        p.execute(Command::Append(item)).unwrap().id
    }
    fn note(p: &mut Project, text: &str) -> EntityId {
        add(p, Artifact::Note { text: text.into() })
    }
    fn polygon(x: f64) -> Shape {
        Shape::Polygon {
            vertices: vec![
                Point2::new(x, 0.),
                Point2::new(x + 10., 0.),
                Point2::new(x + 10., 10.),
                Point2::new(x, 10.),
            ],
        }
    }
    fn png() -> Vec<u8> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        // Original 2x2 RGB PNG generated as a tiny deterministic fixture.
        STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGM0rfBnYGBgYmBgYGBgAAAL4AEAhT8aywAAAABJRU5ErkJggg==").unwrap()
    }
    fn zone(ideas: Vec<EntityId>) -> FunctionalZone {
        FunctionalZone {
            kind: ZoneKind::Recreation,
            name: "Тихий сад".into(),
            description: "Скамьи и тень".into(),
            idea_ids: ideas,
        }
    }
    #[test]
    fn functional_zone_associations_and_history_keep_geometry_and_primary() {
        let mut p = project();
        let a = note(&mut p, "Primary");
        let b = note(&mut p, "Secondary");
        let c = note(&mut p, "Another idea");
        let vertices = match polygon(0.) {
            Shape::Polygon { vertices } => vertices,
            _ => unreachable!(),
        };
        p.execute(Command::CreateConceptSurface(SurfaceDraft {
            vertices: vertices.clone(),
            label: "Outline".into(),
            note: Some(a),
            tint: [1, 2, 3],
            texture_ref: None,
        }))
        .unwrap();
        let id = p.records().last().unwrap().0;
        p.execute(Command::CreateConceptSurface(SurfaceDraft {
            vertices,
            label: "Second outline".into(),
            note: None,
            tint: [3, 2, 1],
            texture_ref: None,
        }))
        .unwrap();
        let other = p.records().last().unwrap().0;
        let old = p.to_json().unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&old).unwrap()["schema_version"],
            6
        );
        assert_eq!(Project::from_json(&old).unwrap().to_json().unwrap(), old);
        assert_eq!(p.zones_for_idea(a), vec![id]);
        let original = p.record(id).unwrap().clone();
        p.set_functional_zone(id, Some(zone(vec![a, b]))).unwrap();
        let first = p.to_json().unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&first).unwrap()["schema_version"],
            15
        );
        assert_eq!(p.zones_for_idea(a), vec![id]); // primary + secondary, no duplicate
        assert_eq!(p.zones_for_idea(b), vec![id]);
        assert!(
            Project::from_json(&first.replace("\"schema_version\": 15", "\"schema_version\": 14"))
                .is_err()
        );
        assert_eq!(
            Project::from_json(&first).unwrap().to_json().unwrap(),
            first
        );
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), old);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), first);
        p.set_zone_idea(other, b, true).unwrap();
        assert_eq!(p.zones_for_idea(b), vec![id, other]);
        let rev = p.revision();
        p.set_zone_idea(other, b, true).unwrap();
        assert_eq!(p.revision(), rev);
        assert!(p.set_functional_zone(id, Some(zone(vec![a, a]))).is_err());
        assert!(p.set_functional_zone(id, Some(zone(vec![99999]))).is_err());
        assert!(p.set_functional_zone(id, Some(zone(vec![other]))).is_err());
        assert!(p.set_zone_idea(id, other, true).is_err());
        assert_eq!(p.revision(), rev);
        p.set_zone_idea(id, a, false).unwrap();
        assert_eq!(p.zones_for_idea(a), vec![id]);
        p.set_zone_idea(id, c, true).unwrap();
        assert_eq!(p.zones_for_idea(c), vec![id]);
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        p.set_functional_zone(id, None).unwrap();
        assert_eq!(p.record(id), Some(&original));
        assert_eq!(p.zones_for_idea(b), vec![other]);
        assert_eq!(p.zones_for_idea(a), vec![id]);
        p.set_functional_zone(other, None).unwrap();
        assert_eq!(p.to_json().unwrap(), old);
    }
    #[test]
    fn photo_bytes_and_album_reference_roundtrip_and_reject_invalid() {
        let mut p = project();
        let a = note(&mut p, "Photo idea");
        let b = note(&mut p, "Another idea");
        let sheet = add(
            &mut p,
            Artifact::Sheet {
                note: a,
                title: "Album".into(),
            },
        );
        let mut layout = VisionLayout::default();
        layout.positions.insert(a, CanvasPoint::new(1., 2.));
        layout.links.push(VisionLink { from: a, to: b });
        p.execute(Command::SetVision(Box::new(layout.clone())))
            .unwrap();
        let old = p.to_json().unwrap();
        let bytes = png();
        let media = VisionMedia::new("Идея.png".into(), bytes.clone()).unwrap();
        assert_eq!(media.mime, VisionMediaMime::Png);
        p.set_vision_media(a, Some(media.clone())).unwrap();
        let saved = p.to_json().unwrap();
        let parsed = Project::from_json(&saved).unwrap();
        assert_eq!(parsed.to_json().unwrap(), saved);
        assert_eq!(parsed.vision().media[&a].bytes.as_ref(), bytes.as_slice());
        assert!(std::sync::Arc::ptr_eq(
            &p.vision().media[&a].bytes,
            &p.vision().clone().media[&a].bytes
        ));
        assert_eq!(parsed.vision().media[&a].source_basename, "Идея.png");
        assert_eq!(parsed.vision().positions, layout.positions);
        assert_eq!(parsed.vision().links, layout.links);
        assert_eq!(parsed.record(sheet), p.record(sheet));
        let mut wire = serde_json::from_str::<serde_json::Value>(&saved).unwrap();
        assert_eq!(wire["schema_version"], 15);
        assert!(wire["vision"]["media"][a.to_string()]["bytes"].is_string());
        wire["schema_version"] = 14.into();
        assert!(Project::from_json(&wire.to_string()).is_err());
        wire["schema_version"] = 15.into();
        wire["vision"]["media"][a.to_string()]["bytes"] = "!!!".into();
        assert!(Project::from_json(&wire.to_string()).is_err());
        let duplicate_value = serde_json::to_string(&media).unwrap();
        let needle = "\"media\": {";
        let duplicate = saved.replacen(needle, &format!("{needle}\"{a}\":{duplicate_value},"), 1);
        assert_ne!(duplicate, saved);
        assert!(Project::from_json(&duplicate).is_err());
        let rev = p.revision();
        assert!(p.set_vision_media(sheet, Some(media.clone())).is_err());
        assert!(p.set_vision_media(99999, Some(media.clone())).is_err());
        let mut wrong = media.clone();
        wrong.mime = VisionMediaMime::Jpeg;
        assert!(p.set_vision_media(a, Some(wrong)).is_err());
        assert!(VisionMedia::new("../photo.png".into(), bytes.clone()).is_err());
        assert!(VisionMedia::new("C:\\photo.png".into(), bytes.clone()).is_err());
        assert!(VisionMedia::new("photo.png".into(), b"fake image".to_vec()).is_err());
        assert!(VisionMedia::new("photo.png".into(), vec![0; MAX_VISION_MEDIA_BYTES + 1]).is_err());
        assert_eq!(p.revision(), rev);
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), old);
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
        // Encoded original 1x1 grayscale JPEG, no transcoding on replacement.
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let jpeg = STANDARD.decode("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA/8QAFAABAAAAAAAAAAAAAAAAAAAAB//EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8ANn//2Q==").unwrap();
        let replacement = VisionMedia::new("Another.jpg".into(), jpeg.clone()).unwrap();
        assert_eq!(replacement.mime, VisionMediaMime::Jpeg);
        p.set_vision_media(a, Some(replacement)).unwrap();
        assert_eq!(
            Project::from_json(&p.to_json().unwrap())
                .unwrap()
                .vision()
                .media[&a]
                .bytes
                .as_ref(),
            jpeg.as_slice()
        );
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
        p.set_vision_media(a, None).unwrap();
        assert_eq!(p.to_json().unwrap(), old);
    }
    #[test]
    fn photo_aggregate_and_count_limits_are_enforced_before_installing() {
        let mut p = project();
        let a = note(&mut p, "A");
        let mut layout = VisionLayout::default();
        let mut bytes = png();
        bytes.resize(MAX_VISION_MEDIA_BYTES, 0);
        let large = VisionMedia::new("bounded.png".into(), bytes).unwrap();
        for _ in 0..5 {
            let id = note(&mut p, "Media budget fixture");
            layout.media.insert(id, large.clone());
        }
        let rev = p.revision();
        assert!(p.execute(Command::SetVision(Box::new(layout))).is_err());
        assert_eq!(p.revision(), rev);
        let mut layout = VisionLayout::default();
        for _ in 0..=MAX_VISION_MEDIA_COUNT {
            let id = note(&mut p, "Media count fixture");
            layout
                .media
                .insert(id, VisionMedia::new("p.png".into(), png()).unwrap());
        }
        assert!(p.execute(Command::SetVision(Box::new(layout))).is_err());
        assert!(p.vision().media.is_empty());
        assert!(p.set_vision_media(a, Some(large)).is_ok());
    }
    #[test]
    fn layout_and_text_preserve_identity_history_and_legacy() {
        let mut p = project();
        let a = note(&mut p, "Shade");
        let b = note(&mut p, "Rain");
        let old = p.to_json().unwrap();
        assert!(old.contains("\"schema_version\": 5"));
        assert_eq!(Project::from_json(&old).unwrap().to_json().unwrap(), old);
        let mut layout = VisionLayout::default();
        layout.positions.insert(a, CanvasPoint::new(40., 90.));
        layout.positions.insert(b, CanvasPoint::new(330., 180.));
        layout.links.push(VisionLink { from: a, to: b });
        p.execute(Command::SetVision(Box::new(layout.clone())))
            .unwrap();
        p.execute(Command::ReplaceRecord {
            id: a,
            item: Artifact::Note {
                text: "Shade\nAt noon".into(),
            },
        })
        .unwrap();
        let saved = p.to_json().unwrap();
        assert!(saved.contains("\"schema_version\": 6"));
        let q = Project::from_json(&saved).unwrap();
        assert_eq!(q.vision(), &layout);
        assert_eq!(q.record(a), p.record(a));
        assert!(
            Project::from_json(&saved.replace("\"schema_version\": 6", "\"schema_version\": 5"))
                .is_err()
        );
        let rev = p.revision();
        let mut invalid = layout.clone();
        invalid.links.push(VisionLink { from: a, to: a });
        assert!(p.execute(Command::SetVision(Box::new(invalid))).is_err());
        let mut invalid = layout.clone();
        invalid.positions.insert(a, CanvasPoint::new(f64::NAN, 0.));
        assert!(p.execute(Command::SetVision(Box::new(invalid))).is_err());
        assert_eq!(p.revision(), rev);
        p.undo().unwrap();
        assert_eq!(
            p.record(a),
            Some(&Artifact::Note {
                text: "Shade".into()
            })
        );
        assert_eq!(p.vision(), &layout);
        p.undo().unwrap();
        assert_eq!(p.to_json().unwrap(), old);
        p.redo().unwrap();
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
    }
    fn detailed(source: EntityId, position: Point2) -> DetailedPlant {
        DetailedPlant {
            source_concept: source,
            position,
            species: "Betula pendula".into(),
            cultivar: None,
            model_key: "grove/birch/procedural".into(),
            planting_height_m: 2.5,
            planting_crown_m: 1.2,
            mature_height_m: 12.,
            mature_crown_m: 5.,
            growth_years: 15,
            specification: "Editable design placeholder".into(),
            associated_material: Some("Mulch".into()),
        }
    }
    #[test]
    fn explicit_plant_instances_keep_source_and_independent_geometry() {
        let mut p = project();
        let idea = note(&mut p, "Grove");
        let concept = add(
            &mut p,
            Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind: ConceptKind::Tree,
                    label: "Accent tree".into(),
                    position: Point2::new(10., 10.),
                    diameter_m: 5.,
                    note: Some(idea),
                },
            },
        );
        let initial = p.record(concept).cloned().unwrap();
        assert!(
            p.records()
                .iter()
                .all(|(_, a)| !matches!(a, Artifact::Plant { .. }))
        );
        let a = add(
            &mut p,
            Artifact::Plant {
                plant: detailed(concept, Point2::new(10., 10.)),
            },
        );
        let b = add(
            &mut p,
            Artifact::Plant {
                plant: detailed(concept, Point2::new(16., 10.)),
            },
        );
        assert_ne!(a, b);
        let moved = detailed(concept, Point2::new(18., 12.));
        p.execute(Command::ReplaceRecord {
            id: b,
            item: Artifact::Plant {
                plant: moved.clone(),
            },
        })
        .unwrap();
        assert_eq!(p.record(concept), Some(&initial));
        assert_eq!(
            p.record(a),
            Some(&Artifact::Plant {
                plant: detailed(concept, Point2::new(10., 10.))
            })
        );
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        let rev = p.revision();
        let mut bad = moved.clone();
        bad.mature_height_m = 0.;
        assert!(
            p.execute(Command::ReplaceRecord {
                id: b,
                item: Artifact::Plant { plant: bad }
            })
            .is_err()
        );
        assert!(
            p.execute(Command::Append(Artifact::Plant {
                plant: detailed(idea, Point2::default())
            }))
            .is_err()
        );
        assert_eq!(p.revision(), rev);
        p.undo().unwrap();
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
    }
    #[test]
    fn surfaces_keep_distinct_source_and_construction_outlines() {
        let mut p = project();
        let source_shape = p.execute(Command::Add(polygon(0.))).unwrap().id;
        let surface = add(
            &mut p,
            Artifact::Surface {
                surface: ConceptSurface {
                    boundary: source_shape,
                    label: "Terrace sketch".into(),
                    note: None,
                    tint: [190, 160, 110],
                    texture_ref: None,
                    functional: None,
                },
            },
        );
        let detail_shape = p.execute(Command::Add(polygon(0.))).unwrap().id;
        let paving = DetailedPaving {
            source_surface: surface,
            boundary: detail_shape,
            kind: PavingKind::UnitPaving,
            material: "Stone".into(),
            format_mm: [200., 100.],
            pattern: "Running bond".into(),
            thickness_mm: 60.,
            layers: vec![
                AssemblyLayer {
                    material: "Bedding".into(),
                    thickness_mm: 30.,
                },
                AssemblyLayer {
                    material: "Base".into(),
                    thickness_mm: 150.,
                },
            ],
            specification: "Design assumptions, verify structure".into(),
        };
        let id = add(
            &mut p,
            Artifact::Paving {
                paving: paving.clone(),
            },
        );
        let rev = p.revision();
        let mut bad = paving.clone();
        bad.boundary = source_shape;
        assert!(
            p.execute(Command::Append(Artifact::Paving { paving: bad }))
                .is_err()
        );
        assert!(
            p.execute(Command::Replace {
                id: source_shape,
                shape: Shape::Point {
                    at: Point2::default()
                }
            })
            .is_err()
        );
        assert!(p.execute(Command::Delete(detail_shape)).is_err());
        assert_eq!(p.revision(), rev);
        let source = p.get(source_shape).cloned();
        p.execute(Command::Transform {
            id: detail_shape,
            transform: Similarity2::translation(1., 0.),
        })
        .unwrap();
        assert_eq!(p.get(source_shape).cloned(), source);
        assert_eq!(p.record(id), Some(&Artifact::Paving { paving }));
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
    }
    #[test]
    fn direct_surface_and_detail_are_each_one_undo() {
        let mut p = project();
        let Shape::Polygon { vertices } = polygon(0.) else {
            unreachable!()
        };
        let delta = p
            .execute(Command::CreateConceptSurface(SurfaceDraft {
                vertices,
                label: "Walk".into(),
                note: None,
                tint: [170, 155, 130],
                texture_ref: None,
            }))
            .unwrap();
        let contour = delta.id;
        let id = p.records()[0].0;
        let source = p.get(contour).cloned().unwrap();
        let before = p.to_json().unwrap();
        let detail = p
            .execute(Command::CreateDetailedPaving(PavingDraft {
                source_surface: id,
                kind: PavingKind::UnitPaving,
                material: "Stone".into(),
                format_mm: [200., 100.],
                pattern: "Running bond".into(),
                thickness_mm: 60.,
                layers: vec![AssemblyLayer {
                    material: "Bedding".into(),
                    thickness_mm: 30.,
                }],
                specification: "Illustrative specification".into(),
            }))
            .unwrap();
        assert_ne!(detail.id, contour);
        assert_eq!(p.get(detail.id), Some(&source));
        p.undo().unwrap();
        assert_eq!(p.records().len(), 1);
        assert!(p.get(detail.id).is_none());
        assert_eq!(p.get(contour), Some(&source));
        p.redo().unwrap();
        assert_eq!(p.get(detail.id), Some(&source));
        p.undo().unwrap();
        p.undo().unwrap();
        assert!(p.records().is_empty());
        assert_eq!(p.entities().count(), 0);
        assert!(!before.is_empty());
    }
}
