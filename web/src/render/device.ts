// The WebGL2 device of the renderer (Plan/41 section 4, WP-REND-01): the `WebGLRenderer` with the GAMMA-NAIVE colour
// pipeline (R1), the DPR cap, the extension probe, the off-screen target and the final gamma/bright/contrast ramp
// pass (section 4.3), context loss and restore (section 4.2).
//
// Colour pipeline: `ColorManagement.enabled = false`, `outputColorSpace = LinearSRGBColorSpace`, no tone mapping,
// every texture `NoColorSpace`: the numbers are the original 8-bit values and blending happens on them.
//
// Frame: `beginFrame(clear)` binds the off-screen RGBA8 target and clears colour+depth with the fog colour,
// `renderLayer(scene, camera, layer)` renders one pass group into it, `present()` draws the full-screen ramp pass
// (a 256-entry per-channel LUT, `R8` texture) into the canvas. Overlays that must be ramped as well draw after
// `present` through the same LUT (section 4.3).

import {
  BufferAttribute,
  BufferGeometry,
  ColorManagement,
  DataTexture,
  GLSL3,
  LinearSRGBColorSpace,
  Mesh,
  NearestFilter,
  NoColorSpace,
  NoToneMapping,
  OrthographicCamera,
  RawShaderMaterial,
  RedFormat,
  RGBAFormat,
  Scene,
  UnsignedByteType,
  WebGLRenderer,
  WebGLRenderTarget,
  DepthTexture,
  UnsignedIntType,
  ClampToEdgeWrapping,
  Color,
  LinearFilter,
  Vector2,
  type Camera,
} from 'three';
import { Bloom, glowStrength } from './bloom';
import { probeCaps, type DeviceCaps, type ProbeOptions } from './gl/caps';
import { DEFAULT_RENDER_OPTIONS, type RenderOptions } from './quality';
import { buildRampLut } from './rampLut';
import type { RGB } from './types';

/** WebGL2 is missing or the context could not be created: a fatal client error (doc 40). */
export class RenderUnsupportedError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'RenderUnsupportedError';
  }
}

/** The renderer settings of Plan/41 section 4.1 that the device owns (testable without a GL context). */
export interface ColorPipelineTarget {
  outputColorSpace: string;
  toneMapping: number;
}

/**
 * Applies the gamma-naive colour pipeline (R1): three.js colour management off, linear output, no tone mapping.
 * `ColorManagement` is a process-wide singleton; it is switched off here and never on again.
 */
export function configureColorPipeline(renderer: ColorPipelineTarget): void {
  ColorManagement.enabled = false;
  renderer.outputColorSpace = LinearSRGBColorSpace;
  renderer.toneMapping = NoToneMapping;
}

/** `true` when the pipeline settings of `renderer` are the gamma-naive ones. */
export function isGammaNaive(renderer: ColorPipelineTarget): boolean {
  return (
    !ColorManagement.enabled &&
    renderer.outputColorSpace === LinearSRGBColorSpace &&
    renderer.toneMapping === NoToneMapping
  );
}

export interface DeviceOptions extends ProbeOptions {
  readonly options?: RenderOptions;
  /** Keep the drawing buffer readable after the frame (dev pages, screenshots). */
  readonly preserveDrawingBuffer?: boolean;
  /** `devicePixelRatio` provider (tests). */
  readonly devicePixelRatio?: () => number;
}

