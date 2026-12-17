// Ours, not upstream's: a smooth sun for the LIGHTING (Phase 4b step 4d). Upstream lights models and the ground with the original's sun
// angle (`render/env/sunMoon.ts`, KEEP-QUIRK), a formula in three pieces that do not meet:
//
//   17:59  -80.3 deg (light almost straight down)   ->   18:00   -6.8 deg (almost flat): flat ground loses its sun at once
//   19:59  -46.8 deg                                ->   20:00  -79.2 deg
//    6:59  -73.3 deg                                ->    7:00  -86.2 deg
//
// The user saw the scene "change abruptly" at the day / night change (2026-12-14). With this on, each piece is extended past its end and
// the two are blended over SEAM hours centred on the seam: upstream's angle everywhere else, a gradual swing at the seams. The light
// table (colours) is already lerped by the minute upstream; only the direction is touched. The sky's sun and moon quads keep his angle (with One sun they follow ours: sunShadow.ts).
//
// Also eased over real time (ease.ts): a continent border, where upstream switches the direction at once, turns over about a second.
//
// Hook: upstream's `WorldScene.update` returns `oursEnvLight(state, toEnvLight(state))` (the ours: line of step 3, extended).

import { oursRainMood } from './weather/rainMood';
import type { EnvLight } from '../../render/gl/materials/env';
import type { EnvironmentState } from '../../render/env/environment';
import { lightDirLH } from '../../render/env/sunMoon';
import { Vector3 } from 'three';
import { EasedDirection, EasedValue } from './ease';
import { celestialLight, HANDOVER_EASE_MS, setMoonStrength } from './sunShadow';
import { oursGraphics } from './store';
import { DARK_AMBIENT, DARK_DIRECT, DARK_FOG, setNightDark } from './nightDark';

/** Width of the blend around each seam, in game hours. */
export const SEAM = 1;

/** Hours 7..17 (and past): `(h * 3600) * 0.00015 - 90` with `h` in fractional hours. */
const dayPiece = (h: number): number => h * 3600 * 0.00015 - 90;
/** Hours 18..19: `-t^2 / 2500 + 45`, `t` = minutes from noon. */
const duskPiece = (h: number): number => {
  const t = h * 60 - 720;
  return -(t * t) / 2500 + 45;
};
/** Hours 20..24 and 1..6: `(nS * 3600) * 0.00015 - 90`, `nS` counting on past midnight (1 -> 25). */
const nightPiece = (h: number): number => (h < 12 ? h + 24 : h) * 3600 * 0.00015 - 90;

function smoothstep(e0: number, e1: number, x: number): number {
  const k = Math.min(1, Math.max(0, (x - e0) / (e1 - e0)));
  return k * k * (3 - 2 * k);
}

/** The sun angle at fractional game hour `h` (1..25), blended over the seams at 7, 18 and 20. */
export function smoothSunAngle(h: number): number {
  const half = SEAM / 2;
  const blendAt = (seam: number, a: (h: number) => number, b: (h: number) => number): number =>
    a(h) + (b(h) - a(h)) * smoothstep(seam - half, seam + half, h);
  if (h >= 7 - half && h < 7 + half) return blendAt(7, nightPiece, dayPiece);
  if (h >= 18 - half && h < 18 + half) return blendAt(18, dayPiece, duskPiece);
  if (h >= 20 - half && h < 20 + half) return blendAt(20, duskPiece, nightPiece);
  if (h >= 7 && h < 18) return dayPiece(h);
  if (h >= 18 && h < 20) return duskPiece(h);
  return nightPiece(h);
}

// ---- Night darkness (the user, 2026-12-14: "night time reads as night, but it just isnt dark... i want to keep that moonlight look")
//
// A slider 0..10 (0 = as before). At night (the sky schedule's night weight, so dusk and dawn glide) the shade and the fog / clear colour
// go darker while the direct light (the moon's, with One sun) mostly stays: moonlit faces keep their light, everything else sinks. The
// painted night sky and our night sky darken with it (`oursNightDark`, read by clouds/backdrop.ts and clouds/nightSky.ts); the clouds
// follow by themselves (they take the frame's ambient and fog). Night lights stand out more. Outdoor light only.

