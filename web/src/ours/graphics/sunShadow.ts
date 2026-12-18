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

import { updatePointLights } from './pointLights';
import { setPinRenderer } from './programPin';
import { setWarmContext } from './warmup';
import { setEffectRenderer } from './effectLight';
import { viewPasses } from './viewPasses';
import { waterPass } from './water';
import { weatherChannels } from './weather/state';
import { puddlePass } from './weather/puddleReflect';
import {
  type Material,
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
  LessEqualCompare,
  LinearFilter,
  DepthFormat,
} from 'three';
import type { PassContext } from '../../render/passes';
import { LAYER } from '../../render/layers';
import { EasedDirection, EasedValue } from './ease';
import { oursGraphics } from './store';
import { updateGrass } from './grass';

/**
 * Two cascades (L2, 2026-12-14: the user saw blocky shadows up close): a NEAR map over 32 x 32 m around the player at 1.6 cm per texel
 * and a FAR map over 112 x 112 m at 5.5 cm. Receivers take the near map wherever it covers them and blend into the far one at its edge.
 * 2 x 16 MB of depth (one 3072 map was 36 MB).
 */
export const SUN_MAP_SIZE = 2048;
export const SUN_RANGE = 56;
export const SUN_NEAR_RANGE = 16;
/** Distance of the light camera from the box centre and its depth range (metres). */
const LIGHT_DISTANCE = 150;
const LIGHT_FAR = 320;
/**
 * The tilt of the light from vertical, kept between these (radians). Upstream's sun stands almost overhead from morning to late
 * afternoon (9 degrees off vertical at 16:00), which would hide every shadow under its object; the original's own shadow camera
 * looked along (0.5, 1, -0.5), about 35 degrees. At dawn and dusk the sun goes low: 58 degrees keeps shadows short enough not to
 * smear into long blocky gradients (the user's night captures, 2026-12-14).
 */
const MIN_TILT = (35 * Math.PI) / 180;
const MAX_TILT = (58 * Math.PI) / 180;
/** The compass direction when the sun is (almost) straight overhead: the original's shadow camera, travel (-0.5, -0.5) in three.js. */
const FALLBACK_H: readonly [number, number] = [-Math.SQRT1_2, -Math.SQRT1_2];

// ---- our own sun and moon (outdoor worlds) ------------------------------------------------------------------------------------------
//
// Upstream's light direction is the original's sun angle, a piecewise formula that jumps at 7:00, 18:00 and 20:00 (KEEP-QUIRK in
// `render/env/sunMoon.ts`): shadows that follow it switch direction at once. Ours follow a body of our own on a smooth path instead:
// the sun is up from SUN_RISE to SUN_SET, the moon the rest of the day; each rises in the east, stands highest at the middle of its
// span and sets in the west, and its shadows fade in after it rises and out before it sets, so the handover happens unseen. Moon
// shadows are weaker. Model and ground light follow ours too while "One sun" is on (smoothSun.ts); upstream's otherwise.

/** Game hours (fractional): the sun's span; the moon has the rest. */
export const SUN_RISE = 6;
export const SUN_SET = 20;
/** The highest a body stands, from the horizon (radians): 55 degrees, the original's shadow camera's slant at noon. */
const MAX_ELEVATION = (55 * Math.PI) / 180;
/** Part of a span over which the shadows fade in after rising and out before setting. */
const FADE = 0.08;
/** The moon's shadow strength: 0.55 by default, set from the Moonlight slider (`setMoonStrength`, smoothSun.ts). */
let MOON_STRENGTH = 0.55;
export function setMoonStrength(s: number): void {
  MOON_STRENGTH = s;
}
/**
 * The shadows never fade below this part of their strength: at the handover the sun's shadows swing over into the moon's (eased over
 * HANDOVER_EASE_MS) instead of vanishing for a few real seconds (game time runs fast; the user, 2026-12-14).
 */
const FLOOR = 0.35;
export const HANDOVER_EASE_MS = 2500;

