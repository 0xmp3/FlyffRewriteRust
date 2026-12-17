// Ours, not upstream's: "View distance" and "See far when high" (the user, 2026-12-14: draw distance after the pop-in; measurements,
// shots and options in Documents\Flyff\notes\draw-distance.md; graphics review batch 8, 2026-12-15: B76-B80).
//
// Upstream, like the original client: far plane 512 m, Madrigal fog 70 -> 400 m, terrain detail steps 128 / 256 / 512 m (Terrain view
// Medium, MPU 4), 3 x 3 lands of 512 m resident and drawn, props cut per class from the camera in 3-D. From the ground the fog hides
// most of it; from the board at the 200 m ceiling the ground is a white void and towns vanish (every prop is farther than its class range).
//
//   * View distance: Game (upstream) / Far (far plane 1024 m, fog end at least 700 m from 120 m, terrain steps x2, one more ring of
//     lands loaded AND drawn) / Max (1536 m, fog to at least 1100 m from 200 m, terrain steps x3, one more ring).
//   * See far when high: fog start / end, the props' ranges and the terrain steps grow with the camera's height above the ground under
//     the own mover (up to 250 m; eased, so a camera swinging out over a cliff or the cloud sea does not pump the fog): at the ceiling the
//     fog ends ~500 m further and towns stay under the board. On the ground: no change (the ring is loaded, ready for take-off).
//
// The fog floor comes before the rain's overcast mood, so rain still closes the fog in (B77). Indoor worlds (dungeons) keep their own fog,
// far plane, steps, prop ranges and lands. Everything is live (the land ring at the streamer's next evaluation, <= 250 ms).
//
// Hooks (each marked ours:): the far plane in `render/camera.ts` `update`; the fog in `render/world/WorldScene.ts` (the env light
// line, before `oursEnvLight`); the terrain steps and the drawn ring in `render/terrain/Terrain.ts`; the loaded ring and the prefetch in
// `render/terrain/streaming.ts`; the sim for the ground height in `game/loop.ts`; the props' ranges in `objectRange.ts` (ours).

import type { EnvLight } from '../../render/gl/materials/env';
import { oursGraphics } from './store';

/** The `viewDistance` choices. */
export const VIEW_DISTANCE = { game: 0, far: 1, max: 2 } as const;

/** Upstream's far plane (`render/camera.ts` FAR_PLANE). */
const BASE_FAR = 512;
/** The camera height above the ground that counts, at most. */
const MAX_HEIGHT = 250;
/** Easing of the height (seconds): a camera swinging out over a drop must not change fog, steps and ranges in one frame (B78). */
const HEIGHT_TAU_S = 0.35;

/** What a mode does. */
export interface ViewProfile {
  readonly far: number;
  readonly fogStartMin: number;
  readonly fogEndMin: number;
  readonly terrainScale: number;
  readonly extraLands: number;
}

const GAME: ViewProfile = Object.freeze({
  far: BASE_FAR,
  fogStartMin: 0,
  fogEndMin: 0,
  terrainScale: 1,
  extraLands: 0,
});
const PROFILES: readonly ViewProfile[] = [
  GAME,
  Object.freeze({ far: 1024, fogStartMin: 120, fogEndMin: 700, terrainScale: 2, extraLands: 1 }),
  Object.freeze({ far: 1536, fogStartMin: 200, fogEndMin: 1100, terrainScale: 3, extraLands: 1 }),
];

export function profileOf(mode: number): ViewProfile {
  return PROFILES[mode] ?? GAME;
}

// ---- the viewer: the camera's height above the terrain under the own mover (the sim's `landHeight`, registered by the game loop)
interface GroundSource {
  landHeight(x: number, z: number): number | undefined;
}
let sim: WeakRef<GroundSource> | null = null;
let ownGround = Number.NaN;
let cameraY = Number.NaN;
let indoor = false;
/** The eased height above the ground (metres, before the 20 m that do not count), and when it was last eased. */
let eased = 0;
let easedAt = Number.NaN;
/** The far plane wanted by the last fog computation. */
let wantFar = BASE_FAR;
/** The terrain step factor in use (hysteresis: B79). */
let stepK = 1;

/** `game/loop.ts`, every iteration: the sim (a new one after a world change: the old world's height and far plane are dropped). */
export function oursViewSim(s: GroundSource): void {
  if (sim?.deref() === s) return;
  sim = new WeakRef(s);
  eased = 0;
  easedAt = Number.NaN;
  wantFar = BASE_FAR;
}

