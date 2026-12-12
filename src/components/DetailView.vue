<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import {
  activeItem,
  applyPresetToOthers,
  closeDetail,
  displayItems,
  folderCount,
  folderOf,
  presetTargets,
  refreshProcessed,
  stepDetail,
} from "../lib/store";
import { crop, detectItem, multiFor, presetSpec, processPreview, workImage } from "../lib/processing";
import { readFileBytes, thumbUrl } from "../lib/thumbnails";
import { errorText } from "../lib/toast";
import { captureZones, recordZones } from "../lib/history";
import { DETECT_PRESETS } from "../lib/types";
import { presetIcons } from "../lib/presetIcons";
import type { Corners, ImageItem, Point } from "../lib/types";

const leftPane = ref<HTMLElement | null>(null);
const imgEl = ref<HTMLImageElement | null>(null);
const originalUrl = ref("");
const previewUrl = ref("");
const previewError = ref("");
// True from the first edit until the latest preview render lands.
const previewBusy = ref(false);
const natW = ref(0);
const natH = ref(0);
const paneW = ref(0);
const paneH = ref(0);
const dragging = ref(-1);
// Index of the zone being edited and previewed (composites have several).
const activeZone = ref(0);
type DragMode = "corner" | "warp" | "edge" | "move" | "create" | "rotate";
let mode: DragMode | null = null;

const activeIndex = computed(() =>
  displayItems.value.findIndex((i) => i.id === activeItem.value?.id),
);
const hasPrev = computed(() => activeIndex.value > 0);
const hasNext = computed(
  () => activeIndex.value >= 0 && activeIndex.value < displayItems.value.length - 1,
);
const activeFolder = computed(() => (activeItem.value ? folderOf(activeItem.value) : ""));

// Contain-fit of the original inside its pane, used to map image <-> screen.
const fit = computed(() => {
  if (!natW.value || !natH.value) return { s: 1, ox: 0, oy: 0 };
  const s = Math.min(paneW.value / natW.value, paneH.value / natH.value);
  return {
    s,
    ox: (paneW.value - natW.value * s) / 2,
    oy: (paneH.value - natH.value * s) / 2,
  };
});

const zones = computed<Corners[]>(() => activeItem.value?.zones ?? []);

const screenZones = computed(() =>
  zones.value.map((z) =>
    z.map((p) => ({ x: fit.value.ox + p.x * fit.value.s, y: fit.value.oy + p.y * fit.value.s })),
  ),
);

function points(z: Point[]): string {
  return z.map((p) => `${p.x},${p.y}`).join(" ");
}

function center(z: Point[]): Point {
  return { x: z.reduce((a, p) => a + p.x, 0) / 4, y: z.reduce((a, p) => a + p.y, 0) / 4 };
}

function midpoint(z: Point[], i: number): Point {
  const b = z[(i + 1) % 4];
  return { x: (z[i].x + b.x) / 2, y: (z[i].y + b.y) / 2 };
}

function outwardNormal(z: Point[], i: number): Point {
  const a = z[i];
  const b = z[(i + 1) % 4];
  const len = Math.hypot(b.x - a.x, b.y - a.y) || 1;
  const n = { x: -(b.y - a.y) / len, y: (b.x - a.x) / len };
  return dot(n, sub(midpoint(z, i), center(z))) < 0 ? { x: -n.x, y: -n.y } : n;
}

// Rotation handle: just outside corner i, along the bisector of its two
// adjacent sides' outward normals.
function rotateHandle(z: Point[], i: number): Point {
  const a = outwardNormal(z, (i + 3) % 4);
  const b = outwardNormal(z, i);
  const v = { x: a.x + b.x, y: a.y + b.y };
  const len = Math.hypot(v.x, v.y) || 1;
  return addScaled(z[i], v, 16 / len);
}

const ROTATE_CURSOR = `url("data:image/svg+xml,${encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke-linecap="round" stroke-linejoin="round">'
  + '<g stroke="#fff" stroke-width="4"><path d="M5 14a7 7 0 1 0 2-7"/><path d="M7 2v5h5"/></g>'
  + '<g stroke="#000" stroke-width="2"><path d="M5 14a7 7 0 1 0 2-7"/><path d="M7 2v5h5"/></g></svg>',
)}") 12 12, crosshair`;

function fullRect(): Corners {
  return [
    { x: 0, y: 0 },
    { x: natW.value, y: 0 },
    { x: natW.value, y: natH.value },
    { x: 0, y: natH.value },
  ];
}

