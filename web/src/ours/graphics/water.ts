// Ours, not upstream's: better water (W1) and water reflections (W2) (the user, 2026-12-14, the pond under the Flaris bridge: "the
// water looks outdated and nothings really reflected"; Documents/Flyff/notes/phase4b-graphics.md, "Water and reflections").
//
// Upstream's water is the original's: flat quads at each patch's water height, an animated texture, unlit, alpha 0.52.
//
//   W1 "Better water"   his animated texture stays the base, lit by the hour (dark at night like everything else); moving ripples
//                       (a few travelling waves); the sky reflected by a fresnel term (more at grazing angles); the sun's or moon's
//                       glint; the night lights and effect lights on the surface (our light grid); a soft shore and a deeper
//                       colour from the water's thickness (our half-res depth holds the ground under the water: viewDepth.ts).
//   W2 "Reflections"    a planar reflection: the ground and the opaque world drawn once more from a camera mirrored at the water
//                       height of the nearest visible water, into a quarter (1) or half (2) resolution target, read by W1 through
//                       its ripples. Only on frames with water in view within REFLECT_RANGE; nothing drawn or kept otherwise.
//                       The method of three.js' `Reflector` (a real camera below the water looking up, an oblique near plane at
//                       the water so nothing below it is drawn).
//
// Hooks (each one marked `ours:` line): `createWaterMaterial` (render/terrain/water.ts) hands its material to `oursWater`, which
// patches the river sets (not the cloud sea) before the first compile; `WorldScene` registers its terrain (terrainRef.ts).
// Off: the shader takes upstream's exact path.

import {
  Box3,
  Color,
  Sphere,
  Frustum,
  LinearFilter,
  Matrix4,
  type Mesh,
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
} from 'three';
import { LAYER } from '../../render/layers';
import type { PassContext } from '../../render/passes';
import { POINT_LIGHT_GLSL, pointUniforms } from './pointLights';
import { oursGraphics } from './store';
import { viewDepth } from './viewDepth';
import { terrainScenes } from './terrainRef';

/** Water farther than this (metres) is not reflected (and does not trigger the reflection pass). */
const REFLECT_RANGE = 120;

