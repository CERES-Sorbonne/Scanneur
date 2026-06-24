import { loadCv } from "./cv";
import type { DetectOpts, Point, ProcessParams } from "./types";

// Each request carries pixels already decoded (and downscaled) by Rust: a 16
// byte little-endian header (origW, origH, outW, outH) then the RGBA bytes.
type BlurReq = { id: number; op: "blur"; buf: ArrayBuffer };
type DetectReq = {
  id: number;
  op: "detect";
  buf: ArrayBuffer;
  opts: DetectOpts;
};
type ProcessReq = {
  id: number;
  op: "process";
  buf: ArrayBuffer;
  corners: [Point, Point, Point, Point] | null;
  params: ProcessParams;
  // When corners are unknown, detect them in this same pass (one decode). The
  // presets are tried in order (strict to permissive); the first hit wins.
  detectOptsList?: DetectOpts[];
};
type Req = BlurReq | DetectReq | ProcessReq;

interface Decoded {
  mat: any;
  scale: number;
  width: number;
  height: number;
}

// One canvas reused to encode the processed result. Creating a fresh
// OffscreenCanvas per image exhausts graphics contexts in long batches.
let scratch: OffscreenCanvas | null = null;
function scratchCtx(w: number, h: number): OffscreenCanvasRenderingContext2D {
  if (!scratch) scratch = new OffscreenCanvas(w, h);
  else {
    scratch.width = w;
    scratch.height = h;
  }
  return scratch.getContext("2d")!;
}

// Builds an OpenCV mat from the Rust-decoded RGBA payload. No image decoding
// happens in the worker, which is what kept crashing the WebView at scale.
function decode(cv: any, buf: ArrayBuffer): Decoded {
  const v = new DataView(buf);
  const width = v.getUint32(0, true);
  const height = v.getUint32(4, true);
  const outW = v.getUint32(8, true);
  const outH = v.getUint32(12, true);
  const pixels = new Uint8ClampedArray(buf, 16, outW * outH * 4);
  // matFromImageData only reads data/width/height; a plain object avoids
  // ImageData constructor quirks with offset-backed typed arrays.
  const mat = cv.matFromImageData({ data: pixels, width: outW, height: outH });
  return { mat, scale: outW / width, width, height };
}

// Scales working-resolution corners back to original image coordinates.
function toOriginal(
  c: [Point, Point, Point, Point] | null,
  scale: number,
): [Point, Point, Point, Point] | null {
  if (!c) return null;
  return c.map((p) => ({ x: p.x / scale, y: p.y / scale })) as [
    Point,
    Point,
    Point,
    Point,
  ];
}

// Orders 4 unsorted points as top-left, top-right, bottom-right, bottom-left.
function orderCorners(pts: Point[]): [Point, Point, Point, Point] {
  const bySum = [...pts].sort((a, b) => a.x + a.y - (b.x + b.y));
  const byDiff = [...pts].sort((a, b) => a.y - a.x - (b.y - b.x));
  return [bySum[0], byDiff[0], bySum[3], byDiff[3]];
}

// Segments a saturated (colored) document off a white scanner background. Far
// more robust than Canny edges when the only real boundary is paper-vs-white,
// e.g. tan manuscript pages with a ruler strip below: the white margins and the
// ruler have near-zero saturation and drop out, leaving the page as the largest
// blob. Returns the minimum-area rectangle of that blob (also fixes slight skew).
function detectForeground(
  cv: any,
  mat: any,
  opts: DetectOpts,
): [Point, Point, Point, Point] | null {
  const W = mat.cols;
  const H = mat.rows;
  const rgb = new cv.Mat();
  const hsv = new cv.Mat();
  const channels = new cv.MatVector();
  const mask = new cv.Mat();
  const kernel = cv.getStructuringElement(cv.MORPH_RECT, new cv.Size(15, 15));
  const contours = new cv.MatVector();
  const hierarchy = new cv.Mat();
  const minArea = W * H * opts.minAreaFrac;
  // Reject a blob that fills almost the whole frame: it means segmentation
  // failed to separate anything, so the edge cascade should take over.
  const maxArea = W * H * 0.985;
  let quad: Point[] | null = null;
  try {
    cv.cvtColor(mat, rgb, cv.COLOR_RGBA2RGB);
    cv.cvtColor(rgb, hsv, cv.COLOR_RGB2HSV);
    cv.split(hsv, channels);
    const sat = channels.get(1);
    // Otsu auto-threshold on saturation splits colored paper from the white bg.
    cv.threshold(sat, mask, 0, 255, cv.THRESH_BINARY + cv.THRESH_OTSU);
    sat.delete();
    // Close gaps (text, faded zones, the drawn cross) so the page is one region.
    cv.morphologyEx(mask, mask, cv.MORPH_CLOSE, kernel);
    cv.findContours(
      mask,
      contours,
      hierarchy,
      cv.RETR_EXTERNAL,
      cv.CHAIN_APPROX_SIMPLE,
    );
    let best = -1;
    let bestArea = 0;
    for (let i = 0; i < contours.size(); i++) {
      const c = contours.get(i);
      const a = cv.contourArea(c);
      if (a > bestArea) {
        bestArea = a;
        best = i;
      }
      c.delete();
    }
    if (best >= 0 && bestArea >= minArea && bestArea <= maxArea) {
      const c = contours.get(best);
      const rect = cv.minAreaRect(c);
      const pts = cv.RotatedRect.points(rect) as Point[];
      quad = pts.map((p) => ({ x: p.x, y: p.y }));
      c.delete();
    }
  } finally {
    rgb.delete();
    hsv.delete();
    channels.delete();
    mask.delete();
    kernel.delete();
    contours.delete();
    hierarchy.delete();
  }
  if (!quad) return null;
  const clamped = quad.map((p) => ({
    x: Math.min(Math.max(p.x, 0), W),
    y: Math.min(Math.max(p.y, 0), H),
  }));
  return orderCorners(clamped);
}

