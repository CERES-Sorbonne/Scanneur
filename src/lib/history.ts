import type { Corners, ImageItem } from "./types";

interface ZoneState {
  item: ImageItem;
  zones: Corners[] | null;
  presetIndex: ImageItem["presetIndex"];
}

// One entry holds the state of every image touched by a single action (one
// image for a detail edit, a whole folder for a bulk preset).
type Entry = ZoneState[];

const LIMIT = 200;
const undoStack: Entry[] = [];
const redoStack: Entry[] = [];

const copyZones = (z: Corners[] | null) =>
  z ? z.map((c) => c.map((p) => ({ x: p.x, y: p.y })) as Corners) : null;

export function captureZones(items: ImageItem[]): Entry {
  return items.map((item) => ({
    item,
    zones: copyZones(item.zones),
    presetIndex: item.presetIndex,
  }));
}

const same = (s: ZoneState) =>
  s.presetIndex === s.item.presetIndex &&
  JSON.stringify(s.zones) === JSON.stringify(s.item.zones);

// Pushes the state captured before an action, keeping only images it changed.
export function recordZones(before: Entry): void {
  const changed = before.filter((s) => !same(s));
  if (!changed.length) return;
  undoStack.push(changed);
  if (undoStack.length > LIMIT) undoStack.shift();
  redoStack.length = 0;
}

function swap(from: Entry[], to: Entry[]): ImageItem[] {
  const entry = from.pop();
  if (!entry) return [];
  to.push(captureZones(entry.map((s) => s.item)));
  for (const s of entry) {
    s.item.zones = copyZones(s.zones);
    s.item.presetIndex = s.presetIndex;
  }
  return entry.map((s) => s.item);
}

export const undoZones = () => swap(undoStack, redoStack);
export const redoZones = () => swap(redoStack, undoStack);

export function clearHistory(): void {
  undoStack.length = 0;
  redoStack.length = 0;
}
