// Ours, not upstream's: "View distance" and "See far when high" (the user, 2026-12-14: draw distance after the pop-in; measurements,
// shots and options in Documents\Flyff\notes\draw-distance.md).
//
// Upstream, like the original client: far plane 512 m, Madrigal fog 70 -> 400 m, terrain detail steps 128 / 256 / 512 m (Terrain view
// Medium, MPU 4), 3 x 3 lands of 512 m resident, props cut per class from the camera in 3-D. From the ground the fog hides most of it;
// from the board at the 200 m ceiling the ground is a white void and towns vanish (every prop is farther than its class range).
//
//   * View distance: Game (upstream) / Far (far plane 1024 m, fog end at least 700 m from 120 m, terrain steps x2, one more ring of
//     lands) / Max (1536 m, fog to at least 1100 m from 200 m, terrain steps x3, one more ring).
//   * See far when high: fog start / end, the props' ranges and the terrain steps grow with the camera's height above the ground under
//     the own mover (up to 250 m): at the ceiling the fog ends ~500 m further and towns stay under the board. On the ground: no change.
//
// Indoor worlds (dungeons) keep their own fog. Everything is live (the land ring at the streamer's next evaluation, <= 250 ms).
//
// Hooks (each marked ours:): the far plane in `render/camera.ts` `update`; the fog in `render/world/WorldScene.ts` (the env light
// line, after `oursEnvLight`); the terrain steps (`levelRanges` calls in `render/terrain/Terrain.ts`); the land ring in
// `render/terrain/streaming.ts` `update`; the sim for the ground height in `game/loop.ts`; the props' ranges in `objectRange.ts` (ours).

import type { EnvLight } from '../../render/gl/materials/env';
import { oursGraphics } from './store';

/** The `viewDistance` choices. */
export const VIEW_DISTANCE = { game: 0, far: 1, max: 2 } as const;

/** Upstream's far plane (`render/camera.ts` FAR_PLANE). */
const BASE_FAR = 512;
/** The camera height above the ground that counts, at most. */
const MAX_HEIGHT = 250;

/** What a mode does. */
export interface ViewProfile {
  readonly far: number;
  readonly fogStartMin: number;
  readonly fogEndMin: number;
  readonly terrainScale: number;
  readonly extraLands: number;
}

export function profileOf(mode: number): ViewProfile {
  if (mode === VIEW_DISTANCE.max) return { far: 1536, fogStartMin: 200, fogEndMin: 1100, terrainScale: 3, extraLands: 1 };
  if (mode === VIEW_DISTANCE.far) return { far: 1024, fogStartMin: 120, fogEndMin: 700, terrainScale: 2, extraLands: 1 };
  return { far: BASE_FAR, fogStartMin: 0, fogEndMin: 0, terrainScale: 1, extraLands: 0 };
}

// ---- the viewer: the camera's height above the terrain under it (the sim's `landHeight`, registered by the game loop)
interface GroundSource {
  landHeight(x: number, z: number): number | undefined;
}
let sim: WeakRef<GroundSource> | null = null;
let ownGround = Number.NaN;
let cameraY = Number.NaN;
let indoor = false;
/** The far plane wanted by the last fog computation. */
let wantFar = BASE_FAR;

/** `game/loop.ts`, every iteration: the sim (a new one after a world change). */
export function oursViewSim(s: GroundSource): void {
  if (sim?.deref() !== s) sim = new WeakRef(s);
}

/** The camera's height above the ground (0 when unknown, on the ground, or the switch is off). */
export function viewerHeight(): number {
  if (!oursGraphics().effective().viewHeight) return 0;
  if (!Number.isFinite(ownGround) || !Number.isFinite(cameraY)) return 0;
  // the first 20 m do not count: the follow camera sits a few metres above the player on the ground
  return Math.min(MAX_HEIGHT, Math.max(0, cameraY - ownGround - 20));
}

/** The fog of a mode and a height above the ground (pure: tests and the probe). */
export function fogFor(start: number, end: number, mode: number, height: number): [number, number] {
  const p = profileOf(mode);
  const s = Math.max(start, p.fogStartMin) + 0.8 * height;
  const e = Math.max(end, p.fogEndMin) + 2.5 * height;
  return [s, Math.max(e, s + 10)];
}

/** `WorldScene.update`: the frame's fog through our view distance (indoor worlds and Game on the ground: unchanged). */
export function oursViewFog(light: EnvLight, cameraPos: readonly number[], isIndoor: boolean): EnvLight {
  cameraY = cameraPos[1] ?? Number.NaN;
  const g = oursGraphics().effective().viewHeight ? sim?.deref()?.landHeight(cameraPos[0] ?? 0, cameraPos[2] ?? 0) : undefined;
  ownGround = g !== undefined && Number.isFinite(g) ? g : Number.NaN;
  indoor = isIndoor;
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

/** `Terrain`: the detail steps scaled by the mode and the height. */
export function oursTerrainSteps(r: readonly [number, number, number]): readonly [number, number, number] {
  if (indoor) return r;
  // quantized to quarter steps: a climbing camera would otherwise change the steps (and rebuild patches) every frame
  const k = Math.round(profileOf(oursGraphics().effective().viewDistance).terrainScale * (1 + viewerHeight() / 128) * 4) / 4;
  return k === 1 ? r : [r[0] * k, r[1] * k, r[2] * k];
}

/** `TerrainStreamer.update`: the ring of resident lands. */
export function oursLandRadius(r: number): number {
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
export function viewDebug(): { far: number; height: number; ownGround: number; cameraY: number; indoor: boolean } {
  return { far: oursFarPlane(BASE_FAR), height: viewerHeight(), ownGround, cameraY, indoor };
}
