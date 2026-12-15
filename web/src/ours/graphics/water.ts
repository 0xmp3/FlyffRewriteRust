// Ours, not upstream's: better water (W1) and water reflections (W2) (the user, 2026-12-14, the pond under the Flaris bridge: "the
// water looks outdated and nothings really reflected"; Documents/Flyff/notes/phase4b-graphics.md, "Water and reflections").
//
// Upstream's water is the original's: flat quads at each patch's water height, an animated texture, unlit, alpha 0.52.
//
//   W1 "Better water"   his animated texture stays the base, lit by the hour (dark at night like everything else); moving ripples
//                       (a few travelling waves); the sky reflected by a fresnel term (more at grazing angles); the sun's or moon's
//                       glint; the night lights and effect lights on the surface (our light grid); a soft shore and a deeper
//                       colour from the water's thickness (the frame's own depth, copied right before the water draws: oursWaterBefore).
//   W2 "Reflections"    a planar reflection: the ground and the opaque world drawn once more from a camera mirrored at the water
//                       height of the visible water, into a quarter (1) or half (2) resolution target (the long side capped at
//                       640 / 1280: the ripples blur it anyway), read by W1 through its ripples.
//                       Review 2026-12-15: which water is "in view" is decided per 32 m water patch (a land's water mesh spans
//                       512 m, so its bounds were in view almost anywhere near it): the patches within REFLECT_RANGE in the
//                       frustum, grouped by height; the height with the largest screen area is mirrored, and only when it covers
//                       MIN_AREA of the screen. The mirror camera's projection is CROPPED to that water's screen rectangle, so it
//                       draws only what can show in the water; other water heights show the sky (`uOursReflH`). The target goes
//                       after RELEASE_FRAMES without water.
//                       The method of three.js' `Reflector` (a real camera below the water looking up, an oblique near plane at
//                       the water so nothing below it is drawn).
//
// Hooks (each one marked `ours:` line): `createWaterMaterial` (render/terrain/water.ts) hands its material to `oursWater`, which
// patches the river sets (not the cloud sea) before the first compile; `WorldScene` registers its terrain (terrainRef.ts).
// Off: the shader takes upstream's exact path.

import {
  BufferAttribute,
  BufferGeometry,
  DoubleSide,
  Mesh,
  MeshBasicMaterial,
  Box3,
  Color,
  Sphere,
  Frustum,
  LinearFilter,
  Matrix4,
  PerspectiveCamera,
  Plane,
  RGBAFormat,
  type Scene,
  type Texture,
  UnsignedByteType,
  Vector2,
  Vector3,
  Vector4,
  WebGLRenderTarget,
  DepthTexture,
  NearestFilter,
  RedFormat,
  UnsignedIntType,
} from 'three';
import { LAYER } from '../../render/layers';
import type { PassContext } from '../../render/passes';
import { withoutCoverage } from './coverage';
import { setWarmFrameTarget } from './warmup';
import { POINT_LIGHT_GLSL, pointUniforms } from './pointLights';
import { oursGraphics } from './store';
import { type TerrainLike, terrainScenes } from './terrainRef';

/** Water farther than this (metres) is not reflected (and does not trigger the reflection pass). */
const REFLECT_RANGE = 120;
/** The smallest share of the screen the reflected water must cover for the pass to run. */
const MIN_AREA = 0.003;
/** The longest side of the reflection target at level 1 / 2 (pixels). */
const CAP = [0, 640, 1280] as const;
/** Frames without water before the reflection target is released. */
const RELEASE_FRAMES = 120;
/** Water patches of one height closer than this (metres) count as the same surface. */
const SAME_H = 0.1;
/** Probe knob: crop the mirror camera to the water (on) or draw the whole view (a check that the crop changes nothing). */
let cropOn = true;
export function waterCrop(on?: boolean): boolean {
  if (on !== undefined) cropOn = on;
  return cropOn;
}

// ---- the shader patch
export const waterUniforms = {
  uOursWater: { value: 0 },
  uOursTime: { value: 0 },
  uOursReflOn: { value: 0 },
  uOursRefl: { value: null as Texture | null },
  uOursReflMatrix: { value: new Matrix4() },
  uOursReflH: { value: 0 },
  uOursWaterDepthOn: { value: 0 },
  uOursWaterDepth: { value: null as Texture | null },
  uOursWaterNearFar: { value: new Vector2(1, 1000) },
  uOursWaterScale: { value: new Vector2(0.5, 0.5) },
};