/**
 * Where our sun or moon stands at game time `h` (0..24): the direction its light travels (three.js, the tilt kept between MIN_TILT and
 * MAX_TILT) and the shadows' strength. `bodyOut`, when given, gets the same direction without the tilt limit: where the body itself
 * stands (the sky's disc), down to the horizon at rise and set (review batch 3: the disc hung at 32 degrees, then jumped to the other side).
 */
export function celestialLight(
  h: number,
  out: Vector3,
  bodyOut?: Vector3,
): { strength: number; body: 'sun' | 'moon' } {
  const t = ((h % 24) + 24) % 24;
  const day = t >= SUN_RISE && t < SUN_SET;
  const span = day ? SUN_SET - SUN_RISE : 24 - (SUN_SET - SUN_RISE);
  const since = day ? t - SUN_RISE : (t - SUN_SET + 24) % 24;
  const p = since / span; // 0 rising .. 1 setting
  // kept between MIN_TILT and MAX_TILT from vertical like the world light (review 2026-12-15: at rise and set it went down to 7 degrees,
  // shadows ran far past the 56 m box and casters beyond the light's near plane popped in as the camera turned)
  const free = Math.sin(p * Math.PI) * MAX_ELEVATION;
  const elevation = Math.min(Math.PI / 2 - MIN_TILT, Math.max(Math.PI / 2 - MAX_TILT, free));
  // the body's compass position: east (+x) through south (+z) to west (-x); the light travels away from it
  const az = p * Math.PI;
  const cosE = Math.cos(elevation);
  out.set(-Math.cos(az) * cosE, -Math.sin(elevation), -Math.sin(az) * cosE * 0.6).normalize();
  if (bodyOut) {
    const cosF = Math.cos(free);
    bodyOut.set(-Math.cos(az) * cosF, -Math.sin(free), -Math.sin(az) * cosF * 0.6).normalize();
  }
  const fade = FLOOR + (1 - FLOOR) * smooth(0, FADE, p) * smooth(1, 1 - FADE, p);
  return { strength: fade * (day ? 1 : MOON_STRENGTH), body: day ? 'sun' : 'moon' };
}

function smooth(e0: number, e1: number, x: number): number {
  const k = Math.min(1, Math.max(0, (x - e0) / (e1 - e0)));
  return k * k * (3 - 2 * k);
}

let clockHour: number | null = null;

/** From `skyLight.oursEnvironment`: the game time of an outdoor frame (`null` indoors and in a continent's own light). */
export function setSunClock(hour: number | null): void {
  clockHour = hour;
}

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

/**
 * The receivers read the maps through hardware depth comparison (`sampler2DShadow`, review 2026-12-15: 9 filtered taps instead of 16
 * point taps, and no taps on texel borders); a shadow sampler must be bound to a depth texture with comparison, so the stand-in while
 * no map is drawn is a 1 x 1 depth target cleared to the far plane (everything lit). Made on the first pass (it needs the renderer).
 */
function compareDepth(size: number): DepthTexture {
  const d = new DepthTexture(size, size, UnsignedIntType);
  d.compareFunction = LessEqualCompare;
  d.minFilter = LinearFilter;
  d.magFilter = LinearFilter;
  return d;
}
/** The lit stand-in: a 1 x 1 depth texture at the far plane, compared like the maps (bound whenever no map is drawn: shadows off, before
 * the first pass, during our own pass). An 8-bit texture on a shadow sampler fails every draw ("mismatch between texture format and
 * sampler type"), even where the branch reading it is skipped. */
const standIn = new DataTexture(new Uint32Array([0xffffffff]), 1, 1, DepthFormat, UnsignedIntType);
// three applies a texture's compareFunction to any texture it uploads; only its type puts it on DepthTexture
(standIn as unknown as { compareFunction: number }).compareFunction = LessEqualCompare;
standIn.internalFormat = 'DEPTH_COMPONENT24'; // a sized format: three cannot derive one for a depth DataTexture
standIn.minFilter = LinearFilter;
standIn.magFilter = LinearFilter;
standIn.needsUpdate = true;

