use super::*;
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
};

fn noise(p: Vec2, period: i32) -> f32 {
    let base = p.floor().as_ivec2();
    let f = p - p.floor();
    let s = f * f * (Vec2::splat(3.) - 2. * f);
    let h = |x: i32, y: i32| {
        let mut k = ((base.x + x).rem_euclid(period) as u32).wrapping_mul(374761393)
            ^ ((base.y + y).rem_euclid(period) as u32).wrapping_mul(668265263);
        k = (k ^ (k >> 13)).wrapping_mul(1274126177);
        (k ^ (k >> 16)) as f32 / u32::MAX as f32
    };
    let row = |y| h(0, y) * (1. - s.x) + h(1, y) * s.x;
    row(0) * (1. - s.y) + row(1) * s.y
}

pub(super) fn surface(images: &mut Assets<Image>, bark: bool) -> StandardMaterial {
    let mut color = Vec::new();
    let mut orm = Vec::new();
    let mut normals = Vec::new();
    let height = |p: Vec2| noise(p * 64., 64) * 0.45 + noise(p * 148., 148) * 0.55;
    for y in 0..256 {
        for x in 0..256 {
            let p = Vec2::new(x as f32, y as f32) / 256.;
            let g = height(p);
            let a = noise(p * 8., 8);
            let rgb = if bark {
                let scar = noise(p * Vec2::new(12., 128.), 128);
                let v = if scar > 0.74 || noise(p * 24., 24) + a * 0.52 > 1.17 {
                    0.14
                } else {
                    0.77 + g * 0.23
                };
                Vec3::new(241., 236., 222.) * v
            } else {
                Vec3::new(78., 88., 56.).lerp(Vec3::new(101., 111., 62.), a) * (0.78 + g * 0.4)
            };
            color.extend([rgb.x as u8, rgb.y as u8, rgb.z as u8, 255]);
            orm.extend([(172. + 83. * g) as u8, (182. + 70. * g) as u8, 0, 255]);
            let n = Vec3::new(
                g - height(p + Vec2::X / 256.),
                g - height(p + Vec2::Y / 256.),
                1.9,
            )
            .normalize()
                * 127.
                + Vec3::splat(128.);
            normals.extend([n.x as u8, n.y as u8, n.z as u8, 255]);
        }
    }
    let mut add = |bytes, format| {
        let mut im = Image::new(
            Extent3d {
                width: 256,
                height: 256,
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
            ..ImageSamplerDescriptor::linear()
        });
        images.add(im)
    };
    let packed = add(orm, TextureFormat::Rgba8Unorm);
    StandardMaterial {
        base_color_texture: Some(add(color, TextureFormat::Rgba8UnormSrgb)),
        normal_map_texture: Some(add(normals, TextureFormat::Rgba8Unorm)),
        metallic_roughness_texture: Some(packed.clone()),
        occlusion_texture: Some(packed),
        perceptual_roughness: 1.,
        ..default()
    }
}

// Cube faces +X -X +Y -Y +Z -Z. Values are linear scene radiance.
pub(super) fn sky(sun: Vec3, cover: f32, warm: f32) -> Image {
    const N: u32 = 256;
    let mut bytes = Vec::with_capacity((N * N * 48) as usize);
    for face in 0..6 {
        for y in 0..N {
            for x in 0..N {
                let u = (x as f32 + 0.5) * 2. / N as f32 - 1.;
                let v = (y as f32 + 0.5) * 2. / N as f32 - 1.;
                let d = match face {
                    0 => Vec3::new(1., -v, -u),
                    1 => Vec3::new(-1., -v, u),
                    2 => Vec3::new(u, 1., v),
                    3 => Vec3::new(u, -1., -v),
                    4 => Vec3::new(u, -v, 1.),
                    _ => Vec3::new(-u, -v, -1.),
                }
                .normalize();
                let h = d.y.max(0.);
                let p = Vec2::new(d.x, d.z) * 2.1 / (h + 0.13);
                let cloud = if h > 0. {
                    noise(p, 256) * 0.55
                        + noise(p * 2.15, 256) * 0.25
                        + noise(p * 5., 256) * 0.13
                        + noise(p * 12., 256) * 0.07
                } else {
                    0.
                };
                let alpha = ((cloud + cover * 0.62 - 0.72) * 6.).clamp(0., 1.) * (h * 10.).min(1.);
                let glow = d.dot(sun).max(0.);
                let horizon = Vec3::new(0.82, 0.93, 1.).lerp(Vec3::new(1.3, 0.57, 0.26), warm);
                let clear = horizon.lerp(Vec3::new(0.09, 0.29, 0.66), h.sqrt())
                    + Vec3::new(1., 0.78, 0.5) * (glow.powi(18) * 0.65 + glow.powi(750) * 9.);
                let sky = clear.lerp(
                    Vec3::splat(1.53 - cloud * 0.76) * (1. - cover * 0.38),
                    alpha,
                );
                let rgb = sky.lerp(Vec3::new(0.14, 0.15, 0.09), (-d.y * 6.).clamp(0., 1.));
                for v in rgb.extend(1.).to_array() {
                    bytes.extend(half::f16::from_f32(v).to_le_bytes());
                }
            }
        }
    }
    let mut im = Image::new(
        Extent3d {
            width: N,
            height: N,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::default(),
    );
    im.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    im
}
