use super::*;
use bevy::{asset::RenderAssetUsages, mesh::Indices, render::render_resource::PrimitiveTopology};
use std::f32::consts::TAU;

#[derive(Default)]
pub(super) struct Batch {
    p: Vec<[f32; 3]>,
    n: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    c: Vec<[f32; 4]>,
    idx: Vec<u32>,
}
impl Batch {
    pub(super) fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }
    pub(super) fn vertex(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], c: Vec3) {
        self.p.push(p.into());
        self.n.push(n.into());
        self.uv.push(uv);
        self.c.push(c.extend(1.).into());
    }
    pub(super) fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.p)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.n)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.c)
        .with_inserted_indices(Indices::U32(self.idx))
    }
    fn bark_mesh(self) -> Mesh {
        let mut mesh = self.mesh();
        mesh.generate_tangents()
            .expect("bark has nondegenerate UVs");
        mesh
    }
    pub(super) fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, colors: [Vec3; 3]) {
        let k = self.p.len() as u32;
        let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
        self.vertex(a, n, [0., 0.], colors[0]);
        self.vertex(b, n, [1., 0.], colors[1]);
        self.vertex(c, n, [0.5, 1.], colors[2]);
        self.idx.extend([k, k + 1, k + 2]);
    }
    fn snow_caps(&self, min_height: f32, min_up: f32) -> Mesh {
        let mut snow = Batch::default();
        for tri in self.idx.as_chunks::<3>().0 {
            let i = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if i.iter()
                .all(|&j| self.n[j][1] > min_up && self.p[j][1] > min_height)
            {
                let pts = i.map(|j| {
                    Vec3::from_array(self.p[j])
                        + Vec3::from_array(self.n[j]) * 0.008
                        + Vec3::Y * 0.004
                });
                let c = Vec3::new(0.82, 0.89, 0.96);
                snow.triangle(pts[0], pts[1], pts[2], [c; 3]);
            }
        }
        snow.mesh()
    }
    // Continuous tapered tube. Parallel transport keeps the bark seam stable.
    fn limb(&mut self, path: &[Vec3], radius: f32, sides: u32, white: f32) {
        let mut side = Vec3::X;
        let mut height = 0.;
        for (i, &p) in path.iter().enumerate() {
            if i > 0 {
                height += p.distance(path[i - 1]);
            }
            let axis = (path[(i + 1).min(path.len() - 1)] - path[i.saturating_sub(1)]).normalize();
            side = axis
                .cross(side)
                .normalize_or(Vec3::Z)
                .cross(axis)
                .normalize_or(Vec3::X);
            let t = i as f32 / (path.len() - 1) as f32;
            let r = radius * (1. - 0.95 * t) * (if i == 0 && sides > 10 { 1.6 } else { 1. });
            let c = Vec3::new(0.095, 0.062, 0.042).lerp(Vec3::ONE, white * (p.y * 0.85).min(1.));
            for j in 0..=sides {
                let u = j as f32 / sides as f32;
                let n = Quat::from_axis_angle(axis, u * TAU) * side;
                let k = self.p.len() as u32;
                self.vertex(p + n * r, n, [u, height], c);
                if i > 0 && j > 0 {
                    let a = k - sides - 1;
                    self.idx.extend([a - 1, a, k, k, k - 1, a - 1]);
                }
            }
        }
    }
    pub(super) fn card(&mut self, p: Vec3, d: Vec3, w: Vec3, c: Vec3) {
        let k = self.p.len() as u32;
        let n = (w.cross(d).normalize_or_zero() + Vec3::Y * 0.2).normalize_or(Vec3::Y);
        self.vertex(p - w, n, [0., 0.], c);
        self.vertex(p + w, n, [1., 0.], c);
        self.vertex(p + d + w, n, [1., 1.], c);
        self.vertex(p + d - w, n, [0., 1.], c);
        self.idx.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
    }
    // Folded lamina: smooth lighting across the midrib instead of one flat
    // normal per polygon. UVs use the full cutout, with no baked mesh outline.
    fn folded_leaf(&mut self, p: Vec3, d: Vec3, w: Vec3, c: Vec3, far: bool) {
        if far {
            self.card(p, d, w, c);
            return;
        }
        let k = self.p.len() as u32;
        let normal = w.cross(d).normalize_or(Vec3::Y);
        let ridge = normal * w.length() * 0.22;
        let side = w.normalize_or(Vec3::X);
        for (v, sag) in [(0., 0.), (1., -0.18)] {
            for u in [-1., 0., 1.] {
                let q = p + d * v + w * u + ridge * (1. - u.abs() + sag);
                let n = (normal + side * u * 0.42 + Vec3::Y * 0.12).normalize_or(Vec3::Y);
                self.vertex(q, n, [u * 0.5 + 0.5, v], c);
            }
        }
        self.idx.extend([
            k,
            k + 1,
            k + 4,
            k,
            k + 4,
            k + 3,
            k + 1,
            k + 2,
            k + 5,
            k + 1,
            k + 5,
            k + 4,
        ]);
    }
    pub(super) fn leaf(&mut self, p: Vec3, d: Vec3, w: Vec3, c: Vec3) {
        let k = self.p.len() as u32;
        let n = (w.cross(d).normalize_or_zero() + Vec3::Y * 0.45).normalize_or(Vec3::Y);
        for (u, v) in [
            (0., 0.),
            (1., 0.24),
            (0.7, 0.56),
            (0., 1.),
            (-0.7, 0.56),
            (-1., 0.24),
        ] {
            self.vertex(p + w * u + d * v, n, [u * 0.5 + 0.5, v], c);
        }
        for i in 1..5 {
            self.idx.extend([k, k + i, k + i + 1]);
        }
    }
}
pub(super) fn radial(a: f32) -> Vec3 {
    Vec3::new(a.cos(), 0., a.sin())
}
pub(super) const LEAF_GROUPS: usize = 8;
pub(super) fn birch(mut seed: u32, detail: usize) -> (Mesh, [Mesh; LEAF_GROUPS], Mesh) {
    let mut rnd = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    let mut wood = Batch::default();
    let mut leaves: [Batch; LEAF_GROUPS] = std::array::from_fn(|_| Batch::default());
    let trunk: Vec<_> = (0..=60)
        .map(|i| {
            let h = i as f32 * 0.2;
            Vec3::new(
                h * 0.034 + (h * 1.6).sin() * 0.039,
                h,
                (h * 0.8).sin() * 0.135,
            )
        })
        .collect();
    wood.limb(&trunk, 0.176, [12, 9, 6][detail], 1.);
    for (i, &base) in trunk
        .iter()
        .enumerate()
        .take(58)
        .skip(15)
        .step_by([1, 2, 3][detail])
    {
        let t = (i - 15) as f32 / 45.;
        let a = i as f32 * 2.4 + rnd() * 0.56;
        let length = (0.45 + 2.94 * (1. - t.powf(1.8))) * (0.65 + 0.45 * rnd());
        let lift = length * (0.46 + rnd() * 0.48 + t * 0.65);
        let branch: Vec<_> = (0..=10)
            .map(|j| {
                let f = j as f32 * 0.1;
                base + radial(a) * length * f
                    + Vec3::Y * (lift * f * (1.55 - 0.7 * f))
                    + radial(a + 1.57) * f * (rnd() - 0.5) * 0.22
            })
            .collect();
        wood.limb(&branch, 0.018 + length * 0.012, [7, 5, 4][detail], 0.72);
        for (j, &origin) in branch.iter().enumerate().skip(2).step_by([2, 2, 3][detail]) {
            let angle = a + if j % 2 == 0 { 1. } else { -1. } * (0.45 + rnd());
            let reach = (0.32 + rnd() * 0.94) * length.min(1.);
            let shoot: Vec<_> = (0..=6)
                .map(|s| {
                    let f = s as f32 / 6.;
                    origin
                        + radial(angle) * reach * f
                        + Vec3::Y * (reach * f * (1.2 - f) + rnd() * 0.08 * f)
                })
                .collect();
            wood.limb(&shoot, 0.012, [5, 4, 3][detail], 0.12);
            for start in shoot.iter().skip(2).step_by([1, 2, 2][detail]) {
                let span = 0.34 + rnd() * 0.92;
                let out = radial(angle + rnd() * 2. - 1.) * (0.23 + rnd() * 0.46);
                let twig: Vec<_> = (0..=10)
                    .map(|s| {
                        let f = s as f32 / 10.;
                        *start
                            + out * f
                            + Vec3::Y * (0.24 * f - span * f * f)
                            + radial(rnd() * TAU) * f * 0.046
                    })
                    .collect();
                if detail < 2 {
                    wood.limb(&twig, 0.004, 3, 0.);
                }
                let tint =
                    Vec3::new(0.38, 0.50, 0.30).lerp(Vec3::new(0.99, 0.91, 0.60), rnd() * 0.80);
                for (leaf_index, p) in twig.iter().skip(1).step_by([1, 1, 2][detail]).enumerate() {
                    for j in 0..[3, 3, 3][detail] {
                        let b = rnd() * TAU;
                        let d = (radial(b) - Vec3::Y * (rnd() * 1.7 - 0.38)).normalize()
                            * (0.055 + 0.040 * rnd());
                        let scale = [1.0, 1.57, 2.4][detail];
                        let w = (radial(b + 1.571) + Vec3::Y * (rnd() - 0.5)) * 0.034 * scale;
                        let group = (i + leaf_index + j) % LEAF_GROUPS;
                        leaves[group].leaf(*p, d * scale, w, tint * (0.61 + rnd() * 0.39));
                    }
                }
            }
        }
    }
    let snow = wood.snow_caps(1.6, 0.48);
    (wood.bark_mesh(), leaves.map(Batch::mesh), snow)
}