/** The shared uniforms (model and ground materials both get these objects). */
export const sunUniforms = {
  /** 1 while ours draws this frame. */
  uOursSunOn: { value: 0 },
  /** 0 while ours is on: upstream's coverage lookup returns 1 (`softShadow.ts`). */
  uOursHisShadow: { value: 1 },
  uOursSunMatrix: { value: new Matrix4() },
  uOursSunMap: { value: standIn as Texture },
  /** The near cascade (its own matrix, map and texel). */
  uOursSunMatrixN: { value: new Matrix4() },
  uOursSunMapN: { value: standIn as Texture },
  uOursSunTexelN: { value: (2 * SUN_NEAR_RANGE) / SUN_MAP_SIZE },
  /** One texel in map uv, times the filter spacing (1.5 texels, 3 with "Soft shadows"). */
  uOursSunStep: { value: 1 / SUN_MAP_SIZE },
  /** The direction the light travels (three.js) and one texel's width in metres: the receivers' normal offset against acne. */
  uOursSunDir: { value: new Vector3(0, -1, 0) },
  uOursSunTexel: { value: (2 * SUN_RANGE) / SUN_MAP_SIZE },
  /** How far a shadowed surface goes toward its ambient-only light: 0 none .. 1 all of it. */
  uOursSunDark: { value: 0.8 },
};

/** The darkness of a slider step 0..10: 0.4 .. 1.0 (step 7 = 0.82, the default). */
export function sunDarkness(level: number): number {
  return 0.4 + 0.06 * Math.min(10, Math.max(0, Math.round(level)));
}

const BIAS_MATRIX = new Matrix4().set(0.5, 0, 0, 0.5, 0, 0.5, 0, 0.5, 0, 0, 0.5, 0.5, 0, 0, 0, 1);

/** One cascade: an orthographic light camera of half-width `range` around the box centre, texel-snapped, and its depth target. */
class Cascade {
  readonly camera: OrthographicCamera;
  target: WebGLRenderTarget | null = null;
  private readonly tmp = new Matrix4();
  private readonly c = new Vector3();

  constructor(readonly range: number) {
    this.camera = new OrthographicCamera(-range, range, range, -range, 1, LIGHT_FAR);
  }

