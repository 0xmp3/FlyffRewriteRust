// Ours: the shader warm-up behind the loading screen (BUGS.md F-B8's follow-up, 2026-12-15; the user: "go ahead with the shader warmup").
//
// A shader program compiles the first time something drawn with it comes into view; three.js then reads the program's log, so the browser
// waits for the compile (150-270 ms per model variant on D3D). With 62ec88c each variant compiles once per page, but in a session whose
// shader text is new to the browser (after every client update, and for a new player) ~6 model variants still compiled DURING play
// (fading objects, skinned variants met later): ~1 s of hitches in the first minutes, measured on a cold browser.
//
// Here: every model variant the client has made (its material key and the three skinning flags that change the program) is remembered
// (`safeStorage`, across sessions; the list does not depend on the code, so it stays valid after updates). When the loading gate is
// otherwise open, the warm-up makes one material of each remembered variant with the CURRENT code (MaterialFactory), plus its ink
// outline twin while outlines are on, and has three.js compile them together with everything in the world scene, in parallel and without
// blocking (`compileAsync`, KHR_parallel_shader_compile); the gate opens when they are ready or after WARM_MAX_MS. The warmed materials
// are kept (programPin.ts keeps the first of each variant anyway), so the programs live on.
//
// Hooks (each one `ours:` line): `MaterialFactory`'s constructor registers the factory (`registerWarmFactory`); the loading gate
// (`game/world/gate.ts`) waits for `oursWarmupReady()`. Our shadow pass hook hands the frame's context (`setWarmContext`).

import { BoxGeometry, Mesh, type Material, Scene, type WebGLRenderTarget } from 'three';
import type { MaterialFactory, ModelMaterial } from '../../render/gl/materials/MaterialFactory';
import type { MaterialKey } from '../../render/gl/materials/key';
import type { PassContext } from '../../render/passes';
import { safeStorage } from '../../platform/storage';

const STORAGE_KEY = 'ours.graphics.shaderVariants';
const MAX_VARIANTS = 160;
/** The warm-up waits at most this long (ms); the gate opens anyway after it. */
const WARM_MAX_MS = 8000;

interface Recipe {
  readonly key: MaterialKey;
  readonly palette: boolean;
  readonly instanced: boolean;
  readonly slots: boolean;
}

/** The remembered recipes by material name (the name is the program's defines, MaterialFactory). */
const recipes = new Map<string, Recipe>();
let loaded = false;
let dirty = false;

function load(): void {
  if (loaded) return;
  loaded = true;
  const text = safeStorage.local.get(STORAGE_KEY);
  if (!text) return;
  try {
    // read as unknown: the stored text is outside our control
    const list = JSON.parse(text) as unknown;
    if (!Array.isArray(list)) return;
    for (const e of list as { name?: unknown; recipe?: { key?: unknown } }[]) {
      if (typeof e.name === 'string' && e.recipe?.key) recipes.set(e.name, e.recipe as Recipe);
    }
  } catch {
    // a broken entry: start over
  }
}

function save(): void {
  if (!dirty) return;
  dirty = false;
  const list = [...recipes].slice(-MAX_VARIANTS).map(([name, recipe]) => ({ name, recipe }));
  safeStorage.local.set(STORAGE_KEY, JSON.stringify(list));
}

/** `modelPatch.oursMaterial`: a model material was made; its variant is remembered. */
export function recordVariant(m: ModelMaterial): void {
  load();
  const name = m.name;
  if (name === '' || recipes.has(name)) return;
  const d: Record<string, unknown> = m.defines;
  recipes.set(name, {
    key: m.userData.key,
    palette: d['USE_PALETTE'] !== undefined,
    instanced: d['INSTANCED_SKIN'] !== undefined,
    slots: d['MERGED_SLOTS'] !== undefined,
  });
  dirty = true;
  // saved a few seconds later (several variants usually come together), so a closed tab keeps them
  saveTimer ??= setTimeout(() => {
    saveTimer = null;
    save();
  }, 5000);
}
let saveTimer: ReturnType<typeof setTimeout> | null = null;

// ---- the warm-up ---------------------------------------------------------------------------------------------------------------

