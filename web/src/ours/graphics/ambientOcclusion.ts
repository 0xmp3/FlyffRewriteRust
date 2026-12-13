// Ours, not upstream's: L4 of the lighting plan (Documents/Flyff/notes/phase4b-graphics.md, "Lighting engine"): ambient occlusion.
//
// Corners, the foot of a wall, the ground under a bench or a fence and the folds of a model get a little darker: the light from the
// sky reaches them less. The original has none; its painted textures carry some, so it stays subtle (the old line's note: "subtle or
// it muddies the painted textures"), and fades out with distance.
//
// How (screen-space, as most games of the time did it):
//   1. depth: right after our shadow map (the `shadowMap` pass hook), the opaque queue is drawn once more from the game camera at half
//      resolution, in upstream's caster mode (his skinning, instancing and alpha test), into our own depth texture. Upstream's frame has
//      none of its own (a multisampled colour target with a depth renderbuffer).
//   2. occlusion (post stage, half resolution): per pixel, 12 points in the hemisphere around its normal (rebuilt from the depth),
//      turned per pixel; a point behind the depth there is occluded. Range-checked, so a far wall does not darken what stands before it.
//   3. blur: 4 x 4 taps, only across similar depth (edges stay sharp).
//   4. composite: the frame x mix(1, occlusion, strength), before FXAA.
//
// Off = no extra pass, no target (released), upstream's frame.

import {
  DepthTexture,
  GLSL3,
  LinearFilter,
  Matrix4,
  Mesh,
  NearestFilter,
  OrthographicCamera,
  PlaneGeometry,
  RawShaderMaterial,
  RGBAFormat,
  Scene,
  type Texture,
  UnsignedByteType,
  UnsignedIntType,
  Vector2,
  type WebGLRenderer,
  WebGLRenderTarget,
} from 'three';
import { LAYER } from '../../render/layers';
import type { PassContext } from '../../render/passes';
import { oursGraphics } from './store';

/** Metres around a point that can occlude it. */
const RADIUS = 0.9;
/** The occlusion fades out between these distances from the camera (metres). */
const FADE_NEAR = 35;
const FADE_FAR = 70;

/** The slider step 0..10 to the occlusion's strength (step 5 = 0.5). */
export function aoStrength(level: number): number {
  return 0.1 * Math.min(10, Math.max(0, Math.round(level)));
}

const VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
void main() {
  gl_Position = vec4(position.xy, 0.0, 1.0);
}
`;

// the view-space position of a depth texel (shared by both passes)
const VIEW_GLSL = /* glsl */ `
uniform highp sampler2D uDepth;
uniform mat4 uInvProj;
uniform vec2 uSize;
vec3 viewAt(ivec2 p) {
  p = clamp(p, ivec2(0), ivec2(uSize) - 1);
  float d = texelFetch(uDepth, p, 0).r;
  vec2 uv = (vec2(p) + 0.5) / uSize;
  vec4 c = uInvProj * vec4(uv * 2.0 - 1.0, d * 2.0 - 1.0, 1.0);
  return c.xyz / c.w;
}
`;

const AO_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
${VIEW_GLSL}
uniform mat4 uProj;
uniform float uRadius;
uniform vec2 uFade;
layout(location = 0) out highp vec4 fragColor;

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  if (texelFetch(uDepth, p, 0).r >= 1.0) { fragColor = vec4(1.0); return; } // the sky
  vec3 P = viewAt(p);
  // the normal from the neighbours, each axis from the side nearer in depth (no smearing across an edge)
  vec3 r = viewAt(p + ivec2(1, 0)) - P;
  vec3 l = P - viewAt(p - ivec2(1, 0));
  vec3 u = viewAt(p + ivec2(0, 1)) - P;
  vec3 d = P - viewAt(p - ivec2(0, 1));
  vec3 dx = abs(r.z) < abs(l.z) ? r : l;
  vec3 dy = abs(u.z) < abs(d.z) ? u : d;
  vec3 N = normalize(cross(dx, dy));
  if (dot(N, -P) < 0.0) N = -N;
  vec3 T = normalize(cross(abs(N.y) < 0.99 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0), N));
  vec3 B = cross(N, T);
  // a turn per pixel (interleaved: the blur averages it out)
  float rot = fract(52.9829189 * fract(dot(vec2(p), vec2(0.06711056, 0.00583715)))) * 6.2831853;
  float occ = 0.0;
  for (int i = 0; i < 12; i++) {
    float t = (float(i) + 0.5) / 12.0;
    float a = float(i) * 2.3999632 + rot;
    float z = sqrt(1.0 - t);
    float s = sqrt(1.0 - z * z);
    vec3 dir = T * (cos(a) * s) + B * (sin(a) * s) + N * z;
    vec3 S = P + dir * (uRadius * mix(0.15, 1.0, t * t));
    vec4 c = uProj * vec4(S, 1.0);
    vec2 uv = c.xy / c.w * 0.5 + 0.5;
    if (uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0) continue;
    float sz = viewAt(ivec2(uv * uSize)).z;
    float range = smoothstep(0.0, 1.0, uRadius / max(abs(P.z - sz), 1e-3));
    occ += (sz >= S.z + 0.04 ? 1.0 : 0.0) * range;
  }
  float ao = 1.0 - occ / 12.0;
  ao = mix(ao, 1.0, smoothstep(uFade.x, uFade.y, -P.z));
  fragColor = vec4(ao, ao, ao, 1.0);
}
`;

