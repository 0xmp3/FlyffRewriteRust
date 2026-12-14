// Ours, not upstream's: sky clouds (notes/clouds.md, option A). A slab of clouds high over the world, base BASE, top TOP metres, above
// the 200 m flight ceiling: always overhead, so they need no depth and are drawn in the sky pass, over upstream's painted sky and its
// sun / moon (thick cloud hides the disc), under everything else.
//
// Drawn at low resolution into our own target, then laid over the frame (premultiplied alpha, a small blur hides the raymarch's grain):
//
//   Low     no raymarch: one sheet at SHEET_Y cut from the noise, lit by a cheap formula (2 lookups per pixel), quarter resolution
//   Medium  raymarch at quarter resolution, MEDIUM steps + 3 towards the light
//   High    raymarch at half resolution, HIGH steps + 5 towards the light, detail noise eroding the edges
//
// Light: upstream's frame light (`ctx.env`): the direction (with "One sun", ours: sun by day, moon by night), the diffuse colour for
// the lit side and the ambient for the shade; the fog colour for the haze towards the horizon, so the edge of the sky stays seamless.
// Shape drifts with the wind of `wind.ts` (direction), at a fixed speed. More cloud in rain and snow.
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
import type { SkyLayer } from '../../../render/sky/schedule';
import { makePendingStrips } from './backdrop';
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

/** Per quality mode (1 Low, 2 Medium, 3 High): the target's share of the frame's width, march steps, light steps, detail. */
export const MODES = {
  1: { scale: 0.25, steps: 0, light: 0, detail: 0, blur: 1 },
  2: { scale: 0.25, steps: MEDIUM_STEPS, light: 3, detail: 0, blur: 1 },
  3: { scale: 0.34, steps: HIGH_STEPS, light: 4, detail: 1, blur: 0 },
} as const;
export type CloudMode = keyof typeof MODES;

/** More cloud in bad weather. */
export function coverageFor(weather: string): number {
  if (weather === 'rain') return 0.98;
  if (weather === 'snow') return 0.9;
  return 0.8;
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
  float d = clamp((shape - (1.0 - cov)) / cov, 0.0, 1.0) * 4.0 * uTune.y;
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
  float cosT = dot(dir, uSunDir);
  float phase = mix(hg(cosT, 0.55), hg(cosT, -0.2), 0.35) * 12.566;
  vec3 ambTop = (uAmb * 0.6 + uFog * 0.5) * 1.15;
  vec3 ambBottom = (uAmb * 0.7 + uFog * 0.2) * 0.95;
  vec3 col = vec3(0.0);
  float trans = 1.0;
  float tFirst;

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
    float t0 = (BASE - uCam.y) / dir.y;
    float t1 = (TOP - uCam.y) / dir.y;
    tFirst = t0;
    float len = min(t1 - t0, 2600.0);
    float stepLen = len / float(uSteps);
    float tEnd = t0 + len;
    float t = t0 + stepLen * ign(gl_FragCoord.xy);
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
        float beer = max(exp(-ld * SIGMA), 0.3 * exp(-ld * SIGMA * 0.25));
        float powder = 1.0 - exp(-ld * SIGMA * 2.0 - d * 0.6);
        float h = clamp((p.y - BASE) / (TOP - BASE), 0.0, 1.0);
        vec3 s = uSunCol * beer * mix(1.0, powder, 0.5) * phase + mix(ambBottom, ambTop, h);
        float a = exp(-d * SIGMA * stepLen);
        col += trans * (1.0 - a) * s;
        trans *= a;
      }
      t += stepLen;
    }
  }
  col *= uTune.w;
  float alpha = 1.0 - trans;
  // haze: far clouds melt into the horizon (the fog colour, as upstream's sky)
  float haze = 1.0 - exp(-max(tFirst, 0.0) / 7000.0);
  col = mix(col, uFog * alpha, haze * 0.85);
  float fade = up * exp(-max(tFirst, 0.0) / 16000.0);
  fragColor = vec4(col, alpha) * fade;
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
  // four bilinear taps half a cloud texel apart: a soft upscale that hides the raymarch's grain
  if (uBlur < 0.5) { fragColor = texture(uClouds, uv); return; }
  vec4 c = texture(uClouds, uv + vec2(-0.5, -0.5) * uTexel)
         + texture(uClouds, uv + vec2(0.5, -0.5) * uTexel)
         + texture(uClouds, uv + vec2(-0.5, 0.5) * uTexel)
         + texture(uClouds, uv + vec2(0.5, 0.5) * uTexel);
  fragColor = c * 0.25;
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
};

