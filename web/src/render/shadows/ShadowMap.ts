// The projected shadow map (Plan/41 section 13.2, WP-REND-30; World3D.cpp:1424-1540 `RenderShadowMap`, ModelGlobal.cpp:175-340): options 0 and 1
// of the shadow setting. The casters (the drawn movers; with option 0 also the static objects, ground items and ctrls whose model row has
// `shadow`) are drawn flat grey 192/255 from a light camera into a 2048 x 2048 `R8` target cleared to white, and the receivers (the
// terrain, the static objects near the player) multiply their colour by it. Option 2 (the default) is the blob shadows of `BlobShadows.ts`.
//
//   update(frame)   once per drawn frame before the passes: decides whether the pass runs, creates or releases the target, computes the
//                   light camera and writes the shared shadow uniforms (`uShadowOn`, `uShadowMatrix`, `uShadowMap`)
//   render(ctx)     the pass body (`PASS_ORDER.shadowMap = 0.5`: after the clear, before the sky): clears the map, draws the caster layers
//                   with `uCaster` on, then a 1-px white border
//
// The pass runs only with an active mover and never in the mini room (209, Neuz.cpp:738-750); in the mini room NO shadow is drawn (FIX:
// the original sampled the stale map of the previous world). The target is created on first use and released when the option goes back
// to 2, on a world change, on dispose and on context loss. When it cannot be created (`MAX_TEXTURE_SIZE` < 2048, an incomplete framebuffer
// or an out-of-memory error) `available` turns false ONCE, the effective option is 2 from then on (blob shadows) and the listeners are told
// (the original lowers `m_nShadow` on that failure, Neuz.cpp:340-360). The map is `R8` where the original used the 16-bit `R5G6B5` (the
// intended 192/255 is stored exactly; a shadowed terrain is 0.753 x).

import { PerspectiveCamera, type Scene, type Texture, type WebGLRenderTarget } from 'three';
import type { EnvUniforms } from '../gl/materials/env';
import type { GpuAccounting } from '../gl/uploadQueue';
import { LAYER } from '../layers';
import type { PassContext } from '../passes';
import { mirrorMatrix } from '../space';
import type { Vec3LH } from '../types';
import {
  LIGHT_FAR,
  LIGHT_FOV,
  LIGHT_NEAR,
  lightCameraOf,
  type LightCameraState,
} from './lightCamera';
import { isMiniRoomWorld } from './receivers';

/** `SHADOWMAP_WIDTH` / `SHADOWMAP_HEIGHT`. */
export const SHADOW_MAP_SIZE = 2048;
/** The accounting key of the target. */
export const SHADOW_MAP_KEY = 'shadow-map';
/** Bytes of the `R8` target. */
export const SHADOW_MAP_BYTES = SHADOW_MAP_SIZE * SHADOW_MAP_SIZE;

/** What the shadow map needs of the device (`RenderDevice` implements it; a recording double in the tests). */
export interface ShadowDevice {
  /** The `R8` target of `size`, `null` when it cannot be created. */
  createR8Target(size: number): WebGLRenderTarget | null;
  renderTo(
    target: WebGLRenderTarget,
    scene: Scene,
    camera: PerspectiveCamera,
    layers: readonly number[],
  ): void;
  clearTarget(target: WebGLRenderTarget, value: number): void;
  borderTarget(target: WebGLRenderTarget, value: number, thickness?: number): void;
}

export interface ShadowMapDeps {
  readonly device: ShadowDevice;
  /** The shared model scene: the casters carry the layers 6 / 7 of {@link LAYER}. */
  readonly scene: Scene;
  /** The shared environment uniforms (the shadow uniforms live there, by reference). */
  readonly env: EnvUniforms;
  readonly accounting: GpuAccounting;
  readonly log?: (message: string) => void;
}

/** What `update` is told about the frame. */
export interface ShadowFrame {
  /** The STORED option (`RenderOptions.shadow`): 2 blob shadows, 0 / 1 the map. */
  readonly option: 0 | 1 | 2;
  readonly worldId: number;
  /** The camera eye (LH). */
  readonly eye: Vec3LH;
  /** The active mover's feet (LH); `null` = no active mover: the pass does not run. */
  readonly player: Vec3LH | null;
}

