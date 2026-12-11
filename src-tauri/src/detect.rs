use image::{GrayImage, Luma, RgbImage};
use imageproc::contours::{find_contours, BorderType};
use imageproc::distance_transform::Norm;
use imageproc::geometry::{approximate_polygon_dp, arc_length, contour_area, convex_hull};
use imageproc::gradients::{horizontal_sobel, vertical_sobel};
use imageproc::point::Point;

use crate::imaging::Quad;

#[derive(serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DetectOpts {
    canny_low: f32,
    canny_high: f32,
    dilate_iter: u8,
    min_area_frac: f64,
    approx_eps: f64,
    allow_min_area_rect: bool,
    force_min_area_rect: bool,
    method: Option<String>,
}

// Canny as OpenCV runs it (L1 gradient, Sobel 3x3, no internal blur), after a
// 5x5 Gaussian. imageproc's version blurs harder and uses L2, which loses the
// weak paper borders of low-contrast scans.
fn canny(gray: &GrayImage, low: f32, high: f32) -> GrayImage {
    let blurred = imageproc::filter::gaussian_blur_f32(gray, 1.1);
    let gx = horizontal_sobel(&blurred);
    let gy = vertical_sobel(&blurred);
    let (w, h) = (gray.width() as i64, gray.height() as i64);
    let idx = |x: i64, y: i64| (y * w + x) as usize;
    let mag: Vec<f32> = gx
        .iter()
        .zip(gy.iter())
        .map(|(a, b)| (a.abs() as f32) + (b.abs() as f32))
        .collect();
    // 0: none, 1: weak, 2: strong.
    let mut state = vec![0u8; (w * h) as usize];
    let mut stack = Vec::new();
    let tan22 = 0.414_213_57f32;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = idx(x, y);
            let m = mag[i];
            if m <= low {
                continue;
            }
            let (dx, dy) = (gx.as_raw()[i] as f32, gy.as_raw()[i] as f32);
            let (ax, ay) = (dx.abs(), dy.abs());
            let (n1, n2) = if ay <= ax * tan22 {
                (idx(x - 1, y), idx(x + 1, y))
            } else if ay > ax / tan22 {
                (idx(x, y - 1), idx(x, y + 1))
            } else if (dx > 0.0) == (dy > 0.0) {
                (idx(x - 1, y - 1), idx(x + 1, y + 1))
            } else {
                (idx(x + 1, y - 1), idx(x - 1, y + 1))
            };
            if m > mag[n1] && m >= mag[n2] {
                if m > high {
                    state[i] = 2;
                    stack.push((x, y));
                } else {
                    state[i] = 1;
                }
            }
        }
    }
    while let Some((x, y)) = stack.pop() {
        for (ox, oy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let (nx, ny) = (x + ox, y + oy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h {
                continue;
            }
            let j = idx(nx, ny);
            if state[j] == 1 {
                state[j] = 2;
                stack.push((nx, ny));
            }
        }
    }
    GrayImage::from_raw(w as u32, h as u32, state.into_iter().map(|s| if s == 2 { 255 } else { 0 }).collect()).unwrap()
}

// Douglas-Peucker on a closed contour, split like OpenCV between two far apart
// points. imageproc's closed mode always keeps the contour's first point as a
// vertex, which lands a corner in the middle of a side.
fn approx_closed(pts: &[Point<i32>], eps: f64) -> Vec<Point<i32>> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let far = |from: usize| {
        let p = pts[from];
        (0..n)
            .max_by_key(|&i| {
                let (dx, dy) = ((pts[i].x - p.x) as i64, (pts[i].y - p.y) as i64);
                dx * dx + dy * dy
            })
            .unwrap()
    };
    let a = far(far(0));
    let b = far(a);
    let chain = |from: usize, to: usize| -> Vec<Point<i32>> {
        let len = (to + n - from) % n;
        (0..=len).map(|k| pts[(from + k) % n]).collect()
    };
    let mut first = approximate_polygon_dp(&chain(a, b), eps, false);
    let mut second = approximate_polygon_dp(&chain(b, a), eps, false);
    first.pop();
    second.pop();
    first.extend(second);
    first
}

