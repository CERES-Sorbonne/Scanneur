// Bounded worker pool. Workers are created lazily up to `max`; each handles one
// request at a time, and calls beyond the pool size queue until a worker frees.
export class WorkerPool {
  private factory: () => Worker;
  private max: number;
  private idle: Worker[] = [];
  private created = 0;
  private waiters: ((w: Worker) => void)[] = [];
  private seq = 0;

  constructor(factory: () => Worker, max: number) {
    this.factory = factory;
    this.max = Math.max(1, max);
  }

  private acquire(): Promise<Worker> {
    const free = this.idle.pop();
    if (free) return Promise.resolve(free);
    if (this.created < this.max) {
      this.created++;
      return Promise.resolve(this.factory());
    }
    return new Promise((resolve) => this.waiters.push(resolve));
  }

  private release(w: Worker): void {
    const next = this.waiters.shift();
    if (next) next(w);
    else this.idle.push(w);
  }

  // A worker died (crash/OOM): drop it and hand a fresh one to a waiter so the
  // pool keeps its capacity instead of starving on the lost worker.
  private replace(w: Worker): void {
    w.terminate();
    const next = this.waiters.shift();
    if (next) next(this.factory());
    else this.created--;
  }

  // Sends one request and resolves with the worker reply whose id matches.
  exec<T>(
    payload: Record<string, unknown>,
    transfer: Transferable[] = [],
  ): Promise<T> {
    return this.acquire().then(
      (w) =>
        new Promise<T>((resolve, reject) => {
          const id = ++this.seq;
          const cleanup = () => {
            w.removeEventListener("message", onMsg);
            w.removeEventListener("error", onErr);
            w.removeEventListener("messageerror", onErr);
          };
          const onMsg = (e: MessageEvent) => {
            if ((e.data as { id: number }).id !== id) return;
            cleanup();
            this.release(w);
            const data = e.data as { error?: string };
            if (data.error) reject(new Error(data.error));
            else resolve(data as T);
          };
          const onErr = () => {
            cleanup();
            this.replace(w);
            reject(new Error("worker crashed"));
          };
          w.addEventListener("message", onMsg);
          w.addEventListener("error", onErr);
          w.addEventListener("messageerror", onErr);
          try {
            w.postMessage({ ...payload, id }, transfer);
          } catch (err) {
            cleanup();
            this.replace(w);
            reject(err as Error);
          }
        }),
    );
  }
}
