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
/** Feet this close above the terrain stand on the ground (or on a model floor on it, like the plaza): the mirror is at the feet.
 * Higher (a jump): at the terrain. Above MAX_ABOVE (flying, a high bridge): no mirror, the puddles show the sky. */
const ON_GROUND = 0.4;
const MAX_ABOVE = 3;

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
  // the feet on the ground (terrain or a model floor): mirror a hair above them; mid-jump: at the terrain; flying: none (a review
  // found the mirror following jumps and drawing for nothing while flying)
  const above = p[1] - rainGroundY();
  if (above > MAX_ABOVE) {
    rainUniforms.uOursPudRefl.value = null;
    mirror.release();
    return;
  }
  const h = (above > ON_GROUND ? rainGroundY() : p[1]) + 0.02;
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
export function puddleDebug(): { mirrored: boolean; height: number; calls: number } {
  return { mirrored: drawn, height: Math.round(mirror.height * 100) / 100, calls: mirror.calls };
}
