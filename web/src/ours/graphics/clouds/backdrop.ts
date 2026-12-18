// Ours, not upstream's: the "Sky backdrop" switch (the user, 2026-12-14: "i like the original color palette... could be its own
// 'skybox' switch?"). Painted = upstream's sky cylinder as it is. Gradient = the same textures' own colours without their painted
// clouds: per row of the painting, the average of its most saturated texels (clouds are white or grey, the sky between them is not),
// made once per texture on the GPU into a 1 x 64 strip. Near the horizon a little of the painting stays. The night painting (stars)
// is always kept.
//
// Hooks (ours: lines): `render/sky/skyShaders.ts` `createLayerMaterial` passes its material through `oursSkyLayer` (two uniforms and
// a few lines in its fragment shader); `render/sky/Sky.ts` calls `oursBackdrop` where a cylinder layer takes its texture. The strips
// are made in the sky pass (`makePendingStrips`, from skyClouds.ts), so a texture shows its gradient from its second frame.

import {
  GLSL3,
  LinearFilter,
  Mesh,
  OrthographicCamera,
  PlaneGeometry,
  RawShaderMaterial,
  RGBAFormat,
  Scene,
  type Texture,
  UnsignedByteType,
  WebGLRenderTarget,
  type WebGLRenderer,
} from 'three';
import { oursGraphics } from '../store';
import { DARK_SKY, oursNightDark } from '../nightDark';
import { rainSkyGrey } from '../weather/rainState';

export const STRIP_ROWS = 64;

interface LayerLike {
  readonly uniforms: Record<string, { value: unknown }>;
  fragmentShader: string;
}

/** `createLayerMaterial`: our two uniforms and the gradient branch (the painting unchanged while `uOursGrad` is 0). */
export function oursSkyLayer<M extends LayerLike>(m: M): M {
  m.uniforms['uOursGrad'] = { value: 0 };
  m.uniforms['uOursGradMap'] = { value: null };
  m.uniforms['uOursDark'] = { value: 1 };
  m.uniforms['uOursRainGrey'] = rainSkyGrey; // Rain: Ours (weather/rainMood.ts), shared
  const anchor = 'fragColor = vec4(texture(uMap, vUv).rgb, vAlpha * uWeight);';
  if (!m.fragmentShader.includes(anchor)) return m; // upstream changed the shader: the painting stays
  m.fragmentShader = m.fragmentShader
    .replace(
      'uniform float uWeight;',
      'uniform float uWeight;\nuniform float uOursGrad;\nuniform sampler2D uOursGradMap;\nuniform float uOursDark;\nuniform vec4 uOursRainGrey;',
    )
    .replace(
      anchor,
      `vec3 oursPaint = texture(uMap, vUv).rgb;
  if (uOursGrad > 0.5) {
    vec3 oursG = texture(uOursGradMap, vec2(0.5, clamp(vUv.y, 0.0, 1.0))).rgb;
    oursPaint = mix(oursG, oursPaint, 0.45 * smoothstep(0.7, 0.92, vUv.y));
  }
  oursPaint = mix(oursPaint, uOursRainGrey.rgb, uOursRainGrey.a); // the overcast of rain
  fragColor = vec4(oursPaint * uOursDark, vAlpha * uWeight);`,
    );
  return m;
}

const strips = new WeakMap<Texture, WebGLRenderTarget>();
const pending = new Set<Texture>();

/** `Sky.ts`, a cylinder layer took `tex` of `kind`: the gradient when "Sky backdrop" is Gradient and the strip is made. */
export function oursBackdrop(m: LayerLike, tex: Texture, kind: string): void {
  const on = oursGraphics().effective().skyBackdrop === 1 && kind !== 'night';
  const strip = on ? strips.get(tex) : undefined;
  if (on && !strip) pending.add(tex);
  const grad = m.uniforms['uOursGrad'];
  const map = m.uniforms['uOursGradMap'];
  if (!grad || !map) return; // not patched (upstream changed the shader)
  const dark = m.uniforms['uOursDark'];
  // "Night darkness" (nightDark.ts): the night painting goes darker with the night
  if (dark) dark.value = kind === 'night' ? 1 - DARK_SKY * oursNightDark() : 1;
  grad.value = strip ? 1 : 0;
  map.value = strip?.texture ?? null;
}

const STRIP_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uMap;
layout(location = 0) out highp vec4 fragColor;
void main() {
  float v = (gl_FragCoord.y - 0.5) / ${String(STRIP_ROWS - 1)}.0;
  vec3 sum = vec3(0.0);
  float wsum = 0.0;
  for (int i = 0; i < 64; i++) {
    vec3 c = texture(uMap, vec2((float(i) + 0.5) / 64.0, v)).rgb;
    float mx = max(c.r, max(c.g, c.b));
    float s = mx > 0.0 ? (mx - min(c.r, min(c.g, c.b))) / mx : 0.0;
    float w = s * s * s + 0.002;
    sum += c * w;
    wsum += w;
  }
  fragColor = vec4(sum / wsum, 1.0);
}
`;

const stripUniforms = { uMap: { value: null as Texture | null } };
let stripScene: Scene | null = null;
const stripCamera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);

/** From the sky pass: makes the strips asked for since the last frame. */
export function makePendingStrips(renderer: WebGLRenderer): void {
  if (pending.size === 0) return;
  if (!stripScene) {
    const material = new RawShaderMaterial({
      name: 'ours-sky-backdrop-strip',
      glslVersion: GLSL3,
      vertexShader: `precision highp float;\nin vec3 position;\nvoid main() { gl_Position = vec4(position.xy, 0.0, 1.0); }`,
      fragmentShader: STRIP_FRAGMENT,
      uniforms: stripUniforms,
      depthTest: false,
      depthWrite: false,
    });
    const mesh = new Mesh(new PlaneGeometry(2, 2), material);
    mesh.frustumCulled = false;
    const scene = new Scene();
    scene.add(mesh);
    stripScene = scene;
  }
  const prev = renderer.getRenderTarget();
  for (const tex of pending) {
    const t = new WebGLRenderTarget(1, STRIP_ROWS, {
      format: RGBAFormat,
      type: UnsignedByteType,
      depthBuffer: false,
      stencilBuffer: false,
      minFilter: LinearFilter,
      magFilter: LinearFilter,
      generateMipmaps: false,
    });
    stripUniforms.uMap.value = tex;
    renderer.setRenderTarget(t);
    renderer.render(stripScene, stripCamera);
    strips.set(tex, t);
    // the strip goes with its sky texture (it stayed on the GPU when upstream dropped the texture, B32)
    tex.addEventListener('dispose', () => {
      strips.get(tex)?.dispose();
      strips.delete(tex);
    });
  }
  pending.clear();
  renderer.setRenderTarget(prev);
}
