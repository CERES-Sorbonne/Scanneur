import { readDir, stat } from "@tauri-apps/plugin-fs";
import { join } from "@tauri-apps/api/path";

const IMAGE_EXT = new Set([
  "jpg",
  "jpeg",
  "png",
  "webp",
  "bmp",
  "gif",
  "tif",
  "tiff",
]);

export interface ScannedFile {
  path: string;
  filename: string;
  mtime: number;
}

// Walks a folder and all its subfolders, collecting image files.
async function walk(dir: string, out: ScannedFile[]): Promise<void> {
  const entries = await readDir(dir);
  for (const e of entries) {
    const path = await join(dir, e.name);
    if (e.isDirectory) {
      await walk(path, out);
      continue;
    }
    if (!e.isFile) continue;
    const ext = e.name.split(".").pop()?.toLowerCase();
    if (!ext || !IMAGE_EXT.has(ext)) continue;
    let mtime = 0;
    try {
      const s = await stat(path);
      mtime = s.mtime ? s.mtime.getTime() : 0;
    } catch {
      // mtime stays 0, thumbnail cache key still works on the path
    }
    out.push({ path, filename: e.name, mtime });
  }
}

export async function scanFolder(folder: string): Promise<ScannedFile[]> {
  const files: ScannedFile[] = [];
  await walk(folder, files);
  // Sort by full path so images stay grouped by subfolder, natural order.
  files.sort((a, b) =>
    a.path.localeCompare(b.path, undefined, { numeric: true }),
  );
  return files;
}
