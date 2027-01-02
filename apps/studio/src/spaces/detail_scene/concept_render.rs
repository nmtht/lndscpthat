//! Schematic Concept-only objects derived from the authoritative document.
//! Surfaces use their exact authored footprint and actual survey datum. The
//! abstract plant symbol is a visual design aid, not a botanical model or
//! a new record. A linked detailed object replaces its source symbol/surface.
use super::{DetailMesh, DetailRay, DrapedFootprint, LAYER, TerrainFrame, ellipse_hit, trunk_hit};
use bevy::{camera::visibility::RenderLayers, math::DVec3, prelude::*};
use geometry::{Point2, Shape};
use project::{Artifact, ConceptKind, EntityId, Project};
use std::collections::{BTreeMap, BTreeSet};

/// Thin render overlay below the native path ribbon (+0.025) and all normal
/// detailed paving. The original polygon and elevation remain unchanged.
pub(super) const SURFACE_HEIGHT: f64 = 0.014;

/// Presentation-only depth priority for authored canonical surfaces. A small
/// nested sketch must remain visible over its coplanar enclosing area. These
/// bounded bands are independent of the document size and never move vertices;
/// generated zones and legacy/noncanonical surfaces use no bias.
pub(super) fn authored_depth_bias(area_m2: f64) -> u8 {
    if !area_m2.is_finite() || area_m2 <= 0. {
        return 0;
    }
    (13. - area_m2.log2()).round().clamp(0., 16.) as u8
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ConceptObject {
    Surface {
        points: Vec<Point2>,
        tint: [u8; 3],
    },
    Symbol {
        kind: ConceptKind,
        position: Point2,
        diameter: f64,
    },
}
impl ConceptObject {
    pub fn points(&self) -> Vec<Point2> {
        match self {
            Self::Surface { points, .. } => points.clone(),
            Self::Symbol { position, .. } => vec![*position],
        }
    }

    pub fn bounds(&self, anchor: Point2, terrain: &TerrainFrame) -> Option<Bounds> {
        match self {
            Self::Surface { points, .. } => {
                DrapedFootprint::from_polygon(points, anchor, terrain).map(Bounds::Surface)
            }
            Self::Symbol {
                kind,
                position,
                diameter,
            } => {
                let base = terrain.position(*position, anchor)?;
                let b = SymbolBounds::new(*kind, base, *diameter)?;
                Some(Bounds::Symbol(b))
            }
        }
    }

    /// Camera framing does not need to triangulate a polygon every time.
    pub fn extent(&self, anchor: Point2, terrain: &TerrainFrame) -> Option<(Vec3, Vec3)> {
        match self {
            Self::Surface { points, .. } => {
                let mut lo = Vec3::splat(f32::INFINITY);
                let mut hi = Vec3::splat(f32::NEG_INFINITY);
                for point in points {
                    let at = terrain.position(*point, anchor)?.as_vec3();
                    lo = lo.min(at);
                    hi = hi.max(at + Vec3::Y * SURFACE_HEIGHT as f32);
                }
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            }
            Self::Symbol {
                kind,
                position,
                diameter,
            } => {
                let base = terrain.position(*position, anchor)?;
                let b = SymbolBounds::new(*kind, base, *diameter)?;
                let r = b.radii.x as f32;
                let at = base.as_vec3();
                Some((
                    at - Vec3::new(r, 0., r),
                    at + Vec3::new(r, (b.center.y + b.radii.y - base.y) as f32, r),
                ))
            }
        }
    }
}
pub(super) fn objects(project: &Project) -> impl Iterator<Item = (EntityId, ConceptObject)> + '_ {
    let linked: BTreeSet<_> = project
        .records()
        .iter()
        .filter_map(|(_, artifact)| match artifact {
            Artifact::Plant { plant } => Some(plant.source_concept),
            Artifact::Paving { paving } => Some(paving.source_surface),
            Artifact::GroundCover { cover } => Some(cover.source_surface),
            _ => None,
        })
        .collect();
    project.records().iter().filter_map(move |(id, artifact)| {
        if linked.contains(id) {
            return None;
        }
        let object = match artifact {
            Artifact::Surface { surface } => match &project.get(surface.boundary)?.shape {
                Shape::Polygon { vertices } => ConceptObject::Surface {
                    points: vertices.clone(),
                    tint: surface.tint,
                },
                _ => return None,
            },
            Artifact::Symbol { symbol } => ConceptObject::Symbol {
                kind: symbol.kind,
                position: symbol.position,
                diameter: symbol.diameter_m,
            },
            _ => return None,
        };
        Some((*id, object))
    })
}

