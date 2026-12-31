//! Explicit DWG-to-site derivation. Source bytes and topology remain references;
//! design geometry is separately authored in a single undoable transaction.
use crate::{
    Artifact, Command, Delta, EntityId, Project, ProjectError, SourceLayer,
    dwg::{DwgPath, DwgSource},
    site::SiteSettings,
};
use geometry::{Point2, Shape};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use terrain::{Sample, TerrainSource};
use vegetation::{PlantKind, ScatterSettings};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerRole {
    #[default]
    Reference,
    Boundary,
    Buildings,
    Utilities,
    SurveyPoints,
    Breaklines,
    Ignore,
}
impl LayerRole {
    pub fn all() -> [Self; 7] {
        [
            Self::Reference,
            Self::Boundary,
            Self::Buildings,
            Self::Utilities,
            Self::SurveyPoints,
            Self::Breaklines,
            Self::Ignore,
        ]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Reference => "Подложка",
            Self::Boundary => "Граница",
            Self::Buildings => "Здания",
            Self::Utilities => "Сети",
            Self::SurveyPoints => "Отметки XYZ",
            Self::Breaklines => "Линии 3D",
            Self::Ignore => "Исключить",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerRule {
    pub visible: bool,
    pub role: LayerRole,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DwgSetup {
    pub rules: BTreeMap<String, LayerRule>,
    /// Manual rigid transform on the already unit-normalized metric drawing.
    pub rotation_deg: f64,
    pub offset: Point2,
    pub elevation_offset_m: f64,
}
impl DwgSetup {
    pub fn for_dwg(dwg: &DwgSource) -> Self {
        Self {
            rules: dwg
                .layers
                .iter()
                .map(|l| {
                    (
                        l.name.clone(),
                        LayerRule {
                            visible: !l.off && !l.frozen,
                            role: LayerRole::Reference,
                        },
                    )
                })
                .collect(),
            ..Self::default()
        }
    }
    pub fn validate(&self, dwg: &DwgSource) -> Result<(), String> {
        let names = dwg
            .layers
            .iter()
            .map(|l| l.name.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        if !self.rotation_deg.is_finite()
            || self.rotation_deg.abs() > 360.
            || !self.offset.finite()
            || self.offset.x.abs() > 1e12
            || self.offset.y.abs() > 1e12
            || self.elevation_offset_m.abs() > 1e9
            || !self.elevation_offset_m.is_finite()
            || self.rules.keys().any(|name| !names.contains(name.as_str()))
        {
            return Err("Неверные слои или параметры совмещения DWG".into());
        }
        Ok(())
    }
    pub fn rule(&self, name: &str) -> LayerRule {
        self.rules.get(name).cloned().unwrap_or(LayerRule {
            visible: true,
            role: LayerRole::Reference,
        })
    }
    pub fn visible(&self, name: &str) -> bool {
        let rule = self.rule(name);
        rule.visible && rule.role != LayerRole::Ignore
    }
    pub fn align_xy(&self, point: Point2) -> Point2 {
        let (s, c) = self.rotation_deg.to_radians().sin_cos();
        Point2::new(
            c * point.x - s * point.y + self.offset.x,
            s * point.x + c * point.y + self.offset.y,
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceKey {
    pub handle: u64,
    pub insert_handles: Vec<u64>,
}
impl SourceKey {
    fn new(path: &DwgPath) -> Result<Self, String> {
        Ok(Self {
            handle: path
                .handle
                .ok_or("В старом DWG нет идентификаторов. Импортируйте файл повторно.")?,
            insert_handles: path.insert_handles.clone(),
        })
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VertexRef {
    pub entity: SourceKey,
    pub vertex: usize,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Survey {
    pub source: EntityId,
    pub setup: DwgSetup,
    pub boundary_source: SourceKey,
    pub original_boundary: Vec<Point2>,
    pub original: TerrainSource,
    pub sample_sources: Vec<Vec<VertexRef>>,
    pub breakline_sources: Vec<SourceKey>,
}

fn read_layer(p: &Project, source: EntityId) -> Result<&SourceLayer, String> {
    match p.record(source) {
        Some(Artifact::SourceLayer { layer })
            if layer.native_dwg.is_some() && layer.overlays(p.crs()) =>
        {
            Ok(layer)
        }
        _ => Err("Выберите DWG, объявленный в координатах проекта".into()),
    }
}
impl Survey {
    pub fn derive(source: EntityId, dwg: &DwgSource, setup: &DwgSetup) -> Result<Self, String> {
        setup.validate(dwg)?;
        let mut boundary = None;
        let mut samples: Vec<Sample> = vec![];
        let mut refs: Vec<Vec<VertexRef>> = vec![];
        let mut indexed = BTreeMap::<(u64, u64), usize>::new();
        let mut breaklines = vec![];
        let mut breakline_sources = vec![];
        let key = |n: f64| if n == 0. { 0 } else { n.to_bits() };
        for path in &dwg.paths {
            if path.hidden || !setup.visible(&path.effective_layer) {
                continue;
            }
            let role = setup.rule(&path.effective_layer).role;
            if role == LayerRole::Boundary {
                if !path.geometry.closed || boundary.is_some() {
                    return Err("Для участка назначьте ровно один замкнутый контур границы".into());
                }
                let points = path
                    .geometry
                    .points
                    .iter()
                    .map(|&p| setup.align_xy(p))
                    .collect::<Vec<_>>();
                Shape::Polygon {
                    vertices: points.clone(),
                }
                .validate()
                .map_err(|_| "Неверная граница участка")?;
                boundary = Some((SourceKey::new(path)?, points));
            } else if matches!(role, LayerRole::SurveyPoints | LayerRole::Breaklines) {
                let z = path.survey_z.as_ref().ok_or(
                    "Слой рельефа содержит 2D геометрию: нужны POINT с XYZ или 3D POLYLINE",
                )?;
                if (role == LayerRole::SurveyPoints && z.len() != 1)
                    || (role == LayerRole::Breaklines && z.len() < 2)
                {
                    return Err("Отметки должны быть POINT, линии рельефа — 3D POLYLINE".into());
                }
                let handle = SourceKey::new(path)?;
                let mut indices = vec![];
                for (vertex, (&xy, &height)) in path.geometry.points.iter().zip(z).enumerate() {
                    let at = setup.align_xy(xy);
                    let elevation = height + setup.elevation_offset_m;
                    if !at.finite() || !elevation.is_finite() {
                        return Err("Неверные координаты рельефа".into());
                    }
                    let k = (key(at.x), key(at.y));
                    let reference = VertexRef {
                        entity: handle.clone(),
                        vertex,
                    };
                    let i = if let Some(&i) = indexed.get(&k) {
                        if (samples[i].elevation - elevation).abs() > 1e-8 {
                            return Err("Одинаковые XY имеют разные отметки Z".into());
                        }
                        refs[i].push(reference);
                        i
                    } else {
                        let i = samples.len();
                        if i >= 20_000 {
                            return Err(
                                "Слишком много отметок для одного участка: предел 20 000".into()
                            );
                        }
                        samples.push(Sample { at, elevation });
                        refs.push(vec![reference]);
                        indexed.insert(k, i);
                        i
                    };
                    indices.push(i);
                }
                if role == LayerRole::Breaklines {
                    if path.geometry.closed {
                        indices.push(indices[0]);
                    }
                    breaklines.push(indices);
                    breakline_sources.push(handle);
                }
            }
        }
        let (boundary_source, original_boundary) =
            boundary.ok_or("Назначьте замкнутую границу участка")?;
        let original = TerrainSource {
            samples,
            breaklines,
        };
        let tin = original.build().map_err(|e| {
            use terrain::TerrainError::*;
            let reason = match e {
                TooFewSamples => "недостаточно отметок",
                NonFinite => "недопустимые координаты",
                Duplicate => "повторяющиеся точки",
                InvalidBreakline => "неверная структурная линия",
                CrossingBreakline => "пересекающиеся структурные линии",
                Triangulation => "не удалось построить триангуляцию",
                Degenerate => "отметки не образуют поверхность",
                InvalidSample => "неверная отметка",
                InvalidPath => "неверная линия",
                OutsideSurface => "за пределами поверхности",
                TooManySections => "слишком много участков линии",
            };
            format!("Невозможно построить рельеф: {reason}")
        })?;
        if original_boundary.iter().any(|&p| tin.sample(p).is_none()) {
            return Err("Отметки не покрывают выбранную границу участка".into());
        }
        Ok(Self {
            source,
            setup: setup.clone(),
            boundary_source,
            original_boundary,
            original,
            sample_sources: refs,
            breakline_sources,
        })
    }
    pub fn validate(&self, p: &Project) -> Result<(), String> {
        let layer = read_layer(p, self.source)?;
        let reconstructed =
            Self::derive(self.source, layer.native_dwg.as_ref().unwrap(), &self.setup)?;
        if *self != reconstructed {
            return Err("Исходный рельеф или происхождение изменены".into());
        }
        Ok(())
    }
}
fn scatter(kind: PlantKind, spacing: f64) -> ScatterSettings {
    ScatterSettings {
        seed: 42,
        kind,
        spacing,
        density: 0.,
        max_slope: 45.,
        patches: vec![],
    }
}
impl Project {
    pub fn source_album(&mut self, source: EntityId) -> Result<EntityId, ProjectError> {
        if let Some(&note) = self.vision().source_notes.get(&source) {
            return Ok(note);
        }
        let Some(Artifact::SourceLayer { layer }) = self.record(source) else {
            return Err(ProjectError::Missing(source));
        };
        let note = self.file.next_id;
        let mut layout = self.vision().clone();
        layout.source_notes.insert(source, note);
        let title = format!("Подложка: {}", layer.name);
        let text = format!(
            "{title}\nИсходный {} · ссылка на сохранённые данные",
            layer.format()
        );
        self.execute(Command::Batch(vec![
            Command::Append(Artifact::Note { text }),
            Command::Append(Artifact::Sheet { note, title }),
            Command::SetVision(Box::new(layout)),
        ]))?;
        Ok(note)
    }
    /// Explicitly derive a new authored site. Does not overwrite an existing design.
    pub fn create_survey_site(&mut self, source: EntityId) -> Result<Delta, ProjectError> {
        if self.site().is_some() {
            return Err(ProjectError::InvalidSite(
                "В проекте уже есть участок".into(),
            ));
        }
        let layer = read_layer(self, source).map_err(ProjectError::InvalidSite)?;
        let setup = layer
            .dwg_setup
            .as_ref()
            .ok_or_else(|| ProjectError::InvalidSite("Назначьте роли слоёв и совмещение".into()))?;
        let survey = Survey::derive(source, layer.native_dwg.as_ref().unwrap(), setup)
            .map_err(ProjectError::InvalidSite)?;
        let boundary = self.file.next_id;
        let shape = Shape::Polygon {
            vertices: survey.original_boundary.clone(),
        };
        let origin = survey.original_boundary[0];
        let site = SiteSettings {
            terrain: survey.original.clone(),
            survey: Some(survey),
            boundary,
            paths: vec![],
            trees: scatter(PlantKind::Tree, 3.),
            grass: scatter(PlantKind::Grass, 0.8),
            graph: None,
            import: None,
        };
        self.execute(Command::Batch(vec![
            Command::Reframe(origin),
            Command::Add(shape),
            Command::SetSite(Some(Box::new(site))),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Crs, SourceKind, dwg::surveyed_dwg};
    fn project_and_source() -> (Project, EntityId, Vec<u8>) {
        let crs = Crs::Local {
            name: "Survey metres".into(),
        };
        let mut p = Project::new(crs.clone(), Point2::default()).unwrap();
        let data = surveyed_dwg().unwrap();
        assert_eq!(&data[..6], b"AC1032");
        let mut layer =
            SourceLayer::from_dwg("survey.dwg".into(), SourceKind::Boundary, crs, &data, None)
                .unwrap();
        let dwg = layer.native_dwg.as_ref().unwrap();
        let mut setup = DwgSetup::for_dwg(dwg);
        for (name, role) in [
            ("Граница", LayerRole::Boundary),
            ("Отметки", LayerRole::SurveyPoints),
            ("Бровка", LayerRole::Breaklines),
        ] {
            setup.rules.get_mut(name).unwrap().role = role;
        }
        layer.dwg_setup = Some(setup);
        let source = p
            .execute(Command::Append(Artifact::SourceLayer { layer }))
            .unwrap()
            .id;
        (p, source, data)
    }
    #[test]
    fn actual_dwg_survey_transaction_exact_far_origin() {
        let (mut p, source, data) = project_and_source();
        assert!(p.site().is_none());
        let delta = p.create_survey_site(source).unwrap();
        let site = p.site().unwrap();
        assert_eq!(site.boundary, delta.id);
        assert!((p.get(site.boundary).unwrap().shape.area().unwrap() - 900.).abs() < 1e-8);
        let survey = site.survey.as_ref().unwrap();
        assert_eq!(survey.original.breaklines.len(), 1);
        assert_eq!(survey.original.samples.len(), 7);
        assert!(
            survey
                .sample_sources
                .iter()
                .flatten()
                .any(|r| r.entity.insert_handles.len() == 2)
        );
        let Artifact::SourceLayer { layer } = p.record(source).unwrap() else {
            unreachable!()
        };
        let mut conflicting = layer.native_dwg.as_ref().unwrap().as_ref().clone();
        let nested = conflicting
            .paths
            .iter_mut()
            .find(|p| p.insert_handles.len() == 2)
            .unwrap();
        nested.survey_z.as_mut().unwrap()[0] += 1.;
        assert!(Survey::derive(source, &conflicting, &survey.setup).is_err());
        let tin = site.terrain.build().unwrap();
        let sample = tin.sample(Point2::new(500_012.3, 6_000_008.7)).unwrap();
        assert!((sample.elevation - (100. + 0.02 * 12.3 + 0.01 * 8.7)).abs() < 0.001);
        assert!((sample.slope_degrees - 1.281).abs() < 0.001);
        assert_eq!(p.frame().origin, Point2::new(500000., 6000000.));
        let saved = p.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        let Artifact::SourceLayer { layer } = p.record(source).unwrap() else {
            unreachable!()
        };
        assert_eq!(layer.original_bytes().unwrap(), data);
        p.undo().unwrap();
        assert!(p.site().is_none());
        assert_eq!(p.entities().count(), 0);
        assert_eq!(p.frame().origin, Point2::default());
        p.redo().unwrap();
        assert_eq!(p.to_json().unwrap(), saved);
        let axis = vec![
            Point2::new(500000., 6000015.),
            Point2::new(500030., 6000015.),
        ];
        p.add_site_path(axis, 3.).unwrap();
        let geometry = p
            .site()
            .unwrap()
            .geometry(|id| p.get(id).map(|e| &e.shape))
            .unwrap();
        let surface = &geometry.draped_paths[0];
        let outline = surface
            .vertices
            .iter()
            .step_by(2)
            .chain(surface.vertices.iter().skip(1).step_by(2).rev())
            .map(|p| p.at)
            .collect::<Vec<_>>();
        assert!((geometry::polygon_area(&outline).abs() - 90.).abs() < 1e-8);
        for vertex in &surface.vertices {
            assert!(
                (vertex.elevation
                    - (100. + 0.02 * (vertex.at.x - 500000.) + 0.01 * (vertex.at.y - 6000000.)))
                    .abs()
                    < 1e-8
            );
        }
        let original = p.site().unwrap().survey.clone();
        let mut edited = p.site().unwrap().clone();
        edited.terrain = edited.terrain.with_height(0, 100.1).unwrap();
        p.execute(Command::SetSite(Some(Box::new(edited)))).unwrap();
        assert_eq!(p.site().unwrap().survey, original);
        assert!(p.create_survey_site(source).is_err());
    }
    #[test]
    fn rigid_manual_alignment_and_album_are_explicit() {
        let (mut project, id, raw) = project_and_source();
        let Artifact::SourceLayer { layer } = project.record(id).unwrap() else {
            unreachable!()
        };
        let mut setup = layer.dwg_setup.clone().unwrap();
        setup.rotation_deg = 90.;
        setup.offset = Point2::new(6_000_000., -500_000.);
        setup.elevation_offset_m = 2.;
        let derived = Survey::derive(id, layer.native_dwg.as_ref().unwrap(), &setup).unwrap();
        assert!((geometry::polygon_area(&derived.original_boundary).abs() - 900.).abs() < 1e-6);
        let sample = derived
            .original
            .build()
            .unwrap()
            .sample(Point2::new(-8.7, 12.3))
            .unwrap();
        assert!((sample.elevation - (102. + 0.02 * 12.3 + 0.01 * 8.7)).abs() < 0.001);
        let note = project.source_album(id).unwrap();
        assert_eq!(project.vision().source_notes.get(&id), Some(&note));
        let saved = project.to_json().unwrap();
        assert_eq!(
            Project::from_json(&saved).unwrap().to_json().unwrap(),
            saved
        );
        project.undo().unwrap();
        assert!(project.vision().source_notes.is_empty());
        assert_eq!(project.records().len(), 1);
        let Artifact::SourceLayer { layer } = project.record(id).unwrap() else {
            unreachable!()
        };
        assert_eq!(layer.original_bytes().unwrap(), raw);
        project.redo().unwrap();
        assert_eq!(project.to_json().unwrap(), saved);
    }
    #[test]
    fn bad_roles_and_conflicting_z_fail_without_history_or_geometry() {
        let (mut p, source, _) = project_and_source();
        let Artifact::SourceLayer { mut layer } = p.record(source).unwrap().clone() else {
            unreachable!()
        };
        layer
            .dwg_setup
            .as_mut()
            .unwrap()
            .rules
            .get_mut("Отметки")
            .unwrap()
            .role = LayerRole::Breaklines;
        p.execute(Command::ReplaceRecord {
            id: source,
            item: Artifact::SourceLayer { layer },
        })
        .unwrap();
        let before = p.to_json().unwrap();
        let rev = p.revision();
        assert!(p.create_survey_site(source).is_err());
        assert_eq!(p.revision(), rev);
        assert_eq!(p.to_json().unwrap(), before);
        // Reject non-survey 2D vertices rather than inventing elevations.
        let mut dwg =
            crate::dwg::DwgSource::from_bytes(&crate::dwg::demo_dwg().unwrap(), None).unwrap();
        let mut setup = DwgSetup::for_dwg(&dwg);
        setup.rules.get_mut("Граница").unwrap().role = LayerRole::Boundary;
        setup.rules.get_mut("Сети").unwrap().role = LayerRole::SurveyPoints;
        assert!(Survey::derive(source, &dwg, &setup).is_err());
        // Untrusted derived coordinates cannot pass validation with inconsistent Z arrays.
        dwg.paths[0].survey_z = Some(vec![0.]);
        assert!(dwg.validate().is_err());
    }
}
