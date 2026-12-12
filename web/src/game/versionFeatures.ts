// What the client offers by `gameplay.game_version`: the features later updates added, off in an earlier version (the v6 profile).
//
// v7 (the USA release post of 2007-01-31; the v5 client and the January 2006 data have none of them):
//   wastebasket      the trash slot of the inventory (no `WndInventoryGarbage.dds` in the 2006 client)
//   hide names       "Show My / Other Character Name" in the options (v5 has only the switch for monster names)
//   whisper reply    R and `/r` (no `m_szWhisperName` in v5), and the whisper by a right click on a chat line
// The world map (M) came with v7 too; the v6 profile keeps it (the project owner's decision).

import {
  APP_BAG_EX,
  APP_COUPLE_MAIN,
  APP_GH_FURNITURE_STORAGE,
  APP_HOUSING,
  APP_LORD_SKILL,
  APP_PARTY_QUICK,
} from '../gen/defs/resdata';
import type { ClientGameplay } from '../gen/config/clientFeatures';

/**
 * The "Version" text of the title screens before v7 (v5 `ITheme.cpp:536`: the build date and time of the client). It is the link time of
 * the `Neuz.exe` our v6 data comes from (its PE header: 2006-01-18 10:15:30 UTC, shown in Korean time).
 */
export const CLIENT_BUILD_2006 = 'Jan 18 2006 19:15:30';

/**
 * The quest marks ("!" and "?") over the NPCs and on the minimap. The USA release post of v7 (2007-01-31) calls them new and v5 has them switched
 * off (`__V050524_QUESTEMOTICON`); the client of January 2006 has their art (`icon_QuestEmoticon.dds`), and the project owner saw them in videos of v6:
 * a developer decision (2026-12-03). To switch them off for v6 again: `gameVersion >= 7`.
 */
export function hasQuestMarks(gameVersion: number): boolean {
  return gameVersion >= 6;
}

/** The marks as before `__IMPROVE_QUEST_INTERFACE` (v15): a grey "!" for a quest the player cannot begin, no "near level" mark. */
export function hasOldQuestMarks(gameVersion: number): boolean {
  return gameVersion < 15;
}

/** The NPC conversation before `__IMPROVE_QUEST_INTERFACE` (v15): `APP_DIALOG`, offers as plain keys (server: `early::old_quest_dialogs`). */
export function hasOldDialog(gameVersion: number): boolean {
  return gameVersion < 15;
}

/** The v7 client features listed above exist. */
export function hasV7Client(gameVersion: number): boolean {
  return gameVersion >= 7;
}

/** The item name's colour by `dwReferStat1` (`__CSC_VER9_1`); before v9 by `dwItemRare`: 200 green (the rares: the named sets,
 * Guardian .. Legendary Golden), 300 `dwName2` (V15 `CWndMgr::PutItemName`, the `#else` branch). */
export function hasReferStatNameColor(gameVersion: number): boolean {
  return gameVersion >= 9;
}

/** Awakening and blessing (`__SYS_IDENTIFY`, v11): before it no "Awakening Available" caption and no awakening lines. */
export function hasAwakening(gameVersion: number): boolean {
  return gameVersion >= 11;
}

/** Character creation asks for the bank PIN (`__2ND_PASSWORD_SYSTEM`, v15; `flyff_rules::pin::creation_pin`). */
export function hasCreationPin(gameVersion: number): boolean {
  return gameVersion >= 15;
}

/** The guild ranking boards of three bankers (`flyff_game::social::guild::ranking`). */
export function hasGuildRanking(gameVersion: number): boolean {
  return gameVersion < 7;
}

/** The campus (master and pupils, v15): its entry in the menu of a player. */
export function hasCampus(gameVersion: number): boolean {
  return gameVersion >= 15;
}

// ---- The v6 systems (`flyff_rules::v6`): on by their switch (`gameplay.v6_*`) or by an early version ----------------
// The user's plan of 2026-12-12 (`Documents/Flyff/notes/v6-on-v15-plan.md`): V15 as the base, each v6 system on its own
// switch. The v6 profile (`game_version` 6) has every one of them without a switch.

/** Power-dice upgrades and piercing (`gameplay.v6_dice`, or before v8). */
export function v6Dice(g: ClientGameplay): boolean {
  return g.v6_dice || g.game_version < 8;
}

/** The monster AI before v9: full monster walk speed (`gameplay.v6_monster_ai`, or before v9). */
export function v6MonsterAi(g: ClientGameplay): boolean {
  return g.v6_monster_ai || g.game_version < 9;
}

/** Weapons and armour wear and the smiths repair (`flyff_rules::durability`; `gameplay.v6_durability`, or before v7). */
export function v6Durability(g: ClientGameplay): boolean {
  return g.v6_durability || g.game_version < 7;
}

/** The 2006 collecting: supplements out of a killed catcher (`flyff_game::item::collect::early`; `gameplay.v6_collecting`,
 * or before v7). Beside V15's own collecting. */
export function v6Collecting(g: ClientGameplay): boolean {
  return g.v6_collecting || g.game_version < 7;
}

/** Skills level up with use, PXP, no skill points (`gameplay.v6_skill_exp`, or before v7). */
export function v6SkillExp(g: ClientGameplay): boolean {
  return g.v6_skill_exp || g.game_version < 7;
}

/** The purse can be dropped on the ground (`gameplay.v6_penya_drop`, or before v8). */
export function v6PenyaDrop(g: ClientGameplay): boolean {
  return g.v6_penya_drop || g.game_version < 8;
}

/** The first version of the applets that later updates added (none is in the `resdata.inc` of the 2006 client). */
const FIRST_VERSION: ReadonlyMap<number, number> = new Map([
  [APP_PARTY_QUICK, 8], // `__CSC_VER8_2`
  [APP_BAG_EX, 11], // `__SYS_POCKET`
  [APP_LORD_SKILL, 12],
  [APP_HOUSING, 13],
  [APP_COUPLE_MAIN, 13],
  [APP_GH_FURNITURE_STORAGE, 15],
]);

/** The applet exists in this game version. */
export function appletInVersion(app: number, gameVersion: number): boolean {
  return gameVersion >= (FIRST_VERSION.get(app) ?? 0);
}
