// Ours, not upstream's: the rain's state over time and its mood (the user, 2026-12-15: "making the stock rain look good"; notes in
// Documents\Flyff\notes\weather.md).
//
// Upstream draws its rain under the same bright sun as a clear day. With "Rain: Ours" the world turns overcast while it rains: the
// direct light drops, the ambient greys, the fog closes in and turns rain-grey; all of it eased in and out with the rain's amount.
// A continent with its own light (lightCase 1, e.g. Estia's dark envir region, which rains for good) keeps its own colours.
//
// Also steps the wetness (rainState.ts): it rises while it rains and dries slowly after, so puddles grow over a shower and linger.
//
// Hook: `oursEnvLight` (smoothSun.ts) hands its result through `oursRainMood` every frame.

import type { EnvLight } from '../../../render/gl/materials/env';
import type { EnvironmentState } from '../../../render/env/environment';
import { oursGraphics } from '../store';
import { rainSkyGrey, rainUniforms, setRainState } from './rainState';

/** Seconds of rain until the world is fully wet, and of no rain until it is dry. */
const WET_SECONDS = 120;
const DRY_SECONDS = 300;
/** Seconds for the rain to come and go (the amount's easing time constant). */
const AMOUNT_SECONDS = 4;

/** How much of each part goes at full rain. */
const MOOD = {
  direct: 0.62,
  ambientGrey: 0.55,
  ambientDark: 0.08,
  fogGrey: 0.8,
  fogDark: 0.22,
  fogStart: 0.75,
  fogEnd: 0.4,
};

/** The rain-grey the fog turns toward (scaled by the fog's own brightness, so night stays night). */
const RAIN_GREY: readonly [number, number, number] = [0.9, 0.95, 1.05];

let amount = 0;
let wet = 0;
let last = -1;
/** Test overrides (probe `ours.graphics.rainTune`): a fixed amount / wetness, `null` = follow the weather. */
const forced: { amount: number | null; wet: number | null } = { amount: null, wet: null };

export function rainTune(a?: number | null, w?: number | null): { amount: number | null; wet: number | null } {
  if (a !== undefined) forced.amount = a;
  if (w !== undefined) forced.wet = w;
  return { ...forced };
}

/** Whether rain is falling in this frame's state (any world that rains, a continent's own rain included). */
function raining(state: EnvironmentState): boolean {
  return state.weather === 'rain';
}

/** Every frame: steps the amount and the wetness, and returns the light with the rain's mood. */
export function oursRainMood(state: EnvironmentState, light: EnvLight): EnvLight {
  const o = oursGraphics().effective();
  const now = performance.now() / 1000;
  const dt = last < 0 ? 0 : Math.min(0.25, Math.max(0, now - last));
  last = now;
  const target = o.rainLook && raining(state) ? 1 : 0;
  amount += (target - amount) * (1 - Math.exp(-dt / AMOUNT_SECONDS));
  if (target === 0 && amount < 0.002) amount = 0;
  if (o.rainLook && raining(state)) wet = Math.min(1, wet + (dt / WET_SECONDS) * amount);
  else wet = Math.max(0, wet - dt / DRY_SECONDS);
  const a = forced.amount ?? amount;
  const w = o.wetGround ? (forced.wet ?? wet) : 0;
  setRainState(a, w);
  rainUniforms.uOursRain.value = o.wetGround ? a : 0;
  rainUniforms.uOursWet.value = w;
  rainUniforms.uOursRainTime.value = now % 1000;
  if (a <= 0.001 || state.lightCase !== 3) {
    rainSkyGrey.value[3] = 0;
    return light;
  }
  const out = rainLight(light, a);
  // the painted sky turns to the rain's grey (a little lighter than the fog: the overcast is lit from above)
  rainSkyGrey.value = [
    Math.min(1, out.fogColor[0] * 1.1),
    Math.min(1, out.fogColor[1] * 1.1),
    Math.min(1, out.fogColor[2] * 1.1),
    0.9 * a,
  ];
  return out;
}

/** The overcast light of rain `a` (0..1). Exported for the tests. */
export function rainLight(light: EnvLight, a: number): EnvLight {
  const lum = (c: readonly number[]): number => ((c[0] ?? 0) + (c[1] ?? 0) + (c[2] ?? 0)) / 3;
  const ambL = lum(light.amb);
  const fogL = lum(light.fogColor);
  const mix = (x: number, y: number, k: number): number => x + (y - x) * k;
  const amb: [number, number, number] = [0, 0, 0];
  const fog: [number, number, number] = [0, 0, 0];
  const dif: [number, number, number] = [0, 0, 0];
  for (let i = 0; i < 3; i++) {
    const g = RAIN_GREY[i] ?? 1;
    amb[i] = mix(light.amb[i] ?? 0, ambL * g, MOOD.ambientGrey * a) * (1 - MOOD.ambientDark * a);
    fog[i] = mix(light.fogColor[i] ?? 0, fogL * g * 0.85, MOOD.fogGrey * a) * (1 - MOOD.fogDark * a);
    dif[i] = (light.dif[i] ?? 0) * (1 - MOOD.direct * a);
  }
  return {
    ...light,
    amb,
    dif,
    fogColor: fog,
    fogStart: light.fogStart * (1 - MOOD.fogStart * a),
    fogEnd: light.fogEnd * (1 - MOOD.fogEnd * a),
  };
}
