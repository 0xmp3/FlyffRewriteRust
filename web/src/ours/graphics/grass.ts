// Ours, not upstream's: grass around the character (Upgrades -> Nature "Grass"; began as a test the user asked for on 2026-12-14, "a small
// test to see how that grass would look before ... deciding all grass in the world needs it"; the store key keeps its name `grassTest`).
//
// Flyff has no grass geometry: grass is a painted ground texture (25 of the 223 `Terrain.inc` textures: `ground_lawn*`, `*Grass*`,
// `rustia_lawn01`, ...). Grass grows where those textures are painted, only around the point the camera looks at (the character):
//
//   - where: the land's own splat data (per 8 x 8-cell patch the enabled layers, the first one the base, the others blended by their
//     128 x 128 alpha maps) composed like the ground shader does, keeping the share of the grass layers; from 30 % grass on (`growChance`),
//     so painted roads, plazas and sand stay clear and the grass thins out where the paint does; none inside the footprints of houses and
//     props;
//   - two styles: 0 = our blades (seven tapered blades per tuft, coloured like the grass texture under the root, lit like the ground:
//     its light, light map, our sun and cloud shadows, sky tint, night lights and fog), 1 = the game's own clump models (`MaCoPrGr07` x 4,
//     drawn by us with upstream's geometry and material: the model shader's light, our shadows, wind and wetness);
//   - wind: the trees' wind (wind.ts: direction, rolling gusts);
//   - the edge: both dissolve in (a screen-door dither) over the outer part of their range, measured from the LIVE look-at point
//     every frame, while their places are re-scattered in 4 m steps over a disc 4 m larger: nothing appears at once (B38) and nothing
//     grows in front of the player (B58, a shrink did); clumps on a slope have their base sheared onto it (B57).
//
// No upstream code is touched: it runs from our per-frame hook (sunShadow.ts) and reads the terrain through our reference to it
// (terrainRef.ts); the blades live in upstream's terrain scene (its pass draws the whole scene), the clumps in the model scene.

import {
  BufferAttribute,
  DoubleSide,
  GLSL3,
  InstancedBufferAttribute,
  InstancedBufferGeometry,
  Mesh,
  NearestFilter,
  OrthographicCamera,
  PlaneGeometry,
  RawShaderMaterial,
  RGBAFormat,
  Scene,
  type BufferGeometry,
  type Texture,
  UnsignedByteType,
  type WebGLRenderer,
  WebGLRenderTarget,
} from 'three';
import { Matrix4, Vector3 } from 'three';
import type { PassContext } from '../../render/passes';
import { staticModels, staticObjects } from '../agent/statics';
import { releaseInstancedGeometry } from '../../render/gl/instancing';
import { worldMatrixThree, writeInstance } from '../../render/objects/placement';
import { Prio } from '../../workers/priority';
import { CLOUD_SHADOW_GLSL, cloudShadowUniforms } from './cloudShadow';
import { clumpFadeUniforms } from './grassFade';
import { pixelUniforms } from './pixelLight';
import { POINT_LIGHT_GLSL, pointUniforms } from './pointLights';
import { skyUniforms } from './skyLight';
import { SUN_FRAGMENT_GLSL, sunUniforms } from './sunShadow';
import { terrainScenes } from './terrainRef';
import { oursGraphics } from './store';
import { GUST_GLSL, tagSway, windUniforms } from './wind';

/** Metres around the look-at point where blades are seen (they shrink away over the outer 30 %). */
const RADIUS = 28;
/** Tufts per square metre where the grass paint is full. */
const DENSITY = 9;
/** Re-scatter when the look-at point moved this far (metres); the scattered disc is this much larger than the seen one. */
const MOVE = 4;
const MAP_SIZE = 128;
const PATCHES = 16;
const BLADES = 7;
/** Frames between checks whether data that was missing at the last scatter has arrived (lands, splat textures, prop models). */
const RETRY_FRAMES = 30;

// ---- what upstream's terrain holds (read only)
interface LandLike {
  readonly x: number;
  readonly z: number;
  readonly data: {
    readonly layers: readonly {
      readonly textureId: number;
      readonly patchMask: readonly number[];
    }[];
    readonly alpha: Uint8Array;
    readonly lightRgb: Uint8Array;
  };
  readonly materials: readonly {
    readonly uniforms: Record<string, { value: unknown }>;
  }[];
}
interface TerrainLike {
  readonly scene: Scene;
  readonly field: { heightAt(x: number, z: number): number; readonly mpu: number };
  readonly lands: Map<number, LandLike>;
  readonly deps: {
    readonly assets: { readonly registry: { terrainFile(id: number): string | null } };
  };
}

/** The slider step 0..10 to the tuft height in metres (step 5 = 0.38 m; the user, 2026-12-14: "bring up the height a little"). */
export function grassHeight(level: number): number {
  return 0.08 + 0.06 * Math.min(10, Math.max(0, Math.round(level)));
}

// ---- the average colour of a terrain texture layer (an array texture slice), read once on the GPU
const AVG = 8;
let avg: {
  scene: Scene;
  cam: OrthographicCamera;
  mat: RawShaderMaterial;
  rt: WebGLRenderTarget;
  px: Uint8Array;
} | null = null;
/** Per texture slice its average colour; a black read (texture not filled yet) is not kept and is read again later. */
const colours = new Map<string, [number, number, number]>();

function sliceColour(
  r: WebGLRenderer,
  tex: Texture,
  slice: number,
): [number, number, number] | null {
  const key = `${tex.uuid}#${String(slice)}`;
  const known = colours.get(key);
  if (known) return known;
  if (!avg) {
    const mat = new RawShaderMaterial({
      glslVersion: GLSL3,
      vertexShader: `precision highp float;
in vec3 position;
void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }`,
      fragmentShader: `precision highp float;
precision highp sampler2DArray;
uniform sampler2DArray uArr;
uniform float uSlice;
layout(location = 0) out highp vec4 o;
void main() { o = textureLod(uArr, vec3(gl_FragCoord.xy / ${AVG.toFixed(1)}, uSlice), 0.0); }`,
      uniforms: { uArr: { value: null }, uSlice: { value: 0 } },
      depthTest: false,
      depthWrite: false,
    });
    const scene = new Scene();
    const q = new Mesh(new PlaneGeometry(2, 2), mat);
    q.frustumCulled = false;
    scene.add(q);
    avg = {
      scene,
      cam: new OrthographicCamera(-1, 1, 1, -1, 0, 1),
      mat,
      rt: new WebGLRenderTarget(AVG, AVG, {
        format: RGBAFormat,
        type: UnsignedByteType,
        minFilter: NearestFilter,
        magFilter: NearestFilter,
        depthBuffer: false,
        generateMipmaps: false,
      }),
      px: new Uint8Array(AVG * AVG * 4),
    };
  }
  const u = avg.mat.uniforms;
  if (u['uArr']) u['uArr'].value = tex;
  if (u['uSlice']) u['uSlice'].value = slice;
  const prev = r.getRenderTarget();
  r.setRenderTarget(avg.rt);
  r.render(avg.scene, avg.cam);
  r.readRenderTargetPixels(avg.rt, 0, 0, AVG, AVG, avg.px);
  r.setRenderTarget(prev);
  let sr = 0;
  let sg = 0;
  let sb = 0;
  for (let i = 0; i < avg.px.length; i += 4) {
    sr += avg.px[i] ?? 0;
    sg += avg.px[i + 1] ?? 0;
    sb += avg.px[i + 2] ?? 0;
  }
  if (sr + sg + sb <= 0) return null;
  const n = AVG * AVG * 255;
  const c: [number, number, number] = [sr / n, sg / n, sb / n];
  colours.set(key, c);
  return c;
}

