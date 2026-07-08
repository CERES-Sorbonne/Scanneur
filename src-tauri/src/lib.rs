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

// Decodes an image and applies its EXIF orientation, so the pixel buffer matches
// what the WebView shows in an <img> (browsers honour the EXIF tag). Without this
// a portrait photo tagged "rotate 90" decodes landscape here, and the corners the
// user drew on the upright preview land in a rotated coordinate space: the crop
// and the export come out wrong.
fn open_image(path: &str) -> Result<image::DynamicImage, String> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .into_decoder()
        .map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    Ok(img)
}

// Synchronous decode worker: returns the header + RGBA payload as a byte buffer.
fn decode_rgba_inner(path: String, max_dim: u32) -> Result<Vec<u8>, String> {
    let img = open_image(&path)?;
    let orig_w = img.width();
    let orig_h = img.height();
    let scaled = if max_dim > 0 && orig_w.max(orig_h) > max_dim {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    let rgba = scaled.to_rgba8();
    let out_w = rgba.width();
    let out_h = rgba.height();
    let pixels = rgba.into_raw();
    let mut out = Vec::with_capacity(16 + pixels.len());
    out.extend_from_slice(&orig_w.to_le_bytes());
    out.extend_from_slice(&orig_h.to_le_bytes());
    out.extend_from_slice(&out_w.to_le_bytes());
    out.extend_from_slice(&out_h.to_le_bytes());
    out.extend_from_slice(&pixels);
    Ok(out)
}

// Decodes an image to raw RGBA in Rust, optionally downscaled to fit `max_dim`
// (0 = full resolution). Doing this natively avoids the WebView's leaky
// createImageBitmap, which crashed on large batches. The reply is a small
// header (orig_w, orig_h, out_w, out_h as little-endian u32) followed by the
// RGBA pixels, so the worker can build an OpenCV mat without any image decoding.
//
// Async + spawn_blocking so concurrent calls from the worker pool run in
// parallel on the blocking thread pool. A synchronous command would serialize
// on the main thread, starving the workers (the ~10% CPU symptom).
#[tauri::command]
async fn decode_rgba(path: String, max_dim: u32) -> Result<tauri::ipc::Response, String> {
    let out = tauri::async_runtime::spawn_blocking(move || decode_rgba_inner(path, max_dim))
        .await
        .map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(out))
}

// Full-resolution export render, done natively to avoid the heavy RGBA IPC
// transfers, the wasm OpenCV pass and the canvas JPEG encoding the worker used.
// Corners are in original image coordinates (or null for the full frame), params
// mirror the worker pipeline (perspective warp, brightness/contrast, optional
// adaptive B&W). Writes the JPEG straight to `out_path`, returning nothing.
#[derive(serde::Deserialize)]
struct ExportParams {
    binarize: i32,
    brightness: i32,
    contrast: i32,
    bw: bool,
}

fn export_image_inner(
    path: String,
    out_path: String,
    corners: Option<[[f64; 2]; 4]>,
    params: ExportParams,
) -> Result<(), String> {
    use image::{GrayImage, Luma, Rgb, RgbImage};
    use imageproc::geometric_transformations::{warp_into, Interpolation, Projection};

    let src = open_image(&path)?.to_rgb8();
    let (w, h) = (src.width() as f64, src.height() as f64);

    let quad = corners.unwrap_or([[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]);
    let [tl, tr, br, bl] = quad;
    let dist = |a: [f64; 2], b: [f64; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    let out_w = dist(br, bl).max(dist(tr, tl)).round().max(1.0) as u32;
    let out_h = dist(tr, br).max(dist(tl, bl)).round().max(1.0) as u32;

    // Projection maps output-rectangle coords back to the source quad, so
    // warp_into can sample the source for each destination pixel.
    let from = [
        (0.0f32, 0.0f32),
        ((out_w - 1) as f32, 0.0),
        ((out_w - 1) as f32, (out_h - 1) as f32),
        (0.0, (out_h - 1) as f32),
    ];
    let to = [
        (tl[0] as f32, tl[1] as f32),
        (tr[0] as f32, tr[1] as f32),
        (br[0] as f32, br[1] as f32),
        (bl[0] as f32, bl[1] as f32),
    ];
    let proj = Projection::from_control_points(from, to).ok_or("projection failed")?;
    let mut warped = RgbImage::new(out_w, out_h);
    warp_into(&src, &proj, Interpolation::Bilinear, Rgb([0, 0, 0]), &mut warped);

    // Brightness/contrast: saturate(alpha*x + beta), matching convertScaleAbs.
    let alpha = (100.0 + params.contrast as f64) / 100.0;
    let beta = params.brightness as f64;
    for px in warped.pixels_mut() {
        for c in 0..3 {
            px[c] = (alpha * px[c] as f64 + beta).round().clamp(0.0, 255.0) as u8;
        }
    }

    let mut buf = Vec::new();
    if params.bw {
        // Adaptive Gaussian threshold: a whole-image Gaussian blur approximates
        // the local weighted mean, then dst = src > mean - C ? 255 : 0. Sigma
        // 2.6 matches OpenCV's default for blockSize 15.
        let gray = image::DynamicImage::ImageRgb8(warped).to_luma8();
        let mean = image::imageops::blur(&gray, 2.6);
        let c = ((params.binarize - 50) as f64 / 5.0).round() as i32;
        let mut out = GrayImage::new(out_w, out_h);
        for (x, y, px) in gray.enumerate_pixels() {
            let t = mean.get_pixel(x, y)[0] as i32 - c;
            out.put_pixel(x, y, Luma([if px[0] as i32 > t { 255 } else { 0 }]));
        }
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85)
            .encode_image(&out)
            .map_err(|e| e.to_string())?;
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85)
            .encode_image(&warped)
            .map_err(|e| e.to_string())?;
    }

    if let Some(parent) = std::path::Path::new(&out_path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&out_path, &buf).map_err(|e| e.to_string())
}

#[tauri::command]
async fn export_image(
    path: String,
    out_path: String,
    corners: Option<[[f64; 2]; 4]>,
    params: ExportParams,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || export_image_inner(path, out_path, corners, params))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .invoke_handler(tauri::generate_handler![
            read_file_bytes,
            write_file_bytes,
            copy_file,
            decode_rgba,
            export_image
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
