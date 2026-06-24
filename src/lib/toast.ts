import { reactive } from "vue";

// Transient error notifications shown as a stack of toasts in the UI. Kept tiny:
// a reactive list plus push/dismiss; the component renders and styles it.
export interface Toast {
  id: number;
  message: string;
}

export const toasts = reactive<Toast[]>([]);

let seq = 0;

// Surfaces an error to the user. Auto-dismisses after a few seconds; the same
// message can stack if it happens repeatedly (e.g. one per failed file).
export function pushError(message: string): void {
  const id = ++seq;
  toasts.push({ id, message });
  setTimeout(() => dismissToast(id), 8000);
}

export function dismissToast(id: number): void {
  const i = toasts.findIndex((t) => t.id === id);
  if (i >= 0) toasts.splice(i, 1);
}
