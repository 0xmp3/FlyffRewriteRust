// Ours, not upstream's: sky clouds (notes/clouds.md, option A). A slab of clouds high over the world, base BASE, top TOP metres, above
// the 200 m flight ceiling: always overhead, so they need no depth and are drawn in the sky pass, over upstream's painted sky and its
// sun / moon (thick cloud hides the disc), under everything else.
//
// Drawn at low resolution into our own target, then laid over the frame (premultiplied alpha; empty texels skipped):
//
//   Low     no raymarch: one sheet at SHEET_Y cut from the noise, lit by a cheap formula, quarter resolution, a small blur
//   Medium  raymarch at quarter resolution, MEDIUM steps + 3 towards the light, jittered, smoothed by the reprojected history
//   High    raymarch at 0.34 resolution, HIGH steps + 4 towards the light, detail noise eroding the edges, history
//
// Light: upstream's frame light (`ctx.env`): the direction (with "One sun", ours: sun by day, moon by night), the diffuse colour for
// the lit side and the ambient for the shade; the fog colour for the haze towards the horizon, so the edge of the sky stays seamless.
// Shape drifts with the wind of `wind.ts` (direction). The weather's channels (weather/state.ts) set the cover (eased), how dark and
// heavy the clouds are (rain clouds) and how fast they drift (storm wind).
//
// Hook: one `ours:` line in `render/sky/Sky.ts`'s sky pass (`oursSkyClouds`). Off = nothing drawn, no target held.

import {
  CustomBlending,
  GLSL3,
  HalfFloatType,
  LinearFilter,
  Matrix4,
  Mesh,
  OneFactor,
  OneMinusSrcAlphaFactor,
  OrthographicCamera,
  PlaneGeometry,
  RawShaderMaterial,
  RGBAFormat,
  Scene,
  Vector2,
  Vector3,
  Vector4,
  WebGLRenderTarget,
  type Data3DTexture,
  type Texture,
} from 'three';
import type { PassContext } from '../../../render/passes';
import { oursGraphics } from '../store';
import { skyColor, tintOf } from '../skyLight';
import { windUniforms } from '../wind';
import { weatherChannels } from '../weather/state';
import { lightningDir, lightningFlash } from '../weather/lightning';
import type { SkyLayer } from '../../../render/sky/schedule';
import { makePendingStrips } from './backdrop';
import { renderNightSky } from './nightSky';
import { oursNightDark } from '../nightDark';
import { CLOUD_SHADOW_STRENGTH, cloudShadowOff, cloudShadowUniforms } from '../cloudShadow';
import { cloudNoise, releaseCloudNoise } from './noise';

/** The slab, metres (three.js y). */
export const BASE = 300;
export const TOP = 900;
/** Low's single sheet. */
export const SHEET_Y = 520;
export const MEDIUM_STEPS = 24;
export const HIGH_STEPS = 36;
/** Wind speed of the cloud shapes, metres per second. */
export const DRIFT = 6;
/** The wind offset's wrap: the least common multiple of the noise scales (7000, 2600, 1100, 300, 240 m). */
export const WIND_PERIOD = 6006000;

/** Per quality mode (1 Low, 2 Medium, 3 High): the target's share of the frame's width, march steps, light steps, detail. */
export const MODES = {
  1: { scale: 0.25, steps: 0, light: 0, detail: 0, blur: 1 },
  2: { scale: 0.25, steps: MEDIUM_STEPS, light: 3, detail: 0, blur: 0 },
  3: { scale: 0.34, steps: HIGH_STEPS, light: 4, detail: 1, blur: 0 },
} as const;
export type CloudMode = keyof typeof MODES;

/** The colour a dusk light leans to (pink-gold, luminance about 1). */
const DUSK: readonly [number, number, number] = [1.35, 0.88, 0.72];

