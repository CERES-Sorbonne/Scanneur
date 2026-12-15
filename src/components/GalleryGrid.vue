<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import {
  applyPresetToFolder,
  collapsedFolders,
  displayItems,
  folderOf,
  resetFolderCrop,
  setViewed,
  folderCount,
  folderGroups,
  gallery,
  openDetail,
  requestThumb,
  setAllFolders,
  toggleFolder,
} from "../lib/store";
import { DETECT_PRESETS } from "../lib/types";
import type { ImageItem } from "../lib/types";
import { presetIcons } from "../lib/presetIcons";
import { crop, multiFor, processItem, workImage } from "../lib/processing";
import { reportError } from "../lib/toast";
import { thumbUrl } from "../lib/thumbnails";

const PAD = 16;
const GAP = 14;
const CAPTION_H = 20;
const THUMB_GAP = 6;
const OVERSCAN = 2;
const HEADER_H = 40;

const root = ref<HTMLElement | null>(null);
const scrollTop = ref(0);
const viewportH = ref(0);
const width = ref(0);

const columns = computed(() => {
  const usable = width.value - PAD * 2;
  return Math.max(1, Math.floor((usable + GAP) / (gallery.thumbSize + GAP)));
});
const cellW = computed(() => {
  const usable = width.value - PAD * 2;
  return (usable - (columns.value - 1) * GAP) / columns.value;
});
const rowStride = computed(
  () => cellW.value + THUMB_GAP + CAPTION_H + GAP,
);

type Row =
  | {
      kind: "header";
      top: number;
      h: number;
      // Null for the single header over every image when grouping is off.
      folder: string | null;
      count: number;
      collapsed: boolean;
      // Preset shared by every image of the group, null when mixed or manual.
      preset: number | "yolo" | null;
      allViewed: boolean;
      items: ImageItem[];
    }
  | { kind: "cells"; top: number; h: number; items: ImageItem[] };

// Flat list of rows with their offsets: one header per folder group (a single
// one over every image when grouping is off), then that group's images wrapped
// into rows (none when the group is collapsed).
const layout = computed(() => {
  const cols = columns.value;
  const rows: Row[] = [];
  let y = PAD;
  for (const g of folderGroups.value) {
    const folder = gallery.groupByFolder ? g.folder : null;
    const collapsed = folder !== null && collapsedFolders.has(folder);
    const first = g.items[0]?.presetIndex ?? null;
    const preset = g.items.every((i) => i.presetIndex === first) ? first : null;
    rows.push({
      kind: "header",
      top: y,
      h: HEADER_H,
      folder,
      count: g.items.length,
      collapsed,
      preset,
      allViewed: g.items.every((i) => i.viewed),
      items: g.items,
    });
    y += HEADER_H;
    if (collapsed) continue;
    for (let i = 0; i < g.items.length; i += cols) {
      rows.push({ kind: "cells", top: y, h: rowStride.value, items: g.items.slice(i, i + cols) });
      y += rowStride.value;
    }
  }
  return { rows, height: y + PAD };
});

// Only the rows intersecting the viewport (plus a small overscan) are rendered.
const visible = computed(() => {
  const out = { headers: [] as Extract<Row, { kind: "header" }>[], cells: [] as {
    item: ImageItem; left: number; top: number; w: number;
  }[] };
  if (!width.value) return out;
  const rows = layout.value.rows;
  const margin = OVERSCAN * rowStride.value;
  const lo = scrollTop.value - margin;
  const hi = scrollTop.value + viewportH.value + margin;
  let a = 0;
  let b = rows.length;
  while (a < b) {
    const m = (a + b) >> 1;
    if (rows[m].top + rows[m].h < lo) a = m + 1;
    else b = m;
  }
  for (let r = a; r < rows.length && rows[r].top <= hi; r++) {
    const row = rows[r];
    if (row.kind === "header") {
      out.headers.push(row);
      continue;
    }
    row.items.forEach((item, c) => {
      out.cells.push({ item, left: PAD + c * (cellW.value + GAP), top: row.top, w: cellW.value });
    });
  }
  return out;
});

// Kick off lazy thumbnail loading for whatever just entered the viewport.
watch(visible, (v) => {
  for (const { item } of v.cells) requestThumb(item);
});

const presets = DETECT_PRESETS;
const busy = computed(
  () => gallery.applying || gallery.processing || gallery.analyzing || gallery.exporting,
);
// Preset currently being applied from a folder header, for its spinner.
const running = ref<{ folder: string | null; index: number | "yolo" } | null>(null);

