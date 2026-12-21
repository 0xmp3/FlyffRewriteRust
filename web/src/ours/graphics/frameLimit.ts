// Ours, not upstream's: a frame rate limiter (the user, 2026-12-14: 30 / 60 / 90 / 120 / 144 / 165 / 240, "and vsync"). The examples
// below use a 165 Hz display, a common high-refresh rate.
//
// Upstream's game loop runs once per `requestAnimationFrame`, which the browser always syncs to the display: that IS vsync, and it cannot
// be turned off in a browser (frames beyond the refresh rate would never be shown). So "Display (vsync)" is the default and the caps lie
// below it; a cap at or above the display's rate changes nothing.
//
// How: we wrap upstream's frame scheduler (one `ours:` line in `app/context.ts`). Each display frame we either hand the loop its frame or
// wait for the next one. The loop is safe to skip: it derives its 60 Hz logic steps from the wall clock, not from the frame count (a
// skipped frame simply steps more next time, like a slower display). Pacing: a frame runs when at least `interval` minus half a display
// frame has passed since the last one ran, and the schedule advances by whole intervals, so 60 on a 165 Hz display alternates 2 and 3
// display frames and averages 60; "Even pacing" (on by default) rounds such a cap DOWN to whole display frames instead (55 there; 120 or
// 144 on 165 Hz: every 2nd refresh, 82.5).

import type { FrameScheduler } from '../../game/loop';
import { oursGraphics } from './store';

/** The display's frame interval (ms): the refresh, learned as below. */
let displayMs = 1000 / 60;
let lastRaf = Number.NaN;
/** When the last frame the loop got was due (ms, the rAF clock). */
let lastRun = Number.NaN;
let skipped = 0;
let ran = 0;
/** The rate the limiter aims at now (after even pacing). */
let paced = 0;

// ---- the display's refresh (review 2026-12-15) -----------------------------------------------------------------------------------
// rAF timestamps are vsync times, so every interval is a whole number of refreshes; a frame that misses the budget gives an interval of
// 2 refreshes. An average of all intervals drifts towards the achieved frame time (110 Hz on a 165 Hz screen when frames are heavy), so
// the refresh comes from the SHORT intervals of a window: the mean of those near its 25th percentile (the timestamps are rounded to
// 0.1 ms, so the shortest alone reads 5.9 ms = 170 Hz on a 165 Hz screen), snapped to a common rate. When every frame is heavy no
// interval is a single refresh and the estimate falls (3 refreshes a frame read as 55 Hz): so a HIGHER estimate is taken at once and
// a lower one only after it held for LOWER_HOLD estimates in a row (~30 s; a window moved to a slower screen).

/** Recent intervals (ms), a ring. */
const WINDOW = 240;
const intervals = new Float64Array(WINDOW).fill(Number.NaN);
let ring = 0;
let sinceEstimate = 0;
/** Estimates in a row below the current rate. */
let lowerRun = 0;
const LOWER_HOLD = 60;
const COMMON_HZ = [
  30, 48, 50, 60, 72, 75, 85, 90, 100, 120, 144, 165, 170, 180, 200, 240, 280, 360,
] as const;

/** The common rate within 3 % of `hz`, else `hz` rounded. */
export function snapHz(hz: number): number {
  let best: number | null = null;
  for (const c of COMMON_HZ) {
    if (Math.abs(hz - c) <= c * 0.03 && (best === null || Math.abs(hz - c) < Math.abs(hz - best)))
      best = c;
  }
  return best ?? Math.round(hz);
}

/** The display's refresh interval from recent rAF intervals (pure, tested through the probe): see above. */
export function estimateRefreshMs(samples: Iterable<number>): number | null {
  const v: number[] = [];
  for (const x of samples) if (x > 2 && x < 50) v.push(x);
  if (v.length < 8) return null;
  v.sort((a, b) => a - b);
  const q = v[Math.floor(v.length * 0.25)] ?? v[0] ?? 16.7;
  let sum = 0;
  let n = 0;
  for (const x of v) {
    if (x >= q * 0.8 && x <= q * 1.25) {
      sum += x;
      n++;
    }
  }
  return 1000 / snapHz(1000 / (sum / Math.max(1, n)));
}

function learn(d: number): void {
  // a stall or a hidden tab says nothing about the display
  if (!(d > 2 && d < 50)) return;
  intervals[ring] = d;
  ring = (ring + 1) % WINDOW;
  if (++sinceEstimate < 30) return;
  sinceEstimate = 0;
  const est = estimateRefreshMs(intervals);
  if (est === null) return;
  if (est <= displayMs) {
    displayMs = est;
    lowerRun = 0;
  } else if (++lowerRun >= LOWER_HOLD) {
    displayMs = est;
    lowerRun = 0;
  }
}

function capFps(): number {
  const c = oursGraphics().effective().frameCap;
  return c > 0 ? c : 0;
}

/** Display frames per loop frame for even pacing (the cap stays a ceiling: 30 on 165 Hz = every 6th, 27.5 fps). */
export function evenStep(hz: number, fps: number): number {
  return Math.max(1, Math.ceil(hz / fps - 0.05));
}

