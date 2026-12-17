// Ours, not upstream's: L3b' of the lighting plan (Documents/Flyff/notes/phase4b-graphics.md, "Lighting engine"): night lights.
//
// The data already marks the lit windows, lanterns and lamps: a GMOBJECT with the light bit (`ObjectMeta.light`) is drawn additively
// at night only (upstream's `NIGHT_ONLY`, the glow in a Flaris window). It lights nothing around it. With "Night lights" on, every
// such light object near the camera becomes a real point light: the ground, walls, characters and monsters around it take its warm
// light, per pixel, through the model and ground patches. The user (2026-12-14): "those light sources should have a real effect
// around them".
//
// Where the lights come from: upstream's static object map (`StaticObjects`, handed to us by its one `registerStatics` hook line,
// ours/agent/statics.ts): per model, the LOD-0 light objects' box centres through the GMOBJECT chain, per placed object through its
// world matrix. Nothing of upstream's changes; the glow draws as before.
//
// The lights reach every pixel through a grid on the ground around the camera (clustered lighting, in two dimensions): every light
// within FADE_OUT of the camera goes into a data texture, and each 4 m cell of a 128 m grid lists the (up to 8) lights that reach it.
// A pixel looks up its cell and adds those lights only, so a whole street of windows shines at once whatever the camera does. A light
// fades smoothly between FADE_IN and FADE_OUT metres from the camera (the user, 2026-12-14: with the first version, 16 nearest lights,
// they "abruptly fade from far away" when the camera went out). The whole set fades in and out with the night (eased).

import {
  DataTexture,
  FloatType,
  NearestFilter,
  RGBAFormat,
  type Box3,
  Matrix4,
  Vector3,
} from 'three';
import { staticModels } from '../agent/statics';
import { EasedValue } from './ease';
import { lampOf } from './lampTable';
import { effectLights } from './effectLight';
import { mapLights } from './worldSfx';
import { oursGraphics } from './store';
import { oursNightDark } from './nightDark';

/** Lights at most (the data texture's width). */
export const MAX_LIGHTS = 512;
/** Grid cells per side and their size (metres): 32 x 4 m = 128 m around the camera. */
const CELLS = 32;
const CELL = 4;
/** Lights per cell at most (two texels of four indices). */
const PER_CELL = 8;
/** Metres a light reaches (`pointTune` changes it for tests). */
let RADIUS = 7;
/** A test factor on the strength (`pointTune`). */
let BOOST = 1;
/** The grid's edge is at least this far from the camera (horizontally; the grid is snapped to the nearest whole cell). */
const EDGE = (CELLS * CELL) / 2 - CELL / 2;
/** A light is at full strength while its far rim (distance + reach) is within FADE_IN + 7 metres of the camera and gone when the rim
 * reaches the grid's edge, so no pool is cut by it (review batch 3: the lodestars' 18 m light was cut ~60 m out with a third of its
 * strength left). A 7 m window light fades between 40 and 55 m. */
const FADE_IN = 40;
const FADE_OUT = EDGE - 7;
/** The pick (5 Hz) reaches this far past the fade's end, so a light coming into range is already listed at weight 0 and fades in
 * instead of popping in at the next pick while flying (rimFade zeroes it until then; review batch 3, second pass). */
const PICK_MARGIN = 10;
/** The fade of a light at horizontal distance `d` with reach `r` (1 = full, 0 = gone). */
function rimFade(d: number, r: number): number {
  const u = Math.min(1, Math.max(0, (d + r - (FADE_IN + 7)) / (EDGE - (FADE_IN + 7))));
  return 1 - u * u * (3 - 2 * u);
}
/** Light objects of one model closer than this merge into one light (the panes of one window). */
const MERGE = 1.6;
/** The light is moved this far out of its building (away from the light object's centre, horizontally): it shines on the street. */
const PUSH_OUT = 0.6;
/** A warm lamp (the windows' light). */
const WARM: readonly [number, number, number] = [1.0, 0.74, 0.46];
/** A table lamp's light sits this far under the centre of its glass. */
const LAMP_DROP = 0.25;

