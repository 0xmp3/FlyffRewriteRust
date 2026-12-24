// ours: the buffs of the selected target, under its gauge (retail V15 `CWndWorld::RenderMoverBuff`, `_Interface/WndWorld.cpp:10827`,
// called by `RenderSelectObj`, `:2928`): any mover the target frame shows, a player, a bot or a monster. Upstream keeps the buff sets of
// the others (`features/buffs`), but drew only the own ones.
//
// As in retail: 24 px pictures at alpha 192, eight to a row, the first at (width - 200) / 2 + 4, 44; they pulse in the last 20 seconds
// (targetBuffs.css); charged and housing items are left out. The tooltip has the name, the description and the time left, or without a time the effects.
// A player under Dark Illusion shows none, except to a game master (`bSkip`; `TRANSPARENT_MODE` is the frame's to know).
//
// Not as in retail:
//   - its `%.2d:%.2d` drops the hours of a buff of an hour or more ("00:12" for 2:00:12); here they are shown, as for the own buffs;
//   - an icon takes the mouse (upstream's rule for the own buff icons): a click on it does not walk the character, and the wheel, the
//     right button and a drop do not reach the world either.
// Left out: the one icon for all experience scrolls (`bExpRander`). Every such scroll of V15 is charged, so retail never draws one.

import type { ClientContext } from '../../app/context';
import type { HandlerModule } from '../../app/features';
import { fullUi } from '../../features/common/module';
import { type Buff, remainOf } from '../../features/buffs/buffSet';
import { buffsOf } from '../../features/buffs/buffsModule';
import { buffIconPath, buffProp, type DisplayEnv } from '../../features/buffs/display';
import { clockText, spanOfMs } from '../../features/buffs/format';
import { nameColor, type TooltipEnv } from '../../features/buffs/tooltips';
import { BUFF_EQUIP, BUFF_ITEM, BUFF_ITEM2, BUFF_SKILL } from '../../features/buffs/types';
import { AUTH_GAMEMASTER } from '../../features/hud/targetFrame/model';
import { addProbeMember } from '../../features/common/probe';
import { statusOf } from '../../features/hud/status/statusModule';
import { putDestParam } from '../../features/tooltip/dst';
import { ESSTY, RichBuilder } from '../../features/tooltip/rich';
import { DST_GIFTBOX } from '../../gen/defs/attribute';
import {
  II_SYS_SYS_SCR_AMPES,
  II_SYS_SYS_SCR_RETURN,
  II_SYS_SYS_SCR_SMELPROT,
  II_SYS_SYS_SCR_SMELPROT2,
  II_SYS_SYS_SCR_SMELPROT3,
  II_SYS_SYS_SCR_SMELPROT4,
  II_SYS_SYS_SCR_SMELTING,
  II_SYS_SYS_SCR_SMELTING2,
  II_SYS_SYS_SCR_SUPERSMELTING,
} from '../../gen/defs/item';
import { IK1_HOUSING, IK3_EGG, IK3_PET } from '../../gen/defs/itemkind';
import { SI_ACR_SUP_DARKILLUSION } from '../../gen/defs/skill';
import type { Point } from '../../ui/layout/geometry';
import type { RichRun } from '../../ui/text/markup';
import type { BuffActions, BuffHudIcon } from '../../ui/windows/itemuse/ports';
import { APP_BUFF_STRIP, WndBuffStrip } from '../../ui/windows/itemuse/WndBuffStrip';
import './targetBuffs.css';

/** The key of the window: a second one of the world strip's kind. */
const KEY = 'target';
/** `nIconSize`. */
const SIZE = 24;
const PER_ROW = 8;
const TOP = 44;
/** `dwSkillTime` -1. */
const NO_TIME = 0xffffffff;
const BLACK = 0xff000000;

/** `bTime = FALSE`: their tooltip shows the effects, not the time. */
const TIMELESS = new Set<number>([
  II_SYS_SYS_SCR_AMPES,
  II_SYS_SYS_SCR_SMELPROT,
  II_SYS_SYS_SCR_SMELPROT2,
  II_SYS_SYS_SCR_SMELPROT3,
  II_SYS_SYS_SCR_SMELPROT4,
  II_SYS_SYS_SCR_SMELTING,
  II_SYS_SYS_SCR_SMELTING2,
  II_SYS_SYS_SCR_RETURN,
  II_SYS_SYS_SCR_SUPERSMELTING,
]);

/** Does retail draw this buff on a target: it has a picture in `m_pBuffTexture`, and is no charged or housing item. */
function shown(env: DisplayEnv, b: Buff): boolean {
  if (b.type === BUFF_SKILL) return true;
  const p = env.item(b.id);
  if (!p) return false;
  const loaded =
    p.skill_time !== NO_TIME ||
    p.dest_param.includes(DST_GIFTBOX) ||
    p.item_kind3 === IK3_EGG ||
    p.item_kind3 === IK3_PET;
  if (!loaded) return false;
  if (b.type !== BUFF_ITEM && b.type !== BUFF_ITEM2) return true;
  return p.charged === 0 && p.item_kind1 !== IK1_HOUSING;
}

