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

import type { Material } from 'three';
import type { MaterialKey } from '../../render/gl/materials/key';
import { oursGraphics } from './store';

/** The rim light's strength of a slider step 0..10: 0.1 up to 1.0; the default step 4 = 0.46 (the user, 2026-12-11: "a little stronger" than 0.3). */
export function rimStrength(level: number): number {
  return 0.1 + 0.09 * Math.min(10, Math.max(0, Math.round(level)));
}

interface ShaderSourceLike {
  readonly vertex: string;
  readonly fragment: string;
  readonly defines: Record<string, string | number | boolean>;
}

/** The shared uniforms our patch declares (one object each, put into every model material). */
const uniforms = {
  uOursA2C: { value: 0 },
  uOursRim: { value: 0 },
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
  // ---- step 2, rim light (skinned, lit models: players, monsters, NPCs)
  {
    name: 'rim.out',
    stage: 'vertex',
    anchor: `out float vFog;
`,
    mode: 'after',
    text: `#if defined(GEO_SKINNED) && !defined(UNLIT)
// ours: rim light, the view-space normal and the vector to the eye
out vec3 vOursRimN;
out vec3 vOursRimV;
#endif
`,
  },
  {
    name: 'rim.vary',
    stage: 'vertex',
    anchor: `#ifdef REFLECT
  vec3 nr = normalize(normalMatrix * nrm);`,
    mode: 'before',
    text: `#if defined(GEO_SKINNED) && !defined(UNLIT)
  // ours: rim light (the palette paths carry the bone-blended normal in model space)
  #ifdef USE_PALETTE
  vOursRimN = mat3(viewMatrix) * (mat3(modelMatrix) * nrm);
  #else
  vOursRimN = normalMatrix * nrm;
  #endif
  vOursRimV = -mv.xyz;
#endif
`,
  },
  {
    name: 'rim.in',
    stage: 'fragment',
    anchor: `uniform vec3 uFogColor;
`,
    mode: 'after',
    text: `#if defined(GEO_SKINNED) && !defined(UNLIT)
uniform float uOursRim; // ours: rim light strength, 0 = off
uniform vec3 uDif;
in vec3 vOursRimN;
in vec3 vOursRimV;
#endif
`,
  },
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
    // ours: rim light, brightest where the surface turns away from the eye (abs: two-sided cloth lights the same), in the light of
    // the hour mixed toward the sky / fog colour (warm at sunset, blue at night); before the fog, so it fades with it
    float oursNdv = abs(dot(normalize(vOursRimN), normalize(vOursRimV)));
    float oursRim = pow(1.0 - oursNdv, 3.0) * uOursRim;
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
  Object.assign(m.uniforms, uniforms);
  if (key.alphaTest && key.blend === 'none') {
    cutOuts.add(new WeakRef(m));
    m.alphaToCoverage = coverageOn;
  }
}

/** Called every frame from our post stage (it knows whether the frame target is multisampled). */
export function updateModelUniforms(multisampled: boolean): void {
  const o = oursGraphics().effective();
  uniforms.uOursRim.value = o.rimLight ? rimStrength(o.rimLevel) : 0;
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
export function modelDebug(): { a2c: number; rim: number; cutOuts: number; coverageOn: boolean } {
  return {
    a2c: uniforms.uOursA2C.value,
    rim: uniforms.uOursRim.value,
    cutOuts: cutOuts.size,
    coverageOn,
  };
}
