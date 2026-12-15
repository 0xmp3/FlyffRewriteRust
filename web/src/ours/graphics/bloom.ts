// Ours, not upstream's: bloom ("glow"), Phase 4b step 7, ported from the old line's `render/bloom.ts` onto our hooks.
//
// Not a brightness threshold: the 2006 art is bright (white sand, sky, paper colours) and a threshold would make Flaris glow at noon.
// Only what emits light glows, drawn a second time into a glow buffer of its own:
//   - the night light parts of models (`userData.nightOnly`: lit windows, Darkon's lamps), with their own additive materials;
//   - a halo at every night light (pointLights.ts), so the lamps of our table (lampTable.ts) glow as well.
// Both are depth-tested against the frame's depth (viewDepth.ts: the glow is drawn into its colour buffer, after the depth), so a
// wall hides a glow behind it. Then a "dual" blur (downsamples to 1/32, additive upsamples back to 1/4) and a screen blend onto
// the frame in our post stage. Effect glow (spells) is a later step: it needs a hook into the effect scenes.
//
// Off = no glow draw, no blur, targets released: upstream's frame.

import {
  AdditiveBlending,
  BufferAttribute,
  BufferGeometry,
  Color,
  CustomBlending,
  AddEquation,
  GLSL3,
  HalfFloatType,
  LinearFilter,
  Mesh,
  NoBlending,
  NoColorSpace,
  OneFactor,
  OrthographicCamera,
  Points,
  RawShaderMaterial,
  RGBAFormat,
  Scene,
  type Texture,
  UnsignedByteType,
  Vector2,
  type WebGLRenderer,
  WebGLRenderTarget,
  type Object3D,
} from 'three';
import { LAYER } from '../../render/layers';
import type { PassContext } from '../../render/passes';
import { MAX_LIGHTS, pointLightData } from './pointLights';
import { oursGraphics } from './store';
import { viewDepth } from './viewDepth';

/** The glow strength of a slider step: none at 0, 0.6 at the default 5 (the old line's confirmed value), 1.2 at 10. */
export function glowStrength(level: number): number {
  return 0.12 * Math.min(10, Math.max(0, Math.round(level)));
}

/** Blur levels below the glow buffer (itself 1/2 of the frame): 1/4 .. 1/32. */
const LEVELS = 4;
/** A halo's size (metres) and its brightness against its light's colour. */
const HALO_SIZE = 1.6;
const HALO_GAIN = 0.7;

const VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
out vec2 vUv;
void main() {
  vUv = position.xy * 0.5 + 0.5;
  gl_Position = vec4(position.xy, 0.0, 1.0);
}
`;

// dual-filter downsample: the centre and four diagonal reads half a source texel away (bilinear: 16 texels); the first one keeps
// only the bright cores (a faint additive haze over a wide area is not light; summed over the blur it turns into clouds)
const DOWN = /* glsl */ `
precision highp float;
uniform sampler2D uSrc;
uniform vec2 uHalf;
uniform float uKnee;
in vec2 vUv;
layout(location = 0) out highp vec4 fragColor;
vec3 tap(vec2 uv) {
  vec3 c = texture(uSrc, uv).rgb;
  if (uKnee < 0.5) return c;
  return c * smoothstep(0.15, 0.5, max(c.r, max(c.g, c.b)));
}
void main() {
  vec3 s = tap(vUv) * 4.0;
  s += tap(vUv - uHalf);
  s += tap(vUv + uHalf);
  s += tap(vUv + vec2(uHalf.x, -uHalf.y));
  s += tap(vUv - vec2(uHalf.x, -uHalf.y));
  fragColor = vec4(s * 0.125, 1.0);
}
`;

// dual-filter upsample: a tent of eight reads around the pixel, added onto the larger level
const UP = /* glsl */ `
precision highp float;
uniform sampler2D uSrc;
uniform vec2 uHalf;
in vec2 vUv;
layout(location = 0) out highp vec4 fragColor;
void main() {
  vec2 h = uHalf;
  vec3 s = texture(uSrc, vUv + vec2(-2.0 * h.x, 0.0)).rgb;
  s += texture(uSrc, vUv + vec2(-h.x, h.y)).rgb * 2.0;
  s += texture(uSrc, vUv + vec2(0.0, 2.0 * h.y)).rgb;
  s += texture(uSrc, vUv + vec2(h.x, h.y)).rgb * 2.0;
  s += texture(uSrc, vUv + vec2(2.0 * h.x, 0.0)).rgb;
  s += texture(uSrc, vUv + vec2(h.x, -h.y)).rgb * 2.0;
  s += texture(uSrc, vUv + vec2(0.0, -2.0 * h.y)).rgb;
  s += texture(uSrc, vUv + vec2(-h.x, -h.y)).rgb * 2.0;
  fragColor = vec4(s / 12.0, 1.0);
}
`;

/** The composite (post.ts): a screen blend of the glow onto the frame. */
export const BLOOM_COMPOSITE_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uScene;
uniform sampler2D uGlow;
uniform vec2 uSize;
uniform float uStrength;
layout(location = 0) out highp vec4 fragColor;
void main() {
  vec3 c = texelFetch(uScene, ivec2(gl_FragCoord.xy), 0).rgb;
  vec3 g = min(texture(uGlow, gl_FragCoord.xy / uSize).rgb * uStrength, vec3(1.0));
  fragColor = vec4(1.0 - (1.0 - c) * (1.0 - g), 1.0);
}
`;

