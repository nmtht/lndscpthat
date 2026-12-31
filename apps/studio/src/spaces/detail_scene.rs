//! Document-owned 3D Detail viewport, using the same environmental renderer as Grove.
use super::{Editor, Space, visual::State};
use crate::grove::{Environment, PlantPart, ProjectGround, ProjectWetSurface};
use bevy::{
    asset::RenderAssetUsages,
    camera::{Exposure, Hdr, RenderTarget, visibility::RenderLayers},
    core_pipeline::tonemapping::Tonemapping,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    math::DVec3,
    mesh::{Indices, VertexAttributeValues},
    prelude::*,
    render::render_resource::{Extent3d, PrimitiveTopology, TextureDimension, TextureFormat},
};
use geometry::{Point2, Shape, polygon_area, triangulate};
use project::{Artifact, DetailedPaving, DetailedPlant, EntityId, Project};

pub(super) const LAYER: usize = 23;

const ASPECT: f32 = 1024. / 768.;
#[derive(Clone, Copy, Debug)]
struct PlantPickBounds {
    base: Vec3,
    height: f32,
    crown: f32,
    leaf_min: Vec3,
    leaf_max: Vec3,
}
#[derive(Resource, Clone, Debug)]
pub(super) struct DetailProjection {
    active: bool,
    camera: Transform,
    fov: f32,
    aspect: f32,
    near: f32,
    far: f32,
    anchor: Point2,
    birch: Option<PlantPickBounds>,
    foliage_visible: bool,
}
impl Default for DetailProjection {
    fn default() -> Self {
        let p = PerspectiveProjection::default();
        Self {
            active: false,
            camera: Transform::IDENTITY,
            fov: p.fov,
            aspect: ASPECT,
            near: p.near,
            far: p.far,
            anchor: Point2::default(),
            birch: None,
            foliage_visible: true,
        }
    }
}
#[derive(Clone, Copy)]
struct DetailRay {
    origin: DVec3,
    direction: DVec3,
}
impl DetailProjection {
    fn ray(&self, uv: Vec2) -> Option<DetailRay> {
        if !self.active || !uv.is_finite() {
            return None;
        }
        let tan = (self.fov * 0.5).tan();
        let view = Vec3::new(
            (uv.x * 2. - 1.) * tan * self.aspect,
            (1. - uv.y * 2.) * tan,
            -1.,
        );
        Some(DetailRay {
            origin: self.camera.translation.as_dvec3(),
            direction: (self.camera.rotation * view).try_normalize()?.as_dvec3(),
        })
    }
    fn visible_t(&self, ray: DetailRay, t: f64) -> bool {
        let depth = t * ray
            .direction
            .dot((self.camera.rotation * Vec3::NEG_Z).as_dvec3());
        t.is_finite() && depth >= f64::from(self.near) && depth <= f64::from(self.far)
    }
    /// uv is normalized to the aspect-fitted image: x right, y down.
    pub(super) fn ground(&self, uv: Vec2) -> Option<Point2> {
        let ray = self.ray(uv)?;
        if ray.direction.y.abs() < 1e-8 {
            return None;
        }
        let t = -ray.origin.y / ray.direction.y;
        if !self.visible_t(ray, t) {
            return None;
        }
        let p = ray.origin + ray.direction * t;
        let world = self.anchor.offset(p.x, -p.z);
        world.finite().then_some(world)
    }
    #[allow(dead_code)]
    pub(super) fn project(&self, point: Point2, elevation: f32) -> Option<Vec2> {
        if !self.active || !point.finite() || !elevation.is_finite() {
            return None;
        }
        let p = local(point, self.anchor) + Vec3::Y * elevation;
        let v = self.camera.rotation.inverse() * (p - self.camera.translation);
        let depth = -v.z;
        if depth < self.near || depth > self.far {
            return None;
        }
        let tan = (self.fov * 0.5).tan();
        let uv = Vec2::new(
            0.5 + 0.5 * v.x / (depth * tan * self.aspect),
            0.5 - 0.5 * v.y / (depth * tan),
        );
        uv.is_finite().then_some(uv)
    }
    pub(super) fn pick(&self, uv: Vec2, project: &Project, age: f32) -> Option<EntityId> {
        if !(0. ..=1.).contains(&uv.x) || !(0. ..=1.).contains(&uv.y) {
            return None;
        }
        let ray = self.ray(uv)?;
        project
            .records()
            .iter()
            .filter_map(|(id, artifact)| {
                let t = match artifact {
                    Artifact::Plant { plant } => plant_hit(
                        ray,
                        plant,
                        age,
                        self.anchor,
                        self.birch,
                        self.foliage_visible,
                    ),
                    Artifact::Paving { paving } => match &project.get(paving.boundary)?.shape {
                        Shape::Polygon { vertices } => {
                            paving_hit(ray, vertices, self.anchor, paving_height(paving))
                        }
                        _ => None,
                    },
                    _ => None,
                }?;
                self.visible_t(ray, t).then_some((t, *id))
            })
            .min_by(|(a, ida), (b, idb)| a.total_cmp(b).then_with(|| ida.cmp(idb)))
            .map(|(_, id)| id)
    }
}
fn local64(p: Point2, anchor: Point2) -> DVec3 {
    DVec3::new(p.x - anchor.x, 0., anchor.y - p.y)
}
fn ellipse_hit(ray: DetailRay, center: DVec3, radii: DVec3) -> Option<f64> {
    if !radii.is_finite() || radii.min_element() <= 0. {
        return None;
    }
    let o = (ray.origin - center) / radii;
    let d = ray.direction / radii;
    let a = d.length_squared();
    let b = o.dot(d);
    let c = o.length_squared() - 1.;
    let disc = b * b - a * c;
    if disc < 0. || a <= 1e-20 {
        return None;
    }
    [(-b - disc.sqrt()) / a, (-b + disc.sqrt()) / a]
        .into_iter()
        .find(|t| *t >= 0. && t.is_finite())
}
fn trunk_hit(ray: DetailRay, origin: DVec3, radius: f64, height: f64) -> Option<f64> {
    let o = ray.origin - origin;
    let d = ray.direction;
    let mut hits = Vec::with_capacity(4);
    let a = d.x * d.x + d.z * d.z;
    let b = o.x * d.x + o.z * d.z;
    let c = o.x * o.x + o.z * o.z - radius * radius;
    if a > 1e-14 {
        let disc = b * b - a * c;
        if disc >= 0. {
            for t in [(-b - disc.sqrt()) / a, (-b + disc.sqrt()) / a] {
                let y = o.y + d.y * t;
                if t >= 0. && y >= 0. && y <= height {
                    hits.push(t);
                }
            }
        }
    }
    if d.y.abs() > 1e-12 {
        for y in [0., height] {
            let t = (y - o.y) / d.y;
            let p = o + d * t;
            if t >= 0. && p.x * p.x + p.z * p.z <= radius * radius {
                hits.push(t);
            }
        }
    }
    hits.into_iter().min_by(f64::total_cmp)
}
fn plant_hit(
    ray: DetailRay,
    p: &DetailedPlant,
    age: f32,
    anchor: Point2,
    birch: Option<PlantPickBounds>,
    foliage_visible: bool,
) -> Option<f64> {
    let (h, c) = dimensions(p, age);
    let at = local64(p.position, anchor);
    if !model_resolved(p) {
        return ellipse_hit(
            ray,
            at + DVec3::Y * (f64::from(h) * 0.5),
            DVec3::new(f64::from(c) * 0.5, f64::from(h) * 0.5, f64::from(c) * 0.5),
        );
    }
    let b = birch?;
    let scale = DVec3::new(
        f64::from(c / b.crown),
        f64::from(h / b.height),
        f64::from(c / b.crown),
    );
    let center = at + ((b.leaf_min + b.leaf_max) * 0.5 - b.base).as_dvec3() * scale;
    let radii = ((b.leaf_max - b.leaf_min) * 0.5).as_dvec3() * scale;
    // Canopy ellipsoid approximates actual leaf bounds; trunk is finite.
    [
        foliage_visible
            .then(|| ellipse_hit(ray, center, radii * 1.08))
            .flatten(),
        trunk_hit(ray, at, (0.28 * scale.x).max(0.045), f64::from(h)),
    ]
    .into_iter()
    .flatten()
    .min_by(f64::total_cmp)
}
fn paving_height(p: &DetailedPaving) -> f64 {
    (p.thickness_mm + p.layers.iter().map(|l| l.thickness_mm).sum::<f64>()) / 1000.
}
fn polygon_contains(vertices: &[Point2], p: Point2) -> bool {
    let mut inside = false;
    for i in 0..vertices.len() {
        let a = vertices[i];
        let b = vertices[(i + 1) % vertices.len()];
        let (ax, ay, bx, by) = (a.x - p.x, a.y - p.y, b.x - p.x, b.y - p.y);
        let cross = ax * by - ay * bx;
        if cross.abs() <= 1e-8 * (bx - ax).hypot(by - ay).max(1.) && ax * bx + ay * by <= 1e-8 {
            return true;
        }
        if (ay > 0.) != (by > 0.) && ax + (bx - ax) * (-ay) / (by - ay) > 0. {
            inside = !inside;
        }
    }
    inside
}
fn paving_hit(ray: DetailRay, vertices: &[Point2], anchor: Point2, height: f64) -> Option<f64> {
    let mut nearest = None::<f64>;
    let mut accept = |t: f64| {
        if t.is_finite() && t >= 0. && nearest.is_none_or(|n| t < n) {
            nearest = Some(t);
        }
    };
    if ray.direction.y.abs() > 1e-12 {
        let t = (height - ray.origin.y) / ray.direction.y;
        let p = ray.origin + ray.direction * t;
        if t >= 0. && polygon_contains(vertices, anchor.offset(p.x, -p.z)) {
            accept(t);
        }
    }
    for i in 0..vertices.len() {
        let a = local64(vertices[i], anchor);
        let b = local64(vertices[(i + 1) % vertices.len()], anchor);
        let edge = b - a;
        let cross = |u: DVec3, v: DVec3| u.x * v.z - u.z * v.x;
        let den = cross(ray.direction, edge);
        if den.abs() < 1e-12 {
            continue;
        }
        let delta = a - ray.origin;
        let t = cross(delta, edge) / den;
        let u = cross(delta, ray.direction) / den;
        let y = ray.origin.y + ray.direction.y * t;
        if t >= 0. && (0. ..=1.).contains(&u) && (0. ..=height).contains(&y) {
            accept(t);
        }
    }
    nearest
}

