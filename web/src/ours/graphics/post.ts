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
import { oursGraphics } from './store';
import { updateTerrainUniforms } from './terrainPatch';
import { updateSkyUniforms } from './skyLight';
import { updateShadowUniforms } from './softShadow';
import { updatePixelUniforms } from './pixelLight';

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
    if (!this.target) {
      this.target = new WebGLRenderTarget(w, h, {
        format: RGBAFormat,
        type: UnsignedByteType,
        minFilter: NearestFilter,
        magFilter: NearestFilter,
        depthBuffer: false,
        stencilBuffer: false,
        generateMipmaps: false,
      });
      this.target.texture.colorSpace = NoColorSpace;
    } else if (this.target.width !== w || this.target.height !== h) {
      this.target.setSize(w, h);
    }
    return this.target;
  }

  process(src: WebGLRenderTarget): Texture | null {
    const o = oursGraphics().effective();
    if (!o.fxaa) {
      answer(null, this.renderer, src);
      return null;
    }
    const out = this.ensureTarget(src.width, src.height);
    const u = this.fxaa.uniforms;
    if (u['uScene']) u['uScene'].value = src.texture;
    (u['uSize']?.value as Vector2 | undefined)?.set(src.width, src.height);
    this.renderer.setRenderTarget(out);
    this.renderer.render(this.scene, this.camera);
    answer(out, this.renderer, src);
    return out.texture;
  }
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
  renderer.readRenderTargetPixels(src, region.x, region.y, region.w, region.h, before);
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
  updateModelUniforms(src.samples > 0); // the next frame's model upgrades
  updateTerrainUniforms(); // and ground upgrades
  updateSkyUniforms(); // and the sky lighting of both
  updateShadowUniforms(); // and their soft shadows
  updatePixelUniforms(); // and the per-pixel light (L3b)
  let post = posts.get(renderer);
  if (!post) {
    if (!oursGraphics().effective().fxaa) {
      answer(null, renderer, src);
      return null; // nothing allocated until something is on
    }
    post = new Post(renderer);
    posts.set(renderer, post);
  }
  return post.process(src);
}