/** The slider step 0..10 to the light's strength (step 5 = 0.9). */
export function pointStrength(level: number): number {
  return 0.18 * Math.min(10, Math.max(0, Math.round(level)));
}

export const POINT_LIGHT_GLSL = /* glsl */ `
// ours: night lights (pointLights.ts). One texture (one texture unit: the ground's shader is at WebGL's limit of 16), uOursPLData:
// row 0 = THREE-space position + reach, row 1 = colour x strength x fade, per light; rows 2.. = the grid, eight grid rows side by side
// per texture row (64 texels each), per cell two texels of four light indices (-1 = none); uOursPLGrid = (origin x, origin z, cell
// size, cells)
uniform highp sampler2D uOursPLData;
uniform vec4 uOursPLGrid;
uniform float uOursPLN;
vec3 oursPointLight(vec3 wp, vec3 n) {
  vec2 g = (wp.xz - uOursPLGrid.xy) / uOursPLGrid.z;
  if (g.x < 0.0 || g.y < 0.0 || g.x >= uOursPLGrid.w || g.y >= uOursPLGrid.w) return vec3(0.0);
  ivec2 cell = ivec2(g);
  vec3 sum = vec3(0.0);
  for (int k = 0; k < ${String(PER_CELL / 4)}; k++) {
    vec4 ids = texelFetch(uOursPLData, ivec2((cell.y & 7) * ${String(CELLS * (PER_CELL / 4))} + cell.x * ${String(PER_CELL / 4)} + k, 2 + (cell.y >> 3)), 0);
    for (int j = 0; j < 4; j++) {
      float id = ids[j];
      if (id < 0.0) return sum;
      vec4 L = texelFetch(uOursPLData, ivec2(int(id), 0), 0);
      vec3 col = texelFetch(uOursPLData, ivec2(int(id), 1), 0).rgb;
      vec3 d = L.xyz - wp;
      float dist = length(d);
      float a = clamp(1.0 - dist / L.w, 0.0, 1.0);
      a *= a;
      // wrapped: a surface turned a little away still catches some (lanterns light a street, not a disc)
      float ndl = clamp(dot(n, d / max(dist, 1e-3)) * 0.7 + 0.3, 0.0, 1.0);
      sum += col * (a * ndl);
    }
  }
  return sum;
}
// ours: Metal glint (metal.ts): the highlight of each lamp around on a shiny surface (Blinn-Phong, broad + tight), same grid
vec3 oursPointGlint(vec3 wp, vec3 n, vec3 v) {
  vec2 g = (wp.xz - uOursPLGrid.xy) / uOursPLGrid.z;
  if (g.x < 0.0 || g.y < 0.0 || g.x >= uOursPLGrid.w || g.y >= uOursPLGrid.w) return vec3(0.0);
  ivec2 cell = ivec2(g);
  vec3 sum = vec3(0.0);
  for (int k = 0; k < ${String(PER_CELL / 4)}; k++) {
    vec4 ids = texelFetch(uOursPLData, ivec2((cell.y & 7) * ${String(CELLS * (PER_CELL / 4))} + cell.x * ${String(PER_CELL / 4)} + k, 2 + (cell.y >> 3)), 0);
    for (int j = 0; j < 4; j++) {
      float id = ids[j];
      if (id < 0.0) return sum;
      vec4 L = texelFetch(uOursPLData, ivec2(int(id), 0), 0);
      vec3 col = texelFetch(uOursPLData, ivec2(int(id), 1), 0).rgb;
      vec3 d = L.xyz - wp;
      float dist = length(d);
      float a = clamp(1.0 - dist / L.w, 0.0, 1.0);
      vec3 l = d / max(dist, 1e-3);
      float ndh = max(dot(n, normalize(l + v)), 0.0);
      sum += col * (a * (0.6 * pow(ndh, 12.0) + 2.0 * pow(ndh, 90.0)) * step(0.0, dot(n, l)));
    }
  }
  return sum;
}
`;

function floatTexture(w: number, h: number): DataTexture {
  const t = new DataTexture(new Float32Array(w * h * 4), w, h, RGBAFormat, FloatType);
  t.magFilter = NearestFilter;
  t.minFilter = NearestFilter;
  t.generateMipmaps = false;
  t.needsUpdate = true;
  return t;
}

