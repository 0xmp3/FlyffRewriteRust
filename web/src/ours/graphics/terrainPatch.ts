// Ours, not upstream's: the hook into upstream's ground (splat) material (`render/terrain/splatMaterial.ts`), for the upgrades that
// change how the ground is drawn (Phase 4b). One marked line after the material is made: `patchSplatMaterial(m)`. It patches the
// shader strings at exact anchor lines (before the first compile) and adds our shared uniforms; with them at 0 the shader does what
// upstream's does. A changed anchor leaves upstream's shader as it is and the probe lists it (`state().patch`).
//
// Step 1d, ground detail: a fine noise (detailNoise.ts) over the ground up close, mean 1 (the average colour stays), 4 repeats per
// texture tile, fading out between 15 and 50 m; one factor for every splat pass, before the shadow and the fog. Strength 0.22 (the
// user's 2026-12-10 tuning on the old line: 0.3 was a bit strong on the Flaris cobbles).

import type { RawShaderMaterial } from 'three';
import { detailTexture } from './detailNoise';
import { oursGraphics } from './store';

const DETAIL_STRENGTH = 0.22;

const uniforms = {
  uOursDetail: { value: 0 },
  uOursDetailMap: { value: null as ReturnType<typeof detailTexture> | null },
};

const VERTEX_ANCHORS = {
  out: 'out vec3 vShadow;\n',
  dist: '  float dist = length(mv.xyz);\n',
} as const;

const FRAGMENT_ANCHORS = {
  in: 'in vec3 vShadow;\n',
  gradients: '  vec2 gy = dFdy(dUV);\n',
  shadow: '  // the shadow stage MODULATEs the colour',
} as const;

const missing = new Set<string>();

/** The anchors upstream's splat shader no longer has. */
export function terrainPatchReport(): string[] {
  return [...missing];
}

function hasAll(src: string, anchors: Record<string, string>, family: string): boolean {
  let ok = true;
  for (const [name, a] of Object.entries(anchors)) {
    if (src.split(a).length !== 2) {
      missing.add(`splat.${family}.${name}`);
      ok = false;
    }
  }
  return ok;
}

/** `createSplatMaterial`: our code into the shader strings, our uniforms into the material. */
export function patchSplatMaterial(m: RawShaderMaterial): void {
  const v = m.vertexShader;
  const f = m.fragmentShader;
  if (!hasAll(v, VERTEX_ANCHORS, 'vertex') || !hasAll(f, FRAGMENT_ANCHORS, 'fragment')) return;
  m.vertexShader = v
    .replace(VERTEX_ANCHORS.out, `${VERTEX_ANCHORS.out}out float vOursDist; // ours\n`)
    .replace(VERTEX_ANCHORS.dist, `${VERTEX_ANCHORS.dist}  vOursDist = dist; // ours\n`);
  m.fragmentShader = f
    .replace(
      FRAGMENT_ANCHORS.in,
      `${FRAGMENT_ANCHORS.in}in float vOursDist; // ours
uniform float uOursDetail; // ours: ground detail strength, 0 = off
uniform sampler2D uOursDetailMap;
`,
    )
    .replace(
      FRAGMENT_ANCHORS.gradients,
      `${FRAGMENT_ANCHORS.gradients}  // ours: ground detail, read here (uniform control flow, before the discard and the layer loop)
  float oursDetail = 1.0;
  if (uOursDetail > 0.0) {
    float n = texture(uOursDetailMap, dUV * 4.0).r;
    oursDetail = 1.0 + (n - 0.5) * 2.0 * uOursDetail * (1.0 - smoothstep(15.0, 50.0, vOursDist));
  }
`,
    )
    .replace(
      FRAGMENT_ANCHORS.shadow,
      `  S *= oursDetail; // ours: the same factor in every pass\n${FRAGMENT_ANCHORS.shadow}`,
    );
  Object.assign(m.uniforms, uniforms);
}

/** Called every frame from our post stage. */
export function updateTerrainUniforms(): void {
  const on = oursGraphics().effective().groundDetail;
  uniforms.uOursDetail.value = on ? DETAIL_STRENGTH : 0;
  if (on) uniforms.uOursDetailMap.value ??= detailTexture();
}
