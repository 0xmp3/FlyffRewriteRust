# v6 profile (work in progress, fork only)

Flyff as it was in early 2006 (the Flyff USA client of 2006-01-19), on this server. The plan and the research are
outside the repo, in `Documents\Flyff\v6-research\README.md` (with `data.md` and `systems.md`).

## How it runs

The v6 client shipped nearly all the game data. `convert.mjs` turns it into the V15 file formats the Rust loaders
read, as an overrides folder of a separate dev home (`.dev-v6/`, git-ignored), layered over the raw v6 Resource:

```
node profiles/v6/convert.mjs                       # writes .dev-v6/overrides and .dev-v6/convert-report.json
flyff --home .dev-v6 --resource <v6 Resource> --bind 127.0.0.1:18089 --dev serve
cd web; FLYFF_DEV_PORT=18089 npx vite --port 5174 --strictPort
```

`Documents\Flyff\start-flyff-v6.ps1` (outside the repo) does all three. The V15 setup (`.dev/`, ports 8080 and 5173)
is untouched; both can run at the same time.

Inputs: the v6 Resource unpacked from `FlyffUsaSetup.060119.404.exe` (`Documents\Flyff\tools\res-unpack.mjs`; default
`E:/Flyff/_extracted/v6-client-060119/Resource`, or `--v6` / `FLYFF_V6_RESOURCE`) and the V15 Resource for the
formats (`--v15` / `FLYFF_RESOURCE`). The game data stays out of the repo.

## What the converter does

- **Defines:** keeps V15's headers (the values the Rust code was generated with), so a v6 table that names
  `DST_HP_MAX_RATE` gets V15's value; appends the 859 names only v6 defines (745 items and others), renumbering the 9
  whose v6 value V15 uses for something else; translates numeric ids in `.rgn` respawn lines for moved names.
- **Text:** v6 keeps six languages inline (`LANG_KOR, "..", LANG_ENG, ".."`, `{ LANG_KOR .. }` runs, six quoted strings
  in a row). Each becomes an `IDS_*` key with the English text in a `*.txt.txt` table, as V15 does
  (`lib/strings.mjs`). Strings end at the first `"`, as the game's scanner reads them.
- **Tables:** propItem/propSkill/propTroupeSkill (173 columns) and propMover/propCtrl/propMotion are mapped into the V15
  layouts by header name; V15-only columns get `=`; v6-only columns are kept in `overrides/v6/*.json` for the v6 rule
  code to come (`dwReqJob`, `dwReqStr`..`dwReqInt`, `dwWeight`, ...). propSkillAdd and propJob are remapped.
- **Taken from V15 for now:** the window layouts (`resdata.inc`, `ResData.h`) and the UI art (`Theme/`), because the
  web client is built for V15's windows. The v6 windows (the old skill window) come with the client work.
- **Guesses**, marked in the code and the report: propJob's BOW factor (v6 has none; the YOYO factor stands in),
  `dwSkillReady` as `dwCastingTime`, `DST_BLOCK` (defined nowhere, v6 included) written as no stat.
- **Self-checks** at the end: known English texts must land in their tables, or the run fails.

## Status (2026-12-01)

- The server loads the converted data with **0 errors** (237 warnings: optional V15-only files v6 lacks, number
  overflows V15 has too, a few vendor rules that find no item).
- The web client logs in, creates a character and enters 2006 Flaris.
- `MAX_LEVEL` is 120 (V15's header); v6's own header says 150, but the user remembers a 120 cap. To check.
- **Known bug: faces 6-11 render blank.** v6 has 5 faces per sex (`Part_femaleHead01-05.o3d`, v6 `MAX_HEAD 5`), V15
  has 11; the web client hard-codes 11 (`HEAD_MESHES` in `web/src/features/charcreate/charCreateController.ts` and
  `web/src/features/npc/beauty/state.ts`), so character creation can pick a face v6 lacks (the test character got
  face 11: `part_femalehead11.o3d` 404, hair fine). Fix with the version setting: the face count (and the server's
  check of it) from the data. Hair counts may differ the same way (v6 has 10 female hair models).
- **Power-dice upgrades** (`gameplay.game_version = 6` from `config.env`; rules in `crates/flyff-rules/src/item/dice.rs`,
  ported from the `__VER < 8` branches of `OnEnchant`): Die 4 up to +4, Die 6 from +5, Die 12 at any level, max +10;
  odds per 1000 (`{900, 850, 800, 600, 450, 300, 200, 100, 50, 20}`, Die 12 `{1000, 1000, 900, 750, 550, 400, 250,
  150, 80, 40}`, x0.9 from +3 as on the USA server); a failure from +3 destroys the item unless an SProtect scroll
  buff protects it (SProtect2: one level down); smelting scrolls +10 % / +100 % below +7. Element cards by level:
  Touch/Lake/Voltage/Stone/Gale up to level 4, Flame/River/Generator/Desert/Cyclon above, max 10, same odds and
  failure rule. No smelt-safety confirm (that window is v14). **Verified** with `scenario dice-upgrade` (40 attempts
  through the real client: successes, failures kept below +3, destroyed from +3, the die and card rules). Why the v7
  rules and not v5's: the 2006 data has Die 12 and SProtect, the v5 source had dice only on its internal test server.
- **Piercing with Power Dice 8 / 10** (the pre-v12 `CDPSrvr::OnPiercingSize` / `IsPiercingSize` and `CWndPiercing`, v7
  branch; rules in `dice.rs`): `features.no_piercing = false` in `config.env` (four v6 NPCs offer `MMI_PIERCING`). The
  piercing window takes a suit only (weapons and shields came with v9), up to 4 sockets; Die 8 or Die 10 (not a cursor
  material before v8); optional Scroll of GProtect. Price `dwItemRare x (200 + (size + 1) x 200)` penya (Cotton Suit,
  rarity 1: 400 / 600 / 800 / 1000). Odds by current size: Die 8 `{80, 50, 20, 5}` %, Die 10 `{85, 55, 25, 10}` %, with
  the original's `xRandom(100) > p` (one point more in fact). A failure destroys the suit unless the scroll was given;
  die and scroll are always used. Cards go into suits only (`IK3_SOCKETCARD`). **Verified** with `scenario
  dice-piercing` (40 attempts through the real window: 23 successes, 12 destroyed, 5 protected; the window's suit and
  die rules; the price shown equals the penya taken). The 5th-socket refusal is unit-tested only (no suit reached 4).
  v5 had the same odds but no price and no scroll; the 2006 data has the scroll, so v7 again.
- **Known bug (client, any version):** after `/InvenClear` the first created item gets object id 0, which the client
  keeps but shows in no bag slot (`objIndex[0] = -1`). The `dice-upgrade` scenario works around it with a filler.
- Not done: everything else that makes it play like v6 (skill EXP, karma PK, the v6 NPC dialog scripts, the v6
  windows). See the plan.
