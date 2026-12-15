// Ours, not upstream's: ink outlines, the "comic book" look (the user, 2026-12-14: "definitely need"; built and confirmed on the old line
// 2026-12-11, "excellent", also in the snow; archive-old-line/notes/graphics.md, "Part 2b").
//
// Mode 1, objects: an inverted hull. Right after upstream's `blended` pass (one `ours:` line in `WorldRenderer.ts` wraps it), every
// solid model mesh in view is drawn once more with an OUTLINE twin of its own material: the back faces, each vertex pushed out along
// its normal by a few screen pixels, in near-black with the fog (modelPatch.ts, `#ifdef OUTLINE`; the normal shaders are unchanged).
// The front faces of the model hide the hull except at its silhouette. The twin shares the material's `uniforms` object, so skinning,
// instancing and our shared uniforms are the material's own. Only characters, monsters, NPCs and solid props get it: alpha-tested
// leaves, grass and hair cards, terrain, water, the sky and effects never do.
//
// The hull sits a few centimetres behind the model and thins with distance (full up to 10 m, 40 % further, gone at 25-70 m): zoomed
// out, a helmet's brim no longer draws "glasses" over the face (the old line's fix, confirmed by the user 2026-12-11).
//
// Mode 2, all: the hull plus a screen-space ink line in our post chain (post.ts) from the frame's own depth (frameDepth.ts): a pixel
// clearly nearer than its neighbours gets darkened, so leaves, ridges, rocks and horizons are inked too. "Outline width" (0..10) scales
// both, as on the old line.

import { registerOutlineTwin } from './warmup';
import {
  BackSide,
  FrontSide,
  NoBlending,
  RawShaderMaterial,
  type Material,
  type Mesh,
  Matrix4,
  type Object3D,
  Vector2,
} from 'three';
import { det3x3, type ModelMaterial } from '../../render/gl/materials/MaterialFactory';
import { Geo, type MaterialKey } from '../../render/gl/materials/key';
import { LAYER } from '../../render/layers';
import type { PassContext, RenderPass } from '../../render/passes';
import { outlineUniforms } from './modelPatch';
import { oursGraphics } from './store';

/** The layer only our outline draw uses (upstream's are 1-7 and 30). */
const OUTLINE_LAYER = 8;
const OPAQUE_MASK = 1 << LAYER.opaque;
const OUTLINE_MASK = 1 << OUTLINE_LAYER;

/** The line width in pixels of a 1080-pixel-high frame (scaled with the frame's height, at least 1). */
const WIDTH_1080 = 1.6;

/** A material key whose meshes get a hull. */
export function outlined(key: MaterialKey): boolean {
  return (
    (key.geo === Geo.Rigid || key.geo === Geo.Skinned) &&
    key.queue === 'opaque' &&
    key.blend === 'none' &&
    !key.alphaTest &&
    !key.unlit &&
    !key.nightOnly
  );
}

const twins = new WeakMap<Material, RawShaderMaterial>();
const meshes: Mesh[] = [];
const saved: { mask: number; material: Material | Material[] }[] = [];
let lastCount = 0;

function twinOf(m: ModelMaterial): RawShaderMaterial {
  let t = twins.get(m);
  if (t) return t;
  const key = m.userData.key;
  const twin = new RawShaderMaterial({
    name: `${m.name}#outline`,
    glslVersion: m.glslVersion,
    vertexShader: m.vertexShader,
    fragmentShader: m.fragmentShader,
    uniforms: m.uniforms,
    defines: { ...m.defines, OUTLINE: 1 },
    side: BackSide,
    blending: NoBlending,
    transparent: false,
    depthTest: true,
    depthWrite: true,
  });
  // the hull is the side the model does NOT draw: a mirrored mesh (negative determinant) flips the winding like upstream's material
  // does (`MaterialFactory`); instanced draws keep their own matrices (the model is FrontSide there)
  if (!key.instanced)
    twin.onBeforeRender = (_r, _s, _c, _g, object: Object3D) => {
      twin.side = det3x3(object.matrixWorld) < 0 ? FrontSide : BackSide;
    };
  m.addEventListener('dispose', () => {
    twin.dispose();
  });
  twins.set(m, twin);
  t = twin;
  return t;
}

// the shader warm-up makes the hull twin of each warmed model material while outlines are on (warmup.ts)
registerOutlineTwin((m) =>
  oursGraphics().effective().outlineMode >= 1 && outlined(m.userData.key) ? twinOf(m) : null,
);

