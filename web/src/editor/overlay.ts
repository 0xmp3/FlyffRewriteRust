// The editor's marks in the 3D world: the outlines of the respawn rects and regions draped over the terrain, the selected
// respawn brighter with its four corner handles and a post at its position, and the NPCs (pink) and ctrls (cyan) of the
// `.dyo` as posts with a diamond on the ground. Lines in the renderer's shared scene, in the
// translucent pass (drawn after the world, depth tested, lifted a little above the ground). The terrain streams in, so
// the outlines are draped again now and then (`drape`), not only when the list changes.

import {
  BufferGeometry,
  Float32BufferAttribute,
  Group,
  LineBasicMaterial,
  LineSegments,
  type Scene,
} from 'three';
import { LAYER } from '../render/layers';
import type { Npc, Region, Respawn, StaticObject } from './api';
import { corners, normRect, type Rect } from './pick';

/** Lift above the ground (metres), so the lines are not lost in the terrain. */
const LIFT = 0.4;
/** Sample step of an outline along the ground (metres). */
const STEP = 2;

const COLOURS: Record<string, number> = {
  mover: 0xff8c1a,
  item: 0xffe14d,
  ctrl: 0x4dd8ff,
  selected: 0xffffff,
  draft: 0x7dff7d,
  region: 0xb57dff,
  npc: 0xff66cc,
  npcCtrl: 0x4dd8ff,
  object: 0xb8ff4d,
  // ground attributes (HATTR 1..4)
  nowalk: 0xff9f1a,
  nofly: 0x33d6ff,
  nomove: 0xff3b3b,
  die: 0xff33ff,
  // the view switches: grids and collision boxes
  gridLand: 0xffffff,
  gridPatch: 0xffe14d,
  gridUnit: 0x9fd0ff,
  collision: 0xff4d4d,
};

/** A grid draped on the ground: lines every `step` metres within `half` of `centre`, sampled every `sample` metres. */
export interface GridSpec {
  readonly kind: 'gridLand' | 'gridPatch' | 'gridUnit';
  readonly step: number;
  readonly half: number;
  readonly sample: number;
}

/** Pushes the lines of grid `g` around `(cx, cz)` (snapped to the grid, so the lines stay put as the view moves). */
function gridLines(g: GridSpec, cx: number, cz: number, h: Height, out: number[]): void {
  const x0 = Math.max(0, Math.floor((cx - g.half) / g.step) * g.step);
  const z0 = Math.max(0, Math.floor((cz - g.half) / g.step) * g.step);
  const x1 = Math.ceil((cx + g.half) / g.step) * g.step;
  const z1 = Math.ceil((cz + g.half) / g.step) * g.step;
  const lift = LIFT * 0.5;
  for (let x = x0; x <= x1; x += g.step) {
    for (let z = z0; z < z1; z += g.sample) {
      const zb = Math.min(z1, z + g.sample);
      out.push(x, h(x, z) + lift, -z, x, h(x, zb) + lift, -zb);
    }
  }
  for (let z = z0; z <= z1; z += g.step) {
    for (let x = x0; x < x1; x += g.sample) {
      const xb = Math.min(x1, x + g.sample);
      out.push(x, h(x, z) + lift, -z, xb, h(xb, z) + lift, -z);
    }
  }
}

/** Pushes the 12 edges of a box (game coordinates, absolute heights). */
function boxLines(min: readonly number[], max: readonly number[], out: number[]): void {
  const [ax = 0, ay = 0, az = 0] = min;
  const [bx = 0, by = 0, bz = 0] = max;
  const c = (i: number): [number, number, number] => [
    i & 1 ? bx : ax,
    i & 2 ? by : ay,
    -(i & 4 ? bz : az),
  ];
  for (const [i, j] of [
    [0, 1],
    [2, 3],
    [4, 5],
    [6, 7],
    [0, 2],
    [1, 3],
    [4, 6],
    [5, 7],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
  ] as const)
    out.push(...c(i), ...c(j));
}

const ATTR_KEYS = ['nowalk', 'nofly', 'nomove', 'die'] as const;

/** Height of an NPC's post (metres). */
const NPC_POST = 3;

type Height = (x: number, z: number) => number;