/** 0..1: how far a cloud's light leans to DUSK now (the sunset layer's weight, less when the frame light already has colour). */
export function duskOf(
  layers: readonly SkyLayer[],
  dif: readonly [number, number, number],
): number {
  const sunset = layers.reduce((acc, l) => acc + (l.kind === 'sunset' ? l.weight / 255 : 0), 0);
  const mx = Math.max(dif[0], dif[1], dif[2], 1e-3);
  const sat = (mx - Math.min(dif[0], dif[1], dif[2])) / mx;
  return Math.min(1, sunset) * Math.max(0, 1 - sat * 2.5) * 0.7;
}

/** The sky's layers of the last frame (the cloud sea, drawn later in the frame, takes the same dusk). */
let lastLayers: readonly SkyLayer[] = [];
/** Multipliers of the dusk tint for a frame light `dif` (1, 1, 1 when there is no dusk). */
export function duskTint(dif: readonly [number, number, number]): [number, number, number] {
  const k = duskOf(lastLayers, dif);
  return [1 + (DUSK[0] - 1) * k, 1 + (DUSK[1] - 1) * k, 1 + (DUSK[2] - 1) * k];
}

const VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }
`;

const CLOUD_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler3D;
uniform sampler3D uNoise;
uniform mat4 uInvViewProj;
uniform vec3 uCam;
uniform vec3 uSunDir;
uniform vec3 uSunCol;
uniform vec3 uAmb;
uniform vec3 uFog;
uniform vec2 uWind;
uniform vec2 uSize;
uniform float uCoverage;
uniform int uSteps;
uniform int uLightSteps;
uniform float uDetail;
// test knobs (cloudTune): cover add, density x, extinction x, light x
uniform vec4 uTune;
uniform float uOursDark; // ours: the weather's cloud darkness (weather/state.ts): heavier rain clouds
uniform vec4 uOursFlash; // ours: lightning (weather/lightning.ts): direction from the camera, strength
// temporal accumulation (Medium / High): last frame's clouds, its view-projection, how far the wind moved since
uniform sampler2D uHistory;
uniform mat4 uPrevViewProj;
uniform vec2 uWindDelta;
uniform float uHistOn;
uniform float uFrame;
layout(location = 0) out highp vec4 fragColor;

const float BASE = ${BASE.toFixed(1)};
const float TOP = ${TOP.toFixed(1)};
const float SHEET_Y = ${SHEET_Y.toFixed(1)};
#define SIGMA (0.011 * uTune.z)

float remap(float v, float l0, float h0, float l1, float h1) {
  return l1 + (v - l0) * (h1 - l1) / (h0 - l0);
}
float hg(float c, float g) {
  float g2 = g * g;
  return (1.0 - g2) / (12.566 * pow(1.0 + g2 - 2.0 * g * c, 1.5));
}
// the large-scale map: where clouds are at all (0..1)
float coverNoise(vec2 xz) {
  float c = texture(uNoise, vec3(xz / 7000.0, 0.31)).r;
  float c2 = texture(uNoise, vec3(xz / 2600.0, 0.73)).g;
  return c * 0.7 + c2 * 0.3;
}
// Low's sheet: where it has cloud (0..0.62)
float coverageAt(vec2 xz) {
  float k = uCoverage - 0.24 + uTune.x;
  return smoothstep(1.0 - k - 0.05, 1.0 - k + 0.3, coverNoise(xz)) * 0.62;
}
// cumulus: a flat-ish bottom, rounded tops
float profile(float h) {
  return smoothstep(0.0, 0.1, h) * smoothstep(1.0, 0.35, h);
}
// the share of the noise's peaks that becomes cloud here: 0 (clear) .. uCoverage (the cloudiest places)
float coverHere(vec3 p) {
  return smoothstep(0.3, 0.8, coverNoise(p.xz + uWind)) * clamp(uCoverage + uTune.x, 0.0, 1.0);
}
float density(vec3 p, float detail, float cov) {
  vec3 q = p + vec3(uWind.x, 0.0, uWind.y);
  float h = clamp((p.y - BASE) / (TOP - BASE), 0.0, 1.0);
  if (cov <= 0.01) return 0.0;
  vec4 n = texture(uNoise, q / 1100.0);
  float fbm = n.g * 0.625 + n.b * 0.25 + n.a * 0.125;
  // the noise's shape channel lies mostly in 0.55..1: spread it, then let the Worley fbm bite into it (billows)
  float base = clamp(remap(n.r, 0.55, 1.0, 0.0, 1.0), 0.0, 1.0);
  float shape = clamp(base - (1.0 - fbm) * 0.4, 0.0, 1.0) * profile(h);
  float d = clamp((shape - (1.0 - cov)) / cov, 0.0, 1.0) * 4.0 * uTune.y * (1.0 + 1.5 * uOursDark);
  if (detail > 0.0 && d > 0.0) {
    vec4 e = texture(uNoise, q / 240.0 + vec3(0.0, 0.07, 0.0));
    float ef = e.g * 0.625 + e.b * 0.25 + e.a * 0.125;
    float erode = mix(ef, 1.0 - ef, clamp(h * 4.0, 0.0, 1.0));
    d = clamp(remap(d, erode * 0.55, 1.0, 0.0, 1.0), 0.0, 1.0);
  }
  return d;
}
float ign(vec2 p) {
  return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

void main() {
  vec2 ndc = gl_FragCoord.xy / uSize * 2.0 - 1.0;
  if (uTune.w < 0.0) { vec4 nn = texture(uNoise, vec3(gl_FragCoord.xy / uSize.y, 0.5)); fragColor = vec4(uTune.w < -1.5 ? nn.gba : nn.rrr, 1.0); return; } // test knob: the noise itself
  vec4 far = uInvViewProj * vec4(ndc, 1.0, 1.0);
  vec3 dir = normalize(far.xyz / far.w - uCam);
  // nothing near or below the horizon: the painting's horizon stays (and those pixels cost nothing)
  float up = smoothstep(0.02, 0.14, dir.y);
  if (up <= 0.0) { fragColor = vec4(0.0); return; }
  // a camera above the clouds (the free camera; flight stops at 200 m) looks up into clear sky: no march behind it (B32)
  if (uCam.y >= (uSteps == 0 ? SHEET_Y : TOP)) { fragColor = vec4(0.0); return; }
  float cosT = dot(dir, uSunDir);
  float phase = mix(hg(cosT, 0.55), hg(cosT, -0.2), 0.35) * 12.566;
  vec3 ambTop = (uAmb * 0.6 + uFog * 0.5) * 1.15;
  vec3 ambBottom = (uAmb * 0.75 + uFog * 0.35) * 1.0;
  vec3 col = vec3(0.0);
  float trans = 1.0;
  float tFirst;
  float tw = 0.0;
  float tws = 0.0;

  if (uSteps == 0) {
    // Low: one sheet
    float t = (SHEET_Y - uCam.y) / dir.y;
    tFirst = t;
    vec3 p = uCam + dir * t;
    vec3 q = p + vec3(uWind.x, 0.0, uWind.y);
    float cov = coverageAt(q.xz);
    vec4 n = texture(uNoise, vec3(q.xz / 1100.0, 0.5));
    float fbm = n.g * 0.625 + n.b * 0.25 + n.a * 0.125;
    vec4 m = texture(uNoise, vec3(q.xz / 300.0, 0.2));
    float base = n.r * 0.75 + fbm * 0.15 + (m.g * 0.625 + m.b * 0.375) * 0.1;
    float d = clamp(remap(base, 1.0 - cov, 1.0, 0.0, 1.0), 0.0, 1.0) * cov * 1.6;
    // towards the light: thicker there = the side we see is in shade
    vec2 toSun = normalize(uSunDir.xz + 1e-4) * 90.0;
    vec4 n2 = texture(uNoise, vec3((q.xz + toSun) / 1100.0, 0.5));
    float d2 = clamp(remap(n2.r * 0.75 + fbm * 0.25, 1.0 - cov, 1.0, 0.0, 1.0), 0.0, 1.0) * cov * 1.6;
    float lit = exp(-d2 * 1.6) * (0.7 + 0.3 * max(0.0, uSunDir.y));
    float a = smoothstep(0.02, 0.35, d);
    col = (uSunCol * lit * phase * 0.55 + mix(ambBottom, ambTop, 0.7) * (1.0 - 0.25 * d)) * a;
    trans = 1.0 - a;
  } else {
    float t0 = max((BASE - uCam.y) / dir.y, 0.0); // (inside the slab: from the camera)
    float t1 = (TOP - uCam.y) / dir.y;
    tFirst = t0;
    float len = min(t1 - t0, 2600.0);
    float stepLen = len / float(uSteps);
    float tEnd = t0 + len;
    float t = t0 + stepLen * fract(ign(gl_FragCoord.xy) + uFrame * 0.618034);
    float lstep = 70.0;
    for (int i = 0; i < 64; i++) {
      if (i >= uSteps || trans < 0.03 || t > tEnd) break;
      vec3 p = uCam + dir * t;
      float cov = coverHere(p);
      // clear air: a double step (empty-space skipping; the clouds' edges are found at the normal step)
      if (cov <= 0.01) { t += stepLen * 2.0; continue; }
      float d = density(p, uDetail, cov);
      if (d > 0.004) {
        float ld = 0.0;
        for (int j = 0; j < 6; j++) {
          if (j >= uLightSteps) break;
          ld += density(p + uSunDir * (lstep * (float(j) + 0.5)), 0.0, cov);
        }
        ld *= lstep;
        // Beer with a softer second lobe (light that scattered many times reaches deep inside)
        float beer = max(exp(-ld * SIGMA), 0.5 * exp(-ld * SIGMA * 0.2));
        float powder = 1.0 - exp(-ld * SIGMA * 2.0 - d * 0.6);
        float h = clamp((p.y - BASE) / (TOP - BASE), 0.0, 1.0);
        vec3 s = uSunCol * beer * mix(1.0, powder, 0.5) * phase + mix(ambBottom, ambTop, h);
        float a = exp(-d * SIGMA * stepLen);
        col += trans * (1.0 - a) * s;
        tw += t * trans * (1.0 - a);
        tws += trans * (1.0 - a);
        trans *= a;
      }
      t += stepLen;
    }
  }
  col *= uTune.w;
  // lightning: the clouds glow from inside, everywhere a little, toward the strike most
  if (uOursFlash.w > 0.0) {
    float oursToward = pow(max(dot(dir, uOursFlash.xyz), 0.0), 6.0);
    col += uOursFlash.w * vec3(0.8, 0.85, 1.0) * (1.0 - trans) * (0.25 + 1.6 * oursToward);
  }
  // soft clip, hue kept: a bright sunset does not burn the clouds to flat yellow
  float peak = max(col.r, max(col.g, col.b));
  col *= 1.2 / (1.0 + 0.25 * peak);
  float alpha = 1.0 - trans;
  // haze: far clouds melt into the horizon (the fog colour, as upstream's sky)
  float haze = 1.0 - exp(-max(tFirst, 0.0) / 7000.0);
  col = mix(col, uFog * alpha, haze * 0.85);
  float fade = up * exp(-max(tFirst, 0.0) / 16000.0);
  vec4 now = vec4(col, alpha) * fade;
  if (uHistOn > 0.5) {
    // reproject: the point the clouds of this pixel sit at, moved back by the wind, in last frame's view
    float tr = tws > 0.001 ? tw / tws : tFirst;
    vec3 P = uCam + dir * tr + vec3(uWindDelta.x, 0.0, uWindDelta.y);
    vec4 c = uPrevViewProj * vec4(P, 1.0);
    vec2 puv = c.xy / c.w * 0.5 + 0.5;
    if (c.w > 0.0 && all(greaterThan(puv, vec2(0.0))) && all(lessThan(puv, vec2(1.0)))) {
      vec4 hist = texture(uHistory, puv);
      now = mix(hist, now, 0.12);
    }
  }
  fragColor = now;
}
`;