// ---- per land: the grass share and colour per alpha texel (128 x 128), composed like the ground shader
interface LandGrass {
  readonly w: Float32Array;
  readonly c: Float32Array;
}
/** Per land (weakly: an unloaded land goes with its entry, B53): its grass, or null = none grows there. */
const landGrass = new WeakMap<LandLike, LandGrass | null>();
let landsBuilt = 0;
const grassIds = new Map<number, boolean>();

function isGrass(t: TerrainLike, id: number): boolean {
  let g = grassIds.get(id);
  if (g === undefined) {
    const file = t.deps.assets.registry.terrainFile(id) ?? '';
    g = /lawn|grass/i.test(file.split('/').pop() ?? '');
    grassIds.set(id, g);
  }
  return g;
}

/** The (texture, slice) of layer `li` of a land, from its splat materials (each pass covers `uLayerCount` layers from `uLayerBase`). */
function layerTexture(land: LandLike, li: number): { tex: Texture; slice: number } | null {
  for (const m of land.materials) {
    const u = m.uniforms;
    const base = u['uLayerBase']?.value as number | undefined;
    const count = u['uLayerCount']?.value as number | undefined;
    if (base === undefined || count === undefined || li < base || li >= base + count) continue;
    const bucket = Math.round(
      (u['uLayerBucket']?.value as Float32Array | undefined)?.[li - base] ?? 0,
    );
    const slice = (u['uLayerSlice']?.value as Float32Array | undefined)?.[li - base] ?? 0;
    const tex = u[`uBucket${String(bucket)}`]?.value as Texture | null | undefined;
    return tex ? { tex, slice } : null;
  }
  return null;
}

/** The layers the land's splat passes draw (upstream leaves out layers whose texture failed, and those beyond 64). */
function drawnLayers(land: LandLike): number {
  let n = 0;
  for (const m of land.materials)
    n += (m.uniforms['uLayerCount']?.value as number | undefined) ?? 0;
  return n;
}

/** The land's grass; null = none grows there (for good); undefined = not readable yet (try again later). */
function buildLand(t: TerrainLike, land: LandLike, r: WebGLRenderer): LandGrass | null | undefined {
  const layers = land.data.layers;
  const grassLayers = layers.map((l) => isGrass(t, l.textureId));
  if (!grassLayers.some(Boolean)) return null;
  if (land.materials.length === 0) return undefined; // not drawn yet
  // the passes index the KEPT layers; with one left out (a failed texture) a raw index would read another layer's colour: no grass
  // there rather than wrongly coloured grass (B56)
  if (drawnLayers(land) !== layers.length) return null;
  // the colour of every grass layer (all must be readable, else try again later)
  const cols: ([number, number, number] | null)[] = [];
  for (let li = 0; li < layers.length; li++) {
    if (!grassLayers[li]) {
      cols.push(null);
      continue;
    }
    const lt = layerTexture(land, li);
    if (!lt) return undefined;
    const col = sliceColour(r, lt.tex, lt.slice);
    if (!col) return undefined;
    cols.push(col);
  }
  const N = MAP_SIZE;
  const w = new Float32Array(N * N);
  const c = new Float32Array(N * N * 3);
  const A = land.data.alpha;
  for (let tz = 0; tz < N; tz++) {
    for (let tx = 0; tx < N; tx++) {
      // the patch of this texel (texel = cell * 0.875, so cell = texel / 0.875)
      const px = Math.min(PATCHES - 1, Math.floor(tx / 0.875 / 8));
      const pz = Math.min(PATCHES - 1, Math.floor(tz / 0.875 / 8));
      const p = pz * PATCHES + px;
      let first = -1;
      let gw = 0;
      let cr = 0;
      let cg = 0;
      let cb = 0;
      for (let li = 0; li < layers.length; li++) {
        const mask = layers[li]?.patchMask[p >> 5] ?? 0;
        if (((mask >>> (p & 31)) & 1) === 0) continue;
        const a = first < 0 ? 1 : (A[li * N * N + tz * N + tx] ?? 0) / 255;
        if (first < 0) first = li;
        const col = cols[li];
        const g = grassLayers[li] && col ? a : 0;
        gw = gw * (1 - a) + g;
        cr = cr * (1 - a) + (col ? col[0] * g : 0);
        cg = cg * (1 - a) + (col ? col[1] * g : 0);
        cb = cb * (1 - a) + (col ? col[2] * g : 0);
      }
      // the colour stays weighted by the grass share (premultiplied): blended between texels and divided by the blended share
      // afterwards, so a tuft at the edge of the paint is not darkened by a neighbour without grass
      const i = tz * N + tx;
      w[i] = gw;
      c[i * 3] = cr;
      c[i * 3 + 1] = cg;
      c[i * 3 + 2] = cb;
    }
  }
  landsBuilt++;
  return { w, c };
}

// ---- the footprints of houses and props: no grass grows inside them
//
// Per model once: its triangles within the lowest metre of the model (a tree: the trunk's foot, not the crown; a house: its walls; a
// fence: posts and rails), sampled every ~0.3 m into a 0.5 m occupancy grid in model space. Per scatter: the grid cells of every placed
// object near the centre go into a world grid, where the cell lies on the ground (a bridge over grass does not clear it).
const CELL = 0.5;
interface ObjGeoLike {
  readonly index: number;
  readonly kind: string;
  readonly parent: { readonly kind: string; readonly index?: number };
  readonly localTM: Matrix4;
  readonly pick: { readonly positions: Float32Array; readonly index: Uint16Array | Uint32Array };
}
interface PlacedLike {
  readonly matrix: Matrix4;
  readonly px: number;
  readonly pz: number;
  readonly r: number;
}
interface ModelRecLike {
  readonly geometry: { readonly lods: readonly (readonly ObjGeoLike[])[] } | null;
  readonly objects: readonly PlacedLike[];
}
/** Per model: occupied cells in model space as x, y (the cell's lowest point), z triples; null = nothing low. */
const footprints = new WeakMap<object, Float32Array | null>();