const BLUR_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
${VIEW_GLSL}
uniform sampler2D uAo;
layout(location = 0) out highp vec4 fragColor;

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  float z = viewAt(p).z;
  float sum = 0.0;
  float w = 0.0;
  for (int y = -2; y < 2; y++) {
    for (int x = -2; x < 2; x++) {
      ivec2 q = clamp(p + ivec2(x, y), ivec2(0), ivec2(uSize) - 1);
      float k = 1.0 - smoothstep(0.1, 0.5, abs(viewAt(q).z - z) / max(-z * 0.05, 0.1));
      sum += texelFetch(uAo, q, 0).r * k;
      w += k;
    }
  }
  float ao = w > 0.0 ? sum / w : 1.0;
  fragColor = vec4(ao, ao, ao, 1.0);
}
`;

/** The composite (post.ts): the frame darkened by the occlusion. */
export const AO_COMPOSITE_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uScene;
uniform sampler2D uAo;
uniform vec2 uSize;
uniform float uStrength;
layout(location = 0) out highp vec4 fragColor;

void main() {
  vec3 c = texelFetch(uScene, ivec2(gl_FragCoord.xy), 0).rgb;
  float ao = texture(uAo, gl_FragCoord.xy / uSize).r;
  fragColor = vec4(c * mix(1.0, ao, uStrength), 1.0);
}
`;

function colourTarget(w: number, h: number, linear: boolean): WebGLRenderTarget {
  return new WebGLRenderTarget(w, h, {
    format: RGBAFormat,
    type: UnsignedByteType,
    minFilter: linear ? LinearFilter : NearestFilter,
    magFilter: linear ? LinearFilter : NearestFilter,
    depthBuffer: false,
    stencilBuffer: false,
    generateMipmaps: false,
  });
}