/** Pushes the segments of a rect outline draped over the ground into `out` (three.js space: z mirrored). */
export function outline(r: Rect, h: Height, out: number[], lift = LIFT): void {
  const c = corners(normRect(r));
  for (let i = 0; i < 4; i += 1) {
    const a = c[i] ?? [0, 0];
    const b = c[(i + 1) % 4] ?? [0, 0];
    const len = Math.hypot(b[0] - a[0], b[1] - a[1]);
    const n = Math.max(1, Math.ceil(len / STEP));
    for (let k = 0; k < n; k += 1) {
      const t0 = k / n;
      const t1 = (k + 1) / n;
      const x0 = a[0] + (b[0] - a[0]) * t0;
      const z0 = a[1] + (b[1] - a[1]) * t0;
      const x1 = a[0] + (b[0] - a[0]) * t1;
      const z1 = a[1] + (b[1] - a[1]) * t1;
      out.push(x0, h(x0, z0) + lift, -z0, x1, h(x1, z1) + lift, -z1);
    }
  }
}

/** A small square of side `s` around `(x, z)` and a post of height `post` (the handles). */
function handle(x: number, z: number, s: number, h: Height, out: number[], post = 0): void {
  const y = h(x, z) + LIFT;
  const q: [number, number][] = [
    [x - s, z - s],
    [x + s, z - s],
    [x + s, z + s],
    [x - s, z + s],
  ];
  for (let i = 0; i < 4; i += 1) {
    const a = q[i] ?? [x, z];
    const b = q[(i + 1) % 4] ?? [x, z];
    out.push(a[0], y, -a[1], b[0], y, -b[1]);
  }
  if (post > 0) out.push(x, y, -z, x, y + post, -z);
}

/** An NPC marker: a post with a diamond on the ground of half-width `s`. */
function npcMark(x: number, z: number, s: number, h: Height, out: number[]): void {
  const y = h(x, z) + LIFT;
  const q: [number, number][] = [
    [x - s, z],
    [x, z - s],
    [x + s, z],
    [x, z + s],
  ];
  for (let i = 0; i < 4; i += 1) {
    const a = q[i] ?? [x, z];
    const b = q[(i + 1) % 4] ?? [x, z];
    out.push(a[0], y, -a[1], b[0], y, -b[1]);
  }
  out.push(x, y, -z, x, y + NPC_POST, -z);
}

/** A circle of radius `r` around `(x, z)` draped over the ground. */
function ring(x: number, z: number, r: number, h: Height, out: number[]): void {
  const n = Math.max(24, Math.ceil((2 * Math.PI * r) / STEP));
  for (let i = 0; i < n; i += 1) {
    const a0 = (i / n) * 2 * Math.PI;
    const a1 = ((i + 1) / n) * 2 * Math.PI;
    const x0 = x + Math.cos(a0) * r;
    const z0 = z + Math.sin(a0) * r;
    const x1 = x + Math.cos(a1) * r;
    const z1 = z + Math.sin(a1) * r;
    out.push(x0, h(x0, z0) + LIFT, -z0, x1, h(x1, z1) + LIFT, -z1);
  }
}

class Lines {
  readonly geometry = new BufferGeometry();
  readonly mesh: LineSegments;

  constructor(colour: number, opacity: number) {
    const mat = new LineBasicMaterial({
      color: colour,
      transparent: true,
      opacity,
      depthTest: true,
      depthWrite: false,
    });
    this.mesh = new LineSegments(this.geometry, mat);
    this.mesh.frustumCulled = false;
    this.mesh.matrixAutoUpdate = false;
    this.mesh.layers.set(LAYER.translucent);
  }

  set(positions: number[]): void {
    this.geometry.setAttribute('position', new Float32BufferAttribute(positions, 3));
    this.geometry.computeBoundingSphere();
  }

  dispose(): void {
    this.geometry.dispose();
    (this.mesh.material as LineBasicMaterial).dispose();
  }
}

