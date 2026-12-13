// Ours, not upstream's: our own shadow map ("sun shadows", Phase 4b step 4b; the user's pick 2026-12-14). Upstream's projected shadow is
// the original's COVERAGE map (no depth): a surface is shaded whether it is in front of or behind a caster, so only a few objects near the
// player may receive, and only flagged objects cast (`Documents\Flyff\notes\phase4b-graphics.md`, "Shadows"). Ours is a DEPTH map:
//
//   * the light looks along the sun's (or moon's) direction of the hour (`env.dirThree`), kept at least ~25 degrees above the horizon so
//     dawn and dusk do not stretch shadows across the map; an orthographic box of RANGE metres around the player, snapped to whole texels
//     so the edges do not crawl when the player moves;
//   * casters: everything in the opaque pass (static objects whatever their model flag, movers, items, ctrls), drawn with upstream's own
//     caster mode (`uCaster`: his skinning, instancing and alpha test, double-sided, unblended) into our depth target;
//   * receivers: every lit model (static objects, bridges, paving, characters on themselves) and the terrain compare their depth with the
//     map (3 x 3 filtered; wider with "Soft shadows"); a shadowed surface keeps only its ambient light (the vertex light's ambient share),
//     scaled by the darkness slider; near the map's border the shadow fades out;
//   * while ours is on, upstream's coverage lookup returns 1 (his pass still runs; his map is not shown).
//
// Needs a shadow-map setting (Video -> Shadow High or Middle). Hook: one line in upstream's `shadowMap` pass (`WorldRenderer`, ours:).

import {
  DataTexture,
  GLSL3,
  Mesh,
  PlaneGeometry,
  RawShaderMaterial,
  Scene,
  type WebGLRenderer,
  DepthTexture,
  Matrix4,
  NearestFilter,
  OrthographicCamera,
  RedFormat,
  type Texture,
  UnsignedByteType,
  UnsignedIntType,
  Vector3,
  WebGLRenderTarget,
} from 'three';
import type { PassContext } from '../../render/passes';
import { LAYER } from '../../render/layers';
import { oursGraphics } from './store';

/** Map size in texels and the half-width of the box around the player in metres (2048 / 80 m = 3.9 cm per texel). */
export const SUN_MAP_SIZE = 2048;
export const SUN_RANGE = 40;
/** Distance of the light camera from the box centre and its depth range (metres). */
const LIGHT_DISTANCE = 150;
const LIGHT_FAR = 320;
/**
 * The tilt of the light from vertical, kept between these (radians). Upstream's sun stands almost overhead from morning to late
 * afternoon (9 degrees off vertical at 16:00), which would hide every shadow under its object; the original's own shadow camera
 * looked along (0.5, 1, -0.5), about 35 degrees. At dawn and dusk the sun goes low: 65 degrees keeps shadows on the map.
 */
const MIN_TILT = (35 * Math.PI) / 180;
const MAX_TILT = (65 * Math.PI) / 180;
/** The compass direction when the sun is (almost) straight overhead: the original's shadow camera, travel (-0.5, -0.5) in three.js. */
const FALLBACK_H: readonly [number, number] = [-Math.SQRT1_2, -Math.SQRT1_2];

/** The direction the light travels (three.js), from the environment's: its compass direction, the tilt clamped. */
export function shadowDirection(d: readonly [number, number, number], out: Vector3): Vector3 {
  const h = Math.hypot(d[0], d[2]);
  const down = Math.max(1e-6, -d[1]);
  const tilt = Math.min(MAX_TILT, Math.max(MIN_TILT, Math.atan2(h, down)));
  const [hx, hz] = h > 0.02 ? [d[0] / h, d[2] / h] : FALLBACK_H;
  return out.set(hx * Math.sin(tilt), -Math.cos(tilt), hz * Math.sin(tilt));
}

const white = new DataTexture(new Uint8Array([255]), 1, 1, RedFormat, UnsignedByteType);
white.needsUpdate = true;

/** The shared uniforms (model and ground materials both get these objects). */
export const sunUniforms = {
  /** 1 while ours draws this frame. */
  uOursSunOn: { value: 0 },
  /** 0 while ours is on: upstream's coverage lookup returns 1 (`softShadow.ts`). */
  uOursHisShadow: { value: 1 },
  uOursSunMatrix: { value: new Matrix4() },
  uOursSunMap: { value: white as Texture },
  /** One texel in map uv, times the filter radius (1 = 3 x 3 neighbours, 2 with "Soft shadows"). */
  uOursSunStep: { value: 1 / SUN_MAP_SIZE },
  /** How far a shadowed surface goes toward its ambient-only light: 0 none .. 1 all of it. */
  uOursSunDark: { value: 0.8 },
};

/** The darkness of a slider step 0..10: 0.4 .. 1.0 (step 7 = 0.82, the default). */
export function sunDarkness(level: number): number {
  return 0.4 + 0.06 * Math.min(10, Math.max(0, Math.round(level)));
}

const BIAS_MATRIX = new Matrix4().set(0.5, 0, 0, 0.5, 0, 0.5, 0, 0.5, 0, 0, 0.5, 0.5, 0, 0, 0, 1);

