import { invoke } from "@tauri-apps/api/core";
import { WorkerPool } from "./pool";
import { DETECT_PRESETS } from "./types";
import type { DetectOpts, ImageItem, Point } from "./types";
import { cachedImage, hashKey, writeCachedImage } from "./thumbnails";

export const POOL_SIZE = Math.min(
  8,
  Math.max(2, navigator.hardwareConcurrency || 2),
);

// Working resolution for detection/preview/grid; 0 means full resolution.
const WORK_MAX = 1000;

// Decodes (and optionally downscales) an image to raw RGBA in Rust. Returns the
// header + pixels buffer the worker turns into a mat, avoiding the WebView's
// leaky image decoding that crashed large batches.
async function decodeRgba(path: string, maxDim: number): Promise<ArrayBuffer> {
  return await invoke<ArrayBuffer>("decode_rgba", { path, maxDim });
}

let pool: WorkerPool | null = null;
function getPool(): WorkerPool {
  if (!pool) {
    pool = new WorkerPool(
      () =>
        new Worker(new URL("./processor.worker.ts", import.meta.url), {
          type: "module",
        }),
      POOL_SIZE,
    );
  }
  return pool;
}

// Plain corner copies: the worker cannot structured-clone Vue reactive proxies.
function plainCorners(
  item: ImageItem,
): [Point, Point, Point, Point] | null {
  return item.corners
    ? (item.corners.map((p) => ({ x: p.x, y: p.y })) as [
        Point,
        Point,
        Point,
        Point,
      ])
    : null;
}

// Computes only the blur score (variance of Laplacian); lighter than detection.
export async function blurItem(item: ImageItem): Promise<number> {
  const buf = await decodeRgba(item.path, WORK_MAX);
  const res = await getPool().exec<{ blurScore: number }>(
    { op: "blur", buf },
    [buf],
  );
  return res.blurScore;
}

// Runs one detection preset and returns its corners (or null if none found).
export async function detectItem(
  item: ImageItem,
  opts: DetectOpts,
): Promise<[Point, Point, Point, Point] | null> {
  const buf = await decodeRgba(item.path, WORK_MAX);
  const res = await getPool().exec<{
    corners: [Point, Point, Point, Point] | null;
  }>({ op: "detect", buf, opts }, [buf]);
  return res.corners;
}

// Produces the processed preview, reusing the cache when path, mtime, corners
// and params are unchanged.
export async function processItem(item: ImageItem): Promise<string> {
  const key = hashKey(
    item.path,
    item.mtime,
    "proc",
    JSON.stringify(item.corners),
    JSON.stringify(item.params),
  );
  const cached = await cachedImage(key);
  if (cached) return cached;
  const buf = await decodeRgba(item.path, WORK_MAX);
  // No corners yet: auto-detect them in the same worker pass (single decode),
  // trying every preset from strict to permissive so near-identical scans crop
  // consistently instead of one of them falling back to the full frame.
  const detectOptsList = item.corners
    ? undefined
    : DETECT_PRESETS.map((p) => p.opts);
  const res = await getPool().exec<{
    blob: ArrayBuffer;
    corners: [Point, Point, Point, Point] | null;
  }>(
    { op: "process", buf, corners: plainCorners(item), params: { ...item.params }, detectOptsList },
    [buf],
  );
  if (detectOptsList && res.corners) item.corners = res.corners;
  return await writeCachedImage(key, new Blob([res.blob], { type: "image/jpeg" }));
}

// Live editing render: processes with the current corners/params and returns an
// object URL without touching the cache (caller must revoke it).
export async function processPreview(item: ImageItem): Promise<string> {
  const buf = await decodeRgba(item.path, WORK_MAX);
  const res = await getPool().exec<{ blob: ArrayBuffer }>(
    { op: "process", buf, corners: plainCorners(item), params: { ...item.params } },
    [buf],
  );
  return URL.createObjectURL(new Blob([res.blob], { type: "image/jpeg" }));
}

// Full-resolution export, done entirely in Rust (decode, perspective warp,
// adjustments, optional B&W, JPEG encode and file write). Avoids the large RGBA
// IPC transfers, the wasm OpenCV pass and the canvas JPEG encoding the worker
// pipeline incurred, so it runs far faster and can use full concurrency.
export async function exportImageToFile(
  item: ImageItem,
  outPath: string,
): Promise<void> {
  await invoke("export_image", {
    path: item.path,
    outPath,
    corners: item.corners ? item.corners.map((p) => [p.x, p.y]) : null,
    params: { ...item.params },
  });
}

// Runs `fn` over items with bounded concurrency so we never read the whole
// folder into memory at once.
export async function mapLimit<T>(
  items: T[],
  limit: number,
  fn: (item: T) => Promise<void>,
): Promise<void> {
  let next = 0;
  async function worker() {
    while (next < items.length) {
      await fn(items[next++]);
    }
  }
  await Promise.all(
    Array.from({ length: Math.min(limit, items.length) }, worker),
  );
}
