// `setInterval` on a worker (`ticker.worker.ts`): it keeps its pace while the tab is hidden. Without workers (tests, a browser that refuses
// one) it is the page's own timer, and so it is when the worker fails after it was made (its script does not load): that error comes later,
// as an event, not as a throw (review part 6, L1).

export interface IntervalTimers {
  setInterval(cb: () => void, ms: number): unknown;
  clearInterval(id: unknown): void;
}

/** The handle of one interval: the worker, or the page timer that replaced it. */
interface WorkerInterval {
  worker: Worker | null;
  fallback: ReturnType<typeof setInterval> | null;
}

export const workerTimers: IntervalTimers = {
  setInterval(cb, ms) {
    const handle: WorkerInterval = { worker: null, fallback: null };
    const fallBackToPageTimer = (): void => {
      handle.worker?.terminate();
      handle.worker = null;
      handle.fallback ??= globalThis.setInterval(cb, ms);
    };
    try {
      const worker = new Worker(new URL('./ticker.worker.ts', import.meta.url), {
        type: 'module',
        name: 'flyff-ticker',
      });
      worker.onmessage = () => {
        cb();
      };
      worker.onerror = fallBackToPageTimer;
      worker.postMessage(ms);
      handle.worker = worker;
    } catch {
      fallBackToPageTimer();
    }
    return handle;
  },
  clearInterval(id) {
    const handle = id as WorkerInterval;
    handle.worker?.terminate();
    handle.worker = null;
    if (handle.fallback !== null) globalThis.clearInterval(handle.fallback);
    handle.fallback = null;
  },
};
