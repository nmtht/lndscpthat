//! Renderer-neutral, deterministic reference-site data for Sprint 1.
//! Coordinates are local metres, Y up. This is a render fixture, not a CAD model.

pub mod mesh;

pub const SITE_SIZE: f32 = 100.0;
pub const FIXTURE_REVISION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    pub x: f32,
    pub z: f32,
    pub height: f32,
    pub canopy_radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPose {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
}

pub const CAMERA_POSES: [CameraPose; 3] = [
    CameraPose {
        eye: [100.0, 90.0, 100.0],
        target: [0.0, 1.0, 0.0],
        up: [0.0, 1.0, 0.0],
    },
    CameraPose {
        eye: [-37.0, 8.0, 28.0],
        target: [12.0, 2.0, -16.0],
        up: [0.0, 1.0, 0.0],
    },
    CameraPose {
        eye: [0.0, 120.0, 0.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 0.0, -1.0],
    },
];

/// Smooth reproducible relief. All derivatives are bounded over the 100 m site.
pub fn terrain_height(x: f32, z: f32) -> f32 {
    let raw = 1.6 * (x * 0.045).sin() * (z * 0.052).cos() + 0.012 * z;
    let r = ((x - POND_CENTER[0]) / POND_RADII[0]).hypot((z - POND_CENTER[1]) / POND_RADII[1]);
    let t = ((r - 0.80) / 0.40).clamp(0.0, 1.0);
    let blend = t * t * (3.0 - 2.0 * t);
    -1.3 * (1.0 - blend) + raw * blend
}

pub fn path_center(z: f32) -> f32 {
    8.0 * (z * 0.055).sin()
}

pub const PATH_WIDTH: f32 = 3.2;
pub const POND_CENTER: [f32; 2] = [24.0, -14.0];
pub const POND_RADII: [f32; 2] = [12.0, 8.0];

pub fn in_pond(x: f32, z: f32) -> bool {
    ((x - POND_CENTER[0]) / POND_RADII[0]).powi(2) + ((z - POND_CENTER[1]) / POND_RADII[1]).powi(2)
        <= 1.0
}

pub fn in_path(x: f32, z: f32, margin: f32) -> bool {
    (x - path_center(z)).abs() <= PATH_WIDTH / 2.0 + margin
}

fn next_unit(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / 16_777_216.0
}

/// Explicit seeded fixture, shared by renderer and benchmark exports.
pub fn reference_trees() -> Vec<Tree> {
    let mut seed = 0x4c4e_4453;
    let mut trees = Vec::new();
    for _ in 0..180 {
        let x = next_unit(&mut seed) * 92.0 - 46.0;
        let z = next_unit(&mut seed) * 92.0 - 46.0;
        let height = 4.0 + next_unit(&mut seed) * 4.0;
        let canopy_radius = 1.3 + next_unit(&mut seed) * 1.1;
        let clearance = !trees.iter().any(|tree: &Tree| {
            (tree.x - x).hypot(tree.z - z) < tree.canopy_radius + canopy_radius + 0.5
        });
        if clearance && !in_path(x, z, canopy_radius + 0.5) && !in_pond(x, z) {
            trees.push(Tree {
                x,
                z,
                height,
                canopy_radius,
            });
        }
    }
    trees
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_bounded() {
        let a = reference_trees();
        assert_eq!(a, reference_trees());
        assert!(a.len() > 25);
        assert!(a.iter().all(|t| t.x.abs() <= SITE_SIZE / 2.0
            && t.z.abs() <= SITE_SIZE / 2.0
            && !in_path(t.x, t.z, t.canopy_radius + 0.5)
            && !in_pond(t.x, t.z)));
    }

    #[test]
    fn fixture_is_one_hectare() {
        assert_eq!(SITE_SIZE * SITE_SIZE, 10_000.0);
        for p in CAMERA_POSES {
            assert_ne!(p.eye, p.target);
        }
    }
}
