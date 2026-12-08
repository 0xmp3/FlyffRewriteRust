// The element glow of a weapon (v5 `CMover::SetRenderPartsEffect` + `CModelObject::RenderEffect` / `CreateParticle` / `CPartsFire`,
// `__XEFFECT1006`; the user, 2026-12-08: "no element glow for weapons (varied by element)").
//
//   which      a player's weapon (right hand, and a Blade's left) whose option word carries an element (`nOption >> 16 & 0xFF`: 1 fire,
//              2 water, 3 electricity, 4 wind, 5 earth); the level (`nOption >> 24`) gives the strength: 10 -> 5, 9 -> 4, 8 -> 3, 7 -> 2,
//              4-6 -> 1, else 0
//   spawn      every fourth rendered frame (`g_nRenderCnt & 3`) one effect `XI_NAT_<ELEMENT>01 + strength` at a random point between the
//              weapon's `force1` and `force2` (`D3DXVec3Lerp`, weapon space); a weapon without force points glows not
//   follow     each effect keeps its weapon-space point and is placed through the weapon's grip and the mover's world matrix every frame
//              (`D3DXVec3TransformCoord( &m_vPos, &m_vList[i], mWorld )`): the glow stays on the blade through a swing
//   end        the effect's own play (1PLAY) ends it
//
// Not drawn: electricity (`RenderItemElec`, `CPartsBeam`: lightning beams along the blade; no SFX id); its weapons show nothing yet.

import { XI_NAT_EARTH01, XI_NAT_FIRE01, XI_NAT_WATER01, XI_NAT_WIND01 } from '../../gen/defs/obj';
import type { AttachPoint } from '../movers/attachments';

type V3 = [number, number, number];

/** `XI_NAT_*01` of an element (`SAI79`: 1 fire, 2 water, 3 electricity, 4 wind, 5 earth); `null` for none and for electricity. */
export function elementSfx(element: number): number | null {
  switch (element) {
    case 1:
      return XI_NAT_FIRE01;
    case 2:
      return XI_NAT_WATER01;
    case 4:
      return XI_NAT_WIND01;
    case 5:
      return XI_NAT_EARTH01;
    default:
      return null;
  }
}

/** The effect strength of an element level (`SetRenderPartsEffect`'s `nEffLevel`). */
export function elementStrength(level: number): number {
  if (level >= 10) return 5;
  if (level === 9) return 4;
  if (level === 8) return 3;
  if (level === 7) return 2;
  if (level >= 4) return 1;
  return 0;
}

/** One weapon that glows this frame. */
export interface GlowingWeapon {
  readonly mover: number;
  readonly slot: number;
  readonly mount: AttachPoint;
  /** `force1`, `force2` in the weapon's own space, three.js convention (`ModelCache.force`, already mapped). */
  readonly f1: readonly [number, number, number];
  readonly f2: readonly [number, number, number];
  /** The effect id (`XI_NAT_*01 + strength`). */
  readonly xi: number;
}

export interface WeaponGlowDeps {
  /** A new effect at `pos` (LH); its handle. */
  create(xi: number, pos: V3): number;
  /** The live instance of a handle (its `pos` is moved), `undefined` once it ended. */
  instance(h: number): { pos: [number, number, number] } | undefined;
  /** A weapon-space point (three.js) on `mount` of `mover` in the world (LH). */
  toWorld(mover: number, mount: AttachPoint, x: number, y: number, z: number, out: V3): boolean;
  rand(): number;
}

interface Live {
  readonly h: number;
  readonly mover: number;
  readonly mount: AttachPoint;
  readonly local: V3;
}

/** The glows of all weapons; `frame` once per rendered frame. */
export class WeaponGlows {
  private readonly live: Live[] = [];
  private count = 0;
  /** `weapons`: glowing weapons in view this frame. */
  readonly stats = { spawned: 0, live: 0, weapons: 0 };

  constructor(private readonly deps: WeaponGlowDeps) {}

  frame(weapons: readonly GlowingWeapon[]): void {
    this.stats.weapons = weapons.length;
    const out: V3 = [0, 0, 0];
    // follow: every live effect back onto its point of the blade
    for (let i = this.live.length - 1; i >= 0; i--) {
      const l = this.live[i];
      if (!l) continue;
      const inst = this.deps.instance(l.h);
      if (!inst || !this.deps.toWorld(l.mover, l.mount, l.local[0], l.local[1], l.local[2], out)) {
        if (!inst) this.live.splice(i, 1);
        continue;
      }
      inst.pos[0] = out[0];
      inst.pos[1] = out[1];
      inst.pos[2] = out[2];
    }
    // spawn: every fourth frame
    this.count++;
    if ((this.count & 3) === 0) {
      for (const w of weapons) {
        const t = this.deps.rand();
        const local: V3 = [
          w.f1[0] + (w.f2[0] - w.f1[0]) * t,
          w.f1[1] + (w.f2[1] - w.f1[1]) * t,
          w.f1[2] + (w.f2[2] - w.f1[2]) * t,
        ];
        if (!this.deps.toWorld(w.mover, w.mount, local[0], local[1], local[2], out)) continue;
        const h = this.deps.create(w.xi, [out[0], out[1], out[2]]);
        if (h > 0) {
          this.live.push({ h, mover: w.mover, mount: w.mount, local });
          this.stats.spawned++;
        }
      }
    }
    this.stats.live = this.live.length;
  }

  clear(): void {
    this.live.length = 0;
  }
}
