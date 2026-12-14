// The cosmetic world around the SFX runtime (Plan/41 section 18.1, 18.2, WP-REND-21): the ribbons, the point-sprite particles, the
// melee sparks and the projectile visuals, with their draw passes 10 (ribbons) and 7 (particles). `WorldRenderer.attachSfx` builds one
// per renderer next to the `SfxSystem`; `tick(n)` runs the 60 Hz steps, `update` places the projectile visuals and fills the buffers.

import type { Texture } from 'three';
import { Prio } from '../../workers/priority';
import type { TextureHandle } from '../gl/textures';
import type { RenderPass } from '../passes';
import {
  MeleeSparks,
  ParticleMng,
  ParticleRenderer,
  particleSpec,
  type SparkWorld,
} from './ParticleMng';
import {
  ARROW_RIBBON_TEXTURE,
  ProjectileVisuals,
  type ProjectileView,
  type ProjectileWorld,
  type ProjectileStats,
} from './Projectiles';
import { HotAirVisuals, type HotAirStats, type HotAirWorld } from './hotAir';
import type { SfxSystem } from './SfxSystem';
import { TailMng, TailRenderer } from './Tails';
import { YoyoFlights, type YoyoHooks, type YoyoStats, type YoyoWorld } from './yoyo';
// ---- render-trails (task render-trails, WP-REND-31/32/33)
import { Matrix4 } from 'three';
import { IK3_YOYO } from '../../gen/defs/itemkind';
import { ColorTrails, type TrailWorld } from './ColorTrails';
import { registerPartsFx } from '../../ours/agent/sfx'; // ours: effect light
import {
  EnchantMng,
  holderKind3,
  tablesOf,
  type EnchantDeps,
  type EnchantStats,
  type EnchantTables,
} from './Enchant';
import { GhostRenderer, type GhostRendererDeps } from './ghosts';
import { PartsFx, type PartsFxStats } from './PartsFx';
import { SetItemAuras, type SetItemAuraStats } from './SetItemAura';
import { SwordForceMng, type SwordForceDeps } from './SwordForce';
import type { PartsWorld } from './worldQuery';

/** What the effects need of the texture cache. */
export interface EffectTextures {
  acquire(path: string, preset: 'world', options: { prio: Prio }): TextureHandle;
}

/** What the effects ask of the world of the frame (the sparks, the projectiles, the yo-yo, Hot Air and, since render-trails, the parts effects). */
export type EffectsWorld = SparkWorld &
  ProjectileWorld &
  YoyoWorld &
  HotAirWorld &
  PartsWorld &
  TrailWorld;

export interface EffectsDeps {
  readonly sys: SfxSystem;
  readonly textures: EffectTextures;
  /** The world of the frame (positions, the own character, the hands). */
  readonly world: () => EffectsWorld;
  /** The game's answers for the yo-yo flights (the weapon model, hiding the real yo-yo). */
  readonly yoyoHooks?: () => YoyoHooks;
  /** The audio cue of the Hot Air pain tick (44 T08h). */
  readonly hotAirPainTick?: () => HotAirPainCue | undefined;
  /** The sound hook of effects the projectile visuals make themselves (T41, `SkillFxHooks.sfxCreated`). */
  readonly created?: (xi: number, pos: readonly [number, number, number] | undefined) => void;
  /** `SFXRenderOff`: no melee sparks are made. */
  readonly sfxRenderOff: () => boolean;
  /** `[0, 1)` source of the sparks. */
  readonly rnd?: () => number;
  // ---- render-trails (task render-trails, WP-REND-31/32/33)
  /** `g_Option.m_nSfxLevel` (default 5): 0 hides the trails, enchants and auras, 1..5 sizes the fire lists. */
  readonly sfxLevel?: () => number;
  /** `features.trails`: the colourful character trails (default on). */
  readonly trails?: () => boolean;
  /** The weapon element of a hand with its force points (`MoverVisual.weaponPart`). */
  readonly weaponPart?: SwordForceDeps['weaponPart'];
  /** `SimBridge.forcePath` (the sword-trail samples of the sim). */
  readonly forcePath?: SwordForceDeps['forcePath'];
  /** The item properties the enchant selection reads. */
  readonly itemProp?: EnchantDeps['itemProp'];
  /** The enchant tables of the `item-ext` bundle (`undefined` while it is not loaded). */
  readonly enchant?: () => { limit_level: number[]; level_scale: number[][] } | undefined;
  /** The models and the instance host of the yo-yo ghosts (without them the ghost nodes are kept but not drawn). */
  readonly ghosts?: GhostRendererDeps;
  // ---- render-tiers (task render-tiers, WP-REND-35)
  /** The point-sprite gate: `textureQuality` 2 switches the particles off (default on). Read every tick and frame, so the option is live. */
  readonly particlesEnabled?: () => boolean;
}

