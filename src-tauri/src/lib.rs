use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Manager, State};

mod detect;
mod frame;
mod imaging;
mod render;
mod yolo;

use detect::DetectOpts;
use imaging::{err, CacheDir, Quad};
use render::Params;

// Reads any file as raw bytes, bypassing the fs plugin scope so source images on
// any drive or folder can be loaded. Response carries the bytes as an ArrayBuffer.
#[tauri::command]
fn read_file_bytes(path: String) -> Result<tauri::ipc::Response, String> {
    std::fs::read(&path)
        .map(tauri::ipc::Response::new)
        .map_err(|e| e.to_string())
}

// Writes raw bytes to any path, bypassing the fs plugin scope so exports can go
// to any drive or folder the user picks. Creates parent folders so exports can
// mirror the source subfolder structure.
#[tauri::command]
fn write_file_bytes(path: String, contents: Vec<u8>) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, &contents).map_err(|e| e.to_string())
}

// Copies a file to `dst`, creating parent folders. Used by the working-quality
// export, which just copies the already-rendered cached thumbnail instead of
// recomputing the full-resolution image.
#[tauri::command]
fn copy_file(src: String, dst: String) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(&dst).parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::copy(&src, &dst).map(|_| ()).map_err(|e| e.to_string())
}

// Every image command runs on the blocking pool so concurrent calls from the
// frontend execute in parallel instead of serializing on the main thread.
async fn blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f).await.map_err(err)?
}

fn cache_dir(state: &State<'_, CacheDir>) -> PathBuf {
    state.0.clone()
}

fn path_string(p: PathBuf) -> String {
    p.to_string_lossy().into_owned()
}

#[tauri::command]
async fn scan_folder(root: String) -> Result<Vec<imaging::ScannedFile>, String> {
    blocking(move || {
        let mut out = Vec::new();
        imaging::scan(std::path::Path::new(&root), &mut out)?;
        Ok(out)
    })
    .await
}

// Cached grid thumbnail path, generated from the working image on a miss.
#[tauri::command]
async fn thumbnail(state: State<'_, CacheDir>, path: String) -> Result<String, String> {
    let cache = cache_dir(&state);
    blocking(move || imaging::thumbnail(&cache, &path).map(path_string)).await
}

#[derive(serde::Serialize)]
struct WorkImage {
    path: String,
    width: u32,
    height: u32,
}

// Working image file plus the original (oriented) dimensions, for displaying
// formats the WebView cannot decode (TIFF) while keeping corner coordinates in
// the original space.
#[tauri::command]
async fn work_image(state: State<'_, CacheDir>, path: String) -> Result<WorkImage, String> {
    let cache = cache_dir(&state);
    blocking(move || {
        let work = imaging::load_work(&cache, &path)?;
        Ok(WorkImage {
            path: path_string(imaging::work_file(&cache, &path)?),
            width: work.orig_w,
            height: work.orig_h,
        })
    })
    .await
}

// Decodes the full image (the score needs the detail), and stores the working
// image from the same decode so later steps skip it.
#[tauri::command]
async fn blur_score(state: State<'_, CacheDir>, path: String) -> Result<f64, String> {
    let cache = cache_dir(&state);
    blocking(move || {
        let full = imaging::open_image(&path)?;
        let score = render::blur_score(&full);
        if !imaging::work_file(&cache, &path)?.exists() {
            imaging::store_work(&cache, &path, &full)?;
        }
        Ok(score)
    })
    .await
}

// How zones are found when an image has none yet: the classic presets (tried
// in order until one finds something) or a YOLO model, keeping only the best
// box unless `multi` asks for every detected frame.
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum DetectSpec {
    Presets { list: Vec<DetectOpts> },
    Yolo { model: String, multi: bool },
}

fn find_zones(models: &yolo::Models, work: &imaging::Work, spec: &DetectSpec) -> Result<Vec<Quad>, String> {
    let zones = match spec {
        DetectSpec::Presets { list } => detect::detect_cascade(&work.img, list),
        DetectSpec::Yolo { model, multi } => {
            let mut z = yolo::detect(&*yolo::get(models, model)?, &work.img)?;
            if !multi {
                z.truncate(1);
            }
            z
        }
    };
    let inv = 1.0 / work.scale();
    Ok(zones.iter().map(|q| render::scale_quad(q, inv)).collect())
}

