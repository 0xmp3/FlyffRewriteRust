// Ours, not upstream's: the lands' own world effects ("Map effects"; the user, 2026-12-14: the Flaris lodestar was missing).
//
// A `.lnd` holds two record lists: the static objects and, after them, the static effects (`OT_SFX` placements by `XI_` id).
// V15 draws both (`CLandscape` load, src:_Common/lod.cpp:1398-1416: `ReadObj`, `SetIndex`, `AddObjArray`). Upstream decodes the
// second list (`LandData.sfx`) but nothing reads it: only objects whose MODEL is an effect reach its effect system. Madrigal alone
// has 472 such effects, the Flaris lodestar (`XI_GEN_FL_LODESTAR` at the plaza centre) and Saint Morning's among them, plus
// waterdrops, light glows, sparkles and gates.
//
// Here each list is resolved through the effect system's own catalog (`row(xi)`) and handed to its `addStaticLand` under a key of our
// own range, so upstream's static effects of the same land stay untouched. Hooks: two `ours:` lines in `render/world/WorldScene.ts`
// (a land ready, a land evicted). The switch applies live: resident lands are remembered and re-added or removed.

import type { PlacementData } from '../../render/terrain/landData';
import { placementAt } from '../../render/objects/placement';
import { sfxSystem } from '../agent/sfx';
import { oursGraphics } from './store';

/** Our keys sit above upstream's land keys (`x + z * landsW`, a few thousand at most). */
const KEY_BASE = 0x4000_0000;

interface CatalogRow {
  readonly file: string | null;
  readonly distant: number;
  readonly renderFlag: number;
}
interface StaticItem {
  readonly file: string;
  readonly distant: number;
  readonly renderFlag: number;
  readonly pos: readonly [number, number, number];
  readonly angle: number;
  readonly scale: readonly [number, number, number];
}
interface SystemLike {
  readonly deps: { readonly catalog: { row(xi: number): CatalogRow | undefined } };
  addStaticLand(land: number, items: readonly StaticItem[]): void;
  removeStaticLand(land: number): void;
}

/**
 * The map effects that light their surroundings at night (pointLights.ts takes them with the night lights): per `XI_` id the colour,
 * the reach (metres) and the light's height above the effect's pivot. First the two lodestars, the first thing a new player sees.
 */
const LIGHTS: ReadonlyMap<
  number,
  { colour: [number, number, number]; radius: number; lift: number }
> = new Map([
  [82, { colour: [1.1, 1.45, 2.0], radius: 18, lift: 3 }], // XI_GEN_FL_LODESTAR, Flaris: the blue flower tower
  [81, { colour: [1.1, 1.45, 2.0], radius: 18, lift: 3 }], // XI_GEN_SA_LODESTAR, Saint Morning
]);

/** A night light of a shown map effect (THREE space). */
export interface MapLight {
  readonly x: number;
  readonly y: number;
  readonly z: number;
  readonly radius: number;
  readonly colour: readonly [number, number, number];
}
/** Per shown land: its lights. */
const lights = new Map<number, MapLight[]>();

/** Resident lands and their effect lists (kept so the switch can apply live). */
const resident = new Map<number, PlacementData>();
/** The lands whose effects are in the system now. */
const shown = new Set<number>();
let subscribed = false;
/** Per shown land: its effects in the system (the probe sums them). */
const counts = new Map<number, number>();
/** `XI_` ids met in a land with no catalog row or file (the probe; a set, so toggling does not inflate it). */
const unknownXi = new Set<number>();
/** The effect system the state belongs to: a new world brings a new one, and the old lands are forgotten. */
let owner: unknown = null;

function system(): SystemLike | null {
  return sfxSystem() as SystemLike | null;
}

function show(key: number, list: PlacementData): void {
  const sys = system();
  if (!sys) return;
  const items: StaticItem[] = [];
  const landLights: MapLight[] = [];
  for (let i = 0; i < list.count; i++) {
    const xi = list.ids[i * 4 + 1] ?? 0;
    const row = sys.deps.catalog.row(xi);
    if (!row?.file) {
      unknownXi.add(xi);
      continue;
    }
    const p = placementAt(list.xf, i);
    const lit = LIGHTS.get(xi);
    if (lit)
      // LH -> THREE: z mirrored
      landLights.push({
        x: p.pos[0],
        y: p.pos[1] + lit.lift,
        z: -p.pos[2],
        radius: lit.radius,
        colour: lit.colour,
      });
    items.push({
      file: row.file,
      distant: row.distant,
      renderFlag: row.renderFlag,
      pos: p.pos,
      angle: p.angle,
      // the land file's own scale, as V15 (an object read from a land keeps it: `CObj::SetTypeIndex` without `bInitProp` does no
      // `ResetScale`, and `CObj` hands it to the effect model, src:_Common/Obj.cpp:321/398-417) and upstream's static effects; the
      // catalog's model scale is not multiplied in (review batch 7)
      scale: p.scale,
    });
  }
  sys.addStaticLand(KEY_BASE + key, items);
  shown.add(key);
  if (landLights.length > 0) lights.set(key, landLights);
  counts.set(key, items.length);
}

function hide(key: number): void {
  lights.delete(key);
  counts.delete(key);
  if (!shown.delete(key)) return;
  system()?.removeStaticLand(KEY_BASE + key);
}

function apply(): void {
  const on = oursGraphics().effective().worldEffects;
  for (const [key, list] of resident) {
    if (on && !shown.has(key)) show(key, list);
    else if (!on) hide(key);
  }
}

/** `WorldScene`: a land became ready (its key is upstream's `x + z * landsW`). */
export function oursLandSfxReady(key: number, list: PlacementData): void {
  if (!subscribed) {
    subscribed = true;
    oursGraphics().subscribe(apply);
  }
  const sys = system();
  if (sys !== owner) {
    owner = sys;
    resident.clear();
    shown.clear();
    counts.clear();
    lights.clear();
  }
  if (list.count === 0) {
    // nothing of ours here: an older entry under this key (another land of the same index) must not stay (review batch 7)
    resident.delete(key);
    hide(key);
    return;
  }
  resident.set(key, list);
  hide(key);
  if (oursGraphics().effective().worldEffects) show(key, list);
}

/** `WorldScene`: a land left. */
export function oursLandSfxEvicted(key: number): void {
  resident.delete(key);
  hide(key);
}

/** Probe: lands with effects resident, shown, the effects in the system now, and the `XI_` ids without a catalog file. */
export function worldSfxDebug(): {
  resident: number;
  shown: number;
  effects: number;
  unknown: number;
} {
  return {
    resident: resident.size,
    shown: shown.size,
    effects: [...counts.values()].reduce((a, b) => a + b, 0),
    unknown: unknownXi.size,
  };
}

/** pointLights.ts: the night lights of the map effects shown now. */
export function mapLights(): MapLight[] {
  return [...lights.values()].flat();
}
