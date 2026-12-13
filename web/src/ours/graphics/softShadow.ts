// Ours, not upstream's: soft shadows on upstream's projected shadow map (Phase 4b step 4, ported from the old line's
// `shadows/softShadow.ts`). The map is a COVERAGE map (casters drawn flat grey 192/255 into an R8 target with linear filtering), so
// softening it is a blur of the lookup, not depth filtering.
//
//   off   upstream's lookup, one linear tap: a hard grey edge;
//   on    9 taps 1.5 texels apart (with the linear filter: a soft edge), and the shadow takes the colour of the hour's ambient light
//         at the original's darkness (192/255 by luminance), mixed 70 % with the original grey.
//
// Both receivers (models: `modelPatch.ts`, ground: `terrainPatch.ts`) replace upstream's one lookup line with `oursShadow(uv)`, which
// returns upstream's own value while the switch is off. Only visible with Video -> Shadow on the shadow-map settings (not "blob").

import { Vector3 } from 'three';
import { oursGraphics } from './store';

/** The lookup both receivers include (inside their `SHADOW_RECV` / shadow declarations: it reads `uShadowMap`). */
export const SHADOW_GLSL = /* glsl */ `
// ours: soft shadows (ours/graphics/softShadow.ts); 0 = upstream's single tap
uniform float uOursSoftShadow;
uniform vec3 uOursShadowTint;
uniform float uOursHisShadow; // 0 while our own shadow map is on (sunShadow.ts)
vec3 oursShadow(vec2 uv) {
  if (uOursHisShadow < 0.5) return vec3(1.0);
  if (uOursSoftShadow < 0.5) return vec3(textureLod(uShadowMap, uv, 0.0).r);
  vec2 ts = 1.5 / vec2(textureSize(uShadowMap, 0));
  float s = 0.0;
  for (int y = -1; y <= 1; y++) {
    for (int x = -1; x <= 1; x++) s += textureLod(uShadowMap, uv + vec2(float(x), float(y)) * ts, 0.0).r;
  }
  s /= 9.0;
  const float G = 192.0 / 255.0;
  float k = clamp((1.0 - s) / (1.0 - G), 0.0, 1.0); // 0 = lit, 1 = the full shadow
  return mix(vec3(1.0), mix(vec3(G), uOursShadowTint, 0.7), k);
}
`;

export const shadowUniforms = {
  uOursSoftShadow: { value: 0 },
  uOursShadowTint: { value: new Vector3(192 / 255, 192 / 255, 192 / 255) },
};

const G = 192 / 255;
let amb: readonly [number, number, number] = [G, G, G];

/** From `skyLight.oursEnvironment`: the frame's ambient light. */
export function setShadowAmbient(a: readonly [number, number, number]): void {
  amb = a;
}

/** Called every frame from our post stage. */
export function updateShadowUniforms(): void {
  shadowUniforms.uOursSoftShadow.value = oursGraphics().effective().softShadows ? 1 : 0;
  const l = 0.299 * amb[0] + 0.587 * amb[1] + 0.114 * amb[2];
  const t = shadowUniforms.uOursShadowTint.value;
  if (l > 0.001) {
    const k = G / l;
    t.set(Math.min(amb[0] * k, 1), Math.min(amb[1] * k, 1), Math.min(amb[2] * k, 1));
  } else {
    t.set(G, G, G);
  }
}