/** `hotAirPainTick(pos, first, attacker, target)`. */
export type HotAirPainCue = (
  pos: readonly [number, number, number],
  first: boolean,
  attacker: number,
  target: number,
) => void;

/** What `update` needs of the frame. */
export interface EffectsFrame {
  readonly view: ProjectileView | null;
  /** The camera position (LH). */
  readonly cameraPos: readonly [number, number, number];
  /** `2 tan(fovY / 2)`. */
  readonly pointScale: number;
  /** The viewport height in pixels. */
  readonly viewportHeight: number;
  /** The camera's forward axis (LH): `normalize(lookAt - pos)` (`g_ModelGlobal.m_vCameraForward`, the lightning quads of the electric enchant). */
  readonly cameraForward?: readonly [number, number, number];
}

export class SfxEffects {
  readonly tails = new TailMng();
  readonly particles = new ParticleMng();
  readonly sparks: MeleeSparks;
  readonly projectiles: ProjectileVisuals;
  /** The flying yo-yos of the yo-yo skills (WP-REND-24). */
  readonly yoyo: YoyoFlights;
  /** The Hot Air visuals (WP-REND-24). */
  readonly hotAir: HotAirVisuals;
  readonly tailGl: TailRenderer;
  readonly particleGl: ParticleRenderer;
  private readonly handles = new Map<string, TextureHandle>();
  // ---- render-trails (WP-REND-31/32/33)
  /** The sword trails of the movers (`SwordForce.ts`). */
  readonly swordTrails: SwordForceMng;
  /** The yo-yo ghosts' model drawing (pass 13 through the model queue). */
  readonly ghostGl: GhostRenderer | null;
  /** The colourful character trails (`__TRAILS`). */
  readonly colorTrails: ColorTrails;
  /** The enchant fire and lightning of the weapons. */
  readonly enchant: EnchantMng;
  /** The set-item auras. */
  readonly auras: SetItemAuras;
  /** The staging and drawing of pass `partsFx`. */
  readonly parts: PartsFx;
  /** The cosmetic tick counter (`g_nRenderCnt`: the enchant fire spawns on every fourth). */
  private tickNo = 0;
  private colours = new Float32Array(3 * 256);
  private readonly trailRows: SwordTrailRow[] = [];
  private enchantTablesFor: { def: unknown; tables: EnchantTables | undefined } = {
    def: undefined,
    tables: undefined,
  };

  constructor(private readonly deps: EffectsDeps) {
    const textureOf = (path: string): Texture | null => this.textureOf(path);
    this.tailGl = new TailRenderer({ textureOf });
    this.particleGl = new ParticleRenderer({ textureOf });
    this.sparks = new MeleeSparks(this.particles, deps.world, deps.rnd ?? Math.random);
    this.yoyo = new YoyoFlights({
      sfx: deps.sys,
      world: deps.world,
      ...(deps.yoyoHooks ? { hooks: deps.yoyoHooks } : {}),
      // ---- render-trails: the ghost belts share the 32 slots of the ribbons and age after the flights moved
      ghosts: {
        add: (mesh) => this.tails.addGhost(mesh),
        remove: (belt) => {
          this.tails.removeGhost(belt);
        },
      },
      afterStep: () => {
        this.tails.stepGhosts();
      },
    });
    this.hotAir = new HotAirVisuals({
      sfx: deps.sys,
      world: deps.world,
      painTick: () => deps.hotAirPainTick?.(),
    });
    this.projectiles = new ProjectileVisuals({
      sfx: deps.sys,
      tails: this.tails,
      particles: this.particles,
      world: deps.world,
      ...(deps.created ? { created: deps.created } : {}),
      step: () => {
        this.tails.step();
        this.particles.step();
        this.sparks.tick(deps.sfxRenderOff());
      },
    });
    // ---- render-trails (WP-REND-31/32/33)
    const rnd = deps.rnd ?? Math.random;
    const sys = deps.sys;
    this.parts = new PartsFx({ textureOf });
    registerPartsFx(this.parts); // ours: effect light reads the ELEC beams (ours/agent/sfx.ts)
    this.ghostGl = deps.ghosts ? new GhostRenderer(deps.ghosts) : null;
    this.swordTrails = new SwordForceMng({
      weaponPart: (id, slot) => deps.weaponPart?.(id, slot) ?? null,
      ...(deps.forcePath ? { forcePath: deps.forcePath } : {}),
    });
    this.colorTrails = new ColorTrails({
      particles: this.particles,
      world: deps.world,
      enabled: deps.trails ?? (() => true),
      sfxRenderOff: deps.sfxRenderOff,
      rnd,
    });
    this.enchant = new EnchantMng({
      world: deps.world,
      weaponPart: (id, slot) => deps.weaponPart?.(id, slot) ?? null,
      itemProp: (itemId) => deps.itemProp?.(itemId),
      tables: () => this.enchantTables(),
      sfxLevel: () => deps.sfxLevel?.() ?? 5,
      rnd,
      create: (xi, o) => sys.createProjectile(xi, o),
      alive: (h) => sys.instanceOf(h) !== undefined,
      remove: (h) => {
        sys.remove(h);
      },
      place: (h, pos) => {
        sys.placeProjectile(h, pos, null, 0);
      },
    });
    this.auras = new SetItemAuras({
      sfx: {
        createAura: (xi, o) => sys.createAura(xi, o),
        alive: (h) => sys.instanceOf(h) !== undefined,
        remove: (h) => {
          sys.remove(h);
        },
      },
      world: deps.world,
      level: (id) => sys.hooks.setItemLevel?.(id) ?? 0,
    });
  }

