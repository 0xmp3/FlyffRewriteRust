// The EXP box of a death (`CI_EXPBOX`, before v9; server `world/ctrl/exp_box.rs`): the frame of a targeted box ("<name> exp box" and the
// time left over a full gauge, `WndWorld.cpp:2944-2996`) and its 10 s opening: the casting bar (`CMover::RenderCtrlCasting`,
// `MoverRender.cpp:2041`), given up by any movement (`WndWorld.cpp:8062`). The original asked for the name and the time
// (`SendExpBoxInfo`); here they come with the spawn.

import { create } from '@bufbuild/protobuf';
import type { ClientContext } from '../../../app/context';
import type { TextApi } from '../../../data';
import { EntityKind, type EntityRecord } from '../../../game/entities';
import { TID_GAME_EXPBOX_INFO, TID_GAME_EXP_COUTMSG0 } from '../../../gen/defs/text';
import { CtrlCoolTimeCancelSchema, type SpawnCtrl } from '../../../gen/proto/flyff/v1/world_pb';
import { RENDER_VIEW } from '../../../gen/sim/wire';
import type { FeatureContext } from '../../common/module';
import { addProbeMember } from '../../common/probe';
import { formatTid } from '../../common/text';
import { COLOR_MONSTER, GAUGE_TOP, GAUGE_WIDTH, type TargetFrameModel } from '../targetFrame/model';

/** `OBJSTA_STAND` of the move state (the low nibble). */
const STATE_MOVE_MASK = 0xff;
const OBJSTA_STAND = 0x01;

interface Opening {
  readonly startMs: number;
  readonly endMs: number;
  /** The character came to a stop since the opening began: only then a movement gives it up. */
  stood: boolean;
}
/** The server's character arrives a few frames before the drawn one: the last steps of the way do not count as a movement. */
const ARRIVAL_MS = 1500;
const openings = new WeakMap<ClientContext, Opening>();
/** When the spawn of a box arrived (its time left counts from there). */
const seen = new WeakMap<SpawnCtrl, number>();

/** `[elapsed, total]` of the running opening for the casting bar, `null` without one. */
export function expBoxGauge(ctx: ClientContext, nowMs: number): [number, number] | null {
  const o = openings.get(ctx);
  if (!o) return null;
  return [Math.min(nowMs, o.endMs) - o.startMs, o.endMs - o.startMs];
}

/** The own mover stands still (`IsState(OBJSTA_STAND)`); `true` when the sim has no state for it. */
function standing(ctx: ClientContext): boolean {
  const self = ctx.entities.self();
  const view = ctx.sim.view;
  if (!self || view?.valid !== true) return true;
  const i = view.indexOf(self.objId);
  if (i < 0) return true;
  const state = view.moversU32[i * RENDER_VIEW.MOVER_STRIDE + RENDER_VIEW.mover.state] ?? 0;
  return (state & STATE_MOVE_MASK) === OBJSTA_STAND;
}

export function registerExpBox(fc: FeatureContext): void {
  const ctx = fc.app;
  addProbeMember(ctx, 'expBox', () => expBoxGauge(ctx, ctx.now()));
  fc.net.on('spawnCtrl', (m) => {
    if (m.expOwner !== '') seen.set(m, ctx.now());
  });
  fc.net.on('expBoxCoolTime', (m) => {
    const now = ctx.now();
    openings.set(ctx, { startMs: now, endMs: now + m.timeMs, stood: false });
  });
  fc.net.on('expBoxCoolTimeCancel', () => {
    openings.delete(ctx);
  });
  // a new stay in a world: the server gave the opening up at the logout
  fc.net.on('spawnSelf', () => {
    openings.delete(ctx);
  });
  ctx.tickSystems.register('hud.expBox', () => {
    const o = openings.get(ctx);
    if (!o) return;
    if (standing(ctx)) {
      o.stood = true;
      return;
    }
    if (!o.stood && ctx.now() - o.startMs < ARRIVAL_MS) return;
    openings.delete(ctx);
    // legacy-send: SendCtrlCoolTimeCancel
    ctx.net.sender.send({
      case: 'ctrlCoolTimeCancel',
      value: create(CtrlCoolTimeCancelSchema, {}),
    });
  });
}

const two = (n: number): string => String(n).padStart(2, '0');

/** The frame of a targeted EXP box; `null` for every other object. */
export function expBoxFrame(
  ctx: ClientContext,
  rec: EntityRecord,
  texts: TextApi,
  width: number,
): TargetFrameModel | null {
  if (rec.kind !== EntityKind.Ctrl) return null;
  const m = rec.spawn as SpawnCtrl;
  if (m.expOwner === '') return null;
  const left = Math.max(0, m.expLeftMs - (ctx.now() - (seen.get(m) ?? ctx.now())));
  const s = Math.trunc(left / 1000);
  const x = Math.trunc((width - GAUGE_WIDTH) / 2);
  const y = GAUGE_TOP;
  const clock = `${two(Math.trunc(s / 3600))}:${two(Math.trunc(s / 60) % 60)}:${two(s % 60)}`;
  return {
    id: rec.objId,
    gauge: { x, y, width: GAUGE_WIDTH, fill: GAUGE_WIDTH },
    name: {
      text: formatTid(texts, TID_GAME_EXPBOX_INFO, [m.expOwner]),
      x: x + 50,
      y: y - 18,
      color: COLOR_MONSTER,
    },
    level: {
      text: `${texts.text(TID_GAME_EXP_COUTMSG0)} ${clock}`,
      x,
      y: y + 12,
      color: COLOR_MONSTER,
    },
    hp: null,
    jobIcon: null,
    elementIcon: null,
    tooltip: null,
    gmLine: null,
  };
}
