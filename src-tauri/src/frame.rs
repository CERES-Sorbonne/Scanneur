use image::{GrayImage, Luma, RgbImage};
use imageproc::gradients::{horizontal_sobel, vertical_sobel};

use crate::imaging::Quad;

// Gradient response treated as a full edge / full texture (Sobel units, about
// 4x the grey level step after the blur).
const EDGE_T: f32 = 40.0;
const TEX_T: f32 = 60.0;
// Below this, texture is paper grain or scanner noise, not picture content.
const TEX_DEAD: f32 = 20.0;
// Line candidates kept per axis.
const LINES: usize = 30;

// Per-pixel maps of the deskewed image, as prefix sums so any side or band of
// a candidate rectangle is measured in constant time.
pub struct Maps {
    w: usize,
    h: usize,
    // Horizontal edges, one sign each, prefix-summed along rows: (w + 1) * h.
    hp: Vec<f32>,
    hn: Vec<f32>,
    // Vertical edges, prefix-summed along columns: (h + 1) * w.
    vp: Vec<f32>,
    vn: Vec<f32>,
    // 2D integral images of texture and grey level: (w + 1) * (h + 1).
    tex: Vec<f64>,
    lum: Vec<f64>,
}

impl Maps {
    pub fn new(gray: &GrayImage) -> Maps {
        let (w, h) = (gray.width() as usize, gray.height() as usize);
        let blurred = imageproc::filter::gaussian_blur_f32(gray, 1.2);
        let gx = horizontal_sobel(&blurred);
        let gy = vertical_sobel(&blurred);
        let (gx, gy) = (gx.as_raw(), gy.as_raw());
        let at = |v: &[i16], x: usize, y: usize| v[y * w + x] as f32;

        // A straight side drifts by a pixel or two over its length (residual
        // skew, paper waviness): take the best response within +-2 pixels
        // across the side.
        let mut hp = vec![0f32; (w + 1) * h];
        let mut hn = vec![0f32; (w + 1) * h];
        for y in 0..h {
            let (y0, y1) = (y.saturating_sub(2), (y + 2).min(h - 1));
            for x in 0..w {
                let (mut p, mut n) = (0f32, 0f32);
                for yy in y0..=y1 {
                    let g = at(gy, x, yy) / EDGE_T;
                    p = p.max(g);
                    n = n.max(-g);
                }
                let i = y * (w + 1) + x;
                hp[i + 1] = hp[i] + p.min(1.0);
                hn[i + 1] = hn[i] + n.min(1.0);
            }
        }
        let mut vp = vec![0f32; (h + 1) * w];
        let mut vn = vec![0f32; (h + 1) * w];
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(2), (x + 2).min(w - 1));
            for y in 0..h {
                let (mut p, mut n) = (0f32, 0f32);
                for xx in x0..=x1 {
                    let g = at(gx, xx, y) / EDGE_T;
                    p = p.max(g);
                    n = n.max(-g);
                }
                let i = x * (h + 1) + y;
                vp[i + 1] = vp[i] + p.min(1.0);
                vn[i + 1] = vn[i] + n.min(1.0);
            }
        }
        let integral = |f: &dyn Fn(usize, usize) -> f64| {
            let mut s = vec![0f64; (w + 1) * (h + 1)];
            for y in 0..h {
                let mut row = 0f64;
                for x in 0..w {
                    row += f(x, y);
                    s[(y + 1) * (w + 1) + x + 1] = s[y * (w + 1) + x + 1] + row;
                }
            }
            s
        };
        let tex = integral(&|x, y| {
            ((at(gx, x, y).abs() + at(gy, x, y).abs() - TEX_DEAD).max(0.0) / TEX_T).min(1.0) as f64
        });
        let lum = integral(&|x, y| gray.get_pixel(x as u32, y as u32)[0] as f64);
        Maps { w, h, hp, hn, vp, vn, tex, lum }
    }

    // Mean of an integral image over [x0, x1) x [y0, y1), None when empty.
    fn mean(&self, s: &[f64], x0: i64, y0: i64, x1: i64, y1: i64) -> Option<f64> {
        let (x0, x1) = (x0.clamp(0, self.w as i64) as usize, x1.clamp(0, self.w as i64) as usize);
        let (y0, y1) = (y0.clamp(0, self.h as i64) as usize, y1.clamp(0, self.h as i64) as usize);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let r = self.w + 1;
        let sum = s[y1 * r + x1] - s[y0 * r + x1] - s[y1 * r + x0] + s[y0 * r + x0];
        Some(sum / ((x1 - x0) * (y1 - y0)) as f64)
    }

    // Share of row `y` between x0 and x1 that is a same-sign horizontal edge.
    fn h_support(&self, y: usize, x0: usize, x1: usize) -> f64 {
        let r = y * (self.w + 1);
        let n = (x1 - x0).max(1) as f32;
        let p = (self.hp[r + x1] - self.hp[r + x0]) / n;
        let q = (self.hn[r + x1] - self.hn[r + x0]) / n;
        p.max(q) as f64
    }

    fn v_support(&self, x: usize, y0: usize, y1: usize) -> f64 {
        let r = x * (self.h + 1);
        let n = (y1 - y0).max(1) as f32;
        let p = (self.vp[r + y1] - self.vp[r + y0]) / n;
        let q = (self.vn[r + y1] - self.vn[r + y0]) / n;
        p.max(q) as f64
    }

    // Raw per-pixel edge response of one row (or column) and one sign.
    fn line_values(&self, horizontal: bool, i: usize, positive: bool) -> Vec<f32> {
        let (sums, n) = match (horizontal, positive) {
            (true, true) => (&self.hp, self.w),
            (true, false) => (&self.hn, self.w),
            (false, true) => (&self.vp, self.h),
            (false, false) => (&self.vn, self.h),
        };
        let r = i * (n + 1);
        (0..n).map(|k| sums[r + k + 1] - sums[r + k]).collect()
    }

    // Strongest rows (or columns), as positions, plus both image borders. A
    // row scores by its best continuous run of same-sign edge (maximum
    // subarray of the response minus a gap cost), so a long print side beats
    // a row crossing a textured area.
    fn lines(&self, horizontal: bool) -> Vec<usize> {
        let len = if horizontal { self.h } else { self.w };
        let score: Vec<f32> = (0..len)
            .map(|i| {
                [true, false]
                    .iter()
                    .map(|&pos| {
                        let (mut best, mut run) = (0f32, 0f32);
                        for v in self.line_values(horizontal, i, pos) {
                            run = (run + v - 0.35).max(0.0);
                            best = best.max(run);
                        }
                        best
                    })
                    .fold(0f32, f32::max)
            })
            .collect();
        let mut order: Vec<usize> = (1..len - 1).collect();
        order.sort_by(|a, b| score[*b].total_cmp(&score[*a]));
        let mut out: Vec<usize> = Vec::new();
        for i in order {
            if out.len() >= LINES {
                break;
            }
            if out.iter().all(|&j| i.abs_diff(j) > 3) {
                out.push(i);
            }
        }
        out.push(0);
        out.push(len - 1);
        out.sort_unstable();
        out
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cand {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    pub score: f64,
    // Side sharpness, surrounding flatness, and the flatness around the
    // busiest side alone.
    pub e: f64,
    pub f: f64,
    pub fmin: f64,
}

// Scores the rectangle [x0, x1] x [y0, y1]: sharp straight sides, a flat
// surrounding (mount, scanner background) and a textured interior (the print).
// Returns [score, sides, surrounding, interior, area share, busiest side].
pub fn parts(m: &Maps, x0: usize, y0: usize, x1: usize, y1: usize) -> [f64; 6] {
    let (w, h) = (m.w as i64, m.h as i64);
    let (bw, bh) = (x1 - x0, y1 - y0);
    let band = ((m.w.min(m.h) as f64) * 0.015).max(4.0) as i64;
    let (ix0, iy0, ix1, iy1) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
    // Corners of old prints are often rounded or torn: measure the middle of
    // each side.
    let (mx, my) = (bw / 10, bh / 10);
    let on_border = [y0 == 0, y1 == m.h - 1, x0 == 0, x1 == m.w - 1];
    let support = [
        m.h_support(y0, x0 + mx, x1 - mx),
        m.h_support(y1, x0 + mx, x1 - mx),
        m.v_support(x0, y0 + my, y1 - my),
        m.v_support(x1, y0 + my, y1 - my),
    ];
    let outside = [
        m.mean(&m.tex, ix0 + mx as i64, iy0 - 3 - band, ix1 - mx as i64, iy0 - 3),
        m.mean(&m.tex, ix0 + mx as i64, iy1 + 4, ix1 - mx as i64, iy1 + 4 + band),
        m.mean(&m.tex, ix0 - 3 - band, iy0 + my as i64, ix0 - 3, iy1 - my as i64),
        m.mean(&m.tex, ix1 + 4, iy0 + my as i64, ix1 + 4 + band, iy1 - my as i64),
    ];
    let mut e = 1.0;
    let mut f = 1.0;
    let mut fmin: f64 = 1.0;
    for i in 0..4 {
        let s = if on_border[i] { 0.45 } else { support[i] };
        e *= s.max(1e-3);
        let t = if on_border[i] { 0.0 } else { outside[i].unwrap_or(0.0) };
        let fi = 1.0 / (1.0 + (t / 0.12).powi(2));
        f *= fi;
        fmin = fmin.min(fi);
    }
    let e = e.powf(0.25);
    let f = f.powf(0.5);
    let inset = band + 3;
    let tin = m.mean(&m.tex, ix0 + inset, iy0 + inset, ix1 - inset, iy1 - inset).unwrap_or(0.0);
    let area = (bw * bh) as f64 / (w * h) as f64;
    [e * f * tin.sqrt() * area.powf(0.25), e, f, tin, area, fmin]
}

fn search(m: &Maps, min_area: f64) -> Vec<Cand> {
    let rows = m.lines(true);
    let cols = m.lines(false);
    let total = (m.w * m.h) as f64;
    let mut out = Vec::new();
    for (a, &y0) in rows.iter().enumerate() {
        for &y1 in &rows[a + 1..] {
            if ((y1 - y0) as f64) < m.h as f64 * 0.12 {
                continue;
            }
            for (b, &x0) in cols.iter().enumerate() {
                for &x1 in &cols[b + 1..] {
                    let (bw, bh) = ((x1 - x0) as f64, (y1 - y0) as f64);
                    if bw < m.w as f64 * 0.12 || bw * bh < total * min_area {
                        continue;
                    }
                    // Colour charts and rulers are long thin strips.
                    if bw / bh > 4.5 || bh / bw > 4.5 {
                        continue;
                    }
                    let [score, e, f, _, _, fmin] = parts(m, x0, y0, x1, y1);
                    out.push(Cand { x0, y0, x1, y1, score, e, f, fmin });
                }
            }
        }
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

// Dominant skew of the long straight edges, in radians, within +-6 degrees:
// the angle whose projections of the edge pixels pile up most sharply.
fn skew(gray: &GrayImage) -> f64 {
    let blurred = imageproc::filter::gaussian_blur_f32(gray, 1.2);
    let gx = horizontal_sobel(&blurred);
    let gy = vertical_sobel(&blurred);
    let (w, h) = (gray.width() as usize, gray.height() as usize);
    let mut pts: Vec<(f64, f64, bool, f64)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (gx.as_raw()[y * w + x] as f64, gy.as_raw()[y * w + x] as f64);
            let mag = a.abs() + b.abs();
            if mag > 120.0 {
                pts.push((x as f64, y as f64, b.abs() > a.abs(), mag.min(400.0)));
            }
        }
    }
    let diag = ((w * w + h * h) as f64).sqrt() as usize + 2;
    let mut best = (0.0, f64::MIN);
    let mut hist = vec![0f64; diag * 2];
    let mut a = -6.0f64;
    while a <= 6.0 + 1e-9 {
        let t = a.to_radians();
        let (s, c) = t.sin_cos();
        hist.iter_mut().for_each(|v| *v = 0.0);
        for &(x, y, horiz, wgt) in &pts {
            let rho = if horiz { y * c - x * s } else { x * c + y * s + diag as f64 };
            let i = rho.round() as i64;
            if i >= 0 && (i as usize) < hist.len() {
                hist[i as usize] += wgt;
            }
        }
        let sharp: f64 = hist.iter().map(|v| v * v).sum();
        if sharp > best.1 {
            best = (t, sharp);
        }
        a += 0.25;
    }
    best.0
}

fn rotate_point(p: [f64; 2], c: [f64; 2], t: f64) -> [f64; 2] {
    let (s, k) = t.sin_cos();
    let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
    [c[0] + dx * k - dy * s, c[1] + dx * s + dy * k]
}

fn deskew(gray: &GrayImage, t: f64) -> GrayImage {
    let mut lums: Vec<u8> = gray.pixels().map(|p| p[0]).collect();
    lums.sort_unstable();
    let fill = Luma([lums[lums.len() / 2]]);
    imageproc::geometric_transformations::rotate_about_center(
        gray,
        -t as f32,
        imageproc::geometric_transformations::Interpolation::Bilinear,
        fill,
    )
}

// Ranked rectangles in deskewed coordinates, and the skew angle. Content lines
// (maps, roofs) can fool the skew estimate, so the upright image is searched
// too and the better best score wins.
pub fn candidates(img: &RgbImage, min_area: f64) -> (Vec<Cand>, f64, Maps) {
    let gray = image::imageops::grayscale(img);
    let m = Maps::new(&gray);
    let upright = search(&m, min_area);
    let t = skew(&gray);
    if t.abs() < 0.2f64.to_radians() {
        return (upright, 0.0, m);
    }
    let mt = Maps::new(&deskew(&gray, t));
    let tilted = search(&mt, min_area);
    let top = |c: &Vec<Cand>| c.first().map_or(0.0, |c| c.score);
    if top(&tilted) > top(&upright) {
        (tilted, t, mt)
    } else {
        (upright, 0.0, m)
    }
}

pub fn to_quad(c: &Cand, t: f64, w: f64, h: f64) -> Quad {
    let center = [w / 2.0, h / 2.0];
    let (x0, y0, x1, y1) = (c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64);
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| {
        let q = rotate_point(p, center, t);
        [q[0].clamp(0.0, w), q[1].clamp(0.0, h)]
    })
}

