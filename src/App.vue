<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { open, save } from "@tauri-apps/plugin-dialog";
import { loadCv } from "./lib/cv";
import { gallery, loadFolder, processAll, blurryCount, detectBlur, exportAll, toProcessCount, openTriage, saveProject, openProject } from "./lib/store";
import GalleryGrid from "./components/GalleryGrid.vue";
import BlurTriage from "./components/BlurTriage.vue";
import DetailView from "./components/DetailView.vue";
import Toast from "./components/Toast.vue";
import { pushError } from "./lib/toast";

const cvReady = ref(false);

// The single running long task, for the progress bar under the toolbar.
const progress = computed(() => {
  if (gallery.analyzing)
    return { label: "Analyse du flou", done: gallery.analyzeDone, total: gallery.analyzeTotal };
  if (gallery.processing)
    return { label: "Traitement", done: gallery.processDone, total: gallery.processTotal };
  if (gallery.exporting)
    return { label: "Export", done: gallery.exportDone, total: gallery.exportTotal };
  if (gallery.applying)
    return { label: "Application du preset", done: gallery.applyDone, total: gallery.applyTotal };
  return null;
});
const progressPct = computed(() =>
  progress.value && progress.value.total
    ? Math.round((progress.value.done / progress.value.total) * 100)
    : 0,
);

onMounted(async () => {
  await loadCv();
  cvReady.value = true;
});

async function openFolder() {
  try {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") await loadFolder(selected);
  } catch (e) {
    pushError("Impossible d'ouvrir le dossier");
    console.error("open folder failed", e);
  }
}

const showExportDialog = ref(false);
const showNoBlurDialog = ref(false);

async function runDetectBlur() {
  await detectBlur();
  if (blurryCount() === 0) showNoBlurDialog.value = true;
}

async function exportWith(fullRes: boolean) {
  showExportDialog.value = false;
  try {
    const dir = await open({ directory: true, multiple: false });
    if (typeof dir === "string") await exportAll(dir, fullRes);
  } catch (e) {
    pushError("Echec de l'export");
    console.error("export failed", e);
  }
}

const PROJECT_FILTER = [{ name: "Projet Scanneur", extensions: ["scanproj"] }];

async function saveProjectFile() {
  try {
    const path = await save({ filters: PROJECT_FILTER, defaultPath: "projet.scanproj" });
    if (path) await saveProject(path);
  } catch (e) {
    pushError("Impossible de sauvegarder le projet");
    console.error("save project failed", e);
  }
}

async function openProjectFile() {
  try {
    const selected = await open({ multiple: false, filters: PROJECT_FILTER });
    if (typeof selected === "string") await openProject(selected);
  } catch (e) {
    pushError("Impossible d'ouvrir le projet");
    console.error("open project failed", e);
  }
}

</script>

