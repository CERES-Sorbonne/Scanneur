<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { gallery, keptItems, openDetail, requestThumb } from "../lib/store";
import { thumbUrl } from "../lib/thumbnails";

const PAD = 16;
const GAP = 14;
const CAPTION_H = 20;
const THUMB_GAP = 6;
const OVERSCAN = 2;

const root = ref<HTMLElement | null>(null);
const scrollTop = ref(0);
const viewportH = ref(0);
const width = ref(0);

// Non-ignored images (ignored = blurry kept checked in triage are excluded).
const items = keptItems;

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
const totalRows = computed(() => Math.ceil(items.value.length / columns.value));
const totalHeight = computed(() => totalRows.value * rowStride.value + PAD * 2);

// Only the rows intersecting the viewport (plus a small overscan) are rendered.
const visible = computed(() => {
  if (!width.value) return [];
  const cols = columns.value;
  const start = Math.max(
    0,
    Math.floor((scrollTop.value - PAD) / rowStride.value) - OVERSCAN,
  );
  const end = Math.min(
    totalRows.value - 1,
    Math.ceil((scrollTop.value + viewportH.value - PAD) / rowStride.value) +
      OVERSCAN,
  );
  const out = [];
  for (let r = start; r <= end; r++) {
    for (let c = 0; c < cols; c++) {
      const idx = r * cols + c;
      if (idx >= items.value.length) break;
      out.push({
        item: items.value[idx],
        left: PAD + c * (cellW.value + GAP),
        top: PAD + r * rowStride.value,
        w: cellW.value,
      });
    }
  }
  return out;
});

// Kick off lazy thumbnail loading for whatever just entered the viewport.
watch(visible, (cells) => {
  for (const { item } of cells) requestThumb(item);
});

function onScroll() {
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
});
onUnmounted(() => ro?.disconnect());
</script>

<template>
  <div class="grid-wrap">
    <div class="hints">
      <span>Survolez une image pour voir l'originale</span>
      <span>Cliquez sur une image pour modifier son traitement</span>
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
    <div class="canvas" :style="{ height: totalHeight + 'px' }">
      <div
        v-for="cell in visible"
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
          :class="{ busy: cell.item.status === 'processing' }"
          @click="openDetail(cell.item.id)"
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
        </div>
        <div class="caption" :title="cell.item.filename">
          <svg v-if="cell.item.status === 'done'" class="done-check" viewBox="0 0 16 16" aria-label="traitee">
            <circle cx="8" cy="8" r="8" />
            <path d="M4.5 8.5l2.2 2.2 4.8-5" />
          </svg>
          <span class="caption-name">{{ cell.item.filename }}</span>
        </div>
      </div>
    </div>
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

.cell {
  position: absolute;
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
