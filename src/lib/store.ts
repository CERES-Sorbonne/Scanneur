import { computed, reactive } from "vue";
import { join } from "@tauri-apps/api/path";
import type { ImageItem, ImageStatus } from "./types";
import { DETECT_PRESETS } from "./types";
import { scanFolder } from "./files";
import { copyFile, ensureThumbnail, readFileBytes, writeFileBytes } from "./thumbnails";
import {
  blurItem,
  detectItem,
  exportImageToFile,
  mapLimit,
  POOL_SIZE,
  processItem,
} from "./processing";
import { pushError } from "./toast";

export const gallery = reactive<{
  folder: string | null;
  items: ImageItem[];
  view: "grid" | "triage";
  activeId: string | null;
  thumbSize: number;
  blurThreshold: number;
  loading: boolean;
  analyzing: boolean;
  processing: boolean;
  exporting: boolean;
  applying: boolean;
  exportDone: number;
  exportTotal: number;
  analyzeDone: number;
  analyzeTotal: number;
  processDone: number;
  processTotal: number;
  applyDone: number;
  applyTotal: number;
  processed: boolean;
}>({
  folder: null,
  items: [],
  view: "grid",
  activeId: null,
  // Minimum grid cell width in px, adjustable via the thumbnail size slider.
  thumbSize: 160,
  // Laplacian variance below this is treated as blurry.
  blurThreshold: 100,
  loading: false,
  analyzing: false,
  processing: false,
  exporting: false,
  applying: false,
  exportDone: 0,
  exportTotal: 0,
  analyzeDone: 0,
  analyzeTotal: 0,
  processDone: 0,
  processTotal: 0,
  applyDone: 0,
  applyTotal: 0,
  // True once a processing pass has been launched, gates the export button.
  processed: false,
});

// Non-ignored images, the working set shown in the grid and detail view.
export const keptItems = computed(() =>
  gallery.items.filter((i) => !i.ignored),
);

export const activeItem = computed(
  () => gallery.items.find((i) => i.id === gallery.activeId) ?? null,
);

export function openDetail(id: string): void {
  gallery.activeId = id;
}

export function closeDetail(): void {
  gallery.activeId = null;
}

// Reopens the blur triage step: leaves the detail view if open (otherwise the
// detail pane keeps rendering over the triage) and switches the main view.
export function openTriage(): void {
  gallery.activeId = null;
  gallery.view = "triage";
}

export function stepDetail(dir: 1 | -1): void {
  const list = keptItems.value;
  const idx = list.findIndex((i) => i.id === gallery.activeId);
  const next = idx + dir;
  if (idx >= 0 && next >= 0 && next < list.length) {
    gallery.activeId = list[next].id;
  }
}

function makeItem(path: string, filename: string, mtime: number): ImageItem {
  return {
    id: `${path}:${mtime}`,
    path,
    filename,
    mtime,
    thumbOriginalPath: undefined,
    thumbProcessedPath: undefined,
    blurScore: 0,
    isBlurry: false,
    ignored: false,
    corners: null,
    presetIndex: null,
    params: { binarize: 50, brightness: 0, contrast: 0, bw: false },
    status: "pending",
  };
}

export async function loadFolder(folder: string): Promise<void> {
  gallery.loading = true;
  gallery.folder = folder;
  gallery.view = "grid";
  const files = await scanFolder(folder);
  gallery.items = files.map((f) => makeItem(f.path, f.filename, f.mtime));
  gallery.processed = false;
  gallery.loading = false;
}

// Number of images a processing pass would handle (non-ignored, non-error).
export function toProcessCount(): number {
  return gallery.items.filter((i) => !i.ignored && i.status !== "error").length;
}

export function blurryCount(): number {
  return gallery.items.filter((i) => i.isBlurry).length;
}

// Re-evaluates which images are blurry against a new threshold and re-arms the
// default "ignore the blurry ones" selection.
export function setBlurThreshold(t: number): void {
  gallery.blurThreshold = t;
  for (const it of gallery.items) {
    it.isBlurry = it.blurScore < t;
    it.ignored = it.isBlurry;
  }
}

const THUMB_CONCURRENCY = 6;
const thumbInflight = new Set<string>();
const thumbWaiting: ImageItem[] = [];
let thumbActive = 0;