// ---- the shader patch
export const waterUniforms = {
  uOursWater: { value: 0 },
  uOursTime: { value: 0 },
  uOursReflOn: { value: 0 },
  uOursRefl: { value: null as Texture | null },
  uOursReflMatrix: { value: new Matrix4() },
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
  if (uOursReflOn > 0.5) {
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

/** A planar reflection at a height (the water's, or the puddles' in weather/puddleReflect.ts). */
export class Reflection {
  target: WebGLRenderTarget | null = null;
  readonly cam = new PerspectiveCamera();
  height = 0;
  calls = 0;
  ran = false;
  private readonly frustum = new Frustum();
  private readonly tmpM = new Matrix4();
  private readonly camPos = new Vector3();
  private readonly look = new Vector3();
  private readonly up = new Vector3();
  private readonly plane = new Plane();
  private readonly clip = new Vector4();
  private readonly q = new Vector4();
  private readonly clearScratch = new Color();
  private readonly sphere = new Sphere();
  private readonly box = new Box3();

  release(): void {
    this.target?.dispose();
    this.target = null;
  }

  /** The height of the nearest water in view within REFLECT_RANGE, or null. */
  private waterHeight(ctx: PassContext, water: Scene): number | null {
    const cam = ctx.camera.camera;
    this.frustum.setFromProjectionMatrix(
      this.tmpM.multiplyMatrices(cam.projectionMatrix, cam.matrixWorldInverse),
    );
    cam.getWorldPosition(this.camPos);
    let best: number | null = null;
    let bestD = Infinity;
    for (const o of water.children) {
      if ((o as Partial<Mesh>).isMesh !== true) continue;
      const m = o as Mesh;
      if (!m.visible || m.userData['waterSet'] === undefined) continue;
      const g = m.geometry;
      if (!g.boundingSphere) g.computeBoundingSphere();
      if (!g.boundingBox) g.computeBoundingBox();
      if (!g.boundingSphere || !g.boundingBox) continue;
      // the bounds are the mesh's own: into the world
      const s = this.sphere.copy(g.boundingSphere).applyMatrix4(m.matrixWorld);
      const d = s.center.distanceTo(this.camPos) - s.radius;
      if (d > REFLECT_RANGE || d >= bestD) continue;
      if (!this.frustum.intersectsSphere(s)) continue;
      bestD = d;
      best = this.box.copy(g.boundingBox).applyMatrix4(m.matrixWorld).max.y;
    }
    return best;
  }

  render(ctx: PassContext, level: number): boolean {
    const t = terrainScenes();
    this.ran = false;
    if (!t || level <= 0) return false;
    const h = this.waterHeight(ctx, t.waterScene);
    if (h === null) return false;
    return this.renderAt(ctx, h, level, waterUniforms.uOursReflMatrix.value);
  }

  /**
   * The world mirrored at y = h into the target (quarter resolution at level 1, half at 2); `matrix` gets world -> reflection uv.
   * Nothing lower than `h + clip` is drawn (the puddles leave out the ground's small bumps around them).
   */
  renderAt(ctx: PassContext, h: number, level: number, matrix: Matrix4, clip = 0.02): boolean {
    const t = terrainScenes();
    this.ran = false;
    if (!t || level <= 0) return false;
    const cam = ctx.camera.camera;
    cam.getWorldPosition(this.camPos);
    if (this.camPos.y < h) return false;
    this.height = h;
    const div = level >= 2 ? 2 : 4;
    const w = Math.max(1, Math.ceil(ctx.device.bufferWidth / div));
    const hh = Math.max(1, Math.ceil(ctx.device.bufferHeight / div));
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
    // the texture matrix the water reads with (world -> reflection uv)
    matrix
      .copy(BIAS)
      .multiply(v.projectionMatrix)
      .multiply(v.matrixWorldInverse);
    // the oblique near plane at the water (Lengyel): nothing below the water is drawn into the reflection
    this.plane.set(new Vector3(0, 1, 0), -h - clip);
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
    // draw: the ground, then the opaque world (the sky shows where nothing was drawn: alpha 0)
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
    r.render(t.scene, v);
    ctx.device.renderTo(this.target, ctx.scene, v, [LAYER.opaque]);
    this.calls = ctx.device.callsSoFar - before;
    this.ran = true;
    return true;
  }
}

const reflection = new Reflection();

/** From our shadow pass hook, after the shadow map: the uniforms of this frame and, when it is on and water is in view, the reflection. */
export function waterPass(ctx: PassContext): void {
  const o = oursGraphics().effective();
  waterUniforms.uOursWater.value = o.betterWater ? 1 : 0;
  waterUniforms.uOursTime.value = (performance.now() / 1000) % 3600;
  // the shore needs the ground's depth (drawn while better water is on: viewPasses.ts)
  const depth = o.betterWater ? viewDepth.target : null;
  waterUniforms.uOursWaterDepthOn.value = depth ? 1 : 0;
  waterUniforms.uOursWaterDepth.value = depth?.depthTexture ?? null;
  const cam = ctx.camera.camera;
  waterUniforms.uOursWaterNearFar.value.set(cam.near, cam.far);
  waterUniforms.uOursWaterScale.value.set(
    viewDepth.size.x / Math.max(1, ctx.device.bufferWidth),
    viewDepth.size.y / Math.max(1, ctx.device.bufferHeight),
  );
  const level = o.betterWater ? o.waterReflect : 0;
  if (level <= 0) reflection.release();
  const drawn = reflection.render(ctx, level);
  waterUniforms.uOursReflOn.value = drawn ? 1 : 0;
  waterUniforms.uOursRefl.value = drawn ? (reflection.target?.texture ?? null) : null;
}

/** Probe. */
export function waterDebug(): {
  on: boolean;
  reflected: boolean;
  height: number;
  calls: number;
  size: number[];
} {
  return {
    on: waterUniforms.uOursWater.value > 0,
    reflected: reflection.ran,
    height: Math.round(reflection.height * 100) / 100,
    calls: reflection.calls,
    size: reflection.target ? [reflection.target.width, reflection.target.height] : [0, 0],
  };
}
