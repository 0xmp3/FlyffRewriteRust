// The guild ranking boards before v7 (rules: crates/flyff-game/src/social/guild/ranking.rs): the three menu entries of a banker open their window and ask
// the server for the boards (v5 `WndWorld.cpp:2590-2620`).

import { create } from '@bufbuild/protobuf';
import { MMI_RANK_GUILD, MMI_RANK_INFO, MMI_RANK_WAR } from '../../gen/defs/neuz';
import { APP_RANK_GUILD, APP_RANK_INFO, APP_RANK_WAR } from '../../gen/defs/resdata';
import { GuildRankReqSchema } from '../../gen/proto/flyff/v1/guild_pb';
import { hasGuildRanking } from '../../game/versionFeatures';
import { type GuildRankBoards, WndGuildRank } from '../../ui/windows/guild/WndGuildRank';
import { type FeatureContext, fullUi } from '../common/module';
import { menuOf } from '../npc/menuModule';

const WINDOWS = [
  [MMI_RANK_GUILD, APP_RANK_GUILD],
  [MMI_RANK_WAR, APP_RANK_WAR],
  [MMI_RANK_INFO, APP_RANK_INFO],
] as const;

export function registerGuildRanking(fc: FeatureContext): void {
  const ctx = fc.app;
  let boards: GuildRankBoards = [];
  const show = (app: number): void => {
    const w = fullUi(ctx)?.wm.get(app);
    if (w instanceof WndGuildRank) w.setBoards(boards);
  };
  for (const [mmi, app] of WINDOWS) {
    menuOf(ctx)?.registerAction(mmi, () => {
      const ui = fullUi(ctx);
      if (!ui || !hasGuildRanking(ctx.features.gameplay.game_version)) return;
      ui.wm.close(app);
      ui.wm.flushDestroyed();
      ui.wm.open(
        app,
        () =>
          new WndGuildRank(app, {
            atlases: ui.atlases,
            getText: (tid) => fc.texts.text(tid),
          }),
      );
      show(app); // the last answer until the new one is there
      fc.net.send({ case: 'guildRankReq', value: create(GuildRankReqSchema, {}) });
    });
  }
  fc.net.on('guildRankNtf', (m) => {
    boards = m.boards.map((b) => b.rows);
    for (const [, app] of WINDOWS) show(app);
  });
}
