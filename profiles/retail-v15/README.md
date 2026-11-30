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

The multipliers in `[rates]` (flyff.toml) and `Constant.inc` were already 1.0; the repack's rates
came only from `Event.lua`. GM rate commands still change them live.

## Quests

The quest status list (what works, what needs data or a fix, one quest at a time) is [QUESTS.md](QUESTS.md).

Quest data the source bases lack is patched, not shipped: the quest files themselves (VS19's, in `.dev/overrides/`)
are game data and stay out of the repo. `quest-patches.json` lists each patch (the quest, the anchor line, the line
to insert and why); `apply-quest-patches.mjs` applies them to `.dev/overrides/propQuest*.inc` on every start
(idempotent; each inserted line ends with a `// retail-v15 data patch` comment). `--check` reports without writing.
