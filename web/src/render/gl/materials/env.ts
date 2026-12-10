// `EnvUniforms`: the lighting and fog uniforms shared by every model material (Plan/41 sections 7.2, 7.4, 8.1).
// The objects are shared BY REFERENCE between the materials, so updating the environment once per frame updates
// every material. WP-REND-07 computes the real `EnvLight` (light table, sun angle, fog, continents); until then a
// static default is used.

import {
  DataTexture,
  LinearFilter,
  Matrix4,
  RedFormat,
  UnsignedByteType,
  Vector2,
  Vector3,
  ClampToEdgeWrapping,
  type Texture,
} from 'three';
import type { RGB } from '../../types';

/** The light and fog of one frame, after the boosts of section 8.2 (what the shaders consume). */
export interface EnvLight {
  /** Light diffuse used for shading (after the x1.1 / x1.2 / +0.1 boost). */
  readonly dif: RGB;
  /** Light ambient used for shading (after the x0.9 / x0.8 factor). */
  readonly amb: RGB;
  /** `m_lightFogSky.Diffuse` = the clear colour (before the boost). */
  readonly fogColor: RGB;
  readonly fogStart: number;
  readonly fogEnd: number;
  /** Direction the light travels, in three.js space. A zero vector gives no diffuse term (indoor worlds). */
  readonly dirThree: readonly [number, number, number];
  /** `hour >= 21 || hour <= 6`: light objects are drawn. */
  readonly night: boolean;
  /** Sky lighting (custom, `env/skyTint.ts`): the ambient's tint from above and from below; white when absent. */
  readonly skyTint?: RGB;
  readonly groundTint?: RGB;
}

/** Noon (12:00:00) of the default outdoor light table (Plan/41 section 8.2 case 3): `T[10]` boosted. */
export const DEFAULT_ENV: EnvLight = {
  dif: [1.1, 1.1, 1.1],
  amb: [0.45, 0.45, 0.45],
  fogColor: [1, 1, 1],
  fogStart: 70,
  fogEnd: 400,
  // sunAngle at 12:00:00 = (43200 * 0.00015) - 90 = -83.52; dir = (0, -sin(96.48 deg), cos(96.48 deg)), z mirrored
  dirThree: [0, -0.9936113, 0.1128564],
  night: false,
};

interface Uniform<T> {
  value: T;
}

/** The uniform objects the model shaders declare. */
export interface EnvUniforms {
  /** `uDif`: light diffuse. */
  readonly uDif: Uniform<Vector3>;
  /** `uAmb`: light ambient. */
  readonly uAmb: Uniform<Vector3>;
  /** `uAmbRender`: `D3DRS_AMBIENT` = the ambient truncated to 8 bits (rigid models add it to the light ambient). */
  readonly uAmbRender: Uniform<Vector3>;
  /** `uSkinAmb`: `amb + 0.4` (vertex shader constant c94 of the skinning shader). */
  readonly uSkinAmb: Uniform<Vector3>;
  readonly uLightDir: Uniform<Vector3>;
  readonly uFogColor: Uniform<Vector3>;
  /** `(fogStart, fogEnd)`. */
  readonly uFogRange: Uniform<Vector2>;
  /** 1 at night. */
  readonly uNight: Uniform<number>;
  // ---- render-env (doc 41 §13.2, task render-env): the projected shadow map
  /** `1` while the shadow pass draws the casters (every fragment flat grey 192/255 after the alpha test), `0` otherwise. */
  readonly uCaster: Uniform<number>;
  /** `1` when receivers sample the map (option 0/1 with a map, an active mover, not in the mini room), else `0`. */
  readonly uShadowOn: Uniform<number>;
  /**
   * `1` when cut-out materials spread their alpha-test edge over one pixel for alpha-to-coverage (the custom
   * `RenderOptions.alphaToCoverage` switch with MSAA on), else `0`: the original hard test.
   */
  readonly uA2C: Uniform<number>;
  /** `1` when the ground gets the custom detail texture (`RenderOptions.detailTexture`), else `0`. */
  readonly uDetailOn: Uniform<number>;
  /** The detail texture (`terrain/detailNoise.ts`), `null` until the switch is first turned on. */
  readonly uDetailMap: Uniform<Texture | null>;
  /** Strength of the custom rim light on skinned models (`RenderOptions.rimLight`), `0` = off. */
  readonly uRim: Uniform<number>;
  /** `1` when the projected shadow is read softly and tinted by the hour (`RenderOptions.softShadows`), else `0`. */
  readonly uSoftShadow: Uniform<number>;
  /** Strength of the custom wind sway of plants (`RenderOptions.windSway`), `0` = off. */
  readonly uWind: Uniform<number>;
  /** Seconds, wrapped at 200 pi (every sway frequency has two decimals, so the wrap is seamless). */
  readonly uTime: Uniform<number>;
  /** The sky lighting strength (`RenderOptions.skyLighting` x `skyStrength(skyLevel)`; 1 = as built), `0`: the 2006 grey. */
  readonly uSkyLight: Uniform<number>;
  /** The ambient's tint from above (luminance 1; `env/skyTint.ts`). */
  readonly uSkyTint: Uniform<Vector3>;
  /** The ambient's tint from below (luminance 1). */
  readonly uGroundTint: Uniform<Vector3>;
  /** Ink outline width in frame pixels (`outlines.ts`; only the outline twins read it). */
  readonly uOutline: Uniform<number>;
  /** The frame's size in pixels (the outline width is in pixels). */
  readonly uViewport: Uniform<Vector2>;
  /** `transpose(T) * diag(1, 1, -1, 1)` of `shadows/lightCamera.ts`: THREE-space world position -> (x', y', divisor). */
  readonly uShadowMatrix: Uniform<Matrix4>;
  /** The shadow map (`R8`, clamp, linear); the 1x1 white map until one exists. */
  readonly uShadowMap: Uniform<Texture>;
}

