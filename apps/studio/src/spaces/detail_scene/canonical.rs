//! Renderer-only view of the P2 authoritative snapshot. No topology or
//! triangulation of compatibility Shape records occurs here. The exact same
//! f64 clipped triangles supply native 3D/top rendering and ray selection.
use super::{DetailRay, DrapedFootprint, TerrainFrame, local64};
use bevy::{math::DVec3, prelude::*};
use geometry::{Point2, v2::Region2};
use project::{
    EntityId, Project,
    geometry_v2::{MaterialRef, RegionRole, TopologyFaceId},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const PATH_LIFT: f64 = 0.025;

#[derive(Clone, Debug)]
pub(super) struct Face {
    pub id: TopologyFaceId,
    pub owner: EntityId,
    pub sources: Vec<EntityId>,
    pub material: MaterialRef,
    pub region: Region2,
    pub footprint: Option<DrapedFootprint>,
    pub mesh: Option<Mesh>,
    pub expected_m2: f64,
}
#[derive(Clone, Debug)]
pub(super) struct Region {
    pub owner: EntityId,
    pub role: RegionRole,
    pub material: MaterialRef,
    pub region: Region2,
    pub footprint: Option<DrapedFootprint>,
    pub expected_m2: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Coverage {
    pub plan_m2: f64,
    pub rendered_m2: f64,
    pub missing_m2: f64,
    pub omitted_faces: usize,
    pub clipped_faces: usize,
    pub outside_tin_m2: f64,
    pub precision_discarded_m2: f64,
    pub precision_discarded_triangles: usize,
    pub unrepresentable_m2: f64,
}
#[derive(Clone, Debug, Default)]
pub(super) struct Frame {
    pub active: bool,
    pub faces: Vec<Face>,
    pub regions: BTreeMap<EntityId, Region>,
    pub path_ids: BTreeSet<EntityId>,
    region_aliases: BTreeMap<EntityId, EntityId>,
    path_aliases: BTreeMap<EntityId, EntityId>,
    pub site_region: Option<EntityId>,
    exclusions: Vec<EntityId>,
    pub coverage: Coverage,
}
impl Frame {
    pub fn from_project(project: &Project, anchor: Point2, terrain: &TerrainFrame) -> Self {
        // Live committed rebuild is synchronous and cannot be superseded.
        Self::from_project_cancellable(project, anchor, terrain, || false)
            .expect("non-cancelled canonical build")
    }
    pub fn from_project_cancellable(
        project: &Project,
        anchor: Point2,
        terrain: &TerrainFrame,
        cancelled: impl Fn() -> bool,
    ) -> Option<Self> {
        if cancelled() {
            return None;
        }
        let Some(v2) = project.geometry_v2_view() else {
            return Some(Self::default());
        };
        let faces = terrain.faces(anchor).collect::<Vec<_>>();
        let origin = project.frame().origin;
        let mut frame = Self {
            active: true,
            site_region: v2.site_region,
            exclusions: v2.exclusions.clone(),
            ..Default::default()
        };
        for path in v2.paths.values() {
            frame.path_ids.insert(path.object_id);
            frame.path_ids.insert(path.axis_id);
            frame.path_aliases.insert(path.axis_id, path.object_id);
        }
        if let Some(network) = project.network_snapshot() {
            // Absolute entire-network budget; never silently lose one large
            // face due to a single float32 collapsed sliver.
            const PRECISION_BUDGET_M2: f64 = 1e-4;
            for face in &network.faces {
                if cancelled() {
                    return None;
                }
                let expected = face.area_m2;
                frame.coverage.plan_m2 += expected;
                let mut footprint = DrapedFootprint::from_cached_region(
                    &face.region,
                    &face.triangles,
                    expected,
                    anchor,
                    origin,
                    terrain,
                    &faces,
                    true,
                );
                let geometric_covered = footprint.as_ref().map_or(0., DrapedFootprint::covered_m2);
                if terrain.tin.is_some() && footprint.is_some() {
                    let outside = (expected - geometric_covered).max(0.);
                    frame.coverage.outside_tin_m2 += outside;
                    if outside > 1e-7 * expected.max(1.) {
                        frame.coverage.clipped_faces += 1;
                    }
                }
                // The aggregate precision allowance cannot be exceeded by
                // many individually small collapsed triangles across faces.
                let remaining =
                    (PRECISION_BUDGET_M2 - frame.coverage.precision_discarded_m2).max(0.);
                let discarded = footprint
                    .as_mut()
                    .map(|f| f.discard_subresolution_tops(PATH_LIFT, remaining));
                if let Some(Err((count, area))) = discarded {
                    warn!(
                        "Canonical face {:?}: {count} unrepresentable triangles, {area:.12} m² exceeds remaining {remaining:.12} m² precision budget or all triangles collapsed",
                        face.id
                    );
                    footprint = None;
                }
                // Store actual native mesh and retained ray triangles together.
                let mut mesh = footprint
                    .as_ref()
                    .and_then(|f| f.top_mesh(PATH_LIFT, Vec2::ONE));
                if mesh
                    .as_ref()
                    .zip(footprint.as_ref())
                    .is_none_or(|(m, f)| m.count_vertices() != f.tops.len() * 3)
                {
                    if footprint.is_some() {
                        warn!(
                            "Canonical face {:?}: exact f64 region cannot be represented by native mesh; explicit coverage omission",
                            face.id
                        );
                    }
                    footprint = None;
                    mesh = None;
                }
                let covered = footprint.as_ref().map_or(0., DrapedFootprint::covered_m2);
                frame.coverage.rendered_m2 += covered;
                if footprint.is_none() {
                    frame.coverage.omitted_faces += 1;
                    if geometric_covered > 0. {
                        frame.coverage.unrepresentable_m2 += geometric_covered;
                    } else if terrain.tin.is_some() {
                        frame.coverage.outside_tin_m2 += expected;
                    } else {
                        frame.coverage.unrepresentable_m2 += expected;
                    }
                } else if let Some(Ok((count, area))) = discarded
                    && count > 0
                {
                    frame.coverage.precision_discarded_triangles += count;
                    frame.coverage.precision_discarded_m2 += area;
                    info!(
                        "Canonical face {:?}: discarded {count} GPU-collapsed sub-resolution triangles, exact plan area {area:.12} m²; retained mesh and pick triangles {}, plan unchanged",
                        face.id,
                        footprint.as_ref().map_or(0, |f| f.tops.len())
                    );
                }
                let mut sources = vec![face.owner_object_id];
                sources.extend(
                    face.source_objects
                        .iter()
                        .copied()
                        .filter(|id| *id != face.owner_object_id),
                );
                sources[1..].sort_unstable();
                sources.dedup();
                frame.faces.push(Face {
                    id: face.id,
                    owner: face.owner_object_id,
                    sources,
                    material: face.material.clone(),
                    region: face.region.clone(),
                    footprint,
                    mesh,
                    expected_m2: expected,
                });
            }
        }
        frame.coverage.missing_m2 = (frame.coverage.plan_m2 - frame.coverage.rendered_m2).max(0.);
        for region in v2.regions.values() {
            if cancelled() {
                return None;
            }
            // Construct detailed layered pavings only where the complete region
            // is surveyed as in P1. Conceptual zones can report visual clipping.
            let allow_partial = !matches!(&region.role, RegionRole::Paving)
                && !region.aliases.iter().any(|id| {
                    matches!(project.record(*id), Some(project::Artifact::Paving { .. }))
                });
            let footprint = DrapedFootprint::from_cached_region(
                &region.region,
                &region.triangles,
                region.area_m2,
                anchor,
                origin,
                terrain,
                &faces,
                allow_partial,
            );
            frame
                .region_aliases
                .insert(region.boundary_id, region.object_id);
            for alias in &region.aliases {
                frame.region_aliases.insert(*alias, region.object_id);
            }
            frame.regions.insert(
                region.object_id,
                Region {
                    owner: region.object_id,
                    role: region.role,
                    material: region.material.clone(),
                    region: region.region.clone(),
                    footprint,
                    expected_m2: region.area_m2,
                },
            );
        }
        (!cancelled()).then_some(frame)
    }
    pub fn region(&self, id: EntityId) -> Option<&Region> {
        self.regions.get(&id).or_else(|| {
            self.region_aliases
                .get(&id)
                .and_then(|id| self.regions.get(id))
        })
    }
    pub fn region_contains(&self, id: EntityId, at: Point2) -> Option<bool> {
        self.region(id).map(|r| r.region.contains(at))
    }
    pub fn allowed_site(&self, at: Point2) -> bool {
        self.site_region
            .and_then(|id| self.region_contains(id, at))
            .unwrap_or(true)
            && !self
                .exclusions
                .iter()
                .any(|id| self.region_contains(*id, at).unwrap_or(false))
    }
    pub fn path_contains(&self, at: Point2, clearance: f64) -> bool {
        self.faces.iter().any(|face| {
            face.region.contains(at)
                || (clearance > 0.
                    && face
                        .region
                        .nearest(at)
                        .is_some_and(|p| p.distance(at) < clearance))
        })
    }
    pub fn is_path(&self, id: EntityId) -> bool {
        self.path_ids.contains(&id)
    }
    pub fn path_owner(&self, id: EntityId) -> EntityId {
        self.path_aliases.get(&id).copied().unwrap_or(id)
    }
    /// A shared edge can return more than one equal-depth face. The first
    /// visible partition owner is primary; other sources are stable candidates
    /// explicitly cycleable by the editor. No nearest-axis fallback.
    pub fn path_hit(&self, ray: DetailRay) -> Option<(f64, Vec<EntityId>)> {
        self.path_hit_filtered(ray, |_| true)
    }
    pub fn path_hit_filtered(
        &self,
        ray: DetailRay,
        include: impl Fn(&Face) -> bool,
    ) -> Option<(f64, Vec<EntityId>)> {
        let mut hits = self
            .faces
            .iter()
            .filter(|face| include(face))
            .filter_map(|face| Some((face.footprint.as_ref()?.hit_top(ray, PATH_LIFT)?, face)))
            .collect::<Vec<_>>();
        hits.sort_by(|(a, af), (b, bf)| a.total_cmp(b).then_with(|| af.owner.cmp(&bf.owner)));
        let (t, first) = hits.first()?;
        let mut candidates = first.sources.clone();
        for (depth, face) in hits.iter().skip(1) {
            if (*depth - *t).abs() > 1e-6 {
                break;
            }
            for id in &face.sources {
                if !candidates.contains(id) {
                    candidates.push(*id);
                }
            }
        }
        Some((*t, candidates))
    }
    /// Only actual clipped surface boundaries are drawn. Union the selected
    /// face regions to suppress internal ownership edges while retaining holes.
    pub fn selected_path_segments(
        &self,
        id: EntityId,
        anchor: Point2,
        terrain: &TerrainFrame,
    ) -> Vec<[DVec3; 2]> {
        let id = self.path_owner(id);
        let selected = self
            .faces
            .iter()
            .filter(|f| f.footprint.is_some() && f.sources.contains(&id))
            .collect::<Vec<_>>();
        let regions = selected
            .iter()
            .map(|f| geometry::v2::MultiRegion2 {
                regions: vec![f.region.clone()],
            })
            .collect::<Vec<_>>();
        let Ok(union) = geometry::v2::union(&regions) else {
            // Valid partition faces can meet along sub-grid seam fragments
            // that a second strict polygon union rejects. Fall back only to
            // their existing clipped, draped boundary segments: internal
            // ownership edges may remain visible, never an invented outline.
            return selected
                .iter()
                .filter_map(|f| f.footprint.as_ref())
                .flat_map(|f| f.sides.iter().copied())
                .collect();
        };
        let mut segments = Vec::new();
        let faces = terrain.faces(anchor).collect::<Vec<_>>();
        for region in union.regions {
            for ring in std::iter::once(&region.outer).chain(region.holes.iter()) {
                for i in 0..ring.len() {
                    segments.extend(super::terrain_adapter::drape_segment(
                        ring[i],
                        ring[(i + 1) % ring.len()],
                        anchor,
                        terrain,
                        &faces,
                    ));
                }
            }
        }
        segments
    }
    pub fn extent(
        &self,
        selected: Option<EntityId>,
        anchor: Point2,
        terrain: &TerrainFrame,
    ) -> Option<(Vec3, Vec3)> {
        let selected = selected.map(|id| self.path_owner(id));
        let canonical_selected =
            selected.is_some_and(|id| self.is_path(id) || self.region(id).is_some());
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = DVec3::splat(f64::NEG_INFINITY);
        let mut add = |region: &Region2| {
            for p in &region.outer {
                if let Some(v) = terrain.position(*p, anchor) {
                    lo = lo.min(v);
                    hi = hi.max(v);
                } else if terrain.tin.is_none() {
                    let v = local64(*p, anchor);
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        };
        for face in &self.faces {
            if !canonical_selected || selected.is_some_and(|id| face.sources.contains(&id)) {
                add(&face.region);
            }
        }
        for r in self.regions.values() {
            if !canonical_selected
                || selected.is_some_and(|id| self.region(id).is_some_and(|v| v.owner == r.owner))
            {
                add(&r.region);
            }
        }
        (lo.is_finite() && hi.is_finite()).then_some((lo.as_vec3(), hi.as_vec3()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        Region2 {
            outer: vec![
                Point2::new(x0, y0),
                Point2::new(x1, y0),
                Point2::new(x1, y1),
                Point2::new(x0, y1),
            ],
            holes: vec![],
        }
    }
    #[test]
    fn actual_flat_face14_retains_renderable_area_and_pick_triangles() {
        // Exact authored/migrated P0-01 face 14 from native A report.
        let origin = Point2::default();
        let region = Region2 {
            outer: [
                (60.13175685669898, 61.50386105999506),
                (68.13175685669898, 47.50386105999506),
                (68.24294392730712, 47.3092836938814),
                (68.4265376475048, 47.180768092723255),
                (78.4265376475048, 40.180768092723255),
                (78.61752451922416, 40.047077258677845),
                (91.84794281389236, 38.01162829026735),
                (92.0000000145626, 38.9999999903158),
                (92.15205718543052, 39.98837169036425),
                (79.38247548009872, 41.952922721953755),
                (69.75705607201576, 48.690716316552525),
                (61.86824314262389, 62.49613895043886),
                (61.000000014562595, 61.9999999903158),
            ]
            .map(|(x, y)| Point2::new(x, y))
            .to_vec(),
            holes: vec![],
        };
        let triangles = geometry::v2::triangulate(&geometry::v2::MultiRegion2 {
            regions: vec![region.clone()],
        })
        .unwrap();
        let area = region.area_m2();
        assert!((area - 82.9680352151).abs() < 1e-8);
        let mut footprint = DrapedFootprint::from_cached_region(
            &region,
            &triangles,
            area,
            origin,
            origin,
            &TerrainFrame::default(),
            &[],
            false,
        )
        .unwrap();
        let prior = footprint.tops.len();
        let (count, discard) = footprint
            .discard_subresolution_tops(PATH_LIFT, 1e-4)
            .unwrap();
        assert!(
            count >= 1 && discard > 0. && discard < 1e-4,
            "actual narrow f32 collapse: {count} {discard}"
        );
        assert_eq!(prior - count, footprint.tops.len());
        assert!((footprint.covered_m2() + discard - area).abs() < 1e-8);
        let mesh = footprint.top_mesh(PATH_LIFT, Vec2::ONE).unwrap();
        assert_eq!(mesh.count_vertices(), footprint.tops.len() * 3);
        for t in &footprint.tops {
            let center = (t[0] + t[1] + t[2]) / 3.;
            assert!(
                footprint
                    .hit_top(
                        DetailRay {
                            origin: center + DVec3::Y * 10.,
                            direction: DVec3::NEG_Y
                        },
                        PATH_LIFT
                    )
                    .is_some()
            );
        }
        // A meaningful precision loss must still fail closed.
        let mut rejected = footprint.clone();
        rejected.tops.push([
            DVec3::new(1e8, 0., 0.),
            DVec3::new(1e8 + 1., 0., 0.),
            DVec3::new(1e8, 0., 1.),
        ]);
        let n = rejected.tops.len();
        assert!(
            rejected
                .discard_subresolution_tops(PATH_LIFT, 1e-4)
                .is_err()
        );
        assert_eq!(rejected.tops.len(), n);
    }
    #[test]
    fn actual_migrated_flat_network_render_coverage() {
        // Optional audit of independently migrated native A/B/C documents.
        let paths = if let Some(dir) = std::env::var_os("P2_RENDER_QA_DIR") {
            let dir = std::path::PathBuf::from(dir);
            [
                "P0-01-flat-junctions",
                "P0-02-courtyard",
                "P0-03-terrain-park",
            ]
            .map(|name| dir.join(format!("{name}.lndscp.json.migrated.json")))
            .to_vec()
        } else if let Some(path) = std::env::var_os("P2_RENDER_QA_PROJECT") {
            vec![std::path::PathBuf::from(path)]
        } else {
            return;
        };
        for path in paths {
            let project = Project::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let terrain = project.site().map_or_else(TerrainFrame::default, |site| {
                TerrainFrame::from_tin(std::sync::Arc::new(site.terrain.build().unwrap()))
            });
            // Same initial anchors as live camera focus; test both concept
            // and detailed stages, plus stable project frame for flat cases.
            let mut anchors = vec![project.frame().origin];
            for concept in [true, false] {
                let a = terrain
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
                if !anchors.contains(&a) {
                    anchors.push(a);
                }
            }
            for anchor in anchors {
                let frame = Frame::from_project(&project, anchor, &terrain);
                println!(
                    "Actual P2 render audit {} at {:?}: {:?}",
                    path.display(),
                    anchor,
                    frame.coverage
                );
                assert!(frame.coverage.plan_m2 > 0.);
                assert!(frame.coverage.missing_m2 <= 1e-4, "{:?}", frame.coverage);
                assert_eq!(frame.coverage.omitted_faces, 0);
                assert!(frame.faces.iter().all(|face| {
                    face.mesh
                        .as_ref()
                        .zip(face.footprint.as_ref())
                        .is_some_and(|(m, f)| m.count_vertices() == f.tops.len() * 3)
                }));
            }
        }
    }
    #[test]
    fn canonical_face_membership_hits_actual_overlap_once_and_keeps_source_order() {
        let origin = Point2::default();
        let terrain = TerrainFrame::default();
        let region = rectangle(-1., -1., 1., 1.);
        let triangles = geometry::v2::triangulate(&geometry::v2::MultiRegion2 {
            regions: vec![region.clone()],
        })
        .unwrap();
        let footprint = DrapedFootprint::from_cached_region(
            &region,
            &triangles,
            4.,
            origin,
            origin,
            &terrain,
            &[],
            false,
        )
        .unwrap();
        // Construct a single renderer cache face from a known partition, not a
        // duplicate per-axis triangle soup. IDs remain semantic source IDs.
        let face = Face {
            id: TopologyFaceId(1),
            owner: 8,
            sources: vec![8, 3],
            material: MaterialRef::LegacyUnknown,
            region,
            mesh: footprint.top_mesh(PATH_LIFT, Vec2::ONE),
            footprint: Some(footprint),
            expected_m2: 4.,
        };
        let frame = Frame {
            active: true,
            faces: vec![face],
            ..Default::default()
        };
        let ray = DetailRay {
            origin: DVec3::new(0., 10., 0.),
            direction: DVec3::NEG_Y,
        };
        let (t, candidates) = frame.path_hit(ray).unwrap();
        assert_eq!(candidates, vec![8, 3]);
        assert!((t - (10. - PATH_LIFT)).abs() < 1e-9);
        assert!(
            frame
                .path_hit(DetailRay {
                    origin: DVec3::new(2., 10., 0.),
                    direction: DVec3::NEG_Y
                })
                .is_none()
        );
    }
}
