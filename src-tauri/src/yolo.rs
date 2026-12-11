use image::{imageops::FilterType, Rgb, RgbImage};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tract_onnx::prelude::*;

use crate::imaging::{err, Quad};

const CONF: f32 = 0.25;
const IOU: f64 = 0.45;

type Plan = Arc<TypedRunnableModel>;

pub struct Model {
    plan: Plan,
    size: u32,
    task: String,
    classes: usize,
}

#[derive(serde::Serialize, Clone)]
pub struct ModelInfo {
    pub path: String,
    pub name: String,
    pub task: String,
    pub classes: Vec<String>,
    pub size: u32,
}

#[derive(Default)]
pub struct Models(Mutex<HashMap<String, Arc<Model>>>);

pub struct ModelsDir(pub PathBuf);

// Ultralytics writes `names` as a Python dict literal: {0: 'a', 1: 'b'}.
fn parse_names(s: &str) -> Vec<String> {
    s.trim_matches(|c| c == '{' || c == '}')
        .split(", ")
        .filter_map(|kv| kv.split_once(": "))
        .map(|(_, v)| v.trim_matches(|c| c == '\'' || c == '"').to_string())
        .collect()
}

fn read_meta(path: &Path) -> Result<HashMap<String, String>, String> {
    let proto = tract_onnx::onnx().proto_model_for_path(path).map_err(err)?;
    Ok(proto.metadata_props.into_iter().map(|p| (p.key, p.value)).collect())
}

pub fn info(path: &Path) -> Result<ModelInfo, String> {
    let meta = read_meta(path)?;
    let size = meta
        .get("imgsz")
        .and_then(|s| s.trim_matches(|c| c == '[' || c == ']').split(',').next()?.trim().parse().ok())
        .unwrap_or(640);
    Ok(ModelInfo {
        path: path.to_string_lossy().into_owned(),
        name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        task: meta.get("task").cloned().unwrap_or_else(|| "detect".into()),
        classes: meta.get("names").map(|s| parse_names(s)).unwrap_or_default(),
        size,
    })
}

fn load(path: &str) -> Result<Model, String> {
    let i = info(Path::new(path))?;
    let s = i.size as usize;
    let plan = tract_onnx::onnx()
        .model_for_path(path)
        .and_then(|m| m.with_input_fact(0, f32::fact([1, 3, s, s]).into()))
        .and_then(|m| m.into_optimized())
        .and_then(|m| m.into_runnable())
        .map_err(|e| format!("modele ONNX illisible : {e}"))?;
    Ok(Model { plan, size: i.size, task: i.task, classes: i.classes.len() })
}

// Loaded models stay in memory: building the optimized plan takes longer than
// one inference.
pub fn get(models: &Models, path: &str) -> Result<Arc<Model>, String> {
    if let Some(m) = models.0.lock().unwrap().get(path) {
        return Ok(m.clone());
    }
    let m = Arc::new(load(path)?);
    models.0.lock().unwrap().insert(path.to_string(), m.clone());
    Ok(m)
}

pub fn forget(models: &Models, path: &str) {
    models.0.lock().unwrap().remove(path);
}

struct Det {
    quad: Quad,
    score: f32,
}

fn aabb(q: &Quad) -> [f64; 4] {
    let xs = q.map(|p| p[0]);
    let ys = q.map(|p| p[1]);
    [
        xs.iter().cloned().fold(f64::MAX, f64::min),
        ys.iter().cloned().fold(f64::MAX, f64::min),
        xs.iter().cloned().fold(f64::MIN, f64::max),
        ys.iter().cloned().fold(f64::MIN, f64::max),
    ]
}

// Class-agnostic NMS on bounding boxes (rotated boxes use their envelope).
fn nms(mut dets: Vec<Det>) -> Vec<Det> {
    dets.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut keep: Vec<Det> = Vec::new();
    for d in dets {
        let a = aabb(&d.quad);
        let overlaps = keep.iter().any(|k| {
            let b = aabb(&k.quad);
            let iw = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
            let ih = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
            let inter = iw * ih;
            let union = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter;
            union > 0.0 && inter / union > IOU
        });
        if !overlaps {
            keep.push(d);
        }
    }
    keep
}

