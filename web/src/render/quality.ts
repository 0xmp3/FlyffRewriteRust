// Render options and quality tiers (Plan/41 section 23, R13). `Medium` is the original default options (the parity
// tier, the default on every device) and renders at the native device pixel ratio up to 2 (owner 2026-10-29); `Low` is the
// player's explicit choice. WP-REND-35 adds the options-window wiring; this file holds the data the base renderer and its
// tests need.

import { DEFAULT_BRIGHT, DEFAULT_CONTRAST, DEFAULT_GAMMA } from './rampLut';

export type QualityTier = 'low' | 'medium' | 'high' | 'custom';

/** `RenderOptions` of Plan/41 section 23.1 (persisted by doc 45; the web-only fields need keys there). */
export interface RenderOptions {
  tier: QualityTier;
  // original options (neuz.ini semantics; defaults = original Init values)
  /** `texture` (1): sky texture variants, weather particle count, point sprites off at 2. */
  textureQuality: 0 | 1 | 2;
  /** `view` (1): terrain LOD ranges. */
  terrainView: 0 | 1 | 2;
  /** `detail` (1): mover/object LOD distances. */
  objectDetail: 0 | 1 | 2;
  /** `distant` (1): the `fDistant` row. */
  objectDistant: 0 | 1 | 2;
  /** `shadow` (2 = blob). */
  shadow: 0 | 1 | 2;
  /** `SFXLEVEL` (5). */
  sfxLevel: 0 | 1 | 2 | 3 | 4 | 5;
  sfxRenderOff: boolean;
  weatherEffect: boolean;
  nameSelf: boolean;
  nameOthers: boolean;
  nameMonsters: boolean;
  hidePets: boolean;
  gamma: number;
  bright: number;
  contrast: number;
  // web-only (needs a ledger row where visible, Plan/41 section 28)
  /** Device pixel ratio cap (`device.ts`: the canvas renders at `min(devicePixelRatio, dprCap)`). */
  dprCap: number;
  msaa: 0 | 4;
  /** Anisotropic filtering of the mipmapped world textures (models and ground), clamped to the device maximum. */
  anisotropy: 1 | 4 | 8 | 16;
  // ---- graphics upgrades (custom, `notes/graphics.md`): each its own switch, all off on Medium, all on in High
  /**
   * Trilinear filtering over the whole mip chain of the world textures; `false` keeps the original's POINT mip filter
   * and 4 levels (KEEP-QUIRK, KQ-43). Acts live (`TextureCache.applyFilters`).
   */
  trilinearFiltering: boolean;
  /** Smooth edges on cut-out textures (leaves, hair, fences): alpha-to-coverage; needs `msaa`. */
  alphaToCoverage: boolean;
  /** FXAA on the finished frame, before the overlay (names stay sharp). */
  fxaa: boolean;
  /** A fine detail layer on the ground up close (perceived sharpness, the average colour unchanged). */
  detailTexture: boolean;
  /** A soft edge light on characters and monsters, coloured by the light of the hour. */
  rimLight: boolean;
  /**
   * The rim light's strength, a slider step 0..10 (`rimStrength`). The player's own taste, like gamma: a preset keeps it
   * (not in `PRESET_FIELDS`).
   */
  rimLevel: number;
  /** The projected shadow (shadow option 0/1) read with a soft edge and tinted by the ambient light of the hour. */
  softShadows: boolean;
  /** Trees and plants sway in the wind (render only: picking and collision unchanged). */
  windSway: boolean;
  /**
   * Ink outlines (the comic-book look with the rim light): 0 off, 1 objects (the hull on characters, monsters, NPCs and
   * solid props, `outlines.ts`), 2 all (also a screen-space ink line on every depth edge: leaves, grass, terrain ridges,
   * horizons; the final blit in `device.ts`).
   */
  outlineMode: 0 | 1 | 2;
  /**
   * Sky lighting: the ambient light takes the colour of the sky above and a warm earth tone from below (a hemisphere
   * ambient from the sky textures of the hour, `env/skyTint.ts`); the 2006 brightness is kept.
   */
  skyLighting: boolean;
  /** Soft particles: effects fade where they meet the ground or a wall instead of cutting a hard line. */
  softParticles: boolean;
  // ---- the "Tuning" tab (custom, `notes/graphics.md` part 4): sliders 0..10
  /**
   * Bloom ("glow"): lamps at night and the additive effects (spells, weapon glows) get a soft halo. Only what emits light
   * glows, not bright surfaces (`bloom.ts`).
   */
  bloom: boolean;
  /** Lamp glow (night light parts, the sun), a step 0..10; 0 none, 5 = as built (`glowStrength`). The player's taste. */
  lampGlow: number;
  /** Effect glow (spells, weapon glows, particles), a step 0..10; 0 none, 5 = as built. The player's taste. */
  effectGlow: number;
  /** Sky lighting strength, a step 0..10; 5 = as built in session 54 (`skyStrength`). The player's taste: not a preset field. */
  skyLevel: number;
  /** Outline width, a step 0..10; 5 = as built (`outlineScale`). The player's taste. */
  outlineWidth: number;
  /** Draw distance, a step 0..10; 0 = the world's own fog (2006), 10 = twice as far (`drawDistanceScale`). A preset field. */
  drawDistance: number;
  /** Effect brightness, a step 0..10; 10 = full (2006). Dims every skill and item effect (`effectAlpha`). The player's taste. */
  effectIntensity: number;
  /** Other players' effects: 0 full (2006), 1 reduced (dimmed), 2 off. Your own always full. The player's taste. */
  otherEffects: 0 | 1 | 2;
  renderInterpolation: boolean;
  poseLod: boolean;
  vramBudgetMb: number;
}

