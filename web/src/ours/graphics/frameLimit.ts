// Ours, not upstream's: a frame rate limiter (the user, 2026-12-14: 30 / 60 / 90 / 120 / 144 / 165 / 240, "and vsync"; their display is a
// 165 Hz OLED).
//
// Upstream's game loop runs once per `requestAnimationFrame`, which the browser always syncs to the display: that IS vsync, and it cannot
// be turned off in a browser (frames beyond the refresh rate would never be shown). So "Display (vsync)" is the default and the caps lie
// below it; a cap at or above the display's rate changes nothing.
//
// How: we wrap upstream's frame scheduler (one `ours:` line in `app/context.ts`). Each display frame we either hand the loop its frame or
// wait for the next one. The loop is safe to skip: it derives its 60 Hz logic steps from the wall clock, not from the frame count (a
// skipped frame simply steps more next time, like a slower display). Pacing: a frame runs when at least `interval` minus half a display
// frame has passed since the last one ran, and the schedule advances by whole intervals, so 60 on a 165 Hz display alternates 2 and 3
// display frames and averages 60.

import type { FrameScheduler } from '../../game/loop';
import { oursGraphics } from './store';

/** The display's frame interval, measured from the rAF timestamps (ms). */
let displayMs = 1000 / 60;
let lastRaf = Number.NaN;
/** When the last frame the loop got was due (ms, the rAF clock). */
let lastRun = Number.NaN;
let skipped = 0;
let ran = 0;

function capFps(): number {
  const c = oursGraphics().effective().frameCap;
  return c > 0 ? c : 0;
}

/** Whether the frame at `now` goes to the loop. */
function due(now: number): boolean {
  if (!Number.isNaN(lastRaf)) {
    const d = now - lastRaf;
    // a steady display frame (not a stall or a hidden tab): follow it slowly
    if (d > 2 && d < 50) displayMs += (d - displayMs) * 0.05;
  }
  lastRaf = now;
  const fps = capFps();
  if (fps <= 0 || Number.isNaN(lastRun)) {
    lastRun = now;
    return true;
  }
  const interval = 1000 / fps;
  if (interval <= displayMs * 1.02) {
    lastRun = now; // the cap is at or above the display's rate: every frame
    return true;
  }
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
  ran: number;
  skipped: number;
} {
  return { displayHz: Math.round(1000 / displayMs), cap: capFps(), ran, skipped };
}