// Outermost contours only (OpenCV RETR_EXTERNAL), with their area, largest first.
fn outer_contours(mask: &GrayImage) -> Vec<(Vec<Point<i32>>, f64)> {
    let mut out: Vec<(Vec<Point<i32>>, f64)> = find_contours::<i32>(mask)
        .into_iter()
        .filter(|c| c.border_type == BorderType::Outer && c.parent.is_none())
        .map(|c| {
            let a = contour_area(&c.points);
            (c.points, a)
        })
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

// Rotating calipers over the hull, in floating point (imageproc rounds to the
// point type, which loses sub-pixel precision at working resolution).
fn min_area_rect(points: &[Point<i32>]) -> Option<Quad> {
    let hull = convex_hull(points.to_vec());
    if hull.len() < 3 {
        return None;
    }
    let pts: Vec<(f64, f64)> = hull.iter().map(|p| (p.x as f64, p.y as f64)).collect();
    let mut best: Option<(f64, Quad)> = None;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if len == 0.0 {
            continue;
        }
        let u = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        let v = (-u.1, u.0);
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in &pts {
            let pu = p.0 * u.0 + p.1 * u.1;
            let pv = p.0 * v.0 + p.1 * v.1;
            u0 = u0.min(pu);
            u1 = u1.max(pu);
            v0 = v0.min(pv);
            v1 = v1.max(pv);
        }
        let area = (u1 - u0) * (v1 - v0);
        if best.as_ref().is_none_or(|(ba, _)| area < *ba) {
            let at = |s: f64, t: f64| [s * u.0 + t * v.0, s * u.1 + t * v.1];
            best = Some((area, [at(u0, v0), at(u1, v0), at(u1, v1), at(u0, v1)]));
        }
    }
    best.map(|(_, q)| q)
}

fn is_convex(q: &[[f64; 2]; 4]) -> bool {
    let mut sign = 0.0;
    for i in 0..4 {
        let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if cross == 0.0 || (sign != 0.0 && cross.signum() != sign) {
            return false;
        }
        sign = cross.signum();
    }
    true
}

// Top-left, top-right, bottom-right, bottom-left.
fn order(q: Quad) -> Quad {
    let mut by_sum = q;
    by_sum.sort_by(|a, b| (a[0] + a[1]).total_cmp(&(b[0] + b[1])));
    let mut by_diff = q;
    by_diff.sort_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])));
    [by_sum[0], by_diff[0], by_sum[3], by_diff[3]]
}

fn clamp(q: Quad, w: f64, h: f64) -> Quad {
    q.map(|p| [p[0].clamp(0.0, w), p[1].clamp(0.0, h)])
}

// Moves every side of an ordered convex quad inward by `d` pixels. The edge
// dilation grows the outer contour by that much, which otherwise leaves a band
// of scanner background around the crop.
fn inset(q: Quad, d: f64) -> Quad {
    if d <= 0.0 {
        return q;
    }
    let cx = q.iter().map(|p| p[0]).sum::<f64>() / 4.0;
    let cy = q.iter().map(|p| p[1]).sum::<f64>() / 4.0;
    // Each side as a point and an inward unit normal, shifted by d.
    let lines: Vec<([f64; 2], [f64; 2])> = (0..4)
        .map(|i| {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = (dx * dx + dy * dy).sqrt().max(1e-9);
            let mut n = [-dy / len, dx / len];
            if (cx - a[0]) * n[0] + (cy - a[1]) * n[1] < 0.0 {
                n = [-n[0], -n[1]];
            }
            ([a[0] + n[0] * d, a[1] + n[1] * d], [dx, dy])
        })
        .collect();
    let mut out = q;
    for i in 0..4 {
        let (p1, d1) = lines[(i + 3) % 4];
        let (p2, d2) = lines[i];
        let den = d1[0] * d2[1] - d1[1] * d2[0];
        if den.abs() < 1e-9 {
            return q;
        }
        let t = ((p2[0] - p1[0]) * d2[1] - (p2[1] - p1[1]) * d2[0]) / den;
        out[i] = [p1[0] + t * d1[0], p1[1] + t * d1[1]];
    }
    out
}

fn detect_edges(img: &RgbImage, opts: &DetectOpts) -> Option<Quad> {
    let (w, h) = (img.width() as f64, img.height() as f64);
    let min_area = w * h * opts.min_area_frac;
    let gray = image::imageops::grayscale(img);
    let mut edges = canny(&gray, opts.canny_low, opts.canny_high);
    // A 5x5 kernel applied n times equals one square of radius 2n.
    let grow = 2 * opts.dilate_iter;
    if grow > 0 {
        edges = imageproc::morphology::dilate(&edges, Norm::LInf, grow);
    }
    let contours = outer_contours(&edges);

    let mut quad: Option<Quad> = None;
    if !opts.force_min_area_rect {
        for (pts, area) in contours.iter().take(6) {
            if *area < min_area {
                break;
            }
            let approx = approx_closed(pts, opts.approx_eps * arc_length(pts, true));
            if approx.len() == 4 {
                let q = [0, 1, 2, 3].map(|i| [approx[i].x as f64, approx[i].y as f64]);
                if is_convex(&q) {
                    quad = Some(q);
                    break;
                }
            }
        }
    }
    if quad.is_none() && (opts.allow_min_area_rect || opts.force_min_area_rect) {
        if let Some((pts, area)) = contours.first() {
            if *area >= min_area {
                quad = min_area_rect(pts);
            }
        }
    }
    quad.map(|q| clamp(inset(order(q), grow as f64), w, h))
}

