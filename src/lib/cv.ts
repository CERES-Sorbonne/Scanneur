import cv from "@techstark/opencv-js";

// opencv.js loads its wasm asynchronously. This resolves once the runtime is
// ready so callers can safely use cv.Mat and friends. Shared singleton promise.
let readyPromise: Promise<typeof cv> | null = null;

export function loadCv(): Promise<typeof cv> {
  if (readyPromise) return readyPromise;
  readyPromise = new Promise((resolve) => {
    if ((cv as any).Mat) {
      resolve(cv);
      return;
    }
    (cv as any).onRuntimeInitialized = () => resolve(cv);
  });
  return readyPromise;
}

export { cv };
