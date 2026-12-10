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
- **Column names:** the wide tables are mapped to V15's layout by header name. v6 writes one header with a Korean note,
  `"dwUseMotion(01,02,03 ...)"` (propItem, propSkill, propTroupeSkill); the note is cut off before matching. Until
  2026-12-02 it was not, so every skill had no motion: the cast paid its MP/FP and gained skill EXP but never reached
  its hit frame (no damage, no effect).
- **Text:** v6 keeps six languages inline (`LANG_KOR, "..", LANG_ENG, ".."`, `{ LANG_KOR .. }` runs, six quoted strings
  in a row). Each becomes an `IDS_*` key with the English text in a `*.txt.txt` table, as V15 does
  (`lib/strings.mjs`). Strings end at the first `"`, as the game's scanner reads them.
  `textClient.inc` gets the 1736 client texts v6 lacks from V15 (English), so the V15 windows the web client shows have
  their labels (the character window's stat names were blank); `TID_TOOLTIP_DEFENCE` is taken from V15 too (V15 reused
  it as the label "DEF", v6's "Defensive Rate" overlapped the value). The profile sets `server.name = V6`.
- **Typo fixes** (custom, off by default; the user's decision of 2026-12-05): with `V6_TEXT_FIXES=1` in `config.env`
  the converter applies `text-fixes.tsv` (`lib/textfixes.mjs`) to the generated text as its last step; a row whose old
  text is missing stops the run. Off, the output is the 2006 text. Details: `Documents/Flyff/notes/text-fixes.md`.
- **NPC dialogs** (`lib/dialog.mjs`): v6 ran each NPC's `m_szDialog` file in the pre-v7 script interpreter; the files
  are not in the client. The English ones come from 0xCifra's v5 server package (`--dialogs` /
  `FLYFF_V6_DIALOGS`, default `E:\Flyff\_extracted\FV5_VS2022_0xCifra\Run\Server\Resource\Dialog\English`;
  all 147 files v6's character.inc names, plus 49 `<npc>-*.txt` companions that `LoadScript` merged in). Each becomes
  a format 2 Lua script in `<home>/npc` (the profile sets `paths.npc_scripts_dir = npc`), and every text a line of a
  generated `WorldDialog.txt` (V15's file first, so the 46 key lines keep their numbers, then 3452 v6 texts). Format 2
  (`crates/flyff-lua/src/npc/mod.rs`) lets a function sit on any line with a text, which becomes a dialog key (v6 keys
  are free texts: "Seeds Delivery", "KEY_HELP_YES"); V15's format 1 scripts are unchanged. As in `LoadScript`, the
  first block of a key wins and text before the first key string is skipped. Two source typos are patched (marked in
  `PATCHES`: MaFl_Juria, MaDa_Guardian06-SQ1) and a dead second `else` in MaSa_Tina is dropped; the report's
  `dialogs` section lists them. Each patch must match exactly once, and a failed NPC dialog makes the converter exit 1.
  The third argument of `AddKey` / `AddCondKey` goes with the key and comes back as `GetVal()` (v5; V15 forces 0):
  Juria's "Introduction" answers by it (bot test `a_key_keeps_its_value`). Checked in game: Dior (v6-only keys,
  multi-page text) and Juria.
- **First job changes (reconstruction):** the English dialog files are a 2009 revision. In late 2005 it switched off
  the old job changes of Mercenary, Assist and Magician (`QUEST_CHANGEJOB1/3/4`: Juria, then Valin / Rooney / Mule)
  for the Job Transfer Training Centers (Mustang, Ellic, Wingyei). The January 2006 data has none of them: no NPCs and
  no `QUEST_VOCMER/VOCASS/VOCMAG` quests. So without help only the Acrobat (Hent → Pyre → Tucani → Tailer, regular
  quest files) could change jobs. Eight `PATCHES` marked "job change" undo the switch-offs, guided by the code left
  commented out in the files:
  - Juria offers the quest again at level 15. Her line is our translation of the commented-out Korean one; it was
    replaced on 2005-10-18 by "ask Leily".
  - Her job choice text, cut off at `[Assist][__KEY` in the source, links all three jobs.
  - Valin, Rooney and Mule show their "Class change" key again (removed 2005-11-01).
  - The three guards that could never pass take the state the chain is in: Losha 1, Lui 1, Marche 4.

  Leily still describes the Training Centers (not patched). Verified with `scenario jobchange-v6-first
  mercenary|assist|magician` and `quest-run 53`..`56` for the Acrobat.
- **Shop boots (a FIX, the user's decision of 2026-12-07):** in the January 2006 data 38 boots are the only piece of their
  set no shop sells (`dwShopAble` empty: Daisy, Beast, Saturn, Props and the 0101-0401 sets of every job). V15 sells all of
  them. `convert.mjs` `SHOP_BOOTS` sets the flag (value patches of `lib/props.mjs`: the 2006 value must match, the report lists
  them as `valuePatches`). Checked: Phacham and Rocbin stock Daisy Boots.
- **Single-player balance (custom, off by default; `notes/decisions.md`, 2026-12-07):** `FLYFF__RATES__MONSTER_EXP`,
  `ITEM_DROP`, `GOLD_DROP` (the original's rate knobs) and `V6_EQUIP_PRICE=<factor>` (`convert.mjs` scales `dwCost` of weapons,
  shields and armour; the report counts them as `costScaled`). The block in `config.env` lists the user's first values (10, 5, 10,
  0.5). At x1 level 120 takes about 1,200 h of solo killing.
- **Second job changes:** no patches needed. All eight verified through the real dialogs:
  - Jester and Ranger: the "Successor of Hero" quest chains, `jobchange-second 57` / `62`.
  - The other six: "Path of Heroes" (quests 41-45), `jobchange-v6-second <job>`.
  - Open question: the Traces of Hero (Ancimys' rock-paper-scissors prizes) drop on the ground inside her chest, as in
    the original (`DropQuestItem`: ±1 m around the NPC). The harness could not click them, so the scenario gives them
    by `/ci`. Whether a player can pick them up is not checked yet.
- **Tables:** propItem/propSkill/propTroupeSkill (173 columns) and propMover/propCtrl/propMotion are mapped into the V15
  layouts by header name; V15-only columns get `=`; v6-only columns are kept in `overrides/v6/*.json` for the v6 rule
  code to come (`dwReqJob`, `dwReqStr`..`dwReqInt`, `dwWeight`, ...). propSkillAdd and propJob are remapped. Rows and
  defines inside `/* */` are skipped as the game's scanner does (propItem.txt keeps an old copy of 28 weapons in one).
- **Window layouts and art:** `resdata.inc` is V15's with the 2006 blocks of the windows listed in `lib/windows.mjs` (`V6_WINDOWS`),
  each written under the id the client opens (`APP_STATUS` as `APP_STATUS1`, `APP_SKILL` as `APP_SKILL3`, `APP_CHARACTER` as
  `APP_CHARACTER3`), so hotkeys and taskbar icons stay the same. Their texts are appended to `resData.txt.txt` (the server reads a fixed
  list of string tables). `Theme/` is V15's with the files of `V6_ART` over it. To add a window: list it there, make its client class follow
  the layout behind `gameplay.game_version < 7` (the views carry `early`), and extend `scenario ui-2006-v6`.
  - **Done:** login (About Flyff, Credit greyed or Register, Quit, the version line: the link time of the 2006 `Neuz.exe`), status
    (192 x 112, Exp. and Pxp., "Name Lv69"), skill tree (the selected skill with its EXP bar, "Master" at the maximum, no points or level
    numbers; no EXP line in the tooltip), character (Base / Detail / PvP with the labels of the January 2006 art, the user's choice: A.Rt., D.Rt., Ev, Res, R.CP Point...; "Job
    Level" and "Travel Exp" stay empty as in v5; `+` asks and adds one point), party (352 x 336, the texts overlap as
    they did), trade (the clear-gold button shows and does nothing, as in the sources), chat bar ("Troupe", no SYSTEM button).
    The messenger (`WndMessengerEarly`): 2006 `APP_MESSENGER` under the id of `APP_MESSENGER_EX` (the stills have its "?" button and arrow place),
    176 x 288 and resizable; hats by job and sex, state badges, channel digit, tabs Friend / Party / Guild (the party with HP gauges), Find
    says "Not Working yet.." as it did. The tab captions are left-aligned before v7 in every window (v5 `CWndTabCtrl::OnDraw`). No housing
    entry in the friend menu before v13.
    The quest window (`WndQuestEarly`, scenario `quest-window-v6`): 2006 `APP_QUEST` ("Quest Diary", 432 x 368) under `APP_QUEST_EX_LIST`, one window
    with the chapters as written in the data (General, Job Transfer(1st), Dungeon, P.K, Consultant Agency; completed quests grey), the description, the
    conditions (reached ones struck out, karma and chaotic lines) and the rewards: "????" for a quest that hides them, the real ones once it is
    completed. The four blue headers are empty, as in the 2006 layout. No tabs, filter, tick boxes, tracker or detail window. FIX: a quest without a chapter
    (the event quests) shows its texts too.
    The options window (`EarlyOptionPages.ts`, scenario `options-v6`): 2006 `APP_OPTIONEX` (480 x 320) with v5's three tabs Video/Sound, Etc. and Game. A fourth tab, **Graphics**, is a custom addition on both profiles (`WndOptGraphics.ts`, `notes/graphics.md`): presets and the graphics-upgrade switches, Original = the 2006 look.
    Nearly every switch works: also the mouse sensitivity (V15 forces it to middle), Effect Duration, the flying roll of the camera (the sky does not roll), the old
    interface (the middle button turns the camera, the right button uses the action slot, no C key) and the key left of "1" for the monster names (v5
    `__S0810_NOTMONNAME`; V15's check box is gone). The privacy rows send the server's commands (`/traderefuse`...), which also print their line in the chat.
    Greyed: Glow and Env. Mapping (v5 greys them on a card without the effect). Saved without an effect: slang (every English word becomes "*****" either way)
    and the guide. The three other command styles do not stay (v5: only with the Korean language). Captions are cut at their boxes, as the original clips them.
    Nine English texts are empty in January 2006 (PK, PvP, Exploring rows): V15's are used (`V15_ENGLISH` in `lib/windows.mjs`).
    "Off SFX" has no v5 code: it hides the skill effects of other players, by its label. Gone with V15's window: gamma, brightness, shade, item effect, camera fix,
    expanded view, battle music; **what was set there before stays in force**, except the automatic attack and the battle music, which are always on.
    Character creation and selection (scenario `create-char-v6`): the 2006 `APP_CREATE_CHAR`, **no bank PIN** (it came with v15, `__2ND_PASSWORD_SYSTEM`): the
    character starts with "0000" and the first visit to the bank asks for a new one (`flyff_rules::pin::creation_pin`, bot test `v6_bank_pin`). It starts with the
    first hair and face (V15: random). The selection writes "Empty" and has no green fill behind the selected slot (v5).
    The guild windows (scenario `guild-v6`): the 2006 `APP_GUILD` (352 x 368) with four tabs (no agit page), the member list of v5 (plain headers, character order, the marks
    and hats of `icon_IconMessenger.inc`), "0 Win / 0 Lose / 0 Surrender", the naming, invitation (without the guild's name), logo and bank windows (no log, no dragon cloak).
    The contribution window is the 2006 `APP_GUILD_MERIT` under `APP_GUILD_MERIT1`: its **PXP box** gives a full PXP bar for one guild point and empties the bar (v5
    `OnGuildContribution`; `GuildContributionReq.pxp`, ignored from v7 on; bot test `v6_guild_pxp`). Long captions are cut at their boxes, as the original clips them.
    The guild ranking boards (scenario `guild-ranking-v6`, `crates/flyff-game/src/social/guild/ranking.rs`, `WndGuildRank.ts`): three entries at the bankers Juria, Helena and Ollien open
    `APP_RANK_GUILD`, `_WAR`, `_INFO` (384 x 368), eight boards of at most 20 guilds. The rules come from V15's `Database.sql` (`MAKE_RANKING_STR`). Differences on purpose: guilds of
    game master accounts are listed (the user, 2026-12-03); level and playing time are those of all members, not the master's; made when asked; no unnamed guilds.
    The bank (scenario `bank-v6`): `APP_COMMON_BANK` is the same file content in both versions; the two password windows and the quantity box have their January texts
    ("Bank Password" where V15 says "PIN", "Move Penya", cut off at their boxes as in the 2006 still). **Quest items** (v5 `__S050504_QUESTITEM`, `bank_holds_quest_items`, bot
    test `v6_bank_quest_items`): with the common bank scroll they neither leave another character's compartment nor go from one to another; V15 dropped that.
    Kept from V15 on purpose: a full compartment still takes pieces that fit on a stack (v5 refused), three wrong passwords lock the bank for 15 minutes (neither original did).
    Piercing (scenario `piercing-v6`): the 2006 `APP_PIERCING` (208 x 336) beside the inventory, the price in plain digits, a "1" on a stack, no enchant effect (v5). Its English captions are empty in
    January 2006: "Piercing", "Item", "Gprotect" from V15, "Item Piercing" from January's own menu text, "Material" and "Price :" translated (`V15_ENGLISH`). The slot rules are those of V15's
    branch before v8 (the die and the scroll need the suit first; a new suit empties them); in v5 each slot stood alone. The question is January's "Do you pierce this item?" (v5 showed the bounty text).
    Five texts of January 2006 have no English ("piercing succeeded" was one): the converter takes V15's.
    The player shop (scenario `vendor-v6`, two players): the price and purchase windows (256 x 160, the numbers of the purchase in plain digits) and the shop chat (one text, no tabs; joins and
    leaves for everybody, no sale lines, "PkVictimsay :" as v5 wrote it). Their art is V15's: January's has the Korean title painted in, else the same pixels. The stack counts are blue.
    The shop opens the inventory beside it (both versions, as in the original). Left as in V15: the title rules (v5: up to 37 characters, no forbidden names), and v5's client refused cash shop
    items here ("You can not trade a pay item."), which V15 commented out.
    The hair shop (scenario `beauty-v6`, bot test `v6_hair_shop`): `APP_BEAUTY_SHOP` (416 x 368) under the id of V15's successor `APP_BEAUTY_SHOP_EX`. The arrows change the style, three painted colour
    bars (0.3 to 1.0 of a channel), no confirmation box, plain digits (v5 `CWndBeautyShop`). Prices before v8 (`hair_cost`; v5 `CMover::GetHairCost`): styles 1-5 2 500, others 4 000; a colour 13 penya
    per step up and 7 per step down in each channel. Our own: the caption "Total Price :" is 14 px wider than in 2006, it was cut off; an unchanged look is not sent.
    Help, FAQ and Tip (scenario `help-v6`; new on both versions, the start menu entries led nowhere): 2006 sizes (496 x 352), the question in its own field. `help.inc` and `treeHelp.inc` of January
    2006 name 44 topics differently in English: the converter pairs them by their Korean names (8 of 322 stay without a topic). V15's own files have the same fault in 59 places; left, as the original.
    The dialogs with January texts (`lib/windows.mjs`: buy, sell, drop, trade, party, friend, duel, guild war..., the shop): only those whose English is complete. Kept from V15: `APP_DELETE_CHAR` (garbled
    English) and every window without English texts. Not for v6: server selection (one server), web shop, premium sale warning, mail (no NPC offers it).
    **The conversation with an NPC** (`APP_DIALOG`, 512 x 272, under the id of V15's `APP_DIALOG_EX`; `hasOldDialog`, server `early::old_quest_dialogs`; bot test `v6_quest_dialog`, scenario `dialog-v6`): the flow
    before `__IMPROVE_QUEST_INTERFACE` (v15). The running quests that end at this NPC come first, one per Ok ("not enough..." or the hand-in); then the offers: a single one begins at once, several are plain keys. No New / Current
    Quest lists, no offers for a later level. Kept from the original: two offers of the same title show as one key (Mikyel's 2001 and 2002), and after a hand-in the next running quest is skipped until the next talk. Ours: the place in
    the list is kept per player (the original shared it per NPC). The window is modal as in V15's pre-v15 code; v5's was not.
    **Quest marks** ("!" and "?" over the NPCs and on the minimap): on, a **developer decision** (2026-12-03, `hasQuestMarks`). The rule is the one before v15: grey "!" = a quest you cannot begin, orange "!" = a
    new one, grey "?" = in progress, orange "?" = to hand in; the art is January's. The evidence for and against: `notes/decisions.md`.
  - **Not done:** the rest of `v6-research/ui-layouts-v6-vs-v15.txt`, the per-skill stop toggle of the skill tree (the arrow is only
    drawn). The state names are the January texts ("Not Available."); the later stills have "AFK"; the user keeps the January ones (2026-12-03).
- **Guesses**, marked in the code and the report: propJob's BOW factor (v6 has none; the YOYO factor stands in),
  `dwSkillReady` as `dwCastingTime`, `DST_BLOCK` (defined nowhere, v6 included) written as no stat.
- **Self-checks** at the end: known English texts must land in their tables, or the run fails.

## Status (2026-12-01)

- The server loads the converted data with **0 errors** (237 warnings: optional V15-only files v6 lacks, number
  overflows V15 has too, a few vendor rules that find no item).
- The web client logs in, creates a character and enters 2006 Flaris.
- **Level cap 120, confirmed:** the job chart of the official Korean site (flyff.com, Wayback Machine capture of
  2006-05-29, in the user's `E:\Flyff\v6 website assets\level cap v6 confirmed.png`) runs 1 -> 15 (first job) -> 60
  (second job) -> 120. `MAX_LEVEL` is 120 (V15's header; v6's own header says 150 and its EXP table goes to 200, so
  the cap was the game's rule, not the data's). A Vagrant stops at 15 and a first job at 60 and earn nothing there,
  PXP included, until the job change (v5). A second job at 120 earns no EXP (it reads 0, as in v5; V15's rule for v7-9
  fills it to the next row - 1), **but its PXP still fills, so skills keep levelling to their own maximum (10 or
  20): a developer decision** (the project owner, 2026-12-02). The v5 code stopped the PXP at 120 too, and no 2006
  source settles it; the owner is asking the original developers. One line to change back in
  `flyff_rules::progression::level_up_math` (`early_pro_cap`). **Verified** with `scenario level-cap-v6` (GM
  `/addexp`, a fork command, past each cap; at 120 a Clean Hit spends 1 PXP and `/addexp` refills it with EXP at 0;
  kills at 120).
- **When v6 ended:** the USA server's Version 7 went live on **2007-01-31** ("Posted by Ceilidhs on January 31, 2007",
  the user's `flyff v7 release 2.png`). It brought the Skill Point System (so skill EXP is pre-v7, the
  `game_version < 7` switch) and, absent from v6: the inventory wastebasket, 5 Blinkwings
  for new characters, the M-key map of every map with party members as green arrows, the hide-name options, R to
  reply to a whisper (and whisper from a name in the chat), guards patrolling the towns on server 4. Candidates for
  the switch-offs.
- **Faces and hairs by version** (`flyff_rules::appearance::appearance_limits`): v6 has 5 head models per sex
  (`Part_femaleHead01-05.o3d`) and its header says `MAX_BASE_HAIR 5`, `MAX_HAIR 10`, `MAX_HEAD 5`, so creation
  offers 5 hairs and 5 faces (the lobby refuses more; `creationMeshes` in `charCreateController.ts`) and the face
  shop refuses a face from 5 (no v6 NPC offers the face shop; the hair shop is at Iske in Flaris and Ann in Saint Morning). Before this, creation offered V15's
  11 faces and faces 6-11 rendered blank; the test character's face 11 was set to 5 in `.dev-v6/data/flyff.db`.
- **Switched off: what came after v6.** Two places:
  - *Code, by `gameplay.game_version`* (`web/src/game/versionFeatures.ts`): before v7 (the quest marks are on, see there)
    no wastebasket (no `WndInventoryGarbage.dds` in the 2006
    client), no options to hide player names, no whisper reply (R, `/r`) and no whisper by a right click on a chat line (no
    `m_szWhisperName` in v5). Applets not in the 2006 `resdata.inc`: the quick party window (v8), backpack (v11), lord skills
    (v12), couple, housing (v13), guild furniture (v15); their keys and start-menu entries are gone. No campus entry in the player
    menu. Server: no lord elections and events before v12 (`flyff_rules::early::has_lord`); the upgrade packets of later
    versions do nothing before their version (`has_packet_since`, V15 `DPSrvr.cpp:275-291`): the safe upgrade (v14), element
    removal (v10), element change (v13), socket removal (v11). Bot test `v6_upgrade_gates`.
  - *`config.env`*: the repack's extras (`features.*`) and the later events. Checked against v5 where in doubt: the block formula
    without `improved_block_calculation` and `dmgcorrect` is v5's, arrows are consumed (only since `629da31`, 2026-12-06: the switch was set but the server's `ArrowDown` was an
    empty seam; bot test `playerbot_bow`), potions stop at their cap, a collision
    ends the walk. The list of what stays on, and why, is in the file. `events.drop_item_remove` is off (v5 has no such event):
    dropped items and penya lie on the ground. `all_cs_price` / `all_pet_price` = 0 keep the prices of the data (new meaning of 0).
  - The 2006 `resdata.inc` has mail (`APP_POST`), so mail stays. The guards in the towns came with v7 too; they belong to the
    PK-server decision and stay.
  - **The 2006 bag:** 42 slots (`features.inventory_168 = false`) and the stack sizes of the data (cards and dice 10, food 99;
    `DataOptions::data_pack_sizes`, `game_version < 15`; `max_pack_item` is only a cap). The bag size is fixed when a database is
    created: an older one needs `node profiles/v6/migrate-bag.mjs` once (header comment; done here on 2026-12-02, backup
    `.dev-v6/backups/flyff-before-bag-42.db`). Worn items, slots and action-bar shortcuts are kept. The data fingerprint covers
    the loading options now: before, the client kept cached prices and stack sizes after a config change. Verified: create,
    stack split, relog, `vendor-early`, `skill-exp-v6`, `dice-upgrade`, `dice-piercing`. Not checked: a new character, a full bag.
  - **Still V15 / repack:** the weapon attack formulas (v5: wand `(INT-10)*f + 1.2*Lv` with charge, bow `((DEX-14)*4 + 1.3*Lv + 0.2*STR)*0.7`, other
    constants per weapon); `rates.party_exp` 10; the buff strip and the V15 window layouts.
  - **Checked** in the real client: the six applet keys open nothing, start menu, options, inventory and marks (2 with the gate
    open at the same spot, 0 closed), penya on the ground. Scenarios `monster-speed`, `skill-exp-v6`, `level-cap-v6`,
    `early-death`, `dice-upgrade`, `teleport-back`, `vendor-early`, `pk-ctrl-hidden` pass. Most flags were not tried one by one.
- **The tooltip of the character selection** names the stats STR / STA / DEX / INT, a marked **text patch** (the user's decision of 2026-12-03, `CLIENT_TEXTS` in `convert.mjs`, in the report under
  `textPatches`): so do the other windows of the same client. Its own English text was Power / Strength / Alacrity / Intelligence. Scenario `select-tooltip`.
- **The skill reset** (scroll `II_SYS_SYS_SCR_RECCURENCE`, `/InitSkillExp`, the admin edit) does nothing on v6 and the scroll is kept: it gives back skill points, which came with v7. v5 put the skills to level 1
  and their EXP into a pool to spend again; the pool is not built. Bot test `v6_skill_exp`.
- **The EXP box** (`CI_EXPBOX`, before v9; server `world/ctrl/exp_box.rs`, client `features/hud/status/expBox.ts`): a death that cost EXP
  leaves a box where the character died, made at the lodestar revival or when a dead character leaves. 30 % of the loss, for its
  owner only, one click opens it in 10 s (the casting bar; moving gives it up), gone after 30 minutes or with a server restart. The
  frame names the owner and the time left. PK deaths leave one too while `events.pk_cost` is on (they cost EXP then).
  Rules: V15's `CreateExpBox`. **Era by witness only:** neither the v5 source nor the January 2006 data has the box; the project owner
  remembers it and a video of about 2006 shows it in the Saint Morning arena. Data from V15 (converter): the `propCtrl.txt` and
  `mdlDyna.inc` rows, `Ctrl_GenGhost.o3d` and its texture. One difference: the owner and the time come with `SpawnCtrl`
  (fields 100, 101), not by a request; and the last steps to the box do not count as a movement (the server's character arrives first).
- **The element glows of water, wind and earth weapons** (`convert.mjs`; the client's `web/src/render/sfx/weaponGlow.ts`): the
  January data names `sfx_ItemWater01` / `sfx_ItemWind01` / `sfx_ItemEarth01` in `mdlDyna.inc` but ships only `sfx_ItemFire01.sfx`
  (before the client's `__XEFFECT1006` switch every element glowed with fire). The user remembers the glow "varied by element",
  so the three `.sfx` files and their textures come from V15 (a later 2006 patch). Electricity's beam textures
  (`etc_elec01..18.tga`) are in the January data.
- **The rares the January 2006 data lacks** (`profiles/v6/lib/rares.mjs`; the user's decisions of 2026-12-08: the rare weapons
  "were 100% in the game", the bots were "just missing green equipment"). **Era by witness**: the January data is a snapshot; the
  user's stills (an Assist with an Angel Stick) and memory date them to v6. From V15:
  - the rare weapons Guardian (60), Historic (75), Angel (90), Legendary Golden (105) for all ten kinds (40 items, ids 22026..);
  - the **green armour sets** (`dwItemRare` 200): first jobs at 60 (Recorn, Rebron, Shurand, Ahes), second jobs at 75 / 90 / 105
    (Knight Warpon / Wees / Ectro, Blade Einy / Dayst / Hanes, ...) and the second 105 line (Knighert, Blain, Jesis, Ranerz,
    Rimyth, Billst, Psykon, Ellist and the female sets), 288 pieces with their **set bonuses** (72 `SetItem` blocks renumbered
    after v6's 26). Checked against Flyff Universe's set list 5-105 (madrigalinside, the user, 2026-12-08): all 98 sets are in
    the January data (5-45) or imported; Universe's names differ for two (Neition = Nation, Ellis = Ellist). The 60 / 75 / 90 sets wear 2006 art (the client's own parts: V15's rare sets are re-statted 2006
    looks); the 105 sets bring their parts. Left out: the 120 and hero sets (later versions);
  - rows, model rows, models, textures, icons (`dwReferTarget1`, the v12 ultimate link, blanked);
  - **drops**: the January data's own `propDropEvent.inc` already drops the 5-45 green sets and rare weapons by monster level
    (sets 2-14 / 15-29 / 30-44 / 45-59, weapons 1-15 / 15-30 / 30-45 / 45-60; every monster of that level). Added the same way
    (`propDropEvent.inc`, the user's decision of 2026-12-08: "use universes guide", madrigalinside "Monster drops by level
    range"): the green sets 60 / 75 / 90 / 105 at 65-79 / 80-94 / 95-109 / 100-125 (2006's chances per part: helmet and boots
    300,000, gauntlets 200,000, suit 100,000 of 3e9) and the shields (Light 5-10, Battle 11-22, Fury 23-32, Heavy 33-44, Avalon
    45-79, Ancient 65-116; 300,000; 2006 had no shield lines). The four rare weapon lines on the giants of Universe's bands
    (Guardian 59-65, Historic 67-76, Angel 77-98, Legendary Golden 105-120; 3,600,000 a line, written first in their
    `propMoverEx.inc` blocks: a pass stops at `Maxitem`, v6 walks in file order); giants without a 2006 block (Pire, Clawdoll,
    Rampage Butcher, Popcrank) get none. Meteonyker also drops the green sets (V15's Volkane Meteonyker's lines, 0.03 % a
    piece). Giant Kern's and Giant Glaphan's `DropKind` ranges widened to 110 and 120 (no 2006 range reached the 110 / 116 sets
    or the 107-120 weapons);
  - **no spawns for Clockworks or Meteonyker** (session 44 added field spawns; removed 2026-12-08, the user: "theyre behind
    quests"). In 2006 Clockworks came from the guild quest `QUEST_WARMON_LV1` (`propGuildQuest.inc`: a battle region in Darkon,
    3790-3990 x 3870-4060, spawn at 3892, 78, 3960; the pass from Haven after "About Great Monster Clockworks"); our server keeps
    guild quest states but does not spawn him there yet. Meteonyker has no 2006 spawn (the user doubts he was in v6). Their drop
    lists stay; today only a GM spawn reaches them. A GM `/createitem 22048` makes an Angel Stick. Seen in the browser
  (session 44): the weapons' icons, the Angel Stick in hand. Not yet seen: the green sets worn.
- **`DropKind` ranges as the file writes them** (before v7, `gameplay.game_version`): v5 reads `DropKind(ik3, a, b)`'s `a..=b`
  (`Project.cpp`); V15 replaces it by the monster's level - 5 ..= level - 2. Before session 44 v6 used V15's rule (a narrower
  band than the 2006 data's, e.g. Giant Glaphan 102-105 instead of 95-104). When the rule changed is not known.
- **`rates.piece_drop`** (custom, unset = 1): multiplies the roll of every named drop line (`GetPieceItemDropRateFactor`); the
  user's "100x drop rate, not a single green": `rates.item_drop` only decides whether a drop pass happens, as in 2006.
- **Item names before v9** (`gameplay.game_version`, client `features/tooltip/sections/head.ts`): green for `dwItemRare` 200,
  `dwName2` for 300 (V15 `PutItemName`'s `#else`); V15's `dwReferStat1` colours from v9. **No awakening before v11**
  (`__SYS_IDENTIFY`): the "Awakening Available" caption and its lines are gone on v6.
- **The world map (key M)**: V15's, as a convenience (the user's **developer decision**, 2026-12-02; the M-key map came with v7,
  in the v5 source M opens the Motion window). v6 has no continent outlines, so `convert.mjs` takes V15's
  `WdMadrigal.wld.cnt` (the same land and coordinates) without the Estia blocks, which carry their own sky and fog. Checked by
  screenshot in Flaris, Saint Morning and Darkon; Kebaras and the dungeons have no map (V15 neither). It is V15's map: Rhisis,
  Shaduwar, Valley of the Risen and its "Monster Info" show later content.
- **The karma PK system** (the "new PK policy" of 2005, v5 `__NPP_050308`; every rule gated on `gameplay.game_version
  < 8`, V15 unchanged). Rules `crates/flyff-rules/src/karma.rs`, server `crates/flyff-game/src/combat/pvp/karma.rs`,
  research and source references in `Documents\Flyff\v6-research\karma-catalog.md` (with the 2006 fan-site witness).
  - **Data:** the converter writes v6's `propKarma.txt` in V15's layout (13 grades, Glorious +50 000 .. Death -50 000;
    the numbers are V15's too); the server loads it (`GameData.karma`), the client gets it in the tables bundle.
  - **Karma** (`m_nSlaughter`) is kept in the honor doc (no schema change), sent with the player and by the new
    `SetKarma` (ext 0xFE000042, v5 `SET_SLAUGHTER_POINT`). Any negative karma is chaotic (`IsChaotic`: Rude and worse).
  - **Who can hit a player:** both in the same kind of zone and not a safety zone (Madrigal outside the towns is
    penalty PK, Kebaras free PK), not the same party or guild, no Vagrant, nobody flying; a chaotic target always, a
    targeted attack always (the client asks for Ctrl in a penalty zone), an area skill only inside a 60 s PK session.
  - **Karma changes:** the first hit of a session in a penalty zone -50 (-30 when semi-chaotic); a kill of a normal
    player -2000 more (so a first kill ends at **-2050**, as the v5 code orders it: `OnAttacked` before `OnDied`); a
    normal killing a chaotic gains the grade gap (not from a victim in the after-death state); a semi-chaotic victim
    moves one grade up. Recovery +1 per 120 / 12 / 6 s in the three semi-chaotic grades; chaotic grades never recover.
  - **A chaotic's death:** to a player (with `events.pk_cost`): `nDropGoldPercent` of the penya as a gold seed and
    `nDropItem` tries of `nDropPercent` (the first never a worn item), not for staff; any death: the EXP loss x0.7
    (Glorious) .. x1.3 (Death); the revival (and a logout while dead) goes to the only chaotic revival point, **Kebaras island**. Blinkwings do
    not work there; the three key warps out (Key of Kebaras Island) were already implemented (ctrl `UA_ITEM`).
  - **NPCs:** shop prices x the grade's factors (x0.95 .. x5 buying, x1.05 .. x0.2 selling; Death cannot trade,
    `TID_PK_MARKETNOUSE`), the client shows the same prices; town guards (`MI_GUARDIAN`) attack karma -2000 and below,
    the Kebaras guards (`MI_CHAOGUARDIAN`) karma above 0 (v5's fixed thresholds). Their names are a marked **text
    patch** (the user's decision): "Guardian NPC" and "Chaos Guardian NPC", the later official English text (V15
    `propMover.txt.txt`; the 2010 gpotato wiki says "Guardian NPC" too) instead of the 2006 client's "Guardian Npc" /
    "ChaoGuardian Npc" (`MOVER_TEXTS` in `convert.mjs`; the conversion fails if the v6 text differs; listed in
    `convert-report.json` under `textPatches`). The 37 Kebaras quests read their
    karma conditions and rewards (`SetBeginCondKarmaPoint`, `SetBeginCondChaotic`, `SetEndRewardKarmaPoint`; before,
    the parser dropped them).
  - **The Kebaras quests** (Heron, `PropQuest-DungeonandPK.inc` 4000-4037; no data patch needed). Every one needs
    **level 15** or more: below it Heron only says "Your aura shines brightly" (a level 3 chaotic sees no quest at all,
    as in 2006, when nobody under 15 could PK). By level band (15-21, 22-26, 27-31 ... 104-120) and karma:
    karma -2000 and below gets "Hunting the monsters(+2000)" (4036, 4000-4016: 200 kills of the band's Criminal
    monster, karma +2000); a chaotic above -2000 gets "...(recover the Karma point up to 0)" (4037, 4017-4033: 50
    kills, karma set to 0; at 15-25 also 4034: 10 Beads of Sin, karma 0); anyone 15-120 gets "Get a Key into Kebaras
    Island" (4035: 30 Beads of Sin for one Key of Kebaras Island). Heron lists them under "New Quest", or opens the
    quest at once when only one is new. (The quest "!" over him is on again since 2026-12-03.) The **Beads of Sin** lie on the ground in the fenced
    field west of the camp (`WdKebaras.rgn` respawn, 10 every 600 s, half at a time; the fan site's "some every five
    minutes"); the island's Criminal monsters drop the key itself at 1 %. The three warp pads use one key each (a click
    on the pad: the character walks onto it).
  - **Client:** every player's name in its grade's colour (v5 `RenderName`), a party member's in the party colour (it wins over the grade), the character window's "Disposition"
    line shows the grade and the karma, PK targeting gets Ctrl, the PK switch and the karma rules (the client never
    passed them before; V15 ships with PK off). GM `/p_Param <fame> <karma>` sets the karma. The blue names some
    players had are the good grades (Proper 1 000+ light blue .. Glorious navy; a normal player gains karma by
    killing chaotics). Before v13 the name reads `[fame title] name` (`GetFameName`: Trainer, Fighter, Gladiator ...
    by job line and fame 10 / 100 / 1 000 ...), also shown in the character window (in V15 too, where it read "-").
  - **The bounty board** (the "Guardian Master" in Flaris, `Npc_Reward`; v5's wanted system, which V15 dropped). A player
    PK-killed by another may put a bounty on that last killer: "Register Bounty" (`MMI_INPUT_REWARD`) asks for 1 000 ..
    200 000 000 penya and a message of up to 20 characters, plus a 10 % fee that is destroyed, and warns that the bounty
    lapses. Deposits on one player add up; the message changes only with a deposit of 30 % of the total or more; each
    deposit renews the end to 31 days (today 00:00 + 30 d 23:59:30). "Bounty List" (`MMI_SHOW_REWARD`) shows the top 100
    with the time the list was made; a double click on a row asks whether to locate that player for 1 000 penya (taken
    only when online): the answer gives the coordinates, and in the same world sets the navigator's destination marker
    (v5 drew a 3-D arrow for an hour). Whoever PK-kills a wanted player (any player kill outside duels and wars) gets the
    bounty: it falls where the player died as a "P.K Reward" gold item anyone may pick up, and every player reads
    "<killer> You were offered <gold> Penya as a reward, because you got the Bounty <name>." (the English text's order;
    v5 passed the two the other way round). The board lives in `server_kv pk.bounty_board`
    and is saved in one batch with the depositor's purse; it shows today's names, no deleted characters, and forgets lapsed entries at each deposit. FIXes: the murderer is saved
    (v5 lost it on relog); `TID_PK_POINT_DIFFER` gets the coordinates only (its English text has no slot for the world
    name v5 passed first). Server `combat/pvp/bounty.rs`, wire `Wanted*` (ext 0xFE000044-4A), client
    `features/pvp/bounty` and `ui/windows/bounty` (the three v6 layouts; the board rows drawn like the housing lists).
  - **The trial is switched off in this profile** (`FLYFF__GAMEPLAY__KARMA_TRIAL=false`, a **developer decision** of 2026-12-03, confirmed in game by the user; the reason is not its rules: it is only half built, the debuff is not shown properly; to be finished later; `true` brings it back):
    no offer, the request is refused, a trial that still runs ends at the next login without the karma. A chaotic's ways back are then the Kebaras quests and killing chaotics; the Scroll of
    Forgiveness is a cash item that no shop, drop or dialog of the data gives. Bot test `v6_trial` (`switched_off`), scenario `trial-offer-v6`. The rest of this entry is the trial when it is on.
  - **The trial** (`RECOVERCHAO_MODE`, "시련"; in the 2006 client: its window, texts and the four "P.K penalty"
    items; V15 removed it). After each revival a chaotic (-2000 and below) not in a trial is asked "You died as a
    criminal ... Do you want to suffer the trial?" (a Yes / No box here). Yes: `nStatLimitNum` of STR / STA / DEX /
    INT (drawn without repeats) lose `nStatLimitRate` % (the current grade's) for `dwStatLimitTime` **hours of play**
    (ColdHearted 1 stat 7 % 8 h, Brutal 2 stats 5 % 12 h, Death 2 stats 10 % 24 h), shown as the penalty icons;
    the player counts as semi-chaotic when attacking (`GetPKCase`); when the last cut ends the karma rises by the
    starting grade's `nKarmaRecoverNum` (+2000 / +4000 / +6000, "You have overcome all trail"). **Hours are a
    developer decision**: the v5 code passes seconds (its `*3600` is commented out, the tooltip prints HH:MM:SS),
    which would make each death a near-free +2000 (`flyff_rules::karma::TRIAL_SECONDS_PER_UNIT`). FIXes: no trial
    for a semi-chaotic (v5 gave the mode and no timer, so it never ended), no re-roll while one runs, the starting
    karma is saved (v5 lost it on relog: +0). Server `combat/pvp/trial.rs`, wire `RecoverChaoModeReq` (ext
    0xFE000043), client `features/pvp/trial`, the cut in `flyff_rules::stats::cut_stat` (server and wasm alike).
  - **Profile: the server-wide PK switch** is `events.pk` (`EVE_PK`), documented in `config.env`; on by default (the
    USA servers had one PK server; this world is it, a developer decision). The admin console switches it live
    (Events, `events.pk`). **Off:** no player can hit another outside duels and wars (the server's v6 hit rule refuses,
    as V15's pre-v8 `GetHitType` did, and the client refuses the Ctrl attack), so fights change no karma and nothing
    drops; no guards spawn (read at server start, V15's non-Korean rule). Karma a GM or a Kebaras quest sets still
    counts (name colour, shop prices, Kebaras revival), as in the original, where none of these read `EVE_PK`.
    `events.pk_cost` only matters with PK on (the chaotic drops). The client's level limit is 14 (v5 client:
    attacking needs level 15).
  - **Verified** with `scenario pk-karma-v6` (two players): PK switched off live (no hit, no karma), attack and kill karma, the colour seen by the other
    player, the chaotic penya drop and the killer's gain, the revival on Kebaras, the recovery. **Kebaras quests
    verified** with `scenario kebaras-quests-v6`: Heron's offers at karma 0 / -2050 / -50, 4001 (200 real kills,
    -2050 -> -50), 4018 (50 kills, -> 0), 4035 (a real Bead pickup, the rest by `/ci`; 30 Beads -> a key) and the
    Flaris warp pad (no key: refused; with the key: Flaris (6961, 3413), the key used). **Not checked in game yet:**
    the shop prices, the guards, the death EXP factor, the name colours by eye. **Trial verified** with `scenario
    trial-v6` (offer, accept, an 8 h INT cut 15 -> 14, relog, no second offer, end -2050 -> -50, no offer to a
    semi-chaotic). **Bounty board verified** with
    `scenario bounty-v6`; the extras below with `scenario pk-extras-v6`.
  - **The PK session on the client** (`UpdatePlayerEnemy`, ext 0xFE00004B; v5 `UPDATE_PLAYER_ENEMY`): every PK hit
    tells both players; for 60 s from the last one each may attack the other without Ctrl (a private shop too) and sees
    the crossed-swords flag over them (`XI_GEN_PVP_FLAG01`, `ENEMY_PK`). A death or a logout ends it for both. It shows
    when the attacker stays "normal" (karma above 50 before the hit; a chaotic never needed Ctrl). Client
    `web/src/features/pvp/pkEnemies.ts`.
  - **"Automatic P.K Mode"** (Options, Game tab; `FREEPK_MODE`): no Ctrl needed to attack an innocent in a penalty zone
    (a private shop still needs it). V15 hides the row; before v8 it stays.
  - **Ctrl + click starts the auto-attack** at once (V15 `#if __VER < 8`; v8 removed it). Without it a Ctrl click landed one
    hit and the second click started the auto-attack.
  - **The auto-attack starts** by Ctrl + click, a double click, a second click on the selected target, and an attack skill
    (V15's `g_Option.m_bAutoAttack`, an ini option without a window control, on by default; forced on for v6). v5's source has
    only the first two, but an emulator video of v6 shows the second click: **developer decision** of 2026-12-04, which undid
    review part 6's N1 (`notes/decisions.md`). Holding the button on a target attacks while it is held. **A wand takes the double click too** before v11
    (V15 `WndWorld.cpp:7249-7262`, `__CSC_VER11_2`; the user's report after part 6: with a wand, a double click gave one hit).
  - **The target marker is red only while attacking** (the button held on it, the auto-attack, a skill under way), white while
    only selected: `RenderSelectObj` (v5 `WndWorld.cpp:1408`, V15 `:3108-3112`). Upstream drew it red for any hostile focus,
    on V15 too; fixed for both.
  - **A chaotic killer loses little more** (`IncSlaughterPoint`, `CHAO_AND_NORMAL`): 5 at ColdHearted, 3 at Brutal, 1 at Death
    per innocent in a penalty zone, and nothing for the attack itself. Original, confirmed in the v5 source.
  - **No damage cut per PK kill before v9** (`__CHAO_DMGDEC`): V15 takes 5 % per PK value off a player's damage to
    players, up to 99 %. The karma kill count shares that field, so after 20 kills a v6 player hit for 1 %.
  - **No first strike for 10 s** after a duel (both players) or a guild war (`SetPKTargetLimit`): only chaotics and the
    opponents of a running session can be hit. v5 has it for party duels and wars, V15's pre-v8 code for solo duels too
    (that one is used).
  - **A PK kill 80+ levels apart** changes the fame like a duel (killer 80+ above: +1, the victim -1 %; killer 80+ below:
    +100 / -15 %). **FIX:** v5 and V15 both call `ChangeFame( this )` on the victim itself (it gains 5 and loses 5 %),
    against their own comment; here the killer is the winner.
  - **Duels** need no duel zone before v8: the menu offers them outside safety zones after the first job change; the
    server wants both in the same kind of zone (`duel_inspection_before_v8`). Leaving the zone loses the duel.
    A solo duelist killed by a third player ends the duel and counts as no PK kill (v5 `SubPVP`; a party duelist's death does).
    The Saint Morning arena (`RA_DANGER | RA_FIGHT`) is a penalty zone for server and client: Ctrl needed, -50 for the first hit.
    The profile turns the repack's `features.pvp_points_per_kill` off (a duel gave +6 fame instead of +5).
  - **Scroll of Forgiveness** (10427; V15's pre-v8 code, the 2006 fan site confirms it was in use): a chaotic goes one
    karma grade up (ColdHearted -> -1999); a normal player keeps the scroll. It is a cash item: no shop or drop has it.
  - **The 10 s logout wait** outside safety zones was already there (shared with V15): "Quit after N sec.", refused in
    combat; a dropped connection leaves the character in the world for 10 s. Staff leave at once.
  - Left out on purpose: v5's "no attack on your own victim" client text and the old 10-minute re-kill limit (pre-NPP code,
    not compiled), the 3-D bounty arrow (the navigator marker instead).
- **Durability** (`crates/flyff-rules/src/durability.rs`, `crates/flyff-game/src/item/durability.rs`; v5's rules, every one gated on
  `gameplay.game_version < 7`; removed from the game in v11):
  - **Wear**, per hit that is not a miss: the weapon loses `nAbrasion / 10` plus what the target's `nAbrasion` exceeds its `nHardness` by (a common
    sword on any monster: 143 of 7 200 000); a hit on a player wears one armour part (shield 50 %, else helmet 20 / suit 40 / gauntlet 25 /
    boots 15 %) by the weapon's abrasion less its hardness. x2 at 75 % and below, x3 at 50 % and below: about 27 000 hits from new to broken.
  - **Effect:** full above 75 %, x0.8 above 50 %, x0.6 above 0 %, nothing at 0 % ("There is no durability about an item...").
  - **Repair:** the five smiths with `MMI_REPAIR` (Boboko, Bozman, Roocky, Chenbing, Rocbin), bag items only, missing percent x
    (price / 1000 + 1) penya. The repaired percents add up; at 100 the item is worth one more upgrade level (v5 `m_nRepairNumber`). No repair limit.
  - **Why v5 and not V15's `#if __VER < 11` code:** the January 2006 `propItem` has v5's `nHardness` column (V15 put `nMaxRepair` there; the converter maps
    it back), its repair-limit columns are empty, and the 2006 tooltip still shows one percentage, not V15's "x% / y%".
  - FIX against v5: the server checks that a smith is near, that the item is not worn and that no id counts twice. The warning at 0 % comes from
    the server with each hit (v5: the client, per swing). The repair list empties after Ok, and a right click gives an item back. A wear counts from the next hit.
  - GM `/durability <0-100>` (fork): everything worn.
  - **Verified:** bot test `v6_durability` (exact wear, effect, repair, relog), scenario `durability-v6` (stats, tooltip, menu, window by hand).
- **The collector** (`crates/flyff-game/src/item/collect/early.rs`, `web/src/features/collecting`; v5's `__XCOLLECT0705`, gated on
  `gameplay.game_version < 7`; the v11 collecting next to it shares only the name):
  - **Catchers:** the `RANK_MATERIAL` spawn lines count (V15 skips them): MineCatcher, EronsCatcher, KrasecCatcher, GuruCatcher, three of each.
  - **How:** kill one, wear a collector (level 15; NPC Lui and others), click the corpse, use the motion "Collect Supplement". Each second takes 20
    units; a supplement comes per 50 / 40 / 30 / 20 units (Collecter, V3, Power, Ultra). The corpse shrinks and goes when its 2000 units are gone or after 180 s.
    For 40 s it is the killer's and the party's. Walking or taking off the tool ends it; stepping backwards is refused, as in v5.
  - FIX against v5: the server checks the distance, never gives more than is left, says when the bag is full, and tells every collector that it is empty.
  - **Verified:** bot test `v6_collector` (also: version 15 has no catchers and an ordinary corpse), scenario `collector-v6` (motion, effect, shrinking).
  - What the supplements are for in v6 is open (`Documents\Flyff\notes\collector.md`): dice upgrades and repair do not use them.
- **Skills that level up with use** (`crates/flyff-rules/src/skill_exp.rs`, `crates/flyff-game/src/skill/exp.rs`;
  ported from the v5 source's `CMover::IncSkillExp`, src:_Common/MoverParam.cpp:1141-1260; every rule gated on
  `gameplay.game_version < 7`, V15 unchanged):
  - **PXP**: kill and quest EXP fill the PXP pool of the level first (`expCharacter`'s second column: 1 at level 1,
    19 at 20, 1 794 at 57), only the rest becomes EXP. A level-up keeps the pool; a death that costs EXP (level 11
    and above, no blessing) empties it.
  - **A use**: a melee skill when its motion starts, a magic skill at its first shot. Resurrection gains
    not at its cast but when the dead player accepts it (v5 `OnResurrectionOK`; `tests/tests/v6_resurrection.rs`): the level
    row's `dwExp` PXP is taken and its `dwSkillExp` added to the skill; at `expSkill[level + 1]` (40, 100, 138 ... 12 000)
    the skill goes up a level and its EXP restarts at 0. Not enough PXP: the skill works and gains nothing. It stops at
    `dwExpertMax`. Clean Hit: +4 a use at level 1 (free), so level 2 after 10 uses; at level 6 a use costs 1 PXP for +2.
  - **No skill points**: the job's skills are level 1 from the start (job change, `/level`, and any character at load
    whose learned skill is at 0); a level-up grants no points. `features.auto_skill_max = false` in `config.env`.
    Using a skill still needs its character level and prerequisite skill levels (the existing cast checks).
  - **No job-level cap**: the "two skill levels per job level" block of `IncSkillExp` is compiled out by
    `__11_MONTH_JOB_PRO`, which this source always defines, so job levels play no part.
  - **Not ported**: the per-skill switch that stops a skill from gaining (`bStop`, a toggle in the old skill window and
    its packet); every skill gains. The `skillExpRate` factor (`__CONSTANT0401`) was off.
  - Wire (fork-only additions): `SetSkillExp` (ext 0xFE000041, v5 `SNAPSHOTTYPE_SETSKILLEXP`: skill, level, EXP, PXP,
    level-up), `pxp` on `SetExperience` and `PlayerSelf`, `exp` on `Skill`. Stored in the `skills` document (`exp` per
    slot, `pxp`), no new column.
  - Client: the status window's second small gauge (the rest bonus in V15) shows PXP with its percent, as the v6
    window's "Pxp." bar did (uncapped: a full pool reads 100.00 %, v5 `WndField.cpp:6824`; at low levels the cap is 1-2
    PXP, so one kill fills it); the skill window's header shows the skill EXP in percent (rounded as v5's `%7.2f`); the level-up says
    so in the chat like a GM skill level. The old skill window (`APP_SKILL`) itself is part of the v6 windows piece.
  - **Verified** with `scenario skill-exp-v6` (about 2 minutes, only on the character VSixTest): the 18 skills at level 1
    after `/level mercenary 20` and no points; kills filling PXP (0 -> 18 of 19); Clean Hit landing (the client's
    skill-hit counter), +4 a use and level 2 after 10 hits; level 6 costing 1
    PXP for +2; skill EXP and PXP kept over a relog. The death PXP clear is not checked in game.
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
- **The small v7 rules** (`crates/flyff-rules/src/early.rs`, the `__VER < 8` / `< 9` branches; all gated on
  `gameplay.game_version`, V15 unchanged):
  - death penalty hard-coded by level (`GetDieDecExp`): revive with 80/60/50/40/30 % HP (levels 1/2/≤5/≤10/above),
    lose 2 % of the next level's EXP at 11-15 and 3 % above, nothing up to 10; an active blessing (`SM_REVIVAL`) spares
    the loss and is used up. A loss also empties PXP (skill EXP above); a chaotic loses more by the karma factor (karma / PK below).
  - the Resurrection scroll costs no EXP and restores 80..30 % HP up to level 15, only 10 % above (no last `else`).
  - after death (below the EXP of the last penalty): kill EXP x1.5 and critical +22; below 30 % HP: critical up to +22
    and kill EXP up to +20 % (solo and party shares).
  - the lodestar revival only raises MP and FP to that rate, it never cuts them (v9 set them; bot test `v6_everyday`).
  - a skill buff cast again, at any level, only renews the time: the level on the target stays, higher or lower (v8: a
    higher one replaces, a lower one is refused; `v6_everyday`). A shorter new time does not shorten the running one, as in
    V15's pre-v8 code (`__PVPDEBUFSKILL`, undated); v5 always set the new time.
  - monster summons (the giants, Serus Uriel...): a try every 20 s, only when all summons are dead, then the whole group at
    once (before v12; V15: every 10 s, one at a time; `v6_everyday`).
  - a left click on another monster stops the auto-attack and selects it (v11 queues it as the next target); a click on the
    current target still starts the attack. Scenario `click-target`, both versions.
  - the battle music always plays (v9 removed it, v15 made it an option). Same scenario.
  - element combat (before v13, `combat/element.rs`; V15: the table of `ItemUpgrade.lua`). Fire > wind > earth > electricity > water >
    fire. Normal hits, only when both sides have an element: the same one: 30 % of the hits do 1 damage; the attacker weaker:
    ATK -(level + 10) %, DEF +(level + 5) %; stronger: ATK +(level + 10) %, DEF -(level + 5) %. The commercial stones add 20 to the
    better side's plus (attack stone in the striking hand, defense stone in the suit). Monsters count as level 1; nearly all 2006
    monsters have an element. Melee skills and wand shots instead add 4 damage per element level of the weapon after defense (or its
    own `wItemEAtk`), less the target's resistance. v5 also cut that by 20 % per level the target is above; left out, because the
    level factor of V15's pre-v9 code (which v5 lacks) already runs. Magic skills are unchanged. Bot test `v6_elements`.
  - magic cast times as in v5 (`gameplay.v5_cast_times`, a developer decision of 2026-12-03 to see how it feels; `false` in `config.env`
    = V15's): the first casting motion, then half of the data's `dwSkillReady` (Heal + 0.3 s, Avalanche + 2 s). V15 takes a quarter
    with the motion in it. No casting bar for spells (v5 has one for items only). Bot test `v6_cast_times`, scenario `cast-times`.
  - the target's buffs and debuffs are icons under its bar (`RenderMoverBuff`, v5 `WndWorld.cpp:5288`): 24 px, 8 a row, blinking below
    20 s, name and time on hover. Only in the vanilla target frame (`additional_target_info = false`). Scenario `target-buffs`.
  - fly-by knock-up on 30 % of critical hits, players too (v9: 15 %, monsters only).
  - attack mode lasts 5 s (v9: 10 s) and only attacking starts it (v9: being hit too); natural HP/MP/FP regeneration
    without v9's 10 % cut.
  - player shops: 30 slots, price at most 1000 x the NPC price (the client says `TID_GAME_LIMITSELL`; v5 checked 100 x,
    V15's pre-v8 branch 1000 x, the packed v6 `Neuz.exe` cannot tell, and the "100 times" text was never updated even in
    V15: 1000 x kept by the user's choice, 2026-12-01; an item with NPC price 0 cannot be offered), a buyer short of
    money buys as many as he can pay for, no "3 m from an NPC" rule (v9). The client shows the pre-v8 window
    (`APP_VENDOREX`, 256 x 320, "Player Shop"; `AppletRegistry.versionApp` maps the start menu's `APP_VENDOR_REVISION`
    to it): 30 icons in six columns with no name or price beside them (the price is in the tooltip), the price window
    starts at the NPC price and its Max sets that price, OK opens the shop and Cancel closes it without a box, the
    owner cannot press the own goods (a right click still takes one back), no Reset and no saved list (v11), no
    wallet check before a purchase (v8). The server keeps two money guards of the fork that the pre-v8 original lacks
    (review part 4, I2): registering refuses when wallet + goods would pass 2.1 billion (`TID_GAME_VENDOR_MAX_ALL_GOLD`),
    and a sale that would push the seller past the penya cap is refused where the original cut it. `scenario vendor-early` checks the owner
    side, `vendor-v6` a visitor who talks and buys. The labels "Shop Name" and "Item to Sell" are
    cut off: the 2006 layout gives them 52-54 px and controls clip to their rect.
  - monster AI (`__AI_0509`): gives up after 20 s without landing an attack, the only leash is 120 m from the target,
    no switch to the next party member, no retreat from safety zones, no full heal on the way home, a returning
    monster can be hit and counters after 5 s, an idle monster warps home after 10 s. Not ported: PATROL states
    (absent in Rust).
  - monster speed (before `__AI_0509`): a monster strolls, chases and walks home at its full `fSpeed` (v9 halved it
    at creation and made up with the factors 2.0 chasing and 2.66 returning; v6 had no factor at all). Server:
    `Worlds::spawn_mover` keeps the full speed, the AI sends no factor; client: `buildMoverParams`. Without the
    factor a returning monster collides and gets position corrections like any other (v9 exempted factor > 1.9).
    The walk animation does not follow the speed before v9 (no `fFrame` column): the converter writes the V15
    `fFrame` column (`dwVerticalRate`) as 0, the v9 code's "no factor". Not ported: the pre-v9 `m_fAniSpeed` tweaks
    (a player's walk at 1.5 / 0.7 with a speed buff / debuff, a slowed NPC at 0.5). **Verified** with `scenario
    monster-speed` (Small Aibatt, fSpeed 0.075 per frame: stroll 0.074-0.077, chase 0.071-0.078, way home
    0.073-0.080; V15 would stroll at 0.0375 and return at 0.0998). Static `.dyo` NPCs are placed before the version
    is known and would keep v9's halving if their prop were `AII_MONSTER` (not checked whether any is).
  - Verified in game with `scenario early-death` (death and revival by level) and `scenario monster-speed`; the rest
    is unit-tested.
  - penya on the ground (`DropGold`, the legacy `DROPGOLD`): drag the purse from the bag onto the world, the amount
    box, at most 30 000 (more is cut with `TID_GAME_LIMITMONEY`), a gold seed 1 m from the player. With
    `events.drop_item_remove` (on by default on V15, off in this profile's `config.env`) the penya is only taken. Verified with the probe hook
    `penyaDrop(n)` (the amount box's OK path): 1 000 and 50 000 -> 30 000 taken, both seeds lie on the ground and give
    the 31 000 back; the drag itself was not driven by the harness.
- **Known bug (client, any version):** after `/InvenClear` the first created item gets object id 0, which the client
  keeps but shows in no bag slot (`objIndex[0] = -1`). The `dice-upgrade` scenario works around it with a filler.
- Not done: everything else that makes it play like v6 (skill EXP, karma PK, the v6 NPC dialog scripts, the v6
  windows). See the plan.

## The weather (before v7)

`crates/flyff-game/src/event/weather.rs`, after v5 `_Common/Environment.cpp`. By the real calendar (`server.timezone`): snow in December, January and February, rain in the other
months. Once a minute 5 in 1440 starts it, so it comes after about 5 hours on average; it lasts at least 10 minutes. The first 10 minutes after a server start are dry. GM: `/FallRain`
(`/frain`), `/FallSnow` (`/fs`) show within a minute and stay, `/StopRain` (`/sr`) or `/StopSnow` (`/ss`) end any weather at once. Always shown (no option before v7), not in
indoor worlds. The snow that never ends on Kebaras came with v11.