// Replaces the active zone in place so Vue tracks the change.
function setZone(c: Corners) {
  const item = activeItem.value;
  if (!item?.zones) return;
  item.zones.splice(activeZone.value, 1, c);
}

// Records the active item's frames as they were before `change`, for Ctrl+Z.
function undoable(change: (item: ImageItem) => void) {
  const item = activeItem.value;
  if (!item) return;
  const before = captureZones([item]);
  change(item);
  recordZones(before);
}

// Original dimensions when the pane shows the downscaled working image.
let shownDims: { width: number; height: number } | null = null;

function onImgLoad() {
  natW.value = shownDims?.width ?? imgEl.value?.naturalWidth ?? 0;
  natH.value = shownDims?.height ?? imgEl.value?.naturalHeight ?? 0;
  if (activeItem.value && !activeItem.value.zones?.length) {
    activeItem.value.zones = [fullRect()];
  }
}

// Pointer position in image coordinates, unclamped.
function toImage(e: PointerEvent): Point {
  const rect = leftPane.value!.getBoundingClientRect();
  return {
    x: (e.clientX - rect.left - fit.value.ox) / fit.value.s,
    y: (e.clientY - rect.top - fit.value.oy) / fit.value.s,
  };
}

function clampToImage(p: Point): Point {
  return {
    x: Math.min(Math.max(p.x, 0), natW.value),
    y: Math.min(Math.max(p.y, 0), natH.value),
  };
}

// Ray casting, works for any quad shape the corners may have taken.
function inside(p: Point, poly: Point[]) {
  let hit = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const a = poly[i];
    const b = poly[j];
    if (
      a.y > p.y !== b.y > p.y &&
      p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x
    )
      hit = !hit;
  }
  return hit;
}

function rectFrom(a: Point, b: Point): Corners {
  const x0 = Math.min(a.x, b.x);
  const x1 = Math.max(a.x, b.x);
  const y0 = Math.min(a.y, b.y);
  const y1 = Math.max(a.y, b.y);
  return [
    { x: x0, y: y0 },
    { x: x1, y: y0 },
    { x: x1, y: y1 },
    { x: x0, y: y1 },
  ];
}

const sub = (a: Point, b: Point): Point => ({ x: a.x - b.x, y: a.y - b.y });
const addScaled = (a: Point, v: Point, k: number): Point => ({ x: a.x + v.x * k, y: a.y + v.y * k });
const dot = (a: Point, b: Point) => a.x * b.x + a.y * b.y;
const cross = (a: Point, b: Point) => a.x * b.y - a.y * b.x;

// Corner resize that keeps both edges meeting at the corner parallel to
// themselves: a rectangle (even rotated) stays a rectangle, the opposite
// corner stays fixed.
function resizeCorner(z: Corners, i: number, d: Point): Corners | null {
  const prev = (i + 3) % 4;
  const next = (i + 1) % 4;
  const e1 = sub(z[i], z[prev]);
  const e2 = sub(z[i], z[next]);
  const det = cross(e1, e2);
  if (Math.abs(det) < 1e-9) return null;
  const a = cross(d, e2) / det;
  const b = cross(e1, d) / det;
  const out = [...z] as Corners;
  out[i] = addScaled(z[i], d, 1);
  out[prev] = addScaled(z[prev], e2, b);
  out[next] = addScaled(z[next], e1, a);
  return out;
}

// Moves edge i -> i+1 along its normal, sliding each end along its other
// adjacent edge so the neighbouring sides keep their direction.
function moveEdge(z: Corners, i: number, d: Point): Corners | null {
  const j = (i + 1) % 4;
  const edge = sub(z[j], z[i]);
  const len = Math.hypot(edge.x, edge.y);
  if (len < 1e-9) return null;
  const n = { x: -edge.y / len, y: edge.x / len };
  const t = dot(d, n);
  const slide = (p: Point, from: Point): Point => {
    const dir = sub(p, from);
    const k = dot(dir, n);
    const l = Math.hypot(dir.x, dir.y);
    return l > 1e-9 && Math.abs(k / l) > 0.2 ? addScaled(p, dir, t / k) : addScaled(p, n, t);
  };
  const out = [...z] as Corners;
  out[i] = slide(z[i], z[(i + 3) % 4]);
  out[j] = slide(z[j], z[(j + 1) % 4]);
  return out;
}

function turns(z: Corners): number[] {
  return z.map((p, i) => Math.sign(cross(sub(p, z[(i + 3) % 4]), sub(z[(i + 1) % 4], p))));
}

