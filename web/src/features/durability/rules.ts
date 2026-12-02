// The numbers of `flyff_rules::durability` the windows show (the server decides).

/** `m_nHitPoint * 100 / dwEndurance`, 0..100: an unset value and an item without durability (`=`) count as new. */
export function percentOf(hitPoint: number, endurance: number): number {
  if (endurance === 0 || endurance === 0xffff_ffff || hitPoint < 0) return 100;
  return Math.min(100, Math.trunc((hitPoint * 100) / endurance));
}

/** The penya to repair an item at `percent`: each missing percent costs `dwCost / 1000 + 1`. */
export const repairCost = (cost: number, percent: number): number =>
  (100 - percent) * (Math.trunc(cost / 1000) + 1);
