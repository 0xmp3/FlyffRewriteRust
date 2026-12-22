# Tier 2 as a whole: the integration pass (issue #73)

The last review sweep of tier 2 (test plan items 9-18 and 22-33). The per-PR reviews and the four group reviews
([economy](tier2-economy.md), [guild](tier2-guild.md), [progression](tier2-progression.md), [social](tier2-social.md)) each saw
their own part. This one looks at the merged whole: does the suite hold together, which switches does it lean on, what does it not
drive, and do the systems work where they meet. Run on 2026-12-23 on `vs19-base` at `677f57e` (PR #154 merged). Nothing was fixed here.

## Result

- **No server bug found.** Nothing here stands in the way of feature work.
- **The suite is green:** 192 of 192 tests in both full runs. With three copies at once, 574 of 576. The two failures are a test
  helper that gives up too early on a loaded PC, not the server (section 1).
- **Switches:** every test that turns a switch on does so on purpose, and none depends on a VS22 `[features]` default. Four tests need the
  VS22 stack size of 9,999 in their setup without saying so (section 2).
- **The five seams hold** (section 4). Four pieces of them had no test and were checked once with a throwaway test.
- **What no test drives** is listed by system in section 3, all of it "later".

## 1. The whole suite

All of `ours-actor` (165 tests) and `ours-testbot` (27), both Resources set, `fasttest` profile, no fail-fast, no retries, nothing
else running on the PC.

| Run | Run | Passed | Failed | Skipped or ignored | Duration |
| --- | --- | --- | --- | --- | --- |
| Full run 1 | 192 | 192 | 0 | 0 | 511 s |
| Full run 2 | 192 | 192 | 0 | 0 | 490 s |
| Three at once, copy 1 | 192 | 192 | 0 | 0 | 1273 s |
| Three at once, copy 2 | 192 | 190 | **2** | 0 | 1256 s |
| Three at once, copy 3 | 192 | 192 | 0 | 0 | 1277 s |

This was the first run of PRs #143-#154 together. #145 and #149 changed the shared test actor; no test of another system noticed.
nextest also marked two unit tests of copy 1 as "leaky" (an output handle closed late); both passed.

**The two failures**, both in `ours-testbot`'s `play_settings.rs`: `settings_file_values_are_in_force_at_start` and
`a_restart_key_saved_on_the_page_is_in_force_at_the_next_start`. Each got `503 the game thread did not answer in time` from
`GET /admin/api/config`.

- **Cause (confirmed): a weak test helper under PC load.** On a test server the game thread answers only while the test steps it.
  `TestServer::stepping` (`ours-testkit/src/lib.rs`) stops after 600 ticks. These tests run a server without game data, where 600
  ticks last under a second (0.94 s measured on a quiet PC). When the request reaches the server later than that, nobody
  steps any more and the route gives up after its 5 s.
- **Evidence:** a request sent late on purpose gives the same 503 on a quiet PC. Beside 36 heavy test servers the first test, unchanged,
  failed 1 time in 28, and an instrumented copy used up to all 600 ticks. On a quiet PC the same request needs about 35 ticks.
- **Less certain:** the second test did not fail again (0 of 28 under the same load). Its error, its line and its helper are the same.
- **Proposed fix, not made and not tried here:** let `stepping` go on until the call returns, with a limit in time (say 60 s) instead
  of ticks. `retail_rules`, `view_range` and `weather` use the helper too. On the bug list as B172.

## 2. Switches after #57

The `[features]` defaults are retail's since #57 (all 110 are off today), and `retail_defaults.rs` holds them there.

**Tests that set a `[features]` switch**, all of them:

| Test | Switch | Why |
| --- | --- | --- |
| `time_skip.rs` | `around_buff` on | a GM command that gives buffs to skip past; the test says so |
| `eat_pet_retail.rs` | `improved_pets` on | the switch is the subject: the pet comes back after a teleport |
| `play_settings.rs` (testbot) | `no_quake` on | any switch would do: it tests that the settings page stores and applies one |
| `actor_core.rs` | `fast_jobchange` off | states retail's value, the same as the default |

**VS22 values outside `[features]`.** Some numbers still default to the repack's (B104, B109, B112). The tests that need retail's say
so: `couples.rs` (`couple_rate` 1), `party_full.rs` (`party_exp` 1), and the PK, 1:1 combat and rainbow race tests (their `[events]`
keys).

To find silent dependencies, the actor suite ran once more with retail's numbers put in locally (each item's own stack size, `couple_rate` 1,
`party_exp` 1; not committed): 161 of 165 passed. The couple and party numbers matter to no other test. **The stack size matters to four
tests, which don't say so:**

