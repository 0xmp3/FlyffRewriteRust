// Bloom ("glow"), the custom `RenderOptions.bloom` switch (`Documents/Flyff/notes/graphics.md`, part 5). Not a brightness
// threshold: the 2006 art is bright (white sand, sky, paper colours) and a threshold would make Flaris glow at noon. Only what
// emits light glows, drawn a second time into a glow target of its own:
//   - "lamp glow": the night light parts of models (`ObjectMeta.light`: lamp cones, lit windows), through `LAYER.emissive`
//     (`layers.ts`), and the sun disk; drawn first, then copied aside (`splitLamps`);
//   - "effect glow": the additive effects (spells, weapon glows, beams, particles), filtered by their blend mode from the
//     effect scenes.
// Each has its own strength (the user, 2026-12-11: Darkon's lamps a bit bright; a slider each), weighed in the first blur step
// after the knee, so a low setting dims a glow instead of cutting it off.
// The glow target gets a copy of the frame's depth first, so a wall hides a glow behind it. Then a "dual" blur (four
// downsamples to 1/16, three additive upsamples back to 1/2) and the composite in the final blit (`device.ts`, a screen blend
// before the ramp). Off = no pass and `uGlow` 0: the original frame exactly.

import {
  AddEquation,
  AdditiveBlending,
  BufferAttribute,
  BufferGeometry,
  Color,
  CustomBlending,
  DepthTexture,
  GLSL3,
  HalfFloatType,
  LinearFilter,
  Mesh,
  NoBlending,
  NoColorSpace,
  OneFactor,
  OrthographicCamera,
  RawShaderMaterial,
  RGBAFormat,
  Scene,
  UnsignedByteType,
  UnsignedIntType,
  Vector2,
  WebGLRenderTarget,
  type Camera,
  type Material,
  type Object3D,
  type Texture,
  type WebGLRenderer,
} from 'three';

/** The default step of the two glow strength sliders (lamp glow, effect glow). */
export const GLOW_LEVEL_DEFAULT = 5;

/** The glow strength of a slider step: none at step 0, 0.6 at the default 5 (as confirmed in session 55), 1.2 at step 10. */
export function glowStrength(level: number): number {
  const step = Math.min(
    10,
    Math.max(0, Math.round(Number.isFinite(level) ? level : GLOW_LEVEL_DEFAULT)),
  );
  return 0.12 * step;
}

/** An additive material (adds light to the frame): what glows of the effect scenes. */
export function isAdditive(m: Material): boolean {
  if (m.blending === AdditiveBlending) return true;
  return (
    m.blending === CustomBlending && m.blendEquation === AddEquation && m.blendDst === OneFactor
  );
}

/** The soft knee of the glow mask: below `KNEE_LOW` (the brightest channel) nothing glows, from `KNEE_HIGH` all of it. */
const KNEE_LOW = '0.25';
const KNEE_HIGH = '0.6';

/** The number of blur levels: 1/2, 1/4, 1/8, 1/16 of the frame. */
const LEVELS = 4;

const VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
out vec2 vUv;
void main() {
  vUv = position.xy * 0.5 + 0.5;
  gl_Position = vec4(position.xy, 0.0, 1.0);
}
`;

// dual-filter downsample: the centre and four diagonal reads half a source texel away (bilinear: 16 texels). The first one
// (from the glow target, `uKnee` 1) sums the effects (`uSrc`) and the lamps (`uLamp`) with their strengths (`uWeight`: lamp,
// effect) and keeps only the bright cores: a faint additive haze over a wide area (Darkon's steam
// vents) is not light, and summed over the blur it turned into white clouds (session 55's first shots).
const DOWN = /* glsl */ `
precision highp float;
uniform sampler2D uSrc;
uniform vec2 uHalf;
uniform float uKnee;
uniform sampler2D uLamp;
uniform vec2 uWeight;
in vec2 vUv;
layout(location = 0) out highp vec4 fragColor;
vec3 knee(vec3 c) {
  float m = max(c.r, max(c.g, c.b));
  return c * smoothstep(${KNEE_LOW}, ${KNEE_HIGH}, m);
}
vec3 tap(vec2 uv) {
  if (uKnee < 0.5) return texture(uSrc, uv).rgb;
  return knee(texture(uSrc, uv).rgb) * uWeight.y + knee(texture(uLamp, uv).rgb) * uWeight.x;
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

interface BlurUniforms {
  uSrc: { value: Texture | null };
  uHalf: { value: Vector2 };
  uKnee: { value: number };
  uLamp: { value: Texture | null };
  uWeight: { value: Vector2 };
}

function blurMaterial(
  name: string,
  fragment: string,
  additive: boolean,
): { material: RawShaderMaterial; u: BlurUniforms } {
  const u: BlurUniforms = {
    uSrc: { value: null },
    uHalf: { value: new Vector2() },
    uKnee: { value: 0 },
    uLamp: { value: null },
    uWeight: { value: new Vector2(1, 1) },
  };
  const material = new RawShaderMaterial({
    name,
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: fragment,
    uniforms: u as unknown as RawShaderMaterial['uniforms'],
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
  return { material, u };
}

/** Statistics of the last frame (the probe). */
export interface BloomStats {
  /** Meshes drawn into the glow target (each a draw call or more). */
  meshes: number;
}

/** The glow target, the blur chain and its draws. One per device; `null`-safe after a context loss (`dropTargets`). */
export class Bloom {
  readonly stats: BloomStats = { meshes: 0 };
  private glow: WebGLRenderTarget | null = null;
  /** The lamp glow (light parts and sun), copied out of the glow target by `splitLamps` before the effects draw. */
  private lamps: WebGLRenderTarget | null = null;
  private mips: WebGLRenderTarget[] = [];
  private readonly down = blurMaterial('bloom-down', DOWN, false);
  private readonly up = blurMaterial('bloom-up', UP, true);
  private readonly quad: Mesh;
  private readonly quadScene = new Scene();
  private readonly quadCamera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  private readonly hidden: Object3D[] = [];
  private readonly clearScratch = new Color();

  constructor(
    private readonly renderer: WebGLRenderer,
    /** Half-float blur levels (`EXT_color_buffer_float`): no banding in the faint tails of the blur. */
    private readonly halfFloat: boolean,
  ) {
    const tri = new BufferGeometry();
    tri.setAttribute(
      'position',
      new BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3),
    );
    this.quad = new Mesh(tri, this.down.material);
    this.quad.frustumCulled = false;
    this.quadScene.add(this.quad);
  }

  /** The blurred glow of this frame (1/2 of the frame), valid after `blur`. */
  get texture(): Texture | null {
    return this.mips[0]?.texture ?? null;
  }

  private ensure(w: number, h: number): WebGLRenderTarget {
    if (this.glow?.width === w && this.glow.height === h) return this.glow;
    this.dropTargets(true);
    const glow = new WebGLRenderTarget(w, h, {
      format: RGBAFormat,
      type: UnsignedByteType,
      minFilter: LinearFilter,
      magFilter: LinearFilter,
      depthBuffer: true,
      stencilBuffer: false,
      generateMipmaps: false,
      // the same format as the frame's depth (`UnsignedIntType` = DEPTH_COMPONENT24): a depth blit needs equal formats
      depthTexture: new DepthTexture(w, h, UnsignedIntType),
    });
    glow.texture.colorSpace = NoColorSpace;
    this.renderer.initRenderTarget(glow);
    this.glow = glow;
    const lamps = new WebGLRenderTarget(w, h, {
      format: RGBAFormat,
      type: UnsignedByteType,
      minFilter: LinearFilter,
      magFilter: LinearFilter,
      depthBuffer: false,
      stencilBuffer: false,
      generateMipmaps: false,
    });
    lamps.texture.colorSpace = NoColorSpace;
    this.renderer.initRenderTarget(lamps);
    this.lamps = lamps;
    for (let i = 1; i <= LEVELS; i++) {
      const t = new WebGLRenderTarget(Math.max(1, w >> i), Math.max(1, h >> i), {
        format: RGBAFormat,
        type: this.halfFloat ? HalfFloatType : UnsignedByteType,
        minFilter: LinearFilter,
        magFilter: LinearFilter,
        depthBuffer: false,
        stencilBuffer: false,
        generateMipmaps: false,
      });
      t.texture.colorSpace = NoColorSpace;
      this.mips.push(t);
    }
    return glow;
  }

  /**
   * Starts the glow of a frame: the frame's depth (`depth`, `w` x `h`) is copied into the glow target, its colour cleared
   * to black, and the target bound. The caller draws with `draw`, then calls `blur`.
   */
  begin(depth: DepthTexture, w: number, h: number): void {
    const glow = this.ensure(w, h);
    const dst = glow.depthTexture;
    if (dst) this.renderer.copyTextureToTexture(depth, dst);
    this.stats.meshes = 0;
    this.clearGlow(glow);
  }

  private clearGlow(glow: WebGLRenderTarget): void {
    this.renderer.setRenderTarget(glow);
    const alpha = this.renderer.getClearAlpha();
    const prev = this.renderer.getClearColor(this.clearScratch);
    this.renderer.setClearColor(0x000000, 1);
    this.renderer.clear(true, false, false);
    this.renderer.setClearColor(prev, alpha);
  }

  /**
   * Draws `scene` into the glow target: through the layer `layer` (the model scene's light parts), or, with `null`, only its
   * visible meshes with an additive material (the effect scenes; the others are hidden for the draw and shown again).
   */
  draw(scene: Scene, camera: Camera, layer: number | null): void {
    const glow = this.glow;
    if (!glow) return;
    const hidden = this.hidden;
    hidden.length = 0;
    let drawn = 0;
    if (layer === null) {
      camera.layers.enableAll();
      scene.traverseVisible((o) => {
        const m = (o as Partial<Mesh>).material;
        if (m === undefined) return;
        const additive = Array.isArray(m) ? m.every(isAdditive) : isAdditive(m);
        if (additive) drawn++;
        else hidden.push(o);
      });
      if (drawn === 0) return;
      for (const o of hidden) o.visible = false;
    } else {
      camera.layers.set(layer);
      drawn = 1;
    }
    this.renderer.sortObjects = true;
    this.renderer.setRenderTarget(glow);
    this.renderer.render(scene, camera);
    for (const o of hidden) o.visible = true;
    hidden.length = 0;
    this.stats.meshes += drawn;
  }

  /** Ends the lamp glow: the glow target's colour so far goes to the lamp target, and the glow target is black again. */
  splitLamps(): void {
    const glow = this.glow;
    const lamps = this.lamps;
    if (!glow || !lamps) return;
    this.renderer.copyTextureToTexture(glow.texture, lamps.texture);
    this.clearGlow(glow);
  }

  /** Blurs the effects and lamps (each with its strength) down the chain and back up; the result is `texture`. */
  blur(lampStrength: number, effectStrength: number): void {
    const glow = this.glow;
    if (!glow) return;
    const r = this.renderer;
    // down: glow -> 1/2 -> 1/4 -> 1/8 -> 1/16
    this.quad.material = this.down.material;
    let src: WebGLRenderTarget = glow;
    for (const dst of this.mips) {
      this.down.u.uSrc.value = src.texture;
      this.down.u.uKnee.value = src === glow ? 1 : 0;
      this.down.u.uLamp.value = this.lamps?.texture ?? null;
      this.down.u.uWeight.value.set(lampStrength, effectStrength);
      this.down.u.uHalf.value.set(0.5 / src.width, 0.5 / src.height);
      r.setRenderTarget(dst);
      r.render(this.quadScene, this.quadCamera);
      src = dst;
    }
    // up: each smaller level added onto the next larger one (1/16 -> 1/8 -> 1/4 -> 1/2)
    this.quad.material = this.up.material;
    for (let i = this.mips.length - 1; i > 0; i--) {
      const s = this.mips[i];
      const d = this.mips[i - 1];
      if (!s || !d) continue;
      this.up.u.uSrc.value = s.texture;
      this.up.u.uHalf.value.set(0.5 / s.width, 0.5 / s.height);
      r.setRenderTarget(d);
      r.render(this.quadScene, this.quadCamera);
    }
  }

  /** Frees the targets (`dispose`: also their GL objects; after a context loss they are gone already). */
  dropTargets(dispose: boolean): void {
    if (dispose) {
      this.glow?.dispose();
      this.lamps?.dispose();
      for (const m of this.mips) m.dispose();
    }
    this.glow = null;
    this.lamps = null;
    this.mips = [];
  }

  dispose(): void {
    this.dropTargets(true);
    this.down.material.dispose();
    this.up.material.dispose();
    this.quad.geometry.dispose();
  }
}
