//! Native rendering of authoritative living architecture, not a second solver.
use bevy::{
    asset::RenderAssetUsages, mesh::Indices, prelude::*, render::render_resource::PrimitiveTopology,
};
#[derive(Default)]
pub(super) struct Batch {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}
impl Batch {
    fn vertex(&mut self, pos: Vec3, normal: Vec3, uv: [f32; 2], color: [f32; 4]) {
        self.positions.push(pos.to_array());
        self.normals.push(normal.to_array());
        self.uv.push(uv);
        self.colors.push(color);
    }
    /// An actual annual/perennial descriptor is a flower head, not a
    /// rectangular alpha card. Petals fit entirely inside its oriented bounds.
    pub(super) fn flower(&mut self, p: Vec3, d: Vec3, w: Vec3, color: [f32; 4]) {
        let center = p + d * 0.5;
        let polar = |angle: f32, r: f32| center + (w * angle.cos() + d * 0.5 * angle.sin()) * r;
        for i in 0..6 {
            let a = std::f32::consts::TAU * i as f32 / 6.;
            let base = polar(a, 0.15);
            let outer = polar(a, 1.);
            let l = polar(a - 0.25, 0.8);
            let r = polar(a + 0.25, 0.8);
            self.triangle([base, l, outer], color);
            self.triangle([base, outer, r], color);
        }
        let core = [
            (color[0] * 0.55 + 0.45).min(1.),
            (color[1] * 0.55 + 0.35).min(1.),
            color[2] * 0.45,
            1.,
        ];
        for i in 0..6 {
            let a = std::f32::consts::TAU * i as f32 / 6.;
            let b = std::f32::consts::TAU * (i + 1) as f32 / 6.;
            self.triangle([center, polar(a, 0.23), polar(b, 0.23)], core);
        }
    }
    /// Medium flower retains six petal lobes and a central fan, without
    /// the eighteen near triangles. Every vertex is inside its same bounds.
    pub(super) fn flower_medium(&mut self, p: Vec3, d: Vec3, w: Vec3, color: [f32; 4]) {
        let center = p + d * 0.5;
        let polar = |a: f32, r: f32| center + (w * a.cos() + d * 0.5 * a.sin()) * r;
        for i in 0..6 {
            let a = std::f32::consts::TAU * i as f32 / 6.;
            self.triangle(
                [polar(a - 0.35, 0.38), polar(a, 1.), polar(a + 0.35, 0.38)],
                color,
            );
            self.triangle(
                [center, polar(a - 0.35, 0.38), polar(a + 0.35, 0.38)],
                color,
            );
        }
    }
    /// Two exact planar diamond triangles retain flower color at far LOD.
    pub(super) fn flower_far(&mut self, p: Vec3, d: Vec3, w: Vec3, color: [f32; 4]) {
        let c = p + d * 0.5;
        self.triangle([p, c + w, p + d], color);
        self.triangle([p, p + d, c - w], color);
    }
    /// Real tapered blade follows the source longitudinal axis, without
    /// extending beyond the solver's conservative planar corners.
    pub(super) fn blade(&mut self, p: Vec3, d: Vec3, w: Vec3, color: [f32; 4]) {
        let mid = p + d * 0.55;
        let tip = p + d;
        self.triangle([p - w, p + w, mid + w * 0.53], color);
        self.triangle([p - w, mid + w * 0.53, mid - w * 0.53], color);
        self.triangle([mid - w * 0.53, mid + w * 0.53, tip], color);
    }
    pub(super) fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
    /// Continuous exact radius samples, parallel-transported bark seam.
    pub(super) fn tube(&mut self, path: &[(Vec3, f32)], sides: u32, color: [f32; 4]) {
        if path.len() < 2
            || sides < 3
            || path
                .iter()
                .any(|(p, r)| !p.is_finite() || !r.is_finite() || *r <= 0.)
        {
            return;
        }
        let mut prev = Vec3::X;
        let mut station = 0.;
        for (i, &(p, radius)) in path.iter().enumerate() {
            if i > 0 {
                station += p.distance(path[i - 1].0);
            }
            let axis = (path[(i + 1).min(path.len() - 1)].0 - path[i.saturating_sub(1)].0)
                .normalize_or(Vec3::Y);
            let fallback = if axis.dot(Vec3::X).abs() < 0.9 {
                Vec3::X
            } else {
                Vec3::Z
            };
            prev = (prev - axis * prev.dot(axis))
                .normalize_or((fallback - axis * fallback.dot(axis)).normalize_or(Vec3::X));
            for j in 0..=sides {
                let u = j as f32 / sides as f32;
                let n = Quat::from_axis_angle(axis, u * std::f32::consts::TAU) * prev;
                let id = self.positions.len() as u32;
                // A's root envelope is clipped at the local soil surface.
                // An inclined first ring must not leave tiny underground
                // vertices in the displayed above-ground plant envelope.
                let mut point = p + n * radius;
                point.y = point.y.max(0.);
                self.vertex(point, n, [u, station], color);
                if i > 0 && j > 0 {
                    let a = id - sides - 1;
                    self.indices.extend([a - 1, a, id, id, id - 1, a - 1]);
                }
            }
        }
    }
    /// Folded leaf uses exact solver base and axes; far uses same envelope.
    pub(super) fn leaf(&mut self, p: Vec3, d: Vec3, w: Vec3, color: [f32; 4], far: bool) {
        if !p.is_finite()
            || !d.is_finite()
            || !w.is_finite()
            || d.length_squared() < 1e-10
            || w.length_squared() < 1e-10
        {
            return;
        }
        let n = w.cross(d).normalize_or(Vec3::Y);
        let id = self.positions.len() as u32;
        if far {
            for (q, uv) in [
                (p - w, [0., 0.]),
                (p + w, [1., 0.]),
                (p + d + w, [1., 1.]),
                (p + d - w, [0., 1.]),
            ] {
                self.vertex(q, n, uv, color);
            }
            self.indices
                .extend([id, id + 1, id + 2, id, id + 2, id + 3]);
        } else {
            let ridge = n * w.length() * 0.18;
            let side = w.normalize_or(Vec3::X);
            for (v, sag) in [(0.0_f32, 0.0_f32), (1., -0.18)] {
                for u in [-1.0_f32, 0., 1.] {
                    let q = p + d * v + w * u + ridge * (1. - u.abs() + sag);
                    self.vertex(
                        q,
                        (n + side * u * 0.3).normalize_or(n),
                        [u * 0.5 + 0.5, v],
                        color,
                    );
                }
            }
            self.indices.extend([
                id,
                id + 1,
                id + 4,
                id,
                id + 4,
                id + 3,
                id + 1,
                id + 2,
                id + 5,
                id + 1,
                id + 5,
                id + 4,
            ]);
        }
    }
    pub(super) fn triangle(&mut self, p: [Vec3; 3], color: [f32; 4]) {
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Y);
        let i = self.positions.len() as u32;
        for (v, uv) in p.into_iter().zip([[0., 0.], [1., 0.], [0.5, 1.]]) {
            self.vertex(v, n, uv, color);
        }
        self.indices.extend([i, i + 1, i + 2]);
    }
    pub(super) fn into_mesh(self) -> Option<Mesh> {
        if self.indices.is_empty() {
            return None;
        }
        Some(
            Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
            .with_inserted_indices(Indices::U32(self.indices)),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_tapered_tube_and_folded_leaf_mesh() {
        let mut b = Batch::default();
        let path = [(Vec3::ZERO, 0.3), (Vec3::Y, 0.2), (Vec3::Y * 2., 0.1)];
        b.tube(&path, 8, [1.; 4]);
        assert_eq!(b.triangles(), 32);
        for (ring, (p, r)) in b.positions.as_chunks::<9>().0.iter().zip(path) {
            assert!(
                ring.iter()
                    .all(|v| ((Vec3::from_array(*v) - p).length() - r).abs() < 1e-6)
            );
        }
        b.leaf(Vec3::Y, Vec3::Z * 0.15, Vec3::X * 0.04, [1.; 4], false);
        assert_eq!(b.triangles(), 36);
        assert!(b.into_mesh().is_some());
    }
}
