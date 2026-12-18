// Ours, not upstream's: effects give off light (the user, 2026-12-14 at the Buff Pang: "how cool would it be if skills emit real
// light?"; and the +3 armour glow and the weapon's element glow).
//
// What the effects DRAW this frame is the light: upstream's effect system fills its draw list (`DrawList`: every quad's world position,
// opacity and texture, in draw order) before the passes run; we read it and group the quads into lights by position and colour.
// So the light sits where the effect shows (a set-item aura on the shoulders, not at the feet where its instance stands) and has
// the colour that shows (an aura's file has orange parts that never appear in its loop; its visible part is blue). Covered: buffs
// and skills, hits, the set-item auras of +3..+10 armour, the element fire along an enchanted blade (many short quads: one light
// that flickers with them). A texture's colour is the average of its bright, opaque texels, read once on the GPU and cached.
// Static world effects (fountain spray, decor) give no light (their textures are skipped; torches later, by a table), nor does
// the click-to-move mark, nor the rain's splash rings (weather, not light: with puddles each one glinted like a lamp). By day too. The electric beams of ELEC weapons are drawn apart (`PartsFx`, one quad list per texture):
// their quads join the same clusters, so a lightning blade lights its surroundings in its own colour and flickers with the beams.
//
// The effect system and PartsFx register themselves in ours/agent/sfx.ts (one `ours:` line each); their draw lists and instances
// are read, never changed.

import { XI_GEN_RAINCIRCLE01 } from '../../gen/defs/obj';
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
import { partsFx, sfxSystem } from '../agent/sfx';
import { QUAD_STRIDE as QUAD_FLOATS } from '../../render/sfx/DrawList';
import { BEAM_QUAD_FLOATS } from '../../render/sfx/PartsFx';
import type { FrameLight } from './pointLights';
import { oursGraphics } from './store';

/** Metres an effect's light reaches. */
const RADIUS = 4.5;
/** Effects farther than this from the camera give no light. */
const RANGE = 40;
/** The last metres before RANGE over which an effect's light fades out. */
const FADE = 10;
/** Effect lights at most. */
const MAX = 96;
/** Lights within GROUP metres of each other (one mover's effects) share GROUP_BUDGET (in units of one full light). */
const GROUP = 2.5;
const GROUP_BUDGET = 2;
/** Quads closer than this (metres) of about the same colour make one light. */
const MERGE = 1.2;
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
} | null = null;

function averageColour(
  r: WebGLRenderer,
  tex: Texture,
  key: string,
  done: (light: TexLight | null) => void,
): void {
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
    };
  }
  const u = sampler.mat.uniforms['uTex'];
  if (u) u.value = tex;
  const prev = r.getRenderTarget();
  r.setRenderTarget(sampler.rt);
  r.render(sampler.scene, sampler.cam);
  // read back without waiting (review batch 3: a plain readPixels in the shadow pass stalled the frame on the GPU at the first sight
  // of each effect, a hitch as combat starts): copied into a pixel buffer now, fetched once the GPU is past it, a frame or two later.
  // The target can be drawn again at once (the copy is already queued)
  pending.add(key);
  r.readRenderTargetPixelsAsync(
    sampler.rt,
    0,
    0,
    SAMPLE,
    SAMPLE,
    new Uint8Array(SAMPLE * SAMPLE * 4),
  )
    .then((px) => {
      done(colourOf(px as Uint8Array));
    })
    .catch(() => {
      // a failed read (a lost context, a fence that failed) is tried again on a later sight, up to 3 times (review batch 3, second pass:
      // one failure took that effect's light for the session)
      const n = (failed.get(key) ?? 0) + 1;
      failed.set(key, n);
      if (n >= 3) done(null);
    })
    .finally(() => pending.delete(key));
  r.setRenderTarget(prev);
}

/** Effect textures whose colour is being read back (`t:<id>` / `b:<path>`). */
const pending = new Set<string>();
/** Failed reads per key: retried until 3. */
const failed = new Map<string, number>();

