// Ours, not upstream's: our post effects (Phase 4b). Upstream draws the world into one off-screen target and `RenderDevice.present()`
// copies it through the gamma / brightness / contrast LUT ("the ramp") to the canvas. Ours run in between, on our own target:
//
//   world target --(ours, only what is on)--> our target --(upstream's ramp)--> canvas
//
// Hook: one line in `present()` (marked `ours:`): the ramp reads `postProcess(renderer, target) ?? target.texture`. With every post
// effect off, `postProcess` returns null and draws nothing: upstream's frame, unchanged.
//
// Step 1b: FXAA (after Lottes' FXAA, the compact PC variant): low-contrast pixels stay exactly as they are, so the painted textures
// stay crisp; only edges are blended along their direction. Upstream's world target uses NEAREST filtering, so the in-between reads
// are a bilinear filter of our own (four `texelFetch`).

import {
  DataUtils,
  GLSL3,
  Mesh,
  NearestFilter,
  NoColorSpace,
  OrthographicCamera,
  PlaneGeometry,
  RawShaderMaterial,
  RGBAFormat,
  Scene,
  type Texture,
  UnsignedByteType,
  Vector2,
  type WebGLRenderer,
  WebGLRenderTarget,
} from 'three';
import { updateModelUniforms } from './modelPatch';
import { skyCloudsFrameEnd } from './clouds/skyClouds';
import { cloudSeaCover, cloudSeaFrameEnd } from './clouds/cloudSea';
import { inkDepth, inkDepthFrameEnd } from './frameDepth';
import { oursGraphics } from './store';
import { updateTerrainUniforms } from './terrainPatch';
import { updateSkyUniforms } from './skyLight';
import { updateShadowUniforms } from './softShadow';
import { updatePixelUniforms } from './pixelLight';
import { AO_COMPOSITE_FRAGMENT, aoResult } from './ambientOcclusion';
import { GRADE_FRAGMENT, gradeUniforms, updateGrade } from './colourGrade';
import { BLOOM_COMPOSITE_FRAGMENT, bloomResult } from './bloom';
import { richUniforms, SOFT_CLIP_FRAGMENT } from './richEffects';
import { INK_FRAGMENT, inkFog, inkInvProj, inkStep } from './outlines';

const VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
void main() {
  gl_Position = vec4(position.xy, 0.0, 1.0);
}
`;

const FXAA_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uScene;
uniform vec2 uSize;
layout(location = 0) out highp vec4 fragColor;

const vec3 LUMA = vec3(0.299, 0.587, 0.114);

vec3 px(ivec2 p) {
  return texelFetch(uScene, clamp(p, ivec2(0), ivec2(uSize) - 1), 0).rgb;
}
// bilinear read at a pixel position (pixel centres at .5)
vec3 bilinear(vec2 p) {
  vec2 q = p - 0.5;
  ivec2 i = ivec2(floor(q));
  vec2 f = fract(q);
  return mix(mix(px(i), px(i + ivec2(1, 0)), f.x), mix(px(i + ivec2(0, 1)), px(i + ivec2(1, 1)), f.x), f.y);
}

void main() {
  vec2 p = gl_FragCoord.xy;
  vec3 rgbM = px(ivec2(p));
  float lNW = dot(px(ivec2(p) + ivec2(-1, -1)), LUMA);
  float lNE = dot(px(ivec2(p) + ivec2(1, -1)), LUMA);
  float lSW = dot(px(ivec2(p) + ivec2(-1, 1)), LUMA);
  float lSE = dot(px(ivec2(p) + ivec2(1, 1)), LUMA);
  float lM = dot(rgbM, LUMA);
  float lMin = min(lM, min(min(lNW, lNE), min(lSW, lSE)));
  float lMax = max(lM, max(max(lNW, lNE), max(lSW, lSE)));
  if (lMax - lMin < max(0.0312, lMax * 0.125)) {
    fragColor = vec4(rgbM, 1.0);
    return;
  }
  vec2 dir = vec2(-((lNW + lNE) - (lSW + lSE)), (lNW + lSW) - (lNE + lSE));
  float reduce = max((lNW + lNE + lSW + lSE) * (0.25 / 8.0), 1.0 / 128.0);
  float rcp = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
  dir = clamp(dir * rcp, vec2(-8.0), vec2(8.0));
  vec3 a = 0.5 * (bilinear(p + dir * (1.0 / 3.0 - 0.5)) + bilinear(p + dir * (2.0 / 3.0 - 0.5)));
  vec3 b = a * 0.5 + 0.25 * (bilinear(p - dir * 0.5) + bilinear(p + dir * 0.5));
  float lB = dot(b, LUMA);
  fragColor = vec4((lB < lMin || lB > lMax) ? a : b, 1.0);
}
`;

