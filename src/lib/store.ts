import { computed, reactive } from "vue";
import { join } from "@tauri-apps/api/path";
import type { Corners, ImageItem, ImageStatus, Uniform } from "./types";
import { scanFolder } from "./files";
import { copyFile, ensureThumbnail, readFileBytes, writeFileBytes } from "./thumbnails";
import {
  blurItem,
  crop,
  detectItem,
  exportImageToFiles,
  CONCURRENCY,
  mapLimit,
  presetSpec,
  processItem,
  workImage,
} from "./processing";
import { errorText, reportError } from "./toast";
import { captureZones, clearHistory, recordZones } from "./history";

function fail(item: ImageItem, kind: string, e: unknown): void {
  reportError(kind, e, item.filename);
  item.error = `${kind} : ${errorText(e)}`;
  console.error(kind, item.path, e);
}

const DEFAULT_BLUR_THRESHOLD = 300;

export const gallery = reactive<{
  folder: string | null;
  // .cropy file the current work was last saved to or opened from.
  projectPath: string | null;
  items: ImageItem[];
  view: "grid" | "triage";
  activeId: string | null;
  thumbSize: number;
  blurThreshold: number;
  loading: boolean;
  analyzing: boolean;
  processing: boolean;
  processLabel: string;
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
  applyLabel: string;
  processed: boolean;
  groupByFolder: boolean;
  stopping: boolean;
}>({
  folder: null,
  projectPath: null,
  items: [],
  view: "grid",
  activeId: null,
  // Minimum grid cell width in px, adjustable via the thumbnail size slider.
  thumbSize: 160,
  // Sharpness score below this is treated as blurry (see blur_score in Rust).
  blurThreshold: DEFAULT_BLUR_THRESHOLD,
  loading: false,
  analyzing: false,
  processing: false,
  processLabel: "Traitement",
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
  applyLabel: "Application du preset",
  // True once a processing pass has been launched, gates the export button.
  processed: false,
  groupByFolder: false,
  // Stop requested on the running batch, which ends once in-flight images finish.
  stopping: false,
});

let epoch = 0;

// mapLimit for the long batch tasks, calling `tick` after each image. The stop
// button ends the batch once the in-flight images are done; opening another
// folder or project abandons it at once. Returns false when abandoned: the
// caller must then leave the gallery state alone, it belongs to the new work.
async function runBatch<T>(
  items: T[],
  limit: number,
  fn: (item: T) => Promise<void>,
  tick: () => void,
): Promise<boolean> {
  const e = epoch;
  gallery.stopping = false;
  await mapLimit(
    items,
    limit,
    async (item) => {
      await fn(item);
      if (epoch === e) tick();
    },
    () => gallery.stopping || epoch !== e,
  );
  if (epoch !== e) return false;
  gallery.stopping = false;
  return true;
}

export function stopTask(): void {
  gallery.stopping = true;
}

function abandonTasks(): void {
  epoch++;
  gallery.stopping = false;
  gallery.analyzing = false;
  gallery.processing = false;
  gallery.exporting = false;
  gallery.applying = false;
  for (const it of thumbWaiting) thumbInflight.delete(it.id);
  thumbWaiting.length = 0;
}

// Non-ignored images, the working set shown in the grid and detail view.
export const keptItems = computed(() =>
  gallery.items.filter((i) => !i.ignored),
);

// Path segments of an item relative to the imported root, file name last.
function relSegments(item: ImageItem): string[] {
  const root = gallery.folder ?? "";
  const rel = item.path.startsWith(root) ? item.path.slice(root.length) : item.path;
  return rel.split(/[\\/]/).filter(Boolean);
}

// Subfolder of an item relative to the imported root, "" for the root itself.
export function folderOf(item: ImageItem): string {
  return relSegments(item).slice(0, -1).join("/");
}

export interface FolderGroup {
  folder: string;
  items: ImageItem[];
}

// Kept images split by subfolder, in order of first appearance. A single group
// when grouping is off, so the grid and navigation share one code path.
export const folderGroups = computed<FolderGroup[]>(() => {
  if (!gallery.groupByFolder) return [{ folder: "", items: keptItems.value }];
  const map = new Map<string, ImageItem[]>();
  for (const it of keptItems.value) {
    const f = folderOf(it);
    const list = map.get(f);
    if (list) list.push(it);
    else map.set(f, [it]);
  }
  return [...map].map(([folder, items]) => ({ folder, items }));
});

