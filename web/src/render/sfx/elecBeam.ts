// The electricity glow of a weapon (v5 `CModelObject::RenderItemElec` + `CPartsBeam::Generate` / `Create` / `Render`,
// ModelObject.cpp:1388, ModelGlobal.cpp:423-620; the user, 2026-12-08: "no element glow for weapons (varied by element)").
//
//   which      a player's weapon whose option carries electricity (element 3); its strength as the other glows (`weaponGlow.ts`)
//   generate   every rendered frame, a zigzag of four segments from `force1` to `force2` in weapon space: the inner points at
//              25 / 50 / 75 % of the way, each moved by up to +-0.1 on every axis; one width for the four, 0.025 + rnd(0.1)
//   keep       a ring of 32 segments per weapon (`MAX_BEAM`): the last eight frames' zigzags stay and are drawn together
//   draw       every segment a quad of half-width `size` across its line, facing the eye; one of three textures at random
//              every frame (`__XEFFECT0530`: `etc_elec<level * 3 + rnd(3) + 1>.tga`), additive (ONE / ONE), no depth write
//   follow     the segments stay in weapon space and go through the weapon's grip and the mover's world matrix every frame
//
// Changed: the original builds the quad's facing from the eye and the camera's forward vector in WEAPON space while it holds
// them in world space (the quad faces the eye only when the weapon is not turned); here it faces the eye in world space.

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
  type Texture,
} from 'three';
import type { RenderPass } from '../passes';
import type { AttachPoint } from '../movers/attachments';

type V3 = [number, number, number];

/** `MAX_BEAM`: segments a weapon keeps. */
export const MAX_BEAM = 32;
/** `SAI79::ELECTRICITY`. */
export const ELEMENT_ELECTRICITY = 3;

/** The beam texture of a level and a random pick 0..2 (`m_pElecTexture[nLevel * 3 + xRandom(3)]`). */
export function elecTexture(level: number, pick: number): string {
  const n = Math.min(5, Math.max(0, level)) * 3 + pick + 1;
  return `model/texture/etc_elec${String(n).padStart(2, '0')}.tga`;
}

/** One weapon with electricity this frame. */
export interface ElecWeapon {
  readonly mover: number;
  readonly slot: number;
  readonly mount: AttachPoint;
  /** `force1`, `force2` in weapon space (three.js). */
  readonly f1: readonly [number, number, number];
  readonly f2: readonly [number, number, number];
  /** The strength (0..5, `weaponGlow.elementStrength`). */
  readonly level: number;
}

/** The segments of one weapon (`CPartsBeam`). */
class Beam {
  /** `m_vBeam`: two weapon-space points a segment. */
  readonly ends = new Float32Array(MAX_BEAM * 6);
  readonly size = new Float32Array(MAX_BEAM);
  readonly level = new Uint8Array(MAX_BEAM);
  /** `m_vCenter[i].x == 0` marks a segment never made. */
  readonly made = new Uint8Array(MAX_BEAM);
  max = 0;
  seen = 0;

  constructor(
    readonly mover: number,
    readonly mount: AttachPoint,
  ) {}

  /** `Create(v1, v2, fSize, nLevel)`. */
  add(a: V3, b: V3, size: number, level: number): void {
    if (this.max >= MAX_BEAM) this.max = 0;
    const o = this.max * 6;
    this.ends[o] = a[0];
    this.ends[o + 1] = a[1];
    this.ends[o + 2] = a[2];
    this.ends[o + 3] = b[0];
    this.ends[o + 4] = b[1];
    this.ends[o + 5] = b[2];
    this.size[this.max] = size;
    this.level[this.max] = level;
    this.made[this.max] = 1;
    this.max++;
  }
}

/** The beams of all weapons; `frame` once per rendered frame. */
export class ElecBeams {
  private readonly beams = new Map<string, Beam>();
  private frameNo = 0;

  constructor(private readonly rand: () => number) {}

  /** `CPartsBeam::Generate` for every weapon; weapons no longer listed lose their beams. */
  frame(weapons: readonly ElecWeapon[]): void {
    this.frameNo++;
    const r = this.rand;
    const jitter = (): number => (2 - r() * 4) / 20;
    for (const w of weapons) {
      const key = `${String(w.mover)}:${String(w.slot)}`;
      let b = this.beams.get(key);
      if (b?.mount !== w.mount) {
        b = new Beam(w.mover, w.mount);
        this.beams.set(key, b);
      }
      b.seen = this.frameNo;
      const size = 0.025 + r() / 10;
      const at = (t: number): V3 => [
        w.f1[0] + (w.f2[0] - w.f1[0]) * t + jitter(),
        w.f1[1] + (w.f2[1] - w.f1[1]) * t + jitter(),
        w.f1[2] + (w.f2[2] - w.f1[2]) * t + jitter(),
      ];
      let prev: V3 = [w.f1[0], w.f1[1], w.f1[2]];
      for (const t of [0.25, 0.5, 0.75]) {
        const v = at(t);
        b.add(prev, v, size, w.level);
        prev = v;
      }
      b.add(prev, [w.f2[0], w.f2[1], w.f2[2]], size, w.level);
    }
    for (const [k, b] of this.beams) if (b.seen !== this.frameNo) this.beams.delete(k);
  }

