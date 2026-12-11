use image::{DynamicImage, ImageDecoder, RgbImage};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

// Long side of the working image used for detection, previews and the grid.
pub const WORK_MAX: u32 = 1000;
const THUMB_MAX: u32 = 400;
// Bumped whenever the rendering pipeline changes in a way that makes already
// cached images wrong.
const CACHE_VERSION: u32 = 3;

pub type Quad = [[f64; 2]; 4];

pub struct CacheDir(pub PathBuf);

pub fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// Decodes an image and applies its EXIF orientation, so the pixels match what
// the WebView shows in an <img> (browsers honour the EXIF tag). Corners drawn on
// the upright preview would otherwise land in a rotated coordinate space.
pub fn open_image(path: &str) -> Result<DynamicImage, String> {
    let mut decoder = image::ImageReader::open(path)
        .map_err(err)?
        .with_guessed_format()
        .map_err(err)?
        .into_decoder()
        .map_err(err)?;
    let orientation = decoder.orientation().map_err(err)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(err)?;
    img.apply_orientation(orientation);
    Ok(img)
}

// Oriented dimensions from the header only, without decoding the pixels.
pub fn oriented_dims(path: &str) -> Result<(u32, u32), String> {
    use image::metadata::Orientation as O;
    let mut decoder = image::ImageReader::open(path)
        .map_err(err)?
        .with_guessed_format()
        .map_err(err)?
        .into_decoder()
        .map_err(err)?;
    let (w, h) = decoder.dimensions();
    let swap = matches!(
        decoder.orientation().map_err(err)?,
        O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH
    );
    Ok(if swap { (h, w) } else { (w, h) })
}

pub fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    use jpeg_encoder::{ColorType, Encoder};
    let (w, h) = (img.width(), img.height());
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err("image too large for JPEG".into());
    }
    let mut buf = Vec::new();
    let enc = Encoder::new(&mut buf, quality);
    match img {
        DynamicImage::ImageLuma8(g) => enc.encode(g.as_raw(), w as u16, h as u16, ColorType::Luma),
        DynamicImage::ImageRgb8(c) => enc.encode(c.as_raw(), w as u16, h as u16, ColorType::Rgb),
        other => {
            let c = other.to_rgb8();
            enc.encode(c.as_raw(), w as u16, h as u16, ColorType::Rgb)
        }
    }
    .map_err(err)?;
    Ok(buf)
}

// FNV-1a 64 bit: stable across runs and Rust versions, unlike DefaultHasher.
fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

// Cache file for `path`, keyed by its identity (mtime + size) and `extra`, so
// editing the source or the params invalidates the entry.
pub fn cache_file(cache: &Path, kind: &str, path: &str, extra: &str) -> Result<PathBuf, String> {
    let meta = std::fs::metadata(path).map_err(err)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let key = format!("{CACHE_VERSION}:{kind}:{path}:{mtime}:{}:{extra}", meta.len());
    Ok(cache.join(format!("{kind}-{:016x}.jpg", fnv64(&key))))
}

// Writes through a unique temp file then renames, so concurrent producers of
// the same entry never expose a half-written file.
pub fn write_atomic(dst: &Path, bytes: &[u8]) -> Result<(), String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let tmp = dst.with_extension(format!(
        "tmp{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&tmp, bytes).map_err(err)?;
    std::fs::rename(&tmp, dst).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

pub fn work_file(cache: &Path, path: &str) -> Result<PathBuf, String> {
    cache_file(cache, "work", path, &WORK_MAX.to_string())
}

fn to_work(img: &DynamicImage) -> RgbImage {
    if img.width().max(img.height()) > WORK_MAX {
        img.thumbnail(WORK_MAX, WORK_MAX).to_rgb8()
    } else {
        img.to_rgb8()
    }
}

// Saves the working image from an already decoded full image if not cached yet.
pub fn store_work(cache: &Path, path: &str, full: &DynamicImage) -> Result<RgbImage, String> {
    let work = to_work(full);
    let file = work_file(cache, path)?;
    if !file.exists() {
        write_atomic(&file, &encode_jpeg(&DynamicImage::ImageRgb8(work.clone()), 95)?)?;
    }
    Ok(work)
}

pub struct Work {
    pub img: RgbImage,
    pub orig_w: u32,
    pub orig_h: u32,
}

impl Work {
    pub fn scale(&self) -> f64 {
        self.img.width() as f64 / self.orig_w as f64
    }
}

// Working-resolution image, read from the disk cache when possible. Decoding
// this ~1000 px JPEG is far cheaper than decoding the full scan each time.
pub fn load_work(cache: &Path, path: &str) -> Result<Work, String> {
    let file = work_file(cache, path)?;
    if file.exists() {
        if let Ok(img) = image::open(&file) {
            let (orig_w, orig_h) = oriented_dims(path)?;
            return Ok(Work { img: img.to_rgb8(), orig_w, orig_h });
        }
    }
    let full = open_image(path)?;
    let (orig_w, orig_h) = (full.width(), full.height());
    let img = store_work(cache, path, &full)?;
    Ok(Work { img, orig_w, orig_h })
}

pub fn thumbnail(cache: &Path, path: &str) -> Result<PathBuf, String> {
    let file = cache_file(cache, "thumb", path, &THUMB_MAX.to_string())?;
    if file.exists() {
        return Ok(file);
    }
    let work = load_work(cache, path)?;
    let thumb = DynamicImage::ImageRgb8(work.img).thumbnail(THUMB_MAX, THUMB_MAX);
    write_atomic(&file, &encode_jpeg(&thumb, 85)?)?;
    Ok(file)
}

#[derive(serde::Serialize)]
pub struct ScannedFile {
    path: String,
    filename: String,
    mtime: f64,
}

const IMAGE_EXT: [&str; 8] = ["jpg", "jpeg", "png", "webp", "bmp", "gif", "tif", "tiff"];

// Recursive walk collecting image files. Symlinks are skipped, which also rules
// out directory cycles.
pub fn scan(dir: &Path, out: &mut Vec<ScannedFile>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(err)? {
        let Ok(entry) = entry else { continue };
        let Ok(ft) = entry.file_type() else { continue };
        let path = entry.path();
        if ft.is_dir() {
            let _ = scan(&path, out);
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        if !ext.is_some_and(|e| IMAGE_EXT.contains(&e.as_str())) {
            continue;
        }
        let mtime = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.0);
        out.push(ScannedFile {
            path: path.to_string_lossy().into_owned(),
            filename: name,
            mtime,
        });
    }
    Ok(())
}
