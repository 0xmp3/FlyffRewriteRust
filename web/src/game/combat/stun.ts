// The stun state of the movers around the player (Plan/41 section 19.3, WP-REND-34; DPClient.cpp:15016 `OnSetStun`,
// MoverParam.cpp:2047 `CMover::SetStun`, MoverRender.cpp:1285-1330 `RenderChrState`).
//
// `SetStun` (S2C, audience "near including self") says `duration_ms > 0`: the mover is stunned for that long, `0`: the stun
// ended. The world renderer's overlay draws the stun icon (the dialog emoticon `DLGEMOT_STUN`, alpha 220) above a player for as
// long as `stunOf(ctx).isStunned(objId, now)` holds; `app/overlayHost.ts` asks with `ctx.now()`, the clock this handler stamped
// the stun with.
//
// The server sends `SetStun` only when the stun took, so the rank and immunity refusals of the client's `SetStun`
// (`RANK_SUPER`, `RANK_MIDBOSS`, `DST_IMMUNITY & CHS_STUN`) need no client rule. A stun that comes from a BUFF's `DST_CHRSTATE` on
// ANOTHER player is not shown: the client evaluates no foreign DST (RESUME, doc 41 section 19.3).
//
// ours (B192): the own character enters the stun, as retail's (`OnSetStun` -> `SetStun` -> `OBJMSG_STUN`): its sim then refuses walking,
// turning, jumping and attacks, and its reports carry the stun. A skill's stun ends with `ResetDestParam(DST_CHRSTATE, CHS_STUN)`, any
// other with `SetStun` 0. The copies of other players stay out of it: the state of a relayed report would end their stun, not its lock.

import type { ClientContext } from '../../app/context';
import { CHS_STUN, DST_CHRSTATE } from '../../gen/defs/attribute';
import { Phase } from '../../net/registry';
import { worldRuntime } from '../world/runtime';
import { OBJMSG } from './constants';

const OWNER = 'stun';

/** Who is stunned, until when (the context clock, ms). */
export interface StunTable {
  /** `true` while `nowMs` is before the end of the stun of `objId`. */
  isStunned(objId: number, nowMs: number): boolean;
  /** The end of the stun in ms of the context clock, `undefined` for a mover that is not stunned. */
  untilOf(objId: number): number | undefined;
  /** Movers with a stun entry (probe, tests). */
  readonly size: number;
  /** Starts a stun of `durationMs` (> 0) from `nowMs`; `0` ends it. */
  set(objId: number, durationMs: number, nowMs: number): void;
  delete(objId: number): void;
  clear(): void;
}

function createStunTable(): StunTable {
  const until = new Map<number, number>();
  return {
    isStunned: (objId, nowMs) => {
      const end = until.get(objId);
      return end !== undefined && nowMs < end;
    },
    untilOf: (objId) => until.get(objId),
    get size() {
      return until.size;
    },
    set(objId, durationMs, nowMs) {
      if (durationMs > 0) until.set(objId, nowMs + durationMs);
      else until.delete(objId);
    },
    delete: (objId) => {
      until.delete(objId);
    },
    clear: () => {
      until.clear();
    },
  };
}

const tables = new WeakMap<ClientContext, StunTable>();

/** The stun table of a context (created on first use). */
export function stunOf(ctx: ClientContext): StunTable {
  let t = tables.get(ctx);
  if (!t) {
    t = createStunTable();
    tables.set(ctx, t);
  }
  return t;
}

/**
 * Registers the `SetStun` handler (Feature phase) and the cleanup: a stun dies with its entity and with the world.
 * Called from `registerCombatHandlers`.
 */
export function registerStunHandlers(ctx: ClientContext): void {
  const { registry } = ctx.net;
  const table = stunOf(ctx);
  // ours: see the header. The parameters go first: the sim leaves a stun whose `CHS_STUN` is not on
  const setOwn = (objId: number, frame: number, on: boolean): void => {
    const self = ctx.entities.self();
    if (!self || (objId !== 0 && objId !== self.objId)) return;
    const written = worldRuntime(ctx).params.setStunned(self.objId, on);
    if (on && written) ctx.sim.cmd.act(self.objId, frame, OBJMSG.STUN, [0, 0, 0, 0, 0], false);
  };
  registry.on('setStun', Phase.Sim, OWNER, (objId, m, mctx) => {
    setOwn(objId, mctx.serverFrame, m.durationMs > 0);
  });
  registry.on('resetDestParam', Phase.Sim, OWNER, (objId, m, mctx) => {
    if (m.dst !== DST_CHRSTATE || (m.adj & CHS_STUN) === 0) return;
    setOwn(objId, mctx.serverFrame, false);
    table.delete(objId === 0 ? (ctx.entities.self()?.objId ?? 0) : objId); // the icon of a stun that ends early
  });
  registry.on('setStun', Phase.Feature, OWNER, (objId, m) => {
    table.set(objId, m.durationMs, ctx.now());
  });
  ctx.entities.onRemove((rec) => {
    table.delete(rec.objId);
  });
  // a new world (`Replace`, the join of another world): the objects of the old one are gone
  registry.on('replace', Phase.Core, OWNER, () => {
    table.clear();
  });
  registry.on('worldReadInfo', Phase.Core, OWNER, () => {
    table.clear();
  });
}