function withinImage(z: Corners): boolean {
  const eps = 0.5;
  return z.every(
    (p) => p.x >= -eps && p.y >= -eps && p.x <= natW.value + eps && p.y <= natH.value + eps,
  );
}

// Applies the largest part of the drag delta that keeps the quad inside the
// image and unfolded (same turn direction at every corner as at drag start).
function constrainedDrag(
  base: Corners,
  d: Point,
  build: (z: Corners, d: Point) => Corners | null,
): Corners {
  const baseTurns = turns(base);
  const checkImage = withinImage(base);
  const valid = (dx: number, dy: number) => {
    const c = build(base, { x: dx, y: dy });
    if (!c || (checkImage && !withinImage(c))) return null;
    const t = turns(c);
    return t.every((s, k) => baseTurns[k] === 0 || s === baseTurns[k]) ? c : null;
  };
  const full = valid(d.x, d.y);
  if (full) return full;
  // Largest scale s in [0, 1] for which f(s) is valid, assuming f(0) is.
  const search = (f: (s: number) => Corners | null) => {
    if (f(1)) return 1;
    let lo = 0;
    let hi = 1;
    for (let k = 0; k < 16; k++) {
      const mid = (lo + hi) / 2;
      if (f(mid)) lo = mid;
      else hi = mid;
    }
    return lo;
  };
  const sx = search((s) => valid(d.x * s, 0));
  const sy = search((s) => valid(d.x * sx, d.y * s));
  return valid(d.x * sx, d.y * sy) ?? base;
}

// Corner: resize the rectangle, or warp the single corner with Ctrl held.
function startDrag(i: number, e: PointerEvent) {
  e.preventDefault();
  mode = e.ctrlKey || e.metaKey ? "warp" : "corner";
  beginHandleDrag(i, e);
}

function startEdgeDrag(i: number, e: PointerEvent) {
  e.preventDefault();
  mode = "edge";
  beginHandleDrag(i, e);
}

function beginHandleDrag(i: number, e: PointerEvent) {
  beginUndoable();
  dragging.value = i;
  dragStart = clampToImage(toImage(e));
  snapshot = [...zones.value[activeZone.value]] as Corners;
}

function rotateZone(z: Corners, c: Point, a: number): Corners {
  const cos = Math.cos(a);
  const sin = Math.sin(a);
  return z.map((p) => {
    const v = sub(p, c);
    return { x: c.x + v.x * cos - v.y * sin, y: c.y + v.x * sin + v.y * cos };
  }) as Corners;
}

let rotateCenter: Point = { x: 0, y: 0 };
let rotateStartAngle = 0;

const angleTo = (p: Point) => Math.atan2(p.y - rotateCenter.y, p.x - rotateCenter.x);

