// Ours, not upstream's: the sim clock fix (the user, 2026-12-14: "when i attack a monster, it takes them like a couple seconds to react,
// and then when i defeat the monster ... monster takes like 2 seconds to play the death animation"). First found and fixed on the old line
// (a3733bb, 2026-12-02: "death animation and drop about 0.5 s late", "picking up drops after a kill feels a lot more responsive").
//
// The game loop counts its frames from the page's clock (`clientFrameAt(now)`) and, on its first iteration, sets `simFrame` to that count
// while the stand-in null sim runs. The wasm sim that replaces it seconds later counts ITS frames from 0, and nothing carries the
// difference: `SET_CLOCK` (`clock.offset + frameSkew`) maps a server stamp to a local frame the wasm sim reaches only that many seconds
// later, so every frame-stamped server command (a monster's attack, its hit reaction, its death, remote moves, teleports) waits in the
// sim's queue for the time the page needed to load (about 2 s in the harness; it varies with each load). The server and the drops are on
// time; only what the client plays of other movers is late.
//
// Fix: whenever the loop sees a sim it has not stepped before, the sim's count restarts at 0 and the skew carries the frames before it
// (`clientFrame = simFrame + frameSkew`, the loop's own invariant), sent to the sim with `setFrameSkew` (it re-sends `SET_CLOCK`).
// Hook: one call at the top of `iterate` in `game/loop.ts` (ours:). On by default (a bug of the base, no rule change); off with
// `localStorage['flyff.ours.simClock'] = 'off'` and a reload, to compare.

import { safeStorage } from '../../platform/storage';

const KEY = 'flyff.ours.simClock';

let enabled: boolean | null = null;

/** Whether the fix runs (read once per page). */
export function simClockFixOn(): boolean {
  enabled ??= safeStorage.local.get(KEY) !== 'off';
  return enabled;
}

/** Turns the fix on or off for the next page load (the harness compares both). */
export function setSimClockFix(on: boolean): void {
  safeStorage.local.set(KEY, on ? 'on' : 'off');
}

let stepped: unknown = null;
let resets = 0;
let lastSkew = 0;

/**
 * The loop's iteration: `null` when nothing changes, else the new `{ simFrame: 0, frameSkew: target }` for a sim the loop has not
 * stepped before (the first sim of the page, then the wasm sim that replaces it, then any later replacement).
 */
export function oursSimClock(
  sim: unknown,
  target: number,
): { simFrame: number; frameSkew: number } | null {
  if (!simClockFixOn() || sim === stepped) return null;
  stepped = sim;
  resets++;
  lastSkew = target;
  return { simFrame: 0, frameSkew: target };
}

/** Probe: how often the clock was re-based and the last skew. */
export function simClockState(): { on: boolean; resets: number; lastSkew: number } {
  return { on: simClockFixOn(), resets, lastSkew };
}
