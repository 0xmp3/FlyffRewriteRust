// Ours, not upstream's: the settings of our graphics upgrades (Phase 4b, `Documents\Flyff\notes\phase4b-graphics.md`).
//
// They live in their OWN storage key, never in upstream's options store (`flyff.options.v1`): upstream's schema, sanitiser, presets
// and tier rule never see them, so upstream's Low / Medium / High stay exactly as they are and the tier never turns "Custom" because
// of ours. Every upgrade is OFF by default (we add, never remove: switch off = upstream's picture).
//
// The server may forbid the upgrades for everyone (`[graphics] upgrades = "off"` in `<home>/ours.toml`, read from
// `GET /api/ours/client` at start): then `effective()` is the defaults whatever a player stored, and the options rows hide.
//
// One store per page (a module singleton): render code reads `oursGraphics().effective()` each frame without a context.

import { safeStorage } from '../../platform/storage';

/** One setting: its default (off / neutral) and how a stored value is checked (a bad value takes the default). */
export interface FieldSpec<T> {
  readonly default: T;
  readonly check: (v: unknown) => v is T;
}

export const isBool = (v: unknown): v is boolean => typeof v === 'boolean';
/** A slider step 0..10. */
export const isLevel = (v: unknown): v is number =>
  typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= 10;

/** Every setting of ours, by key. Each feature adds its rows here (default always off). */
/** Our anisotropy choice: 0 = upstream's own (Off / 4x), else at least this. */
export type AnisoChoice = 0 | 8 | 16;
const isAniso = (v: unknown): v is AnisoChoice => v === 0 || v === 8 || v === 16;
/** The frame rate caps (frameLimit.ts); 0 = the display's own rate (vsync). */
export const FRAME_CAPS = [0, 30, 60, 90, 120, 144, 165, 240] as const;
const isFrameCap = (v: unknown): v is number =>
  typeof v === 'number' && (FRAME_CAPS as readonly number[]).includes(v);

