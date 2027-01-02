use super::*;
use std::io::Cursor;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlphaMode {
    #[default]
    Opaque,
    Mask,
    Blend,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialSpec {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub base_color_texture: Option<String>,
    pub metallic_roughness_texture: Option<String>,
    pub normal_texture: Option<String>,
    pub occlusion_texture: Option<String>,
    pub emissive_texture: Option<String>,
}
impl Default for MaterialSpec {
    fn default() -> Self {
        Self {
            base_color: [1.; 4],
            metallic: 0.,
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
        }
    }
}
impl MaterialSpec {
    pub fn validate(&self) -> Result<()> {
        if self
            .base_color
            .into_iter()
            .chain(self.emissive)
            .chain([self.metallic, self.roughness, self.alpha_cutoff])
            .any(|x| !(0. ..=1.).contains(&x))
        {
            return Err(err("Некорректные PBR коэффициенты"));
        }
        Ok(())
    }
    pub(crate) fn texture_names(&self) -> impl Iterator<Item = &str> {
        [
            &self.base_color_texture,
            &self.metallic_roughness_texture,
            &self.normal_texture,
            &self.occlusion_texture,
            &self.emissive_texture,
        ]
        .into_iter()
        .filter_map(|v| v.as_deref())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedTexture {
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    pub rgba8: Arc<[u8]>,
    pub srgb: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedMaterial {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub base_color_texture: Option<DecodedTexture>,
    pub metallic_roughness_texture: Option<DecodedTexture>,
    pub normal_texture: Option<DecodedTexture>,
    pub occlusion_texture: Option<DecodedTexture>,
    pub emissive_texture: Option<DecodedTexture>,
}
#[derive(Default)]
pub(crate) struct TextureCache {
    stored: BTreeMap<String, DecodedTexture>,
    bytes: usize,
}
impl TextureCache {
    pub(crate) fn decode(
        &mut self,
        bytes: &[u8],
        mime: &str,
        srgb: bool,
    ) -> Result<DecodedTexture> {
        let hash = sha256(bytes);
        let fmt = match mime {
            "image/png" => image::ImageFormat::Png,
            "image/jpeg" => image::ImageFormat::Jpeg,
            _ => return Err(err("Только PNG/JPEG текстуры")),
        };
        if image::guess_format(bytes).ok() != Some(fmt) {
            return Err(err("Формат текстуры не соответствует MIME"));
        }
        if let Some(t) = self.stored.get(&hash) {
            let mut t = t.clone();
            t.srgb = srgb;
            return Ok(t);
        }
        let (w, h, data) = if fmt == image::ImageFormat::Png {
            validate_png(bytes)?;
            let mut r = image::ImageReader::with_format(Cursor::new(bytes), fmt);
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(4096);
            limits.max_image_height = Some(4096);
            limits.max_alloc = Some(128 * 1024 * 1024);
            r.limits(limits.clone());
            let (w, h) = r
                .into_dimensions()
                .map_err(|e| err(format!("Заголовок текстуры: {e}")))?;
            self.reserve_size(w, h)?;
            let mut r = image::ImageReader::with_format(Cursor::new(bytes), fmt);
            r.limits(limits);
            let data = r
                .decode()
                .map_err(|e| err(format!("Декодирование текстуры: {e}")))?
                .into_rgba8();
            if data.dimensions() != (w, h) {
                return Err(err("Несовпадение размера PNG"));
            }
            (w, h, data.into_raw())
        } else {
            // Reuse the pinned native JPEG decoder without globally enabling
            // image/jpeg (which would alter the entire Bevy dependency graph).
            // Header and aggregate memory checks precede RGBA allocation.
            use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
            if !bytes.ends_with(&[0xff, 0xd9]) {
                return Err(err("Обрезанный JPEG: отсутствует EOI"));
            }
            let options = DecoderOptions::default()
                .set_max_width(4096)
                .set_max_height(4096)
                .set_strict_mode(true)
                .jpeg_set_out_colorspace(ColorSpace::RGBA);
            let mut reader = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
            reader
                .decode_headers()
                .map_err(|e| err(format!("Заголовок JPEG: {e:?}")))?;
            let (w, h) = reader
                .dimensions()
                .ok_or_else(|| err("JPEG без габаритов"))?;
            let (w, h) = (
                u32::try_from(w).map_err(|_| err("Размер JPEG"))?,
                u32::try_from(h).map_err(|_| err("Размер JPEG"))?,
            );
            let size = self.reserve_size(w, h)?;
            if reader.output_buffer_size() != Some(size) {
                return Err(err("Несовпадение размера RGBA JPEG"));
            }
            let mut data = vec![0; size];
            reader
                .decode_into(&mut data)
                .map_err(|e| err(format!("Декодирование JPEG: {e:?}")))?;
            if data.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
                return Err(err("JPEG должен декодироваться с непрозрачным alpha"));
            }
            (w, h, data)
        };
        let size = self.reserve_size(w, h)?;
        if data.len() != size {
            return Err(err("Несовпадение размера декодированной текстуры"));
        }
        let t = DecodedTexture {
            sha256: hash.clone(),
            width: w,
            height: h,
            rgba8: Arc::from(data),
            srgb,
        };
        self.bytes += size;
        self.stored.insert(hash, t.clone());
        Ok(t)
    }
    fn reserve_size(&self, w: u32, h: u32) -> Result<usize> {
        let size = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| err("Размер текстуры"))?;
        if w == 0
            || h == 0
            || w > 4096
            || h > 4096
            || self
                .bytes
                .checked_add(size)
                .is_none_or(|n| n > 128 * 1024 * 1024)
        {
            return Err(err("Превышен бюджет декодированных текстур"));
        }
        Ok(size)
    }
    pub(crate) fn decode_spec(
        &mut self,
        s: &MaterialSpec,
        resources: &BTreeMap<&str, &[u8]>,
    ) -> Result<DecodedMaterial> {
        s.validate()?;
        let mut get = |name: &Option<String>, srgb| {
            name.as_ref()
                .map(|n| {
                    let b = resources
                        .get(n.as_str())
                        .ok_or_else(|| err("Отсутствует текстура"))?;
                    let mime = if n.ends_with(".png") {
                        "image/png"
                    } else {
                        "image/jpeg"
                    };
                    self.decode(b, mime, srgb)
                })
                .transpose()
        };
        Ok(DecodedMaterial {
            base_color: s.base_color,
            metallic: s.metallic,
            roughness: s.roughness,
            emissive: s.emissive,
            alpha_mode: s.alpha_mode,
            alpha_cutoff: s.alpha_cutoff,
            double_sided: s.double_sided,
            base_color_texture: get(&s.base_color_texture, true)?,
            metallic_roughness_texture: get(&s.metallic_roughness_texture, false)?,
            normal_texture: get(&s.normal_texture, false)?,
            occlusion_texture: get(&s.occlusion_texture, false)?,
            emissive_texture: get(&s.emissive_texture, true)?,
        })
    }
}
// Prevent compressed ancillary metadata and APNG frames from consuming memory
// beyond the checked image buffer. Color metadata does not change semantic PBR.
fn validate_png(bytes: &[u8]) -> Result<()> {
    let mut i = 8;
    let mut chunks = 0;
    let mut end = false;
    while i < bytes.len() {
        chunks += 1;
        if chunks > 4096 {
            return Err(err("Слишком много PNG chunks"));
        }
        let h = bytes.get(i..i + 8).ok_or_else(|| err("Обрезанный PNG"))?;
        let n = u32::from_be_bytes(h[..4].try_into().map_err(|_| err("PNG"))?) as usize;
        let kind = &h[4..];
        if [b"iCCP", b"zTXt", b"iTXt", b"acTL", b"fcTL", b"fdAT"]
            .iter()
            .any(|k| kind == *k)
        {
            return Err(err(
                "PNG с компрессией метаданных или анимацией не поддержан",
            ));
        }
        i = i
            .checked_add(12)
            .and_then(|v| v.checked_add(n))
            .filter(|v| *v <= bytes.len())
            .ok_or_else(|| err("Обрезанный PNG chunk"))?;
        if kind == b"IEND" {
            end = true;
            break;
        }
    }
    if !end || i != bytes.len() {
        return Err(err("Некорректное окончание PNG"));
    }
    Ok(())
}
