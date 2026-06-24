import cvModule from "@techstark/opencv-js";

type Cv = typeof cvModule;

// Live binding updated once the runtime is ready. Use loadCv() to await readiness.
export let cv: Cv = cvModule;

let readyPromise: Promise<Cv> | null = null;

// opencv-js v5 may expose the module as a Promise, as an already-initialized
// object, or as an object that fires onRuntimeInitialized. Normalize all three.
export function loadCv(): Promise<Cv> {
  if (readyPromise) return readyPromise;
  readyPromise = (async () => {
    const m = cvModule as any;
    let resolved: Cv;
    if (m instanceof Promise) {
      resolved = await m;
    } else if (m.Mat) {
      resolved = m;
    } else {
      resolved = await new Promise<Cv>((resolve) => {
        m.onRuntimeInitialized = () => resolve(m);
      });
    }
    cv = resolved;
    return resolved;
  })();
  return readyPromise;
}
