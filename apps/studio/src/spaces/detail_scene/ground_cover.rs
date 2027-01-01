//! Project-owned field vegetation. Sampling is deterministic in project metres;
//! a field has one semantic ID, not thousands of unrelated plant records.
use super::{DetailMesh, DetailObject, LAYER, TerrainFrame, canonical, polygon_contains};
use crate::grove::{ProjectCover, ProjectLodPolicy, grass_tufts};
use bevy::{
    asset::RenderAssetUsages, camera::visibility::RenderLayers, mesh::Indices, prelude::*,
    render::render_resource::PrimitiveTopology,
};
use geometry::{Point2, closest_on_segment};
use project::{
    EntityId,
    planting::{GroundCover, GroundCoverKind},
};
use std::collections::BTreeMap;
use terrain::PathDesign;

const TILE_M: f64 = 5.;
// Bounded render-only density per field: an enormous mask must not allocate
// unlimited GPU geometry. Spacing is never silently changed in the document.
const MAX_CELLS: f64 = 100_000.;
const TUFT_CARDS: [usize; 3] = [5, 3, 2];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Patch {
    at: Point2,
    y: f32,
    seed: u64,
}
#[derive(Clone, Copy, Debug)]
struct Root {
    at: Point2,
    radius: f64,
}
#[derive(Component)]
pub(in crate::spaces) struct CoverChunk {
    pub field: EntityId,
    pub patches: usize,
    pub lod: u8,
    pub center: Vec3,
    pub meshes: [Handle<Mesh>; 3],
}
impl CoverChunk {
    pub fn target(&self, eye: Vec3, policy: ProjectLodPolicy) -> u8 {
        // Use the same hysteretic policy as the project plants. Here size=8m
        // represents a whole patch tile rather than a single blade.
        policy.choose(eye.distance(self.center), 8., Some(self.lod))
    }
}

