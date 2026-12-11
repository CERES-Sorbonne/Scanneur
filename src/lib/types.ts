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
  // Per-image uniformization so a batch comes out homogeneous: paper-anchored
  // levels, in greyscale (mixed colour / greyscale corpus) or in colour with
  // the paper neutralized.
  uniform: Uniform;
}

export type Uniform = "none" | "gray" | "color";

export type Corners = [Point, Point, Point, Point];

// Tunables for the crop detection.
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
  // margins and the ruler strip, which have near-zero saturation). "multi":
  // every photo of a contact sheet or album page, one zone each. "photo": the
  // print itself among nested frames (mount, mat, print), ignoring colour
  // charts and annotations; full image when no frame stands out. "photos":
  // the same, but every separate print, stereo views split.
  method?: "edges" | "foreground" | "multi" | "photo" | "photos";
}

export interface DetectPreset {
  name: string;
  opts: DetectOpts;
  // Left out of the automatic cascade run at import.
  manualOnly?: boolean;
}

// Order sets the button order. Only "Photo sur carton" runs at import: it
// always returns a zone (the full image when no frame stands out), so any
// preset after it in the cascade would never run.
export const DETECT_PRESETS: DetectPreset[] = [
  {
    name: "Photo sur carton",
    opts: {
      cannyLow: 0,
      cannyHigh: 0,
      dilateIter: 0,
      minAreaFrac: 0.03,
      approxEps: 0.02,
      allowMinAreaRect: true,
      forceMinAreaRect: false,
      method: "photo",
    },
  },
  {
    name: "Vues stereo / photos separees",
    manualOnly: true,
    opts: {
      cannyLow: 0,
      cannyHigh: 0,
      dilateIter: 0,
      minAreaFrac: 0.03,
      approxEps: 0.02,
      allowMinAreaRect: true,
      forceMinAreaRect: false,
      method: "photos",
    },
  },
  {
    name: "Planche (plusieurs photos)",
    manualOnly: true,
    opts: {
      cannyLow: 0,
      cannyHigh: 0,
      dilateIter: 0,
      minAreaFrac: 0.02,
      approxEps: 0.02,
      allowMinAreaRect: true,
      forceMinAreaRect: false,
      method: "multi",
    },
  },
  {
    name: "Document (couleur)",
    manualOnly: true,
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
    manualOnly: true,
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
];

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
  // Crop zones in original image coordinates; several for a composite (one
  // output file each). null until detected or drawn.
  zones: Corners[] | null;
  // What produced the current zones: an index into DETECT_PRESETS, "yolo", or
  // null when they were drawn manually, reset, or auto-detected. Drives the
  // highlighted button in the detail view.
  presetIndex: number | "yolo" | null;
  // Opened in the detail view at least once (review progress bar).
  viewed: boolean;
  // Last error message for this image, shown on its grid cell.
  error?: string;
  params: ProcessParams;
  status: ImageStatus;
}