impl Cand {
    fn area_px(&self) -> f64 {
        ((self.x1 - self.x0) * (self.y1 - self.y0)) as f64
    }

    fn overlap(&self, o: &Cand) -> f64 {
        let w = self.x1.min(o.x1).saturating_sub(self.x0.max(o.x0));
        let h = self.y1.min(o.y1).saturating_sub(self.y0.max(o.y0));
        (w * h) as f64 / self.area_px().min(o.area_px())
    }

    // `o` lies inside, each side at least `mx` / `my` pixels in.
    fn contains(&self, o: &Cand, mx: usize, my: usize) -> bool {
        o.x0 >= self.x0 + mx && o.x1 + mx <= self.x1 && o.y0 >= self.y0 + my && o.y1 + my <= self.y1
    }

    // Looks like a print on its own: sharp sides and a flat surrounding.
    fn clean(&self) -> bool {
        self.e >= 0.8 && self.f >= 0.85 && self.fmin >= 0.6
    }

    fn union(&self, o: &Cand) -> Cand {
        Cand {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
            ..*self
        }
    }
}

// Candidates considered by the selection, best first.
const POOL: usize = 400;

// `inner` is a print on the mount `outer`: clean, nearly as good, and the
// band between them is much flatter than the print (a picture region cut out
// of a larger picture leaves picture content in that band).
fn mounted(m: &Maps, outer: &Cand, inner: &Cand, w: usize, h: usize) -> bool {
    if !inner.clean() || inner.score < outer.score * 0.75 || inner.area_px() < outer.area_px() * 0.12 {
        return false;
    }
    if !outer.contains(inner, w / 50, h / 50) {
        return false;
    }
    // Both rectangles' own sides are kept out of the band.
    let sum = |c: &Cand, d: i64| {
        let (x0, y0, x1, y1) = (c.x0 as i64 + d, c.y0 as i64 + d, c.x1 as i64 - d, c.y1 as i64 - d);
        let a = ((x1 - x0).max(0) * (y1 - y0).max(0)) as f64;
        (m.mean(&m.tex, x0, y0, x1, y1).unwrap_or(0.0) * a, a)
    };
    let edge = ((m.w.min(m.h) as f64) * 0.015).max(4.0) as i64 + 3;
    let (so, ao) = sum(outer, edge);
    let (si, ai) = sum(inner, -edge);
    let (print, ap) = sum(inner, edge);
    let ring = (so - si) / (ao - ai).max(1.0);
    ring < print / ap.max(1.0) * 0.3
}

