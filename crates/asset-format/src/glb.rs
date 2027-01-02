use super::*;
use glam::{DMat4, DVec3};
use gltf::{
    buffer::Source as BufferSource,
    image::Source as ImageSource,
    mesh::{Mode, Semantic},
};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: [f32; 3],
    pub max: [f32; 3],
}
impl Aabb {
    fn empty() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }
    fn include(&mut self, p: [f32; 3]) {
        for (k, x) in p.into_iter().enumerate() {
            self.min[k] = self.min[k].min(x);
            self.max[k] = self.max[k].max(x)
        }
    }
    pub fn dimensions_m(&self) -> [f64; 3] {
        [0, 2, 1].map(|k| f64::from(self.max[k]) - f64::from(self.min[k]))
    }
    pub fn base_pivot_m(&self) -> [f64; 3] {
        [
            (f64::from(self.min[0]) + f64::from(self.max[0])) * 0.5,
            f64::from(self.min[1]),
            (f64::from(self.min[2]) + f64::from(self.max[2])) * 0.5,
        ]
    }
}
#[derive(Clone, Debug)]
pub struct DecodedMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Option<Vec<[f32; 4]>>,
    pub uv0: Option<Vec<[f32; 2]>>,
    pub indices: Vec<u32>,
    pub material_index: usize,
    pub aabb: Aabb,
}
#[derive(Clone, Debug)]
pub struct DecodedModel {
    pub min_screen_fraction: f32,
    pub primitives: Vec<DecodedMesh>,
    pub materials: Vec<DecodedMaterial>,
    pub aabb: Aabb,
}
pub fn inspect_glb(bytes: &[u8]) -> Result<Aabb> {
    let mut c = TextureCache::default();
    Ok(decode_glb(
        bytes,
        [0.; 3],
        0.,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &mut c,
    )?
    .aabb)
}
fn unsupported(s: &str) -> AssetError {
    err(format!("GLB: не поддерживается {s}"))
}
fn view<'a>(v: gltf::buffer::View<'_>, bin: &'a [u8]) -> Result<&'a [u8]> {
    let start = v.offset();
    let end = start
        .checked_add(v.length())
        .ok_or_else(|| err("GLB переполнение bufferView"))?;
    bin.get(start..end)
        .ok_or_else(|| err("GLB bufferView вне BIN"))
}
fn png_or_jpeg(mime: &str) -> Result<()> {
    if ["image/png", "image/jpeg"].contains(&mime) {
        Ok(())
    } else {
        Err(unsupported("формат изображения"))
    }
}
fn texture(
    t: gltf::Texture<'_>,
    coord: u32,
    srgb: bool,
    bin: &[u8],
    cache: &mut TextureCache,
) -> Result<DecodedTexture> {
    if coord != 0 {
        return Err(unsupported("UV кроме TEXCOORD_0"));
    }
    let sampler = t.sampler();
    use gltf::texture::{MagFilter, MinFilter, WrappingMode};
    if sampler.wrap_s() != WrappingMode::Repeat
        || sampler.wrap_t() != WrappingMode::Repeat
        || sampler.mag_filter().is_some_and(|x| x != MagFilter::Linear)
        || sampler
            .min_filter()
            .is_some_and(|x| x != MinFilter::LinearMipmapLinear)
    {
        return Err(unsupported("нестандартный sampler"));
    }
    match t.source().source() {
        ImageSource::View { view: v, mime_type } => {
            png_or_jpeg(mime_type)?;
            cache.decode(view(v, bin)?, mime_type, srgb)
        }
        ImageSource::Uri { .. } => Err(unsupported("URI изображения")),
    }
}
fn material(
    m: gltf::Material<'_>,
    bin: &[u8],
    cache: &mut TextureCache,
) -> Result<DecodedMaterial> {
    let p = m.pbr_metallic_roughness();
    let alpha_mode = match m.alpha_mode() {
        gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
        gltf::material::AlphaMode::Mask => AlphaMode::Mask,
        gltf::material::AlphaMode::Blend => AlphaMode::Blend,
    };
    let spec = MaterialSpec {
        base_color: p.base_color_factor(),
        metallic: p.metallic_factor(),
        roughness: p.roughness_factor(),
        emissive: m.emissive_factor(),
        alpha_mode,
        alpha_cutoff: m.alpha_cutoff().unwrap_or(0.5),
        double_sided: m.double_sided(),
        ..Default::default()
    };
    spec.validate()?;
    let base = p
        .base_color_texture()
        .map(|t| texture(t.texture(), t.tex_coord(), true, bin, cache))
        .transpose()?;
    let mr = p
        .metallic_roughness_texture()
        .map(|t| texture(t.texture(), t.tex_coord(), false, bin, cache))
        .transpose()?;
    let normal = m
        .normal_texture()
        .map(|t| {
            if t.scale() != 1. {
                return Err(unsupported("normalTexture.scale не равен 1"));
            }
            texture(t.texture(), t.tex_coord(), false, bin, cache)
        })
        .transpose()?;
    let ao = m
        .occlusion_texture()
        .map(|t| {
            if t.strength() != 1. {
                return Err(unsupported("occlusionTexture.strength не равен 1"));
            }
            texture(t.texture(), t.tex_coord(), false, bin, cache)
        })
        .transpose()?;
    let emissive = m
        .emissive_texture()
        .map(|t| texture(t.texture(), t.tex_coord(), true, bin, cache))
        .transpose()?;
    Ok(DecodedMaterial {
        base_color: spec.base_color,
        metallic: spec.metallic,
        roughness: spec.roughness,
        emissive: spec.emissive,
        alpha_mode,
        alpha_cutoff: spec.alpha_cutoff,
        double_sided: spec.double_sided,
        base_color_texture: base,
        metallic_roughness_texture: mr,
        normal_texture: normal,
        occlusion_texture: ao,
        emissive_texture: emissive,
    })
}
fn preflight(bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_RESOURCE_BYTES || bytes.len() < 20 || bytes.get(..4) != Some(b"glTF") {
        return Err(err("Неверный GLB или превышен размер"));
    }
    let read = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().expect("checked header"));
    if read(4) != 2 || read(8) as usize != bytes.len() {
        return Err(err("GLB версия/длина"));
    }
    let n = read(12) as usize;
    if n == 0 || n > 1024 * 1024 || !n.is_multiple_of(4) || read(16) != 0x4e4f534a {
        return Err(err("Неверный GLB JSON chunk"));
    }
    let end = 20usize.checked_add(n).ok_or_else(|| err("GLB размер"))?;
    let j = bytes
        .get(20..end)
        .ok_or_else(|| err("Обрезанный GLB JSON"))?;
    if bytes.len() < end + 8
        || read(end + 4) != 0x004e4942
        || !((read(end) as usize).is_multiple_of(4))
        || end + 8 + read(end) as usize != bytes.len()
    {
        return Err(err("GLB ожидается ровно JSON и BIN"));
    }
    let v: serde_json::Value =
        serde_json::from_slice(j).map_err(|e| err(format!("GLB JSON: {e}")))?;
    let obj = v.as_object().ok_or_else(|| err("GLB JSON object"))?;
    let empty = |n: &str| {
        obj.get(n)
            .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
    };
    for n in [
        "animations",
        "skins",
        "cameras",
        "extensionsUsed",
        "extensionsRequired",
    ] {
        if !empty(n) {
            return Err(unsupported(n));
        }
    }
    fn forbid(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::Object(m) => m.iter().any(|(k, v)| {
                [
                    "uri",
                    "sparse",
                    "extensions",
                    "targets",
                    "weights",
                    "skin",
                    "camera",
                ]
                .contains(&k.as_str())
                    || forbid(v)
            }),
            serde_json::Value::Array(a) => a.iter().any(forbid),
            _ => false,
        }
    }
    if forbid(&v) {
        return Err(unsupported(
            "URI, расширения, sparse, morph, skin или camera",
        ));
    }
    for (name, max) in [
        ("nodes", 128),
        ("meshes", 64),
        ("materials", 32),
        ("images", 64),
        ("textures", 64),
        ("samplers", 64),
        ("bufferViews", 512),
        ("accessors", 512),
        ("scenes", 1),
        ("buffers", 1),
    ] {
        if obj
            .get(name)
            .is_some_and(|x| x.as_array().is_none_or(|a| a.len() > max))
        {
            return Err(err(format!("GLB бюджет {name}")));
        }
    }
    Ok(())
}
pub(crate) fn decode_glb(
    bytes: &[u8],
    pivot: [f64; 3],
    min_screen_fraction: f32,
    overrides: &BTreeMap<u32, MaterialSpec>,
    resources: &BTreeMap<&str, &[u8]>,
    cache: &mut TextureCache,
) -> Result<DecodedModel> {
    preflight(bytes)?;
    let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| err(format!("GLB: {e}")))?;
    let bin = gltf.blob.as_deref().ok_or_else(|| err("GLB без BIN"))?;
    let doc = &gltf.document;
    let buffer = doc.buffers().next().ok_or_else(|| err("GLB без buffer"))?;
    if !matches!(buffer.source(), BufferSource::Bin)
        || buffer.length() > bin.len()
        || bin.len() - buffer.length() > 3
    {
        return Err(err("GLB длина buffer"));
    }
    let bin = &bin[..buffer.length()];
    for v in doc.views() {
        view(v, bin)?;
    }
    for a in doc.accessors() {
        let v = a.view().ok_or_else(|| err("GLB accessor без bufferView"))?;
        let size = a.size();
        let stride = v.stride().unwrap_or(size);
        if stride < size
            || a.count() == 0
            || a.count() > 1_200_000
            || a.offset()
                .checked_add(
                    (a.count() - 1)
                        .checked_mul(stride)
                        .ok_or_else(|| err("GLB accessor overflow"))?,
                )
                .and_then(|v| v.checked_add(size))
                .is_none_or(|x| x > v.length())
            || !(v.offset() + a.offset()).is_multiple_of(a.data_type().size())
            || !stride.is_multiple_of(a.data_type().size())
        {
            return Err(err(
                "GLB accessor вне буфера или несовместимое выравнивание",
            ));
        }
    }
    for img in doc.images() {
        match img.source() {
            ImageSource::View { view: v, mime_type } => {
                png_or_jpeg(mime_type)?;
                cache.decode(view(v, bin)?, mime_type, false)?;
            }
            ImageSource::Uri { .. } => return Err(unsupported("URI")),
        }
    }
    let mut materials = vec![];
    for m in doc.materials() {
        let i = m.index().expect("listed material") as u32;
        materials.push(if let Some(spec) = overrides.get(&i) {
            cache.decode_spec(spec, resources)?
        } else {
            material(m, bin, cache)?
        });
    }
    if overrides.keys().any(|i| *i as usize >= materials.len()) {
        return Err(err("Индекс переопределения материала вне GLB"));
    }
    let default_index = materials.len();
    materials.push(DecodedMaterial {
        base_color: [1.; 4],
        metallic: 1.,
        roughness: 1.,
        emissive: [0.; 3],
        alpha_mode: AlphaMode::Opaque,
        alpha_cutoff: 0.5,
        double_sided: false,
        base_color_texture: None,
        metallic_roughness_texture: None,
        normal_texture: None,
        occlusion_texture: None,
        emissive_texture: None,
    });
    let scene = doc
        .default_scene()
        .or_else(|| doc.scenes().next())
        .ok_or_else(|| err("GLB без сцены"))?;
    let mut state = Traverse {
        bin,
        materials: &materials,
        default_index,
        pivot: DVec3::from_array(pivot),
        seen: std::collections::BTreeSet::new(),
        primitives: vec![],
        aabb: Aabb::empty(),
        vertices: 0,
        triangles: 0,
    };
    for node in scene.nodes() {
        state.node(node, DMat4::IDENTITY, 0)?
    }
    if state.seen.len() != doc.nodes().count() || state.primitives.is_empty() {
        return Err(err("GLB недостижимые узлы или пустая сцена"));
    }
    let Traverse {
        primitives, aabb, ..
    } = state;
    Ok(DecodedModel {
        min_screen_fraction,
        primitives,
        materials,
        aabb,
    })
}
struct Traverse<'a> {
    bin: &'a [u8],
    materials: &'a [DecodedMaterial],
    default_index: usize,
    pivot: DVec3,
    seen: std::collections::BTreeSet<usize>,
    primitives: Vec<DecodedMesh>,
    aabb: Aabb,
    vertices: usize,
    triangles: usize,
}
impl Traverse<'_> {
    fn node(&mut self, node: gltf::Node<'_>, parent: DMat4, depth: usize) -> Result<()> {
        if depth > 32 || !self.seen.insert(node.index()) {
            return Err(err("GLB цикл, повторный родитель или глубина"));
        }
        let local = DMat4::from_cols_array_2d(&node.transform().matrix().map(|c| c.map(f64::from)));
        let world = parent * local;
        let det = world.determinant();
        if !world.is_finite()
            || !det.is_finite()
            || det.abs() < 1e-12
            || world.x_axis.w != 0.
            || world.y_axis.w != 0.
            || world.z_axis.w != 0.
            || world.w_axis.w != 1.
        {
            return Err(err("GLB вырожденная/неаффинная трансформация"));
        }
        let normal = world.inverse().transpose();
        if let Some(mesh) = node.mesh() {
            for p in mesh.primitives() {
                if self.primitives.len() >= 64
                    || p.mode() != Mode::Triangles
                    || p.indices().is_none()
                {
                    return Err(unsupported(
                        "только индексированные TRIANGLES, ≤64 primitives",
                    ));
                }
                use gltf::accessor::{DataType, Dimensions};
                for (s, a) in p.attributes() {
                    let valid = match s {
                        Semantic::Positions | Semantic::Normals => {
                            a.data_type() == DataType::F32
                                && a.dimensions() == Dimensions::Vec3
                                && !a.normalized()
                        }
                        Semantic::Tangents => {
                            a.data_type() == DataType::F32
                                && a.dimensions() == Dimensions::Vec4
                                && !a.normalized()
                        }
                        Semantic::TexCoords(0) => {
                            a.dimensions() == Dimensions::Vec2
                                && ((a.data_type() == DataType::F32 && !a.normalized())
                                    || (matches!(a.data_type(), DataType::U8 | DataType::U16)
                                        && a.normalized()))
                        }
                        _ => false,
                    };
                    if !valid {
                        return Err(unsupported("тип или атрибут вершины"));
                    }
                }
                let index_accessor = p.indices().ok_or_else(|| err("GLB indices"))?;
                if index_accessor.dimensions() != Dimensions::Scalar
                    || index_accessor.normalized()
                    || !matches!(
                        index_accessor.data_type(),
                        DataType::U8 | DataType::U16 | DataType::U32
                    )
                {
                    return Err(err("GLB неправильный тип индексов"));
                }
                let n = p
                    .get(&Semantic::Positions)
                    .ok_or_else(|| err("GLB POSITION"))?
                    .count();
                let ni = p.indices().ok_or_else(|| err("GLB indices"))?.count();
                if ni % 3 != 0
                    || self.vertices.checked_add(n).is_none_or(|x| x > 500_000)
                    || self
                        .triangles
                        .checked_add(ni / 3)
                        .is_none_or(|x| x > 250_000)
                {
                    return Err(err("GLB геометрический бюджет"));
                }
                self.vertices += n;
                self.triangles += ni / 3;
                let r = p.reader(|b| if b.index() == 0 { Some(self.bin) } else { None });
                let mut b = Aabb::empty();
                let mut source_bounds = Aabb::empty();
                let positions = r
                    .read_positions()
                    .ok_or_else(|| err("POSITION должен быть float3"))?
                    .map(|p| {
                        if p.iter().any(|x| !x.is_finite()) {
                            return Err(err("GLB не конечная позиция"));
                        }
                        source_bounds.include(p);
                        let q = world.transform_point3(DVec3::from_array(p.map(f64::from)))
                            - self.pivot;
                        if !q.is_finite() || q.abs().max_element() > 1e6 {
                            return Err(err("GLB позиция не конечна/вне диапазона"));
                        }
                        let q = q.as_vec3().to_array();
                        b.include(q);
                        self.aabb.include(q);
                        Ok(q)
                    })
                    .collect::<Result<Vec<_>>>()?;
                let accessor = p.get(&Semantic::Positions).ok_or_else(|| err("POSITION"))?;
                let advertised_min: [f32; 3] = serde_json::from_value(
                    accessor.min().ok_or_else(|| err("POSITION min missing"))?,
                )
                .map_err(|_| err("POSITION min"))?;
                let advertised_max: [f32; 3] = serde_json::from_value(
                    accessor.max().ok_or_else(|| err("POSITION max missing"))?,
                )
                .map_err(|_| err("POSITION max"))?;
                if advertised_min != source_bounds.min || advertised_max != source_bounds.max {
                    return Err(err(
                        "GLB POSITION min/max не совпадают с фактическими данными",
                    ));
                }
                let norms = r
                    .read_normals()
                    .ok_or_else(|| err("GLB требует NORMAL"))?
                    .map(|p| {
                        let v = DVec3::from_array(p.map(f64::from));
                        if !v.is_finite() || (v.length() - 1.).abs() > 0.02 {
                            return Err(err("GLB NORMAL не единичная"));
                        }
                        let q = normal
                            .transform_vector3(v)
                            .try_normalize()
                            .ok_or_else(|| err("GLB normal transform"))?;
                        Ok(q.as_vec3().to_array())
                    })
                    .collect::<Result<Vec<_>>>()?;
                let tangents = r
                    .read_tangents()
                    .map(|t| {
                        t.enumerate()
                            .map(|(i, p)| {
                                let a = DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64);
                                if !a.is_finite()
                                    || (a.length() - 1.).abs() > 0.02
                                    || ![1., -1.].contains(&p[3])
                                {
                                    return Err(err("GLB TANGENT"));
                                }
                                let norm = norms.get(i).ok_or_else(|| err("GLB tangent count"))?;
                                let norm = DVec3::from_array(norm.map(f64::from));
                                let w = world.transform_vector3(a);
                                let q = (w - norm * w.dot(norm))
                                    .try_normalize()
                                    .ok_or_else(|| err("GLB tangent transform"))?
                                    .as_vec3();
                                Ok([q.x, q.y, q.z, p[3] * if det < 0. { -1. } else { 1. }])
                            })
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?;
                let uv0 = r
                    .read_tex_coords(0)
                    .map(|v| {
                        v.into_f32()
                            .map(|uv| {
                                if uv.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                                    Ok(uv)
                                } else {
                                    Err(err("GLB UV"))
                                }
                            })
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?;
                let mut indices = r
                    .read_indices()
                    .ok_or_else(|| err("GLB indices"))?
                    .into_u32()
                    .collect::<Vec<_>>();
                if positions.len() != n
                    || norms.len() != n
                    || tangents.as_ref().is_some_and(|v| v.len() != n)
                    || uv0.as_ref().is_some_and(|v| v.len() != n)
                    || indices.len() != ni
                    || indices.iter().any(|i| *i as usize >= n)
                {
                    return Err(err("GLB несогласованные атрибуты/индексы"));
                }
                let mi = p.material().index().unwrap_or(self.default_index);
                let mat = &self.materials[mi];
                let has_texture = mat.base_color_texture.is_some()
                    || mat.metallic_roughness_texture.is_some()
                    || mat.normal_texture.is_some()
                    || mat.occlusion_texture.is_some()
                    || mat.emissive_texture.is_some();
                if has_texture && uv0.is_none()
                    || mat.normal_texture.is_some() && tangents.is_none()
                {
                    return Err(err(
                        "GLB текстурированная сетка требует UV0, normal map требует TANGENT",
                    ));
                }
                if det < 0. {
                    for t in indices.as_chunks_mut::<3>().0 {
                        t.swap(1, 2)
                    }
                }
                self.primitives.push(DecodedMesh {
                    positions,
                    normals: norms,
                    tangents,
                    uv0,
                    indices,
                    material_index: mi,
                    aabb: b,
                });
            }
        }
        for child in node.children() {
            self.node(child, world, depth + 1)?
        }
        Ok(())
    }
}