/** Rows 0-1: the lights; from row GRID_ROW: the grid, GRID_PER_ROW grid rows side by side in each texture row (the whole texture
 * is uploaded every frame: 512 x 6 floats x 4, ~49 KB, instead of one mostly empty row per grid row). */
const GRID_ROW = 2;
const GRID_PER_ROW = 8;
const GRID_TEXELS = CELLS * (PER_CELL / 4);
const dataTex = floatTexture(MAX_LIGHTS, GRID_ROW + CELLS / GRID_PER_ROW);
(dataTex.image.data as Float32Array).fill(-1, GRID_ROW * MAX_LIGHTS * 4);

export const pointUniforms = {
  uOursPLData: { value: dataTex },
  uOursPLGrid: { value: [0, 0, CELL, CELLS] as number[] },
  uOursPLN: { value: 0 },
};

// ---- where the lights are (types of upstream's StaticObjects records we read; nothing is written)
interface ObjGeoLike {
  readonly index: number;
  readonly kind: string;
  readonly light: boolean;
  readonly parent: { readonly kind: string; readonly index?: number };
  readonly localTM: Matrix4;
  readonly bbox: Box3;
  readonly blocks: readonly {
    readonly submesh: {
      readonly start: number;
      readonly count: number;
      readonly texture: string | null;
    };
  }[];
  readonly pick: { readonly positions: Float32Array; readonly index: Uint16Array | Uint32Array };
}
interface ObjRecLike {
  readonly matrix: Matrix4;
  readonly px: number;
  readonly pz: number;
}
interface ModelRecLike {
  readonly path: string;
  readonly geometry: { readonly lods: readonly (readonly ObjGeoLike[])[] } | null;
  readonly objects: readonly ObjRecLike[];
}

/** Lights per model at most (the brightest clusters: the most glow geometry). */
const MAX_PER_MODEL = 8;

/** One light of a model, in model space. */
interface LocalLight {
  readonly p: Vector3;
  readonly colour: readonly [number, number, number];
}

/** Per model: its lights in model space (`null` = none), computed once its geometry is there. */
const localLights = new WeakMap<object, LocalLight[] | null>();

interface Cluster {
  c: Vector3;
  n: number;
}

/** Groups points into clusters (a window, a lantern): a point joins the first cluster within MERGE of its running centre. */
function addPoint(list: Cluster[], v: Vector3): void {
  const near = list.find((k) => k.c.distanceTo(v) < MERGE);
  if (near) {
    near.n++;
    near.c.lerp(v, 1 / near.n);
  } else list.push({ c: v.clone(), n: 1 });
}

/**
 * The lights of a model. A light object usually holds every window of a house: its vertices are grouped into clusters, each one
 * light, moved out of the building (away from the light object's centre, horizontally). A lamp of our table (lampTable.ts): one light
 * per cluster of its glass block. The GMOBJECT chain as upstream composes it (`StaticObjects.chainsOf`: rigid objects their
 * `localTM`, parents first).
 */