| Test | Its setup asks for, in one `/ci` |
| --- | --- |
| `upgrade_full::blessing_and_ultimate` | 120 `II_GEN_MAT_ORICHALCUM02` |
| `upgrade_full::piercing_size_odds_of_the_request` | 1,200 `II_GEN_MAT_MOONSTONE` |
| `upgrade_full::safe_refine_and_its_odds` | 4,020 `II_GEN_MAT_ORICHALCUM01` |
| `events_games::kawibawibo_streaks_at_its_npc` | 200 `II_SYS_SYS_EVE_KAWIBAWIBO` |

One `/ci` makes at most one stack: 9,999 with the repack's `max_pack_item`, which the user keeps on purpose (B102), 99 in retail for most items. Only the
setup leans on it, and it fails loudly at once, so no rule is checked against a wrong value. It matters only if the stack size ever goes
back to retail's; then these four grant in stacks, as `quests.rs` and `common/guild.rs` already do. The other numbers of B104
(the block, speed, cast and critical caps, `max_lord_event`, name lengths, `enchant_time_s`) were not varied: retail's values are not settled yet.

**VS22 data.** `login.rs`, `view_range.rs` and one test of `weather.rs` run on the VS22 Resource, and their headers don't say so. They test the
login, our view range and our weather, not a retail rule. `vs19_loaders.rs` and `retail_rules.rs` compare both Resources and say so.

### On in the user's `.dev`, covered by no test

`.dev` has 101 of the 110 switches on. Tests turn on three of those: `around_buff` and `improved_pets`, and `no_quake`, of which only the
storing is tested, not the effect. **These 98 are on there and no test turns them on:**

- **Server only (33):**
  `addshopitem`, `af_magic_fix`, `auto_perin_converter`, `better_couplebuffs`, `better_holycross`, `better_link_attack`,
  `buff_pang_update`, `dmgcorrect`, `drop_awaked_items`, `element_fix`, `gay_and_lesbian`, `heal_over_time`,
  `holycross_support_gw`, `hop_scaling_fix`, `improved_spiritbomb`, `improved_stat_scroll`, `magic_steal_hp`,
  `monster_buffs`, `no_asal_mp`, `no_couple_cd`, `no_hop_cost`, `no_party_gw_join`, `no_yoyo_knockback`,
  `party_exp_solo`, `pet_auto_level_up`, `pvp_points_per_kill`, `reactivate_eatpet`, `remove_guild_cooldown`,
  `servers_authorize`, `shuffle_drop`, `sys_petleveling_mobkill`, `welcome_notice`, `wrong_pw_fix`
- **Server and client (34):**
  `auto_skill_max`, `better_armor_bonus`, `better_berserk`, `better_clockwork_alpha`, `better_impowerweapon`,
  `better_safe_upgrades`, `bigger_pocket`, `bowdmg_propjob`, `dps_meter`, `exp_stop`, `fast_jobchange`,
  `faster_projectiles`, `fix_get_hp_mp_fp_point`, `guild_buffs`, `hide_fashion`, `improved_block_calculation`,
  `inventory_168`, `inventory_sorting`, `multiple_item_picker`, `new_skill_attribute`, `no_arrows_poster`,
  `no_pet_life`, `no_piercing`, `only_armor_awakes`, `party_find`, `perm_extrabags`, `pet_filter`, `player_lordevent`,
  `quick_sell`, `randomoption_retry`, `remove_max_recover_rate`, `rm_hero_skill`, `teleportation_system`,
  `wand_autoattacks`
