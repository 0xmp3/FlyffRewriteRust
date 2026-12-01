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

/** `RECOVERCHAO_MODE`: the karma trial runs. */
export const RECOVERCHAO_MODE = 0x0000_0800;
/** `SM_STR_DOWN`, `SM_STA_DOWN`, `SM_DEX_DOWN`, `SM_INT_DOWN`: the trial's stat timers, `[str, sta, dex, int]`. */
const TRIAL_DOWN = [11, 12, 13, 14] as const;

/**
 * The karma trial's percent cut of `[str, sta, dex, int]` (`GetStr()` .. `GetInt()` before v8; server:
 * `flyff_rules::karma::trial_stat_cut`): the current grade's `nStatLimitRate` for each stat whose timer runs, while the
 * mode is on; zeros otherwise or without rows (v8 and later).
 */
export function trialStatCut(
  rows: readonly KarmaRow[],
  karma: number,
  modeFlags: number,
  smTimers: readonly { readonly kind: number }[],
): [number, number, number, number] {
  if (rows.length === 0 || (modeFlags & RECOVERCHAO_MODE) === 0) return [0, 0, 0, 0];
  const rate = karmaRow(rows, karma)?.stat_limit_rate ?? 0;
  const on = (sm: number): number => (smTimers.some((t) => t.kind === sm) ? rate : 0);
  return [on(TRIAL_DOWN[0]), on(TRIAL_DOWN[1]), on(TRIAL_DOWN[2]), on(TRIAL_DOWN[3])];
}