export interface OverlayState {
  readonly respawns: readonly Respawn[];
  readonly regions: readonly Region[];
  readonly selected: number | null;
  /** The selected respawn's rect and position while it is being edited (not saved yet). */
  readonly draft: { readonly rect: Rect; readonly pos: readonly [number, number, number] } | null;
  /** Show the regions. */
  readonly showRegions: boolean;
  /** The selected region (drawn white with handles even when the regions are hidden). */
  readonly selectedRegion: number | null;
  /** The NPCs and ctrls of the `.dyo`, the selected one, and its unsaved placement. */
  readonly npcs: readonly Npc[];
  readonly selectedNpc: number | null;
  readonly npcDraft: { readonly pos: readonly [number, number, number] } | null;
  /** The static objects near the view (when shown) and the selected one (`land:ordinal`). */
  readonly objects: readonly StaticObject[];
  readonly selectedObject: string | null;
  /** Brush rings `[x, z, radius, square?]`: the one under the mouse and the pending stroke (`square` 1: a square). */
  readonly rings: readonly (readonly [number, number, number, number?])[];
  /** Handle size in metres (grows with the camera distance). */
  readonly handle: number;
  /** The multi-selection's marks `[x, z]` (with the pending group move). */
  readonly group?: readonly (readonly [number, number])[];
  /** The box being dragged `[x0, z0, x1, z1]` (Shift + drag). */
  readonly box?: Rect | null;
  /** A closed outline `[x, z]...` drawn bright on the ground (the picked continent). */
  readonly polygon?: readonly (readonly [number, number])[];
  /** Draw a grab handle on each point of `polygon` (its outline is being edited). */
  readonly polygonHandles?: boolean;
  /** The grids to drape around `gridCentre` (the view's centre). */
  readonly grids?: readonly GridSpec[];
  readonly gridCentre?: readonly [number, number];
  /** Collision boxes `[min, max]` (game coordinates): the collision view. */
  readonly boxes?: readonly (readonly [readonly number[], readonly number[]])[];
  /** Flagged ground vertices `[x, z, HATTR 1..4]`, drawn as small crosses. */
  readonly attributes?: readonly (readonly [number, number, number])[];
}

export class EditorOverlay {
  private readonly group = new Group();
  private readonly byType = new Map<string, Lines>();
  private readonly selected = new Lines(COLOURS['selected'] ?? 0xffffff, 1);
  private readonly draft = new Lines(COLOURS['draft'] ?? 0x7dff7d, 1);
  private readonly regions = new Lines(COLOURS['region'] ?? 0xb57dff, 0.55);
  private readonly npcs = new Lines(COLOURS['npc'] ?? 0xff66cc, 0.95);
  private readonly ctrls = new Lines(COLOURS['npcCtrl'] ?? 0x4dd8ff, 0.95);
  private readonly objects = new Lines(COLOURS['object'] ?? 0xb8ff4d, 0.8);
  private readonly attrLines = ATTR_KEYS.map((k) => new Lines(COLOURS[k] ?? 0xffffff, 0.9));
  private readonly gridLand = new Lines(COLOURS['gridLand'] ?? 0xffffff, 0.75);
  private readonly gridPatch = new Lines(COLOURS['gridPatch'] ?? 0xffe14d, 0.55);
  private readonly gridUnit = new Lines(COLOURS['gridUnit'] ?? 0x9fd0ff, 0.35);
  private readonly collision = new Lines(COLOURS['collision'] ?? 0xff4d4d, 0.85);

  constructor(private readonly scene: Scene) {
    this.group.matrixAutoUpdate = false;
    for (const t of ['mover', 'item', 'ctrl']) {
      const l = new Lines(COLOURS[t] ?? 0xffffff, 0.9);
      this.byType.set(t, l);
      this.group.add(l.mesh);
    }
    this.group.add(
      this.regions.mesh,
      this.npcs.mesh,
      this.ctrls.mesh,
      this.objects.mesh,
      this.selected.mesh,
      this.draft.mesh,
      ...this.attrLines.map((l) => l.mesh),
      this.gridLand.mesh,
      this.gridPatch.mesh,
      this.gridUnit.mesh,
      this.collision.mesh,
    );
    this.scene.add(this.group);
  }

