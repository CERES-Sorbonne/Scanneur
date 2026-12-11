import { convertFileSrc, invoke } from "@tauri-apps/api/core";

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

// Cached grid thumbnail, generated natively on a miss (keyed by path, mtime
// and size on the Rust side).
export async function ensureThumbnail(path: string): Promise<string> {
  return await invoke<string>("thumbnail", { path });
}

export function thumbUrl(path: string): string {
  return convertFileSrc(path);
}