fn scoped_random(seed: u32, keys: &[usize]) -> impl FnMut() -> f32 + use<> {
    let mut state = keys.iter().fold(seed, |h, k| {
        h.wrapping_add(*k as u32)
            .wrapping_mul(0x9e3779b9)
            .rotate_left(13)
            ^ 0x85ebca6b
    });
    move || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / 16777216.
    }
}
pub(super) fn project_birch(seed: u32, detail: usize) -> (Mesh, [Mesh; LEAF_GROUPS], Mesh) {
    let mut wood = Batch::default();
    let mut leaves: [Batch; LEAF_GROUPS] = std::array::from_fn(|_| Batch::default());
    let trunk: Vec<_> = (0..=60)
        .map(|i| {
            let h = i as f32 * 0.2;
            Vec3::new(
                h * 0.034 + (h * 1.6).sin() * 0.039,
                h,
                (h * 0.8).sin() * 0.135,
            )
        })
        .collect();
    wood.limb(&trunk, 0.176, [12, 9, 6][detail], 1.);
    for (i, &base) in trunk
        .iter()
        .enumerate()
        .take(58)
        .skip(12)
        .step_by([1, 2, 3][detail])
    {
        let mut rnd = scoped_random(seed, &[i, 0]);
        let t = (i - 12) as f32 / 48.;
        let a = i as f32 * 2.4 + rnd() * 0.56;
        let crown = (t * 0.60 + 0.40).sqrt() * (1. - t.powf(1.9));
        let length = (0.38 + 3.9 * crown) * (0.72 + 0.52 * rnd());
        let lift = length * (0.25 + rnd() * 0.62 + t * 0.55);
        let branch: Vec<_> = (0..=10)
            .map(|j| {
                let f = j as f32 * 0.1;
                base + radial(a) * length * f
                    + Vec3::Y * (lift * f * (1.55 - 0.7 * f))
                    + radial(a + 1.57) * f * (rnd() - 0.5) * 0.22
            })
            .collect();
        wood.limb(&branch, 0.018 + length * 0.012, [7, 5, 4][detail], 0.72);
        for (j, &origin) in branch.iter().enumerate().skip(2).step_by([2, 2, 4][detail]) {
            let mut rnd = scoped_random(seed, &[i, j, 1]);
            let angle = a + if j % 2 == 0 { 1. } else { -1. } * (0.45 + rnd());
            let reach = (0.32 + rnd() * 0.94) * length.min(1.);
            let shoot: Vec<_> = (0..=6)
                .map(|s| {
                    let f = s as f32 / 6.;
                    origin
                        + radial(angle) * reach * f
                        + Vec3::Y * (reach * f * (1.2 - f) + rnd() * 0.08 * f)
                })
                .collect();
            wood.limb(&shoot, 0.012, [5, 4, 3][detail], 0.12);
            for (k, start) in shoot.iter().enumerate().skip(2).step_by([1, 2, 2][detail]) {
                let mut rnd = scoped_random(seed, &[i, j, k, 2]);
                let span = 0.42 + rnd() * 1.16;
                let out = radial(angle + rnd() * 2. - 1.) * (0.23 + rnd() * 0.46);
                let twig: Vec<_> = (0..=10)
                    .map(|s| {
                        let f = s as f32 / 10.;
                        *start
                            + out * f
                            + Vec3::Y * (0.24 * f - span * f * f)
                            + radial(rnd() * TAU) * f * 0.046
                    })
                    .collect();
                if detail < 2 {
                    wood.limb(&twig, 0.004, 3, 0.);
                }
                let tint = Vec3::new(0.45, 0.58, 0.34).lerp(Vec3::new(0.93, 0.95, 0.72), rnd());
                for (leaf_index, p) in twig.iter().enumerate().skip(1).step_by([1, 1, 2][detail]) {
                    for leaf_variant in 0..[4, 4, 5][detail] {
                        let mut rnd = scoped_random(seed, &[i, j, k, leaf_index, leaf_variant, 3]);
                        let b = rnd() * TAU;
                        let d = (radial(b) - Vec3::Y * (rnd() * 1.7 - 0.38)).normalize()
                            * (0.055 + 0.040 * rnd());
                        let scale = [1.0, 1.52, 2.15][detail];
                        let w = (radial(b + 1.571) + Vec3::Y * (rnd() - 0.5))
                            * (0.033 + rnd() * 0.009)
                            * scale;
                        let offset = radial(rnd() * TAU) * (0.035 + rnd() * 0.16)
                            + Vec3::Y * (rnd() - 0.5) * 0.22;
                        let group = (i + leaf_index + leaf_variant) % LEAF_GROUPS;
                        leaves[group].folded_leaf(
                            *p + offset,
                            d * scale,
                            w,
                            tint * (0.76 + rnd() * 0.30),
                            detail == 2,
                        );
                    }
                }
            }
        }
    }
    let snow = wood.snow_caps(1.6, 0.48);
    (wood.bark_mesh(), leaves.map(Batch::mesh), snow)
}