function lightsOf(m: ModelRecLike): LocalLight[] | null {
  if (localLights.has(m)) return localLights.get(m) ?? null;
  const objs = m.geometry?.lods[0];
  if (!objs) return null; // not loaded yet: ask again later
  const chain: Matrix4[] = [];
  for (const o of objs) {
    const local = o.kind === 'rigid' ? o.localTM : new Matrix4();
    const parent = o.parent.kind === 'object' ? chain[o.parent.index ?? -1] : undefined;
    chain.push(parent ? parent.clone().multiply(local) : local.clone());
  }
  const lamp = lampOf(m.path.split('/').pop() ?? m.path);
  const found: { c: Vector3; n: number; colour: readonly [number, number, number] }[] = [];
  const v = new Vector3();
  for (const o of objs) {
    const tm = chain[o.index];
    const p = o.pick.positions;
    const own: Cluster[] = [];
    if (o.light) {
      for (let i = 0; i + 2 < p.length; i += 3)
        addPoint(own, v.set(p[i] ?? 0, p[i + 1] ?? 0, p[i + 2] ?? 0));
      const centre = o.bbox.getCenter(new Vector3());
      for (const k of own) {
        const hx = k.c.x - centre.x;
        const hz = k.c.z - centre.z;
        const h = Math.hypot(hx, hz);
        if (h > 1e-3) {
          k.c.x += (hx / h) * PUSH_OUT;
          k.c.z += (hz / h) * PUSH_OUT;
        }
        if (tm) k.c.applyMatrix4(tm);
        found.push({ ...k, colour: WARM });
      }
    } else if (lamp) {
      for (const b of o.blocks) {
        if (!b.submesh.texture || !lamp.glass.test(b.submesh.texture)) continue;
        const idx = o.pick.index;
        for (
          let i = b.submesh.start;
          i < b.submesh.start + b.submesh.count && i < idx.length;
          i++
        ) {
          const j = (idx[i] ?? 0) * 3;
          addPoint(own, v.set(p[j] ?? 0, p[j + 1] ?? 0, p[j + 2] ?? 0));
        }
      }
      for (const k of own) {
        k.c.y -= LAMP_DROP; // just under the shade: the light falls on the street
        if (tm) k.c.applyMatrix4(tm);
        found.push({ ...k, colour: lamp.colour });
      }
    }
  }
  found.sort((a, b) => b.n - a.n);
  const out = found.slice(0, MAX_PER_MODEL).map((k) => ({ p: k.c, colour: k.colour }));
  const res = out.length > 0 ? out : null;
  localLights.set(m, res);
  return res;
}

interface Found {
  x: number;
  y: number;
  z: number;
  /** Horizontal distance to the camera. */
  d: number;
  colour: readonly [number, number, number];
  /** Its own reach (map effects, worldSfx.ts); RADIUS when absent. */
  radius?: number;
}

const tmp = new Vector3();
let lastPick = -Infinity;
let found: Found[] = [];
let picked = 0;
/** Lights that found their cell full this frame (light x cell pairs, not cells). */
let cellOverflows = 0;
let night = false;
const fade = new EasedValue();

/** `oursEnvironment`: the frame's night flag (upstream's: 21:00 to 6:59). */
export function setNightFlag(n: boolean): void {
  night = n;
}

/** Every light within FADE_OUT of the camera (horizontally), nearest first (5 times a second). */
function pick(cx: number, cz: number): void {
  const map = staticModels() as Map<number, ModelRecLike> | null;
  found = [];
  if (map) {
    const reach = FADE_OUT + 20; // a placed object's pivot may lie a little away from its lights
    for (const m of map.values()) {
      // the model's lights only once one of its objects is in reach (built lazily: building every loaded model's at once is a spike)
      let local: LocalLight[] | null | undefined;
      for (const o of m.objects) {
        if (Math.abs(o.px - cx) > reach || Math.abs(o.pz - cz) > reach) continue;
        local ??= lightsOf(m);
        if (!local) break;
        for (const l of local) {
          tmp.copy(l.p).applyMatrix4(o.matrix);
          const d = Math.hypot(tmp.x - cx, tmp.z - cz);
          if (d + RADIUS < EDGE + PICK_MARGIN)
            found.push({ x: tmp.x, y: tmp.y, z: tmp.z, d, colour: l.colour });
        }
      }
    }
  }
  // the map effects that light (the lodestars; worldSfx.ts)
  for (const l of mapLights()) {
    const d = Math.hypot(l.x - cx, l.z - cz);
    if (d + l.radius < EDGE + PICK_MARGIN)
      found.push({ x: l.x, y: l.y, z: l.z, d, colour: l.colour, radius: l.radius });
  }
  found.sort((a, b) => a.d - b.d);
  picked = found.length;
  found.length = Math.min(found.length, MAX_LIGHTS);
}

/** One light of this frame, as the shaders get it (THREE space; colour x strength x fade). */
export interface FrameLight {
  x: number;
  y: number;
  z: number;
  radius: number;
  r: number;
  g: number;
  b: number;
}

