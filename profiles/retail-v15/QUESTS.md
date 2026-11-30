# Retail V15 quest status wontfix: retired (`removequest.txt`) | wontfix: retired (`removequest.txt`) | wontfix: retired (`removequest.txt`) | wontfix: retired (`removequest.txt`) | wontfix: retired (`removequest.txt`) | wontfix: retired (`removequest.txt`) | wontfix: retired (`removequest.txt`) | wontfix: retired (`removequest.txt`) | wontfix: retired (`removequest.txt`) |

The working list of quests that need attention, from the session 4 sweep (2026-12-01): the static audit of all 585
quests (`node tools/agent/quest-audit.mjs`) and the quests played end to end with the harness. From here on, quests
are investigated **one at a time**: `node tools/agent/harness.mjs scenario quest-run <id>` (one quest),
`scenario jobchange-second <first quest>` (a 2nd job chain). Update the status column as you go.

**Status:** `todo` not looked at · `investigating` · `fixed` (a code or data change; say where) · `data patch` (the
profile adds data the source bases lack; say what retail had and why the patch is the closest equivalent) · `wontfix`
(event, test or retired content, left off on purpose) · `verified` (played end to end).

**Fix policy:** engine bugs are fixed in code (an upstream `fix/*` PR when it is upstream-worthy). Missing data goes into
`profiles/retail-v15/overrides`, one quest at a time, as close to retail as we can find out (the quest's goal position,
the item text, old guides), and is marked `data patch` here so it is never taken for original data.

**References** (Flyff Universe, a mix of versions: compare, do not copy blindly): madrigalinside.com for items (monster
drops, ground spawn locations; the coordinates are in the page source, `madrigalinside['locations'][<id>]`) and
flyffipedia.com for whole quest chains with each step's dialogue (`/quests/overview?category=chain`). The job change
chains match V15; other chains may have changed. No captures of retail V15 survive.

## 1. Verified working

| Quests | What | Notes |
| --- | --- | --- |
| 151-154 | Mercenary 1st job change | `scenario jobchange-mercenary` |
| 57-66, 163-192 | **all eight 2nd job changes** (Knight, Blade, Jester, Ranger, Ringmaster, Billposter, Psykeeper, Elementor) | verified end to end with no GM help (2026-12-01), after the item spawns of section 2 |
| 77, 85, 94, 141, 161, 1019, 2003, 2014, 2055, 2060, 2069, 2083, 2085, 2099, 2120, 5016 | a sample of regular quests, levels 1-116 | all complete; several needed `/ci` only because the runner does not farm regular monster drops yet |
| 5022 | **master change** "Journey to becoming a Master" (Knight 120 -> Knight Master 60) | `scenario master-change` (2026-12-01); see below |
| 5023 | **hero change** "New Hero" (Knight Master 120 -> Knight Hero 121) | `scenario master-change --hero` (2026-12-01); see below |

Not tested yet: the Acrobat, Assist and Magician **1st** job changes, and every quest not listed here.

### The master and hero changes (5022, 5023)

There is no automatic master change and no "Master Grade" chain in V15. The Master Grade (1)-(6) quests on
madrigalinside.com ("[Master Quests] Leila": levels lowered by 10 and climbed back, Master Cloak at the end) are Flyff
Universe only and exist nowhere in our data.

- **Quest 5022** (`propQuest.inc`): giver and end NPC `MaDa_RedRobeGirl`. To start, level 120. To hand in, level 120 at
  **99.99% EXP** with **10 Rincruets** (Muffrins, levels 99-104) and **5 Popshifts** (Popcranks, levels 102-105),
  which are regular monster drops, not quest drops. Reward: 400 skill points.
- **The job change is in the NPC script**, not the quest (`mada_redrobegirl` #questEndComplete, ported as
  `content/npc/mada_redrobegirl.lua`). A pro job at 120 and 99.99% becomes its master job, then `InitStat`,
  `SetLevel(60)` and `AddGPPoint(-120)`. Result: level 60, stats 15, 118 GP.
- **Skill points:** the 400 are capped by the job's total (`CMover::AddSkillPoint`: Knight/Blade 870, Jester/Ranger
  910, Ringmaster 902, Billposter/Psykeeper 950, others 1280). A Knight with 658 ends at 870, the same in the C++.