- **Movement and combat simulation (server and client) (4):**
  `attack_range_code`, `better_movement`, `fix_ranger_roller`, `speed_cast`
- **Client only (tier 3, by eye) (27):**
  `additional_target_info`, `better_buff_display`, `clean_start_menu`, `damage_space`, `darkvador`, `fast_login`,
  `guild_color`, `hide_pets`, `ignore_npc_dialogue`, `improved_status`, `improved_ulti_gems`, `item_count_tooltip`,
  `max_awake_color`, `model_view`, `navigator_indicator`, `new_font_color`, `no_guidesystem`, `no_quest_button`,
  `remove_bt_exp`, `run_on_charselect`, `select_lord`, `statistics`, `targetsave`, `trails`, `update_taskbar`,
  `v21_levelup_sfx`, `yoyo_model_fix`

`.dev` also runs on VS22 data, which no actor test does. Its two settings of our own, `[view] range = "far"` and `[weather] mode = "ours"`,
are covered by `view_range.rs` and `weather.rs`.

## 3. Coverage map: what no test drives (all "later")

One block per tier-2 row of the catalogue's section 4 ("The V15 base, proven"), that is every row with one of the test plan's
items 9-18 or 22-32. A behaviour is listed when the row names it, or its item does, and no test drives it. The entry point is
where retail V15 (VS19, paths under `Source Code/Source`) starts the behaviour. Fine edges inside a covered rule stay in
the test headers ("Not covered") and are not repeated here. **None of this becomes an issue**: it is picked up when a feature or
a fix touches the system.

### Core: flying, stats, buffs, death (items 15, 18)

| Behaviour | Entry point |
| --- | --- |
| Flight itself: moving in the air, fuel, turbo (tests only get on and off a ride) | `_AIInterface/ActionMoverState2.cpp:343` `ProcessFlyMove`; `WORLDSERVER/DPSrvr.cpp:2395` `OnPlayerMoved2` |
| HP / MP / FP recovery over time, standing and sitting | `_Common/Mover.cpp:8167` `ProcessRecovery` |
| Debuffs a player lays on a target (the skill sweep only casts them), and what they do | `WORLDSERVER/AttackArbiter.cpp:574` `ProcessAbnormal` |
| Item buffs whose time adds up; the buff cap and which buff goes | `_Common/buff.cpp:340` `CBuffItem::AddTotal`; `:793` `CBuffMgr::GetFirstBS` |
| Items with an absolute end (`CBuffItem2`) | `_Common/buff.cpp:589` `CBuffItem2::Timeover` |
| The blessing that spares the death EXP (`SM_REVIVAL`) | `WORLDSERVER/DPSrvr.cpp:958` `OnRevival`; `_Common/Mover.cpp:7157` `SubDieDecExp` |

### Upgrades (item 10)

| Behaviour | Entry point |
| --- | --- |
| Accessory refine, plain and safe | `WORLDSERVER/ItemUpgrade.cpp:735` `RefineAccessory`; `:574` `SmeltSafetyAccessory` |
| Collector refine | `WORLDSERVER/ItemUpgrade.cpp:804` `RefineCollector` |
| Safe piercing size and safe element | `WORLDSERVER/ItemUpgrade.cpp:646` `SmeltSafetyPiercingSize`; `:857` `SmeltSafetyAttribute` |
| A successful general to unique change (2 %) | `_Common/UltimateWeapon.cpp:519` `TransWeapon` |
| Awakening protection: keep the old or take the new values | `WORLDSERVER/DPSrvr.cpp:12268` `OnItemSelectAwakeningValue` |
| The level-down scroll | `WORLDSERVER/DPSrvr.cpp:11720` `DoUseItemTarget_ItemLevelDown` |

### Cash items (item 31)

| Behaviour | Entry point |
| --- | --- |
| Angels: making one, its EXP | `WORLDSERVER/DPSrvr.cpp:9200` `OnCreateAngel` |
| Gift boxes and packs | `_Common/Project.cpp:3761` `CGiftboxMan::Open`; `:4067` `CPackItem::Open` |
| Paid timed items (circle time) as a group | `_Common/MoverSkill.cpp:1878` `DoUseItemSystem` |

