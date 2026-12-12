// The old collecting, the v6 system (`gameplay.v6_collecting`, always before v7; server: crates/flyff-game/src/item/collect/early.rs; v5 `__XCOLLECT0705`): "Collect Supplement" of the motion
// window (`MOT_BASE_COLLECT`, v5 `WndManager.cpp:1668`) with a killed catcher as the target walks to it and asks the server; the
// answer `SendActMsg{OBJMSG_COLLECT, 1}` puts the player into `OBJSTA_COLLECT` (the sim), and the effect of the tool (`dwSfxObj2`,
// `CMover::OnActCollecting`) starts at the hand. Its end is the sim's state, so the effect needs no message.

import { IK3_COLLECTER } from '../../gen/defs/itemkind';
import { MOT_BASE_COLLECT, PARTS_RWEAPON } from '../../gen/defs/neuz';
import { RANK_MATERIAL } from '../../gen/defs/attribute';
import { v6Collecting } from '../../game/versionFeatures';
import { peekFxRuntime } from '../../game/fx/runtime';
import { coreOf, motionsOf } from '../motions/motionsModule';
import type { FeatureContext, FeatureModule } from '../common/module';
import { addProbeMember } from '../common/probe';

/** `OBJMSG_COLLECT`. */
const OBJMSG_COLLECT = 13;

function registerCollecting(fc: FeatureContext): void {
  const ctx = fc.app;
  const active = (): boolean => v6Collecting(ctx.features.gameplay);
  const stats = { asked: 0, started: 0 };

  motionsOf(ctx)?.register(MOT_BASE_COLLECT, (env) => {
    const id = env.focusId();
    const rec = id === null ? undefined : ctx.entities.get(id);
    if (!active() || id === null || !rec) return;
    if (ctx.data?.mover(rec.propId)?.class !== RANK_MATERIAL) return;
    if (coreOf(ctx)?.deps.entityInfo(id)?.dead !== true) return;
    if (coreOf(ctx)?.commands.collect(id) === true) stats.asked += 1;
  });

  fc.net.on('sendActMsg', (m, objId) => {
    if (m.objMsg !== OBJMSG_COLLECT || m.p1 !== 1) return;
    stats.started += 1;
    const tool = ctx.entities.get(objId)?.visual?.equip.get(PARTS_RWEAPON)?.itemId;
    const prop = tool === undefined ? undefined : ctx.data?.item(tool);
    const xi = prop?.item_kind3 === IK3_COLLECTER ? prop.sfx_obj[1] : undefined;
    if (xi === undefined || xi === 0xffff_ffff) return;
    peekFxRuntime(ctx)?.fx()?.sfx(xi, { src: objId, nSec: -1, partLink: 0 });
  });

  addProbeMember(ctx, 'oldCollecting', () => ({ ...stats }));
}

export const collectingModule: FeatureModule = {
  id: 'collecting',
  milestone: 4,
  register: registerCollecting,
};
