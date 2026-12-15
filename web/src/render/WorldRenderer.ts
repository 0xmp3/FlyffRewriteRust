// The renderer facade (Plan/41 section 2.2, WP-REND-01): canvas lifecycle, the pass framework, the camera, the
// environment uniforms, the texture and model caches, the upload queue and the stats; the API consumed by doc 40's
// `GameLoop`, doc 43 and the feature handlers. Pieces owned by later work packages (world, picking, previews,
// overlays, SFX) are stubs with the final signatures.

import { Scene, type Object3D } from 'three';
import type { FlyffDebugProbe } from '../debug/probe';
import type { RenderApi } from '../game/ports';
import type { ClientFeatureConfig } from '../gen/config/clientFeatures';
import { RenderCamera } from './camera';
import { RenderDevice, type DeviceOptions } from './device';
import { StubRenderFx, type RenderFx, type SfxHandle } from './fx';
import { PARTS_LWEAPON, PARTS_RWEAPON } from '../gen/defs/neuz';
import { XI_GEN_MOVEMARK01 } from '../gen/defs/obj';
import { seededRandf } from './sfx/rng';
import { SfxPrototypes, type SfxSource } from './sfx/SfxPrototypes';
import { Ctrls } from './objects/ctrls';
// ---- housing / guild house (ui-house-quiz)
import { DeployGhost, GHOST_BLEND, GHOST_BLEND_RED } from './objects/deployGhost';
import type { DecorSink } from './objects/decor';
import { GroundItems, type GroundSource } from './objects/groundItems';
import { COMMON_SFX } from './sfx/common';
import { asProjectileView, asWaterMovers } from './sfx/views';
import { WaterFx } from './sfx/waterFx';
import { SfxEffects } from './sfx/Effects';
// ---- render-trails (task render-trails, WP-REND-31/32/33)
import { SPARK_TICKS } from './sfx/ParticleMng';
// ---- render-audio-m7 (WP-REND-27)
import { EventBalloons } from './movers/eventBalloon';
import { Papering, type PaperingRequest } from './objects/papering';
import { onTextureSettings, textureOptions } from '../ours/graphics/filtering'; // ours: Phase 4b sharpness
import { oursReplacesHisShadow, oursShadowPass } from '../ours/graphics/sunShadow'; // ours: Phase 4b own shadow map
import { withOutlines } from '../ours/graphics/outlines'; // ours: ink outlines
import { BossFx } from './sfx/bossFx';
import { BoneSource } from './sfx/bonePos';
import { SfxMeshes } from './sfx/SfxMeshes';
import { SfxRenderer } from './sfx/SfxRenderer';
import { SfxSystem, type SfxCatalog } from './sfx/SfxSystem';
import { SfxTextures } from './sfx/SfxTextures';
import type { SkillFxHooks } from './sfx/classSpec';
import { type YoyoHooks, yoyoFlightModel } from './sfx/yoyo';
import { FrameWorld } from './sfx/worldQuery';
import { BlobShadows } from './shadows/BlobShadows';
// ---- render-env (doc 41 §13.2, task render-env)
import { QuestArrow, type QuestArrowLabel, type QuestArrowState } from './objects/questArrow';
import { isGuildHouseWorld } from './shadows/receivers';
import { ShadowMap, type ShadowMapProbe } from './shadows/ShadowMap';
import { HighlightTwins } from './movers/HighlightTwins';
import { MoverBatcher, type MoverSimSink } from './movers/MoverBatcher';
import { MoverInstancer } from './movers/MoverInstancer';
import type { ModelProvider, VisualRegistryLike } from './movers/MoverVisual';
import { SimPoseSource } from './movers/poseSource';
import { MoverPickSource, PickSupport } from './pick/PickSupport';
import type { RenderViewViews } from '../wasm/simTypes';
import { DEFAULT_ENV, type EnvLight } from './gl/materials/env';
import { MaterialFactory } from './gl/materials/MaterialFactory';
import {
  TextureCache,
  TextureNotFoundError,
  type TextureHandle,
  type TextureLoader,
} from './gl/textures';
import { GpuAccounting, UploadQueue } from './gl/uploadQueue';
import { ModelCache } from './objects/ModelCache';
import { ModelInstance, type ModelInstanceOptions } from './objects/ModelInstance';
import { PassPipeline, scenePass } from './passes';
import type { SkyProbe } from './sky/Sky';
import {
  DEFAULT_RENDER_OPTIONS,
  diffRenderOptions,
  sanitizeRenderOptions,
  type RenderOptions,
} from './quality';
// ---- render-tiers (task render-tiers, WP-REND-35)
import {
  applyRenderOptions,
  applyTargets,
  type ApplyTargetName,
  type RenderApplyTargets,
} from './optionsApply';
import {
  readPlatform,
  recommendTier,
  TierRecommender,
  type NavigatorLike,
  type TierAdvice,
  type TierRecommendation,
} from './recommend';
import {
  renderCounters,
  StatsCollector,
  type ProbeRenderCounters,
  type RenderStats,
} from './stats';
import type {
  CameraState,
  EntityViewSource,
  FrameInput,
  GameClockSample,
  GaugeState,
  ObjId,
  PickProxy,
  Ray3,
  RenderEvent,
  RenderViewReaderLike,
  ScreenRect,
  TargetState,
  WorldRenderDesc,
} from './types';
import type { ModelGeometry } from './objects/ModelCache';
import type { PreviewProbeRow, PreviewRenderer } from './preview/PreviewRenderer';
import { MergedGeometryCache } from './movers/merge';
import type { MergeHost } from './movers/MoverVisual';
import type { PartElement } from './movers/partRules';
import type { RideAssets } from './movers/rides';
import { TerrainTexturePool } from './terrain/terrainTexturePool';
import type { WorldAssets } from './world/ports';
import { WorldScene, type StaticSfxSink, type WorldGate } from './world/WorldScene';

/** What the world's movers need from the game (WP-REND-12; `app/renderHost.ts` supplies it). */
export interface MoverAssets {
  /** Items, movers and models of the client bundles (`VisualRegistry`). */
  readonly registry: VisualRegistryLike;
  /** `.o3d` and `.chr` loading (the asset manager in the game). */
  readonly models: ModelProvider;
  /** `SET_VISIBLE` of the sim. */
  readonly sim: MoverSimSink;
  /** The look of a mover changed: its `SET_PARAMS` (bounds, stance, ride) must be sent again. */
  readonly onAppearanceChanged?: (id: number) => void;
  /**
   * The sim side of rides and wings (WP-REND-25): the attached decor entry of a ride (its sounds, a wing's bone palette), the wing's
   * skeleton and clips. Without it a ride is a static model and a wing stands in its bind pose.
   */
  readonly rides?: RideAssets;
  /** Random source of the eye blink and the hit shake in `[0, 1)` (default `Math.random`; the specs seed it). */
  readonly rand?: () => number;
  /**
   * `SimBridge.rayCast` for the ground height of dropped items (LH; a hit, `null`, or `undefined` when the bridge's query budget is
   * used up). Without it the items use the land height only.
   */
  readonly rayCast?: GroundSource['rayCast'];
  /**
   * The decor entries of the sim (WP-REND-23): `SET_VISIBLE` of the ctrls, the node clips of ctrl models, `DECOR_*` of animated static
   * objects. Without it ctrls and animated statics stand in their bind pose.
   */
  readonly decor?: DecorSink;
  /** `CtrlProp.dwSfxCtrl` of a ctrl id (the effect `SetActionPlay` creates); `undefined` / `NULL_ID`: none. */
  readonly ctrlSfx?: (ctrlId: number) => number | undefined;
  /** Called when the movers are detached (the provider releases its asset handles). */
  readonly dispose?: () => void;
}

/** The effect requests the renderer implements itself (the rest is counted by the base stub). */
class RendererFx extends StubRenderFx {
  constructor(
    private readonly shake: (id: number) => void,
    private readonly sfxSystem: () => SfxSystem | null,
    private readonly effects: () => SfxEffects | null,
    private readonly items: () => GroundItems | null,
    private readonly ctrls: () => Ctrls | null,
    private readonly boss: () => BossFx | null,
    private readonly balloons: () => EventBalloons | null,
    private readonly papering: () => Papering | null,
    private readonly papered: (req: PaperingRequest) => void,
  ) {
    super();
  }
  // ---- render-audio-m7 (WP-REND-27)
  bossMeleeHit(attacker: number, target: number, state: number, hitCount: number): void {
    this.boss()?.meleeHit(attacker, target, state, hitCount);
  }
  bossCharge(id: number, state: number): void {
    this.boss()?.charge(id, state);
  }
  eventBalloon(playerId: number, itemId: number | null): void {
    this.balloons()?.set(playerId, itemId);
  }
  roomPapering(o: PaperingRequest): void {
    this.papered(o);
    this.papering()?.apply(o);
  }
  override hitShake(id?: number): void {
    super.hitShake();
    if (id !== undefined) this.shake(id);
  }
  override sfx(xi?: number, o?: Parameters<RenderFx['sfx']>[1]): SfxHandle {
    const stub = super.sfx();
    const sys = this.sfxSystem();
    // handles of the stub (no system yet) are negative: they never collide with the system's
    return sys && xi !== undefined ? sys.create(xi, o ?? {}) : -stub;
  }
  override projectileVisual(
    id?: number,
    xi?: number,
    kind?: number,
    target?: number,
    attacker?: number,
  ): void {
    super.projectileVisual();
    if (id !== undefined && xi !== undefined && kind !== undefined) {
      this.effects()?.projectiles.visual(id, xi, kind, target ?? 0, attacker ?? 0);
    }
  }
  override projectileEnd(
    id?: number,
    at?: Parameters<RenderFx['projectileEnd']>[1],
    hitSfx?: number,
  ): void {
    super.projectileEnd();
    if (id !== undefined) this.effects()?.projectiles.end(id, at ?? null, hitSfx ?? 0);
  }
  meleeSparks(attacker: number, option: number): void {
    this.effects()?.sparks.hit(attacker, option);
    // ---- render-trails: the sword trail stands still during the hit pause (the same 5 ticks as the sparks)
    this.effects()?.swordTrails.hitPause(attacker, SPARK_TICKS);
  }
  // ---- render-trails (WP-REND-31)
  swordTrail(id: number, o: { hitSlow: boolean; option: number; loop: boolean }): void {
    this.effects()?.swordTrails.start(id, o);
  }
  swordTrailClear(id: number): void {
    this.effects()?.swordTrails.clear(id);
  }
  skillYoyo(src: number, target: number, sfxId: number, hands: readonly (0 | 1)[]): void {
    this.effects()?.yoyo.launch(src, target, sfxId, hands);
  }
  hotAir(o: Parameters<NonNullable<RenderFx['hotAir']>>[0]): void {
    this.effects()?.hotAir.start(o);
  }
  itemDropped(id: number): void {
    this.items()?.drop(id);
  }
  ctrlPlace(id: number, kind: number): void {
    this.ctrls()?.commonPlace(id, kind);
  }
  override removeSfx(h?: SfxHandle): void {
    super.removeSfx();
    if (h !== undefined && h > 0) this.sfxSystem()?.remove(h);
  }
  override markRemoveSfx(anchor?: number, xi?: number): void {
    super.markRemoveSfx();
    if (anchor !== undefined && xi !== undefined) this.sfxSystem()?.markRemove(anchor, xi);
  }
  override moveMark(
    pos?: readonly [number, number, number],
    normal?: readonly [number, number, number] | null,
  ): void {
    super.moveMark();
    if (pos) this.sfxSystem()?.placeMoveMark(XI_GEN_MOVEMARK01, pos, normal ?? null);
  }
}

