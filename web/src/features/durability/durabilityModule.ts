// Durability, the v6 system (`gameplay.v6_durability`, always before v7; rules: crates/flyff-rules/src/durability.rs; server: crates/flyff-game/src/item/durability.rs): the smith's menu entry
// (`MMI_REPAIR`, v5 `WndWorld.cpp:2361-2422`), the repair window, and the own stats that follow the worn items. The tooltip line is
// `features/tooltip/sections/durability.ts`.

import { create } from '@bufbuild/protobuf';
import { IK2_ARMORETC, IK2_WEAPON_HAND } from '../../gen/defs/itemkind';
import { MMI_REPAIR } from '../../gen/defs/neuz';
import {
  APP_BANK_PASSWORD,
  APP_BEAUTY_SHOP_EX,
  APP_BEAUTY_SHOP_SKIN,
  APP_COMMON_BANK,
  APP_CONFIRM_BANK,
  APP_INVENTORY,
  APP_REPAIR,
  APP_SHOPEX,
  APP_TRADE,
  APP_VENDOREX,
} from '../../gen/defs/resdata';
import {
  TID_GAME_REPAIR_DONOT,
  TID_GAME_REPAIR_EQUIP,
  TID_GAME_REPAIR_FULLENDURANCE,
  TID_GAME_REPAIR_NO,
  TID_GAME_REPAIR_NOTENOUGHPENYA,
  TID_GAME_REPAIR_STILL,
  TID_GAME_REPAIR_TAKEBANK,
  TID_GAME_REPAIR_TAKEBEAUTY,
  TID_GAME_REPAIR_TAKESHOP,
  TID_GAME_REPAIR_TAKETRADE,
  TID_GAME_REPAIR_TRADEING,
} from '../../gen/defs/text';
import { RepairItemReqSchema } from '../../gen/proto/flyff/v1/inventory_pb';
import { v6Durability } from '../../game/versionFeatures';
import { setWornDurability } from '../../game/rules/selfStats';
import { peekRulesRuntime } from '../../game/rules/runtime';
import type { RepairRequest, WndRepair } from '../../ui/windows/upgrade';
import { sysChat } from '../common/text';
import { type FeatureContext, type FeatureModule, fullUi } from '../common/module';
import { addProbeMember } from '../common/probe';
import { inventoryOf } from '../inventory';
import { menuOf } from '../npc/menuModule';
import { percentOf, repairCost } from './rules';

/** What must not be open, in v5's order, and what the player reads. */
const BLOCKERS: readonly (readonly [app: number, tid: number])[] = [
  [APP_COMMON_BANK, TID_GAME_REPAIR_TAKEBANK],
  [APP_CONFIRM_BANK, TID_GAME_REPAIR_TAKEBANK],
  [APP_BANK_PASSWORD, TID_GAME_REPAIR_TAKEBANK],
  [APP_TRADE, TID_GAME_REPAIR_TAKETRADE],
  [APP_SHOPEX, TID_GAME_REPAIR_TAKESHOP],
  [APP_BEAUTY_SHOP_EX, TID_GAME_REPAIR_TAKEBEAUTY],
  [APP_BEAUTY_SHOP_SKIN, TID_GAME_REPAIR_TAKEBEAUTY],
  [APP_VENDOREX, TID_GAME_REPAIR_TRADEING],
  [APP_REPAIR, TID_GAME_REPAIR_STILL],
];

function registerDurability(fc: FeatureContext): void {
  const ctx = fc.app;
  const inv = inventoryOf(ctx);
  if (!inv) return;
  const active = (): boolean => v6Durability(ctx.features.gameplay);
  const say = (tid: number): void => {
    sysChat(fc.texts, fc.chat, tid);
  };

  // ---- the own stats ---------------------------------------------------------------------------------------------------------------

  setWornDurability(ctx, (part) => {
    const it = active() ? inv.equipped(part) : null;
    return it ? { endurance: it.hitPoint, repairNumber: it.repairNumber } : undefined;
  });
  let worn = '';
  inv.store.subscribe(() => {
    if (!active()) return;
    const c = inv.state().container;
    let key = '';
    for (let part = 0; part < c.max - c.indexNum; part += 1) {
      const it = c.getEquip(part);
      if (it) key += `${String(part)}:${String(it.hitPoint)}:${String(it.repairNumber)}|`;
    }
    if (key === worn) return;
    worn = key;
    peekRulesRuntime(ctx)?.markSelfStatsDirty();
  });

  // ---- the window ------------------------------------------------------------------------------------------------------------------

  const costOf = (objId: number): number => {
    const it = inv.item(objId);
    const p = it ? ctx.data?.item(it.itemId) : undefined;
    return it && p ? repairCost(p.cost, percentOf(it.hitPoint, p.endurance)) : 0;
  };
  const cost = (ids: readonly number[]): number => ids.reduce((n, id) => n + costOf(id), 0);

  const request: RepairRequest = {
    accept: (objId, listed) => {
      const it = inv.item(objId);
      const p = it ? ctx.data?.item(it.itemId) : undefined;
      if (!it || !p) return null;
      if (inv.state().container.isEquip(objId)) {
        say(TID_GAME_REPAIR_EQUIP);
        return null;
      }
      if (p.item_kind2 < IK2_WEAPON_HAND || p.item_kind2 > IK2_ARMORETC) {
        say(TID_GAME_REPAIR_DONOT);
        return null;
      }
      if (percentOf(it.hitPoint, p.endurance) >= 100) {
        say(TID_GAME_REPAIR_FULLENDURANCE);
        return null;
      }
      if (ctx.stores.selfStore.getState().gold < cost([...listed, objId])) {
        say(TID_GAME_REPAIR_NOTENOUGHPENYA);
        return null;
      }
      return inv.itemView(it);
    },
    reserve: (objId, on) => {
      inv.setExtra(objId, on ? 1 : 0);
    },
    cost,
    send: (ids) => {
      if (ids.length === 0) {
        say(TID_GAME_REPAIR_NO);
        return false;
      }
      // legacy-send: SendRepairItem
      ctx.net.sender.send({
        case: 'repairItemReq',
        value: create(RepairItemReqSchema, { objIds: [...ids] }),
      });
      return true;
    },
  };

  const open = (): void => {
    const ui = fullUi(ctx);
    if (!ui || !active()) return;
    const busy = BLOCKERS.find(([app]) => ui.wm.isOpen(app));
    if (busy) {
      say(busy[1]);
      return;
    }
    if (!ui.wm.isOpen(APP_INVENTORY)) ui.wm.openApplet(APP_INVENTORY);
    ui.upgrade.openRepair(request);
  };
  menuOf(ctx)?.registerAction(MMI_REPAIR, open);

  // harness: fill the open window like drops from the bag, then press OK
  const wnd = (): WndRepair | null =>
    (fullUi(ctx)?.wm.get(APP_REPAIR) as WndRepair | null | undefined) ?? null;
  addProbeMember(ctx, 'repairWindow', () => {
    const w = wnd();
    return w && { items: w.items.flatMap((it) => (it ? [it.objId] : [])), cost: w.costText };
  });
  addProbeMember(
    ctx,
    'repairPlace',
    (slot: number, objId: number) => wnd()?.place(slot, objId) ?? false,
  );
}

export const durabilityModule: FeatureModule = {
  id: 'durability',
  milestone: 4,
  register: registerDurability,
};
