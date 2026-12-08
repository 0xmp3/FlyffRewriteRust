// The armour set glow (V15 `CMover::ProcessETC` -> `CreateAbilityOption_SetItemSFX`, `CSfxPartsLinkShoulder`; the user, 2026-12-08:
// "a blue glow based on the overall +N upgrade of your equipment, if you had all +6 but one piece +5, you'd get the +5 glow").
//
//   level      `GetSetItemClient`: the lowest `nOption & 0xFF` of the suit, gauntlets, boots and helmet (`PARTS_UPPER_BODY`,
//              `PARTS_HAND`, `PARTS_FOOT`, `PARTS_CAP`), at most 10; a missing or +0 part gives 0. Any armour counts, not only a set.
//   create     from +3, once per level (`MVRF_SETITEMSFX`): `XI_GEN_ITEM_SETITEM03..10` on the body points of {@link SET_LINKS}, plus
//              `XI_SETIEM_EFFECTHAND` on the hands from +8; each loops (`CreateSfx(..., -1)`)
//   end        `CSfxPartsLinkShoulder::Process`: the mover gone, or its level below 3 or changed (the next frame creates the new set)
//   place      `CSfxPartsLinkShoulder::Render` every frame: the bone's world position, `y - 0.05`, minus the effect's offset
//
// Not in the v5 source, but the January 2006 data has the effects (defines, `mdlDyna.inc`, `SFX/sfx_level03.sfx` ...): v6 had it.
// Not copied: the own player's effects hide in first person (`m_nZoomLevel`), and `TRANSPARENT_MODE` hides them.

import { XI_GEN_ITEM_SETITEM03, XI_SETIEM_EFFECTHAND } from '../../gen/defs/obj';

type V3 = [number, number, number];

/** `m_nPartsLink` of the original: the body point an effect sits on. */
export const enum Link {
  RShoulder = 0,
  LShoulder = 1,
  RElbow = 2,
  LElbow = 3,
  /** 60 % from the right shoulder to the right elbow. */
  RArm = 4,
  LArm = 5,
  /** Bone 2. */
  Body = 6,
  /** Bone 3. */
  Lower = 7,
  RHand = 8,
  LHand = 9,
  /** Bones 26 and 29. */
  RFoot = 26,
  LFoot = 29,
}

/** The bone of a point (`GetMatrixBone(n)`), for the points that are one bone. */
const BONE: Partial<Record<Link, number>> = {
  [Link.RShoulder]: 15,
  [Link.LShoulder]: 11,
  [Link.RElbow]: 16,
  [Link.LElbow]: 12,
  [Link.Body]: 2,
  [Link.Lower]: 3,
  [Link.RFoot]: 26,
  [Link.LFoot]: 29,
};

/** One effect of a level: the point, `m_v3Offset.y`, the scale (`SetScale`; the effect's own when absent), the hand effect. */
export interface SetLink {
  readonly link: Link;
  readonly offset?: number;
  readonly scale?: readonly [number, number, number];
  readonly hand?: true;
}

const S = (link: Link, offset?: number): SetLink =>
  offset === undefined ? { link } : { link, offset };
const SHOULDERS = [S(Link.RShoulder), S(Link.LShoulder)];
const ARMS = [S(Link.RArm), S(Link.LArm)];
const ELBOWS = [S(Link.RElbow, 0.1), S(Link.LElbow, 0.1)];
const HANDS = [S(Link.RHand, 0.1), S(Link.LHand, 0.1)];

/** `CreateAbilityOption_SetItemSFX`, level by level (index = the level). */
export const SET_LINKS: Readonly<Record<number, readonly SetLink[]>> = {
  3: [S(Link.RShoulder, 0.1), S(Link.LShoulder, 0.1)],
  4: [{ link: Link.Body, scale: [3, 3, 3] }],
  5: [S(Link.RShoulder, 0.1), S(Link.LShoulder, 0.1), ...ARMS],
  6: [...SHOULDERS, ...ARMS, ...ELBOWS],
  7: [...SHOULDERS, ...ARMS, ...ELBOWS, ...HANDS],
  8: [...SHOULDERS, ...ARMS, ...ELBOWS, ...HANDS, { link: Link.LHand, offset: 0.2, hand: true }],
  9: [
    ...SHOULDERS,
    ...ARMS,
    ...ELBOWS,
    ...HANDS,
    { link: Link.RFoot, scale: [1.5, 1.5, 1.5] },
    { link: Link.LFoot, scale: [1.5, 1.5, 1.5] },
    { link: Link.LHand, offset: 0.2, hand: true },
  ],
  10: [
    ...SHOULDERS,
    ...ARMS,
    { link: Link.Body, scale: [3, 4.5, 3] },
    { link: Link.Lower, scale: [3, 3, 3] },
    ...HANDS,
    S(Link.RElbow),
    S(Link.LElbow),
    S(Link.RFoot),
    S(Link.LFoot),
    { link: Link.RHand, offset: 0.2, hand: true },
    { link: Link.LHand, offset: 0.2, hand: true },
  ],
};