const VERTEX_DECL = 'out float vFog;\n';
const VERTEX_POS = '  vec4 mv = modelViewMatrix * vec4(position, 1.0);\n';
const FRAG_DECL = 'layout(location = 0) out highp vec4 fragColor;\n';
const FRAG_OUT = '  fragColor = vec4(mix(uFogColor, t.rgb, vFog), uWaterAlpha);\n';

const WATER_GLSL = /* glsl */ `
// ours: better water and reflections (ours/graphics/water.ts)
uniform vec3 cameraPosition;
uniform float uOursWater;
uniform float uOursTime;
uniform float uOursReflOn;
uniform sampler2D uOursRefl;
uniform mat4 uOursReflMatrix;
uniform float uOursReflH;
uniform float uOursWaterDepthOn;
uniform highp sampler2D uOursWaterDepth;
uniform vec2 uOursWaterNearFar;
uniform vec2 uOursWaterScale;
uniform vec3 uDif;
uniform vec3 uAmb;
uniform vec3 uAmbRender;
uniform vec3 uLightDir;
in vec3 vOursW;
${POINT_LIGHT_GLSL}
float oursWaterViewZ(float d) {
  float n = uOursWaterNearFar.x;
  float f = uOursWaterNearFar.y;
  return 2.0 * n * f / (f + n - (d * 2.0 - 1.0) * (f - n));
}
vec4 oursWater(vec3 base) {
  vec3 V = normalize(cameraPosition - vOursW);
  // ripples: three travelling waves (slope only), calmer far away (no shimmer at the horizon)
  vec2 p = vOursW.xz;
  float tm = uOursTime;
  vec2 g = vec2(0.8, 0.6) * cos(dot(p, vec2(0.8, 0.6)) * 1.3 + tm * 1.6) * 0.5;
  g += vec2(-0.6, 0.8) * cos(dot(p, vec2(-0.6, 0.8)) * 2.3 + tm * 2.1) * 0.3;
  g += vec2(0.28, -0.96) * cos(dot(p, vec2(0.28, -0.96)) * 4.1 + tm * 2.9) * 0.16;
  float calm = 1.0 - smoothstep(12.0, 45.0, length(cameraPosition - vOursW));
  vec3 N = normalize(vec3(-g.x * 0.1 * calm, 1.0, -g.y * 0.1 * calm));
  float ndv = clamp(dot(N, V), 0.0, 1.0);
  float fres = 0.04 + 0.96 * pow(1.0 - ndv, 5.0);
  // the water itself: his texture, lit by the hour
  float ndl = max(0.0, dot(N, -uLightDir));
  vec3 col = base * clamp(uAmb + uAmbRender + uDif * ndl, 0.0, 1.0);
  // what it reflects: the sky's colour (the horizon / fog colour, a little brighter), or the mirrored world
  vec3 sky = min(uFogColor * 1.15 + 0.03, vec3(1.0));
  vec3 refl = sky;
  float mirrored = 0.0;
  if (uOursReflOn > 0.5 && abs(vOursW.y - uOursReflH) < 0.1) {
    vec4 pr = uOursReflMatrix * vec4(vOursW, 1.0);
    vec2 ruv = pr.xy / pr.w + N.xz * 0.035;
    vec4 r = texture(uOursRefl, ruv);
    refl = mix(sky, r.rgb, r.a);
    mirrored = r.a;
  }
  // the sky takes a small share (the water keeps its own colour), a mirrored bank or bridge a larger one; more at grazing angles
  col = mix(col, refl, clamp(mix(0.06, 0.3, mirrored) + fres, 0.0, 1.0));
  // the sun's or moon's glint
  vec3 H = normalize(-uLightDir + V);
  col += uDif * pow(max(dot(N, H), 0.0), 160.0) * 1.2;
  // the night lights and effect lights on the surface
  if (uOursPLN > 0.0) col += oursPointLight(vOursW + vec3(0.0, 0.05, 0.0), N) * 0.7;
  // the shore and the depth: how much water lies over the ground there
  float alpha = mix(0.55, 0.9, fres);
  if (uOursWaterDepthOn > 0.5) {
    float d = texelFetch(uOursWaterDepth, ivec2(gl_FragCoord.xy * uOursWaterScale), 0).r;
    float thick = d >= 1.0 ? 50.0 : oursWaterViewZ(d) - oursWaterViewZ(gl_FragCoord.z);
    alpha *= smoothstep(0.0, 0.8, thick);
    col *= mix(1.0, 0.72, smoothstep(1.0, 6.0, thick));
  }
  return vec4(min(col, vec3(1.0)), alpha);
}
`;

const missing = new Set<string>();