export type ShadowMode = 'off' | 'blob' | 'map';

/** `render.shadowMap()` (the probe also the specs of render-tiers read). */
export interface ShadowMapProbe {
  /** `blob`: the effective option is 2; `map`: the pass ran this frame; `off`: option 0 / 1 but nothing to draw (no active mover, mini room). */
  readonly mode: ShadowMode;
  /** The stored option. */
  readonly option: 0 | 1 | 2;
  /** The option in force: 2 while the map is unavailable. */
  readonly effectiveOption: 0 | 1 | 2;
  readonly available: boolean;
  readonly targetBytes: number;
  readonly casters: { movers: number; statics: number; others: number };
  readonly receivers: { terrain: number; statics: number };
  readonly lightPos: Vec3LH | null;
  readonly lookAt: Vec3LH | null;
  /** Draw calls of the last pass. */
  readonly passCalls: number;
}

export class ShadowMap {
  /** `false` once the target could not be created: the effective option is 2 from then on. */
  available = true;
  /** Draw calls of the last pass (probe; never a gate). */
  passCalls = 0;
  /** Frames the pass ran (tests). */
  passes = 0;
  private target: WebGLRenderTarget | null = null;
  private readonly white: Texture;
  private readonly light = new PerspectiveCamera(
    (LIGHT_FOV * 180) / Math.PI,
    1,
    LIGHT_NEAR,
    LIGHT_FAR,
  );
  private state: LightCameraState | null = null;
  private running = false;
  private modeNow: ShadowMode = 'blob';
  private storedOption: 0 | 1 | 2 = 2;
  private receiving = true;
  private readonly listeners = new Set<() => void>();

  constructor(private readonly d: ShadowMapDeps) {
    this.white = d.env.uShadowMap.value;
    this.light.matrixAutoUpdate = false;
    this.light.matrixWorldAutoUpdate = false;
    this.light.layers.disableAll();
  }

  // ---- the state --------------------------------------------------------------------------------------------

  /** The option in force: the stored one, 2 (blob shadows) while the map cannot be created. */
  effectiveOption(option: 0 | 1 | 2 = this.storedOption): 0 | 1 | 2 {
    return this.available ? option : 2;
  }

  get mode(): ShadowMode {
    return this.modeNow;
  }

  /** The pass draws this frame. */
  get isRunning(): boolean {
    return this.running;
  }

  /** The target exists. */
  get hasTarget(): boolean {
    return this.target !== null;
  }

  /** The map texture, `null` without a target. */
  get texture(): Texture | null {
    return this.target?.texture ?? null;
  }

  /** Test hook: `false` keeps the pass running but switches every receiver off (`uShadowOn` 0), for the invariants of the render specs. */
  setReceiving(on: boolean): void {
    this.receiving = on;
    if (this.running) this.d.env.uShadowOn.value = on ? 1 : 0;
  }

  /** `true` while the receivers sample the map (`setReceiving`). */
  get isReceiving(): boolean {
    return this.receiving;
  }