  ensureTarget(): WebGLRenderTarget {
    if (!this.target) {
      const depth = compareDepth(SUN_MAP_SIZE);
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
    this.drawn = false;
  }

  /** Aims the camera along `dir` at `center`, snapped to whole texels so the shadows do not crawl as the player moves. */
  aim(center: Vector3, dir: Vector3): void {
    const cam = this.camera;
    cam.position.copy(center).addScaledVector(dir, -LIGHT_DISTANCE);
    cam.up.set(0, 1, 0);
    if (Math.abs(dir.y) > 0.99) cam.up.set(0, 0, 1);
    cam.lookAt(center);
    cam.updateMatrixWorld(true);
    const texel = (2 * this.range) / SUN_MAP_SIZE;
    const local = this.c.copy(center).applyMatrix4(this.tmp.copy(cam.matrixWorld).invert());
    const sx = Math.round(local.x / texel) * texel - local.x;
    const sy = Math.round(local.y / texel) * texel - local.y;
    cam.left = -this.range + sx;
    cam.right = this.range + sx;
    cam.top = this.range + sy;
    cam.bottom = -this.range + sy;
    cam.updateProjectionMatrix();
  }

  /** The map's matrix as of its last draw (each cascade keeps its own: they are drawn on alternate frames). */
  readonly drawnMatrix = new Matrix4();
  drawn = false;

  /** Draws the casters into the depth target (depth only: the colour attachment is never written, review 2026-12-15). */
  draw(ctx: PassContext): WebGLRenderTarget {
    const target = this.ensureTarget();
    const renderer = ctx.device.renderer;
    renderer.setRenderTarget(target);
    renderer.clear(false, true, false);
    const color = renderer.state.buffers.color;
    color.setMask(false);
    color.setLocked(true);
    try {
      ctx.device.renderTo(
        target,
        ctx.scene,
        this.camera,
        debugLayers ?? [LAYER.opaque, LAYER.casterMover],
      );
    } finally {
      color.setLocked(false);
      color.setMask(true);
    }
    this.matrix(this.drawnMatrix);
    this.drawn = true;
    return target;
  }

  /** World (three.js) -> map uv and depth. */
  matrix(out: Matrix4): Matrix4 {
    return out
      .copy(BIAS_MATRIX)
      .multiply(this.camera.projectionMatrix)
      .multiply(this.camera.matrixWorldInverse);
  }
}

class SunShadow {
  readonly far = new Cascade(SUN_RANGE);
  readonly near = new Cascade(SUN_NEAR_RANGE);
  /** The far cascade's camera (probe, the snapshot). */
  get camera(): OrthographicCamera {
    return this.far.camera;
  }
  get target(): WebGLRenderTarget | null {
    return this.far.target;
  }
  calls = 0;
  ran = false;
  strength = 1;
  frame = 0;
  private readonly eased = new EasedDirection();
  private lastBody = 'sun';
  private handoverUntil = 0;
  private readonly easedStrength = new EasedValue();
  private readonly tmpDir: [number, number, number] = [0, -1, 0];
  body: 'sun' | 'moon' | 'world' = 'sun';
  private readonly dir = new Vector3();
  readonly center = new Vector3();

  release(): void {
    this.far.release();
    this.near.release();
  }

  /** Whether ours drew last frame (it replaces upstream's map then). */
  get replacing(): boolean {
    return this.ran;
  }

