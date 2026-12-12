# Retail V15 profile

The VS22 "V15 - Stable Base" Resource is a repack. This profile holds what puts it back to how
retail V15 played. `start-flyff-rust.ps1` applies it on every start:

- each file in `overrides/` shadows the file of the same name in `Resource/` once it is copied into
  the server's overrides directory (`.dev/overrides/` in dev);
- each `FLYFF__SECTION__KEY=value` line of `config.env` becomes an environment variable of the server
  (the env form of a `flyff.toml` key, which wins over the file).

| What | Repack | Retail V15 |
| --- | --- | --- |
| `overrides/Event.lua` | permanent "Level Up Rewards!": EXP x20, drop x10, piece drop x10, gold x250, pet box at level 2, arrows at level 15 for every class | no running event: every factor 1.0, no level-up gifts |
| `config.env` `features.multiple_item_picker = false` | one pickup also loots every identical stackable within 30 m (no loot-right check; pets too) | one drop per pickup |
| `config.env` `features.fast_jobchange = false` | a "Select Class" window changes the job instantly at level 15 | the job-change quest chains (Mercenary: Mustang, Andy, Langdrong, Hyuit), checked end to end by the `jobchange-mercenary` harness scenario |
| `character.inc` + `character.txt.txt` (VS19, a layer in `quest-patches.json`) | see [Stores, Buff Pang, Dialog menu](#stores-buff-pang-dialog-menu) | VS19's NPC file |

The multipliers in `[rates]` (flyff.toml) and `Constant.inc` were already 1.0; the repack's rates
came only from `Event.lua`. GM rate commands still change them live.

## Stores, Buff Pang, Dialog menu

The repack's `character.inc` (the NPC file) changed three retail things. VS19's copy still has the original layout
(Korean comments, `SetLang` blocks), so the profile layers VS19's `character.inc` and `character.txt.txt` over the VS22
ones (`layers` in `quest-patches.json`; the files are copied from `E:/Flyff/FlyFF-VS19/Resource`, or
`FLYFF_VS19_RESOURCE`, on every start and stay out of the repo):

- **Stores** (13 NPCs; the other 46 are identical). The general stores Lui and the Arena and Siege merchants (Flaris),
  Bill (Saint Morning), Achaben and Tandy (Darkon), Yuna (Azria) and Luca lost their food, refresher, VitalDrink, pill
  and blinkwing tabs for one "Misc" tab of jewelry (Vigor/Intelli/Arek/Stam rings, Demol earring, Gore necklace),
  crystals, element cards and Diamond. Is sold cash scrolls (Common Bank, Full Shout, party EXP/skill, stat scrolls,
  Scroll of Holy) instead of masks; Peach sold protection, re-stat, item-transfer, level-reduction, element-change
  and guild-create scrolls instead of the pet awakening scroll; the Pet Tamer sold 57 pets (nothing in VS19).
- **Buff Pang** (`MaFl_Helper`): level-20 buffs up to character level 200; VS19: level-7 buffs up to level 60.
- **The NPC "Dialog" menu** (`AddMenu( MMI_DIALOG )`) was commented out on 327 NPCs.

Checked: the server's own vendor export (`flyff export gamedata-json`) gives the same stock as VS19 for every NPC,
`flyff check` reports the same errors and warnings as before, and Lui's store opens in game with VS19's three tabs.

## Quests

The quest status list (what works, what needs data or a fix, one quest at a time) is [QUESTS.md](QUESTS.md).

Quest data the source bases lack is patched, not shipped: the game files themselves (VS19's quest files and the VS22
world files) stay out of the repo. `quest-patches.json` lists each patch (a line inserted into a quest block, or a
respawn line appended to a world's `.rgn`, e.g. an item lying on the ground) with the reason and the source.
`apply-quest-patches.mjs` rebuilds every patched file in `.dev/overrides/` from a pristine copy
(`.dev/overrides-pristine/`) on each start, so removing a patch from the JSON removes it from the game. Each added line
ends with a `// retail-v15 data patch` comment; `--check` reports whether the overrides match without writing.

## The v6 systems (switches, off by default)

The 2006 rules can run on this profile, each on its own switch (`gameplay.v6_*`; the plan of 2026-12-12 in
`Documents/Flyff/notes/v6-on-v15-plan.md`). Off by default, so V15 stays V15. The admin page's Play settings has them
in the group "v6 systems", with a button that turns them all on (the v6 preset) and one that unsets them. A system is
also on below its version, so the v6 profile has them all without a switch. Code asks `flyff_rules::v6::V6Systems`,
the client `game/versionFeatures.ts` (`v6Dice`, `v6MonsterAi`, `v6PenyaDrop`).

| Switch | What it does | Rules and tests |
| --- | --- | --- |
| `v6_dice` | upgrades, element upgrades and piercing with Power Dice instead of sun- / moonstones | `flyff_rules::item::dice`; scenarios `dice-upgrade`, `dice-piercing` |
| `v6_death` | revival HP 80..30 % by level, EXP loss only above level 10, the blessing, the EXP box, the scroll's rates | `early::die_dec_exp`; `v6_everyday` revival, `v6_resurrection` |
| `v6_comeback_bonus` | after a death kill EXP x1.5 and critical +22; below 30 % HP up to +20 % EXP and +22 critical | `early::exp_bonus_*`, `critical_bonus` |
| `v6_buff_recast` | a buff cast again renews its time, its level stays | `buff/core.rs`; `v6_everyday` buff |
| `v6_monster_ai` | the pre-v9 AI (20 s give-up, 120 m leash, hit while walking home), full walk speed, summons in groups | `ai/monster`; `v6_everyday` summons, scenario `monster-speed` |
| `v6_combat` | fly-by on 30 % of criticals (players too), attack mode 5 s and only by attacking, no regeneration cut | `combat/generic.rs`, `stats/tick.rs` |
| `v6_penya_drop` | drag the purse out: up to 30 000 penya on the ground | `item/handlers.rs` `on_drop_gold` |
| `v6_weather` | v5's weather (V15 has none here: its later timer is not ported) | `event/weather.rs`; `v6_weather` |
| `v6_bank_quest_items` | a quest item leaves the bank only into its own character's bag | `econ/bank`; `v6_bank_quest_items` |
| `v6_skill_exp` | skills level by use, PXP first, no skill points (and no `auto_skill_max`); the Skill Tree shows the selected skill's EXP, the status bar a "Pxp." bar | `flyff_rules::skill_exp`, `skill/exp.rs`; `v6_skill_exp`, `v6_guild_pxp` |
| `v6_collecting` | the catchers spawn (2006 places), the 2006 collectors are sold by Lui, Bill, Achaben, Tandy, Yuna, "Collect Supplement" on a killed catcher gives supplements; beside V15's own collecting | `item/collect/early.rs`; `v6_collector`, scenario `collector-v6` |
| `v6_durability` | weapons and armour wear per hit, work worse below 75 / 50 %, nothing at 0 %; the smiths Boboko, Bozman, Roocky, Chenbing, Rocbin repair; tooltip line | `flyff_rules::durability`, `item/durability.rs`; `v6_durability`, scenario `durability-v15` |

Bot tests on V15's data with every switch on: `FLYFF_BOT_PROFILE=v15 FLYFF_V6_PRESET=1` (`tests/src/rig.rs`).
With `v6_dice`, V15's data (which has no die line) gets the 2006 dice and element cards in its drop tables by rank and
element (`flyff_data::v6_drops`; test `v6_dice_drops`). With `v6_durability`, V15's flat wear columns (100 / 180 on
every row) get the 2006 values by kind and the five 2006 smiths their Repair entry (`flyff_data::v6_wear`). With
`v6_collecting`, the catcher spawns, the collector shops and the Collect Supplement motion come back
(`flyff_data::v6_collect`).

Still to come (part 2 of the plan): durability, collecting, the karma PK system.