// Zones in original image coordinates; empty when nothing was found.
#[tauri::command]
async fn detect_zones(
    state: State<'_, CacheDir>,
    models: State<'_, Arc<yolo::Models>>,
    path: String,
    spec: DetectSpec,
) -> Result<Vec<Quad>, String> {
    let cache = cache_dir(&state);
    let models = models.inner().clone();
    blocking(move || find_zones(&models, &imaging::load_work(&cache, &path)?, &spec)).await
}

#[derive(serde::Serialize)]
struct Processed {
    path: String,
    zones: Option<Vec<Quad>>,
}

fn quad_key(q: Option<&Quad>) -> String {
    match q {
        Some(q) => q.iter().map(|p| format!("{:.2},{:.2}", p[0], p[1])).collect::<Vec<_>>().join(";"),
        None => "full".into(),
    }
}

// Working-resolution render of one zone, written to the cache. Without zones,
// they are detected first with `detect` and returned in `zones`. The cache key
// uses the final zone, so later calls with the detected zones hit it.
#[tauri::command]
async fn process_image(
    state: State<'_, CacheDir>,
    models: State<'_, Arc<yolo::Models>>,
    path: String,
    zones: Option<Vec<Quad>>,
    zone: usize,
    params: Params,
    detect: Option<DetectSpec>,
) -> Result<Processed, String> {
    let cache = cache_dir(&state);
    let models = models.inner().clone();
    blocking(move || {
        let key = |q: Option<&Quad>| {
            imaging::cache_file(&cache, "proc", &path, &format!("{}|{}", quad_key(q), params.key()))
        };
        if let Some(z) = &zones {
            let file = key(z.get(zone))?;
            if file.exists() {
                return Ok(Processed { path: path_string(file), zones: None });
            }
        }
        let work = imaging::load_work(&cache, &path)?;
        let mut detected = None;
        let mut used = zones;
        if used.is_none() {
            if let Some(spec) = &detect {
                let found = find_zones(&models, &work, spec)?;
                if !found.is_empty() {
                    detected = Some(found.clone());
                    used = Some(found);
                }
            }
        }
        let q = used.as_ref().and_then(|z| z.get(zone));
        let file = key(q)?;
        if !file.exists() {
            let wq = match q {
                Some(q) => render::scale_quad(q, work.scale()),
                None => render::full_quad(work.img.width() as f64, work.img.height() as f64),
            };
            let out = render::transform(&work.img, &wq, &params)?;
            imaging::write_atomic(&file, &imaging::encode_jpeg(&out, 85)?)?;
        }
        Ok(Processed { path: path_string(file), zones: detected })
    })
    .await
}