// Kept images in display order (grouped by folder when enabled).
export const displayItems = computed(() =>
  gallery.groupByFolder ? folderGroups.value.flatMap((g) => g.items) : keptItems.value,
);

// Folder groups folded in the grid (header only). Display state, not saved.
export const collapsedFolders = reactive(new Set<string>());

export function toggleFolder(folder: string): void {
  if (collapsedFolders.has(folder)) collapsedFolders.delete(folder);
  else collapsedFolders.add(folder);
}

export function setAllFolders(collapsed: boolean): void {
  collapsedFolders.clear();
  if (collapsed) for (const g of folderGroups.value) collapsedFolders.add(g.folder);
}

export const folderCount = computed(
  () => new Set(gallery.items.map(folderOf)).size,
);

export const activeItem = computed(
  () => gallery.items.find((i) => i.id === gallery.activeId) ?? null,
);

export function openDetail(id: string): void {
  gallery.activeId = id;
  markViewed();
}

function markViewed(): void {
  const item = activeItem.value;
  if (item) item.viewed = true;
}

export function setViewed(items: Iterable<ImageItem>, viewed: boolean): void {
  for (const it of items) it.viewed = viewed;
}

// Review progress over kept images: opened in the detail view, or only
// cropped by a preset (applied there, to a folder or to everything).
export const reviewStats = computed(() => {
  let viewed = 0;
  let cropped = 0;
  for (const it of keptItems.value) {
    if (it.viewed) viewed++;
    else if (it.presetIndex !== null) cropped++;
  }
  return { viewed, cropped, total: keptItems.value.length };
});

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
  const list = displayItems.value;
  const idx = list.findIndex((i) => i.id === gallery.activeId);
  const next = idx + dir;
  if (idx >= 0 && next >= 0 && next < list.length) {
    gallery.activeId = list[next].id;
    markViewed();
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
    zones: null,
    presetIndex: null,
    viewed: false,
    params: { binarize: 50, brightness: 0, contrast: 0, bw: false, uniform: "none" },
    status: "pending",
  };
}

export async function loadFolder(folder: string): Promise<void> {
  abandonTasks();
  gallery.loading = true;
  gallery.folder = folder;
  gallery.projectPath = null;
  gallery.view = "grid";
  gallery.activeId = null;
  gallery.items = [];
  clearHistory();
  gallery.processed = false;
  collapsedFolders.clear();
  crop.folderMulti = {};
  try {
    const t = performance.now();
    const files = await scanFolder(folder);
    gallery.items = files.map((f) => makeItem(f.path, f.filename, f.mtime));
    console.info(`scan ${files.length} images en ${Math.round(performance.now() - t)} ms`);
  } finally {
    gallery.loading = false;
  }
}

// Number of images a processing pass would handle (non-ignored, non-error).
export function toProcessCount(): number {
  return gallery.items.filter((i) => !i.ignored && i.status !== "error").length;
}

export function blurryCount(): number {
  return gallery.items.filter((i) => i.isBlurry).length;
}

