// Ours, not upstream's: sky lighting (Phase 4b step 3, ported from the old line's `env/skyTint.ts`), a hemisphere tint on the shade.
//
// The original light table's ambient is grey almost all day and the fog colour is the light diffuse, so nothing in the light carries
// the colour of the sky; it lives in the sky textures. With this on, the shaded part of the light of models and terrain is multiplied
// by `mix(ground, sky, n.y * 0.5 + 0.5)`: blue-white from above by day, orange at sunset, cold at night, warm from below. Both tints
// have luminance 1 (Rec. 709 weights), so the brightness is kept; only the colour of the shade moves. Outdoor light only: a continent
// and an indoor world keep their own light (white tints).
//
// Measured on the old line: the lower half (the horizon band) of `Weather/skybox01-03.dds`. The top of the day sky (17, 144, 255) is
// too deep a blue for a light: it would turn everything cyan.
//
// Hook: one line in `render/world/WorldScene.ts` `update()` (ours:) hands us the frame's environment state; the shader side is in
// `modelPatch.ts` and `terrainPatch.ts`.

import { setNightFlag } from './pointLights';
import { setGradeClock } from './colourGrade';
import { Vector3 } from 'three';
import type { EnvironmentState } from '../../render/env/environment';
import type { SkyKind, SkyLayers } from '../../render/sky/schedule';
import { setShadowAmbient } from './softShadow';
import { setNightDark, setOutdoorSky } from './nightDark';
import { setSunClock } from './sunShadow';
import { oursGraphics } from './store';

type RGB = readonly [number, number, number];

/** The horizon band of the three sky textures, 0..255 (lower half averaged). */
export const SKY_HORIZON: Readonly<Record<SkyKind, RGB>> = {
  day: [159, 213, 255],
  sunset: [178, 87, 21],
  night: [48, 47, 58],
};

/** A warm earth tone for the light bounced from below (a sun-lit path, about the Flaris dirt). */
export const GROUND_BOUNCE: RGB = [140, 110, 80];

/** How far the tints go from white toward the colour at the default strength (step 5): "without losing its charm" (the user). */
export const SKY_STRENGTH = 0.38;
export const GROUND_STRENGTH = 0.2;

const WHITE: RGB = [1, 1, 1];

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

/** The strength of a slider step 0..10: step / 5 (5 = as built on the old line, 10 = twice as far from white). */
export function skyStrength(level: number): number {
  return Math.min(10, Math.max(0, Math.round(level))) / 5;
}

/** The shared uniforms (model and ground materials both get these objects). */
export const skyUniforms = {
  uOursSkyLight: { value: 0 },
  uOursSkyTint: { value: new Vector3(1, 1, 1) },
  uOursGroundTint: { value: new Vector3(1, 1, 1) },
};

let last: { sky: SkyLayers; outdoor: boolean } | null = null;

/** `WorldScene.update`: the environment of this frame (`null` without one). */
export function oursEnvironment(state: EnvironmentState | null): void {
  last = state ? { sky: state.sky, outdoor: state.lightCase === 3 } : null;
  setOutdoorSky(state?.lightCase === 3); // the cloud sea: none indoors (nightDark.ts holds the flag)
  if (state) setShadowAmbient(state.amb);
  else setNightDark(0); // no world (login, character select): the sky and night lights must not keep the last night's darkness
  setNightFlag(state?.night ?? false); // night lights (pointLights.ts)
  setGradeClock(state?.lightCase === 3 ? state.hour + state.min / 60 + state.sec / 3600 : null); // colour mood (colourGrade.ts)
  setSunClock(state?.lightCase === 3 ? state.hour + state.min / 60 + state.sec / 3600 : null);
}

/** Called every frame from our post stage: the uniforms for the next frame. */
export function updateSkyUniforms(): void {
  const o = oursGraphics().effective();
  const c = o.skyLight && last?.outdoor === true ? skyColor(last.sky) : null;
  if (!c) {
    skyUniforms.uOursSkyLight.value = 0;
    return;
  }
  const s = skyStrength(o.skyLevel);
  const sky = tintOf(c, SKY_STRENGTH * s);
  const ground = tintOf(GROUND_BOUNCE, GROUND_STRENGTH * s);
  skyUniforms.uOursSkyLight.value = s > 0 ? 1 : 0;
  skyUniforms.uOursSkyTint.value.set(sky[0], sky[1], sky[2]);
  skyUniforms.uOursGroundTint.value.set(ground[0], ground[1], ground[2]);
}

/** Probe: the tints in force. */
export function skyDebug(): { on: number; sky: number[]; ground: number[] } {
  return {
    on: skyUniforms.uOursSkyLight.value,
    sky: skyUniforms.uOursSkyTint.value.toArray(),
    ground: skyUniforms.uOursGroundTint.value.toArray(),
  };
}
