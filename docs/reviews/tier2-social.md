# Tier-2 wider review: social and PvP (issue #71)

Items 12 (party), 14 (PvP and karma), 22 (couples), 29 (campus), 30 (honor titles, collecting, messenger), as built
on 2026-12-17 with one brief review each. Reviewed 2026-12-21 on `vs19-base` at `4241e95`. Nothing was fixed here:
every finding is its own issue and a `BUGS.md` row (B147-B154).

## Method

- **Read:** the five test files (`party_full.rs`, `pvp_karma.rs`, `couples.rs`, `campus.rs`, `honor_friends.rs`), their
  actor verbs (`systems/party.rs`, `campus.rs`, `friends.rs`, ...) and the upstream code they cover, against VS19's
  C++ (paths below are under `Source Code/Source`) and Resource files. Three Sonnet reviewers (party; PvP + couples;
  campus + honor/friends/collecting) read the code from `HEAD` and reported; each claim that made it into an issue
  was re-checked in the C++ or the test by the author of this review. Questions asked: contradictions with the
  C++, checks that pass vacuously, retail rules missing or untested, stand-ins hiding real paths, switch meanings
  after #57, actor verb bugs.
- **Runs:** the nine tests of the five files, both data paths set (`FLYFF_RESOURCE_VS19`, `FLYFF_RESOURCE`):
  3 sequential nextest runs (9/9 green each; couples is the slowest at 40-63 s with the other eight running) and
  3 complete copies at once (9/9 green each, 33-40 s). No flake seen in 6 runs of the full set. (PR #88's couples
  fix is not reviewed here.)
- **Breaks:** `tools/breaks.py` has sets only for couples (`couples`, `couples2`, not re-run here: reviewed in
  #81 / #88). The party, PvP, campus and honor tests have none (B154, #106), so nine breaks were written for this
  review, in a scratch copy of the driver (`breaks_fast.py`, runtime guards, one build per set):

  | Set (test) | Break | Result |
  | --- | --- | --- |
  | party `item_share_modes` | `social/party/share.rs`: the world check dropped | **GREEN (not caught)** |
  | party `item_share_modes` | same file: range x2 | **GREEN (not caught)** |
  | party `item_share_modes` | same file: strict `<` (retail) | GREEN (expected: nothing tests 32.0 m) |
  | pvp `pink_windows_and_a_pk_kill` | `combat/pvp/pk.rs`: ready / general windows swapped | RED at `pvp_karma.rs:238` |
  | pvp `pink_windows_and_a_pk_kill` | same: window 1 s short (15 s) | **GREEN (not caught)** |
  | campus `master_pupil_rewards_and_graduation` | graduation at level 76 | RED at `campus.rs:133` |
  | campus | reward row `level <=` instead of `==` | RED at `campus.rs:128` |
  | honor `the_str_title_by_its_counter` | title taken one point early | RED at `honor_friends.rs:75` |
  | honor | `-1` does not clear | **GREEN (not caught)** |

  The worktree was clean after the runs (`git status`).
- **Not done:** the existing couples breaks were not re-run; no break was written for the party EXP formulas, the
  chaotic-death drops or the friend list (the reviewers found no wrong expectation there, so the breaks would only
  re-prove what the 2026-12-17 runs claimed; their sets are missing, see B154). The live client was not used.

## Item 12: party in full

Checked: `Mover.cpp` `GetPartyMemberFind`, the reduce-factor table, party level / contribution and the whole-party
size, the option bonus, `AddExperienceSolo`; `party.cpp` `GetPoint` and the `DoUsePartySkill` order (level, then
points); `DPCoreSrvr.cpp` `OnAddPartyExp`, `OnPartySkillUse`, `OnPartyLevel` (`/plv` keeps the EXP); `expTable.inc`
`expParty`; `propTroupeSkill.txt` columns; the skill and mode ids and errors 202 / 205 / 206.
The test's expectations match retail everywhere; `party_exp_solo` defaults to false (retail: `__PARTY_EXP_SOLO` is
not defined in VS19), so step 4 now tests the default; `start_retail()` still overrides only `rates.party_exp` to
1.0 (B109, accepted).

Runs: 3 + 3 green, no flake. Breaks: see the table (three share breaks, none caught).

