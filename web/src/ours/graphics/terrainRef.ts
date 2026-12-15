// Ours, not upstream's: upstream's terrain (`render/terrain/Terrain.ts`), registered by `WorldScene`'s constructor (one `ours:`
// line). Upstream draws the ground in a scene of its own (pass `terrain`) and the water in another (pass `water`), apart from the
// shared model scene our passes draw: the depth from the game camera (viewDepth.ts) needs the ground, the water reflection
// (water.ts) the ground and the water meshes. Read only.

import type { Scene } from 'three';

export interface TerrainLike {
  readonly scene: Scene;
  readonly waterScene: Scene;
  /** The CPU height field (LH coordinates: z positive = world -z); bilinear, 0 off the resident lands. */
  readonly field?: { heightAt(x: number, z: number): number };
}

let terrain: WeakRef<TerrainLike> | null = null;

/** `WorldScene`'s constructor: its terrain. */
export function registerTerrain(t: TerrainLike): void {
  terrain = new WeakRef(t);
}

/** The latest world's terrain, `null` before a world. */
export function terrainScenes(): TerrainLike | null {
  return terrain?.deref() ?? null;
}
