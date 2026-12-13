// Ours, not upstream's: effects give off light (the user, 2026-12-14 at the Buff Pang: "how cool would it be if skills emit real
// light?"; and the +3 armour glow and the weapon's element glow).
//
// Every live effect of upstream's effect system is a light in our light grid (pointLights.ts) for as long as it lives: buffs and
// skills, hits, the set-item auras of +3..+10 armour (they hang on the shoulders and hands) and the element fire along an enchanted
// blade (short effects created every few ticks: their lights merge into one that flickers with them). Its colour is the average of
// the effect's own textures (bright, opaque texels count most), read once per texture on the GPU and cached; it fades in and out
// with the effect. By day too. Not yet: the electric beams of ELEC weapons (drawn apart from the effects, `PartsFx`).
//
// The effect system registers itself in ours/agent/sfx.ts (one `ours:` line in its constructor); its instances are read, never
// changed.

import {
  GLSL3,
  Mesh,
  NearestFilter,
  OrthographicCamera,
  PlaneGeometry,
  RawShaderMaterial,
  RGBAFormat,
  Scene,
  type Texture,
  UnsignedByteType,
  type Vector3,
  type WebGLRenderer,
  WebGLRenderTarget,
} from 'three';
import { sfxSystem } from '../agent/sfx';
import type { FrameLight } from './pointLights';
import { oursGraphics } from './store';

/** Metres an effect's light reaches. */
const RADIUS = 4.5;
/** Effects farther than this from the camera give no light. */
const RANGE = 40;
/** Effect lights at most. */
const MAX = 96;
/** Effects closer than this (metres) merge into one light. */
const MERGE = 1.2;
/** The light sits this far above the effect's position (most effects stand on the ground at a mover's feet). */
const LIFT = 0.5;
/** New textures averaged per frame at most (each a tiny draw and a read-back). */
const READS_PER_FRAME = 2;

/** The slider step 0..10 to the light's strength (step 5 = 0.75). */
export function effectStrength(level: number): number {
  return 0.15 * Math.min(10, Math.max(0, Math.round(level)));
}

// ---- the colour of a texture: 8 x 8 samples drawn into a tiny target and read back once
const SAMPLE = 8;
let sampler: {
  scene: Scene;
  cam: OrthographicCamera;
  mat: RawShaderMaterial;
  rt: WebGLRenderTarget;
  px: Uint8Array;
} | null = null;

function averageColour(r: WebGLRenderer, tex: Texture): [number, number, number] | null {
  if (!sampler) {
    const mat = new RawShaderMaterial({
      glslVersion: GLSL3,
      vertexShader: `precision highp float;
in vec3 position;
void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }`,
      fragmentShader: `precision highp float;
uniform sampler2D uTex;
layout(location = 0) out highp vec4 o;
void main() { o = texture(uTex, gl_FragCoord.xy / ${SAMPLE.toFixed(1)}); }`,
      uniforms: { uTex: { value: null } },
      depthTest: false,
      depthWrite: false,
    });
    const scene = new Scene();
    const quad = new Mesh(new PlaneGeometry(2, 2), mat);
    quad.frustumCulled = false;
    scene.add(quad);
    sampler = {
      scene,
      cam: new OrthographicCamera(-1, 1, 1, -1, 0, 1),
      mat,
      rt: new WebGLRenderTarget(SAMPLE, SAMPLE, {
        format: RGBAFormat,
        type: UnsignedByteType,
        minFilter: NearestFilter,
        magFilter: NearestFilter,
        depthBuffer: false,
        generateMipmaps: false,
      }),
      px: new Uint8Array(SAMPLE * SAMPLE * 4),
    };
  }
  const u = sampler.mat.uniforms['uTex'];
  if (u) u.value = tex;
  const prev = r.getRenderTarget();
  r.setRenderTarget(sampler.rt);
  r.render(sampler.scene, sampler.cam);
  r.readRenderTargetPixels(sampler.rt, 0, 0, SAMPLE, SAMPLE, sampler.px);
  r.setRenderTarget(prev);
  let sr = 0;
  let sg = 0;
  let sb = 0;
  let sw = 0;
  const px = sampler.px;
  for (let i = 0; i < px.length; i += 4) {
    const cr = (px[i] ?? 0) / 255;
    const cg = (px[i + 1] ?? 0) / 255;
    const cb = (px[i + 2] ?? 0) / 255;
    const a = (px[i + 3] ?? 0) / 255;
    const w = a * Math.max(cr, cg, cb); // bright, opaque texels are the light
    sr += cr * w;
    sg += cg * w;
    sb += cb * w;
    sw += w;
  }
  if (sw < 0.05) return null; // a dark or empty texture gives no light
  const m = Math.max(sr, sg, sb);
  return [sr / m, sg / m, sb / m];
}

/** Per texture path: its light colour (null = none), once known. */
const colours = new Map<string, [number, number, number] | null>();

// ---- the effect instances (upstream's `SfxInstance`, read only)
interface InstanceLike {
  readonly handle: number;
  readonly dead: boolean;
  readonly positioned: boolean;
  readonly cls: string;
  readonly pos: readonly [number, number, number];
  readonly proto: {
    readonly parts: readonly { readonly texturePaths: readonly string[] }[];
  } | null;
}
interface SystemLike {
  readonly instances: readonly InstanceLike[];
  readonly deps: {
    readonly textures: { idOf(path: string): number; textureOf(id: number): Texture | null };
  };
}