// Lazily generates an item's thumbnail when its cell scrolls into view, bounded
// so fast scrolling does not read many files at once. Cache hits return fast.
export function requestThumb(item: ImageItem): void {
  if (
    item.thumbOriginalPath ||
    thumbInflight.has(item.id) ||
    item.status === "error"
  ) {
    return;
  }
  thumbInflight.add(item.id);
  thumbWaiting.push(item);
  pumpThumbs();
}

function pumpThumbs(): void {
  while (thumbActive < THUMB_CONCURRENCY && thumbWaiting.length) {
    const item = thumbWaiting.shift()!;
    thumbActive++;
    ensureThumbnail(item.path, item.mtime)
      .then((p) => {
        item.thumbOriginalPath = p;
      })
      .catch((e) => {
        pushError(`Vignette impossible : ${item.filename}`);
        console.error("thumbnail failed", item.path, e);
        item.status = "error";
      })
      .finally(() => {
        thumbActive--;
        thumbInflight.delete(item.id);
        pumpThumbs();
      });
  }
}

// On-demand blur pass: scores every image (only the first time), classifies
// against the current threshold, ignores the blurry ones by default and opens
// the triage step if any are found. Nothing heavy runs at import.
export async function detectBlur(): Promise<void> {
  const toScore = gallery.items.filter(
    (i) => i.blurScore === 0 && i.status !== "error",
  );
  gallery.analyzing = true;
  gallery.analyzeTotal = toScore.length;
  gallery.analyzeDone = 0;
  await mapLimit(toScore, POOL_SIZE, async (item) => {
    try {
      item.blurScore = await blurItem(item);
    } catch (e) {
      pushError(`Analyse du flou impossible : ${item.filename}`);
      console.error("blur failed", item.path, e);
      item.status = "error";
    }
    gallery.analyzeDone++;
  });
  for (const it of gallery.items) {
    it.isBlurry = it.blurScore > 0 && it.blurScore < gallery.blurThreshold;
    it.ignored = it.isBlurry;
  }
  gallery.analyzing = false;
  if (blurryCount() > 0) gallery.view = "triage";
}

// Heavy pass: warp, binarize and adjust every non-ignored image.
export async function processAll(): Promise<void> {
  const todo = gallery.items.filter(
    (i) => !i.ignored && i.status !== "error",
  );
  gallery.processing = true;
  gallery.processTotal = todo.length;
  gallery.processDone = 0;
  await mapLimit(todo, POOL_SIZE, async (item) => {
    item.status = "processing";
    try {
      // processItem auto-detects corners in the same pass when needed.
      item.thumbProcessedPath = await processItem(item);
      item.status = "done";
    } catch (e) {
      pushError(`Traitement impossible : ${item.filename}`);
      console.error("process failed", item.path, e);
      item.status = "error";
    }
    gallery.processDone++;
  });
  gallery.processing = false;
  gallery.processed = true;
}

// Regenerates an already-processed image's grid thumbnail after its corners or
// params were edited in the detail view. No-op if it was never processed.
export async function refreshProcessed(item: ImageItem): Promise<void> {
  if (!item.thumbProcessedPath) return;
  try {
    item.thumbProcessedPath = await processItem(item);
  } catch (e) {
    console.error("refresh failed", item.path, e);
  }
}

// Runs one detection preset over every other kept image, so a preset that crops
// the current scan correctly can be propagated to the rest of the batch. Images
// where nothing is found keep their existing corners; the count is returned so
// the caller can report them. Already-processed thumbnails are regenerated.
export async function applyPresetToOthers(
  index: number,
  exceptId: string,
): Promise<number> {
  const opts = DETECT_PRESETS[index].opts;
  const todo = keptItems.value.filter(
    (i) => i.id !== exceptId && i.status !== "error",
  );
  gallery.applying = true;
  gallery.applyTotal = todo.length;
  gallery.applyDone = 0;
  let failed = 0;
  await mapLimit(todo, POOL_SIZE, async (item) => {
    try {
      const corners = await detectItem(item, opts);
      if (corners) {
        item.corners = corners;
        item.presetIndex = index;
        await refreshProcessed(item);
      } else {
        failed++;
      }
    } catch (e) {
      console.error("apply preset failed", item.path, e);
      failed++;
    }
    gallery.applyDone++;
  });
  gallery.applying = false;
  return failed;
}

