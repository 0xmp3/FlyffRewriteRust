// `setInterval` on a worker (`ticker.worker.ts`): it keeps its pace while the tab is hidden. Without workers (tests, a browser that refuses
// one) it is the page's own timer.

export interface IntervalTimers {
  setInterval(cb: () => void, ms: number): unknown;
  clearInterval(id: unknown): void;
}

export const workerTimers: IntervalTimers = {
  setInterval(cb, ms) {
    try {
      const worker = new Worker(new URL('./ticker.worker.ts', import.meta.url), {
        type: 'module',
        name: 'flyff-ticker',
      });
      worker.onmessage = () => {
        cb();
      };
      worker.postMessage(ms);
      return worker;
    } catch {
      return globalThis.setInterval(cb, ms);
    }
  },
  clearInterval(id) {
    if (typeof Worker !== 'undefined' && id instanceof Worker) id.terminate();
    else globalThis.clearInterval(id as number);
  },
};
