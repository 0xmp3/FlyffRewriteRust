// Ours, not upstream's: wind in the trees and plants (Phase 4b step 5; the user, 2026-12-14: the old line had "this subtle wind sway on top
// of trees, but that's about it": make it better).
//
// Which models: by model name (V15's `mdlObj.inc` groups only Harmonin's plants and trees), from the 1172 V15 names (2026-12-14), the old
// line's exclusions kept (mine props, revetment wood, tunnel walls of "tree" name). Trees bend with the square of the height above their
// pivot (still at the foot) and their alpha-tested leaves flutter; small plants bend from the ground. Everything else stays still.
//
// The wind: a direction that turns slowly, and gusts that ROLL across the land (bands about 80 m apart moving downwind at ~12 m/s), so a
// forest moves tree after tree instead of in step; each tree has its own phase. Strength slider 0..10.
//
// How a group is marked: upstream's static objects share materials across models, but every (model, LOD, object, block) group has its
// own instanced geometry; `tagSway` gives a tree / plant group a one-value attribute `aOursSway` (1 tree, 2 plant) that every instance
// reads (divisor larger than any instance count). Groups without it read WebGL's default 0 and stay still. Hook: one `ours:` line in
// `StaticObjects.buildGroups`; the shader part is in modelPatch.ts (instanced draws only). Our shadow map and depth pass draw with the
// same shaders, so the shadows sway too.

import { InstancedBufferAttribute, type BufferGeometry } from 'three';
import { oursGraphics } from './store';
import { weatherChannels } from './weather/state';

const TREE =
  /^obj_(?:ma(?:co|fl)prtr\d|ma(?:da|ma)prtree(?:\d|\.)|masaprthtr|hartree|azriatree|cislandtree|esttree|rustiatree|volcane_(?:tree|zelkova)|evexmastree)/;
const PLANT =
  /^obj_(?:macoprgr\d|macoprfl\d|matapr(?:bracken|longgrass|leaves|vine-vine)|maflprmarsevine|dudkcoprplant|duibcoprplant|duibprgr\d|masaprflowerbed|harplant|estplant|azria(?:flower|thicket)|rustialeaf|volcane_bush)/;

/** 0 still, 1 tree, 2 plant, by the model file (any path; the base name decides, case-insensitively). */
export function swayClass(path: string): 0 | 1 | 2 {
  const base = (path.split(/[\\/]/).pop() ?? '').toLowerCase().replace(/\s+/g, '');
  if (TREE.test(base)) return 1;
  if (PLANT.test(base)) return 2;
  return 0;
}

let tagged = 0;
const taggedModels = new Set<string>();

/** `StaticObjects.buildGroups`: marks the instanced geometry of a tree or plant group. */
export function tagSway(g: BufferGeometry, modelPath: string): void {
  const c = swayClass(modelPath);
  if (c === 0) return;
  const a = new InstancedBufferAttribute(new Float32Array([c]), 1);
  a.meshPerAttribute = 1 << 24; // every instance reads element 0
  g.setAttribute('aOursSway', a);
  tagged++;
  taggedModels.add(`${String(c)} ${(modelPath.split('/').pop() ?? modelPath).toLowerCase()}`);
}

/** The wind's shared uniforms (modelPatch.ts puts them into every model material). */
export const windUniforms = {
  uOursWind: { value: 0 },
  uOursWindTime: { value: 0 },
  uOursWindDir: { value: [0.93, 0.37] as [number, number] },
};

/** The slider step 0..10 to the strength (step 5 = 1). */
export function windStrength(level: number): number {
  return 0.2 * Math.min(10, Math.max(0, Math.round(level)));
}

