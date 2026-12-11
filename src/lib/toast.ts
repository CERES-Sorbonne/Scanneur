import { reactive } from "vue";

// Notifications shown as a stack of toasts. Errors of the same kind are
// grouped into one toast listing the files, so a batch where many images fail
// does not flood the screen.
export interface Toast {
  id: number;
  level: "error" | "success";
  kind: string;
  reason: string;
  files: string[];
}

export const toasts = reactive<Toast[]>([]);

let seq = 0;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

export function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return typeof e === "string" ? e : String(e);
}

function arm(id: number, ms = 10000): void {
  clearTimeout(timers.get(id));
  timers.set(id, setTimeout(() => dismissToast(id), ms));
}

// `kind` is the user-facing title ("Traitement impossible"); `file` is added to
// the toast's list when given, `e` provides the reason shown under it.
export function reportError(kind: string, e?: unknown, file?: string): void {
  const reason = e === undefined ? "" : errorText(e);
  const existing = toasts.find((t) => t.level === "error" && t.kind === kind);
  if (existing) {
    if (file && !existing.files.includes(file)) existing.files.push(file);
    if (reason) existing.reason = reason;
    arm(existing.id);
    return;
  }
  const id = ++seq;
  toasts.push({ id, level: "error", kind, reason, files: file ? [file] : [] });
  arm(id);
}

// Short-lived confirmation; a repeat of the same message refreshes the toast.
export function pushSuccess(kind: string, reason = ""): void {
  const existing = toasts.find((t) => t.level === "success" && t.kind === kind);
  if (existing) {
    existing.reason = reason;
    arm(existing.id, 3000);
    return;
  }
  const id = ++seq;
  toasts.push({ id, level: "success", kind, reason, files: [] });
  arm(id, 3000);
}

export function pushError(message: string): void {
  reportError(message);
}

export function dismissToast(id: number): void {
  clearTimeout(timers.get(id));
  timers.delete(id);
  const i = toasts.findIndex((t) => t.id === id);
  if (i >= 0) toasts.splice(i, 1);
}