/** What the SFX runtime needs from the game (WP-REND-18; `app/renderHost.ts` supplies it). */
export interface SfxAssets {
  /** `.sfx` descriptions (the asset manager's `sfx` decode job). */
  readonly source: SfxSource;
  /** The `sfx-table` rows (`XI_` id -> file, scale, distance class, render flag). */
  readonly catalog: SfxCatalog;
  /** The models of the MESH parts (`model/<name>.o3d`); without it MESH parts draw nothing. */
  readonly models?: Pick<ModelProvider, 'model'>;
  /** Called when the SFX runtime is detached (the source releases its handles). */
  readonly dispose?: () => void;
  // ---- render-trails (task render-trails, WP-REND-31/32/33): read lazily on every use, a missing one means "not available yet"
  /** `SimBridge.forcePath`: the sword-trail samples of the sim (`undefined` without the export). */
  readonly forcePath?: (
    id: number,
    grip: number,
    hitSlow: boolean,
    force: readonly [number, number, number, number, number, number],
  ) => Float32Array | undefined;
  /** `features.trails`: the colourful character trails. */
  readonly trails?: () => boolean;
  /** The item properties the enchant selection reads (`dwSfxElemental`, `dwReferStat1`, `dwItemKind3`); `undefined` for an unknown item. */
  readonly itemProp?: (
    itemId: number,
  ) => { sfxElemental: number; referStat1: number; kind3: number } | undefined;
  /** The enchant tables of the `item-ext` bundle; `undefined` while it is not loaded (no enchant effect yet). */
  readonly enchant?: () => { limit_level: number[]; level_scale: number[][] } | undefined;
}

/** A texture loader that has no assets (every texture is "missing" and renders white). */
export const NO_TEXTURES: TextureLoader = {
  load: (req) => Promise.reject(new TextureNotFoundError(req.path)),
};

/**
 * The public API of Plan/41 section 2.2 as consumed by doc 40's `GameLoop`, doc 43 and the feature handlers.
 * Consumers depend on THIS interface; the pieces owned by later work packages are stubs in the class.
 */
export interface WorldRendererApi {
  init(canvas: HTMLCanvasElement, opts: RenderOptions, feat: ClientFeatureConfig): Promise<void>;
  /** `null` leaves the world (Plan/41 section 22.5). */
  setWorld(w: WorldRenderDesc | null): void;
  setOptions(opts: RenderOptions): void;
  /** Cosmetic 60 Hz steps executed this iteration (0..60, R4). */
  tick(steps: number): void;
  draw(frame: FrameInput): void;
  onEvent(ev: RenderEvent): void;
  readonly fx: RenderFx;
  /** Picking support for doc 43 section 5 (WP-REND-15). */
  visibleObjects(): readonly PickProxy[];
  raycastPrecise(id: ObjId, rayThree: Ray3): number | null;
  projectBounds(id: ObjId): ScreenRect | null;
  /** `0` clears the highlight. */
  setHighlight(id: ObjId): void;
  setTargets(t: TargetState): void;
  setGauges(g: GaugeState): void;
  stats(): RenderStats;
  dispose(): void;
}

export interface WorldRendererOptions extends DeviceOptions {
  /** Where texture bytes come from (the asset manager + worker pool in the game, a fetch loader in dev pages). */
  readonly textureLoader?: TextureLoader;
  /** `draw()` runs `uploads.runFrame()` first (standalone pages; the game loop does it itself, 40 section 10.2). */
  readonly autoUploads?: boolean;
  /** `gl.getError()` after texture uploads (tests). */
  readonly checkErrors?: boolean;
  /** Called once per missing/failed texture path. */
  readonly onMissingTexture?: (path: string, reason: string) => void;
  /** Diagnostics of the world part (a land failed, a layer was removed, a static model is missing). */
  readonly onWorldLog?: (message: string) => void;
  /**
   * Wraps the renderer's `fx` (the base counts the requests and drives the hit shake): the game host composes the in-world
   * overlay in so that `renderer.fx.balloon(...)` reaches the Canvas2D layer (`overlay/OverlayRenderer.composeFx`).
   */
  readonly fxWrap?: (base: RenderFx) => RenderFx;
  /** `[0, 1)` source of the weather particles (default `Math.random`; the specs seed it). */
  readonly rand?: () => number;
  // ---- render-tiers (task render-tiers, WP-REND-35)
  /** Told ONCE when the frame time, the VRAM budget or the overload latch says the tier is too high (advice, never applied by itself). */
  readonly onTierRecommendation?: (recommendation: TierRecommendation) => void;
}

/** The renderer of doc 41. */
export class WorldRenderer implements WorldRendererApi {
  readonly passes = new PassPipeline();
  /** The shared scene of the model queues. */
  readonly scene = new Scene();
  readonly cameraRig = new RenderCamera();
  readonly uploads = new UploadQueue();
  readonly accounting = new GpuAccounting();
  readonly models = new ModelCache(this.accounting);
  readonly collector = new StatsCollector();
  /** Merged mover geometry shared by movers with the same parts (WP-REND-05 part merging). */
  readonly mergedGeometry = new MergedGeometryCache();
  /** The effect requests (`RendererFx`, wrapped by `WorldRendererOptions.fxWrap` when the host composes the overlay in). */
  readonly fx: RenderFx;
  private deviceRef: RenderDevice | null = null;
  private texturesRef: TextureCache | null = null;
  private oursTextureOff: (() => void) | null = null; // ours: Phase 4b sharpness
  private materialsRef: MaterialFactory | null = null;
  private envState: EnvLight = DEFAULT_ENV;
  private optionsState: RenderOptions = { ...DEFAULT_RENDER_OPTIONS };
  private world: WorldRenderDesc | null = null;
  private cosmeticSteps = 0;
  private disposed = false;
  private readonly instances = new Set<ModelInstance>();
  private night = false;
  private features: ClientFeatureConfig | null = null;
  private textureLoader: TextureLoader;
  private previewRenderer: PreviewRenderer | null = null;
  /** The terrain texture pool (Plan/41 9.4); created by `init`. */
  private terrainPoolRef: TerrainTexturePool | null = null;
  private worldAssets: WorldAssets | null = null;
  private worldSceneRef: WorldScene | null = null;
  // the world's movers (WP-REND-12), their blob shadows (13), the pick support (15) and the highlight (12.9)
  private moversRef: MoverBatcher | null = null;
  private poseRef: SimPoseSource | null = null;
  private shadowsRef: BlobShadows | null = null;
  // ---- render-env (doc 41 §13.2, task render-env): the projected shadow map (options 0 and 1 of the shadow setting)
  private shadowMapRef: ShadowMap | null = null;
  private readonly unavailableListeners = new Set<() => void>();
  // ---- render-tiers (task render-tiers, WP-REND-35): the frame-time event and the device advice
  private readonly recommender = new TierRecommender();
  private announced: TierRecommendation | null = null;
  private deviceAdvice: TierAdvice | null = null;
  /** A world was set and the recommender enters it with the time of the next frame (the frame clock is the loop's, not ours). */
  private enterPending = false;
  private lastFrameMs = 0;
  /** GL targets of option changes made while the context was lost; they run after the restore. */
  private deferredTargets: ApplyTargetName[] = [];
  // ---- render-env (doc 41 §19, task render-env): the 3-D destination arrow
  private questArrowRef: QuestArrow | null = null;
  private questArrowState: QuestArrowState | null = null;
  private instancerRef: MoverInstancer | null = null;
  private pickRef: PickSupport | null = null;
  private moverAssets: MoverAssets | null = null;
  private readonly highlight = new HighlightTwins();
  // the SFX runtime (WP-REND-18)
  private sfxRef: SfxSystem | null = null;
  private sfxGl: SfxRenderer | null = null;
  private sfxMeshesRef: SfxMeshes | null = null;
  private sfxEffectsRef: SfxEffects | null = null;
  // ---- render-audio-m7 (WP-REND-27): the boss effects
  private bossRef: BossFx | null = null;
  private balloonsRef: EventBalloons | null = null;
  /** The room papering (wall paper on the statics, carpet on the terrain) and the last request the game made (re-applied to a rebuilt world of the same room). */
  private readonly paperingRef: Papering = new Papering(() => {
    const w = this.worldSceneRef;
    if (!w) return null;
    return {
      setTextureOverride: (file, tex) => w.statics.setTextureOverride(file, tex),
      clearTextureOverrides: () => {
        w.statics.clearTextureOverrides();
      },
      forceTexture: (path) => {
        w.terrain.forceTexture(path);
      },
    };
  });
  private paperingReq: PaperingRequest | null = null;
  private itemsRef: GroundItems | null = null;
  private ctrlsRef: Ctrls | null = null;
  // ---- housing / guild house (ui-house-quiz)
  private deployRef: DeployGhost | null = null;
  private waterRef: WaterFx | null = null;
  /** The render view and the entity table of the last drawn frame (the 60 Hz steps of the water read them). */
  private lastView: RenderViewReaderLike | null = null;
  private lastEntities: EntityViewSource | null = null;
  private sfxTexturesRef: SfxTextures | null = null;
  private sfxProtosRef: SfxPrototypes | null = null;
  private sfxAssets: SfxAssets | null = null;
  private readonly sfxWorld = new FrameWorld();
  /** The game's answers for the skill effect classes (`setSkillHooks`). */
  private skillHooks: SkillFxHooks = {};
  private targets: TargetState | null = null;
  private gauges: GaugeState | null = null;

