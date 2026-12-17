// Ours, not upstream's: "Object range" (how far props are drawn) and "Fade in at the edge" (the user, 2026-12-14: small things like
// the Flaris mushrooms appear and vanish with distance; Low Object Range shows it plainly).
//
// Upstream, like the original client, draws a static object only within the distance of its model's class (`MD_FAR / MID / NEAR /
// FIX`) for the Object Range option (`render/objects/distanceTable.ts` `F_DISTANT`, World3D.cpp:672-682): small props (class NEAR:
// mushrooms, rocks, grass tufts, fences, lamps) 40 / 60 / 70 m from the camera on Low / Medium / High, large ones (FAR: trees, houses)
// 150 / 250 / 400 m. Beyond it the object is gone in one frame. Measured 2026-12-14 around Flaris: 2,022 NEAR and 2,727 FAR placements,
// no MID.
//
// Two parts, each its own switch:
//   * the range: Game x1 (upstream), Far (NEAR x2.5, MID x1.6), Max (NEAR x4, MID x2.5, FAR x1.6); capped below the far plane;
//   * the edge: the last 20 % (at least 10 m) of the range dissolves with a screen-door dither instead of a cut, so an object comes in
//     over a few steps. In the model shader (modelPatch.ts) of instanced static objects, which carry their class in a one-value
//     attribute `aOursRange` (class + 1; 0 = WebGL's default = no fade), like the wind's `aOursSway`. Objects drawn one by one (animated
//     or skinned props, the windmills) keep the hard cut.
//
// Hooks (ours:): the limit line in `StaticObjects.update` (`oursCullDistance`), the option key there (`oursRangeKey`), and `tagRange`
// next to `tagSway` in `StaticObjects.buildGroups`.

import { InstancedBufferAttribute, type BufferGeometry } from 'three';
import { cullDistance } from '../../render/objects/distanceTable';
import { oursGraphics } from './store';
import { propAllowance, propCap } from './viewDistance';

/** The `objectRange` choices. */
export const OBJECT_RANGE = { game: 0, far: 1, max: 2 } as const;

/** The factor per class `[FAR, MID, NEAR, FIX]` for a mode (an unknown mode is upstream's). */
const SCALE_MAX = [1.6, 2.5, 4, 1] as const;
const SCALE_FAR = [1, 1.6, 2.5, 1] as const;
const SCALE_GAME = [1, 1, 1, 1] as const;
export function rangeScale(mode: number): readonly [number, number, number, number] {
  // constant tuples: called per model every frame the camera moves (review 2026-12-15)
  if (mode === OBJECT_RANGE.max) return SCALE_MAX;
  if (mode === OBJECT_RANGE.far) return SCALE_FAR;
  return SCALE_GAME;
}

/** No class is drawn beyond this (the far plane is 512 m; movers stop at 384 m). */
export const RANGE_CAP = 480;

/** The cut-off distance of class `distant` under Object Range `option` and our mode `mode`. */
export function rangeFor(option: 0 | 1 | 2, distant: number, mode: number): number {
  const base = cullDistance(option, distant);
  const c = Math.min(3, Math.max(0, Math.trunc(distant)));
  // viewDistance.ts: + the camera's height above the ground ("See far when high"), capped below our far plane
  const cap = Math.max(RANGE_CAP, propCap());
  return Math.min(
    Math.max(base, base * (rangeScale(mode)[c] ?? 1)) + propAllowance(),
    Math.max(base, cap),
  );
}

/** The fade band of a limit: the last 20 %, at least 10 m (the shader uses the same rule). */
export function fadeBand(limit: number): number {
  return Math.max(limit * 0.2, 10);
}

/** How much of an object at `dist` is drawn (1 whole, 0 gone): the shader's rule, for tests and the probe. */
export function keepAt(dist: number, limit: number): number {
  return Math.min(1, Math.max(0, (limit - dist) / fadeBand(limit)));
}

let lastOption: 0 | 1 | 2 = 1;

/**
 * `StaticObjects.update`: upstream's limit `base` of a model's class, or ours when a range mode is on (and the option the shader's
 * limits follow). Game returns `base` as it is.
 */
export function oursCullDistance(base: number, option: 0 | 1 | 2, distant: number): number {
  lastOption = option;
  const mode = oursGraphics().effective().objectRange;
  return mode === OBJECT_RANGE.game && propAllowance() <= 0
    ? base
    : rangeFor(option, distant, mode);
}

/** Part of `StaticObjects`' option key: a change of the range regroups even with a still camera. */
export function oursRangeKey(): string {
  return `r${String(oursGraphics().effective().objectRange)}h${String(Math.round(propAllowance() / 8))}`;
}

/** The shader's uniforms (put into every model material by modelPatch.ts). */
export const rangeUniforms = {
  /** The limits of the classes FAR, MID, NEAR, FIX in metres. */
  uOursRangeLim: { value: [250, 150, 60, 400] as [number, number, number, number] },
  /** 1 = the edge fades, 0 = upstream's cut. */
  uOursRangeFade: { value: 0 },
};

/** Called every frame (modelPatch.ts `updateModelUniforms`). */
export function updateRange(): void {
  const o = oursGraphics().effective();
  const lim = rangeUniforms.uOursRangeLim.value;
  for (let c = 0; c < 4; c++) lim[c] = rangeFor(lastOption, c, o.objectRange);
  rangeUniforms.uOursRangeFade.value = o.rangeFade ? 1 : 0;
}

/** `StaticObjects.buildGroups`: the model's class into its instanced group (class + 1, read by every instance). */
export function tagRange(g: BufferGeometry, distant: number): void {
  const c = Math.min(3, Math.max(0, Math.trunc(distant)));
  const a = new InstancedBufferAttribute(new Float32Array([c + 1]), 1);
  a.meshPerAttribute = 1 << 24; // every instance reads element 0 (as aOursSway)
  g.setAttribute('aOursRange', a);
}

/** The vertex part (after `mv`): the class's limit and the eye distance, for the fragment's dither. */
export const RANGE_VERTEX_GLSL = /* glsl */ `#ifdef INSTANCED
  // ours: Object range edge fade (objectRange.ts)
  vOursRangeLim = 0.0;
  if (uOursRangeFade > 0.5 && aOursRange > 0.5) {
    float oursC = aOursRange - 1.0;
    vOursRangeLim = oursC < 0.5 ? uOursRangeLim.x : oursC < 1.5 ? uOursRangeLim.y : oursC < 2.5 ? uOursRangeLim.z : uOursRangeLim.w;
  }
  vOursRangeD = length(mv.xyz);
#endif
`;

/** The fragment part (before the output): drop a share of the pixels in the fade band (interleaved gradient noise). */
export const RANGE_FRAGMENT_GLSL = /* glsl */ `#ifdef INSTANCED
  if (vOursRangeLim > 0.0 && uCaster < 0.5) {
    // ours: Object range edge fade (objectRange.ts), a screen-door dissolve over the last 20 % (at least 10 m) of the range
    float oursKeep = clamp((vOursRangeLim - vOursRangeD) / max(vOursRangeLim * 0.2, 10.0), 0.0, 1.0);
    float oursNoise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    if (oursNoise >= oursKeep) discard;
  }
#endif
`;