/** The 1x1 white `R8` map the shadow uniform holds while there is no shadow map (no shadow anywhere). */
export function whiteShadowMap(): DataTexture {
  const t = new DataTexture(new Uint8Array([255]), 1, 1, RedFormat, UnsignedByteType);
  t.minFilter = LinearFilter;
  t.magFilter = LinearFilter;
  t.wrapS = ClampToEdgeWrapping;
  t.wrapT = ClampToEdgeWrapping;
  t.generateMipmaps = false;
  t.unpackAlignment = 1;
  t.needsUpdate = true;
  return t;
}

const trunc8 = (v: number): number => Math.floor(Math.min(1, Math.max(0, v)) * 255) / 255;

/** Creates the shared uniforms, initialised from `env`. */
export function createEnvUniforms(env: EnvLight = DEFAULT_ENV): EnvUniforms {
  const u: EnvUniforms = {
    uDif: { value: new Vector3() },
    uAmb: { value: new Vector3() },
    uAmbRender: { value: new Vector3() },
    uSkinAmb: { value: new Vector3() },
    uLightDir: { value: new Vector3() },
    uFogColor: { value: new Vector3() },
    uFogRange: { value: new Vector2() },
    uNight: { value: 0 },
    uCaster: { value: 0 },
    uShadowOn: { value: 0 },
    uA2C: { value: 0 },
    uDetailOn: { value: 0 },
    uDetailMap: { value: null },
    uRim: { value: 0 },
    uSoftShadow: { value: 0 },
    uWind: { value: 0 },
    uTime: { value: 0 },
    uSkyLight: { value: 0 },
    uSkyTint: { value: new Vector3(1, 1, 1) },
    uGroundTint: { value: new Vector3(1, 1, 1) },
    uOutline: { value: 0 },
    uViewport: { value: new Vector2(1, 1) },
    uShadowMatrix: { value: new Matrix4() },
    uShadowMap: { value: whiteShadowMap() },
  };
  applyEnv(u, env);
  return u;
}

/** Writes `env` into the shared uniforms (once per drawn frame). */
export function applyEnv(u: EnvUniforms, env: EnvLight): void {
  u.uDif.value.set(env.dif[0], env.dif[1], env.dif[2]);
  u.uAmb.value.set(env.amb[0], env.amb[1], env.amb[2]);
  u.uAmbRender.value.set(trunc8(env.amb[0]), trunc8(env.amb[1]), trunc8(env.amb[2]));
  u.uSkinAmb.value.set(env.amb[0] + 0.4, env.amb[1] + 0.4, env.amb[2] + 0.4);
  u.uLightDir.value.set(env.dirThree[0], env.dirThree[1], env.dirThree[2]);
  u.uFogColor.value.set(env.fogColor[0], env.fogColor[1], env.fogColor[2]);
  u.uFogRange.value.set(env.fogStart, env.fogEnd);
  u.uNight.value = env.night ? 1 : 0;
  const sky = env.skyTint ?? [1, 1, 1];
  const ground = env.groundTint ?? [1, 1, 1];
  u.uSkyTint.value.set(sky[0], sky[1], sky[2]);
  u.uGroundTint.value.set(ground[0], ground[1], ground[2]);
}

/** The uniforms as a plain `uniforms` map entry set (shared by reference). */
export function envUniformMap(u: EnvUniforms): Record<string, Uniform<unknown>> {
  return { ...u };
}