fn hash(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn unit(seed: u64) -> f64 {
    (hash(seed) >> 11) as f64 / ((1_u64 << 53) as f64)
}
fn distance(a: Point2, b: Point2) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}
// Separate authored source, legacy masks and canonical scene context.
#[allow(clippy::too_many_arguments)]
fn sample(
    cover: &GroundCover,
    polygon: &[Point2],
    boundary: Option<&[Point2]>,
    terrain: &TerrainFrame,
    paths: &[(EntityId, PathDesign)],
    paved: &[&[Point2]],
    roots: &[Root],
    canonical: Option<(&canonical::Frame, EntityId, &[EntityId])>,
) -> Vec<Patch> {
    if !cover.visible || cover.density <= 0. || polygon.len() < 3 {
        return vec![];
    }
    let x0 = polygon.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    let y0 = polygon.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let x1 = polygon
        .iter()
        .map(|p| p.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let y1 = polygon
        .iter()
        .map(|p| p.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let spacing = cover
        .spacing_m
        .max(((x1 - x0) * (y1 - y0) / MAX_CELLS).sqrt());
    if !(spacing.is_finite() && spacing > 0.) {
        return vec![];
    }
    // Anchored to mask bbox, independent of viewport, anchor and LOD. Stable
    // random sequence per cell; quality changes geometry, never point layout.
    let nx = (((x1 - x0) / spacing).ceil() as usize).min(MAX_CELLS as usize);
    let ny = (((y1 - y0) / spacing).ceil() as usize).min(MAX_CELLS as usize);
    // Very narrow/long unusual geometry must still have bounded work.
    if nx.saturating_mul(ny) > MAX_CELLS as usize * 2 {
        return vec![];
    }
    let mut patches = Vec::new();
    for iy in 0..ny {
        for ix in 0..nx {
            let cell =
                hash(cover.seed ^ hash(ix as u64) ^ hash((iy as u64).wrapping_mul(0x4a4b39)));
            if unit(cell ^ 0x187) >= cover.density {
                continue;
            }
            let p = Point2::new(
                x0 + (ix as f64 + 0.12 + 0.76 * unit(cell ^ 0x2c0)) * spacing,
                y0 + (iy as f64 + 0.12 + 0.76 * unit(cell ^ 0x381)) * spacing,
            );
            let inside = canonical
                .and_then(|(frame, id, _)| frame.region_contains(id, p))
                .unwrap_or_else(|| polygon_contains(polygon, p));
            if !inside || boundary.is_some_and(|b| !polygon_contains(b, p)) {
                continue;
            }
            if paved.iter().any(|poly| polygon_contains(poly, p)) {
                continue;
            }
            let clearance = (spacing * 0.24).min(0.12);
            if let Some((frame, id, previous)) = canonical {
                // Reject root centers in real site/region holes, previously
                // occupied canonical surfaces, and actual material partition.
                let margin =
                    clearance + 0.5 * (cover.spacing_m * 1.08).min(cover.height_m * 1.8) * 1.09;
                if !frame.allowed_site(p)
                    || frame.path_contains(p, margin)
                    || previous
                        .iter()
                        .any(|other| frame.region_contains(*other, p).unwrap_or(false))
                    || frame.region(id).is_some_and(|r| {
                        r.region.nearest(p).is_some_and(|q| q.distance(p) < margin)
                    })
                {
                    continue;
                }
            }
            if paths
                .iter()
                .filter(|(id, _)| canonical.is_none_or(|(frame, _, _)| !frame.is_path(*id)))
                .any(|(_, path)| {
                    path.axis.windows(2).any(|s| {
                        distance(p, closest_on_segment(p, s[0], s[1]))
                            < path.width * 0.5 + clearance
                    })
                })
            {
                continue;
            }
            if roots
                .iter()
                .any(|root| distance(p, root.at) < root.radius + clearance)
            {
                continue;
            }
            if let Some(y) = terrain.elevation(p) {
                patches.push(Patch {
                    at: p,
                    y: y as f32,
                    seed: cell,
                });
            }
        }
    }
    patches
}
#[derive(Default)]
struct Batch {
    p: Vec<[f32; 3]>,
    n: Vec<[f32; 3]>,
    c: Vec<[f32; 4]>,
    uv: Vec<[f32; 2]>,
    idx: Vec<u32>,
}
impl Batch {
    // Crossed photographic tufts with a bent upper row and upward-facing
    // normals approximate fine live blades without allocating individual plants.
    #[allow(clippy::too_many_arguments)]
    fn tuft(
        &mut self,
        p: Vec3,
        angle: f32,
        h: f32,
        width: f32,
        lean: f32,
        tint: Vec3,
        tile: usize,
    ) {
        let side = Vec3::new(angle.cos(), 0., angle.sin());
        let bend = Vec3::new(-angle.sin(), 0., angle.cos());
        let uv0 = Vec2::new((tile % 2) as f32, (tile / 2) as f32) * 0.5;
        let k = self.p.len() as u32;
        for (t, w) in [(0., 0.78), (0.56, 1.), (1., 0.93)] {
            // Optical bend keeps near cards three-dimensional, not vertical signs.
            let center = p + Vec3::Y * h * t + bend * lean * t * t;
            let n = (bend + Vec3::Y * (0.62 + t * 0.63)).normalize();
            let c = tint * (0.76 + t * 0.24);
            for u in [0., 1.] {
                let q = center + side * (u - 0.5) * width * w;
                self.p.push(q.into());
                self.n.push(n.into());
                self.c.push(c.extend(1.).into());
                // atlas cells have an eight-pixel transparent safe margin.
                self.uv
                    .push((uv0 + Vec2::new(0.012 + u * 0.476, 0.012 + t * 0.476)).into());
            }
        }
        self.idx.extend([
            k,
            k + 1,
            k + 3,
            k,
            k + 3,
            k + 2,
            k + 2,
            k + 3,
            k + 5,
            k + 2,
            k + 5,
            k + 4,
        ]);
    }
    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.p)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.n)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.c)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_indices(Indices::U32(self.idx))
    }
}
fn mesh(patches: &[Patch], cover: &GroundCover, anchor: Point2, center: Vec3, lod: u8) -> Mesh {
    let lod = lod.min(2) as usize;
    let mut b = Batch::default();
    for patch in patches {
        let at = Vec3::new(
            (patch.at.x - anchor.x) as f32,
            patch.y + 0.004,
            (anchor.y - patch.at.y) as f32,
        ) - center;
        let h = cover.height_m as f32;
        let spread = (cover.spacing_m as f32 * 0.24).min(0.12);
        let tone = unit(patch.seed ^ 0xe03) as f32;
        let patch_tint = Vec3::new(0.78, 0.85, 0.65).lerp(Vec3::new(1.03, 1.06, 0.94), tone);
        let angle = (unit(patch.seed ^ 0x701) * std::f64::consts::TAU) as f32;
        let patch_height = h * (0.76 + 0.24 * unit(patch.seed ^ 0x52) as f32);
        for tuft in 0..TUFT_CARDS[lod] {
            let seed = hash(patch.seed ^ hash(tuft as u64));
            let a = angle
                + tuft as f32 * std::f32::consts::PI / TUFT_CARDS[lod] as f32
                + (unit(seed) as f32 - 0.5) * 0.35;
            let pos = at + Vec3::new(a.cos(), 0., a.sin()) * spread * unit(seed ^ 0x98) as f32;
            let height = patch_height * (0.92 + 0.08 * unit(seed ^ 0xb3) as f32);
            // Fine cards at high LOD, wider clusters at distance. Actual patch
            // positions and density remain exactly those in the authored mask.
            let width = (cover.spacing_m as f32 * [0.84, 0.98, 1.08][lod]).min(height * 1.8)
                * (0.85 + 0.24 * unit(seed ^ 0x02) as f32);
            let tile = ((hash(seed ^ 0x943) >> 12) % 4) as usize;
            b.tuft(
                pos,
                a,
                height,
                width,
                height * (0.10 + unit(seed ^ 0xd0) as f32 * 0.22),
                patch_tint,
                tile,
            );
        }
    }
    b.mesh()
}
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    material_cache: &mut [Option<Handle<StandardMaterial>>; 2],
    objects: &[DetailObject],
    paths: &[(EntityId, PathDesign)],
    boundary: Option<&[Point2]>,
    terrain: &TerrainFrame,
    anchor: Point2,
    eye: Vec3,
    policy: ProjectLodPolicy,
    canonical: &canonical::Frame,
) -> (usize, usize) {
    let paved = objects
        .iter()
        .filter_map(|o| match o {
            DetailObject::Paving(id, _, points) if canonical.region(*id).is_none() => {
                Some(points.as_slice())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let roots = objects
        .iter()
        .filter_map(|o| match o {
            DetailObject::Plant(_, p) => Some(Root {
                at: p.position,
                radius: (p.mature_crown_m * 0.17).clamp(0.12, 0.55),
            }),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut count = 0;
    let mut chunks = 0;
    // Do not duplicate geometry when fields overlap: first valid authored field
    // remains visible; later field samples are clipped by prior visible masks.
    let mut previous = paved;
    let mut previous_canonical = objects
        .iter()
        .filter_map(|o| match o {
            DetailObject::Paving(id, _, _) if canonical.region(*id).is_some() => Some(*id),
            _ => None,
        })
        .collect::<Vec<_>>();
    for o in objects {
        let DetailObject::Cover(id, cover, poly) = o else {
            continue;
        };
        let positions = sample(
            cover,
            poly,
            boundary,
            terrain,
            paths,
            &previous,
            &roots,
            canonical
                .active
                .then_some((canonical, *id, previous_canonical.as_slice())),
        );
        if !cover.visible {
            continue;
        }
        if cover.density > 0. {
            if canonical.region(*id).is_some() {
                previous_canonical.push(*id)
            } else {
                previous.push(poly)
            }
        }
        count += positions.len();
        if positions.is_empty() {
            continue;
        }
        let kind = usize::from(cover.kind == GroundCoverKind::Meadow);
        let existing_atlas = material_cache
            .iter()
            .flatten()
            .find_map(|m| materials.get(m).and_then(|m| m.base_color_texture.clone()));
        let mat = material_cache[kind]
            .get_or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color_texture: Some(existing_atlas.unwrap_or_else(|| grass_tufts(images))),
                    alpha_mode: AlphaMode::Mask(0.46),
                    base_color: Color::linear_rgb(0.92, 1., 0.88),
                    double_sided: true,
                    cull_mode: None,
                    perceptual_roughness: 0.92,
                    reflectance: 0.21,
                    diffuse_transmission: 0.31,
                    ..default()
                })
            })
            .clone();
        let mut tiles = BTreeMap::<(i64, i64), Vec<Patch>>::new();
        for item in positions {
            let key = (
                (item.at.x / TILE_M).floor() as i64,
                (item.at.y / TILE_M).floor() as i64,
            );
            tiles.entry(key).or_default().push(item);
        }
        for patch in tiles.values() {
            let n = patch.len();
            let center = patch.iter().fold(Vec3::ZERO, |s, p| {
                s + Vec3::new((p.at.x - anchor.x) as f32, p.y, (anchor.y - p.at.y) as f32)
            }) / n as f32;
            let lod = policy.choose(eye.distance(center), 8., None);
            let levels =
                std::array::from_fn(|i| meshes.add(mesh(patch, cover, anchor, center, i as u8)));
            commands.spawn((
                Name::new(format!("Project field {id}: {n} visual grass patches")),
                DetailMesh,
                CoverChunk {
                    field: *id,
                    patches: n,
                    lod,
                    center,
                    meshes: levels.clone(),
                },
                ProjectCover { meadow: kind != 0 },
                Mesh3d(levels[lod as usize].clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(center),
                Visibility::Hidden,
                RenderLayers::layer(LAYER),
                bevy::light::NotShadowCaster,
            ));
            chunks += 1;
        }
    }
    (count, chunks)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deterministic_masks_exclude_path_paving_and_roots() {
        let p = |x: f64, y: f64| Point2::new(500_000. + x, 6_000_000. + y);
        let mask = [p(0., 0.), p(10., 0.), p(10., 10.), p(0., 10.)];
        let paved = [p(1., 1.), p(3., 1.), p(3., 3.), p(1., 3.)];
        let cover = GroundCover {
            source_surface: 1,
            boundary: 2,
            kind: GroundCoverKind::Grass,
            density: 0.9,
            height_m: 0.2,
            seed: 42,
            spacing_m: 0.25,
            visible: true,
        };
        let terrain = TerrainFrame::default();
        let paths = vec![(
            3,
            PathDesign {
                axis: vec![p(0., 5.), p(10., 5.)],
                width: 2.,
            },
        )];
        let roots = [Root {
            at: p(7., 7.),
            radius: 0.5,
        }];
        let a = sample(
            &cover,
            &mask,
            None,
            &terrain,
            &paths,
            &[&paved],
            &roots,
            None,
        );
        let b = sample(
            &cover,
            &mask,
            None,
            &terrain,
            &paths,
            &[&paved],
            &roots,
            None,
        );
        assert_eq!(a, b);
        assert!(a.len() > 700 && a.len() < 1400);
        for pt in &a {
            assert!(polygon_contains(&mask, pt.at) && !polygon_contains(&paved, pt.at));
            assert!((pt.at.y - 6_000_005.).abs() > 1.);
            assert!(distance(pt.at, roots[0].at) > 0.5);
        }
        let m = mesh(&a, &cover, p(0., 0.), Vec3::ZERO, 0);
        let far = mesh(&a, &cover, p(0., 0.), Vec3::ZERO, 2);
        assert_eq!(m.count_vertices(), a.len() * TUFT_CARDS[0] * 6);
        assert_eq!(far.count_vertices(), a.len() * TUFT_CARDS[2] * 6);
    }
}