const compositeUniforms = {
  uClouds: { value: null as Texture | null },
  uSize: { value: new Vector2(1, 1) },
  uTexel: { value: new Vector2(1, 1) },
  uBlur: { value: 1 },
};

class SkyClouds {
  private target: WebGLRenderTarget | null = null;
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
      this.compositeScene = mk('ours-sky-clouds-composite', COMPOSITE_FRAGMENT, compositeUniforms, true);
    }
    return { cloud: this.cloudScene, composite: this.compositeScene };
  }

  render(ctx: PassContext, weather: string, layers: readonly SkyLayer[]): void {
    const o = oursGraphics().effective();
    const mode = o.skyClouds;
    this.drawn = false;
    this.mode = mode;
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
    if (!this.target) {
      this.target = new WebGLRenderTarget(w, h, {
        format: RGBAFormat,
        type: HalfFloatType,
        depthBuffer: false,
        stencilBuffer: false,
        minFilter: LinearFilter,
        magFilter: LinearFilter,
        generateMipmaps: false,
      });
    } else if (this.target.width !== w || this.target.height !== h) {
      this.target.setSize(w, h);
    }
    this.size = [w, h];

    // the frame's uniforms
    const now = performance.now();
    const dt = this.lastMs > 0 ? Math.min(0.25, (now - this.lastMs) / 1000) : 0;
    this.lastMs = now;
    const wd = windUniforms.uOursWindDir.value;
    this.wind.x = (this.wind.x + wd[0] * DRIFT * dt) % 140000;
    this.wind.y = (this.wind.y + wd[1] * DRIFT * dt) % 140000;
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
    const k = 0.8 * lift;
    u.uSunCol.value.set(e.dif[0] * k, e.dif[1] * k, e.dif[2] * k);
    const at = sc ? tintOf(sc, 0.2) : ([1, 1, 1] as const);
    u.uAmb.value.set(e.amb[0] * at[0], e.amb[1] * at[1], e.amb[2] * at[2]);
    u.uFog.value.set(e.fogColor[0], e.fogColor[1], e.fogColor[2]);
    u.uWind.value.copy(this.wind);
    u.uSize.value.set(w, h);
    u.uCoverage.value = coverageFor(weather);
    u.uSteps.value = spec.steps;
    u.uLightSteps.value = spec.light;
    u.uDetail.value = spec.detail;

    const { cloud, composite } = this.scenes();
    r.setRenderTarget(this.target);
    r.render(cloud, this.camera);
    compositeUniforms.uClouds.value = this.target.texture;
    compositeUniforms.uSize.value.set(ctx.device.bufferWidth, ctx.device.bufferHeight);
    compositeUniforms.uTexel.value.set(1 / w, 1 / h);
    compositeUniforms.uBlur.value = spec.blur;
    ctx.device.renderLayer(composite, this.camera, null, false);
    this.drawn = true;
  }

  release(): void {
    this.target?.dispose();
    this.target = null;
    this.lastMs = 0;
    releaseCloudNoise();
  }
}

const clouds = new SkyClouds();

/** `render/sky/Sky.ts`, its sky pass (ours: line): our clouds over the painted sky, when "Sky clouds" is on (outdoor skies only). */
export function oursSkyClouds(
  ctx: PassContext,
  weather: string,
  continentSky: boolean,
  layers: readonly SkyLayer[],
): void {
  makePendingStrips(ctx.device.renderer); // the "Sky backdrop" gradients asked for this frame (backdrop.ts)
  if (continentSky) {
    clouds.drawn = false;
    return; // a continent with its own sky (an override) keeps it as it is
  }
  clouds.render(ctx, weather, layers);
}

/** `render/sky/Sky.ts` (ours: line): the share of upstream's cloud dome that stays (none under our clouds: they would double). */
export function oursDomeShare(): number {
  return (oursGraphics().effective().skyClouds) > 0 ? 0 : 1;
}

/** Probe. */
export function cloudsDebug(): { mode: number; drawn: boolean; size: [number, number] } {
  return { mode: clouds.mode, drawn: clouds.drawn, size: clouds.size };
}

/** Test knob (probe): cover added, density, extinction and light multipliers; no argument = as built. */
export function cloudTune(cover = 0, dens = 1, sigma = 1, light = 1): number[] {
  cloudUniforms.uTune.value.set(cover, dens, sigma, light);
  return cloudUniforms.uTune.value.toArray();
}