// OpenCV 8-bit HSV saturation.
fn saturation(img: &RgbImage) -> GrayImage {
    GrayImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y).0;
        let max = p.iter().copied().max().unwrap() as u32;
        let min = p.iter().copied().min().unwrap() as u32;
        Luma([if max == 0 { 0 } else { ((255 * (max - min) + max / 2) / max) as u8 }])
    })
}

// Segments a saturated (colored) document off a white scanner background: the
// white margins and the ruler strip have near-zero saturation and drop out.
fn detect_foreground(img: &RgbImage, opts: &DetectOpts) -> Option<Quad> {
    let (w, h) = (img.width() as f64, img.height() as f64);
    let sat = saturation(img);
    let level = imageproc::contrast::otsu_level(&sat);
    // Otsu always splits in two, even on a plain grey page. Without a clear
    // saturation gap the split is noise, so let the edge presets take over.
    let (mut hi, mut nhi, mut lo, mut nlo) = (0u64, 0u64, 0u64, 0u64);
    for p in sat.pixels() {
        if p[0] > level {
            hi += p[0] as u64;
            nhi += 1;
        } else {
            lo += p[0] as u64;
            nlo += 1;
        }
    }
    if nhi == 0 || nlo == 0 || (hi / nhi).saturating_sub(lo / nlo) < 25 {
        return None;
    }
    let mut mask = imageproc::contrast::threshold(&sat, level, imageproc::contrast::ThresholdType::Binary);
    // Closes gaps (text, faded zones) so the page is one region.
    imageproc::morphology::close_mut(&mut mask, Norm::LInf, 7);
    let contours = outer_contours(&mask);
    let (pts, area) = contours.first()?;
    // A blob filling almost the whole frame means nothing was separated.
    if *area < w * h * opts.min_area_frac || *area > w * h * 0.985 {
        return None;
    }
    min_area_rect(pts).map(|q| clamp(order(q), w, h))
}

// Several photos on one sheet (contact sheet, album page): everything that
// differs from the background color, estimated on the frame border, is split
// into blobs, each one a zone. Zones come back in reading order.
fn detect_multi(img: &RgbImage, opts: &DetectOpts) -> Vec<Quad> {
    let (w, h) = (img.width(), img.height());
    let band = (w.min(h) / 100).max(2);
    let mut border: [Vec<u8>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for (x, y, p) in img.enumerate_pixels() {
        if x < band || y < band || x >= w - band || y >= h - band {
            for c in 0..3 {
                border[c].push(p[c]);
            }
        }
    }
    let bg: [i32; 3] = std::array::from_fn(|c| {
        let v = &mut border[c];
        v.sort_unstable();
        v[v.len() / 2] as i32
    });
    let diff = GrayImage::from_fn(w, h, |x, y| {
        let p = img.get_pixel(x, y);
        Luma([(0..3).map(|c| (p[c] as i32 - bg[c]).unsigned_abs()).max().unwrap() as u8])
    });
    let level = imageproc::contrast::otsu_level(&diff).max(12);
    let mut mask = imageproc::contrast::threshold(&diff, level, imageproc::contrast::ThresholdType::Binary);
    imageproc::morphology::close_mut(&mut mask, Norm::LInf, 3);
    imageproc::morphology::open_mut(&mut mask, Norm::LInf, 2);
    let (fw, fh) = (w as f64, h as f64);
    let mut quads: Vec<Quad> = outer_contours(&mask)
        .into_iter()
        .filter(|(_, a)| *a >= fw * fh * opts.min_area_frac && *a <= fw * fh * 0.97)
        .filter_map(|(pts, _)| min_area_rect(&pts))
        .map(|q| clamp(order(q), fw, fh))
        .collect();
    let row = fh * 0.15;
    let key = |q: &Quad| {
        let cx = q.iter().map(|p| p[0]).sum::<f64>() / 4.0;
        let cy = q.iter().map(|p| p[1]).sum::<f64>() / 4.0;
        ((cy / row).floor() as i64, cx)
    };
    quads.sort_by(|a, b| {
        let (ra, xa) = key(a);
        let (rb, xb) = key(b);
        ra.cmp(&rb).then(xa.total_cmp(&xb))
    });
    quads
}

// Zones found by one preset: at most one, except for the multi-photo methods.
pub fn detect(img: &RgbImage, opts: &DetectOpts) -> Vec<Quad> {
    match opts.method.as_deref() {
        Some("multi") => detect_multi(img, opts),
        Some("foreground") => detect_foreground(img, opts).into_iter().collect(),
        Some("photo") => crate::frame::detect(img, opts.min_area_frac, false),
        Some("photos") => crate::frame::detect(img, opts.min_area_frac, true),
        _ => detect_edges(img, opts).into_iter().collect(),
    }
}

// First preset of the list that finds something.
pub fn detect_cascade(img: &RgbImage, list: &[DetectOpts]) -> Vec<Quad> {
    list.iter()
        .map(|o| detect(img, o))
        .find(|z| !z.is_empty())
        .unwrap_or_default()
}