function footprintOf(m: ModelRecLike): Float32Array | null | undefined {
  if (footprints.has(m)) return footprints.get(m);
  const objs = m.geometry?.lods[0];
  if (!objs) return undefined; // not loaded yet
  const chain: Matrix4[] = [];
  for (const o of objs) {
    const local = o.kind === 'rigid' ? o.localTM : new Matrix4();
    const parent = o.parent.kind === 'object' ? chain[o.parent.index ?? -1] : undefined;
    chain.push(parent ? parent.clone().multiply(local) : local.clone());
  }
  const v = new Vector3();
  // the model's lowest point first, then only the triangles that reach into its lowest metre
  let minY = Infinity;
  for (const o of objs) {
    const tm = chain[o.index];
    const p = o.pick.positions;
    for (let j = 0; j + 2 < p.length; j += 3) {
      v.set(p[j] ?? 0, p[j + 1] ?? 0, p[j + 2] ?? 0);
      if (tm) v.applyMatrix4(tm);
      minY = Math.min(minY, v.y);
    }
  }
  const top = minY + 1.0;
  const cells = new Map<number, [number, number, number]>();
  const a = new Vector3();
  const b = new Vector3();
  const c = new Vector3();
  for (const o of objs) {
    const tm = chain[o.index];
    const p = o.pick.positions;
    const idx = o.pick.index;
    const at = (k: number, out: Vector3): Vector3 => {
      const j = k * 3;
      out.set(p[j] ?? 0, p[j + 1] ?? 0, p[j + 2] ?? 0);
      return tm ? out.applyMatrix4(tm) : out;
    };
    for (let i = 0; i + 2 < idx.length; i += 3) {
      at(idx[i] ?? 0, a);
      at(idx[i + 1] ?? 0, b);
      at(idx[i + 2] ?? 0, c);
      if (Math.min(a.y, b.y, c.y) > top) continue;
      // sample the triangle about every 0.3 m (barycentric grid)
      const len = Math.max(a.distanceTo(b), a.distanceTo(c), b.distanceTo(c));
      const n = Math.min(40, Math.max(1, Math.ceil(len / 0.3)));
      for (let s = 0; s <= n; s++) {
        for (let q = 0; q <= n - s; q++) {
          const u = s / n;
          const w = q / n;
          const y = a.y + (b.y - a.y) * u + (c.y - a.y) * w;
          if (y > top) continue;
          const gx = Math.floor((a.x + (b.x - a.x) * u + (c.x - a.x) * w) / CELL);
          const gz = Math.floor((a.z + (b.z - a.z) * u + (c.z - a.z) * w) / CELL);
          const key = (gx + 32768) * 65536 + (gz + 32768);
          const cell = cells.get(key);
          if (!cell) cells.set(key, [(gx + 0.5) * CELL, y, (gz + 0.5) * CELL]);
          else if (y < cell[1]) cell[1] = y;
        }
      }
    }
  }
  const out = cells.size > 0 ? new Float32Array([...cells.values()].flat()) : null;
  footprints.set(m, out);
  return out;
}

/** Set by `blockedCells` when a prop model near the centre had not loaded yet (its footprint is missing: try again later). */
let footprintsMissing = false;

/** The world cells (LH, CELL metres) where something stands on the ground within `radius` of (cx, cz). */
function blockedCells(t: TerrainLike, cx: number, cz: number, radius: number): Set<number> {
  const out = new Set<number>();
  footprintsMissing = false;
  const map = staticModels() as Map<number, ModelRecLike> | null;
  if (!map) return out;
  const v = new Vector3();
  for (const m of map.values()) {
    for (const o of m.objects) {
      // THREE space: z mirrored
      if (Math.hypot(o.px - cx, -o.pz - cz) > radius + o.r + 2) continue;
      const fp = footprintOf(m);
      if (fp === undefined) footprintsMissing = true;
      if (!fp) continue;
      for (let i = 0; i + 2 < fp.length; i += 3) {
        v.set(fp[i] ?? 0, fp[i + 1] ?? 0, fp[i + 2] ?? 0).applyMatrix4(o.matrix);
        const x = v.x;
        const z = -v.z;
        // only where the object's foot is near the ground (not a bridge or a sign high above it)
        if (Math.abs(v.y - t.field.heightAt(x, z)) > 1.2) continue;
        // the cell and its 8 neighbours (a little margin round walls and posts)
        const gx = Math.floor(x / CELL);
        const gz = Math.floor(z / CELL);
        for (let dz = -1; dz <= 1; dz++)
          for (let dx = -1; dx <= 1; dx++) out.add((gx + dx) * 65536 + (gz + dz));
      }
    }
  }
  return out;
}

// ---- the tuft: seven tapered blades around the root, each two segments (y 0..1; x across; z the bend side)
function tuftGeometry(): InstancedBufferGeometry {
  const pos: number[] = [];
  const idx: number[] = [];
  for (let b = 0; b < BLADES; b++) {
    const ang = (b / BLADES) * Math.PI * 2 + 0.4 * b;
    const lean = 0.18 + 0.12 * ((b * 7) % 3);
    const off = 0.06 * (b % 2 === 0 ? 1 : -0.7);
    const ca = Math.cos(ang);
    const sa = Math.sin(ang);
    const h = 0.75 + (0.25 * ((b * 5) % 3)) / 2;
    const base = pos.length / 3;
    const rows: [number, number][] = [
      [0, 0.05],
      [0.55, 0.03],
      [1, 0.0],
    ];
    for (const [y, half] of rows) {
      // the blade's own frame: across (ca, sa), leaning out along (-sa, ca)
      const out = lean * y * y + off;
      for (const s of [-1, 1]) {
        const ax = half * s;
        pos.push(ca * ax - sa * out, y * h, sa * ax + ca * out);
      }
    }
    idx.push(base, base + 1, base + 2, base + 1, base + 3, base + 2, base + 2, base + 3, base + 4);
  }
  const g = new InstancedBufferGeometry();
  g.setAttribute('position', new BufferAttribute(new Float32Array(pos), 3));
  g.setIndex(idx);
  // the buffers hold the largest disc there can be (three keeps the instance limit of a geometry's first draw: a buffer grown later
  // drew only its old size, B47)
  const cap = BLADE_CAPACITY;
  g.setAttribute('aRoot', new InstancedBufferAttribute(new Float32Array(cap * 4), 4));
  g.setAttribute('aSize', new InstancedBufferAttribute(new Float32Array(cap * 4), 4));
  g.setAttribute('aCol', new InstancedBufferAttribute(new Float32Array(cap * 3), 3));
  g.setAttribute('aLm', new InstancedBufferAttribute(new Float32Array(cap * 3), 3));
  g.instanceCount = 0;
  return g;
}

/** Tufts the scattered disc can hold at most: every grid point of it grown (about 29 000). */
const BLADE_CAPACITY = 1 << Math.ceil(Math.log2(Math.PI * (RADIUS + MOVE + 1) ** 2 * DENSITY));

