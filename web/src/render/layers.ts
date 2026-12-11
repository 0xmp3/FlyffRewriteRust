// three.js layer ids of the pass groups (Plan/41 section 2.4): every drawable mesh sits in ONE scene and carries the
// layer of the pass that draws it; a pass renders the scene with `camera.layers.set(layer)`. Opaque and alpha-tested
// geometry (pass 3), blended material blocks of opaque models (pass 4), translucent models and night light objects
// (pass 13).

export const LAYER = {
  /** Pass 3: opaque and alpha-tested blocks. */
  opaque: 1,
  /** Pass 4: blocks with `amount < 255` of models that are not faded. */
  blended: 2,
  /** Pass 13: models with a blend factor < 255 and night light objects (additive sub-queue). */
  translucent: 3,
  /** Pass 5: the additive re-draw of the mouse-over mover (Plan/41 12.9). */
  highlight: 4,
  /** Pass 8: the blob shadows under the movers (Plan/41 13.1). */
  shadow: 5,
  // ---- render-env (doc 41 §13.2, task render-env): the shadow map's casters carry one of these bits IN ADDITION to the layer of their pass
  /** The casters of the projected shadow map that option 1 draws: the movers (`userData.caster`, see {@link applyLayer}). */
  casterMover: 6,
  /** The casters that only option 0 adds: static objects, ground items and ctrls. */
  casterOther: 7,
  /** Custom bloom: the night light parts carry this bit too (`userData.nightOnly`, see {@link applyLayer}); the glow pass draws it. */
  emissive: 8,
  /** No pass draws this layer: where a mesh goes while it must not be drawn (light objects by day). */
  hidden: 30,
} as const;

/** The pass queues (a `LAYER` entry that a pass draws). */
export type Queue = 'opaque' | 'blended' | 'translucent';

// ---- render-env (doc 41 §13.2, task render-env)
/**
 * Puts `mesh` into the layer of its pass and re-enables the caster bit it carries (`mesh.userData['caster']`: {@link LAYER}`.casterMover`,
 * `.casterOther` or absent) and the emissive bit of a night light part (`mesh.userData['nightOnly']`, set before this call). `Layers.set()` REPLACES the whole mask, and about ten sites re-set the layer of a mesh (a night switch, a
 * fade, a delegation to a batch), so a bare `layers.enable` would be lost at the next one: every such site goes through here. A mesh in
 * the hidden layer casts nothing (the main pass does not draw it, so the shadow pass must not either).
 */
export function applyLayer(
  mesh: {
    readonly layers: { set(layer: number): void; enable(layer: number): void };
    readonly userData: Record<string, unknown>;
  },
  passLayer: number,
): void {
  mesh.layers.set(passLayer);
  if (passLayer === LAYER.hidden) return;
  const caster = mesh.userData['caster'];
  if (caster === LAYER.casterMover || caster === LAYER.casterOther) mesh.layers.enable(caster);
  if (mesh.userData['nightOnly'] === true) mesh.layers.enable(LAYER.emissive);
}

/** The value of `userData['caster']` for a mesh that casts (`undefined` for one that does not: the key is deleted, not set to `undefined`). */
export function setCasterBit(
  mesh: { readonly userData: Record<string, unknown> },
  bit: number | null | undefined,
): void {
  if (bit === null || bit === undefined) delete mesh.userData['caster'];
  else mesh.userData['caster'] = bit;
}
