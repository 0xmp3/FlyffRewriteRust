// Ours, not upstream's: wind in the trees and plants (Phase 4b step 5; the user, 2026-12-14: the old line had "this subtle wind sway on top
// of trees, but that's about it": make it better).
//
// Which models: by model name (V15's `mdlObj.inc` groups only Harmonin's plants and trees), from the 1172 V15 names (2026-12-14), the old
// line's exclusions kept (mine props, revetment wood, tunnel walls of "tree" name). Trees bend with the square of the height above their
// foot (still at the foot) and their alpha-tested leaves flutter; small plants bend from the ground. Everything else stays still.
//
// The wind: a direction that turns slowly, and gusts that ROLL across the land (bands about 80 m apart moving downwind at ~12 m/s), so a
// forest moves tree after tree instead of in step; each tree has its own phase. Strength slider 0..10; the weather's storm wind on top,
// eased off above level ~7 so plants are not sheared into streaks (B44). No wind indoors (B45).
//
// The gust bands lie in a FIXED frame (across the wind's mean direction) and their offset is integrated here on the CPU as the wind blows,
// so they travel downwind whatever the direction does (B40: bands measured along the turning direction swept ~60 m/s 7 km from the
// world's origin, the gusts pulsed instead of rolling).
//
// How a group is marked: upstream's static objects share materials across models, but every (model, LOD, object, block) group has its
// own instanced geometry; `tagSway` gives a tree / plant group a one-value attribute `aOursSway` (class 1 tree / 2 plant, and the model's
// origin = its foot in the object's own coordinates: the instance matrix is placement x the object's node chain, whose origin can sit
// metres up the trunk, B39) that every instance reads (divisor larger than any instance count). Groups without it read WebGL's default 0
// and stay still. Hook: one `ours:` line in `StaticObjects.buildGroups`.
//
// Objects drawn one by one (a fading `trans` tree between the camera and the player, upstream's shadow receivers) take the same sway from
// a per-draw uniform `uOursSwayOne` (class, foot in world space) that `swayInstance` sets around each of their draws (B42; one `ours:` line
// in `StaticObjects.drawIndividually`). The shader part is in modelPatch.ts. Our shadow map and depth pass draw with the same shaders and
// uniforms, so the shadows sway in step.

import {
  InstancedBufferAttribute,
  Matrix4,
  Vector4,
  type BufferGeometry,
  type Material,
  type Object3D,
  type ShaderMaterial,
} from 'three';
import { outdoorSky } from './nightDark';
import { oursGraphics } from './store';
import { weatherChannels } from './weather/state';

const TREE =
  /^obj_(?:ma(?:co|fl)prtr\d|ma(?:da|ma)prtree(?:\d|\.)|masaprthtr|hartree|azriatree|cislandtree|esttree|rustiatree|volcane_(?:tree|zelkova)|evexmastree)/;
const PLANT =
  /^obj_(?:macoprgr\d|macoprfl\d|matapr(?:bracken|longgrass|leaves|vine-vine)|maflprmarsevine|dudkcoprplant|duibcoprplant|duibprgr\d|masaprflowerbed|harplant|estplant|azria(?:flower|thicket)|rustialeaf|volcane_bush)/;

const classes = new Map<string, 0 | 1 | 2>();

/** 0 still, 1 tree, 2 plant, by the model file (any path; the base name decides, case-insensitively). */
export function swayClass(path: string): 0 | 1 | 2 {
  const known = classes.get(path);
  if (known !== undefined) return known;
  const base = (path.split(/[\\/]/).pop() ?? '').toLowerCase().replace(/\s+/g, '');
  const c = TREE.test(base) ? 1 : PLANT.test(base) ? 2 : 0;
  classes.set(path, c);
  return c;
}

let tagged = 0;
const taggedModels = new Set<string>();
const inv = new Matrix4();