// Mount, mat and print nest: while a print sits inside the current rectangle,
// the current one is only the mount around it.
fn innermost(m: &Maps, c: &[Cand], w: usize, h: usize) -> Cand {
    let mut cur = c[0];
    loop {
        let inner = c.iter().take(POOL).find(|o| mounted(m, &cur, o, w, h));
        match inner {
            Some(o) => cur = *o,
            None => return cur,
        }
    }
}

// The other view of a stereo card (or of a pair stacked vertically): same
// size, aligned, next to `a` without overlapping it.
fn partner(c: &[Cand], a: &Cand, w: usize, h: usize) -> Option<Cand> {
    let near = |p: usize, q: usize, d: usize| p.abs_diff(q) <= d;
    let (tw, th) = (w / 30, h / 30);
    c.iter().take(POOL).copied().find(|o| {
        if o.score < a.score * 0.6 || o.overlap(a) > 0.05 {
            return false;
        }
        let (aw, ah) = ((a.x1 - a.x0) as f64, (a.y1 - a.y0) as f64);
        let (ow, oh) = ((o.x1 - o.x0) as f64, (o.y1 - o.y0) as f64);
        let side = near(o.y0, a.y0, th)
            && near(o.y1, a.y1, th)
            && (0.8..1.25).contains(&(ow / aw))
            && (near(o.x0, a.x1, tw) || near(o.x1, a.x0, tw));
        let stacked = near(o.x0, a.x0, tw)
            && near(o.x1, a.x1, tw)
            && (0.8..1.25).contains(&(oh / ah))
            && (near(o.y0, a.y1, th) || near(o.y1, a.y0, th));
        side || stacked
    })
}

