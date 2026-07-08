<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import {
  activeItem,
  applyPresetToOthers,
  closeDetail,
  keptItems,
  refreshProcessed,
  stepDetail,
} from "../lib/store";
import { detectItem, processPreview } from "../lib/processing";
import { readFileBytes } from "../lib/thumbnails";
import { DETECT_PRESETS } from "../lib/types";
import type { ImageItem, Point } from "../lib/types";

const leftPane = ref<HTMLElement | null>(null);
const imgEl = ref<HTMLImageElement | null>(null);
const originalUrl = ref("");
const previewUrl = ref("");
const natW = ref(0);
const natH = ref(0);
const paneW = ref(0);
const paneH = ref(0);
const dragging = ref(-1);
type DragMode = "corner" | "move" | "create";
let mode: DragMode | null = null;

const activeIndex = computed(() =>
  keptItems.value.findIndex((i) => i.id === activeItem.value?.id),
);
const hasPrev = computed(() => activeIndex.value > 0);
const hasNext = computed(
  () => activeIndex.value >= 0 && activeIndex.value < keptItems.value.length - 1,
);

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

const screenCorners = computed(() => {
  const c = activeItem.value?.corners;
  if (!c) return [];
  return c.map((p) => ({ x: fit.value.ox + p.x * fit.value.s, y: fit.value.oy + p.y * fit.value.s }));
});
const polygon = computed(() =>
  screenCorners.value.map((p) => `${p.x},${p.y}`).join(" "),
);

function fullRect(): [Point, Point, Point, Point] {
  return [
    { x: 0, y: 0 },
    { x: natW.value, y: 0 },
    { x: natW.value, y: natH.value },
    { x: 0, y: natH.value },
  ];
}