### Job changes (item 9)

| Behaviour | Entry point |
| --- | --- |
| Refusals at a change: level, job, the 99.99 % gate, a full bag at the quest's end | `_Common/ScriptHelper.cpp:243` `__EndQuest` |
| Levelling between the changes (the tests use `/lv`) | `_Common/MoverParam.cpp:1054` `AddExperience` |

### Pets (items 16, 31)

| Behaviour | Entry point |
| --- | --- |
| Vis pets: slots, putting in, swapping, taking out | `WORLDSERVER/ItemUpgrade.cpp:1535` `PetVisSize`; `:1570` `SetPetVisItem`; `WORLDSERVER/DPSrvr.cpp:12062` `OnRemoveVis`; `:12074` `OnSwapVis` |
| Pet awakening, and cancelling it | `WORLDSERVER/DPSrvr.cpp:5543` `OnDoUseItemTarget` (`eEatPet`), `:5548` (`eSystemPet`); `:11790` `OnPickupPetAwakeningCancel` |
| The food mill | `WORLDSERVER/DPSrvr.cpp:10125` `OnMakePetFeed` |
| The tamer's Mistake and Miracle; the feed pocket; the life scroll | `WORLDSERVER/DPSrvr.cpp:10229` `OnPetTamerMistake`; `:10277` `OnPetTamerMiracle`; `:10329` `OnFeedPocketInactive`; `:11167` `OnQuePetResurrection` |
| The pet quests, whose reward is a pet level | `_Common/ScriptHelper.cpp:243` `__EndQuest`; `_Common/Mover.cpp:10956` `PetLevelup` |
| An eat pet's pickups, and its re-summon when 32 m behind | `_Common/MoverSkill.cpp:4041` `ActivateEatPet`; `WORLDSERVER/User.cpp:553` |

### Party, guild, siege, 1:1 combat, secret room, tax (items 12, 13, 24, 28)

| Behaviour | Entry point |
| --- | --- |
| Party skills Blitz, Retreat, Stretching, Gift Box; the full-party bonus; random item share; sharing gold | `_Common/party.cpp:300` `DoUsePartySkill`; `_Common/MoverEquip.cpp:2304` `PickupGold` |
| Guild notice, nickname, cloak | `WORLDSERVER/DPSrvr.cpp:1890` `OnGuildNotice`; `CORESERVER/DPCacheSrvr.cpp:1783` `OnGuildNickName`; `WORLDSERVER/DPSrvr.cpp:1255` `OnCreateGuildCloak` |
| Guild votes and salaries | `CORESERVER/DPCacheSrvr.cpp:2633` `OnAddVote`; `:1607` `OnGuildPenya` |
| Member caps by guild level and by rank; the guild bank's log | `CORESERVER/DPCacheSrvr.cpp:1245` `OnAddGuildMember`; `WORLDSERVER/DPSrvr.cpp:10599` `OnQueryGuildBankLogList` |
| Guild quests (`QUEST_WARMON_*`) | `WORLDSERVER/DPDatabaseClient.cpp:2353` `OnQueryGuildQuest` |
| The siege winner by the lives left; a streak that ends because the winner stays away | `_Common/eveschool.cpp:1064` `GuildCombatResult` |
| The tax on an admission to the Heaven Tower (VS19 places no NPC that takes one) | `WORLDSERVER/DPSrvr.cpp:11510` `OnTeleportToHeavenTower` |

### PvP (item 14)