class SunShadow {
  readonly camera = new OrthographicCamera(
    -SUN_RANGE,
    SUN_RANGE,
    SUN_RANGE,
    -SUN_RANGE,
    1,
    LIGHT_FAR,
  );
  target: WebGLRenderTarget | null = null;
  calls = 0;
  ran = false;
  private readonly dir = new Vector3();
  private readonly center = new Vector3();
  private readonly tmp = new Matrix4();

  private ensureTarget(): WebGLRenderTarget {
    if (!this.target) {
      const depth = new DepthTexture(SUN_MAP_SIZE, SUN_MAP_SIZE, UnsignedIntType);
      depth.minFilter = NearestFilter;
      depth.magFilter = NearestFilter;
      this.target = new WebGLRenderTarget(SUN_MAP_SIZE, SUN_MAP_SIZE, {
        depthBuffer: true,
        depthTexture: depth,
        generateMipmaps: false,
        minFilter: NearestFilter,
        magFilter: NearestFilter,
      });
    }
    return this.target;
  }

  release(): void {
    this.target?.depthTexture?.dispose();
    this.target?.dispose();
    this.target = null;
  }

  render(ctx: PassContext): void {
    const o = oursGraphics().effective();
    const player = ctx.frame.activePos;
    const d = ctx.env.dirThree;
    const wanted =
      o.sunShadows && ctx.options.shadow !== 2 && caster !== null && player !== undefined;
    this.ran = false;
    if (!wanted || Math.hypot(d[0], d[1], d[2]) < 1e-3) {
      sunUniforms.uOursSunOn.value = 0;
      sunUniforms.uOursHisShadow.value = 1;
      sunUniforms.uOursSunMap.value = white;
      if (!o.sunShadows) this.release();
      return;
    }
    // the light's direction (three.js space): the sun's compass direction, tilted between MIN_TILT and MAX_TILT from vertical
    shadowDirection(d, this.dir);
    // the box centre: the player's feet (LH -> three: z mirrored), snapped to whole texels in light space
    this.center.set(player[0], player[1], -player[2]);
    const cam = this.camera;
    cam.position.copy(this.center).addScaledVector(this.dir, -LIGHT_DISTANCE);
    cam.up.set(0, 1, 0);
    if (Math.abs(this.dir.y) > 0.99) cam.up.set(0, 0, 1);
    cam.lookAt(this.center);
    cam.updateMatrixWorld(true);
    const texel = (2 * SUN_RANGE) / SUN_MAP_SIZE;
    const inv = this.tmp.copy(cam.matrixWorld).invert();
    const c = this.center.clone().applyMatrix4(inv);
    const sx = Math.round(c.x / texel) * texel - c.x;
    const sy = Math.round(c.y / texel) * texel - c.y;
    cam.left = -SUN_RANGE + sx;
    cam.right = SUN_RANGE + sx;
    cam.top = SUN_RANGE + sy;
    cam.bottom = -SUN_RANGE + sy;
    cam.updateProjectionMatrix();

    const target = this.ensureTarget();
    const renderer = ctx.device.renderer;
    const before = ctx.device.callsSoFar;
    // the map must not be sampled while it is drawn into (a feedback loop): the white stand-in meanwhile
    sunUniforms.uOursSunMap.value = white;
    sunUniforms.uOursSunOn.value = 0;
    const casterU = caster;
    if (casterU) casterU.value = 1;
    try {
      renderer.setRenderTarget(target);
      renderer.clear(true, true, false);
      ctx.device.renderTo(target, ctx.scene, cam, debugLayers ?? [LAYER.opaque, LAYER.casterMover]);
    } finally {
      if (casterU) casterU.value = 0;
    }
    this.calls = ctx.device.callsSoFar - before;
    // world (three.js) -> map uv and depth
    sunUniforms.uOursSunMatrix.value
      .copy(BIAS_MATRIX)
      .multiply(cam.projectionMatrix)
      .multiply(cam.matrixWorldInverse);
    sunUniforms.uOursSunMap.value = target.depthTexture ?? white;
    sunUniforms.uOursSunStep.value = (o.softShadows ? 2 : 1) / SUN_MAP_SIZE;
    sunUniforms.uOursSunDark.value = sunDarkness(o.sunLevel);
    sunUniforms.uOursSunOn.value = 1;
    sunUniforms.uOursHisShadow.value = 0;
    this.ran = true;
    if (snapshotWanted) snapshot(renderer, target);
  }
}

// ---- debug: the depth map as a grey picture (probe `ours.graphics.sunMap()`) -------------------------------------------------------

const SNAP = 256;
let snapshotWanted: ((px: Uint8Array) => void) | null = null;
let snapScene: {
  scene: Scene;
  cam: OrthographicCamera;
  mat: RawShaderMaterial;
  rt: WebGLRenderTarget;
} | null = null;

