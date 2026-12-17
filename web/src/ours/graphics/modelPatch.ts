// Ours, not upstream's: the hook into upstream's model shader (`render/gl/materials/modelShader.ts`) and materials
// (`MaterialFactory`), for the upgrades that change how models are lit or cut out (Phase 4b).
//
//   modelShader():            `return patchModelShader(key, {...})`   (ours: one line)
//   MaterialFactory.create(): `oursMaterial(m, key)` after the material is made   (ours: one line)
//
// The patch inserts our code at a few exact lines of upstream's fragment shader. Each upgrade is gated by a SHARED uniform (one object
// for every material, set by this module), so turning it on or off needs no recompile; with the uniform at 0 the shader does exactly
// what upstream's does. If upstream changes one of the anchor lines, the patch leaves the shader as upstream wrote it (the upgrade then
// does nothing) and the probe reports it: `__flyffDebug.ours.graphics.state().patch`.
//
// Step 2, rim light: a fresnel term on skinned, lit models (players, monsters, NPCs), as on the old line (user: "very nice, a clear
// difference"), with a strength slider (0..10, default 4).
//
// Step 1c, smooth cut-out edges (alpha to coverage): leaves, hair, fences cut out by the 0xB0 alpha test get their edge spread over
// about one pixel; with upstream's MSAA the samples smooth it. Needs MSAA (without it the state does nothing and the shader's wider
// edge would only fatten the cut-outs), so it is on only while the frame target is multisampled. Shadow casters keep the hard test.

import { a2cUniform } from './coverage';
import { pinProgram } from './programPin';
import { recordVariant } from './warmup';
import type { ModelMaterial } from '../../render/gl/materials/MaterialFactory';
import type { Material } from 'three';
import type { MaterialKey } from '../../render/gl/materials/key';
import { skyUniforms } from './skyLight';
import { SHADOW_GLSL, shadowUniforms } from './softShadow';
import {
  SUN_FRAGMENT_GLSL,
  registerCasterMaterial,
  setCasterUniform,
  sunUniforms,
} from './sunShadow';
import { oursGraphics } from './store';
import { pixelUniforms } from './pixelLight';
import { POINT_LIGHT_GLSL, pointUniforms } from './pointLights';
import { CLOUD_SHADOW_GLSL, cloudShadowUniforms } from './cloudShadow';
import { SWAY_DECL_GLSL, SWAY_GLSL, swayOneUniform, updateWind, windUniforms } from './wind';
import {
  CLUMP_FADE_DECL_GLSL,
  CLUMP_FADE_FRAG_DECL_GLSL,
  CLUMP_FADE_FRAG_GLSL,
  CLUMP_FADE_GLSL,
  clumpFadeUniforms,
} from './grassFade';
import { METAL_GLSL, metalUniforms, updateMetalUniforms } from './metal';
import { WET_GLSL } from './weather/wetGlsl';
import { rainUniforms } from './weather/rainState';
import { RANGE_FRAGMENT_GLSL, RANGE_VERTEX_GLSL, rangeUniforms, updateRange } from './objectRange';

/** The rim light's strength of a slider step 0..10: 0.1 up to 1.0; the default step 4 = 0.46 (the user, 2026-12-11: "a little stronger" than 0.3). */
export function rimStrength(level: number): number {
  return 0.1 + 0.09 * Math.min(10, Math.max(0, Math.round(level)));
}

/** Character shading: how much darker the far side gets at a slider step 0..10 (0.04 per step; default 5 = 0.2). */
export function formDepth(level: number): number {
  return 0.04 * Math.min(10, Math.max(0, Math.round(level)));
}

interface ShaderSourceLike {
  readonly vertex: string;
  readonly fragment: string;
  readonly defines: Record<string, string | number | boolean>;
}

/** The ink outlines' uniforms (outlines.ts sets them; here, not there: outlines.ts imports upstream's MaterialFactory, which imports
 * this module, and the cycle would read them before they exist). */
