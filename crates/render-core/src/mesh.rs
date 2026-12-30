//! Shared, engine-neutral meshes. Both the renderer and UE comparison export use these arrays.
use crate::{
    PATH_WIDTH, POND_CENTER, POND_RADII, SITE_SIZE, in_path, in_pond, next_unit, path_center,
    reference_trees, terrain_height,
};
use std::f32::consts::TAU;

#[derive(Clone, Debug, Default)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl MeshData {
    fn vertex(&mut self, p: [f32; 3], n: [f32; 3]) -> u32 {
        let i = self.positions.len() as u32;
        self.positions.push(p);
        self.normals.push(n);
        i
    }
    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend([a, b, c]);
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.triangle(a, b, c);
        self.triangle(a, c, d);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Swatch {
    pub name: &'static str,
    pub srgb: [f32; 3],
    pub roughness: f32,
}

#[derive(Clone, Debug)]
pub struct Surface {
    pub mesh: MeshData,
    pub material: Swatch,
}

fn surface(name: &'static str, srgb: [f32; 3], roughness: f32, mesh: MeshData) -> Surface {
    Surface {
        mesh,
        material: Swatch {
            name,
            srgb,
            roughness,
        },
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = v[0].hypot(v[1]).hypot(v[2]);
    if l > 1e-8 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn ground_normal(x: f32, z: f32) -> [f32; 3] {
    let e = 0.02;
    normalize([
        terrain_height(x - e, z) - terrain_height(x + e, z),
        2.0 * e,
        terrain_height(x, z - e) - terrain_height(x, z + e),
    ])
}

fn terrain() -> MeshData {
    let mut m = MeshData::default();
    const N: u32 = 200;
    for z in 0..=N {
        for x in 0..=N {
            let x = x as f32 / N as f32 * SITE_SIZE - SITE_SIZE / 2.0;
            let z = z as f32 / N as f32 * SITE_SIZE - SITE_SIZE / 2.0;
            m.vertex([x, terrain_height(x, z), z], ground_normal(x, z));
        }
    }
    for z in 0..N {
        for x in 0..N {
            let a = z * (N + 1) + x;
            m.quad(a, a + N + 1, a + N + 2, a + 1);
        }
    }
    m
}

fn path() -> MeshData {
    let mut m = MeshData::default();
    const N: u32 = 400;
    for i in 0..=N {
        let z = i as f32 / N as f32 * SITE_SIZE - SITE_SIZE / 2.0;
        for x in [
            path_center(z) - PATH_WIDTH / 2.0,
            path_center(z) + PATH_WIDTH / 2.0,
        ] {
            m.vertex([x, terrain_height(x, z) + 0.035, z], ground_normal(x, z));
        }
    }
    for i in 0..N {
        let a = i * 2;
        m.quad(a, a + 2, a + 3, a + 1);
    }
    m
}

fn pond() -> MeshData {
    let mut m = MeshData::default();
    let [x, z] = POND_CENTER;
    let y = -0.35;
    let c = m.vertex([x, y, z], [0.0, 1.0, 0.0]);
    const N: u32 = 96;
    for i in 0..N {
        let a = i as f32 / N as f32 * TAU;
        m.vertex(
            [x + a.cos() * POND_RADII[0], y, z + a.sin() * POND_RADII[1]],
            [0.0, 1.0, 0.0],
        );
    }
    for i in 0..N {
        m.triangle(c, 1 + (i + 1) % N, 1 + i);
    }
    m
}

fn trunk(m: &mut MeshData, x: f32, z: f32, y: f32, h: f32, r: f32) {
    const N: u32 = 10;
    let start = m.positions.len() as u32;
    for ring in 0..=1 {
        let radius = r * (1.0 - 0.65 * ring as f32);
        for i in 0..N {
            let a = i as f32 / N as f32 * TAU;
            m.vertex(
                [
                    x + radius * a.cos(),
                    y + h * ring as f32,
                    z + radius * a.sin(),
                ],
                normalize([a.cos(), 0.65 * r / h, a.sin()]),
            );
        }
    }
    for i in 0..N {
        let a = start + i;
        let b = start + (i + 1) % N;
        m.quad(a, a + N, b + N, b);
    }
    let top = m.vertex([x, y + h, z], [0.0, 1.0, 0.0]);
    for i in 0..N {
        m.triangle(top, start + N + (i + 1) % N, start + N + i);
    }
}

fn ellipsoid(m: &mut MeshData, c: [f32; 3], r: [f32; 3]) {
    const U: u32 = 12;
    const V: u32 = 7;
    let down = m.vertex([c[0], c[1] - r[1], c[2]], [0.0, -1.0, 0.0]);
    let start = m.positions.len() as u32;
    for j in 1..V {
        let p = -std::f32::consts::FRAC_PI_2 + j as f32 / V as f32 * std::f32::consts::PI;
        for i in 0..U {
            let t = i as f32 / U as f32 * TAU;
            let v = [p.cos() * t.cos(), p.sin(), p.cos() * t.sin()];
            m.vertex(
                [c[0] + r[0] * v[0], c[1] + r[1] * v[1], c[2] + r[2] * v[2]],
                normalize([v[0] / r[0], v[1] / r[1], v[2] / r[2]]),
            );
        }
    }
    let up = m.vertex([c[0], c[1] + r[1], c[2]], [0.0, 1.0, 0.0]);
    for i in 0..U {
        let next = (i + 1) % U;
        m.triangle(down, start + i, start + next);
        for j in 0..V - 2 {
            let a = start + j * U + i;
            let b = start + j * U + next;
            m.quad(a, a + U, b + U, b);
        }
        m.triangle(up, start + (V - 2) * U + next, start + (V - 2) * U + i);
    }
}

fn vegetation() -> (MeshData, MeshData, MeshData) {
    let (mut trunks, mut leaves, mut grass) = (
        MeshData::default(),
        MeshData::default(),
        MeshData::default(),
    );
    for t in reference_trees() {
        let y = terrain_height(t.x, t.z);
        trunk(&mut trunks, t.x, t.z, y, t.height * 0.8, t.height * 0.036);
        let r = t.canopy_radius;
        ellipsoid(
            &mut leaves,
            [t.x, y + t.height * 0.72, t.z],
            [r, t.height * 0.31, r],
        );
        for i in 0..3 {
            let a = i as f32 / 3.0 * TAU + t.x * 0.1;
            ellipsoid(
                &mut leaves,
                [
                    t.x + a.cos() * r * 0.56,
                    y + t.height * 0.68,
                    t.z + a.sin() * r * 0.56,
                ],
                [r * 0.64, t.height * 0.19, r * 0.64],
            );
        }
    }
    let mut seed = 0x4752_4153;
    for _ in 0..12_000 {
        let x = next_unit(&mut seed) * SITE_SIZE - SITE_SIZE / 2.0;
        let z = next_unit(&mut seed) * SITE_SIZE - SITE_SIZE / 2.0;
        let a = next_unit(&mut seed) * TAU;
        let h = 0.15 + next_unit(&mut seed) * 0.4;
        if in_path(x, z, 0.3) || in_pond(x, z) {
            continue;
        }
        let y = terrain_height(x, z);
        let n = [-a.sin(), 0.0, a.cos()];
        let p0 = grass.vertex([x - a.cos() * 0.06, y, z - a.sin() * 0.06], n);
        let p1 = grass.vertex([x + a.cos() * 0.06, y, z + a.sin() * 0.06], n);
        let p2 = grass.vertex([x + 0.07, y + h, z + 0.025], n);
        grass.triangle(p0, p1, p2);
    }
    (trunks, leaves, grass)
}

pub fn reference_surfaces() -> Vec<Surface> {
    let (trunks, leaves, grass) = vegetation();
    vec![
        surface("terrain", [0.25, 0.40, 0.19], 0.94, terrain()),
        surface("path", [0.71, 0.66, 0.54], 0.82, path()),
        surface("water", [0.12, 0.38, 0.43], 0.2, pond()),
        surface("trunks", [0.28, 0.16, 0.08], 0.91, trunks),
        surface("foliage", [0.18, 0.36, 0.13], 0.87, leaves),
        surface("grass", [0.37, 0.52, 0.19], 0.92, grass),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mesh_arrays_valid() {
        for s in reference_surfaces() {
            let m = s.mesh;
            assert_eq!(m.positions.len(), m.normals.len());
            assert_eq!(m.indices.len() % 3, 0);
            assert!(!m.positions.is_empty());
            assert!(m.positions.iter().flatten().all(|v| v.is_finite()));
            assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
            for tri in m.indices.as_chunks::<3>().0 {
                let a = m.positions[tri[0] as usize];
                let b = m.positions[tri[1] as usize];
                let c = m.positions[tri[2] as usize];
                let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let face = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                let n = m.normals[tri[0] as usize];
                assert!(
                    face[0] * n[0] + face[1] * n[1] + face[2] * n[2] > 0.0,
                    "bad winding: {}",
                    s.material.name
                );
            }
            for n in m.normals {
                assert!((n[0].hypot(n[1]).hypot(n[2]) - 1.0).abs() < 0.001);
            }
        }
    }
}
