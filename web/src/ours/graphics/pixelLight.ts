// Ours, not upstream's: L3b of the lighting plan (Documents/Flyff/notes/phase4b-graphics.md, "Lighting engine").
//
//   per-pixel light   the direct light of the sun computed per pixel from the surface's normal instead of per vertex (the ground
//                     first); with One sun the light comes from our sun, so the ground's shading follows it smoothly
//   baked light       the ground's baked light map holds the original's shading for its fixed light; with a moving sun it fights the real
//                     light, so it can be faded toward a neutral grey: 10 = upstream's map as it is, 0 = no baked shading at all
//
// Both ride on the ground patch (terrainPatch.ts); uniforms at their neutral values = upstream.

import { oursGraphics } from './store';

export const pixelUniforms = {
  uOursPixel: { value: 0 },
  /** 1 = the baked map as it is; 0 = all of it replaced by `uOursBakedMid`. */
  uOursBaked: { value: 1 },
  /** The neutral value of the baked map (the map is applied x 2: 0.5 = unchanged brightness). */
  uOursBakedMid: { value: 0.5 },
};

/** Called every frame from our post stage. */
export function updatePixelUniforms(): void {
  const o = oursGraphics().effective();
  pixelUniforms.uOursPixel.value = o.pixelLight ? 1 : 0;
  pixelUniforms.uOursBaked.value = Math.min(10, Math.max(0, Math.round(o.bakedLevel))) / 10;
}

/** Debug (probe `ours.graphics.bakedMid(v)`): the neutral value the baked map fades toward. */
export function setBakedMid(v: number): void {
  pixelUniforms.uOursBakedMid.value = v;
}