  /** Rebuilds every outline over the current ground (call when the state changes and now and then while lands load). */
  drape(s: OverlayState, h: Height): void {
    const per = new Map<string, number[]>();
    for (const t of this.byType.keys()) per.set(t, []);
    const sel: number[] = [];
    for (const r of s.respawns) {
      if (r.id === s.selected) {
        outline(r.rect, h, sel, LIFT + 0.1);
        for (const [cx, cz] of corners(r.rect)) handle(cx, cz, s.handle, h, sel);
        handle(r.pos[0], r.pos[2], s.handle * 0.5, h, sel, 6);
        continue;
      }
      const out = per.get(r.type) ?? per.get('mover');
      if (out) outline(r.rect, h, out);
    }
    for (const [t, l] of this.byType) l.set(per.get(t) ?? []);
    const npcs: number[] = [];
    const ctrls: number[] = [];
    for (const n of s.npcs) {
      if (n.id === s.selectedNpc) {
        npcMark(n.pos[0], n.pos[2], s.handle, h, sel);
        continue;
      }
      npcMark(n.pos[0], n.pos[2], s.handle * 0.7, h, n.type === 'npc' ? npcs : ctrls);
    }
    this.npcs.set(npcs);
    this.ctrls.set(ctrls);
    const objs: number[] = [];
    for (const o of s.objects) {
      const key = `${String(o.land[0])}-${String(o.land[1])}:${String(o.ordinal)}`;
      if (key === s.selectedObject) npcMark(o.pos[0], o.pos[2], s.handle, h, sel);
      else npcMark(o.pos[0], o.pos[2], s.handle * 0.45, h, objs);
    }
    this.objects.set(objs);
    const d: number[] = [];
    if (s.npcDraft) npcMark(s.npcDraft.pos[0], s.npcDraft.pos[2], s.handle, h, d);
    if (s.draft) {
      outline(s.draft.rect, h, d, LIFT + 0.2);
      for (const [cx, cz] of corners(s.draft.rect)) handle(cx, cz, s.handle, h, d);
      handle(s.draft.pos[0], s.draft.pos[2], s.handle * 0.5, h, d, 8);
    }
    for (const [x, z, r, sq] of s.rings) {
      if (sq === 1) outline([x - r, z - r, x + r, z + r], h, d, LIFT);
      else ring(x, z, r, h, d);
    }
    for (const [gx, gz] of s.group ?? []) npcMark(gx, gz, s.handle, h, sel);
    if (s.box) outline(s.box, h, d, LIFT + 0.2);
    const poly = s.polygon ?? [];
    if (s.polygonHandles) for (const [px, pz] of poly) handle(px, pz, s.handle, h, d, 6);
    for (let i = 0; i < poly.length && poly.length > 1; i += 1) {
      const a = poly[i] ?? [0, 0];
      const b = poly[(i + 1) % poly.length] ?? [0, 0];
      const n = Math.max(1, Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / (STEP * 4)));
      for (let k = 0; k < n; k += 1) {
        const x0 = a[0] + ((b[0] - a[0]) * k) / n;
        const z0 = a[1] + ((b[1] - a[1]) * k) / n;
        const x1 = a[0] + ((b[0] - a[0]) * (k + 1)) / n;
        const z1 = a[1] + ((b[1] - a[1]) * (k + 1)) / n;
        d.push(x0, h(x0, z0) + LIFT * 3, -z0, x1, h(x1, z1) + LIFT * 3, -z1);
      }
    }
    this.draft.set(d);
    const rg: number[] = [];
    for (const r of s.regions) {
      if (r.id === s.selectedRegion) {
        outline(r.rect, h, sel, LIFT + 0.1);
        for (const [cx, cz] of corners(r.rect)) handle(cx, cz, s.handle, h, sel);
        handle(r.pos[0], r.pos[2], s.handle * 0.5, h, sel, 6);
      } else if (s.showRegions) outline(r.rect, h, rg, LIFT - 0.1);
    }
    this.selected.set(sel);
    this.regions.set(rg);
    const byAttr: number[][] = ATTR_KEYS.map(() => []);
    for (const [x, z, a] of s.attributes ?? []) {
      const out = byAttr[a - 1];
      if (!out) continue;
      // the arms' ends on the ground (flagged vertices sit on steep cliffs), and a short post that shows from afar
      const q = 0.9;
      const at = (px: number, pz: number): [number, number, number] => [px, h(px, pz) + LIFT, -pz];
      out.push(...at(x - q, z - q), ...at(x + q, z + q), ...at(x - q, z + q), ...at(x + q, z - q));
      const y = h(x, z) + LIFT;
      out.push(x, y, -z, x, y + 1.2, -z);
    }
    this.attrLines.forEach((l, i) => {
      l.set(byAttr[i] ?? []);
    });
    const [gcx, gcz] = s.gridCentre ?? [0, 0];
    for (const [kind, lines] of [
      ['gridLand', this.gridLand],
      ['gridPatch', this.gridPatch],
      ['gridUnit', this.gridUnit],
    ] as const) {
      const out: number[] = [];
      for (const g of s.grids ?? []) if (g.kind === kind) gridLines(g, gcx, gcz, h, out);
      lines.set(out);
    }
    const cb: number[] = [];
    for (const [mn, mx] of s.boxes ?? []) boxLines(mn, mx, cb);
    this.collision.set(cb);
  }

  dispose(): void {
    this.scene.remove(this.group);
    for (const l of this.byType.values()) l.dispose();
    this.selected.dispose();
    this.draft.dispose();
    this.regions.dispose();
    this.npcs.dispose();
    this.ctrls.dispose();
    this.objects.dispose();
    for (const l of this.attrLines) l.dispose();
    for (const l of [this.gridLand, this.gridPatch, this.gridUnit, this.collision]) l.dispose();
  }
}
