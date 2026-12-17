// Ours, not upstream's: the hook into upstream's ground (splat) material (`render/terrain/splatMaterial.ts`), for the upgrades that
// change how the ground is drawn (Phase 4b). One marked line after the material is made: `patchSplatMaterial(m)`. It patches the
// shader strings at exact anchor lines (before the first compile) and adds our shared uniforms; with them at 0 the shader does what
// upstream's does. A changed anchor leaves upstream's shader as it is (all edits or none) and the probe lists it (`state().patch`).
//
// Step 1d, ground detail: a fine noise (detailNoise.ts) over the ground up close, mean 1 (the average colour stays), 4 repeats per
// texture tile, fading out between 15 and 50 m; one factor for every splat pass, before the shadow and the fog. Strength 0.22 (the
// user's 2026-12-10 tuning on the old line: 0.3 was a bit strong on the Flaris cobbles).
//
// Step 3, sky lighting (skyLight.ts): the shade of the ground (the vertex light's ambient share, or the light map darker than its
// neutral 0.5) takes the hemisphere tint; the same factor in every pass, like the detail.

import type { RawShaderMaterial } from 'three';
import { detailTexture } from './detailNoise';
import { skyUniforms } from './skyLight';
import { SHADOW_GLSL, shadowUniforms } from './softShadow';
import { SUN_FRAGMENT_GLSL, sunUniforms } from './sunShadow';
import { CLOUD_SHADOW_GLSL, cloudShadowUniforms } from './cloudShadow';
import { pixelUniforms } from './pixelLight';
import { POINT_LIGHT_GLSL, pointUniforms } from './pointLights';
import { oursGraphics } from './store';
import { WET_GLSL } from './weather/wetGlsl';
import { rainUniforms } from './weather/rainState';

const DETAIL_STRENGTH = 0.22;

const uniforms = {
  uOursDetail: { value: 0 },
  uOursDetailMap: { value: null as ReturnType<typeof detailTexture> | null },
  ...skyUniforms,
  ...shadowUniforms,
  ...sunUniforms,
  ...cloudShadowUniforms,
  ...pixelUniforms,
  ...pointUniforms,
  ...rainUniforms,
};

interface Edit {
  readonly name: string;
  readonly stage: 'vertex' | 'fragment';
  readonly anchor: string;
  readonly mode: 'before' | 'after' | 'replace';
  readonly text: string;
}

