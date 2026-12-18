// Ours, not upstream's: "Rain: Ours", the rain streaks (notes in Documents\Flyff\notes\weather.md).
//
// Upstream's rain (render/sky/Weather.ts, the original's SkyBox.cpp) is 300 grey quads 1 cm x 2 m in a 25 m box around the player,
// simulated on the CPU. Ours is drawn entirely on the GPU: up to 12 000 streaks in a box around the camera, each falling at its own
// speed, anchored in the world (walking through the rain does not drag it along), drifting with the wind (wind.ts's direction) and
// stretched along its motion. Each streak is at least about one pixel wide, its brightness spread over that width, so far streaks
// thin out instead of shimmering. Coloured by the hour's light (the fog colour and the direct light): pale grey by day, dim at night.
// Faded near the camera, toward the box's edge and with the rain's amount (rainState.ts), so showers come and go smoothly.
//
// Hooks (ours: lines in render/sky/Weather.ts): `oursRainHidesStock` hides upstream's drops while ours is on (its splashes stay, they
// follow upstream's own Weather option); `oursRainPass` draws ours in the weather pass (depth test on, no depth write).

import {
  AdditiveBlending,
  BufferAttribute,
  GLSL3,
  InstancedBufferAttribute,
  InstancedBufferGeometry,
  Mesh,
  RawShaderMaterial,
  Scene,
  Vector2,
  Vector3,
} from 'three';
import type { PassContext } from '../../../render/passes';
import { oursGraphics } from '../store';
import { windUniforms } from '../wind';
import { POINT_LIGHT_GLSL, pointUniforms } from '../pointLights';
import { oursRainAmount } from './rainState';
import { weatherChannels } from './state';
import { oursLightningPass } from './lightning';

/** Most streaks drawn (slider step 10); step n draws n / 10 of them. */
const MAX_STREAKS = 12000;
/** The box around the camera, metres: width (x, z) and height. */
const BOX_W = 36;
const BOX_H = 24;
/** Fall speed, m/s (real rain: 6-9 m/s), and the streak's length as an exposure time in seconds. */
const FALL_SPEED = 8.5;
const EXPOSURE = 0.06;

const VERTEX = /* glsl */ `
precision highp float;
uniform mat4 viewMatrix;
uniform mat4 projectionMatrix;
uniform vec3 uCam;
uniform float uTime;
uniform vec2 uWind;
uniform vec2 uDrift; // the wind's travel so far, added up per frame on the CPU and wrapped to the box (no jumps when the wind turns)
uniform float uPixel;
uniform float uAlpha;
uniform vec3 uColor;
${POINT_LIGHT_GLSL}
in vec2 position; // x across -0.5..0.5, y along 0 (tail) .. 1 (head)
in vec4 aSeed;
out vec2 vUv;
out float vAlpha;
out vec3 vColor;
void main() {
  float spd = ${FALL_SPEED.toFixed(2)} * (0.75 + 0.5 * aSeed.w);
  vec3 vel = vec3(uWind.x, -spd, uWind.y);
  float H = ${BOX_H.toFixed(1)};
  float W = ${BOX_W.toFixed(1)};
  // the fall: 0..1 through the box height, each streak at its own phase and speed
  float fall = fract(aSeed.y + uTime * spd / H);
  // anchored in the world (x, z) and wrapped around the camera; the wind carries the whole field
  vec2 wxz = aSeed.xz * W + uDrift + uWind * (fall * H / spd);
  vec2 rel = (fract((wxz - uCam.xz) / W + 0.5) - 0.5) * W;
  vec3 p = vec3(uCam.x + rel.x, uCam.y + H * 0.45 - fall * H, uCam.z + rel.y);
  vec3 toCam = uCam - p;
  float dist = length(toCam);
  vec3 dir = normalize(vel);
  vec3 side = cross(dir, toCam / max(dist, 1e-3));
  float sl = length(side);
  side = sl > 1e-3 ? side / sl : vec3(1.0, 0.0, 0.0);
  // at least ~1.2 pixels wide; the brightness is spread over the width so a far streak is fainter, not wider and brighter
  float w0 = 0.012;
  float w = max(w0, dist * uPixel * 1.2);
  float len = length(vel) * ${EXPOSURE.toFixed(3)};
  vec3 v = p + side * position.x * w + dir * (position.y - 1.0) * len;
  // fades: very near the eye, toward the box's edge, at the top and bottom of the box
  float r = length(rel);
  float fade = smoothstep(1.0, 3.5, dist) * (1.0 - smoothstep(W * 0.3, W * 0.5, r));
  fade *= smoothstep(0.0, 0.08, fall) * (1.0 - smoothstep(0.85, 1.0, fall));
  vAlpha = uAlpha * fade * (w0 / w) * (0.55 + 0.45 * aSeed.w);
  vUv = position;
  // the night lights around light the drops near them (rain is seen at night where a lamp shines through it)
  vColor = uColor + (uOursPLN > 0.0 ? oursPointLight(p, toCam / max(dist, 1e-3)) * 1.6 : vec3(0.0));
  gl_Position = projectionMatrix * viewMatrix * vec4(v, 1.0);
}
`;

const FRAGMENT = /* glsl */ `
precision highp float;
in vec2 vUv;
in float vAlpha;
in vec3 vColor;
layout(location = 0) out highp vec4 fragColor;
void main() {
  float across = 1.0 - clamp(abs(vUv.x) * 2.0, 0.0, 1.0);
  float along = smoothstep(0.0, 0.7, vUv.y);
  fragColor = vec4(vColor, vAlpha * across * along);
}
`;