export const outlineUniforms = {
  uOursOutline: { value: 1 },
  uOursViewport: { value: [1, 1] as [number, number] },
};

/** The shared uniforms our patch declares (one object each, put into every model material). */
const uniforms = {
  uOursA2C: a2cUniform, // coverage.ts (shared with our mirrors)
  uOursRim: { value: 0 },
  uOursForm: { value: 0 },
  ...skyUniforms,
  ...shadowUniforms,
  ...sunUniforms,
  ...cloudShadowUniforms,
  ...pixelUniforms,
  ...pointUniforms,
  ...outlineUniforms,
  ...windUniforms,
  ...clumpFadeUniforms,
  ...rangeUniforms,
  ...metalUniforms,
  ...rainUniforms,
};

/** One insertion at an exact line of upstream's shader: `before` / `after` the anchor, or `replace` it. */
interface Edit {
  readonly name: string;
  readonly stage: 'vertex' | 'fragment';
  readonly anchor: string;
  readonly mode: 'before' | 'after' | 'replace';
  readonly text: string;
}

const EDITS: readonly Edit[] = [
  // ---- Object range edge fade (objectRange.ts): instanced static objects only (they carry aOursRange = class + 1)
  {
    name: 'range.decl',
    stage: 'vertex',
    anchor: 'uniform mat3 normalMatrix;\n',
    mode: 'after',
    text: `#ifdef INSTANCED
// ours: Object range edge fade (objectRange.ts)
in float aOursRange;
uniform vec4 uOursRangeLim;
uniform float uOursRangeFade;
out float vOursRangeLim;
out float vOursRangeD;
#endif
`,
  },
  {
    name: 'range.vertex',
    stage: 'vertex',
    anchor: '  vec4 mv = modelViewMatrix * vec4(pos, 1.0);\n',
    mode: 'after',
    text: RANGE_VERTEX_GLSL,
  },
  {
    name: 'range.in',
    stage: 'fragment',
    anchor: 'uniform float uCaster;\n',
    mode: 'after',
    text: `#ifdef INSTANCED
in float vOursRangeLim; // ours: Object range edge fade (objectRange.ts)
in float vOursRangeD;
#endif
`,
  },
  {
    name: 'range.fade',
    stage: 'fragment',
    anchor: '  fragColor = vec4(c, a);\n',
    mode: 'before',
    text: RANGE_FRAGMENT_GLSL,
  },
  // ---- step 5, wind sway (wind.ts): instanced static trees and plants carry aOursSway; one drawn on its own gets uOursSwayOne (B42)
  {
    name: 'wind.decl',
    stage: 'vertex',
    anchor: 'uniform mat3 normalMatrix;\n',
    mode: 'after',
    text: SWAY_DECL_GLSL,
  },
  // ---- our grass clumps' edge (grassFade.ts): the keep share in the vertex (before the sway), the dissolve in the fragment
  {
    name: 'grass.fadeDecl',
    stage: 'vertex',
    anchor: 'uniform mat3 normalMatrix;\n',
    mode: 'after',
    text: CLUMP_FADE_DECL_GLSL,
  },
  {
    name: 'grass.fadeIn',
    stage: 'fragment',
    anchor: 'uniform float uCaster;\n',
    mode: 'after',
    text: CLUMP_FADE_FRAG_DECL_GLSL,
  },
  {
    name: 'grass.dissolve',
    stage: 'fragment',
    anchor: '  fragColor = vec4(c, a);\n',
    mode: 'before',
    text: CLUMP_FADE_FRAG_GLSL,
  },
  {
    name: 'grass.fade',
    stage: 'vertex',
    anchor: '  vec4 mv = modelViewMatrix * vec4(pos, 1.0);\n',
    mode: 'before',
    text: CLUMP_FADE_GLSL,
  },
  {
    name: 'wind.sway',
    stage: 'vertex',
    anchor: '  vec4 mv = modelViewMatrix * vec4(pos, 1.0);\n',
    mode: 'before',
    text: SWAY_GLSL,
  },
  // ---- step 5, ink outlines (outlines.ts): compiled only into the OUTLINE twins, the model's own shader is unchanged
  {
    name: 'outline.uniforms',
    stage: 'vertex',
    anchor: 'uniform mat3 normalMatrix;\n',
    mode: 'after',
    text: `#ifdef OUTLINE
// ours: ink outlines, the hull pushed out by uOursOutline pixels
uniform float uOursOutline;
uniform vec2 uOursViewport;
out float vOursOfade;
#endif
`,
  },
  {
    name: 'outline.fade',
    stage: 'fragment',
    anchor: 'uniform float uCaster;\n',
    mode: 'after',
    text: `#ifdef OUTLINE
in float vOursOfade; // ours: ink outlines, the hull's width factor (0 = beyond its reach)
#endif
`,
  },
  {
    name: 'outline.hull',
    stage: 'vertex',
    anchor: '  gl_Position = projectionMatrix * mv;\n',
    mode: 'replace',
    text: `#ifdef OUTLINE
  // ours: the hull sits a few centimetres BEHIND the model (more further away, for the depth precision): the outline of one part can
  // then not cover another part just behind it (a helmet's brim drew "glasses" over the face when zoomed out)
  mv.xyz += normalize(mv.xyz) * (0.04 + 0.004 * length(mv.xyz));
#endif
  gl_Position = projectionMatrix * mv;
#ifdef OUTLINE
  {
    // ours: the view-space normal (normalMatrix: the inverse transpose, right for scaled meshes too; instanced draws: the mesh matrix is
    // the identity and nrm is already in world space); the hull grows along its direction ON SCREEN (clip units times the viewport: in
    // pixels, else the aspect ratio skews diagonals, review batch 7): the full width up to 10 m, thinner further (down to 40 %), gone
    // between 25 and 70 m
    vec3 oursOnv = normalMatrix * nrm;
    vec2 oursOdir = (projectionMatrix * vec4(oursOnv, 0.0)).xy * uOursViewport;
    float oursOlen = length(oursOdir);
    float oursOfade = (1.0 - smoothstep(25.0, 70.0, gl_Position.w)) * clamp(10.0 / gl_Position.w, 0.4, 1.0);
    vOursOfade = oursOfade;
    if (oursOlen > 1e-6)
      gl_Position.xy += oursOdir / oursOlen * (2.0 * uOursOutline / uOursViewport) * gl_Position.w * oursOfade;
  }
#endif
`,
  },
  {
    name: 'outline.ink',
    stage: 'fragment',
    anchor: 'void main() {\n',
    mode: 'after',
    text: `#ifdef OUTLINE
  {
    // ours: ink outline, near-black, faded into the fog like the model. Nothing beyond the hull's reach (its width is 0 there: only the
    // back shell would draw), and the same pixels dropped as the model's Object range dissolve: else the shell showed through its holes,
    // far props flat dark grey (B1)
    if (vOursOfade <= 0.0) discard;
${RANGE_FRAGMENT_GLSL}
    vec3 oursInk = vec3(0.05, 0.04, 0.06);
  #ifdef FOG
    oursInk = mix(uFogColor, oursInk, vFog);
  #endif
    fragColor = vec4(oursInk, 1.0);
    return;
  }
#endif
`,
  },
  // ---- step 1c, smooth cut-out edges
  {
    name: 'a2c.uniform',
    stage: 'fragment',
    anchor: `uniform float uCaster;
`,
    mode: 'after',
    text: `uniform float uOursA2C; // ours: smooth cut-out edges
`,
  },
  {
    name: 'a2c.test',
    stage: 'fragment',
    anchor: `#ifdef ALPHA_TEST
  // half a step below the reference so that 8-bit alpha 0xB0 passes exactly
  if (t.a < ALPHA_REF) discard;
#endif
`,
    mode: 'replace',
    text: `  float oursCov = 1.0; // ours: smooth cut-out edges (1 = upstream's full coverage)
#ifdef ALPHA_TEST
  if (uOursA2C > 0.5 && uCaster < 0.5) {
    // ours: the edge stays at ALPHA_REF but is spread over about one pixel; the MSAA samples smooth it
    oursCov = clamp((t.a - ALPHA_REF) / max(fwidth(t.a), 1e-4) + 0.5, 0.0, 1.0);
    if (oursCov <= 0.0) discard;
  } else if (t.a < ALPHA_REF) {
    // half a step below the reference so that 8-bit alpha 0xB0 passes exactly
    discard;
  }
#endif
`,
  },
  {
    name: 'a2c.output',
    stage: 'fragment',
    anchor: `  fragColor = vec4(c, a);
`,
    mode: 'replace',
    text: `  fragColor = vec4(c, a * oursCov);
`,
  },
  // ---- step 2, rim light and character shading (skinned, lit models: players, monsters, NPCs); the rim's GLSL is `rim.apply`
  // below, after our shadow (review batch 4: it reads the world normal / position the shadow edit carries, no varyings of its own)
  {
    name: 'rim.in',
    stage: 'fragment',
    anchor: `uniform vec3 uFogColor;
`,
    mode: 'after',
    text: `#if defined(GEO_SKINNED) && !defined(UNLIT)
uniform float uOursRim; // ours: rim light strength, 0 = off
uniform float uOursForm; // ours: character shading depth, 0 = off
uniform vec3 uOursSkyTint; // (sky lighting's tint and switch, shared; the tint keeps its last value while sky lighting is off)
uniform float uOursSkyLight;
uniform vec3 uDif;
#endif
`,
  },
  // ---- L3b, per-pixel light (pixelLight.ts): the light rebuilt per pixel, ambient + direct x the pixel's own N.L, times the sky tint (hair is lit by its colour)
  {
    name: 'pixel.apply',
    stage: 'fragment',
    anchor: '  vec3 c = t.rgb * vColor;\n',
    mode: 'replace',
    text: `  vec3 oursCol = vColor; // ours: L3b (off = upstream's vertex light)
#ifndef UNLIT
  // ours: our own shadow map and the cloud shadows (cloudShadow.ts), one visibility (1 = in the sun); here, before the light, so that
  // character shading knows it; applied in sun.apply, also read by the rim light and Metal glint
  float oursVisSun = oursCloudLight(vOursWP);
  if (uOursSunOn > 0.5) oursVisSun *= oursSunVisible2(vOursSunN, vOursSun);
  // the face's own normal toward the eye (screen derivatives, in uniform control flow): tells which side of a two-sided mesh is seen,
  // whatever the winding (mirrored nodes draw their back faces); used by the rim light and Metal glint, dropped by the compiler elsewhere
  // (of the camera-relative position: precise near the camera, B75)
  vec3 oursFaceN = cross(dFdx(vOursRel), dFdy(vOursRel));
  if (dot(oursFaceN, -vOursRel) < 0.0) oursFaceN = -oursFaceN;
#endif
#if !defined(UNLIT) && !defined(HAIR)
  if (uOursPixel > 0.5) {
    // the vertex's light rebuilt with the pixel's N.L: clamp(ambient + dif x N.L), then the sky tint (review batch 3: correcting the
    // vertex's CLAMPED colour by dif x (pixel - vertex N.L) darkened sunlit faces that sit at 1 and banded the light / shade edge)
    float oursNdl = max(0.0, dot(normalize(vOursWN), -uLightDir));
    oursCol = clamp(vOursAmbV + uDif * oursNdl, 0.0, 1.0) * vOursTintF;
  }
#endif
#if defined(GEO_SKINNED) && !defined(UNLIT)
  if (uOursForm > 0.0 && dot(uLightDir, uLightDir) > 1e-6) {
    // ours: character shading (charShade). Upstream's light min(N.L * dif + amb + 0.4, 1) sits at 1 on the whole sunlit half of a
    // character, so bodies read flat. A soft falloff over the whole body (half-Lambert wrap, smoothstepped) keeps the lit peak and
    // darkens toward the far side by up to uOursForm; it fades with the direct light's strength (the sun's, or the moon's with One
    // sun), and in a shadow (no direct light, no light side). Hair too: it scales the final light, whatever made it. Indoors without
    // a light direction: nothing (review batch 4, B24).
    float oursWrap = clamp(dot(normalize(vOursWN), -uLightDir) * 0.5 + 0.5, 0.0, 1.0);
    // the shade share: 0 in the light, 1 on the far side; a firmer band than plain half-Lambert (the light/shade edge reads)
    float oursShade = 1.0 - smoothstep(0.2, 0.75, oursWrap);
    oursShade *= clamp(dot(uDif, vec3(1.0 / 3.0)) / 0.6, 0.0, 1.0) * oursVisSun;
    // the shade takes the sky's colour (skyLight.ts tint, luminance 1: cool by day, warm at sunset), as a painter's shadow does;
    // per channel never above the light (the squared tint goes past 1 in its strong channel: a red far side at dusk, B22)
    vec3 oursTint = uOursSkyLight > 0.0 ? mix(vec3(1.0), uOursSkyTint * uOursSkyTint, oursShade) : vec3(1.0);
    oursCol *= min((1.0 - uOursForm * oursShade) * oursTint, vec3(1.0));
  }
#endif
  vec3 c = t.rgb * oursCol;
`,
  },
  // ---- step 3, sky lighting (skyLight.ts): the shade of the vertex light takes the hemisphere tint
  {
    name: 'sky.uniforms',
    stage: 'vertex',
    anchor: 'uniform float uNight;\n',
    mode: 'after',
    text: `// ours: sky lighting. The light is clamped at 1 (ambient + sun pass it on most lit faces), so the tint goes on the clamped light,
// weighted by the ambient's share of it: full on the shaded side, a little in the sun; not clamped again (the fragment multiplies
// the texture by it). uOursSkyLight 0 = upstream's light.
uniform float uOursSkyLight;
uniform vec3 uOursSkyTint;
uniform vec3 uOursGroundTint;
// ours: our own shadow map (sunShadow.ts): the map position, and the ambient share a shadowed surface keeps
uniform mat4 uOursSunMatrix;
uniform vec3 uOursSunDir;
uniform float uOursSunTexel;
uniform mat4 uOursSunMatrixN;
uniform float uOursSunTexelN;
out vec3 vOursSunN;
out vec3 vOursSun;
out float vOursAmbR;
// ours: L3b per-pixel light and L3b' night lights: the world position and normal; the vertex light's ambient part and its sky tint
// factor (per-pixel light rebuilds the light from them). The position goes RELATIVE TO THE CAMERA (the fragment rebuilds the world one):
// Flaris lies ~7000 m from the origin, where a 32-bit float steps ~0.5 mm, about a pixel on a close-up face at 4K, so derivatives of the
// world position were quantised and the face normal from them flipped at random (B75: white rim-light speckle)
out vec3 vOursRel;
out vec3 vOursWN;
out vec3 vOursAmbV;
out vec3 vOursTintF;
// ours: wet surfaces (weather/wetGlsl.ts): 1 on trees and plants (wind sway class), which get wet but never puddles
out float vOursNoPuddle;
vec3 oursSkyLit(vec3 lit, vec3 amb, float upY) {
  vec3 c = clamp(lit, 0.0, 1.0);
  float share = clamp(dot(amb, vec3(1.0)) / max(dot(lit, vec3(1.0)), 1e-4), 0.0, 1.0);
  vOursAmbR = share;
  vOursAmbV = amb;
  vOursTintF = vec3(1.0);
  if (uOursSkyLight <= 0.0) return c;
  vec3 hemi = mix(uOursGroundTint, uOursSkyTint, clamp(upY * 0.5 + 0.5, 0.0, 1.0));
  vOursTintF = mix(vec3(1.0), hemi, share);
  return c * vOursTintF;
}
`,
  },
  {
    name: 'sky.palette',
    stage: 'vertex',
    anchor: `  float ndl = max(0.0, dot(nWorld, -uLightDir));
  vColor = min(ndl * uDif + uSkinAmb, vec3(1.0));
`,
    mode: 'replace',
    text: `  float ndl = max(0.0, dot(nWorld, -uLightDir));
  vColor = oursSkyLit(ndl * uDif + uSkinAmb, uSkinAmb, normalize(nWorld).y); // ours: sky lighting (0 = upstream's min(.., 1))
`,
  },
  {
    name: 'sky.skinned',
    stage: 'vertex',
    anchor: `  float ndl = max(0.0, dot(normalize(nView), -lightView));
  vColor = min(ndl * uDif + uSkinAmb, vec3(1.0));
`,
    mode: 'replace',
    text: `  float ndl = max(0.0, dot(normalize(nView), -lightView));
  // ours: sky lighting; the world height of the view normal is its dot with the view's up (column 1 of the view rotation)
  vColor = oursSkyLit(ndl * uDif + uSkinAmb, uSkinAmb, dot(normalize(nView), mat3(viewMatrix)[1]));
`,
  },
  {
    name: 'sky.rigid',
    stage: 'vertex',
    anchor: '  vColor = clamp(uAmb + uAmbRender + uDif * ndl, 0.0, 1.0);\n',
    mode: 'replace',
    text: '  vColor = oursSkyLit(uAmb + uAmbRender + uDif * ndl, uAmb + uAmbRender, dot(normalize(nView), mat3(viewMatrix)[1])); // ours: sky lighting\n',
  },
  // ---- step 4, soft shadows (softShadow.ts): upstream's one lookup line becomes oursShadow (upstream's tap while off)
  {
    name: 'shadow.fn',
    stage: 'fragment',
    anchor: 'in vec3 vShadow;\n',
    mode: 'after',
    text: SHADOW_GLSL,
  },
  {
    name: 'shadow.lookup',
    stage: 'fragment',
    anchor: '    c *= textureLod(uShadowMap, vec2(suv.x, 1.0 - suv.y), 0.0).r;\n',
    mode: 'replace',
    text: '    c *= oursShadow(vec2(suv.x, 1.0 - suv.y)); // ours: soft shadows\n',
  },
  // ---- step 4b, our own shadow map (sunShadow.ts): every lit model receives
  {
    name: 'sun.vary',
    stage: 'vertex',
    anchor: '#ifdef REFLECT\n  vec3 nr = normalize(normalMatrix * nrm);',
    mode: 'before',
    text: `#ifndef UNLIT
  {
    // ours: our own shadow map; the point is pushed along its normal by up to ~2.5 texels as the light grazes it (no acne stripes)
    vec3 oursN = normalize(mat3(modelMatrix) * nrm);
    float oursGraze = 1.0 - abs(dot(oursN, -uOursSunDir));
    vec4 oursW = modelMatrix * vec4(pos, 1.0);
    vec3 oursPush = oursN * (0.5 + 2.0 * oursGraze);
    vOursSun = (uOursSunMatrix * vec4(oursW.xyz + oursPush * uOursSunTexel, 1.0)).xyz;
    vOursSunN = (uOursSunMatrixN * vec4(oursW.xyz + oursPush * uOursSunTexelN, 1.0)).xyz;
    vOursRel = oursW.xyz - cameraPosition;
    vOursWN = oursN;
#ifdef INSTANCED
    vOursNoPuddle = aOursSway.x > 0.5 ? 1.0 : 0.0;
#else
    vOursNoPuddle = uOursSwayOne.x > 0.5 ? 1.0 : 0.0;
#endif
  }
#endif
`,
  },
  {
    name: 'sun.decl',
    stage: 'fragment',
    anchor: 'uniform vec3 uFogColor;\n',
    mode: 'after',
    text: `#ifndef UNLIT
${SUN_FRAGMENT_GLSL}
${CLOUD_SHADOW_GLSL}
in vec3 vOursSun;
in vec3 vOursSunN;
in float vOursAmbR;
in vec3 vOursRel; // the position relative to the camera (B75); vOursWP below rebuilds the world position from it
in vec3 vOursWN;
in vec3 vOursAmbV;
in vec3 vOursTintF;
in float vOursNoPuddle;
uniform float uOursPixel;
uniform vec3 uLightDir;
uniform float uOursMetal; // ours: Metal glint (metal.ts): 1 on weapon / shield materials
uniform float uOursMetalLevel;
uniform vec4 uOursMetalTune;
uniform vec3 cameraPosition;
#define vOursWP (vOursRel + cameraPosition)
uniform vec3 uOursSunDir; // our shadow's light direction (Metal glint's highlight follows what blocks it)
#ifndef GEO_SKINNED
uniform vec3 uDif; // (rim.in declares it for skinned keys)
#endif
${POINT_LIGHT_GLSL}
#endif
#if !defined(UNLIT) && !defined(GEO_SKINNED)
${WET_GLSL}
#endif
`,
  },
  {
    name: 'sun.apply',
    stage: 'fragment',
    anchor: '#ifdef FOG\n  c = mix(uFogColor, c, vFog);\n#endif\n',
    mode: 'before',
    text: `#ifndef UNLIT
  // ours: our own shadow map and the cloud shadows, one visibility (oursVisSun, from pixel.apply): a shadowed surface keeps (darkness
  // of the way to) its ambient light only
  if (oursVisSun < 1.0) c *= mix(1.0, mix(1.0, vOursAmbR, uOursSunOn > 0.5 ? uOursSunDark : 0.85), 1.0 - oursVisSun);
#if !defined(INSTANCED) && !defined(HAIR) && !defined(MERGED_SLOTS)
  // (Metal glint: only weapon / shield materials carry it; statics, hair and merged bodies never do: not compiled there, B28)
${METAL_GLSL}
#endif
  // ours: L3b', the night lights around (after the shadow: a lamp lights what the moon's shadow darkens)
  if (uOursPLN > 0.0) c = min(c + t.rgb * oursPointLight(vOursWP, normalize(vOursWN)), vec3(1.0));
#endif
#if !defined(UNLIT) && !defined(GEO_SKINNED)
  c = oursWet(c, 1.0, vOursWP, normalize(vOursWN), cameraPosition, uFogColor, uDif, uLightDir, oursVisSun, vOursNoPuddle); // ours: wet surfaces (weather/wetGlsl.ts)
#endif
`,
  },
  // ---- step 2, rim light: after our shadow (inserted after sun.apply's text, before the fog), so a shadow dims it evenly all round
  {
    name: 'rim.apply',
    stage: 'fragment',
    anchor: `#ifdef FOG
  c = mix(uFogColor, c, vFog);
#endif
`,
    mode: 'before',
    text: `#if defined(GEO_SKINNED) && !defined(UNLIT)
  if (uOursRim > 0.0) {
    // ours: rim light, brightest where the surface turns away from the eye, in the light of the hour mixed toward the sky / fog colour
    // (warm at sunset, blue at night); before the fog, so it fades with it. The normal is taken on the seen side of the face (two-sided
    // cloth lights the same), and a smooth normal turned just past the outline counts as edge-on (review batch 4, B25: abs() folded
    // it back to a weak rim). Half as bright in a shadow.
    vec3 oursRn = normalize(vOursWN);
    if (dot(oursRn, oursFaceN) < 0.0) oursRn = -oursRn;
    float oursNdv = max(dot(oursRn, normalize(-vOursRel)), 0.0);
    float oursRim = pow(1.0 - oursNdv, 3.0) * uOursRim * mix(0.5, 1.0, oursVisSun);
    c = min(c + oursRim * mix(min(uDif, vec3(1.0)), uFogColor, 0.5), vec3(1.0));
  }
#endif
`,
  },
];