const RAMP_VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
out vec2 vUv;
void main() {
  vUv = position.xy * 0.5 + 0.5;
  gl_Position = vec4(position.xy, 0.0, 1.0);
}
`;

const RAMP_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uScene;
uniform sampler2D uLut;
/** Custom ink lines on every depth edge (RenderOptions.outlineMode 2): 1 on; the frame's depth, near / far, the line step. */
uniform float uInk;
uniform sampler2D uDepth;
uniform vec2 uNearFar;
uniform int uInkStep;
/** Custom FXAA switch (RenderOptions.fxaa): 1 on. */
uniform float uFxaa;
/** 1 / the target size. */
uniform vec2 uTexel;
/** Custom bloom (RenderOptions.bloom): the blurred glow of the frame and its strength (0 = off, the original frame). */
uniform sampler2D uBloom;
uniform float uGlow;
in vec2 vUv;
layout(location = 0) out highp vec4 fragColor;

const vec3 LUMA = vec3(0.299, 0.587, 0.114);

// FXAA (after Lottes' FXAA, the compact PC variant): low-contrast pixels are left exactly as they are, so the painted
// textures stay crisp; only edges are blended along their direction.
vec3 fxaa(vec2 uv) {
  vec3 rgbM = texture(uScene, uv).rgb;
  float lNW = dot(texture(uScene, uv + vec2(-1.0, -1.0) * uTexel).rgb, LUMA);
  float lNE = dot(texture(uScene, uv + vec2(1.0, -1.0) * uTexel).rgb, LUMA);
  float lSW = dot(texture(uScene, uv + vec2(-1.0, 1.0) * uTexel).rgb, LUMA);
  float lSE = dot(texture(uScene, uv + vec2(1.0, 1.0) * uTexel).rgb, LUMA);
  float lM = dot(rgbM, LUMA);
  float lMin = min(lM, min(min(lNW, lNE), min(lSW, lSE)));
  float lMax = max(lM, max(max(lNW, lNE), max(lSW, lSE)));
  if (lMax - lMin < max(0.0312, lMax * 0.125)) return rgbM;
  vec2 dir = vec2(-((lNW + lNE) - (lSW + lSE)), (lNW + lSW) - (lNE + lSE));
  float reduce = max((lNW + lNE + lSW + lSE) * (0.25 / 8.0), 1.0 / 128.0);
  float rcp = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
  dir = clamp(dir * rcp, vec2(-8.0), vec2(8.0)) * uTexel;
  vec3 a = 0.5 * (texture(uScene, uv + dir * (1.0 / 3.0 - 0.5)).rgb +
                  texture(uScene, uv + dir * (2.0 / 3.0 - 0.5)).rgb);
  vec3 b = a * 0.5 + 0.25 * (texture(uScene, uv - dir * 0.5).rgb +
                             texture(uScene, uv + dir * 0.5).rgb);
  float lB = dot(b, LUMA);
  return (lB < lMin || lB > lMax) ? a : b;
}

// 1 / view distance of a depth-buffer value; 0 for the far plane (the sky). 1/z is linear in screen space across a
// plane, so its Laplacian is ~0 on flat and evenly curved ground and large at a silhouette.
float invZ(ivec2 p) {
  float d = texelFetch(uDepth, p, 0).r;
  if (d >= 1.0) return 0.0;
  float n = uNearFar.x;
  float f = uNearFar.y;
  return (f + n - (d * 2.0 - 1.0) * (f - n)) / (2.0 * n * f);
}

// Ink on the NEAR side of a depth edge (a pixel clearly closer than its neighbours), fading out with distance
float ink(ivec2 p) {
  float wc = invZ(p);
  if (wc <= 0.0) return 0.0;
  ivec2 o = ivec2(uInkStep, 0);
  ivec2 q = ivec2(0, uInkStep);
  float lap = (4.0 * wc - invZ(p + o) - invZ(p - o) - invZ(p + q) - invZ(p - q)) / wc;
  float z = 1.0 / wc;
  return smoothstep(0.06, 0.18, lap) * (1.0 - smoothstep(60.0, 160.0, z));
}

void main() {
  // off: the exact texel (the target has the canvas size), as the original's copy
  vec3 c = uFxaa > 0.5 ? fxaa(vUv) : texelFetch(uScene, ivec2(gl_FragCoord.xy), 0).rgb;
  if (uInk > 0.5) c *= 1.0 - 0.85 * ink(ivec2(gl_FragCoord.xy));
  // a screen blend: the glow brightens towards white without clipping hard
  if (uGlow > 0.0) c = 1.0 - (1.0 - c) * (1.0 - min(texture(uBloom, vUv).rgb * uGlow, vec3(1.0)));
  vec3 i = floor(c * 255.0 + 0.5);
  fragColor = vec4(
    texelFetch(uLut, ivec2(int(i.r), 0), 0).r,
    texelFetch(uLut, ivec2(int(i.g), 0), 0).r,
    texelFetch(uLut, ivec2(int(i.b), 0), 0).r,
    1.0
  );
}
`;