// Rigid rotation about the zone centre, grabbed near the middle of a side.
function startRotate(e: PointerEvent) {
  e.preventDefault();
  (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
  mode = "rotate";
  beginUndoable();
  snapshot = [...zones.value[activeZone.value]] as Corners;
  rotateCenter = center(snapshot);
  rotateStartAngle = angleTo(toImage(e));
}

// Shift snaps the rotation to 15 degree steps. Past the image border, the
// largest fraction of the angle that keeps the zone inside is applied.
function rotateTo(e: PointerEvent) {
  if (!snapshot) return;
  let a = angleTo(toImage(e)) - rotateStartAngle;
  a = Math.atan2(Math.sin(a), Math.cos(a));
  if (e.shiftKey) {
    const step = Math.PI / 12;
    a = Math.round(a / step) * step;
  }
  const base = snapshot;
  const checkImage = withinImage(base);
  const ok = (s: number) => !checkImage || withinImage(rotateZone(base, rotateCenter, a * s));
  let s = 1;
  if (!ok(1)) {
    let lo = 0;
    let hi = 1;
    for (let k = 0; k < 16; k++) {
      const mid = (lo + hi) / 2;
      if (ok(mid)) lo = mid;
      else hi = mid;
    }
    s = lo;
  }
  setZone(rotateZone(base, rotateCenter, a * s));
}

// Ctrl held: the corner moves freely, shown as a hand. Otherwise a diagonal
// double arrow matching the corner's side of the zone centre.
const ctrlHeld = ref(false);
function trackCtrl(e: KeyboardEvent) {
  ctrlHeld.value = e.ctrlKey || e.metaKey;
}
function releaseCtrl() {
  ctrlHeld.value = false;
}

function cornerCursor(z: Point[], i: number): string {
  if (ctrlHeld.value) return "grab";
  const c = center(z);
  return (z[i].x - c.x) * (z[i].y - c.y) > 0 ? "nwse-resize" : "nesw-resize";
}

function edgeCursor(z: Point[], i: number): string {
  const a = z[i];
  const b = z[(i + 1) % 4];
  return Math.abs(b.x - a.x) >= Math.abs(b.y - a.y) ? "ns-resize" : "ew-resize";
}

let last: Point = { x: 0, y: 0 };
let anchor: Point = { x: 0, y: 0 };
let dragStart: Point = { x: 0, y: 0 };
let snapshot: Corners | null = null;
let dragBefore: ReturnType<typeof captureZones> | null = null;

function beginUndoable() {
  dragBefore = activeItem.value ? captureZones([activeItem.value]) : null;
}

// Inside a zone: select it and move it whole (the active one wins when zones
// overlap). Outside every zone: rubber-band a new rectangle for the active zone.
function startOverlayDrag(e: PointerEvent) {
  if (!leftPane.value) return;
  e.preventDefault();
  beginUndoable();
  const p = toImage(e);
  const hit = !zones.value.length
    ? -1
    : inside(p, zones.value[activeZone.value] ?? [])
      ? activeZone.value
      : zones.value.findIndex((z) => inside(p, z));
  if (hit >= 0) {
    activeZone.value = hit;
    mode = "move";
    last = p;
  } else {
    mode = "create";
    anchor = clampToImage(p);
  }
  const cur = zones.value[activeZone.value];
  snapshot = cur ? ([...cur] as Corners) : null;
}

function onPointerMove(e: PointerEvent) {
  const item = activeItem.value;
  if (!mode || !leftPane.value || !item) return;
  // Any manual manipulation detaches the zones from the preset that made them.
  item.presetIndex = null;

  if (mode === "create") {
    const rect = rectFrom(anchor, clampToImage(toImage(e)));
    // After Space cleared everything, the first rubber band becomes zone 1.
    if (!item.zones?.length) {
      item.zones = [rect];
      activeZone.value = 0;
    } else setZone(rect);
    return;
  }

  const cur = zones.value[activeZone.value];
  if (!cur) return;

  if (mode === "rotate") {
    rotateTo(e);
    return;
  }

  if (mode === "warp") {
    const next = [...cur] as Corners;
    next[dragging.value] = clampToImage(toImage(e));
    setZone(next);
    return;
  }

  if ((mode === "corner" || mode === "edge") && snapshot) {
    const d = sub(clampToImage(toImage(e)), dragStart);
    const i = dragging.value;
    const build = mode === "corner"
      ? (z: Corners, v: Point) => resizeCorner(z, i, v)
      : (z: Corners, v: Point) => moveEdge(z, i, v);
    setZone(constrainedDrag(snapshot, d, build));
    return;
  }

  // Move: clamp the delta so the whole quad stays inside the image.
  const p = toImage(e);
  const xs = cur.map((c) => c.x);
  const ys = cur.map((c) => c.y);
  const dx = Math.min(
    Math.max(p.x - last.x, -Math.min(...xs)),
    natW.value - Math.max(...xs),
  );
  const dy = Math.min(
    Math.max(p.y - last.y, -Math.min(...ys)),
    natH.value - Math.max(...ys),
  );
  setZone(cur.map((c) => ({ x: c.x + dx, y: c.y + dy })) as Corners);
  last = { x: last.x + dx, y: last.y + dy };
}

function endDrag() {
  // A plain click outside must not collapse the selection to a dot.
  const cur = zones.value[activeZone.value];
  if (mode === "create" && cur) {
    const [tl, , br] = cur;
    if (br.x - tl.x < 4 || br.y - tl.y < 4) {
      if (snapshot) setZone(snapshot);
      else activeItem.value?.zones?.splice(activeZone.value, 1);
    }
  }
  if (mode && dragBefore) recordZones(dragBefore);
  dragBefore = null;
  mode = null;
  snapshot = null;
  dragging.value = -1;
}

function resetCorners() {
  undoable((item) => {
    item.zones = [fullRect()];
    item.presetIndex = null;
    activeZone.value = 0;
  });
}

function addZone() {
  const [w, h] = [natW.value, natH.value];
  const z = rectFrom({ x: w * 0.3, y: h * 0.3 }, { x: w * 0.7, y: h * 0.7 });
  undoable((item) => {
    item.zones = [...(item.zones ?? []), z];
    item.presetIndex = null;
    activeZone.value = item.zones.length - 1;
  });
}

function removeZone() {
  if ((activeItem.value?.zones?.length ?? 0) < 2) return;
  undoable((item) => {
    item.zones!.splice(activeZone.value, 1);
    item.presetIndex = null;
    activeZone.value = Math.min(activeZone.value, item.zones!.length - 1);
  });
}

const presets = DETECT_PRESETS;


const modelName = computed(
  () => crop.models.find((m) => m.path === crop.model)?.name ?? "",
);

const detecting = ref<number | "yolo" | null>(null);
const detectMsg = ref("");
const otherCount = computed(() =>
  activeItem.value ? presetTargets(activeItem.value, null).length : 0,
);
const folderOtherCount = computed(() =>
  activeItem.value ? presetTargets(activeItem.value, activeFolder.value).length : 0,
);

// Try one detection preset (or the selected YOLO model); manual edits remain
// possible afterwards. Clicking the active preset again undoes it.
async function tryDetect(index: number | "yolo") {
  const item = activeItem.value;
  if (!item) return;
  if (item.presetIndex === index) {
    resetCorners();
    return;
  }
  detecting.value = index;
  detectMsg.value = "";
  try {
    const found = await detectItem(item, presetSpec(index, folderOf(item)));
    if (found.length) {
      const before = captureZones([item]);
      item.zones = found;
      item.presetIndex = index;
      activeZone.value = 0;
      recordZones(before);
    } else {
      detectMsg.value = "Aucun contour trouve";
    }
  } catch (e) {
    console.error("detect failed", e);
    detectMsg.value = `Echec de la detection : ${errorText(e)}`;
  } finally {
    detecting.value = null;
  }
}

// One-shot: replay the current image's selected preset over every other kept
// image, or only those of its subfolder. Explicit, so switching an image to a
// different preset never disturbs the rest until the user asks for it.
async function applyCurrentToOthers(folder: string | null) {
  const item = activeItem.value;
  if (!item || item.presetIndex === null) return;
  const index = item.presetIndex;
  detecting.value = index;
  detectMsg.value = "";
  try {
    const failed = await applyPresetToOthers(index, item, folder);
    if (failed) detectMsg.value = `${failed} image(s) sans contour`;
  } catch (e) {
    console.error("apply preset failed", e);
    detectMsg.value = `Echec de la detection : ${errorText(e)}`;
  } finally {
    detecting.value = null;
  }
}

// Live preview of the active zone, debounced and latest-wins so rapid dragging
// stays responsive.
let token = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
async function regenPreview() {
  const item = activeItem.value;
  if (!item) return;
  const mine = ++token;
  try {
    const url = await processPreview(item, activeZone.value);
    if (mine !== token) {
      URL.revokeObjectURL(url);
      return;
    }
    if (previewUrl.value) URL.revokeObjectURL(previewUrl.value);
    previewUrl.value = url;
    previewError.value = "";
    previewBusy.value = false;
  } catch (e) {
    if (mine !== token) return;
    console.error("preview failed", e);
    previewError.value = errorText(e);
    previewBusy.value = false;
  }
}
function schedulePreview() {
  previewBusy.value = true;
  clearTimeout(timer);
  timer = setTimeout(regenPreview, 250);
}

// The WebView cannot decode TIFF: show the working image instead, keeping the
// original dimensions so zones stay in original coordinates.
async function loadOriginal() {
  const item = activeItem.value;
  if (!item) return;
  let url: string;
  if (/\.tiff?$/i.test(item.path)) {
    const work = await workImage(item.path);
    shownDims = { width: work.width, height: work.height };
    url = thumbUrl(work.path);
  } else {
    shownDims = null;
    url = URL.createObjectURL(new Blob([await readFileBytes(item.path)]));
  }
  if (originalUrl.value.startsWith("blob:")) URL.revokeObjectURL(originalUrl.value);
  originalUrl.value = url;
}

// Refresh the previously edited item's grid thumbnail when leaving it.
let edited: ImageItem | null = null;
watch(
  () => activeItem.value?.id,
  async (id) => {
    if (edited) void refreshProcessed(edited);
    edited = activeItem.value;
    detectMsg.value = "";
    detecting.value = null;
    activeZone.value = 0;
    previewError.value = "";
    if (!id) return;
    natW.value = 0;
    natH.value = 0;
    try {
      await loadOriginal();
    } catch (e) {
      previewError.value = errorText(e);
    }
    previewBusy.value = true;
    regenPreview();
  },
  { immediate: true },
);

watch(
  () =>
    activeItem.value
      ? JSON.stringify([activeItem.value.zones, activeItem.value.params, activeZone.value])
      : "",
  () => schedulePreview(),
);

// Space drops every zone so a fresh one can be drawn right away. Until one is
// drawn the image counts as uncropped.
function clearZones() {
  if (mode) return;
  undoable((item) => {
    item.zones = [];
    item.presetIndex = null;
    activeZone.value = 0;
  });
}

// Undo or redo can drop the active zone.
watch(
  () => zones.value.length,
  (n) => {
    if (activeZone.value >= n) activeZone.value = Math.max(0, n - 1);
  },
);

// Keeps Ctrl+Z from reaching the global handler while a frame is being dragged.
function blockUndoDuringDrag(e: KeyboardEvent) {
  if (!mode || !(e.ctrlKey || e.metaKey)) return;
  const key = e.key.toLowerCase();
  if (key === "z" || key === "y") {
    e.preventDefault();
    e.stopImmediatePropagation();
  }
}

function onKey(e: KeyboardEvent) {
  if (e.key === " ") {
    const t = e.target as HTMLElement | null;
    if (t?.closest("input, select, textarea")) return;
    // A focused button would otherwise also be clicked by the Space key.
    e.preventDefault();
    (document.activeElement as HTMLElement | null)?.blur();
    if (!e.repeat) clearZones();
    return;
  }
  if (e.key === "Escape") return closeDetail();
  const t = e.target as HTMLElement | null;
  if (t?.closest("input, select, textarea")) return;
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const key = e.key.toLowerCase();
  if (e.key === "ArrowLeft" || key === "q") stepDetail(-1);
  else if (e.key === "ArrowRight" || key === "d") stepDetail(1);
  else if (!e.repeat) presetShortcut(e.code);
}

// Digit row (& é " ' ( on AZERTY): presets in button order, then YOLO, then full image.
function presetShortcut(code: string) {
  const m = /^Digit([1-5])$/.exec(code);
  if (!m || !activeItem.value || detecting.value !== null) return;
  const n = Number(m[1]) - 1;
  if (n < presets.length) void tryDetect(n);
  else if (n === presets.length) {
    if (crop.model) void tryDetect("yolo");
  } else if (n === presets.length + 1) resetCorners();
}

let ro: ResizeObserver | null = null;
onMounted(() => {
  const el = leftPane.value!;
  paneW.value = el.clientWidth;
  paneH.value = el.clientHeight;
  ro = new ResizeObserver(() => {
    paneW.value = el.clientWidth;
    paneH.value = el.clientHeight;
  });
  ro.observe(el);
  window.addEventListener("pointermove", onPointerMove);
  window.addEventListener("pointerup", endDrag);
  window.addEventListener("keydown", onKey);
  window.addEventListener("keydown", blockUndoDuringDrag, true);
  window.addEventListener("keydown", trackCtrl);
  window.addEventListener("keyup", trackCtrl);
  window.addEventListener("blur", releaseCtrl);
});
onUnmounted(() => {
  if (edited) void refreshProcessed(edited);
  edited = null;
  ro?.disconnect();
  window.removeEventListener("pointermove", onPointerMove);
  window.removeEventListener("pointerup", endDrag);
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("keydown", blockUndoDuringDrag, true);
  window.removeEventListener("keydown", trackCtrl);
  window.removeEventListener("keyup", trackCtrl);
  window.removeEventListener("blur", releaseCtrl);
  if (originalUrl.value.startsWith("blob:")) URL.revokeObjectURL(originalUrl.value);
  if (previewUrl.value) URL.revokeObjectURL(previewUrl.value);
});
</script>

<template>
  <div v-if="activeItem" class="detail">
    <header class="bar">
      <button class="btn" @click="closeDetail">Retour</button>
      <button class="btn" :disabled="!hasPrev" @click="stepDetail(-1)">Precedent</button>
      <button class="btn" :disabled="!hasNext" @click="stepDetail(1)">Suivant</button>
      <span class="name" :title="activeItem.path">
        <template v-if="folderCount > 1">{{ activeFolder || "Dossier racine" }} / </template>{{ activeItem.filename }}
      </span>
      <span v-if="activeItem.error" class="item-error" :title="activeItem.error">{{ activeItem.error }}</span>
    </header>

    <div class="panes">
      <div ref="leftPane" class="pane">
        <img ref="imgEl" :src="originalUrl" :alt="activeItem.filename" @load="onImgLoad" />
        <svg v-if="natW" class="overlay" @pointerdown="startOverlayDrag">
          <rect class="hit" x="0" y="0" width="100%" height="100%" />
          <polygon
            v-for="(z, zi) in screenZones"
            :key="'z' + zi"
            :points="points(z)"
            :class="{ inactive: zi !== activeZone }"
          />
          <template v-if="screenZones.length > 1">
            <text
              v-for="(z, zi) in screenZones"
              :key="'t' + zi"
              class="zone-label"
              :x="center(z).x"
              :y="center(z).y"
            >{{ zi + 1 }}</text>
          </template>
          <line
            v-for="(p, i) in screenZones[activeZone] ?? []"
            :key="'e' + i"
            class="edge"
            :x1="p.x"
            :y1="p.y"
            :x2="screenZones[activeZone][(i + 1) % 4].x"
            :y2="screenZones[activeZone][(i + 1) % 4].y"
            :style="{ cursor: edgeCursor(screenZones[activeZone], i) }"
            @pointerdown.stop="startEdgeDrag(i, $event)"
          />
          <circle
            v-for="(_p, i) in screenZones[activeZone] ?? []"
            :key="'r' + i"
            class="rotate"
            :cx="rotateHandle(screenZones[activeZone], i).x"
            :cy="rotateHandle(screenZones[activeZone], i).y"
            r="14"
            :style="{ cursor: ROTATE_CURSOR }"
            @pointerdown.stop="startRotate($event)"
          >
            <title>Glisser : pivoter le cadre. Maj : par pas de 15 degres</title>
          </circle>
          <circle
            v-for="(p, i) in screenZones[activeZone] ?? []"
            :key="i"
            :cx="p.x"
            :cy="p.y"
            r="8"
            :style="{ cursor: cornerCursor(screenZones[activeZone], i) }"
            @pointerdown.stop="startDrag(i, $event)"
          >
            <title>Glisser : redimensionner. Ctrl + glisser : deplacer le coin librement</title>
          </circle>
        </svg>
      </div>
      <div class="pane">
        <img v-if="previewUrl && !previewError" :src="previewUrl" alt="apercu" />
        <div v-else-if="previewError" class="preview-error">{{ previewError }}</div>
        <div v-else class="loading">...</div>
        <div v-if="previewBusy && previewUrl" class="busy-badge">Calcul de l'apercu...</div>
      </div>
    </div>

    <footer class="controls">
      <div class="detect">
        <span class="lbl">Présets de recadrage</span>
        <button
          v-for="(p, i) in presets"
          :key="p.name"
          class="btn icon-btn"
          :class="{ active: activeItem.presetIndex === i }"
          :disabled="detecting !== null"
          :title="activeItem.presetIndex === i ? `${p.name} (cliquer pour retirer le recadrage)` : p.name"
          @click="tryDetect(i)"
        >
          <span v-if="detecting === i">...</span>
          <svg
            v-else
            class="ic"
            viewBox="0 0 24 24"
            width="16"
            height="16"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            v-html="presetIcons[p.name]"
          ></svg>
        </button>
        <button
          v-if="crop.model"
          class="btn"
          :class="{ active: activeItem.presetIndex === 'yolo' }"
          :disabled="detecting !== null"
          :title="`YOLO : ${modelName}${multiFor(activeFolder) ? ' (plusieurs zones)' : ''}`"
          @click="tryDetect('yolo')"
        >
          {{ detecting === "yolo" ? "..." : "YOLO" }}
        </button>
        <button class="btn" :disabled="detecting !== null" @click="resetCorners">Pleine image</button>
        <button
          v-if="folderCount > 1"
          class="btn"
          :disabled="detecting !== null || folderOtherCount === 0 || activeItem.presetIndex === null"
          :title="activeItem.presetIndex === null
            ? 'Choisissez d\'abord un preset'
            : `Appliquer ce preset aux ${folderOtherCount} autres images du dossier ${activeFolder || 'racine'}`"
          @click="applyCurrentToOthers(activeFolder)"
        >
          Appliquer au dossier
        </button>
        <button
          class="btn"
          :disabled="detecting !== null || otherCount === 0 || activeItem.presetIndex === null"
          :title="activeItem.presetIndex === null
            ? 'Choisissez d\'abord un preset'
            : `Appliquer ce preset aux ${otherCount} autres images`"
          @click="applyCurrentToOthers(null)"
        >
          {{ folderCount > 1 ? "Appliquer a toutes les images" : "Appliquer aux autres images" }}
        </button>
        <span v-if="detectMsg" class="msg">{{ detectMsg }}</span>
      </div>
      <div class="zones">
        <span class="lbl">Zones</span>
        <button
          v-for="(_, zi) in zones"
          :key="zi"
          class="btn zone-btn"
          :class="{ active: zi === activeZone }"
          @click="activeZone = zi"
        >
          {{ zi + 1 }}
        </button>
        <button class="btn" title="Ajouter une zone (planche de photos)" :disabled="!natW" @click="addZone">+</button>
        <button class="btn" title="Supprimer la zone active" :disabled="zones.length < 2" @click="removeZone">
          Supprimer
        </button>
      </div>
      <label class="ctl">
        Luminosite
        <input type="range" min="-100" max="100" step="1" v-model.number="activeItem.params.brightness" />
      </label>
      <label class="ctl">
        Contraste
        <input type="range" min="-100" max="100" step="1" v-model.number="activeItem.params.contrast" />
      </label>
      <label class="ctl" title="Normalise le papier et l'encre (couleur : papier neutre, N&B : niveaux de gris)">
        Uniformiser
        <select v-model="activeItem.params.uniform">
          <option value="none">Non</option>
          <option value="color">Couleur</option>
          <option value="gray">N&amp;B</option>
        </select>
      </label>
    </footer>
  </div>
</template>

<style scoped>
.detail {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-height: 0;
}

.bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--border);
}
.name {
  margin-left: 8px;
  font-size: 13px;
  color: var(--text-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.panes {
  flex: 1;
  display: flex;
  min-height: 0;
}
.pane {
  flex: 1;
  position: relative;
  background: var(--panel-2);
  min-width: 0;
  border-right: 1px solid var(--border);
  display: flex;
  align-items: center;
  justify-content: center;
}
.pane:last-child {
  border-right: none;
}
/* Fills the pane like the contain-fit used for the corner overlay, including
   when the image is smaller than the pane. */
.pane img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: contain;
}
.loading {
  color: var(--text-muted);
}

.overlay {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}
.overlay .hit {
  fill: transparent;
  cursor: crosshair;
}
.overlay polygon {
  fill: rgba(47, 111, 235, 0.12);
  stroke: var(--accent);
  stroke-width: 2;
  cursor: move;
}
.overlay .edge {
  stroke: transparent;
  stroke-width: 14;
  pointer-events: stroke;
}
.overlay .edge:hover {
  stroke: rgba(47, 111, 235, 0.35);
}
.overlay circle.rotate {
  fill: transparent;
  stroke: none;
  pointer-events: all;
}
.overlay circle {
  fill: #fff;
  stroke: var(--accent);
  stroke-width: 2;
  cursor: grab;
}

.controls {
  display: flex;
  align-items: center;
  gap: 18px;
  padding: 10px 12px;
  border-top: 1px solid var(--border);
  flex-wrap: wrap;
}
.ctl {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--text-muted);
}

