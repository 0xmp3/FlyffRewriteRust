// The sword trail of a player's swing (`CSwordForce`, v5 `ModelObject.cpp` 1600-1790, `Mover.cpp` ~4160; the user, 2026-12-08: "no
// weapon streak, there was usually a colored streak when you attack based on your +N upgrade").
//
//   start     `MakeSWDForce`: the motion's whole swing pre-played by the sim (`sample_force_path`: the weapon's `force1` / `force2` edge
//             points per frame in model space), each key segment split into `MAX_SF_SLERP` steps by `SplineSlerp` (cubic Hermite,
//             tension 0): two vertices (force1, force2) per step
//   tick      `FrameMove`: `m_nMaxDraw += MAX_SF_SLERP * 2 + 2` per 60 Hz tick, up to the whole path (it stays drawn until the next motion)
//   colour    `Process`: from the newest vertex back, the force1 side starts at the weapon's colour and the force2 side at black, both
//             darken by 3 a vertex; `dwColor` by the weapon's +N (`nOption`): +0 white, +1-2 (201,251,190), +3-4 (129,221,251), +5-6
//             (123,82,255), +7-8 (198,0,255), +9 (255,150,0), +10 (255,0,0)
//   draw      a triangle strip of `m_nMaxDraw` vertices with the mover's CURRENT world matrix (the trail moves with the character),
//             vertex colour only, ONE / ONE (additive), depth write off, no culling
//   clear     a motion without `MOP_SWDFORCE` (`SwordTrailClear` of the sim); a Blade's second weapon has its own trail
//
// The path comes in three.js model space (`z` negated); the strip is written in three.js world space.

import {
  AddEquation,
  BufferAttribute,
  BufferGeometry,
  CustomBlending,
  DoubleSide,
  DynamicDrawUsage,
  GLSL3,
  Mesh,
  OneFactor,
  RawShaderMaterial,
  Scene,
  Sphere,
  Vector3,
} from 'three';
import type { RenderPass } from '../passes';

/** `MAX_SF_SLERP`: steps between two keys. */
export const MAX_SF_SLERP = 3;
/** `MAX_SF_SPLINE`-ish cap of vertices of one trail. */
export const MAX_TRAIL_VERTICES = 4096;
/** Vertices revealed per 60 Hz tick (`MAX_SF_SLERP * 2 + 2`). */
export const REVEAL_PER_TICK = MAX_SF_SLERP * 2 + 2;

type V3 = [number, number, number];

/** `dwColor` of the swing by the weapon's upgrade level (v5 `CMover::SetMotion`), 0..255 per channel. */
export function trailColor(option: number): V3 {
  if (option >= 10) return [255, 0, 0];
  if (option === 9) return [255, 150, 0];
  if (option >= 7) return [198, 0, 255];
  if (option >= 5) return [123, 82, 255];
  if (option >= 3) return [129, 221, 251];
  if (option >= 1) return [201, 251, 190];
  return [255, 255, 255];
}

/** `SplineSlerp` (v5 `ModelObject.cpp:1603`): the cubic Hermite spline through v2..v3 with tension 0. */
function slerp(v1: V3, v2: V3, v3: V3, v4: V3, t: number, out: Float32Array, at: number): void {
  const t2 = t * t;
  const t3 = t2 * t;
  const h1 = 2 * t3 - 3 * t2 + 1;
  const h2 = t3 - 2 * t2 + t;
  const h3 = t3 - t2;
  const h4 = -2 * t3 + 3 * t2;
  const one = (a: number, b: number, c: number, d: number): number => {
    const m0 = 0.5 * (b - a + (c - b));
    const m1 = 0.5 * (c - b + (d - c));
    return h1 * b + h2 * m0 + h3 * m1 + h4 * c;
  };
  out[at] = one(v1[0], v2[0], v3[0], v4[0]);
  out[at + 1] = one(v1[1], v2[1], v3[1], v4[1]);
  out[at + 2] = one(v1[2], v2[2], v3[2], v4[2]);
}

