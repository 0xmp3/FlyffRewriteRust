// Ours, not upstream's: lightning and thunder (plan step 3; notes in Documents\Flyff\notes\weather.md). The original game has no
// weather lightning (its thunder art is a small map effect), so this is freestyled.
//
// Driven by the weather's `lightning` channel (state.ts: the storm preset). While it is up, strikes come every few seconds (6-20 s at
// full strength), each somewhere around the camera:
//   flash    1-3 flickering pulses (~60 ms decay each): the world's ambient and fog light up cold white (rainMood.ts adds it), the
//            sky clouds glow from inside, most toward the strike (clouds/skyClouds.ts reads `lightningFlash()`);
//   bolt     some strikes, 180-450 m away: a jagged procedural bolt (midpoint displacement with a few branches) from the cloud base to
//            the ground, drawn additive with a soft glow in the weather pass, depth-tested (hills hide it), gone within a quarter second;
//   thunder  after the sound's travel time (distance / 343 m/s): the game's own storm skill sounds slowed and muffled through Web
//            Audio (deeper and duller the farther away), plus a quieter late copy for the rumble; on the game's SFX volume.
// No strikes indoors or with Weather: Ours off (the channel is 0 then).

import {
  AdditiveBlending,
  BufferAttribute,
  BufferGeometry,
  DynamicDrawUsage,
  GLSL3,
  Mesh,
  RawShaderMaterial,
  Scene,
  type Vector3,
} from 'three';
import type { PassContext } from '../../../render/passes';
import { playThunder } from './thunder';

interface Strike {
  /** Seconds (performance clock) of the first pulse. */
  readonly t0: number;
  /** The pulses' offsets (s) and strengths. */
  readonly pulses: readonly (readonly [number, number])[];
  /** Direction from the camera (three.js space, horizontal unit) and distance, metres. */
  readonly dir: readonly [number, number];
  readonly dist: number;
  readonly bolt: boolean;
  thunderDone: boolean;
}

/** Strikes no closer than this, metres; bolts only within BOLT_MAX (inside the view's far plane at every View distance). */
const MIN_DIST = 180;
const MAX_DIST = 1600;
const BOLT_MAX = 450;
/** The bolt's top, metres above the camera (the cloud base sits above the flight ceiling). */
const BOLT_TOP = 260;
const SOUND_SPEED = 343;

let strikes: Strike[] = [];
let nextAt = -1;
let flash = 0;
let flashDir: [number, number, number] = [0, 1, 0];
let count = 0;
let rand = mulberry(0x51ed27);
/** Test knob: every strike is shown this many seconds after its start (`null` = live): a flash held still for a screenshot. */
let held: number | null = null;

/** Probe: hold strikes at `t` seconds into their flash (`null` = live). */
export function lightningHold(t: number | null): void {
  held = t;
}

/** The clock a strike is shown at. */
function at(s: Strike, now: number): number {
  return held === null ? now : s.t0 + held;
}