/// Generic woody deciduous shrub visual typology, not a botanical cultivar.
/// Same structural stems across LOD, seasonal leaves and branch snow.
pub(super) fn shrub(seed: u32, detail: usize) -> (Mesh, [Mesh; LEAF_GROUPS], Mesh) {
    let mut wood = Batch::default();
    let mut leaves: [Batch; LEAF_GROUPS] = std::array::from_fn(|_| Batch::default());
    for i in 0..18 {
        let mut rnd = scoped_random(seed, &[i, 7]);
        let a = i as f32 * 2.399 + 0.33 * rnd();
        let length = 0.65 + 0.42 * rnd();
        let height = 0.36 + 0.76 * rnd();
        let stem = (0..=6)
            .map(|j| {
                let f = j as f32 / 6.;
                radial(a) * length * f.powf(1.65) + Vec3::Y * height * f
            })
            .collect::<Vec<_>>();
        wood.limb(&stem, 0.012 + length * 0.004, [6, 5, 4][detail], 0.5);
        for (j, p) in stem.iter().enumerate().skip(2).step_by([1, 2, 2][detail]) {
            for side in 0..2 {
                let mut rnd = scoped_random(seed, &[i, j, side, 8]);
                let branch_angle = a + (if side == 0 { -1. } else { 1. }) * (0.6 + rnd() * 0.8);
                let d =
                    radial(branch_angle) * (0.12 + 0.24 * rnd()) + Vec3::Y * (0.10 + 0.24 * rnd());
                let twig = [*p, *p + d * 0.52, *p + d];
                wood.limb(&twig, 0.005, [4, 3, 3][detail], 0.3);
                for k in (0..18).step_by([1, 2, 3][detail]) {
                    let mut rnd = scoped_random(seed, &[i, j, side, k, 9]);
                    let b = rnd() * TAU;
                    let p = *p + d * (k as f32 / 18.) + radial(b) * (0.03 + rnd() * 0.07);
                    let size = [1., 1.50, 1.83][detail] * (0.78 + rnd() * 0.44);
                    leaves[(i + j + side + k) % LEAF_GROUPS].folded_leaf(
                        p,
                        (radial(b) + Vec3::Y * (rnd() * 1.3 - 0.38)) * 0.13 * size,
                        (radial(b + 1.57) + Vec3::Y * (rnd() - 0.5) * 0.5) * 0.028 * size,
                        Vec3::new(0.55, 0.68, 0.44).lerp(Vec3::new(0.95, 0.96, 0.79), rnd()),
                        detail == 2,
                    );
                }
            }
        }
    }
    let snow = wood.snow_caps(0.12, 0.22);
    (wood.bark_mesh(), leaves.map(Batch::mesh), snow)
}

