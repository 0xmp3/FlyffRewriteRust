// The karma trial offer of the pre-v8 PK system (`gameplay.game_version < 8`; v5 `CWndRecoverChao`, src:_Interface/WndField.cpp:8687-8760,
// opened by `OnResurrection` / `OnRevivalLodestar` / `OnRevivalLodelight`, src:_Network/DPClient.cpp:2830-2839, 3016-3025, 3039-3048).
//
// After each revival of the own character in a chaotic grade (-2000 and below) that is not in the trial yet, a modal box asks
// "You died as a criminal ... Do you want to suffer the trial ...?". Yes sends `RecoverChaoModeReq` and prints TID_PK_DEATH_MESSAGE2; No
// closes. The server answers with `ModifyMode` (RECOVERCHAO_MODE) and the `SmMode` timers, which the buff strip shows as the four
// "P.K penalty" icons; the stat cut follows in the own numbers (`trialStatCut`). The original box (`APP_MESSAGEBOX_RECOVERCHAO`) is
// a Yes / No message box here.

import { create } from '@bufbuild/protobuf';
import type { ClientContext } from '../../../app/context';
import { combatRuntime } from '../../../game/combat';
import { karmaRow, karmaRows, RECOVERCHAO_MODE } from '../../../game/karma';
import { TID_PK_DEATH_MESSAGE1, TID_PK_DEATH_MESSAGE2 } from '../../../gen/defs/text';
import { RecoverChaoModeReqSchema } from '../../../gen/proto/flyff/v1/pvp_pb';
import { type FeatureContext, type FeatureModule, fullUi } from '../../common/module';
import { addProbeMember } from '../../common/probe';
import { sysChat } from '../../common/text';

/** `dwKarmaGrade` of the chaotic rows (ColdHearted, Brutal, Death). */
const KIND_CHAOTIC = 2;

/** `SendRecoverChaoMode()`: the player accepts the trial. */
export function sendRecoverChaoMode(ctx: ClientContext): void {
  // legacy-send: SendRecoverChaoMode
  ctx.net.sender.send({ case: 'recoverChaoModeReq', value: create(RecoverChaoModeReqSchema, {}) });
}

export const trialModule: FeatureModule = {
  id: 'pvp',
  milestone: 5,
  register(fc) {
    registerTrial(fc);
  },
};

function registerTrial(fc: FeatureContext): void {
  const ctx = fc.app;
  const selfStore = ctx.stores.selfStore;
  let offers = 0;
  let accepted = 0;

  /** The own character may be offered the trial: switched on (`gameplay.karma_trial`), before v8, a chaotic grade, not in the trial already. */
  const eligible = (): boolean => {
    if (!ctx.features.gameplay.karma_trial) return false;
    const rows = karmaRows(ctx.bundles.get('tables'), ctx.features.gameplay.game_version);
    if (rows.length === 0) return false;
    const s = selfStore.getState();
    if ((s.modeFlags & RECOVERCHAO_MODE) !== 0) return false;
    return karmaRow(rows, s.pk.karma)?.kind === KIND_CHAOTIC;
  };

  const offer = (): boolean => {
    const ui = fullUi(ctx);
    if (!ui || !eligible()) return false;
    offers += 1;
    ui.msgbox.confirm(fc.texts.text(TID_PK_DEATH_MESSAGE1), () => {
      accepted += 1;
      sendRecoverChaoMode(ctx);
      sysChat(fc.texts, fullUi(ctx)?.chat ?? null, TID_PK_DEATH_MESSAGE2);
    });
    return true;
  };

  combatRuntime(ctx).onOwnRevived(() => {
    offer();
  });

  addProbeMember(ctx, 'trial', () => ({ eligible: eligible(), offers, accepted }));
}