Findings:
- **B147 / #97 (bug, tiny):** the item share keeps a member at exactly 32.0 m (`share.rs` `<= r2`); retail is strict
  `<` (`MoverActEvent.cpp:2343, 2349`, `Mover.cpp` `IsValidArea`).
- **B148 / #98 (test gaps):** the header claims "a new party starts the cursor at the leader" and "the cursor moves
  after every pickup in any mode"; mode 0 runs first and moves the cursor before any round robin, and the mode-2
  move is never read. The ignored-request checks do not read the state afterwards. The leader's damage comes from
  the HP left (the `/ok` stand-in), not a real blow. Never driven: the 8-member bonus, the mixed hit ledger, the
  64 / 32 m edges and other worlds, item mode 3, party gold, the leader skills Blitz / Retreat / Sphere Circle /
  Stretching / Gift Box, mode resets on leader change, EXP modifiers, normal-party levels 2-10 by kills. The actor
  verb `party.skill 4` would misreport a success (the event header is the target, the filter wants 0 or self).
- Stand-ins: `/ok`, `/plv`, `/lv`, `/teleport`, `/cn` (the corpse is always in range) hide the paths named above.
  They do not hide a path the test claims.

Could not be checked: the lethal-blow `Damage` message against retail (the plan's own open point).

## Item 14: PvP and karma

Checked: `Mover.cpp:5545-5633` `SubPK` and its `bAdd` rule, the `OnDied` loss (`AttackArbiter.cpp:798-808`), the pink
window rule (`Mover.h:1226`, `User.cpp:547` expiry `>`), `DoDropItemRandom`, the `PKSetting.inc` columns against
the loader (`Project.cpp:5004-5019`), the chaotic gates at shops and on a broomstick. No expectation contradicts
retail. `events.pk` / `pk_cost` are set explicitly (their defaults are false) so the test still distinguishes them
after #57. The header cites `MoverParam.cpp:1288-1310`; the code is at 1298-1320.

Runs: 3 + 3 green. Breaks: "windows swapped" RED; "window 1 s short" **not caught**.

Findings (**B149 / #99**, test gaps and loose checks):
- The pink window is bracketed at 14 s and 17 s around 16 s. A 15 s window passes (break above).
- The chaotic death's drop counts are one random sample against a range: a post-loss implementation passes about
  1 run in 6. All five stage restriction columns are 0 in the rows used. Only the first kill (value 1) is driven.
  Stage 3 is reached by `/PKParam`, not a kill chain (the header should say so).
- Never driven: the PK hit refusals (Vagrant, level limit, flying, safety zone, guild war), a non-chaotic killer of
  a PINK victim gets no karma (the main `bAdd` branch), chaotic against chaotic, reflect and suicide, help-pink, a
  chaotic death by a monster, `AUTH_HELPER`, `pk_cost` off, the drop exclusions, the propensity wrap below the
  300 loss, the chaotic revival at the Chao spot and the x0.9 death EXP (these two missing from "Not covered").

## Item 22: the couple system

Checked: `databaseserver/couplehelper.cpp:293-306` (cooldown first, then E06, then E01, the cooldown set last),
`User.cpp:3757-3786` `ProcessCouple` (tick, partner online, cap 21), `couple.cpp` level rows, `couple.inc`. No
expectation contradicts retail. `couple_rate = 1` still distinguishes (default 200). Same-sex refusal, the cooldown
and `features.gay_and_lesbian` / `no_couple_cd` rest on defaults that equal retail; the test could pin them.

Runs: 3 + 3 green (the one test takes 33-63 s under load). Breaks: the existing couples sets were not re-run.

Findings (**B150 / #100**):
- The cadence (976 ticks apart, exact) catches both members asking but not WHICH asks (the header says the higher id).
- The header claims mails carry "count, flags, keep time"; the keep time (levels 17-21), title, text and sender are
  never asserted. Buff sets are checked at levels 6, 11, 21 only: the carry-forward rows (`couple.cpp:335-339`) and
  level 16 are not, and buffs compare item ids only.
- Never driven: accept failures E06 / E01 at the accept, a newer proposal replacing an older, cooldown
  precedence (dodged with `/ClearPropose`), not consumed by a refusal, 24 h expiry, the level cap and the stopped
  EXP at 129600, no EXP while the partner is offline, decouple with the partner offline, a re-couple at level 1.
- Divergence (untested, the user's call): retail keeps a lapsed cooldown until the DB sweeps it once a minute
  (`couplehelper.cpp:261-272`); upstream accepts at once.
- Stand-in: `/NextCoupleLevel` replaces 2880 ticks per level; fine, but the natural level-up boundary is never reached.

## Item 29: campus

Checked: `Resource/Campus.lua:22-25` (rewards 1/1, 1/2, 1/2, 2/5), `CampusHelper.h:16-18` (91, graduation at 75),
`CampusHelper.cpp:419-440` (the graduation reward and removal; no point charge), `:487` (`REMOVE_CAMPUS_POINT` only in
a hand removal). The test reads `Campus.lua` itself. No contradiction. `gameplay.campus_requires_quest` defaults
to false, but `invite.rs:41-58` also requires the quests when the data has them (VS19 does), so the `NOTQUEST`
refusal is genuine and does not rest on the switch; data without the quests cannot be shown by this test.

Runs: 3 + 3 green. Breaks: "graduation at 76" RED, "reward row `<=`" RED.

Findings (**B151 / #101**): untested `IsInviteAble` refusals (`WANTMYTSP`, `WANTYOURTSP`, `ALREADY`, `NOTLEVEL`, the
pupil-initiated direction), the pupil limit by points (`:337-349`), accept / refuse / removal by hand, the death-level
rule (`MoverParam.cpp:1427-1460`), an offline master being rewarded. The "/lv paid nothing" check before level 15
reads `(0,0)` and cannot distinguish a missing message (later levels start non-zero and are fine). `/lv knight 74`
changes the pupil's job (harmless: retail does not re-check it).

## Item 30: honor titles, collecting, messenger

Checked: `honorList.txt` row 6 (`HI_COUNT_CHECK HS_STR 253`), `DPSrvr.cpp:10631` (taken at `>= need`), `-1` clears,
the counter is the base STR (`Mover.cpp:11432`). No contradiction.

Runs: 3 + 3 green. Breaks: "title one early" RED; "`-1` does not clear" **not caught**.

Findings:
- **B152 / #103:** the `-1` clear is never asserted (the break above). Untested: friend request refusals (duel,
  guild war / 1:1, already friends, attack mode), the name path, `MAX_FRIEND` 200, remove / cancel, persistence
  over a re-login, a title dropped when the counter falls below `need`, the `OnHonorChangeReq` bounds, rows 7-9
  and the job titles. The actor verb `friends.request` settles `refused:` only on `AddFriendError` / `BlockNtf`; the
  retail refusals arrive as `DefinedText` and would read as "sent". `friends.rs:51` ignores the presence `state`.
- **B153 / #104: collecting has no test and no actor verb.** The item stays "done in part"; the issue lists what a
  test must drive (region and collector rules, 16-tick passes, battery, honor `HS_COLLECT`, the drop table).
  Upstream's deliberate deviations (`collect/mod.rs:8-28`: disguise / dead / flying checked before the region) are
  documented there.
- The plan's reason for chat blocking ("retail V15 keeps the block list in the CLIENT") is only half true: retail
  relays blocks through the server (`DPSrvr.cpp:4969`, `DPCoreSrvr.cpp:1811` `SendBlock`, a notice to the blocked
  party). Upstream's `BlockNtf{2}` refusal on friend requests (`requests.rs:109`) has no retail equivalent and no test.

## Across the group

- **B154 / #106:** four of five test files have no break set; five of the nine breaks written here were not caught.
  Every "N breaks red" line of the plan for items 12, 14, 29, 30 is unverifiable today.
- Switch meanings after #57: no test relied on a default that flipped; the settings the tests make (`couple_rate`,
  `pk`, `pk_cost`, `party_exp`) still distinguish. The ones that rest on defaults equal to retail
  (`gay_and_lesbian`, `no_couple_cd`, `party_exp_solo`, `campus_requires_quest`) would silently change meaning if a
  default moved; pinning them in the tests is part of #98, #100, #101.
- Stand-ins that hide a real path (named in each section): `/ok`, `/plv`, `/PKParam`, `/NextCoupleLevel`, `/lv`.
  None bypasses a path the test claims to cover.
- No upstream bug of weight: one inclusive range check (#97). Every expectation read against the C++ matched.