/** GPU time of a frame through `EXT_disjoint_timer_query_webgl2` (asynchronous: the result of an earlier frame). */
export class GpuTimer {
  private readonly pending: WebGLQuery[] = [];
  private active: WebGLQuery | null = null;
  /** The newest finished measurement in ms, `null` until one is available. */
  last: number | null = null;

  constructor(
    private readonly gl: WebGL2RenderingContext,
    private readonly ext: { readonly TIME_ELAPSED_EXT: number; readonly GPU_DISJOINT_EXT: number },
  ) {}

  begin(): void {
    if (this.active || this.pending.length > 4) return;
    const q = this.gl.createQuery();
    this.gl.beginQuery(this.ext.TIME_ELAPSED_EXT, q);
    this.active = q;
  }

  end(): void {
    if (!this.active) return;
    this.gl.endQuery(this.ext.TIME_ELAPSED_EXT);
    this.pending.push(this.active);
    this.active = null;
  }

  /** Collects finished queries; call once per frame. */
  poll(): void {
    const disjoint = Boolean(this.gl.getParameter(this.ext.GPU_DISJOINT_EXT));
    while (this.pending.length > 0) {
      const q = this.pending[0];
      if (!q) break;
      if (!this.gl.getQueryParameter(q, this.gl.QUERY_RESULT_AVAILABLE)) break;
      this.pending.shift();
      if (!disjoint) this.last = Number(this.gl.getQueryParameter(q, this.gl.QUERY_RESULT)) / 1e6;
      this.gl.deleteQuery(q);
    }
  }
}

/** The WebGL2 device: renderer, caps, off-screen target and ramp pass. */
export class RenderDevice {
  readonly renderer: WebGLRenderer;
  readonly gl: WebGL2RenderingContext;
  /**
   * The device capabilities. The object keeps its identity for the lifetime of the device (the texture cache holds
   * it); a context restore re-enables the extensions and updates its fields in place.
   */
  readonly caps: DeviceCaps;
  readonly canvas: HTMLCanvasElement;
  options: RenderOptions;
  /** Times the context was lost and restored (stats). */
  contextLost = 0;
  contextRestored = 0;
  isLost = false;
  /** `EXT_disjoint_timer_query_webgl2` timer, `null` without the extension (re-created after a context restore). */
  gpuTimer: GpuTimer | null;
  /** The `TextureCache` view of this device (the WebGL2 context and three.js's texture-binding state). */
  readonly textureHost: {
    getContext(): WebGL2RenderingContext;
    readonly state: WebGLRenderer['state'];
  };

  private readonly probeOptions: ProbeOptions;
  private target: WebGLRenderTarget | null = null;
  /** Custom soft particles: the copy of the frame's depth the effects read (`copySceneDepth`), made on first use. */
  private depthCopy: WebGLRenderTarget | null = null;
  /** Custom bloom: the glow target and its blur (`bloom.ts`), made on first use. */
  private bloom: Bloom | null = null;
  /** The glow of this frame is ready (`endGlow`) for `present`. */
  private glowReady = false;
  private readonly rampScene = new Scene();
  private readonly rampCamera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  private readonly rampMaterial: RawShaderMaterial;
  private readonly lutTexture: DataTexture;
  private lut: Uint8Array;
  private cssW = 1;
  private cssH = 1;
  private readonly dpr: () => number;
  private readonly lostListeners = new Set<() => void>();
  private readonly restoredListeners = new Set<() => void>();
  private readonly onLost: (e: Event) => void;
  private readonly onRestored: () => void;