#[derive(Clone, Debug)]
pub(super) enum Bounds {
    Surface(DrapedFootprint),
    /// Native generation uses only the retained canonical top triangles.
    CanonicalSurface(DrapedFootprint),
    Symbol(SymbolBounds),
}
impl Bounds {
    pub fn hit(&self, ray: DetailRay) -> Option<f64> {
        match self {
            Self::Surface(footprint) => footprint.hit(ray, SURFACE_HEIGHT),
            Self::CanonicalSurface(footprint) => footprint.hit_top(ray, SURFACE_HEIGHT),
            Self::Symbol(bounds) => bounds.hit(ray),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SymbolBounds {
    base: DVec3,
    center: DVec3,
    radii: DVec3,
    stem: Option<(f64, f64)>, // radius, height (schematic only)
}
impl SymbolBounds {
    fn new(kind: ConceptKind, base: DVec3, d: f64) -> Option<Self> {
        if !d.is_finite() || d <= 0. {
            return None;
        }
        let (center_y, radius_y, stem) = match kind {
            ConceptKind::Tree => (0.75 * d, 0.5 * d, Some((0.045 * d, 0.75 * d))),
            ConceptKind::Shrub => (0.31 * d, 0.31 * d, None),
            ConceptKind::PlantingMass => (0.13 * d, 0.13 * d, None),
        };
        let center = base + DVec3::Y * center_y;
        let radii = DVec3::new(0.5 * d, radius_y, 0.5 * d);
        // Render only representable, nondegenerate shapes.
        (base.as_vec3().is_finite()
            && center.as_vec3().is_finite()
            && radii.as_vec3().is_finite()
            && radii.as_vec3().min_element() > 0.)
            .then_some(Self {
                base,
                center,
                radii,
                stem,
            })
    }
    fn hit(&self, ray: DetailRay) -> Option<f64> {
        ellipse_hit(ray, self.center, self.radii)
            .into_iter()
            .chain(self.stem.and_then(|(r, h)| trunk_hit(ray, self.base, r, h)))
            .min_by(f64::total_cmp)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Component)]
pub(in crate::spaces) struct ConceptPart {
    pub id: EntityId,
    pub slot: u8,
}
pub(super) fn part_count(object: &ConceptObject) -> usize {
    match object {
        ConceptObject::Symbol {
            kind: ConceptKind::Tree,
            ..
        } => 2,
        _ => 1,
    }
}

/// Shared primitive geometry and authored tint materials. None of these
/// meshes is persisted or treated as an actual licensed/generic species.
#[derive(Default)]
pub(super) struct Library {
    crown: Option<Handle<Mesh>>,
    stem: Option<Handle<Mesh>>,
    stem_material: Option<Handle<StandardMaterial>>,
    crown_materials: BTreeMap<u8, Handle<StandardMaterial>>,
    surface_materials: BTreeMap<([u8; 3], u8), Handle<StandardMaterial>>,
    lighting_preview: bool,
}
impl Library {
    /// Preserve schematic author tints, but let actual optical preview lights
    /// illuminate only these native surface materials. Switching back restores
    /// the original unlit concept presentation; no geometry or author change.
    pub(super) fn set_lighting_preview(
        &mut self,
        enabled: bool,
        materials: &mut Assets<StandardMaterial>,
    ) {
        if self.lighting_preview == enabled {
            return;
        }
        self.lighting_preview = enabled;
        for handle in self.surface_materials.values() {
            if let Some(mut material) = materials.get_mut(handle) {
                material.unlit = !enabled;
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_surface_mesh(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        id: EntityId,
        tint: [u8; 3],
        mesh: Mesh,
        preview: bool,
        depth_bias: u8,
    ) {
        let material = self
            .surface_materials
            .entry((tint, depth_bias))
            .or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color: Color::srgb_u8(tint[0], tint[1], tint[2]),
                    perceptual_roughness: 1.,
                    unlit: !self.lighting_preview,
                    depth_bias: f32::from(depth_bias),
                    ..default()
                })
            })
            .clone();
        let mut entity = commands.spawn((
            Name::new(if preview {
                "Composition preview / exact native zone".into()
            } else {
                format!("Concept surface {id}: schematic authored footprint")
            }),
            DetailMesh,
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            Transform::IDENTITY,
            bevy::light::NotShadowCaster,
            RenderLayers::layer(LAYER),
        ));
        if preview {
            entity.insert(super::composition_preview::PreviewMesh);
        } else {
            entity.insert(ConceptPart { id, slot: 0 });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        id: EntityId,
        object: &ConceptObject,
        bounds: &Bounds,
        depth_bias: u8,
    ) -> bool {
        match (object, bounds) {
            (ConceptObject::Surface { tint, .. }, Bounds::Surface(footprint)) => {
                let Some(mesh) = footprint.mesh(0., SURFACE_HEIGHT, Vec2::ONE, true) else {
                    return false;
                };
                self.spawn_surface_mesh(
                    commands, meshes, materials, id, *tint, mesh, false, depth_bias,
                );
            }
            (ConceptObject::Symbol { kind, .. }, Bounds::Symbol(b)) => {
                let mesh = self
                    .crown
                    .get_or_insert_with(|| {
                        meshes.add(
                            Sphere::new(0.5)
                                .mesh()
                                .ico(1)
                                .expect("schematic symbol mesh"),
                        )
                    })
                    .clone();
                let (key, color) = match kind {
                    ConceptKind::Tree => (0, Color::srgb(0.24, 0.58, 0.31)),
                    ConceptKind::Shrub => (1, Color::srgb(0.44, 0.66, 0.32)),
                    ConceptKind::PlantingMass => (2, Color::srgb(0.52, 0.65, 0.47)),
                };
                let material = self
                    .crown_materials
                    .entry(key)
                    .or_insert_with(|| {
                        materials.add(StandardMaterial {
                            base_color: color,
                            perceptual_roughness: 1.,
                            ..default()
                        })
                    })
                    .clone();
                commands.spawn((
                    Name::new(format!("Concept symbol {id}: schematic crown")),
                    DetailMesh,
                    ConceptPart { id, slot: 0 },
                    Mesh3d(mesh),
                    MeshMaterial3d(material),
                    Transform::from_translation(b.center.as_vec3())
                        .with_scale((b.radii * 2.).as_vec3()),
                    RenderLayers::layer(LAYER),
                ));
                if let Some((r, h)) = b.stem {
                    let mesh = self
                        .stem
                        .get_or_insert_with(|| meshes.add(Cylinder::new(0.5, 1.)))
                        .clone();
                    let material = self
                        .stem_material
                        .get_or_insert_with(|| {
                            materials.add(StandardMaterial {
                                base_color: Color::srgb(0.40, 0.38, 0.34),
                                perceptual_roughness: 1.,
                                ..default()
                            })
                        })
                        .clone();
                    commands.spawn((
                        Name::new(format!("Concept symbol {id}: schematic stem")),
                        DetailMesh,
                        ConceptPart { id, slot: 1 },
                        Mesh3d(mesh),
                        MeshMaterial3d(material),
                        Transform::from_translation((b.base + DVec3::Y * h * 0.5).as_vec3())
                            .with_scale(Vec3::new((2. * r) as f32, h as f32, (2. * r) as f32)),
                        RenderLayers::layer(LAYER),
                    ));
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::polygon_area;
    use project::{Command, ConceptSymbol, Crs, DetailedPlant, SurfaceDraft};
    use std::sync::Arc;
    use terrain::{Sample, TerrainSource};

    #[test]
    fn optical_preview_changes_only_actual_schematic_surface_light_response() {
        let mut materials = Assets::<StandardMaterial>::default();
        let mut library = Library::default();
        let tint = Color::srgb_u8(87, 53, 56);
        let surface = materials.add(StandardMaterial {
            base_color: tint,
            unlit: true,
            depth_bias: 4.,
            ..default()
        });
        let unrelated = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            ..default()
        });
        library
            .surface_materials
            .insert(([87, 53, 56], 4), surface.clone());
        library.stem_material = Some(unrelated.clone());
        library.set_lighting_preview(true, &mut materials);
        let actual = materials.get(&surface).unwrap();
        assert!(!actual.unlit);
        assert_eq!(actual.base_color, tint);
        assert_eq!(actual.depth_bias, 4.);
        assert!(materials.get(&unrelated).unwrap().unlit);
        library.set_lighting_preview(false, &mut materials);
        let actual = materials.get(&surface).unwrap();
        assert!(actual.unlit);
        assert_eq!(actual.base_color, tint);
        assert_eq!(actual.depth_bias, 4.);
    }
    #[test]
    fn exact_tin_surface_and_schematic_symbol_pick() {
        let anchor = Point2::new(500_000., 6_000_000.);
        let points = [(0., 0.), (6., 0.), (6., 2.), (2., 2.), (2., 6.), (0., 6.)]
            .map(|(x, y)| anchor.offset(x, y))
            .to_vec();
        let samples = [
            (0., 0., 100.),
            (8., 0., 104.),
            (8., 8., 100.),
            (0., 8., 96.),
        ]
        .map(|(x, y, elevation)| Sample {
            at: anchor.offset(x, y),
            elevation,
        })
        .to_vec();
        let tin = TerrainSource {
            samples,
            breaklines: vec![],
        }
        .build()
        .unwrap();
        let terrain = TerrainFrame::from_tin(Arc::new(tin));
        let zone = ConceptObject::Surface {
            points: points.clone(),
            tint: [70, 130, 80],
        };
        let bounds = zone.bounds(anchor, &terrain).unwrap();
        let Bounds::Surface(footprint) = &bounds else {
            panic!()
        };
        let area: f64 = footprint
            .tops
            .iter()
            .map(|t| {
                let ab = t[1] - t[0];
                let ac = t[2] - t[0];
                (ab.x * ac.z - ab.z * ac.x).abs() * 0.5
            })
            .sum();
        assert!((area - polygon_area(&points).abs()).abs() < 1e-8);
        let ray = DetailRay {
            origin: DVec3::new(1., 50., -3.),
            direction: DVec3::NEG_Y,
        };
        let t = bounds.hit(ray).unwrap();
        let y = terrain.elevation(anchor.offset(1., 3.)).unwrap();
        assert!((50. - t - y - SURFACE_HEIGHT).abs() < 1e-8);
        assert!(
            bounds
                .hit(DetailRay {
                    origin: DVec3::new(4., 50., -4.),
                    direction: DVec3::NEG_Y
                })
                .is_none()
        );
        let outside = ConceptObject::Surface {
            points: vec![
                anchor.offset(-1., 0.),
                anchor.offset(1., 0.),
                anchor.offset(1., 1.),
            ],
            tint: [0, 0, 0],
        };
        assert!(outside.bounds(anchor, &terrain).is_none());
        let symbol = ConceptObject::Symbol {
            kind: ConceptKind::Tree,
            position: anchor.offset(3., 3.),
            diameter: 2.,
        };
        let bounds = symbol.bounds(anchor, &terrain).unwrap();
        assert!(
            bounds
                .hit(DetailRay {
                    origin: DVec3::new(3., 50., -3.),
                    direction: DVec3::NEG_Y
                })
                .is_some()
        );
        assert!(
            bounds
                .hit(DetailRay {
                    origin: DVec3::new(4.1, 50., -3.),
                    direction: DVec3::NEG_Y
                })
                .is_none()
        );
    }

    #[test]
    fn concept_inventory_excludes_linked_detailed_replacements() {
        let origin = Point2::new(500_000., 6_000_000.);
        let mut p = Project::new(
            Crs::Local {
                name: "test".into(),
            },
            origin,
        )
        .unwrap();
        p.execute(Command::CreateConceptSurface(SurfaceDraft {
            vertices: vec![
                origin,
                origin.offset(4., 0.),
                origin.offset(4., 4.),
                origin.offset(0., 4.),
            ],
            label: "Zone".into(),
            note: None,
            tint: [100, 140, 100],
            texture_ref: None,
        }))
        .unwrap();
        let zone = p.records().last().unwrap().0;
        let symbol = p
            .execute(Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    generation: None,
                    kind: ConceptKind::Tree,
                    label: "Schematic".into(),
                    position: origin.offset(2., 2.),
                    diameter_m: 2.,
                    note: None,
                },
            }))
            .unwrap()
            .id;
        assert_eq!(
            objects(&p).map(|(id, _)| id).collect::<Vec<_>>(),
            vec![zone, symbol]
        );
        p.execute(Command::Append(Artifact::Plant {
            plant: DetailedPlant {
                source_concept: symbol,
                position: origin.offset(2., 2.),
                species: "Unresolved".into(),
                cultivar: None,
                model_key: "unresolved".into(),
                planting_height_m: 2.,
                planting_crown_m: 1.,
                mature_height_m: 5.,
                mature_crown_m: 2.,
                growth_years: 10,
                specification: "Test".into(),
                associated_material: None,
            },
        }))
        .unwrap();
        assert_eq!(
            objects(&p).map(|(id, _)| id).collect::<Vec<_>>(),
            vec![zone]
        );
        p.undo().unwrap();
        assert_eq!(
            objects(&p).map(|(id, _)| id).collect::<Vec<_>>(),
            vec![zone, symbol]
        );
    }
}
