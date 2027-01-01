use super::*;
use bevy::{
    asset::RenderAssetUsages,
    image::{
        CompressedImageFormats, ImageAddressMode, ImageSampler, ImageSamplerDescriptor, ImageType,
    },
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
    let height = |p: Vec2| {
        noise(p * Vec2::new(72., 128.), 512) * 0.43
            + noise(p * 157., 512) * 0.22
            + noise(p * Vec2::new(28., 260.), 512) * 0.35
    };
    for y in 0..512 {
        for x in 0..512 {
            let p = Vec2::new(x as f32, y as f32) / 512.;
            let g = height(p);
            let a = noise(p * 8., 8);
            let rgb = if bark {
                let rows = (p.y * 113.).floor();
                let stagger = noise(Vec2::new(rows * 0.71, rows * 0.33), 512);
                let horizontal = ((p.y * 113.).fract() - 0.53 - 0.15 * stagger).abs();
                let lens = noise(Vec2::new(p.x * 24. + stagger * 8., rows), 512);
                let lenticel = horizontal < 0.13 + 0.09 * lens && lens > 0.60;
                let scar = noise(p * Vec2::new(13., 170.), 512);
                let v = if lenticel
                    || scar > 0.83
                    || noise(p * Vec2::new(30., 9.), 512) + a * 0.65 > 1.28
                {
                    0.11 + g * 0.18
                } else {
                    0.76 + g * 0.24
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
                0.37,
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
                width: 512,
                height: 512,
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
        mip_chain(&mut im);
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
pub(super) fn sky(sun: Vec3, cover: f32, warm: f32, daylight: f32) -> Image {
    const N: u32 = 128;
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
                let night = Vec3::new(0.055, 0.090, 0.19)
                    .lerp(Vec3::new(0.012, 0.025, 0.071), h.sqrt())
                    .lerp(Vec3::new(0.10, 0.12, 0.17), alpha * 0.75);
                let sky = night.lerp(sky, daylight);
                let earth =
                    Vec3::new(0.009, 0.014, 0.024).lerp(Vec3::new(0.095, 0.11, 0.065), daylight);
                let rgb = sky.lerp(earth, (-d.y * 6.).clamp(0., 1.));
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

// Box-filtered mip chain for square RGBA8 textures. Linear-space filtering for
// sRGB channels keeps midtones stable while normal/ORM channels remain data.
pub(crate) fn mip_chain(im: &mut Image) {
    let n = im.texture_descriptor.size.width as usize;
    if n != im.texture_descriptor.size.height as usize || !n.is_power_of_two() {
        return;
    }
    let srgb = im.texture_descriptor.format == TextureFormat::Rgba8UnormSrgb;
    if !matches!(
        im.texture_descriptor.format,
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb
    ) {
        return;
    }
    let Some(data) = im.data.as_mut() else { return };
    if data.len() != n * n * 4 {
        return;
    }
    let alpha_coverage = if srgb && data.as_chunks::<4>().0.iter().any(|p| p[3] < 250) {
        Some(
            data.as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] >= 128)
                .count() as f32
                / (n * n) as f32,
        )
    } else {
        None
    };
    let mut previous = data.clone();
    let mut size = n;
    let mut count = 1;
    while size > 1 {
        let next_size = size / 2;
        let mut next = Vec::with_capacity(next_size * next_size * 4);
        for y in 0..next_size {
            for x in 0..next_size {
                for c in 0..4 {
                    let mut sum = 0.;
                    for dy in 0..2 {
                        for dx in 0..2 {
                            let v =
                                previous[((y * 2 + dy) * size + x * 2 + dx) * 4 + c] as f32 / 255.;
                            sum += if srgb && c < 3 { v.powf(2.2) } else { v };
                        }
                    }
                    let v = sum * 0.25;
                    next.push(
                        ((if srgb && c < 3 { v.powf(1. / 2.2) } else { v }) * 255.).round() as u8,
                    );
                }
            }
        }
        // Preserve the silhouette of thin cutout plants across mip levels.
        // RGB uses ordinary colour filtering; alpha alone receives a scale.
        if let Some(target) = alpha_coverage {
            let mut lo = 0.25f32;
            let mut hi = 4.0f32;
            for _ in 0..8 {
                let mid = (lo + hi) * 0.5;
                let coverage = next
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[3] as f32 * mid >= 128.)
                    .count() as f32
                    / (next_size * next_size) as f32;
                if coverage < target {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            let scale = (lo + hi) * 0.5;
            for p in next.as_chunks_mut::<4>().0 {
                p[3] = (p[3] as f32 * scale).min(255.).round() as u8;
            }
        }
        data.extend_from_slice(&next);
        previous = next;
        size = next_size;
        count += 1;
    }
    im.texture_descriptor.mip_level_count = count;
}
fn ground_map(images: &mut Assets<Image>, bytes: &[u8], srgb: bool) -> Handle<Image> {
    let sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        anisotropy_clamp: 4,
        ..ImageSamplerDescriptor::linear()
    });
    let mut im = Image::from_buffer(
        bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        srgb,
        sampler,
        RenderAssetUsages::default(),
    )
    .expect("embedded Poly Haven terrain map");
    mip_chain(&mut im);
    images.add(im)
}
pub(super) fn ground(images: &mut Assets<Image>) -> StandardMaterial {
    // Embedded CC0 scan: Rob Tuytel / Poly Haven, Forrest Ground 01.
    // Albedo is normalized to grayscale so terrain moisture, moss and snow
    // are blended via per-vertex colours rather than tinting a baked colour.
    let diffuse = ground_map(
        images,
        include_bytes!("../../../../assets/grove/diff.png"),
        true,
    );
    let normal = ground_map(
        images,
        include_bytes!("../../../../assets/grove/nor_gl.png"),
        false,
    );
    let arm = ground_map(
        images,
        include_bytes!("../../../../assets/grove/arm.png"),
        false,
    );
    StandardMaterial {
        base_color_texture: Some(diffuse),
        normal_map_texture: Some(normal),
        metallic_roughness_texture: Some(arm.clone()),
        occlusion_texture: Some(arm),
        perceptual_roughness: 0.97,
        reflectance: 0.30,
        ..default()
    }
}

// Leaf colour microstructure: midrib and asymmetric branching veins; the
// mesh supplies the silhouette, avoiding alpha-blended foliage overdraw.
pub(super) fn leaf_texture(images: &mut Assets<Image>) -> Handle<Image> {
    const N: u32 = 128;
    let mut pixels = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let u = x as f32 / (N - 1) as f32 - 0.5;
            let v = y as f32 / (N - 1) as f32;
            let midrib = (-u.powi(2) * 65000.).exp();
            let phase = (v - u.abs() * 0.8) * 10.0 + if u < 0. { 0.47 } else { 0. };
            let veins = (-((phase.fract() - 0.5) * 12.).powi(2)).exp() * (1. - v * 0.44);
            let d = noise(Vec2::new(u + 0.5, v) * 19., 19);
            let fine = noise(Vec2::new(u + 0.5, v) * 57., 57);
            let base = (0.57 + 0.25 * d + 0.10 * fine + 0.12 * veins + 0.17 * midrib).clamp(0., 1.);
            // Birch: broad serrated shoulder, pointed apex. The geometry
            // approximates the silhouette; a real alpha-tested leaf trims
            // the small notches, so no transparent sorting is required.
            let halfwidth = if v < 0.24 {
                v / 0.24 * 0.5
            } else if v < 0.56 {
                0.5 - (v - 0.24) * 0.15 / 0.32
            } else {
                0.35 * (1. - v) / 0.44
            };
            let teeth = (v * std::f32::consts::TAU * 15.).sin().max(0.) * 0.022;
            let contour = halfwidth * 0.94 - teeth;
            let a = ((contour - u.abs()) * N as f32 + 0.5).clamp(0., 1.);
            pixels.extend([
                ((base + 0.015).min(1.) * 255.) as u8,
                (base * 255.) as u8,
                ((base - 0.015) * 255.) as u8,
                (a * 255.) as u8,
            ]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: N,
            height: N,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    mip_chain(&mut image);
    images.add(image)
}

pub(super) fn shrub_leaf(images: &mut Assets<Image>) -> Handle<Image> {
    ground_map(
        images,
        include_bytes!("../../../../assets/grove/shrub_leaf.png"),
        true,
    )
}
pub(crate) fn grass_tufts(images: &mut Assets<Image>) -> Handle<Image> {
    ground_map(
        images,
        include_bytes!("../../../../assets/grove/grass_tufts.png"),
        true,
    )
}
pub(super) fn wood(images: &mut Assets<Image>) -> StandardMaterial {
    let diffuse = ground_map(
        images,
        include_bytes!("../../../../assets/grove/pine_bark_diff.png"),
        true,
    );
    let normal = ground_map(
        images,
        include_bytes!("../../../../assets/grove/pine_bark_nor.png"),
        false,
    );
    let arm = ground_map(
        images,
        include_bytes!("../../../../assets/grove/pine_bark_arm.png"),
        false,
    );
    StandardMaterial {
        base_color_texture: Some(diffuse),
        normal_map_texture: Some(normal),
        occlusion_texture: Some(arm.clone()),
        metallic_roughness_texture: Some(arm),
        perceptual_roughness: 0.98,
        reflectance: 0.25,
        ..default()
    }
}
pub(super) fn fern(images: &mut Assets<Image>) -> StandardMaterial {
    let diffuse = ground_map(
        images,
        include_bytes!("../../../../assets/grove/fern_diff.png"),
        true,
    );
    let normal = ground_map(
        images,
        include_bytes!("../../../../assets/grove/fern_nor_gl.png"),
        false,
    );
    let arm = ground_map(
        images,
        include_bytes!("../../../../assets/grove/fern_arm.png"),
        false,
    );
    StandardMaterial {
        base_color_texture: Some(diffuse),
        normal_map_texture: Some(normal),
        metallic_roughness_texture: Some(arm.clone()),
        occlusion_texture: Some(arm),
        alpha_mode: AlphaMode::Mask(0.5),
        double_sided: true,
        cull_mode: None,
        diffuse_transmission: 0.24,
        perceptual_roughness: 0.86,
        reflectance: 0.23,
        ..default()
    }
}

pub(super) fn fir_twig(images: &mut Assets<Image>) -> Handle<Image> {
    ground_map(
        images,
        include_bytes!("../../../../assets/grove/fir_twig.png"),
        true,
    )
}
pub(super) fn snow_floor(images: &mut Assets<Image>) -> StandardMaterial {
    const N: u32 = 256;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    let mut nor = Vec::with_capacity(rgba.capacity());
    let mut arm = Vec::with_capacity(rgba.capacity());
    let height = |p: Vec2| {
        noise(p * 15., 15) * 0.38 + noise(p * 78., 78) * 0.22 + noise(p * 136., 136) * 0.18
    };
    for y in 0..N {
        for x in 0..N {
            let p = Vec2::new(x as f32, y as f32) / N as f32;
            let h = height(p);
            let v = (225. + h * 31.) as u8;
            rgba.extend([v, v, (v as u16 + 3).min(255) as u8, 255]);
            let nx = (h - height(p + Vec2::X / N as f32)) * 0.7;
            let ny = (h - height(p + Vec2::Y / N as f32)) * 0.7;
            let n = (Vec3::new(nx, ny, 1.).normalize() * 0.5 + Vec3::splat(0.5)) * 255.;
            nor.extend([n.x as u8, n.y as u8, n.z as u8, 255]);
            arm.extend([246, 240, 0, 255]);
        }
    }
    let mut add = |bytes, format| {
        let mut im = Image::new(
            Extent3d {
                width: N,
                height: N,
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
        mip_chain(&mut im);
        images.add(im)
    };
    let diffuse = add(rgba, TextureFormat::Rgba8UnormSrgb);
    let normal = add(nor, TextureFormat::Rgba8Unorm);
    let arm = add(arm, TextureFormat::Rgba8Unorm);
    StandardMaterial {
        base_color_texture: Some(diffuse),
        normal_map_texture: Some(normal),
        metallic_roughness_texture: Some(arm.clone()),
        occlusion_texture: Some(arm),
        perceptual_roughness: 0.98,
        reflectance: 0.28,
        ..default()
    }
}