  constructor(canvas: HTMLCanvasElement, opts: DeviceOptions = {}) {
    this.canvas = canvas;
    this.options = opts.options ?? { ...DEFAULT_RENDER_OPTIONS };
    this.dpr =
      opts.devicePixelRatio ??
      (() => (typeof window === 'undefined' ? 1 : window.devicePixelRatio));
    let renderer: WebGLRenderer;
    try {
      renderer = new WebGLRenderer({
        canvas,
        antialias: false,
        alpha: false,
        depth: true,
        stencil: false,
        premultipliedAlpha: true,
        preserveDrawingBuffer: opts.preserveDrawingBuffer === true,
        powerPreference: 'high-performance',
      });
    } catch (e) {
      throw new RenderUnsupportedError(
        `WebGL2 is not available: ${e instanceof Error ? e.message : String(e)}`,
      );
    }
    this.renderer = renderer;
    configureColorPipeline(renderer);
    renderer.autoClear = false;
    renderer.info.autoReset = false;
    this.gl = renderer.getContext() as WebGL2RenderingContext;
    this.textureHost = { getContext: () => this.gl, state: renderer.state };
    this.probeOptions = opts;
    this.caps = probeCaps(this.gl, opts);
    this.gpuTimer = this.makeTimer();

    this.lut = buildRampLut(this.options.gamma, this.options.bright, this.options.contrast);
    this.lutTexture = new DataTexture(this.lut, 256, 1, RedFormat, UnsignedByteType);
    this.lutTexture.minFilter = NearestFilter;
    this.lutTexture.magFilter = NearestFilter;
    this.lutTexture.wrapS = ClampToEdgeWrapping;
    this.lutTexture.wrapT = ClampToEdgeWrapping;
    this.lutTexture.unpackAlignment = 1;
    this.lutTexture.colorSpace = NoColorSpace;
    this.lutTexture.generateMipmaps = false;
    this.lutTexture.needsUpdate = true;

    const tri = new BufferGeometry();
    tri.setAttribute(
      'position',
      new BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3),
    );
    this.rampMaterial = new RawShaderMaterial({
      glslVersion: GLSL3,
      vertexShader: RAMP_VERTEX,
      fragmentShader: RAMP_FRAGMENT,
      uniforms: {
        uScene: { value: null },
        uLut: { value: this.lutTexture },
        uFxaa: { value: 0 },
        uTexel: { value: new Vector2(1, 1) },
        uInk: { value: 0 },
        uDepth: { value: null },
        uNearFar: { value: new Vector2(0.49, 512) },
        uInkStep: { value: 1 },
        uBloom: { value: null },
        uGlow: { value: 0 },
      },
      depthTest: false,
      depthWrite: false,
    });
    const quad = new Mesh(tri, this.rampMaterial);
    quad.frustumCulled = false;
    this.rampScene.add(quad);