class Post {
  private target: WebGLRenderTarget | null = null;
  /** The frame after the ambient occlusion (FXAA reads it when both are on). */
  private aoTarget: WebGLRenderTarget | null = null;
  /** The frame after the colour mood. */
  private gradeTarget: WebGLRenderTarget | null = null;
  /** The frame after the glow. */
  private bloomTarget: WebGLRenderTarget | null = null;
  /** The frame with the ink line (outlines.ts, mode 2). */
  private inkTarget: WebGLRenderTarget | null = null;
  private readonly ink = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: INK_FRAGMENT,
    uniforms: {
      uScene: { value: null },
      uDepth: { value: null },
      uInvProj: { value: inkInvProj },
      uFog: { value: inkFog },
      uSea: { value: null },
      uSeaOn: { value: 0 },
      uSize: { value: new Vector2(1, 1) },
      uStep: { value: 1 },
    },
    depthTest: false,
    depthWrite: false,
  });
  /** The half-float world frame brought back into 0..1 (richEffects.ts). */
  private clipTarget: WebGLRenderTarget | null = null;
  private readonly softClip = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: SOFT_CLIP_FRAGMENT,
    uniforms: { uScene: { value: null }, ...richUniforms },
    depthTest: false,
    depthWrite: false,
  });
  private readonly bloomComposite = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: BLOOM_COMPOSITE_FRAGMENT,
    uniforms: {
      uScene: { value: null },
      uGlow: { value: null },
      uSize: { value: new Vector2(1, 1) },
      uStrength: { value: 0 },
    },
    depthTest: false,
    depthWrite: false,
  });
  private readonly grade = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: GRADE_FRAGMENT,
    uniforms: { uScene: { value: null }, ...gradeUniforms },
    depthTest: false,
    depthWrite: false,
  });
  private readonly aoComposite = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: AO_COMPOSITE_FRAGMENT,
    uniforms: {
      uScene: { value: null },
      uAo: { value: null },
      uSize: { value: new Vector2(1, 1) },
      uStrength: { value: 0 },
    },
    depthTest: false,
    depthWrite: false,
  });
  private readonly scene = new Scene();
  private readonly camera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  private readonly fxaa = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: FXAA_FRAGMENT,
    uniforms: { uScene: { value: null }, uSize: { value: new Vector2(1, 1) } },
    depthTest: false,
    depthWrite: false,
  });
  private readonly quad = new Mesh(new PlaneGeometry(2, 2), this.fxaa);

  constructor(private readonly renderer: WebGLRenderer) {
    this.quad.frustumCulled = false;
    this.scene.add(this.quad);
  }

  private ensureTarget(w: number, h: number): WebGLRenderTarget {
    this.target = sized(this.target, w, h);
    return this.target;
  }

  /** Frees the targets of stages whose switch is off (review 2026-12-15: ~30 MB each at 4K stayed allocated after a switch went
   * off). By the switch, not by "skipped this frame", so a stage that pauses (no glow by day) does not churn its target. */
  private releaseOff(
    o: ReturnType<ReturnType<typeof oursGraphics>['effective']>,
    src: WebGLRenderTarget,
  ): void {
    if (src.texture.type === UnsignedByteType) this.clipTarget = release(this.clipTarget);
    if (!o.ambientOcclusion) this.aoTarget = release(this.aoTarget);
    if (!o.bloom) this.bloomTarget = release(this.bloomTarget);
    if (!o.colourGrade) this.gradeTarget = release(this.gradeTarget);
    if (!o.fxaa) this.target = release(this.target);
    if (o.outlineMode < 2) this.inkTarget = release(this.inkTarget);
  }

  process(src: WebGLRenderTarget): Texture | null {
    const o = oursGraphics().effective();
    this.releaseOff(o, src);
    let tex: Texture = src.texture;
    let last: WebGLRenderTarget | null = null;
    // rich effect colours (richEffects.ts): a half-float world frame is soft-clipped into 0..1 first; everything after reads 8 bits
    if (src.texture.type !== UnsignedByteType) {
      this.clipTarget = sized(this.clipTarget, src.width, src.height);
      const u = this.softClip.uniforms['uScene'];
      if (u) u.value = tex;
      this.quad.material = this.softClip;
      this.renderer.setRenderTarget(this.clipTarget);
      this.renderer.render(this.scene, this.camera);
      tex = this.clipTarget.texture;
      last = this.clipTarget;
    }
    // L4: ambient occlusion (ambientOcclusion.ts) first, on the frame as upstream drew it
    const ao = aoResult(this.renderer);
    if (ao) {
      this.aoTarget = sized(this.aoTarget, src.width, src.height);
      const u = this.aoComposite.uniforms;
      if (u['uScene']) u['uScene'].value = tex;
      if (u['uAo']) u['uAo'].value = ao.texture;
      (u['uSize']?.value as Vector2 | undefined)?.set(src.width, src.height);
      if (u['uStrength']) u['uStrength'].value = ao.strength;
      this.quad.material = this.aoComposite;
      this.renderer.setRenderTarget(this.aoTarget);
      this.renderer.render(this.scene, this.camera);
      tex = this.aoTarget.texture;
      last = this.aoTarget;
    }
    // step 7: the glow of what emits light (bloom.ts)
    const glow = bloomResult(this.renderer);
    if (glow) {
      this.bloomTarget = sized(this.bloomTarget, src.width, src.height);
      const u = this.bloomComposite.uniforms;
      if (u['uScene']) u['uScene'].value = tex;
      if (u['uGlow']) u['uGlow'].value = glow.texture;
      (u['uSize']?.value as Vector2 | undefined)?.set(src.width, src.height);
      if (u['uStrength']) u['uStrength'].value = glow.strength;
      this.quad.material = this.bloomComposite;
      this.renderer.setRenderTarget(this.bloomTarget);
      this.renderer.render(this.scene, this.camera);
      tex = this.bloomTarget.texture;
      last = this.bloomTarget;
    }
    // L4: the colour mood of the hour (colourGrade.ts)
    if (updateGrade()) {
      this.gradeTarget = sized(this.gradeTarget, src.width, src.height);
      const u = this.grade.uniforms;
      if (u['uScene']) u['uScene'].value = tex;
      this.quad.material = this.grade;
      this.renderer.setRenderTarget(this.gradeTarget);
      this.renderer.render(this.scene, this.camera);
      tex = this.gradeTarget.texture;
      last = this.gradeTarget;
    }
    if (o.fxaa) {
      const out = this.ensureTarget(src.width, src.height);
      const u = this.fxaa.uniforms;
      if (u['uScene']) u['uScene'].value = tex;
      (u['uSize']?.value as Vector2 | undefined)?.set(src.width, src.height);
      this.quad.material = this.fxaa;
      this.renderer.setRenderTarget(out);
      this.renderer.render(this.scene, this.camera);
      tex = out.texture;
      last = out;
    }
    // step 5, ink outlines "All" (outlines.ts): the ink line from our depth, last, so FXAA does not soften it
    const depth = inkDepth(); // the frame's own, full resolution, copied after the water (frameDepth.ts)
    if (o.outlineMode >= 2 && depth) {
      this.inkTarget = sized(this.inkTarget, src.width, src.height);
      const u = this.ink.uniforms;
      if (u['uScene']) u['uScene'].value = tex;
      if (u['uDepth']) u['uDepth'].value = depth;
      const sea = cloudSeaCover();
      if (u['uSea']) u['uSea'].value = sea;
      if (u['uSeaOn']) u['uSeaOn'].value = sea ? 1 : 0;
      if (u['uStep']) u['uStep'].value = inkStep(src.height);
      (u['uSize']?.value as Vector2 | undefined)?.set(src.width, src.height);
      this.quad.material = this.ink;
      this.renderer.setRenderTarget(this.inkTarget);
      this.renderer.render(this.scene, this.camera);
      tex = this.inkTarget.texture;
      last = this.inkTarget;
      if (u['uSea']) u['uSea'].value = null; // not kept bound (a feedback loop when the sea draws into it next frame)
    }
    answer(last, this.renderer, src);
    return last ? tex : null;
  }
}

