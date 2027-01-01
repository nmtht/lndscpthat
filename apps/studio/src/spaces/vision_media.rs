//! Local Vision photo attachment: bounded original bytes, async decode and
//! cache. Source files are never changed, and no network lookup occurs.
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use image::{ImageFormat, ImageReader, Limits};
use project::{Artifact, EntityId, MAX_VISION_MEDIA_BYTES, Project, VisionMedia, VisionMediaMime};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, TryRecvError},
    },
};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Request {
    Browse(EntityId),
    Import(EntityId, String),
}
impl Request {
    fn note(&self) -> EntityId {
        match self {
            Self::Browse(id) | Self::Import(id, _) => *id,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct State {
    pub album: bool,
    pub page: Option<EntityId>,
    pub busy: bool,
    pub request: Option<Request>,
    pub epoch: u64,
}
impl State {
    pub fn browse(&mut self, note: EntityId) {
        self.start(Request::Browse(note));
    }
    pub fn import(&mut self, note: EntityId, path: String) {
        self.start(Request::Import(note, path));
    }
    fn start(&mut self, request: Request) {
        if !self.busy {
            self.epoch = self.epoch.wrapping_add(1);
            self.request = Some(request);
            self.busy = true;
        }
    }
    pub fn cancel(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.request = None;
        self.busy = false;
    }
}

const MAX_DIM: u32 = 4096;
const THUMB: u32 = 768;
struct Decoded {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}
fn decode(media: &VisionMedia) -> Result<Decoded, String> {
    if !media.valid() {
        return Err("Недопустимое вложение".into());
    }
    let decoded = match media.mime {
        VisionMediaMime::Png => {
            let mut limits = Limits::default();
            limits.max_image_width = Some(MAX_DIM);
            limits.max_image_height = Some(MAX_DIM);
            limits.max_alloc = Some(128 * 1024 * 1024);
            let mut reader = ImageReader::with_format(Cursor::new(&*media.bytes), ImageFormat::Png);
            reader.limits(limits);
            reader.decode().map_err(|err| {
                eprintln!("Vision PNG: {err}");
                "Не удалось прочитать PNG до 4096 × 4096 пикселей".to_owned()
            })?
        }
        VisionMediaMime::Jpeg => {
            use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
            let options = DecoderOptions::default()
                .set_max_width(MAX_DIM as usize)
                .set_max_height(MAX_DIM as usize)
                .jpeg_set_out_colorspace(ColorSpace::RGB);
            let mut reader =
                zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(&*media.bytes), options);
            reader
                .decode_headers()
                .map_err(|_| "Некорректный JPEG или слишком большое изображение")?;
            let (w, h) = reader
                .dimensions()
                .ok_or("Не удалось определить размер JPEG")?;
            if w == 0 || h == 0 || w > MAX_DIM as usize || h > MAX_DIM as usize {
                return Err("Размер фото превышает 4096 × 4096 пикселей".into());
            }
            let pixels = reader.decode().map_err(|_| "Не удалось прочитать JPEG")?;
            let image = image::RgbImage::from_raw(w as u32, h as u32, pixels)
                .ok_or("Не удалось получить RGB JPEG")?;
            image::DynamicImage::ImageRgb8(image)
        }
    };
    if decoded.width() == 0
        || decoded.height() == 0
        || decoded.width() > MAX_DIM
        || decoded.height() > MAX_DIM
    {
        return Err("Размер фото превышает 4096 × 4096 пикселей".into());
    }
    let thumb = if decoded.width() <= THUMB && decoded.height() <= THUMB {
        decoded.into_rgba8()
    } else {
        decoded.thumbnail(THUMB, THUMB).into_rgba8()
    };
    let (width, height) = thumb.dimensions();
    Ok(Decoded {
        width,
        height,
        rgba: thumb.into_raw(),
    })
}

fn read_photo(path: &Path) -> Result<VisionMedia, String> {
    // Reject directories and devices before reading; after opening re-check
    // file metadata because the path may have changed.
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Выберите локальный файл с именем в Unicode")?;
    let before = std::fs::metadata(path).map_err(|_| "Не удалось открыть файл фото")?;
    if !before.is_file() || before.len() > MAX_VISION_MEDIA_BYTES as u64 {
        return Err("Выберите обычный PNG/JPEG-файл до 8 МиБ".into());
    }
    let file = File::open(path).map_err(|_| "Не удалось открыть файл фото")?;
    let meta = file
        .metadata()
        .map_err(|_| "Не удалось проверить файл фото")?;
    if !meta.is_file() || meta.len() > MAX_VISION_MEDIA_BYTES as u64 {
        return Err("Выберите обычный PNG/JPEG-файл до 8 МиБ".into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_VISION_MEDIA_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Не удалось прочитать файл фото")?;
    let media =
        VisionMedia::new(name.into(), bytes).map_err(|_| "Недопустимый PNG/JPEG-файл до 8 МиБ")?;
    let _ = decode(&media)?;
    Ok(media)
}

enum Outcome {
    Cancelled,
    Failed(String),
    Loaded(VisionMedia),
}
struct Pending {
    epoch: u64,
    load: u64,
    revision: u64,
    note: EntityId,
    receiver: Receiver<Outcome>,
}
#[derive(Default)]
pub(super) struct Worker {
    pending: Option<Pending>,
}
impl Worker {
    /// Called from the editor update. A successful photo changes one existing
    /// project record through one reversible SetVision command.
    pub fn poll(&mut self, editor: &mut super::Editor, state: &mut super::visual::State) -> bool {
        let mut changed = false;
        if let Some(job) = &self.pending {
            let result = match job.receiver.try_recv() {
                Ok(value) => Some(value),
                Err(TryRecvError::Disconnected) => Some(Outcome::Failed(
                    "Операция с фото завершилась ошибкой".into(),
                )),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                let current = job.epoch == state.vision.epoch
                    && job.load == editor.load_epoch
                    && state.vision.busy;
                let note = job.note;
                let revision = job.revision;
                self.pending = None;
                if current {
                    state.vision.busy = false;
                    changed = true;
                    if revision != editor.doc.model.revision()
                        || !matches!(editor.doc.model.record(note), Some(Artifact::Note { .. }))
                    {
                        editor.status = "Проект изменился; повторите добавление фото".into();
                    } else {
                        editor.status = match result {
                            Outcome::Cancelled => {
                                "Фото не выбрано. Можно указать путь вручную.".into()
                            }
                            Outcome::Failed(msg) => msg,
                            Outcome::Loaded(media) => {
                                match editor.doc.model.set_vision_media(note, Some(media)) {
                                    Ok(_) => {
                                        "Фото добавлено в идею и сохранится внутри проекта".into()
                                    }
                                    Err(err) => {
                                        eprintln!("Vision attachment: {err}");
                                        "Не удалось добавить фото: проверьте общий лимит вложений (32 МиБ, 64 фото)".into()
                                    }
                                }
                            }
                        };
                    }
                }
            }
        }
        if self.pending.is_none()
            && let Some(request) = state.vision.request.take()
        {
            let note = request.note();
            if !matches!(editor.doc.model.record(note), Some(Artifact::Note { .. })) {
                state.vision.busy = false;
                editor.status = "Выберите существующую идею".into();
                return true;
            }
            let (send, receiver) = mpsc::channel();
            let job = Pending {
                epoch: state.vision.epoch,
                load: editor.load_epoch,
                revision: editor.doc.model.revision(),
                note,
                receiver,
            };
            std::thread::spawn(move || {
                let path = match request {
                    Request::Browse(_) => rfd::FileDialog::new()
                        .set_title("Фото для идеи")
                        .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                        .pick_file(),
                    Request::Import(_, path) => Some(PathBuf::from(path)),
                };
                let outcome = match path {
                    Some(path) => match read_photo(&path) {
                        Ok(media) => Outcome::Loaded(media),
                        Err(err) => Outcome::Failed(err),
                    },
                    None => Outcome::Cancelled,
                };
                let _ = send.send(outcome);
            });
            self.pending = Some(job);
            changed = true;
        }
        changed
    }
}

#[derive(Clone, Debug)]
pub(super) enum Thumbnail {
    Pending,
    Invalid,
    Ready { image: Handle<Image>, size: Vec2 },
}
struct Entry {
    bytes: Arc<[u8]>,
    thumbnail: Thumbnail,
}
struct DecodeJob {
    note: EntityId,
    bytes: Arc<[u8]>,
    receiver: Mutex<Receiver<Result<Decoded, String>>>,
}
#[derive(Resource, Default)]
pub(super) struct ThumbnailCache {
    revision: Option<(u64, u64)>,
    entries: BTreeMap<EntityId, Entry>,
    pending: Option<DecodeJob>,
}
impl ThumbnailCache {
    pub fn get(&self, note: EntityId) -> Option<&Thumbnail> {
        self.entries.get(&note).map(|e| &e.thumbnail)
    }
    /// No repeated decode on board movement, nor eager unbounded decode on
    /// opening an album. A single worker produces one bounded thumbnail at a
    /// time; stale results are rejected by the immutable Arc byte identity.
    pub fn sync(&mut self, project: &Project, load_epoch: u64, images: &mut Assets<Image>) -> bool {
        let key = (load_epoch, project.revision());
        let mut changed = false;
        if self.revision != Some(key) {
            self.revision = Some(key);
            let media = &project.vision().media;
            self.entries.retain(|id, entry| {
                media
                    .get(id)
                    .is_some_and(|m| Arc::ptr_eq(&m.bytes, &entry.bytes))
            });
            for (id, item) in media {
                self.entries.entry(*id).or_insert_with(|| Entry {
                    bytes: item.bytes.clone(),
                    thumbnail: Thumbnail::Pending,
                });
            }
            changed = true;
        }
        if let Some(job) = &self.pending {
            let result = match job.receiver.lock().expect("thumbnail receiver").try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err("Ошибка чтения".into())),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                if let Some(entry) = self
                    .entries
                    .get_mut(&job.note)
                    .filter(|entry| Arc::ptr_eq(&entry.bytes, &job.bytes))
                {
                    entry.thumbnail = match result {
                        Ok(decoded) => {
                            let image = images.add(Image::new(
                                Extent3d {
                                    width: decoded.width,
                                    height: decoded.height,
                                    depth_or_array_layers: 1,
                                },
                                TextureDimension::D2,
                                decoded.rgba,
                                TextureFormat::Rgba8UnormSrgb,
                                RenderAssetUsages::default(),
                            ));
                            Thumbnail::Ready {
                                image,
                                size: Vec2::new(decoded.width as f32, decoded.height as f32),
                            }
                        }
                        Err(_) => Thumbnail::Invalid,
                    };
                    changed = true;
                }
                self.pending = None;
            }
        }
        if self.pending.is_none()
            && let Some((&note, entry)) = self
                .entries
                .iter()
                .find(|(_, entry)| matches!(entry.thumbnail, Thumbnail::Pending))
            && let Some(media) = project.vision().media.get(&note)
        {
            let media = media.clone();
            let bytes = entry.bytes.clone();
            let (send, receiver) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = send.send(decode(&media));
            });
            self.pending = Some(DecodeJob {
                note,
                bytes,
                receiver: Mutex::new(receiver),
            });
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_png_roundtrip_and_oversized_dimensions_refused() {
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            3,
            image::Rgba([10, 20, 30, 255]),
        ))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
        let bytes = out.into_inner();
        let photo = VisionMedia::new("photo.png".into(), bytes.clone()).unwrap();
        let decoded = decode(&photo).unwrap();
        assert_eq!((decoded.width, decoded.height), (4, 3));
        assert_eq!(photo.bytes.as_ref(), bytes);
        let mut oversized = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(MAX_DIM + 1, 1)
            .write_to(&mut oversized, ImageFormat::Png)
            .unwrap();
        let photo = VisionMedia::new("huge.png".into(), oversized.into_inner()).unwrap();
        assert!(decode(&photo).is_err());
    }
    #[test]
    fn cancel_invalidates_old_request() {
        let mut state = State::default();
        state.browse(3);
        let old = state.epoch;
        assert!(state.busy && state.request.is_some());
        state.cancel();
        assert_ne!(old, state.epoch);
        assert!(!state.busy && state.request.is_none());
    }
}