/**
 * `StaticObjects.buildGroups` (and our grass clumps): marks the instanced geometry of a tree or plant group. `chain` is the object's node
 * chain within the model (the instance matrix is placement x chain): its inverse maps the model's origin, the foot, into the object's own
 * coordinates, where the shader finds it with the instance matrix.
 */
export function tagSway(g: BufferGeometry, modelPath: string, chain?: Matrix4): void {
  const c = swayClass(modelPath);
  if (c === 0) return;
  const e = chain ? inv.copy(chain).invert().elements : null;
  const a = new InstancedBufferAttribute(
    new Float32Array([c, e?.[12] ?? 0, e?.[13] ?? 0, e?.[14] ?? 0]),
    4,
  );
  a.meshPerAttribute = 1 << 24; // every instance reads element 0 (kept when the group grows: gl/instancing.ts, B43)
  g.setAttribute('aOursSway', a);
  tagged++;
  taggedModels.add(`${String(c)} ${(modelPath.split(/[\\/]/).pop() ?? modelPath).toLowerCase()}`);
}

// ---- objects drawn one by one (B42)
const ROOT = 'oursSwayRoot';
const CLASS = 'oursSwayClass';

function swayUniform(material: Material): { value: Vector4 } | undefined {
  return (material as Material & { uniforms?: Record<string, { value: Vector4 } | undefined> })
    .uniforms?.['uOursSwayOne'];
}

function swayBefore(this: Object3D, ...args: unknown[]): void {
  const material = args[4] as ShaderMaterial; // patched model materials (uniformsNeedUpdate)
  const u = swayUniform(material);
  const root = this.userData[ROOT] as Object3D | undefined;
  if (!u || !root) return;
  const e = root.matrixWorld.elements; // the placement: its origin is the model's foot
  u.value.set(root.userData[CLASS] as number, e[12], e[13], e[14]);
  material.uniformsNeedUpdate = true;
}

function swayAfter(this: Object3D, ...args: unknown[]): void {
  const material = args[4] as ShaderMaterial; // patched model materials (uniformsNeedUpdate)
  const u = swayUniform(material);
  if (!u || u.value.x === 0) return;
  u.value.x = 0; // the material is shared: the next object drawn with it is still
  material.uniformsNeedUpdate = true;
}

/** `StaticObjects.drawIndividually`: the meshes of a tree / plant drawn on its own sway like its instanced siblings. */
export function swayInstance(root: Object3D, modelPath: string): void {
  const c = swayClass(modelPath);
  if (c === 0) return;
  root.userData[CLASS] = c;
  // LOD levels are built on first use: new meshes are tagged on a later call
  root.traverse((o) => {
    if (!(o as { isMesh?: boolean }).isMesh || o.userData[ROOT]) return;
    o.userData[ROOT] = root;
    o.onBeforeRender = swayBefore;
    o.onAfterRender = swayAfter;
  });
}

/** Per material (not shared: set around each draw of an object drawn on its own). modelPatch.ts `oursMaterial`. */
export function swayOneUniform(): { value: Vector4 } {
  return { value: new Vector4() };
}

/** The wind's mean direction (the direction turns about +-34 degrees around it): the gust bands lie across it. */
const GUST_AXIS: readonly [number, number] = [Math.cos(0.38), Math.sin(0.38)];
/** The gust bands' speed downwind (m/s) and their spatial frequencies along / across the axis (rad/m). */
const GUST_SPEED = 12;
const K_ALONG = 0.08;
const K_ACROSS = 0.05;
const TWO_PI = 2 * Math.PI;

/** The wind's shared uniforms (modelPatch.ts puts them into every model material; grass.ts into the blades'). */
export const windUniforms = {
  uOursWind: { value: 0 },
  uOursWindTime: { value: 0 },
  uOursWindDir: { value: [0.93, 0.37] as [number, number] },
  /** The gust bands' phase offsets along / across their axis (radians, wrapped): how far the wind carried them. */
  uOursGust: { value: [0, 0] as [number, number] },
};