// Finds the document corners in working coordinates: prefers a large 4-point
// contour, falls back to the minimum-area rectangle of the largest contour.
// Returns null when nothing covers enough of the frame.
function detectCorners(
  cv: any,
  mat: any,
  opts: DetectOpts,
): [Point, Point, Point, Point] | null {
  if (opts.method === "foreground") return detectForeground(cv, mat, opts);
  const W = mat.cols;
  const H = mat.rows;
  const gray = new cv.Mat();
  const blurred = new cv.Mat();
  const edges = new cv.Mat();
  const kernel = cv.Mat.ones(5, 5, cv.CV_8U);
  const contours = new cv.MatVector();
  const hierarchy = new cv.Mat();
  const minArea = W * H * opts.minAreaFrac;
  let quad: Point[] | null = null;
  try {
    cv.cvtColor(mat, gray, cv.COLOR_RGBA2GRAY);
    cv.GaussianBlur(gray, blurred, new cv.Size(5, 5), 0);
    cv.Canny(blurred, edges, opts.cannyLow, opts.cannyHigh);
    // Dilate to bridge gaps so the document border forms one closed loop.
    cv.dilate(edges, edges, kernel, new cv.Point(-1, -1), opts.dilateIter);
    cv.findContours(
      edges,
      contours,
      hierarchy,
      cv.RETR_EXTERNAL,
      cv.CHAIN_APPROX_SIMPLE,
    );

    const ranked: { i: number; area: number }[] = [];
    for (let i = 0; i < contours.size(); i++) {
      const c = contours.get(i);
      ranked.push({ i, area: cv.contourArea(c) });
      c.delete();
    }
    ranked.sort((a, b) => b.area - a.area);

    if (!opts.forceMinAreaRect) {
      for (const { i, area } of ranked.slice(0, 6)) {
        if (area < minArea) break;
        const c = contours.get(i);
        const approx = new cv.Mat();
        const peri = cv.arcLength(c, true);
        cv.approxPolyDP(c, approx, opts.approxEps * peri, true);
        if (approx.rows === 4 && cv.isContourConvex(approx)) {
          const d = approx.data32S;
          quad = [
            { x: d[0], y: d[1] },
            { x: d[2], y: d[3] },
            { x: d[4], y: d[5] },
            { x: d[6], y: d[7] },
          ];
        }
        approx.delete();
        c.delete();
        if (quad) break;
      }
    }

    if (
      !quad &&
      (opts.allowMinAreaRect || opts.forceMinAreaRect) &&
      ranked.length &&
      ranked[0].area >= minArea
    ) {
      const c = contours.get(ranked[0].i);
      const rect = cv.minAreaRect(c);
      const pts = cv.RotatedRect.points(rect) as Point[];
      quad = pts.map((p) => ({ x: p.x, y: p.y }));
      c.delete();
    }
  } finally {
    gray.delete();
    blurred.delete();
    edges.delete();
    kernel.delete();
    contours.delete();
    hierarchy.delete();
  }

  if (!quad) return null;
  const clamped = quad.map((p) => ({
    x: Math.min(Math.max(p.x, 0), W),
    y: Math.min(Math.max(p.y, 0), H),
  }));
  return orderCorners(clamped);
}

// Tries each preset in order and returns the first plausible quadrilateral, so a
// document missed by the strict pass is still caught by a looser one instead of
// silently falling back to the full frame. Near-identical scans then detect
// consistently.
function detectCascade(
  cv: any,
  mat: any,
  optsList: DetectOpts[],
): [Point, Point, Point, Point] | null {
  for (const opts of optsList) {
    const corners = detectCorners(cv, mat, opts);
    if (corners) return corners;
  }
  return null;
}

