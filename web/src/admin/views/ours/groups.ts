// Ours, not upstream's: the groups of the Play settings page (Phase 4a, Documents/Flyff/notes/phase4a-admin.md). The repack
// switches (`[features]`) by area, as listed in Documents/Flyff/notes/base-vs22.md; a `features.*` key missing here lands in
// "Other repack switches", so a new upstream switch still shows.

export interface Group {
  readonly id: string;
  readonly title: string;
  /** The keys of the group, in order (`features.<name>`, `rates.<name>`). */
  readonly keys: readonly string[];
}

const f = (names: string): string[] =>
  names
    .split(/\s+/)
    .filter((n) => n !== '')
    .map((n) => `features.${n}`);

export const FEATURE_GROUPS: readonly Group[] = [
  {
    id: 'combat',
    title: 'Combat formulas',
    keys: f(`better_armor_bonus better_berserk better_holycross better_impowerweapon better_link_attack bowdmg_propjob
      wand_autoattacks improved_block_calculation improved_spiritbomb magic_steal_hp new_skill_attribute no_asal_mp
      no_hop_cost hop_scaling_fix no_yoyo_knockback speed_cast heal_over_time faster_projectiles af_magic_fix dmgcorrect
      element_fix attack_range_code fix_ranger_roller fix_get_hp_mp_fp_point splash_autoattacks better_clockwork_alpha`),
  },
  {
    id: 'progression',
    title: 'Progression',
    keys: f(`auto_skill_max fast_jobchange exp_stop remove_max_recover_rate rm_hero_skill buff_pang_update monster_buffs
      party_exp_solo`),
  },
  {
    id: 'items',
    title: 'Items and economy',
    keys: f(`addshopitem auto_perin_converter better_safe_upgrades drop_awaked_items improved_stat_scroll no_arrows_poster
      no_piercing only_armor_awakes randomoption_retry shuffle_drop quick_sell multiple_item_picker`),
  },
  {
    id: 'inventory',
    title: 'Inventory',
    keys: f('bigger_pocket inventory_168 inventory_sorting perm_extrabags'),
  },
  {
    id: 'pets',
    title: 'Pets',
    keys: f(
      `improved_pets no_pet_life pet_auto_level_up pet_filter reactivate_eatpet sys_petleveling_mobkill hide_pets`,
    ),
  },
  {
    id: 'social',
    title: 'Social, guild, PvP',
    keys: f(`gay_and_lesbian no_couple_cd better_couplebuffs guild_buffs guild_color remove_guild_cooldown
      holycross_support_gw no_party_gw_join pvp_points_per_kill party_find player_lordevent select_lord`),
  },
  {
    id: 'travel',
    title: 'Movement and travel',
    keys: f('better_movement teleportation_system targetsave'),
  },
  {
    id: 'display',
    title: 'Client display',
    keys: f(`additional_target_info better_buff_display clean_start_menu damage_space dps_meter fast_login hide_fashion
      ignore_npc_dialogue improved_status improved_ulti_gems item_count_tooltip max_awake_color model_view
      navigator_indicator new_font_color no_quake no_quest_button remove_bt_exp run_on_charselect statistics trails
      v21_levelup_sfx yoyo_model_fix darkvador`),
  },
  {
    id: 'admin',
    title: 'Admin and login',
    keys: f('around_buff servers_authorize welcome_notice wrong_pw_fix'),
  },
];

/** Switches that are recorded in the database when it is created: a change later refuses to start. */
export const INIT_ONLY: ReadonlySet<string> = new Set([
  'features.bigger_pocket',
  'features.inventory_168',
]);

/**
 * The groups of the page for the keys the server knows: the rates, the feature areas, then "Other repack switches" for
 * every `features.*` key no area lists. Keys the server does not know are dropped.
 */
export function pageGroups(known: readonly string[]): Group[] {
  const has = new Set(known);
  const rates: Group = {
    id: 'rates',
    title: 'Rates',
    keys: known.filter((k) => k.startsWith('rates.')),
  };
  const listed = new Set(FEATURE_GROUPS.flatMap((g) => g.keys));
  const areas = FEATURE_GROUPS.map((g) => ({ ...g, keys: g.keys.filter((k) => has.has(k)) }));
  const other: Group = {
    id: 'other',
    title: 'Other repack switches',
    keys: known.filter((k) => k.startsWith('features.') && !listed.has(k)),
  };
  return [rates, ...areas, other].filter((g) => g.keys.length > 0);
}

/** Two config values are the same (numbers compare by value: 2 and 2.0). */
export function sameValue(a: unknown, b: unknown): boolean {
  if (typeof a === 'number' && typeof b === 'number') return Math.abs(a - b) < 1e-9;
  return JSON.stringify(a) === JSON.stringify(b);
}
