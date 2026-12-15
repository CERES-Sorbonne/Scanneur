import { invoke } from "@tauri-apps/api/core";
import { reactive } from "vue";
import { DETECT_PRESETS } from "./types";
import type { Corners, DetectOpts, ImageItem } from "./types";

// Every image operation runs natively in Rust on its blocking thread pool; this
// bounds how many we keep in flight at once.
export const CONCURRENCY = Math.min(
  8,
  Math.max(2, navigator.hardwareConcurrency || 2),
);

export interface ModelInfo {
  path: string;
  name: string;
  task: string;
  classes: string[];
  size: number;
}

// Automatic cropping used when an image has no zones yet: the classic preset
// cascade, or a YOLO model (best box only, or every box with `multi`).
// `folderMulti` overrides `multi` per subfolder (relative path, "" for root).
export const crop = reactive<{
  model: string | null;
  multi: boolean;
  folderMulti: Record<string, boolean>;
  models: ModelInfo[];
}>({ model: null, multi: false, folderMulti: {}, models: [] });

export function multiFor(folder: string): boolean {
  return crop.folderMulti[folder] ?? crop.multi;
}

type Quad = [[number, number], [number, number], [number, number], [number, number]];

export type DetectSpec =
  | { kind: "presets"; list: DetectOpts[] }
  | { kind: "yolo"; model: string; multi: boolean };

export function autoSpec(folder: string): DetectSpec {
  if (crop.model) return { kind: "yolo", model: crop.model, multi: multiFor(folder) };
  return {
    kind: "presets",
    list: DETECT_PRESETS.filter((p) => !p.manualOnly).map((p) => p.opts),
  };
}

export function presetSpec(index: number | "yolo", folder: string): DetectSpec {
  if (index === "yolo") {
    if (!crop.model) throw new Error("aucun modele YOLO selectionne");
    return { kind: "yolo", model: crop.model, multi: multiFor(folder) };
  }
  return { kind: "presets", list: [DETECT_PRESETS[index].opts] };
}

function toQuad(c: Corners): Quad {
  return c.map((p) => [p.x, p.y]) as Quad;
}

function toCorners(q: Quad): Corners {
  return q.map(([x, y]) => ({ x, y })) as Corners;
}

function plainParams(item: ImageItem) {
  const { binarize, brightness, contrast, bw, uniform } = item.params;
  return { binarize, brightness, contrast, bw, uniform: uniform ?? "none" };
}

export async function blurItem(item: ImageItem): Promise<number> {
  return await invoke<number>("blur_score", { path: item.path });
}

// Zones found by `spec` (empty when nothing was found).
export async function detectItem(
  item: ImageItem,
  spec: DetectSpec,
): Promise<Corners[]> {
  const zones = await invoke<Quad[]>("detect_zones", { path: item.path, spec });
  return zones.map(toCorners);
}

// Renders one zone of the processed image into the cache and returns its path.
// Without zones they are detected first (automatic crop settings) and stored on
// the item, using the settings of its subfolder `folder`.
export async function processItem(item: ImageItem, folder: string, zone = 0): Promise<string> {
  const res = await invoke<{ path: string; zones: Quad[] | null }>(
    "process_image",
    {
      path: item.path,
      zones: item.zones ? item.zones.map(toQuad) : null,
      zone,
      params: plainParams(item),
      detect: item.zones ? null : autoSpec(folder),
    },
  );
  if (!item.zones && res.zones) item.zones = res.zones.map(toCorners);
  return res.path;
}

// Live editing render of one zone as an object URL, outside the cache (caller
// revokes it).
export async function processPreview(item: ImageItem, zone = 0): Promise<string> {
  const z = item.zones?.[zone];
  const buf = await invoke<ArrayBuffer>("preview_image", {
    path: item.path,
    corners: z ? toQuad(z) : null,
    params: plainParams(item),
  });
  return URL.createObjectURL(new Blob([buf], { type: "image/jpeg" }));
}

// Working image path plus the original dimensions, for sources the WebView
// cannot display itself (TIFF).
export async function workImage(
  path: string,
): Promise<{ path: string; width: number; height: number }> {
  return await invoke("work_image", { path });
}

// Full-resolution export of every zone (one decode), to `outPaths[i]`.
export async function exportImageToFiles(
  item: ImageItem,
  outPaths: string[],
): Promise<void> {
  await invoke("export_image", {
    path: item.path,
    targets: outPaths.map((outPath, i) => ({
      zone: item.zones?.[i] ? toQuad(item.zones[i]) : null,
      outPath,
    })),
    params: plainParams(item),
  });
}

export async function listModels(): Promise<void> {
  crop.models = await invoke<ModelInfo[]>("list_models");
  if (crop.model && !crop.models.some((m) => m.path === crop.model)) {
    crop.model = null;
  }
}

// Models published in the GitHub releases, offered in the crop menu and
// downloaded on first use.
export interface RemoteModel {
  file: string;
  label: string;
  url: string;
  sizeMb: number;
}

export const REMOTE_MODELS: RemoteModel[] = [
  {
    file: "recadrage-strict-v2.onnx",
    label: "Photos seules (strict)",
    url: "https://github.com/CERES-Sorbonne/Scanneur/releases/download/models-v1/recadrage-strict-v2.onnx",
    sizeMb: 36,
  },
];

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

export async function downloadModel(m: RemoteModel): Promise<ModelInfo> {
  const info = await invoke<ModelInfo>("download_model", { url: m.url, file: m.file });
  await listModels();
  return info;
}

export async function importModel(src: string): Promise<ModelInfo> {
  const info = await invoke<ModelInfo>("import_model", { src });
  await listModels();
  return info;
}

export async function removeModel(path: string): Promise<void> {
  await invoke("remove_model", { path });
  await listModels();
}

// Runs `fn` over items with bounded concurrency so we never read the whole
// folder into memory at once. Once `stop` returns true no new item starts.
export async function mapLimit<T>(
  items: T[],
  limit: number,
  fn: (item: T) => Promise<void>,
  stop?: () => boolean,
): Promise<void> {
  let next = 0;
  async function worker() {
    while (next < items.length && !stop?.()) {
      await fn(items[next++]);
    }
  }
  await Promise.all(
    Array.from({ length: Math.min(limit, items.length) }, worker),
  );
}