// built on first use: sunShadow.ts imports this module, so the shader parts it imports must not be read while the modules load
const vertex = (): string => /* glsl */ `
precision highp float;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform vec3 uDif;
uniform vec3 uAmb;
uniform vec3 uAmbRender;
uniform vec3 uLightDir;
uniform vec2 uFogRange;
uniform vec3 uCam;
uniform float uHeight;
uniform float uOursWind;
uniform float uOursWindTime;
uniform vec2 uOursWindDir;
uniform vec2 uOursGust;
uniform mat4 uOursSunMatrix;
uniform mat4 uOursSunMatrixN;
uniform float uOursSkyLight;   // skyLight.ts
uniform vec3 uOursSkyTint;
uniform float uOursBaked;      // pixelLight.ts: the baked light map's strength and its neutral value
uniform float uOursBakedMid;
in vec3 position;
in vec4 aRoot;   // x y z (THREE), yaw
in vec4 aSize;   // height factor, width factor, phase, unused
in vec3 aCol;    // the grass texture colour under the root
in vec3 aLm;     // the light map under the root
out vec3 vCol;
out float vFog;
out float vKeep;
out vec3 vSun;
out vec3 vSunN;
out float vShare;
out float vCloud;
${GUST_GLSL}
${CLOUD_SHADOW_GLSL}
${POINT_LIGHT_GLSL}
void main() {
  float y = position.y;
  float yaw = aRoot.w;
  float cy = cos(yaw);
  float sy = sin(yaw);
  vec3 p = vec3(position.x * aSize.y, y, position.z * aSize.y);
  p = vec3(cy * p.x - sy * p.z, p.y, sy * p.x + cy * p.z);
  // dissolve in towards the edge, from the live look-at point (the disc was scattered ${String(MOVE)} m wider); a shrink made the grass
  // visibly grow in front of the player (B58)
  float d = length(aRoot.xz - uCam.xz);
  vKeep = 1.0 - smoothstep(${(RADIUS * 0.7).toFixed(1)}, ${RADIUS.toFixed(1)}, d);
  if (vKeep <= 0.0) {
    // past the edge (the outer ring of the scattered disc): the whole tuft collapses, no light or wind worked out for it
    gl_Position = vec4(0.0, 0.0, 2.0, 1.0);
    return;
  }
  float s = uHeight * aSize.x;
  p *= s;
  // wind: the trees' gusts (wind.ts oursGustAt), bending with the square of the height; blades keep a breeze with the switch off; the
  // tip dips as it bends, keeping the blade's length (a storm no longer stretches blades into streaks, B44)
  vec2 dir = uOursWindDir;
  float gust = oursGustAt(aRoot.xz);
  float str = 0.35 + max(uOursWind, 0.6) * (0.3 + 0.7 * gust * gust);
  float osc = sin(uOursWindTime * 2.31 + aSize.z) + 0.4 * sin(uOursWindTime * 3.73 + aSize.z * 1.7);
  vec2 bend = dir * (y * y) * s * 0.35 * str * (0.6 + 0.4 * osc);
  p.xz += bend;
  p.y -= min(dot(bend, bend) / (2.0 * max(p.y, 0.02)), 0.6 * p.y);
  vec3 wp = aRoot.xyz + p - vec3(0.0, 0.03, 0.0);
  vec4 mv = modelViewMatrix * vec4(wp, 1.0);
  gl_Position = projectionMatrix * mv;
  // lit like the ground below it (terrainPatch.ts, the blade's normal taken as up), once per tuft at its root: stage 0 x stage 1 x 2
  // with the baked map's strength, the night lights added, the sky tint on the shade (B52); darker at the root, lighter at the tip
  vec3 root = aRoot.xyz + vec3(0.0, 0.3, 0.0);
  vec3 amb = uAmb + uAmbRender;
  vec3 lit = amb + uDif * max(0.0, -uLightDir.y);
  vec3 light = clamp(lit, 0.0, 1.0);
  vec3 lm = mix(vec3(uOursBakedMid), aLm, uOursBaked);
  vec3 pl = uOursPLN > 0.0 ? oursPointLight(root, vec3(0.0, 1.0, 0.0)) : vec3(0.0);
  vec3 c = min(2.0 * min(aCol * light, 1.0) * lm + aCol * pl, 1.0);
  vShare = clamp(dot(amb, vec3(1.0)) / max(dot(lit, vec3(1.0)), 1e-4), 0.0, 1.0);
  if (uOursSkyLight > 0.0) {
    float lmShade = clamp(1.0 - 2.0 * dot(lm, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    c *= mix(vec3(1.0), uOursSkyTint, max(vShare, lmShade));
  }
  // our sun shadow at the root (lifted clear of the ground), read per pixel: a shadow-map lookup in this vertex shader lost the WebGL
  // context on ANGLE / D3D11 (2026-12-15); the cloud shadow at the root, here
  vSun = (uOursSunMatrix * vec4(root, 1.0)).xyz;
  vSunN = (uOursSunMatrixN * vec4(root, 1.0)).xyz;
  vCloud = oursCloudLight(root);
  vCol = c * mix(0.62, 1.18, y);
  vFog = clamp((uFogRange.y - length(mv.xyz)) / (uFogRange.y - uFogRange.x), 0.0, 1.0);
}
`;

const fragment = (): string => /* glsl */ `
precision highp float;
uniform vec3 uFogColor;
in vec3 vCol;
in float vFog;
in float vKeep;
in vec3 vSun;
in vec3 vSunN;
in float vShare;
in float vCloud;
layout(location = 0) out highp vec4 fragColor;
${SUN_FRAGMENT_GLSL}
void main() {
  // the edge: a screen-door dissolve (interleaved gradient noise), as the clumps and Object range's edge
  if (fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) >= vKeep) discard;
  vec3 c = min(vCol, 1.0);
  // one visibility from our sun shadow and the clouds, as the ground: a shadowed blade keeps (the way to) its ambient share
  float vis = vCloud;
  if (uOursSunOn > 0.5) vis *= oursSunVisible2(vSunN, vSun);
  if (vis < 1.0) c *= mix(1.0, mix(1.0, vShare, uOursSunOn > 0.5 ? uOursSunDark : 0.85), 1.0 - vis);
  fragColor = vec4(mix(uFogColor, c, vFog), 1.0);
}
`;

// ---- the blades
let mesh: Mesh<InstancedBufferGeometry, RawShaderMaterial> | null = null;
let owner: TerrainLike | null = null;
let lastX = Number.NaN;
let lastZ = Number.NaN;
let tufts = 0;
let bladeMs = 0;
/** What the last scatter of either style saw (lands resident, footprints or splat colours still missing): see `retryDue`. */
let seenLands = -1;
let dataMissing = false;
let sinceScatter = 0;
const camUniform: [number, number, number] = [0, 0, 0];

/** A land with splat materials: its light and fog uniform objects are shared by all the ground (they follow the hour). */
function envLand(t: TerrainLike): LandLike | null {
  for (const land of t.lands.values()) if (land.materials[0]) return land;
  return null;
}