  /** Tells `fn` when the map turns unavailable (once); returns the unsubscribe function. */
  onUnavailable(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  // ---- per frame --------------------------------------------------------------------------------------------

  /** Decides the frame: creates or releases the target, computes the light camera and writes the shared uniforms. */
  update(f: ShadowFrame): void {
    const u = this.d.env;
    this.storedOption = f.option;
    this.running = false;
    u.uShadowOn.value = 0;
    if (f.option === 2 || !this.available) {
      // blob shadows (or the fallback to them): the map is not kept
      this.release();
      this.modeNow = 'blob';
      return;
    }
    if (f.player === null || isMiniRoomWorld(f.worldId)) {
      this.modeNow = 'off';
      u.uShadowMap.value = this.white;
      return;
    }
    if (this.target === null && !this.create()) {
      this.modeNow = 'blob';
      return;
    }
    const target = this.target;
    if (target === null) return;
    const light = lightCameraOf(f.player, f.eye);
    this.state = light;
    this.light.matrixWorldInverse.fromArray(mirrorMatrix(light.view));
    this.light.matrixWorld.copy(this.light.matrixWorldInverse).invert();
    u.uShadowMatrix.value.fromArray(light.shaderMatrix);
    u.uShadowMap.value = target.texture;
    u.uShadowOn.value = this.receiving ? 1 : 0;
    this.running = true;
    this.modeNow = 'map';
  }

  /** The pass body (pass 0.5): the casters, flat grey, into the cleared map, then the white border. */
  render(ctx: PassContext): void {
    const target = this.target;
    if (!this.running || target === null) return;
    const u = this.d.env;
    const device = this.d.device;
    const before = ctx.device.callsSoFar;
    // option 1 draws the movers, option 0 adds statics, ground items and ctrls
    const layers =
      this.storedOption === 1 ? [LAYER.casterMover] : [LAYER.casterMover, LAYER.casterOther];
    // a receiver that is also a caster must not sample the map it draws into (a feedback loop): the white map stands in meanwhile
    const real = u.uShadowMap.value;
    device.clearTarget(target, 1);
    u.uShadowMap.value = this.white;
    u.uCaster.value = 1;
    try {
      device.renderTo(target, this.d.scene, this.light, layers);
    } finally {
      u.uCaster.value = 0;
      u.uShadowMap.value = real;
    }
    device.borderTarget(target, 1, 1);
    this.passCalls = ctx.device.callsSoFar - before;
    this.passes++;
  }

  // ---- lifetime ---------------------------------------------------------------------------------------------

  private create(): boolean {
    const target = this.d.device.createR8Target(SHADOW_MAP_SIZE);
    if (target === null) {
      this.available = false;
      this.d.log?.('the shadow map could not be created: blob shadows are used instead');
      for (const fn of [...this.listeners]) fn();
      return false;
    }
    this.target = target;
    this.d.accounting.set(SHADOW_MAP_KEY, SHADOW_MAP_BYTES);
    return true;
  }

  /** Frees the target (option back to 2, a world change, a lost context); a later `update` creates it again. */
  release(): void {
    if (this.target) {
      this.target.dispose();
      this.target = null;
      this.d.accounting.remove(SHADOW_MAP_KEY);
    }
    this.running = false;
    this.state = null;
    this.d.env.uShadowOn.value = 0;
    this.d.env.uShadowMap.value = this.white;
  }

  dispose(): void {
    this.release();
    this.listeners.clear();
  }

  // ---- probe ------------------------------------------------------------------------------------------------

  /** The `render.shadowMap()` row; `receivers.statics` is the caller's (the static objects know their receivers). */
  probe(receiverStatics = 0, terrainLands = 0): ShadowMapProbe {
    return {
      mode: this.modeNow,
      option: this.storedOption,
      effectiveOption: this.effectiveOption(),
      available: this.available,
      targetBytes: this.target ? SHADOW_MAP_BYTES : 0,
      casters: this.running ? countCasters(this.d.scene) : { movers: 0, statics: 0, others: 0 },
      receivers: {
        terrain: this.running && this.receiving ? terrainLands : 0,
        statics: this.running && this.receiving ? receiverStatics : 0,
      },
      lightPos: this.state ? [...this.state.lightPos] : null,
      lookAt: this.state ? [...this.state.lookAt] : null,
      passCalls: this.passCalls,
    };
  }
}

/** The caster meshes the pass would draw now: visible all the way up and (for a batch or a group) with instances; `statics` are the instanced groups of the static objects. */
export function countCasters(scene: Scene): { movers: number; statics: number; others: number } {
  const out = { movers: 0, statics: 0, others: 0 };
  scene.traverseVisible((o) => {
    const mesh = o as {
      isMesh?: boolean;
      layers: Scene['layers'];
      name: string;
      geometry?: unknown;
    };
    if (mesh.isMesh !== true) return;
    const g = mesh.geometry as
      { isInstancedBufferGeometry?: boolean; instanceCount?: number } | undefined;
    if (g?.isInstancedBufferGeometry === true && (g.instanceCount ?? 0) === 0) return;
    if (mesh.layers.isEnabled(LAYER.casterMover)) out.movers++;
    else if (mesh.layers.isEnabled(LAYER.casterOther)) {
      if (mesh.name.startsWith('static:')) out.statics++;
      else out.others++;
    }
  });
  return out;
}