const missing = new Set<string>();

/** The anchors upstream's shader no longer has (empty = every patch applies). */
export function patchReport(): string[] {
  return [...missing];
}

/** Applies our patch to a model shader source: all edits, or none when an anchor is gone (upstream's shader as it is). */
export function patchModelShader<S extends ShaderSourceLike>(_key: MaterialKey, src: S): S {
  const out = { vertex: src.vertex, fragment: src.fragment };
  for (const e of EDITS) {
    if (out[e.stage].split(e.anchor).length !== 2) {
      missing.add(e.name); // reported by the probe (`ours.graphics.state().patch`)
      return src;
    }
  }
  for (const e of EDITS) {
    const text =
      e.mode === 'replace' ? e.text : e.mode === 'before' ? e.text + e.anchor : e.anchor + e.text;
    out[e.stage] = out[e.stage].replace(e.anchor, text);
  }
  return { ...src, vertex: out.vertex, fragment: out.fragment };
}

/** Materials with an alpha test drawn without blending: the ones whose `alphaToCoverage` state follows our switch. */
const cutOuts = new Set<WeakRef<Material>>();
let coverageOn = false;

/** `MaterialFactory.create`: our uniforms into the material, and its coverage state when it is a cut-out. */
export function oursMaterial(
  m: Material & { uniforms: Record<string, unknown> },
  key: MaterialKey,
): void {
  pinProgram(m); // its program survives the fades' material churn (programPin.ts, B8)
  recordVariant(m as unknown as ModelMaterial); // remembered for the shader warm-up behind the loading screen (warmup.ts)
  Object.assign(m.uniforms, uniforms);
  m.uniforms['uOursSwayOne'] = swayOneUniform(); // per material: set around the draws of a tree drawn on its own (wind.ts, B42)
  setCasterUniform(m.uniforms['uCaster']); // upstream's shared caster switch, for our shadow pass
  registerCasterMaterial(m); // its depth offset while our pass draws it
  if (key.alphaTest && key.blend === 'none') {
    const ref = new WeakRef(m);
    cutOuts.add(ref);
    // dropped when the factory disposes it (the set only pruned dead refs on a toggle before; review 2026-12-15)
    m.addEventListener('dispose', () => cutOuts.delete(ref));
    m.alphaToCoverage = coverageOn;
  }
}