interface Rain {
  readonly scene: Scene;
  readonly mesh: Mesh<InstancedBufferGeometry, RawShaderMaterial>;
}

let rain: Rain | null = null;
let drawn = 0;
let frames = 0;

function build(): Rain {
  const g = new InstancedBufferGeometry();
  // two triangles: x across, y along
  g.setAttribute(
    'position',
    new BufferAttribute(new Float32Array([-0.5, 0, 0.5, 0, 0.5, 1, -0.5, 1]), 2),
  );
  g.setIndex([0, 1, 2, 0, 2, 3]);
  const seeds = new Float32Array(MAX_STREAKS * 4);
  // a fixed sequence (the same rain every session; no Math.random in a picture we compare)
  let s = 0x2545f491;
  const rnd = (): number => {
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    return (s >>> 0) / 4294967296;
  };
  for (let i = 0; i < seeds.length; i++) seeds[i] = rnd();
  g.setAttribute('aSeed', new InstancedBufferAttribute(seeds, 4));
  g.instanceCount = 0;
  const m = new RawShaderMaterial({
    name: 'ours-rain',
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: FRAGMENT,
    uniforms: {
      uCam: { value: new Vector3() },
      uTime: { value: 0 },
      uWind: { value: new Vector2() },
      uDrift: { value: new Vector2() },
      uPixel: { value: 0.001 },
      uAlpha: { value: 0 },
      uColor: { value: new Vector3(0.6, 0.6, 0.6) },
      ...pointUniforms,
    },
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
  return { scene, mesh };
}

/** `Weather.update`: true while ours replaces upstream's drops (they are hidden; the splashes stay). */
export function oursRainHidesStock(): boolean {
  return oursGraphics().effective().rainLook;
}

/** The weather pass: our streaks, when it rains (the amount eases them in and out). */
export function oursRainPass(ctx: PassContext): void {
  drawn = 0;
  oursLightningPass(ctx); // the bolt of a strike in progress (lightning.ts)
  const o = oursGraphics().effective();
  const a = oursRainAmount();
  if (!o.rainLook || a <= 0.001 || o.rainLevel <= 0) return;
  rain ??= build();
  const cam = ctx.camera.camera;
  const u = rain.mesh.material.uniforms as Record<string, { value: unknown }>;
  (u['uCam']?.value as Vector3).copy(cam.position);
  const t = (performance.now() / 1000) % 3600;
  (u['uTime'] as { value: number }).value = t;
  // the wind: wind.ts's slowly turning direction, a steady slant plus gusts
  const [dx, dz] = windUniforms.uOursWindDir.value;
  // the weather's wind channel (state.ts) slants it further: a storm drives the rain sideways
  const ch = weatherChannels();
  // its own clock: 0.37 and 1.13 are multiples of 0.01, so it wraps seamlessly at 200 pi s (at 3600 s it jumped once an hour, B46)
  const tg = (performance.now() / 1000) % (200 * Math.PI);
  const gust = (1.6 + 0.8 * Math.sin(tg * 0.37) + 0.4 * Math.sin(tg * 1.13)) * (1 + 2.5 * ch.wind);
  (u['uWind']?.value as Vector2).set(dx * gust, dz * gust);
  // the field's drift: the wind of THIS frame times this frame's time (a review found uWind * uTime, which jumped metres per frame once
  // the page had run some minutes); wrapped to the box, which the shader wraps too
  const now = performance.now() / 1000;
  const dt = lastT < 0 ? 0 : Math.min(0.1, Math.max(0, now - lastT));
  lastT = now;
  drift.x = (drift.x + dx * gust * dt) % BOX_W;
  drift.y = (drift.y + dz * gust * dt) % BOX_W;
  (u['uDrift']?.value as Vector2).copy(drift);
  // metres per pixel at one metre: the streaks' minimum width
  const h = ctx.device.renderer.getDrawingBufferSize(tmp2).y || 800;
  (u['uPixel'] as { value: number }).value = (2 * Math.tan((cam.fov * Math.PI) / 360)) / h;
  (u['uAlpha'] as { value: number }).value = 0.5 * a;
  // lit by the hour: the fog's colour (the sky around) and a little of the direct light
  const e = ctx.env;
  (u['uColor']?.value as Vector3).set(
    Math.min(1, e.fogColor[0] * 0.8 + e.dif[0] * 0.25 + 0.06),
    Math.min(1, e.fogColor[1] * 0.8 + e.dif[1] * 0.25 + 0.06),
    Math.min(1, e.fogColor[2] * 0.8 + e.dif[2] * 0.25 + 0.08),
  );
  // heavier in a storm (the rain channel above 1)
  const n = Math.min(
    MAX_STREAKS,
    Math.round((MAX_STREAKS * Math.min(10, o.rainLevel) * Math.max(1, ch.rain)) / 10),
  );
  rain.mesh.geometry.instanceCount = n;
  ctx.device.renderLayer(rain.scene, cam, null, false);
  drawn = n;
  frames++;
}

const tmp2 = new Vector2();
const drift = new Vector2();
let lastT = -1;

/** Probe. */
export function rainDebug(): { amount: number; streaks: number; frames: number } {
  return { amount: Math.round(oursRainAmount() * 1000) / 1000, streaks: drawn, frames };
}