/** The camera's height above the ground (0 when unknown, on the ground, indoors, or the switch is off). */
export function viewerHeight(): number {
  if (indoor || !oursGraphics().effective().viewHeight) return 0;
  // the first 20 m do not count: the follow camera sits a few metres above the player on the ground
  return Math.min(MAX_HEIGHT, Math.max(0, eased - 20));
}

/** The fog of a mode and a height above the ground (pure: tests and the probe). */
export function fogFor(start: number, end: number, mode: number, height: number): [number, number] {
  const p = profileOf(mode);
  const s = Math.max(start, p.fogStartMin) + 0.8 * height;
  const e = Math.max(end, p.fogEndMin) + 2.5 * height;
  return [s, Math.max(e, s + 10)];
}

/** Eases the raw height towards `raw` (time-based; a first sample or a jump after a pause is taken as it is). */
function easeHeight(raw: number): void {
  const now = performance.now();
  const dt = (now - easedAt) / 1000;
  eased =
    Number.isFinite(dt) && dt >= 0 && dt < 1
      ? eased + (raw - eased) * (1 - Math.exp(-dt / HEIGHT_TAU_S))
      : raw;
  easedAt = now;
}

/**
 * `WorldScene.update`: the frame's fog through our view distance, BEFORE the rain mood (which then closes it in, B77). Indoor worlds
 * and Game on the ground: unchanged. `active` = the own mover (LH), whose ground the height is measured from (B78).
 */
export function oursViewFog(
  light: EnvLight,
  cameraPos: readonly number[],
  active: readonly number[],
  isIndoor: boolean,
): EnvLight {
  cameraY = cameraPos[1] ?? Number.NaN;
  indoor = isIndoor;
  const on = oursGraphics().effective().viewHeight && !indoor;
  const g = on ? sim?.deref()?.landHeight(active[0] ?? 0, active[2] ?? 0) : undefined;
  ownGround = g !== undefined && Number.isFinite(g) ? g : Number.NaN;
  easeHeight(
    on && Number.isFinite(ownGround) && Number.isFinite(cameraY)
      ? Math.max(0, cameraY - ownGround)
      : 0,
  );
  const mode = oursGraphics().effective().viewDistance;
  const h = viewerHeight();
  if (indoor || (mode === VIEW_DISTANCE.game && h <= 0)) {
    wantFar = BASE_FAR;
    return light;
  }
  const [fogStart, fogEnd] = fogFor(light.fogStart, light.fogEnd, mode, h);
  wantFar = Math.max(profileOf(mode).far, Math.ceil((fogEnd + 64) / 64) * 64);
  return { ...light, fogStart, fogEnd };
}

/** `RenderCamera.update`: the far plane (upstream's 512 m unless ours is on). */
export function oursFarPlane(base: number): number {
  return indoor ? base : Math.max(base, wantFar);
}

/**
 * `Terrain`: the detail steps scaled by the mode or the height, whichever reaches further (B79: multiplied, Max at 250 m gave x8.9),
 * in quarter steps with hysteresis (a bobbing camera at a step's edge would rebuild every drawn land's indices each flip).
 */
export function oursTerrainSteps(
  r: readonly [number, number, number],
  isIndoor: boolean,
): readonly [number, number, number] {
  if (isIndoor) return r;
  const raw = Math.max(
    profileOf(oursGraphics().effective().viewDistance).terrainScale,
    1 + viewerHeight() / 128,
  );
  if (Math.abs(raw - stepK) >= 0.2) stepK = Math.max(1, Math.round(raw * 4) / 4);
  return stepK === 1 ? r : [r[0] * stepK, r[1] * stepK, r[2] * stepK];
}

/** `TerrainStreamer` (loaded + prefetched) and `Terrain.update` (drawn): the ring of lands. Indoors: upstream's. */
export function oursLandRadius(r: number, isIndoor = indoor): number {
  if (isIndoor) return r;
  const o = oursGraphics().effective();
  const extra = Math.max(profileOf(o.viewDistance).extraLands, o.viewHeight ? 1 : 0);
  return r + extra;
}

/** `objectRange.ts`: the extra metres of a prop's range for the camera's height, and the cap below the far plane. */
export function propAllowance(): number {
  return viewerHeight();
}
export function propCap(): number {
  return oursFarPlane(BASE_FAR) - 32;
}

/** `ours.graphics.state().view`. */
export function viewDebug(): {
  far: number;
  height: number;
  ownGround: number;
  cameraY: number;
  indoor: boolean;
  steps: number;
} {
  return {
    far: oursFarPlane(BASE_FAR),
    height: viewerHeight(),
    ownGround,
    cameraY,
    indoor,
    steps: stepK,
  };
}