/** Missing anchors (probe `state().patch`). */
export function waterPatchReport(): string[] {
  return [...missing];
}

interface ShaderMaterialLike {
  vertexShader: string;
  fragmentShader: string;
  uniforms: Record<string, unknown>;
  readonly name: string;
}

/** `createWaterMaterial`: the river sets get our patch (the cloud sea stays his). */
export function oursWater<M extends ShaderMaterialLike>(m: M): M {
  if (!m.name.startsWith('water-set')) return m;
  const v = m.vertexShader;
  const f = m.fragmentShader;
  if (
    !v.includes(VERTEX_DECL) ||
    !v.includes(VERTEX_POS) ||
    !f.includes(FRAG_DECL) ||
    !f.includes(FRAG_OUT)
  ) {
    missing.add('water');
    return m;
  }
  m.vertexShader = v
    .replace(
      VERTEX_DECL,
      VERTEX_DECL + 'uniform mat4 modelMatrix; // ours: water\nout vec3 vOursW;\n',
    )
    .replace(
      VERTEX_POS,
      VERTEX_POS + '  vOursW = (modelMatrix * vec4(position, 1.0)).xyz; // ours: water\n',
    );
  m.fragmentShader = f.replace(FRAG_DECL, FRAG_DECL + WATER_GLSL).replace(
    FRAG_OUT,
    `  if (uOursWater > 0.5) { // ours: better water
    vec4 oursW = oursWater(t.rgb);
    fragColor = vec4(mix(uFogColor, oursW.rgb, vFog), oursW.a);
  } else {
    fragColor = vec4(mix(uFogColor, t.rgb, vFog), uWaterAlpha);
  }
`,
  );
  Object.assign(m.uniforms, waterUniforms, pointUniforms);
  return m;
}

// ---- W2: the reflection
const BIAS = new Matrix4().set(0.5, 0, 0, 0.5, 0, 0.5, 0, 0.5, 0, 0, 0.5, 0.5, 0, 0, 0, 1);
const UP = new Vector3(0, 1, 0);

/** One 32 m water patch in world space. */
interface WaterQuad {
  readonly x0: number;
  readonly x1: number;
  readonly z0: number;
  readonly z1: number;
  readonly y: number;
}

/** The patches of a water mesh in world space (the meshes never move: cached by mesh). */
const quadCache = new WeakMap<Mesh, WaterQuad[]>();
const corner = new Vector3();
function quadsOf(m: Mesh): WaterQuad[] {
  let q = quadCache.get(m);
  if (q) return q;
  q = [];
  const pos = m.geometry.getAttribute('position');
  for (let v = 0; v + 3 < pos.count; v += 4) {
    let x0 = Infinity;
    let x1 = -Infinity;
    let z0 = Infinity;
    let z1 = -Infinity;
    let y = 0;
    for (let k = 0; k < 4; k++) {
      corner.fromBufferAttribute(pos, v + k).applyMatrix4(m.matrixWorld);
      x0 = Math.min(x0, corner.x);
      x1 = Math.max(x1, corner.x);
      z0 = Math.min(z0, corner.z);
      z1 = Math.max(z1, corner.z);
      y = corner.y;
    }
    q.push({ x0, x1, z0, z1, y });
  }
  quadCache.set(m, q);
  return q;
}

/**
 * Whether a patch lies under the ground (the land's water sets include patches the terrain covers: on the Flaris plaza a sixth of the
 * view was "water" under the paving, review 2026-12-15): the ground at its corners and centre all above the water.
 */
function buried(q: WaterQuad, field: TerrainLike['field']): boolean {
  if (!field) return false;
  const above = (x: number, z: number): boolean => field.heightAt(x, -z) > q.y + 0.3;
  const i = 1; // a metre in, so the shore's slope does not count
  return (
    above(q.x0 + i, q.z0 + i) &&
    above(q.x1 - i, q.z0 + i) &&
    above(q.x0 + i, q.z1 - i) &&
    above(q.x1 - i, q.z1 - i) &&
    above((q.x0 + q.x1) / 2, (q.z0 + q.z1) / 2)
  );
}