/** Draws the hulls (from the hook after upstream's `blended` pass). */
function drawHulls(ctx: PassContext): void {
  lastCount = 0;
  if (oursGraphics().effective().outlineMode < 1) return;
  meshes.length = 0;
  ctx.scene.traverseVisible((o: Object3D) => {
    const mesh = o as Mesh;
    if (!(o as { isMesh?: boolean }).isMesh || (mesh.layers.mask & OPAQUE_MASK) === 0) return;
    const m = mesh.material as ModelMaterial | ModelMaterial[];
    if (Array.isArray(m)) return;
    const key = m.userData.key as MaterialKey | undefined;
    if (key && outlined(key)) meshes.push(mesh);
  });
  if (meshes.length === 0) return;
  // the width follows the frame's height (the device's drawing buffer)
  const size = ctx.device.renderer.getDrawingBufferSize(tmpSize);
  outlineUniforms.uOursViewport.value = [size.x, size.y];
  outlineUniforms.uOursOutline.value =
    Math.max(1, (WIDTH_1080 * size.y) / 1080) *
    outlineScale(oursGraphics().effective().outlineWidth);
  inkInvProj.copy(ctx.camera.camera.projectionMatrixInverse);
  saved.length = 0;
  for (const mesh of meshes) {
    saved.push({ mask: mesh.layers.mask, material: mesh.material });
    mesh.layers.mask = OUTLINE_MASK;
    mesh.material = twinOf(mesh.material as ModelMaterial);
  }
  try {
    ctx.device.renderLayer(ctx.scene, ctx.camera.camera, OUTLINE_LAYER, false);
  } finally {
    meshes.forEach((mesh, i) => {
      const s = saved[i];
      if (!s) return;
      mesh.layers.mask = s.mask;
      mesh.material = s.material;
    });
  }
  lastCount = meshes.length;
}

const tmpSize = new Vector2();

/** `WorldRenderer`: upstream's `blended` pass, then our hulls (one `ours:` line wraps the registration). */
export function withOutlines(pass: RenderPass): RenderPass {
  return {
    name: pass.name,
    get enabled() {
      return pass.enabled;
    },
    set enabled(v: boolean) {
      pass.enabled = v;
    },
    render(ctx) {
      pass.render(ctx);
      drawHulls(ctx);
    },
  };
}

/** Probe: meshes outlined in the last frame. */
export function outlineDebug(): { mode: number; hulls: number } {
  return { mode: oursGraphics().effective().outlineMode, hulls: lastCount };
}

/** The game camera's inverse projection of this frame (the ink line turns depth into distance with it). */
export const inkInvProj = new Matrix4();

/** The width factor of a slider step 0..10: 0.5 at step 0, 1 at step 5 (as built), 1.5 at step 10 (the old line's range). */
export function outlineScale(level: number): number {
  return 0.5 + 0.1 * Math.min(10, Math.max(0, Math.round(level)));
}

/** The ink line's step in pixels: 1 up to 1200 lines (2 above), times the width factor. */
export function inkStep(height: number): number {
  const base = height > 1200 ? 2 : 1;
  return Math.max(1, Math.round(base * outlineScale(oursGraphics().effective().outlineWidth)));
}

/**
 * Mode 2, the ink line (post.ts runs it last, after FXAA, so the lines stay crisp): from the frame's own full-resolution depth
 * (frameDepth.ts) the view distance of a pixel and of its four neighbours `uStep` pixels away; a pixel clearly NEARER than its
 * neighbours (the Laplacian of 1 / distance, relative to its own) is the front side of an edge and gets darkened by up to 85 %, fading
 * out 60-160 m. The sky has no line. (A first version read our half-resolution depth: 2 x 2 blocks, fuzzy; the user, 2026-12-14.)
 */
export const INK_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uScene;
uniform sampler2D uDepth;
uniform mat4 uInvProj;
uniform vec2 uSize;
uniform int uStep;
layout(location = 0) out highp vec4 fragColor;

// the view distance at a pixel (large for the sky)
float distAt(ivec2 q) {
  q = clamp(q, ivec2(0), ivec2(uSize) - 1);
  float d = texelFetch(uDepth, q, 0).r;
  if (d >= 1.0) return 1e5;
  vec2 uv = (vec2(q) + 0.5) / uSize;
  vec4 c = uInvProj * vec4(uv * 2.0 - 1.0, d * 2.0 - 1.0, 1.0);
  return -c.z / c.w;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 col = texelFetch(uScene, p, 0).rgb;
  float z = distAt(p);
  if (z >= 1e4) { fragColor = vec4(col, 1.0); return; }
  float ic = 1.0 / z;
  ivec2 o = ivec2(uStep, 0);
  ivec2 v = ivec2(0, uStep);
  float lap = 4.0 * ic - (1.0 / distAt(p + o) + 1.0 / distAt(p - o) + 1.0 / distAt(p + v) + 1.0 / distAt(p - v));
  float ink = smoothstep(0.06, 0.18, lap / ic) * (1.0 - smoothstep(60.0, 160.0, z));
  fragColor = vec4(col * (1.0 - 0.85 * ink), 1.0);
}
`;