/** Whether the frame at `now` goes to the loop. */
function due(now: number): boolean {
  if (!Number.isNaN(lastRaf)) learn(now - lastRaf);
  lastRaf = now;
  const hz = Math.round(1000 / displayMs);
  const fps = capFps();
  if (fps <= 0 || Number.isNaN(lastRun)) {
    paced = hz;
    lastRun = now;
    return true;
  }
  const interval = 1000 / fps;
  if (interval <= displayMs * 1.02) {
    paced = hz;
    lastRun = now; // the cap is at or above the display's rate: every frame
    return true;
  }
  if (oursGraphics().effective().evenPacing) {
    // whole display frames, counted by TIME since the last frame that ran: a frame that took 2 refreshes shortens the next wait
    // instead of lengthening it (counting callbacks did, review 2026-12-15)
    const k = evenStep(hz, fps);
    paced = hz / k;
    if (Math.round((now - lastRun) / displayMs) >= k) {
      lastRun = now;
      return true;
    }
    return false;
  }
  paced = fps;
  if (now - lastRun < interval - displayMs / 2) return false;
  // advance by whole intervals (no drift); after a long stall start over from now
  lastRun = now - lastRun > interval * 3 ? now : lastRun + interval;
  return true;
}

/** `app/context.ts`: upstream's scheduler, with our limiter in front of the loop's frames. */
export function limitedScheduler(inner: FrameScheduler): FrameScheduler {
  // the loop's handle stays valid across the display frames we skip: it maps to the inner handle of the moment
  let nextId = 1;
  const live = new Map<number, number>();
  return {
    request(cb) {
      const id = nextId++;
      const tick = (now: number): void => {
        if (!live.has(id)) return;
        if (due(now)) {
          live.delete(id);
          ran++;
          cb(now);
        } else {
          skipped++;
          live.set(id, inner.request(tick));
        }
      };
      live.set(id, inner.request(tick));
      return id;
    },
    cancel(id) {
      const h = live.get(id);
      live.delete(id);
      if (h !== undefined) inner.cancel(h);
    },
  };
}

/** Probe: the display's measured rate, the cap, and frames run / skipped since the start. */
export function frameLimitDebug(): {
  displayHz: number;
  cap: number;
  paced: number;
  ran: number;
  skipped: number;
} {
  return {
    displayHz: Math.round(1000 / displayMs),
    cap: capFps(),
    paced: Math.round(paced * 10) / 10,
    ran,
    skipped,
  };
}

// ---- the camera's interpolation span (the user, 2026-12-14: at 30 fps the walking character "lags" like the Counter-Strike lag videos)
//
// Upstream interpolates the movers between their last two LOGIC STEPS (the sim's `smooth`, `prev = cur` every 60 Hz step), but the camera
// between its last two DRAWN FRAMES that stepped (`BackCamera.commit`). Above 60 fps one drawn frame runs 0 or 1 step and the two agree;
// at 30 fps every drawn frame runs about 2 steps, so the camera blends over 2 steps and the character over 1: the character slides
// against the camera every frame with the interpolation factor (smooth when standing, a wobble when moving). Fix: after a commit that ran
// `n >= 2` steps, the camera's `prev` moves to (n - 1) / n of the way, so it blends over the last step like the movers (the path within a
// frame is smooth, a straight line is close enough; collision stays upstream's). Switch `cameraSpan` (on by default).

interface PoseLike {
  eye: [number, number, number];
  lookAt: [number, number, number];
}

const lerp3 = (
  a: readonly [number, number, number],
  b: readonly [number, number, number],
  t: number,
): [number, number, number] => [
  a[0] + (b[0] - a[0]) * t,
  a[1] + (b[1] - a[1]) * t,
  a[2] + (b[2] - a[2]) * t,
];

/** `CameraControls` right after `cam.commit()` of an iteration that ran `n` steps. */
export function oursCameraSpan(cam: unknown, n: number): void {
  if (n < 2 || !oursGraphics().effective().cameraSpan) return;
  const c = cam as { prev: PoseLike | null; cur: PoseLike | null };
  const prev = c.prev;
  const cur = c.cur;
  if (!prev || !cur || prev === cur) return;
  const t = (n - 1) / n;
  c.prev = { eye: lerp3(prev.eye, cur.eye, t), lookAt: lerp3(prev.lookAt, cur.lookAt, t) };
}

/** Probe trace: per drawn frame the steps run and the camera's look-at minus the subject's drawn position (x, z). */
const trace: number[][] = [];
let tracing = 0;

/** `input.ts` camera port: one drawn frame's camera and subject. */
export function oursCameraTrace(
  due: number,
  lookAt: readonly number[],
  subject: readonly number[] | null | undefined,
): void {
  if (tracing <= 0 || !subject) return;
  tracing--;
  trace.push([due, (lookAt[0] ?? 0) - (subject[0] ?? 0), (lookAt[2] ?? 0) - (subject[2] ?? 0)]);
}

/** Probe: starts a trace of `frames` drawn frames, or (0) returns the last one. */
export function cameraTrace(frames = 0): number[][] {
  if (frames > 0) {
    trace.length = 0;
    tracing = frames;
  }
  return trace.map((r) => r.map((v) => Math.round(v * 1000) / 1000));
}
