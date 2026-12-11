use image::{DynamicImage, GrayImage, Luma, Rgb, RgbImage};
use imageproc::geometric_transformations::{warp_into, Interpolation, Projection};

use crate::imaging::Quad;

#[derive(serde::Deserialize, Clone)]
pub struct Params {
    pub binarize: i32,
    pub brightness: i32,
    pub contrast: i32,
    pub bw: bool,
    #[serde(default)]
    pub uniform: Uniform,
}

// Batch uniformization: none, greyscale, or colour (paper neutralized).
#[derive(serde::Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Uniform {
    #[default]
    None,
    Gray,
    Color,
}

impl Params {
    pub fn key(&self) -> String {
        // Tags are versioned so renders of an earlier algorithm are not reused.
        let u = match self.uniform {
            Uniform::None => "0",
            Uniform::Gray => "g2",
            Uniform::Color => "c2",
        };
        format!("{}:{}:{}:{}:{}", self.binarize, self.brightness, self.contrast, self.bw, u)
    }
}

fn percentile(hist: &[u64; 256], total: u64, q: f64) -> usize {
    let target = (total as f64 * q) as u64;
    let mut acc = 0;
    for (v, n) in hist.iter().enumerate() {
        acc += n;
        if acc > target {
            return v;
        }
    }
    255
}

// Grey levels for the "uniformize" option, so a batch mixing colour and
// greyscale scans comes out homogeneous. Anchored on the paper (90th
// percentile, the bulk of a page) which always lands on the same light grey,
// while the darkest 1% is brought towards a dark grey. The gain is bounded so
// a faded page is not pushed into harsh contrast, and nothing is clipped to
// pure white or black on purpose.
const PAPER: f64 = 232.0;
const DARK: f64 = 40.0;

fn sample_step(w: u32, h: u32) -> usize {
    ((w as u64 * h as u64) / 400_000).max(1) as usize
}

// Paper level and gain from a luminance histogram.
fn paper_gain(hist: &[u64; 256]) -> (f64, f64) {
    let total: u64 = hist.iter().sum();
    let paper = percentile(hist, total, 0.90) as f64;
    let dark = percentile(hist, total, 0.01) as f64;
    let gain = if paper - dark < 1.0 {
        1.0
    } else {
        ((PAPER - DARK) / (paper - dark)).clamp(0.8, 1.8)
    };
    (paper, gain)
}

fn auto_levels(gray: &GrayImage) -> [u8; 256] {
    let mut hist = [0u64; 256];
    for p in gray.pixels().step_by(sample_step(gray.width(), gray.height())) {
        hist[p[0] as usize] += 1;
    }
    let (paper, gain) = paper_gain(&hist);
    std::array::from_fn(|v| (PAPER - (paper - v as f64) * gain).round().clamp(0.0, 255.0) as u8)
}

fn luma(r: f64, g: f64, b: f64) -> f64 {
    0.299 * r + 0.587 * g + 0.114 * b
}

// Colour variant: each channel is shifted so the paper becomes neutral (white
// balance), then the luminance gets the same paper-anchored levels as the grey
// mode. The chroma (channel minus luminance) is kept as is, so the ink keeps
// its colour without being oversaturated by the contrast gain.
fn uniform_color(img: &mut RgbImage, adjust: &[u8; 256]) {
    let mut hist = [[0u64; 256]; 4];
    for p in img.pixels().step_by(sample_step(img.width(), img.height())) {
        for c in 0..3 {
            hist[c][p[c] as usize] += 1;
        }
        hist[3][luma(p[0] as f64, p[1] as f64, p[2] as f64).round() as usize] += 1;
    }
    let total: u64 = hist[3].iter().sum();
    let (paper, gain) = paper_gain(&hist[3]);
    let shift: [f64; 3] = std::array::from_fn(|c| paper - percentile(&hist[c], total, 0.90) as f64);
    for p in img.pixels_mut() {
        let wb: [f64; 3] = std::array::from_fn(|c| p[c] as f64 + shift[c]);
        let l = luma(wb[0], wb[1], wb[2]);
        let target = PAPER - (paper - l) * gain;
        for c in 0..3 {
            let v = (target + wb[c] - l).round().clamp(0.0, 255.0) as usize;
            p[c] = adjust[v];
        }
    }
}

pub fn full_quad(w: f64, h: f64) -> Quad {
    [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]
}

pub fn scale_quad(q: &Quad, s: f64) -> Quad {
    q.map(|p| [p[0] * s, p[1] * s])
}