| Behaviour | Entry point |
| --- | --- |
| Fighting in the arena (`persistence.rs` only goes in and out) | `_Common/MoverAttack.cpp:1951` `IsArenaTarget` |
| Bounties | `WORLDSERVER/DPSrvr.cpp:6565` `OnNWWantedGold`; `WORLDSERVER/DPCoreClient.cpp:2962` `OnCWWantedReward` |
| The whole flow of a party duel (only the losing leader's EXP is checked) | `WORLDSERVER/DPSrvr.cpp:2033` `OnDuelPartyRequest` |

### Couples (item 22)

| Behaviour | Entry point |
| --- | --- |
| What the couple buffs do and for how long (only their item ids are checked) | `WORLDSERVER/User.cpp:3788` `ActiveCoupleBuff` |
| Decoupling while the partner is offline | `WORLDSERVER/couplehelper.cpp:195` `OnDecouple` |

### Lord (item 23)

| Behaviour | Entry point |
| --- | --- |
| The lord events' EXP and drop factors on a real kill | `WORLDSERVER/DPSrvr.cpp:11444` `OnLEventCreate` |
| What the skills RAGE and SHOUT do | `WORLDSERVER/DPSrvr.cpp:11468` `OnLordSkillUse` |

### Housing and guild house (items 25, 26)

| Behaviour | Entry point |
| --- | --- |
| The list of rooms one may visit; the installed furniture after a new login | `WORLDSERVER/DPSrvr.cpp:11943` `OnHousingVisitableList`; `WORLDSERVER/DPDatabaseClient.cpp:3758` `OnHousingLoadInfo` |
| The guild house's rest points and rest EXP | `_Common/GuildHouse.cpp:1437` `GetRestPointFactor`; `:1455` `GetRestExpFactor` |
| Moving a piece of furniture; the house running out with players inside | `_Common/GuildHouse.cpp:921` `ResetFurnitureCtrl`; `:954` `ExpiredGuildHouse` |

The bigger guild house and its auction (`__GUILD_HOUSE_MIDDLE`) are left out on purpose: retail V15's main server does not have them.

### Instance dungeons, Rangda, Harmonin (item 27)

| Behaviour | Entry point |
| --- | --- |
| Rangda: her timed appearance at a random spot | `WORLDSERVER/rangda.cpp:72` `CRangda::OnTimer` |
| The boss skills (`MonsterSkill.lua`) | `_AIInterface/AIMonster.cpp:2448` `CMonsterSkill::ApplySkill` |
| The wider range in which dungeon monsters look for their next target (160 instead of 15) | `_AIInterface/AIMonster.cpp:1586` `ScanTargetNext` |
| A party whose last online member logs out inside | `WORLDSERVER/DPCoreClient.cpp:1022` `OnRemovePlayerParty` |

### Content 105-160: high monsters, Azria, Volcane, Coral Island, Heaven (items 5, 27)

Mostly driven: `monster_sweep.rs` kills every monster that any world's `.rgn` respawns and checks its EXP and drops, `instance_dungeons.rs`
finds Harmonin's and Estia's monsters where they respawn, and the tests enter Kebaras (Azria) and Cisland (Coral Island) by ticket.

| Behaviour | Entry point |
| --- | --- |
| The respawns of the other worlds in place (Kebaras, Cisland, Heaven, Volcane): the sweep makes their monsters with `/cn` | each world's `.rgn` |
| The trip to the Heaven Tower's floors (VS19 places no NPC for it) | `WORLDSERVER/DPSrvr.cpp:11510` `OnTeleportToHeavenTower` |

### Campus, honor titles, collecting, messenger, mail, trade, vendor (items 11, 29, 30)

| Behaviour | Entry point |
| --- | --- |
| Collecting, all of it (open issue #104) | `WORLDSERVER/DPSrvr.cpp:10578` `OnQueryStartCollecting`; `WORLDSERVER/User.cpp:3038` `ProcessCollecting` |
| Campus: the pupil limit, removing a member, points coming back, the buffs | `WORLDSERVER/CampusHelper.cpp:337` `GetMaxPupilNum`; `:472` `OnRemoveCampusMember`; `:405` `RecoveryCampusPoint`; `WORLDSERVER/User.cpp:8835` `ActiveCampusBuff` |
| Honor titles counted by kills, items or PvP | `_Common/Mover.cpp:11292` `SetHonorAdd` |
| Messenger: a request by name, removing a friend, blocking | `WORLDSERVER/DPSrvr.cpp:1544` `OnAddFriendNameReqest`; `CORESERVER/DPCacheSrvr.cpp:2190` `OnRemoveFriend`; `WORLDSERVER/DPSrvr.cpp:4969` `OnBlock` |
| Mail to an offline player; the 50-mail limit | `WORLDSERVER/DPSrvr.cpp:7080` `OnQueryPostMail` |
| Moving items between a player's own characters' banks | `WORLDSERVER/DPSrvr.cpp:3341` `OnBankToBank` |
| A stall: taking goods back, closing | `WORLDSERVER/DPSrvr.cpp:9069` `OnUnregisterPVendorItem`; `:8906` `OnPVendorClose` |

### Events and mini-games (item 32)

| Behaviour | Entry point |
| --- | --- |
| Lua events: extra drops, coupons | `_Common/EventLua.cpp:488` `SetCoupon` |
| Quiz: the OX form | `WORLDSERVER/DPSrvr.cpp:12032` `OnQuizEventEntrance` |

### V15's smaller rules (item 31)

| Behaviour | Entry point |
| --- | --- |
| The second password at login | `LOGINSERVER/DPDatabaseClient.cpp:196` `OnLoginProtect` |
| Funny coin | `_Common/FunnyCoin.cpp:43` `DoUseFunnyCoin` |

### Persistence (item 17)

| Behaviour | Entry point |
| --- | --- |
| Not compared after a save: the taskbar, pockets, honor counters, timed items, a summoned pet, bank, mail | `_Database/DbManagerSave.cpp:46` `SavePlayer` |
| What a server restart keeps for the lord, guilds, a guild war, the secret room bids and the rainbow race (`TestServer::restart` can test them) | `WORLDSERVER/DPDatabaseClient.cpp:3402` `OnLord`; `:3673` `OnSecretRoomTenderInfo`; `:3703` `OnRainbowRaceInfo` |

## 4. Where the systems meet

Each seam checked once. "Probe" is a throwaway test written for this review and not committed.

| Seam | Checked by | Result |
| --- | --- | --- |
| Death in an instance dungeon | `instance_dungeons.rs` | The lodestar revival leads to Madrigal's `harmonin` region, the player leaves the copy, and the last one out destroys it. As retail |
| Death in the siege | `guild_siege_fight.rs`; probe | A death costs a life and puts the player out of the fight until his next gate. **Probe:** it costs no EXP and the killer gets no PK value. As retail (EXP: `_Common/Mover.cpp:7174`). The known difference afterwards (B170) is the user's decision |
| A pet across a teleport | `eat_pet_retail.rs`; probe | An eat pet is dismissed by every teleport and stays away. **Probe:** a system pet stays out and still eats after a near and a far teleport, into another world and back. As retail (`_Common/Mover.cpp:2239` dismisses only the eat pet) |
| A buff across a world change and a re-join | `persistence.rs`; probe | A re-join keeps the buff with its time left. **Probe:** so does a world change, and a re-join in that other world; the time falls only by the time played |
| Tax on vendors and shops | `tax.rs`; read in the code | Shops charge the owner's rates when buying and selling, and the shares reach the owner and the lord. Player stalls are untaxed in retail (`WORLDSERVER/DPSrvr.cpp:8984` has no tax) and here (`econ/vendor/purchase.rs`); read, not run |
| Lord skills during the siege | probe | SUMMON and TELEPORT on a fighter are refused with `E010`, at the entrance and during the fight; with the lord himself inside, `E009`; nobody moves. RAGE is not refused. As retail (`WORLDSERVER/User.cpp:8163` `IsTeleportable`) |

## Method and limits

- The test runs, the probes and the load runs were done by one session. The C++ entry points in section 3 were looked up in VS19's
  source and each line checked to hold the named function; the functions were not reviewed. Three pointed at the wrong function at first
  (admission, second password, saving) and were corrected.
- "No test drives it" comes from the test headers' own "Not covered" lists, the test plan and a search of the tests by name. A
  behaviour can be listed here by mistake when a sweep brushes it, or when the test of ANOTHER system drives it: a system's own header
  doesn't know about that. The review found four such rows (summons, blinkwing, arena, guild logo). The map was then checked once more
  against every client message that the tests and the actor's verbs send, which cannot show what happens without a message of its own.
- The probes checked one case each, and were not broken on purpose.
- Not looked at: tier 3 (windows, tooltips, many actors), the live client, any switch of `.dev` in play.
