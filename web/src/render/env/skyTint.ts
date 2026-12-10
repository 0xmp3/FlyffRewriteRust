// Sky lighting (the custom `RenderOptions.skyLighting` switch, `Documents/Flyff/notes/graphics.md` 3a): a hemisphere ambient.
// The 2006 light table's ambient is grey almost all day and the fog colour is the light diffuse, so nothing in the light
// carries the colour of the sky; it lives in the sky textures. The ambient terms of models and terrain are multiplied by
// `mix(ground, sky, n.y * 0.5 + 0.5)`: blue-white from above by day, orange at sunset, cold at night, warm from below.
//
// Both tints have luminance 1 (Rec. 709 weights), so the 2006 brightness is kept; only the colour of the shade moves.
// Measured: the lower half (the horizon band) of `Weather/skybox01-03.dds`, the same files on v6 (January 2006) and V15
// (session 54). The top of the day sky (17, 144, 255) is too deep a blue for a light: it would turn everything cyan.

import type { RGB } from '../types';
import type { SkyKind, SkyLayers } from '../sky/schedule';

/** The horizon band of the three sky textures, 0..255 (lower half averaged). */
export const SKY_HORIZON: Readonly<Record<SkyKind, RGB>> = {
  day: [159, 213, 255],
  sunset: [178, 87, 21],
  night: [48, 47, 58],
};

/** A warm earth tone for the light bounced from below (a sun-lit path, about the Flaris dirt). */
export const GROUND_BOUNCE: RGB = [140, 110, 80];

/** How far the sky tint goes from white toward the sky's own colour: "without losing its charm" (the user). */
export const SKY_STRENGTH = 0.38;
/** The same for the ground's bounce, weaker. */
export const GROUND_STRENGTH = 0.2;

export const WHITE: RGB = [1, 1, 1];

const luminance = (c: RGB): number => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];

/** `c` scaled to luminance 1, then `k` of the way from white to it. */
export function tintOf(c: RGB, k: number): RGB {
  const l = luminance(c);
  if (!(l > 0)) return WHITE;
  return [1 + (c[0] / l - 1) * k, 1 + (c[1] / l - 1) * k, 1 + (c[2] / l - 1) * k];
}

/** The sky's colour of the hour: the horizon colours mixed by the schedule's weights (the ones the sky draws with). */
export function skyColor(sky: SkyLayers): RGB | null {
  let r = 0;
  let g = 0;
  let b = 0;
  let w = 0;
  for (const l of sky.layers) {
    const c = SKY_HORIZON[l.kind];
    r += c[0] * l.weight;
    g += c[1] * l.weight;
    b += c[2] * l.weight;
    w += l.weight;
  }
  return w > 0 ? [r / w, g / w, b / w] : null;
}

/** The two tints of a frame; white (no change) indoors, in a continent's own light, or without a sky. */
export function skyTints(sky: SkyLayers, outdoor: boolean): { sky: RGB; ground: RGB } {
  const c = outdoor ? skyColor(sky) : null;
  if (!c) return { sky: WHITE, ground: WHITE };
  return { sky: tintOf(c, SKY_STRENGTH), ground: tintOf(GROUND_BOUNCE, GROUND_STRENGTH) };
}