// Lightweight evergreen silhouette for context outside the measured plot.
pub(super) fn spruce(mut seed: u32) -> [Mesh; 2] {
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    let mut wood = Batch::default();
    let mut needles = Batch::default();
    let trunk = (0..=24)
        .map(|i| Vec3::new(i as f32 * 0.006, i as f32 * 0.61, 0.))
        .collect::<Vec<_>>();
    wood.limb(&trunk, 0.19, 7, 0.65);
    for level in 0..24 {
        let t = level as f32 / 24.;
        let height = 0.95 + t * 13.0;
        let reach = 0.13 + 3.45 * (1. - t).powf(1.13);
        let count = if t < 0.7 { 7 } else { 5 };
        for branch in 0..count {
            let angle =
                (branch as f32 + random() * 0.79) * TAU / count as f32 + level as f32 * 0.93;
            let dir = radial(angle);
            let len = reach * (0.62 + random() * 0.58);
            let origin = height + (random() - 0.5) * 0.82;
            let droop = 0.18 + random() * 0.55;
            let points = (0..=7)
                .map(|j| {
                    let f = j as f32 / 7.;
                    Vec3::Y * origin + dir * len * f + Vec3::Y * (0.27 * f * f - droop * f)
                })
                .collect::<Vec<_>>();
            wood.limb(&points, 0.026 * (1. - t) + 0.004, 4, 0.45);
            let cross = radial(angle + 1.57);
            for (j, p) in points.iter().enumerate().skip(1) {
                let f = j as f32 / 7.;
                let span = (0.23 + len * 0.45) * (1. - f * 0.54);
                let shade = Vec3::splat(0.65 + random() * 0.46);
                for sign in [-1., 1.] {
                    for k in 0..3 {
                        let shift = k as f32 * 0.09;
                        let lean = (random() - 0.54) * 1.6;
                        let twig = (cross * sign * 0.65 + dir * 0.82 + Vec3::Y * lean) * span;
                        let width = (cross * sign * 0.40 - dir * 0.34
                            + Vec3::Y * (random() - 0.5) * 0.95)
                            * span
                            * 0.42;
                        needles.card(
                            *p - dir * shift + Vec3::Y * (random() - 0.5) * 0.27,
                            twig,
                            width,
                            shade,
                        );
                    }
                }
            }
        }
    }
    [wood.bark_mesh(), needles.mesh()]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn triangle_count(mesh: &Mesh) -> usize {
        mesh.indices().map_or(0, |i| i.len() / 3)
    }
    #[test]
    fn folded_plant_meshes_reduce_detail_without_empty_season_slots() {
        type PlantGenerator = fn(u32, usize) -> (Mesh, [Mesh; LEAF_GROUPS], Mesh);
        let generators: [PlantGenerator; 2] = [project_birch, shrub];
        for generator in generators {
            let counts: Vec<_> = (0..3)
                .map(|lod| {
                    let (wood, leaves, _) = generator(7721, lod);
                    assert!(wood.count_vertices() > 0);
                    assert!(leaves.iter().all(|m| m.count_vertices() > 0));
                    triangle_count(&wood) + leaves.iter().map(triangle_count).sum::<usize>()
                })
                .collect();
            assert!(counts[0] > counts[1] && counts[1] > counts[2]);
        }
    }
    #[test]
    fn lod_reduces_geometry() {
        let counts: Vec<_> = (0..3)
            .map(|lod| {
                let (wood, leaves, _) = birch(7721, lod);
                triangle_count(&wood) + leaves.iter().map(triangle_count).sum::<usize>()
            })
            .collect();
        assert!(counts[0] > counts[1] * 2);
        assert!(counts[1] > counts[2]);
    }
}
