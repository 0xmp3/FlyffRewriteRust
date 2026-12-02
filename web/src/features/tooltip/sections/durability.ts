// `PutEndurance` before v7 (v5 `WndManager.cpp:3085-3100`): "Durability: 97%" in the effectiveness colour of the ability line; not in a shop, and not
// for another player's equipment (its durability is not on the wire).

import { APP_QUERYEQUIP, APP_SHOPEX } from '../../../gen/defs/resdata';
import { TID_GAME_TOOLTIP_DURABILITY } from '../../../gen/defs/text';
import { DEFAULT_TEXT_COLOR } from '../../../ui/text/markup';
import { percentOf } from '../../durability/rules';
import { NULL_ID } from '../../inventory/info';
import type { ComposeCx } from '../model';

export function putDurability(cx: ComposeCx): void {
  const { prop, item, env, b, colors, flag } = cx;
  if (env.durability?.() !== true || flag === APP_SHOPEX || flag === APP_QUERYEQUIP) return;
  if (prop.endurance === NULL_ID || prop.ability_min === NULL_ID || item.hitPoint === undefined)
    return;
  const percent = percentOf(item.hitPoint, prop.endurance);
  const color =
    percent > 75
      ? colors.effective0
      : percent > 50
        ? colors.effective1
        : percent > 0
          ? colors.effective2
          : colors.effective3;
  b.add('\n', DEFAULT_TEXT_COLOR);
  b.add(env.text(TID_GAME_TOOLTIP_DURABILITY), colors.general);
  b.add(` ${String(percent)}%`, color);
}