function colourOf(px: Uint8Array): TexLight | null {
  let sr = 0;
  let sg = 0;
  let sb = 0;
  let sw = 0;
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
  // the weight: how much bright, opaque area the texture has (a thin ring weighs less than a full glow)
  return { c: [sr / m, sg / m, sb / m], w: Math.min(1, sw / (SAMPLE * SAMPLE * 0.25)) };
}

/** A texture's light: its colour (max channel 1) and weight 0..1. */
interface TexLight {
  readonly c: readonly [number, number, number];
  readonly w: number;
}

/** Per texture id of the effect system: its light (null = none), once read. */
const texLights = new Map<number, TexLight | null>();
/** Per beam texture path (PartsFx): its light (null = none), once read. */
const beamLights = new Map<string, TexLight | null>();

// ---- what upstream's effect system holds (read only)
interface InstanceLike {
  readonly dead: boolean;
  readonly xi: number;
  readonly cls: string;
  readonly isStatic: boolean;
  readonly pos: readonly [number, number, number];
  readonly proto: {
    readonly parts: readonly { readonly texturePaths: readonly string[] }[];
  } | null;
}
interface QuadRunLike {
  readonly kind: 'quads';
  readonly tex: number;
  readonly start: number;
  readonly count: number;
}
interface SystemLike {
  readonly instances: readonly InstanceLike[];
  readonly list: {
    readonly items: readonly ({ readonly kind: string } | QuadRunLike)[];
    readonly quadData: Float32Array;
  };
  readonly deps: {
    readonly textures: { idOf(path: string): number; textureOf(id: number): Texture | null };
  };
}

/** What `PartsFx` holds (read only): the lightning quads staged this frame, per texture path. */
interface PartsLike {
  readonly groups: ReadonlyMap<
    string,
    { readonly path: string; readonly data: Float32Array; readonly quads: number }
  >;
  readonly deps: { textureOf(path: string): Texture | null };
}

/** Effects that are weather, not light: the rain's splash rings (render/sky/Weather.ts). */
const NO_LIGHT_XI = new Set<number>([XI_GEN_RAINCIRCLE01]);
/** Their textures, kept once seen (a splash lives a moment: the refresh may find none alive). */
const weatherTex = new Set<number>();

/**
 * Texture ids of static world effects, the click-to-move mark and weather effects (refreshed now and then): they give no light. The
 * quads are told apart by texture only, so a skill effect sharing a texture with a resident map effect (worldSfx.ts) gives no light
 * either while that land is loaded (review batch 7, BUGS.md B62: a known limit).
 */
let skipTex = new Set<number>();
let skipAge = Infinity;

function refreshSkip(sys: SystemLike): void {
  const next = new Set<number>(weatherTex);
  for (const inst of sys.instances) {
    if (inst.dead || !(inst.isStatic || inst.cls === 'ui' || NO_LIGHT_XI.has(inst.xi))) continue;
    for (const p of inst.proto?.parts ?? [])
      for (const path of p.texturePaths) {
        const id = sys.deps.textures.idOf(path);
        next.add(id);
        if (NO_LIGHT_XI.has(inst.xi)) weatherTex.add(id);
      }
  }
  skipTex = next;
  skipAge = 0;
}

let renderer: WebGLRenderer | null = null;

/** From our shadow pass hook: the renderer the colours are read with. */
export function setEffectRenderer(r: WebGLRenderer): void {
  renderer = r;
}

const out: FrameLight[] = [];

/** Two light colours alike (normalised rgb within a small angle). */
function sameColour(
  r: number,
  g: number,
  b: number,
  c: readonly [number, number, number],
): boolean {
  const la = Math.hypot(r, g, b) || 1;
  const lb = Math.hypot(c[0], c[1], c[2]) || 1;
  return (r * c[0] + g * c[1] + b * c[2]) / (la * lb) > 0.97;
}

