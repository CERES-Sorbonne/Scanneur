<script setup lang="ts">
import { computed, watch } from "vue";
import { gallery, requestThumb, setBlurThreshold } from "../lib/store";
import { thumbUrl } from "../lib/thumbnails";

const blurry = computed(() => gallery.items.filter((i) => i.isBlurry));
const ignoredCount = computed(
  () => blurry.value.filter((i) => i.ignored).length,
);

// Load thumbnails for the blurry subset as the threshold changes it.
watch(
  blurry,
  (items) => {
    for (const it of items) requestThumb(it);
  },
  { immediate: true },
);

function onThreshold(e: Event) {
  setBlurThreshold(Number((e.target as HTMLInputElement).value));
}
</script>

<template>
  <div class="triage">
    <header class="bar">
      <div class="info">
        <strong>{{ blurry.length }}</strong> image(s) potentiellement floue(s),
        <strong>{{ ignoredCount }}</strong> à ignorer
      </div>
      <label class="threshold">
        Seuil
        <input
          type="range"
          min="20"
          max="2000"
          step="10"
          :value="gallery.blurThreshold"
          @input="onThreshold"
        />
        <span class="val">{{ gallery.blurThreshold }}</span>
      </label>
      <label class="size">
        Taille
        <input
          type="range"
          min="100"
          max="400"
          step="20"
          v-model.number="gallery.thumbSize"
        />
      </label>
      <div class="spacer"></div>
      <button class="btn primary" @click="gallery.view = 'grid'">
        Continuer vers le traitement
      </button>
    </header>

    <p class="hint">
      Les images cochées seront ignorées par le traitement. Décochez celles que
      vous voulez garder.
    </p>

    <div v-if="blurry.length === 0" class="empty">
      Aucune image floue avec ce seuil.
    </div>
    <div
      v-else
      class="grid"
      :style="{
        gridTemplateColumns: `repeat(auto-fill, minmax(${gallery.thumbSize}px, 1fr))`,
      }"
    >
      <label v-for="item in blurry" :key="item.id" class="cell">
        <div class="thumb">
          <img
            v-if="item.thumbOriginalPath"
            :src="thumbUrl(item.thumbOriginalPath)"
            :alt="item.filename"
          />
          <div v-else class="thumb-state">...</div>
          <input type="checkbox" class="check" v-model="item.ignored" />
        </div>
        <div class="caption" :title="item.filename">{{ item.filename }}</div>
        <div class="score">nettete {{ Math.round(item.blurScore) }}</div>
      </label>
    </div>
  </div>
</template>

<style scoped>
.triage {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-height: 0;
  padding: 16px;
  overflow-y: auto;
}

.bar {
  display: flex;
  align-items: center;
  gap: 16px;
}
.info {
  font-size: 13px;
  color: var(--text);
}
.threshold,
.size {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--text-muted);
}
.threshold .val {
  width: 40px;
  text-align: right;
}
.spacer {
  flex: 1;
}
.btn {
  border: 1px solid var(--border);
  background: var(--panel-2);
  color: var(--text);
  padding: 6px 12px;
  border-radius: 6px;
}
.btn.primary {
  background: var(--accent);
  border-color: var(--accent);
  color: #fff;
}

.hint {
  font-size: 12px;
  color: var(--text-muted);
  margin: 8px 0 12px;
}

.empty {
  color: var(--text-muted);
  font-size: 13px;
}

.grid {
  display: grid;
  gap: 14px;
}
.cell {
  display: flex;
  flex-direction: column;
  gap: 4px;
  cursor: pointer;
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
}
.thumb img {
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
}
.thumb-state {
  color: var(--text-muted);
}
.check {
  position: absolute;
  top: 6px;
  left: 6px;
  width: 18px;
  height: 18px;
  cursor: pointer;
}
.caption {
  font-size: 12px;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.score {
  font-size: 11px;
  color: var(--text-muted);
}
</style>