  /** The tables of `propEnchant.inc` (mapped once per bundle object). */
  private enchantTables(): EnchantTables | undefined {
    const def = this.deps.enchant?.();
    if (def !== this.enchantTablesFor.def) this.enchantTablesFor = { def, tables: tablesOf(def) };
    return this.enchantTablesFor.tables;
  }

  /**
   * Starts loading the textures of the common cases (the arrow ribbon, the wand dots and the hit sparks, types 0..9) so that the first
   * flight or hit already shows them (they are small).
   */
  preload(): void {
    this.textureOf(ARROW_RIBBON_TEXTURE);
    for (let t = 0; t <= 9; t++) this.textureOf(particleSpec(t).texture);
  }

  private textureOf(path: string): Texture | null {
    let h = this.handles.get(path);
    if (!h) {
      h = this.deps.textures.acquire(path, 'world', { prio: Prio.Fx });
      this.handles.set(path, h);
    }
    return h.state === 'ready' ? h.texture : null;
  }

  /** The passes to register: ribbons (10), particles (7) and the parts effects (6: sword trails, lightning). */
  passes(): RenderPass[] {
    return [this.tailGl.pass(), this.particleGl.pass(), this.parts.pass()];
  }

  // ---- render-tiers (task render-tiers, WP-REND-35)
  /** Applies the options the effects read themselves: the point-sprite gate (a change clears the live particles). */
  syncOptions(): void {
    this.particles.enabled = this.deps.particlesEnabled?.() ?? true;
  }

  /** `steps` 60 Hz ticks. */
  tick(steps: number): void {
    this.syncOptions();
    this.projectiles.tick(steps);
    this.yoyo.tick(steps);
    this.hotAir.tick(steps);
    // ---- render-trails: per 60 Hz step the sword trails reveal, the enchants burn and the set-item auras are polled (X8, PL-134)
    const world = this.deps.world();
    for (let s = 0; s < steps; s++) {
      this.tickNo++;
      this.swordTrails.prune((id) => world.exists(id));
      this.swordTrails.tick();
      this.enchant.tick(this.tickNo);
      this.auras.tick();
    }
    this.colorTrails.tick(steps);
  }

  /** Places the projectile visuals and fills the draw buffers of the frame (before the passes run). */
  update(frame: EffectsFrame): void {
    this.syncOptions();
    this.projectiles.update(frame.view, frame.cameraPos);
    this.yoyo.update();
    this.hotAir.update();
    this.updateParts(frame);
    this.ghostGl?.render(this.tails.ghosts);
    this.tailGl.render(this.tails);
    this.particleGl.render(this.particles, {
      k: frame.pointScale,
      viewportHeight: frame.viewportHeight,
    });
  }

  /** A world change: nothing flies, no ribbon or particle is left. */
  clear(): void {
    this.projectiles.clear();
    this.yoyo.clear();
    this.hotAir.clear();
    this.tails.clear();
    this.particles.clear();
    this.sparks.clear();
    // ---- render-trails
    this.swordTrails.clearAll();
    this.enchant.clear();
    this.auras.clear();
    this.colorTrails.clear();
  }

  // ---- render-trails (WP-REND-31/32): the sword strips and the lightning of pass `partsFx`
  /** `RenderEffect` yields to `sfxLevel <= 0` except for the holder of a yo-yo (the shield-first `dwItemKind3`). */
  private holdsYoyo(id: number): boolean {
    const equip = this.deps.world().equipOf(id);
    return holderKind3(equip, (itemId) => this.deps.itemProp?.(itemId)) === IK3_YOYO;
  }

