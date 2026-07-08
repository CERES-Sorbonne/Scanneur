import { appCacheDir, join } from "@tauri-apps/api/path";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { exists, mkdir, writeFile } from "@tauri-apps/plugin-fs";

const THUMB_MAX = 400;

let cacheDirPromise: Promise<string> | null = null;

async function thumbDir(): Promise<string> {
  if (!cacheDirPromise) {
    cacheDirPromise = (async () => {
      const dir = await join(await appCacheDir(), "thumbnails");
      if (!(await exists(dir))) await mkdir(dir, { recursive: true });
      return dir;
    })();
  }
  return cacheDirPromise;
}

// Bumped whenever the rendering pipeline changes in a way that makes already
// cached images wrong. v2: EXIF orientation is now applied at decode time.
const CACHE_VERSION = 2;

// Stable cache key from arbitrary parts (path, mtime, params...). Editing the
// source or its params changes the key, invalidating the cached image.
export function hashKey(...parts: unknown[]): string {
  const s = [CACHE_VERSION, ...parts].join(":");
  let h = 0;
  for (let i = 0; i < s.length; i++) {
    h = (Math.imul(31, h) + s.charCodeAt(i)) | 0;
  }
  return (h >>> 0).toString(36);
}

export async function cachedImage(key: string): Promise<string | null> {
  const file = await join(await thumbDir(), `${key}.jpg`);
  return (await exists(file)) ? file : null;
}

export async function writeCachedImage(
  key: string,
  blob: Blob,
): Promise<string> {
  const file = await join(await thumbDir(), `${key}.jpg`);
  await writeFile(file, new Uint8Array(await blob.arrayBuffer()));
  return file;
}

export async function readFileBytes(path: string): Promise<ArrayBuffer> {
  return await invoke<ArrayBuffer>("read_file_bytes", { path });
}

export async function writeFileBytes(
  path: string,
  bytes: ArrayBuffer,
): Promise<void> {
  await invoke("write_file_bytes", { path, contents: new Uint8Array(bytes) });
}

export async function copyFile(src: string, dst: string): Promise<void> {
  await invoke("copy_file", { src, dst });
}

// Reads the source bytes through Rust then downscales to a jpeg blob fit for the
// grid. Blob URL stays same-origin so the canvas is not tainted.
async function makeThumbBlob(srcPath: string): Promise<Blob> {
  const buf = await readFileBytes(srcPath);
  // from-image explicitly: the default differs across WebView engines, and the
  // thumbnail must match the EXIF-oriented pixels the Rust decoder produces.
  const bmp = await createImageBitmap(new Blob([buf]), {
    imageOrientation: "from-image",
  });
  const scale = Math.min(1, THUMB_MAX / Math.max(bmp.width, bmp.height));
  const w = Math.round(bmp.width * scale);
  const h = Math.round(bmp.height * scale);
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d")!;
  ctx.drawImage(bmp, 0, 0, w, h);
  bmp.close();
  return await new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (b) => (b ? resolve(b) : reject(new Error("toBlob failed"))),
      "image/jpeg",
      0.85,
    ),
  );
}

// Returns the cache path of the original thumbnail, generating it on miss.
export async function ensureThumbnail(
  path: string,
  mtime: number,
): Promise<string> {
  const key = hashKey(path, mtime);
  const cached = await cachedImage(key);
  if (cached) return cached;
  return await writeCachedImage(key, await makeThumbBlob(path));
}

export function thumbUrl(path: string): string {
  return convertFileSrc(path);
}
