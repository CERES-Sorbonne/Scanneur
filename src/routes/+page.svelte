<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { loadCv } from "$lib/cv";

  let cvReady = $state(false);
  let folder = $state<string | null>(null);

  onMount(async () => {
    await loadCv();
    cvReady = true;
  });

  async function openFolder() {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") folder = selected;
  }
</script>

<div class="app">
  <header class="toolbar">
    <span class="brand">Scanneur</span>
    <button class="btn" onclick={openFolder}>Ouvrir un dossier</button>
    <div class="spacer"></div>
    <span class="cv-status" class:ready={cvReady}>
      {cvReady ? "OpenCV pret" : "Chargement OpenCV..."}
    </span>
    <button class="btn primary" disabled>Play</button>
  </header>

  <div class="body">
    <aside class="sidebar">
      <section class="panel-section">
        <h2>Dossiers</h2>
        {#if folder}
          <div class="folder-item selected">{folder}</div>
        {:else}
          <div class="empty">Aucun dossier ouvert</div>
        {/if}
      </section>
      <section class="panel-section">
        <h2>Proprietes</h2>
        <div class="empty">Selectionnez une image</div>
      </section>
    </aside>

    <main class="grid-area">
      <div class="empty-grid">
        {#if folder}
          Pret a importer les images de ce dossier
        {:else}
          Ouvrez un dossier pour commencer
        {/if}
      </div>
    </main>
  </div>
</div>

<style>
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

  .body {
    flex: 1;
    display: flex;
    min-height: 0;
  }

  .sidebar {
    width: 240px;
    background: var(--panel);
    border-right: 1px solid var(--border);
    overflow-y: auto;
    flex-shrink: 0;
  }

  .panel-section {
    padding: 12px;
    border-bottom: 1px solid var(--border);
  }
  .panel-section h2 {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-muted);
    margin: 0 0 8px;
  }

  .folder-item {
    padding: 6px 8px;
    border-radius: 6px;
    font-size: 13px;
    word-break: break-all;
  }
  .folder-item.selected {
    background: var(--selected);
  }

  .empty,
  .empty-grid {
    color: var(--text-muted);
    font-size: 13px;
  }

  .grid-area {
    flex: 1;
    overflow-y: auto;
    padding: 16px;
  }
  .empty-grid {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
  }
</style>