function ensureMesh(
  t: TerrainLike,
  envFrom: Record<string, { value: unknown }>,
): Mesh<InstancedBufferGeometry, RawShaderMaterial> {
  if (mesh && owner === t) return mesh;
  releaseBlades();
  const mat = new RawShaderMaterial({
    name: 'ours-grass',
    glslVersion: GLSL3,
    vertexShader: vertex(),
    fragmentShader: fragment(),
    // the ground's own light and fog uniforms (shared objects: they follow the hour), the trees' wind, our shadows and light
    uniforms: {
      uDif: envFrom['uDif'] ?? { value: [1, 1, 1] },
      uAmb: envFrom['uAmb'] ?? { value: [0.5, 0.5, 0.5] },
      uAmbRender: envFrom['uAmbRender'] ?? { value: [0, 0, 0] },
      uLightDir: envFrom['uLightDir'] ?? { value: [0, -1, 0] },
      uFogRange: envFrom['uFogRange'] ?? { value: [1000, 2000] },
      uFogColor: envFrom['uFogColor'] ?? { value: [1, 1, 1] },
      uCam: { value: camUniform },
      uHeight: { value: 0.38 },
      ...windUniforms,
      ...sunUniforms,
      ...skyUniforms,
      ...pixelUniforms,
      ...pointUniforms,
      ...cloudShadowUniforms,
    },
    side: DoubleSide,
  });
  mesh = new Mesh(tuftGeometry(), mat);
  mesh.frustumCulled = false;
  mesh.matrixAutoUpdate = false;
  mesh.name = 'ours:grass';
  t.scene.add(mesh);
  owner = t;
  lastX = Number.NaN;
  return mesh;
}

/** Blades off (another style, the switch off, a new terrain): nothing kept, the old world's terrain not held (B53). */
function releaseBlades(): void {
  if (mesh) {
    mesh.removeFromParent();
    mesh.geometry.dispose();
    mesh.material.dispose();
  }
  mesh = null;
  owner = null;
  lastX = Number.NaN;
  tufts = 0;
}

/** A hash of two integers to [0, 1). */
function hash(a: number, b: number, k: number): number {
  let h = (Math.imul(a, 374761393) + Math.imul(b, 668265263) + Math.imul(k, 2246822519)) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  h ^= h >>> 16;
  return (h >>> 0) / 4294967296;
}

/** What the ground holds at a point (LH), written by `groundAt`: its land, the grass data, the paint share, the alpha texel and blend. */
const G = {
  land: null as LandLike | null,
  lg: null as LandGrass | null,
  w: 0,
  k0: 0,
  ax: 0,
  az: 0,
};

const landKey = (lx: number, lz: number): number => lx * 4096 + lz;

/** Fills `G` for the point (LH); false where nothing grows (no land, no grass there, or its data not readable yet). */
function groundAt(
  t: TerrainLike,
  landsByKey: Map<number, LandLike>,
  x: number,
  z: number,
  r: WebGLRenderer,
): boolean {
  const mpu = t.field.mpu;
  const lx = Math.floor(x / (mpu * MAP_SIZE));
  const lz = Math.floor(z / (mpu * MAP_SIZE));
  const land = landsByKey.get(landKey(lx, lz));
  if (!land) return false;
  let lg = landGrass.get(land);
  if (lg === undefined) {
    const built = buildLand(t, land, r);
    if (built === undefined) {
      dataMissing = true; // its splat textures are not readable yet: the scatter is tried again (B51)
      return false;
    }
    landGrass.set(land, built);
    lg = built;
  }
  if (!lg) return false;
  // the alpha texel under the point (texel = cell * 0.875), bilinear
  const fx = (x / mpu - lx * MAP_SIZE) * 0.875;
  const fz = (z / mpu - lz * MAP_SIZE) * 0.875;
  const tx = Math.min(MAP_SIZE - 2, Math.max(0, Math.floor(fx)));
  const tz = Math.min(MAP_SIZE - 2, Math.max(0, Math.floor(fz)));
  G.land = land;
  G.lg = lg;
  G.ax = fx - tx;
  G.az = fz - tz;
  G.k0 = tz * MAP_SIZE + tx;
  G.w = bilinear(lg.w, G.k0, 1, 0, G.ax, G.az);
  return true;
}

function bilinear(
  arr: ArrayLike<number>,
  k0: number,
  stride: number,
  ch: number,
  ax: number,
  az: number,
): number {
  return (
    (arr[k0 * stride + ch] ?? 0) * (1 - ax) * (1 - az) +
    (arr[(k0 + 1) * stride + ch] ?? 0) * ax * (1 - az) +
    (arr[(k0 + MAP_SIZE) * stride + ch] ?? 0) * (1 - ax) * az +
    (arr[(k0 + MAP_SIZE + 1) * stride + ch] ?? 0) * ax * az
  );
}

/** The paint's soft edge (4 m texels) would scatter single tufts onto the stone next to a lawn: grow from 30 % grass on. */
function growChance(w: number): number {
  const wk = Math.min(1, Math.max(0, (w - 0.3) / 0.6));
  return wk * wk * (3 - 2 * wk);
}

function landsByKeyOf(t: TerrainLike): Map<number, LandLike> {
  const m = new Map<number, LandLike>();
  for (const land of t.lands.values()) m.set(landKey(land.x, land.z), land);
  return m;
}

/** Starts a scatter's bookkeeping: what is resident now (a later change re-scatters, B51). */
function scatterBegins(t: TerrainLike): void {
  seenLands = t.lands.size;
  dataMissing = false;
  sinceScatter = 0;
}

/** Retries since the last move: a model or texture that never arrives (a failed load) stops them after ~10 s. */
let retries = 0;

/** Re-scatter in place: lands came or went, or data missing at the last scatter may have arrived (checked every RETRY_FRAMES). */
function retryDue(t: TerrainLike): boolean {
  sinceScatter++;
  if (t.lands.size !== seenLands) return true;
  if (!dataMissing || sinceScatter < RETRY_FRAMES || retries >= 20) return false;
  retries++;
  return true;
}

/** A scatter because the centre moved (or the first): the retries start again. */
function moved(): void {
  retries = 0;
}