/**
 * `MakeSpline`: the sim's path `[n, e1 x,y,z, e2 x,y,z, ...]` as strip vertices `x y z` (two per step: force1, force2), `null` below two
 * keys.
 */
export function splineTrail(path: ArrayLike<number>): Float32Array | null {
  const n = Math.min(Math.floor(path[0] ?? 0), Math.floor((path.length - 1) / 6));
  if (n < 2) return null;
  const key = (i: number, edge: 0 | 1): V3 => {
    const o = 1 + i * 6 + edge * 3;
    return [path[o] ?? 0, path[o + 1] ?? 0, path[o + 2] ?? 0];
  };
  const steps = Math.min((n - 1) * (MAX_SF_SLERP + 1), MAX_TRAIL_VERTICES / 2);
  const out = new Float32Array(steps * 2 * 3);
  let w = 0;
  for (let i = 0; i < n - 1 && w < steps; i++) {
    const a = Math.max(i - 1, 0);
    const d = Math.min(i + 2, n - 1);
    for (let j = 0; j <= MAX_SF_SLERP && w < steps; j++) {
      const t = j / MAX_SF_SLERP;
      slerp(key(a, 0), key(i, 0), key(i + 1, 0), key(d, 0), t, out, w * 6);
      slerp(key(a, 1), key(i, 1), key(i + 1, 1), key(d, 1), t, out, w * 6 + 3);
      w++;
    }
  }
  return out;
}

/** One trail: the strip of one weapon of one mover. */
export interface Trail {
  readonly mover: number;
  readonly slot: number;
  /** Model-space vertices `x y z` (three.js convention), two per step. */
  readonly verts: Float32Array;
  /** `m_nMaxDraw`. */
  shown: number;
  /** `dwColor`, 0..255. */
  readonly color: V3;
}

/** The trails of all movers (one per mover and weapon slot). */
/** How long a swing waits for its clip (60 Hz ticks): a second, longer than any attack swing. */
const MAX_WAIT_TICKS = 60;

interface Pending {
  readonly mover: number;
  ticks: number;
  readonly attempt: (ticks: number) => 'ok' | 'skip' | 'wait';
}

export class SwordTrails {
  private readonly trails = new Map<string, Trail>();
  /**
   * Why swings got no trail (the renderer counts them): no resident weapon model, no force points, no path from the sim.
   * `lastKeys`: the key count of the last path the sim answered (-1: no answer); a swing needs two. `deferred`: swings that
   * waited for their clip, `lateTicks`: the longest wait that ended in a trail, `gaveUp`: waits past {@link MAX_WAIT_TICKS}.
   */
  readonly stats = {
    started: 0,
    noModel: 0,
    noForce: 0,
    noPath: 0,
    lastKeys: 0,
    deferred: 0,
    lateTicks: 0,
    gaveUp: 0,
  };
  /** Swings whose clip was not in the sim yet: tried again each frame (`retry`) with the ticks they have waited. */
  private readonly pending = new Map<string, Pending>();

  get count(): number {
    return this.trails.size;
  }

  /** A new swing of `mover`'s weapon in `slot`: the old trail of that weapon is replaced. */
  /** `lateTicks`: a swing that waited for its clip starts that far revealed, in step with the blade. */
  start(mover: number, slot: number, verts: Float32Array, color: V3, lateTicks = 0): void {
    const shown = Math.min(verts.length / 3, REVEAL_PER_TICK * lateTicks);
    this.trails.set(`${mover}:${slot}`, { mover, slot, verts, shown, color });
    this.pending.delete(`${mover}:${slot}`);
    this.stats.started++;
    if (lateTicks > this.stats.lateTicks) this.stats.lateTicks = lateTicks;
  }