- **Verified** with the gems farmed from real Muffrins and Popcranks and picked up. GM help: drop rate x10 while
  farming, EXP rate x1000 to reach 99.99% (there is no set-EXP command; at 120 the overflow is clamped to 99.99%,
  as in the C++).
- **Fixed (server):** the client showed 238 GP after the change until a relog (the server had 118). `InitStat`
  queues a dialog op that sets the GP on the client, while `AddGPPoint` sent its packet at once, so the stale 238
  arrived last. `AddGPPoint` now waits for the dialog ops when one is queued (`npc/helpers.rs` `add_gp`,
  `npc/engine.rs`), matching the call order of `ScriptLib.cpp`. Affects the hero change (5023) too.
- **Quest 5023 "New Hero"**: same NPC; a master at 120 and 99.99% EXP hands in **5 Dragon Hearts** and **10 Dragon
  Teeth** (Meteonyker, world 203) and **10 Mysterious Eyeballs** (Cyclops X, world 203). The dialogue asks for 10
  Dragon Hearts; the quest data (what the game checks) says 5. No quest reward; the script makes the master the hero
  of its job at level 121 (EXP 0), keeps the stats and adds 15 GP. **Verified** with every gem farmed from real kills
  (drop rate x30: the Meteonykers respawn slowly and Dragon Heart is about 3.3% per kill at x1; Red Meteonyker,
  the other Dragon Heart source, spawns nowhere).
- Also open on `MaDa_RedRobeGirl`: master/hero-only request quests (e.g. 2053, 2054: 30 gems for EXP), not tested.

## 2. Second job change: relics lying on the ground (done)

Five relics of the 2nd job quests exist nowhere in the VS19 or VS22 data. In Flyff Universe they **lie on the ground**
at fixed spots (madrigalinside.com "Spawn Locations"; "No monster drops this item"), and those spots match each
quest's own goal position. Restored as item respawn lines in `World/WdMadrigal/WdMadrigal.rgn` (one item, back 60 s
after pickup), through `quest-patches.json`. All four chains verified picking them up like a player.

| Quest | Chain | Item | Spawn (Flyff Universe) | Quest goal | Status |
| --- | --- | --- | --- | --- | --- |
| 164 (then 165) | Knight | Golden Helmet of Billaon (18169) | 3840, 4408 (behind the Darken Quest Office) | 3842, 4409 | **data patch**, verified |
| 169 (then 170) | Blade | Earring of Heren (18171) | 2984, 4768 (Heret, Darkon 3) | 2987, 4768 | **data patch**, verified |
| 186 | Psykeeper | Trace of Offerep (18178) | 4056, 4460 (Eienble Cave, Darkon 2) | 4056, 4458 | **data patch**, verified |
| 189 (then 190) | Elementor | Feather of Magic Power (18179) | 2964, 3040 | 2968, 3046 | **data patch**, verified |
| 191 | Elementor | Perfume of Lillip (18180) | 2652, 4584 | 2647, 4587 | **data patch**, verified |

History: 164, 169 and 186 were first patched as monster drops (Kidler, Small Hoppre, Captain Carrierbomb); replaced
the same day once the Flyff Universe spawn data showed the real mechanism. The respawn time (60 s) is a guess.

**Lead for section 5:** other quest items with "no known source" may be ground spawns too. Check their
madrigalinside.com pages first (the coordinates are in the page source, `madrigalinside['locations'][<id>]`).

## 3. NPCs that stand nowhere (the quest cannot start or end)

Neither world dataset places these NPCs. Decide per group: event content to leave off, or a feature to restore.