/** The icons of the target `id` in a view of `width`; the key is `target:id:type:buff` (the pulse goes by its first word). */
function targetIcons(
  env: DisplayEnv,
  id: number,
  buffs: readonly Buff[],
  width: number,
): BuffHudIcon[] {
  // (the picture of the first tier: retail looks a pet up by its item id alone)
  const pictures: DisplayEnv = { ...env, petIconTier: () => 0 };
  const left = Math.trunc((width - 200) / 2) - 20 + SIZE;
  const out: BuffHudIcon[] = [];
  for (const b of buffs) {
    const icon = shown(env, b) ? buffIconPath(pictures, b) : null;
    if (icon === null) continue;
    const n = out.length;
    out.push({
      key: `target:${String(id)}:${String(b.type)}:${String(b.id)}`,
      icon,
      x: left + (n % PER_ROW) * SIZE,
      y: TOP + Math.trunc(n / PER_ROW) * SIZE,
      alpha: 192,
      flash: b.total > 0 && remainOf(b, env.now()) < 20_000,
      evil: false,
      size: SIZE,
      tipSize: SIZE,
      timer: '',
      timerColor: 0,
      timerFont: 'text',
      timerShadow: false,
      timerDx: 0,
      timerDy: 0,
    });
  }
  return out;
}

function targetTooltip(env: TooltipEnv, b: Buff): RichRun[] | null {
  const p = buffProp(env, b);
  if (!p) return null;
  const rb = new RichBuilder();
  // (`nameColor` has a blue of its own for the feed pockets, which are charged: never here)
  rb.add(p.name, nameColor(p), ESSTY.BOLD);
  rb.add(`\n${p.description}`, BLACK);
  if (b.total > 0 && b.type !== BUFF_EQUIP && !TIMELESS.has(b.id)) {
    rb.add(`\n${clockText(spanOfMs(remainOf(b, env.now())))}`, BLACK);
    return rb.runs;
  }
  const [d, v] = [p.dest_param, p.adj_param_val];
  rb.addRuns(putDestParam(d[0], d[1], v[0], v[1], env.text));
  rb.addRuns(putDestParam(d[2], 0, v[2], 0, env.text));
  const add = b.type === BUFF_SKILL ? env.addSkill(p.sub_define, b.level) : undefined;
  if (add) {
    const [ad, av] = [add.dest_param, add.adj_param_val];
    rb.addRuns(putDestParam(ad[0], ad[1], av[0], av[1], env.text));
  }
  return rb.runs;
}

/** The world strip's window with the target's icons in it. */
class WndTargetBuffs extends WndBuffStrip {
  #pt: Point | null = null;
  #over: string | null = null;
  #at = 0;

  /** Retail builds the tooltip in every frame: under a pointer at rest the time runs, and the buff or the target may change. */
  override process(now: number): void {
    super.process(now);
    const over = this.#pt && this.iconAt(this.#pt);
    if (this.#pt && (over !== this.#over || (over !== null && now - this.#at >= 1000))) {
      this.#over = over;
      this.#at = now;
      super.onMouseMove(this.#pt);
    }
  }

  override onMouseMove(pt: Point): void {
    this.#pt = pt;
    this.#over = this.iconAt(pt);
    super.onMouseMove(pt);
  }

  override onMouseLeave(): void {
    this.#pt = null;
    this.#over = null;
    super.onMouseLeave();
  }
}

function register(ctx: ClientContext): void {
  /** The target that the frame shows: `RenderSelectObj` draws the buffs with the gauge, and not without it. */
  const target = (): { id: number; buffs: readonly Buff[] } | null => {
    const id = statusOf(ctx)?.target.model?.id;
    const buffs = buffsOf(ctx);
    if (id === undefined || !buffs) return null;
    const set = ctx.entities.get(id)?.isSelf === true ? buffs.own() : buffs.of(id);
    const hidden = set?.has(BUFF_SKILL, SI_ACR_SUP_DARKILLUSION) === true;
    if (hidden && ctx.stores.selfStore.getState().authority < AUTH_GAMEMASTER) return null;
    return { id, buffs: set?.list() ?? [] };
  };
  const icons = (width: number): BuffHudIcon[] => {
    const t = target();
    const env = buffsOf(ctx)?.tip;
    return t && env ? targetIcons(env, t.id, t.buffs, width) : [];
  };
  const tooltip = (key: string): RichRun[] | null => {
    const [id, type, buff] = key.split(':').slice(1).map(Number);
    const t = target();
    const env = buffsOf(ctx)?.tip;
    const b = t?.id === id ? t?.buffs.find((o) => o.type === type && o.id === buff) : undefined;
    return b && env ? targetTooltip(env, b) : null;
  };
  const actions: BuffActions = {
    hud: (width) => ({ icons: icons(width), cast: null }),
    status: { get: () => ({ icons: [] }), subscribe: () => () => undefined },
    tooltip,
    activate: () => undefined,
    mode: () => 0,
    setMode: () => undefined,
    subscribe: () => () => undefined,
  };
  // the window is there while there is something to show
  ctx.tickSystems.register('ours.targetBuffs', () => {
    const ui = fullUi(ctx);
    if (!ui) return;
    const want = ctx.machine.screen.s === 'InGame' && (target()?.buffs.length ?? 0) > 0;
    if (want === (ui.wm.get(APP_BUFF_STRIP, KEY) !== null)) return;
    if (want) {
      ui.wm.open(APP_BUFF_STRIP, () => new WndTargetBuffs({ actions, tooltip: ui.tooltip }), KEY);
    } else ui.wm.close(APP_BUFF_STRIP, KEY);
  });
  // what the window drew last (the harness's scenario `target-buffs`)
  addProbeMember(ctx, 'targetBuffs', () => {
    const w = fullUi(ctx)?.wm.get(APP_BUFF_STRIP, KEY) as WndTargetBuffs | null | undefined;
    return (w?.hud.icons ?? []).map((i) => ({ key: i.key, icon: i.icon, x: i.x, y: i.y }));
  });
}

export const targetBuffsModule: HandlerModule = { id: 'ours.targetBuffs', register };