/** The lights of this frame into the data texture, and the grid around the camera (every frame: effect lights move). */
function upload(lights: readonly FrameLight[], cx: number, cz: number): void {
  const data = dataTex.image.data as Float32Array;
  lights.forEach((l, i) => {
    const p = i * 4;
    data[p] = l.x;
    data[p + 1] = l.y;
    data[p + 2] = l.z;
    data[p + 3] = l.radius;
    const q = (MAX_LIGHTS + i) * 4;
    data[q] = l.r;
    data[q + 1] = l.g;
    data[q + 2] = l.b;
  });
  // the grid: snapped to the nearest whole cell so a cell keeps its place while the camera moves (every edge >= EDGE away)
  const ox = Math.round(cx / CELL - CELLS / 2) * CELL;
  const oz = Math.round(cz / CELL - CELLS / 2) * CELL;
  const grid = pointUniforms.uOursPLGrid.value;
  grid[0] = ox;
  grid[1] = oz;
  const cells = data;
  cells.fill(-1, GRID_ROW * MAX_LIGHTS * 4);
  count.fill(0);
  cellOverflows = 0;
  lights.forEach((l, i) => {
    // every cell whose square the light reaches. A full cell keeps the lights that give it the most (brightness x falloff at the cell's
    // nearest point), not the first ones in the list: that order follows the camera and changes at each re-pick (review batch 3: 4 m
    // seams in pools and lights blinking on a lit street; 6-7 cells full at flaris-house-lights)
    const R = l.radius;
    const bright = Math.max(l.r, l.g, l.b);
    const x0 = Math.max(0, Math.floor((l.x - R - ox) / CELL));
    const x1 = Math.min(CELLS - 1, Math.floor((l.x + R - ox) / CELL));
    const z0 = Math.max(0, Math.floor((l.z - R - oz) / CELL));
    const z1 = Math.min(CELLS - 1, Math.floor((l.z + R - oz) / CELL));
    for (let gz = z0; gz <= z1; gz++) {
      for (let gx = x0; gx <= x1; gx++) {
        const nx = Math.max(ox + gx * CELL, Math.min(l.x, ox + (gx + 1) * CELL));
        const nz = Math.max(oz + gz * CELL, Math.min(l.z, oz + (gz + 1) * CELL));
        const dn = Math.hypot(l.x - nx, l.z - nz);
        if (dn > R) continue;
        const f = 1 - dn / R;
        const score = bright * f * f;
        const c = gz * CELLS + gx;
        const n = count[c] ?? 0;
        let slot = n;
        if (n >= PER_CELL) {
          cellOverflows++;
          // replace the weakest, if this one gives more
          slot = 0;
          for (let k = 1; k < PER_CELL; k++)
            if ((cellScore[c * PER_CELL + k] ?? 0) < (cellScore[c * PER_CELL + slot] ?? 0))
              slot = k;
          if ((cellScore[c * PER_CELL + slot] ?? 0) >= score) continue;
        } else count[c] = n + 1;
        cellScore[c * PER_CELL + slot] = score;
        // texel ((gz % 8) * GRID_TEXELS + gx * PER_CELL / 4 + slot / 4, GRID_ROW + gz / 8), channel slot % 4
        const tx = (gz % GRID_PER_ROW) * GRID_TEXELS + gx * (PER_CELL / 4) + (slot >> 2);
        const ty = GRID_ROW + Math.floor(gz / GRID_PER_ROW);
        cells[(ty * MAX_LIGHTS + tx) * 4 + (slot & 3)] = i;
      }
    }
  });
  dataTex.needsUpdate = true;
  pointUniforms.uOursPLN.value = lights.length;
}

const count = new Uint8Array(CELLS * CELLS);
/** Each cell slot's contribution (for keeping the strongest lights in a full cell). */
const cellScore = new Float32Array(CELLS * CELLS * PER_CELL);
const frameLights: FrameLight[] = [];
/** The first `staticCount` of this frame's lights are night lights (bloom draws halos for those only). */
let staticCount = 0;
let dynamicCount = 0;

/**
 * Every frame, from our shadow pass hook (it has the camera): the night lights (eased with the night) and the effect lights
 * (effectLight.ts: moving, so the grid is built every frame).
 */