function scatter(
  t: TerrainLike,
  m: Mesh<InstancedBufferGeometry, RawShaderMaterial>,
  cx: number,
  cz: number,
  r: WebGLRenderer,
): void {
  const t0 = performance.now();
  scatterBegins(t);
  const SR = RADIUS + MOVE;
  const step = 1 / Math.sqrt(DENSITY);
  const g = m.geometry;
  const attr = (name: string): InstancedBufferAttribute =>
    g.getAttribute(name) as InstancedBufferAttribute;
  const aRoot = attr('aRoot');
  const aSize = attr('aSize');
  const aCol = attr('aCol');
  const aLm = attr('aLm');
  const roots = aRoot.array as Float32Array;
  const sizes = aSize.array as Float32Array;
  const cols = aCol.array as Float32Array;
  const lms = aLm.array as Float32Array;
  const landsByKey = landsByKeyOf(t);
  const blocked = blockedCells(t, cx, cz, SR);
  if (footprintsMissing) dataMissing = true;
  // LH world coordinates (cz is the LH z)
  const i0 = Math.floor((cx - SR) / step);
  const i1 = Math.ceil((cx + SR) / step);
  const j0 = Math.floor((cz - SR) / step);
  const j1 = Math.ceil((cz + SR) / step);
  let n = 0;
  for (let j = j0; j <= j1 && n < BLADE_CAPACITY; j++) {
    for (let i = i0; i <= i1 && n < BLADE_CAPACITY; i++) {
      const x = (i + hash(i, j, 1)) * step;
      const z = (j + hash(i, j, 2)) * step;
      if ((x - cx) ** 2 + (z - cz) ** 2 > SR * SR) continue;
      if (blocked.has(Math.floor(x / CELL) * 65536 + Math.floor(z / CELL))) continue;
      if (!groundAt(t, landsByKey, x, z, r)) continue;
      const { land, lg, w, k0, ax, az } = G;
      if (!land || !lg || hash(i, j, 3) >= growChance(w)) continue;
      const y = t.field.heightAt(x, z);
      roots[n * 4] = x;
      roots[n * 4 + 1] = y;
      roots[n * 4 + 2] = -z;
      roots[n * 4 + 3] = hash(i, j, 4) * Math.PI * 2;
      sizes[n * 4] = 0.7 + 0.6 * hash(i, j, 5);
      sizes[n * 4 + 1] = 0.8 + 0.5 * hash(i, j, 6);
      sizes[n * 4 + 2] = hash(i, j, 7) * 6.28;
      const kw = 1 / Math.max(w, 1e-3);
      cols[n * 3] = bilinear(lg.c, k0, 3, 0, ax, az) * kw;
      cols[n * 3 + 1] = bilinear(lg.c, k0, 3, 1, ax, az) * kw;
      cols[n * 3 + 2] = bilinear(lg.c, k0, 3, 2, ax, az) * kw;
      // the light map, bilinear like the colour (B56)
      const L = land.data.lightRgb;
      lms[n * 3] = bilinear(L, k0, 3, 0, ax, az) / 255;
      lms[n * 3 + 1] = bilinear(L, k0, 3, 1, ax, az) / 255;
      lms[n * 3 + 2] = bilinear(L, k0, 3, 2, ax, az) / 255;
      n++;
    }
  }
  for (const [a, size] of [
    [aRoot, 4],
    [aSize, 4],
    [aCol, 3],
    [aLm, 3],
  ] as const) {
    a.clearUpdateRanges();
    if (n > 0) {
      a.addUpdateRange(0, n * size);
      a.needsUpdate = true;
    }
  }
  g.instanceCount = n;
  tufts = n;
  bladeMs = Math.round((performance.now() - t0) * 10) / 10;
}

// ---- style "Game clumps": the game's own grass models (the user's idea, 2026-12-14: the lush clumps the maps place round Flaris trees)
//
// The same places as the blades (painted grass, outside footprints), thinned into patches, each point one of the game's clump models
// (`MaCoPrGr07` and its variants) with its own turn and size. First version (2d73d26) handed them to upstream's StaticObjects as a land of
// our own; the user found them too dense, without visible sway and "disappearing": those models carry the original's fade flag (`trans`:
// an object between the camera and the player fades out), and as placed objects they were culled by distance and re-culled every frame
// (walking 126-130 fps). Now we draw them OURSELVES with upstream's own geometry and material for the model (lighting, texture, fog, our
// model patch: wind, shadows, the Object range fade): our instanced meshes in the model scene, on the group's own layer. Upstream keeps
// the models loaded because our land of its own holds one placement per model, deep underground. Their edge fade is in the model shader
// (grassFade.ts), from the live look-at point.
const CLUMP_MODELS = ['MaCoPrGr07', 'MaCoPrGr07-02', 'MaCoPrGr07-03', 'MaCoPrGr07-04'];
/** Clumps per square metre where the paint is full, before the patches thin them. */
const CLUMP_DENSITY = 0.55; // the user, 2026-12-14: "a tiny bit more density" (was 0.42)
/** Metres around the look-at point where clumps are seen (they shrink away over the outer third). */
const CLUMP_RADIUS = 44;
/** Re-place when the look-at point moved this far (metres): our own buffers, cheap; the placed disc is this much larger. */
const CLUMP_MOVE = 4;
/** Our land's coordinates (outside any world: negative). */
const VX = -7;
const VZ = -7;

interface GroupLike {
  readonly lod: number;
  readonly object: { readonly index: number };
  readonly mesh: Mesh;
  readonly ready: boolean;
}
interface ModelRecLike2 {
  readonly state: string;
  readonly chains: Matrix4[][];
  readonly groups: readonly GroupLike[];
}
interface StaticsLike {
  addLand(
    x: number,
    z: number,
    p: { count: number; ids: Uint32Array; xf: Float32Array },
    landsW: number,
    pr: { prio: number; distance: number },
  ): void;
  removeLand(x: number, z: number, landsW: number): void;
  readonly models: Map<number, ModelRecLike2>;
  readonly deps: {
    readonly registry: { objectModel(i: number): { name: string; file: string | null } | null };
  };
}
/** Our draw of one group of one clump model (it shares the group's vertex buffers and material). */
interface ClumpDraw {
  readonly mesh: Mesh<InstancedBufferGeometry>;
  capacity: number;
}
let clumpOwner: StaticsLike | null = null;
/** The clump models' mdlObj indices for `clumpIdsOf` (null = none in this data; looked up once per statics). */
let clumpIds: number[] | null = null;
let clumpIdsOf: StaticsLike | null = null;
let clumpLast: [number, number] | null = null;
let clumpHeight = -1;
let clumpCount = 0;
/** Per clump model, the placement matrices (THREE, 16 floats each) of its clumps; rewritten into the draws when `clumpDirty`. */
let clumpPlaced = new Map<number, Float32Array>();
let clumpDirty = false;
/** The grass share of the paint under the character at the last re-place (probe: a bare-looking spot that is grassy?). */
let shareHere = -1;
let anchored = false;
const draws = new Map<GroupLike, ClumpDraw>();
/** The last re-place: ms in our scatter, ms writing our buffers (probe). */
let clumpMs: [number, number] = [0, 0];

/** The mdlObj indices of our clump models (looked up once per statics by name; a miss is kept too). */
function clumpIndices(st: StaticsLike): number[] | null {
  if (clumpIdsOf === st) return clumpIds;
  const byName = new Map<string, number>();
  for (let i = 0; i < 4000; i++) {
    const m = st.deps.registry.objectModel(i);
    if (m?.file) byName.set(m.name.toLowerCase(), i);
  }
  const ids = CLUMP_MODELS.map((n) => byName.get(n.toLowerCase())).filter(
    (i): i is number => i !== undefined,
  );
  clumpIds = ids.length > 0 ? ids : null;
  clumpIdsOf = st;
  return clumpIds;
}

function landsWOf(t: TerrainLike): number {
  return (t as unknown as { landsW: number }).landsW;
}