  /** A swing of `mover`'s weapon in `slot` whose clip is not in the sim yet: `attempt(ticks)` runs each frame until it is not `wait`. */
  defer(mover: number, slot: number, attempt: (ticks: number) => 'ok' | 'skip' | 'wait'): void {
    const key = `${mover}:${slot}`;
    this.trails.delete(key); // the previous swing's trail ends as a new swing replaces it
    this.pending.set(key, { mover, ticks: 0, attempt });
    this.stats.deferred++;
  }

  /** Tries the deferred swings again (once a frame, before the draw buffers are filled). */
  retry(): void {
    for (const [k, p] of this.pending) {
      if (p.ticks > MAX_WAIT_TICKS) {
        this.pending.delete(k);
        this.stats.gaveUp++;
        continue;
      }
      if (p.attempt(p.ticks) !== 'wait') this.pending.delete(k);
    }
  }

  /** `SwordTrailClear`: every trail of `mover` ends. */
  clear(mover: number): void {
    for (const [k, t] of this.trails) if (t.mover === mover) this.trails.delete(k);
    for (const [k, p] of this.pending) if (p.mover === mover) this.pending.delete(k);
  }

  clearAll(): void {
    this.trails.clear();
    this.pending.clear();
  }

  /** `steps` 60 Hz ticks of `FrameMove`. */
  tick(steps: number): void {
    for (const t of this.trails.values()) {
      const total = t.verts.length / 3;
      t.shown = Math.min(total, t.shown + REVEAL_PER_TICK * steps);
    }
    for (const p of this.pending.values()) p.ticks += steps;
  }

  /** The movers with a live trail (the probe). */
  movers(): number[] {
    return [...new Set([...this.trails.values()].map((t) => t.mover))];
  }

  forEach(fn: (t: Trail) => void): void {
    for (const t of this.trails.values()) fn(t);
  }
}

const VERTEX = /* glsl */ `
precision highp float;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
in vec3 position;
in vec3 color;
out vec3 vColor;
void main() {
  vColor = color;
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
}`;

const FRAGMENT = /* glsl */ `
precision highp float;
in vec3 vColor;
out vec4 outColor;
void main() {
  outColor = vec4(vColor, 1.0);
}`;

/** Maps a model-space point (three.js) of `mover` to three.js world space; `false` when the mover is not in the view. */
export type ToWorld = (mover: number, x: number, y: number, z: number, out: V3) => boolean;

export interface SwordTrailStats {
  trails: number;
  vertices: number;
}

/** Draws the trails (one draw for all). */
export class SwordTrailRenderer {
  readonly scene = new Scene();
  readonly stats: SwordTrailStats = { trails: 0, vertices: 0 };
  private cap = 0;
  private positions = new Float32Array(0);
  private colors = new Float32Array(0);
  private index = new Uint32Array(0);
  private readonly geometry = new BufferGeometry();
  private readonly mesh: Mesh;
  private readonly material: RawShaderMaterial;

  constructor() {
    this.scene.matrixAutoUpdate = false;
    this.scene.matrixWorldAutoUpdate = false;
    this.geometry.boundingSphere = new Sphere(new Vector3(), 1e9);
    this.material = new RawShaderMaterial({
      name: 'swordTrail',
      glslVersion: GLSL3,
      vertexShader: VERTEX,
      fragmentShader: FRAGMENT,
      side: DoubleSide,
      transparent: true,
      blending: CustomBlending,
      blendEquation: AddEquation,
      blendSrc: OneFactor,
      blendDst: OneFactor,
      depthTest: true,
      depthWrite: false,
    });
    this.mesh = new Mesh(this.geometry, this.material);
    this.mesh.frustumCulled = false;
    this.mesh.matrixAutoUpdate = false;
    this.mesh.visible = false;
    this.scene.add(this.mesh);
  }