| Group | Quests | NPC(s) | Status |
| --- | --- | --- | --- |
| Karma / PK repentance | 4000-4037 (38) | KePe_Heron; its "Criminal" monsters (670-686, 719) never spawn either | todo (a real V15 feature) |
| New Support Officer | 5091-5106 (16) | MaFl_Newbie | todo (tutorial or support quests?) |
| Blessing of Alice | 5062-5068 | end NPC MaFl_Alice | wontfix: Korea only (`SetCharacter( "MaFl_Alice", LANG_KOR )`) |
| Old pre-V15 job change | 1, 3, 4 (Promote Mercenary / Assist / Magician) | Valin, Rooney, Mule | probably retired (replaced by 151+) |
| Old level-15 quests | 22, 1000, 1002-1007, 1012, 1013 | Masa, Geron, Roji, Macus, Dunkan, Neidan, Valin, Molang, Adin | wontfix: retired by retail (`removequest.txt`, section 6) |
| Old quests, not retired | 51, 52, 69 | Priest, Hans, Nevil of Prison (DuDk_CTRL) | todo |
| Wine (Beaujolais) | 80-82 | Furan (Flaris, Saint Morning, Darkon) | event? |
| Seasonal events | 98-100, 106, 119-121, 143-147, 5005-5013, 5024-5029, 5032-5038, 5045-5048, 5056-5061, 5072, 5077-5084, 5087-5090, 5107-5111 | Santa, Cupid, Snowman, Leprechaun, Ivil (Thanksgiving), Arbor Day, Star Festival, Nescafe, Teachers, Cooks, Van Harlen, ... | wontfix unless an event system wants them |
| Confession | 5004 | Priest of Confession (MaMa_PKNPC01) | todo (PK system?) |
| Test quests | 500, 501, 502 | Series1, Series2, MultiQuest1 | wontfix |

## 4. Monsters that never spawn

| Quest | What | Status |
| --- | --- | --- |
| 71, 72 | Death Mine and Roaches: the Pink and Blue Roach Larvae and Queens never spawn (the Death Mine not loaded or not spawning?) | todo |
| 1055 | The final chapter (4): [Deathbringer] Kheldor never spawns | todo |
| 4000-4037 | Karma: the Criminal monsters (section 3) | todo |

## 5. Needed items with no known source

The audit knows quest drops, monster drops (propMoverEx.inc), quest rewards and start items, shops and the four
`CreateItem` calls of the NPC scripts; these items come from none of them. Many belong to old quests without a giver
(they start from an item, or are retired): check each one when its quest is investigated.