/** The slider step 0..10 to the strength (step 5 = 1). */
export function windStrength(level: number): number {
  return 0.2 * Math.min(10, Math.max(0, Math.round(level)));
}

/** Strengths above 1.5 (level 7.5, or a storm) grow ever more slowly: a level 10 storm leans ~2.8, not 5 (B44). */
export function windSaturate(s: number): number {
  return s <= 1.5 ? s : 1.5 + (s - 1.5) / (1 + 0.5 * (s - 1.5));
}

let lastT = -1;

/** Every frame (post.ts's uniform update): time, direction, strength, the gusts' travel. */
export function updateWind(): void {
  const o = oursGraphics().effective();
  // the weather's wind (weather/state.ts) on top: a storm makes everything sway hard; none indoors
  windUniforms.uOursWind.value =
    o.windSway && outdoorSky()
      ? windSaturate(windStrength(o.windLevel) * (1 + 1.5 * weatherChannels().wind))
      : 0;
  // every frequency in the shader is a multiple of 0.01, so the time wraps seamlessly at 200 pi seconds
  const now = performance.now() / 1000;
  const t = now % (200 * Math.PI);
  windUniforms.uOursWindTime.value = t;
  // the direction turns slowly (about +-34 degrees around 22 degrees over minutes)
  const a = 0.38 + 0.45 * Math.sin(t * 0.01) + 0.15 * Math.sin(t * 0.03);
  const d = windUniforms.uOursWindDir.value;
  d[0] = Math.cos(a);
  d[1] = Math.sin(a);
  // the gust bands travel with the wind: their offset along and across the fixed axis, as phases (wrapped: seamless)
  const dt = lastT < 0 ? 0 : Math.min(0.25, Math.max(0, now - lastT));
  lastT = now;
  const v = GUST_SPEED * dt;
  const g = windUniforms.uOursGust.value;
  g[0] = (g[0] + K_ALONG * v * (d[0] * GUST_AXIS[0] + d[1] * GUST_AXIS[1])) % TWO_PI;
  g[1] = (g[1] + K_ACROSS * v * (d[1] * GUST_AXIS[0] - d[0] * GUST_AXIS[1])) % TWO_PI;
}

/** Probe. */
export function windDebug(): {
  strength: number;
  dir: [number, number];
  gust: [number, number];
  taggedGroups: number;
  models: string[];
} {
  return {
    strength: windUniforms.uOursWind.value,
    dir: [...windUniforms.uOursWindDir.value],
    gust: [...windUniforms.uOursGust.value],
    taggedGroups: tagged,
    models: [...taggedModels].sort(),
  };
}

/**
 * The gust at a world point (THREE xz): 0..1, bands across the wind's mean direction rolling downwind, bent across so they do not look
 * like lines. Shared by the trees and plants (below) and the grass blades (grass.ts).
 */
export const GUST_GLSL = /* glsl */ `
float oursGustAt(vec2 xz) {
  vec2 ax = vec2(${GUST_AXIS[0].toFixed(6)}, ${GUST_AXIS[1].toFixed(6)});
  float along = dot(xz, ax) * ${K_ALONG.toFixed(2)} - uOursGust.x;
  float across = dot(xz, vec2(-ax.y, ax.x)) * ${K_ACROSS.toFixed(2)} - uOursGust.y;
  return 0.5 + 0.5 * sin(along + 0.6 * sin(across + uOursWindTime * 0.13));
}
`;

