<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { open, save } from "@tauri-apps/plugin-dialog";
import { gallery, keptItems, loadFolder, processAll, blurryCount, detectBlur, exportAll, toProcessCount, openTriage, saveProject, openProject, setUniformAll, reviewStats, refreshProcessed, stopTask } from "./lib/store";
import { redoZones, undoZones } from "./lib/history";
import type { Uniform } from "./lib/types";
import {
  crop,
  downloadModel,
  fileName,
  importModel,
  listModels,
  removeModel,
  REMOTE_MODELS,
} from "./lib/processing";
import GalleryGrid from "./components/GalleryGrid.vue";
import BlurTriage from "./components/BlurTriage.vue";
import DetailView from "./components/DetailView.vue";
import Toast from "./components/Toast.vue";
import { pushError, pushSuccess, reportError } from "./lib/toast";

onMounted(() => {
  listModels().catch((e) => reportError("Lecture des modeles YOLO impossible", e));
  window.addEventListener("keydown", onSaveKey);
  window.addEventListener("keydown", onUndoKey);
});
onUnmounted(() => {
  window.removeEventListener("keydown", onSaveKey);
  window.removeEventListener("keydown", onUndoKey);
});

const busy = computed(
  () => gallery.analyzing || gallery.processing || gallery.exporting || gallery.applying,
);

// Mode shared by every kept image, or "mixed" when they differ.
const uniformMode = computed(() => {
  const modes = new Set(keptItems.value.map((i) => i.params.uniform ?? "none"));
  return modes.size === 1 ? [...modes][0] : "mixed";
});

async function onUniformChange(e: Event) {
  const select = e.target as HTMLSelectElement;
  const mode = select.value as Uniform;
  select.value = uniformMode.value;
  await setUniformAll(mode);
}

const IMPORT = "__import";
const DOWNLOAD = "__download:";

// Catalog models not installed yet, offered for download in the menu.
const remoteModels = computed(() =>
  REMOTE_MODELS.filter((r) => !crop.models.some((m) => fileName(m.path) === r.file)),
);
function modelLabel(path: string, name: string): string {
  return REMOTE_MODELS.find((r) => r.file === fileName(path))?.label ?? name;
}
const downloading = ref(false);

// Picking a model only changes the automatic crop of images that have no zones
// yet; the detail view applies it to the current image and to the others.
async function onCropChange(e: Event) {
  const select = e.target as HTMLSelectElement;
  const value = select.value;
  if (value.startsWith(DOWNLOAD)) {
    const remote = REMOTE_MODELS.find((r) => r.file === value.slice(DOWNLOAD.length));
    select.value = crop.model ?? "";
    if (!remote) return;
    downloading.value = true;
    try {
      crop.model = (await downloadModel(remote)).path;
      pushSuccess(`Modele "${remote.label}" telecharge`);
    } catch (err) {
      reportError("Telechargement du modele impossible", err);
    } finally {
      downloading.value = false;
    }
  } else if (value === IMPORT) {
    try {
      const src = await open({
        multiple: false,
        filters: [{ name: "Modele YOLO", extensions: ["onnx", "pt"] }],
      });
      if (typeof src === "string") crop.model = (await importModel(src)).path;
    } catch (err) {
      reportError("Import du modele impossible", err);
    }
  } else {
    crop.model = value || null;
  }
  select.value = crop.model ?? "";
}

async function dropModel() {
  if (!crop.model) return;
  try {
    await removeModel(crop.model);
    crop.model = null;
  } catch (e) {
    reportError("Suppression du modele impossible", e);
  }
}

