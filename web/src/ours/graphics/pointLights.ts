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
// The nearest MAX_LIGHTS to the camera are picked five times a second; each fades out toward the edge of the picked range, so a light
// entering or leaving the set does not pop. The whole set fades in and out with the night (eased).

import { type Box3, type Matrix4, Vector3, Vector4 } from 'three';
import { staticModels } from '../agent/statics';
import { EasedValue } from './ease';
import { oursGraphics } from './store';

export const MAX_LIGHTS = 16;
/** Metres a light reaches (`pointTune` changes it for tests). */
let RADIUS = 7;
/** A test factor on the strength (`pointTune`). */
let BOOST = 1;
/** Lights are looked for within this distance of the camera (metres). */
const SEARCH = 70;
/** Light objects of one model closer than this merge into one light (the panes of one window). */
const MERGE = 1.6;
/** The light is moved this far out of its building (away from the model's pivot, horizontally): it shines on the street. */
const PUSH_OUT = 0.6;
/** A warm lamp. */
const WARM = [1.0, 0.74, 0.46] as const;

/** The slider step 0..10 to the light's strength (step 5 = 0.9). */
export function pointStrength(level: number): number {
  return 0.18 * Math.min(10, Math.max(0, Math.round(level)));
}

export const POINT_LIGHT_GLSL = /* glsl */ `
// ours: night lights (pointLights.ts): xyz = THREE-space world position, w = reach; colour x strength x fade; count
#define OURS_PL ${String(MAX_LIGHTS)}
uniform vec4 uOursPL[OURS_PL];
uniform vec3 uOursPLC[OURS_PL];
uniform float uOursPLN;
vec3 oursPointLight(vec3 wp, vec3 n) {
  vec3 sum = vec3(0.0);
  for (int i = 0; i < OURS_PL; i++) {
    if (float(i) >= uOursPLN) break;
    vec3 d = uOursPL[i].xyz - wp;
    float dist = length(d);
    float a = clamp(1.0 - dist / uOursPL[i].w, 0.0, 1.0);
    a *= a;
    // wrapped: a surface turned a little away still catches some (lanterns light a street, not a disc)
    float ndl = clamp(dot(n, d / max(dist, 1e-3)) * 0.7 + 0.3, 0.0, 1.0);
    sum += uOursPLC[i] * (a * ndl);
  }
  return sum;
}
`;

export const pointUniforms = {
  uOursPL: { value: Array.from({ length: MAX_LIGHTS }, () => new Vector4()) },
  uOursPLC: { value: Array.from({ length: MAX_LIGHTS }, () => new Vector3()) },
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
  readonly pick: { readonly positions: Float32Array };
}
interface ObjRecLike {
  readonly matrix: Matrix4;
  readonly px: number;
  readonly pz: number;
}
interface ModelRecLike {
  readonly geometry: { readonly lods: readonly (readonly ObjGeoLike[])[] } | null;
  readonly objects: readonly ObjRecLike[];
}

/** Lights per model at most (the brightest clusters: the most glow geometry). */
const MAX_PER_MODEL = 8;

/** Per model: its light positions in model space (`null` = none), computed once its geometry is there. */
const localLights = new WeakMap<object, Vector3[] | null>();

/**
 * One light object usually holds every window of a house: its vertices are grouped into clusters (a window, a lantern), each one
 * light, moved out of the building (away from the light object's centre, horizontally). The GMOBJECT chain as upstream composes it
 * (`StaticObjects.chainsOf`: rigid objects their `localTM`, parents first).
 */
