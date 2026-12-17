// Ours, not upstream's: "Night sky: Ours" (the user, 2026-12-14: "i dont mind taking the chance of no painted clouds for the night sky,
// and just literally freestyling a night sky. we need stars and galaxies... the moon... needs a real shine"). The night painting
// (`skybox03.dds`, 2048 x 512 over the whole cylinder) shows its stars as blocky squares at high resolutions; this sky is drawn from
// formulas every frame, so it is sharp at any size and needs no texture of its own:
//
//   base      a dark blue gradient, zenith to the night painting's own horizon colour (skyLight.ts), so the edge of the world matches
//   stars     three layers of hashed cells on a cube around the camera, each a point one to two pixels wide whatever the
//             resolution, a magnitude spread (many faint, few bright), colours blue-white to warm, a faint twinkle
//   galaxy    a band across the sky: a teal-green core and purple edges (the painting's own tints), dark dust lanes, a haze of tiny
//             stars inside it; faint nebula patches elsewhere
//   moon      the disc's edge drawn here (crisp), upstream's moon texture only for its grey patches (fine noise on top), limb
//             darkening, a tight corona and a wide soft halo
//
// Drawn in the sky pass after upstream's painting and moon, before our clouds, with alpha = the night layer's weight, so dusk and dawn
// cross-fade with the painting as upstream's schedule does. Called from `oursSkyClouds` (no hook line of its own); the moon's place and
// texture come from one `ours:` line in `render/sky/Sky.ts` (`oursMoonAt`).

import {
  GLSL3,
  Matrix4,
  Mesh,
  NormalBlending,
  OrthographicCamera,
  PlaneGeometry,
  RawShaderMaterial,
  Scene,
  type Texture,
  Vector2,
  Vector3,
  type Data3DTexture,
} from 'three';
import type { PassContext } from '../../../render/passes';
import type { SkyLayer } from '../../../render/sky/schedule';
import { SKY_HORIZON } from '../skyLight';
import { oursGraphics } from '../store';
import { DARK_SKY, oursNightDark } from '../nightDark';
import { cloudNoise } from './noise';

/** The moon disc's angular radius (radians) and how much of upstream's moon texture the disc fills. */
export const MOON_RADIUS = 0.05;
export const MOON_TEX_FILL = 0.9;

const VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }
`;

const FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler3D;
uniform sampler3D uNoise;
uniform sampler2D uMoonTex;
uniform mat4 uInvViewProj;
uniform vec3 uCam;
uniform vec2 uSize;
uniform float uPixel;
uniform float uTime;
uniform float uWeight;
uniform vec3 uHorizon;
uniform vec3 uMoonDir;
uniform float uMoonOn;
uniform float uMoonTexOn;
// auroras: strength 0..1 (0 = none tonight) and the colour scheme (0 classic green with red / purple tops, 1 red-dominant)
uniform float uAurora;
uniform float uAuroraHue;
// "Night darkness": the sky's glow (base, galaxy, nebulae) goes darker; stars, moon and auroras keep their light
uniform float uDark;
layout(location = 0) out highp vec4 fragColor;

const float MOON_R = ${MOON_RADIUS.toFixed(4)};
const float MOON_FILL = ${MOON_TEX_FILL.toFixed(3)};

uvec3 pcg3d(uvec3 v) {
  v = v * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v ^= v >> 16u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  return v;
}
vec3 hash3(uvec3 c) { return vec3(pcg3d(c)) / 4294967295.0; }

// the direction on a cube: face index and its 0..1 coordinates
vec3 cubeUv(vec3 d) {
  vec3 a = abs(d);
  if (a.x >= a.y && a.x >= a.z) return vec3(d.x > 0.0 ? 0.0 : 1.0, (vec2(d.z, d.y) / a.x) * 0.5 + 0.5);
  if (a.y >= a.z) return vec3(d.y > 0.0 ? 2.0 : 3.0, (vec2(d.x, d.z) / a.y) * 0.5 + 0.5);
  return vec3(d.z > 0.0 ? 4.0 : 5.0, (vec2(d.x, d.y) / a.z) * 0.5 + 0.5);
}
vec3 cubeDir(float face, vec2 uv) {
  vec2 p = uv * 2.0 - 1.0;
  if (face == 0.0) return normalize(vec3(1.0, p.y, p.x));
  if (face == 1.0) return normalize(vec3(-1.0, p.y, p.x));
  if (face == 2.0) return normalize(vec3(p.x, 1.0, p.y));
  if (face == 3.0) return normalize(vec3(p.x, -1.0, p.y));
  if (face == 4.0) return normalize(vec3(p.x, p.y, 1.0));
  return normalize(vec3(p.x, p.y, -1.0));
}

// one star layer: at most one star per cell, kept away from the cell's edge so one cell is enough to look at
vec3 starLayer(vec3 d, float cells, float chance, float bright, uint salt, float boost) {
  vec3 fu = cubeUv(d);
  vec2 g = fu.yz * cells;
  vec2 cell = floor(g);
  vec3 h = hash3(uvec3(uvec2(cell), uint(fu.x) * 977u + salt));
  if (h.x > chance * boost) return vec3(0.0);
  vec2 pos = (cell + 0.15 + 0.7 * h.yz) / cells;
  vec3 sd = cubeDir(fu.x, pos);
  float ang = length(d - sd); // the chord: the angle, at these sizes
  // a point one to two pixels wide: the falloff is in pixels, not in degrees
  float px = ang / uPixel;
  vec3 h2 = hash3(uvec3(uvec2(cell) + 17u, salt + 5u));
  float mag = pow(h2.x, 6.0) * bright + 0.08;
  float size = 0.55 + 0.6 * h2.x;
  float core = exp(-px * px / (size * size));
  float twinkle = 0.75 + 0.25 * sin(uTime * (1.5 + 3.0 * h2.y) + h2.z * 6.283);
  vec3 tint = mix(vec3(0.75, 0.85, 1.0), vec3(1.0, 0.86, 0.68), h2.z);
  // bright stars get a faint glow around the point
  float glow = exp(-px / (2.5 * size)) * smoothstep(0.6, 1.0, h2.x) * 0.12;
  return tint * (core + glow) * mag * twinkle;
}

// auroras: curtains hanging in a band of the sky, sampled at a few heights (green low, red / purple high), streaked and rippling
vec3 aurora(vec3 dir) {
  if (uAurora <= 0.0 || dir.y < 0.02) return vec3(0.0);
  float t = uTime * 0.03;
  vec3 acc = vec3(0.0);
  float jit = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
  for (int i = 0; i < 10; i++) {
    float hf = (float(i) + jit) / 10.0;
    float h = 1.0 + hf * 1.8;
    vec2 p = dir.xz * (h / dir.y);
    float wob = texture(uNoise, vec3(p * 0.07, t * 0.15)).r - 0.5;
    // the sway: slow folds rolling along the curtain, a quicker ripple running through them (both travel, so the curtain waves)
    float w = p.y + 0.9 * sin(p.x * 0.33 + uTime * 0.16) + 0.45 * sin(p.x * 0.85 - uTime * 0.27)
            + 0.14 * sin(p.x * 2.6 - uTime * 0.9 + hf * 1.5) + wob * 1.3;
    float ribbon = exp(-pow((w - 1.9) / 0.2, 2.0)) + 0.7 * exp(-pow((w - 3.4) / 0.17, 2.0));
    if (ribbon < 0.002) continue;
    // rays: along the curtain only (they converge toward the zenith, as real ones do)
    float sv = texture(uNoise, vec3(p.x * 2.4 + wob * 0.6 + uTime * 0.035, 0.37, uTime * 0.02)).g;
    float streak = 0.15 + 1.2 * sv * sv;
    float prof = smoothstep(0.0, 0.06, hf) * exp(-hf * 1.6);
    vec3 c = mix(vec3(0.12, 1.0, 0.42), vec3(0.75, 0.12, 0.55), smoothstep(0.3, 0.85, hf));
    vec3 red = mix(vec3(1.0, 0.16, 0.32), vec3(0.62, 0.1, 0.75), smoothstep(0.25, 0.9, hf));
    c = mix(c, red * 1.15, uAuroraHue);
    acc += c * ribbon * streak * prof;
  }
  // a slow pulse, and a softer fade at the horizon
  float pulse = 0.88 + 0.12 * sin(uTime * 0.21) * sin(uTime * 0.13 + 1.0);
  return acc * 0.85 * pulse * uAurora * smoothstep(0.02, 0.12, dir.y);
}

void main() {
  vec2 ndc = gl_FragCoord.xy / uSize * 2.0 - 1.0;
  vec4 far = uInvViewProj * vec4(ndc, 1.0, 1.0);
  vec3 dir = normalize(far.xyz / far.w - uCam);
  float el = dir.y;
  // under the horizon only the horizon colour (the ground covers it anyway; those pixels cost nothing)
  if (el < -0.05) { fragColor = vec4(uHorizon, uWeight); return; }

  // the base: a deep blue zenith down to the night painting's horizon colour
  vec3 zenith = vec3(0.012, 0.018, 0.05);
  vec3 col = mix(uHorizon, zenith, smoothstep(-0.02, 0.55, el));

  // the galaxy: a band around a tilted great circle
  vec3 gN = normalize(vec3(0.35, 0.55, 0.76));
  float b = dot(dir, gN);
  float band = exp(-b * b / 0.05);
  vec4 n1 = texture(uNoise, dir * 1.3 + 0.2);
  vec4 n2 = texture(uNoise, dir * 3.7 + 0.5);
  float cloud = band * (0.45 + 0.55 * n1.r) * (0.6 + 0.4 * n2.g);
  float lanes = smoothstep(0.55, 0.85, n2.r) * exp(-b * b / 0.006);
  cloud *= 1.0 - 0.75 * lanes;
  vec3 core = vec3(0.22, 0.42, 0.33);
  vec3 edge = vec3(0.26, 0.15, 0.40);
  col += mix(edge, core, exp(-b * b / 0.012)) * cloud * 0.75;
  // nebula patches
  vec4 n3 = texture(uNoise, dir * 0.9 + 0.7);
  col += vec3(0.22, 0.08, 0.26) * smoothstep(0.6, 0.95, n3.g) * 0.2;
  col += vec3(0.06, 0.16, 0.2) * smoothstep(0.65, 0.95, n3.b) * 0.08;

  // stars: denser in the band; fewer towards the horizon haze
  float vis = smoothstep(-0.02, 0.2, el);
  vec3 stars = starLayer(dir, 40.0, 0.55, 2.2, 1u, 1.0)
             + starLayer(dir, 110.0, 0.5, 0.9, 2u, 1.0)
             + starLayer(dir, 260.0, 0.35, 0.45, 3u, 0.4 + 2.2 * band);
  col *= uDark;
  col += stars * vis;
  col += aurora(dir);

  // the moon
  if (uMoonOn > 0.5) {
    float ang = length(dir - uMoonDir); // the chord (2 sin(a/2)): the angle within a few percent near the moon
    // halo: a wide soft glow and a tight corona
    col += vec3(0.30, 0.36, 0.48) * exp(-ang / 0.32) * 0.3;
    col += vec3(0.75, 0.80, 0.90) * exp(-max(ang - MOON_R, 0.0) / (MOON_R * 0.5)) * 0.42;
    float disc = 1.0 - smoothstep(MOON_R - uPixel, MOON_R + uPixel, ang);
    if (disc > 0.0) {
      vec3 up = abs(uMoonDir.y) < 0.95 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
      vec3 T = normalize(cross(up, uMoonDir));
      vec3 B = cross(uMoonDir, T);
      vec2 local = vec2(dot(dir, T), dot(dir, B)) / MOON_R;
      float r2 = clamp(dot(local, local), 0.0, 1.0);
      float patches = 0.8;
      if (uMoonTexOn > 0.5) {
        vec3 t = texture(uMoonTex, local * 0.5 * MOON_FILL + 0.5).rgb;
        patches = dot(t, vec3(0.333));
        patches = mix(0.55, 1.0, smoothstep(0.15, 0.85, patches));
      }
      vec4 fine = texture(uNoise, vec3(local * 0.9, 0.4));
      float grain = 0.88 + 0.24 * fine.a;
      float limb = pow(1.0 - r2, 0.25);
      vec3 moon = vec3(0.98, 0.97, 0.92) * patches * grain * (0.55 + 0.45 * limb) * 1.25;
      col = mix(col, moon, disc);
    }
  }
  fragColor = vec4(col, uWeight);
}
`;

