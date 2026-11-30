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