/** A rectangle in NDC (-1..1). */
interface NdcRect {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

/** The water to mirror this frame: its height, the patches of that height in view, their share of the screen. */
interface WaterPick {
  readonly h: number;
  readonly quads: readonly WaterQuad[];
  readonly area: number;
}

const ndc = new Vector4();
/** The NDC rectangle of a patch seen through `viewProj`, clipped to the screen, or the whole screen when a corner is behind the camera. */
function quadRect(q: WaterQuad, viewProj: Matrix4, out: NdcRect): NdcRect {
  out.x0 = Infinity;
  out.y0 = Infinity;
  out.x1 = -Infinity;
  out.y1 = -Infinity;
  for (let k = 0; k < 4; k++) {
    ndc.set(k & 1 ? q.x1 : q.x0, q.y, k & 2 ? q.z1 : q.z0, 1).applyMatrix4(viewProj);
    if (ndc.w <= 1e-4) {
      out.x0 = -1;
      out.y0 = -1;
      out.x1 = 1;
      out.y1 = 1;
      return out;
    }
    const x = ndc.x / ndc.w;
    const y = ndc.y / ndc.w;
    out.x0 = Math.min(out.x0, x);
    out.x1 = Math.max(out.x1, x);
    out.y0 = Math.min(out.y0, y);
    out.y1 = Math.max(out.y1, y);
  }
  out.x0 = Math.max(-1, out.x0);
  out.y0 = Math.max(-1, out.y0);
  out.x1 = Math.min(1, out.x1);
  out.y1 = Math.min(1, out.y1);
  return out;
}

/** A planar reflection at a height (the water's, or the puddles' in weather/puddleReflect.ts). */
export class Reflection {
  target: WebGLRenderTarget | null = null;
  readonly cam = new PerspectiveCamera();
  height = 0;
  calls = 0;
  ran = false;
  /** The share of the screen the mirrored water covered (probe), and the crop of the last pass in NDC (null = whole view). */
  area = 0;
  crop: NdcRect | null = null;
  /** The picked water was hidden behind what is drawn (the occlusion query): no mirror (probe). */
  hidden = false;
  private readonly frustum = new Frustum();
  private readonly tmpM = new Matrix4();
  private readonly viewProj = new Matrix4();
  private readonly camPos = new Vector3();
  private readonly look = new Vector3();
  private readonly up = new Vector3();
  private readonly plane = new Plane();
  private readonly clip = new Vector4();
  private readonly q = new Vector4();
  private readonly clearScratch = new Color();
  private readonly sphere = new Sphere();
  private readonly box = new Box3();
  private readonly rect: NdcRect = { x0: 0, y0: 0, x1: 0, y1: 0 };
  private readonly cropRect: NdcRect = { x0: 0, y0: 0, x1: 0, y1: 0 };
  private readonly cropM = new Matrix4();

  release(): void {
    this.target?.dispose();
    this.target = null;
  }

  /**
   * The water to mirror: the patches within REFLECT_RANGE in the frustum, grouped by height; the height with the largest screen share
   * (null without any). `near` tells whether any water patch was close and in view (the shore's depth wants it).
   */
  pickWater(ctx: PassContext, water: Scene, field?: TerrainLike['field']): { pick: WaterPick | null; near: boolean } {
    const cam = ctx.camera.camera;
    this.viewProj.multiplyMatrices(cam.projectionMatrix, cam.matrixWorldInverse);
    this.frustum.setFromProjectionMatrix(this.viewProj);
    cam.getWorldPosition(this.camPos);
    const groups: { h: number; quads: WaterQuad[]; area: number }[] = [];
    let near = false;
    for (const o of water.children) {
      if ((o as Partial<Mesh>).isMesh !== true) continue;
      const m = o as Mesh;
      if (!m.visible || m.userData['waterSet'] === undefined) continue;
      const g = m.geometry;
      if (!g.boundingSphere) g.computeBoundingSphere();
      if (!g.boundingSphere) continue;
      // the mesh's bounds first (cheap), then its patches
      const s = this.sphere.copy(g.boundingSphere).applyMatrix4(m.matrixWorld);
      if (s.center.distanceTo(this.camPos) - s.radius > REFLECT_RANGE) continue;
      if (!this.frustum.intersectsSphere(s)) continue;
      for (const q of quadsOf(m)) {
        const dx = Math.max(q.x0 - this.camPos.x, 0, this.camPos.x - q.x1);
        const dz = Math.max(q.z0 - this.camPos.z, 0, this.camPos.z - q.z1);
        const dy = this.camPos.y - q.y;
        if (dx * dx + dz * dz + dy * dy > REFLECT_RANGE * REFLECT_RANGE) continue;
        this.box.min.set(q.x0, q.y - 0.01, q.z0);
        this.box.max.set(q.x1, q.y + 0.01, q.z1);
        if (!this.frustum.intersectsBox(this.box)) continue;
        if (buried(q, field)) continue;
        near = true;
        // seen from below, a surface mirrors nothing
        if (dy <= 0.05) continue;
        const r = quadRect(q, this.viewProj, this.rect);
        const a = (Math.max(0, r.x1 - r.x0) * Math.max(0, r.y1 - r.y0)) / 4;
        let grp = groups.find((x) => Math.abs(x.h - q.y) < SAME_H);
        if (!grp) {
          grp = { h: q.y, quads: [], area: 0 };
          groups.push(grp);
        }
        grp.quads.push(q);
        grp.area += a;
      }
    }
    let best: (typeof groups)[number] | null = null;
    for (const g of groups) if (!best || g.area > best.area) best = g;
    return { pick: best ? { h: best.h, quads: best.quads, area: Math.min(1, best.area) } : null, near };
  }