function lightsOf(m: ModelRecLike): Vector3[] | null {
  if (localLights.has(m)) return localLights.get(m) ?? null;
  const objs = m.geometry?.lods[0];
  if (!objs) return null; // not loaded yet: ask again later
  const chain: Matrix4[] = [];
  for (const o of objs) {
    const local = o.kind === 'rigid' ? o.localTM : new Matrix4();
    const parent = o.parent.kind === 'object' ? chain[o.parent.index ?? -1] : undefined;
    chain.push(parent ? parent.clone().multiply(local) : local.clone());
  }
  const clusters: { c: Vector3; n: number }[] = [];
  const v = new Vector3();
  for (const o of objs) {
    if (!o.light) continue;
    const tm = chain[o.index];
    const centre = o.bbox.getCenter(new Vector3());
    const own: { c: Vector3; n: number }[] = [];
    const p = o.pick.positions;
    for (let i = 0; i + 2 < p.length; i += 3) {
      v.set(p[i] ?? 0, p[i + 1] ?? 0, p[i + 2] ?? 0);
      const near = own.find((k) => k.c.distanceTo(v) < MERGE);
      if (near) {
        near.n++;
        near.c.lerp(v, 1 / near.n);
      } else own.push({ c: v.clone(), n: 1 });
    }
    for (const k of own) {
      const hx = k.c.x - centre.x;
      const hz = k.c.z - centre.z;
      const h = Math.hypot(hx, hz);
      if (h > 1e-3) {
        k.c.x += (hx / h) * PUSH_OUT;
        k.c.z += (hz / h) * PUSH_OUT;
      }
      if (tm) k.c.applyMatrix4(tm);
      clusters.push(k);
    }
  }
  clusters.sort((a, b) => b.n - a.n);
  const out = clusters.slice(0, MAX_PER_MODEL).map((k) => k.c);
  const res = out.length > 0 ? out : null;
  localLights.set(m, res);
  return res;
}

interface Found {
  x: number;
  y: number;
  z: number;
  d: number;
}

const tmp = new Vector3();
let lastPick = -Infinity;
let found: Found[] = [];
let picked = 0;
let night = false;
const fade = new EasedValue();

/** `oursEnvironment`: the frame's night flag (upstream's: 21:00 to 6:59). */
export function setNightFlag(n: boolean): void {
  night = n;
}

function pick(cx: number, cy: number, cz: number): void {
  const map = staticModels() as Map<number, ModelRecLike> | null;
  found = [];
  if (!map) return;
  for (const m of map.values()) {
    for (const o of m.objects) {
      if (Math.abs(o.px - cx) > SEARCH || Math.abs(o.pz - cz) > SEARCH) continue;
      const local = lightsOf(m);
      if (!local) break;
      for (const p of local) {
        tmp.copy(p).applyMatrix4(o.matrix);
        const d = Math.hypot(tmp.x - cx, tmp.y - cy, tmp.z - cz);
        if (d < SEARCH) found.push({ x: tmp.x, y: tmp.y, z: tmp.z, d });
      }
    }
  }
  found.sort((a, b) => a.d - b.d);
  picked = found.length;
  found.length = Math.min(found.length, MAX_LIGHTS);
}

/** Every frame, from our shadow pass hook (it has the camera). */
export function updatePointLights(camera: Vector3): void {
  const o = oursGraphics().effective();
  const f = fade.step(o.pointLights && night ? 1 : 0);
  if (f < 0.01) {
    pointUniforms.uOursPLN.value = 0;
    return;
  }
  const t = performance.now();
  if (t - lastPick > 200) {
    lastPick = t;
    pick(camera.x, camera.y, camera.z);
  }
  const s = pointStrength(o.pointLevel) * f * BOOST;
  // the farthest picked light fades to 0, so swapping lights at the edge does not pop
  const edge = found.length >= MAX_LIGHTS ? (found[found.length - 1]?.d ?? SEARCH) : SEARCH;
  found.forEach((l, i) => {
    const w = Math.min(1, Math.max(0, (edge - l.d) / 8));
    pointUniforms.uOursPL.value[i]?.set(l.x, l.y, l.z, RADIUS);
    pointUniforms.uOursPLC.value[i]?.set(WARM[0] * s * w, WARM[1] * s * w, WARM[2] * s * w);
  });
  pointUniforms.uOursPLN.value = found.length;
}

/** Probe. */
export function pointDebug(): { night: boolean; on: number; nearby: number; lights: number[][] } {
  return {
    night,
    on: pointUniforms.uOursPLN.value,
    nearby: picked,
    lights: found.map((l) => [l.x, -l.z, l.y, l.d].map((v) => Math.round(v * 10) / 10)),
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