  constructor(private readonly config: WorldRendererOptions = {}) {
    const fx = new RendererFx(
      (id) => this.moversRef?.hitShake(id),
      () => this.sfxRef,
      () => this.sfxEffectsRef,
      () => this.itemsRef,
      () => this.ctrlsRef,
      () => this.bossRef,
      () => this.balloonsRef,
      () => this.paperingRef,
      (req) => {
        this.paperingReq = req;
      },
    );
    this.fx = config.fxWrap ? config.fxWrap(fx) : fx;
    this.textureLoader = config.textureLoader ?? NO_TEXTURES;
    // world matrices are computed where an object is placed (`ModelInstance.setTransform`), not by a traversal of
    // the whole graph in every frame
    this.scene.matrixAutoUpdate = false;
    this.scene.matrixWorldAutoUpdate = false;
    // ---- render-env (doc 41 §13.2): the shadow map pass (after the clear, before the sky); it does nothing without a map
    this.passes.register({
      name: 'shadowMap',
      enabled: true,
      render: (ctx) => {
        if (!oursReplacesHisShadow()) this.shadowMapRef?.render(ctx); // ours: his map is not drawn while ours replaces it
        oursShadowPass(ctx); // ours: our own shadow map right after his (ours/graphics/sunShadow.ts)
      },
    });
    this.passes.register(scenePass('opaque', 'opaque', true));
    this.passes.register(withOutlines(scenePass('blended', 'blended', true))); // ours: then our ink outlines (ours/graphics/outlines.ts)
    this.passes.register(scenePass('translucent', 'translucent', true));
    // pass 5 (mouse-over highlight) and pass 8 (blob shadows); empty layers cost no draw call
    this.passes.register(scenePass('highlight', 'highlight', false));
    this.passes.register(scenePass('blobShadows', 'shadow', false));
  }

  // ---- accessors ----------------------------------------------------------------------------------------

  get device(): RenderDevice {
    if (!this.deviceRef) throw new Error('WorldRenderer.init() has not run');
    return this.deviceRef;
  }

  get textures(): TextureCache {
    if (!this.texturesRef) throw new Error('WorldRenderer.init() has not run');
    return this.texturesRef;
  }

  get materials(): MaterialFactory {
    if (!this.materialsRef) throw new Error('WorldRenderer.init() has not run');
    return this.materialsRef;
  }

  get options(): RenderOptions {
    return this.optionsState;
  }

  get environment(): EnvLight {
    return this.envState;
  }

  get initialised(): boolean {
    return this.deviceRef !== null;
  }

  /** `dispose()` ran (the probe's `render` section skips a disposed renderer). */
  get isDisposed(): boolean {
    return this.disposed;
  }

  get clientFeatures(): ClientFeatureConfig | null {
    return this.features;
  }

  // ---- lifecycle ----------------------------------------------------------------------------------------

