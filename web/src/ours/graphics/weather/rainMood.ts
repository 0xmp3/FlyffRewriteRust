// Ours, not upstream's: the weather's mood and the wetness over time (the user, 2026-12-15: "making the stock rain look good"; notes in
// Documents\Flyff\notes\weather.md).
//
// Upstream draws its rain under the same bright sun as a clear day. With "Weather: Ours" the world turns overcast with the weather's
// overcast channel (state.ts: rain 1, a storm 1.2): the direct light drops, the ambient greys, the fog closes in and turns rain-grey;
// eased in and out with the channel.
// A continent with its own light (lightCase 1, e.g. Estia's dark envir region, which rains for good) keeps its own colours.
//
// Also steps the wetness (rainState.ts): it rises while it rains and dries slowly after, so puddles grow over a shower and linger.
//
// Hook: `oursEnvLight` (smoothSun.ts) hands its result through `oursRainMood` every frame.

import type { EnvLight } from '../../../render/gl/materials/env';
import type { EnvironmentState } from '../../../render/env/environment';
import { oursGraphics } from '../store';
import { rainSkyGrey, rainUniforms, setRainState } from './rainState';
import { stepWeather } from './state';
import { stepLightning } from './lightning';
import { stepRainAudio } from './rainAudio';

/** Seconds of rain until the world is fully wet, and of no rain until it is dry. */
const WET_SECONDS = 120;
const DRY_SECONDS = 300;

/** How much of each part goes at full rain. */
const MOOD = {
  direct: 0.7,
  ambientGrey: 0.55,
  ambientDark: 0.38,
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

export function rainTune(
  a?: number | null,
  w?: number | null,
): { amount: number | null; wet: number | null } {
  if (a !== undefined) forced.amount = a;
  if (w !== undefined) forced.wet = w;
  return { ...forced };
}

/** Every frame: steps the weather's channels (state.ts) and the wetness, and returns the light with the weather's mood. */
export function oursRainMood(state: EnvironmentState, light: EnvLight): EnvLight {
  const o = oursGraphics().effective();
  const now = performance.now() / 1000;
  const dt = last < 0 ? 0 : Math.min(0.25, Math.max(0, now - last));
  last = now;
  const ch = stepWeather(state);
  // rain falling (a storm's 1.4 counts as 1 here; the streaks read the channel itself for their number)
  amount = Math.min(1, ch.rain);
  if (amount > 0.001) wet = Math.min(1, wet + (dt / WET_SECONDS) * amount);
  else wet = Math.max(0, wet - dt / DRY_SECONDS);
  const a = forced.amount ?? amount;
  // indoors (dungeons, houses) nothing is wet: the outdoor wetness keeps drying meanwhile (a review found floors staying wet and the
  // puddle mirror drawing in dungeons after a shower)
  const w = o.wetGround && !state.indoor ? (forced.wet ?? wet) : 0;
  setRainState(a, w);
  rainUniforms.uOursRain.value = o.wetGround ? a : 0;
  rainUniforms.uOursWet.value = w;
  rainUniforms.uOursRainTime.value = now % 1000;
  // the mood follows the overcast (rain 1, a storm darker); with a forced test amount, that amount
  const oc = forced.amount ?? ch.overcast;
  // lightning (lightning.ts): strikes outdoors while the channel is up; the flash lights the world cold white for a moment
  const flash = stepLightning(ch.lightning, state.lightCase === 3 && !state.indoor);
  // the sound of the rain and the storm's wind (rainAudio.ts)
  stepRainAudio(ch.rain, ch.wind);
  if (oc <= 0.001 || state.lightCase !== 3) {
    rainSkyGrey.value[3] = 0;
    return light;
  }
  const out = withFlash(rainLight(light, oc), flash);
  // the painted sky turns to the overcast's grey (a little lighter than the fog: the overcast is lit from above)
  const g = rainSkyGrey.value;
  g[0] = Math.min(1, out.fogColor[0] * 1.1);
  g[1] = Math.min(1, out.fogColor[1] * 1.1);
  g[2] = Math.min(1, out.fogColor[2] * 1.1);
  g[3] = Math.min(0.95, 0.9 * oc);
  return out;
}

/** A lightning flash `f` on top of a light: ambient and fog up in a cold white (the scene and the sky light up). */
function withFlash(light: EnvLight, f: number): EnvLight {
  if (f <= 0.001) return light;
  return {
    ...light,
    amb: [light.amb[0] + 0.26 * f, light.amb[1] + 0.3 * f, light.amb[2] + 0.42 * f],
    fogColor: [
      light.fogColor[0] + 0.14 * f,
      light.fogColor[1] + 0.17 * f,
      light.fogColor[2] + 0.26 * f,
    ],
  };
}

/** The overcast light at overcast `a` (0..1, a storm up to 1.2). Exported for the tests. */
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
    fog[i] =
      mix(light.fogColor[i] ?? 0, fogL * g * 0.85, MOOD.fogGrey * a) * (1 - MOOD.fogDark * a);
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