/** The colour of an effect: its parts' texture colours averaged; null while unknown or dark. */
function colourOf(
  sys: SystemLike,
  inst: InstanceLike,
  r: WebGLRenderer,
  budget: { n: number },
): [number, number, number] | null {
  const parts = inst.proto?.parts;
  if (!parts) return null;
  let cr = 0;
  let cg = 0;
  let cb = 0;
  let n = 0;
  for (const p of parts) {
    const path = p.texturePaths[0];
    if (!path) continue;
    let c = colours.get(path);
    if (c === undefined) {
      if (budget.n <= 0) continue;
      const tex = sys.deps.textures.textureOf(sys.deps.textures.idOf(path));
      if (!tex) continue; // still loading: ask again
      budget.n--;
      c = averageColour(r, tex);
      colours.set(path, c);
    }
    if (!c) continue;
    cr += c[0];
    cg += c[1];
    cb += c[2];
    n++;
  }
  if (n === 0) return null;
  const m = Math.max(cr, cg, cb);
  return [cr / m, cg / m, cb / m];
}

/** One effect light between frames (it fades in and out). */
interface Tracked {
  x: number;
  y: number;
  z: number;
  colour: [number, number, number];
  v: number;
  alive: boolean;
}
const tracked = new Map<number, Tracked>();
let last = performance.now();
let renderer: WebGLRenderer | null = null;

/** From our shadow pass hook: the renderer the colours are read with. */
export function setEffectRenderer(r: WebGLRenderer): void {
  renderer = r;
}

const out: FrameLight[] = [];

/** From pointLights.ts, every frame while "Effect light" is on: this frame's effect lights, merged. */
export function effectLights(camera: Vector3): FrameLight[] {
  out.length = 0;
  const sys = sfxSystem() as SystemLike | null;
  const now = performance.now();
  const dt = Math.min(0.1, (now - last) / 1000);
  last = now;
  if (!sys || !renderer) return out;
  const budget = { n: READS_PER_FRAME };
  for (const t of tracked.values()) t.alive = false;
  for (const inst of sys.instances) {
    if (inst.dead || !inst.positioned || inst.cls === 'ui') continue;
    // LH -> THREE: z mirrored
    const x = inst.pos[0];
    const y = inst.pos[1] + LIFT;
    const z = -inst.pos[2];
    if (Math.abs(x - camera.x) > RANGE || Math.abs(z - camera.z) > RANGE) continue;
    let t = tracked.get(inst.handle);
    if (!t) {
      const colour = colourOf(sys, inst, renderer, budget);
      if (!colour) continue;
      t = { x, y, z, colour, v: 0, alive: true };
      tracked.set(inst.handle, t);
    }
    t.x = x;
    t.y = y;
    t.z = z;
    t.alive = true;
  }
  // fade in over ~0.15 s, out over ~0.3 s (a short-lived effect still lights a little)
  const kin = 1 - Math.exp(-dt / 0.05);
  const kout = 1 - Math.exp(-dt / 0.1);
  const s = effectStrength(oursGraphics().effective().effectLevel);
  const merged: { x: number; y: number; z: number; r: number; g: number; b: number; w: number }[] =
    [];
  for (const [h, t] of tracked) {
    t.v += ((t.alive ? 1 : 0) - t.v) * (t.alive ? kin : kout);
    if (!t.alive && t.v < 0.02) {
      tracked.delete(h);
      continue;
    }
    const w = t.v;
    const m = merged.find(
      (c) => Math.hypot(c.x / c.w - t.x, c.y / c.w - t.y, c.z / c.w - t.z) < MERGE,
    );
    if (m) {
      m.x += t.x * w;
      m.y += t.y * w;
      m.z += t.z * w;
      m.r += t.colour[0] * w;
      m.g += t.colour[1] * w;
      m.b += t.colour[2] * w;
      m.w += w;
    } else
      merged.push({
        x: t.x * w,
        y: t.y * w,
        z: t.z * w,
        r: t.colour[0] * w,
        g: t.colour[1] * w,
        b: t.colour[2] * w,
        w,
      });
  }
  for (const m of merged) {
    if (m.w <= 0) continue;
    // a cluster is as bright as its strongest share (up to 1.6 x one light), coloured by the mix
    const k = Math.min(1.6, m.w);
    const peak = Math.max(m.r, m.g, m.b) || 1;
    out.push({
      x: m.x / m.w,
      y: m.y / m.w,
      z: m.z / m.w,
      radius: RADIUS,
      r: (m.r / peak) * s * k,
      g: (m.g / peak) * s * k,
      b: (m.b / peak) * s * k,
    });
  }
  out.sort(
    (a, b) =>
      Math.hypot(a.x - camera.x, a.z - camera.z) - Math.hypot(b.x - camera.x, b.z - camera.z),
  );
  out.length = Math.min(out.length, MAX);
  return out;
}

/** Probe. */
export function effectLightDebug(): { tracked: number; colours: number; lights: number } {
  return { tracked: tracked.size, colours: colours.size, lights: out.length };
}