    this.onLost = (e: Event) => {
      e.preventDefault();
      this.isLost = true;
      this.contextLost++;
      for (const l of [...this.lostListeners]) l();
    };
    this.onRestored = () => {
      // three.js has re-initialised its state in its own listener (registered first)
      this.isLost = false;
      this.contextRestored++;
      this.target = null;
      this.depthCopy = null;
      this.bloom?.dropTargets(false);
      // the new context starts without the extensions: enable them again and update `caps` in place
      Object.assign(this.caps, probeCaps(this.gl, this.probeOptions));
      this.gpuTimer = this.makeTimer();
      for (const l of [...this.restoredListeners]) l();
    };
    canvas.addEventListener('webglcontextlost', this.onLost);
    canvas.addEventListener('webglcontextrestored', this.onRestored);
  }

  private makeTimer(): GpuTimer | null {
    if (!this.caps.timerQuery) return null;
    const ext = this.gl.getExtension('EXT_disjoint_timer_query_webgl2') as {
      TIME_ELAPSED_EXT: number;
      GPU_DISJOINT_EXT: number;
    } | null;
    return ext ? new GpuTimer(this.gl, ext) : null;
  }

  // ---- size ---------------------------------------------------------------------------------------------

  /** The effective pixel ratio: `min(devicePixelRatio, dprCap)`. */
  get pixelRatio(): number {
    return Math.max(0.25, Math.min(this.dpr(), this.options.dprCap));
  }

  get cssWidth(): number {
    return this.cssW;
  }

  get cssHeight(): number {
    return this.cssH;
  }

  get aspect(): number {
    return this.cssW / this.cssH;
  }

  /** Drawing buffer size in pixels (what three.js sets on the canvas: `floor(css * pixelRatio)`). */
  get bufferWidth(): number {
    return Math.max(1, Math.floor(this.cssW * this.pixelRatio));
  }

  get bufferHeight(): number {
    return Math.max(1, Math.floor(this.cssH * this.pixelRatio));
  }

  /** Sets the CSS size of the canvas and resizes the drawing buffer and the off-screen target. */
  resize(cssWidth: number, cssHeight: number): void {
    this.cssW = Math.max(1, cssWidth);
    this.cssH = Math.max(1, cssHeight);
    this.renderer.setPixelRatio(this.pixelRatio);
    this.renderer.setSize(this.cssW, this.cssH, false);
    if (this.target) {
      this.target.setSize(this.bufferWidth, this.bufferHeight);
    }
    this.depthCopy?.setSize(this.bufferWidth, this.bufferHeight);
  }

  /** The frame target carries a depth texture: the ink lines (outline mode "all") or soft particles read it. */
  private static wantsDepthTexture(o: RenderOptions): boolean {
    return o.outlineMode === 2 || o.softParticles || o.bloom;
  }

  /** Applies new options (ramp, DPR cap, MSAA). */
  setOptions(options: RenderOptions): void {
    const msaaChanged =
      options.msaa !== this.options.msaa ||
      RenderDevice.wantsDepthTexture(options) !== RenderDevice.wantsDepthTexture(this.options);
    this.options = options;
    this.setRamp(options.gamma, options.bright, options.contrast);
    this.resize(this.cssW, this.cssH);
    if (msaaChanged && this.target) {
      this.target.dispose();
      this.target = null;
    }
  }

  // ---- ramp ---------------------------------------------------------------------------------------------

  /** Rebuilds the LUT texture (an option change). */
  setRamp(gamma: number, bright: number, contrast: number): void {
    this.lut = buildRampLut(gamma, bright, contrast);
    const data = this.lutTexture.image.data as Uint8Array | null;
    if (data) data.set(this.lut);
    this.lutTexture.needsUpdate = true;
  }

  /** The current ramp table (a copy). */
  rampTable(): Uint8Array {
    return this.lut.slice();
  }

  /** The R8 LUT texture (the overlay pass samples it too). */
  get rampTexture(): DataTexture {
    return this.lutTexture;
  }

  // ---- frame --------------------------------------------------------------------------------------------

  private ensureTarget(): WebGLRenderTarget {
    if (!this.target) {
      this.target = new WebGLRenderTarget(this.bufferWidth, this.bufferHeight, {
        format: RGBAFormat,
        type: UnsignedByteType,
        // linear for FXAA's in-between reads; the plain copy uses texelFetch
        minFilter: LinearFilter,
        magFilter: LinearFilter,
        depthBuffer: true,
        stencilBuffer: false,
        generateMipmaps: false,
        samples: this.options.msaa,
        // custom ink lines (outline mode "all") read the frame's depth in the final blit, soft particles a copy of it
        // (`copySceneDepth`); otherwise a plain depth buffer
        ...(RenderDevice.wantsDepthTexture(this.options)
          ? {
              depthTexture: new DepthTexture(this.bufferWidth, this.bufferHeight, UnsignedIntType),
            }
          : {}),
      });
      this.target.texture.colorSpace = NoColorSpace;
    }
    return this.target;
  }

  /** Starts a frame: resets the info counters, binds the off-screen target and clears colour+depth. */
  beginFrame(clear: RGB): void {
    this.renderer.info.reset();
    this.gpuTimer?.begin();
    const t = this.ensureTarget();
    this.renderer.setRenderTarget(t);
    this.renderer.setClearColor(clearColorOf(clear), 1);
    this.renderer.clear(true, true, false);
  }

  /** Renders one pass group (`layer`) of `scene` into the off-screen target. */
  renderLayer(scene: Scene, camera: Camera, layer: number | null, sortObjects = true): void {
    if (layer !== null) camera.layers.set(layer);
    else camera.layers.enableAll();
    this.renderer.sortObjects = sortObjects;
    this.renderer.setRenderTarget(this.ensureTarget());
    this.renderer.render(scene, camera);
  }

  // ---- render-env (doc 41 §13.2, task render-env): off-screen targets of their own (the projected shadow map)
  /**
   * An `R8` colour render target of `size` x `size` without a depth buffer (clamp, linear, no mips), `null` when it cannot be created:
   * `size` above `MAX_TEXTURE_SIZE`, an incomplete framebuffer or an out-of-memory error (the original creates a 16-bit map and lowers
   * the shadow option when that fails, Neuz.cpp:340-360).
   */
  createR8Target(size: number): WebGLRenderTarget | null {
    if (size > this.caps.maxTextureSize) return null;
    let target: WebGLRenderTarget | null = null;
    try {
      this.gl.getError(); // forget an earlier error: the check below is about this target only
      target = new WebGLRenderTarget(size, size, {
        format: RedFormat,
        type: UnsignedByteType,
        internalFormat: 'R8',
        depthBuffer: false,
        stencilBuffer: false,
        minFilter: LinearFilter,
        magFilter: LinearFilter,
        wrapS: ClampToEdgeWrapping,
        wrapT: ClampToEdgeWrapping,
        generateMipmaps: false,
      });
      target.texture.colorSpace = NoColorSpace;
      this.renderer.setRenderTarget(target); // allocates the texture and the framebuffer
      const gl = this.gl;
      const complete = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
      const error = gl.getError();
      if (complete && error === gl.NO_ERROR) return target;
    } catch {
      // a thrown allocation counts as a failed creation
    }
    target?.dispose();
    return null;
  }

  /**
   * Renders the layers `layers` of `scene` through `camera` into `target` (an off-screen target of its own, not the frame target) without
   * sorting, then binds the frame target again. The camera's layer mask is replaced for the draw.
   */
  renderTo(
    target: WebGLRenderTarget,
    scene: Scene,
    camera: Camera,
    layers: readonly number[],
  ): void {
    camera.layers.disableAll();
    for (const l of layers) camera.layers.enable(l);
    this.renderer.sortObjects = false;
    this.renderer.setRenderTarget(target);
    this.renderer.render(scene, camera);
    this.renderer.setRenderTarget(this.ensureTarget());
  }

  /** Clears the colour of `target` to the grey `value` (0..1, alpha 1) and binds the frame target again; the clear colour of the frame is kept. */
  clearTarget(target: WebGLRenderTarget, value: number): void {
    const prev = new Color();
    this.renderer.getClearColor(prev);
    const alpha = this.renderer.getClearAlpha();
    this.renderer.setRenderTarget(target);
    this.renderer.setClearColor(new Color(value, value, value), 1);
    this.renderer.clear(true, false, false);
    this.renderer.setClearColor(prev, alpha);
    this.renderer.setRenderTarget(this.ensureTarget());
  }

  /**
   * A frame of `thickness` pixels of the grey `value` around the whole `target`: four scissored clears, no geometry (the 1-pixel white border
   * that keeps the clamped lookups outside the map white, `_DrawRect(0, 0, 2048, 2048)` of the original).
   */
  borderTarget(target: WebGLRenderTarget, value: number, thickness = 1): void {
    const w = target.width;
    const h = target.height;
    const t = thickness;
    const prev = new Color();
    this.renderer.getClearColor(prev);
    const alpha = this.renderer.getClearAlpha();
    this.renderer.setClearColor(new Color(value, value, value), 1);
    target.scissorTest = true;
    for (const [x, y, sw, sh] of [
      [0, 0, w, t],
      [0, h - t, w, t],
      [0, 0, t, h],
      [w - t, 0, t, h],
    ] as const) {
      target.scissor.set(x, y, sw, sh);
      this.renderer.setRenderTarget(target);
      this.renderer.clear(true, false, false);
    }
    target.scissorTest = false;
    this.renderer.setRenderTarget(target); // applies the scissor state
    this.renderer.setClearColor(prev, alpha);
    this.renderer.setRenderTarget(this.ensureTarget());
  }

  /** Draw calls and triangles accumulated since `beginFrame`. */
  get callsSoFar(): number {
    return this.renderer.info.render.calls;
  }

  get trianglesSoFar(): number {
    return this.renderer.info.render.triangles;
  }

  /**
   * Custom soft particles: copies the frame's depth so far (the solid world) into a texture of its own, which the effects
   * can read while they draw into the frame (reading the frame's own depth attachment would be a feedback loop). One
   * depth blit, no draw call; with MSAA three.js has resolved the depth into the target's depth texture after each
   * `render`. `null` when the switch is off or the target has no depth texture.
   */
  copySceneDepth(): DepthTexture | null {
    if (!this.options.softParticles) return null;
    const src = this.ensureTarget().depthTexture;
    if (!src) return null;
    if (!this.depthCopy) {
      this.depthCopy = new WebGLRenderTarget(this.bufferWidth, this.bufferHeight, {
        format: RGBAFormat,
        type: UnsignedByteType,
        depthBuffer: true,
        stencilBuffer: false,
        generateMipmaps: false,
        // the same format as the frame's (UnsignedIntType = DEPTH_COMPONENT24): a depth blit needs equal formats
        depthTexture: new DepthTexture(this.bufferWidth, this.bufferHeight, UnsignedIntType),
      });
      this.renderer.initRenderTarget(this.depthCopy);
    }
    const dst = this.depthCopy.depthTexture;
    if (!dst) return null;
    this.renderer.copyTextureToTexture(src, dst);
    return dst;
  }

  /**
   * Custom bloom: starts the glow of the frame (the frame's depth copied into the glow target, its colour black, the target
   * bound). `false` when the switch is off or the frame has no depth texture: then draw nothing.
   */
  beginGlow(): boolean {
    if (!this.options.bloom) return false;
    const depth = this.ensureTarget().depthTexture;
    if (!depth) return false;
    this.bloom ??= new Bloom(this.renderer, this.caps.colorBufferFloat);
    this.bloom.begin(depth, this.bufferWidth, this.bufferHeight);
    return true;
  }

  /** Draws a scene into the glow target (between `beginGlow` and `endGlow`; see `Bloom.draw`). */
  renderGlow(scene: Scene, camera: Camera, layer: number | null): void {
    this.bloom?.draw(scene, camera, layer);
  }

  /** The lamp glow (light parts, sun) is drawn: what follows is effect glow (`Bloom.splitLamps`). */
  splitGlow(): void {
    this.bloom?.splitLamps();
  }

  /** Blurs the glow (lamps and effects with their strengths) and binds the frame target again. */
  endGlow(): void {
    const b = this.bloom;
    if (b && b.stats.meshes > 0) {
      b.blur(glowStrength(this.options.lampGlow), glowStrength(this.options.effectGlow));
      this.glowReady = true;
    }
    this.renderer.setRenderTarget(this.ensureTarget());
  }

  /** Meshes drawn into the glow target this frame (the probe). */
  get glowMeshes(): number {
    return this.bloom?.stats.meshes ?? 0;
  }

  /** The camera's near and far planes, for the ink lines of the final blit (outline mode "all"). */
  setInkCamera(near: number, far: number): void {
    (this.rampMaterial.uniforms['uNearFar']?.value as Vector2 | undefined)?.set(near, far);
  }

  /** The ramp pass: the off-screen target through the LUT into the canvas. */
  present(): void {
    const t = this.ensureTarget();
    const scene = this.rampMaterial.uniforms['uScene'];
    if (scene) scene.value = t.texture;
    const u = this.rampMaterial.uniforms;
    if (u['uFxaa']) u['uFxaa'].value = this.options.fxaa ? 1 : 0;
    const depth = t.depthTexture;
    if (u['uInk']) u['uInk'].value = this.options.outlineMode === 2 && depth ? 1 : 0;
    if (u['uDepth']) u['uDepth'].value = depth;
    // the ink line is one pixel at up to 1200 lines, two above (high-DPR screens)
    if (u['uInkStep']) u['uInkStep'].value = t.height > 1200 ? 2 : 1;
    (u['uTexel']?.value as Vector2 | undefined)?.set(1 / t.width, 1 / t.height);
    const bloom = this.glowReady ? (this.bloom?.texture ?? null) : null;
    if (u['uBloom']) u['uBloom'].value = bloom;
    // the strengths are weighed in the blur (lamp glow, effect glow)
    if (u['uGlow']) u['uGlow'].value = bloom ? 1 : 0;
    this.glowReady = false;
    this.renderer.setRenderTarget(null);
    this.renderer.render(this.rampScene, this.rampCamera);
    this.gpuTimer?.end();
    this.gpuTimer?.poll();
  }

  // ---- context loss -------------------------------------------------------------------------------------

  onContextLost(listener: () => void): () => void {
    this.lostListeners.add(listener);
    return () => this.lostListeners.delete(listener);
  }

  onContextRestored(listener: () => void): () => void {
    this.restoredListeners.add(listener);
    return () => this.restoredListeners.delete(listener);
  }

  /** Test helper: `WEBGL_lose_context.loseContext()`; restores after `restoreAfterMs` when given. */
  loseContextForTest(restoreAfterMs?: number): boolean {
    const ext = this.gl.getExtension('WEBGL_lose_context');
    if (!ext) return false;
    ext.loseContext();
    if (restoreAfterMs !== undefined)
      setTimeout(() => {
        ext.restoreContext();
      }, restoreAfterMs);
    return true;
  }

  /** Reads pixels of the default framebuffer (RGBA, bottom-up rows) right after a frame (same task). */
  readPixels(x: number, y: number, w: number, h: number): Uint8Array {
    const out = new Uint8Array(w * h * 4);
    this.renderer.setRenderTarget(null);
    this.gl.readPixels(x, y, w, h, this.gl.RGBA, this.gl.UNSIGNED_BYTE, out);
    return out;
  }

  /** Reads pixels of the off-screen target (the scene before the ramp). */
  readTargetPixels(x: number, y: number, w: number, h: number): Uint8Array {
    const out = new Uint8Array(w * h * 4);
    this.renderer.readRenderTargetPixels(this.ensureTarget(), x, y, w, h, out);
    return out;
  }

  dispose(): void {
    this.canvas.removeEventListener('webglcontextlost', this.onLost);
    this.canvas.removeEventListener('webglcontextrestored', this.onRestored);
    this.target?.dispose();
    this.depthCopy?.dispose();
    this.bloom?.dispose();
    this.lutTexture.dispose();
    this.rampMaterial.dispose();
    this.renderer.dispose();
  }
}

/** The `Color`-like argument of `setClearColor` without importing `Color` (numbers 0..1, gamma-naive). */
function clearColorOf(rgb: RGB): number {
  const to8 = (v: number): number => Math.min(255, Math.max(0, Math.round(v * 255)));
  return (to8(rgb[0]) << 16) | (to8(rgb[1]) << 8) | to8(rgb[2]);
}
