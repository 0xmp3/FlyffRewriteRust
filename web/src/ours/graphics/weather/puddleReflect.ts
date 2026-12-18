// Ours, not upstream's: the puddles' mirror (part of "Wet ground and puddles"; notes in Documents\Flyff\notes\weather.md).
//
// Puddles that only reflect a sky colour read as grey paint. This draws the world mirrored at the height of the ground under the player
// (water.ts's planar reflection, quarter resolution), and the puddle shader (wetGlsl.ts) reads it where a puddle lies at about that
// height (most puddles in view: a town square, a field); puddles on other terraces keep the sky. Only while puddles exist (wetness
// above where they start) and the player stands outdoors in a world that rains; nothing is drawn or kept otherwise.
//
// The mirror is drawn with the puddles' own mirror switched off and its texture unbound (a texture bound while it is drawn into is a
// feedback loop: WebGL drops the draw, even when the shader never reads it).
//
// Hook: `oursShadowPass` (sunShadow.ts) calls `puddlePass` after the water's pass.

import type { PassContext } from '../../../render/passes';
import { oursGraphics } from '../store';
import { Reflection } from '../water';
import { oursWetness, rainGroundY, rainPlayer, rainUniforms } from './rainState';

/** Below this wetness there are no puddles (wetGlsl.ts: they start at 0.25). */
const MIN_WET = 0.25;
/** Metres above the mirror height below which nothing is mirrored. */
const CLIP = 0.6;
/** The mirror stands at the lowest the feet were over the last FLOOR_MS: a jump (about a second) leaves it where the player stood
 * (the user, 2026-12-15: the plaza's reflections vanished at every jump; the plaza is a model floor above the terrain, so "the terrain
 * while in the air" was the wrong height there); walking up or down a slope follows within that time. More than MAX_ABOVE over
 * the terrain (flying, a high bridge): no mirror, the puddles show the sky. */
const FLOOR_MS = 1500;
const MAX_ABOVE = 3;
const feet: { t: number; y: number }[] = [];

/** The lowest feet height of the last FLOOR_MS (this frame's included). */
function floorY(y: number): number {
  const now = performance.now();
  // a teleport: the old place's height means nothing here
  const last = feet[feet.length - 1];
  if (last && Math.abs(last.y - y) > 10) feet.length = 0;
  feet.push({ t: now, y });
  while (feet.length > 0 && (feet[0]?.t ?? now) < now - FLOOR_MS) feet.shift();
  let lo = y;
  for (const f of feet) lo = Math.min(lo, f.y);
  return lo;
}

const mirror = new Reflection();
let drawn = false;

export function puddlePass(ctx: PassContext): void {
  const o = oursGraphics().effective();
  const p = rainPlayer();
  drawn = false;
  // off AND detached while the mirror draws: a material that merely has the mirror's texture bound while drawing into it is a feedback
  // loop, and WebGL skips the draw with GL_INVALID_OPERATION (seen by the user 2026-12-15: hundreds of console errors in rain)
  rainUniforms.uOursPudOn.value = 0;
  rainUniforms.uOursPudRefl.value = null;
  if (!o.wetGround || oursWetness() < MIN_WET || p === null) {
    rainUniforms.uOursPudRefl.value = null;
    mirror.release();
    return;
  }
  // the floor the feet stand on (terrain or a model floor), a hair above it; flying: none (a review found the mirror drawing for
  // nothing while flying)
  const floor = floorY(p[1]);
  if (floor - rainGroundY() > MAX_ABOVE) {
    rainUniforms.uOursPudRefl.value = null;
    mirror.release();
    return;
  }
  const h = floor + 0.02;
  // the ground's bumps up to CLIP above the puddles stay out of the mirror (mirrored, they lie in the puddles as dark bands)
  if (!mirror.renderAt(ctx, h, 1, rainUniforms.uOursPudMatrix.value, CLIP)) {
    rainUniforms.uOursPudRefl.value = null;
    return;
  }
  rainUniforms.uOursPudH.value = h;
  rainUniforms.uOursPudRefl.value = mirror.target?.texture ?? null;
  rainUniforms.uOursPudOn.value = 1;
  drawn = true;
}

/** Probe. */
export function puddleDebug(): {
  mirrored: boolean;
  height: number;
  feet: number | null;
  calls: number;
} {
  const p = rainPlayer();
  return {
    mirrored: drawn,
    height: Math.round(mirror.height * 100) / 100,
    feet: p ? Math.round(p[1] * 100) / 100 : null,
    calls: mirror.calls,
  };
}