<template>
  <div class="app">
    <header class="toolbar">
      <span class="brand">Scanneur</span>
      <button class="btn" @click="openFolder">Ouvrir un dossier</button>
      <button
        class="btn icon-btn"
        @click="openProjectFile"
        title="Ouvrir un projet"
      >
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="M3 7a2 2 0 0 1 2-2h4l2 2h6a2 2 0 0 1 2 2v1H3z" />
          <path d="M3 10h17l-2 8a2 2 0 0 1-2 1H5a2 2 0 0 1-2-2z" />
        </svg>
      </button>
      <button
        class="btn icon-btn"
        @click="saveProjectFile"
        :disabled="gallery.items.length === 0"
        title="Sauvegarder le projet"
      >
        <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="M5 3h11l3 3v15a0 0 0 0 1 0 0H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z" />
          <path d="M8 3v5h7V3" />
          <rect x="8" y="13" width="8" height="6" />
        </svg>
      </button>
      <button
        v-if="gallery.view === 'grid' && gallery.items.length > 0"
        class="btn"
        :disabled="gallery.analyzing"
        @click="blurryCount() > 0 ? openTriage() : runDetectBlur()"
      >
        {{ blurryCount() > 0 ? `Images floues (${blurryCount()})` : "Detecter les images floues" }}
      </button>
      <button
        class="btn"
        @click="processAll"
        :disabled="gallery.items.length === 0 || gallery.analyzing || gallery.processing || gallery.view === 'triage'"
      >
        {{ gallery.processing ? "Traitement..." : `Traiter ${toProcessCount()} images` }}
      </button>
      <div class="spacer"></div>
      <span class="cv-status" :class="{ ready: cvReady }">
        {{ cvReady ? "OpenCV pret" : "Chargement OpenCV..." }}
      </span>
      <button
        class="btn primary"
        @click="showExportDialog = true"
        :disabled="!gallery.processed || gallery.analyzing || gallery.processing || gallery.exporting"
        :title="!gallery.processed ? 'Lancez d\'abord un traitement' : ''"
      >
        {{ gallery.exporting ? "Export..." : "Exporter" }}
      </button>
    </header>

    <div v-if="progress" class="progressbar">
      <div class="progressbar-fill" :style="{ width: progressPct + '%' }"></div>
      <span class="progressbar-label">
        {{ progress.label }} {{ progress.done }}/{{ progress.total }} ({{ progressPct }}%)
      </span>
    </div>

    <div class="body">
      <DetailView v-if="gallery.activeId" />
      <main v-else class="grid-area">
        <div v-if="gallery.items.length === 0" class="empty-grid">
          {{ gallery.folder ? "Aucune image trouvee" : "Ouvrez un dossier pour commencer" }}
        </div>
        <BlurTriage v-else-if="gallery.view === 'triage'" />
        <GalleryGrid v-else />
      </main>
    </div>

    <div v-if="showExportDialog" class="modal-overlay" @click.self="showExportDialog = false">
      <div class="modal">
        <h2 class="modal-title">Qualite d'export</h2>
        <p class="modal-text">
          Choisissez la qualite des images exportees.
        </p>
        <div class="modal-actions">
          <button class="btn" @click="exportWith(false)">
            Qualite de travail
            <span class="modal-hint">rapide</span>
          </button>
          <button class="btn primary" @click="exportWith(true)">
            Pleine resolution
            <span class="modal-hint">plus lent</span>
          </button>
        </div>
        <button class="modal-cancel" @click="showExportDialog = false">Annuler</button>
      </div>
    </div>

    <div v-if="showNoBlurDialog" class="modal-overlay" @click.self="showNoBlurDialog = false">
      <div class="modal">
        <h2 class="modal-title">Analyse du flou</h2>
        <p class="modal-text">
          Aucune image floue trouvee.
        </p>
        <div class="modal-actions">
          <button class="btn primary" @click="showNoBlurDialog = false">OK</button>
        </div>
      </div>
    </div>

    <Toast />
  </div>
</template>

<style scoped>
.app {
  display: flex;
  flex-direction: column;
  height: 100vh;
}

.toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px;
  background: var(--panel);
  border-bottom: 1px solid var(--border);
}

.brand {
  font-weight: 600;
  margin-right: 6px;
}

.spacer {
  flex: 1;
}

.cv-status {
  font-size: 12px;
  color: var(--text-muted);
}
.cv-status.ready {
  color: #1a7f37;
}

.progressbar {
  position: relative;
  height: 20px;
  background: var(--panel-2);
  border-bottom: 1px solid var(--border);
  overflow: hidden;
}
.progressbar-fill {
  height: 100%;
  background: var(--accent);
  transition: width 0.2s ease;
}
.progressbar-label {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 11px;
  color: var(--text);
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
.btn.primary {
  background: var(--accent);
  border-color: var(--accent);
  color: #fff;
}
.btn.primary:hover:not(:disabled) {
  background: var(--accent-hover);
}
.btn:disabled {
  opacity: 0.5;
  cursor: default;
}
.icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 6px 8px;
}

.modal-overlay {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.4);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 900;
}
.modal {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 20px;
  width: 360px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.25);
}
.modal-title {
  margin: 0 0 8px;
  font-size: 15px;
}
.modal-text {
  margin: 0 0 16px;
  font-size: 13px;
  color: var(--text-muted);
}
.modal-actions {
  display: flex;
  gap: 10px;
}
.modal-actions .btn {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  padding: 10px;
}
.modal-hint {
  font-size: 11px;
  opacity: 0.8;
}
.modal-cancel {
  margin-top: 12px;
  width: 100%;
  border: none;
  background: transparent;
  color: var(--text-muted);
  font-size: 12px;
  cursor: pointer;
  padding: 4px;
}

.body {
  flex: 1;
  display: flex;
  min-height: 0;
}

.empty-grid {
  color: var(--text-muted);
  font-size: 13px;
}

.grid-area {
  flex: 1;
  min-height: 0;
  display: flex;
}
.empty-grid {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
}
</style>