function groupName(folder: string | null): string {
  if (folder === null) return "Toutes les images";
  return folder || "Dossier racine";
}

// Clicking the preset the whole folder already uses undoes it (full images).
async function applyToFolder(
  folder: string | null,
  index: number | "yolo",
  current: number | "yolo" | null,
) {
  running.value = { folder, index };
  try {
    if (current === index) {
      await resetFolderCrop(folder);
      return;
    }
    const failed = await applyPresetToFolder(index, folder);
    if (failed) {
      const where = folder === null ? "" : ` dans ${folder || "le dossier racine"}`;
      reportError(`${failed} image(s) sans contour${where}`);
    }
  } catch (e) {
    reportError("Application du preset impossible", e);
  } finally {
    running.value = null;
  }
}

// Flips the folder's single/multiple YOLO zones setting; a folder already
// cropped by YOLO is re-detected so the change shows right away.
async function toggleFolderMulti(folder: string, current: number | "yolo" | null) {
  crop.folderMulti[folder] = !multiFor(folder);
  if (current === "yolo") await applyToFolder(folder, "yolo", null);
}

function onHeaderClick(folder: string | null) {
  if (folder !== null) toggleFolder(folder);
}

function isRunning(folder: string | null, index: number | "yolo"): boolean {
  return running.value?.folder === folder && running.value.index === index;
}

// Ctrl/Cmd + click toggles an image in the selection, Shift + click extends it
// from the last clicked image (display order). A plain click opens the detail.
const selected = ref(new Set<string>());
let anchorId: string | null = null;

function onThumbClick(item: ImageItem, e: MouseEvent) {
  const set = selected.value;
  if (e.shiftKey && anchorId) {
    const list = displayItems.value;
    const a = list.findIndex((i) => i.id === anchorId);
    const b = list.findIndex((i) => i.id === item.id);
    if (a >= 0 && b >= 0) {
      for (let k = Math.min(a, b); k <= Math.max(a, b); k++) set.add(list[k].id);
      return;
    }
  }
  if (e.ctrlKey || e.metaKey || e.shiftKey) {
    if (set.has(item.id)) set.delete(item.id);
    else set.add(item.id);
    anchorId = item.id;
    return;
  }
  openDetail(item.id);
}

const selectedItems = computed(() =>
  displayItems.value.filter((i) => selected.value.has(i.id)),
);

function markSelection(viewed: boolean) {
  setViewed(selectedItems.value, viewed);
  clearSelection();
}

function clearSelection() {
  selected.value.clear();
  anchorId = null;
}

function onKey(e: KeyboardEvent) {
  if (e.key === "Control" || e.key === "Meta") ctrlHeld.value = true;
  if (e.key === "Escape" && selected.value.size) clearSelection();
}

// Ctrl held over a thumbnail: large side by side view of the original and the
// processed result (one image per zone). The overlay ignores the pointer so
// hovering stays on the thumbnail underneath. Only a real Control keydown turns
// it on: trackpad gestures can report ctrlKey on pointer events without it.
const ctrlHeld = ref(false);
const hovered = ref<ImageItem | null>(null);
const peek = ref<{ id: string; original: string; zones: string[] } | null>(null);
let peekSeq = 0;

function onKeyUp(e: KeyboardEvent) {
  ctrlHeld.value = e.ctrlKey || e.metaKey;
}

function onBlur() {
  ctrlHeld.value = false;
}

function onThumbMove(item: ImageItem, e: MouseEvent) {
  hovered.value = item;
  if (!e.ctrlKey && !e.metaKey) ctrlHeld.value = false;
}

const peekItem = computed(() => (ctrlHeld.value ? hovered.value : null));

watch(peekItem, async (item) => {
  const seq = ++peekSeq;
  if (!item) {
    peek.value = null;
    return;
  }
  if (peek.value?.id === item.id) return;
  peek.value = null;
  try {
    const original = thumbUrl((await workImage(item.path)).path);
    const zones: string[] = [];
    if (item.zones && item.status !== "processing") {
      for (let z = 0; z < item.zones.length; z++) {
        zones.push(thumbUrl(await processItem(item, folderOf(item), z)));
      }
    }
    if (seq === peekSeq) peek.value = { id: item.id, original, zones };
  } catch (e) {
    if (seq === peekSeq) reportError("Apercu impossible", e, item.filename);
  }
});

function onScroll() {
  hovered.value = null;
  if (root.value) scrollTop.value = root.value.scrollTop;
}