/** Value noise in [0, 1) on a CELL-metre grid (smoothly interpolated): where the clumps gather and where they leave gaps. */
function patchNoise(x: number, z: number, cell: number, k: number): number {
  const fx = x / cell;
  const fz = z / cell;
  const ix = Math.floor(fx);
  const iz = Math.floor(fz);
  const ax = fx - ix;
  const az = fz - iz;
  const sx = ax * ax * (3 - 2 * ax);
  const sz = az * az * (3 - 2 * az);
  const a = hash(ix, iz, k);
  const b = hash(ix + 1, iz, k);
  const c = hash(ix, iz + 1, k);
  const d = hash(ix + 1, iz + 1, k);
  return (a * (1 - sx) + b * sx) * (1 - sz) + (c * (1 - sx) + d * sx) * sz;
}

function hideClumps(): void {
  for (const d of draws.values()) d.mesh.visible = false;
}

/** Our draws go: their vertex buffers and index are upstream's (the model's), only our instance buffers are freed (B48). */
function releaseDraws(): void {
  for (const d of draws.values()) {
    d.mesh.removeFromParent();
    releaseInstancedGeometry(d.mesh.geometry);
  }
  draws.clear();
}

function dropClumps(t: TerrainLike | null): void {
  if (clumpOwner && t && anchored) clumpOwner.removeLand(VX, VZ, landsWOf(t));
  anchored = false;
  releaseDraws();
  clumpLast = null;
  clumpPlaced = new Map();
  clumpCount = 0;
}

/** One placement per clump model, deep underground, in a land of our own: upstream loads the models and keeps their materials current. */
function anchorModels(
  t: TerrainLike,
  st: StaticsLike,
  ids: number[],
  cx: number,
  cz: number,
): void {
  const rec: number[] = [];
  const xf: number[] = [];
  for (const id of ids) {
    rec.push(0, id, 0xffffffff, 0);
    xf.push(cx, -500, cz, 0, 0, 0, 0.01, 0.01, 0.01, 0);
  }
  st.addLand(
    VX,
    VZ,
    { count: ids.length, ids: new Uint32Array(rec), xf: new Float32Array(xf) },
    landsWOf(t),
    { prio: Prio.Near, distance: 0 },
  );
  anchored = true;
}

const clumpTmp = new Matrix4();
const clumpShear = new Matrix4();

function scatterClumps(
  t: TerrainLike,
  ids: number[],
  cx: number,
  cz: number,
  level: number,
  r: WebGLRenderer,
): void {
  const t0 = performance.now();
  scatterBegins(t);
  const SR = CLUMP_RADIUS + CLUMP_MOVE;
  const step = 1 / Math.sqrt(CLUMP_DENSITY);
  const landsByKey = landsByKeyOf(t);
  // the clumps' own reach: with the blades' radius they grew inside houses 30-44 m away (B50)
  const blocked = blockedCells(t, cx, cz, SR);
  if (footprintsMissing) dataMissing = true;
  const perModel = new Map<number, number[]>();
  let count = 0;
  const i0 = Math.floor((cx - SR) / step);
  const i1 = Math.ceil((cx + SR) / step);
  const j0 = Math.floor((cz - SR) / step);
  const j1 = Math.ceil((cz + SR) / step);
  const hs = grassHeight(level) / grassHeight(5);
  shareHere = groundAt(t, landsByKey, cx, cz, r) ? Math.round(G.w * 100) / 100 : 0;
  for (let j = j0; j <= j1; j++) {
    for (let i = i0; i <= i1; i++) {
      const x = (i + hash(i, j, 11)) * step;
      const z = (j + hash(i, j, 12)) * step;
      if (Math.hypot(x - cx, z - cz) > SR) continue;
      if (blocked.has(Math.floor(x / CELL) * 65536 + Math.floor(z / CELL))) continue;
      if (!groundAt(t, landsByKey, x, z, r)) continue;
      // patches: clusters and gaps instead of a carpet (two noise scales)
      const n = 0.65 * patchNoise(x, z, 7, 21) + 0.35 * patchNoise(x, z, 2.5, 22);
      const patch = Math.min(1, Math.max(0, (n - 0.3) / 0.3));
      if (hash(i, j, 13) >= growChance(G.w) * patch) continue;
      const model = ids[Math.floor(hash(i, j, 15) * ids.length)] ?? ids[0] ?? 0;
      const s = (0.6 + 0.45 * hash(i, j, 16)) * (0.55 + 0.45 * patch);
      // the placement (LH position, yaw in degrees, scale) as a THREE matrix, once per clump; each group multiplies its chain in.
      // Taller grass grows taller, its patch only a little wider (B57: the slider scaled the flat clump in all three directions)
      const y = t.field.heightAt(x, z);
      worldMatrixThree(
        {
          pos: [x, y - 0.02, z],
          angle: hash(i, j, 17) * 360,
          angX: 0,
          angZ: 0,
          scale: [s * Math.sqrt(hs), s * hs, s * Math.sqrt(hs)],
        },
        clumpTmp,
      );
      // its base follows the slope (a shear: the blades stay upright, the flat bottom no longer hangs over the downhill side, B57)
      const dx = (t.field.heightAt(x + 0.5, z) - t.field.heightAt(x - 0.5, z)) / 1.0; // dh / dx (x is the same in THREE)
      const dz = -(t.field.heightAt(x, z + 0.5) - t.field.heightAt(x, z - 0.5)) / 1.0; // dh / dz in THREE (z mirrored)
      clumpShear.set(1, 0, 0, 0, dx, 1, dz, -(dx * x + dz * -z), 0, 0, 1, 0, 0, 0, 0, 1);
      clumpTmp.premultiply(clumpShear);
      let l = perModel.get(model);
      if (!l) perModel.set(model, (l = []));
      l.push(...clumpTmp.elements);
      count++;
    }
  }
  clumpPlaced = new Map([...perModel].map(([k, v]) => [k, new Float32Array(v)]));
  clumpCount = count;
  clumpDirty = true;
  clumpMs = [Math.round(performance.now() - t0), clumpMs[1]];
}

const clumpOut = new Float32Array(12);

/** Our instanced geometry for a group of a clump model: the group's own vertex buffers, index and draw range, our instance buffers. */
function clumpGeometry(
  src: BufferGeometry,
  capacity: number,
  chain: Matrix4 | undefined,
): InstancedBufferGeometry {
  const geo = new InstancedBufferGeometry();
  for (const name of ['position', 'normal', 'uv'])
    if (src.hasAttribute(name)) geo.setAttribute(name, src.getAttribute(name));
  if (src.index) geo.setIndex(src.index);
  geo.setDrawRange(src.drawRange.start, src.drawRange.count);
  for (let k = 0; k < 3; k++)
    geo.setAttribute(
      `aInst${String(k)}`,
      new InstancedBufferAttribute(new Float32Array(capacity * 4), 4),
    );
  // plant sway (wind.ts) from the model's foot, class 3 = a plant whose edge fades (grassFade.ts)
  tagSway(geo, 'obj_macoprgr07.o3d', chain);
  const sway = geo.getAttribute('aOursSway') as InstancedBufferAttribute | undefined;
  if (sway) (sway.array as Float32Array)[0] = 3;
  // the Object range edge fade of the model's own placements (objectRange.ts), a copy: our buffers are freed apart from the group's
  const range = src.getAttribute('aOursRange') as InstancedBufferAttribute | undefined;
  if (range)
    geo.setAttribute(
      'aOursRange',
      new InstancedBufferAttribute(
        range.array.slice(),
        range.itemSize,
        range.normalized,
        range.meshPerAttribute,
      ),
    );
  geo.instanceCount = 0;
  return geo;
}

