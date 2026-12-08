// The Playerbots window (a custom addition of the fork, session 49, `features.bot_window`; server: `flyff-bot` `playerbots/desk.rs`).
//
//   start menu "Playerbots"      opens the window (APP_PLAYERBOTS, a code layout); it asks `BotListReq` and again every 3 s while open
//   the player menu "Playerbot"  on a bot: opens the window with that bot selected (`MMI_PLAYERBOT`)
//   order buttons                `BotOrderReq` (summon, inv, follow, stay, attack, buff me, heal, rez, leave); "Add friend" is the
//                                messenger's request by name, "Whisper" starts `/whisper <bot> ` in the chat window
//   BotListNtf                   the window's rows; every list also teaches the player menu which players are bots (an online list
//                                is asked every 30 s in the world, so the menu knows them before the window was opened)

import { create } from '@bufbuild/protobuf';
import { BotListReqSchema, BotOrderReqSchema } from '../../gen/proto/flyff/v1/gm_pb';
import type { AppletEntry } from '../../ui/wm/applets';
import {
  APP_PLAYERBOTS,
  type BotRowView,
  PLAYERBOTS_LAYOUT,
  WndPlayerbots,
} from '../../ui/windows/playerbots/WndPlayerbots';
import { EntityKind } from '../../game/entities';
import { addProbeMember } from '../common/probe';
import { type FeatureContext, type FeatureModule, fullUi } from '../common/module';
import { MMI_PLAYERBOT } from '../npc/menu';
import { menuOf } from '../npc/menuModule';

/** The applet row (start menu, taskbar, `/open WndPlayerbots`). */
export const PLAYERBOTS_APPLET: AppletEntry = {
  app: APP_PLAYERBOTS,
  keyword: 'WndPlayerbots',
  icon: 'Icon_Troupe.dds',
  tooltipTid: null,
  tooltipText: 'Playerbots',
  hotkey: null,
  feature: 'bot_window',
};

/** The window asks again this often while it is open (ms). */
const REFRESH_MS = 3000;
/** The online list that teaches the player menu, this often in the world (ms). */
const LEARN_MS = 30_000;

export const playerbotsModule: FeatureModule = {
  id: 'playerbots',
  milestone: 8,
  register(fc) {
    registerPlayerbots(fc);
  },
};

function registerPlayerbots(fc: FeatureContext): void {
  const ctx = fc.app;
  const on = (): boolean => ctx.features.features.bot_window;
  const bots = new Set<string>();
  let lastAsk = 0;
  let lastLearn = -LEARN_MS;
  let lastNote = '';
  let pendingSelect: string | null = null;

  const ask = (scope: number, order?: { bots: string[]; words: string }): void => {
    lastAsk = performance.now();
    if (order) {
      fc.net.send({
        case: 'botOrderReq',
        value: create(BotOrderReqSchema, { bots: order.bots, words: order.words, scope }),
      });
    } else {
      fc.net.send({ case: 'botListReq', value: create(BotListReqSchema, { scope }) });
    }
  };

  const window = (): WndPlayerbots | null => {
    const w = fullUi(ctx)?.wm.get(APP_PLAYERBOTS);
    return w instanceof WndPlayerbots ? w : null;
  };

  const installed = new WeakSet<object>();
  const ensureUi = (): void => {
    const ui = fullUi(ctx);
    if (!ui || installed.has(ui)) return;
    installed.add(ui);
    ui.registry.addCodeLayout(PLAYERBOTS_LAYOUT);
    ui.wm.applets.register({
      app: APP_PLAYERBOTS,
      entry: PLAYERBOTS_APPLET,
      factory: () =>
        new WndPlayerbots({
          ask,
          addFriend: (name) => {
            fc.net.send({
              case: 'addFriendNameRequestReq',
              value: { $typeName: 'flyff.v1.AddFriendNameRequestReq', name },
            });
          },
          whisper: (name) => {
            const chat = ui.chat.chatWindow();
            if (!chat) return;
            chat.edit.setString(`/whisper ${name} `);
            chat.edit.setFocus();
            chat.edit.caretToEnd();
          },
        }),
    });
  };

  const open = (select: string | null): void => {
    const ui = fullUi(ctx);
    if (!ui || !on()) return;
    ensureUi();
    const w = ui.wm.open(APP_PLAYERBOTS);
    if (w instanceof WndPlayerbots && select !== null) w.select(select);
    else pendingSelect = select;
  };

  fc.net.on('botListNtf', (m) => {
    for (const r of m.rows) bots.add(r.name);
    if (m.note !== '') lastNote = m.note;
    const rows: BotRowView[] = m.rows.map((r) => ({
      name: r.name,
      level: r.level,
      className: r.className,
      kind: r.kind,
      online: r.online,
      place: r.place,
      inParty: r.inParty,
      friend: r.friend,
      partyMin: r.partyMin,
      distance: r.distance,
    }));
    const w = window();
    if (!w) return;
    if (pendingSelect !== null) {
      w.select(pendingSelect);
      pendingSelect = null;
    }
    w.setList(m.scope, rows, m.note);
  });

  ctx.tickSystems.register('playerbots', () => {
    ensureUi();
    if (!on() || ctx.machine.screen.s !== 'InGame') return;
    const now = performance.now();
    const w = window();
    if (w && now - lastAsk > REFRESH_MS) ask(w.scope);
    if (!w && now - lastLearn > LEARN_MS) {
      lastLearn = now;
      ask(1);
    }
  });
  ctx.machine.subscribe(ensureUi);
  ensureUi();

  // the player menu: "Playerbot" on a bot opens the window with it selected
  const menu = menuOf(ctx);
  menu?.addPlayerEnv((targetId) => {
    const rec = ctx.entities.get(targetId);
    const name = rec?.kind === EntityKind.Player ? (rec.visual?.name ?? '') : '';
    return { playerbot: on() && name !== '' && bots.has(name) };
  });
  menu?.registerAction(MMI_PLAYERBOT, ({ targetId }) => {
    const name = ctx.entities.get(targetId)?.visual?.name ?? null;
    open(name);
  });

  addProbeMember(ctx, 'playerbots', () => {
    const w = window();
    return {
      enabled: on(),
      known: [...bots].sort(),
      open: w !== null,
      scope: w?.scope ?? null,
      selected: w?.selected ?? null,
      rows: w?.rows.map((r) => `${r.name} Lv${String(r.level)} ${r.className} ${r.place}`) ?? [],
      note: lastNote,
    };
  });
}
