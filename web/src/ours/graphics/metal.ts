// Ours, not upstream's: "Metal glint" (the user, 2026-12-15: "making weapons actually feel/look like weapons"; notes in
// Documents\Flyff\notes\metal-glint.md).
//
// The data has no metal flag for weapons: `XE_REFLECT` (a sphere-map reflection) is set by the original only on shields with
// `nReflect > 0` (`CMover::Render`), and the .o3d materials carry no specular. So the metal is read from the texture, per pixel, on the
// models held in the hands and the shield (part role `weapon`): grey, not dark = steel; saturated yellow-orange, bright = gold; wood,
// leather and painted cloth stay as they are. On that mask:
//   - the diffuse light of the metal is lowered a little (metal shows its colour through reflection, not diffuse light),
//   - a tight highlight of the sun (Blinn-Phong, tinted by the metal's colour for gold), blocked by our shadows,
//   - a sheen of the sky: the reflected view ray reads a bright horizon band in the colour of the hour (fog colour), so a blade
//     flashes as it turns even out of the sun.
//
// Only those parts: they get their own material copies (ModelInstance's `materialFor` option, the instance owns and disposes them)
// whose `uOursMetal` uniform is 1; every other material shares the 0, and the program is the same (no recompile).
//
// Hooks (ours:): one line in `render/movers/MoverVisual.ts` (`instantiatePart`); the shader in `modelPatch.ts` (`sun.apply`).

import type { Texture } from 'three';
import { Geo, type MaterialKey } from '../../render/gl/materials/key';
import type {
  MaterialFactory,
  ModelMaterial,
  SkinBinding,
} from '../../render/gl/materials/MaterialFactory';
import { oursGraphics } from './store';

/** Shared uniforms: the switch (0 on every material but the metal copies, which carry their own 1) and the strength. */
export const metalUniforms = {
  uOursMetal: { value: 0 },
  uOursMetalLevel: { value: 0 },
};

/** The strength at a slider step 0..10 (0.1 per step; default 5 = 0.5); 0 = off. */
export function metalStrength(on: boolean, level: number): number {
  return on ? 0.1 * Math.min(10, Math.max(0, Math.round(level))) : 0;
}

/** Called every frame from our model uniform update. */
export function updateMetalUniforms(): void {
  const o = oursGraphics().effective();
  metalUniforms.uOursMetalLevel.value = metalStrength(o.metalGlint, o.metalLevel);
}

let copies = 0;

/**
 * The `ModelInstanceOptions` of a mover part: for a weapon / shield, a `materialFor` that makes the instance's own materials with
 * `uOursMetal` = 1 (like ModelInstance's default: palette skinning for a skinned key when the mover has a skin binding).
 */
export function oursMetalOptions(
  isWeapon: boolean,
  materials: MaterialFactory | undefined,
  skin: SkinBinding | undefined,
): { materialFor?: (key: MaterialKey, map: Texture | null, alpha: number) => ModelMaterial } {
  if (!isWeapon || !materials) return {};
  return {
    materialFor: (key, map, alpha) => {
      const m = materials.create(key, {
        map,
        alpha,
        ...(skin && key.geo === Geo.Skinned ? { skin } : {}),
      });
      m.uniforms['uOursMetal'] = { value: 1 };
      copies += 1;
      return m;
    },
  };
}

/** Probe `ours.graphics.state().metal`. */
export function metalDebug(): { level: number; copiesMade: number } {
  return { level: metalUniforms.uOursMetalLevel.value, copiesMade: copies };
}

/**
 * Fragment GLSL after our shadow visibility (`oursVis`, 1 = in the sun) and before the fog; uses `t` (texture), `c` (lit colour),
 * `vOursWN`, `vOursWP`, `uLightDir`, `uDif`, `uFogColor`.
 */
export const METAL_GLSL = /* glsl */ `
  if (uOursMetal > 0.5 && uOursMetalLevel > 0.0) {
    // ours: Metal glint (metal.ts). The mask from the texture: steel = grey and not dark, gold = bright saturated yellow-orange.
    float oursMx = max(t.r, max(t.g, t.b));
    float oursMn = min(t.r, min(t.g, t.b));
    float oursSat = (oursMx - oursMn) / max(oursMx, 1e-3);
    float oursLum = dot(t.rgb, vec3(0.2126, 0.7152, 0.0722));
    float oursSteel = (1.0 - smoothstep(0.12, 0.3, oursSat)) * smoothstep(0.22, 0.5, oursLum);
    float oursGold = smoothstep(0.3, 0.5, oursSat) * smoothstep(0.3, 0.55, oursMx)
      * step(t.b, t.g) * step(t.g, t.r) * smoothstep(0.45, 0.65, t.g / max(t.r, 1e-3));
    float oursMetalM = max(oursSteel, oursGold);
    if (oursMetalM > 0.0) {
      vec3 oursN = normalize(vOursWN);
      vec3 oursV = normalize(cameraPosition - vOursWP);
      vec3 oursL = -uLightDir;
      vec3 oursH = normalize(oursL + oursV);
      // the metal's colour: white for steel, its own (brightened) for gold
      vec3 oursTint = mix(vec3(1.0), min(t.rgb / max(oursMx, 1e-3), vec3(1.0)), oursGold);
      float oursSpec = pow(max(dot(oursN, oursH), 0.0), 64.0) * step(0.0, dot(oursN, oursL)) * oursVisSun;
      vec3 oursR = reflect(-oursV, oursN);
      // a bright horizon band and a darker sky above / ground below: the sheen of the hour
      float oursBand = exp(-abs(oursR.y - 0.08) * 6.0);
      vec3 oursSheen = uFogColor * (0.25 + 0.75 * oursBand);
      float oursK = oursMetalM * uOursMetalLevel;
      c *= 1.0 - 0.3 * oursK;
      c += oursK * oursTint * (2.2 * oursSpec * min(uDif, vec3(1.2)) + 0.35 * oursSheen * t.rgb * 1.6);
      c = min(c, vec3(1.0));
    }
  }
`;