// Perspective warp of the quad to a flat rectangle, then brightness/contrast
// and optional adaptive B&W. Shared by previews (working resolution) and the
// full-resolution export, so both render the same way.
pub fn transform(src: &RgbImage, quad: &Quad, params: &Params) -> Result<DynamicImage, String> {
    let [tl, tr, br, bl] = *quad;
    let dist = |a: [f64; 2], b: [f64; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    let out_w = dist(br, bl).max(dist(tr, tl)).round().max(1.0) as u32;
    let out_h = dist(tr, br).max(dist(tl, bl)).round().max(1.0) as u32;

    // warp_into expects the source -> output mapping (it inverts it to sample).
    let from = [tl, tr, br, bl].map(|p| (p[0] as f32, p[1] as f32));
    let to = [
        (0.0f32, 0.0f32),
        ((out_w - 1) as f32, 0.0),
        ((out_w - 1) as f32, (out_h - 1) as f32),
        (0.0, (out_h - 1) as f32),
    ];
    let proj = Projection::from_control_points(from, to).ok_or("projection failed")?;
    let mut warped = RgbImage::new(out_w, out_h);
    warp_into(src, &proj, Interpolation::Bilinear, Rgb([0, 0, 0]), &mut warped);

    let alpha = (100.0 + params.contrast as f64) / 100.0;
    let beta = params.brightness as f64;
    let adjust: [u8; 256] =
        std::array::from_fn(|v| (alpha * v as f64 + beta).round().clamp(0.0, 255.0) as u8);
    let neutral = params.brightness == 0 && params.contrast == 0;

    if params.uniform == Uniform::Color && !params.bw {
        uniform_color(&mut warped, &adjust);
        return Ok(DynamicImage::ImageRgb8(warped));
    }
    if params.uniform == Uniform::None && !params.bw {
        if !neutral {
            for v in warped.iter_mut() {
                *v = adjust[*v as usize];
            }
        }
        return Ok(DynamicImage::ImageRgb8(warped));
    }

    let mut gray = DynamicImage::ImageRgb8(warped).to_luma8();
    let uniform = params.uniform != Uniform::None;
    let lut: [u8; 256] = if uniform {
        let levels = auto_levels(&gray);
        std::array::from_fn(|v| adjust[levels[v] as usize])
    } else {
        adjust
    };
    if uniform || !neutral {
        for v in gray.iter_mut() {
            *v = lut[*v as usize];
        }
    }
    if !params.bw {
        return Ok(DynamicImage::ImageLuma8(gray));
    }
    // Local mean threshold. The window scales with the image (radius 7 at
    // 1000 px) so the full-resolution export matches the preview; the offset
    // keeps plain paper white (0 makes noise flip about half its pixels).
    let radius = ((7.0 * out_w.max(out_h) as f64 / 1000.0).round() as u32).max(1);
    let mean = imageproc::filter::box_filter(&gray, radius, radius);
    let c = (params.binarize as f64 / 10.0).round() as i32;
    let out = GrayImage::from_fn(out_w, out_h, |x, y| {
        let t = mean.get_pixel(x, y)[0] as i32 - c;
        Luma([if gray.get_pixel(x, y)[0] as i32 > t { 255 } else { 0 }])
    });
    Ok(DynamicImage::ImageLuma8(out))
}

// Sharpness: 90th percentile of the Laplacian variance over 128 px tiles, at
// half resolution for large scans. The tiles keep blank areas from diluting the
// score, the percentile picks the textured ones, and halving averages sensor
// noise out while keeping far more detail than the 1000 px working image.
pub fn blur_score(full: &DynamicImage) -> f64 {
    let mut gray = full.to_luma8();
    if gray.width().max(gray.height()) >= 2000 {
        let (w, h) = (gray.width() / 2, gray.height() / 2);
        let src = &gray;
        gray = GrayImage::from_fn(w, h, |x, y| {
            let s = src.get_pixel(2 * x, 2 * y)[0] as u32
                + src.get_pixel(2 * x + 1, 2 * y)[0] as u32
                + src.get_pixel(2 * x, 2 * y + 1)[0] as u32
                + src.get_pixel(2 * x + 1, 2 * y + 1)[0] as u32;
            Luma([((s + 2) / 4) as u8])
        });
    }
    let (w, h) = (gray.width(), gray.height());
    let tile = 128.min(w).min(h);
    if tile < 3 {
        return 0.0;
    }
    let px = |x: u32, y: u32| gray.get_pixel(x, y)[0] as f64;
    let mut scores = Vec::new();
    for ty in 0..h / tile {
        for tx in 0..w / tile {
            let (x0, y0) = (tx * tile, ty * tile);
            let (mut sum, mut sq, mut n) = (0.0, 0.0, 0.0);
            for y in y0 + 1..y0 + tile - 1 {
                for x in x0 + 1..x0 + tile - 1 {
                    let l = px(x - 1, y) + px(x + 1, y) + px(x, y - 1) + px(x, y + 1) - 4.0 * px(x, y);
                    sum += l;
                    sq += l * l;
                    n += 1.0;
                }
            }
            let mean = sum / n;
            scores.push(sq / n - mean * mean);
        }
    }
    scores.sort_by(f64::total_cmp);
    scores[((scores.len() - 1) as f64 * 0.9).round() as usize]
}