  /**
   * The world mirrored at y = h into the target (quarter resolution at level 1, half at 2, capped); `matrix` gets world -> reflection
   * uv. Nothing lower than `h + clip` is drawn (the puddles leave out the ground's small bumps around them). With `quads`, the mirror
   * camera's view is cropped to their screen rectangle (they are on the plane, so the mirror camera sees them where the water is).
   */
  renderAt(
    ctx: PassContext,
    h: number,
    level: number,
    matrix: Matrix4,
    clip = 0.02,
    quads: readonly WaterQuad[] | null = null,
  ): boolean {
    const t = terrainScenes();
    this.ran = false;
    if (!t || level <= 0) return false;
    const cam = ctx.camera.camera;
    cam.getWorldPosition(this.camPos);
    // at or below the plane the oblique near plane degenerates (review 2026-12-15)
    if (this.camPos.y < h + 0.05) return false;
    this.height = h;
    const div = level >= 2 ? 2 : 4;
    const bw = Math.max(1, Math.ceil(ctx.device.bufferWidth / div));
    const bh = Math.max(1, Math.ceil(ctx.device.bufferHeight / div));
    const cap = CAP[Math.min(2, level)] ?? 640;
    const k = Math.min(1, cap / Math.max(bw, bh));
    const w = Math.max(1, Math.round(bw * k));
    const hh = Math.max(1, Math.round(bh * k));
    if (this.target?.width !== w || this.target.height !== hh) {
      this.release();
      this.target = new WebGLRenderTarget(w, hh, {
        format: RGBAFormat,
        type: UnsignedByteType,
        minFilter: LinearFilter,
        magFilter: LinearFilter,
        depthBuffer: true,
        generateMipmaps: false,
      });
    }
    // the mirrored camera (three.js' Reflector): position, view target and up reflected at y = h
    const rot = this.tmpM.extractRotation(cam.matrixWorld);
    this.look.set(0, 0, -1).applyMatrix4(rot).add(this.camPos);
    this.up.set(0, 1, 0).applyMatrix4(rot);
    const v = this.cam;
    v.position.set(this.camPos.x, 2 * h - this.camPos.y, this.camPos.z);
    v.up.set(this.up.x, -this.up.y, this.up.z);
    v.lookAt(this.look.x, 2 * h - this.look.y, this.look.z);
    v.near = cam.near;
    v.far = cam.far;
    v.updateMatrixWorld(true);
    v.projectionMatrix.copy(cam.projectionMatrix);
    // the crop: the water's rectangle as the mirror camera sees it (+ a margin for the ripples' shift), stretched over the target
    this.crop = null;
    if (cropOn && quads && quads.length > 0) {
      this.viewProj.multiplyMatrices(v.projectionMatrix, v.matrixWorldInverse);
      const c = this.cropRect;
      c.x0 = 1;
      c.y0 = 1;
      c.x1 = -1;
      c.y1 = -1;
      for (const q of quads) {
        const r = quadRect(q, this.viewProj, this.rect);
        c.x0 = Math.min(c.x0, r.x0);
        c.y0 = Math.min(c.y0, r.y0);
        c.x1 = Math.max(c.x1, r.x1);
        c.y1 = Math.max(c.y1, r.y1);
      }
      const M = 0.1;
      c.x0 = Math.max(-1, c.x0 - M);
      c.y0 = Math.max(-1, c.y0 - M);
      c.x1 = Math.min(1, c.x1 + M);
      c.y1 = Math.min(1, c.y1 + M);
      // not thinner than a fifth of the view (a sliver at the edge would be stretched a lot)
      const grow = (lo: number, hi: number): [number, number] => {
        const need = 0.4 - (hi - lo);
        if (need <= 0) return [lo, hi];
        let a = lo - need / 2;
        let b = hi + need / 2;
        if (a < -1) [a, b] = [-1, b + (-1 - a)];
        if (b > 1) [a, b] = [a - (b - 1), 1];
        return [Math.max(-1, a), Math.min(1, b)];
      };
      [c.x0, c.x1] = grow(c.x0, c.x1);
      [c.y0, c.y1] = grow(c.y0, c.y1);
      if (c.x1 - c.x0 < 1.98 || c.y1 - c.y0 < 1.98) {
        const sx = 2 / (c.x1 - c.x0);
        const sy = 2 / (c.y1 - c.y0);
        this.cropM.set(sx, 0, 0, -(c.x1 + c.x0) / (c.x1 - c.x0), 0, sy, 0, -(c.y1 + c.y0) / (c.y1 - c.y0), 0, 0, 1, 0, 0, 0, 0, 1);
        v.projectionMatrix.premultiply(this.cropM);
        this.crop = c;
      }
    }
    // the texture matrix the water reads with (world -> reflection uv)
    matrix
      .copy(BIAS)
      .multiply(v.projectionMatrix)
      .multiply(v.matrixWorldInverse);
    // the oblique near plane at the water (Lengyel): nothing below the water is drawn into the reflection
    this.plane.set(UP, -h - clip);
    this.plane.applyMatrix4(v.matrixWorldInverse);
    this.clip.set(
      this.plane.normal.x,
      this.plane.normal.y,
      this.plane.normal.z,
      this.plane.constant,
    );
    const p = v.projectionMatrix.elements;
    this.q.set(
      (Math.sign(this.clip.x) + p[8]) / p[0],
      (Math.sign(this.clip.y) + p[9]) / p[5],
      -1,
      (1 + p[10]) / p[14],
    );
    this.clip.multiplyScalar(2 / this.clip.dot(this.q));
    p[2] = this.clip.x;
    p[6] = this.clip.y;
    p[10] = this.clip.z + 1;
    p[14] = this.clip.w;
    v.projectionMatrixInverse.copy(v.projectionMatrix).invert();
    // draw: the ground, then the opaque world (the sky shows where nothing was drawn: alpha 0); cut-outs with their hard test
    const r = ctx.device.renderer;
    const before = ctx.device.callsSoFar;
    const prevAlpha = r.getClearAlpha();
    const prevColour = r.getClearColor(this.clearScratch);
    r.setRenderTarget(this.target);
    r.setClearColor(0x000000, 0);
    r.clear(true, true, false);
    r.setClearColor(prevColour, prevAlpha);
    v.layers.enableAll();
    r.sortObjects = true;
    const target = this.target;
    withoutCoverage(() => {
      r.render(t.scene, v);
      ctx.device.renderTo(target, ctx.scene, v, [LAYER.opaque]);
    });
    this.calls = ctx.device.callsSoFar - before;
    this.ran = true;
    return true;
  }
}

const reflection = new Reflection();

// ---- is the picked water really seen? (review 2026-12-15: on the Flaris plaza the land's water lies under the paving MODEL, which the
// height field does not know). An occlusion query: an invisible copy of the picked patches is drawn first in upstream's water pass
// (inside his water scene: no extra render, no extra MSAA resolve), depth-tested against what is already drawn; the answer (a frame or
// two later) tells whether any of it showed. While the answer for this height is "hidden", no mirror is drawn.

const OCC_MAX = 256;
const occPositions = new Float32Array(OCC_MAX * 18);
const occGeometry = new BufferGeometry();
occGeometry.setAttribute('position', new BufferAttribute(occPositions, 3));
const occMaterial = new MeshBasicMaterial({ colorWrite: false, depthWrite: false, depthTest: true, side: DoubleSide });
const occluder = new Mesh(occGeometry, occMaterial);
occluder.frustumCulled = false;
occluder.renderOrder = -1000;
occluder.visible = false;
occluder.name = 'ours-water-occluder';
let occGl: WebGL2RenderingContext | null = null;
let occCurrent: WebGLQuery | null = null;
/** Queries in flight, each with the height it asked about. */
const occPending: { q: WebGLQuery; h: number }[] = [];
/** The last answer: the height it was about and whether any of it showed. */
let occAnswer: { h: number; seen: boolean } | null = null;
occluder.onBeforeRender = () => {
  if (!occGl || occPending.length >= 3) return;
  occCurrent = occGl.createQuery();
  occGl.beginQuery(occGl.ANY_SAMPLES_PASSED_CONSERVATIVE, occCurrent);
};
occluder.onAfterRender = () => {
  if (!occGl || !occCurrent) return;
  occGl.endQuery(occGl.ANY_SAMPLES_PASSED_CONSERVATIVE);
  occPending.push({ q: occCurrent, h: occH });
  occCurrent = null;
};
let occH = 0;

/** Reads the finished queries (oldest first). */
function readOcclusion(gl: WebGL2RenderingContext): void {
  while (occPending.length > 0) {
    const p = occPending[0];
    if (!p || !gl.getQueryParameter(p.q, gl.QUERY_RESULT_AVAILABLE)) break;
    occAnswer = { h: p.h, seen: Number(gl.getQueryParameter(p.q, gl.QUERY_RESULT)) > 0 };
    gl.deleteQuery(p.q);
    occPending.shift();
  }
}

/** Puts the picked patches into the occluder (in upstream's water scene), or hides it. */
function setOccluder(waterScene: Scene, quads: readonly WaterQuad[] | null, h: number): void {
  if (occluder.parent !== waterScene) waterScene.add(occluder);
  if (!quads || quads.length === 0) {
    occluder.visible = false;
    return;
  }
  const n = Math.min(OCC_MAX, quads.length);
  for (let i = 0; i < n; i++) {
    const q = quads[i];
    if (!q) continue;
    const y = q.y;
    occPositions.set([q.x0, y, q.z0, q.x1, y, q.z0, q.x0, y, q.z1, q.x1, y, q.z0, q.x1, y, q.z1, q.x0, y, q.z1], i * 18);
  }
  occGeometry.setDrawRange(0, n * 6);
  (occGeometry.getAttribute('position') as BufferAttribute).needsUpdate = true;
  occH = h;
  occluder.visible = true;
}

/** Whether the water at `h` was seen lately (unknown = yes). */
function waterSeen(h: number): boolean {
  return !occAnswer || Math.abs(occAnswer.h - h) >= SAME_H || occAnswer.seen;
}
/** Frames since water was last mirrored / last close and in view. */
let sinceMirrored = 0;
/** Whether a mirror was in use last frame (a kept mirror needs one drawn before it). */
let lastMirrored = false;
let sinceNear = 1e9;

/** Whether water was close and in view lately (viewPasses.ts draws the shore's depth only then; a second's grace). */
export function waterNearLately(): boolean {
  return sinceNear < 60;
}

/**
 * From our shadow pass hook, after the shadow map: the uniforms of this frame and, when it is on and water is in view, the reflection.
 * The mirror is redrawn every second frame (`mirrorFrame`: the frames our shadow pass draws its lighter, near map, so the two
 * alternate; 2026-12-15, the user: Better water still cost ~2.3 ms at the Flaris bridge); in between the water reads the last mirror
 * (its texture matrix maps world points, so a frame-old mirror still lines up; under the ripples a frame's lag does not show).
 */
export function waterPass(ctx: PassContext, mirrorFrame = true): void {
  const o = oursGraphics().effective();
  waterUniforms.uOursWater.value = o.betterWater ? 1 : 0;
  waterUniforms.uOursTime.value = (performance.now() / 1000) % 3600;
  // the shore's depth: copied from the frame right before the water draws (oursWaterBefore)
  const cam = ctx.camera.camera;
  waterUniforms.uOursWaterNearFar.value.set(cam.near, cam.far);
  const level = o.betterWater ? o.waterReflect : 0;
  let drawn = false;
  let kept = false;
  const t = terrainScenes();
  if (o.betterWater && t) {
    const { pick, near } = reflection.pickWater(ctx, t.waterScene, t.field);
    sinceNear = near ? 0 : sinceNear + 1;
    reflection.area = pick?.area ?? 0;
    occGl = ctx.device.renderer.getContext() as WebGL2RenderingContext;
    readOcclusion(occGl);
    const ask = level > 0 && pick && pick.area >= MIN_AREA ? pick : null;
    setOccluder(t.waterScene, ask?.quads ?? null, ask?.h ?? 0);
    reflection.hidden = ask !== null && !waterSeen(ask.h);
    if (ask && !reflection.hidden) {
      const keep = !mirrorFrame && lastMirrored && reflection.target !== null && Math.abs(reflection.height - ask.h) < SAME_H;
      if (keep) {
        drawn = true;
        kept = true;
      } else {
        drawn = reflection.renderAt(ctx, ask.h, level, waterUniforms.uOursReflMatrix.value, 0.02, ask.quads);
      }
    }
  } else {
    sinceNear = 1e9;
    reflection.ran = false;
    occluder.visible = false;
  }
  if (!drawn || kept) {
    reflection.ran = false;
    reflection.calls = 0;
  }
  lastMirrored = drawn;
  sinceMirrored = drawn ? 0 : sinceMirrored + 1;
  if (level <= 0 || sinceMirrored > RELEASE_FRAMES) reflection.release();
  waterUniforms.uOursReflOn.value = drawn ? 1 : 0;
  waterUniforms.uOursReflH.value = reflection.height;
  waterUniforms.uOursRefl.value = drawn ? (reflection.target?.texture ?? null) : null;
}

// ---- the shore's depth: a copy of the frame's own depth (2026-12-15, the user: Better water still cost ~2.3 ms at the Flaris bridge)
//
// The water's shore and thickness need the depth of what lies under it. That came from our half-resolution depth pass (viewDepth.ts):
// the opaque world and the ground drawn once more (~200 draw calls; in Firefox a draw call costs much more CPU than in Chromium). The
// frame already holds that depth when the water is drawn (upstream's water pass comes after the opaque ones): one blit copies it into a
// depth texture of ours at full resolution, every frame water is near. viewDepth still runs for ambient occlusion, glow, soft effects
// and the cloud sea.

let shoreTarget: WebGLRenderTarget | null = null;

function shoreRelease(): void {
  shoreTarget?.depthTexture?.dispose();
  shoreTarget?.dispose();
  shoreTarget = null;
}

/** `WorldScene`'s water pass, before upstream's water: copies the frame's depth for the shore (or does nothing). */
export function oursWaterBefore(ctx: PassContext): void {
  setWarmFrameTarget(ctx.device.renderer.getRenderTarget()); // the shader warm-up compiles against it (warmup.ts)
  const o = oursGraphics().effective();
  if (!o.betterWater || !waterNearLately()) {
    shoreRelease();
    waterUniforms.uOursWaterDepthOn.value = 0;
    waterUniforms.uOursWaterDepth.value = null;
    return;
  }
  const r = ctx.device.renderer;
  const frame = r.getRenderTarget();
  if (!frame) return;
  const w = frame.width;
  const h = frame.height;
  if (shoreTarget?.width !== w || shoreTarget.height !== h) {
    shoreRelease();
    const depth = new DepthTexture(w, h, UnsignedIntType);
    depth.minFilter = NearestFilter;
    depth.magFilter = NearestFilter;
    shoreTarget = new WebGLRenderTarget(w, h, {
      format: RedFormat,
      type: UnsignedByteType,
      depthBuffer: true,
      depthTexture: depth,
      generateMipmaps: false,
    });
    r.setRenderTarget(shoreTarget); // three makes its framebuffer
  }
  const gl = r.getContext() as WebGL2RenderingContext;
  const props = r.properties.get(frame) as { __webglMultisampledFramebuffer?: WebGLFramebuffer; __webglFramebuffer?: WebGLFramebuffer };
  const dstProps = r.properties.get(shoreTarget) as { __webglFramebuffer?: WebGLFramebuffer };
  const src = frame.samples > 0 ? props.__webglMultisampledFramebuffer : props.__webglFramebuffer;
  const dst = dstProps.__webglFramebuffer;
  if (!src || !dst) {
    r.setRenderTarget(frame);
    return;
  }
  r.state.bindFramebuffer(gl.READ_FRAMEBUFFER, src);
  r.state.bindFramebuffer(gl.DRAW_FRAMEBUFFER, dst);
  gl.blitFramebuffer(0, 0, w, h, 0, 0, w, h, gl.DEPTH_BUFFER_BIT, gl.NEAREST);
  r.setRenderTarget(frame); // three binds the frame again (its cache saw the draw binding change)
  waterUniforms.uOursWaterDepthOn.value = 1;
  waterUniforms.uOursWaterDepth.value = shoreTarget.depthTexture;
  waterUniforms.uOursWaterScale.value.set(1, 1);
}

/** Probe. */
export function waterDebug(): {
  on: boolean;
  reflected: boolean;
  height: number;
  calls: number;
  size: number[];
  area: number;
  crop: number[] | null;
  near: boolean;
  hidden: boolean;
} {
  const c = reflection.crop;
  return {
    on: waterUniforms.uOursWater.value > 0,
    reflected: reflection.ran,
    height: Math.round(reflection.height * 100) / 100,
    calls: reflection.calls,
    size: reflection.target ? [reflection.target.width, reflection.target.height] : [0, 0],
    area: Math.round(reflection.area * 1000) / 1000,
    crop: c ? [c.x0, c.y0, c.x1, c.y1].map((x) => Math.round(x * 100) / 100) : null,
    near: waterNearLately(),
    hidden: reflection.hidden,
  };
}