// The single running long task, for the progress bar under the toolbar.
const progress = computed(() => {
  if (gallery.analyzing)
    return { label: "Analyse du flou", done: gallery.analyzeDone, total: gallery.analyzeTotal };
  if (gallery.processing)
    return { label: gallery.processLabel, done: gallery.processDone, total: gallery.processTotal };
  if (gallery.exporting)
    return { label: "Export", done: gallery.exportDone, total: gallery.exportTotal };
  if (gallery.applying)
    return { label: gallery.applyLabel, done: gallery.applyDone, total: gallery.applyTotal };
  return null;
});
// Green: opened individually; orange: only cropped by a preset.
const review = computed(() => {
  const { viewed, cropped, total } = reviewStats.value;
  const pct = (n: number) => (total ? (n / total) * 100 : 0);
  return { viewed: pct(viewed), cropped: pct(cropped) };
});

const progressPct = computed(() =>
  progress.value && progress.value.total
    ? Math.round((progress.value.done / progress.value.total) * 100)
    : 0,
);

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
const exportBoxes = ref(false);
const showNoBlurDialog = ref(false);

async function runDetectBlur() {
  await detectBlur();
  if (blurryCount() === 0) showNoBlurDialog.value = true;
}

async function exportWith(fullRes: boolean) {
  showExportDialog.value = false;
  try {
    const dir = await open({ directory: true, multiple: false });
    if (typeof dir === "string") await exportAll(dir, fullRes, exportBoxes.value);
  } catch (e) {
    pushError("Echec de l'export");
    console.error("export failed", e);
  }
}

const PROJECT_FILTER = [{ name: "Projet Cropy", extensions: ["cropy", "scanproj"] }];

// Without `saveAs`, overwrites the current project file when there is one.
async function saveProjectFile(saveAs = true) {
  if (gallery.items.length === 0) return;
  try {
    const path =
      !saveAs && gallery.projectPath
        ? gallery.projectPath
        : await save({
            filters: PROJECT_FILTER,
            defaultPath: gallery.projectPath ?? "projet.cropy",
          });
    if (!path) return;
    await saveProject(path);
    pushSuccess("Projet sauvegarde", path.split(/[\\/]/).pop());
  } catch (e) {
    pushError("Impossible de sauvegarder le projet");
    console.error("save project failed", e);
  }
}

// Ctrl+S saves in place, Ctrl+Shift+S always asks for a file.
function onSaveKey(e: KeyboardEvent) {
  if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "s") return;
  e.preventDefault();
  if (!e.repeat) saveProjectFile(e.shiftKey);
}