/** Disposes a target (null stays null). */
function release(t: WebGLRenderTarget | null): null {
  t?.dispose();
  return null;
}

/** A colour target of the frame's size (made, or resized). */
function sized(t: WebGLRenderTarget | null, w: number, h: number): WebGLRenderTarget {
  if (!t) {
    t = new WebGLRenderTarget(w, h, {
      format: RGBAFormat,
      type: UnsignedByteType,
      minFilter: NearestFilter,
      magFilter: NearestFilter,
      depthBuffer: false,
      stencilBuffer: false,
      generateMipmaps: false,
    });
    t.texture.colorSpace = NoColorSpace;
  } else if (t.width !== w || t.height !== h) {
    t.setSize(w, h);
  }
  return t;
}

const posts = new WeakMap<WebGLRenderer, Post>();

// ---- debug: a region of the world target and of our output, read in the same frame (probe `ours.graphics.peek`) ----------------

/** A region in target pixels (origin bottom-left, as GL reads). */
export interface PeekRegion {
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
}

export interface PeekResult {
  readonly region: PeekRegion;
  /** Upstream's world target (before ours) and what the ramp reads (ours, or the same when nothing is on): RGBA rows bottom-up. */
  readonly before: Uint8Array;
  readonly after: Uint8Array;
  /** Pixels whose RGB differs, and the largest channel difference. */
  readonly changed: number;
  readonly maxDelta: number;
}