function onImgLoad() {
  natW.value = imgEl.value?.naturalWidth ?? 0;
  natH.value = imgEl.value?.naturalHeight ?? 0;
  if (activeItem.value && !activeItem.value.corners) {
    activeItem.value.corners = fullRect();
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

function rectFrom(a: Point, b: Point): [Point, Point, Point, Point] {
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

function startDrag(i: number, e: PointerEvent) {
  e.preventDefault();
  mode = "corner";
  dragging.value = i;
}

let last: Point = { x: 0, y: 0 };
let anchor: Point = { x: 0, y: 0 };
let snapshot: [Point, Point, Point, Point] | null = null;

// Inside the quad: move it whole. Outside: rubber-band a fresh rectangle.
function startOverlayDrag(e: PointerEvent) {
  if (!leftPane.value || !activeItem.value?.corners) return;
  e.preventDefault();
  const p = toImage(e);
  snapshot = [...activeItem.value.corners] as [Point, Point, Point, Point];
  if (inside(p, activeItem.value.corners)) {
    mode = "move";
    last = p;
  } else {
    mode = "create";
    anchor = clampToImage(p);
  }
}

function onPointerMove(e: PointerEvent) {
  if (!mode || !leftPane.value || !activeItem.value?.corners) return;
  const item = activeItem.value;
  // Any manual manipulation detaches the corners from the preset that made them.
  item.presetIndex = null;

  if (mode === "corner") {
    item.corners![dragging.value] = clampToImage(toImage(e));
    return;
  }

  if (mode === "create") {
    item.corners = rectFrom(anchor, clampToImage(toImage(e)));
    return;
  }

  // Move: clamp the delta so the whole quad stays inside the image.
  const p = toImage(e);
  const xs = item.corners!.map((c) => c.x);
  const ys = item.corners!.map((c) => c.y);
  const dx = Math.min(
    Math.max(p.x - last.x, -Math.min(...xs)),
    natW.value - Math.max(...xs),
  );
  const dy = Math.min(
    Math.max(p.y - last.y, -Math.min(...ys)),
    natH.value - Math.max(...ys),
  );
  item.corners = item.corners!.map((c) => ({ x: c.x + dx, y: c.y + dy })) as [
    Point,
    Point,
    Point,
    Point,
  ];
  last = { x: last.x + dx, y: last.y + dy };
}

function endDrag() {
  // A plain click outside must not collapse the selection to a dot.
  if (mode === "create" && snapshot && activeItem.value?.corners) {
    const [tl, , br] = activeItem.value.corners;
    if (br.x - tl.x < 4 || br.y - tl.y < 4) activeItem.value.corners = snapshot;
  }
  mode = null;
  snapshot = null;
  dragging.value = -1;
}

function resetCorners() {
  if (activeItem.value) {
    activeItem.value.corners = fullRect();
    activeItem.value.presetIndex = null;
  }
}

const presets = DETECT_PRESETS;

// Icon markup per preset (keyed by name), so the preset buttons read as icons
// while the text "Appliquer aux autres images" button stays clearly distinct.
// couleur: droplet. Stricte: tight crop corners. Standard: document.
// Permissive: expand. Rectangle: plain rectangle.
const presetIcons: Record<string, string> = {
  "Document (couleur)": '<path d="M12 3s6 6 6 10a6 6 0 0 1-12 0c0-4 6-10 6-10z" />',
  "Stricte":
    '<path d="M4 8V4h4" /><path d="M20 8V4h-4" /><path d="M4 16v4h4" /><path d="M20 16v4h-4" />',
  "Standard": '<path d="M6 3h9l3 3v15H6z" /><path d="M15 3v3h3" />',
  "Permissive":
    '<path d="M4 9V4h5" /><path d="M20 15v5h-5" /><path d="M4 4l6 6" /><path d="M20 20l-6-6" />',
  "Rectangle": '<rect x="4" y="6" width="16" height="12" rx="1" />',
};

const detecting = ref(-1);
const detectMsg = ref("");
const otherCount = computed(() =>
  keptItems.value.filter(
    (i) => i.id !== activeItem.value?.id && i.status !== "error",
  ).length,
);

// Try one detection preset; keep manual edits possible afterwards.
async function tryDetect(index: number) {
  const item = activeItem.value;
  if (!item) return;
  detecting.value = index;
  detectMsg.value = "";
  try {
    const corners = await detectItem(item, presets[index].opts);
    if (corners) {
      item.corners = corners;
      item.presetIndex = index;
    } else {
      detectMsg.value = "Aucun contour trouve";
    }
  } catch (e) {
    console.error("detect failed", e);
    detectMsg.value = "Echec de la detection";
  } finally {
    detecting.value = -1;
  }
}

// One-shot: replay the current image's selected preset over every other kept
// image. Explicit, so switching an image to a different preset never disturbs
// the rest until the user asks for it.
async function applyCurrentToOthers() {
  const item = activeItem.value;
  if (!item || item.presetIndex === null) return;
  const index = item.presetIndex;
  detecting.value = index;
  detectMsg.value = "";
  try {
    const failed = await applyPresetToOthers(index, item.id);
    if (failed) detectMsg.value = `${failed} image(s) sans contour`;
  } catch (e) {
    console.error("apply preset failed", e);
    detectMsg.value = "Echec de la detection";
  } finally {
    detecting.value = -1;
  }
}

// Live preview, debounced and latest-wins so rapid dragging stays responsive.
let token = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
async function regenPreview() {
  const item = activeItem.value;
  if (!item) return;
  const mine = ++token;
  try {
    const url = await processPreview(item);
    if (mine !== token) {
      URL.revokeObjectURL(url);
      return;
    }
    if (previewUrl.value) URL.revokeObjectURL(previewUrl.value);
    previewUrl.value = url;
  } catch (e) {
    console.error("preview failed", e);
  }
}
function schedulePreview() {
  clearTimeout(timer);
  timer = setTimeout(regenPreview, 250);
}

async function loadOriginal() {
  const item = activeItem.value;
  if (!item) return;
  const buf = await readFileBytes(item.path);
  const url = URL.createObjectURL(new Blob([buf]));
  if (originalUrl.value) URL.revokeObjectURL(originalUrl.value);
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
    detecting.value = -1;
    if (!id) return;
    natW.value = 0;
    natH.value = 0;
    await loadOriginal();
    regenPreview();
  },
  { immediate: true },
);

watch(
  () =>
    activeItem.value
      ? JSON.stringify([activeItem.value.corners, activeItem.value.params])
      : "",
  () => schedulePreview(),
);

function onKey(e: KeyboardEvent) {
  if (e.key === "Escape") closeDetail();
  else if (e.key === "ArrowLeft") stepDetail(-1);
  else if (e.key === "ArrowRight") stepDetail(1);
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
});
onUnmounted(() => {
  if (edited) void refreshProcessed(edited);
  edited = null;
  ro?.disconnect();
  window.removeEventListener("pointermove", onPointerMove);
  window.removeEventListener("pointerup", endDrag);
  window.removeEventListener("keydown", onKey);
  if (originalUrl.value) URL.revokeObjectURL(originalUrl.value);
  if (previewUrl.value) URL.revokeObjectURL(previewUrl.value);
});
</script>

<template>
  <div v-if="activeItem" class="detail">
    <header class="bar">
      <button class="btn" @click="closeDetail">Retour</button>
      <button class="btn" :disabled="!hasPrev" @click="stepDetail(-1)">Precedent</button>
      <button class="btn" :disabled="!hasNext" @click="stepDetail(1)">Suivant</button>
      <span class="name" :title="activeItem.filename">{{ activeItem.filename }}</span>
    </header>

    <div class="panes">
      <div ref="leftPane" class="pane">
        <img ref="imgEl" :src="originalUrl" :alt="activeItem.filename" @load="onImgLoad" />
        <svg v-if="screenCorners.length === 4" class="overlay" @pointerdown="startOverlayDrag">
          <rect class="hit" x="0" y="0" width="100%" height="100%" />
          <polygon :points="polygon" />
          <circle
            v-for="(p, i) in screenCorners"
            :key="i"
            :cx="p.x"
            :cy="p.y"
            r="8"
            @pointerdown.stop="startDrag(i, $event)"
          />
        </svg>
      </div>
      <div class="pane">
        <img v-if="previewUrl" :src="previewUrl" alt="apercu" />
        <div v-else class="loading">...</div>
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
          :disabled="detecting >= 0"
          :title="p.name"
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
        <button class="btn" :disabled="detecting >= 0" @click="resetCorners">Pleine image</button>
        <button
          class="btn"
          :disabled="detecting >= 0 || otherCount === 0 || activeItem.presetIndex === null"
          :title="activeItem.presetIndex === null
            ? 'Choisissez d\'abord un preset'
            : `Appliquer ce preset aux ${otherCount} autres images`"
          @click="applyCurrentToOthers"
        >
          Appliquer aux autres images
        </button>
        <span v-if="detectMsg" class="msg">{{ detectMsg }}</span>
      </div>
      <label class="ctl">
        Luminosite
        <input type="range" min="-100" max="100" step="1" v-model.number="activeItem.params.brightness" />
      </label>
      <label class="ctl">
        Contraste
        <input type="range" min="-100" max="100" step="1" v-model.number="activeItem.params.contrast" />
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
.pane img {
  position: absolute;
  inset: 0;
  margin: auto;
  max-width: 100%;
  max-height: 100%;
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
</style>
