// Ours, not upstream's: a grass TEST patch (the user, 2026-12-14: short tufts with a height slider, "a small test to see how that grass
// would look before ... deciding all grass in the world needs it").
//
// Flyff has no grass geometry: grass is a painted ground texture (25 of the 223 `Terrain.inc` textures: `ground_lawn*`, `*Grass*`,
// `rustia_lawn01`, ...). The test grows short tufts where those textures are painted, only within RADIUS of the camera:
//
//   - where: the land's own splat data (per 8 x 8-cell patch the enabled layers, the first one the base, the others blended by their
//     128 x 128 alpha maps) composed exactly like the ground shader does, keeping the share of the grass layers: a tuft grows with that
//     probability, so painted roads, plazas and sand stay clear and the grass thins out where the paint does;
//   - colour: the average colour of the grass texture(s) under the root (read once per texture on the GPU), lit like the ground
//     (`min(2 * min(tex * light, 1) * lightmap, 1)` with the ground's own light, light map and fog), darker at the root, lighter at the tip;
//   - wind: the same wind as the trees (wind.ts: direction, rolling gusts), the blades bend with the square of their height;
//   - each tuft: seven tapered blades, its size from the "Grass height" slider; it shrinks away towards RADIUS.
//
// No upstream code is touched: it runs from our per-frame hook (sunShadow.ts) and reads the terrain through our reference to it
// (terrainRef.ts); the mesh lives in upstream's terrain scene (its pass draws the whole scene). Not yet: grass under houses and props,
// a density setting. Since 2026-12-14 (the user: "proceed"): taller (0.38 m at step 5), none inside the footprints of houses and props,
// darkened in our sun shadows.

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
  type Texture,
  UnsignedByteType,
  type WebGLRenderer,
  WebGLRenderTarget,
} from 'three';
import { Matrix4, Vector3 } from 'three';
import type { PassContext } from '../../render/passes';
import { staticModels, staticObjects } from '../agent/statics';
import { LAYER } from '../../render/layers';
import { worldMatrixThree, writeInstance } from '../../render/objects/placement';
import { Prio } from '../../workers/priority';
import { SUN_FRAGMENT_GLSL, sunUniforms } from './sunShadow';
import { terrainScenes } from './terrainRef';
import { oursGraphics } from './store';
import { GUST_GLSL, tagSway, windUniforms } from './wind';

/** Metres around the camera that grow grass. */
const RADIUS = 28;
/** Tufts per square metre where the grass paint is full. */
const DENSITY = 9;
/** Re-scatter when the camera moved this far (metres). */
const MOVE = 4;
const MAP_SIZE = 128;
const PATCHES = 16;
const BLADES = 7;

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
const colours = new Map<string, [number, number, number] | null>();

function sliceColour(
  r: WebGLRenderer,
  tex: Texture,
  slice: number,
): [number, number, number] | null {
  const key = `${tex.uuid}#${String(slice)}`;
  const known = colours.get(key);
  if (known !== undefined) return known;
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
  const n = AVG * AVG * 255;
  const c: [number, number, number] | null = sr + sg + sb > 0 ? [sr / n, sg / n, sb / n] : null;
  colours.set(key, c);
  return c;
}

// ---- per land: the grass share and colour per alpha texel (128 x 128), composed like the ground shader
interface LandGrass {
  readonly w: Float32Array;
  readonly c: Float32Array;
}
const landGrass = new Map<LandLike, LandGrass | null>();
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