// the halos: one point sprite per night light, sized in metres, a soft round falloff, additive, depth-tested
const HALO_VERTEX = /* glsl */ `
precision highp float;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform float uScale;
in vec3 position;
in vec3 color;
out vec3 vColor;
void main() {
  vec4 mv = modelViewMatrix * vec4(position, 1.0);
  gl_Position = projectionMatrix * mv;
  gl_PointSize = clamp(uScale / max(-mv.z, 0.1), 0.0, 256.0);
  vColor = color;
}
`;
const HALO_FRAGMENT = /* glsl */ `
precision highp float;
in vec3 vColor;
layout(location = 0) out highp vec4 fragColor;
void main() {
  vec2 d = gl_PointCoord * 2.0 - 1.0;
  float a = exp(-4.0 * dot(d, d));
  fragColor = vec4(vColor * a, 1.0);
}
`;

function blurMaterial(fragment: string, additive: boolean): RawShaderMaterial {
  return new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: fragment,
    uniforms: { uSrc: { value: null }, uHalf: { value: new Vector2() }, uKnee: { value: 0 } },
    depthTest: false,
    depthWrite: false,
    ...(additive
      ? {
          transparent: true,
          blending: CustomBlending,
          blendEquation: AddEquation,
          blendSrc: OneFactor,
          blendDst: OneFactor,
        }
      : { blending: NoBlending }),
  });
}

class Bloom {
  private mips: WebGLRenderTarget[] = [];
  private readonly down = blurMaterial(DOWN, false);
  private readonly up = blurMaterial(UP, true);
  private readonly quad: Mesh;
  private readonly quadScene = new Scene();
  private readonly quadCamera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  private readonly hidden: Object3D[] = [];
  private readonly clearScratch = new Color();
  // halos
  private readonly haloGeo = new BufferGeometry();
  private readonly haloPos = new Float32Array(MAX_LIGHTS * 3);
  private readonly haloCol = new Float32Array(MAX_LIGHTS * 3);
  private readonly haloMat = new RawShaderMaterial({
    glslVersion: GLSL3,
    vertexShader: HALO_VERTEX,
    fragmentShader: HALO_FRAGMENT,
    uniforms: { uScale: { value: 1 } },
    transparent: true,
    blending: AdditiveBlending,
    depthTest: true,
    depthWrite: false,
  });
  private readonly haloScene = new Scene();
  /** The depth frame (viewDepth.frame) the glow was drawn for, and the one last blurred. */
  private drawn = -1;
  private blurred = -1;
  stats = { glowMeshes: 0, halos: 0 };