let pending: { region: PeekRegion; resolve: (r: PeekResult) => void } | null = null;

/** Reads `region` of the next presented frame, before and after our post effects. */
export function peek(region: PeekRegion): Promise<PeekResult> {
  return new Promise((resolve) => {
    pending = { region, resolve };
  });
}

function answer(
  out: WebGLRenderTarget | null,
  renderer: WebGLRenderer,
  src: WebGLRenderTarget,
): void {
  if (!pending) return;
  const { region, resolve } = pending;
  pending = null;
  const n = region.w * region.h * 4;
  const before = new Uint8Array(n);
  const after = new Uint8Array(n);
  if (src.texture.type === UnsignedByteType)
    renderer.readRenderTargetPixels(src, region.x, region.y, region.w, region.h, before);
  else {
    // a half-float world frame (richEffects.ts): read as halves, shown clamped to 8 bits
    const f = new Uint16Array(n);
    renderer.readRenderTargetPixels(src, region.x, region.y, region.w, region.h, f);
    for (let i = 0; i < n; i++)
      before[i] = Math.round(Math.min(1, Math.max(0, DataUtils.fromHalfFloat(f[i] ?? 0))) * 255);
  }
  if (out) renderer.readRenderTargetPixels(out, region.x, region.y, region.w, region.h, after);
  else after.set(before);
  let changed = 0;
  let maxDelta = 0;
  for (let i = 0; i < n; i += 4) {
    let d = 0;
    for (let c = 0; c < 3; c++)
      d = Math.max(d, Math.abs((before[i + c] ?? 0) - (after[i + c] ?? 0)));
    if (d > 0) changed++;
    maxDelta = Math.max(maxDelta, d);
  }
  resolve({ region, before, after, changed, maxDelta });
}

/**
 * `RenderDevice.present()`: runs our post effects on the world target and returns the texture the ramp should read, or `null` when
 * none is on (the ramp then reads upstream's target as it always did).
 */
export function postProcess(renderer: WebGLRenderer, src: WebGLRenderTarget): Texture | null {
  cloudSeaFrameEnd(); // the cloud sea decides afresh next frame
  skyCloudsFrameEnd(); // the cloud shadows off when our clouds did not run this frame (indoors, a continent's sky)
  updateModelUniforms(src.samples > 0); // the next frame's model upgrades
  updateTerrainUniforms(); // and ground upgrades
  updateSkyUniforms(); // and the sky lighting of both
  updateShadowUniforms(); // and their soft shadows
  updatePixelUniforms(); // and the per-pixel light (L3b)
  let post = posts.get(renderer);
  if (!post) {
    const o = oursGraphics().effective();
    const half = src.texture.type !== UnsignedByteType; // rich effect colours: the ramp needs the soft clip
    if (
      !o.fxaa &&
      !o.ambientOcclusion &&
      !o.colourGrade &&
      !o.bloom &&
      !half &&
      o.outlineMode < 2
    ) {
      answer(null, renderer, src);
      return null; // nothing allocated until something is on
    }
    post = new Post(renderer);
    posts.set(renderer, post);
  }
  const out = post.process(src);
  inkDepthFrameEnd(); // the ink's depth copy is this frame's only
  return out;
}