function mulberry(a: number): () => number {
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** How bright the flash is now, 0..~1.3 (rainMood.ts lights the world with it, the clouds glow with it). */
export function lightningFlash(): number {
  return flash;
}

/** The flash's direction from the camera (three.js space, unit), for the clouds' glow. */
export function lightningDir(): readonly [number, number, number] {
  return flashDir;
}

/** The camera's horizontal forward (three.js space), from the last pass: test strikes land in view. */
let forward: [number, number] = [0, -1];

/** Probe / tests: a strike now, in front of the camera (`dist` metres, default random; within 450 m always with a bolt), regardless
 * of the channel. */
export function strikeNow(dist?: number): void {
  const a = Math.atan2(forward[1], forward[0]) + (rand() - 0.5) * 0.5;
  addStrike(performance.now() / 1000, dist, [Math.cos(a), Math.sin(a)]);
}

function addStrike(now: number, dist?: number, toward?: readonly [number, number]): void {
  const a = rand() * Math.PI * 2;
  const d = dist ?? MIN_DIST + (MAX_DIST - MIN_DIST) * rand() * rand();
  const pulses: [number, number][] = [[0, 1]];
  let t = 0;
  const n = 1 + Math.floor(rand() * 3);
  for (let i = 1; i < n; i++) {
    t += 0.07 + rand() * 0.18;
    pulses.push([t, 0.45 + rand() * 0.55]);
  }
  strikes.push({
    t0: now,
    pulses,
    dir: toward ?? [Math.cos(a), Math.sin(a)],
    dist: d,
    bolt: d <= BOLT_MAX && (toward !== undefined || rand() < 0.75),
    thunderDone: false,
  });
  count++;
}

/** Every frame (rainMood.ts): new strikes by the channel, the flash, the thunder that is due. Returns the flash. */
export function stepLightning(channel: number, outdoor: boolean): number {
  const now = performance.now() / 1000;
  if (channel > 0.2 && outdoor) {
    if (nextAt < 0) nextAt = now + 2 + rand() * 6;
    if (now >= nextAt) {
      addStrike(now);
      nextAt = now + (6 + rand() * 14) / channel;
    }
  } else {
    nextAt = -1;
  }
  flash = 0;
  let best = 0;
  for (const s of strikes) {
    // farther strikes light the world less (the cloud glow keeps them visible)
    const near = 1 - Math.min(1, (s.dist - MIN_DIST) / (MAX_DIST - MIN_DIST));
    const k = 0.35 + 0.65 * near;
    let f = 0;
    const sn = at(s, now);
    for (const [off, str] of s.pulses) {
      const dt = sn - s.t0 - off;
      if (dt >= 0) f += str * Math.exp(-dt / 0.06);
    }
    f *= k;
    if (f > best) {
      best = f;
      const len = Math.hypot(s.dir[0], s.dist / 2000, s.dir[1]);
      flashDir = [s.dir[0] / len, s.dist / 2000 / len + 0.15, s.dir[1] / len];
    }
    flash += f;
    if (!s.thunderDone && now >= s.t0 + s.dist / SOUND_SPEED) {
      s.thunderDone = true;
      playThunder(s.dist, rand);
    }
  }
  flash = Math.min(1.3, flash);
  strikes = strikes.filter((s) => !s.thunderDone || now - s.t0 < 1.5 || held !== null);
  return flash;
}

// ---- the bolt

const BOLT_VERTEX = /* glsl */ `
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

const BOLT_FRAGMENT = /* glsl */ `
precision highp float;
uniform float uAlpha;
in vec2 vUv;
layout(location = 0) out highp vec4 fragColor;
void main() {
  // across: a hot white core and a violet-blue glow (uv.y: 0 core ribbon, 1 glow ribbon)
  float x = abs(vUv.x * 2.0 - 1.0);
  float core = pow(1.0 - x, 2.0);
  vec3 c = mix(vec3(1.0, 1.0, 1.0), vec3(0.55, 0.6, 1.0), vUv.y);
  float a = mix(core, core * 0.35, vUv.y) * uAlpha;
  fragColor = vec4(c * a, a);
}
`;

const MAX_POINTS = 512;

interface Bolt {
  readonly scene: Scene;
  readonly mesh: Mesh<BufferGeometry, RawShaderMaterial>;
  readonly pos: Float32Array;
  readonly uv: Float32Array;
}

let bolt: Bolt | null = null;
/** The current strike's polylines (world points), rebuilt per strike. */
let lines: { pts: [number, number, number][]; width: number }[] = [];
let linesOf: Strike | null = null;

function buildBolt(): Bolt {
  const g = new BufferGeometry();
  const pos = new Float32Array(MAX_POINTS * 2 * 2 * 3 * 3);
  const uv = new Float32Array(MAX_POINTS * 2 * 2 * 3 * 2);
  const pa = new BufferAttribute(pos, 3);
  pa.setUsage(DynamicDrawUsage);
  const ua = new BufferAttribute(uv, 2);
  ua.setUsage(DynamicDrawUsage);
  g.setAttribute('position', pa);
  g.setAttribute('uv', ua);
  g.setDrawRange(0, 0);
  const m = new RawShaderMaterial({
    name: 'ours-lightning',
    glslVersion: GLSL3,
    vertexShader: BOLT_VERTEX,
    fragmentShader: BOLT_FRAGMENT,
    uniforms: { uAlpha: { value: 0 } },
    transparent: true,
    blending: AdditiveBlending,
    depthTest: true,
    depthWrite: false,
  });
  const mesh = new Mesh(g, m);
  mesh.frustumCulled = false;
  mesh.matrixAutoUpdate = false;
  const scene = new Scene();
  scene.matrixAutoUpdate = false;
  scene.matrixWorldAutoUpdate = false;
  scene.add(mesh);
  return { scene, mesh, pos, uv };
}

/** Midpoint displacement between a and b, `depth` levels, sideways by `rough` x length. */
function jag(
  a: [number, number, number],
  b: [number, number, number],
  depth: number,
  rough: number,
  out: [number, number, number][],
): void {
  if (depth === 0) {
    out.push(b);
    return;
  }
  const len = Math.hypot(b[0] - a[0], b[1] - a[1], b[2] - a[2]);
  const m: [number, number, number] = [
    (a[0] + b[0]) / 2 + (rand() - 0.5) * rough * len,
    (a[1] + b[1]) / 2 + (rand() - 0.5) * rough * len * 0.3,
    (a[2] + b[2]) / 2 + (rand() - 0.5) * rough * len,
  ];
  jag(a, m, depth - 1, rough, out);
  jag(m, b, depth - 1, rough, out);
}

function makeLines(s: Strike, cam: Vector3): void {
  const x = cam.x + s.dir[0] * s.dist;
  const z = cam.z + s.dir[1] * s.dist;
  const top: [number, number, number] = [
    x + (rand() - 0.5) * 60,
    cam.y + BOLT_TOP,
    z + (rand() - 0.5) * 60,
  ];
  const ground: [number, number, number] = [x, cam.y - 40, z];
  const main: [number, number, number][] = [top];
  jag(top, ground, 6, 0.5, main);
  lines = [{ pts: main, width: 3 }];
  // a few branches from the upper two thirds, shorter, thinner, heading down and away
  const nb = 2 + Math.floor(rand() * 3);
  for (let i = 0; i < nb; i++) {
    const from = main[Math.floor(rand() * main.length * 0.66)] ?? top;
    const to: [number, number, number] = [
      from[0] + (rand() - 0.5) * 120,
      from[1] - 40 - rand() * 90,
      from[2] + (rand() - 0.5) * 120,
    ];
    const br: [number, number, number][] = [from];
    jag(from, to, 4, 0.6, br);
    lines.push({ pts: br, width: 1.4 });
  }
  linesOf = s;
}

/** The weather pass (rainStreaks.ts calls it): the bolt of the strike in progress, if it has one. */
export function oursLightningPass(ctx: PassContext): void {
  const now = performance.now() / 1000;
  const e = ctx.camera.camera.matrixWorld.elements;
  const fl = Math.hypot(e[8], e[10]) || 1;
  forward = [-e[8] / fl, -e[10] / fl];
  const s = strikes.find((x) => x.bolt && at(x, now) - x.t0 < 0.45);
  if (!s) return;
  const cam = ctx.camera.camera;
  if (linesOf !== s) makeLines(s, cam.position);
  bolt ??= buildBolt();
  // the bolt flickers with its strike's pulses
  let a = 0;
  for (const [off, str] of s.pulses) {
    const dt = at(s, now) - s.t0 - off;
    if (dt >= 0) a += str * Math.exp(-dt / 0.09);
  }
  const u = bolt.mesh.material.uniforms as Record<string, { value: number }>;
  const ua = u['uAlpha'];
  if (ua) ua.value = Math.min(1, a);
  // camera-facing ribbons, two per segment: the core (uv.y 0) and a 6x wider glow (uv.y 1)
  let v = 0;
  const P = bolt.pos;
  const UV = bolt.uv;
  const cp = cam.position;
  for (const l of lines) {
    for (let i = 0; i + 1 < l.pts.length && v + 12 <= MAX_POINTS * 12; i++) {
      const p0 = l.pts[i];
      const p1 = l.pts[i + 1];
      if (!p0 || !p1) continue;
      const dx = p1[0] - p0[0];
      const dy = p1[1] - p0[1];
      const dz = p1[2] - p0[2];
      const tx = cp.x - p0[0];
      const ty = cp.y - p0[1];
      const tz = cp.z - p0[2];
      // side = normalize(cross(segment, to camera))
      let sx = dy * tz - dz * ty;
      let sy = dz * tx - dx * tz;
      let sz = dx * ty - dy * tx;
      const sl = Math.hypot(sx, sy, sz) || 1;
      sx /= sl;
      sy /= sl;
      sz /= sl;
      for (const [w, layer] of [
        [l.width, 0],
        [l.width * 8, 1],
      ] as const) {
        const hx = sx * w;
        const hy = sy * w;
        const hz = sz * w;
        const quad: [number, number, number, number][] = [
          [p0[0] - hx, p0[1] - hy, p0[2] - hz, 0],
          [p0[0] + hx, p0[1] + hy, p0[2] + hz, 1],
          [p1[0] + hx, p1[1] + hy, p1[2] + hz, 1],
          [p0[0] - hx, p0[1] - hy, p0[2] - hz, 0],
          [p1[0] + hx, p1[1] + hy, p1[2] + hz, 1],
          [p1[0] - hx, p1[1] - hy, p1[2] - hz, 0],
        ];
        for (const q of quad) {
          P[v * 3] = q[0];
          P[v * 3 + 1] = q[1];
          P[v * 3 + 2] = q[2];
          UV[v * 2] = q[3];
          UV[v * 2 + 1] = layer;
          v++;
        }
      }
    }
  }
  const g = bolt.mesh.geometry;
  (g.getAttribute('position') as BufferAttribute).needsUpdate = true;
  (g.getAttribute('uv') as BufferAttribute).needsUpdate = true;
  g.setDrawRange(0, v);
  ctx.device.renderLayer(bolt.scene, cam, null, false);
}

/** Probe. */
export function lightningDebug(): {
  strikes: number;
  pending: number;
  flash: number;
  nextIn: number | null;
} {
  const now = performance.now() / 1000;
  return {
    strikes: count,
    pending: strikes.length,
    flash: Math.round(flash * 1000) / 1000,
    nextIn: nextAt < 0 ? null : Math.round((nextAt - now) * 10) / 10,
  };
}

/** Tests: a fixed random sequence. */
export function lightningSeed(seed: number): void {
  rand = mulberry(seed);
}