/** `WorldScene.update`: upstream's light, with the direction from the smooth angle when ours is on (outdoor light only), and darker
 * nights when "Night darkness" is up. */
export function oursEnvLight(state: EnvironmentState, light: EnvLight): EnvLight {
  return oursRainMood(state, nightLight(state, light)); // the rain's overcast mood on top (weather/rainMood.ts)
}

function nightLight(state: EnvironmentState, light: EnvLight): EnvLight {
  const out = smoothLight(state, light);
  const level = Math.min(10, Math.max(0, oursGraphics().effective().nightDark));
  // the frame's own sky schedule (environment.ts builds it once a frame)
  let night = 0;
  if (level > 0 && state.lightCase === 3) {
    for (const l of state.sky.layers) if (l.kind === 'night') night = l.weight / 255;
  }
  const k = (level / 10) * night;
  setNightDark(k);
  if (k <= 0.001) return out;
  return {
    ...out,
    amb: scaled(out.amb, 1 - DARK_AMBIENT * k),
    fogColor: scaled(out.fogColor, 1 - DARK_FOG * k),
    dif: scaled(out.dif, 1 - DARK_DIRECT * k),
  };
}

const scaled = (c: readonly [number, number, number], f: number): [number, number, number] => [
  c[0] * f,
  c[1] * f,
  c[2] * f,
];

function smoothLight(state: EnvironmentState, light: EnvLight): EnvLight {
  const o = oursGraphics().effective();
  lastBody = null;
  // our moon casts shadows whatever "One sun" is (sunShadow.ts): its strength follows Moonlight only while One sun is on (review batch 3:
  // it was set only then, so it kept the last value after One sun went off)
  const m = moonlight(o.moonLevel);
  setMoonStrength(o.oneSun ? 0.35 + 0.6 * m : 0.55);
  // a later switch-on eases quickly, not over the handover time (review batch 3)
  if (!o.oneSun || state.lightCase !== 3) lastHandBody = null;
  if (!o.smoothSun && !o.oneSun) return light;
  let target = light.dirThree;
  let dif = light.dif;
  let amb = light.amb;
  const outdoor = state.lightCase === 3;
  const h = state.hour + state.min / 60 + state.sec / 3600;
  let upY = 0; // > 0: One sun scales the direct light (below)
  let night = 0;
  if (outdoor && o.oneSun) {
    // L3, one sun: the light comes from our sun or moon, the one the shadows and the sky's disc follow (sunShadow.ts celestialLight)
    const d = celestialLight(h, tmp, bodyDir);
    target = [tmp.x, tmp.y, tmp.z];
    // upstream's light stands almost overhead: keep flat ground as bright as his (the direct term scaled by the ratio of the two
    // lights' heights), so the sun's angle adds contrast on slopes and models instead of darkening the world. His height from the
    // smooth angle: his own jumps at 18:00 (-80 -> -7 deg), which dropped the light to ~43 % in one frame (review batch 3)
    // (scaled below, by the EASED direction's height: the target stands at 32 deg near rise and set while the eased light passes almost
    // overhead during the handover swing, which flared flat ground for seconds; review batch 3, second pass)
    upY = Math.max(0.05, -lightDirLH(smoothSunAngle(h))[1]);
    if (d.body !== lastHandBody) {
      // the handover (sun <-> moon): the light swings over as slowly as the shadows do (sunShadow.ts), so they keep agreeing
      if (lastHandBody !== null) handoverUntil = performance.now() + 2 * HANDOVER_EASE_MS;
      lastHandBody = d.body;
    }
    lastBody = d.body;
    // moonlight (the user, 2026-12-14: "that dramatic dark night, but illuminated by the large moon"): at night the direct light is the
    // moon's own, cool blue-white, and the ambient goes darker by as much; both eased over the dusk / dawn handover
    night = nightness.step(d.body === 'moon' ? 1 : 0);
  } else if (outdoor && o.smoothSun) {
    const d = lightDirLH(smoothSunAngle(h));
    target = [d[0], d[1], -d[2]];
  }
  // an indoor world without a light direction keeps it (no diffuse term)
  if (Math.hypot(target[0], target[1], target[2]) < 1e-6) return light;
  // eased over real time: a continent border (upstream blends its colours over 2 s, the direction at once) turns gradually
  const slow = o.oneSun && outdoor && performance.now() < handoverUntil;
  const dir = eased.step(target, [0, -1, 0], slow ? HANDOVER_EASE_MS : undefined);
  if (upY > 0) {
    const ourY = Math.max(0.05, -dir[1]);
    const k = Math.min(1.4, Math.max(0.6, upY / ourY));
    dif = [light.dif[0] * k, light.dif[1] * k, light.dif[2] * k];
    if (night > 0.001) {
      const up = Math.max(0, -dir[1]); // the moon's height: low moon, less light
      const lit = m * (0.4 + 0.6 * Math.min(1, up / 0.5));
      dif = [
        dif[0] + (MOON_COLOR[0] * lit - dif[0]) * night,
        dif[1] + (MOON_COLOR[1] * lit - dif[1]) * night,
        dif[2] + (MOON_COLOR[2] * lit - dif[2]) * night,
      ];
      const dark = 1 - 0.45 * m * night;
      amb = [light.amb[0] * dark, light.amb[1] * dark, light.amb[2] * dark];
    }
  }
  lastLight = { ...light, dirThree: dir, dif, amb };
  lastCalls++;
  return lastLight;
}