// Every separate print of a contact sheet, album page or stereo card: best
// first, skipping overlaps and mounts that only frame other prints.
fn every(m: &Maps, c: &[Cand], w: usize, h: usize) -> Vec<Cand> {
    let pool = &c[..c.len().min(POOL)];
    let floor = pool[0].score * 0.5;
    let mut out: Vec<Cand> = Vec::new();
    for a in pool {
        if a.score < floor || out.len() >= 12 {
            break;
        }
        if out.iter().any(|o| o.overlap(a) > 0.1) {
            continue;
        }
        let mount = pool.iter().any(|o| mounted(m, a, o, w, h));
        if !mount {
            out.push(*a);
        }
    }
    out
}

fn full_quad(img: &RgbImage) -> Quad {
    let (w, h) = (img.width() as f64, img.height() as f64);
    [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]
}

// Pearson correlation of two equally long series.
fn ncc(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for (p, q) in a.iter().zip(b) {
        num += (p - ma) * (q - mb);
        da += (p - ma).powi(2);
        db += (q - mb).powi(2);
    }
    num / (da * db).sqrt().max(1e-9)
}

// Two views of a stereo pair: their coarse grey layouts correlate strongly,
// unlike two halves of one picture or of a map. Columns may be shifted a
// little (parallax, views cropped slightly differently).
fn alike(m: &Maps, a: &Cand, b: &Cand) -> bool {
    const N: usize = 16;
    let grid = |c: &Cand| -> Vec<f64> {
        let (cw, ch) = ((c.x1 - c.x0) as f64 / N as f64, (c.y1 - c.y0) as f64 / N as f64);
        (0..N * N)
            .map(|k| {
                let (x, y) = (c.x0 as f64 + (k % N) as f64 * cw, c.y0 as f64 + (k / N) as f64 * ch);
                m.mean(&m.lum, x as i64, y as i64, (x + cw) as i64, (y + ch) as i64).unwrap_or(0.0)
            })
            .collect()
    };
    let (ga, gb) = (grid(a), grid(b));
    let best = (-2i64..=2)
        .map(|s| {
            let cols = |g: &[f64], from: i64| -> Vec<f64> {
                (0..N * N)
                    .filter(|k| {
                        let x = (k % N) as i64 - from;
                        (0..N as i64 - s.abs()).contains(&x)
                    })
                    .map(|k| g[k])
                    .collect()
            };
            ncc(&cols(&ga, s.max(0)), &cols(&gb, (-s).max(0)))
        })
        .fold(f64::MIN, f64::max);
    best > 0.55
}