let ro: ResizeObserver | null = null;
onMounted(() => {
  const el = root.value!;
  width.value = el.clientWidth;
  viewportH.value = el.clientHeight;
  ro = new ResizeObserver(() => {
    width.value = el.clientWidth;
    viewportH.value = el.clientHeight;
  });
  ro.observe(el);
  window.addEventListener("keydown", onKey);
  window.addEventListener("keyup", onKeyUp);
  window.addEventListener("blur", onBlur);
});
onUnmounted(() => {
  ro?.disconnect();
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("keyup", onKeyUp);
  window.removeEventListener("blur", onBlur);
});
</script>

<template>
  <div class="grid-wrap">
    <div class="hints">
      <span>Survolez une image pour voir l'originale, avec Ctrl pour l'agrandir</span>
      <span>Cliquez sur une image pour modifier son traitement</span>
      <label v-if="folderCount > 1" class="toggle">
        <input type="checkbox" v-model="gallery.groupByFolder" />
        Grouper par dossier
      </label>
      <template v-if="folderCount > 1 && gallery.groupByFolder">
        <button class="link" @click="setAllFolders(true)">Tout replier</button>
        <button class="link" @click="setAllFolders(false)">Tout deplier</button>
      </template>
      <span v-if="selectedItems.length" class="selection">
        {{ selectedItems.length }} selectionnee(s)
        <button class="link" @click="markSelection(true)">Marquer comme vues</button>
        <button class="link" @click="markSelection(false)">Marquer comme non vues</button>
        <button class="link" @click="clearSelection">Deselectionner</button>
      </span>
      <span v-else>Ctrl + clic ou Maj + clic pour selectionner</span>
      <label class="size">
        Taille
        <input
          type="range"
          min="100"
          max="360"
          step="20"
          v-model.number="gallery.thumbSize"
        />
      </label>
    </div>
    <div ref="root" class="scroller" @scroll="onScroll">
    <div class="canvas" :style="{ height: layout.height + 'px' }">
      <div
        v-for="h in visible.headers"
        :key="h.folder === null ? 'all' : 'h:' + h.folder"
        class="group-header"
        :class="{ static: h.folder === null }"
        :style="{ top: h.top + 'px', left: PAD + 'px', right: PAD + 'px', height: h.h - 10 + 'px' }"
        :title="groupName(h.folder)"
        @click="onHeaderClick(h.folder)"
      >
        <svg v-if="h.folder !== null" class="chevron" :class="{ collapsed: h.collapsed }" viewBox="0 0 16 16" width="12" height="12">
          <path d="M4 6l4 4 4-4" />
        </svg>
        <span class="group-name">{{ groupName(h.folder) }}</span>
        <span class="group-count">{{ h.count }}</span>
        <div class="group-presets" @click.stop>
          <button
            v-for="(p, i) in presets"
            :key="p.name"
            class="preset-btn"
            :class="{ active: h.preset === i }"
            :disabled="busy"
            :title="h.preset === i
              ? `${p.name} : retirer le recadrage ${h.folder === null ? 'de toutes les images' : 'de ce dossier'}`
              : `${p.name} : appliquer ${h.folder === null ? 'a toutes les images' : 'a ce dossier'}`"
            @click="applyToFolder(h.folder, i, h.preset)"
          >
            <span v-if="isRunning(h.folder, i)" class="dots">...</span>
            <svg
              v-else
              viewBox="0 0 24 24"
              width="14"
              height="14"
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
            class="preset-btn text"
            :class="{ active: h.preset === 'yolo' }"
            :disabled="busy"
            :title="h.preset === 'yolo'
              ? `YOLO : retirer le recadrage ${h.folder === null ? 'de toutes les images' : 'de ce dossier'}`
              : `YOLO : appliquer ${h.folder === null ? 'a toutes les images' : 'a ce dossier'}`"
            @click="applyToFolder(h.folder, 'yolo', h.preset)"
          >
            {{ isRunning(h.folder, "yolo") ? "..." : "YOLO" }}
          </button>
          <button
            v-if="crop.model && h.folder !== null"
            class="preset-btn"
            :class="{ active: multiFor(h.folder) }"
            :disabled="busy"
            :title="multiFor(h.folder)
              ? 'YOLO : plusieurs zones par image dans ce dossier (cliquer pour une seule)'
              : 'YOLO : une seule zone par image dans ce dossier (cliquer pour plusieurs)'"
            @click="toggleFolderMulti(h.folder, h.preset)"
          >
            <svg
              viewBox="0 0 24 24"
              width="14"
              height="14"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <rect x="3" y="3" width="7" height="7" rx="1" />
              <rect x="14" y="3" width="7" height="7" rx="1" />
              <rect x="3" y="14" width="7" height="7" rx="1" />
              <rect x="14" y="14" width="7" height="7" rx="1" />
            </svg>
          </button>
        </div>
        <button
          class="preset-btn group-viewed"
          :class="{ viewed: h.allViewed }"
          :title="h.folder === null
            ? (h.allViewed ? 'Marquer toutes les images comme non vues' : 'Marquer toutes les images comme vues')
            : (h.allViewed ? 'Marquer ce dossier comme non vu' : 'Marquer tout ce dossier comme vu')"
          @click.stop="setViewed(h.items, !h.allViewed)"
        >
          <svg
            viewBox="0 0 24 24"
            width="14"
            height="14"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z" />
            <circle cx="12" cy="12" r="3" />
          </svg>
        </button>
      </div>
      <div
        v-for="cell in visible.cells"
        :key="cell.item.id"
        class="cell"
        :style="{
          left: cell.left + 'px',
          top: cell.top + 'px',
          width: cell.w + 'px',
        }"
      >
        <div
          class="thumb"
          :class="{ busy: cell.item.status === 'processing', selected: selected.has(cell.item.id) }"
          :title="cell.item.error"
          @click="onThumbClick(cell.item, $event)"
          @mousemove="onThumbMove(cell.item, $event)"
          @mouseleave="hovered = null"
        >
          <template v-if="cell.item.thumbProcessedPath">
            <img class="layer" :src="thumbUrl(cell.item.thumbProcessedPath)" :alt="cell.item.filename" />
            <img
              v-if="cell.item.thumbOriginalPath"
              class="layer original"
              :src="thumbUrl(cell.item.thumbOriginalPath)"
              :alt="cell.item.filename"
            />
          </template>
          <img
            v-else-if="cell.item.thumbOriginalPath"
            class="layer"
            :src="thumbUrl(cell.item.thumbOriginalPath)"
            :alt="cell.item.filename"
          />
          <div v-else-if="cell.item.status === 'error'" class="thumb-state error">!</div>
          <div v-else class="thumb-state">...</div>

          <div v-if="cell.item.status === 'processing'" class="progress"></div>
          <span v-if="cell.item.isBlurry" class="badge">flou</span>
          <span v-if="(cell.item.zones?.length ?? 0) > 1" class="badge zones">
            {{ cell.item.zones!.length }} zones
          </span>
          <span v-if="cell.item.error" class="badge err">erreur</span>
        </div>
        <div class="caption" :title="cell.item.filename">
          <svg v-if="cell.item.status === 'done'" class="done-check" viewBox="0 0 16 16" aria-label="traitee">
            <circle cx="8" cy="8" r="8" />
            <path d="M4.5 8.5l2.2 2.2 4.8-5" />
          </svg>
          <span v-if="cell.item.viewed" class="viewed-dot" title="Vue"></span>
          <span class="caption-name">{{ cell.item.filename }}</span>
        </div>
      </div>
    </div>
    </div>
    <div v-if="peekItem" class="peek">
      <div class="peek-pane">
        <span class="peek-label">Originale</span>
        <img v-if="peek" :src="peek.original" :alt="peekItem.filename" />
        <span v-else class="peek-empty">...</span>
      </div>
      <div class="peek-pane">
        <span class="peek-label">Resultat</span>
        <template v-if="peek">
          <div v-if="peek.zones.length" class="peek-zones">
            <img v-for="(z, i) in peek.zones" :key="i" :src="z" :alt="peekItem.filename" />
          </div>
          <span v-else class="peek-empty">Pas encore recadree</span>
        </template>
        <span v-else class="peek-empty">...</span>
      </div>
      <span class="peek-name">{{ peekItem.filename }}</span>
    </div>
  </div>
