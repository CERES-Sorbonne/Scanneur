import { invoke } from "@tauri-apps/api/core";

export interface ScannedFile {
  path: string;
  filename: string;
  mtime: number;
}

// localeCompare with options builds a new collator on every call (very slow in
// WebKit on large folders), so one is shared.
const collator = new Intl.Collator(undefined, { numeric: true });

// Recursive walk done in one native call (a per-file stat over IPC was slow on
// large folders).
export async function scanFolder(folder: string): Promise<ScannedFile[]> {
  const files = await invoke<ScannedFile[]>("scan_folder", { root: folder });
  // Sort by full path so images stay grouped by subfolder, natural order.
  files.sort((a, b) => collator.compare(a.path, b.path));
  return files;
}