const uniforms = {
  uNoise: { value: null as Data3DTexture | null },
  uMoonTex: { value: null as Texture | null },
  uInvViewProj: { value: new Matrix4() },
  uCam: { value: new Vector3() },
  uSize: { value: new Vector2(1, 1) },
  uPixel: { value: 0.001 },
  uTime: { value: 0 },
  uWeight: { value: 0 },
  uHorizon: { value: new Vector3(0.19, 0.18, 0.23) },
  uMoonDir: { value: new Vector3(0, 1, 0) },
  uMoonOn: { value: 0 },
  uMoonTexOn: { value: 0 },
  uAurora: { value: 0 },
  uAuroraHue: { value: 0 },
  uDark: { value: 1 },
};

let scene: Scene | null = null;
const camera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
const viewProj = new Matrix4();
let moon: { dir: Vector3; tex: Texture | null } | null = null;
const moonSlot: { dir: Vector3; tex: Texture | null } = { dir: new Vector3(), tex: null };
let drawn = false;
/** Test knob: null = the night's own choice; a number forces the strength (0..1). */
let auroraForce: { strength: number; hue: number } | null = null;

/** Real-time windows of this length share one choice (everyone on the server sees the same sky). */
export const AURORA_WINDOW_MS = 2 * 3600 * 1000;
/** Share of windows with auroras, and of those with the red-dominant scheme. */
export const AURORA_CHANCE = 1 / 3;
export const AURORA_RED_CHANCE = 0.2;