  private updateParts(frame: EffectsFrame): void {
    const parts = this.parts;
    const world = this.deps.world();
    const sfxLevel = this.deps.sfxLevel?.() ?? 5;
    parts.beginFrame();
    // the sword trails ride with the mover's matrix of the frame; drawn movers only, not in TRANSPARENT_MODE
    this.trailRows.length = 0;
    this.swordTrails.forEach((id, t) => {
      const visible =
        world.isDrawn(id) &&
        (world.modeOf(id) & MODE_TRANSPARENT) === 0 &&
        (sfxLevel > 0 || this.holdsYoyo(id)) &&
        world.worldMatrix(id, _world);
      for (const hand of ['R', 'L'] as const) {
        const trail = hand === 'R' ? t.right : t.left;
        if (!trail) continue;
        let drawn = false;
        if (visible && trail.maxDraw >= 3) {
          if (this.colours.length < trail.maxDraw * 3) {
            this.colours = new Float32Array(Math.max(this.colours.length * 2, trail.maxDraw * 3));
          }
          trail.writeColours(this.colours, 0);
          parts.addStrip(_world, trail.spline, this.colours, trail.maxDraw);
          drawn = true;
        }
        this.trailRows.push({
          id,
          hand,
          pairs: trail.pairs,
          spline: trail.maxSpline,
          maxDraw: trail.maxDraw,
          loop: trail.loop,
          drawn,
        });
      }
    });
    // the lightning of the electric enchants; the eye and forward axis are world values (the quirk of the original)
    const eye = frame.cameraPos;
    const forward = frame.cameraForward ?? [0, 0, 1];
    this.enchant.update(eye, forward, parts);
    parts.endFrame();
  }

  /** `render.partsFx()`: the trails, the enchants, the auras and the colourful trails. */
  partsProbe(): PartsFxProbe {
    return {
      swordTrails: this.trailRows.map((r) => ({ ...r })),
      strips: { ...this.parts.stats },
      ghostNodes: this.tails.ghostNodes,
      ghostBelts: this.tails.ghosts.length,
      enchant: { ...this.enchant.stats },
      auras: this.auras.stats(),
      colorTrails: {
        emitted: this.colorTrails.emitted,
        ground: this.colorTrails.bursts.ground,
        flight: this.colorTrails.bursts.flight,
      },
    };
  }

  get texturesLoading(): number {
    let n = 0;
    for (const h of this.handles.values()) if (h.state === 'loading' || h.state === 'lost') n++;
    return n;
  }

  probe(): {
    projectiles: ProjectileStats;
    yoyo: YoyoStats;
    hotAir: HotAirStats;
    ribbons: number;
    ribbonNodes: number;
    ribbonDraws: number;
    particles: number;
    particleTypes: number;
    particleDraws: number;
    sparks: number;
    texturesLoading: number;
  } {
    return {
      projectiles: { ...this.projectiles.stats },
      yoyo: { ...this.yoyo.stats },
      hotAir: { ...this.hotAir.stats },
      ribbons: this.tails.ribbons,
      ribbonNodes: this.tails.nodes,
      ribbonDraws: this.tailGl.stats.draws,
      particles: this.particles.live,
      particleTypes: this.particles.typeCount,
      particleDraws: this.particleGl.stats.draws,
      sparks: this.sparks.active,
      texturesLoading: this.texturesLoading,
    };
  }

  dispose(): void {
    this.clear();
    this.tailGl.dispose();
    this.particleGl.dispose();
    this.parts.dispose();
    this.ghostGl?.dispose();
    for (const h of this.handles.values()) h.release();
    this.handles.clear();
  }
}

// ---- render-trails (task render-trails, WP-REND-31/32/33) ------------------------------------------------------------------------------

const MODE_TRANSPARENT = 0x2;
const _world = new Matrix4();

/** One row of `render.partsFx().swordTrails`: a trail of one hand of a mover. */
export interface SwordTrailRow {
  readonly id: number;
  /** `R` (the right weapon) or `L`. */
  readonly hand: 'R' | 'L';
  /** Samples of the swing, strip vertices of the whole trail, vertices revealed, and the loop flag. */
  readonly pairs: number;
  readonly spline: number;
  readonly maxDraw: number;
  readonly loop: boolean;
  /** The strip was staged for drawing in the last frame. */
  readonly drawn: boolean;
}

/** `render.partsFx()`. */
export interface PartsFxProbe {
  swordTrails: SwordTrailRow[];
  strips: PartsFxStats;
  ghostNodes: number;
  ghostBelts: number;
  enchant: EnchantStats;
  auras: SetItemAuraStats;
  colorTrails: { emitted: number; ground: number; flight: number };
}
