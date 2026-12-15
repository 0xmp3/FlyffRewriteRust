// Ours, not upstream's: cloud shadows (notes/clouds.md; the user's yes 2026-12-14, its own switch). The sky clouds' coverage, followed
// from each ground and model point along the light to the clouds' middle height, darkens the direct light there: shadows that drift over
// the fields with the clouds. Needs "Sky clouds" on (no clouds, no shadows); the same noise, wind and cover as clouds/skyClouds.ts, which
// sets these uniforms every frame.
//
// Folded into the "light that reaches the point" of our sun shadow (sunShadow.ts): where a tree's shadow and a cloud's meet, the ground
// is as dark as in either, not darker. Kept free of imports from upstream (modelPatch.ts / terrainPatch.ts, which use it, are imported by
// upstream's material code).

import { Data3DTexture, Vector2, Vector3 } from 'three';

/** The clouds' middle height (metres): where the shadow is read. Matches clouds/skyClouds.ts BASE / TOP (300 / 900). */
export const CLOUD_MID = 600;

const dummy = new Data3DTexture(new Uint8Array([255, 255, 255, 255]), 1, 1, 1);
dummy.needsUpdate = true;

export const cloudShadowUniforms = {
  /** 0 = off; else how much of the direct light a thick cloud takes. */
  uOursCloudShadow: { value: 0 },
  uOursCloudNoise: { value: dummy },
  uOursCloudWind: { value: new Vector2() },
  uOursCloudCover: { value: 0.8 },
  /** Toward the light (sun or moon), three.js space. */
  uOursCloudSunDir: { value: new Vector3(0, 1, 0) },
};

/** No cloud shadows (no clouds drawn this frame: off, indoors, a continent's own sky, B30); `noiseGone`: the noise volume was released,
 * so the stand-in goes back in (a disposed texture stayed bound to every model and terrain material, B32). */
export function cloudShadowOff(noiseGone = false): void {
  cloudShadowUniforms.uOursCloudShadow.value = 0;
  if (noiseGone) cloudShadowUniforms.uOursCloudNoise.value = dummy;
}

/** The shadow's strength: a thick cloud takes this much of the direct light. */
export const CLOUD_SHADOW_STRENGTH = 0.9;

export const CLOUD_SHADOW_GLSL = /* glsl */ `
// ours: cloud shadows (cloudShadow.ts): the light that reaches wp through the sky clouds, 0..1
uniform float uOursCloudShadow;
uniform highp sampler3D uOursCloudNoise;
uniform vec2 uOursCloudWind;
uniform float uOursCloudCover;
uniform vec3 uOursCloudSunDir;
float oursCloudLight(vec3 wp) {
  if (uOursCloudShadow <= 0.0 || uOursCloudSunDir.y < 0.05) return 1.0;
  vec3 p = wp + uOursCloudSunDir * ((${CLOUD_MID.toFixed(1)} - wp.y) / uOursCloudSunDir.y);
  vec3 q = p + vec3(uOursCloudWind.x, 0.0, uOursCloudWind.y);
  float c = texture(uOursCloudNoise, vec3(q.xz / 7000.0, 0.31)).r * 0.7 + texture(uOursCloudNoise, vec3(q.xz / 2600.0, 0.73)).g * 0.3;
  float cov = smoothstep(0.3, 0.8, c) * clamp(uOursCloudCover, 0.0, 1.0);
  if (cov <= 0.01) return 1.0;
  vec4 n = texture(uOursCloudNoise, q / 1100.0);
  float fbm = n.g * 0.625 + n.b * 0.25 + n.a * 0.125;
  float base = clamp((n.r - 0.55) / 0.45, 0.0, 1.0);
  float shape = clamp(base - (1.0 - fbm) * 0.4, 0.0, 1.0) * 0.86; // x the cumulus profile at mid height
  float d = clamp((shape - (1.0 - cov)) / cov, 0.0, 1.0);
  return 1.0 - uOursCloudShadow * smoothstep(0.0, 0.22, d);
}
`;