/** The default step of the rim strength slider: 0.46 (session 53 built 0.3; the user, 2026-12-11: "a little stronger"). */
export const RIM_LEVEL_DEFAULT = 4;

/** The rim light's strength of a slider step: 0.1 at step 0 up to 1.0 at step 10. */
export function rimStrength(level: number): number {
  const step = Math.min(
    10,
    Math.max(0, Math.round(Number.isFinite(level) ? level : RIM_LEVEL_DEFAULT)),
  );
  return 0.1 + 0.09 * step;
}

const step10 = (v: number, def: number): number =>
  Math.min(10, Math.max(0, Math.round(Number.isFinite(v) ? v : def)));

/** The sky lighting strength of a slider step: 0 at step 0, as built (1) at step 5, double at step 10. */
export function skyStrength(level: number): number {
  return step10(level, 5) / 5;
}

/** The outline width factor of a slider step: 0.5 at step 0, 1 at step 5, 1.5 at step 10. */
export function outlineScale(level: number): number {
  return 0.5 + step10(level, 5) * 0.1;
}

/** The draw distance factor of a slider step: 1 (the world's fog) at step 0 up to 2 at step 10. */
export function drawDistanceScale(level: number): number {
  return 1 + step10(level, 0) * 0.1;
}

/** The alpha factor of effects at a brightness step: 1 at step 10 (2006) down to 0.2 at step 0. */
export function effectAlpha(level: number): number {
  return 0.2 + step10(level, 10) * 0.08;
}

/** The extra factor of other players' effects on "Reduced". */
export const OTHER_EFFECTS_REDUCED = 0.35;

/**
 * The custom graphics upgrades (every field the fork added): what the admin switch `features.graphics_upgrades` = off
 * forces back to the 2006 values, whatever the player picked.
 */
export const UPGRADE_FIELDS = [
  'trilinearFiltering',
  'alphaToCoverage',
  'fxaa',
  'detailTexture',
  'rimLight',
  'softShadows',
  'windSway',
  'outlineMode',
  'skyLighting',
  'softParticles',
  'bloom',
  'drawDistance',
  'effectIntensity',
  'otherEffects',
] as const satisfies readonly (keyof RenderOptions)[];

