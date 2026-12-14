// Ours, not upstream's: the 3D noise our clouds are cut from (notes/clouds.md). Made once on the GPU when clouds are first drawn:
// a 64^3 RGBA8 volume (1 MB) that tiles in all three directions, drawn layer by layer into a 3D render target.
//
//   R  Perlin-Worley: gradient noise (3 octaves) remapped by Worley noise, the billowy base shape of cumulus
//   G  Worley fbm, 4 cells per side    B  the same at 8    A  the same at 16  (the detail that erodes the edges)
//
// Nothing of upstream's is touched; the texture is released with the clouds (`releaseCloudNoise`).

import {
  GLSL3,
  LinearFilter,
  Mesh,
  OrthographicCamera,
  PlaneGeometry,
  RawShaderMaterial,
  RepeatWrapping,
  RGBAFormat,
  Scene,
  type Data3DTexture,
  UnsignedByteType,
  WebGL3DRenderTarget,
  type WebGLRenderer,
} from 'three';

export const NOISE_SIZE = 64;

const VERTEX = /* glsl */ `
precision highp float;
in vec3 position;
void main() { gl_Position = vec4(position.xy, 0.0, 1.0); }
`;

const FRAGMENT = /* glsl */ `
precision highp float;
uniform float uZ;
uniform float uSize;
layout(location = 0) out highp vec4 fragColor;

uvec3 pcg3d(uvec3 v) {
  v = v * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v ^= v >> 16u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  return v;
}
vec3 hash3(ivec3 c, float salt) {
  return vec3(pcg3d(uvec3(c + 1024) + uvec3(uint(salt)))) / 4294967295.0;
}
ivec3 wrapCell(ivec3 c, float period) {
  return ivec3(mod(vec3(c), period));
}

// 1 at a feature point, falling to 0 a cell away; tiles with the period
float worley(vec3 p, float period, float salt) {
  vec3 q = p * period;
  ivec3 i = ivec3(floor(q));
  vec3 f = fract(q);
  float d = 1e9;
  for (int z = -1; z <= 1; z++)
    for (int y = -1; y <= 1; y++)
      for (int x = -1; x <= 1; x++) {
        ivec3 o = ivec3(x, y, z);
        vec3 fp = vec3(o) + hash3(wrapCell(i + o, period), salt);
        vec3 v = fp - f;
        d = min(d, dot(v, v));
      }
  return 1.0 - clamp(sqrt(d), 0.0, 1.0);
}

float gradNoise(vec3 p, float period) {
  vec3 q = p * period;
  ivec3 i = ivec3(floor(q));
  vec3 f = fract(q);
  vec3 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  float n[8];
  for (int k = 0; k < 8; k++) {
    ivec3 o = ivec3(k & 1, (k >> 1) & 1, (k >> 2) & 1);
    vec3 g = normalize(hash3(wrapCell(i + o, period), 7.0) * 2.0 - 1.0);
    n[k] = dot(g, f - vec3(o));
  }
  float x0 = mix(mix(n[0], n[1], u.x), mix(n[2], n[3], u.x), u.y);
  float x1 = mix(mix(n[4], n[5], u.x), mix(n[6], n[7], u.x), u.y);
  return mix(x0, x1, u.z);
}

float worleyFbm(vec3 p, float period) {
  return worley(p, period, 1.0) * 0.625 + worley(p, period * 2.0, 2.0) * 0.25 + worley(p, period * 4.0, 3.0) * 0.125;
}

float remap(float v, float l0, float h0, float l1, float h1) {
  return l1 + (v - l0) * (h1 - l1) / (h0 - l0);
}

void main() {
  vec3 p = vec3(gl_FragCoord.xy / uSize, uZ);
  float perlin = gradNoise(p, 4.0) * 0.5 + gradNoise(p, 8.0) * 0.25 + gradNoise(p, 16.0) * 0.125;
  perlin = clamp(perlin * 0.8 + 0.5, 0.0, 1.0);
  float wf = worleyFbm(p, 4.0);
  float pw = clamp(remap(perlin, 0.0, 1.0, wf, 1.0), 0.0, 1.0);
  fragColor = vec4(pw, wf, worleyFbm(p, 8.0), worleyFbm(p, 16.0));
}
`;

let target: WebGL3DRenderTarget | null = null;

/** The noise volume, made on the first call (64 small draws, a few milliseconds once). */
export function cloudNoise(renderer: WebGLRenderer): Data3DTexture {
  if (target) return target.texture;
  const t = new WebGL3DRenderTarget(NOISE_SIZE, NOISE_SIZE, NOISE_SIZE, {
    format: RGBAFormat,
    type: UnsignedByteType,
    depthBuffer: false,
    stencilBuffer: false,
  });
  const tex = t.texture;
  tex.wrapS = tex.wrapT = tex.wrapR = RepeatWrapping;
  tex.minFilter = tex.magFilter = LinearFilter;
  tex.generateMipmaps = false;
  const uniforms = { uZ: { value: 0 }, uSize: { value: NOISE_SIZE } };
  const material = new RawShaderMaterial({
    name: 'ours-cloud-noise',
    glslVersion: GLSL3,
    vertexShader: VERTEX,
    fragmentShader: FRAGMENT,
    uniforms,
    depthTest: false,
    depthWrite: false,
  });
  const geometry = new PlaneGeometry(2, 2);
  const mesh = new Mesh(geometry, material);
  mesh.frustumCulled = false;
  const scene = new Scene();
  scene.add(mesh);
  const camera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  const prev = renderer.getRenderTarget();
  for (let z = 0; z < NOISE_SIZE; z++) {
    uniforms.uZ.value = (z + 0.5) / NOISE_SIZE;
    renderer.setRenderTarget(t, z);
    renderer.render(scene, camera);
  }
  renderer.setRenderTarget(prev);
  material.dispose();
  geometry.dispose();
  target = t;
  return tex;
}

export function releaseCloudNoise(): void {
  target?.dispose();
  target = null;
}