  constructor() {
    const tri = new BufferGeometry();
    tri.setAttribute(
      'position',
      new BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3),
    );
    this.quad = new Mesh(tri, this.down);
    this.quad.frustumCulled = false;
    this.quadScene.add(this.quad);
    this.haloGeo.setAttribute('position', new BufferAttribute(this.haloPos, 3));
    this.haloGeo.setAttribute('color', new BufferAttribute(this.haloCol, 3));
    this.haloGeo.setDrawRange(0, 0);
    const pts = new Points(this.haloGeo, this.haloMat);
    pts.frustumCulled = false;
    this.haloScene.add(pts);
  }

  release(): void {
    for (const m of this.mips) m.dispose();
    this.mips = [];
  }

  /** From viewPasses.ts, right after the depth: the glow into the depth target's colour buffer (black first). */
  drawGlow(ctx: PassContext): void {
    const target = viewDepth.target;
    if (!target) return;
    const r = ctx.device.renderer;
    const cam = ctx.camera.camera;
    r.setRenderTarget(target);
    const alpha = r.getClearAlpha();
    const prev = r.getClearColor(this.clearScratch);
    r.setClearColor(0x000000, 1);
    r.clear(true, false, false);
    r.setClearColor(prev, alpha);
    // 1. the night light parts: the translucent queue with everything else hidden for the draw
    const hidden = this.hidden;
    hidden.length = 0;
    let glowMeshes = 0;
    const mask = 1 << LAYER.translucent;
    ctx.scene.traverseVisible((o) => {
      if (!(o as Partial<Mesh>).isMesh || (o.layers.mask & mask) === 0) return;
      if (o.userData['nightOnly'] === true) glowMeshes++;
      else hidden.push(o);
    });
    if (glowMeshes > 0) {
      for (const o of hidden) o.visible = false;
      try {
        cam.layers.set(LAYER.translucent);
        r.sortObjects = false;
        r.render(ctx.scene, cam);
      } finally {
        for (const o of hidden) o.visible = true;
        hidden.length = 0;
      }
    }
    // 2. a halo at every night light
    const lights = pointLightData();
    let n = 0;
    for (let i = 0; i < lights.count; i++) {
      const p = i * 4;
      const q = (MAX_LIGHTS + i) * 4;
      const cr = (lights.data[q] ?? 0) * HALO_GAIN;
      const cg = (lights.data[q + 1] ?? 0) * HALO_GAIN;
      const cb = (lights.data[q + 2] ?? 0) * HALO_GAIN;
      if (cr + cg + cb < 0.01) continue;
      const h = n * 3;
      this.haloPos[h] = lights.data[p] ?? 0;
      this.haloPos[h + 1] = lights.data[p + 1] ?? 0;
      this.haloPos[h + 2] = lights.data[p + 2] ?? 0;
      this.haloCol[h] = cr;
      this.haloCol[h + 1] = cg;
      this.haloCol[h + 2] = cb;
      n++;
    }
    if (n > 0) {
      (this.haloGeo.getAttribute('position') as BufferAttribute).needsUpdate = true;
      (this.haloGeo.getAttribute('color') as BufferAttribute).needsUpdate = true;
      this.haloGeo.setDrawRange(0, n);
      // pixels per metre at 1 m: the target's height x projection[1][1] / 2
      const u = this.haloMat.uniforms['uScale'];
      if (u) u.value = HALO_SIZE * target.height * cam.projectionMatrix.elements[5] * 0.5;
      cam.layers.enableAll();
      r.render(this.haloScene, cam);
    }
    this.stats = { glowMeshes, halos: n };
    this.drawn = viewDepth.frame;
  }

  /** From the post stage: the blurred glow of this frame (1/4 of the frame), or null (nothing drawn this frame). */
  blur(renderer: WebGLRenderer): Texture | null {
    const glow = viewDepth.target;
    if (!glow || this.drawn !== viewDepth.frame || this.blurred === this.drawn) return null;
    this.blurred = this.drawn;
    if (
      this.mips[0]?.width !== Math.max(1, glow.width >> 1) ||
      this.mips[0].height !== Math.max(1, glow.height >> 1)
    ) {
      this.release();
      const half = renderer.extensions.has('EXT_color_buffer_float');
      for (let i = 1; i <= LEVELS; i++) {
        const t = new WebGLRenderTarget(
          Math.max(1, glow.width >> i),
          Math.max(1, glow.height >> i),
          {
            format: RGBAFormat,
            type: half ? HalfFloatType : UnsignedByteType,
            minFilter: LinearFilter,
            magFilter: LinearFilter,
            depthBuffer: false,
            stencilBuffer: false,
            generateMipmaps: false,
          },
        );
        t.texture.colorSpace = NoColorSpace;
        this.mips.push(t);
      }
    }
    this.quad.material = this.down;
    let src: WebGLRenderTarget = glow;
    for (const dst of this.mips) {
      const u = this.down.uniforms;
      if (u['uSrc']) u['uSrc'].value = src.texture;
      if (u['uKnee']) u['uKnee'].value = src === glow ? 1 : 0;
      (u['uHalf']?.value as Vector2 | undefined)?.set(0.5 / src.width, 0.5 / src.height);
      renderer.setRenderTarget(dst);
      renderer.render(this.quadScene, this.quadCamera);
      src = dst;
    }
    this.quad.material = this.up;
    for (let i = this.mips.length - 1; i > 0; i--) {
      const s = this.mips[i];
      const d = this.mips[i - 1];
      if (!s || !d) continue;
      const u = this.up.uniforms;
      if (u['uSrc']) u['uSrc'].value = s.texture;
      (u['uHalf']?.value as Vector2 | undefined)?.set(0.5 / s.width, 0.5 / s.height);
      renderer.setRenderTarget(d);
      renderer.render(this.quadScene, this.quadCamera);
    }
    return this.mips[0]?.texture ?? null;
  }
}

const bloom = new Bloom();

export function drawGlow(ctx: PassContext): void {
  bloom.drawGlow(ctx);
}

export function bloomRelease(): void {
  bloom.release();
}

/** From the post stage: this frame's glow and its strength, or null. */
export function bloomResult(
  renderer: WebGLRenderer,
): { texture: Texture; strength: number } | null {
  const o = oursGraphics().effective();
  if (!o.bloom) return null;
  const texture = bloom.blur(renderer);
  return texture ? { texture, strength: glowStrength(o.bloomLevel) } : null;
}

/** Probe. */
export function bloomDebug(): { glowMeshes: number; halos: number } {
  return bloom.stats;
}