| Quest | Title | Level | Giver | Items | Status |
| --- | --- | --- | --- | --- | --- |
| 16 | Deliver the Mark | 21 | (no giver) | Crest of Bulrox | todo |
| 18 | Letters to Family | 18 | (no giver) | Tina Letter | todo |
| 27 | Department of Flying Vehicles, Part Three | 19 | (no giver) | Marche Certificate | todo |
| 29 | A Broom for the Groom | 20 | (no giver) | Magic Broom | todo |
| 32 | Save Saint Pangs Pet! | 30 | (no giver) | Roli-Pang | todo |
| 33 | Whew!   What stinks? | 32 | (no giver) | Hearth Cargo | todo |
| 35 | The Mystery of Saint Holy, Part Two | 37 | (no giver) | Saint Holy | todo |
| 38 | Save the Garden!  Part Three | 43 | (no giver) | Live Tea | todo |
| 67 | Entering the Dekane Mine | 70 | MaDa_Cell | Rankashu Letter | todo |
| 70 | Keakoon in Mine(3) | 85 | DuDk_Nevil | Cargo of Drian | todo |
| 73 | Dwarpet Kazen | 85 | DuDk_Kazen | Cillin | todo |
| 85 | Plot of Colack | 35 | MaSa_Colack | Meteoritill | todo |
| 88 | Helper Text Book | 20 | MaFl_Is | Lesson 2 | todo |
| 96 | The 1st Bone Bowl | 44 | MaSa_Bowler | Black Curse Book, Black Heroca | todo |
| 105 | Uncovered Past | 20 | MaSa_Porgo | Disappearance Investigation | todo |
| 107 | Legend of Dreadpet <Big Thyred> | 20 | MaFl_Gergantes | Fortress Map | todo |
| 108 | Legend of Dreadpet <Krren Dacid> | 30 | MaFl_Gergantes | Temple Map | todo |
| 109 | Legend of Dreadpet <Moot Arvan> | 40 | MaFl_Gergantes | Boggy Map | todo |
| 118 | Legendary Redmantis (Part 3) | 60 | MaSa_Helgar | Emerald Mantis Egg | todo |
| 126 | New Puppy Yorrn | 5 | MaFl_Loyah | Yorrn | todo |
| 131 | Serus Uriel | 20 | MaFl_DrEstly | Piece of Key | todo |
| 134 | Great Clockwork War - 1st | 70 | MaDa_DrEst | War Remenant | todo |
| 135 | Great Clockwork War - 2nd | 70 | MaFl_DrEstern | War Scar | todo |
| 139 | Temple of Crowns | 45 | MaSa_SainMayor | Rubbed Copy of the Ivillis Revelation | todo |
| 1001 | Find Astro Paper | 15 | MaFl_Noier | Astro-Paper | todo |
| 1017 | Questioning | 20 | MaFl_Martinyc | Scholarship Application | todo |
| 1018 | Cracked Continent | 20 | MaFl_Martinyc | Stone Piece of Flaris, Stone Piece of Saintmorning, Stone Piece of Darkon | todo |
| 1021 | Chapter 1: Field of Bubble: The Strange Pattern | 20 | MaDa_CloneHachal | Piece of Strange Cloth | todo |
| 1024 | Chapter 2 Hill of Shade: The Great Troupe Leader. | 20 | MaSa_Rovanett | Piece of Unknown Cloth | todo |
| 1027 | Chapter 3 Purple Magician: The Secret of the Altar | 20 | MaSa_Gothante | Ancient Book | todo |
| 1028 | Chapter 3 Purple Magician: A Mysterious Bead. | 20 | MaSa_Gothante | Mysterious Red Gem, Mysterious Black Gem | todo |
| 1029 | Chapter 3 Purple Magician: The Great Magician Laola | 20 | MaDa_Laloa | Mysterious Red Gem, Mysterious Black Gem | todo |
| 1044 | Gergantes's request (3) | 121 | MaFl_Gergantes | Magic Liquor | todo |
| 1045 | Information about Red Powder (4) | 121 | MaFl_Gergantes | Red Powder | todo |
| 1048 | Exploration of New area (2) | 121 | MaHa_Ryan | Mysterious Box | todo |
| 2001 | Unknown Situation (1) | 7 | MaFl_Mikyel | Unknown Letter | todo |
| 2002 | Unknown Situation (1) | 7 | MaFl_Mikyel | Unknown Cerificate | todo |
| 2008 | Lyangglatang | 17 | MaFl_Mikyel | Nyanyang | todo |
| 2013 | Lost Documents | 23 | MaFl_Mikyel | Office Document | todo |
| 2015 | Unknown Situation (2) | 25 | MaFl_Mikyel | Unknown Letter | todo |
| 5000 | Gather Leaves 01 | 1 | (no giver) | Leaf | todo |
| 5001 | Gather Leaves 02 | 1 | (no giver) | Leaf | todo |
| 5002 | Gather Leaves 03 | 1 | (no giver) | Leaf | todo |
| 5003 | Gather Leaves 04 | 1 | (no giver) | Leaf | todo |
| 5030 | Fun fun fun Kawibawibo! | 1 | (no giver) | Mosquito | todo |
| 5042 | Introcuction to Shields |  | MaFl_Luda | Long Sword | todo |
| 5049 | Cursed! | 1 | (no giver) | Red Candle, Charm | todo |
| 5050 | Cursed Again!  Lucky you! | 1 | (no giver) | Red Candle, Charm | todo |
| 5051 | Return of the Curse! | 1 | (no giver) | Red Candle, Charm | todo |
| 5052 | Rescue the 'Snow Flakes' | 1 | (no giver) | Snow Flake | todo |
| 5053 | Rescue the 'Snow Fairies' | 1 | (no giver) | Snow Fairy | todo |
| 5058 | What is the Candy? | 1 | (no giver) | Red Cotton Candy, Blue Cotton Candy, Green Cotton Candy | todo |
| 5069 | Lost Cuisine Recipe | 1 | (no giver) | Recipe of legend-Introduction, Recipe of legend-Material, Recipe of legend-Cookery, Recipe of legend-Decoration, Recipe of legend-Appreciation | todo |
| 5073 | Melon's diet plan! | 1 | (no giver) | Exercise with Boboku, Freesia Tea Leaf (Collecting) | todo |
| 5074 | The Brewing Kettle | 1 | (no giver) | Small Toothed Wheel | todo |
| 5075 | Hops and Malt | 1 | (no giver) | Malt, Hops | todo |
| 5076 | Magic Girl Peeksyrose | 1 | (no giver) | Plasma Particle, Takion Particle | wontfix: Japan only |
| 5085 | Special Soil | 1 | (no giver) | Enriched Soil Deposit, Water, Chunk of Soil | todo |
| 5086 | Christmas Tree Decorations | 1 | (no giver) | Wax, Glass, Rope | todo |

