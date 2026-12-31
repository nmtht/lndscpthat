use super::*;
use bevy::{asset::RenderAssetUsages, mesh::Indices, render::render_resource::PrimitiveTopology};
use std::f32::consts::TAU;

#[derive(Default)]
struct Batch {
    p: Vec<[f32; 3]>,
    n: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    c: Vec<[f32; 4]>,
    idx: Vec<u32>,
}
impl Batch {
    fn vertex(&mut self, p: Vec3, n: Vec3, uv: [f32; 2], c: Vec3) {
        self.p.push(p.into());
        self.n.push(n.into());
        self.uv.push(uv);
        self.c.push(c.extend(1.).into());
    }
    fn mesh(self) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.p)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.n)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.c)
        .with_inserted_indices(Indices::U32(self.idx));
        mesh.generate_tangents().unwrap();
        mesh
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
    fn leaf(&mut self, p: Vec3, d: Vec3, w: Vec3, c: Vec3) {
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
fn radial(a: f32) -> Vec3 {
    Vec3::new(a.cos(), 0., a.sin())
}
pub(super) fn birch() -> [Mesh; 2] {
    let mut seed = 7721u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    let mut wood = Batch::default();
    let mut leaves = Batch::default();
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
    wood.limb(&trunk, 0.176, 16, 1.);
    for (i, &base) in trunk.iter().enumerate().take(60).skip(11) {
        let t = (i - 11) as f32 / 49.;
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
        wood.limb(&branch, 0.018 + length * 0.012, 8, 0.72);
        for (j, &origin) in branch.iter().enumerate().skip(2) {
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
            wood.limb(&shoot, 0.012, 5, 0.12);
            for start in shoot.iter().skip(2) {
                let span = 0.42 + rnd() * 1.4;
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
                wood.limb(&twig, 0.004, 3, 0.);
                let tint =
                    Vec3::new(0.05, 0.135, 0.014).lerp(Vec3::new(0.27, 0.45, 0.049), rnd() * 0.74);
                for p in twig.iter().skip(1) {
                    for _ in 0..2 {
                        let b = rnd() * TAU;
                        let d = (radial(b) - Vec3::Y * (rnd() * 1.7 - 0.38)).normalize()
                            * (0.074 + 0.056 * rnd());
                        let w = (radial(b + 1.571) + Vec3::Y * (rnd() - 0.5)) * 0.043;
                        leaves.leaf(*p, d, w, tint * (0.46 + rnd() * 0.74));
                    }
                }
            }
        }
    }
    [wood.mesh(), leaves.mesh()]
}