const tmp = new Vector3();
/** Where our body itself stands (no tilt limit): the sky's disc. */
const bodyDir = new Vector3();
let lastHandBody: 'sun' | 'moon' | null = null;
let handoverUntil = 0;
let lastLight: EnvLight | null = null;
let lastCalls = 0;

/** Probe: the light our hook handed out last, and how many times it ran. */
export function lightDebug(): {
  calls: number;
  dif?: number[];
  amb?: number[];
  dir?: number[];
  disc?: string | null;
} {
  const r = (v: readonly number[]): number[] => v.map((x) => Math.round(x * 100) / 100);
  const b = oursSkyBody();
  const disc = b ? `${b.body} ${r(b.centre).join(',')}` : null; // the sky's sun / moon (LH sky-view metres, y = height)
  return lastLight
    ? {
        calls: lastCalls,
        dif: r(lastLight.dif),
        amb: r(lastLight.amb),
        dir: r(lastLight.dirThree),
        disc,
      }
    : { calls: lastCalls, disc };
}
const nightness = new EasedValue();

/** The moon's light colour (cool blue-white) at full moonlight. */
const MOON_COLOR: readonly [number, number, number] = [0.62, 0.72, 1.05];

/** The Moonlight slider step 0..10 as 0..1 (default 6). */
export function moonlight(level: number): number {
  return Math.min(10, Math.max(0, Math.round(level))) / 10;
}
let lastBody: 'sun' | 'moon' | null = null;

/**
 * `sky/Sky.ts` (ours: lines): with "One sun", where the sky draws its body: our sun or moon, LH sky-view metres at the quads' distance
 * (30), and which one; `null` = upstream's own angle and body. The body's own path (celestialLight's `bodyOut`), not the light's eased
 * direction: that swings across the sky at the handover (review batch 3: the new moon appeared where the sun set and slid over).
 */
export function oursSkyBody(): { body: 'sun' | 'moon'; centre: [number, number, number] } | null {
  if (!oursGraphics().effective().oneSun || lastBody === null) return null;
  const d = bodyDir;
  // the body stands opposite the light's travel; three.js -> LH mirrors z
  return { body: lastBody, centre: [-d.x * 30, -d.y * 30, d.z * 30] };
}

const eased = new EasedDirection();

/** `sky/LensFlare.ts`: with "One sun", the flare's sun position (our sun, LH sky-view metres); `null` = upstream's angle. */
export function oursFlareSun(): [number, number, number] | null {
  const b = oursSkyBody();
  return b?.body === 'sun' ? b.centre : null;
}

/** `sky/LensFlare.ts`: with "One sun", whether the flare may show (our sun is up, not near the horizon); `null` = upstream's window. */
export function oursFlareWindow(): boolean | null {
  const b = oursSkyBody();
  if (b === null) return null;
  // the centre's height over the quads' distance (30) is the sine of the sun's elevation: no flare below about 12 degrees
  return b.body === 'sun' && b.centre[1] / 30 > 0.2;
}