// Splits `a` into the views of a stereo card, recursively: two aligned,
// near-identical halves that together cover it.
fn split(m: &Maps, c: &[Cand], a: &Cand, w: usize, h: usize, depth: u8) -> Vec<Cand> {
    if depth < 3 {
        for b in c.iter().take(POOL) {
            let share = b.area_px() / a.area_px();
            if !(0.3..0.7).contains(&share) || b.overlap(a) < 0.98 || b.score < a.score * 0.6 {
                continue;
            }
            if let Some(p) = partner(c, b, w, h) {
                let u = b.union(&p);
                if p.overlap(a) >= 0.98 && u.area_px() >= a.area_px() * 0.85 && alike(m, b, &p) {
                    let mut out = split(m, c, b, w, h, depth + 1);
                    out.extend(split(m, c, &p, w, h, depth + 1));
                    return out;
                }
            }
        }
    }
    vec![*a]
}

pub fn detect(img: &RgbImage, min_area: f64, multi: bool) -> Vec<Quad> {
    let (c, t, m) = candidates(img, min_area);
    if c.is_empty() {
        return Vec::new();
    }
    let (w, h) = (img.width() as usize, img.height() as usize);
    // No sharp frame anywhere: the picture already fills the scan.
    if c[0].e < 0.6 {
        return vec![full_quad(img)];
    }
    let picked = if multi {
        let mut v: Vec<Cand> = every(&m, &c, w, h).iter().flat_map(|a| split(&m, &c, a, w, h, 0)).collect();
        let row = h as f64 * 0.15;
        v.sort_by(|a, b| {
            let ka = ((a.y0 as f64 / row).floor() as i64, a.x0);
            let kb = ((b.y0 as f64 / row).floor() as i64, b.x0);
            ka.cmp(&kb)
        });
        v
    } else {
        let a = innermost(&m, &c, w, h);
        vec![partner(&c, &a, w, h).map_or(a, |p| a.union(&p))]
    };
    picked
        .iter()
        .map(|k| to_quad(k, t, img.width() as f64, img.height() as f64))
        .collect()
}
