# Tier-2 wider review: progression (#69)

Items 9 (job changes), 10 (upgrades), 15 (death and revival), 16 (pets), 18 (buffs and timers) of
`notes/test-coverage-plan.md`. Reviewed at `vs19-base` 4241e95 (2026-12-21). Nothing was fixed here; every finding is its
own issue (#114-#121, `BUGS.md` B156-B163).

## Method

- **Reading.** Three read-only reviewers (one model pass each: 9 + 18, 10, 15 + 16) read the tests, the code under test
  and the VS19 C++ each check cites, with the hunt list of #69 (retail rules read wrong, checks that pass vacuously,
  claims never driven, stand-ins that hide a path, switches after #57). I checked the claims below that are marked
  "confirmed by a break" or "checked in the code" myself; the remaining C++ line citations are the reviewers' reading
  and were not all re-derived.
- **Runs.** The five test files (19 tests: `job_chains` 9, `upgrade_full` 5, `death_revival` 3, `pets` 1,
  `buff_rules` 1; filter `test(/^(job_chains|upgrade_full|death_revival|pets|buff_rules)::/)`, both Resource paths set):
  **3 sequential runs and 3 copies at once, all 19 / 19 green** (sequential 254-317 s, three at once 357-395 s). No
  flake seen.
- **Breaks.** The driver had sets for items 10 and 16 only. All of `pets` (7) and `upg_odds`, `upg_legacy`,
  `upg_safe`, `upg_elem`, `upg_ulti` (4 + 5 + 5 + 11 + 9 breaks) are RED at their check. For items 9, 15, 18 there were no
  sets (#121), so I wrote `prog_job`, `prog_death`, `prog_death2`, `prog_buff`, plus `prog_pierce` and `prog_slots` for two
  upgrade findings (local `tools/breaks.py`, outside the repo). Result: **GREEN breaks (not caught) are findings**, below.
- **Switches after #57.** `common::start_with` sets no `[features]` key in any of the five files; the only overrides are
  `rates.monster_exp` (job chains 1000, death 100: a plain multiplier, meaning unchanged) and
  `gameplay.upgrade_min_interval_ms` 0 (upgrades, documented). `no_pet_life` and `sys_petleveling_mobkill` default to
  false. **Nothing found** for the switch question in any item.
- **No retail rule was found read wrong in any of the five tests.** That claim rests on the reviewers' line-by-line
  comparison (per item below) plus the breaks that go RED at the numeric checks; it is not proof for rules the tests
  never drive.

| Break set | Test | RED | GREEN (not caught) |
| --- | --- | --- | --- |
| `prog_buff` | `buff_rules::overwrite_by_level_and_time` | lower replaces, higher ignored, refresh does not restart | refresh sets total instead of `max(total, remain)` |
| `prog_death` | `death_revival::lodestar_penalty_by_level` | loss + 1, EXP floor | chaotic x0.8, PK victim loses, duel loser loses |
| `prog_death2` | `death_revival::scroll_and_resurrection_skill` | resurrection restores nothing | |
| `prog_job` | `job_chains::knight` | grant +1 at the cap, Knight cap 880, job not set | observer list one short |
| `prog_pierce` | `upgrade_full::element_and_piercing` | | handler: suit uses the weapon table; size roll 20 points easier |
| `prog_slots` | `upgrade_full::blessing_and_ultimate` | | refine opens no gem slot |

## Item 9: job changes end to end (`job_chains.rs`)

**Checked:** the quoted helpers against VS19: `AddChangeJob` (`MoverParam.cpp:1611`), `InitStat` (`ScriptLib.cpp:571`),
`SetLevel` / `AddGPPoint` (`Mover.cpp:1826/1842`), `AddSkillPoint` and its per-job caps (`Mover.cpp:9201`), the
`__EndQuest` before `#questEndComplete` order (`ScriptHelper.cpp:877-878`), the HP / MP / FP formulas
(`MoverParam.cpp:2856-2910`), the `propJob.inc` column order (`Project.cpp:4816-4819`), the per-kill cap before the rate
(`Mover.cpp:5835`), and the six NPC script gates (`NpcScript.cpp`). All match; none contradicts the test.
**Runs and breaks:** 6 / 6 green. Breaks: the skill-point grant at the cap, the Knight cap (a rebuild break) and the job
not being set are RED. Credible that the main checks bite: job, skills, stats and HP / MP / FP each go red if the change
did nothing.
**Findings** (#120, B162): the observers' `JobChanged` copy is not checked (break GREEN, confirmed); `slot_base` takes the
tier from upstream's loaded table instead of retail's numeric ranges; negative gates (level 16 Vagrant, level 61 expert,
99.98 % at the master script, wrong job, full bag at `__EndQuest`) never driven; female characters, near / party / guild
effects of a change, the order "cap then rate" (rate 1000 hides it), and a client-sent `UpdateJob` untested.
**Stand-ins that hide a path:** `/lv` between chains (documented) hides the real per-level skill- and stat-point grants
and the `sp_total` the caps depend on; `/ok`, `/ud` are fine. **Not checked:** the hero level 129 rule, `QUEST_MASTER`
redone at 120.

## Item 10: upgrades in full (`upgrade_full.rs`)

**Checked:** legacy refine (`EnchantGeneral`, `ItemUpgrade.cpp:960`), safe refine answer bytes (`SmeltSafetyGeneral`
:471), element refusals and odds, piercing (100,000 before the roll, last-card removal for 1,000,000), ultimate
`TransWeapon` / `EnchantWeapon` / `SetGem` / `RemoveGem` / `SmeltSafetyUltimate`, blessing / awakening texts, the x0.9 from
+3 (`GetGeneralEnchantProb` :1106, a language-resource decision), `SMELPROT2` correctly absent (`__SM_ITEM_2ND_EX` is not
defined in V15). No expectation contradicts retail.
**Runs and breaks:** 6 / 6 green; 34 of 34 existing breaks RED.
**Findings:**
- **#114 / B156 (confirmed by a break):** the odds the test checks (`UpgradeTables::piercing_size_prob`) are used only
  by the safe piercing path nobody drives; the handler rolls with `piercing::size_prob` over `data.lua`: swapping the
  suit's table or making the roll 2000 points easier stays green. And "two sockets at +7" is `/ritem`'s own rule
  (`gm/cmd/items.rs:129`): the refine's real slot opening (`apply_enchant`, `new_ao > GEM_SOCKET_FROM_AO`) is never run;
  removing it stays green.
- **#115 / B157:** untested branches (unprotected ultimate failure, 3 of 6 safe branches, accessory / collector tables
  that silently fall back to VS22 `SHIPPED_*` values, blessing kinds by part, protected awakening, `MakeGem` failure,
  general -> unique success) and statistics too coarse for the claims ("+1" is 1e-4; safe ultimate odds unmeasured; the
  element comparator never sees a mid probability).
- **#116 / B158 (needs a decision):** upstream's FIX in `has_item_buff` (a fake-removed buff no longer counts) disagrees
  with the ultimate path, which keeps retail; `trans_weapon` gives sockets that retail's `CreateItem` does not.
**Stand-ins:** `/ritem` hides the slot opening (above); `/ci` is count-checked; `upgrade_min_interval_ms` 0 documented,
the default 600 ms is non-retail pacing the tests tolerate via `PACE_TICKS`.
**Not checked:** the retail C++ for accessory / collector odds (the test does not read them either).

## Item 15: death and revival (`death_revival.rs`)

**Checked:** `GetDieDecExp` bands, the float product `(EXPINTEGER)(nExp1[level + 1] * float)` (`MoverParam.cpp:1545`), no
level-down, HP / MP / FP set to 20 %, the scroll (no loss, MP / FP only if lower), the resurrection at level 20
(`nAdjParamVal2` 60 %), `DiePenalty.inc`, `propSkillAdd.csv` and `expTable.inc` read by the test itself. Matches retail;
nothing contradicts the C++.
**Runs and breaks:** 6 / 6 green; loss + 1, the EXP floor and the resurrection break are RED.
**Findings** (#117, B159): the loss path is the only one driven. Breaks GREEN (confirmed): chaotic x0.9, PK victim,
duel loser (`Mover.cpp:7171-7181`; upstream has them in `stats/death_penalty.rs:54`, `/kill <self>` skips the PK
flags). Logout while dead (`User.cpp:4002-4021`, the only use of the 30-80 % HP table) has no test; the revival
position (`DPSrvr.cpp:1138-1177`: secret room, WI_DUNGEON_MUSCLE / KRRR / BEAR, chaotic outside the arena) is only
checked as "moved", and the header misquotes `OnRevivalLodestar` as special-casing only the two guild-combat worlds
(the plan's "penalties in dungeons" is thus not driven). Weak: the scroll refusal asserts only `is_err()` (checked in
the code), MP / FP "raise only if lower" runs in one direction (full MP / FP at death), band edges only at the upper
ends 29 / 59 / 89, resurrection at one level. `SM_REVIVAL` and the 5 s invulnerability are not driven.
**Stand-ins:** `/lv`, `/ok`, `/kill <self>`, `/skilllevelAll`; a real monster kill would take the same path. **Not
checked:** the retail function bodies beyond those the reviewer quoted.

## Item 16: pets (`pets.rs`)

**Checked:** summon / egg feeding (`OnUsePetFeed`, `DPSrvr.cpp:10054`), hatching (`MoverSkill.cpp:1997`,
`PetLevelup` `Mover.cpp:10956`), the energy tick every 16 passes (`ProcessPetEnergy`, `Mover.cpp:11025`), EXP per 1,024
passes (`ProcessPetExp`, :11112), release penalty (`PetRelease`, :11177), against `pet.inc` read by the test. All
match; no switch involved (`pets.rs` runs on the clean base).
**Runs and breaks:** 6 / 6 green; the 7 `pets` breaks RED.
**Findings** (#118, B160): the cadence check is `energies.len() >= 10` over 161 passes (checked in the code): a drain
every 8 passes also passes (retail: 10 or 11); the feeding cap accepts `e` or `e - 1`; hatching has no distribution or
partial-EXP case; the pet's death never asserts the `expired` flag or a failed re-summon; release only for grade D;
the life scroll and several refusal texts are not driven. Overlap with `eat_pet_retail.rs`: none.
**Not checked:** grades above D (no verb reaches them without the pet quests), the owner's death with a pet out.

## Item 18: buffs and timers (`buff_rules.rs`)

**Checked:** `IBuff::SetTotal` / `AddTotal` (`buff.cpp:36-56`), `CBuffMgr::Overwrite` (:659-676), `Timeover` (:162), the
duration from `propSkillAdd.csv` column 31; V15 has no `IsOverwritable`. No contradiction.
**Runs and breaks:** 6 / 6 green; lower replaces, higher ignored and "refresh does not restart" are RED.
**Findings** (#119, B161): `max(total, remain)` is **not distinguished from "set total"** (break GREEN, confirmed: in
the skill path remain is always below the new total); step 3 ("lower level ignored", `buff_rules.rs:115-124`) holds
even if the cast never reached the manager (checked in the code); the expiry window is 30 s wide. Not driven: item
buffs and accumulating ids, the 28-buff cap, debuffs, `CBuffItem2`, persistence over a re-join.
**Stand-ins:** `/lv`, `/skilllevelAll`, `/skilllevel` replace skill learning (fine for the overwrite rule).

## Cross-item

- **#121 / B163:** the break driver has no sets for items 9, 15, 18; the plan's 13 / 5 / 4 breaks were run by hand and not
  kept. The sets this review wrote are in the local `tools/breaks.py` only.
- The 19 tests are not flaky in 6 runs; the longest test is `upgrade_full::safe_refine_and_its_odds` (104-220 s depending
  on load) and `job_chains::knight` (up to 163 s at four-way parallelism).
- Findings that need the user: only #116 (keep the upgrade FIX or restore retail).
