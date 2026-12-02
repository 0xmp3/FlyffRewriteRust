// The bounty board of the pre-v8 karma PK system (`gameplay.game_version < 8`; v5 `__NPP_050308`): the two menu entries of the
// "Guardian Master" (`MMI_INPUT_REWARD`, `MMI_SHOW_REWARD`; v5 src:_Interface/WndWorld.cpp:2917-2940), the three windows (`ui.bounty`) and the
// answers of the server (v5 src:Neuz/DPClient.cpp:6893-6944, 12064-12099). The server is crates/flyff-game/src/combat/pvp/bounty.rs.
//
//   * "Set a bounty" asks the server for the last killer (`WantedNameReq`): none -> TID_PK_REWARD_NO2; else the input window. Its Yes runs
//     `CheckWantedInfo` (a message, at most 20 characters, 1 000 .. 200 000 000 penya, the purse holds the bounty and the 10 % fee), asks
//     TID_PK_INPUT_TIMEWARN and sends `WantedGold`.
//   * "Bounty list" asks for the board (`WantedListReq`) and opens it; a double click on a row asks "check the position for 1 000 penya?"
//     and sends `WantedInfoReq`. The answer: same world -> the destination marker of the navigator (v5 drew a 3-D arrow for an hour) and
//     TID_PK_POINT_SAME; another world -> TID_PK_POINT_DIFFER (the English text has no slot for the world name v5 passed first: only the
//     coordinates go in); offline -> TID_GAME_NOTLOGIN.

import { create } from '@bufbuild/protobuf';
import type { ClientContext } from '../../../app/context';
import { MMI_INPUT_REWARD, MMI_SHOW_REWARD } from '../../../gen/defs/neuz';
import { APP_WANTED } from '../../../gen/defs/resdata';
import {
  TID_GAME_LACKMONEY,
  TID_GAME_NOTLOGIN,
  TID_GUILD_NOTICE_ERROR,
  TID_PK_DATA_SHOWTIME,
  TID_PK_INPUT_TIMEWARN,
  TID_PK_MONEY_RANGE,
  TID_PK_POINT_DIFFER,
  TID_PK_POINT_SAME,
  TID_PK_POINT_SHOW,
  TID_PK_REPU_INPUT,
  TID_PK_REWARD_NO2,
  TID_PK_WASTE_SHOW,
} from '../../../gen/defs/text';
import {
  WantedGoldSchema,
  WantedInfoReqSchema,
  WantedListReqSchema,
  WantedNameReqSchema,
} from '../../../gen/proto/flyff/v1/pvp_pb';
import type { WantedConfirmRequest, WantedRow } from '../../../ui/windows/bounty';
import { type FeatureContext, type FeatureModule, fullUi } from '../../common/module';
import { addProbeMember } from '../../common/probe';
import { formatTemplate } from '../../common/text';
import { menuOf } from '../../npc/menuModule';
import { navigatorOf } from '../../navigator/module';

/** `MIN_INPUT_REWARD` / `MAX_INPUT_REWARD` (definecommon.h). */
export const MIN_INPUT_REWARD = 1_000;
export const MAX_INPUT_REWARD = 200_000_000;
/** `WANTED_MSG_MAX`. */
export const WANTED_MSG_MAX = 20;
/** `REQ_WANTED_GOLD`: the price of a position. */
export const REQ_WANTED_GOLD = 1_000;

/** `MulDiv( nGold, 10, 100 )`. */
export const feeOf = (gold: number): number => Math.floor((gold * 10 + 50) / 100);

/** `CheckWantedInfo`: the text id of the first refusal (and its arguments), `null` when the bounty may go. */
export function checkWanted(
  gold: number,
  msg: string,
  purse: number,
): { tid: number; args: (string | number)[] } | null {
  if (msg === '') return { tid: TID_PK_REPU_INPUT, args: [] };
  if (Array.from(msg).length > WANTED_MSG_MAX) return { tid: TID_GUILD_NOTICE_ERROR, args: [] };
  if (!(gold >= MIN_INPUT_REWARD && gold <= MAX_INPUT_REWARD))
    return { tid: TID_PK_MONEY_RANGE, args: [MIN_INPUT_REWARD, MAX_INPUT_REWARD] };
  if (purse < gold + feeOf(gold)) return { tid: TID_GAME_LACKMONEY, args: [] };
  return null;
}

/** `CTime::Format` of the three fields `TID_PK_DATA_SHOWTIME` uses (`%H`, `%M`, `%S`). */
export function strftimeHms(template: string, unixSeconds: number): string {
  const d = new Date(unixSeconds * 1000);
  const two = (n: number): string => String(n).padStart(2, '0');
  return template
    .replace('%H', two(d.getHours()))
    .replace('%M', two(d.getMinutes()))
    .replace('%S', two(d.getSeconds()));
}