## 6. Missing quests and chains (survey, 2026-12-01)

A read-only survey of the source code, both Resource folders, our NPC scripts and the Flyff Universe chain list
(api.flyff.com; flyffipedia's chain pages need WebAssembly). **No V15-era quest or chain is missing from our data.**
What looks missing is reserved ids, quests retail retired itself, or content from after V15.

- **Retired by retail:** `Resource/removequest.txt` (in both bases) lists quests 7-8, 13-40 and 1000-1016. A
  DatabaseServer tool mode (`bToolRemoveQuest`, `DatabaseServer.cpp:746`) deletes them from every character. This
  covers the Clown Miracle / Clockworks chains (1000-1016), Save the Garden (36-38), the flying school (25-27) and
  most of the "no giver" rows in sections 3 and 5 (now `wontfix`). Flyff Universe later revived Save the Garden and
  the flying school ("Laws of Aviation").
- **Ids without data (19):** 5, 6, 9-12, 41-47, 79, 5014, 5015, 5031, 5055, 5057. 41-45, 47, 5014, 5031, 5055
  and 5057 are commented out in `propQuest.inc` itself (41-45: the old 2nd job change "The Path of Heroes"; 5055 a
  stat-reset promo; the rest events); 5 and 6 are marked "not implemented" in `definequest.h`; 5015 is skipped at
  load on purpose (`Project.cpp:2507`). The only code that names one is a harmless check of 41 in `mada_eliff` and
  `mada_lorein`.
- **Broken chain links:** none (no previous/next quest points at a missing id).
- **Possibly cut short:** the Dekane Mine chain 67-78 ends at "ID card (2)"; 79 (`QUEST_DUDK_VOL13`) is defined with
  no data here or in later retail dumps. Flyff Universe continues with "Bloody corridor" and "The bottom of the mine",
  probably FU only. Uncertain.
- **Quest files in a source base but not loaded:** none (VS22's are empty; VS19's are identical to `.dev/overrides`).
- **Language gates:** Alice (5062-5068) is Korea only; 5076 is Japan only.
- **Later than V15** (not to add for V15 parity): Reonan chapters 1-4, the 3rd job "Job Evolution", Eillun (later
  retail dumps on E:); Flyff Universe only: Azria, Coral Island, Leren Chasm, Ishirut, Envy Depths, Twisted
  Sanctuary, Volkane, A New Weapon, King of Beasts, Herneos, Master/Hero Grade, "To Awakening", Scars of the
  Battlefield, Laws of Aviation, Mars "Menacing Phantom".
- **A quirk of the original, kept:** `mada_eliff_1` and `mada_lorein_1` check each other's quest (Jester and
  Ranger swapped); one extra dialog line only.
- **Not checked:** no V15 capture exists; older packs (Titanium, v5) were not parsed (they could only show quests
  removed before V15); title matching against Flyff Universe is heuristic.

## 7. Harness gaps (not quest bugs)

- The runner does not farm regular (low-rate) monster drops: it creates them with `/ci` and says so.
- It does not click `SetEndCondDialog` keys (the end check ignores them, as in the original, where `m_bDialog` is only
  shown in the quest window).
- ~~Server/client position desync~~ **fixed** (2026-12-01, `crates/flyff-game/src/world/replace.rs`): a teleport cleared the
  walk destination but not the walking state (the original's `CMover::Replace` also sends `OBJMSG_STAND`), so the
  server copy walked on from the target. Repro: `scenario desync-hunt` (was 3 of 8 rounds, now 0 of 10).
