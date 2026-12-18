// Ours, not upstream's: the cloud sea (notes/clouds.md, option B). Upstream draws it as the original does: two flat cloud textures at
// y = 40 and 80 over the cloud patches of each land (terrain texture 10), unlit, hard against the cliffs, and under them the clear
// colour (a flat blue floor). With "Cloud sea: Ours" those layers are hidden and a low slab of real cloud fills the void instead:
//
//   where    a mask around the camera (32 m texels, soft edges): the cloud patches of the lands that are loaded, and the land slots
//            that have no land file at all (the void past the continents); a loaded land's ground is not; indoor worlds have none.
//            Only drawn while a sea texel within the fog's reach lies in the camera's view
//   shape    the same noise as the sky clouds (noise.ts), billows (surface 50..115 m) over a dense floor, marched from SEA_BOTTOM to SEA_TOP, so
//            the blue floor is gone and puffs lap at the cliffs; drifting with the wind
//   depth    rays end at the scene's depth (viewDepth.ts, half resolution): cliffs and islands cut the sea where they stand
//   light    the frame's light like the sky clouds (sun / moon, ambient, the fog colour far off), darker nights included
//
// Drawn at half resolution with the history of the last frames (reprojected, as skyClouds.ts) and laid over the frame after upstream's
// water pass. Hook: one `ours:` line in `render/world/WorldScene.ts`'s water pass (`oursCloudSea`). Off = upstream's layers, nothing
// of ours drawn, no target held.

import {
  Box3,
  CustomBlending,
  DataTexture,
  Frustum,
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
  RedFormat,
  RGBAFormat,
  Scene,
  type Texture,
  UnsignedByteType,
  Vector2,
  Vector3,
  Vector4,
  WebGLRenderTarget,
  type Data3DTexture,
} from 'three';
import type { PassContext } from '../../../render/passes';
import { oursGraphics } from '../store';
import { terrainScenes } from '../terrainRef';
import { viewDepth } from '../viewDepth';
import { windUniforms } from '../wind';
import { cloudNoise } from './noise';
import { duskTint } from './skyClouds';
import { oursNightDark, outdoorSky } from '../nightDark';

/** The slab (metres, three.js y): a dense floor at the bottom, puffs up to the top. Upstream's layers sit at 40 and 80. */
export const SEA_BOTTOM = -30;
export const SEA_TOP = 118;
/** The mask: texels of one cloud patch (32 m) over MASK_SIZE texels around the camera. */
export const MASK_SIZE = 96;
export const SEA_STEPS = 28;
/** Drift of the sea's shapes, metres per second. */
export const SEA_DRIFT = 3;
/** The drift's wrap: a multiple of the least common multiple (7800 m) of the noise scales the sea reads. */
export const SEA_WIND_PERIOD = 78000;
/** Frames without sea before its targets are released. */
const IDLE_FRAMES = 120;

const VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }
`;

const FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler3D;
precision highp sampler2D;
uniform sampler3D uNoise;
uniform sampler2D uMask;
uniform sampler2D uDepth;
uniform sampler2D uHistory;
uniform mat4 uInvViewProj;
uniform mat4 uPrevViewProj;
uniform vec3 uCam;
uniform vec3 uFwd;
uniform vec2 uNearFar;
uniform vec2 uSize;
uniform vec4 uMaskRect;   // three.js x, z of the mask's corner, metres per texel, texels per side
uniform vec3 uSunDir;
uniform vec3 uSunCol;
uniform vec3 uAmb;
uniform vec3 uFog;
uniform vec2 uFogRange;
uniform vec2 uWind;
uniform vec2 uWindDelta;
uniform float uHistOn;
uniform float uFrame;
layout(location = 0) out highp vec4 fragColor;

const float BOTTOM = ${SEA_BOTTOM.toFixed(1)};
const float TOP = ${SEA_TOP.toFixed(1)};
const int STEPS = ${String(SEA_STEPS)};
const float SIGMA = 0.12;

float viewZ(float d) {
  float n = uNearFar.x, f = uNearFar.y;
  return 2.0 * n * f / (f + n - (d * 2.0 - 1.0) * (f - n));
}
// the mask's square: 1 inside, fading over its last two texels to 0 outside (no straight cut where it ends, B33)
float inSquare(vec2 xz) {
  vec2 uv = (xz - uMaskRect.xy) / (uMaskRect.z * uMaskRect.w);
  vec2 e = min(uv, 1.0 - uv) * uMaskRect.w; // texels to the nearest side
  return clamp(min(e.x, e.y) * 0.5, 0.0, 1.0);
}
float mask(vec2 xz) {
  vec2 uv = (xz - uMaskRect.xy) / (uMaskRect.z * uMaskRect.w);
  if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) return 0.0;
  return texture(uMask, uv).r * inSquare(xz);
}
// the sea's surface height here: rounded billows (two scales of the noise), 50..115 m (the march spans SEA_BOTTOM..SEA_TOP)
float surface(vec2 q) {
  float big = texture(uNoise, vec3(q / 520.0, 0.21)).r;
  float small = texture(uNoise, vec3(q / 150.0, 0.67)).g;
  float b = clamp((big - 0.45) / 0.55, 0.0, 1.0) * 0.7 + small * 0.3;
  b = 1.0 - (1.0 - b) * (1.0 - b); // rounded tops, narrow valleys
  return 50.0 + 65.0 * b;
}
float density(vec3 p, float voidPx) {
  float mk = mask(p.xz);
  if (mk <= 0.001 && voidPx <= 0.0) return 0.0; // inland: no noise read at all
  vec3 q = p + vec3(uWind.x, 0.0, uWind.y);
  // an uneven shore: the mask's soft edge, broken by noise
  float edgeN = texture(uNoise, vec3(q.xz / 260.0, 0.6)).g;
  // the void inside the mask's square is the mask's own (its empty land slots are 255); an empty ray adds sea only past the square
  // (it made a solid wall from the camera on, a hard line at the horizon, B33)
  float m = max(smoothstep(0.25, 0.75, mk + (edgeN - 0.5) * 0.5), voidPx * (1.0 - inSquare(p.xz)));
  if (m <= 0.0) return 0.0;
  // dense under the billowed surface, a few metres of soft edge (wisps from the fine noise)
  float top = surface(q.xz);
  float wisp = texture(uNoise, q / 60.0).a;
  return smoothstep(top + 4.0 * wisp, top - 6.0, p.y) * m * 1.5;
}
float ign(vec2 p) {
  return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

void main() {
  vec2 uv = gl_FragCoord.xy / uSize;
  vec2 ndc = uv * 2.0 - 1.0;
  vec4 far = uInvViewProj * vec4(ndc, 1.0, 1.0);
  vec3 dir = normalize(far.xyz / far.w - uCam);
  // where the scene stops this ray (the far plane where nothing was drawn)
  float d = texture(uDepth, uv).r;
  // nothing drawn = the cleared depth exactly (0.9999 also caught ground past ~464 m at a 512 m far plane: sea over far land, B33)
  bool empty = d >= 1.0;
  float tScene = empty ? uNearFar.y : viewZ(d) / max(dot(dir, uFwd), 1e-3);
  // nothing drawn below the horizon: the void (lands with neither ground nor cloud patches, past the continents)
  float voidPx = (empty && dir.y < 0.0) ? 1.0 : 0.0;
  // the slab along the ray
  float t0, t1;
  if (abs(dir.y) < 1e-4) { t0 = 0.0; t1 = (uCam.y > BOTTOM && uCam.y < TOP) ? 1e5 : 0.0; }
  else {
    float a = (BOTTOM - uCam.y) / dir.y;
    float b = (TOP - uCam.y) / dir.y;
    t0 = max(min(a, b), 0.0);
    t1 = max(a, b);
  }
  t1 = min(t1, min(tScene, uNearFar.y));
  // an inland ray is not marched: no sea at 9 points along its segment (3 let strips of sea between them pop in and out, B33)
  if (t1 > t0 && voidPx <= 0.0) {
    vec3 a = uCam + dir * t0;
    vec3 b = uCam + dir * t1;
    float seaAlong = 0.0;
    for (int k = 0; k <= 8; k++) seaAlong += mask(mix(a.xz, b.xz, float(k) / 8.0));
    if (seaAlong <= 0.001) t1 = t0;
  }
  // no sea on this ray: nothing, and no history either (it reprojected from the camera's own position, w ~ 0: every such pixel read
  // one and the same texel, a veil up to the horizon, B29)
  if (t1 <= t0) { fragColor = vec4(0.0); return; }
  vec4 now = vec4(0.0);
  float tr = t0;
  if (t1 > t0) {
    float len = t1 - t0;
    float stepLen = len / float(STEPS);
    float t = t0 + stepLen * fract(ign(gl_FragCoord.xy) + uFrame * 0.618034);
    vec3 col = vec3(0.0);
    float trans = 1.0;
    float tw = 0.0, tws = 0.0;
    float cosT = dot(dir, uSunDir);
    float phase = 0.8 + 0.6 * pow(max(cosT, 0.0), 6.0);
    for (int i = 0; i < STEPS; i++) {
      if (t > t1 || trans < 0.02) break;
      vec3 p = uCam + dir * t;
      float dn = density(p, voidPx);
      if (dn > 0.003) {
        // self-shadow: cloud between here and the light (a billow shades the valley behind it)
        float ld = density(p + uSunDir * 10.0, voidPx) + density(p + uSunDir * 28.0, voidPx);
        float beer = max(exp(-ld * 1.1), 0.25 * exp(-ld * 0.25));
        // deeper under the surface = less sky light
        float depthIn = clamp((surface((p + vec3(uWind.x, 0.0, uWind.y)).xz) - p.y) / 35.0, 0.0, 1.0);
        vec3 amb = mix(uAmb * 0.7 + uFog * 0.22, uAmb * 0.35 + uFog * 0.06, depthIn);
        vec3 s = uSunCol * beer * phase * 0.62 * (1.0 - 0.7 * depthIn) + amb;
        float a = 1.0 - exp(-dn * SIGMA * stepLen);
        col += trans * a * s;
        tw += t * trans * a;
        tws += trans * a;
        trans *= 1.0 - a;
      }
      t += stepLen;
    }
    // the floor: a ray that ends low inside the sea (on the flat blue ground upstream draws under its cloud layers at y ~ 0, or out
    // through the slab's bottom) ends in solid cloud: the blue never shows
    if (dir.y < 0.0 && trans > 0.0) {
      vec3 pe = uCam + dir * t1;
      if (pe.y < BOTTOM + 40.0) {
        float fm = max(smoothstep(0.25, 0.75, mask(pe.xz)), voidPx);
        vec3 floorCol = uAmb * 0.6 + uFog * 0.2 + uSunCol * 0.12;
        col += trans * fm * floorCol;
        tw += t1 * trans * fm;
        tws += trans * fm;
        trans *= 1.0 - fm;
      }
    }
    tr = tws > 0.001 ? tw / tws : t0;
    float alpha = 1.0 - trans;
    // soft clip, hue kept (no flat white)
    col *= 1.15 / (1.0 + 0.3 * max(col.r, max(col.g, col.b)));
    // the fog of the world over the sea, far off: all fog past its end, as the world is (20 % of the sea showed through, B33)
    float fog = clamp((tr - uFogRange.x) / max(uFogRange.y - uFogRange.x, 1.0), 0.0, 1.0);
    col = mix(col, uFog * alpha, fog);
    now = vec4(col, alpha);
  }
  if (uHistOn > 0.5) {
    vec3 P = uCam + dir * tr + vec3(uWindDelta.x, 0.0, uWindDelta.y) * step(0.0, t1 - t0);
    vec4 c = uPrevViewProj * vec4(P, 1.0);
    vec2 puv = c.xy / c.w * 0.5 + 0.5;
    if (c.w > 0.0 && all(greaterThan(puv, vec2(0.0))) && all(lessThan(puv, vec2(1.0)))) {
      vec4 hist = texture(uHistory, puv);
      // a large change (a cliff edge moving across) trusts this frame more: less ghosting
      float k = abs(hist.a - now.a) > 0.35 ? 0.5 : 0.15;
      now = mix(hist, now, k);
    }
  }
  fragColor = now;
}
`;