</template>

<style scoped>
.grid-wrap {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-height: 0;
}
.hints {
  display: flex;
  gap: 18px;
  padding: 6px 16px;
  font-size: 12px;
  color: var(--text-muted);
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}
.hints .toggle {
  display: flex;
  align-items: center;
  gap: 6px;
}
.hints .size {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-left: auto;
}
.scroller {
  flex: 1;
  overflow-y: auto;
  position: relative;
}
.canvas {
  position: relative;
  width: 100%;
}

.group-header {
  position: absolute;
  display: flex;
  align-items: center;
  gap: 8px;
  padding-bottom: 6px;
  box-sizing: border-box;
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
  border-bottom: 1px solid var(--border);
}
.group-header {
  cursor: pointer;
  user-select: none;
}
.group-header:hover {
  color: var(--accent);
}
.group-header.static {
  cursor: default;
}
.group-header.static:hover {
  color: var(--text);
}
.chevron {
  flex-shrink: 0;
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition: transform 0.12s;
}
.chevron.collapsed {
  transform: rotate(-90deg);
}
.hints .link {
  border: none;
  background: transparent;
  color: var(--text-muted);
  font: inherit;
  padding: 0;
  cursor: pointer;
  text-decoration: underline;
}
.hints .link:hover {
  color: var(--text);
}
.group-presets {
  flex-shrink: 0;
  display: flex;
  gap: 4px;
  margin-left: 8px;
  cursor: default;
}
.preset-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 1px solid var(--border);
  border-radius: 5px;
  background: var(--panel-2);
  color: var(--text);
  cursor: pointer;
}
.preset-btn.text {
  width: auto;
  padding: 0 6px;
  font-size: 11px;
  font-weight: 600;
}
.preset-btn:hover:not(:disabled) {
  border-color: var(--accent);
}
.preset-btn.active {
  border-color: var(--accent);
  background: var(--accent);
  color: #fff;
}
.group-viewed {
  flex-shrink: 0;
  margin-left: auto;
}
.preset-btn.viewed {
  border-color: #2da44e;
  background: #2da44e;
  color: #fff;
}
.preset-btn:disabled {
  opacity: 0.5;
  cursor: default;
}
.preset-btn .dots {
  font-size: 11px;
  line-height: 1;
}
.group-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.group-count {
  font-weight: 400;
  font-size: 12px;
  color: var(--text-muted);
}