// Variance of the Laplacian: lower means blurrier.
function blurScore(cv: any, mat: any): number {
  const gray = new cv.Mat();
  const lap = new cv.Mat();
  const mean = new cv.Mat();
  const stddev = new cv.Mat();
  try {
    cv.cvtColor(mat, gray, cv.COLOR_RGBA2GRAY);
    cv.Laplacian(gray, lap, cv.CV_64F);
    cv.meanStdDev(lap, mean, stddev);
    const sd = stddev.doubleAt(0, 0);
    return sd * sd;
  } finally {
    gray.delete();
    lap.delete();
    mean.delete();
    stddev.delete();
  }
}

function dist(a: Point, b: Point): number {
  return Math.hypot(a.x - b.x, a.y - b.y);
}

// Warps the document to a flat rectangle using the 4 corners, then applies
// brightness/contrast and optional adaptive binarization. Returns an RGBA mat.
function transform(
  cv: any,
  mat: any,
  corners: [Point, Point, Point, Point],
  params: ProcessParams,
): any {
  const [tl, tr, br, bl] = corners;
  const outW = Math.round(Math.max(dist(br, bl), dist(tr, tl)));
  const outH = Math.round(Math.max(dist(tr, br), dist(tl, bl)));
  const srcTri = cv.matFromArray(4, 1, cv.CV_32FC2, [
    tl.x, tl.y, tr.x, tr.y, br.x, br.y, bl.x, bl.y,
  ]);
  const dstTri = cv.matFromArray(4, 1, cv.CV_32FC2, [
    0, 0, outW - 1, 0, outW - 1, outH - 1, 0, outH - 1,
  ]);
  const m = cv.getPerspectiveTransform(srcTri, dstTri);
  const warped = new cv.Mat();
  const adjusted = new cv.Mat();
  try {
    cv.warpPerspective(mat, warped, m, new cv.Size(outW, outH));
    const alpha = (100 + params.contrast) / 100;
    const beta = params.brightness;
    cv.convertScaleAbs(warped, adjusted, alpha, beta);
    if (!params.bw) {
      return adjusted.clone();
    }
    const gray = new cv.Mat();
    const bin = new cv.Mat();
    const out = new cv.Mat();
    try {
      cv.cvtColor(adjusted, gray, cv.COLOR_RGBA2GRAY);
      const c = Math.round((params.binarize - 50) / 5);
      cv.adaptiveThreshold(
        gray,
        bin,
        255,
        cv.ADAPTIVE_THRESH_GAUSSIAN_C,
        cv.THRESH_BINARY,
        15,
        c,
      );
      cv.cvtColor(bin, out, cv.COLOR_GRAY2RGBA);
      return out.clone();
    } finally {
      gray.delete();
      bin.delete();
      out.delete();
    }
  } finally {
    srcTri.delete();
    dstTri.delete();
    m.delete();
    warped.delete();
    adjusted.delete();
  }
}

async function matToBlob(mat: any): Promise<Blob> {
  const data = new Uint8ClampedArray(mat.data);
  const imageData = new ImageData(data, mat.cols, mat.rows);
  const ctx = scratchCtx(mat.cols, mat.rows);
  ctx.putImageData(imageData, 0, 0);
  return await scratch!.convertToBlob({ type: "image/jpeg", quality: 0.85 });
}

self.onmessage = async (e: MessageEvent<Req>) => {
  const cv = await loadCv();
  const msg = e.data;
  try {
    if (msg.op === "blur") {
      const d = decode(cv, msg.buf);
      try {
        self.postMessage({ id: msg.id, blurScore: blurScore(cv, d.mat) });
      } finally {
        d.mat.delete();
      }
    } else if (msg.op === "detect") {
      const d = decode(cv, msg.buf);
      try {
        const c = detectCorners(cv, d.mat, msg.opts);
        self.postMessage({ id: msg.id, corners: toOriginal(c, d.scale) });
      } finally {
        d.mat.delete();
      }
    } else {
      const d = decode(cv, msg.buf);
      let out: any;
      try {
        // Detect corners in this same pass when none are provided, so processing
        // an undetected image needs a single decode instead of two.
        let detected: [Point, Point, Point, Point] | null = null;
        let corners = msg.corners;
        if (!corners && msg.detectOptsList) {
          detected = toOriginal(
            detectCascade(cv, d.mat, msg.detectOptsList),
            d.scale,
          );
          corners = detected;
        }
        // Fall back to the full image rectangle when still nothing.
        const used =
          corners ??
          ([
            { x: 0, y: 0 },
            { x: d.width, y: 0 },
            { x: d.width, y: d.height },
            { x: 0, y: d.height },
          ] as [Point, Point, Point, Point]);
        const scaled = used.map((p) => ({
          x: p.x * d.scale,
          y: p.y * d.scale,
        })) as [Point, Point, Point, Point];
        out = transform(cv, d.mat, scaled, msg.params);
        const blob = await matToBlob(out);
        const buf = await blob.arrayBuffer();
        self.postMessage(
          { id: msg.id, blob: buf, corners: detected },
          { transfer: [buf] },
        );
      } finally {
        d.mat.delete();
        out?.delete();
      }
    }
  } catch (err) {
    self.postMessage({ id: msg.id, error: String(err) });
  }
};
