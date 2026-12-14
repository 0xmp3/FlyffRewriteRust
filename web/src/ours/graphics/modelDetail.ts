// Ours, not upstream's: "Model detail", how far out models keep their full detail (the user, 2026-12-14: "objects are already there
// from afar, but their detail changes as I walk closer").
//
// Upstream, like the original client, draws a simpler copy of a model (its LOD group 1, then 2) once the camera is one, then two
// "steps" away: static props every 50 / 30 / 15 m by Object Detail (`render/objects/distanceTable.ts` `lodGroupFor`, Obj.cpp:342-366),
// characters' parts and some monsters every 20 / 10 / 5 m (`render/movers/MoverVisual.ts` `lodFor`, MoverRender.cpp:383-406). The swap
// is instant, and with the camera about 12 m behind the player, props near the path swap while walking. Measured 2026-12-14: at Flaris,
// Saint Morning and Darken nearly every prop with groups is already on its simplest copy, and the groups are only lower-poly copies
// (a Flaris tree 218 / 139 / 93 triangles), sized for 2006 cards.
//
// The steps are multiplied: Game x1 (upstream), Far x3 (props 90 / 180 m, characters 30 / 60 m on Medium), Full = never (always the
// full model: no swap at all). Hooks (each marked ours:): the step in `lodGroupFor` and `lodFor`, and the static objects' option key
// (`StaticObjects.update`) so a change regroups a still camera.

import { oursGraphics } from './store';

/** The `modelDetail` choices. */
export const MODEL_DETAIL = { game: 0, far: 1, full: 2 } as const;

/** The factor on upstream's LOD step for a `modelDetail` value (an unknown value is upstream's). */
export function lodStepScale(mode: number): number {
  if (mode === MODEL_DETAIL.full) return Number.POSITIVE_INFINITY;
  if (mode === MODEL_DETAIL.far) return 3;
  return 1;
}

/** The factor the renderer uses now (the effective setting: the defaults when the server forbids the upgrades). */
export function oursLodScale(): number {
  return lodStepScale(oursGraphics().effective().modelDetail);
}

/** Part of `StaticObjects`' option key: a change of the mode recomputes the groups even with a still camera. */
export function oursLodKey(): string {
  return `m${String(oursGraphics().effective().modelDetail)}`;
}