const COMPOSITE_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uClouds;
uniform vec2 uSize;
uniform vec2 uTexel;
uniform float uBlur;
layout(location = 0) out highp vec4 fragColor;
void main() {
  vec2 uv = gl_FragCoord.xy / uSize;
  vec4 c;
  // Low: four bilinear taps half a cloud texel apart, a soft upscale of its sheet (Medium / High: their history smooths the grain)
  if (uBlur < 0.5) c = texture(uClouds, uv);
  else c = (texture(uClouds, uv + vec2(-0.5, -0.5) * uTexel)
         + texture(uClouds, uv + vec2(0.5, -0.5) * uTexel)
         + texture(uClouds, uv + vec2(-0.5, 0.5) * uTexel)
         + texture(uClouds, uv + vec2(0.5, 0.5) * uTexel)) * 0.25;
  // nothing there (below the horizon, clear sky): no blend at all (B36)
  if (c.a < 1.0 / 512.0) discard;
  fragColor = c;
}
`;

const cloudUniforms = {
  uNoise: { value: null as Data3DTexture | null },
  uInvViewProj: { value: new Matrix4() },
  uCam: { value: new Vector3() },
  uSunDir: { value: new Vector3(0, 1, 0) },
  uSunCol: { value: new Vector3(1, 1, 1) },
  uAmb: { value: new Vector3(0.5, 0.5, 0.5) },
  uFog: { value: new Vector3(1, 1, 1) },
  uWind: { value: new Vector2() },
  uSize: { value: new Vector2(1, 1) },
  uCoverage: { value: 0.46 },
  uSteps: { value: 0 },
  uLightSteps: { value: 0 },
  uDetail: { value: 0 },
  uTune: { value: new Vector4(0, 1, 1, 1) },
  uOursDark: { value: 0 },
  uOursFlash: { value: new Vector4(0, 1, 0, 0) },
  uHistory: { value: null as Texture | null },
  uPrevViewProj: { value: new Matrix4() },
  uWindDelta: { value: new Vector2() },
  uHistOn: { value: 0 },
  uFrame: { value: 0 },
};

const compositeUniforms = {
  uClouds: { value: null as Texture | null },
  uSize: { value: new Vector2(1, 1) },
  uTexel: { value: new Vector2(1, 1) },
  uBlur: { value: 1 },
};

class SkyClouds {
  /** Two targets: this frame's clouds and last frame's (the history), swapped every frame. */
  private targets: WebGLRenderTarget[] = [];
  private flip = 0;
  private histValid = false;
  private histMode = 0;
  private readonly prevViewProj = new Matrix4();
  private readonly prevCam = new Vector3();
  private readonly prevWind = new Vector2();
  private frame = 0;
  private cloudScene: Scene | null = null;
  private compositeScene: Scene | null = null;
  private readonly camera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  private readonly geometry = new PlaneGeometry(2, 2);
  private readonly viewProj = new Matrix4();
  private wind = new Vector2();
  private lastMs = 0;
  /** Probe. */
  drawn = false;
  mode = 0;
  size: [number, number] = [0, 0];

  private scenes(): { cloud: Scene; composite: Scene } {
    if (!this.cloudScene || !this.compositeScene) {
      const mk = (name: string, fragment: string, uniforms: object, composite: boolean): Scene => {
        const m = new RawShaderMaterial({
          name,
          glslVersion: GLSL3,
          vertexShader: VERTEX,
          fragmentShader: fragment,
          uniforms: uniforms as Record<string, { value: unknown }>,
          depthTest: false,
          depthWrite: false,
          transparent: composite,
          ...(composite
            ? {
                blending: CustomBlending,
                blendSrc: OneFactor,
                blendDst: OneMinusSrcAlphaFactor,
                blendSrcAlpha: OneFactor,
                blendDstAlpha: OneMinusSrcAlphaFactor,
              }
            : {}),
        });
        const mesh = new Mesh(this.geometry, m);
        mesh.frustumCulled = false;
        const s = new Scene();
        s.add(mesh);
        return s;
      };
      this.cloudScene = mk('ours-sky-clouds', CLOUD_FRAGMENT, cloudUniforms, false);
      this.compositeScene = mk(
        'ours-sky-clouds-composite',
        COMPOSITE_FRAGMENT,
        compositeUniforms,
        true,
      );
    }
    return { cloud: this.cloudScene, composite: this.compositeScene };
  }

  /** Whether `render` ran this frame (the frame's end turns the cloud shadows off when it did not: indoors, a continent's sky). */
  ran = false;

  render(ctx: PassContext, layers: readonly SkyLayer[]): void {
    const o = oursGraphics().effective();
    const mode = o.skyClouds;
    this.drawn = false;
    this.ran = true;
    this.mode = mode;
    cloudShadowUniforms.uOursCloudShadow.value = 0; // set again below while clouds are drawn
    const dir = ctx.env.dirThree;
    const len = Math.hypot(dir[0], dir[1], dir[2]);
    if (mode < 1 || mode > 3 || len < 1e-6) {
      if (mode < 1) this.release();
      return;
    }
    const spec = MODES[mode as CloudMode];
    const r = ctx.device.renderer;
    const w = Math.max(1, Math.round(ctx.device.bufferWidth * spec.scale));
    const h = Math.max(1, Math.round(ctx.device.bufferHeight * spec.scale));
    if (this.targets.length === 0) {
      const mk = (): WebGLRenderTarget =>
        new WebGLRenderTarget(w, h, {
          format: RGBAFormat,
          type: HalfFloatType,
          depthBuffer: false,
          stencilBuffer: false,
          minFilter: LinearFilter,
          magFilter: LinearFilter,
          generateMipmaps: false,
        });
      this.targets = [mk(), mk()];
      this.histValid = false;
    } else if (this.targets[0]?.width !== w || this.targets[0].height !== h) {
      for (const t of this.targets) t.setSize(w, h);
      this.histValid = false;
    }
    if (this.histMode !== mode) this.histValid = false;
    this.histMode = mode;
    this.size = [w, h];

    // the frame's uniforms
    const now = performance.now();
    const dt = this.lastMs > 0 ? Math.min(0.25, (now - this.lastMs) / 1000) : 0;
    this.lastMs = now;
    const wd = windUniforms.uOursWindDir.value;
    // the weather's channels (weather/state.ts): the wind drives the clouds faster
    const ch = weatherChannels();
    const drift = DRIFT * (1 + 2 * ch.wind);
    // wrapped at a common multiple of every noise scale the clouds and their shadows read (7000, 2600, 1100, 300, 240 m): a wrap
    // shows the same pattern (it jumped to a new one, B31); float32 keeps ~0.5 m there, far below a texel of the 240 m tile.
    // The shaders sample noise(p + wind): the offset runs AGAINST the wind, so the shapes drift downwind with the trees (B41)
    this.wind.x = (this.wind.x - wd[0] * drift * dt) % WIND_PERIOD;
    this.wind.y = (this.wind.y - wd[1] * drift * dt) % WIND_PERIOD;
    const cam = ctx.camera.camera;
    this.viewProj.multiplyMatrices(cam.projectionMatrix, cam.matrixWorldInverse);
    const u = cloudUniforms;
    u.uNoise.value = cloudNoise(r);
    u.uInvViewProj.value.copy(this.viewProj).invert();
    u.uCam.value.copy(ctx.camera.position);
    u.uSunDir.value.set(-dir[0] / len, -dir[1] / len, -dir[2] / len);
    // a body under the horizon lights the clouds from below only weakly
    const sy = u.uSunDir.value.y;
    const lift = Math.max(0.25, Math.min(1, (sy + 0.15) * 3));
    const e = ctx.env;
    // the direct light is the frame's own (orange at sunset already); the shade takes a little of the hour's sky colour (its horizon
    // band, the measured colours of skyLight.ts)
    const sc = skyColor({ layers });
    // darker nights: moonlit clouds dim with them; rain clouds take less of the light (dark grey, heavy undersides)
    const k = 0.8 * lift * (1 - 0.4 * oursNightDark()) * (1 - 0.55 * ch.dark);
    // dusk: the light table is still white at 18:00 while the painting is already pink; lean the light toward the sunset's colour by
    // the sunset layer's weight, less the more colour the frame light already has (19:00 is orange by itself)
    const dusk = duskOf(layers, e.dif);
    u.uSunCol.value.set(
      e.dif[0] * k * (1 + (DUSK[0] - 1) * dusk),
      e.dif[1] * k * (1 + (DUSK[1] - 1) * dusk),
      e.dif[2] * k * (1 + (DUSK[2] - 1) * dusk),
    );
    const at = sc ? tintOf(sc, 0.2) : ([1, 1, 1] as const);
    const ad = (i: 0 | 1 | 2): number => at[i] * (1 + (DUSK[i] - 1) * dusk);
    const ka = 1 - 0.35 * ch.dark;
    u.uAmb.value.set(e.amb[0] * ad(0) * ka, e.amb[1] * ad(1) * ka, e.amb[2] * ad(2) * ka);
    u.uFog.value.set(e.fogColor[0] * ad(0), e.fogColor[1] * ad(1), e.fogColor[2] * ad(2));
    u.uWind.value.copy(this.wind);
    u.uSize.value.set(w, h);
    // eased by the weather's cover channel (the game's weather sets its target: 0.8 clear, 0.98 rain, 0.9 snow, 1 storm)
    u.uCoverage.value = ch.cover;
    u.uOursDark.value = ch.dark;
    const fl = lightningFlash();
    const fd = lightningDir();
    u.uOursFlash.value.set(fd[0], fd[1], fd[2], fl);
    // (the history stays on during a flash: without it the raymarch's grain shows, worse than a flicker smeared over a few frames)
    u.uSteps.value = spec.steps;
    u.uLightSteps.value = spec.light;
    u.uDetail.value = spec.detail;
    // cloud shadows (cloudShadow.ts): the same noise, wind, cover and light as these clouds
    const cs = cloudShadowUniforms;
    cs.uOursCloudShadow.value = o.cloudShadows ? CLOUD_SHADOW_STRENGTH : 0;
    cs.uOursCloudNoise.value = u.uNoise.value;
    cs.uOursCloudWind.value.copy(this.wind);
    cs.uOursCloudCover.value = u.uCoverage.value + u.uTune.value.x;
    cs.uOursCloudSunDir.value.copy(u.uSunDir.value);

    // the history: only for the raymarch (Low has no grain), not after a jump (teleport) or a wind wrap (once in ~11 days of play)
    const dw = u.uWindDelta.value.subVectors(this.wind, this.prevWind);
    if (u.uCam.value.distanceTo(this.prevCam) > 40 || dw.length() > 50) this.histValid = false;
    const cur = this.targets[this.flip];
    const prev = this.targets[1 - this.flip];
    if (!cur || !prev) return;
    u.uHistOn.value = this.histValid && spec.steps > 0 ? 1 : 0;
    u.uHistory.value = prev.texture;
    u.uPrevViewProj.value.copy(this.prevViewProj);
    u.uFrame.value = this.frame++ % 64;

    const { cloud, composite } = this.scenes();
    r.setRenderTarget(cur);
    r.render(cloud, this.camera);
    this.prevViewProj.copy(this.viewProj);
    this.prevCam.copy(u.uCam.value);
    this.prevWind.copy(this.wind);
    this.histValid = true;
    this.flip = 1 - this.flip;
    compositeUniforms.uClouds.value = cur.texture;
    compositeUniforms.uSize.value.set(ctx.device.bufferWidth, ctx.device.bufferHeight);
    compositeUniforms.uTexel.value.set(1 / w, 1 / h);
    compositeUniforms.uBlur.value = spec.blur;
    ctx.device.renderLayer(composite, this.camera, null, false);
    this.drawn = true;
  }

  release(): void {
    for (const t of this.targets) t.dispose();
    this.targets = [];
    this.histValid = false;
    this.lastMs = 0;
  }
}

const clouds = new SkyClouds();

/** `render/sky/Sky.ts`, its sky pass (ours: line): our clouds over the painted sky, when "Sky clouds" is on (outdoor skies only). */
export function oursSkyClouds(
  ctx: PassContext,
  _weather: string,
  continentSky: boolean,
  layers: readonly SkyLayer[],
): void {
  makePendingStrips(ctx.device.renderer); // the "Sky backdrop" gradients asked for this frame (backdrop.ts)
  lastLayers = layers;
  continentNow = continentSky;
  if (continentSky) return; // a continent with its own sky (an override) keeps it as it is (the frame's end tidies up, B30)
  renderNightSky(ctx, layers); // "Night sky: Ours" under the clouds (nightSky.ts)
  clouds.render(ctx, layers);
  releaseNoiseIfUnused();
}

/** The noise volume is shared with the night sky: released only when neither uses it (else it would be made again every frame). */
function releaseNoiseIfUnused(): void {
  const o = oursGraphics().effective();
  if (o.skyClouds < 1 && o.nightSky !== 1) {
    releaseCloudNoise();
    cloudShadowOff(true);
  }
}

let continentNow = false;

/**
 * Our post stage, once a frame after everything is drawn (post.ts): when our clouds did not run this frame (indoors: upstream's sky pass
 * returns before them; a continent's own sky) the cloud shadows go off, the probe says not drawn, and switched-off targets go (B30).
 */
export function skyCloudsFrameEnd(): void {
  if (!clouds.ran) {
    cloudShadowOff();
    clouds.drawn = false;
    if (oursGraphics().effective().skyClouds < 1) {
      clouds.release();
      releaseNoiseIfUnused();
    }
  }
  clouds.ran = false;
}

/** `render/sky/Sky.ts` (ours: line): the share of upstream's cloud dome that stays (none under our clouds: they would double; all of it
 * where a continent's own sky keeps ours off, B32). */
export function oursDomeShare(): number {
  return oursGraphics().effective().skyClouds > 0 && !continentNow ? 0 : 1;
}

/** Probe. */
export function cloudsDebug(): {
  mode: number;
  drawn: boolean;
  size: [number, number];
  history: boolean;
  sun: number[];
  amb: number[];
} {
  const r = (v: Vector3): number[] => v.toArray().map((x) => Math.round(x * 100) / 100);
  return {
    mode: clouds.mode,
    drawn: clouds.drawn,
    size: clouds.size,
    history: cloudUniforms.uHistOn.value > 0,
    sun: r(cloudUniforms.uSunCol.value),
    amb: r(cloudUniforms.uAmb.value),
  };
}

/** Test knob (probe): cover added, density, extinction and light multipliers; no argument = as built. */
export function cloudTune(cover = 0, dens = 1, sigma = 1, light = 1): number[] {
  cloudUniforms.uTune.value.set(cover, dens, sigma, light);
  return cloudUniforms.uTune.value.toArray();
}
