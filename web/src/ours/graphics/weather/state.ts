// Ours, not upstream's: the weather as CHANNELS (notes in Documents\Flyff\notes\weather.md, "Plan: weathers tied together").
//
// The rule that keeps the weathers simple: every system reads channels, never a weather kind. A weather is only a preset of channel
// targets; the channels ease toward them over seconds, so a shower comes and goes and a storm builds up.
//
//   cover      the sky clouds' coverage (clouds/skyClouds.ts; also their shadows)
//   dark       how dark and heavy the clouds are (density up, light down): rain clouds
//   overcast   the mood (rainMood.ts): dim sun, grey closer fog, grey painted sky, soft shadows; above 1 = darker still (storm)
//   rain       rain falling (streaks, ripples, wetness); above 1 = heavier (storm)
//   wind       extra wind (wind.ts: trees and grass sway harder, cloud drift, the rain's slant)
//   lightning  flashes (step 3 of the plan, not built yet)
//
// Where the weather comes from: the server's schedule with `[weather] mode = "ours"` (source.ts), else the game's own (upstream's
// rain / snow kind); the probe `ours.graphics.weather('storm')` forces a preset for tests (this client only). With "Living weather" (key rainLook) off, only the clouds' cover follows
// the game's weather (as before: 0.8 clear, 0.98 rain, 0.9 snow) and every other channel stays 0.
//
// Imports only types and the store (import-cycle rule: wind.ts, imported by the model patch, reads this).

import type { EnvironmentState } from '../../../render/env/environment';
import { oursGraphics } from '../store';
import { pollWeatherSource, sourcePreset } from './source';

export type WeatherPreset = 'clear' | 'overcast' | 'rain' | 'storm' | 'snow';

export interface WeatherChannels {
  cover: number;
  dark: number;
  overcast: number;
  rain: number;
  wind: number;
  lightning: number;
}

export const PRESETS: Readonly<Record<WeatherPreset, Readonly<WeatherChannels>>> = {
  clear: { cover: 0.8, dark: 0, overcast: 0, rain: 0, wind: 0, lightning: 0 },
  overcast: { cover: 0.95, dark: 0.35, overcast: 0.5, rain: 0, wind: 0.2, lightning: 0 },
  rain: { cover: 0.98, dark: 0.65, overcast: 1, rain: 1, wind: 0.35, lightning: 0 },
  storm: { cover: 1, dark: 1, overcast: 1.2, rain: 1.4, wind: 1, lightning: 1 },
  snow: { cover: 0.9, dark: 0.2, overcast: 0.35, rain: 0, wind: 0.15, lightning: 0 },
};

/** Seconds of each channel's easing (time constant): the sky turns slowly, the rain starts quicker. */
const EASE: Readonly<WeatherChannels> = {
  cover: 10,
  dark: 10,
  overcast: 8,
  rain: 4,
  wind: 8,
  lightning: 3,
};

const KEYS = Object.keys(EASE) as (keyof WeatherChannels)[];

const now: WeatherChannels = { ...PRESETS.clear };
let preset: WeatherPreset = 'clear';
let forced: WeatherPreset | null = null;
let last = -1;
let snapNext = false;

/** Probe: force a preset (`null` = follow the weather again); `snap` jumps the channels at once (tests). */
export function forceWeather(p: WeatherPreset | null, snap = false): WeatherPreset | null {
  forced = p;
  snapNext = snap;
  return forced;
}

/** This frame's weather: our server schedule's (source.ts) outdoors, else the game's weather kind as a preset. */
function presetOf(state: EnvironmentState): WeatherPreset {
  const ours = sourcePreset();
  // our schedule outdoors; a continent with its own weather (Estia's envir rain) and indoor worlds keep the game's
  if (ours !== null && !state.weatherLocked && !state.indoor) return ours;
  return gamePresetOf(state);
}

/** The game's weather kind as a preset. */
function gamePresetOf(state: EnvironmentState): WeatherPreset {
  if (state.weather === 'rain') return 'rain';
  if (state.weather === 'snow') return 'snow';
  return 'clear';
}

/** Every frame (from rainMood.ts, inside oursEnvLight): the channels eased toward this frame's preset. */
export function stepWeather(state: EnvironmentState): Readonly<WeatherChannels> {
  const t = performance.now() / 1000;
  const dt = last < 0 ? 0 : Math.min(0.25, Math.max(0, t - last));
  last = t;
  const o = oursGraphics().effective();
  const ours = o.rainLook;
  // our server's weather is asked for only when something here reads it (no requests with these switches off)
  if (ours || o.skyClouds > 0) pollWeatherSource(state.weather);
  preset = forced ?? presetOf(state);
  const target = PRESETS[preset];
  // with Weather: Ours off only the cover follows, and only the game's weather (the clouds' old rule); everything else rests at 0
  const coverGoal = ours || forced !== null ? target.cover : PRESETS[gamePresetOf(state)].cover;
  for (const k of KEYS) {
    const goal = k === 'cover' ? coverGoal : ours ? target[k] : 0;
    const v = now[k];
    now[k] = snapNext ? goal : v + (goal - v) * (1 - Math.exp(-dt / EASE[k]));
    if (Math.abs(now[k] - goal) < 0.001) now[k] = goal;
  }
  snapNext = false;
  return now;
}

/** This frame's channels (read by the clouds, the wind, the rain). */
export function weatherChannels(): Readonly<WeatherChannels> {
  return now;
}

/** Probe. */
export function weatherDebug(): {
  preset: WeatherPreset;
  forced: WeatherPreset | null;
  channels: WeatherChannels;
} {
  const r = (x: number): number => Math.round(x * 1000) / 1000;
  const c = { ...now };
  for (const k of KEYS) c[k] = r(c[k]);
  return { preset, forced, channels: c };
}