// Live editing render, returned as JPEG bytes without touching the cache.
#[tauri::command]
async fn preview_image(
    state: State<'_, CacheDir>,
    path: String,
    corners: Option<Quad>,
    params: Params,
) -> Result<tauri::ipc::Response, String> {
    let cache = cache_dir(&state);
    blocking(move || {
        let work = imaging::load_work(&cache, &path)?;
        let q = match &corners {
            Some(q) => render::scale_quad(q, work.scale()),
            None => render::full_quad(work.img.width() as f64, work.img.height() as f64),
        };
        let out = render::transform(&work.img, &q, &params)?;
        Ok(tauri::ipc::Response::new(imaging::encode_jpeg(&out, 85)?))
    })
    .await
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportTarget {
    zone: Option<Quad>,
    out_path: String,
}

// Full-resolution export: one decode, then one rendered file per zone.
#[tauri::command]
async fn export_image(path: String, targets: Vec<ExportTarget>, params: Params) -> Result<(), String> {
    blocking(move || {
        let src = imaging::open_image(&path)?.to_rgb8();
        for t in targets {
            let q = t.zone.unwrap_or(render::full_quad(src.width() as f64, src.height() as f64));
            let buf = imaging::encode_jpeg(&render::transform(&src, &q, &params)?, 85)?;
            if let Some(parent) = std::path::Path::new(&t.out_path).parent() {
                std::fs::create_dir_all(parent).map_err(err)?;
            }
            std::fs::write(&t.out_path, &buf).map_err(err)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn list_models(dir: State<'_, yolo::ModelsDir>) -> Result<Vec<yolo::ModelInfo>, String> {
    let dir = dir.0.clone();
    blocking(move || {
        let mut out: Vec<yolo::ModelInfo> = std::fs::read_dir(&dir)
            .map_err(err)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("onnx")))
            .filter_map(|p| yolo::info(&p).ok())
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    })
    .await
}

// Copies an .onnx model into the app's model folder after checking it loads.
#[tauri::command]
async fn import_model(
    dir: State<'_, yolo::ModelsDir>,
    models: State<'_, Arc<yolo::Models>>,
    src: String,
) -> Result<yolo::ModelInfo, String> {
    let dir = dir.0.clone();
    let models = models.inner().clone();
    blocking(move || {
        let src = std::path::Path::new(&src);
        if !src.extension().is_some_and(|e| e.eq_ignore_ascii_case("onnx")) {
            return Err("le modele doit etre au format .onnx (yolo export format=onnx)".into());
        }
        let dst = dir.join(src.file_name().ok_or("nom de fichier invalide")?);
        std::fs::copy(src, &dst).map_err(err)?;
        let dst_s = path_string(dst.clone());
        yolo::forget(&models, &dst_s);
        if let Err(e) = yolo::get(&models, &dst_s) {
            let _ = std::fs::remove_file(&dst);
            return Err(e);
        }
        yolo::info(&dst)
    })
    .await
}

// Models offered for download live in this repository's GitHub releases.
const MODEL_URL_PREFIX: &str = "https://github.com/CERES-Sorbonne/Scanneur/releases/download/";

// Downloads a catalog model into the app's model folder, keeping it only if it
// loads. The partial file never has the .onnx extension, so list_models skips it.
#[tauri::command]
async fn download_model(
    dir: State<'_, yolo::ModelsDir>,
    models: State<'_, Arc<yolo::Models>>,
    url: String,
    file: String,
) -> Result<yolo::ModelInfo, String> {
    let dir = dir.0.clone();
    let models = models.inner().clone();
    blocking(move || {
        if !url.starts_with(MODEL_URL_PREFIX) {
            return Err("adresse de modele non autorisee".into());
        }
        if file.contains(['/', '\\']) || !file.to_ascii_lowercase().ends_with(".onnx") {
            return Err("nom de fichier invalide".into());
        }
        let dst = dir.join(&file);
        let part = dir.join(format!("{file}.part"));
        let res = (|| {
            let resp = ureq::get(&url).call().map_err(err)?;
            let mut reader = resp.into_body().into_reader();
            let mut out = std::fs::File::create(&part).map_err(err)?;
            std::io::copy(&mut reader, &mut out).map_err(err)?;
            out.sync_all().map_err(err)?;
            std::fs::rename(&part, &dst).map_err(err)
        })();
        if let Err(e) = res {
            let _ = std::fs::remove_file(&part);
            return Err(format!("telechargement impossible : {e}"));
        }
        let dst_s = path_string(dst.clone());
        yolo::forget(&models, &dst_s);
        if let Err(e) = yolo::get(&models, &dst_s) {
            let _ = std::fs::remove_file(&dst);
            return Err(e);
        }
        yolo::info(&dst)
    })
    .await
}

#[tauri::command]
async fn remove_model(models: State<'_, Arc<yolo::Models>>, path: String) -> Result<(), String> {
    yolo::forget(&models, &path);
    std::fs::remove_file(&path).map_err(err)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            let dir = app.path().app_cache_dir()?.join("thumbnails");
            std::fs::create_dir_all(&dir)?;
            app.manage(CacheDir(dir));
            let models = app.path().app_data_dir()?.join("models");
            std::fs::create_dir_all(&models)?;
            app.manage(yolo::ModelsDir(models));
            app.manage(Arc::new(yolo::Models::default()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            read_file_bytes,
            write_file_bytes,
            copy_file,
            scan_folder,
            thumbnail,
            work_image,
            blur_score,
            detect_zones,
            process_image,
            preview_image,
            export_image,
            list_models,
            import_model,
            download_model,
            remove_model
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