/** The Medium tier = the original defaults (Plan/41 section 23.2). */
export const DEFAULT_RENDER_OPTIONS: Readonly<RenderOptions> = {
  tier: 'medium',
  textureQuality: 1,
  terrainView: 1,
  objectDetail: 1,
  objectDistant: 1,
  shadow: 2,
  sfxLevel: 5,
  sfxRenderOff: false,
  weatherEffect: false,
  nameSelf: true,
  nameOthers: true,
  nameMonsters: true,
  hidePets: false,
  gamma: DEFAULT_GAMMA,
  bright: DEFAULT_BRIGHT,
  contrast: DEFAULT_CONTRAST,
  /** Native device pixel ratio up to 2 (owner 2026-10-29; was 1.5, a DPR-2 screen drew the world at 75 %). */
  dprCap: 2,
  msaa: 0,
  anisotropy: 1,
  trilinearFiltering: false,
  alphaToCoverage: false,
  fxaa: false,
  detailTexture: false,
  rimLight: false,
  rimLevel: RIM_LEVEL_DEFAULT,
  softShadows: false,
  windSway: false,
  outlineMode: 0,
  skyLighting: false,
  softParticles: false,
  bloom: false,
  lampGlow: 5,
  effectGlow: 5,
  skyLevel: 5,
  outlineWidth: 5,
  drawDistance: 0,
  effectIntensity: 10,
  otherEffects: 0,
  renderInterpolation: true,
  poseLod: false,
  vramBudgetMb: 1024,
};

/** The tier presets of Plan/41 section 23.2 (fields not listed keep the Medium value). */
export function tierPreset(tier: 'low' | 'medium' | 'high', devicePixelRatio = 1): RenderOptions {
  const base: RenderOptions = { ...DEFAULT_RENDER_OPTIONS, tier };
  switch (tier) {
    case 'low':
      return {
        ...base,
        textureQuality: 2,
        terrainView: 2,
        objectDetail: 2,
        objectDistant: 2,
        sfxLevel: 3,
        dprCap: 1.0,
        poseLod: true,
        vramBudgetMb: 768,
      };
    case 'medium':
      return base;
    case 'high':
      return {
        ...base,
        textureQuality: 0,
        terrainView: 0,
        objectDetail: 0,
        objectDistant: 0,
        shadow: 1,
        dprCap: Math.min(2, Math.max(1, devicePixelRatio)),
        msaa: 4,
        anisotropy: 16,
        trilinearFiltering: true,
        alphaToCoverage: true,
        fxaa: true,
        detailTexture: true,
        rimLight: true,
        softShadows: true,
        windSway: true,
        outlineMode: 2,
        skyLighting: true,
        softParticles: true,
        bloom: true,
        drawDistance: 5,
        vramBudgetMb: 1536,
      };
  }
}

/** Draw-call budget per tier (Plan/01 section 12.2, Plan/41 section 23.2). */
export const DRAW_CALL_BUDGET: Readonly<Record<'low' | 'medium' | 'high', number>> = {
  low: 800,
  medium: 1200,
  high: 1500,
};

/**
 * The fields a preset sets (the quality ones); the rest of `RenderOptions` (names, gamma, pets, weather...) is the
 * player's own and a preset keeps it. Used by the options window's Graphics tab (custom).
 */
export const PRESET_FIELDS = [
  'textureQuality',
  'terrainView',
  'objectDetail',
  'objectDistant',
  'shadow',
  'sfxLevel',
  'dprCap',
  'msaa',
  'anisotropy',
  'poseLod',
  'vramBudgetMb',
  'trilinearFiltering',
  'alphaToCoverage',
  'fxaa',
  'detailTexture',
  'rimLight',
  'softShadows',
  'windSway',
  'outlineMode',
  'skyLighting',
  'softParticles',
  'bloom',
  'drawDistance',
] as const satisfies readonly (keyof RenderOptions)[];

/** `current` with the quality fields of `tier` (the player's other choices kept). */
export function withTier(
  current: RenderOptions,
  tier: 'low' | 'medium' | 'high',
  devicePixelRatio = 1,
): RenderOptions {
  const preset = tierPreset(tier, devicePixelRatio);
  const next: RenderOptions = { ...current, tier };
  for (const f of PRESET_FIELDS) Object.assign(next, { [f]: preset[f] });
  return next;
}

/** The preset whose quality fields `o` has, else `custom`. */
export function matchingTier(o: RenderOptions, devicePixelRatio = 1): QualityTier {
  for (const tier of ['medium', 'high', 'low'] as const) {
    const preset = tierPreset(tier, devicePixelRatio);
    if (PRESET_FIELDS.every((f) => o[f] === preset[f])) return tier;
  }
  return 'custom';
}
