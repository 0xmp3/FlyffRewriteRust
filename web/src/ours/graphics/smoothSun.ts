// Ours, not upstream's: a smooth sun for the LIGHTING (Phase 4b step 4d). Upstream lights models and the ground with the original's sun
// angle (`render/env/sunMoon.ts`, KEEP-QUIRK), a formula in three pieces that do not meet:
//
//   17:59  -80.3 deg (light almost straight down)   ->   18:00   -6.8 deg (almost flat): flat ground loses its sun at once
//   19:59  -46.8 deg                                ->   20:00  -79.2 deg
//    6:59  -73.3 deg                                ->    7:00  -86.2 deg
//
// The user saw the scene "change abruptly" at the day / night change (2026-12-14). With this on, each piece is extended past its end and
// the two are blended over SEAM hours centred on the seam: upstream's angle everywhere else, a gradual swing at the seams. The light
// table (colours) is already lerped by the minute upstream; only the direction is touched. The sky's sun and moon quads keep his angle.
//
// Also eased over real time (ease.ts): a continent border, where upstream switches the direction at once, turns over about a second.
//
// Hook: upstream's `WorldScene.update` returns `oursEnvLight(state, toEnvLight(state))` (the ours: line of step 3, extended).

import type { EnvLight } from '../../render/gl/materials/env';
import type { EnvironmentState } from '../../render/env/environment';
import { lightDirLH } from '../../render/env/sunMoon';
import { Vector3 } from 'three';
import { EasedDirection } from './ease';
import { celestialLight } from './sunShadow';
import { oursGraphics } from './store';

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

/** `WorldScene.update`: upstream's light, with the direction from the smooth angle when ours is on (outdoor light only). */
export function oursEnvLight(state: EnvironmentState, light: EnvLight): EnvLight {
  const o = oursGraphics().effective();
  lastBody = null;
  if (!o.smoothSun && !o.oneSun) return light;
  let target = light.dirThree;
  let dif = light.dif;
  const outdoor = state.lightCase === 3;
  const h = state.hour + state.min / 60 + state.sec / 3600;
  if (outdoor && o.oneSun) {
    // L3, one sun: the light comes from our sun or moon, the one the shadows and the sky's disc follow (sunShadow.ts celestialLight)
    const d = celestialLight(h, tmp);
    target = [tmp.x, tmp.y, tmp.z];
    // upstream's light stands almost overhead: keep flat ground as bright as his (the direct term scaled by the ratio of the two
    // lights' heights), so the sun's angle adds contrast on slopes and models instead of darkening the world
    const upY = Math.max(0.05, -light.dirThree[1]);
    const ourY = Math.max(0.05, -tmp.y);
    const k = Math.min(1.4, Math.max(0.6, upY / ourY));
    dif = [light.dif[0] * k, light.dif[1] * k, light.dif[2] * k];
    lastBody = d.body;
  } else if (outdoor && o.smoothSun) {
    const d = lightDirLH(smoothSunAngle(h));
    target = [d[0], d[1], -d[2]];
  }
  // an indoor world without a light direction keeps it (no diffuse term)
  if (Math.hypot(target[0], target[1], target[2]) < 1e-6) return light;
  // eased over real time: a continent border (upstream blends its colours over 2 s, the direction at once) turns gradually
  const dir = eased.step(target, [0, -1, 0]);
  return { ...light, dirThree: dir, dif };
}

const tmp = new Vector3();
let lastBody: 'sun' | 'moon' | null = null;

/**
 * `sky/Sky.ts` (ours: lines): with "One sun", where the sky draws its body: our sun or moon, LH sky-view metres at the quads' distance
 * (30), and which one; `null` = upstream's own angle and body. Follows the lighting's eased direction, so the disc, the light and the
 * shadows agree.
 */
export function oursSkyBody(): { body: 'sun' | 'moon'; centre: [number, number, number] } | null {
  if (!oursGraphics().effective().oneSun || lastBody === null) return null;
  const d = eased.current();
  // the body stands opposite the light's travel; three.js -> LH mirrors z
  return { body: lastBody, centre: [-d[0] * 30, -d[1] * 30, d[2] * 30] };
}

const eased = new EasedDirection();
