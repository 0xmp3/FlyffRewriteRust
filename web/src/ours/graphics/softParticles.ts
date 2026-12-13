// Ours, not upstream's: soft particles ("soft sfx"), Phase 4b step 6, ported from the old line (f89c53ed) onto our hooks.
//
// Spells, flames, smoke and particles fade out where they come close to what is behind them, instead of cutting a hard line through
// the ground or a wall (the user, 2026-12-14, at the Buff Pang). Rings and magic circles lying flat on the ground keep their
// strength (a surface whose normal is nearly vertical is exempt: it lies within the fade distance everywhere). Glows, beams and sword
// trails stay as they are.
//
// The effects draw into the frame target and cannot read its depth; they read our half-resolution depth of the opaque world
// (viewDepth.ts, drawn by our shadow pass hook before the effects). Water is not in it (an effect does not fade against water).
//
// Hooks (each one marked `ours:` line): the effect quads and strips (`render/sfx/SfxRenderer.ts`, its `material()`), the particles
// (`ParticleMng.ts`) and the ribbons (`Tails.ts`) hand their new material to `oursSoftParticles`, which edits its shader text
// before its first compile (exact anchors, all or nothing: a missing anchor leaves upstream's shader and is reported) and shares
// our uniforms by reference. Off: the fade is exactly 1.0, upstream's picture.

import { Vector2, type Texture } from 'three';
import type { PassContext } from '../../render/passes';
import { oursGraphics } from './store';
import { viewDepth } from './viewDepth';

/** Metres over which an effect fades out in front of a surface (particles: half). */
export const SOFT_DISTANCE = 0.5;

export const softUniforms = {
  uOursSoftOn: { value: 0 },
  uOursSoftDepth: { value: null as Texture | null },
  uOursSoftNearFar: { value: new Vector2(1, 1000) },
  /** Our depth's size over the frame's (about 0.5). */
  uOursSoftScale: { value: new Vector2(0.5, 0.5) },
  /** A test factor on the fade distance (`softTune`, probe). */
  uOursSoftMul: { value: 1 },
};

const SOFT_GLSL = /* glsl */ `
// ours: soft particles (ours/graphics/softParticles.ts)
uniform float uOursSoftOn;
uniform highp sampler2D uOursSoftDepth;
uniform vec2 uOursSoftNearFar;
uniform vec2 uOursSoftScale;
uniform float uOursSoftMul;
float oursSoftViewZ(float d) {
  float n = uOursSoftNearFar.x;
  float f = uOursSoftNearFar.y;
  return 2.0 * n * f / (f + n - (d * 2.0 - 1.0) * (f - n));
}
float oursSoftFade(float soft) {
  if (uOursSoftOn < 0.5) return 1.0;
  float d = texelFetch(uOursSoftDepth, ivec2(gl_FragCoord.xy * uOursSoftScale), 0).r;
  if (d >= 1.0) return 1.0;
  return clamp((oursSoftViewZ(d) - oursSoftViewZ(gl_FragCoord.z)) / (soft * uOursSoftMul), 0.0, 1.0);
}
// upright and camera-facing surfaces fade; one lying flat (a ring on the ground) keeps its strength
float oursSoftFadeAt(float soft, vec3 world) {
  if (uOursSoftOn < 0.5) return 1.0;
  vec3 n = normalize(cross(dFdx(world), dFdy(world)));
  float upright = 1.0 - smoothstep(0.6, 0.85, abs(n.y));
  return mix(1.0, oursSoftFade(soft), upright);
}
`;

const FRAG_ANCHOR = 'layout(location = 0) out highp vec4 fragColor;\n';
const ALPHA_OUT = '  fragColor = vec4(t.rgb, t.a * vAlpha);\n';
const COLOUR_OUT = '  fragColor = vec4(t.rgb * vColor, 1.0);\n';
/** The world position into the fragment shader: the position the vertex shader projects. */
const POSITION_RE = /( {2}gl_Position = projectionMatrix \* viewMatrix \* vec4\((\w+), 1\.0\);\n)/;

export type SoftKind = 'sfx' | 'particles' | 'ribbon';

const missing = new Set<string>();

/** The kinds whose shader no longer has our anchors (empty = every patch applies). */
export function softPatchReport(): string[] {
  return [...missing];
}

interface ShaderMaterialLike {
  vertexShader: string;
  fragmentShader: string;
  uniforms: Record<string, unknown>;
}

/** Edits a new effect material's shaders (before its first compile) and shares our uniforms with it; returns it. */
export function oursSoftParticles<M extends ShaderMaterialLike>(kind: SoftKind, m: M): M {
  const v = m.vertexShader;
  const f = m.fragmentShader;
  if (kind === 'particles') {
    if (!f.includes(FRAG_ANCHOR) || !f.includes(COLOUR_OUT)) {
      missing.add(kind);
      return m;
    }
    // additive (One, One): the colour itself fades; particles are small, half the distance
    m.fragmentShader = f
      .replace(FRAG_ANCHOR, FRAG_ANCHOR + SOFT_GLSL)
      .replace(
        COLOUR_OUT,
        `  fragColor = vec4(t.rgb * vColor * oursSoftFade(${(SOFT_DISTANCE / 2).toFixed(2)}), 1.0); // ours: soft particles\n`,
      );
  } else {
    if (!f.includes(FRAG_ANCHOR) || !f.includes(ALPHA_OUT) || !POSITION_RE.test(v)) {
      missing.add(kind);
      return m;
    }
    // both blends use SrcAlpha: the alpha fades; the quads and strips exempt flat surfaces, the ribbons fade everywhere
    const fade =
      kind === 'sfx'
        ? `oursSoftFadeAt(${SOFT_DISTANCE.toFixed(2)}, vOursWorld)`
        : `oursSoftFade(${SOFT_DISTANCE.toFixed(2)})`;
    m.vertexShader = v
      .replace('void main() {', 'out vec3 vOursWorld; // ours: soft particles\nvoid main() {')
      .replace(POSITION_RE, '  vOursWorld = $2; // ours: soft particles\n$1');
    m.fragmentShader = f
      .replace(FRAG_ANCHOR, FRAG_ANCHOR + 'in vec3 vOursWorld;\n' + SOFT_GLSL)
      .replace(
        ALPHA_OUT,
        `  fragColor = vec4(t.rgb, t.a * vAlpha * ${fade}); // ours: soft particles\n`,
      );
  }
  Object.assign(m.uniforms, softUniforms);
  return m;
}

/** From viewPasses.ts, after the depth: this frame's values (the depth is valid while the switch is on). */
export function updateSoftParticles(ctx: PassContext | null): void {
  const on = ctx !== null && oursGraphics().effective().softParticles && viewDepth.target !== null;
  softUniforms.uOursSoftOn.value = on ? 1 : 0;
  if (!on) {
    softUniforms.uOursSoftDepth.value = null;
    return;
  }
  const cam = ctx.camera.camera;
  softUniforms.uOursSoftDepth.value = viewDepth.target?.depthTexture ?? null;
  softUniforms.uOursSoftNearFar.value.set(cam.near, cam.far);
  softUniforms.uOursSoftScale.value.set(
    viewDepth.size.x / Math.max(1, ctx.device.bufferWidth),
    viewDepth.size.y / Math.max(1, ctx.device.bufferHeight),
  );
}

/** Probe: a test factor on the fade distance (1 = 0.5 m). */
export function softTune(mul: number): number {
  softUniforms.uOursSoftMul.value = mul;
  return mul;
}
