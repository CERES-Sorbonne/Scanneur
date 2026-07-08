export type ImageStatus = "pending" | "processing" | "done" | "error";

export interface Point {
  x: number;
  y: number;
}

export interface ProcessParams {
  binarize: number;
  brightness: number;
  contrast: number;
  bw: boolean;
}

// Tunables for the document contour detection, from strict to permissive.
export interface DetectOpts {
  cannyLow: number;
  cannyHigh: number;
  dilateIter: number;
  minAreaFrac: number;
  approxEps: number;
  allowMinAreaRect: boolean;
  forceMinAreaRect: boolean;
  // "edges" (default): Canny contour detection. "foreground": saturation
  // segmentation, for colored paper on a white background (ignores the white
  // margins and the ruler strip, which have near-zero saturation).
  method?: "edges" | "foreground";
}

export interface DetectPreset {
  name: string;
  opts: DetectOpts;
}

export const DETECT_PRESETS: DetectPreset[] = [
  {
    name: "Document (couleur)",
    opts: {
      cannyLow: 0,
      cannyHigh: 0,
      dilateIter: 0,
      minAreaFrac: 0.25,
      approxEps: 0.02,
      allowMinAreaRect: true,
      forceMinAreaRect: false,
      method: "foreground",
    },
  },
  {
    name: "Stricte",
    opts: {
      cannyLow: 75,
      cannyHigh: 200,
      dilateIter: 1,
      minAreaFrac: 0.35,
      approxEps: 0.02,
      allowMinAreaRect: false,
      forceMinAreaRect: false,
    },
  },
  {
    name: "Standard",
    opts: {
      cannyLow: 50,
      cannyHigh: 150,
      dilateIter: 2,
      minAreaFrac: 0.2,
      approxEps: 0.02,
      allowMinAreaRect: true,
      forceMinAreaRect: false,
    },
  },
  {
    name: "Permissive",
    opts: {
      cannyLow: 30,
      cannyHigh: 100,
      dilateIter: 3,
      minAreaFrac: 0.1,
      approxEps: 0.04,
      allowMinAreaRect: true,
      forceMinAreaRect: false,
    },
  },
  {
    name: "Rectangle",
    opts: {
      cannyLow: 50,
      cannyHigh: 150,
      dilateIter: 2,
      minAreaFrac: 0.1,
      approxEps: 0.02,
      allowMinAreaRect: true,
      forceMinAreaRect: true,
    },
  },
];

// Detection preset used for the automatic first pass on import.
export const DEFAULT_PRESET_INDEX = 1;

export interface ImageItem {
  id: string;
  path: string;
  filename: string;
  mtime: number;
  thumbOriginalPath?: string;
  thumbProcessedPath?: string;
  blurScore: number;
  isBlurry: boolean;
  ignored: boolean;
  corners: [Point, Point, Point, Point] | null;
  // Index into DETECT_PRESETS of the preset that produced the current corners,
  // or null when they were set manually, reset, or auto-detected. Drives the
  // highlighted preset button in the detail view.
  presetIndex: number | null;
  params: ProcessParams;
  status: ImageStatus;
}