/** Our instanced draws: one per ready LOD-0 group of each clump model, sharing its buffers and material; rewritten when the list changed. */
function drawClumps(st: StaticsLike, scene: Scene): void {
  hideClumps();
  const t0 = performance.now();
  let wrote = false;
  for (const [model, placed] of clumpPlaced) {
    const rec = st.models.get(model);
    if (rec?.state !== 'ready') continue;
    const n = placed.length / 16;
    for (const g of rec.groups) {
      if (g.lod !== 0 || !g.ready) continue;
      const chain = rec.chains[0]?.[g.object.index];
      let d = draws.get(g);
      if (!d) {
        const m = new Mesh(clumpGeometry(g.mesh.geometry, 0, chain), g.mesh.material);
        m.frustumCulled = false;
        m.matrixAutoUpdate = false;
        m.name = 'ours:grass-clumps';
        m.layers.mask = g.mesh.layers.mask; // the group's own layer (B55)
        scene.add(m);
        d = { mesh: m, capacity: 0 };
        draws.set(g, d);
      }
      // the material follows the group's (its texture is bound once it loads)
      d.mesh.material = g.mesh.material;
      if (clumpDirty || d.capacity === 0) {
        if (n > d.capacity) {
          // a NEW geometry: three keeps the instance limit of a geometry's first draw (B47)
          d.capacity = Math.max(256, 1 << Math.ceil(Math.log2(n)));
          const old = d.mesh.geometry;
          d.mesh.geometry = clumpGeometry(g.mesh.geometry, d.capacity, chain);
          releaseInstancedGeometry(old);
        }
        const geo = d.mesh.geometry;
        const a = [0, 1, 2].map(
          (k) =>
            (geo.getAttribute(`aInst${String(k)}`) as InstancedBufferAttribute)
              .array as Float32Array,
        );
        for (let i = 0; i < n; i++) {
          clumpTmp.fromArray(placed, i * 16);
          if (chain) clumpTmp.multiply(chain);
          writeInstance(clumpTmp, clumpOut, 0);
          for (let k = 0; k < 3; k++) a[k]?.set(clumpOut.subarray(k * 4, k * 4 + 4), i * 4);
        }
        for (let k = 0; k < 3; k++) {
          const attr = geo.getAttribute(`aInst${String(k)}`) as InstancedBufferAttribute;
          attr.clearUpdateRanges();
          if (n > 0) attr.addUpdateRange(0, n * 4);
          attr.needsUpdate = n > 0;
        }
        geo.instanceCount = n;
        wrote = true;
      }
      d.mesh.visible = n > 0;
    }
  }
  if (wrote) {
    clumpDirty = false;
    clumpMs = [clumpMs[0], Math.round(performance.now() - t0)];
  }
}

/** Every frame from our shadow pass hook: grows, moves or hides the grass (blades or the game's clumps). */
export function updateGrass(ctx: PassContext): void {
  const o = oursGraphics().effective();
  const t = terrainScenes() as unknown as TerrainLike | null;
  const st = staticObjects() as StaticsLike | null;
  if (st !== clumpOwner) {
    // a new world: its statics are new; our land and draws belonged to the old ones
    releaseDraws();
    clumpOwner = st;
    clumpLast = null;
    clumpPlaced = new Map();
    clumpCount = 0;
    anchored = false;
  }
  const clumps = o.grassTest && o.grassStyle === 1;
  if (!clumps && (clumpLast || anchored)) dropClumps(t);
  if (!o.grassTest || !t || !(t.lands instanceof Map)) {
    releaseBlades();
    hideClumps();
    return;
  }
  // the live centre: what the camera looks at (the character), LH; zoomed out, the camera stands 15-25 m back and grass round the camera
  // faded at the character's feet; turning the camera moved the whole patch (the user, 2026-12-14: grass "disappears as I walk through
  // it / change camera angle")
  const look = (ctx.camera as unknown as { state?: { lookAt?: readonly number[] } }).state?.lookAt;
  const fallback = ctx.camera.camera.position;
  const cx = look ? (look[0] ?? 0) : fallback.x;
  const cz = look ? (look[2] ?? 0) : -fallback.z;
  if (clumps) {
    releaseBlades();
    if (!st) return;
    const ids = clumpIndices(st);
    if (!look || !ids) return;
    if (!anchored) anchorModels(t, st, ids, cx, cz);
    const fade = clumpFadeUniforms.uOursClumpFade.value;
    fade[0] = cx;
    fade[1] = -cz; // THREE z
    fade[2] = CLUMP_RADIUS;
    const away =
      !clumpLast ||
      clumpHeight !== o.grassHeight ||
      Math.hypot(cx - clumpLast[0], cz - clumpLast[1]) > CLUMP_MOVE;
    if (away) moved();
    if (away || retryDue(t)) {
      clumpLast = [cx, cz];
      clumpHeight = o.grassHeight;
      scatterClumps(t, ids, cx, cz, o.grassHeight, ctx.device.renderer);
    }
    drawClumps(st, ctx.scene);
    return;
  }
  hideClumps();
  const env = envLand(t);
  if (!env?.materials[0]) return;
  const m = ensureMesh(t, env.materials[0].uniforms);
  m.visible = true;
  camUniform[0] = cx; // the fade centre, THREE space
  camUniform[2] = -cz;
  const u = m.material.uniforms;
  if (u['uHeight']) u['uHeight'].value = grassHeight(o.grassHeight);
  const away = Number.isNaN(lastX) || Math.hypot(cx - lastX, cz - lastZ) > MOVE;
  if (away) moved();
  if (away || retryDue(t)) {
    lastX = cx;
    lastZ = cz;
    scatter(t, m, cx, cz, ctx.device.renderer);
  }
}

/** Probe. */
export function grassDebug(): {
  tufts: number;
  /** The blades three draws at most (its instance limit, cached at the first draw): below `tufts` = tufts missing (B47). */
  tuftLimit: number | null;
  bladeMs: number;
  clumps: number;
  placeMs: [number, number];
  clumpAt: number[] | null;
  shareHere: number;
  landsBuilt: number;
  grassTextures: number;
  dataMissing: boolean;
} {
  return {
    tufts,
    tuftLimit: mesh
      ? ((mesh.geometry as unknown as { _maxInstanceCount?: number })._maxInstanceCount ?? null)
      : null,
    bladeMs,
    clumps: clumpCount,
    placeMs: clumpMs,
    clumpAt: clumpLast ? [Math.round(clumpLast[0]), Math.round(clumpLast[1])] : null,
    shareHere,
    landsBuilt,
    grassTextures: [...grassIds.values()].filter(Boolean).length,
    dataMissing,
  };
}