const EDITS: readonly Edit[] = [
  {
    name: 'vertex.out',
    stage: 'vertex',
    anchor: 'out vec3 vShadow;\n',
    mode: 'after',
    text: `// ours: ground detail (distance), sky lighting (hemisphere tint, ambient share)
out float vOursDist;
uniform float uOursSkyLight;
uniform vec3 uOursSkyTint;
uniform vec3 uOursGroundTint;
out vec3 vOursHemi;
out float vOursShare;
uniform mat4 uOursSunMatrix; // ours: our own shadow map
uniform vec3 uOursSunDir;
uniform float uOursSunTexel;
uniform mat4 uOursSunMatrixN;
uniform float uOursSunTexelN;
out vec3 vOursSunN;
out vec3 vOursSun;
out vec3 vOursTN; // ours: the ground normal for per-pixel light (L3b)
out vec3 vOursWP; // ours: the world position for the night lights (L3b')
`,
  },
  {
    name: 'vertex.dist',
    stage: 'vertex',
    anchor: '  float dist = length(mv.xyz);\n',
    mode: 'after',
    text: `  vOursDist = dist; // ours
  // ours: sky lighting, the ambient's share of the vertex light and the hemisphere tint (the model patch has the same rule)
  {
    vec3 oursAmb = uAmb + uAmbRender;
    vec3 oursLit = oursAmb + uDif * ndl;
    vOursShare = clamp(dot(oursAmb, vec3(1.0)) / max(dot(oursLit, vec3(1.0)), 1e-4), 0.0, 1.0);
    vOursHemi = mix(uOursGroundTint, uOursSkyTint, clamp(normal.y * 0.5 + 0.5, 0.0, 1.0));
  }
  {
    // ours: our own shadow map, pushed along the normal as the light grazes (no acne stripes on slopes and under a low moon)
    vec3 oursN = normalize(mat3(modelMatrix) * normal);
    float oursGraze = 1.0 - abs(dot(oursN, -uOursSunDir));
    vec4 oursW = modelMatrix * vec4(position, 1.0);
    vec3 oursPush = oursN * (0.5 + 2.0 * oursGraze);
    vOursTN = oursN; // ours: per-pixel light (L3b)
    vOursWP = oursW.xyz; // ours: night lights (L3b')
    vOursSun = (uOursSunMatrix * vec4(oursW.xyz + oursPush * uOursSunTexel, 1.0)).xyz;
    vOursSunN = (uOursSunMatrixN * vec4(oursW.xyz + oursPush * uOursSunTexelN, 1.0)).xyz;
  }
`,
  },
  {
    name: 'fragment.in',
    stage: 'fragment',
    anchor: 'in vec3 vShadow;\n',
    mode: 'after',
    text: `in float vOursDist; // ours
uniform float uOursDetail; // ours: ground detail strength, 0 = off
uniform sampler2D uOursDetailMap;
uniform float uOursSkyLight; // ours: sky lighting, 0 = off
in vec3 vOursHemi;
in float vOursShare;
in vec3 vOursSun;
in vec3 vOursTN;
// ours: L3b, per-pixel light and the baked light map's strength (pixelLight.ts)
uniform float uOursPixel;
uniform float uOursBaked;
uniform float uOursBakedMid;
uniform vec3 uDif;
uniform vec3 uAmb;
uniform vec3 uAmbRender;
uniform vec3 uLightDir;
in vec3 vOursSunN;
in vec3 vOursWP;
${SUN_FRAGMENT_GLSL}
${CLOUD_SHADOW_GLSL}
${POINT_LIGHT_GLSL}
uniform vec3 cameraPosition; // ours: wet ground (weather/wetGlsl.ts)
${WET_GLSL}
`,
  },
  {
    name: 'fragment.gradients',
    stage: 'fragment',
    anchor: '  vec2 gy = dFdy(dUV);\n',
    mode: 'after',
    text: `  // ours: ground detail, read here (uniform control flow, before the discard and the layer loop)
  float oursDetail = 1.0;
  if (uOursDetail > 0.0) {
    float n = texture(uOursDetailMap, dUV * 4.0).r;
    oursDetail = 1.0 + (n - 0.5) * 2.0 * uOursDetail * (1.0 - smoothstep(15.0, 50.0, vOursDist));
  }
`,
  },
  {
    name: 'fragment.shadow',
    stage: 'fragment',
    anchor: '  // the shadow stage MODULATEs the colour',
    mode: 'before',
    text: `  S *= oursDetail; // ours: the same factor in every pass
  if (uOursSkyLight > 0.0) {
    // ours: sky lighting on the shade (the vertex light's ambient share, or the light map darker than its neutral 0.5)
    float oursLmShade = clamp(1.0 - 2.0 * dot(lm, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    S *= mix(vec3(1.0), vOursHemi, max(vOursShare, oursLmShade));
  }
  // ours: our own shadow map and the cloud shadows (cloudShadow.ts), one visibility: the shadowed ground keeps (darkness of the way to)
  // its ambient share
  float oursVisW = 1.0; // (also read by the wet ground's sun glint)
  {
    float oursVis = oursCloudLight(vOursWP);
    if (uOursSunOn > 0.5) oursVis *= oursSunVisible2(vOursSunN, vOursSun);
    if (oursVis < 1.0) S *= mix(1.0, mix(1.0, vOursShare, uOursSunOn > 0.5 ? uOursSunDark : 0.85), 1.0 - oursVis);
    oursVisW = oursVis;
  }
`,
  },
  // step 4, soft shadows (softShadow.ts)
  {
    name: 'fragment.shadowFn',
    stage: 'fragment',
    anchor: 'in vec3 vShadow;\n',
    mode: 'after',
    text: SHADOW_GLSL,
  },
  {
    name: 'fragment.shadowLookup',
    stage: 'fragment',
    anchor: '    S *= textureLod(uShadowMap, vec2(suv.x, 1.0 - suv.y), 0.0).r;\n',
    mode: 'replace',
    text: '    S *= oursShadow(vec2(suv.x, 1.0 - suv.y)); // ours: soft shadows\n',
  },
  // L3b (pixelLight.ts): the direct light per pixel from the ground's normal, and the baked light map faded toward neutral
  {
    name: 'fragment.pixelLight',
    stage: 'fragment',
    anchor: '  vec3 lm = textureLod(uLight, lmUV, 0.0).rgb;\n',
    mode: 'after',
    text: `  // ours: L3b. Off = upstream's vertex light and his baked map
  vec3 oursLight = vLight;
  if (uOursPixel > 0.5) {
    float oursNdl = max(0.0, dot(normalize(vOursTN), -uLightDir));
    oursLight = clamp(uAmb + uAmbRender + uDif * oursNdl, 0.0, 1.0);
  }
  lm = mix(vec3(uOursBakedMid), lm, uOursBaked);
  // ours: L3b', the night lights around (0 when off or by day); added after the baked map, which holds the day's light
  vec3 oursPL = uOursPLN > 0.0 ? oursPointLight(vOursWP, normalize(vOursTN)) : vec3(0.0);
`,
  },
  {
    name: 'fragment.pixelLightUse',
    stage: 'fragment',
    anchor: '    vec3 col = min(2.0 * min(t.rgb * vLight, 1.0) * lm, 1.0);\n',
    mode: 'replace',
    text: "    vec3 col = min(2.0 * min(t.rgb * oursLight, 1.0) * lm + t.rgb * oursPL, 1.0); // ours: L3b, L3b'\n",
  },
  // weather/wetGlsl.ts: wet ground and puddles (the colour is premultiplied by the pass's coverage 1 - P)
  {
    name: 'fragment.wet',
    stage: 'fragment',
    anchor:
      '  // premultiplied result of the per-layer SRCALPHA/INVSRCALPHA composite with vertex fog\n',
    mode: 'before',
    text: '  S = oursWet(S, 1.0 - P, vOursWP, normalize(vOursTN), cameraPosition, uFogColor, uDif, uLightDir, oursVisW, 0.0); // ours: wet ground\n',
  },
];

const missing = new Set<string>();

/** The anchors upstream's splat shader no longer has. */
export function terrainPatchReport(): string[] {
  return [...missing];
}

/** `createSplatMaterial`: our code into the shader strings, our uniforms into the material. */
export function patchSplatMaterial(m: RawShaderMaterial): void {
  const out = { vertex: m.vertexShader, fragment: m.fragmentShader };
  for (const e of EDITS) {
    if (out[e.stage].split(e.anchor).length !== 2) {
      missing.add(`splat.${e.name}`);
      return;
    }
  }
  for (const e of EDITS) {
    out[e.stage] = out[e.stage].replace(
      e.anchor,
      e.mode === 'replace' ? e.text : e.mode === 'before' ? e.text + e.anchor : e.anchor + e.text,
    );
  }
  m.vertexShader = out.vertex;
  m.fragmentShader = out.fragment;
  Object.assign(m.uniforms, uniforms);
}

/** Called every frame from our post stage. */
export function updateTerrainUniforms(): void {
  const on = oursGraphics().effective().groundDetail;
  uniforms.uOursDetail.value = on ? DETAIL_STRENGTH : 0;
  if (on) uniforms.uOursDetailMap.value ??= detailTexture();
}