class AmbientOcclusion {
  private depth: WebGLRenderTarget | null = null;
  private ao: WebGLRenderTarget | null = null;
  private blurred: WebGLRenderTarget | null = null;
  /** The depth of this frame was drawn (the post stage computes from it, then clears the flag). */
  private fresh = false;
  readonly proj = new Matrix4();
  readonly invProj = new Matrix4();
  private readonly size = new Vector2();
  private readonly scene = new Scene();
  private readonly camera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  private readonly aoMat = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: AO_FRAGMENT,
    uniforms: {
      uDepth: { value: null },
      uInvProj: { value: this.invProj },
      uProj: { value: this.proj },
      uSize: { value: this.size },
      uRadius: { value: RADIUS },
      uFade: { value: new Vector2(FADE_NEAR, FADE_FAR) },
    },
    depthTest: false,
    depthWrite: false,
  });
  private readonly blurMat = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: BLUR_FRAGMENT,
    uniforms: {
      uDepth: { value: null },
      uInvProj: { value: this.invProj },
      uSize: { value: this.size },
      uAo: { value: null },
    },
    depthTest: false,
    depthWrite: false,
  });
  private readonly quad = new Mesh(new PlaneGeometry(2, 2), this.aoMat);
  calls = 0;

  constructor() {
    this.quad.frustumCulled = false;
    this.scene.add(this.quad);
  }

  release(): void {
    this.depth?.depthTexture?.dispose();
    this.depth?.dispose();
    this.ao?.dispose();
    this.blurred?.dispose();
    this.depth = this.ao = this.blurred = null;
    this.fresh = false;
  }

  /** Step 1, from our shadow pass hook: the opaque queue's depth from the game camera, half resolution. */
  drawDepth(ctx: PassContext, caster: { value: number } | null): void {
    const w = Math.max(1, Math.ceil(ctx.device.bufferWidth / 2));
    const h = Math.max(1, Math.ceil(ctx.device.bufferHeight / 2));
    if (this.depth?.width !== w || this.depth.height !== h) {
      this.release();
      const depth = new DepthTexture(w, h, UnsignedIntType);
      depth.minFilter = NearestFilter;
      depth.magFilter = NearestFilter;
      this.depth = new WebGLRenderTarget(w, h, {
        depthBuffer: true,
        depthTexture: depth,
        generateMipmaps: false,
        minFilter: NearestFilter,
        magFilter: NearestFilter,
      });
      this.ao = colourTarget(w, h, false);
      this.blurred = colourTarget(w, h, true);
    }
    const cam = ctx.camera.camera;
    const before = ctx.device.callsSoFar;
    const renderer = ctx.device.renderer;
    renderer.setRenderTarget(this.depth);
    renderer.clear(true, true, false);
    if (caster) caster.value = 1;
    try {
      ctx.device.renderTo(this.depth, ctx.scene, cam, [LAYER.opaque]);
    } finally {
      if (caster) caster.value = 0;
    }
    this.calls = ctx.device.callsSoFar - before;
    this.proj.copy(cam.projectionMatrix);
    this.invProj.copy(cam.projectionMatrixInverse);
    this.size.set(w, h);
    this.fresh = true;
  }

  /** Steps 2 and 3, from the post stage: the blurred occlusion of this frame, or null when there is no fresh depth. */
  compute(renderer: WebGLRenderer): Texture | null {
    if (!this.fresh || !this.depth || !this.ao || !this.blurred) return null;
    this.fresh = false;
    const depthTex = this.depth.depthTexture;
    const u = this.aoMat.uniforms;
    if (u['uDepth']) u['uDepth'].value = depthTex;
    this.quad.material = this.aoMat;
    renderer.setRenderTarget(this.ao);
    renderer.render(this.scene, this.camera);
    const b = this.blurMat.uniforms;
    if (b['uDepth']) b['uDepth'].value = depthTex;
    if (b['uAo']) b['uAo'].value = this.ao.texture;
    this.quad.material = this.blurMat;
    renderer.setRenderTarget(this.blurred);
    renderer.render(this.scene, this.camera);
    return this.blurred.texture;
  }

  get resolution(): [number, number] {
    return [this.size.x, this.size.y];
  }
}

const ao = new AmbientOcclusion();

/** From our shadow pass hook (sunShadow.ts), every frame: the depth while the upgrade is on; off releases everything. */
export function aoDepthPass(ctx: PassContext, caster: { value: number } | null): void {
  if (!oursGraphics().effective().ambientOcclusion) {
    ao.release();
    return;
  }
  ao.drawDepth(ctx, caster);
}

/** From the post stage: this frame's occlusion and its strength, or null (off, or no depth this frame). */
export function aoResult(renderer: WebGLRenderer): { texture: Texture; strength: number } | null {
  const o = oursGraphics().effective();
  if (!o.ambientOcclusion) return null;
  const texture = ao.compute(renderer);
  return texture ? { texture, strength: aoStrength(o.aoLevel) } : null;
}

/** Probe. */
export function aoDebug(): { resolution: [number, number]; calls: number } {
  return { resolution: ao.resolution, calls: ao.calls };
}