/** Every frame (post.ts's uniform update): time, direction, strength. */
export function updateWind(): void {
  const o = oursGraphics().effective();
  // the weather's wind (weather/state.ts) on top: a storm makes everything sway hard
  windUniforms.uOursWind.value = o.windSway ? windStrength(o.windLevel) * (1 + 1.5 * weatherChannels().wind) : 0;
  // every frequency in the shader is a multiple of 0.01, so the time wraps seamlessly at 200 pi seconds
  const t = (performance.now() / 1000) % (200 * Math.PI);
  windUniforms.uOursWindTime.value = t;
  // the direction turns slowly (about +-25 degrees over minutes)
  const a = 0.38 + 0.45 * Math.sin(t * 0.01) + 0.15 * Math.sin(t * 0.03);
  windUniforms.uOursWindDir.value = [Math.cos(a), Math.sin(a)];
}

/** Probe. */
export function windDebug(): {
  strength: number;
  dir: [number, number];
  taggedGroups: number;
  models: string[];
} {
  return {
    strength: windUniforms.uOursWind.value,
    dir: windUniforms.uOursWindDir.value,
    taggedGroups: tagged,
    models: [...taggedModels].sort(),
  };
}

/** The sway (modelPatch.ts inserts it before the view transform of the instanced model shader; `pos` is in world space there). */
export const SWAY_GLSL = /* glsl */ `
#ifdef INSTANCED
  if (uOursWind > 0.0 && aOursSway > 0.5) {
    // ours: wind sway (wind.ts). The instance pivot, the height above it, a phase of its own
    vec3 oursBase = vec3(aInst0.w, aInst1.w, aInst2.w);
    float oursH = max(pos.y - oursBase.y, 0.0);
    float oursPh = dot(oursBase.xz, vec2(0.37, 0.23));
    vec2 oursDir = uOursWindDir;
    // gusts: bands rolling downwind (about 80 m apart, ~12 m/s), modulated across the wind so they do not look like lines
    float oursAlong = dot(oursBase.xz, oursDir);
    float oursAcross = dot(oursBase.xz, vec2(-oursDir.y, oursDir.x));
    float oursGust = 0.5 + 0.5 * sin(oursAlong * 0.08 - uOursWindTime * 0.96 + 0.6 * sin(oursAcross * 0.05 + uOursWindTime * 0.13));
    float oursS = uOursWind * (0.35 + 0.65 * oursGust * oursGust);
    // the sway: a lean downwind with the gust, and an oscillation of the tree's own
    float oursOsc = sin(uOursWindTime * 1.31 + oursPh) + 0.3 * sin(uOursWindTime * 2.87 + oursPh * 1.7);
    float oursAmp;
    if (aOursSway < 1.5) {
      // a tree: still at the foot, about 20 cm at 10 m at full gust, capped at 20 m
      float oursN = min(oursH / 10.0, 2.0);
      oursAmp = 0.2 * oursN * oursN;
    } else {
      // a small plant bends from the ground: about 7 cm at 0.5 m, 17 cm at 1 m (the user, 2026-12-14: low grass clumps barely moved
      // with the old 0.1 h^2, 2.5 cm at 0.5 m)
      oursAmp = 0.12 * min(oursH, 1.0) + 0.05 * min(oursH * oursH, 2.25);
    }
    vec2 oursOff = oursDir * oursAmp * oursS * (0.55 + 0.45 * oursOsc);
    pos.xz += oursOff;
    if (aOursSway < 1.5) pos.y -= 0.15 * length(oursOff); // a tree's top dips a little as it leans
  #ifdef ALPHA_TEST
    // the leaves flutter with the gusts (their own fast phase per vertex)
    float oursF = 0.035 * min(oursH / 4.0 + 0.3, 1.5) * oursS * (0.4 + oursGust);
    vec3 oursP = pos * vec3(1.3, 0.9, 1.7);
    pos += oursF * vec3(sin(uOursWindTime * 5.73 + dot(oursP, vec3(1.0, 0.6, 0.8))), 0.6 * sin(uOursWindTime * 7.19 + dot(oursP, vec3(0.7, 1.1, 0.5))), sin(uOursWindTime * 6.29 + dot(oursP, vec3(0.9, 0.4, 1.2))));
  #endif
  }
#endif
`;