  forEach(fn: (b: Beam) => void): void {
    for (const b of this.beams.values()) fn(b);
  }

  get count(): number {
    return this.beams.size;
  }

  clear(): void {
    this.beams.clear();
  }
}

/** A weapon-space point (three.js) on `mount` of `mover` in the three.js world. */
export type BeamToWorld = (
  mover: number,
  mount: AttachPoint,
  x: number,
  y: number,
  z: number,
  out: V3,
) => boolean;

const VERTEX = /* glsl */ `
precision highp float;
uniform mat4 viewMatrix;
uniform mat4 projectionMatrix;
in vec3 position;
in vec2 uv;
out vec2 vUv;
void main() {
  vUv = uv;
  gl_Position = projectionMatrix * viewMatrix * vec4(position, 1.0);
}
`;

// `COLOROP MODULATE (texture, diffuse white)`, blended ONE / ONE: the texture's colour is added
const FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uMap;
in vec2 vUv;
layout(location = 0) out highp vec4 fragColor;
void main() {
  fragColor = vec4(texture(uMap, vUv).rgb, 1.0);
}
`;

interface Slot {
  readonly mesh: Mesh;
  readonly material: RawShaderMaterial;
  readonly geometry: BufferGeometry;
  positions: Float32Array;
  uvs: Float32Array;
  index: Uint16Array;
}

export interface ElecBeamStats {
  weapons: number;
  segments: number;
  draws: number;
}

/** Draws the beams: one mesh per texture, additive, in the `partsFx` pass. */
export class ElecBeamRenderer {
  readonly scene = new Scene();
  readonly stats: ElecBeamStats = { weapons: 0, segments: 0, draws: 0 };
  private readonly slots = new Map<string, Slot>();
  private readonly groups = new Map<string, number[]>();

  constructor(
    private readonly textureOf: (path: string) => Texture | null,
    private readonly rand: () => number,
  ) {
    this.scene.matrixAutoUpdate = false;
    this.scene.matrixWorldAutoUpdate = false;
  }

  pass(): RenderPass {
    return {
      name: 'partsFx',
      enabled: true,
      render: (ctx) => {
        if (this.stats.draws > 0) ctx.device.renderLayer(this.scene, ctx.camera.camera, null, true);
      },
    };
  }

  private slot(path: string, quads: number): Slot {
    let s = this.slots.get(path);
    if (s && s.positions.length >= quads * 12) return s;
    const cap = Math.max(MAX_BEAM * 4, quads * 2);
    if (!s) {
      const geometry = new BufferGeometry();
      geometry.boundingSphere = new Sphere(new Vector3(), 1e9);
      const material = new RawShaderMaterial({
        name: 'elecBeam',
        glslVersion: GLSL3,
        vertexShader: VERTEX,
        fragmentShader: FRAGMENT,
        uniforms: { uMap: { value: null } },
        side: DoubleSide,
        transparent: true,
        blending: CustomBlending,
        blendEquation: AddEquation,
        blendSrc: OneFactor,
        blendDst: OneFactor,
        depthTest: true,
        depthWrite: false,
      });
      const mesh = new Mesh(geometry, material);
      mesh.frustumCulled = false;
      mesh.matrixAutoUpdate = false;
      this.scene.add(mesh);
      s = {
        mesh,
        material,
        geometry,
        positions: new Float32Array(0),
        uvs: new Float32Array(0),
        index: new Uint16Array(0),
      };
      this.slots.set(path, s);
    }
    s.positions = new Float32Array(cap * 12);
    s.uvs = new Float32Array(cap * 8);
    s.index = new Uint16Array(cap * 6);
    const pa = new BufferAttribute(s.positions, 3);
    pa.setUsage(DynamicDrawUsage);
    const ua = new BufferAttribute(s.uvs, 2);
    ua.setUsage(DynamicDrawUsage);
    const ia = new BufferAttribute(s.index, 1);
    ia.setUsage(DynamicDrawUsage);
    s.geometry.dispose();
    s.geometry.setAttribute('position', pa);
    s.geometry.setAttribute('uv', ua);
    s.geometry.setIndex(ia);
    return s;
  }

  /** Fills the quads of every segment for this frame; `eye` in the three.js world. */
  render(beams: ElecBeams, toWorld: BeamToWorld, eye: readonly [number, number, number]): void {
    const st = this.stats;
    st.weapons = beams.count;
    st.segments = 0;
    st.draws = 0;
    // world ends of every made segment, grouped by the texture picked this frame
    const groups = this.groups;
    for (const g of groups.values()) g.length = 0;
    const a: V3 = [0, 0, 0];
    const b: V3 = [0, 0, 0];
    const world: number[] = [];
    beams.forEach((bm) => {
      for (let i = 0; i < MAX_BEAM; i++) {
        if (bm.made[i] !== 1) continue;
        const o = i * 6;
        const e = bm.ends;
        if (!toWorld(bm.mover, bm.mount, e[o] ?? 0, e[o + 1] ?? 0, e[o + 2] ?? 0, a)) continue;
        if (!toWorld(bm.mover, bm.mount, e[o + 3] ?? 0, e[o + 4] ?? 0, e[o + 5] ?? 0, b)) continue;
        const path = elecTexture(bm.level[i] ?? 0, Math.min(2, Math.floor(this.rand() * 3)));
        if (!this.textureOf(path)) continue;
        let g = groups.get(path);
        if (!g) {
          g = [];
          groups.set(path, g);
        }
        g.push(world.length);
        world.push(a[0], a[1], a[2], b[0], b[1], b[2], bm.size[i] ?? 0.05);
        st.segments++;
      }
    });
    for (const [path, s] of this.slots) s.mesh.visible = (groups.get(path)?.length ?? 0) > 0;
    for (const [path, list] of groups) {
      if (list.length === 0) continue;
      const s = this.slot(path, list.length);
      const tex = this.textureOf(path);
      const u = s.material.uniforms['uMap'];
      if (u) u.value = tex;
      let q = 0;
      for (const at of list) {
        const ax = world[at] ?? 0;
        const ay = world[at + 1] ?? 0;
        const az = world[at + 2] ?? 0;
        const bx = world[at + 3] ?? 0;
        const by = world[at + 4] ?? 0;
        const bz = world[at + 5] ?? 0;
        const size = world[at + 6] ?? 0.05;
        // across the line, facing the eye: (b - a) x (eye - a)
        const dx = bx - ax;
        const dy = by - ay;
        const dz = bz - az;
        const ex = eye[0] - ax;
        const ey = eye[1] - ay;
        const ez = eye[2] - az;
        let sx = dy * ez - dz * ey;
        let sy = dz * ex - dx * ez;
        let sz = dx * ey - dy * ex;
        const len = Math.hypot(sx, sy, sz) || 1;
        sx = (sx / len) * size;
        sy = (sy / len) * size;
        sz = (sz / len) * size;
        const p = s.positions;
        const v = q * 12;
        p[v] = ax - sx;
        p[v + 1] = ay - sy;
        p[v + 2] = az - sz;
        p[v + 3] = ax + sx;
        p[v + 4] = ay + sy;
        p[v + 5] = az + sz;
        p[v + 6] = bx - sx;
        p[v + 7] = by - sy;
        p[v + 8] = bz - sz;
        p[v + 9] = bx + sx;
        p[v + 10] = by + sy;
        p[v + 11] = bz + sz;
        // tu across (0 / 1), tv along (0 at the start, 1 at the end)
        s.uvs.set([0, 0, 1, 0, 0, 1, 1, 1], q * 8);
        const base = q * 4;
        s.index.set([base, base + 1, base + 2, base + 1, base + 3, base + 2], q * 6);
        q++;
      }
      const g = s.geometry;
      for (const name of ['position', 'uv'] as const) {
        const attr = g.getAttribute(name) as BufferAttribute;
        attr.clearUpdateRanges();
        attr.addUpdateRange(0, q * (name === 'position' ? 12 : 8));
        attr.needsUpdate = true;
      }
      const ia = g.getIndex();
      if (ia) {
        ia.clearUpdateRanges();
        ia.addUpdateRange(0, q * 6);
        ia.needsUpdate = true;
      }
      g.setDrawRange(0, q * 6);
      st.draws++;
    }
  }

  dispose(): void {
    for (const s of this.slots.values()) {
      s.geometry.dispose();
      s.material.dispose();
    }
    this.slots.clear();
    this.scene.clear();
  }
}
