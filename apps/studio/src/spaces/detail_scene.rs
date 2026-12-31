//! Isolated 3D Detail viewport: geometry comes directly from the shared Project.
use super::{Editor, Space, visual::State};
use bevy::{
    asset::RenderAssetUsages,
    camera::{RenderTarget, visibility::RenderLayers},
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, VertexAttributeValues},
    prelude::*,
    render::render_resource::{Extent3d, PrimitiveTopology, TextureDimension, TextureFormat},
};
use geometry::{Point2, Shape, polygon_area, triangulate};
use project::{Artifact, DetailedPaving, DetailedPlant, EntityId};

const LAYER: usize = 23;
#[derive(Resource)]
pub(super) struct DetailImage(pub Handle<Image>);
#[derive(Component)]
pub(super) struct DetailCamera;
#[derive(Component)]
pub(super) struct DetailMesh;
#[derive(Component)]
pub(super) struct DetailTree {
    pos: Vec3,
    plant: DetailedPlant,
    base: Vec3,
    height: f32,
    crown: f32,
}
struct BirchAsset {
    parts: Vec<(Handle<Mesh>, Handle<StandardMaterial>)>,
    base: Vec3,
    height: f32,
    crown: f32,
}
#[derive(Clone, PartialEq)]
enum DetailObject {
    Plant(EntityId, DetailedPlant),
    Paving(EntityId, DetailedPaving, Vec<Point2>),
}
impl DetailObject {
    fn id(&self) -> EntityId {
        match self {
            Self::Plant(id, _) | Self::Paving(id, _, _) => *id,
        }
    }
    fn points(&self) -> Vec<Point2> {
        match self {
            Self::Plant(_, p) => vec![p.position],
            Self::Paving(_, _, p) => p.clone(),
        }
    }
}
#[derive(Default)]
pub(super) struct DetailCache {
    objects: Vec<DetailObject>,
    selected: Option<EntityId>,
    revision: Option<u64>,
    valid: bool,
    focus: Vec3,
    radius: f32,
    birch: Option<BirchAsset>,
    placeholder: Option<BirchAsset>,
}