interface Cluster {
  x: number;
  y: number;
  z: number;
  r: number;
  g: number;
  b: number;
  w: number;
}
const clusters: Cluster[] = [];
let quadsSeen = 0;
let beamsSeen = 0;

/** One drawn quad at (x, y, z) of weight `w` and colour `c` joins the cluster near it of the same colour, or starts one. */
function addQuad(
  x: number,
  y: number,
  z: number,
  w: number,
  c3: readonly [number, number, number],
): void {
  quadsSeen++;
  const c = clusters.find(
    (k) =>
      Math.hypot(k.x / k.w - x, k.y / k.w - y, k.z / k.w - z) < MERGE &&
      sameColour(k.r, k.g, k.b, c3),
  );
  if (c) {
    c.x += x * w;
    c.y += y * w;
    c.z += z * w;
    c.r += c3[0] * w;
    c.g += c3[1] * w;
    c.b += c3[2] * w;
    c.w += w;
  } else
    clusters.push({ x: x * w, y: y * w, z: z * w, r: c3[0] * w, g: c3[1] * w, b: c3[2] * w, w });
}

/** From pointLights.ts, every frame while "Effect light" is on: this frame's effect lights. */
export function effectLights(camera: Vector3): FrameLight[] {
  out.length = 0;
  clusters.length = 0;
  quadsSeen = 0;
  beamsSeen = 0;
  const sys = sfxSystem() as SystemLike | null;
  if (!sys || !renderer) return out;
  if (++skipAge > 30) refreshSkip(sys);
  let reads = READS_PER_FRAME;
  const q = sys.list.quadData;
  for (const item of sys.list.items) {
    if (item.kind !== 'quads') continue;
    const run = item as QuadRunLike;
    if (skipTex.has(run.tex)) continue;
    const tl = texLights.get(run.tex);
    if (tl === undefined) {
      // not read yet: start the read (its light joins once it is back)
      const key = `t:${String(run.tex)}`;
      if (reads <= 0 || pending.has(key)) continue;
      const tex = sys.deps.textures.textureOf(run.tex);
      if (!tex) continue;
      reads--;
      const id = run.tex;
      averageColour(renderer, tex, key, (l) => texLights.set(id, l));
      continue;
    }
    if (!tl) continue;
    for (let i = run.start; i < run.start + run.count; i++) {
      const base = i * QUAD_FLOATS;
      const a = q[base + 9] ?? 0;
      if (a < 0.03) continue;
      // THREE space already (the draw list mirrors z)
      const x = q[base + 6] ?? 0;
      const y = q[base + 7] ?? 0;
      const z = q[base + 8] ?? 0;
      if (Math.abs(x - camera.x) > RANGE || Math.abs(z - camera.z) > RANGE) continue;
      addQuad(x, y, z, a * tl.w, tl.c);
    }
  }
  // the lightning of ELEC weapons (PartsFx): white-tinted additive quads, full strength; their centre is the light
  const parts = partsFx() as PartsLike | null;
  for (const g of parts?.groups.values() ?? []) {
    if (g.quads === 0) continue;
    const tl = beamLights.get(g.path);
    if (tl === undefined) {
      const key = `b:${g.path}`;
      if (reads <= 0 || pending.has(key)) continue;
      const tex = parts?.deps.textureOf(g.path);
      if (!tex) continue;
      reads--;
      const path = g.path;
      averageColour(renderer, tex, key, (l) => beamLights.set(path, l));
      continue;
    }
    if (!tl) continue;
    for (let i = 0; i < g.quads; i++) {
      const o = i * BEAM_QUAD_FLOATS;
      let x = 0;
      let y = 0;
      let z = 0;
      for (let v = 0; v < 4; v++) {
        x += g.data[o + v * 5] ?? 0;
        y += g.data[o + v * 5 + 1] ?? 0;
        z += g.data[o + v * 5 + 2] ?? 0;
      }
      x /= 4;
      y /= 4;
      z /= 4;
      if (Math.abs(x - camera.x) > RANGE || Math.abs(z - camera.z) > RANGE) continue;
      addQuad(x, y, z, tl.w, tl.c);
      beamsSeen++;
    }
  }
  const s = effectStrength(oursGraphics().effective().effectLevel);
  // a few faint quads light a little, many bright ones up to 1.6 x one light
  const ks = clusters.map((c) => (c.w < 0.05 ? 0 : 1.6 * (1 - Math.exp(-c.w / 2))));
  clusters.forEach((c, i) => {
    let k = ks[i] ?? 0;
    if (k <= 0) return;
    // the lights around one mover share a budget: +10 gear (auras on both shoulders and hands, a burning blade) is richer, not a
    // white-out under the character
    const cx = c.x / c.w;
    const cy = c.y / c.w;
    const cz = c.z / c.w;
    let near = 0;
    clusters.forEach((o, j) => {
      if (Math.hypot(o.x / o.w - cx, o.y / o.w - cy, o.z / o.w - cz) < GROUP) near += ks[j] ?? 0;
    });
    if (near > GROUP_BUDGET) k *= GROUP_BUDGET / near;
    // gone smoothly by RANGE metres from the camera, in a circle (review batch 3: a square box with a hard cut; the box test above
    // stays as the cheap first cull)
    const u = Math.min(
      1,
      Math.max(0, (Math.hypot(cx - camera.x, cz - camera.z) - (RANGE - FADE)) / FADE),
    );
    k *= 1 - u * u * (3 - 2 * u);
    if (k <= 0) return;
    const peak = Math.max(c.r, c.g, c.b) || 1;
    out.push({
      x: cx,
      y: cy,
      z: cz,
      radius: RADIUS,
      r: (c.r / peak) * s * k,
      g: (c.g / peak) * s * k,
      b: (c.b / peak) * s * k,
    });
  });
  const d2 = (l: FrameLight): number => (l.x - camera.x) ** 2 + (l.z - camera.z) ** 2;
  if (out.length > MAX) out.sort((a, b) => d2(a) - d2(b)); // only when some must go (pointLights takes them in any order)
  out.length = Math.min(out.length, MAX);
  return out;
}