// Ctrl+Z / Ctrl+Shift+Z (or Ctrl+Y) on crop frames. In the detail view, undoing
// an edit of another image opens that image so the change is visible.
function onUndoKey(e: KeyboardEvent) {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
  const key = e.key.toLowerCase();
  const redo = key === "y" || (key === "z" && e.shiftKey);
  if (key !== "z" && !redo) return;
  const t = e.target as HTMLElement | null;
  if (t?.closest("textarea, input:not([type=range]):not([type=checkbox])")) return;
  e.preventDefault();
  if (gallery.applying) return;
  const items = redo ? redoZones() : undoZones();
  if (gallery.activeId && items.length === 1 && items[0].id !== gallery.activeId) {
    gallery.activeId = items[0].id;
  }
  for (const it of items) if (it.id !== gallery.activeId) void refreshProcessed(it);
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
      <span class="brand">Cropy</span>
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
        @click="saveProjectFile()"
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
        @click="processAll()"
        :disabled="gallery.items.length === 0 || gallery.analyzing || gallery.processing || gallery.view === 'triage'"
      >
        {{ gallery.processing ? "Traitement..." : `Traiter ${toProcessCount()} images` }}
      </button>
      <label class="crop" title="Recadrage automatique des images qui n'ont pas encore de zone">
        Recadrage
        <select :value="crop.model ?? ''" :disabled="busy || downloading" @change="onCropChange">
          <option v-if="downloading" :value="crop.model ?? ''">Telechargement...</option>
          <option value="">Classique</option>
          <option v-for="m in crop.models" :key="m.path" :value="m.path">
            YOLO : {{ modelLabel(m.path, m.name) }}
          </option>
          <option v-for="r in remoteModels" :key="r.file" :value="DOWNLOAD + r.file">
            YOLO : {{ r.label }} (a telecharger, {{ r.sizeMb }} Mo)
          </option>
          <option :value="IMPORT">Importer un modele YOLO (.onnx)...</option>
        </select>
      </label>
      <label v-if="crop.model" class="crop" title="Garder toutes les detections (planches de photos). Reglage par defaut, modifiable par dossier dans la galerie">
        <input type="checkbox" v-model="crop.multi" :disabled="busy" />
        Plusieurs zones
      </label>
      <button
        v-if="crop.model"
        class="btn icon-btn"
        title="Retirer ce modele de la liste"
        :disabled="busy"
        @click="dropModel"
      >
        &times;
      </button>
      <label
        class="crop"
        title="Normalise le papier et l'encre image par image. Couleur : papier ramene a un gris neutre, encre gardee. N&B : pour un corpus melant couleur et noir et blanc."
      >
        Uniformiser
        <select
          :value="uniformMode"
          :disabled="keptItems.length === 0 || busy || gallery.view === 'triage'"
          @change="onUniformChange"
        >
          <option value="none">Non</option>
          <option value="color">Couleur</option>
          <option value="gray">N&amp;B</option>
          <option v-if="uniformMode === 'mixed'" value="mixed" disabled>Mixte</option>
        </select>
      </label>
      <div class="spacer"></div>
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
      <button
        class="progressbar-stop"
        :disabled="gallery.stopping"
        title="Arreter apres les images en cours"
        @click="stopTask"
      >
        {{ gallery.stopping ? "Arret..." : "Arreter" }}
      </button>
    </div>

    <div v-if="keptItems.length > 0" class="reviewbar">
      <div
        v-if="review.viewed > 0"
        class="reviewbar-seg viewed"
        :style="{ width: review.viewed + '%' }"
        :title="`Vues individuellement : ${reviewStats.viewed}/${reviewStats.total}`"
      >
        {{ Math.round(review.viewed) }}%
      </div>
      <div
        v-if="review.cropped > 0"
        class="reviewbar-seg cropped"
        :style="{ width: review.cropped + '%' }"
        :title="`Recadrees par un preset, pas encore vues : ${reviewStats.cropped}/${reviewStats.total}`"
      >
        {{ Math.round(review.cropped) }}%
      </div>
    </div>

    <div class="body">
      <DetailView v-if="gallery.activeId" />
      <main v-else class="grid-area">
        <div v-if="gallery.items.length === 0" class="empty-grid">
          {{
            gallery.loading
              ? "Lecture du dossier..."
              : gallery.folder
                ? "Aucune image trouvee"
                : "Ouvrez un dossier pour commencer"
          }}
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
        <label class="modal-option" title="Ecrit recadrages.json dans le dossier d'export : coins et rectangle englobant de chaque zone, en pixels de l'image originale">
          <input type="checkbox" v-model="exportBoxes" />
          Exporter aussi les zones de recadrage (JSON)
        </label>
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

.crop {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  color: var(--text-muted);
}
.crop select {
  font: inherit;
  max-width: 220px;
}
.spacer {
  flex: 1;
}


.reviewbar {
  display: flex;
  height: 16px;
  background: var(--panel-2);
  border-bottom: 1px solid var(--border);
  overflow: hidden;
}
.reviewbar-seg {
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  white-space: nowrap;
  font-size: 10px;
  font-weight: 600;
  color: #fff;
  transition: width 0.2s ease;
}
.reviewbar-seg.viewed {
  background: #2da44e;
}
.reviewbar-seg.cropped {
  background: #e8833a;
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
.progressbar-stop {
  position: absolute;
  right: 6px;
  top: 2px;
  bottom: 2px;
  padding: 0 8px;
  font-size: 11px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--panel);
  color: var(--text);
  cursor: pointer;
}
.progressbar-stop:hover:not(:disabled) {
  border-color: var(--accent);
}
.progressbar-stop:disabled {
  opacity: 0.6;
  cursor: default;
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
.modal-option {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 0 16px;
  font-size: 13px;
  cursor: pointer;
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