  render(ctx: PassContext): void {
    const o = oursGraphics().effective();
    const player = ctx.frame.activePos;
    const d = ctx.env.dirThree;
    const wanted =
      o.sunShadows && ctx.options.shadow !== 2 && caster !== null && player !== undefined;
    this.ran = false;
    if (!wanted || Math.hypot(d[0], d[1], d[2]) < 1e-3) {
      if (o.sunShadows) {
        const why =
          ctx.options.shadow === 2
            ? 'blob setting'
            : caster === null
              ? 'no material yet'
              : player === undefined
                ? 'no active mover'
                : 'no light direction';
        recordSun({ hour: clockHour, body: this.body, strength: 0, ran: false, why, dirY: d[1] });
      }
      sunUniforms.uOursSunOn.value = 0;
      sunUniforms.uOursHisShadow.value = 1;
      sunUniforms.uOursSunMap.value = standIn;
      sunUniforms.uOursSunMapN.value = standIn;
      // the maps go whenever the pass cannot run (review 2026-12-15: they stayed while the switch was on, ~64 MB)
      this.release();
      return;
    }
    // the light's direction (three.js space): the sun's compass direction, tilted between MIN_TILT and MAX_TILT from vertical
    let strength = 1;
    if (clockHour !== null) {
      const c = celestialLight(clockHour, this.dir);
      strength = c.strength;
      this.body = c.body;
    } else {
      shadowDirection(d, this.dir);
      this.body = 'world';
    }
    // eased over real time: a continent border or a handover turns the shadows over about a second instead of at once
    if (this.body !== this.lastBody) {
      this.lastBody = this.body;
      this.handoverUntil = performance.now() + 2 * HANDOVER_EASE_MS;
    }
    const slow = performance.now() < this.handoverUntil;
    const e = this.eased.step(
      [this.dir.x, this.dir.y, this.dir.z],
      this.tmpDir,
      slow ? HANDOVER_EASE_MS : undefined,
    );
    this.dir.set(e[0], e[1], e[2]);
    strength = this.easedStrength.step(strength);
    this.strength = strength;
    // the box centre: the player's feet (LH -> three: z mirrored)
    this.center.set(player[0], player[1], -player[2]);
    this.far.aim(this.center, this.dir);
    this.near.aim(this.center, this.dir);

    const renderer = ctx.device.renderer;
    const before = ctx.device.callsSoFar;
    // the maps must not be sampled while they are drawn into (a feedback loop): the lit stand-ins meanwhile
    sunUniforms.uOursSunMap.value = standIn;
    sunUniforms.uOursSunMapN.value = standIn;
    sunUniforms.uOursSunOn.value = 0;
    const casterU = caster;
    if (casterU) casterU.value = 1;
    setCasterOffset(true);
    // one cascade a frame, alternating (review 2026-12-15: half the draws; each keeps the matrix of its own draw, so a map one frame
    // old still lines up); both on the first frame
    this.frame++;
    const drawFar = !this.far.drawn || !this.near.drawn || (this.frame & 1) === 0;
    const drawNear = !this.far.drawn || !this.near.drawn || (this.frame & 1) === 1;
    try {
      if (drawFar) this.far.draw(ctx);
      if (drawNear) this.near.draw(ctx);
    } finally {
      if (casterU) casterU.value = 0;
      setCasterOffset(false);
    }
    this.calls = ctx.device.callsSoFar - before;
    const farTarget = this.far.ensureTarget();
    const nearTarget = this.near.ensureTarget();
    sunUniforms.uOursSunMatrix.value.copy(this.far.drawnMatrix);
    sunUniforms.uOursSunMatrixN.value.copy(this.near.drawnMatrix);
    sunUniforms.uOursSunMap.value = farTarget.depthTexture ?? standIn;
    sunUniforms.uOursSunMapN.value = nearTarget.depthTexture ?? standIn;
    sunUniforms.uOursSunStep.value = (o.softShadows ? 3 : 1.5) / SUN_MAP_SIZE;
    // the weather's overcast (weather/state.ts) softens the sun's shadows to a trace
    sunUniforms.uOursSunDark.value =
      sunDarkness(o.sunLevel) * strength * (1 - 0.75 * Math.min(1, weatherChannels().overcast));
    sunUniforms.uOursSunDir.value.copy(this.dir);
    sunUniforms.uOursSunOn.value = 1;
    sunUniforms.uOursHisShadow.value = 0;
    this.ran = true;
    recordSun({ hour: clockHour, body: this.body, strength, ran: true, why: '', dirY: this.dir.y });
    if (snapshotWanted) snapshot(renderer, farTarget);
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
uniform highp sampler2DShadow uMap;
in vec2 vUv;
layout(location = 0) out highp vec4 o;
// the map compares in hardware: its depth approximated from 64 comparisons (a debug picture)
void main() { float d = 0.0; for (int k = 0; k < 64; k++) d += 1.0 - texture(uMap, vec3(vUv, (float(k) + 0.5) / 64.0)); d /= 64.0; o = vec4(vec3(d), 1.0); }`,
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
  setEffectRenderer(ctx.device.renderer); // effect light reads its colours with it (effectLight.ts)
  setPinRenderer(ctx.device.renderer); // the program keeper tells drawn materials apart (programPin.ts)
  setWarmContext(ctx); // the shader warm-up behind the loading screen (warmup.ts)
  updatePointLights(ctx.camera.position); // night lights and effect lights (pointLights.ts) follow the camera
  updateGrass(ctx); // the grass around the character (grass.ts)
  viewPasses(ctx, caster); // the depth from the game camera (ambient occlusion, bloom) and bloom's glow (viewPasses.ts)
  sun.render(ctx);
  // better water and its reflection (water.ts), after the shadow map: the reflection receives shadows; its mirror is redrawn on the
  // frames the near map is drawn (the lighter one), so the heavy passes alternate
  waterPass(ctx, !sun.ran || (sun.frame & 1) === 1);
  puddlePass(ctx); // the puddles' mirror (weather/puddleReflect.ts), likewise
}

/** Probe. */
export function sunDebug(): {
  ran: boolean;
  calls: number;
  dir: number[];
  dark: number;
  step: number;
  body: string;
  strength: number;
} {
  return {
    ran: sun.ran,
    body: sun.body,
    strength: sun.strength,
    calls: sun.calls,
    dir: sun.camera.getWorldDirection(new Vector3()).toArray(),
    dark: sunUniforms.uOursSunDark.value,
    step: sunUniforms.uOursSunStep.value * SUN_MAP_SIZE,
  };
}

/** The receivers' GLSL (fragment): visibility of a point in map space, 3 x 3 filtered, faded out at the map's border. */
export const SUN_FRAGMENT_GLSL = /* glsl */ `
// ours: our own shadow map (ours/graphics/sunShadow.ts): a far cascade and a near one
uniform float uOursSunOn;
uniform highp sampler2DShadow uOursSunMap;
uniform highp sampler2DShadow uOursSunMapN;
uniform float uOursSunStep;
uniform float uOursSunDark;
// PCF of one map with the hardware's depth comparison: 3 x 3 taps, each a bilinear 2 x 2 comparison (smooth, no blocky edge), spaced
// uOursSunStep (1.5 texels, 3 with "Soft shadows"); about 13 cm of depth bias (the depth range is 319 m). Was 16 point taps whose
// weights assumed 1-texel spacing and whose outer taps sat on texel borders (speckle; review 2026-12-15).
float oursSunMapVisible(highp sampler2DShadow map, vec3 p) {
  float z = p.z - 0.0004;
  // written out, not a loop: on D3D (ANGLE) a shadow lookup in a loop under per-pixel branches warns X3595 (derivatives undefined)
  float s = 0.0;
  ${[-1, 0, 1]
    .flatMap((j) =>
      [-1, 0, 1].map(
        (i) =>
          `  s += textureLod(map, vec3(p.xy + vec2(${String(i)}.0, ${String(j)}.0) * uOursSunStep, z), 0.0);`,
      ),
    )
    .join(String.fromCharCode(10))}
  return s / 9.0;
}
float oursEdge(vec3 p) {
  return min(min(p.x, 1.0 - p.x), min(p.y, 1.0 - p.y));
}
// near where it covers the point, blended into far at its edge; far faded out at its own border
float oursSunVisible2(vec3 pNear, vec3 pFar) {
  float eN = oursEdge(pNear);
  bool inNear = eN > 0.0 && pNear.z < 1.0;
  // fully inside the near map: the far one would be blended away (review 2026-12-15: skip its taps)
  if (inNear && eN >= 0.12) return oursSunMapVisible(uOursSunMapN, pNear);
  float eF = oursEdge(pFar);
  float vis = 1.0;
  if (eF > 0.0 && pFar.z < 1.0) vis = mix(1.0, oursSunMapVisible(uOursSunMap, pFar), smoothstep(0.0, 0.15, eF));
  if (inNear) vis = mix(vis, oursSunMapVisible(uOursSunMapN, pNear), smoothstep(0.0, 0.12, eN));
  return vis;
}
`;

/**
 * `StaticObjects` compaction: `true` when an object (bounding sphere, three.js space) lies inside our shadow map's light box around the
 * player, so it is kept (and casts) even where the camera does not look: no shadow pop-in when the camera turns. The box is the far
 * cascade's (half-width SUN_RANGE, any rotation: the circle through its corners). Always `false` while our shadows are off: upstream's
 * camera test exactly. Replaces the 25 m camera margin of 7f09919.
 */
/** `StaticObjects` compaction key: changes when `shadowKeeps` turns on or off (review 2026-12-15: a switch left off-screen casters
 * missing until the camera moved). */
export function shadowKeepKey(): string {
  return sun.ran && oursGraphics().effective().sunShadows ? 'k' : '';
}

/** `WorldRenderer`: ours replaces upstream's shadow map (his pass and his static receivers are skipped; review 2026-12-15: they
 * still drew every frame though his lookup returns 1). */
export function oursReplacesHisShadow(): boolean {
  return sun.replacing && oursGraphics().effective().sunShadows;
}

export function shadowKeeps(cx: number, cz: number, r: number): boolean {
  if (!sun.ran || !oursGraphics().effective().sunShadows) return false;
  const reach = SUN_RANGE * Math.SQRT2 + r;
  const dx = cx - sun.center.x;
  const dz = cz - sun.center.z;
  return dx * dx + dz * dz <= reach * reach;
}

// ---- the casters' depth offset ------------------------------------------------------------------------------------------------------
//
// A big sloped object that casts and receives (a bridge deck) shows fine stripes ("acne") where its own depth meets itself. While our
// pass draws, every model material gets a slope-scaled polygon offset (pushed away from the light, more on slopes); upstream's model
// materials never use one, so it goes back to off afterwards.

const casterMaterials = new Set<WeakRef<Material>>();

/** `modelPatch.oursMaterial`: every model material. */
export function registerCasterMaterial(m: Material): void {
  const ref = new WeakRef(m);
  casterMaterials.add(ref);
  m.addEventListener('dispose', () => casterMaterials.delete(ref)); // review 2026-12-15: pruned only after GC before
}

function setCasterOffset(on: boolean): void {
  for (const ref of casterMaterials) {
    const m = ref.deref();
    if (!m) {
      casterMaterials.delete(ref);
      continue;
    }
    m.polygonOffset = on;
    m.polygonOffsetFactor = on ? 1 : 0;
    m.polygonOffsetUnits = on ? 2 : 0;
  }
}

// ---- a recorder for drop-outs (probe `ours.graphics.sunLog()`) -----------------------------------------------------------------------

export interface SunLogEntry {
  /** Seconds before the call. */
  readonly ago: number;
  readonly hour: number | null;
  readonly body: string;
  readonly strength: number;
  readonly ran: boolean;
  /** Why the pass did not run, when it did not. */
  readonly why: string;
  readonly dirY: number;
}

const LOG_EVERY_MS = 250;
const LOG_SIZE = 480; // two minutes
const log: (SunLogEntry & { at: number })[] = [];
let lastLog = -Infinity;

export function recordSun(e: Omit<SunLogEntry, 'ago'>): void {
  const n = performance.now();
  if (n - lastLog < LOG_EVERY_MS) return;
  lastLog = n;
  log.push({ ...e, ago: 0, at: n });
  if (log.length > LOG_SIZE) log.shift();
}

/**
 * The last `seconds` of the recorder as a few short lines (one per stretch where the body and whether the pass ran stay the same), easy to
 * paste: `copy(__flyffDebug.ours.graphics.sunLog(60))` puts it on the clipboard.
 */
export function sunLog(seconds = 120): string {
  const n = performance.now();
  const rows = log.filter((e) => n - e.at <= seconds * 1000);
  const out: string[] = [];
  const t = (e: { at: number }): string => `-${((n - e.at) / 1000).toFixed(1)}s`;
  const h = (e: { hour: number | null }): string =>
    e.hour === null ? 'no clock' : `${e.hour.toFixed(2)}h`;
  let i = 0;
  while (i < rows.length) {
    const first = rows[i];
    if (!first) break;
    let j = i;
    for (;;) {
      const next = rows[j + 1];
      if (next?.body !== first.body || next.ran !== first.ran || next.why !== first.why) break;
      j++;
    }
    const last = rows[j] ?? first;
    const ran = first.ran ? 'ran' : `NOT RUN (${first.why})`;
    out.push(
      `${t(first)}..${t(last)}  ${h(first)}..${h(last)}  ${first.body}  strength ${first.strength.toFixed(2)}..${last.strength.toFixed(2)}  ${ran}  dirY ${first.dirY.toFixed(2)}..${last.dirY.toFixed(2)}`,
    );
    i = j + 1;
  }
  return out.join('\n');
}
