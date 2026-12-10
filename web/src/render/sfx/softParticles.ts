// Soft particles (the custom `RenderOptions.softParticles` switch, `Documents/Flyff/notes/graphics.md` 3b): spells, flames,
// smoke and particles fade out where they come close to what is behind them, instead of cutting a hard line through the
// ground or a wall.
//
// The effects draw into the frame target, so they cannot read its own depth (a feedback loop). The `depthCopy` pass
// (order 5.5: after the solid world, before the first effect) copies the frame's depth into a texture of its own
// (`RenderDevice.copySceneDepth`); the effect shaders read that copy with `softFade`. Water and effects drawn after the
// copy are not in it (an effect does not fade against the water surface).
//
// The uniforms are shared BY REFERENCE: every effect material spreads `SOFT_UNIFORMS` into its own map, and the pass
// writes them once per frame. Off: `softFade` returns exactly 1.0, so the picture is the original's.

import { Vector2, type Texture } from 'three';

/** Distance in metres over which an effect fades out in front of a surface. */
export const SOFT_DISTANCE = 0.5;

export const SOFT_UNIFORMS = {
  /** `1` while the frame has a depth copy and the switch is on, else `0`. */
  uSoftOn: { value: 0 },
  /** The copy of the frame's depth (a `DepthTexture`, the frame's size). */
  uSceneDepth: { value: null as Texture | null },
  /** The camera's near and far planes. */
  uSoftNearFar: { value: new Vector2(1, 1000) },
};

/**
 * `softFade(soft)`: 0 at the surface behind the fragment, 1 at `soft` metres or more in front of it (billboards);
 * `softFadeAt(soft, world)`: the same for any surface, flat ones exempt (rings and circles on the ground).
 */
export const SOFT_GLSL = /* glsl */ `
uniform float uSoftOn;
uniform highp sampler2D uSceneDepth;
uniform vec2 uSoftNearFar;
float softViewZ(float d) {
  float n = uSoftNearFar.x;
  float f = uSoftNearFar.y;
  return 2.0 * n * f / (f + n - (d * 2.0 - 1.0) * (f - n));
}
float softFade(float soft) {
  if (uSoftOn < 0.5) return 1.0;
  float d = texelFetch(uSceneDepth, ivec2(gl_FragCoord.xy), 0).r;
  if (d >= 1.0) return 1.0;
  return clamp((softViewZ(d) - softViewZ(gl_FragCoord.z)) / soft, 0.0, 1.0);
}
// The same for a surface at world (its world-space position): only upright and camera-facing surfaces fade. A ring or a
// magic circle lying flat on the ground is within soft of it everywhere and would lose its whole strength, so a surface whose
// normal is nearly vertical (from the screen derivatives of its position) keeps it.
float softFadeAt(float soft, vec3 world) {
  if (uSoftOn < 0.5) return 1.0;
  vec3 n = normalize(cross(dFdx(world), dFdy(world)));
  float upright = 1.0 - smoothstep(0.6, 0.85, abs(n.y));
  return mix(1.0, softFade(soft), upright);
}
`;

/** The pass's per-frame update: `depth` = the copy of this frame (`null` = off or no copy). */
export function setSoftDepth(depth: Texture | null, near: number, far: number): void {
  SOFT_UNIFORMS.uSoftOn.value = depth ? 1 : 0;
  SOFT_UNIFORMS.uSceneDepth.value = depth;
  SOFT_UNIFORMS.uSoftNearFar.value.set(near, far);
}
