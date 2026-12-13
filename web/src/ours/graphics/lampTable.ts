// Ours, not upstream's: lamps the data gives no light part (night lights, pointLights.ts).
//
// Light objects (`ObjectMeta.light`) mark the lit windows and Darkon's lamps; Flaris's street lamps have none, so at night they stood
// dark (the user, 2026-12-14: "these lamps around flaris should have light ... its weird because darkon town lamps do"). Each entry
// names a model and the texture of its glass: the block drawn with that texture is where the lamp's light sits (one light per
// cluster of its vertices: a double lamp gets two). Positions come from the model itself, nothing is placed by hand.
//
// Found with a survey of every .o3d in the VS22 Resource (72 models carry light parts, 1171 do not; notes/phase4b-graphics.md,
// "Night lights"). Candidates not yet in the table: Saint Morning's street light (Obj_MaSaPrStLi01, one block, no glass of its own),
// torches and fire pots (their flame is an effect, not a block), Darkon's glowing mushrooms (self-lit as a whole).

export interface LampEntry {
  /** The model file name (as upstream's static map holds it, lower case). */
  readonly model: RegExp;
  /** The texture of the glass block. */
  readonly glass: RegExp;
  /** The light's colour (multiplied by the strength slider). */
  readonly colour: readonly [number, number, number];
}

export const LAMPS: readonly LampEntry[] = [
  // Flaris: the double lamp (obj_mafiprla02, two shades), the single one (01, the same textures) and the small lantern (03)
  {
    model: /^obj_ma(fi|fl)prla0[123]\.o3d$/i,
    glass: /prla0[23]-02\.dds$/i,
    colour: [1.0, 0.8, 0.52],
  },
];

export function lampOf(file: string): LampEntry | null {
  return LAMPS.find((l) => l.model.test(file)) ?? null;
}