function buildLand(t: TerrainLike, land: LandLike, r: WebGLRenderer): LandGrass | null {
  const layers = land.data.layers;
  const grassLayers = layers.map((l) => isGrass(t, l.textureId));
  if (!grassLayers.some(Boolean)) return null;
  // the colour of every grass layer (all must be readable, else try again later)
  const cols: ([number, number, number] | null)[] = [];
  for (let li = 0; li < layers.length; li++) {
    if (!grassLayers[li]) {
      cols.push(null);
      continue;
    }
    const lt = layerTexture(land, li);
    if (!lt) return null;
    cols.push(sliceColour(r, lt.tex, lt.slice));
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
  return { w, c };
}

// ---- the footprints of houses and props: no grass grows inside them
//
// Per model once: its triangles within the lowest metre of the model (a tree: the trunk's foot, not the crown; a house: its walls; a
// fence: posts and rails), sampled every ~0.3 m into a 0.5 m occupancy grid in model space. Per scatter: the grid cells of every placed
// object near the camera go into a world grid, where the cell lies on the ground (a bridge over grass does not clear it).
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
  readonly path: string;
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
  // model-space triangles
  const tris: number[] = [];
  let minY = Infinity;
  const v = new Vector3();
  for (const o of objs) {
    const tm = chain[o.index];
    const p = o.pick.positions;
    const idx = o.pick.index;
    for (let i = 0; i + 2 < idx.length; i += 3) {
      for (let k = 0; k < 3; k++) {
        const j = (idx[i + k] ?? 0) * 3;
        v.set(p[j] ?? 0, p[j + 1] ?? 0, p[j + 2] ?? 0);
        if (tm) v.applyMatrix4(tm);
        tris.push(v.x, v.y, v.z);
        minY = Math.min(minY, v.y);
      }
    }
  }
  const cells = new Map<string, [number, number, number]>();
  const top = minY + 1.0;
  for (let t = 0; t + 8 < tris.length; t += 9) {
    const ay = tris[t + 1] ?? 0;
    const by = tris[t + 4] ?? 0;
    const cy = tris[t + 7] ?? 0;
    if (Math.min(ay, by, cy) > top) continue;
    // sample the triangle about every 0.3 m (barycentric grid)
    const ax = tris[t] ?? 0;
    const az = tris[t + 2] ?? 0;
    const bx = tris[t + 3] ?? 0;
    const bz = tris[t + 5] ?? 0;
    const cx = tris[t + 6] ?? 0;
    const cz = tris[t + 8] ?? 0;
    const len = Math.max(
      Math.hypot(bx - ax, by - ay, bz - az),
      Math.hypot(cx - ax, cy - ay, cz - az),
      Math.hypot(cx - bx, cy - by, cz - bz),
    );
    const n = Math.min(40, Math.max(1, Math.ceil(len / 0.3)));
    for (let i = 0; i <= n; i++) {
      for (let j = 0; j <= n - i; j++) {
        const u = i / n;
        const w = j / n;
        const y = ay + (by - ay) * u + (cy - ay) * w;
        if (y > top) continue;
        const x = ax + (bx - ax) * u + (cx - ax) * w;
        const z = az + (bz - az) * u + (cz - az) * w;
        const key = `${String(Math.floor(x / CELL))},${String(Math.floor(z / CELL))}`;
        const c = cells.get(key);
        if (!c)
          cells.set(key, [
            (Math.floor(x / CELL) + 0.5) * CELL,
            y,
            (Math.floor(z / CELL) + 0.5) * CELL,
          ]);
        else if (y < c[1]) c[1] = y;
      }
    }
  }
  const out = cells.size > 0 ? new Float32Array([...cells.values()].flat()) : null;
  footprints.set(m, out);
  return out;
}