/** Called every frame from our post stage (it knows whether the frame target is multisampled). */
export function updateModelUniforms(multisampled: boolean): void {
  const o = oursGraphics().effective();
  updateWind(); // the wind's time, direction and strength (wind.ts)
  updateRange(); // the Object range limits and the edge fade (objectRange.ts)
  updateMetalUniforms(); // Metal glint (metal.ts)
  uniforms.uOursRim.value = o.rimLight ? rimStrength(o.rimLevel) : 0;
  uniforms.uOursForm.value = o.charShade ? formDepth(o.charShadeLevel) : 0;
  const on = o.alphaToCoverage && multisampled;
  uniforms.uOursA2C.value = on ? 1 : 0;
  if (on !== coverageOn) {
    coverageOn = on;
    for (const ref of cutOuts) {
      const m = ref.deref();
      if (!m) cutOuts.delete(ref);
      else m.alphaToCoverage = on;
    }
  }
}

/** Probe: what the patch drives now. */
export function modelDebug(): {
  a2c: number;
  rim: number;
  form: number;
  cutOuts: number;
  coverageOn: boolean;
} {
  return {
    a2c: uniforms.uOursA2C.value,
    rim: uniforms.uOursRim.value,
    form: uniforms.uOursForm.value,
    cutOuts: cutOuts.size,
    coverageOn,
  };
}