.detect {
  display: flex;
  align-items: center;
  gap: 8px;
}
.detect .lbl {
  font-size: 12px;
  color: var(--text-muted);
}
.detect .msg {
  font-size: 12px;
  color: #b42318;
}

.btn {
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  padding: 6px 12px;
  border-radius: 6px;
}
.btn:hover:not(:disabled) {
  border-color: var(--accent);
}
.btn.active {
  border-color: var(--accent);
  background: var(--accent);
  color: #fff;
}
.icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 6px 8px;
}
.icon-btn .ic {
  display: block;
}
.btn:disabled {
  opacity: 0.5;
  cursor: default;
}
.overlay polygon.inactive {
  stroke-dasharray: 6 4;
  opacity: 0.6;
}
.overlay .zone-label {
  fill: #fff;
  stroke: #1d4ed8;
  stroke-width: 3px;
  paint-order: stroke;
  font-size: 18px;
  font-weight: 700;
  text-anchor: middle;
  dominant-baseline: middle;
  pointer-events: none;
}
.zones {
  display: flex;
  align-items: center;
  gap: 6px;
}
.zones .lbl {
  font-size: 12px;
  color: var(--text-muted);
}
.zone-btn {
  min-width: 28px;
}
.busy-badge {
  position: absolute;
  top: 8px;
  right: 8px;
  padding: 3px 8px;
  border-radius: 4px;
  background: rgba(0, 0, 0, 0.6);
  color: #fff;
  font-size: 12px;
  pointer-events: none;
}
.preview-error,
.item-error {
  color: #b42318;
  font-size: 13px;
}
.preview-error {
  padding: 16px;
  text-align: center;
}
.item-error {
  margin-left: auto;
  max-width: 40%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