function hash01(n: number, salt: number): number {
  let x = (Math.imul(n ^ 0x9e3779b9, 0x85ebca6b) ^ salt) >>> 0;
  x = Math.imul(x ^ (x >>> 13), 0xc2b2ae35) >>> 0;
  return ((x ^ (x >>> 16)) >>> 0) / 4294967296;
}

/** Whether there are auroras at real time `ms` (0..1, eased in and out over the window's first and last ten minutes) and their scheme. */
export function auroraAt(ms: number): { strength: number; hue: number } {
  const win = Math.floor(ms / AURORA_WINDOW_MS);
  if (hash01(win, 1) >= AURORA_CHANCE) return { strength: 0, hue: 0 };
  const into = ms - win * AURORA_WINDOW_MS;
  const edge = 10 * 60 * 1000;
  const k = Math.min(1, into / edge, (AURORA_WINDOW_MS - into) / edge);
  return { strength: k * k * (3 - 2 * k), hue: hash01(win, 2) < AURORA_RED_CHANCE ? 1 : 0 };
}

/** Probe knob: force auroras (strength 0..1, hue 0 classic / 1 red); no argument = back to the night's own choice. */
export function auroraTune(strength?: number, hue = 0): { strength: number; hue: number } | null {
  auroraForce = strength === undefined ? null : { strength, hue };
  return auroraForce;
}

/** `render/sky/Sky.ts` (ours: line): where upstream draws the moon this frame (its LH sky-view centre) and its texture. */
export function oursMoonAt(centreLH: readonly [number, number, number], tex: Texture | null): void {
  // (one object reused: no allocation a frame)
  moonSlot.dir.set(centreLH[0], centreLH[1], -centreLH[2]).normalize();
  moonSlot.tex = tex;
  moon = moonSlot;
}

/** From `oursSkyClouds` (the sky pass): our night sky when "Night sky" is Ours and the night layer shows. */
export function renderNightSky(ctx: PassContext, layers: readonly SkyLayer[]): void {
  drawn = false;
  const m = moon;
  moon = null;
  if (oursGraphics().effective().nightSky !== 1) return;
  const w = layers.reduce((acc, l) => acc + (l.kind === 'night' ? l.weight / 255 : 0), 0);
  if (w <= 0.001) return;
  if (!scene) {
    const mat = new RawShaderMaterial({
      name: 'ours-night-sky',
      glslVersion: GLSL3,
      vertexShader: VERTEX,
      fragmentShader: FRAGMENT,
      uniforms,
      depthTest: false,
      depthWrite: false,
      transparent: true,
      blending: NormalBlending,
    });
    const mesh = new Mesh(new PlaneGeometry(2, 2), mat);
    mesh.frustumCulled = false;
    scene = new Scene();
    scene.add(mesh);
  }
  const cam = ctx.camera.camera;
  viewProj.multiplyMatrices(cam.projectionMatrix, cam.matrixWorldInverse);
  const u = uniforms;
  u.uNoise.value = cloudNoise(ctx.device.renderer);
  u.uInvViewProj.value.copy(viewProj).invert();
  u.uCam.value.copy(ctx.camera.position);
  u.uSize.value.set(ctx.device.bufferWidth, ctx.device.bufferHeight);
  // one pixel's angle: the vertical field of view over the frame's height
  u.uPixel.value =
    (((cam as { fov?: number }).fov ?? 45) * (Math.PI / 180)) /
    Math.max(1, ctx.device.bufferHeight);
  // wrapped once a day, not every hour (the auroras and twinkles snapped at each wrap, B31); float precision at a day: ~8 ms
  u.uTime.value = (performance.now() / 1000) % 86400;
  u.uWeight.value = Math.min(1, w);
  const h = SKY_HORIZON.night;
  u.uHorizon.value.set(h[0] / 255, h[1] / 255, h[2] / 255);
  u.uMoonOn.value = m ? 1 : 0;
  if (m) u.uMoonDir.value.copy(m.dir);
  u.uMoonTex.value = m?.tex ?? null;
  u.uMoonTexOn.value = m?.tex ? 1 : 0;
  const a = auroraForce ?? auroraAt(Date.now());
  u.uAurora.value = a.strength;
  u.uAuroraHue.value = a.hue;
  u.uDark.value = 1 - DARK_SKY * oursNightDark();
  ctx.device.renderLayer(scene, camera, null, false);
  drawn = true;
}

/** Probe. */
export function nightSkyDebug(): {
  drawn: boolean;
  weight: number;
  aurora: number;
  auroraHue: number;
} {
  return {
    drawn,
    weight: uniforms.uWeight.value,
    aurora: uniforms.uAurora.value,
    auroraHue: uniforms.uAuroraHue.value,
  };
}