export const bountyModule: FeatureModule = {
  id: 'pvp',
  milestone: 5,
  register(fc) {
    registerBounty(fc);
  },
};

function registerBounty(fc: FeatureContext): void {
  const ctx: ClientContext = fc.app;
  const text = (tid: number): string => ctx.data?.text(tid) ?? fc.texts.text(tid);
  const upper = (line: string): void => {
    fullUi(ctx)?.msgbox.openUpper(line);
  };
  const stats = {
    names: 0,
    lists: 0,
    infos: 0,
    sentGold: 0,
    lastList: [] as WantedRow[],
    lastInfo: '',
  };

  const send = {
    name: () => {
      ctx.net.sender.send({ case: 'wantedNameReq', value: create(WantedNameReqSchema, {}) });
    },
    gold: (gold: number, msg: string) => {
      stats.sentGold += 1;
      ctx.net.sender.send({ case: 'wantedGold', value: create(WantedGoldSchema, { gold, msg }) });
    },
    list: () => {
      ctx.net.sender.send({ case: 'wantedListReq', value: create(WantedListReqSchema, {}) });
    },
    info: (name: string) => {
      ctx.net.sender.send({ case: 'wantedInfoReq', value: create(WantedInfoReqSchema, { name }) });
    },
  };

  const menu = menuOf(ctx);
  menu?.registerAction(MMI_INPUT_REWARD, () => {
    send.name();
  });
  menu?.registerAction(MMI_SHOW_REWARD, () => {
    fullUi(ctx)?.bounty.closeAll();
    send.list();
  });

  fc.net.on('wantedNameNtf', (m) => {
    stats.names += 1;
    const ui = fullUi(ctx);
    if (!ui) return;
    if (m.name === '') {
      ui.msgbox.open(text(TID_PK_REWARD_NO2));
      return;
    }
    ui.bounty.openInput({
      wanted: m.name,
      ok: (goldText, msg) => {
        const gold = Number.parseInt(goldText, 10) || 0;
        const refusal = checkWanted(gold, msg, ctx.stores.selfStore.getState().gold);
        if (refusal) {
          upper(formatTemplate(text(refusal.tid), refusal.args));
          return false;
        }
        ui.msgbox.confirm(text(TID_PK_INPUT_TIMEWARN), () => {
          send.gold(gold, msg);
        });
        return true;
      },
    });
  });

  /** The position query of a board row (`CWndWantedConfirm::SetInfo`). */
  const confirmOf = (row: WantedRow): WantedConfirmRequest => ({
    name: row.name,
    question: text(TID_PK_POINT_SHOW) + formatTemplate(text(TID_PK_WASTE_SHOW), [REQ_WANTED_GOLD]),
    yes: () => {
      send.info(row.name);
    },
  });
  /** The rows of the board last opened (the harness hook `bountyLocate` double-clicks one). */
  let shown: readonly WantedRow[] = [];

  fc.net.on('wantedListNtf', (m) => {
    stats.lists += 1;
    const ui = fullUi(ctx);
    if (!ui) return;
    const rows: WantedRow[] = m.entries.map((e) => ({
      name: e.name,
      gold: Number(e.gold),
      date: new Date(Number(e.endUnix) * 1000).toLocaleDateString(),
      msg: e.msg,
    }));
    stats.lastList = rows;
    shown = rows;
    ui.bounty.openList({
      titleSuffix: strftimeHms(text(TID_PK_DATA_SHOWTIME), Number(m.nowUnix)),
      rows,
      locate: (row) => {
        ui.bounty.openConfirm(confirmOf(row));
      },
    });
  });

  fc.net.on('wantedInfoNtf', (m) => {
    stats.infos += 1;
    if (!m.online) {
      stats.lastInfo = 'offline';
      upper(text(TID_GAME_NOTLOGIN));
      return;
    }
    const p = m.pos ?? { x: 0, y: 0, z: 0 };
    // `%.2f` (the template substitution takes the arguments as they are)
    const coords = [p.x.toFixed(2), p.y.toFixed(2), p.z.toFixed(2)];
    if (m.worldId === ctx.stores.worldStore.getState().worldId) {
      navigatorOf(ctx)?.destination.set(p.x, p.z);
      stats.lastInfo = 'same';
      upper(formatTemplate(text(TID_PK_POINT_SAME), coords));
    } else {
      stats.lastInfo = 'differ';
      upper(formatTemplate(text(TID_PK_POINT_DIFFER), coords));
    }
  });

  addProbeMember(ctx, 'bounty', () => ({ ...stats }));
  // harness: what a double click on row `i` of the open board does (the position query window)
  addProbeMember(ctx, 'bountyLocate', (i: number) => {
    const row = shown[i];
    const ui = fullUi(ctx);
    if (!row || !ui?.bounty.isOpen(APP_WANTED)) return false;
    ui.bounty.openConfirm(confirmOf(row));
    return true;
  });
}
