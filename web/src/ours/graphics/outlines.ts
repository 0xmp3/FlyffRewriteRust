// Ours, not upstream's: ink outlines, the "comic book" look (the user, 2026-12-14: "definitely need"; built and confirmed on the old line
// 2026-12-11, "excellent", also in the snow; archive-old-line/notes/graphics.md, "Part 2b").
//
// Mode 1, objects: an inverted hull. Right after upstream's `opaque` pass (one `ours:` line in `WorldRenderer.ts` wraps it), every
// solid model mesh in view is drawn once more with an OUTLINE twin of its own material: the back faces, each vertex pushed out along
// its normal by a few screen pixels, in near-black with the fog (modelPatch.ts, `#ifdef OUTLINE`; the normal shaders are unchanged).
// The front faces of the model hide the hull except at its silhouette. The twin shares the material's `uniforms` object, so skinning,
// instancing and our shared uniforms are the material's own (a tree drawn on its own gets its per-draw sway: three calls the mesh's
// onBeforeRender with the material drawn, the twin). Only characters, monsters, NPCs and solid single-sided props get it: alpha-tested
// leaves, grass and hair cards, two-sided sheets, terrain, water, the sky and effects never do. Blended blocks (glass, a model's
// see-through parts) are drawn after the hulls, so an outline behind them shows through as the object does.
//
// The hull sits a few centimetres behind the model and thins with distance (full up to 10 m, 40 % further, gone at 25-70 m): zoomed
// out, a helmet's brim no longer draws "glasses" over the face (the old line's fix, confirmed by the user 2026-12-11). Past that, nothing
// is drawn (whole meshes skipped here, instanced ones discarded in the shader), and the hull drops the same pixels as Object range's edge
// dissolve of its model (B1: the dark back shell showed through the dissolve's holes: far props flat dark grey).
//
// A twin is compiled in the background before its first draw (`compileAsync`): its hull appears a few frames later instead of the frame
// waiting for a compile (instanced variants are not in the shader warm-up, and switching outlines on would compile them all at once). The
// first twin of each program is kept alive like the model materials (programPin.ts).
//
// Mode 2, all: the hull plus a screen-space ink line in our post chain (post.ts) from a copy of the frame's depth taken after the water
// (frameDepth.ts): a pixel clearly nearer than its neighbours gets darkened, so leaves, ridges, rocks and horizons are inked too. Effects
// and objects fading between camera and player are drawn later and are not in that depth (B59). "Outline width" (0..10) scales both, as on
// the old line.
//
// Known: a monster fading in has no hull while it fades (it is drawn translucent) and gets it at the end; hard-edged models (split normals)
// can show small gaps at corners.