let factory: MaterialFactory | null = null;
/** `MaterialFactory`'s constructor. */
export function registerWarmFactory(f: MaterialFactory): void {
  factory = f;
}

let lastCtx: PassContext | null = null;
/** Our shadow pass hook: the frame's context (renderer, camera, scene). */
export function setWarmContext(ctx: PassContext): void {
  lastCtx = ctx;
}
let frameTarget: WebGLRenderTarget | null = null;
/** The water pass (water.ts): the frame's render target (programs of non-raw materials depend on the target they draw into). */
export function setWarmFrameTarget(t: WebGLRenderTarget | null): void {
  frameTarget = t;
}

/** Makes the ink outline twin of a model material (outlines.ts), when outlines are on. */
let outlineTwin: ((m: ModelMaterial) => Material | null) | null = null;
export function registerOutlineTwin(fn: (m: ModelMaterial) => Material | null): void {
  outlineTwin = fn;
}

type State = { phase: 'idle' } | { phase: 'running'; since: number } | { phase: 'done' };
let state: State = { phase: 'idle' };
const kept: Material[] = [];
const report = { variants: 0, materials: 0, ms: 0, timedOut: false };

/** Builds one material per remembered variant (current code) into a scene of dummy meshes. */
function warmScene(f: MaterialFactory): Scene {
  const scene = new Scene();
  const geo = new BoxGeometry(1, 1, 1);
  const palette = { value: null };
  const base = { value: 0 };
  const slots = Array.from({ length: 8 }, () => ({ value: null as never }));
  for (const r of recipes.values()) {
    let m: ModelMaterial;
    try {
      m = f.create(r.key, {
        ...(r.palette && !r.instanced ? { skin: { palette, base } } : {}),
        ...(r.instanced ? { instancedPalette: palette } : {}),
        ...(r.slots ? { slots } : {}),
      });
    } catch {
      continue; // a key the current code no longer makes
    }
    kept.push(m);
    const mesh = new Mesh(geo, m);
    mesh.frustumCulled = false;
    scene.add(mesh);
    const twin = outlineTwin?.(m) ?? null;
    if (twin) {
      const t = new Mesh(geo, twin);
      t.frustumCulled = false;
      scene.add(t);
    }
    report.variants++;
  }
  return scene;
}

/**
 * The loading gate: `true` once the warm-up is done (or not possible). The first call starts it: the remembered variants and everything in
 * the world scene compile in parallel; `false` until they are ready or WARM_MAX_MS passed. A new Loading starts over (`resetWarmup`).
 */
export function oursWarmupReady(): boolean {
  if (state.phase === 'done') return true;
  const ctx = lastCtx;
  if (!ctx || !factory) return true; // nothing to warm with (before the first world frame): never hold the gate
  const now = performance.now();
  if (state.phase === 'running') {
    if (now - state.since > WARM_MAX_MS) {
      report.timedOut = true;
      state = { phase: 'done' };
      return true;
    }
    return false;
  }
  load();
  state = { phase: 'running', since: now };
  const t0 = now;
  const r = ctx.device.renderer;
  const cam = ctx.camera.camera;
  const scene = warmScene(factory);
  report.materials = kept.length;
  // compiled against the frame target, like the real draws (then the target of the moment is bound again)
  const before = r.getRenderTarget();
  if (frameTarget) r.setRenderTarget(frameTarget);
  const compiling = Promise.all([r.compileAsync(scene, cam), r.compileAsync(ctx.scene, cam)])
    .catch(() => undefined)
    .finally(() => {
      report.ms = Math.round(performance.now() - t0);
      if (state.phase === 'running') state = { phase: 'done' };
      save();
    });
  r.setRenderTarget(before);
  void compiling;
  return false;
}

/** A new Loading (world change, enter): warm again (new variants may be remembered meanwhile). */
export function resetWarmup(): void {
  if (state.phase !== 'running') state = { phase: 'idle' };
  save();
}

/** Probe. */
export function warmupDebug(): {
  phase: string;
  remembered: number;
  variants: number;
  materials: number;
  ms: number;
  timedOut: boolean;
} {
  load();
  return { phase: state.phase, remembered: recipes.size, ...report };
}