function toJpgName(name: string): string {
  return `${name.replace(/\.[^.]+$/, "")}.jpg`;
}

// Output path segments mirroring the item's subfolder structure under the
// imported root, so files from different subfolders never collide on export.
function outSegments(item: ImageItem): string[] {
  const root = gallery.folder ?? "";
  const rel = item.path.startsWith(root)
    ? item.path.slice(root.length)
    : item.path;
  const segments = rel.split(/[\\/]/).filter(Boolean);
  segments[segments.length - 1] = toJpgName(segments[segments.length - 1]);
  return segments;
}

// Serialized project file: the full computed state so a session can be reopened
// without redoing detection or processing. Cached thumbnails live in the app
// cache dir keyed by path+mtime(+params), so restoring the paths reuses them.
const PROJECT_VERSION = 1;

interface ProjectFile {
  version: number;
  folder: string | null;
  blurThreshold: number;
  thumbSize: number;
  items: ImageItem[];
}

// Plain, non-reactive copy of an item for JSON serialization.
function plainItem(it: ImageItem): ImageItem {
  return {
    id: it.id,
    path: it.path,
    filename: it.filename,
    mtime: it.mtime,
    thumbOriginalPath: it.thumbOriginalPath,
    thumbProcessedPath: it.thumbProcessedPath,
    blurScore: it.blurScore,
    isBlurry: it.isBlurry,
    ignored: it.ignored,
    corners: it.corners
      ? (it.corners.map((p) => ({ x: p.x, y: p.y })) as ImageItem["corners"])
      : null,
    presetIndex: it.presetIndex ?? null,
    params: { ...it.params },
    status: it.status,
  };
}

// Drops transient in-flight state when reloading so a project saved mid-run
// reopens cleanly (a "processing" item becomes "pending" again).
function restoreStatus(s: ImageStatus): ImageStatus {
  return s === "processing" ? "pending" : s;
}

export async function saveProject(path: string): Promise<void> {
  const data: ProjectFile = {
    version: PROJECT_VERSION,
    folder: gallery.folder,
    blurThreshold: gallery.blurThreshold,
    thumbSize: gallery.thumbSize,
    items: gallery.items.map(plainItem),
  };
  const bytes = new TextEncoder().encode(JSON.stringify(data));
  await writeFileBytes(path, bytes.buffer);
}

export async function openProject(path: string): Promise<void> {
  gallery.loading = true;
  try {
    const buf = await readFileBytes(path);
    const data = JSON.parse(
      new TextDecoder().decode(new Uint8Array(buf)),
    ) as ProjectFile;
    gallery.folder = data.folder;
    gallery.blurThreshold = data.blurThreshold ?? 100;
    gallery.thumbSize = data.thumbSize ?? 160;
    gallery.items = (data.items ?? []).map((it) => ({
      ...plainItem(it),
      status: restoreStatus(it.status),
    }));
    gallery.view = "grid";
    gallery.activeId = null;
    gallery.processed = gallery.items.some((i) => i.status === "done");
  } finally {
    gallery.loading = false;
  }
}

// Exports every non-ignored image to the chosen folder. With `fullRes`, each
// image is re-rendered natively at full resolution (slower). Otherwise we reuse
// the working-resolution image already rendered (and cached) for the preview,
// just copying it out, which is near-instant.
export async function exportAll(
  outDir: string,
  fullRes: boolean,
): Promise<void> {
  const todo = keptItems.value.filter((i) => i.status !== "error");
  gallery.exporting = true;
  gallery.exportTotal = todo.length;
  gallery.exportDone = 0;
  // Both paths run natively in Rust, so we can use full concurrency.
  await mapLimit(todo, POOL_SIZE, async (item) => {
    try {
      const path = await join(outDir, ...outSegments(item));
      if (fullRes) {
        await exportImageToFile(item, path);
      } else {
        // processItem returns the working-resolution cache path, rendering it
        // on a miss; we then just copy that file to the export folder.
        const cached = await processItem(item);
        await copyFile(cached, path);
      }
    } catch (e) {
      pushError(`Echec de l'export : ${item.filename}`);
      console.error("export failed", item.path, e);
    }
    gallery.exportDone++;
  });
  gallery.exporting = false;
}