pub(super) fn setup(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = images.add(Image::new_target_texture(
        1024,
        768,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.insert_resource(DetailImage(image.clone()));
    commands.spawn((
        Name::new("Detail offscreen camera"),
        DetailCamera,
        Camera3d::default(),
        Camera {
            is_active: false,
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.7, 0.78, 0.82)),
            ..default()
        },
        RenderTarget::Image(image.into()),
        RenderLayers::layer(LAYER),
        Transform::from_xyz(10., 8., 10.).looking_at(Vec3::Y, Vec3::Y),
        Msaa::Sample4,
    ));
    commands.spawn((
        Name::new("Detail sun"),
        DirectionalLight {
            illuminance: 18000.,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_rotation(Quat::from_euler(EulerRot::XYZ, -0.95, -0.7, 0.)),
        RenderLayers::layer(LAYER),
    ));
    commands.spawn((
        Name::new("Detail fill"),
        DirectionalLight {
            illuminance: 4500.,
            color: Color::srgb(0.76, 0.84, 1.),
            ..default()
        },
        Transform::from_rotation(Quat::from_euler(EulerRot::XYZ, -0.5, 2.2, 0.)),
        RenderLayers::layer(LAYER),
    ));
}
fn local(p: Point2, anchor: Point2) -> Vec3 {
    Vec3::new((p.x - anchor.x) as f32, 0., -(p.y - anchor.y) as f32)
}
fn dimensions(plant: &DetailedPlant, age: f32) -> (f32, f32) {
    let t = f64::from(age.clamp(0., 1.));
    (
        (plant.planting_height_m + (plant.mature_height_m - plant.planting_height_m) * t) as f32,
        (plant.planting_crown_m + (plant.mature_crown_m - plant.planting_crown_m) * t) as f32,
    )
}
fn tree_transform(tree: &DetailTree, age: f32) -> Transform {
    let (h, c) = dimensions(&tree.plant, age);
    let scale = Vec3::new(c / tree.crown, h / tree.height, c / tree.crown);
    Transform::from_translation(tree.pos - tree.base * scale).with_scale(scale)
}
pub(super) fn model_resolved(plant: &DetailedPlant) -> bool {
    plant.model_key == "grove/birch/procedural"
}
fn placeholder_asset(
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> BirchAsset {
    let mesh = meshes.add(Sphere::new(0.5).mesh().uv(16, 12));
    let material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.63, 0.63, 0.63),
        perceptual_roughness: 0.9,
        ..default()
    });
    BirchAsset {
        parts: vec![(mesh, material)],
        base: Vec3::new(0., -0.5, 0.),
        height: 1.,
        crown: 1.,
    }
}
fn birch_asset(
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> BirchAsset {
    let (parts, mats) = crate::grove::detail_birch_assets(images);
    let [wood, foliage] = mats.map(|m| materials.add(m));
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut leaf_min = min;
    let mut leaf_max = max;
    for (i, mesh) in parts.iter().enumerate() {
        if let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        {
            for v in p {
                let p = Vec3::from_array(*v);
                min = min.min(p);
                max = max.max(p);
                if i > 0 {
                    leaf_min = leaf_min.min(p);
                    leaf_max = leaf_max.max(p);
                }
            }
        }
    }
    let height = (max.y - min.y).max(0.01);
    let crown = (leaf_max.x - leaf_min.x)
        .max(leaf_max.z - leaf_min.z)
        .max(0.01);
    BirchAsset {
        parts: parts
            .into_iter()
            .enumerate()
            .map(|(i, m)| {
                (
                    meshes.add(m),
                    if i == 0 {
                        wood.clone()
                    } else {
                        foliage.clone()
                    },
                )
            })
            .collect(),
        base: Vec3::new(0., min.y, 0.),
        height,
        crown,
    }
}

/// Exact footprint, triangulated in original f64 world coordinates. UVs are
/// in physical tile units, independent of polygon/camera scale; sides follow
/// all boundary edges, including concave segments.
fn slab(
    vertices: &[Point2],
    anchor: Point2,
    bottom: f32,
    top: f32,
    format: Vec2,
    top_face: bool,
) -> Option<Mesh> {
    let tri = triangulate(vertices).ok()?;
    let corners: Vec<_> = vertices.iter().map(|p| local(*p, anchor)).collect();
    let mut pos = Vec::new();
    let mut norm = Vec::new();
    let mut uv = Vec::new();
    let mut idx = Vec::new();
    let mut add = |pts: &[Vec3], n: Vec3, tex: &[[f32; 2]], indices: &[u32]| {
        let base = pos.len() as u32;
        pos.extend(pts.iter().map(|p| p.to_array()));
        norm.extend(std::iter::repeat_n(n.to_array(), pts.len()));
        uv.extend_from_slice(tex);
        idx.extend(indices.iter().map(|i| base + i));
    };
    if top_face {
        for t in tri.as_chunks::<3>().0 {
            let mut ids = *t;
            let mut verts = ids.map(|i| {
                let v = corners[i];
                Vec3::new(v.x, top, v.z)
            });
            if (verts[1] - verts[0]).cross(verts[2] - verts[0]).y < 0. {
                verts.swap(1, 2);
                ids.swap(1, 2);
            }
            // Texture alignment is anchored to the object's first boundary vertex in f64,
            // not the camera-relative scene anchor (which changes on selection).
            let tex = ids.map(|i| {
                [
                    ((vertices[i].x - vertices[0].x) / f64::from(format.x.max(0.001))) as f32,
                    (-(vertices[i].y - vertices[0].y) / f64::from(format.y.max(0.001))) as f32,
                ]
            });
            add(&verts, Vec3::Y, &tex, &[0, 1, 2]);
        }
    }
    let ccw = polygon_area(vertices) > 0.;
    for i in 0..corners.len() {
        let a = corners[i];
        let b = corners[(i + 1) % corners.len()];
        let mut verts = [
            Vec3::new(a.x, bottom, a.z),
            Vec3::new(b.x, bottom, b.z),
            Vec3::new(b.x, top, b.z),
            Vec3::new(a.x, top, a.z),
        ];
        if !ccw {
            verts.swap(0, 1);
            verts.swap(2, 3);
        }
        let n = (verts[1] - verts[0])
            .cross(verts[2] - verts[0])
            .normalize_or(Vec3::Y);
        let length = a.distance(b) / format.x.max(0.001);
        let height = (top - bottom) / format.y.max(0.001);
        add(
            &verts,
            n,
            &[[0., 0.], [length, 0.], [length, height], [0., height]],
            &[0, 1, 2, 0, 2, 3],
        );
    }
    Some(
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, norm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx)),
    )
}
fn material_color(key: &str) -> Color {
    let key = key.to_lowercase();
    if key.contains("wood") || key.contains("deck") || key.contains("timber") {
        Color::srgb(0.55, 0.35, 0.19)
    } else if key.contains("granite") || key.contains("stone") {
        Color::srgb(0.60, 0.62, 0.63)
    } else if key.contains("sand") || key.contains("bed") {
        Color::srgb(0.72, 0.59, 0.39)
    } else if key.contains("base") || key.contains("gravel") {
        Color::srgb(0.40, 0.38, 0.34)
    } else {
        Color::srgb(0.55, 0.52, 0.47)
    }
}
fn tile_texture(images: &mut Assets<Image>, paving: &DetailedPaving) -> Handle<Image> {
    let size = 128usize;
    let running = paving.pattern.to_lowercase().contains("running")
        || paving.pattern.to_lowercase().contains("stagger");
    let loose = paving.kind == project::PavingKind::LooseAggregate;
    let deck = paving.kind == project::PavingKind::Deck;
    let mut bytes = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let row = y / (size / 2);
            let yy = y % (size / 2);
            let xx = (x + if running && row == 1 { size / 2 } else { 0 }) % size;
            let seam = if loose {
                false
            } else if deck {
                yy < 2 || yy > size / 2 - 3
            } else {
                xx < 2 || xx > size - 3 || yy < 2 || yy > size / 2 - 3
            };
            let noise = ((x as u32)
                .wrapping_mul(374761393)
                .wrapping_add((y as u32).wrapping_mul(668265263))
                >> 23) as u8;
            let tone = if seam { 62 } else { 180 + noise % 45 };
            bytes.extend_from_slice(&[tone, tone, tone, 255]);
        }
    }
    let mut im = Image::new(
        Extent3d {
            width: size as u32,
            height: size as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba8UnormSrgb,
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
}
fn spawn_paving(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    paving: &DetailedPaving,
    points: &[Point2],
    anchor: Point2,
) {
    let layers = paving.layers.iter().rev();
    let mut y = 0.;
    for layer in layers {
        let top = y + (layer.thickness_mm / 1000.) as f32;
        if let Some(mesh) = slab(points, anchor, y, top, Vec2::ONE, false) {
            commands.spawn((
                DetailMesh,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(materials.add(StandardMaterial {
                    base_color: material_color(&layer.material),
                    perceptual_roughness: 0.94,
                    double_sided: true,
                    cull_mode: None,
                    ..default()
                })),
                RenderLayers::layer(LAYER),
            ));
        }
        y = top;
    }
    let format = Vec2::new(
        (paving.format_mm[0] / 1000.) as f32,
        (paving.format_mm[1] / 1000.) as f32 * 2.,
    );
    if let Some(mesh) = slab(
        points,
        anchor,
        y,
        y + (paving.thickness_mm / 1000.) as f32,
        format,
        true,
    ) {
        let mat = materials.add(StandardMaterial {
            base_color: material_color(&paving.material),
            base_color_texture: Some(tile_texture(images, paving)),
            perceptual_roughness: 0.83,
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        commands.spawn((
            DetailMesh,
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(mat),
            RenderLayers::layer(LAYER),
        ));
    }
}

fn objects(e: &Editor) -> Vec<DetailObject> {
    e.doc
        .model
        .records()
        .iter()
        .filter_map(|(id, artifact)| match artifact {
            Artifact::Plant { plant } => Some(DetailObject::Plant(*id, plant.clone())),
            Artifact::Paving { paving } => match &e.doc.model.get(paving.boundary)?.shape {
                Shape::Polygon { vertices } => {
                    Some(DetailObject::Paving(*id, paving.clone(), vertices.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}
fn extents(objects: &[DetailObject], selected: Option<EntityId>, anchor: Point2) -> (Vec3, f32) {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    let selected_exists = objects.iter().any(|o| Some(o.id()) == selected);
    for o in objects
        .iter()
        .filter(|o| !selected_exists || Some(o.id()) == selected)
    {
        match o {
            DetailObject::Plant(_, p) => {
                let a = local(p.position, anchor);
                let r = (p.mature_crown_m as f32) * 0.5;
                lo = lo.min(a - Vec3::new(r, 0., r));
                hi = hi.max(a + Vec3::new(r, p.mature_height_m as f32, r));
            }
            DetailObject::Paving(_, p, points) => {
                let height = ((p.thickness_mm
                    + p.layers.iter().map(|l| l.thickness_mm).sum::<f64>())
                    / 1000.) as f32;
                for pt in points {
                    let a = local(*pt, anchor);
                    lo = lo.min(a);
                    hi = hi.max(a + Vec3::Y * height);
                }
            }
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return (Vec3::ZERO, 5.);
    }
    ((lo + hi) * 0.5, (hi - lo).length().max(3.) * 0.6)
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update(
    mut commands: Commands,
    e: Res<Editor>,
    state: Res<State>,
    mut cache: Local<DetailCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut camera: Single<(&mut Camera, &mut Transform), (With<DetailCamera>, Without<DetailMesh>)>,
    old: Query<Entity, With<DetailMesh>>,
    mut trees: Query<(&DetailTree, &mut Transform), (With<DetailMesh>, Without<DetailCamera>)>,
) {
    let active = e.doc.active == Space::Detail && state.detail_3d;
    if camera.0.is_active != active {
        camera.0.is_active = active;
    }
    if !active {
        return;
    }
    let selected = state.choice_record(Space::Detail);
    let data_changed =
        !cache.valid || cache.revision != Some(e.doc.model.revision()) || e.is_changed();
    let next = data_changed.then(|| objects(&e));
    let rebuild = !cache.valid
        || selected != cache.selected
        || next.as_ref().is_some_and(|o| *o != cache.objects);
    if rebuild {
        for id in &old {
            commands.entity(id).despawn();
        }
        if let Some(next) = next {
            cache.objects = next;
        }
        cache.selected = selected;
        let anchor = cache
            .objects
            .iter()
            .find(|o| Some(o.id()) == selected)
            .or_else(|| cache.objects.first())
            .and_then(|o| o.points().first().copied())
            .unwrap_or(e.doc.model.frame().origin);
        let (focus, radius) = extents(&cache.objects, selected, anchor);
        cache.focus = focus;
        cache.radius = radius;
        cache.valid = true;
        if cache.birch.is_none()
            && cache
                .objects
                .iter()
                .any(|o| matches!(o, DetailObject::Plant(_, p) if model_resolved(p)))
        {
            cache.birch = Some(birch_asset(&mut meshes, &mut materials, &mut images));
        }
        if cache.placeholder.is_none()
            && cache
                .objects
                .iter()
                .any(|o| matches!(o, DetailObject::Plant(_, p) if !model_resolved(p)))
        {
            cache.placeholder = Some(placeholder_asset(&mut meshes, &mut materials));
        }
        for object in &cache.objects {
            match object {
                DetailObject::Plant(_, plant) => {
                    let resolved = model_resolved(plant);
                    let asset = if resolved {
                        &cache.birch
                    } else {
                        &cache.placeholder
                    };
                    if let Some(birch) = asset {
                        for (mesh, material) in &birch.parts {
                            let tree = DetailTree {
                                pos: local(plant.position, anchor),
                                plant: plant.clone(),
                                base: birch.base,
                                height: birch.height,
                                crown: birch.crown,
                            };
                            let transform = tree_transform(&tree, state.detail_age);
                            commands.spawn((
                                Name::new(if resolved {
                                    "Grove birch / specified model"
                                } else {
                                    "Unresolved model / schematic dimensions"
                                }),
                                DetailMesh,
                                tree,
                                Mesh3d(mesh.clone()),
                                MeshMaterial3d(material.clone()),
                                transform,
                                RenderLayers::layer(LAYER),
                            ));
                        }
                    }
                }
                DetailObject::Paving(_, paving, points) => spawn_paving(
                    &mut commands,
                    &mut meshes,
                    &mut images,
                    &mut materials,
                    paving,
                    points,
                    anchor,
                ),
            }
        }
        // Neutral reference ground makes elevations legible; assembly layer
        // thicknesses are exposed above it. This is a material preview, not terrain.
        let size = (radius * 8.).clamp(20., 400.);
        commands.spawn((
            DetailMesh,
            Mesh3d(meshes.add(Plane3d::default().mesh().size(size, size))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(0.35, 0.42, 0.34),
                perceptual_roughness: 0.98,
                ..default()
            })),
            Transform::from_xyz(focus.x, -0.012, focus.z),
            RenderLayers::layer(LAYER),
        ));
    } else if state.is_changed() {
        for (tree, mut t) in &mut trees {
            *t = tree_transform(tree, state.detail_age);
        }
    }
    cache.revision = Some(e.doc.model.revision());
    if rebuild || state.is_changed() {
        let yaw = state.detail_orbit.x;
        let pitch = state.detail_orbit.y.clamp(0.08, 1.48);
        let distance = (cache.radius * 2.7 * state.detail_distance.clamp(0.3, 4.)).max(0.6);
        let offset = Vec3::new(
            yaw.cos() * pitch.cos(),
            pitch.sin(),
            yaw.sin() * pitch.cos(),
        ) * distance;
        *camera.1 =
            Transform::from_translation(cache.focus + offset).looking_at(cache.focus, Vec3::Y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concave_slab_has_exact_footprint_and_layer_elevations() {
        let origin = Point2 {
            x: 500_000.,
            y: 6_000_000.,
        };
        let pts =
            [(0., 0.), (4., 0.), (4., 2.), (2., 2.), (2., 4.), (0., 4.)].map(|(x, y)| Point2 {
                x: origin.x + x,
                y: origin.y + y,
            });
        let mesh = slab(&pts, origin, 0.03, 0.09, Vec2::new(0.2, 0.2), true).unwrap();
        let VertexAttributeValues::Float32x3(p) = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap()
        else {
            panic!("position format")
        };
        let mut area = 0.;
        let Indices::U32(ids) = mesh.indices().unwrap() else {
            panic!("indices")
        };
        for t in ids.as_chunks::<3>().0 {
            let a = Vec3::from_array(p[t[0] as usize]);
            let b = Vec3::from_array(p[t[1] as usize]);
            let c = Vec3::from_array(p[t[2] as usize]);
            if [a, b, c].iter().all(|v| (v.y - 0.09).abs() < 1e-6) {
                area += (b - a).cross(c - a).length() * 0.5;
            }
        }
        assert!((area - 12.).abs() < 1e-5);
        assert!(
            p.iter()
                .all(|v| v[0] >= 0. && v[0] <= 4. && v[2] >= -4. && v[2] <= 0.)
        );
        assert!(p.iter().any(|v| (v[1] - 0.03).abs() < 1e-6));
        let shifted = slab(
            &pts,
            origin.offset(-30., 7.),
            0.03,
            0.09,
            Vec2::new(0.2, 0.2),
            true,
        )
        .unwrap();
        assert_eq!(
            mesh.attribute(Mesh::ATTRIBUTE_UV_0),
            shifted.attribute(Mesh::ATTRIBUTE_UV_0)
        );
    }
    #[test]
    fn plant_dimensions_interpolate_independent_width_and_height() {
        let p = DetailedPlant {
            source_concept: 1,
            position: Point2::default(),
            species: "Betula pendula".into(),
            cultivar: None,
            model_key: "grove-birch".into(),
            planting_height_m: 2.,
            planting_crown_m: 1.,
            mature_height_m: 12.,
            mature_crown_m: 6.,
            growth_years: 20,
            specification: "example".into(),
            associated_material: None,
        };
        assert_eq!(dimensions(&p, 0.), (2., 1.));
        assert_eq!(dimensions(&p, 0.5), (7., 3.5));
        assert_eq!(dimensions(&p, 1.), (12., 6.));
        let tree = DetailTree {
            pos: Vec3::ZERO,
            plant: p,
            base: Vec3::new(0., -0.2, 0.),
            height: 10.,
            crown: 5.,
        };
        let t = tree_transform(&tree, 0.5);
        assert!((t.scale.y * 10. - 7.).abs() < 1e-5);
        assert!((t.scale.x * 5. - 3.5).abs() < 1e-5);
        assert!((t.translation.y + t.scale.y * tree.base.y).abs() < 1e-5);
    }
}