// Re-evaluates which scored images are blurry against a new threshold and
// re-arms the default "ignore the blurry ones" selection. Unscored images (not
// analyzed yet, or failed) keep their state.
export function setBlurThreshold(t: number): void {
  gallery.blurThreshold = t;
  for (const it of gallery.items) {
    if (it.blurScore <= 0) continue;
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
// Images that already have zones (reopened project, crop edited before any
// processing) also get their processed thumbnail, so the grid shows the crop.
export function requestThumb(item: ImageItem): void {
  if (
    (item.thumbOriginalPath && !needsProcessedThumb(item)) ||
    thumbInflight.has(item.id) ||
    item.status === "error"
  ) {
    return;
  }
  thumbInflight.add(item.id);
  thumbWaiting.push(item);
  pumpThumbs();
}

function needsProcessedThumb(item: ImageItem): boolean {
  return !item.thumbProcessedPath && (item.zones?.length ?? 0) > 0 && item.status !== "processing";
}

function pumpThumbs(): void {
  while (thumbActive < THUMB_CONCURRENCY && thumbWaiting.length) {
    const item = thumbWaiting.shift()!;
    thumbActive++;
    (async () => {
      try {
        if (!item.thumbOriginalPath) item.thumbOriginalPath = await ensureThumbnail(item.path);
      } catch (e) {
        fail(item, "Vignette impossible", e);
        item.status = "error";
        return;
      }
      // Zones are set, so this never runs detection; cache hits return fast.
      if (needsProcessedThumb(item)) {
        try {
          item.thumbProcessedPath = await processItem(item, folderOf(item));
        } catch (e) {
          fail(item, "Vignette recadree impossible", e);
        }
      }
    })()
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
  const kept = await runBatch(
    toScore,
    CONCURRENCY,
    async (item) => {
      try {
        item.blurScore = await blurItem(item);
      } catch (e) {
        fail(item, "Analyse du flou impossible", e);
        item.status = "error";
      }
    },
    () => gallery.analyzeDone++,
  );
  if (!kept) return;
  for (const it of gallery.items) {
    it.isBlurry = it.blurScore > 0 && it.blurScore < gallery.blurThreshold;
    it.ignored = it.isBlurry;
  }
  gallery.analyzing = false;
  if (blurryCount() > 0) gallery.view = "triage";
}

// Heavy pass: warp, binarize and adjust every non-ignored image.
export async function processAll(label = "Traitement"): Promise<void> {
  const todo = gallery.items.filter(
    (i) => !i.ignored && i.status !== "error",
  );
  gallery.processing = true;
  gallery.processLabel = label;
  gallery.processTotal = todo.length;
  gallery.processDone = 0;
  const kept = await runBatch(
    todo,
    CONCURRENCY,
    async (item) => {
      item.status = "processing";
      try {
        // processItem auto-detects zones in the same pass when needed.
        item.thumbProcessedPath = await processItem(item, folderOf(item));
        item.status = "done";
        item.error = undefined;
      } catch (e) {
        fail(item, "Traitement impossible", e);
        item.status = "error";
      }
    },
    () => gallery.processDone++,
  );
  if (!kept) return;
  gallery.processing = false;
  gallery.processed = true;
}

// Regenerates an already-processed image's grid thumbnail after its zones or
// params were edited in the detail view. No-op if it was never processed.
export async function refreshProcessed(item: ImageItem): Promise<void> {
  if (!item.thumbProcessedPath) return;
  try {
    item.thumbProcessedPath = await processItem(item, folderOf(item));
  } catch (e) {
    fail(item, "Mise a jour de la vignette impossible", e);
  }
}

// Sets the uniformization mode of every kept image and renders the result
// right away, since the grid only shows it on processed thumbnails.
export async function setUniformAll(mode: Uniform): Promise<void> {
  for (const it of keptItems.value) it.params.uniform = mode;
  await processAll(mode === "none" ? "Retour aux couleurs d'origine" : "Uniformisation");
}

// Kept images a preset would be propagated to from `except`: the whole batch,
// or only its subfolder when `folder` is given.
export function presetTargets(except: ImageItem, folder: string | null): ImageItem[] {
  return keptItems.value.filter(
    (i) =>
      i.id !== except.id &&
      i.status !== "error" &&
      (folder === null || folderOf(i) === folder),
  );
}

// Runs one detection preset (or the selected YOLO model) over every other kept
// image (or those of one subfolder), so a setting that crops the current scan
// correctly can be propagated. Images where nothing is found keep their zones;
// the count is returned so the caller can report them. Already-processed
// thumbnails are regenerated.
export async function applyPresetToOthers(
  index: number | "yolo",
  except: ImageItem,
  folder: string | null = null,
): Promise<number> {
  return runPreset(index, presetTargets(except, folder), false);
}

// Grid shortcut: runs a preset over every kept image of one subfolder (all of
// them with a null folder) and renders their processed thumbnails, so the crop
// can be judged at a glance.
export async function applyPresetToFolder(
  index: number | "yolo",
  folder: string | null,
): Promise<number> {
  const todo = folderTargets(folder);
  const failed = await runPreset(index, todo, true);
  if (todo.length) gallery.processed = true;
  return failed;
}

function folderTargets(folder: string | null): ImageItem[] {
  return keptItems.value.filter(
    (i) => i.status !== "error" && (folder === null || folderOf(i) === folder),
  );
}

async function renderItem(item: ImageItem): Promise<void> {
  item.status = "processing";
  item.thumbProcessedPath = await processItem(item, folderOf(item));
  item.status = "done";
  item.error = undefined;
}

// Undoes a folder's crop (every kept image with a null folder): each image
// gets one zone covering it whole, and its processed thumbnail is rendered.
export async function resetFolderCrop(folder: string | null): Promise<void> {
  const todo = folderTargets(folder);
  const before = captureZones(todo);
  gallery.applying = true;
  gallery.applyLabel = "Retour a l'image entiere";
  gallery.applyTotal = todo.length;
  gallery.applyDone = 0;
  const kept = await runBatch(
    todo,
    CONCURRENCY,
    async (item) => {
      try {
        const { width, height } = await workImage(item.path);
        item.zones = [
          [
            { x: 0, y: 0 },
            { x: width, y: 0 },
            { x: width, y: height },
            { x: 0, y: height },
          ],
        ];
        item.presetIndex = null;
        await renderItem(item);
      } catch (e) {
        fail(item, "Retour a l'image entiere impossible", e);
        if (item.status === "processing") item.status = "error";
      }
    },
    () => gallery.applyDone++,
  );
  if (!kept) return;
  recordZones(before);
  gallery.applying = false;
  if (todo.length) gallery.processed = true;
}

// With `render`, every image whose zones changed gets its processed thumbnail
// rendered; otherwise only already-processed ones are refreshed.
async function runPreset(
  index: number | "yolo",
  todo: ImageItem[],
  render: boolean,
): Promise<number> {
  presetSpec(index, "");
  const before = captureZones(todo);
  gallery.applying = true;
  gallery.applyLabel = "Application du preset";
  gallery.applyTotal = todo.length;
  gallery.applyDone = 0;
  let failed = 0;
  const kept = await runBatch(
    todo,
    CONCURRENCY,
    async (item) => {
      try {
        const zones = await detectItem(item, presetSpec(index, folderOf(item)));
        if (zones.length) {
          item.zones = zones;
          item.presetIndex = index;
          if (render) {
            await renderItem(item);
          } else {
            await refreshProcessed(item);
          }
        } else {
          failed++;
        }
      } catch (e) {
        if (item.status === "processing") {
          fail(item, "Traitement impossible", e);
          item.status = "error";
        } else {
          fail(item, "Detection impossible", e);
        }
        failed++;
      }
    },
    () => gallery.applyDone++,
  );
  if (!kept) return 0;
  recordZones(before);
  gallery.applying = false;
  return failed;
}

function toJpgName(name: string): string {
  return `${name.replace(/\.[^.]+$/, "")}.jpg`;
}

// Output path segments mirroring the item's subfolder structure under the
// imported root, so files from different subfolders never collide on export.
// A composite gets one file per zone, suffixed _1, _2...
function outSegments(item: ImageItem, zone: number): string[] {
  const segments = relSegments(item);
  let name = segments[segments.length - 1];
  if ((item.zones?.length ?? 0) > 1) {
    name = name.replace(/(\.[^.]+)?$/, `_${zone + 1}$1`);
  }
  segments[segments.length - 1] = toJpgName(name);
  return segments;
}

// Serialized project file: the full computed state so a session can be reopened
// without redoing detection or processing. Cached thumbnails live in the app
// cache dir keyed by path+mtime(+params), so restoring the paths reuses them.
// v2: blur scores use the tiled half-resolution metric, v1 scores are dropped.
// v3: `corners` became `zones` (several crops per image), crop settings saved.
const PROJECT_VERSION = 3;

interface ProjectFile {
  version: number;
  folder: string | null;
  blurThreshold: number;
  thumbSize: number;
  crop?: { model: string | null; multi: boolean; folderMulti?: Record<string, boolean> };
  groupByFolder?: boolean;
  items: (ImageItem & { corners?: Corners | null })[];
}

function plainZones(z: Corners[] | null | undefined): Corners[] | null {
  return z ? z.map((c) => c.map((p) => ({ x: p.x, y: p.y })) as Corners) : null;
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
    zones: plainZones(it.zones),
    presetIndex: it.presetIndex ?? null,
    viewed: it.viewed ?? false,
    params: {
      binarize: it.params.binarize,
      brightness: it.params.brightness,
      contrast: it.params.contrast,
      bw: it.params.bw,
      // Projects saved before the colour mode stored a boolean `auto`.
      uniform:
        it.params.uniform ??
        ((it.params as { auto?: boolean }).auto ? "gray" : "none"),
    },
    status: it.status,
    error: it.error,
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
    crop: { model: crop.model, multi: crop.multi, folderMulti: { ...crop.folderMulti } },
    groupByFolder: gallery.groupByFolder,
    items: gallery.items.map(plainItem),
  };
  const bytes = new TextEncoder().encode(JSON.stringify(data));
  await writeFileBytes(path, bytes.buffer);
  gallery.projectPath = path;
}

export async function openProject(path: string): Promise<void> {
  gallery.loading = true;
  try {
    const buf = await readFileBytes(path);
    const data = JSON.parse(
      new TextDecoder().decode(new Uint8Array(buf)),
    ) as ProjectFile;
    abandonTasks();
    gallery.folder = data.folder;
    gallery.projectPath = path;
    const legacy = (data.version ?? 1) < 2;
    gallery.blurThreshold = legacy
      ? DEFAULT_BLUR_THRESHOLD
      : (data.blurThreshold ?? DEFAULT_BLUR_THRESHOLD);
    gallery.thumbSize = data.thumbSize ?? 160;
    gallery.groupByFolder = data.groupByFolder ?? false;
    collapsedFolders.clear();
    gallery.items = (data.items ?? []).map((it) => ({
      ...plainItem({ ...it, zones: it.zones ?? (it.corners ? [it.corners] : null) }),
      blurScore: legacy ? 0 : it.blurScore,
      status: restoreStatus(it.status),
    }));
    clearHistory();
    if (data.crop) {
      crop.model = data.crop.model;
      crop.multi = data.crop.multi;
    }
    crop.folderMulti = { ...(data.crop?.folderMulti ?? {}) };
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
// Crop boxes in original image pixels, one entry per exported file. A null
// box means the image was exported uncropped.
async function writeCropBoxes(outDir: string, items: ImageItem[]): Promise<void> {
  const round = (v: number) => Math.round(v);
  const images = items.map((item) => {
    const count = Math.max(1, item.zones?.length ?? 0);
    return {
      source: relSegments(item).join("/"),
      outputs: Array.from({ length: count }, (_, z) => {
        const zone = item.zones?.[z];
        const xs = zone?.map((p) => p.x) ?? [];
        const ys = zone?.map((p) => p.y) ?? [];
        return {
          file: outSegments(item, z).join("/"),
          corners: zone ? zone.map((p) => [round(p.x), round(p.y)]) : null,
          bbox: zone
            ? {
                x: round(Math.min(...xs)),
                y: round(Math.min(...ys)),
                width: round(Math.max(...xs) - Math.min(...xs)),
                height: round(Math.max(...ys) - Math.min(...ys)),
              }
            : null,
        };
      }),
    };
  });
  const json = JSON.stringify({ version: 1, folder: gallery.folder, images }, null, 2);
  const bytes = new TextEncoder().encode(json);
  await writeFileBytes(await join(outDir, "recadrages.json"), bytes.buffer as ArrayBuffer);
}

export async function exportAll(
  outDir: string,
  fullRes: boolean,
  withBoxes = false,
): Promise<void> {
  const todo = keptItems.value.filter((i) => i.status !== "error");
  const exported: ImageItem[] = [];
  gallery.exporting = true;
  gallery.exportTotal = todo.length;
  gallery.exportDone = 0;
  // Full-resolution renders hold several full-size buffers each, so fewer run
  // at once; the copies are cheap.
  const limit = fullRes ? Math.max(2, CONCURRENCY >> 1) : CONCURRENCY;
  const kept = await runBatch(
    todo,
    limit,
    async (item) => {
      try {
        const count = Math.max(1, item.zones?.length ?? 0);
        const paths = await Promise.all(
          Array.from({ length: count }, (_, z) => join(outDir, ...outSegments(item, z))),
        );
        if (fullRes) {
          await exportImageToFiles(item, paths);
        } else {
          // processItem returns the working-resolution cache path, rendering it
          // on a miss; we then just copy that file to the export folder.
          for (let z = 0; z < count; z++) {
            await copyFile(await processItem(item, folderOf(item), z), paths[z]);
          }
        }
        exported.push(item);
      } catch (e) {
        fail(item, "Echec de l'export", e);
      }
    },
    () => gallery.exportDone++,
  );
  if (!kept) return;
  try {
    if (withBoxes && exported.length) {
      const order = new Map(todo.map((item, i) => [item.id, i]));
      exported.sort((a, b) => order.get(a.id)! - order.get(b.id)!);
      await writeCropBoxes(outDir, exported);
    }
  } finally {
    gallery.exporting = false;
  }
}