import { registerOutlineTwin } from './warmup';
import { pinProgram } from './programPin';
import {
  BackSide,
  FrontSide,
  Mesh,
  NoBlending,
  RawShaderMaterial,
  Scene,
  type BufferGeometry,
  type Material,
  Matrix4,
  type Object3D,
  Vector2,
  Vector3,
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

/** The line width in pixels of a 1080-pixel-high frame (scaled with the frame's height, at least 1 before the slider's factor). */
const WIDTH_1080 = 1.6;
/** Past this eye distance (m) the hull is gone (modelPatch.ts `outline.hull`): whole meshes beyond it are not drawn. */
const HULL_REACH = 70;

/** A material key whose meshes get a hull. */
export function outlined(key: MaterialKey): boolean {
  return (
    (key.geo === Geo.Rigid || key.geo === Geo.Skinned) &&
    key.queue === 'opaque' &&
    key.blend === 'none' &&
    !key.alphaTest &&
    !key.unlit &&
    !key.nightOnly &&
    !key.twoSided // a two-sided sheet has no back to show: its "hull" was an offset copy of the sheet
  );
}

const twins = new WeakMap<Material, RawShaderMaterial>();
/** Materials that cannot have a twin: their shader lacks our OUTLINE patch (effect glow meshes carry a model key; a patch that bailed). */
const noTwin = new WeakSet<Material>();
/** Twins whose program is compiled (drawn from then on). */
const ready = new WeakSet<Material>();
/** Twins waiting for the next background compile, with a geometry to compile them for. */
const waiting = new Map<RawShaderMaterial, BufferGeometry>();
let compiling = false;

function twinOf(m: ModelMaterial): RawShaderMaterial | null {
  const t = twins.get(m);
  if (t) return t;
  if (noTwin.has(m)) return null;
  if (!m.vertexShader.includes('#ifdef OUTLINE')) {
    noTwin.add(m);
    return null;
  }
  const key = m.userData.key;
  const defines = { ...m.defines, OUTLINE: 1 };
  const twin = new RawShaderMaterial({
    // named by its defines, as the model materials (B8: a name per material is a program per material); INSTANCED is among them, so the
    // instanced and the plain twin of a variant are kept apart by the program keeper
    name: `model:${Object.keys(defines).sort().join(',')}`,
    glslVersion: m.glslVersion,
    vertexShader: m.vertexShader,
    fragmentShader: m.fragmentShader,
    uniforms: m.uniforms,
    defines,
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
  pinProgram(twin); // the first drawn twin of each program is never really disposed (programPin.ts, B8)
  twins.set(m, twin);
  return twin;
}

// the shader warm-up makes the hull twin of each warmed model material while outlines are on (warmup.ts); met in play, such a twin still
// goes through the background compile once, which finds its program already made
registerOutlineTwin((m) =>
  oursGraphics().effective().outlineMode >= 1 && outlined(m.userData.key) ? twinOf(m) : null,
);

/** Compiles the waiting twins in the background (one batch at a time), then lets them draw. */
function compileWaiting(ctx: PassContext): void {
  if (compiling || waiting.size === 0) return;
  const batch = [...waiting];
  waiting.clear();
  const scene = new Scene();
  for (const [twin, geometry] of batch) {
    const proxy = new Mesh(geometry, twin);
    proxy.frustumCulled = false;
    scene.add(proxy);
  }
  compiling = true;
  // against the frame target bound now, like the real draws
  ctx.device.renderer
    .compileAsync(scene, ctx.camera.camera)
    .catch(() => undefined) // a failed compile: drawn anyway (three compiles it then, as before)
    .finally(() => {
      for (const [twin] of batch) ready.add(twin);
      compiling = false;
    });
}

const meshes: Mesh[] = [];
const savedMask: number[] = [];
const savedMaterial: (Material | Material[])[] = [];
let lastCount = 0;
let lastWaiting = 0;
const camPos = new Vector3();
const centre = new Vector3();

/** Whether a mesh lies wholly beyond the hull's reach (non-instanced meshes with real bounds; instanced groups are drawn whole). */
function beyondReach(mesh: Mesh): boolean {
  const s = mesh.geometry.boundingSphere;
  if (!s || !Number.isFinite(s.radius)) return false;
  centre.copy(s.center).applyMatrix4(mesh.matrixWorld);
  return centre.distanceTo(camPos) - s.radius * mesh.matrixWorld.getMaxScaleOnAxis() > HULL_REACH;
}

function collect(o: Object3D): void {
  const mesh = o as Mesh;
  if (!(o as { isMesh?: boolean }).isMesh || (mesh.layers.mask & OPAQUE_MASK) === 0) return;
  const m = mesh.material as ModelMaterial | ModelMaterial[];
  if (Array.isArray(m)) return;
  const key = m.userData.key as MaterialKey | undefined;
  if (key && outlined(key)) meshes.push(mesh);
}

/** Draws the hulls (from the hook after upstream's `opaque` pass). */
function drawHulls(ctx: PassContext): void {
  lastCount = 0;
  // the ink line of mode 2 reads these (post.ts), also in a frame with no hull
  inkInvProj.copy(ctx.camera.camera.projectionMatrixInverse);
  inkFog.set(ctx.env.fogStart, ctx.env.fogEnd);
  if (oursGraphics().effective().outlineMode < 1) return;
  meshes.length = 0;
  ctx.scene.traverseVisible(collect);
  if (meshes.length === 0) return;
  // the width follows the frame's height (the device's drawing buffer)
  const size = ctx.device.renderer.getDrawingBufferSize(tmpSize);
  const vp = outlineUniforms.uOursViewport.value;
  vp[0] = size.x;
  vp[1] = size.y;
  outlineUniforms.uOursOutline.value =
    Math.max(1, (WIDTH_1080 * size.y) / 1080) *
    outlineScale(oursGraphics().effective().outlineWidth);
  camPos.setFromMatrixPosition(ctx.camera.camera.matrixWorld);
  savedMask.length = 0;
  savedMaterial.length = 0;
  let n = 0;
  for (const mesh of meshes) {
    const twin = twinOf(mesh.material as ModelMaterial);
    if (!twin || beyondReach(mesh)) continue;
    if (!ready.has(twin)) {
      if (!waiting.has(twin)) waiting.set(twin, mesh.geometry);
      continue;
    }
    meshes[n++] = mesh;
    savedMask.push(mesh.layers.mask);
    savedMaterial.push(mesh.material);
    mesh.layers.mask = OUTLINE_MASK;
    mesh.material = twin;
  }
  meshes.length = n;
  lastWaiting = waiting.size;
  compileWaiting(ctx);
  try {
    if (n > 0) ctx.device.renderLayer(ctx.scene, ctx.camera.camera, OUTLINE_LAYER, false);
  } finally {
    for (let i = 0; i < n; i++) {
      const mesh = meshes[i];
      const mask = savedMask[i];
      const material = savedMaterial[i];
      if (!mesh || mask === undefined || !material) continue;
      mesh.layers.mask = mask;
      mesh.material = material;
    }
    // nothing of this frame stays referenced (evicted lands, old worlds)
    meshes.length = 0;
    savedMask.length = 0;
    savedMaterial.length = 0;
  }
  lastCount = n;
}

const tmpSize = new Vector2();

/** `WorldRenderer`: upstream's `opaque` pass, then our hulls (one `ours:` line wraps the registration). */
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

/** Probe: meshes outlined in the last frame, and twins waiting for their background compile. */
export function outlineDebug(): { mode: number; hulls: number; compiling: number } {
  return { mode: oursGraphics().effective().outlineMode, hulls: lastCount, compiling: lastWaiting };
}

/** The game camera's inverse projection of this frame (the ink line turns depth into distance with it). */
export const inkInvProj = new Matrix4();
/** The fog's start and end (m) of this frame: the ink line fades into the fog like the models. */
export const inkFog = new Vector2(1e5, 1e5 + 1);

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
 * Mode 2, the ink line (post.ts runs it last, after FXAA, so the lines stay crisp): from the copy of the frame's depth (frameDepth.ts)
 * the view depth of a pixel and of its four neighbours `uStep` pixels away; a pixel clearly NEARER than its neighbours (the Laplacian of
 * 1 / depth, relative to its own: zero on any flat surface) is the front side of an edge and gets darkened by up to 85 %, fading out
 * 60-160 m of depth and into the fog like the models (eye distance, `uFog` start / end), and weakened where our cloud sea covers the
 * pixel (the sea writes no depth: B60). The sky has no line. (A first version read our half-resolution depth: 2 x 2 blocks, fuzzy; the
 * user, 2026-12-14.)
 */
export const INK_FRAGMENT = /* glsl */ `
precision highp float;
precision highp sampler2D;
uniform sampler2D uScene;
uniform sampler2D uDepth;
uniform sampler2D uSea;
uniform float uSeaOn;
uniform mat4 uInvProj;
uniform vec2 uFog;
uniform vec2 uSize;
uniform int uStep;
layout(location = 0) out highp vec4 fragColor;

// the view-space position at a pixel (w = 0 for the sky)
vec4 viewAt(ivec2 q) {
  q = clamp(q, ivec2(0), ivec2(uSize) - 1);
  float d = texelFetch(uDepth, q, 0).r;
  if (d >= 1.0) return vec4(0.0, 0.0, -1e5, 0.0);
  vec2 uv = (vec2(q) + 0.5) / uSize;
  vec4 c = uInvProj * vec4(uv * 2.0 - 1.0, d * 2.0 - 1.0, 1.0);
  return vec4(c.xyz / c.w, 1.0);
}

// the view depth at a pixel (large for the sky)
float depthAt(ivec2 q) {
  return -viewAt(q).z;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 col = texelFetch(uScene, p, 0).rgb;
  vec4 c = viewAt(p);
  if (c.w == 0.0) { fragColor = vec4(col, 1.0); return; }
  float z = -c.z;
  float ic = 1.0 / z;
  ivec2 o = ivec2(uStep, 0);
  ivec2 v = ivec2(0, uStep);
  float lap = 4.0 * ic - (1.0 / depthAt(p + o) + 1.0 / depthAt(p - o) + 1.0 / depthAt(p + v) + 1.0 / depthAt(p - v));
  float ink = smoothstep(0.06, 0.18, lap / ic) * (1.0 - smoothstep(60.0, 160.0, z));
  ink *= clamp((uFog.y - length(c.xyz)) / max(uFog.y - uFog.x, 1e-3), 0.0, 1.0);
  if (uSeaOn > 0.5) ink *= 1.0 - texture(uSea, (vec2(p) + 0.5) / uSize).a;
  fragColor = vec4(col * (1.0 - 0.85 * ink), 1.0);
}
`;