export const FIELDS = {
  // step 1, sharpness (filtering.ts)
  anisotropy: { default: 0, check: isAniso },
  trilinear: { default: false, check: isBool },
  // step 1b (post.ts)
  fxaa: { default: false, check: isBool },
  // step 1c (modelPatch.ts)
  alphaToCoverage: { default: false, check: isBool },
  // step 1d (terrainPatch.ts)
  groundDetail: { default: false, check: isBool },
  // step 2 (modelPatch.ts): the switch, and the strength slider step (the player's taste; "All upgrades off" keeps it at 4)
  rimLight: { default: false, check: isBool },
  rimLevel: { default: 4, check: isLevel },
  // modelPatch.ts: character shading, a soft falloff of the light over characters' bodies, and its depth slider step
  charShade: { default: false, check: isBool },
  charShadeLevel: { default: 5, check: isLevel },
  // metal.ts: Metal glint on weapons and shields, and its strength slider step
  metalGlint: { default: false, check: isBool },
  metalLevel: { default: 5, check: isLevel },
  // step 3 (skyLight.ts): the switch, and the strength slider step (5 = as built on the old line)
  skyLight: { default: false, check: isBool },
  skyLevel: { default: 5, check: isLevel },
  // step 4 (softShadow.ts)
  softShadows: { default: false, check: isBool },
  // step 4b (sunShadow.ts): our own shadow map, and its darkness slider step
  sunShadows: { default: false, check: isBool },
  sunLevel: { default: 7, check: isLevel },
  // step 4d (smoothSun.ts)
  smoothSun: { default: false, check: isBool },
  // L3 (smoothSun.ts oursEnvLight, Sky.ts): one sun for the lighting, the shadows and the sky's disc
  oneSun: { default: false, check: isBool },
  // the moon's light with One sun (smoothSun.ts), slider step 0..10
  moonLevel: { default: 6, check: isLevel },
  // L3b (pixelLight.ts): per-pixel light, and the baked light map's strength (10 = upstream)
  pixelLight: { default: false, check: isBool },
  bakedLevel: { default: 10, check: isLevel },
  // L3b' (pointLights.ts): night lights, the glowing windows and lamps light their surroundings
  pointLights: { default: false, check: isBool },
  pointLevel: { default: 5, check: isLevel },
  // L4 (ambientOcclusion.ts): ambient occlusion, subtle
  ambientOcclusion: { default: false, check: isBool },
  aoLevel: { default: 5, check: isLevel },
  // L4 (colourGrade.ts): colour grading per hour
  colourGrade: { default: false, check: isBool },
  gradeLevel: { default: 5, check: isLevel },
  // Phase 4b step 7 (bloom.ts): glow of what emits light
  bloom: { default: false, check: isBool },
  bloomLevel: { default: 5, check: isLevel },
  // step 6 (softParticles.ts): effects fade near surfaces
  softParticles: { default: false, check: isBool },
  // effectLight.ts: effects give off light
  effectLight: { default: false, check: isBool },
  effectLevel: { default: 5, check: isLevel },
  // richEffects.ts: stacked effects keep their colour (half-float world target + soft clip)
  richEffects: { default: false, check: isBool },
  // outlines.ts: ink outlines, 0 off, 1 objects (the hull), 2 all (plus the ink line from depth)
  outlineMode: { default: 0, check: isLevel },
  // wind.ts: trees and plants sway in the wind, strength 0..10
  windSway: { default: false, check: isBool },
  windLevel: { default: 5, check: isLevel },
  // grass.ts: grass on the painted grass ground around the character (key name from its test days) and its height 0..10
  grassTest: { default: false, check: isBool },
  grassHeight: { default: 5, check: isLevel },
  // grass.ts: 0 our blades, 1 the game's own grass clump models
  grassStyle: { default: 0, check: (v: unknown): v is number => v === 0 || v === 1 },
  // frameLimit.ts: frame rate limit, 0 = the display's rate (vsync)
  frameCap: { default: 0, check: isFrameCap },
  // frameLimit.ts: the camera blends over the last logic step like the movers (no wobble below 60 fps); on by default
  cameraSpan: { default: true, check: isBool },
  // frameLimit.ts: a cap rounded to whole display frames (steady instead of alternating); on by default
  evenPacing: { default: true, check: isBool },
  outlineWidth: { default: 5, check: isLevel },
  // worldSfx.ts: the lands' own world effects (lodestars, waterdrops, glows, gates) that V15 draws and upstream drops; on by default
  worldEffects: { default: true, check: isBool },
  // water.ts: W1 better water, W2 reflections (0 off, 1 low = quarter resolution, 2 high = half)
  betterWater: { default: false, check: isBool },
  waterReflect: { default: 0, check: isLevel },
  // modelDetail.ts: how far models keep their full detail, 0 game (upstream's LOD steps), 1 far (x3), 2 full (never simpler)
  modelDetail: { default: 0, check: isLevel },
  // objectRange.ts: how far props are drawn, 0 game (upstream), 1 far, 2 max; and the edge fade instead of the cut
  objectRange: { default: 0, check: isLevel },
  rangeFade: { default: false, check: isBool },
  // moverFade.ts: monsters and characters new to the client fade in instead of appearing at once
  moverFade: { default: false, check: isBool },
  // sharpText.ts: continuous text outlines (names, window numbers) instead of eight offset copies that fall apart above 1x
  sharpText: { default: false, check: isBool },
  // viewDistance.ts: 0 game (upstream's 512 m), 1 far, 2 max; and fog / props / terrain growing with the camera's height
  viewDistance: { default: 0, check: isLevel },
  viewHeight: { default: false, check: isBool },
  // clouds/skyClouds.ts: sky clouds, 0 off (upstream's painting and dome), 1 low, 2 medium, 3 high
  skyClouds: { default: 0, check: (v: unknown): v is number => isLevel(v) && v <= 3 },
  // clouds/backdrop.ts: the sky cylinder, 0 painted (upstream), 1 gradient (its own colours without the painted clouds)
  skyBackdrop: { default: 0, check: (v: unknown): v is number => v === 0 || v === 1 },
  // clouds/nightSky.ts: the night sky, 0 painted (upstream), 1 ours (stars, galaxy, moon drawn from formulas)
  nightSky: { default: 0, check: (v: unknown): v is number => v === 0 || v === 1 },
  // smoothSun.ts: Night darkness, slider step 0..10 (0 = the game's nights)
  nightDark: { default: 0, check: isLevel },
  // cloudShadow.ts: the sky clouds' shadows on the ground and models (needs Sky clouds)
  cloudShadows: { default: false, check: isBool },
  // clouds/cloudSea.ts: the cloud sea, 0 the game's (two flat layers), 1 ours (a slab of real cloud filling the void)
  cloudSea: { default: 0, check: (v: unknown): v is number => v === 0 || v === 1 },
  // weather/: our rain (streaks, the overcast mood) and its density slider; wet surfaces and puddles after rain
  rainLook: { default: false, check: isBool },
  rainLevel: { default: 5, check: isLevel },
  wetGround: { default: false, check: isBool },
} satisfies Record<string, FieldSpec<unknown>>;