/** `GetSetItemClient` from the four parts' option words (`undefined` = not worn). */
export function setLevel(options: readonly (number | undefined)[]): number {
  let level = 10;
  for (const o of options) {
    const v = (o ?? 0) & 0xff;
    if (v === 0) return 0;
    if (v < level) level = v;
  }
  return level;
}

/** The effect id of a link at a level. */
export function setSfx(level: number, l: SetLink): number {
  return l.hand ? XI_SETIEM_EFFECTHAND : XI_GEN_ITEM_SETITEM03 + (level - 3);
}

export interface SetGlowDeps {
  /** A new looping effect of `mover` at `pos` (LH); its handle. */
  create(xi: number, mover: number, pos: V3): number;
  remove(h: number): void;
  /** The live instance of a handle, `undefined` once it ended. */
  instance(
    h: number,
  ): { pos: [number, number, number]; scale: [number, number, number] } | undefined;
  /** The world position (LH) of bone `bone` of `mover`. */
  bonePos(mover: number, bone: number, out: V3): boolean;
  /** The world position (LH) of a hand (0 right, 1 left). */
  handPos(mover: number, hand: 0 | 1, out: V3): boolean;
}

interface Worn {
  level: number;
  readonly fx: { readonly h: number; readonly link: SetLink }[];
}

/** The set glows of all players; `frame` once per rendered frame with each player's level. */
export class SetGlows {
  private readonly worn = new Map<number, Worn>();
  /** `levels`: players from +3 in view this frame; `movers`: those with effects. */
  readonly stats = { created: 0, live: 0, movers: 0, levels: 0 };

  constructor(private readonly deps: SetGlowDeps) {}

  frame(levels: ReadonlyMap<number, number>): void {
    this.stats.levels = levels.size;
    for (const [mover, w] of this.worn) {
      const level = levels.get(mover) ?? 0;
      if (level === w.level) continue;
      for (const f of w.fx) this.deps.remove(f.h);
      this.worn.delete(mover);
    }
    const p: V3 = [0, 0, 0];
    for (const [mover, level] of levels) {
      if (level < 3 || this.worn.has(mover)) continue;
      const links = SET_LINKS[Math.min(level, 10)];
      if (!links) continue;
      const fx: Worn['fx'] = [];
      if (!this.deps.bonePos(mover, 15, p)) continue; // no pose yet: the next frame
      for (const link of links) {
        if (!this.place(mover, link, p)) continue;
        const h = this.deps.create(setSfx(level, link), mover, [p[0], p[1], p[2]]);
        const inst = this.deps.instance(h);
        if (!inst) continue;
        if (link.scale) {
          inst.scale[0] = link.scale[0];
          inst.scale[1] = link.scale[1];
          inst.scale[2] = link.scale[2];
        }
        fx.push({ h, link });
        this.stats.created++;
      }
      this.worn.set(mover, { level, fx });
    }
    let live = 0;
    for (const [mover, w] of this.worn) {
      let alive = 0;
      for (const f of w.fx) {
        const inst = this.deps.instance(f.h);
        if (!inst) continue;
        alive++;
        if (!this.place(mover, f.link, p)) continue;
        inst.pos[0] = p[0];
        inst.pos[1] = p[1];
        inst.pos[2] = p[2];
        live++;
      }
      // the system dropped them all (a teleport clears the effects; the mover left and came back): the next frame creates them anew
      if (alive === 0) this.worn.delete(mover);
    }
    this.stats.live = live;
    this.stats.movers = this.worn.size;
  }

  /** `CSfxPartsLinkShoulder::Render`'s position of a link. */
  private place(mover: number, l: SetLink, out: V3): boolean {
    const d = this.deps;
    let ok: boolean;
    if (l.link === Link.RHand || l.link === Link.LHand) {
      ok = d.handPos(mover, l.link === Link.RHand ? 0 : 1, out);
    } else if (l.link === Link.RArm || l.link === Link.LArm) {
      const a: V3 = [0, 0, 0];
      const b: V3 = [0, 0, 0];
      const right = l.link === Link.RArm;
      ok = d.bonePos(mover, right ? 15 : 11, a) && d.bonePos(mover, right ? 16 : 12, b);
      if (ok) {
        for (let i = 0; i < 3; i++) out[i] = (a[i] ?? 0) + ((b[i] ?? 0) - (a[i] ?? 0)) * 0.6;
      }
    } else {
      const bone = BONE[l.link];
      ok = bone !== undefined && d.bonePos(mover, bone, out);
    }
    if (!ok) return false;
    out[1] -= 0.05 + (l.offset ?? 0);
    return true;
  }

  clear(): void {
    for (const w of this.worn.values()) for (const f of w.fx) this.deps.remove(f.h);
    this.worn.clear();
  }
}