/** The world cells (LH, CELL metres) where something stands on the ground near (cx, cz). */
function blockedCells(t: TerrainLike, cx: number, cz: number): Set<number> {
  const out = new Set<number>();
  const map = staticModels() as Map<number, ModelRecLike> | null;
  if (!map) return out;
  const v = new Vector3();
  for (const m of map.values()) {
    for (const o of m.objects) {
      // THREE space: z mirrored
      if (Math.hypot(o.px - cx, -o.pz - cz) > RADIUS + o.r + 2) continue;
      const fp = footprintOf(m);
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

// ---- the tuft: five tapered blades around the root, each two segments (y 0..1; x across; z the bend side)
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
  return g;
}

// built on first use, like the fragment below (wind.ts's gust function)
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
uniform float uRadius;
uniform float uHeight;
uniform float uOursWind;
uniform float uOursWindTime;
uniform vec2 uOursWindDir;
uniform vec2 uOursGust;
uniform mat4 uOursSunMatrix;
uniform mat4 uOursSunMatrixN;
in vec3 position;
in vec4 aRoot;   // x y z (THREE), yaw
in vec4 aSize;   // height factor, width factor, phase, unused
in vec3 aCol;    // the grass texture colour under the root
in vec3 aLm;     // the light map under the root
out vec3 vCol;
out float vFog;
out vec3 vSun;
out vec3 vSunN;
out float vShare;
${GUST_GLSL}
void main() {
  float y = position.y;
  float yaw = aRoot.w;
  float cy = cos(yaw);
  float sy = sin(yaw);
  vec3 p = vec3(position.x * aSize.y, y, position.z * aSize.y);
  p = vec3(cy * p.x - sy * p.z, p.y, sy * p.x + cy * p.z);
  // shrink away towards the edge of the patch
  float d = length(aRoot.xz - uCam.xz);
  float s = uHeight * aSize.x * (1.0 - smoothstep(uRadius * 0.7, uRadius, d));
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
  // lit like the ground below it (the blade's normal taken as up): stage 0 x stage 1 x 2, darker at the root, lighter at the tip
  vec3 light = clamp(uAmb + uAmbRender + uDif * max(0.0, -uLightDir.y), 0.0, 1.0);
  vec3 c = min(2.0 * min(aCol * light, 1.0) * aLm, 1.0);
  // our sun shadow at the root (lifted clear of the ground), and the share of the light a shadowed blade keeps (the ambient's)
  vec4 sw = vec4(aRoot.xyz + vec3(0.0, 0.3, 0.0), 1.0);
  vSun = (uOursSunMatrix * sw).xyz;
  vSunN = (uOursSunMatrixN * sw).xyz;
  vec3 amb = clamp(uAmb + uAmbRender, 0.0, 1.0);
  vShare = clamp(dot(amb, vec3(0.299, 0.587, 0.114)) / max(dot(light, vec3(0.299, 0.587, 0.114)), 1e-3), 0.0, 1.0);
  vCol = c * mix(0.62, 1.18, y);
  vFog = clamp((uFogRange.y - length(mv.xyz)) / (uFogRange.y - uFogRange.x), 0.0, 1.0);
}
`;

// built on first use: sunShadow.ts imports this module, so its exports must not be read while the modules load
const fragment = (): string => /* glsl */ `
precision highp float;
uniform vec3 uFogColor;
in vec3 vCol;
in float vFog;
in vec3 vSun;
in vec3 vSunN;
in float vShare;
layout(location = 0) out highp vec4 fragColor;
${SUN_FRAGMENT_GLSL}
void main() {
  vec3 c = min(vCol, 1.0);
  if (uOursSunOn > 0.5) c *= mix(1.0, mix(1.0, vShare, uOursSunDark), 1.0 - oursSunVisible2(vSunN, vSun));
  fragColor = vec4(mix(uFogColor, c, vFog), 1.0);
}
`;

// ---- the patch
let mesh: Mesh<InstancedBufferGeometry, RawShaderMaterial> | null = null;
let owner: TerrainLike | null = null;
let capacity = 0;
let lastX = Number.NaN;
let lastZ = Number.NaN;
let lastHeight = -1;
let tufts = 0;

function ensureMesh(
  t: TerrainLike,
  envFrom: Record<string, { value: unknown }>,
): Mesh<InstancedBufferGeometry, RawShaderMaterial> {
  if (mesh && owner === t) return mesh;
  if (mesh) {
    mesh.removeFromParent();
    mesh.geometry.dispose();
    mesh.material.dispose();
  }
  const g = tuftGeometry();
  const mat = new RawShaderMaterial({
    name: 'ours-grass',
    glslVersion: GLSL3,
    vertexShader: vertex(),
    fragmentShader: fragment(),
    // the ground's own light and fog uniforms (shared objects: they follow the hour), and the trees' wind
    uniforms: {
      uDif: envFrom['uDif'] ?? { value: [1, 1, 1] },
      uAmb: envFrom['uAmb'] ?? { value: [0.5, 0.5, 0.5] },
      uAmbRender: envFrom['uAmbRender'] ?? { value: [0, 0, 0] },
      uLightDir: envFrom['uLightDir'] ?? { value: [0, -1, 0] },
      uFogRange: envFrom['uFogRange'] ?? { value: [1000, 2000] },
      uFogColor: envFrom['uFogColor'] ?? { value: [1, 1, 1] },
      uCam: { value: [0, 0, 0] },
      uRadius: { value: RADIUS },
      uHeight: { value: 0.38 },
      ...windUniforms,
      ...sunUniforms,
    },
    side: DoubleSide,
  });
  mesh = new Mesh(g, mat);
  mesh.frustumCulled = false;
  mesh.matrixAutoUpdate = false;
  mesh.name = 'ours:grass';
  t.scene.add(mesh);
  owner = t;
  capacity = 0;
  lastX = Number.NaN;
  return mesh;
}

/** A hash of two integers to [0, 1). */
function hash(a: number, b: number, k: number): number {
  let h = (Math.imul(a, 374761393) + Math.imul(b, 668265263) + Math.imul(k, 2246822519)) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  h ^= h >>> 16;
  return (h >>> 0) / 4294967296;
}

/** What the ground holds at a point (LH): its land, the grass data, the paint share and the texel to read colour and light from. */
interface GroundAt {
  readonly land: LandLike;
  readonly lg: LandGrass;
  readonly w: number;
  readonly k0: number;
  readonly ax: number;
  readonly az: number;
  readonly li: number;
}

function groundAt(
  t: TerrainLike,
  landsByKey: Map<string, LandLike>,
  x: number,
  z: number,
  r: WebGLRenderer,
): GroundAt | null {
  const mpu = t.field.mpu;
  const lx = Math.floor(x / (mpu * MAP_SIZE));
  const lz = Math.floor(z / (mpu * MAP_SIZE));
  const land = landsByKey.get(`${String(lx)},${String(lz)}`);
  if (!land) return null;
  let lg = landGrass.get(land);
  if (lg === undefined) {
    lg = buildLand(t, land, r);
    if (lg) landGrass.set(land, lg);
    else if (!land.data.layers.some((l) => isGrass(t, l.textureId))) landGrass.set(land, null);
  }
  if (!lg) return null;
  // the alpha texel under the point (texel = cell * 0.875), bilinear
  const fx = (x / mpu - lx * MAP_SIZE) * 0.875;
  const fz = (z / mpu - lz * MAP_SIZE) * 0.875;
  const tx = Math.min(MAP_SIZE - 2, Math.max(0, Math.floor(fx)));
  const tz = Math.min(MAP_SIZE - 2, Math.max(0, Math.floor(fz)));
  const ax = fx - tx;
  const az = fz - tz;
  const k0 = tz * MAP_SIZE + tx;
  return { land, lg, w: bilinear(lg.w, k0, 1, 0, ax, az), k0, ax, az, li: k0 };
}

function bilinear(
  arr: Float32Array,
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

function scatter(
  t: TerrainLike,
  m: Mesh<InstancedBufferGeometry, RawShaderMaterial>,
  cx: number,
  cz: number,
  r: WebGLRenderer,
): void {
  const step = 1 / Math.sqrt(DENSITY);
  const roots: number[] = [];
  const sizes: number[] = [];
  const cols: number[] = [];
  const lms: number[] = [];
  const landsByKey = new Map<string, LandLike>();
  for (const land of t.lands.values()) landsByKey.set(`${String(land.x)},${String(land.z)}`, land);
  const blocked = blockedCells(t, cx, cz);
  // LH world coordinates (cz is the LH z)
  const i0 = Math.floor((cx - RADIUS) / step);
  const i1 = Math.ceil((cx + RADIUS) / step);
  const j0 = Math.floor((cz - RADIUS) / step);
  const j1 = Math.ceil((cz + RADIUS) / step);
  for (let j = j0; j <= j1; j++) {
    for (let i = i0; i <= i1; i++) {
      const x = (i + hash(i, j, 1)) * step;
      const z = (j + hash(i, j, 2)) * step;
      if ((x - cx) ** 2 + (z - cz) ** 2 > RADIUS * RADIUS) continue;
      if (blocked.has(Math.floor(x / CELL) * 65536 + Math.floor(z / CELL))) continue;
      const g0 = groundAt(t, landsByKey, x, z, r);
      if (!g0) continue;
      const { land, lg, w, k0, ax, az } = g0;
      if (hash(i, j, 3) >= growChance(w)) continue;
      const y = t.field.heightAt(x, z);
      roots.push(x, y, -z, hash(i, j, 4) * Math.PI * 2);
      sizes.push(0.7 + 0.6 * hash(i, j, 5), 0.8 + 0.5 * hash(i, j, 6), hash(i, j, 7) * 6.28, 0);
      const kw = 1 / Math.max(w, 1e-3);
      cols.push(
        bilinear(lg.c, k0, 3, 0, ax, az) * kw,
        bilinear(lg.c, k0, 3, 1, ax, az) * kw,
        bilinear(lg.c, k0, 3, 2, ax, az) * kw,
      );
      const L = land.data.lightRgb;
      const li = g0.li;
      lms.push(
        (L[li * 3] ?? 127) / 255,
        (L[li * 3 + 1] ?? 127) / 255,
        (L[li * 3 + 2] ?? 127) / 255,
      );
    }
  }
  const n = roots.length / 4;
  const g = m.geometry;
  if (n === 0) {
    // nothing grows here (no grass paint, e.g. Darkon): no buffers needed, none written
    g.instanceCount = 0;
    tufts = 0;
    return;
  }
  if (n > capacity) {
    capacity = Math.max(1024, 1 << Math.ceil(Math.log2(n)));
    g.setAttribute('aRoot', new InstancedBufferAttribute(new Float32Array(capacity * 4), 4));
    g.setAttribute('aSize', new InstancedBufferAttribute(new Float32Array(capacity * 4), 4));
    g.setAttribute('aCol', new InstancedBufferAttribute(new Float32Array(capacity * 3), 3));
    g.setAttribute('aLm', new InstancedBufferAttribute(new Float32Array(capacity * 3), 3));
  }
  const put = (name: string, data: number[]): void => {
    const a = g.getAttribute(name) as InstancedBufferAttribute;
    (a.array as Float32Array).set(data);
    a.needsUpdate = true;
  };
  put('aRoot', roots);
  put('aSize', sizes);
  put('aCol', cols);
  put('aLm', lms);
  g.instanceCount = n;
  tufts = n;
}

// ---- style "Game clumps": the game's own grass models (the user's idea, 2026-12-14: the lush clumps the maps place round Flaris trees)
//
// The same places as the blades (painted grass, outside footprints), thinned into patches, each point one of the game's clump models
// (`MaCoPrGr07` and its variants) with its own turn and size. First version (2d73d26) handed them to upstream's StaticObjects as a land of
// our own; the user found them too dense, without visible sway and "disappearing": those models carry the original's fade flag (`trans`:
// an object between the camera and the player fades out), and as placed objects they were culled by distance and re-culled every frame
// (walking 126-130 fps). Now we draw them OURSELVES with upstream's own geometry and material for the model (lighting, texture, fog, our
// model patch: wind, shadows): our instanced meshes in the opaque layer of the model scene. Upstream keeps the models loaded because our
// land of its own holds one placement per model, deep underground.
const CLUMP_MODELS = ['MaCoPrGr07', 'MaCoPrGr07-02', 'MaCoPrGr07-03', 'MaCoPrGr07-04'];
/** Clumps per square metre where the paint is full, before the patches thin them. */
const CLUMP_DENSITY = 0.55; // the user, 2026-12-14: "a tiny bit more density" (was 0.42)
const CLUMP_RADIUS = 44;
/** Re-place when the character moved this far (metres): our own buffers, cheap. */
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
/** One clump placement: model index, LH position, yaw in degrees, scale. */
interface Clump {
  readonly model: number;
  readonly x: number;
  readonly y: number;
  readonly z: number;
  readonly yaw: number;
  readonly s: number;
}
/** Our draw of one group of one clump model (it shares the group's vertex buffers and material). */
interface ClumpDraw {
  readonly group: GroupLike;
  readonly mesh: Mesh<InstancedBufferGeometry>;
  capacity: number;
}
let clumpOwner: StaticsLike | null = null;
let clumpIds: number[] | null = null;
let clumpLast: [number, number] | null = null;
let clumpHeight = -1;
let clumpCount = 0;
let clumpList: Clump[] = [];
let clumpDirty = false;
/** The grass share of the paint under the character at the last re-place (probe: a bare-looking spot that is grassy?). */
let shareHere = -1;
let anchored = false;
const draws = new Map<GroupLike, ClumpDraw>();
/** The last re-place: ms in our scatter, ms writing our buffers (probe). */
let clumpMs: [number, number] = [0, 0];

/** The mdlObj indices of our clump models (looked up once by name). */
function clumpIndices(st: StaticsLike): number[] | null {
  if (clumpIds) return clumpIds;
  const byName = new Map<string, number>();
  for (let i = 0; i < 4000; i++) {
    const m = st.deps.registry.objectModel(i);
    if (m?.file) byName.set(m.name.toLowerCase(), i);
  }
  const ids = CLUMP_MODELS.map((n) => byName.get(n.toLowerCase())).filter(
    (i): i is number => i !== undefined,
  );
  clumpIds = ids.length > 0 ? ids : null;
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

function dropClumps(t: TerrainLike | null): void {
  if (clumpOwner && t && anchored) clumpOwner.removeLand(VX, VZ, landsWOf(t));
  anchored = false;
  for (const d of draws.values()) {
    d.mesh.removeFromParent();
    d.mesh.geometry.dispose();
  }
  draws.clear();
  clumpLast = null;
  clumpList = [];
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

function scatterClumps(
  t: TerrainLike,
  ids: number[],
  cx: number,
  cz: number,
  level: number,
  r: WebGLRenderer,
): void {
  const t0 = performance.now();
  const step = 1 / Math.sqrt(CLUMP_DENSITY);
  const landsByKey = new Map<string, LandLike>();
  for (const land of t.lands.values()) landsByKey.set(`${String(land.x)},${String(land.z)}`, land);
  const blocked = blockedCells(t, cx, cz);
  const out: Clump[] = [];
  const i0 = Math.floor((cx - CLUMP_RADIUS) / step);
  const i1 = Math.ceil((cx + CLUMP_RADIUS) / step);
  const j0 = Math.floor((cz - CLUMP_RADIUS) / step);
  const j1 = Math.ceil((cz + CLUMP_RADIUS) / step);
  const hs = grassHeight(level) / grassHeight(5);
  shareHere = Math.round((groundAt(t, landsByKey, cx, cz, r)?.w ?? 0) * 100) / 100;
  for (let j = j0; j <= j1; j++) {
    for (let i = i0; i <= i1; i++) {
      const x = (i + hash(i, j, 11)) * step;
      const z = (j + hash(i, j, 12)) * step;
      const dn = Math.hypot(x - cx, z - cz) / CLUMP_RADIUS;
      if (dn > 1) continue;
      if (blocked.has(Math.floor(x / CELL) * 65536 + Math.floor(z / CELL))) continue;
      const g0 = groundAt(t, landsByKey, x, z, r);
      if (!g0) continue;
      // patches: clusters and gaps instead of a carpet (two noise scales)
      const n = 0.65 * patchNoise(x, z, 7, 21) + 0.35 * patchNoise(x, z, 2.5, 22);
      const patch = Math.min(1, Math.max(0, (n - 0.3) / 0.3));
      if (hash(i, j, 13) >= growChance(g0.w) * patch) continue;
      // shrink over the last third of the range (no hard edge)
      const edge = 1 - Math.min(1, Math.max(0, (dn - 0.66) / 0.34)) ** 1.5;
      if (edge < 0.12) continue;
      out.push({
        model: ids[Math.floor(hash(i, j, 15) * ids.length)] ?? ids[0] ?? 0,
        x,
        y: t.field.heightAt(x, z) - 0.02,
        z,
        yaw: hash(i, j, 17) * 360,
        s: (0.6 + 0.45 * hash(i, j, 16)) * (0.55 + 0.45 * patch) * edge * hs,
      });
    }
  }
  clumpList = out;
  clumpCount = out.length;
  clumpDirty = true;
  clumpMs = [Math.round(performance.now() - t0), clumpMs[1]];
}

const clumpTmp = new Matrix4();
const clumpOut = new Float32Array(12);

/** Our instanced draws: one per ready LOD-0 group of each clump model, sharing its buffers and material; rewritten when the list changed. */
function drawClumps(st: StaticsLike, scene: Scene): void {
  for (const d of draws.values()) d.mesh.visible = false;
  const t0 = performance.now();
  const byModel = new Map<number, Clump[]>();
  for (const c of clumpList) {
    const l = byModel.get(c.model) ?? [];
    l.push(c);
    byModel.set(c.model, l);
  }
  let wrote = false;
  for (const [model, list] of byModel) {
    const rec = st.models.get(model);
    if (rec?.state !== 'ready') continue;
    for (const g of rec.groups) {
      if (g.lod !== 0 || !g.ready) continue;
      let d = draws.get(g);
      if (!d) {
        const src = g.mesh.geometry;
        const geo = new InstancedBufferGeometry();
        for (const name of ['position', 'normal', 'uv'])
          if (src.hasAttribute(name)) geo.setAttribute(name, src.getAttribute(name));
        if (src.index) geo.setIndex(src.index);
        geo.setDrawRange(src.drawRange.start, src.drawRange.count);
        // plant sway (wind.ts), from the model's foot (the object's node sits ~0.3 m up, B39)
        tagSway(geo, 'obj_macoprgr07.o3d', rec.chains[0]?.[g.object.index]);
        const m = new Mesh(geo, g.mesh.material);
        m.frustumCulled = false;
        m.matrixAutoUpdate = false;
        m.name = 'ours:grass-clumps';
        m.layers.set(LAYER.opaque);
        scene.add(m);
        d = { group: g, mesh: m, capacity: 0 };
        draws.set(g, d);
      }
      // the material follows the group's (its texture is bound once it loads)
      d.mesh.material = g.mesh.material;
      if (clumpDirty || d.capacity === 0) {
        const geo = d.mesh.geometry;
        if (list.length > d.capacity) {
          d.capacity = Math.max(256, 1 << Math.ceil(Math.log2(list.length)));
          for (let k = 0; k < 3; k++)
            geo.setAttribute(
              `aInst${String(k)}`,
              new InstancedBufferAttribute(new Float32Array(d.capacity * 4), 4),
            );
        }
        const a = [0, 1, 2].map(
          (k) => geo.getAttribute(`aInst${String(k)}`) as InstancedBufferAttribute,
        );
        const chain = rec.chains[0]?.[g.object.index];
        list.forEach((c, i) => {
          worldMatrixThree(
            { pos: [c.x, c.y, c.z], angle: c.yaw, angX: 0, angZ: 0, scale: [c.s, c.s, c.s] },
            clumpTmp,
          );
          if (chain) clumpTmp.multiply(chain);
          writeInstance(clumpTmp, clumpOut, 0);
          for (let k = 0; k < 3; k++)
            (a[k]?.array as Float32Array).set(clumpOut.subarray(k * 4, k * 4 + 4), i * 4);
        });
        for (const x of a) x.needsUpdate = true;
        geo.instanceCount = list.length;
        wrote = true;
      }
      d.mesh.visible = list.length > 0;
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
    for (const d of draws.values()) {
      d.mesh.removeFromParent();
      d.mesh.geometry.dispose();
    }
    draws.clear();
    clumpOwner = st;
    clumpLast = null;
    clumpList = [];
    clumpCount = 0;
    anchored = false;
  }
  const clumps = o.grassTest && o.grassStyle === 1;
  if (!clumps && (clumpLast || anchored)) dropClumps(t);
  if (!o.grassTest || !t || !(t.lands instanceof Map)) {
    if (mesh) mesh.visible = false;
    hideClumps();
    return;
  }
  if (clumps) {
    if (mesh) mesh.visible = false;
    if (!st) return;
    const ids = clumpIndices(st);
    const look = (ctx.camera as unknown as { state?: { lookAt?: readonly number[] } }).state
      ?.lookAt;
    if (!look || !ids) return;
    const cx = look[0] ?? 0;
    const cz = look[2] ?? 0;
    if (!anchored) anchorModels(t, st, ids, cx, cz);
    if (
      !clumpLast ||
      clumpHeight !== o.grassHeight ||
      Math.hypot(cx - clumpLast[0], cz - clumpLast[1]) > CLUMP_MOVE
    ) {
      clumpLast = [cx, cz];
      clumpHeight = o.grassHeight;
      scatterClumps(t, ids, cx, cz, o.grassHeight, ctx.device.renderer);
    }
    drawClumps(st, ctx.scene);
    return;
  }
  hideClumps();
  const first = [...t.lands.values()][0];
  if (!first?.materials[0]) return;
  const m = ensureMesh(t, first.materials[0].uniforms);
  m.visible = true;
  // centred on what the camera looks at (the character), not on the camera: zoomed out, the camera stands 15-25 m back and the grass
  // at the character's feet was already fading; turning the camera moved the whole patch (the user, 2026-12-14: grass "disappears as
  // I walk through it / change camera angle")
  const look = (ctx.camera as unknown as { state?: { lookAt?: readonly number[] } }).state?.lookAt;
  const fallback = ctx.camera.camera.position;
  const cx = look ? (look[0] ?? 0) : fallback.x;
  const cz = look ? (look[2] ?? 0) : -fallback.z; // LH
  const u = m.material.uniforms;
  if (u['uCam']) u['uCam'].value = [cx, 0, -cz]; // the fade centre, THREE space
  const h = grassHeight(o.grassHeight);
  if (u['uHeight']) u['uHeight'].value = h;
  if (Number.isNaN(lastX) || Math.hypot(cx - lastX, cz - lastZ) > MOVE || lastHeight < 0) {
    lastX = cx;
    lastZ = cz;
    lastHeight = h;
    scatter(t, m, cx, cz, ctx.device.renderer);
  }
}

/** Probe. */
export function grassDebug(): {
  tufts: number;
  clumps: number;
  placeMs: [number, number];
  clumpAt: number[] | null;
  shareHere: number;
  lands: number;
  grassTextures: number;
} {
  return {
    tufts,
    clumps: clumpCount,
    placeMs: clumpMs,
    clumpAt: clumpLast ? [Math.round(clumpLast[0]), Math.round(clumpLast[1])] : null,
    shareHere,
    lands: [...landGrass.values()].filter(Boolean).length,
    grassTextures: [...grassIds.values()].filter(Boolean).length,
  };
}