export type OursGraphicsKey = keyof typeof FIELDS;
export type OursGraphicsOptions = {
  -readonly [K in OursGraphicsKey]: (typeof FIELDS)[K]['default'];
};

/** Whether the server lets players turn our upgrades on (`"allowed"` until the server said otherwise). */
export type ServerGate = 'allowed' | 'off';

export const STORAGE_KEY = 'flyff.ours.graphics.v1';

export function defaults(): OursGraphicsOptions {
  const out: Record<string, unknown> = {};
  for (const [k, spec] of Object.entries(FIELDS) as [string, FieldSpec<unknown>][])
    out[k] = spec.default;
  return out as OursGraphicsOptions;
}

/** A stored object made safe: unknown keys dropped, bad values at their default. */
export function sanitize(raw: unknown): OursGraphicsOptions {
  const out = defaults() as Record<string, unknown>;
  if (typeof raw === 'object' && raw !== null) {
    for (const [k, spec] of Object.entries(FIELDS) as [string, FieldSpec<unknown>][]) {
      const v = (raw as Record<string, unknown>)[k];
      if (spec.check(v)) out[k] = v;
    }
  }
  return out as OursGraphicsOptions;
}

export interface OursGraphicsStore {
  /** What the player stored (sanitised). */
  stored(): Readonly<OursGraphicsOptions>;
  /** What the renderer uses: the stored values, or the defaults when the server forbids the upgrades. */
  effective(): Readonly<OursGraphicsOptions>;
  set(patch: Partial<OursGraphicsOptions>): void;
  /** Every field to its default (all upgrades off). */
  reset(): void;
  gate(): ServerGate;
  setGate(g: ServerGate): void;
  /** Fires after every change of `stored()` or of the gate. Returns the unsubscribe function. */
  subscribe(fn: () => void): () => void;
}

function readStorage(): unknown {
  const text = safeStorage.local.get(STORAGE_KEY);
  if (text === null) return null;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return null;
  }
}

function writeStorage(v: OursGraphicsOptions): void {
  safeStorage.local.set(STORAGE_KEY, JSON.stringify(v)); // in memory when storage is blocked
}

export function createOursGraphicsStore(initial: unknown = readStorage()): OursGraphicsStore {
  let stored = sanitize(initial);
  let gate: ServerGate = 'allowed';
  let offDefaults: OursGraphicsOptions | null = null;
  const listeners = new Set<() => void>();
  const emit = (): void => {
    for (const fn of [...listeners]) {
      try {
        fn();
      } catch {
        // a listener never breaks the store
      }
    }
  };
  return {
    stored: () => stored,
    // the defaults are built once: effective() is read per mover and per model every frame (review 2026-12-15)
    effective: () => (gate === 'off' ? (offDefaults ??= defaults()) : stored),
    set(patch) {
      stored = sanitize({ ...stored, ...patch });
      writeStorage(stored);
      emit();
    },
    reset() {
      stored = defaults();
      writeStorage(stored);
      emit();
    },
    gate: () => gate,
    setGate(g) {
      if (g === gate) return;
      gate = g;
      emit();
    },
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
  };
}

let single: OursGraphicsStore | null = null;

/** The page's store (created on first use from `localStorage`). */
export function oursGraphics(): OursGraphicsStore {
  single ??= createOursGraphicsStore();
  return single;
}

/** Asks the server whether the upgrades are allowed (`GET /api/ours/client`). A server without the route: allowed. */
export async function fetchGate(fetchFn: typeof fetch = fetch): Promise<ServerGate> {
  try {
    const res = await fetchFn('/api/ours/client', {
      cache: 'no-store',
      credentials: 'same-origin',
    });
    if (!res.ok) return 'allowed';
    const doc = (await res.json()) as { graphics?: { upgrades?: unknown } };
    return doc.graphics?.upgrades === 'off' ? 'off' : 'allowed';
  } catch {
    return 'allowed';
  }
}