function snapshot(renderer: WebGLRenderer, target: WebGLRenderTarget): void {
  const done = snapshotWanted;
  snapshotWanted = null;
  if (!done || !target.depthTexture) return;
  if (!snapScene) {
    const mat = new RawShaderMaterial({
      glslVersion: GLSL3,
      vertexShader: `precision highp float;
in vec3 position;
out vec2 vUv;
void main() { vUv = position.xy * 0.5 + 0.5; gl_Position = vec4(position.xy, 0.0, 1.0); }`,
      fragmentShader: `precision highp float;
uniform sampler2D uMap;
in vec2 vUv;
layout(location = 0) out highp vec4 o;
void main() { float d = texture(uMap, vUv).r; vec3 e = fract(d * vec3(1.0, 255.0, 65025.0)); e -= e.yzz * vec3(1.0 / 255.0, 1.0 / 255.0, 0.0); o = vec4(d >= 1.0 ? vec3(1.0) : e, 1.0); }`,
      uniforms: { uMap: { value: null } },
      depthTest: false,
      depthWrite: false,
    });
    const scene = new Scene();
    const quad = new Mesh(new PlaneGeometry(2, 2), mat);
    quad.frustumCulled = false;
    scene.add(quad);
    snapScene = {
      scene,
      cam: new OrthographicCamera(-1, 1, 1, -1, 0, 1),
      mat,
      rt: new WebGLRenderTarget(SNAP, SNAP),
    };
  }
  const u = snapScene.mat.uniforms['uMap'];
  if (u) u.value = target.depthTexture;
  const prev = renderer.getRenderTarget();
  renderer.setRenderTarget(snapScene.rt);
  renderer.render(snapScene.scene, snapScene.cam);
  const px = new Uint8Array(SNAP * SNAP * 4);
  renderer.readRenderTargetPixels(snapScene.rt, 0, 0, SNAP, SNAP, px);
  renderer.setRenderTarget(prev);
  done(px);
}

/** The next frame's depth map, 256 x 256 RGBA (rows bottom-up); never resolves while ours is off. */
export function sunMapSnapshot(): Promise<{ size: number; pixels: Uint8Array }> {
  return new Promise((resolve) => {
    snapshotWanted = (px) => {
      resolve({ size: SNAP, pixels: px });
    };
  });
}

const sun = new SunShadow();

/** Debug (probe): draw only these layers into our map; `null` = the normal set. */
let debugLayers: number[] | null = null;
export function setSunDebugLayers(l: number[] | null): void {
  debugLayers = l;
}

/** Upstream's shared `uCaster` uniform, picked up from the first material (`modelPatch.oursMaterial`). */
let caster: { value: number } | null = null;

export function setCasterUniform(u: unknown): void {
  if (caster === null && typeof u === 'object' && u !== null && 'value' in u)
    caster = u as { value: number };
}

/** The `shadowMap` pass of upstream (`WorldRenderer`): ours runs right after his. */
export function oursShadowPass(ctx: PassContext): void {
  sun.render(ctx);
}

/** Probe. */
export function sunDebug(): {
  ran: boolean;
  calls: number;
  dir: number[];
  dark: number;
  step: number;
} {
  return {
    ran: sun.ran,
    calls: sun.calls,
    dir: sun.camera.getWorldDirection(new Vector3()).toArray(),
    dark: sunUniforms.uOursSunDark.value,
    step: sunUniforms.uOursSunStep.value * SUN_MAP_SIZE,
  };
}

/** The receivers' GLSL (fragment): visibility of a point in map space, 3 x 3 filtered, faded out at the map's border. */
export const SUN_FRAGMENT_GLSL = /* glsl */ `
// ours: our own shadow map (ours/graphics/sunShadow.ts)
uniform float uOursSunOn;
uniform sampler2D uOursSunMap;
uniform float uOursSunStep;
uniform float uOursSunDark;
float oursSunVisible(vec3 p) {
  if (p.x <= 0.0 || p.x >= 1.0 || p.y <= 0.0 || p.y >= 1.0 || p.z >= 1.0) return 1.0;
  // about 13 cm along the light (the depth range is 319 m): enough against acne on surfaces facing the sun, small enough that feet keep
  // their shadow
  float z = p.z - 0.0004;
  // bilinear PCF: 4 x 4 comparisons around the point, weighted by its position inside the texel (no blocky edge); uOursSunStep spaces
  // them (1 texel, 2 with "Soft shadows")
  float size = ${String(SUN_MAP_SIZE)}.0;
  vec2 tc = p.xy * size - 0.5;
  vec2 f = fract(tc);
  vec2 base = (floor(tc) + 0.5) / size;
  float s = 0.0;
  for (int j = -1; j <= 2; j++) {
    float wy = j == -1 ? 1.0 - f.y : (j == 2 ? f.y : 1.0);
    for (int i = -1; i <= 2; i++) {
      float wx = i == -1 ? 1.0 - f.x : (i == 2 ? f.x : 1.0);
      float d = texture(uOursSunMap, base + vec2(float(i), float(j)) * uOursSunStep).r;
      s += (z > d ? 0.0 : 1.0) * wx * wy;
    }
  }
  float e = min(min(p.x, 1.0 - p.x), min(p.y, 1.0 - p.y));
  return mix(1.0, s / 9.0, smoothstep(0.0, 0.08, e));
}
`;