/** Probe: the tracked lights, and the colour of every texture read so far. */
export function effectLightDebug(): {
  tracked: number;
  beams: number;
  lights: number;
  list: number[][];
  colours: Record<string, number[] | null>;
  instances: string[];
} {
  const r = (v: number): number => Math.round(v * 100) / 100;
  return {
    tracked: quadsSeen,
    beams: beamsSeen,
    lights: out.length,
    // x y z (THREE) and r g b of the nearest lights
    list: out.slice(0, 8).map((l) => [l.x, l.y, l.z, l.r, l.g, l.b].map(r)),
    instances: ((sfxSystem() as SystemLike | null)?.instances ?? []).slice(0, 40).map((i) => {
      const x = i as InstanceLike & { xi?: number; aura?: unknown; positioned?: boolean };
      const tex = (i.proto?.parts ?? [])
        .map((p) => (p.texturePaths[0] ?? '').split('/').pop())
        .join('|');
      return `${String(x.xi)} ${i.cls}${x.positioned === false ? ' unpos' : ''}${i.isStatic ? ' static' : ''}${x.aura ? ' aura' : ''} ${i.pos.map((v) => Math.round(v)).join(',')} ${tex}`;
    }),
    colours: Object.fromEntries<number[] | null>([
      ...[...texLights].map(([k, v]): [string, number[] | null] => [
        String(k),
        v ? [...v.c.map(r), r(v.w)] : null,
      ]),
      ...[...beamLights].map(([k, v]): [string, number[] | null] => [
        `beam:${k.split('/').pop() ?? k}`,
        v ? [...v.c.map(r), r(v.w)] : null,
      ]),
    ]),
  };
}
