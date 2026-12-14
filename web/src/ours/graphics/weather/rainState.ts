// Ours, not upstream's: the rain of this frame, shared by the rain look (rainStreaks.ts), the mood (rainMood.ts) and the wet surfaces
// (wetGlsl.ts in the terrain and model patches). Imports only three.js, on purpose: modelPatch.ts and terrainPatch.ts read these
// uniforms, and they are imported by upstream's material code (an import cycle breaks the boot; see nightDark.ts).
//
//   amount   0..1, how hard it rains now: eased toward 1 while the weather is rain, toward 0 otherwise (a few seconds)
//   wet      0..1, how wet the world is: rises while it rains (full after ~2 minutes), dries slowly after (~5 minutes)

import { Matrix4, type Texture } from 'three';

/** The shared uniforms of the wet surfaces (every terrain and model material holds these objects). */
export const rainUniforms = {
  /** Rain falling now, 0..1 (the ripples). */
  uOursRain: { value: 0 },
  /** Wetness, 0..1 (darker, glossy surfaces, puddles); 0 with Wet ground off. */
  uOursWet: { value: 0 },
  /** Seconds, wrapped (the ripples' clock). */
  uOursRainTime: { value: 0 },
  /** The puddles' mirror (puddleReflect.ts): on, the texture, world -> its uv, the height it mirrors at. */
  uOursPudOn: { value: 0 },
  uOursPudRefl: { value: null as Texture | null },
  uOursPudMatrix: { value: new Matrix4() },
  uOursPudH: { value: 0 },
};

/** The painted sky's rain grey (clouds/backdrop.ts): rgb = the rain-grey fog colour, a = how much (0 = the painting as it is). */
export const rainSkyGrey = { value: [0, 0, 0, 0] as [number, number, number, number] };

let player: readonly [number, number, number] | null = null;
let groundY = 0;

/** The active mover's position (LH) and the terrain's height under it (0 where no land is loaded), from upstream's weather update
 * (render/sky/Weather.ts). */
export function setRainPlayer(p: readonly [number, number, number], ground: number): void {
  player = p;
  groundY = ground;
}

export function rainPlayer(): readonly [number, number, number] | null {
  return player;
}

/** The terrain's height under the player. */
export function rainGroundY(): number {
  return groundY;
}

let amount = 0;
let wet = 0;

/** How hard it rains now, 0..1 (0 with Rain: Ours off or no rain). */
export function oursRainAmount(): number {
  return amount;
}

/** How wet the world is, 0..1. */
export function oursWetness(): number {
  return wet;
}

export function setRainState(a: number, w: number): void {
  amount = Math.min(1, Math.max(0, a));
  wet = Math.min(1, Math.max(0, w));
}