  /** Creates the device and the caches on `canvas`. Throws `RenderUnsupportedError` without WebGL2. */
  init(canvas: HTMLCanvasElement, opts: RenderOptions, feat: ClientFeatureConfig): Promise<void> {
    if (this.deviceRef) return Promise.reject(new Error('WorldRenderer.init() ran twice'));
    // ---- render-tiers: the renderer's own guard (the options store already normalises its section)
    this.optionsState = sanitizeRenderOptions(opts);
    this.features = feat;
    const device = new RenderDevice(canvas, {
      ...this.config,
      options: this.optionsState,
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    this.deviceRef = device;
    this.collector.stats.tier = this.optionsState.tier;
    this.recommender.setTier(this.optionsState.tier);
    const textures = new TextureCache({
      renderer: device.textureHost,
      caps: device.caps,
      loader: { load: (req) => this.textureLoader.load(req) },
      uploads: this.uploads,
      accounting: this.accounting,
      options: () =>
        textureOptions({
          fullMips: this.optionsState.fullMips,
          anisotropy: this.optionsState.anisotropy,
        }), // ours: our sharpness raises these (ours/graphics/filtering.ts)
      ...(this.config.onMissingTexture ? { onMissing: this.config.onMissingTexture } : {}),
      ...(this.config.checkErrors !== undefined ? { checkErrors: this.config.checkErrors } : {}),
    });
    this.texturesRef = textures;
    this.materialsRef = new MaterialFactory({
      white: () => textures.whiteTexture(),
      neutralReflect: () => textures.solidTexture([64, 64, 64, 255]),
    });
    this.materialsRef.setEnvironment(this.envState);
    // ---- render-env (doc 41 §13.2): the shadow map is created on first use; the target dies with the context
    this.shadowMapRef = new ShadowMap({
      device,
      scene: this.scene,
      env: this.materialsRef.env,
      accounting: this.accounting,
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    this.shadowMapRef.onUnavailable(() => {
      for (const fn of [...this.unavailableListeners]) fn();
    });
    const pool = new TerrainTexturePool({
      renderer: device.textureHost,
      caps: device.caps,
      loader: { load: (req) => this.textureLoader.load(req) },
      uploads: this.uploads,
      accounting: this.accounting,
      // ---- render-tiers: the live anisotropy and full-chain option
      options: () =>
        textureOptions({
          fullMips: this.optionsState.fullMips,
          anisotropy: this.optionsState.anisotropy,
        }), // ours: our sharpness raises these (ours/graphics/filtering.ts)
      ...(this.config.onMissingTexture ? { onMissing: this.config.onMissingTexture } : {}),
      ...(this.config.checkErrors !== undefined ? { checkErrors: this.config.checkErrors } : {}),
    });
    this.terrainPoolRef = pool;
    // ours: a change of our sharpness settings re-applies the texture options, as upstream's own anisotropy change does
    this.oursTextureOff = onTextureSettings(() => {
      this.texturesRef?.reapplyOptions();
      this.terrainPoolRef?.reapplyAnisotropy();
    });
    device.onContextLost(() => {
      this.shadowMapRef?.release();
      textures.onContextLost();
      pool.onContextLost();
      this.poseRef?.onContextLost();
      this.collector.stats.contextLost = device.contextLost;
    });
    device.onContextRestored(() => {
      textures.onContextRestored();
      this.models.onContextRestored();
      this.poseRef?.onContextRestored();
      pool.onContextRestored();
      this.worldSceneRef?.onContextRestored();
      this.collector.stats.contextRestored = device.contextRestored;
      // ---- render-tiers: the GL work of option changes made while the context was lost
      if (this.deferredTargets.length > 0) {
        const names = this.deferredTargets;
        this.deferredTargets = [];
        applyTargets(names, this.optionsState, this.renderApplyTargets());
      }
    });
    // ---- render-tiers: the device advice, once (the caps and the platform are known now)
    this.deviceAdvice = this.computeDeviceAdvice(device, canvas);
    this.rebuildWorld();
    device.resize(
      canvas.clientWidth || canvas.width || 1,
      canvas.clientHeight || canvas.height || 1,
    );
    return Promise.resolve();
  }

  /** Replaces the source of texture data (the asset manager becomes available, dev pages). */
  setTextureLoader(loader: TextureLoader): void {
    this.textureLoader = loader;
  }

  /** The canvas CSS size changed. */
  resize(cssWidth: number, cssHeight: number): void {
    this.device.resize(cssWidth, cssHeight);
  }

  /**
   * `RenderOptions` changed (options store). Sanitises, diffs against the options in force and applies ONLY what changed through
   * `applyRenderOptions` (`optionsApply.ts`): each target at most once, each in its own try/catch. An identical set does nothing. While
   * the context is lost the options are stored and the GL work waits for the restore. Everything else the consumers read per frame.
   */
  setOptions(raw: RenderOptions): void {
    const next = sanitizeRenderOptions(raw);
    const changed = diffRenderOptions(this.optionsState, next);
    if (changed.length === 0) return;
    this.optionsState = next;
    this.collector.stats.tier = next.tier;
    if (!this.deviceRef) return; // before `init`: `init` takes the options it is given
    const result = applyRenderOptions(changed, next, this.renderApplyTargets(), {
      glLost: this.deviceRef.isLost,
    });
    for (const name of result.deferred) {
      if (!this.deferredTargets.includes(name)) this.deferredTargets.push(name);
    }
  }

  /** The actions an option change needs (see `optionsApply.ts`); closures over the live objects, resolved at the call. */
  private renderApplyTargets(): RenderApplyTargets {
    return {
      tier: (n) => {
        this.recommender.setTier(n.tier);
      },
      particles: () => {
        this.sfxEffectsRef?.syncOptions();
      },
      device: (n) => {
        this.device.setOptions(n);
      },
      anisotropy: () => {
        this.texturesRef?.reapplyOptions();
        this.terrainPoolRef?.reapplyAnisotropy();
      },
      fullMips: () => {
        // resident textures are re-loaded; the terrain pool applies the chain to buckets allocated from now on
        this.texturesRef?.reapplyOptions();
      },
      failed: (target, error) => {
        this.config.onWorldLog?.(
          `the ${target} step of an option change failed: ${error instanceof Error ? error.message : String(error)}`,
        );
      },
    };
  }

  /**
   * The world to show (`null` leaves the world, Plan/41 section 22.5): drops everything of the previous world (land meshes,
   * static instances, handles) and, once the asset ports are known (`setWorldAssets`), starts the environment, the
   * terrain streaming and the static objects of the new one.
   */
  setWorld(w: WorldRenderDesc | null): void {
    this.world = w;
    // ---- render-tiers: a world starts the warm-up of the frame-time event (with the clock of its first frame); none pauses it
    this.enterPending = w !== null;
    if (w === null) this.recommender.enterWorld(null);
    // the sim of the old world is gone: every mover (and what the sim was told about it) starts over
    this.moversRef?.reset();
    // ---- render-env: the map of the old world is freed (a new world creates its own at first use)
    this.shadowMapRef?.release();
    this.highlight.clear();
    this.sfxRef?.clear();
    this.bossRef?.clear();
    this.sfxEffectsRef?.clear();
    this.itemsRef?.clear();
    this.ctrlsRef?.clear();
    this.balloonsRef?.clear();
    this.waterRef?.clear();
    this.rebuildWorld();
  }

  /** The asset ports of the world renderer (lands, models, the client registry); doc 40's manager, or a dev page. */
  setWorldAssets(assets: WorldAssets | null): void {
    this.worldAssets = assets;
    this.rebuildWorld();
  }

  private rebuildWorld(): void {
    this.worldSceneRef?.dispose();
    this.worldSceneRef = null;
    const w = this.world;
    const assets = this.worldAssets;
    const pool = this.terrainPoolRef;
    this.paperingRef.forget();
    if (!w || !assets || !pool || !this.deviceRef || !this.texturesRef || !this.materialsRef)
      return;
    this.worldSceneRef = new WorldScene({
      device: this.deviceRef,
      scene: this.scene,
      passes: this.passes,
      cameraRig: this.cameraRig,
      materials: this.materialsRef,
      textures: this.texturesRef,
      models: this.models,
      uploads: this.uploads,
      accounting: this.accounting,
      pool,
      assets,
      options: () => this.optionsState,
      desc: w,
      // rain splashes (`XI_GEN_RAINCIRCLE01`) go through the effect API, overlay composition included
      fx: () => this.fx,
      staticSfx: () => this.staticSfxSink,
      // the animated static objects are decor entries of the sim (WP-REND-23; the movers may attach after the world)
      decor: () => this.moverAssets?.decor,
      // ---- render-env: the option in force (2 while the shadow map cannot be created)
      shadowOption: () => this.effectiveShadowOption(),
      // ---- render-tiers: the residency trim says whether the referenced resources alone exceed the VRAM budget
      onVramOver: (over) => {
        this.collector.stats.vramOver = over;
        this.recommender.setVramOver(over, this.lastFrameMs);
        this.announceRecommendation();
      },
      ...(this.config.rand ? { rand: this.config.rand } : {}),
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    // the overrides of the old world died with it (`OutProcessing`); the same room again gets its paper back
    this.paperingRef.reapply(w.worldId, this.paperingReq);
  }

  /** The world part (terrain, statics, environment tracker), `null` until a world and its asset ports are set. */
  get worldScene(): WorldScene | null {
    return this.worldSceneRef;
  }

  /** The render side of the loading gate (Plan/40 9.8): terrain ring and own-land static models. */
  worldGate(): WorldGate | null {
    return this.worldSceneRef?.gate() ?? null;
  }

  /** The terrain texture pool (probe, tests). */
  get terrainPool(): TerrainTexturePool {
    if (!this.terrainPoolRef) throw new Error('WorldRenderer.init() has not run');
    return this.terrainPoolRef;
  }

  get currentWorld(): WorldRenderDesc | null {
    return this.world;
  }

  /** The light and fog of the current frame (WP-REND-07 computes it from the game clock). */
  setEnvironment(env: EnvLight): void {
    this.envState = env;
  }

  // ---- per frame ----------------------------------------------------------------------------------------

  /** Cosmetic 60 Hz steps executed this iteration (0..60, R4). */
  tick(steps: number): void {
    const n = Math.max(0, Math.trunc(steps));
    this.cosmeticSteps += n;
    if (n > 0) {
      this.worldSceneRef?.tick(n);
      this.moversRef?.tick(n);
      this.itemsRef?.tick(n);
      this.ctrlsRef?.tick(n);
      this.balloonsRef?.tick(n);
      this.waterRef?.tick(
        n,
        asWaterMovers(this.lastView),
        this.worldSceneRef?.terrain.field ?? null,
      );
      // the boss continue logic runs before the effects' own step (render-audio-m7)
      this.bossRef?.tick(n);
      this.sfxRef?.tick(n);
      this.sfxEffectsRef?.tick(n);
    }
  }

  get cosmeticStepCount(): number {
    return this.cosmeticSteps;
  }

  /** Runs the upload queue (the game loop calls its own queue; standalone pages call this). */
  runUploads(): void {
    this.uploads.runFrame();
    this.collector.stats.uploadBytes = this.uploads.last.bytes;
  }

  /**
   * Runs the upload queue until `p` settles (standalone pages and tests: the textures of a model resolve only when
   * their upload job ran). Rejects after `timeoutMs`.
   */
  async pump(p: Promise<unknown>, timeoutMs = 10000): Promise<void> {
    const flag = { done: false };
    const finish = (): void => {
      flag.done = true;
    };
    void p.then(finish, finish);
    const t0 = performance.now();
    while (!flag.done) {
      this.runUploads();
      await new Promise<void>((r) => setTimeout(r, 0));
      if (performance.now() - t0 > timeoutMs)
        throw new Error('timeout while waiting for GPU uploads');
    }
  }

  /** Draws one frame. */
  draw(frame: FrameInput): void {
    if (this.disposed) return;
    const device = this.device;
    if (device.isLost) {
      this.recommender.skipFrame(); // a lost context is not a frame time
      return;
    }
    const t0 = performance.now();
    // ---- render-tiers: the world was entered with the clock of this frame
    this.lastFrameMs = frame.nowMs;
    if (this.enterPending) {
      this.enterPending = false;
      this.recommender.enterWorld(frame.nowMs);
    }
    if (this.config.autoUploads === true) this.runUploads();
    this.cameraRig.update(frame.camera, device.aspect);
    // ---- render-env (doc 41 §13.2): decide the shadow map of this frame BEFORE the static objects compact (they pick the receivers by it)
    this.updateShadowMap(frame);
    // the world computes the light of the frame from the game clock (WP-REND-07); without a world the last
    // `setEnvironment` stays in force (dev pages)
    const worldEnv = this.worldSceneRef?.update(frame) ?? null;
    if (worldEnv) this.envState = worldEnv;
    this.materials.setEnvironment(this.envState);
    if (this.envState.night !== this.night) {
      this.night = this.envState.night;
      for (const i of this.instances) i.setNight(this.night);
    }
    this.updateMovers(frame);
    // ---- render-env (doc 41 §19): the destination arrow above the active mover (shown in Madrigal with a destination only)
    this.questArrowRef?.update(this.questArrowState, frame.activePos ?? null);
    this.lastView = frame.view;
    this.lastEntities = frame.entities;
    this.itemsRef?.update(frame.entities, frame.camera.pos, this.cameraRig.frustum);
    this.ctrlsRef?.update(frame.entities, frame.view, frame.camera.pos, this.cameraRig.frustum);
    this.balloonsRef?.update(frame.nowMs);
    this.updateSfx(frame);
    device.beginFrame(this.envState.fogColor);
    const ran = this.passes.run({
      device,
      camera: this.cameraRig,
      scene: this.scene,
      frame,
      env: this.envState,
      options: this.optionsState,
    });
    device.present();
    const s = this.collector;
    s.setDrawCalls({ ...ran.calls, ramp: 1 }, ran.triangles);
    s.stats.frames++;
    s.stats.vramMb = this.accounting.totalMb;
    s.stats.shaderPermutations = this.materials.permutations;
    s.stats.programs = device.renderer.info.programs?.length ?? 0;
    s.stats.textures = device.renderer.info.memory.textures;
    s.stats.missingTextures = this.textures.missing + (this.terrainPoolRef?.missing ?? 0);
    s.stats.landsResident = this.worldSceneRef?.terrain.landsResident ?? 0;
    s.stats.visibleMovers = this.moversRef?.stats.drawn ?? 0;
    s.stats.paletteMatrices = this.poseRef?.paletteMatrices ?? 0;
    s.stats.paletteBytes = this.poseRef?.paletteBytes ?? 0;
    s.stats.visibleStatics = this.worldSceneRef?.statics.visibleInstances ?? 0;
    s.stats.sfxInstances = this.sfxRef?.stats.instances ?? 0;
    s.stats.sfxQuads = this.sfxRef?.stats.quads ?? 0;
    s.stats.sfxDropped = this.sfxRef?.stats.dropped ?? 0;
    s.stats.gpuMs = device.gpuTimer?.last ?? null;
    const cpuMs = performance.now() - t0;
    s.recordCpuMs(cpuMs);
    // ---- render-tiers: `cpuDrawMs + gpuMs` when the GPU timer answers, else the interval between two draws (Plan/41 section 23.3)
    if (this.world !== null) {
      this.recommender.observeFrame(
        frame.nowMs,
        s.stats.gpuMs === null ? null : cpuMs + s.stats.gpuMs,
      );
      this.announceRecommendation();
    }
  }

  // ---- render-tiers (task render-tiers, WP-REND-35): the recommendations ---------------------------------------------------------

  /** The device advice (Plan/41 section 23.3): the tier this machine could manage, computed once after `init`. Never applied. */
  get deviceRecommendation(): TierAdvice | null {
    return this.deviceAdvice;
  }

  /** The frame-time / VRAM / overload recommendation once it fired (`null` before; it fires once per renderer). */
  get lastRecommendation(): TierRecommendation | null {
    return this.announced;
  }

  /** The world has been entered long enough for the frame-time event to count (15 s of the loop's clock); `nowMs` defaults to the last frame. */
  recommendWarm(nowMs: number = this.lastFrameMs): boolean {
    return this.recommender.warm(nowMs);
  }

  /** The loop's overload latch turned true after the warm-up (Plan/40 section 10.4): the same advice, once. */
  reportOverload(nowMs: number = this.lastFrameMs): void {
    this.recommender.reportOverload(nowMs);
    this.announceRecommendation();
  }

  /**
   * The `render.quality()` probe (render-tiers, WP-REND-35): the options in force, what each consumer applied (read back from the live
   * consumer, not recomputed from the options), one resident texture read back from its GL object and the recommendations. `null` before
   * `init`. The backing store of the overlay is `__flyffDebug.overlay.scale()` (the layer belongs to the overlay host).
   */
  qualityProbe(): Record<string, unknown> | null {
    const device = this.deviceRef;
    if (!device) return null;
    const scene = this.worldSceneRef;
    const sky = scene?.sky.probe() ?? null;
    const lut = device.rampTable();
    const map = this.shadowMapProbe();
    const sample = this.texturesRef?.probeSample() ?? null;
    const planned = this.texturesRef?.appliedOptions() ?? null;
    const movers = this.moversRef?.appliedOptions ?? null;
    const pool = this.terrainPoolRef?.info() ?? [];
    return {
      options: { ...this.optionsState },
      applied: {
        pixelRatio: device.pixelRatio,
        bufferWidth: device.bufferWidth,
        bufferHeight: device.bufferHeight,
        maxSamples: device.caps.maxSamples,
        msaaSamples: device.appliedSamples,
        anisotropy: planned?.anisotropy ?? null,
        fullMips: planned?.fullMips ?? null,
        maxAnisotropy: device.caps.maxAnisotropy,
        terrainRanges: scene?.terrain.appliedRanges ? [...scene.terrain.appliedRanges] : null,
        staticsKey: scene?.statics.appliedKey ?? null,
        moverDetail: movers?.objectDetail ?? null,
        poseLod: movers ? (movers.poseLod ? 'active' : 'inactive') : null,
        skyTextureQuality: sky
          ? {
              option: this.optionsState.textureQuality,
              // the sky and cloud textures the sky holds now (the `_low` variants at 1 and 2 are chosen by `SkyTextures.paths()`)
              names: Object.keys(sky.textures)
                .filter((k) => /skybox|cloud/i.test(k))
                .sort(),
            }
          : null,
        weatherParticles: sky?.weather.particles ?? null,
        particlesActive: this.sfxEffectsRef?.particles.enabled ?? null,
        sfx: this.sfxRef?.appliedOptions ?? null,
        shadow: map
          ? { requested: map.option, effective: map.effectiveOption, mapAvailable: map.available }
          : {
              requested: this.optionsState.shadow,
              effective: this.effectiveShadowOption(),
              mapAvailable: this.shadowMapAvailable(),
            },
        vramBudgetMb: scene?.budgetMb ?? null,
        ramp: { first: lut[0] ?? null, mid: lut[128] ?? null, last: lut[255] ?? null },
        terrainBuckets: pool.map((b) => ({
          key: b.key,
          levels: b.levels,
          anisotropy: b.anisotropy,
        })),
        heldPoses: this.poseRef?.heldCount ?? 0,
        heldDrawn: this.poseRef?.heldDrawn ?? 0,
      },
      textures: {
        sampleAnisotropy: sample?.anisotropy ?? null,
        sampleLevels: sample?.glLevels ?? sample?.levels ?? null,
        sampleFileLevels: sample?.fileLevels ?? null,
        sampleReloading: sample?.reloading ?? null,
        reloads: this.texturesRef?.reloads ?? 0,
      },
      recommendation: { device: this.deviceAdvice, live: this.announced },
    };
  }

  private announceRecommendation(): void {
    const r = this.recommender.result();
    if (r === null || this.announced !== null) return;
    this.announced = r;
    try {
      this.config.onTierRecommendation?.(r);
    } catch (error) {
      this.config.onWorldLog?.(`the tier recommendation handler failed: ${String(error)}`);
    }
  }

  private computeDeviceAdvice(device: RenderDevice, canvas: HTMLCanvasElement): TierAdvice {
    const nav = typeof navigator === 'object' ? (navigator as unknown as NavigatorLike) : undefined;
    const win = typeof window === 'object' ? window : undefined;
    // the canvas box when it is laid out, else the screen: the pixels the Medium tier would fill
    const laidOut = device.cssWidth >= 320 && device.cssHeight >= 240 && canvas.clientWidth > 0;
    const screen = laidOut
      ? { width: device.cssWidth, height: device.cssHeight }
      : win?.screen
        ? { width: win.screen.width, height: win.screen.height }
        : undefined;
    return recommendTier({
      renderer: device.caps.rendererString,
      vendor: device.caps.vendorString,
      software: device.caps.software,
      maxTextureSize: device.caps.maxTextureSize,
      platform: readPlatform(nav, screen, win?.devicePixelRatio),
    });
  }

  /** Routed `SimWorld` events (cosmetic kinds are handled by later WPs). */
  onEvent(): void {
    // the cosmetic kinds are handled by WP-REND-12/18/21/...
  }

  // ---- model convenience --------------------------------------------------------------------------------

  /**
   * Loads the sphere map of `XE_REFLECT` blocks (`model/texture/etc_reflect.tga`, served as PNG, ref/18 section 8.2)
   * and installs it in the material system; until it settled reflect blocks use a neutral map. Resolves with the
   * texture handle (kept for the life of the renderer), `failed` when the file does not exist.
   */
  async loadReflectMap(path = 'model/texture/etc_reflect.tga'): Promise<TextureHandle> {
    const h = this.textures.acquire(path, 'world');
    await this.pump(h.ready);
    if (h.state === 'ready') this.materials.setReflectTexture(h.texture);
    return h;
  }

  /**
   * A drawable instance of a resident model, added to the shared scene (or to `parent`: the root group of a mover
   * visual, a preview scene).
   */
  createInstance(
    model: ModelGeometry,
    options?: ModelInstanceOptions,
    parent: Object3D = this.scene,
  ): ModelInstance {
    const inst = new ModelInstance(
      model,
      { materials: this.materials, textures: this.textures },
      options,
    );
    inst.setNight(this.night);
    parent.add(inst.root);
    this.instances.add(inst);
    return inst;
  }

  removeInstance(inst: ModelInstance): void {
    this.instances.delete(inst);
    inst.dispose();
  }

  /** What the merged bodies of mover visuals need (`MoverVisual`'s `VisualHost.merge`). */
  get merge(): MergeHost {
    return { materials: this.materials, textures: this.textures, cache: this.mergedGeometry };
  }

  // ---- previews (WP-REND-06) ------------------------------------------------------------------------------

  /** Registers the preview renderer (built by the game boot / the preview fixture page) for `preview()` and the probe. */
  attachPreviews(p: PreviewRenderer | null): void {
    this.previewRenderer = p;
  }

  /** `renderer.preview()` of Plan/41 section 2.2. */
  preview(): PreviewRenderer {
    if (!this.previewRenderer) throw new Error('no PreviewRenderer is attached (attachPreviews)');
    return this.previewRenderer;
  }

  /** `__flyffDebug.render.previews`: `{ slot, preset, motion, nonEmptyPixels }[]`. */
  previewProbe(): readonly PreviewProbeRow[] {
    return this.previewRenderer?.probe() ?? [];
  }

  // ---- movers (WP-REND-12), blob shadows (13), picking (15) -----------------------------------------------

  /**
   * Gives the renderer what it needs to draw the world's movers (`null` detaches them). Without it `draw` renders terrain and
   * statics only. The `SimWorld` render view arrives with every `FrameInput.view`; the palette texture is created here, on the
   * renderer's GL context.
   */
  attachMovers(assets: MoverAssets | null): void {
    this.detachMovers();
    this.moverAssets = assets;
    if (!assets || !this.deviceRef || !this.texturesRef || !this.materialsRef) return;
    const device = this.deviceRef;
    const pose = SimPoseSource.followingView(device.textureHost);
    this.poseRef = pose;
    const instancer = new MoverInstancer({
      scene: this.scene,
      materials: this.materialsRef,
      palette: pose.palette,
    });
    this.instancerRef = instancer;
    const batcher = new MoverBatcher({
      host: this,
      parent: this.scene,
      pose,
      models: assets.models,
      registry: assets.registry,
      sim: assets.sim,
      instancer,
      ...(assets.rand ? { rand: assets.rand } : {}),
      ...(assets.onAppearanceChanged ? { onAppearanceChanged: assets.onAppearanceChanged } : {}),
      ...(assets.rides ? { rides: assets.rides } : {}),
      options: () => this.optionsState,
      shadowOption: () => this.effectiveShadowOption(),
      bindView: (view) => {
        const v = view as (RenderViewViews & { valid?: boolean }) | null;
        if (!v || v.valid === false) return false;
        pose.useView(v);
        return true;
      },
    });
    this.moversRef = batcher;
    // ---- render-audio-m7: the bones and ranks of the movers for the boss effects (`WorldQuery.bonePos`, `rankOf`)
    this.sfxWorld.bones = new BoneSource({
      read: (id, out) => pose.read(id, out),
      skeletonOf: (id) => batcher.visualOf(id)?.skeleton ?? null,
    });
    this.sfxWorld.rank = (id) => batcher.entry(id)?.rank;
    // ---- render-trails: the movers the batcher drew in the last frame (sword trails, enchants, auras and the colourful trails only touch these)
    this.sfxWorld.drawn = (id) => batcher.entry(id)?.drawn === true;
    this.sfxWorld.drawnPlayers = (fn) => {
      batcher.forEachDrawn((e) => {
        if (e.rec.visual?.kind === 'player') fn(e.id);
      });
    };
    this.shadowsRef = new BlobShadows({
      scene: this.scene,
      materials: this.materialsRef,
      textures: this.texturesRef,
      models: assets.models,
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    const pick = new PickSupport(
      this.cameraRig,
      () => ({ width: device.cssWidth, height: device.cssHeight }),
      () => batcher.frameNumber,
    );
    pick.register(new MoverPickSource({ batcher, pose }));
    this.pickRef = pick;
    // the ground items (WP-REND-22): models by item id, the drop bounce, the spin, the shine
    const items = new GroundItems({
      reflectOf: (id) => assets.registry.item(id)?.reflect ?? 0,
      modelOf: (id) => assets.registry.itemModel?.(id),
      models: assets.models,
      host: {
        createInstance: (model, options, parent) => this.createInstance(model, options, parent),
        removeInstance: (inst) => {
          if (inst instanceof ModelInstance) this.removeInstance(inst);
        },
      },
      ground: {
        rayCast: (o, d, t, m) => assets.rayCast?.(o, d, t, m),
        heightAt: (x, z) => this.worldSceneRef?.terrain.field.heightAt(x, z) ?? 0,
      },
      sfx: (xi, o) => {
        this.sfxRef?.create(xi, o);
      },
      objectDistant: () => this.optionsState.objectDistant,
      shadowOption: () => this.effectiveShadowOption(),
      ...(assets.rand ? { rnd: assets.rand } : {}),
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    this.itemsRef = items;
    pick.register(items.pickSource());
    // the controls (WP-REND-23): chests, doors, traps; the node animation comes from the decor area of the render view
    const ctrls = new Ctrls({
      modelOf: (id) => assets.registry.ctrlModel?.(id),
      sfxOf: (id) => assets.ctrlSfx?.(id),
      models: assets.models,
      host: {
        createInstance: (model, options, parent) => this.createInstance(model, options, parent),
        removeInstance: (inst) => {
          if (inst instanceof ModelInstance) this.removeInstance(inst);
        },
      },
      ...(assets.decor ? { decor: assets.decor } : {}),
      sfx: (xi, o) => {
        this.sfxRef?.create(xi, o);
      },
      objectDistant: () => this.optionsState.objectDistant,
      shadowOption: () => this.effectiveShadowOption(),
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    this.ctrlsRef = ctrls;
    pick.register(ctrls.pickSource());
    // ---- render-audio-m7 (WP-REND-27): the event balloons beside the players (the `OT_ITEM` model of the buff's item)
    this.balloonsRef = new EventBalloons({
      posOf: (id, out) => {
        const v = this.lastView as unknown as {
          valid?: boolean;
          posOf?: (id: number, out: number[]) => boolean;
        } | null;
        return v?.valid !== false && v?.posOf?.(id, out) === true;
      },
      isDrawn: (id) => batcher.entry(id)?.drawn === true,
      speedOf: (id) => this.skillHooks.speedOf?.(id),
      modelOf: (id) => assets.registry.itemModel?.(id),
      models: assets.models,
      host: {
        createInstance: (model, options, parent) => this.createInstance(model, options, parent),
        removeInstance: (inst) => {
          if (inst instanceof ModelInstance) this.removeInstance(inst);
        },
      },
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    // ---- housing / guild house (ui-house-quiz): the placement ghost (ONE model, not pickable, no shadow) and the geometry of its collision test
    this.deployRef = new DeployGhost({
      modelOf: (id) => assets.registry.ctrlModel?.(id),
      models: assets.models,
      host: {
        createInstance: (model, options, parent) => this.createInstance(model, options, parent),
        removeInstance: (inst) => {
          if (inst instanceof ModelInstance) this.removeInstance(inst);
        },
      },
      staticInstances: (file) => this.worldSceneRef?.statics.instancesOf(file) ?? [],
      ctrlBoxes: () => this.ctrlsRef?.worldBoxes() ?? [],
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    // ---- render-env (doc 41 §19, WP-REND-34): the 3-D destination arrow (`etc_arrow.o3d`, loaded on the first destination)
    this.questArrowRef = new QuestArrow({
      models: assets.models,
      host: {
        createInstance: (model, options, parent) => this.createInstance(model, options, parent),
        removeInstance: (inst) => {
          if (inst instanceof ModelInstance) this.removeInstance(inst);
        },
      },
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
  }

  private detachMovers(): void {
    this.sfxWorld.bones = null;
    this.sfxWorld.rank = null;
    this.sfxWorld.drawn = null;
    this.sfxWorld.drawnPlayers = null;
    this.highlight.clear();
    this.shadowsRef?.dispose();
    this.shadowsRef = null;
    this.moversRef?.dispose();
    this.moversRef = null;
    this.instancerRef?.dispose();
    this.instancerRef = null;
    this.poseRef?.dispose();
    this.poseRef = null;
    this.pickRef = null;
    this.itemsRef?.dispose();
    this.itemsRef = null;
    this.ctrlsRef?.dispose();
    this.ctrlsRef = null;
    this.balloonsRef?.dispose();
    this.balloonsRef = null;
    // ---- housing / guild house (ui-house-quiz)
    this.deployRef?.dispose();
    this.deployRef = null;
    // ---- render-env: the destination arrow
    this.questArrowRef?.dispose();
    this.questArrowRef = null;
    this.moverAssets?.dispose?.();
    this.moverAssets = null;
  }

  /** The mover batcher (probe, tests), `null` until `attachMovers`. */
  get movers(): MoverBatcher | null {
    return this.moversRef;
  }

  /** The ctrls (WP-REND-23: probe, tests), `null` until `attachMovers`. */
  get ctrls(): Ctrls | null {
    return this.ctrlsRef;
  }

  // ---- housing / guild house (ui-house-quiz)
  /** The placement ghost (`DeployRenderApi` of the game, WP-CFEAT-46), `null` until `attachMovers`. */
  get deploy(): DeployGhost | null {
    return this.deployRef;
  }

  /** The mover instancer (probe, tests; `enabled` switches the batching off), `null` until `attachMovers`. */
  get instancer(): MoverInstancer | null {
    return this.instancerRef;
  }

  /** The blob shadows (probe, tests), `null` until `attachMovers`. */
  get shadows(): BlobShadows | null {
    return this.shadowsRef;
  }

  /** Picking support (`visibleObjects`, `raycastPrecise`, `projectBounds`) for sources that register (ground items, ctrls). */
  get pick(): PickSupport | null {
    return this.pickRef;
  }

  /** The sky, weather and lens flare state of the last frame (`__flyffDebug.render.sky`), `null` between worlds. */
  skyProbe(): SkyProbe | null {
    return this.worldSceneRef?.sky.probe() ?? null;
  }

  // ---- render-env (doc 41 §8.6, task render-env)
  /** The `render.env()` probe: `{ lightCase, continent, phase, t, grow, locked, savedWeather, from, ... }`, `null` between worlds. */
  envProbe(): Record<string, unknown> | null {
    return this.worldSceneRef?.envProbe() ?? null;
  }

  // ---- render-env (doc 41 §13.2, task render-env): the projected shadow map
  /** The shadow option in force: the stored one, 2 (blob shadows) while the shadow map cannot be created. */
  effectiveShadowOption(): 0 | 1 | 2 {
    return this.shadowMapRef
      ? this.shadowMapRef.effectiveOption(this.optionsState.shadow)
      : this.optionsState.shadow;
  }

  /** The shadow map (probe, tests; `setReceiving(false)` keeps the pass but switches every receiver off), `null` before `init`. */
  get shadowMap(): ShadowMap | null {
    return this.shadowMapRef;
  }

  /** `false` once the shadow map could not be created (options 0 and 1 then draw blob shadows; the stored option is untouched). */
  shadowMapAvailable(): boolean {
    return this.shadowMapRef?.available ?? true;
  }

  /** Tells `fn` once when the shadow map turns unavailable; returns the unsubscribe function (before `init` it is a no-op subscription). */
  onShadowMapUnavailable(fn: () => void): () => void {
    this.unavailableListeners.add(fn);
    return () => this.unavailableListeners.delete(fn);
  }

  /** The `render.shadowMap()` probe, `null` before `init`. */
  shadowMapProbe(): ShadowMapProbe | null {
    const sm = this.shadowMapRef;
    if (!sm) return null;
    return sm.probe(
      this.worldSceneRef?.statics.shadowReceivers ?? 0,
      this.worldSceneRef?.terrain.drawnLands ?? 0,
    );
  }

  /** Decides the shadow map of a frame and tells the static objects whether they receive (`shadows/ShadowMap.ts`). */
  private updateShadowMap(frame: FrameInput): void {
    const sm = this.shadowMapRef;
    if (!sm) return;
    const worldId = this.world?.worldId ?? 0;
    const player = frame.activePos ?? null;
    sm.update({ option: this.optionsState.shadow, worldId, eye: frame.camera.pos, player });
    // the terrain receives in every world with a map; the objects not in a guild house (`IsWorldGuildHouse`)
    this.worldSceneRef?.statics.setShadowReceiving(
      sm.isRunning && sm.isReceiving && !isGuildHouseWorld(worldId) && !oursReplacesHisShadow(), // ours: no receivers of his map while ours replaces it
    );
  }

  /** The loading gate of the own mover (Plan/40 9.8): `true` while no movers are attached (nothing to wait for). */
  ownModelReady(id: number): boolean {
    return this.moversRef ? this.moversRef.ownModelReady(id) : true;
  }

  /** The `render.ctrls` probe: the stats and one row per ctrl (load state, drawn, pick box), plus the proxies the pick support sees. */
  ctrlsProbe(): Record<string, unknown> | null {
    const c = this.ctrlsRef;
    if (!c) return null;
    const proxies = this.pickRef?.visibleObjects().filter((p) => p.kind === 'ctrl').length ?? 0;
    return { ...c.probe(), proxies };
  }

  /**
   * The `render.statics` probe (BFIX1 integration): the statics counters of the last frame, the groups whose instanced draw is
   * capped below its instance count (`[]` is the pass condition of #015/#018), the bounding-sphere facts, and the animated
   * (decor) objects with the LOD they show (#022: all `0`). `null` between worlds.
   */
  staticsProbe(): Record<string, unknown> | null {
    const st = this.worldSceneRef?.statics;
    if (!st) return null;
    const animated = st.instanceProbe().filter((e) => e.animated);
    return {
      ...st.stats(),
      instanceLimitViolations: st.instanceLimitViolations(),
      spheres: st.sphereProbe(),
      animated: {
        instances: animated.length,
        drawn: animated.filter((e) => e.drawn).length,
        lods: [...new Set(animated.map((e) => e.lod))].sort((a, b) => a - b),
      },
    };
  }

  /** The `render.movers` probe rows. */
  moversProbe(): Record<string, unknown> | null {
    const m = this.moversRef;
    if (!m) return null;
    return {
      ...m.probe(),
      instancing: this.instancerRef ? { ...this.instancerRef.stats } : null,
      // the instanced groups (mover batches, blob shadows) whose draw is capped below their instance count: `[]` is the pass condition
      instanceLimitViolations: [
        ...(this.instancerRef?.instanceLimitViolations() ?? []),
        ...(this.shadowsRef?.instanceLimitViolations() ?? []),
      ],
      shadows: this.shadowsRef?.count ?? 0,
      shadowSkips: this.shadowsRef ? { ...this.shadowsRef.skipped } : null,
      proxies: this.pickRef?.visibleObjects().length ?? 0,
      highlight: this.highlight.count,
    };
  }

  /** Mover visuals, shadows and the highlight of this frame (called by `draw` before the passes). */
  private updateMovers(frame: FrameInput): void {
    const movers = this.moversRef;
    if (!movers) return;
    movers.update(frame, this.cameraRig.frustum);
    const shadows = this.shadowsRef;
    if (shadows) {
      // ---- render-env: the blob shadows are on while the EFFECTIVE option is 2 (the map unavailable falls back to them)
      shadows.enabled = this.effectiveShadowOption() === 2;
      shadows.update(movers.drawn, this.worldSceneRef?.terrain.field ?? null);
    }
    // pass 5: the highlighted mover (never a TRANSPARENT_MODE one) gets its additive twins
    const hi = movers.highlighted;
    const e = hi !== 0 ? movers.entry(hi) : undefined;
    this.highlight.set(e?.drawn && e.decorated ? e.visual : null);
    this.highlight.sync();
  }

  // ---- the SFX runtime (WP-REND-18) --------------------------------------------------------------------------------

  /**
   * Gives the renderer what it needs to draw effects (`null` detaches them): the `.sfx` source, the `sfx-table` rows. The effect
   * requests of `renderer.fx` made before this call are dropped (cosmetic); the pass 12 draws them from then on.
   */
  attachSfx(assets: SfxAssets | null): void {
    this.detachSfx();
    this.sfxAssets = assets;
    if (!assets || !this.deviceRef || !this.texturesRef) return;
    const textures = new SfxTextures(this.texturesRef);
    const scene = new Scene();
    const meshes = assets.models
      ? new SfxMeshes({
          models: assets.models,
          parent: scene,
          host: {
            createInstance: (model, options, parent) => this.createInstance(model, options, parent),
            removeInstance: (inst) => {
              if (inst instanceof ModelInstance) this.removeInstance(inst);
            },
          },
          ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
        })
      : null;
    const gl = new SfxRenderer({
      textureOf: (id) => textures.textureOf(id),
      scene,
      ...(meshes ? { meshes } : {}),
    });
    const protos = new SfxPrototypes(assets.source, this.config.onWorldLog);
    const system = new SfxSystem({
      prototypes: protos,
      textures,
      catalog: assets.catalog,
      renderer: gl,
      ...(meshes ? { meshes } : {}),
      options: () => this.optionsState,
      // the laser and the fire breath of the bosses, once per frame behind the instances (render-audio-m7)
      extras: {
        draw: (list, frame, tex) => {
          this.bossRef?.draw(list, frame, tex);
        },
      },
      // the specs seed the generator through `rand`: the CRT generator itself (RANDF <= 0.6553, KEEP) stays
      ...(this.config.rand
        ? { randf: seededRandf(Math.floor(this.config.rand() * 0x1_0000_0000)) }
        : {}),
      ...(this.config.onWorldLog ? { log: this.config.onWorldLog } : {}),
    });
    this.sfxTexturesRef = textures;
    this.sfxProtosRef = protos;
    this.sfxGl = gl;
    this.sfxMeshesRef = meshes;
    this.sfxRef = system;
    this.passes.register(gl.pass());
    system.hooks = this.skillHooks;
    this.sfxWorld.height = (x, z) => this.worldSceneRef?.terrain.field.heightAt(x, z);
    this.bossRef = new BossFx({
      create: (xi, o) => system.create(xi, o),
      remove: (h) => {
        system.remove(h);
      },
      instanceOf: (h) => system.instanceOf(h),
      world: () => this.sfxWorld,
      propOf: (id) => (this.lastEntities?.get(id) as { propId?: number } | undefined)?.propId,
      hooks: () => this.skillHooks,
      better: () => this.features?.features.better_clockwork_alpha ?? true,
      ...(this.config.onWorldLog ? { warn: this.config.onWorldLog } : {}),
    });
    const effects = new SfxEffects({
      sys: system,
      textures: this.texturesRef,
      world: () => this.sfxWorld,
      sfxRenderOff: () => this.optionsState.sfxRenderOff,
      created: (xi, pos) => this.skillHooks.sfxCreated?.(xi, pos),
      yoyoHooks: () => this.yoyoHooks(),
      hotAirPainTick: () => this.skillHooks.hotAirPainTick?.bind(this.skillHooks),
      ...(this.config.rand ? { rnd: this.config.rand } : {}),
      // ---- render-tiers (WP-REND-35): texture quality 2 switches the point-sprite particles off (the ribbons stay)
      particlesEnabled: () => this.optionsState.textureQuality !== 2,
      // ---- render-trails (WP-REND-31/32/33)
      sfxLevel: () => this.optionsState.sfxLevel,
      trails: () => assets.trails?.() ?? true,
      weaponPart: (id, slot) => this.moversRef?.visualOf(id)?.weaponPart(slot) ?? null,
      forcePath: (id, grip, hitSlow, force) => assets.forcePath?.(id, grip, hitSlow, force),
      itemProp: (itemId) => assets.itemProp?.(itemId),
      enchant: () => assets.enchant?.(),
      ...(assets.models
        ? {
            ghosts: {
              models: assets.models,
              host: {
                createInstance: (model, options, parent) =>
                  this.createInstance(model, options, parent),
                removeInstance: (inst) => {
                  if (inst instanceof ModelInstance) this.removeInstance(inst);
                },
              },
            },
          }
        : {}),
    });
    this.sfxEffectsRef = effects;
    this.waterRef = new WaterFx({
      sfx: (xi, o) => {
        system.create(xi, o);
      },
      modeOf: (id) => {
        const rec = this.lastEntities?.get(id) as { visual?: { mode?: number } } | undefined;
        return rec?.visual?.mode ?? 0;
      },
    });
    effects.preload();
    // the first spark of a fight, a level-up or a click on the ground should not wait for a download
    system.preload(COMMON_SFX);
    for (const p of effects.passes()) this.passes.register(p);
    // static `MODELTYPE_SFX` objects of the lands that are already resident would be missed: the world is attached first in
    // the game, so they arrive through the sink below
  }

  private detachSfx(): void {
    if (this.sfxGl) this.passes.unregister('sfx');
    this.waterRef = null;
    if (this.sfxEffectsRef) {
      this.passes.unregister('ribbons');
      this.passes.unregister('particles');
      this.passes.unregister('partsFx');
    }
    this.sfxEffectsRef?.dispose();
    this.sfxEffectsRef = null;
    this.bossRef?.clear();
    this.bossRef = null;
    this.sfxRef?.dispose();
    this.sfxMeshesRef?.dispose();
    this.sfxGl?.dispose();
    this.sfxTexturesRef?.dispose();
    this.sfxProtosRef?.clear();
    this.sfxAssets?.dispose?.();
    this.sfxRef = null;
    this.sfxGl = null;
    this.sfxMeshesRef = null;
    this.sfxTexturesRef = null;
    this.sfxProtosRef = null;
    this.sfxAssets = null;
  }

  /**
   * The game's answers for the skill effect classes (party skill effects, duel state, the Hot Air audio cue; WP-REND-24). May be
   * called before or after `attachSfx`.
   */
  setSkillHooks(hooks: SkillFxHooks): void {
    this.skillHooks = hooks;
    if (this.sfxRef) this.sfxRef.hooks = hooks;
  }

  /** The weapon element of a mover's hand (the yo-yo flights hide it and copy its model: `__YOYO_MODEL_FIX`). */
  private weaponElement(src: number, hand: 0 | 1): PartElement | undefined {
    const plan = this.moversRef?.visualOf(src)?.currentPlan;
    const slot = hand === 0 ? PARTS_RWEAPON : PARTS_LWEAPON;
    return plan?.elements.find((e) => e.slot === slot);
  }

  /** What the yo-yo flights ask of the renderer (the weapon model, hiding the real yo-yo); public for the tests of `features.yoyo_model_fix`. */
  yoyoHooks(): YoyoHooks {
    return {
      // `features.yoyo_model_fix` (D-024): off = the flying yo-yo keeps the mesh of its own effect
      weaponModel: (src, hand) =>
        yoyoFlightModel(
          this.features?.features.yoyo_model_fix ?? true,
          this.weaponElement(src, hand)?.file,
        ),
      hideWeapon: (src, hand, hidden) => {
        const el = this.weaponElement(src, hand);
        if (el) el.hidden = hidden;
      },
    };
  }

  /** The SFX runtime (probe, tests, the combat and projectile hooks), `null` until `attachSfx`. */
  get sfx(): SfxSystem | null {
    return this.sfxRef;
  }

  /** The static-effect consumer of the lands (`MODELTYPE_SFX` placements). */
  private get staticSfxSink(): StaticSfxSink | undefined {
    const sys = this.sfxRef;
    if (!sys) return undefined;
    return {
      landReady: (key, placements, registry) => {
        sys.addStaticLand(
          key,
          placements.flatMap((p) => {
            const info = registry.objectModel(p.index);
            if (!info?.file) return [];
            return [
              {
                file: info.file,
                distant: info.distant,
                renderFlag: info.renderFlag,
                pos: p.pos,
                angle: p.angle,
                scale: p.scale,
              },
            ];
          }),
        );
      },
      landEvicted: (key) => {
        sys.removeStaticLand(key);
      },
    };
  }

  private updateSfx(frame: FrameInput): void {
    const sys = this.sfxRef;
    if (!sys) return;
    const rig = this.cameraRig;
    // ---- render-trails: the frame world is set BEFORE the effects update (they read the drawn movers, the equipment and the matrices of this frame through it);
    // `set` only stores references, `sys.update` receives the same object
    const world = this.sfxWorld.set(frame);
    const cam = frame.camera;
    const fwd: [number, number, number] = [
      cam.lookAt[0] - cam.pos[0],
      cam.lookAt[1] - cam.pos[1],
      cam.lookAt[2] - cam.pos[2],
    ];
    const fl = Math.hypot(fwd[0], fwd[1], fwd[2]) || 1;
    this.sfxEffectsRef?.update({
      view: asProjectileView(frame.view),
      cameraPos: frame.camera.pos,
      pointScale: 2 / rig.camera.projectionMatrix.elements[5],
      viewportHeight: this.device.bufferHeight,
      cameraForward: [fwd[0] / fl, fwd[1] / fl, fwd[2] / fl],
    });
    sys.update({
      cameraPos: frame.camera.pos,
      frustum: rig.frustum,
      invViewRot: rig.invViewRotLH,
      world,
    });
  }

  /** The `render.partsFx()` probe (render-trails): sword trails, ghosts, enchants, set-item auras, colourful trails; `null` until `attachSfx`. */
  partsFxProbe(): Record<string, unknown> | null {
    const e = this.sfxEffectsRef;
    return e ? { ...e.partsProbe() } : null;
  }

  /** The `render.balloons()` probe (render-audio-m7): one row per event balloon (player, item, position, bob, load state, drawn); `null` until `attachMovers`. */
  balloonsProbe(): Record<string, unknown> | null {
    const b = this.balloonsRef;
    return b ? { count: b.count, created: b.created, rows: b.probe() } : null;
  }

  /**
   * The `render.ghost()` probe (render-audio-m7, WP-REND-27): the draw state of the placement ghost - `{ctrlId, loaded, visible, blend, red, pos, angle}`, `blend` 80 free and 110 while it collides,
   * `red` = the `red.tga` alternates are on (exactly when the collision flag is set); `null` without a ghost.
   */
  ghostProbe(): Record<string, unknown> | null {
    const g = this.deployRef?.probe() ?? null;
    if (!g) return null;
    return { ...g, blend: g.collide ? GHOST_BLEND_RED : GHOST_BLEND, red: g.collide };
  }

  /** The `render.papering()` probe (render-audio-m7): the wall and floor of the current room and how many wall groups were rebound. */
  paperingProbe(): Record<string, unknown> {
    const t = this.worldSceneRef?.terrain.forcedPath ?? null;
    return { ...this.paperingRef.probe(), terrainForced: t };
  }

  /** The `render.boss()` probe (render-audio-m7): charges, laser ticks, sparks, breath particles, missing poses; `null` until `attachSfx`. */
  bossProbe(): Record<string, unknown> | null {
    return this.bossRef ? { ...this.bossRef.probe() } : null;
  }

  /** The `render.sfx` probe rows. */
  sfxProbe(): Record<string, unknown> | null {
    const s = this.sfxRef;
    if (!s) return null;
    return {
      ...s.stats,
      textures: this.sfxTexturesRef?.count ?? 0,
      texturesFailed: this.sfxTexturesRef?.failed ?? 0,
      texturesLoading: this.sfxTexturesRef?.loading ?? 0,
      prototypes: this.sfxProtosRef?.size ?? 0,
      failures: this.sfxProtosRef ? [...this.sfxProtosRef.failures.keys()].slice(0, 20) : [],
      glSlots: this.sfxGl?.slots ?? null,
      meshes: this.sfxMeshesRef?.stats ?? null,
      meshesLoading: this.sfxMeshesRef?.stats.loading ?? 0,
      effects: this.sfxEffectsRef?.probe() ?? null,
    };
  }

  visibleObjects(): readonly PickProxy[] {
    return this.pickRef?.visibleObjects() ?? [];
  }
  raycastPrecise(id: ObjId, ray: Ray3): number | null {
    return this.pickRef?.raycastPrecise(id, ray) ?? null;
  }
  projectBounds(id: ObjId): ScreenRect | null {
    return this.pickRef?.projectBounds(id) ?? null;
  }
  setHighlight(id: ObjId): void {
    this.moversRef?.setHighlight(id);
  }

  // ---- stubs of later work packages ---------------------------------------------------------------------

  /** The brackets of the next frame (WP-REND-20; drawn by the overlay layer, which reads {@link targetState}). */
  setTargets(t: TargetState): void {
    this.targets = t;
  }
  /** The own player's world gauges (the charge gauge of a bow or wand); drawn by the overlay layer ({@link gaugeState}). */
  setGauges(g: GaugeState): void {
    this.gauges = g;
  }
  // ---- render-env (doc 41 §19, task render-env)
  /**
   * The destination of the 3-D arrow for the next frames (`navigatorOf( ctx ).destination` and the world id; `null` = none): the arrow stands above
   * the active mover in Madrigal, pointing at it. Set every frame by the render host.
   */
  setQuestArrow(state: QuestArrowState | null): void {
    this.questArrowState = state;
  }

  /** The label of the arrow of the last frame and the model-head point (LH) it hangs on; `null` when the arrow is hidden or has no label. */
  questArrowLabel(): QuestArrowLabel | null {
    return this.questArrowRef?.label() ?? null;
  }

  /** The 3-D destination arrow (probe, tests), `null` until `attachMovers`. */
  get questArrow(): QuestArrow | null {
    return this.questArrowRef;
  }

  /** The brackets last set (`null` before the first `setTargets`). */
  get targetState(): TargetState | null {
    return this.targets;
  }
  get gaugeState(): GaugeState | null {
    return this.gauges;
  }

  /** A copy of the current stats (also at `window.__flyffDebug.render`). */
  stats(): RenderStats {
    return this.collector.snapshot();
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.oursTextureOff?.(); // ours: Phase 4b sharpness
    this.detachSfx();
    this.detachMovers();
    this.worldSceneRef?.dispose();
    this.worldSceneRef = null;
    this.shadowMapRef?.dispose();
    this.shadowMapRef = null;
    this.unavailableListeners.clear();
    for (const i of [...this.instances]) this.removeInstance(i);
    this.models.dispose();
    this.mergedGeometry.dispose();
    this.terrainPoolRef?.dispose();
    this.texturesRef?.dispose();
    this.deviceRef?.dispose();
  }
}

/** What the loop adapter needs besides the frame itself (doc 40 section 10.2 step 10). */
export interface RenderPortSources {
  /** The game clock sample of this frame (doc 40 `environment.sample()`). */
  gameClock(): GameClockSample;
  /** The entity table (`ObjId` to record), `null` before it exists. */
  entities(): EntityViewSource | null;
}

/**
 * The loop-facing port of `game/ports.ts` over a renderer: `tick(due)` forwards the cosmetic steps, `draw` maps the
 * loop's `RenderFrame` (opaque `view` and `camera`) to the renderer's `FrameInput`.
 */
export function toRenderApi(renderer: WorldRendererApi, sources: RenderPortSources): RenderApi {
  return {
    tick: (due) => {
      renderer.tick(due);
    },
    draw: (frame) => {
      renderer.draw({
        view: frame.view as RenderViewReaderLike | null,
        camera: frame.camera as CameraState,
        gameClock: sources.gameClock(),
        nowMs: frame.nowMs,
        entities: sources.entities(),
      });
    },
  };
}

/** The renderers whose stats a probe's `render` section answers (the latest live one first in line, see `installRenderProbe`). */
const probeRenderers = new WeakMap<object, WorldRenderer[]>();
/** Renderers that only host previews (the core windows' paper doll and portrait in the world): listed in `previews` only. */
const probePreviewHosts = new WeakMap<object, WorldRenderer[]>();

/**
 * Lists the previews of `renderer` in `render.previews` WITHOUT making it the renderer the stats read (the preview service of
 * the in-game windows runs a second renderer beside the world renderer; WP-CFEAT-11).
 */
export function addPreviewProbeRenderer(probe: FlyffDebugProbe, renderer: WorldRenderer): void {
  const list = probePreviewHosts.get(probe) ?? [];
  if (!list.includes(renderer)) list.push(renderer);
  probePreviewHosts.set(probe, list);
}

/**
 * Attaches the `render` section of the debug probe (`window.__flyffDebug.render`, Plan/41 section 24): every
 * `RenderStats` field as a getter plus `stats()` (a full copy); the section itself is callable, `render()` returns the five
 * counters of `ProbeRenderCounters` (Plan/60 13.2, WP-REND-17). The game has two renderers over its life - the preview
 * renderer of the title screens and the world renderer - and ONE section: a later call with ANOTHER renderer of the same
 * probe retargets the stats to the newest renderer that is not disposed, and `previews` lists the previews of all of them.
 * The same renderer twice is an error (the section name is unique).
 */
export function installRenderProbe(probe: FlyffDebugProbe, renderer: WorldRenderer): void {
  const known = probeRenderers.get(probe);
  if (known) {
    if (known.includes(renderer)) throw new Error('probe section "render" already exists');
    known.push(renderer);
    return;
  }
  const renderers: WorldRenderer[] = [renderer];
  probeRenderers.set(probe, renderers);
  const current = (): WorldRenderer => {
    for (let i = renderers.length - 1; i >= 0; i--) {
      const r = renderers[i];
      if (r && !r.isDisposed) return r;
    }
    return renderers[renderers.length - 1] ?? renderer;
  };
  // the section is CALLABLE: `render()` answers the five counters of the last frame; the properties below stay on the function
  // object (no `RenderStats` key is `name` or `length`)
  const section = Object.assign((): ProbeRenderCounters => renderCounters(current().stats()), {
    stats: () => current().stats(),
    options: () => ({ ...current().options }),
    caps: () => (current().initialised ? { ...current().device.caps } : null),
  });
  for (const key of Object.keys(renderer.stats())) {
    Object.defineProperty(section, key, {
      enumerable: true,
      get: () => (current().stats() as unknown as Record<string, unknown>)[key],
    });
  }
  // `render.movers`: the mover batcher of the newest renderer (entities, visuals, drawn, SET_VISIBLE counts, one row per mover)
  Object.defineProperty(section, 'movers', {
    enumerable: true,
    get: () => current().moversProbe(),
  });
  // `render.statics`: the static objects of the world (counters, instance-limit violations, spheres, animated LODs)
  Object.defineProperty(section, 'statics', {
    enumerable: true,
    get: () => current().staticsProbe(),
  });
  // `render.ctrls`: the ctrls of the world (load state, drawn flag, pick box, pick proxies)
  Object.defineProperty(section, 'ctrls', {
    enumerable: true,
    get: () => current().ctrlsProbe(),
  });
  // `render.sfx`: the effect runtime (instances, drawn, quads, runs, rejected requests, textures, prototypes)
  Object.defineProperty(section, 'sfx', {
    enumerable: true,
    get: () => current().sfxProbe(),
  });
  // `render.ghost`: the placement ghost (ui-house-quiz's, verified by render-audio-m7); callable: `render.ghost()`
  Object.defineProperty(section, 'ghost', {
    enumerable: true,
    get: () => () => current().ghostProbe(),
  });
  // `render.papering`: the wall paper and carpet of the room (render-audio-m7, WP-REND-27); callable: `render.papering()`
  Object.defineProperty(section, 'papering', {
    enumerable: true,
    get: () => () => current().paperingProbe(),
  });
  // `render.balloons`: the event balloons beside the players (render-audio-m7, WP-REND-27); callable: `render.balloons()`
  Object.defineProperty(section, 'balloons', {
    enumerable: true,
    get: () => () => current().balloonsProbe(),
  });
  // `render.boss`: the boss effects (render-audio-m7, WP-REND-27); callable: `render.boss()`
  Object.defineProperty(section, 'boss', {
    enumerable: true,
    get: () => () => current().bossProbe(),
  });
  // `render.partsFx`: the sword trails, ghosts, enchants, set-item auras and colourful trails (render-trails, WP-REND-31/32/33); callable: `render.partsFx()`
  Object.defineProperty(section, 'partsFx', {
    enumerable: true,
    get: () => () => current().partsFxProbe(),
  });
  // `render.sky`: the layers, the sun / moon, the flare and the weather of the last frame (WP-REND-28/29)
  Object.defineProperty(section, 'sky', {
    enumerable: true,
    get: () => current().skyProbe(),
  });
  // ---- render-env (doc 41 §8.6, task render-env)
  // `render.env`: the light case and the continent state machine of the last frame; callable: `render.env()`
  Object.defineProperty(section, 'env', {
    enumerable: true,
    get: () => () => current().envProbe(),
  });
  // `render.shadowMap`: the projected shadow map (render-env, WP-REND-30); callable: `render.shadowMap()`
  Object.defineProperty(section, 'shadowMap', {
    enumerable: true,
    get: () => () => current().shadowMapProbe(),
  });
  // ---- render-tiers (task render-tiers, WP-REND-35)
  // `render.quality`: the options in force, what each consumer applied, a resident texture read back, the recommendations; callable: `render.quality()`
  Object.defineProperty(section, 'quality', {
    enumerable: true,
    get: () => () => current().qualityProbe(),
  });
  // `render.previews[i].nonEmptyPixels` (Plan/41 section 21.3)
  Object.defineProperty(section, 'previews', {
    enumerable: true,
    get: () =>
      [...renderers, ...(probePreviewHosts.get(probe) ?? [])]
        .filter((r) => !r.isDisposed)
        .flatMap((r) => r.previewProbe()),
  });
  probe.extend('render', section);
}