/** Declarations (modelPatch.ts "wind.decl", global scope of the model vertex shader, every variant). */
export const SWAY_DECL_GLSL = /* glsl */ `
// ours: wind sway (wind.ts)
uniform float uOursWind;
uniform float uOursWindTime;
uniform vec2 uOursWindDir;
uniform vec2 uOursGust;
#ifdef INSTANCED
in vec4 aOursSway; // class (1 tree, 2 plant, 0 = WebGL's default: still), the model's foot in the object's coordinates
#else
uniform vec4 uOursSwayOne; // the same for an object drawn on its own: class, its foot in world space (set around its draw)
#endif
${GUST_GLSL}
// the swayed world position of p (world space) of a tree (cls < 1.5) or plant standing at base
vec3 oursSway(vec3 p, vec3 base, float cls) {
  float h = max(p.y - base.y, 0.0);
  float ph = dot(base.xz, vec2(0.37, 0.23));
  vec2 dir = uOursWindDir;
  float gust = oursGustAt(base.xz);
  float s = uOursWind * (0.35 + 0.65 * gust * gust);
  // the sway: a lean downwind with the gust, and an oscillation of the tree's own
  float osc = sin(uOursWindTime * 1.31 + ph) + 0.3 * sin(uOursWindTime * 2.87 + ph * 1.7);
  float amp;
  if (cls < 1.5) {
    // a tree: still at the foot, about 17 cm at 10 m at full gust, capped at 20 m (B39: measured from the foot now, no longer from a
    // node 2-3 m up the trunk; 0.2 -> 0.17 keeps the common trees about as before)
    float n = min(h / 10.0, 2.0);
    amp = 0.17 * n * n;
  } else {
    // a small plant bends from the ground: about 7 cm at 0.5 m, 17 cm at 1 m (the user, 2026-12-14: low grass clumps barely moved
    // with the old 0.1 h^2, 2.5 cm at 0.5 m)
    amp = 0.12 * min(h, 1.0) + 0.05 * min(h * h, 2.25);
  }
  vec2 off = dir * amp * s * (0.55 + 0.45 * osc);
  p.xz += off;
  // the top dips as it leans, keeping its length (a bent stalk: ~off^2 / 2h); a tree's crown a little more
  float o2 = dot(off, off);
  p.y -= cls < 1.5 ? 0.15 * sqrt(o2) : min(o2 / (2.0 * max(h, 0.05)), 0.6 * h);
#ifdef ALPHA_TEST
  // the leaves flutter with the gusts (their own fast phase per vertex), capped so a storm does not shred the leaf cards
  float f = min(0.035 * min(h / 4.0 + 0.3, 1.5) * s * (0.4 + gust), 0.08);
  vec3 q = p * vec3(1.3, 0.9, 1.7);
  p += f * vec3(sin(uOursWindTime * 5.73 + dot(q, vec3(1.0, 0.6, 0.8))), 0.6 * sin(uOursWindTime * 7.19 + dot(q, vec3(0.7, 1.1, 0.5))), sin(uOursWindTime * 6.29 + dot(q, vec3(0.9, 0.4, 1.2))));
#endif
  return p;
}
`;

/** The sway (modelPatch.ts inserts it before the view transform of the model shader; `pos` is world space in the instanced variant,
 * the object's own space otherwise). */
export const SWAY_GLSL = /* glsl */ `
  if (uOursWind > 0.0) {
#ifdef INSTANCED
    if (aOursSway.x > 0.5) {
      // ours: wind sway (wind.ts): the foot is the model's origin through the instance matrix (B39)
      mat3 oursIm = mat3(aInst0.xyz, aInst1.xyz, aInst2.xyz);
      vec3 oursBase = oursIm * aOursSway.yzw + vec3(aInst0.w, aInst1.w, aInst2.w);
      pos = oursSway(pos, oursBase, aOursSway.x);
    }
#else
    if (uOursSwayOne.x > 0.5) {
      // ours: wind sway of an object drawn on its own (B42): to world space and back
      vec3 oursWp = oursSway((modelMatrix * vec4(pos, 1.0)).xyz, uOursSwayOne.yzw, uOursSwayOne.x);
      pos = (inverse(modelMatrix) * vec4(oursWp, 1.0)).xyz;
    }
#endif
  }
`;