const COMPOSITE = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uSea;
uniform vec2 uSize;
layout(location = 0) out highp vec4 fragColor;
void main() {
  vec4 c = texture(uSea, gl_FragCoord.xy / uSize);
  if (c.a < 1.0 / 512.0) discard; // no sea here: no blend (B36)
  fragColor = c;
}
`;

const u = {
  uNoise: { value: null as Data3DTexture | null },
  uMask: { value: null as Texture | null },
  uDepth: { value: null as Texture | null },
  uHistory: { value: null as Texture | null },
  uInvViewProj: { value: new Matrix4() },
  uPrevViewProj: { value: new Matrix4() },
  uCam: { value: new Vector3() },
  uFwd: { value: new Vector3() },
  uNearFar: { value: new Vector2(1, 512) },
  uSize: { value: new Vector2(1, 1) },
  uMaskRect: { value: new Vector4() },
  uSunDir: { value: new Vector3(0, 1, 0) },
  uSunCol: { value: new Vector3(1, 1, 1) },
  uAmb: { value: new Vector3(0.5, 0.5, 0.5) },
  uFog: { value: new Vector3(1, 1, 1) },
  uFogRange: { value: new Vector2(70, 400) },
  uWind: { value: new Vector2() },
  uWindDelta: { value: new Vector2() },
  uHistOn: { value: 0 },
  uFrame: { value: 0 },
};
const compositeU = { uSea: { value: null as Texture | null }, uSize: { value: new Vector2(1, 1) } };

// ---- the mask -------------------------------------------------------------------------------------------------------------------------

const maskData = new Uint8Array(MASK_SIZE * MASK_SIZE);
const maskTex = new DataTexture(maskData, MASK_SIZE, MASK_SIZE, RedFormat, UnsignedByteType);
maskTex.minFilter = maskTex.magFilter = LinearFilter;
maskTex.needsUpdate = true;
/** Three.js x / z of the mask's corner and the patch size, when it was built; the key of what it was built from. */
let maskAt: { x: number; z: number; patch: number } | null = null;
let maskKey = '';
let cloudSig = -1;
/** The cloud patches of the loaded lands: (LH patch x + 32768) * 65536 + (LH patch z + 32768). */
const cloudPatches = new Set<number>();
const patchKey = (px: number, pz: number): number => (px + 32768) * 65536 + (pz + 32768);
/** The terrain the mask was built for (another world = another mask, B34). */
let maskTerrain: unknown = null;
/**
 * The sea texels near the camera (three.js x, z of each texel's corner; within the reach plus the mask's snap when the mask was built):
 * the frame's test of whether any of them lies in view (B35).
 */
let seaCells = new Float32Array(0);
let seaCellCount = 0;
/** Whether sea lies within reach of the camera AND in its view this frame: else the pass, its depth and its targets are skipped. */
let seaNear = false;
let reachM = 420;
/** The world's fog end this frame (metres): the reach of the sea test. */
function setSeaReach(fogEnd: number): void {
  reachM = Math.max(128, fogEnd + 32);
}

interface TerrainShape {
  readonly waterScene: Scene;
  readonly field?: {
    readonly mpu: number;
    readonly landsW: number;
    readonly landsH: number;
    hasLand(x: number, z: number): boolean;
  };
  readonly streamer?: { hasFile(x: number, z: number): boolean };
}

/** Upstream's cloud meshes of the frame (all of them, to hide; the lower layer's, to read the patches from). */
const cloudMeshes: Mesh[] = [];
const lowerMeshes: Mesh[] = [];
const tmpV = new Vector3();

/** Rebuilds the mask around the camera when the camera moved a few patches, the loaded lands or the world changed. */
function updateMask(cam: Vector3): boolean {
  const t = terrainScenes() as TerrainShape | null;
  if (!t?.field || !t.streamer) return false;
  if (t !== maskTerrain) {
    maskTerrain = t;
    maskKey = '';
    cloudSig = -1;
  }
  const { mpu, landsW, landsH } = t.field;
  const land = 128 * mpu;
  const patch = 8 * mpu;
  // the cloud patches of the loaded lands, from upstream's own cloud meshes (their quads, LH x / z); read again only when the set of
  // meshes changes (a land loaded or dropped). The signature: the count and the sum of the meshes' ids (no strings a frame, B35)
  cloudMeshes.length = 0;
  lowerMeshes.length = 0;
  let sig = 0;
  t.waterScene.traverse((o) => {
    if (!o.userData['cloud'] || !(o instanceof Mesh)) return;
    cloudMeshes.push(o as Mesh);
    if (o.name.endsWith('-40')) {
      lowerMeshes.push(o as Mesh);
      sig += o.id;
    }
  });
  sig = sig * 4096 + lowerMeshes.length;
  if (sig !== cloudSig) {
    cloudSig = sig;
    cloudPatches.clear();
    const v = tmpV;
    for (const o of lowerMeshes) {
      o.updateMatrixWorld();
      const pos = o.geometry.getAttribute('position');
      for (let i = 0; i < pos.count; i += 4) {
        let sx = 0;
        let sz = 0;
        for (let k = 0; k < 4; k++) {
          v.set(pos.getX(i + k), 0, pos.getZ(i + k)).applyMatrix4(o.matrixWorld);
          sx += v.x;
          sz += v.z;
        }
        cloudPatches.add(patchKey(Math.floor(sx / 4 / patch), Math.floor(-sz / 4 / patch)));
      }
    }
  }
  const cloud = cloudPatches;
  const meshes = lowerMeshes.length;
  // the mask's corner snapped to 4 patches, the camera in its middle (LH z = -three z)
  const snap = patch * 4;
  const cx = Math.floor(cam.x / snap) * snap - (MASK_SIZE / 2) * patch;
  const czLH = Math.floor(-cam.z / snap) * snap - (MASK_SIZE / 2) * patch;
  const key = `${String(cx)},${String(czLH)},${String(meshes)},${String(cloud.size)},${String(Math.round(reachM / patch))}`;
  if (key === maskKey) return true;
  maskKey = key;
  for (let j = 0; j < MASK_SIZE; j++) {
    for (let i = 0; i < MASK_SIZE; i++) {
      const x = cx + (i + 0.5) * patch;
      const z = czLH + (j + 0.5) * patch;
      const lx = Math.floor(x / land);
      const lz = Math.floor(z / land);
      let m = 0;
      if (lx < 0 || lz < 0 || lx >= landsW || lz >= landsH || !t.streamer.hasFile(lx, lz))
        m = 255; // the void
      else if (cloud.has(patchKey(Math.floor(x / patch), Math.floor(z / patch)))) m = 255;
      // texel rows run along three.js z (= -LH z): row 0 at the mask's three.js corner
      maskData[(MASK_SIZE - 1 - j) * MASK_SIZE + i] = m;
    }
  }
  maskTex.needsUpdate = true;
  maskAt = { x: cx, z: -(czLH + MASK_SIZE * patch), patch };
  // the sea texels within reach of the camera (plus the snap: the camera moves that far before the next rebuild), for the frame's
  // view test (`seaInView`)
  const ci = Math.floor((cam.x - cx) / patch);
  const cj = Math.floor((-cam.z - czLH) / patch);
  const reach = Math.ceil((reachM + snap) / patch);
  const cap = (2 * reach + 1) * (2 * reach + 1) * 2;
  if (seaCells.length < cap) seaCells = new Float32Array(cap);
  seaCellCount = 0;
  for (let j = Math.max(0, cj - reach); j <= Math.min(MASK_SIZE - 1, cj + reach); j++)
    for (let i = Math.max(0, ci - reach); i <= Math.min(MASK_SIZE - 1, ci + reach); i++)
      if (
        (i - ci) * (i - ci) + (j - cj) * (j - cj) <= reach * reach &&
        (maskData[(MASK_SIZE - 1 - j) * MASK_SIZE + i] ?? 0) > 0
      ) {
        seaCells[seaCellCount * 2] = cx + i * patch; // three.js x of the texel's corner
        seaCells[seaCellCount * 2 + 1] = -(czLH + (j + 1) * patch); // three.js z (LH z mirrored)
        seaCellCount++;
      }
  return true;
}

const frustum = new Frustum();
const box = new Box3();
const projView = new Matrix4();

/** Whether a sea texel within the reach lies in the camera's view (its column of the slab against the frustum). */
function seaInView(cam: PassContext['camera']['camera'], pos: Vector3): boolean {
  if (!maskAt || seaCellCount === 0) return false;
  projView.multiplyMatrices(cam.projectionMatrix, cam.matrixWorldInverse);
  frustum.setFromProjectionMatrix(projView);
  const p = maskAt.patch;
  const r2 = (reachM + p) * (reachM + p);
  for (let k = 0; k < seaCellCount; k++) {
    const x = seaCells[k * 2] ?? 0;
    const z = seaCells[k * 2 + 1] ?? 0;
    const dx = x + p / 2 - pos.x;
    const dz = z + p / 2 - pos.z;
    if (dx * dx + dz * dz > r2) continue;
    box.min.set(x, SEA_BOTTOM, z);
    box.max.set(x + p, SEA_TOP, z + p);
    if (frustum.intersectsBox(box)) return true;
  }
  return false;
}

/** The frame's decision, once a frame (the shadow pass asks first for the depth, the water pass after): mask, indoors, in view. */
let gateDone = false;
function seaGate(ctx: PassContext): boolean {
  if (gateDone) return seaNear;
  gateDone = true;
  setSeaReach(ctx.env.fogEnd);
  seaNear =
    oursGraphics().effective().cloudSea === 1 &&
    outdoorSky() && // indoor worlds: their empty land slots are no sea (B34)
    updateMask(ctx.camera.position) &&
    seaInView(ctx.camera.camera, ctx.camera.position);
  return seaNear;
}

// ---- the pass -------------------------------------------------------------------------------------------------------------------------

class CloudSea {
  private targets: WebGLRenderTarget[] = [];
  private flip = 0;
  private histValid = false;
  private scene: Scene | null = null;
  private composite: Scene | null = null;
  private readonly camera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  private readonly viewProj = new Matrix4();
  private readonly prevViewProj = new Matrix4();
  private readonly prevCam = new Vector3();
  private readonly wind = new Vector2();
  private readonly prevWind = new Vector2();
  private lastMs = 0;
  private frame = 0;
  drawn = false;
  hidden = false;

  private scenes(): { sea: Scene; composite: Scene } {
    if (!this.scene || !this.composite) {
      const geo = new PlaneGeometry(2, 2);
      const sea = new Mesh(
        geo,
        new RawShaderMaterial({
          name: 'ours-cloud-sea',
          glslVersion: GLSL3,
          vertexShader: VERTEX,
          fragmentShader: FRAGMENT,
          uniforms: u as unknown as Record<string, { value: unknown }>,
          depthTest: false,
          depthWrite: false,
        }),
      );
      sea.frustumCulled = false;
      this.scene = new Scene();
      this.scene.add(sea);
      const comp = new Mesh(
        geo,
        new RawShaderMaterial({
          name: 'ours-cloud-sea-composite',
          glslVersion: GLSL3,
          vertexShader: VERTEX,
          fragmentShader: COMPOSITE,
          uniforms: compositeU,
          depthTest: false,
          depthWrite: false,
          transparent: true,
          blending: CustomBlending,
          blendSrc: OneFactor,
          blendDst: OneMinusSrcAlphaFactor,
          blendSrcAlpha: OneFactor,
          blendDstAlpha: OneMinusSrcAlphaFactor,
        }),
      );
      comp.frustumCulled = false;
      this.composite = new Scene();
      this.composite.add(comp);
    }
    return { sea: this.scene, composite: this.composite };
  }

  /** Frames since the sea was last drawn: its targets go after IDLE_FRAMES (they stayed wherever there was no sea, ~30 MB, B35). */
  private idle = 0;

  /** Whether ours draws this frame: on, sea in view, and a depth drawn THIS frame (with Glow on but paused the target is kept;
   * review batch 3, second pass: a stale depth cut the sea for a frame). */
  willDraw(ctx: PassContext): boolean {
    return (
      seaGate(ctx) && viewDepth.fresh && viewDepth.target?.depthTexture != null && maskAt !== null
    );
  }

  render(ctx: PassContext): void {
    this.drawn = false;
    const on = oursGraphics().effective().cloudSea === 1;
    const cam = ctx.camera.camera;
    if (!on) {
      // (upstream's terrain shows its layers again by itself every frame: nothing to put back, B34)
      this.hidden = false;
      this.release();
      return;
    }
    const depth = viewDepth.target?.depthTexture ?? null;
    if (!this.willDraw(ctx) || !depth || !maskAt) {
      if (++this.idle > IDLE_FRAMES) this.release();
      return;
    }
    this.idle = 0;
    const w = Math.max(1, Math.round(ctx.device.bufferWidth * 0.5));
    const h = Math.max(1, Math.round(ctx.device.bufferHeight * 0.5));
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
    const now = performance.now();
    const dt = this.lastMs > 0 ? Math.min(0.25, (now - this.lastMs) / 1000) : 0;
    this.lastMs = now;
    const wd = windUniforms.uOursWindDir.value;
    // wrapped at a multiple of every noise scale the sea reads (520, 150, 260, 60 m: lcm 7800): a wrap shows the same shapes (B31)
    // against the wind: the shader samples noise(p + wind), so the puffs drift downwind (B41)
    this.wind.x = (this.wind.x - wd[0] * SEA_DRIFT * dt) % SEA_WIND_PERIOD;
    this.wind.y = (this.wind.y - wd[1] * SEA_DRIFT * dt) % SEA_WIND_PERIOD;

    this.viewProj.multiplyMatrices(cam.projectionMatrix, cam.matrixWorldInverse);
    u.uNoise.value = cloudNoise(ctx.device.renderer);
    u.uMask.value = maskTex;
    u.uDepth.value = depth;
    u.uInvViewProj.value.copy(this.viewProj).invert();
    u.uCam.value.copy(ctx.camera.position);
    u.uFwd.value.set(0, 0, -1).transformDirection(cam.matrixWorld);
    u.uNearFar.value.set(cam.near, cam.far);
    u.uSize.value.set(w, h);
    u.uMaskRect.value.set(maskAt.x, maskAt.z, maskAt.patch, MASK_SIZE);
    maskRect[0] = maskAt.x;
    maskRect[1] = maskAt.z;
    maskRect[2] = maskAt.patch;
    maskRect[3] = MASK_SIZE;
    const e = ctx.env;
    const dir = e.dirThree;
    const len = Math.hypot(dir[0], dir[1], dir[2]) || 1;
    u.uSunDir.value.set(-dir[0] / len, Math.max(0.15, -dir[1] / len), -dir[2] / len).normalize();
    // the sky clouds' dusk tint (pink at 18:00 while the light is still white), and darker nights dim the moonlit sea a little
    const t = duskTint(e.dif);
    const nd = 1 - 0.4 * oursNightDark();
    u.uSunCol.value.set(e.dif[0] * t[0] * nd, e.dif[1] * t[1] * nd, e.dif[2] * t[2] * nd);
    u.uAmb.value.set(e.amb[0] * t[0], e.amb[1] * t[1], e.amb[2] * t[2]);
    u.uFog.value.set(e.fogColor[0] * t[0], e.fogColor[1] * t[1], e.fogColor[2] * t[2]);
    u.uFogRange.value.set(e.fogStart, e.fogEnd);
    u.uWind.value.copy(this.wind);
    const dw = u.uWindDelta.value.subVectors(this.wind, this.prevWind);
    if (u.uCam.value.distanceTo(this.prevCam) > 30 || dw.length() > 50) this.histValid = false;
    const cur = this.targets[this.flip];
    const prev = this.targets[1 - this.flip];
    if (!cur || !prev) return;
    u.uHistOn.value = this.histValid ? 1 : 0;
    u.uHistory.value = prev.texture;
    u.uPrevViewProj.value.copy(this.prevViewProj);
    u.uFrame.value = this.frame++ % 64;

    const { sea, composite } = this.scenes();
    const r = ctx.device.renderer;
    r.setRenderTarget(cur);
    r.render(sea, this.camera);
    this.prevViewProj.copy(this.viewProj);
    this.prevCam.copy(u.uCam.value);
    this.prevWind.copy(this.wind);
    this.histValid = true;
    this.flip = 1 - this.flip;
    compositeU.uSea.value = cur.texture;
    compositeU.uSize.value.set(ctx.device.bufferWidth, ctx.device.bufferHeight);
    ctx.device.renderLayer(composite, this.camera, null, false);
    this.drawn = true;
  }

  /** The sea drawn this frame (the target just rendered), or null. */
  cover(): Texture | null {
    return this.drawn ? (this.targets[1 - this.flip]?.texture ?? null) : null;
  }

  release(): void {
    for (const t of this.targets) t.dispose();
    this.targets = [];
    this.histValid = false;
    this.lastMs = 0;
  }
}

const maskRect = [0, 0, 0, 0];
const sea = new CloudSea();

/** `render/world/WorldScene.ts`, its water pass, before upstream draws it (ours: line): upstream's cloud layers hidden when ours draws
 * this frame (only then: hidden before ours could draw showed the blue floor for a frame, B34); the terrain shows them again every
 * frame by itself. */
export function oursCloudSeaBefore(ctx: PassContext): void {
  sea.hidden = sea.willDraw(ctx);
  if (sea.hidden) for (const m of cloudMeshes) m.visible = false;
}

/** `render/world/WorldScene.ts`, its water pass, after upstream's water (ours: line): our cloud sea, when "Cloud sea" is Ours. Upstream
 * fills the empty lands under its cloud layers with water at sea level (the blue floor); ours covers it. */
export function oursCloudSea(ctx: PassContext): void {
  sea.render(ctx);
}

/** The ink line of outlines "All" (post.ts): the sea drawn THIS frame (half resolution, alpha = how much the sea covers), or null. The
 * sea writes no depth, so the ink weakens where it covers (B60: a ground's far edge under the mist was inked through it). */
export function cloudSeaCover(): Texture | null {
  return sea.cover();
}

/** Whether the cloud sea needs the frame's depth (viewPasses.ts, in the shadow pass: the frame's first ask, so the gate is this frame's). */
export function cloudSeaWantsDepth(ctx: PassContext): boolean {
  return seaGate(ctx);
}

/** Our post stage, once a frame after everything is drawn (post.ts): the next frame decides afresh. */
export function cloudSeaFrameEnd(): void {
  gateDone = false;
}

/** Probe. */
export function cloudSeaDebug(): {
  drawn: boolean;
  hidden: boolean;
  near: boolean;
  mask: number[];
} {
  return { drawn: sea.drawn, hidden: sea.hidden, near: seaNear, mask: [...maskRect] };
}