export function updatePointLights(camera: Vector3): void {
  const o = oursGraphics().effective();
  const f = fade.step(o.pointLights && night ? 1 : 0);
  const dynamic = o.effectLight ? effectLights(camera) : [];
  frameLights.length = 0;
  if (f >= 0.01) {
    const t = performance.now();
    if (t - lastPick > 200) {
      lastPick = t;
      pick(camera.x, camera.z);
    }
    // darker nights (nightDark.ts): the lamps rise a little, as eyes adapt, so their pools keep their brightness on the darker ground
    const s = pointStrength(o.pointLevel) * f * BOOST * (1 + 0.6 * oursNightDark());
    const room = MAX_LIGHTS - Math.min(dynamic.length, MAX_LIGHTS / 4);
    for (const l of found) {
      if (frameLights.length >= room) break;
      // full strength near the camera, smoothly gone before its rim reaches the grid's edge (from the camera of this frame: no step
      // when the set is picked again)
      const r = l.radius ?? RADIUS;
      const w = rimFade(Math.hypot(l.x - camera.x, l.z - camera.z), r) * s;
      if (w <= 0) continue;
      frameLights.push({
        x: l.x,
        y: l.y,
        z: l.z,
        radius: r,
        r: l.colour[0] * w,
        g: l.colour[1] * w,
        b: l.colour[2] * w,
      });
    }
  }
  staticCount = frameLights.length;
  for (const l of dynamic) {
    if (frameLights.length >= MAX_LIGHTS) break;
    frameLights.push(l);
  }
  dynamicCount = frameLights.length - staticCount;
  if (frameLights.length === 0) {
    pointUniforms.uOursPLN.value = 0;
    return;
  }
  upload(frameLights, camera.x, camera.z);
}

/** For bloom (viewPasses.ts): whether anything glows this frame: upstream's night (its night-only light meshes show) or night lights
 * still fading out. */
export function glowsNow(): boolean {
  return night || staticCount > 0;
}

/** For bloom's halos (bloom.ts): this frame's NIGHT lights (data texture rows: position + reach, then colour x strength x fade). */
export function pointLightData(): { count: number; data: Float32Array } {
  return { count: staticCount, data: dataTex.image.data as Float32Array };
}

/** Probe. */
export function pointDebug(): {
  night: boolean;
  on: number;
  nearby: number;
  cellOverflows: number;
  effects: number;
  lights: number[][];
  map: number[][];
} {
  return {
    night,
    on: pointUniforms.uOursPLN.value,
    nearby: picked,
    cellOverflows,
    effects: dynamicCount,
    lights: found
      .slice(0, 12)
      .map((l) => [l.x, -l.z, l.y, l.d].map((v) => Math.round(v * 10) / 10)),
    // the map effects' lights (worldSfx.ts): x, z (LH), y, reach
    map: mapLights().map((l) => [l.x, -l.z, l.y, l.radius].map((v) => Math.round(v * 10) / 10)),
  };
}

/** Probe: the loaded models that have light objects, per LOD group, with how often each is placed. */
export function pointModels(grep?: string): string[] {
  const map = staticModels() as Map<number, ModelRecLike & { path: string }> | null;
  if (!map) return [];
  const re = grep ? new RegExp(grep, 'i') : null;
  const out: string[] = [];
  for (const m of map.values()) {
    const g = m.geometry;
    if (!g || (re && !re.test(m.path))) continue;
    const per = g.lods.map((l) => l.filter((o) => o.light).length);
    if (per.some((n) => n > 0))
      out.push(
        `${m.path.split('/').pop() ?? m.path} lights/lod=${per.join(',')} placed=${String(m.objects.length)} local=${String(lightsOf(m)?.length ?? 0)}`,
      );
  }
  return out;
}

/** Probe: test values for the reach and a strength factor. */
export function pointTune(radius?: number, boost?: number): { radius: number; boost: number } {
  if (radius !== undefined) RADIUS = radius;
  if (boost !== undefined) BOOST = boost;
  return { radius: RADIUS, boost: BOOST };
}
