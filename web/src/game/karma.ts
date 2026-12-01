// The karma grades of the pre-v8 PK system (`gameplay.game_version < 8`; `propKarma.txt` in the tables bundle,
// `tables.pk.karma`). Server rules: crates/flyff-rules/src/karma.rs.

import type { KarmaRow } from '../gen/bundles/types';

/** `MAX_KARMAPROP`. */
const MAX_KARMAPROP = 13;

/**
 * `GetKarmaProp(karma)`: the first of the first 12 rows (file order, descending thresholds) whose threshold is at or
 * below `karma`, else row 12. `null` without rows.
 */
export function karmaRow(rows: readonly KarmaRow[], karma: number): KarmaRow | null {
  const head = Math.min(rows.length, MAX_KARMAPROP - 1);
  for (let i = 0; i < head; i++) {
    const r = rows[i];
    if (r && karma >= r.point) return r;
  }
  return rows[MAX_KARMAPROP - 1] ?? rows[rows.length - 1] ?? null;
}

/** The karma rows of the tables bundle, or `[]` (no bundle, or a version that has no karma). */
export function karmaRows(tables: unknown, gameVersion: number): readonly KarmaRow[] {
  if (gameVersion >= 8) return [];
  const rows = (tables as { pk?: { karma?: KarmaRow[] } } | undefined)?.pk?.karma;
  return rows ?? [];
}

/**
 * The NPC price factors of a karma (`fDiscountRate` buying, `fSellPenaltyRate` selling); `null` when the grade may not
 * trade (Death). Without rows: 1 and 1.
 */
export function karmaPriceRates(
  rows: readonly KarmaRow[],
  karma: number,
): { buy: number; sell: number } | null {
  const r = karmaRow(rows, karma);
  if (!r) return { buy: 1, sell: 1 };
  if (r.buy_rate_x1000 < 0 || r.sell_rate_x1000 < 0) return null;
  const f = (x: number): number => (x === 0 ? 1 : x / 1000);
  return { buy: f(r.buy_rate_x1000), sell: f(r.sell_rate_x1000) };
}