  pass(): RenderPass {
    return {
      name: 'swordTrail',
      enabled: true,
      render: (ctx) => {
        if (this.mesh.visible) ctx.device.renderLayer(this.scene, ctx.camera.camera, null, true);
      },
    };
  }

  /** Room for `vertices`: new buffers (and attributes) only when it grows. */
  private ensure(vertices: number): void {
    if (vertices <= this.cap) return;
    let cap = Math.max(this.cap, 1024);
    while (cap < vertices) cap *= 2;
    this.cap = cap;
    this.positions = new Float32Array(cap * 3);
    this.colors = new Float32Array(cap * 3);
    this.index = new Uint32Array(cap * 3);
    const pa = new BufferAttribute(this.positions, 3);
    pa.setUsage(DynamicDrawUsage);
    const ca = new BufferAttribute(this.colors, 3);
    ca.setUsage(DynamicDrawUsage);
    const ib = new BufferAttribute(this.index, 1);
    ib.setUsage(DynamicDrawUsage);
    this.geometry.dispose();
    this.geometry.setAttribute('position', pa);
    this.geometry.setAttribute('color', ca);
    this.geometry.setIndex(ib);
  }

  /** Fills the strip of every trail for this frame. */
  render(trails: SwordTrails, toWorld: ToWorld): void {
    this.stats.trails = 0;
    this.stats.vertices = 0;
    let total = 0;
    trails.forEach((t) => {
      if (t.shown >= 3) total += t.shown;
    });
    if (total === 0) {
      this.mesh.visible = false;
      return;
    }
    this.ensure(total);
    const { positions, colors, index } = this;
    const p: V3 = [0, 0, 0];
    let vtx = 0;
    let idx = 0;
    trails.forEach((t) => {
      const n = t.shown;
      if (n < 3) return;
      const base = vtx;
      for (let i = 0; i < n; i++) {
        const o = i * 3;
        if (!toWorld(t.mover, t.verts[o] ?? 0, t.verts[o + 1] ?? 0, t.verts[o + 2] ?? 0, p)) return;
        const w = (base + i) * 3;
        positions[w] = p[0];
        positions[w + 1] = p[1];
        positions[w + 2] = p[2];
        // `Process`: from the newest vertex back, darker by 3 a vertex; the force2 side (odd) starts at black
        const fade = 3 * (n - 1 - i);
        const odd = i % 2 === 1;
        colors[w] = odd ? 0 : Math.max(0, t.color[0] - fade) / 255;
        colors[w + 1] = odd ? 0 : Math.max(0, t.color[1] - fade) / 255;
        colors[w + 2] = odd ? 0 : Math.max(0, t.color[2] - fade) / 255;
      }
      vtx += n;
      for (let i = 0; i + 2 < n; i++) {
        if ((i & 1) === 0) {
          index[idx++] = base + i;
          index[idx++] = base + i + 1;
          index[idx++] = base + i + 2;
        } else {
          index[idx++] = base + i + 1;
          index[idx++] = base + i;
          index[idx++] = base + i + 2;
        }
      }
      this.stats.trails++;
    });
    if (idx === 0) {
      this.mesh.visible = false;
      return;
    }
    const pa = this.geometry.getAttribute('position') as BufferAttribute;
    const ca = this.geometry.getAttribute('color') as BufferAttribute;
    const ib = this.geometry.getIndex();
    pa.clearUpdateRanges();
    pa.addUpdateRange(0, vtx * 3);
    pa.needsUpdate = true;
    ca.clearUpdateRanges();
    ca.addUpdateRange(0, vtx * 3);
    ca.needsUpdate = true;
    if (ib) {
      ib.clearUpdateRanges();
      ib.addUpdateRange(0, idx);
      ib.needsUpdate = true;
    }
    this.geometry.setDrawRange(0, idx);
    this.mesh.visible = true;
    this.stats.vertices = vtx;
  }

  dispose(): void {
    this.geometry.dispose();
    this.material.dispose();
    this.scene.clear();
  }
}