#[derive(Resource)]
pub(super) struct DetailImage(pub Handle<Image>);
#[derive(Component)]
pub(super) struct DetailCamera;
#[derive(Component)]
pub(super) struct DetailMesh;
#[derive(Component)]
pub(super) struct DetailTree {
    id: EntityId,
    pos: Vec3,
    plant: DetailedPlant,
    base: Vec3,
    height: f32,
    crown: f32,
}
#[derive(Component)]
pub(super) struct DetailPaving(EntityId);
#[derive(Component)]
pub(super) struct DetailMarker {
    id: EntityId,
    base: Vec3,
    plant: Option<DetailedPlant>,
}
struct BirchAsset {
    pick: Option<PlantPickBounds>,
    parts: Vec<(Handle<Mesh>, Handle<StandardMaterial>, Option<PlantPart>)>,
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
    focus_id: Option<EntityId>,
    focus_epoch: u64,
    active: bool,
    anchor: Point2,
    revision: Option<u64>,
    valid: bool,
    focus: Vec3,
    radius: f32,
    birch: Option<BirchAsset>,
    placeholder: Option<BirchAsset>,
    ground: Option<(Handle<StandardMaterial>, ProjectGround)>,
}

pub(super) fn setup(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = images.add(Image::new_target_texture(
        1024,
        768,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.insert_resource(DetailImage(image.clone()));
    commands.init_resource::<DetailProjection>();
    commands.spawn((
        Name::new("Detail offscreen camera"),
        DetailCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            aspect_ratio: ASPECT,
            ..default()
        }),
        Camera {
            is_active: false,
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.7, 0.78, 0.82)),
            ..default()
        },
        RenderTarget::Image(image.into()),
        RenderLayers::layer(LAYER),
        Transform::from_xyz(10., 8., 10.).looking_at(Vec3::Y, Vec3::Y),
        Hdr,
        Msaa::Off,
        Tonemapping::AcesFitted,
        Exposure { ev100: 12.7 },
    ));
    commands.spawn((
        Name::new("Grove project sun"),
        DirectionalLight::default(),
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
        pick: None,
        parts: vec![(mesh, material, None)],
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
    let [wood, foliage, snow] = mats.map(|m| materials.add(m));
    let last = parts.len() - 1;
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
                if i > 0 && i < last {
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
        pick: Some(PlantPickBounds {
            base: Vec3::new(0., min.y, 0.),
            height,
            crown,
            leaf_min,
            leaf_max,
        }),
        parts: parts
            .into_iter()
            .enumerate()
            .map(|(i, m)| {
                (
                    meshes.add(m),
                    if i == 0 {
                        wood.clone()
                    } else if i == last {
                        snow.clone()
                    } else {
                        foliage.clone()
                    },
                    Some(if i == 0 {
                        PlantPart::Bark
                    } else if i == last {
                        PlantPart::Snow
                    } else {
                        PlantPart::Leaf(i - 1)
                    }),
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
    // Illustrative, distinct material-family tints; not certified samples.
    let key = key.to_lowercase();
    if key.contains("clay") || key.contains("brick") {
        Color::srgb(0.66, 0.30, 0.18)
    } else if key.contains("granite") {
        Color::srgb(0.44, 0.48, 0.54)
    } else if key.contains("sandstone") {
        Color::srgb(0.77, 0.63, 0.44)
    } else if key.contains("concrete") {
        Color::srgb(0.62, 0.62, 0.60)
    } else if key.contains("composite") {
        Color::srgb(0.39, 0.34, 0.30)
    } else if key.contains("thermowood") {
        Color::srgb(0.40, 0.23, 0.12)
    } else if key.contains("wood") || key.contains("deck") || key.contains("timber") {
        Color::srgb(0.58, 0.39, 0.23)
    } else if key.contains("sand") || key.contains("bed") {
        Color::srgb(0.72, 0.59, 0.39)
    } else if key.contains("crushed") || key.contains("gravel") {
        Color::srgb(0.46, 0.43, 0.40)
    } else if key.contains("base") || key.contains("drainage") {
        Color::srgb(0.36, 0.35, 0.32)
    } else if key.contains("stone") {
        Color::srgb(0.61, 0.58, 0.55)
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
#[allow(clippy::too_many_arguments)]
fn spawn_paving(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
    paving: &DetailedPaving,
    points: &[Point2],
    anchor: Point2,
    id: EntityId,
    preview: Vec3,
) {
    let layers = paving.layers.iter().rev();
    let mut y = 0.;
    for layer in layers {
        let top = y + (layer.thickness_mm / 1000.) as f32;
        if let Some(mesh) = slab(points, anchor, y, top, Vec2::ONE, false) {
            commands.spawn((
                DetailMesh,
                DetailPaving(id),
                Transform::from_translation(preview),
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
        let dry_color = material_color(&paving.material);
        let mat = materials.add(StandardMaterial {
            base_color: dry_color,
            base_color_texture: Some(tile_texture(images, paving)),
            perceptual_roughness: 0.83,
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        commands.spawn((
            DetailMesh,
            DetailPaving(id),
            Transform::from_translation(preview),
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(mat),
            ProjectWetSurface {
                dry_color,
                dry_roughness: 0.83,
            },
            RenderLayers::layer(LAYER),
        ));
    }
}

fn objects(project: &Project) -> Vec<DetailObject> {
    project
        .records()
        .iter()
        .filter_map(|(id, artifact)| match artifact {
            Artifact::Plant { plant } => Some(DetailObject::Plant(*id, plant.clone())),
            Artifact::Paving { paving } => match &project.get(paving.boundary)?.shape {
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

fn preview_delta(state: &State, id: EntityId) -> Vec3 {
    state
        .detail_preview_world
        .filter(|(target, delta)| *target == id && delta.finite())
        .map(|(_, delta)| Vec3::new(delta.x as f32, 0., -delta.y as f32))
        .unwrap_or(Vec3::ZERO)
}
fn marker_transform(marker: &DetailMarker, state: &State) -> Transform {
    let mut t = Transform::from_translation(marker.base + preview_delta(state, marker.id));
    if let Some(p) = &marker.plant {
        let (_, c) = dimensions(p, state.detail_age);
        let r = (c * 0.5 + 0.12).max(0.2);
        t.scale = Vec3::new(r, 1., r);
    }
    t
}
fn outline_mesh(points: &[Vec3], width: f32) -> Mesh {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let side = Vec3::Y.cross(b - a).normalize_or_zero() * width * 0.5;
        let v = [a - side, b - side, b + side, a + side];
        let k = positions.len() as u32;
        positions.extend(v.map(|p| p.to_array()));
        normals.extend([[0., 1., 0.]; 4]);
        uvs.extend([[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
        indices.extend([k, k + 2, k + 1, k, k + 3, k + 2]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}
fn spawn_marker(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    object: &DetailObject,
    anchor: Point2,
    state: &State,
) {
    let (marker, points, width): (_, Vec<Vec3>, _) = match object {
        DetailObject::Plant(id, p) => {
            let points = (0..48)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 48.;
                    Vec3::new(a.cos(), 0., a.sin())
                })
                .collect();
            (
                DetailMarker {
                    id: *id,
                    base: local(p.position, anchor) + Vec3::Y * 0.04,
                    plant: Some(p.clone()),
                },
                points,
                0.065,
            )
        }
        DetailObject::Paving(id, p, points) => {
            let elevation = paving_height(p) as f32 + 0.012;
            (
                DetailMarker {
                    id: *id,
                    base: Vec3::ZERO,
                    plant: None,
                },
                points
                    .iter()
                    .map(|pt| local(*pt, anchor) + Vec3::Y * elevation)
                    .collect(),
                0.05,
            )
        }
    };
    let transform = marker_transform(&marker, state);
    commands.spawn((
        Name::new("Detail selection outline"),
        DetailMesh,
        marker,
        Mesh3d(meshes.add(outline_mesh(&points, width))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(1., 0.73, 0.16),
            unlit: true,
            double_sided: true,
            cull_mode: None,
            ..default()
        })),
        transform,
        RenderLayers::layer(LAYER),
        bevy::light::NotShadowCaster,
    ));
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update(
    mut commands: Commands,
    e: Res<Editor>,
    state: Res<State>,
    mut projection: ResMut<DetailProjection>,
    mut environment: ResMut<Environment>,
    mut cache: Local<DetailCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut camera: Single<
        (&mut Camera, &mut Transform, &Projection),
        (With<DetailCamera>, Without<DetailMesh>),
    >,
    old: Query<Entity, With<DetailMesh>>,
    markers: Query<Entity, With<DetailMarker>>,
    mut transforms: Query<
        (
            Option<&DetailTree>,
            Option<&DetailPaving>,
            Option<&DetailMarker>,
            &mut Transform,
        ),
        (With<DetailMesh>, Without<DetailCamera>),
    >,
) {
    let active = e.doc.active == Space::Detail && state.detail_3d;
    if *environment != state.detail_environment {
        *environment = state.detail_environment;
    }
    if camera.0.is_active != active {
        camera.0.is_active = active;
    }
    if !active {
        if projection.active {
            projection.active = false;
        }
        cache.active = false;
        return;
    }
    let entering = !cache.active;
    let selected = state.choice_record(Space::Detail);
    let data_changed =
        !cache.valid || cache.revision != Some(e.doc.model.revision()) || e.is_changed();
    let next = data_changed.then(|| objects(&e.doc.model));
    let objects_changed = next.as_ref().is_some_and(|o| *o != cache.objects);
    if let Some(next) = next.filter(|_| objects_changed) {
        cache.objects = next;
    }
    let focus_changed = entering
        || !cache.valid
        || cache.focus_id != state.detail_focus
        || cache.focus_epoch != state.detail_focus_epoch;
    let rebuild = !cache.valid || focus_changed || objects_changed;
    let selected_changed = cache.selected != selected;
    if focus_changed {
        let anchor = cache
            .objects
            .iter()
            .find(|o| Some(o.id()) == state.detail_focus)
            .or_else(|| cache.objects.first())
            .and_then(|o| o.points().first().copied())
            .unwrap_or(e.doc.model.frame().origin);
        cache.anchor = anchor;
        let (focus, radius) = extents(&cache.objects, state.detail_focus, anchor);
        cache.focus = focus;
        cache.radius = radius;
        cache.focus_id = state.detail_focus;
        cache.focus_epoch = state.detail_focus_epoch;
    }
    let anchor = cache.anchor;
    if rebuild {
        for id in &old {
            commands.entity(id).despawn();
        }
        cache.valid = true;
        if cache.birch.is_none()
            && cache
                .objects
                .iter()
                .any(|o| matches!(o,DetailObject::Plant(_,p) if model_resolved(p)))
        {
            cache.birch = Some(birch_asset(&mut meshes, &mut materials, &mut images));
        }
        if cache.placeholder.is_none()
            && cache
                .objects
                .iter()
                .any(|o| matches!(o,DetailObject::Plant(_,p) if !model_resolved(p)))
        {
            cache.placeholder = Some(placeholder_asset(&mut meshes, &mut materials));
        }
        for object in &cache.objects {
            match object {
                DetailObject::Plant(id, plant) => {
                    let resolved = model_resolved(plant);
                    let asset = if resolved {
                        &cache.birch
                    } else {
                        &cache.placeholder
                    };
                    if let Some(birch) = asset {
                        for (mesh, material, part) in &birch.parts {
                            let tree = DetailTree {
                                id: *id,
                                pos: local(plant.position, anchor),
                                plant: plant.clone(),
                                base: birch.base,
                                height: birch.height,
                                crown: birch.crown,
                            };
                            let mut transform = tree_transform(&tree, state.detail_age);
                            transform.translation += preview_delta(&state, *id);
                            let mut entity = commands.spawn((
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
                            if let Some(part) = part {
                                entity.insert((*part, Visibility::Hidden));
                            }
                        }
                    }
                }
                DetailObject::Paving(id, paving, points) => spawn_paving(
                    &mut commands,
                    &mut meshes,
                    &mut images,
                    &mut materials,
                    paving,
                    points,
                    anchor,
                    *id,
                    preview_delta(&state, *id),
                ),
            }
        }
        // The project owns all real plants. The environment is an unmodelled
        // horizontal reference datum, using Grove's scanned PBR materials.
        if cache.ground.is_none() {
            let (material, ground) = crate::grove::ground_assets(&mut images);
            cache.ground = Some((materials.add(material), ground));
        }
        let ground = cache.ground.as_ref().expect("project ground");
        let (center, project_radius) = extents(&cache.objects, None, anchor);
        let size = (project_radius * 8.).clamp(130., 2000.);
        commands.spawn((
            Name::new("Project datum / Grove scanned ground"),
            DetailMesh,
            ground.1.clone(),
            Mesh3d(meshes.add(ProjectGround::mesh(size))),
            MeshMaterial3d(ground.0.clone()),
            Transform::from_xyz(center.x, -0.012, center.z),
            RenderLayers::layer(LAYER),
        ));
        let counts =
            cache
                .objects
                .iter()
                .fold((0, 0, 0), |(plants, resolved, paving), o| match o {
                    DetailObject::Plant(_, p) => (
                        plants + 1,
                        resolved + usize::from(model_resolved(p)),
                        paving,
                    ),
                    DetailObject::Paving(..) => (plants, resolved, paving + 1),
                });
        info!(
            "Project 3D: {} detailed plant records ({} modelled, {} unresolved), {} paving records; no demo plants",
            counts.0,
            counts.1,
            counts.0 - counts.1,
            counts.2
        );
    } else if selected_changed {
        for id in &markers {
            commands.entity(id).despawn();
        }
    }
    if (rebuild || selected_changed)
        && let Some(object) = cache.objects.iter().find(|o| Some(o.id()) == selected)
    {
        spawn_marker(
            &mut commands,
            &mut meshes,
            &mut materials,
            object,
            anchor,
            &state,
        );
    }
    if !rebuild && state.is_changed() {
        for (tree, paving, marker, mut t) in &mut transforms {
            if let Some(tree) = tree {
                *t = tree_transform(tree, state.detail_age);
                t.translation += preview_delta(&state, tree.id);
            } else if let Some(paving) = paving {
                t.translation = preview_delta(&state, paving.0);
            } else if let Some(marker) = marker {
                *t = marker_transform(marker, &state);
            }
        }
    }
    cache.revision = Some(e.doc.model.revision());
    cache.selected = selected;
    cache.active = true;
    if focus_changed || state.is_changed() {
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
    if let Projection::Perspective(p) = camera.2 {
        *projection = DetailProjection {
            active: true,
            camera: *camera.1,
            fov: p.fov,
            aspect: p.aspect_ratio,
            near: p.near,
            far: p.far,
            anchor,
            birch: cache.birch.as_ref().and_then(|b| b.pick),
            foliage_visible: crate::grove::project_foliage_visible(state.detail_environment.season),
        };
    }
}

/// Only enabled by the explicit PROJECT_WEATHER_QA Studio demo path. Verify
/// actual mesh entities against the live authoritative document, not a count
/// copied from records. Multiple mesh parts intentionally share one instance ID.
pub(super) fn verify_project_render(
    e: Res<Editor>,
    state: Res<State>,
    projection: Res<DetailProjection>,
    trees: Query<(&DetailTree, &Transform, &Visibility, Option<&PlantPart>)>,
    paving: Query<&DetailPaving>,
    mut previous: Local<Option<(u64, u32, i32, u8)>>,
    mut verified: Local<bool>,
) {
    if !projection.active {
        *previous = None;
        return;
    }
    let key = (
        e.doc.model.revision(),
        state.detail_age.to_bits(),
        state.detail_environment.season,
        state.detail_environment.weather,
    );
    // Let deferred mesh creation and season material updates settle for a frame.
    if *previous != Some(key) {
        *previous = Some(key);
        *verified = false;
        return;
    }
    if *verified {
        return;
    }
    *verified = true;
    let mut ids = std::collections::BTreeMap::<EntityId, Vec<Option<PlantPart>>>::new();
    let mut visible_leaves = 0;
    let mut visible_snow = 0;
    for (tree, transform, visibility, part) in &trees {
        let Some(Artifact::Plant { plant }) = e.doc.model.record(tree.id) else {
            panic!("Unmanaged project tree {}", tree.id)
        };
        assert_eq!(plant, &tree.plant);
        assert!(matches!(
            e.doc.model.record(plant.source_concept),
            Some(Artifact::Symbol { .. })
        ));
        let anchor = local(plant.position, projection.anchor);
        let placement = transform.translation + tree.base * transform.scale;
        assert!(placement.distance(anchor) < 1e-4);
        let (height, crown) = dimensions(plant, state.detail_age);
        assert!((transform.scale.y * tree.height - height).abs() < 1e-4);
        assert!((transform.scale.x * tree.crown - crown).abs() < 1e-4);
        ids.entry(tree.id).or_default().push(part.copied());
        if *visibility != Visibility::Hidden {
            visible_leaves += usize::from(matches!(part, Some(PlantPart::Leaf(_))));
            visible_snow += usize::from(matches!(part, Some(PlantPart::Snow)));
        }
    }
    let expected = objects(&e.doc.model);
    let plants = expected
        .iter()
        .filter(|o| matches!(o, DetailObject::Plant(..)))
        .count();
    assert_eq!(ids.len(), plants);
    for o in &expected {
        if let DetailObject::Plant(id, p) = o {
            let parts = ids.get(id).expect("missing actual plant mesh");
            if model_resolved(p) {
                assert_eq!(
                    parts
                        .iter()
                        .filter(|p| **p == Some(PlantPart::Bark))
                        .count(),
                    1
                );
                assert_eq!(
                    parts
                        .iter()
                        .filter(|p| **p == Some(PlantPart::Snow))
                        .count(),
                    1
                );
                let leaves = parts
                    .iter()
                    .filter_map(|p| match p {
                        Some(PlantPart::Leaf(i)) => Some(*i),
                        _ => None,
                    })
                    .collect::<std::collections::BTreeSet<_>>();
                assert_eq!(
                    leaves.len() + 2,
                    parts.len(),
                    "duplicate plant geometry parts"
                );
                assert!(!leaves.is_empty());
            } else {
                assert_eq!(parts, &[None]);
            }
        }
        if let DetailObject::Paving(id, p, _) = o {
            assert_eq!(
                paving.iter().filter(|part| part.0 == *id).count(),
                p.layers.len() + 1
            );
        }
    }
    if state.detail_environment.season == 18 {
        assert_eq!(visible_leaves, 0);
        assert!(visible_snow > 0);
    }
    if state.detail_environment.season == 175 {
        assert!(visible_leaves > 0);
        assert_eq!(visible_snow, 0);
    }
    println!(
        "Actual project mesh QA: {} plant IDs {:?}; {} visible foliage groups; {} visible snow groups; exact source/model/position/height/crown; age {:.2}; season {}; weather {}",
        ids.len(),
        ids.keys().collect::<Vec<_>>(),
        visible_leaves,
        visible_snow,
        state.detail_age,
        state.detail_environment.season,
        state.detail_environment.weather
    );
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
            id: 1,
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
    fn snapshot(anchor: Point2) -> DetailProjection {
        DetailProjection {
            active: true,
            camera: Transform::from_xyz(0., 20., 0.).looking_at(Vec3::ZERO, Vec3::NEG_Z),
            anchor,
            ..default()
        }
    }
    #[test]
    fn center_ray_and_inverse_ground_at_projected_crs() {
        let origin = Point2::new(500_000., 6_000_000.);
        let projection = snapshot(origin);
        assert!(
            projection
                .ground(Vec2::splat(0.5))
                .unwrap()
                .distance(origin)
                < 1e-5
        );
        let p = origin.offset(2.411, -1.827);
        let uv = projection.project(p, 0.).unwrap();
        assert!(projection.ground(uv).unwrap().distance(p) < 0.0001);
        assert!(
            DetailProjection::default()
                .ground(Vec2::splat(0.5))
                .is_none()
        );
        let grazing = DetailProjection {
            camera: Transform::from_xyz(0., 20., 0.),
            ..projection
        };
        assert!(grazing.ground(Vec2::splat(0.5)).is_none());
    }
    #[test]
    fn ray_hits_exact_concave_paving_top_and_side() {
        let origin = Point2::new(500_000., 6_000_000.);
        let pts = [(0., 0.), (4., 0.), (4., 2.), (2., 2.), (2., 4.), (0., 4.)]
            .map(|(x, y)| origin.offset(x, y));
        let ray = |x, z| DetailRay {
            origin: DVec3::new(x, 10., z),
            direction: DVec3::NEG_Y,
        };
        assert!((paving_hit(ray(1., -3.), &pts, origin, 0.24).unwrap() - 9.76).abs() < 1e-8);
        assert!(paving_hit(ray(3., -3.), &pts, origin, 0.24).is_none());
        let side = DetailRay {
            origin: DVec3::new(-2., 0.12, -1.),
            direction: DVec3::X,
        };
        assert!((paving_hit(side, &pts, origin, 0.24).unwrap() - 2.).abs() < 1e-8);
    }
    #[test]
    fn pick_prefers_nearest_rendered_record_and_ignores_concept() {
        use project::{
            AssemblyLayer, Command, ConceptKind, ConceptSymbol, Crs, PavingDraft, PavingKind,
            SurfaceDraft,
        };
        let origin = Point2::new(500_000., 6_000_000.);
        let mut project = Project::new(
            Crs::Local {
                name: "test".into(),
            },
            origin,
        )
        .unwrap();
        let pts = vec![
            origin.offset(-3., -3.),
            origin.offset(3., -3.),
            origin.offset(3., 3.),
            origin.offset(-3., 3.),
        ];
        project
            .execute(Command::CreateConceptSurface(SurfaceDraft {
                vertices: pts,
                label: "Idea".into(),
                note: None,
                tint: [120, 120, 120],
                texture_ref: None,
            }))
            .unwrap();
        let source = project.records().last().unwrap().0;
        project
            .execute(Command::CreateDetailedPaving(PavingDraft {
                source_surface: source,
                kind: PavingKind::UnitPaving,
                material: "Stone".into(),
                format_mm: [200., 100.],
                pattern: "Running bond".into(),
                thickness_mm: 60.,
                layers: vec![AssemblyLayer {
                    material: "Base".into(),
                    thickness_mm: 150.,
                }],
                specification: "Test".into(),
            }))
            .unwrap();
        let paving = project.records().last().unwrap().0;
        let concept = project
            .execute(Command::Append(Artifact::Symbol {
                symbol: ConceptSymbol {
                    kind: ConceptKind::Tree,
                    label: "Tree".into(),
                    position: origin,
                    diameter_m: 2.,
                    note: None,
                },
            }))
            .unwrap()
            .id;
        let plant = DetailedPlant {
            source_concept: concept,
            position: origin,
            species: "Unknown tree".into(),
            cultivar: None,
            model_key: "unresolved/model".into(),
            planting_height_m: 2.,
            planting_crown_m: 1.,
            mature_height_m: 5.,
            mature_crown_m: 2.,
            growth_years: 10,
            specification: "Test".into(),
            associated_material: None,
        };
        let plant_id = project
            .execute(Command::Append(Artifact::Plant { plant }))
            .unwrap()
            .id;
        let projection = snapshot(origin);
        assert_eq!(
            projection.pick(Vec2::splat(0.5), &project, 0.5),
            Some(plant_id)
        );
        let uv = projection.project(origin.offset(2.5, 2.5), 0.21).unwrap();
        assert_eq!(projection.pick(uv, &project, 0.5), Some(paving));
        let uv = projection.project(origin.offset(5., 5.), 0.).unwrap();
        assert_eq!(projection.pick(uv, &project, 0.5), None);
        // The project renderer enumerates authored Detail objects only.
        // An unresolved model remains one logical instance, never another tree.
        let original = objects(&project);
        assert_eq!(
            original.iter().map(DetailObject::id).collect::<Vec<_>>(),
            vec![paving, plant_id]
        );
        let Some(Artifact::Plant { plant }) = project.record(plant_id) else {
            panic!()
        };
        let mut moved = plant.clone();
        assert!(!model_resolved(&moved));
        moved.position = moved.position.offset(3.125, -2.);
        project
            .execute(Command::ReplaceRecord {
                id: plant_id,
                item: Artifact::Plant {
                    plant: moved.clone(),
                },
            })
            .unwrap();
        assert!(
            matches!(objects(&project).last(), Some(DetailObject::Plant(id,p)) if *id==plant_id && *p==moved)
        );
        let reopened = Project::from_json(&project.to_json().unwrap()).unwrap();
        assert!(objects(&reopened) == objects(&project));
        project.undo().unwrap();
        assert!(objects(&project) == original);
        project.redo().unwrap();
        assert!(objects(&project) == objects(&reopened));
    }
}
