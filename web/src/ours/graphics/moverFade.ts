// Ours, not upstream's: "Fade in monsters" (the user, 2026-12-14: "the only thing that pops in now are monsters"; design and numbers in
// Documents\Flyff\notes\pop-in.md).
//
// The server sends a mover only inside the player's link window (2 cells of 32 m: it arrives 64-96 m out), and the fog starts at 70 m,
// so a monster appeared at once, almost unfogged. Upstream already has the fade of the original's plan (`MoverVisual.setFade`, a faded
// mover goes to the translucent pass and leaves the instancer while it fades) but never calls it. Here a mover NEW to the client fades in
// over MOVER_FADE_MS from the first frame it is drawn complete (models resident, so a late model fades too instead of popping). Not the
// own mover, and not a mover the client already had for a while off screen (turning the camera shows it at once, as before).
//
// The ramp has FADE_STEPS steps: a single-model mover only swaps its blocks' materials per step, but a merged character body disposes
// and rebuilds its materials and meshes on every blend change (`MergedBody.setModelBlend`), so a mover with a merged body (players,
// NPCs) gets MERGED_FADE_STEPS only (review 2026-12-15: 12 rebuilds per character in half a second when entering a busy town).
//
// "Known" is measured from the first frame the batcher WANTS to draw the mover (`oursMoverSeen`), not from its first complete frame: a
// mover whose models take long to load still fades (review 2026-12-15).
//
// Hooks (each marked ours:) in `render/movers/MoverBatcher.ts`: `oursMoverBorn` where an entry is created, `oursMoverFade` before the
// mover goes to the instancer.

import { oursGraphics } from './store';

/** The fade-in time. */
export const MOVER_FADE_MS = 500;
/** The steps of the ramp (255 / steps each). */
export const FADE_STEPS = 12;
/** The steps for a mover with a merged body (each step rebuilds its meshes). */
export const MERGED_FADE_STEPS = 4;
/** A mover first drawn later than this after the client got it was already known (off screen): no fade. */
export const KNOWN_MS = 1500;

interface Fadeable {
  setFade(fade: number): void;
  readonly mergedBody?: unknown;
}

const born = new WeakMap<object, number>();
const seen = new WeakMap<object, number>();
const start = new WeakMap<object, number>();
const touched = new WeakSet<object>();
/** For the probe: fades started, movers fading this frame (counted per call), the lowest factor drawn lately. */
const dbg = { started: 0, fadingCalls: 0, skippedKnown: 0, minFade: 255 };

/** `ours.graphics.state().moverFade`. */
export function moverFadeDebug(): {
  started: number;
  fadingCalls: number;
  skippedKnown: number;
  minFade: number;
} {
  return { ...dbg };
}

/** The client got a new mover (a batcher entry was created). */
export function oursMoverBorn(entry: object, nowMs: number): void {
  born.set(entry, nowMs);
}

/** The batcher wants to draw this mover this frame (in view; it may still be loading): the first such frame counts. */
export function oursMoverSeen(entry: object, nowMs: number): void {
  if (!seen.has(entry)) seen.set(entry, nowMs);
}

/** The fade factor 0..255 of a mover `age` ms after its first complete frame (255 = opaque). */
export function fadeAt(age: number, steps = FADE_STEPS): number {
  if (age >= MOVER_FADE_MS) return 255;
  const step = Math.max(1, Math.ceil((steps * Math.max(0, age)) / MOVER_FADE_MS));
  return Math.min(255, Math.round((255 * step) / steps));
}

/** A mover is drawn complete this frame: sets its fade (or gives it back fully opaque). */
export function oursMoverFade(entry: object, visual: Fadeable, nowMs: number, self: boolean): void {
  let t0 = start.get(entry);
  const b = born.get(entry);
  // first wanted on screen (falls back to the first complete frame when the hook did not run)
  const s = seen.get(entry);
  const on = oursGraphics().effective().moverFade;
  if (t0 === undefined) {
    t0 = nowMs;
    start.set(entry, t0);
    if (on && !self) {
      if (b === undefined || (s ?? t0) - b <= KNOWN_MS) dbg.started++;
      else dbg.skippedKnown++;
    }
  }
  const fresh = b === undefined || (s ?? t0) - b <= KNOWN_MS;
  const steps = visual.mergedBody ? MERGED_FADE_STEPS : FADE_STEPS;
  const want = on && fresh && !self ? fadeAt(nowMs - t0, steps) : 255;
  if (want < 255) {
    dbg.fadingCalls++;
    dbg.minFade = Math.min(dbg.minFade, want);
    visual.setFade(want);
    touched.add(visual);
  } else if (touched.has(visual)) {
    visual.setFade(255);
    touched.delete(visual);
  }
}