fn rect(x1: f64, y1: f64, x2: f64, y2: f64) -> Quad {
    [[x1, y1], [x2, y1], [x2, y2], [x1, y2]]
}

fn rotated(cx: f64, cy: f64, w: f64, h: f64, angle: f64) -> Quad {
    let (s, c) = angle.sin_cos();
    [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
        .map(|(u, v)| [cx + u * w * c - v * h * s, cy + u * w * s + v * h * c])
}

// Runs the model on `img` and returns the detected frames in `img` coordinates,
// best first. Handles the usual Ultralytics ONNX outputs: raw [1, 4+nc(+extra),
// N] for detect / obb / segment (masks are ignored, the box is enough to crop),
// and the NMS-free [1, N, 6|7] of YOLOv10 and later.
pub fn detect(model: &Model, img: &RgbImage) -> Result<Vec<Quad>, String> {
    let s = model.size;
    let r = (s as f64 / img.width() as f64).min(s as f64 / img.height() as f64);
    let (nw, nh) = (
        ((img.width() as f64 * r).round() as u32).max(1),
        ((img.height() as f64 * r).round() as u32).max(1),
    );
    let (px, py) = ((s - nw) / 2, (s - nh) / 2);
    let resized = image::imageops::resize(img, nw, nh, FilterType::Triangle);
    let mut boxed = RgbImage::from_pixel(s, s, Rgb([114, 114, 114]));
    image::imageops::replace(&mut boxed, &resized, px as i64, py as i64);
    let input: Tensor = tract_ndarray::Array4::from_shape_fn((1, 3, s as usize, s as usize), |(_, c, y, x)| {
        boxed.get_pixel(x as u32, y as u32)[c] as f32 / 255.0
    })
    .into();
    let out = model.plan.run(tvec!(input.into())).map_err(err)?;
    let view = out[0].to_plain_array_view::<f32>().map_err(err)?;
    let shape = view.shape().to_vec();
    if shape.len() != 3 {
        return Err(format!("sortie de modele inattendue : {shape:?}"));
    }
    let back = |x: f64, y: f64| [(x - px as f64) / r, (y - py as f64) / r];
    let unbox = |q: Quad| q.map(|p| back(p[0], p[1]));
    let obb = model.task == "obb";
    let mut dets = Vec::new();
    if shape[2] <= 7 && shape[1] > shape[2] {
        for i in 0..shape[1] {
            let v = |k: usize| view[[0, i, k]] as f64;
            let score = view[[0, i, 4]];
            if score < CONF {
                continue;
            }
            let quad = if obb && shape[2] == 7 {
                rotated(v(0), v(1), v(2), v(3), v(6))
            } else {
                rect(v(0), v(1), v(2), v(3))
            };
            dets.push(Det { quad: unbox(quad), score });
        }
        dets.sort_by(|a, b| b.score.total_cmp(&a.score));
    } else {
        let ch = shape[1];
        let nc = match model.task.as_str() {
            "obb" => ch - 5,
            "segment" if model.classes > 0 => model.classes,
            "segment" => ch.saturating_sub(4 + 32),
            _ if model.classes > 0 && model.classes + 4 <= ch => model.classes,
            _ => ch - 4,
        };
        for i in 0..shape[2] {
            let v = |k: usize| view[[0, k, i]];
            let score = (4..4 + nc).map(v).fold(0.0f32, f32::max);
            if score < CONF {
                continue;
            }
            let (cx, cy, w, h) = (v(0) as f64, v(1) as f64, v(2) as f64, v(3) as f64);
            let quad = if obb {
                rotated(cx, cy, w, h, v(4 + nc) as f64)
            } else {
                rect(cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0)
            };
            dets.push(Det { quad: unbox(quad), score });
        }
        dets = nms(dets);
    }
    let (w, h) = (img.width() as f64, img.height() as f64);
    Ok(dets
        .into_iter()
        .map(|d| d.quad.map(|p| [p[0].clamp(0.0, w), p[1].clamp(0.0, h)]))
        .collect())
}
