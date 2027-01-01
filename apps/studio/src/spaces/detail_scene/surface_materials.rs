//! Original, deterministic, tileable PBR microstructure for mineral paths and
//! designed paving. This is a visual material family, not a surveyed material
//! assignment. No images downloaded or project dimensions modified.
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use project::{DetailedPaving, PavingKind};
use std::collections::BTreeMap;

const N: usize = 256;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Style {
    MineralPath,
    Aggregate,
    RunningBond,
    UnitGrid,
    SlabGrid,
    SlabRunning,
    Deck,
}
impl Style {
    pub fn paving(p: &DetailedPaving) -> Self {
        match p.kind {
            PavingKind::LooseAggregate => Self::Aggregate,
            PavingKind::Deck => Self::Deck,
            PavingKind::Slab => {
                let pattern = p.pattern.to_lowercase();
                if pattern.contains("running") || pattern.contains("stagger") {
                    Self::SlabRunning
                } else {
                    Self::SlabGrid
                }
            }
            PavingKind::UnitPaving => {
                let pattern = p.pattern.to_lowercase();
                if pattern.contains("running") || pattern.contains("stagger") {
                    Self::RunningBond
                } else {
                    Self::UnitGrid
                }
            }
        }
    }
}
#[derive(Clone)]
pub(super) struct SurfaceMaps {
    color: Handle<Image>,
    normal: Handle<Image>,
    orm: Handle<Image>,
}
impl SurfaceMaps {
    pub fn material(&self, tint: Color, roughness: f32) -> StandardMaterial {
        StandardMaterial {
            base_color: tint,
            base_color_texture: Some(self.color.clone()),
            normal_map_texture: Some(self.normal.clone()),
            metallic_roughness_texture: Some(self.orm.clone()),
            occlusion_texture: Some(self.orm.clone()),
            perceptual_roughness: roughness,
            reflectance: 0.3,
            ..default()
        }
    }
}
#[derive(Default)]
pub(super) struct Library {
    textures: BTreeMap<Style, SurfaceMaps>,
}
impl Library {
    pub fn material(
        &mut self,
        images: &mut Assets<Image>,
        style: Style,
        tint: Color,
        roughness: f32,
    ) -> StandardMaterial {
        self.textures
            .entry(style)
            .or_insert_with(|| build(images, style))
            .material(tint, roughness)
    }
}
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut k = (x as u32).wrapping_mul(374761393)
        ^ (y as u32).wrapping_mul(668265263)
        ^ seed.wrapping_mul(2246822519);
    k = (k ^ (k >> 13)).wrapping_mul(1274126177);
    (k ^ (k >> 16)) as f32 / u32::MAX as f32
}
fn noise(p: Vec2, period: i32, seed: u32) -> f32 {
    noise_xy(p, IVec2::splat(period), seed)
}
fn noise_xy(p: Vec2, period: IVec2, seed: u32) -> f32 {
    let p = p * period.as_vec2();
    let b = p.floor().as_ivec2();
    let f = p - p.floor();
    let t = f * f * (Vec2::splat(3.) - 2. * f);
    let h = |x: i32, y: i32| {
        hash(
            (b.x + x).rem_euclid(period.x),
            (b.y + y).rem_euclid(period.y),
            seed,
        )
    };
    let row = |y| h(0, y) + (h(1, y) - h(0, y)) * t.x;
    row(0) + (row(1) - row(0)) * t.y
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
#[derive(Clone, Copy)]
struct Sample {
    color: Vec3,
    height: f32,
    rough: f32,
    ao: f32,
}
// Jittered mineral grains. Nearest and second-nearest cell gaps create actual
// rounded grains with dark recessed aggregate gaps rather than white noise.
fn stone(p: Vec2, cells: i32, seed: u32) -> (f32, f32) {
    let p = p * cells as f32;
    let base = p.floor().as_ivec2();
    let mut best = f32::MAX;
    let mut second = f32::MAX;
    let mut tone = 0.;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let c = base + IVec2::new(dx, dy);
            let x = c.x.rem_euclid(cells);
            let y = c.y.rem_euclid(cells);
            let jitter = Vec2::new(hash(x, y, seed), hash(x, y, seed + 1)) * 0.72 + 0.14;
            let d = p.distance_squared(c.as_vec2() + jitter);
            if d < best {
                second = best;
                best = d;
                tone = hash(x, y, seed + 2);
            } else if d < second {
                second = d;
            }
        }
    }
    (smooth(0.015, 0.23, second.sqrt() - best.sqrt()), tone)
}
fn sample(style: Style, p: Vec2) -> Sample {
    let macro_n = noise(p, 4, 27);
    let micro = noise(p, 97, 82);
    if matches!(style, Style::MineralPath | Style::Aggregate) {
        let cells = if style == Style::MineralPath { 44 } else { 29 };
        let (grain, tone) = stone(p, cells, 53);
        let base = if style == Style::MineralPath {
            Vec3::new(183., 172., 151.)
        } else {
            Vec3::new(188., 184., 178.)
        };
        let v = 0.74 + 0.19 * grain + 0.19 * tone + 0.12 * macro_n + 0.08 * micro;
        return Sample {
            color: (base * v).min(Vec3::splat(255.)),
            height: grain * (0.27 + 0.24 * tone) + 0.08 * micro,
            rough: 0.88 + 0.12 * (1. - grain),
            ao: 0.73 + 0.27 * grain,
        };
    }
    let p = p.rem_euclid(Vec2::ONE);
    let row = (p.y * 2.).floor() as i32;
    let y = (p.y * 2.).fract();
    let x = (p.x
        + if matches!(style, Style::RunningBond | Style::SlabRunning) && row % 2 == 1 {
            0.5
        } else {
            0.
        })
    .fract();
    let edge_y = y.min(1. - y);
    let edge_x = x.min(1. - x);
    let edge = if style == Style::Deck {
        edge_y
    } else {
        edge_x.min(edge_y)
    };
    let seam = if matches!(style, Style::SlabRunning | Style::SlabGrid) {
        0.008
    } else {
        0.017
    };
    let bevel = smooth(seam, seam + 0.022, edge);
    let stone_n = noise(p, 31, 96);
    let variation = hash(0, row, 92);
    let face = if style == Style::Deck {
        // Long fibres; the repeated boards follow the authored metric format.
        let fibre = noise_xy(p, IVec2::new(12, 96), 14);
        189. + 29. * fibre + 15. * macro_n
    } else {
        168. + 30. * macro_n + 25. * stone_n + 18. * variation + 8. * micro
    };
    let c = (68. + (face - 68.) * bevel).clamp(0., 255.);
    Sample {
        color: Vec3::splat(c),
        height: bevel * (0.54 + 0.035 * micro + 0.055 * stone_n),
        rough: 0.83 + 0.17 * (1. - bevel),
        ao: 0.58 + 0.42 * bevel,
    }
}
fn bytes(style: Style) -> [Vec<u8>; 3] {
    let samples = (0..N * N)
        .map(|i| {
            sample(
                style,
                Vec2::new((i % N) as f32 + 0.5, (i / N) as f32 + 0.5) / N as f32,
            )
        })
        .collect::<Vec<_>>();
    let mut color = Vec::with_capacity(N * N * 4);
    let mut normal = Vec::with_capacity(N * N * 4);
    let mut orm = Vec::with_capacity(N * N * 4);
    let h = |x: usize, y: usize| samples[(y % N) * N + x % N].height;
    for (i, s) in samples.iter().enumerate() {
        let x = i % N;
        let y = i / N;
        let n = Vec3::new(
            (h(x + N - 1, y) - h(x + 1, y)) * 1.65,
            (h(x, y + N - 1) - h(x, y + 1)) * 1.65,
            1.,
        )
        .normalize();
        let v = ((n + Vec3::ONE) * 127.5).clamp(Vec3::ZERO, Vec3::splat(255.));
        color.extend([s.color.x as u8, s.color.y as u8, s.color.z as u8, 255]);
        normal.extend([v.x as u8, v.y as u8, v.z as u8, 255]);
        orm.extend([(s.ao * 255.) as u8, (s.rough * 255.) as u8, 0, 255]);
    }
    [color, normal, orm]
}
fn build(images: &mut Assets<Image>, style: Style) -> SurfaceMaps {
    let [color, normal, orm] = bytes(style);
    info!(
        "Project surface {style:?}: three shared 256x256 maps; about 1 MiB of RGBA8 texture payload including mips"
    );
    let mut add = |bytes, format| {
        let mut im = Image::new(
            Extent3d {
                width: N as u32,
                height: N as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            bytes,
            format,
            RenderAssetUsages::default(),
        );
        im.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            anisotropy_clamp: 4,
            ..ImageSamplerDescriptor::linear()
        });
        crate::grove::detail_texture_mips(&mut im);
        images.add(im)
    };
    SurfaceMaps {
        color: add(color, TextureFormat::Rgba8UnormSrgb),
        normal: add(normal, TextureFormat::Rgba8Unorm),
        orm: add(orm, TextureFormat::Rgba8Unorm),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_maps_repeat_and_have_nonconstant_relief() {
        for style in [
            Style::MineralPath,
            Style::Aggregate,
            Style::RunningBond,
            Style::UnitGrid,
            Style::SlabGrid,
            Style::SlabRunning,
            Style::Deck,
        ] {
            for uv in [Vec2::new(0.13, 0.24), Vec2::new(0.49, 0.83)] {
                let a = sample(style, uv);
                // Deck fibre needs the same phase at tile edges too.
                let b = sample(style, uv + Vec2::ONE);
                assert!((a.height - b.height).abs() < 0.001, "{style:?}");
            }
            let [color, normal, orm] = bytes(style);
            info!(
                "Project surface {style:?}: three shared 256x256 maps; about 1 MiB of RGBA8 texture payload including mips"
            );
            assert_eq!(color.len(), N * N * 4);
            assert!(
                normal
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|v| v[0].abs_diff(127) > 15 || v[1].abs_diff(127) > 15)
            );
            assert!(
                orm.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|v| v[2] == 0 && v[3] == 255)
            );
        }
    }
    #[test]
    fn material_maps_are_shared_per_style() {
        let mut images = Assets::<Image>::default();
        let mut library = Library::default();
        let a = library.material(&mut images, Style::MineralPath, Color::WHITE, 0.9);
        let b = library.material(&mut images, Style::MineralPath, Color::BLACK, 0.8);
        assert_eq!(a.base_color_texture, b.base_color_texture);
        assert_eq!(a.normal_map_texture, b.normal_map_texture);
        assert_eq!(images.len(), 3);
    }
}
