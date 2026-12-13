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
// Step 1c, smooth cut-out edges (alpha to coverage): leaves, hair, fences cut out by the 0xB0 alpha test get their edge spread over
// about one pixel; with upstream's MSAA the samples smooth it. Needs MSAA (without it the state does nothing and the shader's wider
// edge would only fatten the cut-outs), so it is on only while the frame target is multisampled. Shadow casters keep the hard test.

import type { Material } from 'three';
import type { MaterialKey } from '../../render/gl/materials/key';
import { oursGraphics } from './store';

interface ShaderSourceLike {
  readonly vertex: string;
  readonly fragment: string;
  readonly defines: Record<string, string | number | boolean>;
}

/** The shared uniforms our patch declares (one object each, put into every model material). */
const uniforms = {
  uOursA2C: { value: 0 },
};

const ANCHORS = {
  casterUniform: 'uniform float uCaster;\n',
  alphaTest: `#ifdef ALPHA_TEST
  // half a step below the reference so that 8-bit alpha 0xB0 passes exactly
  if (t.a < ALPHA_REF) discard;
#endif
`,
  output: '  fragColor = vec4(c, a);\n',
} as const;

const DECLARE = `uniform float uCaster;
uniform float uOursA2C; // ours: smooth cut-out edges
`;

const ALPHA_TEST = `  float oursCov = 1.0; // ours: smooth cut-out edges (1 = upstream's full coverage)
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
`;

const OUTPUT = '  fragColor = vec4(c, a * oursCov);\n';

const missing = new Set<string>();

/** The anchors upstream's shader no longer has (empty = every patch applies). */
export function patchReport(): string[] {
  return [...missing];
}

/** Applies our patch to a model shader source (vertex untouched for now). */
export function patchModelShader<S extends ShaderSourceLike>(_key: MaterialKey, src: S): S {
  let f = src.fragment;
  for (const [name, anchor] of Object.entries(ANCHORS)) {
    if (f.split(anchor).length !== 2) {
      missing.add(name); // reported by the probe (`ours.graphics.state().patch`)
      return src;
    }
  }
  f = f
    .replace(ANCHORS.casterUniform, DECLARE)
    .replace(ANCHORS.alphaTest, ALPHA_TEST)
    .replace(ANCHORS.output, OUTPUT);
  return { ...src, fragment: f };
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
  const on = oursGraphics().effective().alphaToCoverage && multisampled;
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
export function modelDebug(): { a2c: number; cutOuts: number; coverageOn: boolean } {
  return { a2c: uniforms.uOursA2C.value, cutOuts: cutOuts.size, coverageOn };
}