.cell {
  position: absolute;
  user-select: none;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.thumb {
  position: relative;
  aspect-ratio: 1;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 6px;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  cursor: pointer;
}
.thumb.selected {
  border-color: var(--accent);
  box-shadow: 0 0 0 2px var(--accent);
}
.thumb .layer {
  position: absolute;
  inset: 0;
  margin: auto;
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
}
/* Original sits on top of the processed result and reveals on hover. */
.thumb .original {
  opacity: 0;
  transition: opacity 0.12s;
}
.thumb:hover .original {
  opacity: 1;
}
.thumb-state {
  color: var(--text-muted);
  font-size: 18px;
}
.thumb-state.error {
  color: #b42318;
}

.thumb.busy {
  opacity: 0.7;
}
.progress {
  position: absolute;
  left: 0;
  bottom: 0;
  height: 3px;
  width: 100%;
  background: linear-gradient(90deg, var(--accent), transparent);
  animation: slide 1s linear infinite;
}
@keyframes slide {
  from {
    transform: translateX(-100%);
  }
  to {
    transform: translateX(100%);
  }
}
.badge {
  position: absolute;
  top: 6px;
  right: 6px;
  background: #b42318;
  color: #fff;
  font-size: 10px;
  padding: 1px 6px;
  border-radius: 4px;
}
.badge.zones {
  top: auto;
  bottom: 6px;
  background: #1d4ed8;
}
.badge.err {
  right: auto;
  left: 6px;
  background: #7a271a;
}

.caption {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 12px;
  color: var(--text-muted);
  min-width: 0;
}
.caption-name {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.viewed-dot {
  flex-shrink: 0;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: #2da44e;
}
.hints .selection {
  display: flex;
  gap: 10px;
  color: var(--text);
}
.peek {
  position: fixed;
  inset: 24px;
  z-index: 800;
  display: flex;
  gap: 16px;
  padding: 16px 16px 36px;
  background: rgba(0, 0, 0, 0.85);
  border-radius: 8px;
  pointer-events: none;
}
.peek-pane {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
}
.peek-pane > img {
  flex: 1;
  min-height: 0;
  width: 100%;
  object-fit: contain;
}
.peek-zones {
  flex: 1;
  min-height: 0;
  width: 100%;
  display: flex;
  gap: 8px;
}
.peek-zones img {
  flex: 1 1 0;
  min-width: 0;
  height: 100%;
  object-fit: contain;
}
.peek-label,
.peek-name {
  color: #ddd;
  font-size: 12px;
}
.peek-name {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 10px;
  text-align: center;
}
.peek-empty {
  color: #aaa;
  font-size: 13px;
  flex: 1;
  display: flex;
  align-items: center;
}
.done-check {
  flex-shrink: 0;
  width: 14px;
  height: 14px;
}
.done-check circle {
  fill: var(--accent);
}
.done-check path {
  fill: none;
  stroke: #fff;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}
</style>
