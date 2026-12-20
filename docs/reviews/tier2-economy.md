# Tier-2 wider review: economy and persistence (issue #70)

Items 11 (economy), 17 (persistence round trip), 24 (tax, the no-owner change) and 31 as far as it was done before
PR #52 (`v15_rules.rs`: restate scrolls, hero 129, equipment binding), built on 2026-12-17 with one brief review each.
Reviewed 2026-12-21 on `vs19-base` at `4241e95` (the tests of these four files did not change up to `50f1ca7`).
Nothing was fixed here: every finding is its own issue and a `BUGS.md` row (B142-B146, B155).

**Result in one line:** no upstream bug and no retail contradiction found in the four tests' own checks; every check
that exists is real (the breaks below go red) except one vacuous price check in item 24 (closed by #85's test) and a
double-guarded check that is green by design. What the brief reviews could not see is what the tests do **not** drive:
five persisted columns that can be dropped unseen, a stand-in that hides the bank's first-use path, most refusal
branches of the bank, mail and stall handlers, and three restate scrolls.

## Method

- **Read:** `economy.rs`, `persistence.rs`, `tax.rs`, `v15_rules.rs`, the actor verbs they use (`systems/bank.rs`,
  `mail.rs`, `vendor.rs`, `exchange`, `actor.rs`), and the upstream code each one covers (`flyff-game/src/econ/{bank,mail,
  vendor,trade}`, `persist/snapshot.rs`, `event/tax`, `stats/points.rs`, `item/usage/system.rs`, `flyff-rules`
  `progression.rs`, `item/price.rs`), against VS19's C++ (paths under `Source Code/Source`, EUC-KR read with `iconv`)
  and Resource files. Done by hand in one session (no review subagents): every claim below was read in the C++ and in
  the upstream code, or broken and run.
- **Runs:** the nine tests of the four files (`test(/^(economy|persistence|tax|v15_rules)::/)`, both data paths set):
  3 sequential nextest runs, 9/9 green each (46 s cold, then 18 s and 27 s: `mail_postage_fee_and_expiry` is the
  slowest at 18-46 s because of its two time skips), and 3 complete copies at once, 9/9 green each (19-26 s). No flake
  in 6 runs of the whole set. Run while several other sessions were compiling.
- **Breaks:** `tools/breaks.py` has sets only for item 11 (`econ_bank`, `econ_mail`, `econ_stall`, `econ_trade`;
  re-run here) and, since #85, for tax rows of the Secret Room test. **Items 17, 24 (old test) and 31's `v15_rules.rs`
  have no break set at all** (the brief reviews' breaks were run ad hoc and not recorded; the same gap #71 found for
  its tests, issue #106; mine is #111). 22 breaks were written for this review (15 existing ones re-run besides) in a scratch copy of the driver
  (`breaks_fast.py`, runtime guards, one build per set; the scratch driver is
  `rev70.py` in the shared notes folder). The worktree was clean after the runs.

  | Set (test) | Break | Result |
  | --- | --- | --- |
  | `econ_bank` (bank_pin_store_withdraw) | bank anywhere / any PIN / no PIN needed / out unclamped | 4 RED |
  | `econ_mail` | postage 400; mail to oneself; post anywhere; fee in part days; kept 16 d; kept 10 d | 6 RED |
  | `econ_mail` (scratch) | fee ramp one eighth short | RED |
  | `econ_mail` (scratch) | **fee threshold 168 h -> 100 h** (`flyff-rules/src/item/price.rs`) | **GREEN (not caught)** |
  | `econ_stall` | stall by an NPC; short buyer buys; seller unpaid | 3 RED |
  | `econ_trade` | gold overflow accepted | RED |
  | `econ_trade` | full bag accepted | GREEN, by design (upstream checks twice: the slot rule and the move; header says so) |
  | persistence (scratch) | quests dropped; stat points dropped; hp saved as 1 | 3 RED (`persistence.rs:205`) |
  | persistence (scratch) | **pk_value, death_level, honor_title_id, marking_world_id, mode_flags** each saved as a constant | **5 GREEN (not caught)** |
  | tax (scratch) | set entries get MinTaxRate; fresh entry not set; round does not advance | 3 RED |
  | tax (scratch) | **shop rate at least 5** (`event/tax/mod.rs`, `side_factor`), item 24's test | **GREEN (not caught)** |
| tax (scratch) | the same break, #85's `the_winners_set_the_tax` (merged as #90 during the review) | RED: the price is proven there |
  | restate (scratch) | hero +12 is 11; master +1 from level 60 | 2 RED |
  | restate (scratch) | **death level ignored; STA scroll takes DEX; INT scroll takes nothing** | **3 GREEN (not caught)** |
  | hero 129 (scratch) | `MAX_LEGEND_LEVEL` + 1 | RED |
  | bind (scratch) | equip never binds | RED |

## Item 11: economy (`economy.rs`, 4 tests)

**Checked against:** `DPSrvr.cpp` `OnOpenBankWnd` 3198, `OnPutItemBank` 3428, `OnGetItemBank` 3789,
`OnPutGoldBank` 3846, `OnGetGoldBank` 3898, `OnChangeBankPass` 3953, `OnConfirmBank` 3989, `OnQueryPostMail` 7080,
`OnQueryGetMailItem` 7273, `OnRegisterPVendorItem` 9089, `OnBuyPVendorItem` 8984; `MoverItem.cpp`
`CVTInfo::TradeLastConfirm` 351, `CheckTradeGold` 325, `VendorSellItem` 637; `post.cpp` `CMail::GetMailInfo` 61-83;
`propItem.txt` (the axe's cost, read by the test). Upstream: `econ/bank/handlers.rs`, `econ/mail/{handlers,commit}.rs`,
`econ/vendor/purchase.rs`, `econ/trade/{handlers,commit}.rs`, `flyff-rules` `item/price.rs` (`mail_storage_fee`).

**What is right (and why it is credible).** Every expectation the test states matches the C++: the 500 postage and
`nGold + nPostGold` leaving the purse, the self-mail text, the post-box distance, the PIN window mode (`"0000"` ->
change window, else PIN window), the put / get / PIN-change answers, the withdrawal clamp to the balance, the stall's
price maths and `TID_GAME_LACKMONEY`, the trade's cancel for a full bag and for a purse that would overflow
(`TradeLastConfirm` 365-389). The mail fee reads right: retail's `nDay = 16 - GetTotalDays()` and
`(360 - dwTime) > 168`; upstream's `mail_storage_fee` is the same with whole days and hours (MFC's
`GetTotalDays` / `GetTotalHours` truncate; the MFC source is not in the V15 tree, so this rests on the documented MFC
behaviour and on the earlier B117 fix, not on a file I could read). The 15 existing breaks are red (the one green is
the documented double check). Refusals are checked by text or by "nothing moved", and each has a control that
succeeds (the trade's first run, the mail that goes through, the stall's first buy), as `review-brief.md` section 1
asks. Upstream's `FIX`es (PIN needed for put / get, the PIN lockout) are documented in the header and tested.

**Findings (all test gaps; no upstream bug found):**
- **#102 (B142), bank:** the actor spawns every character with PIN `1234` (`ours-actor/src/actor.rs:182`): a stand-in
  that hides retail's real new-character path (PIN `0000`: `AddBankWindow( 0, ..)`, the change window, setting the
  first PIN). Most refusal branches of `OnPutItemBank` / `OnGetItemBank` / the gold handlers have no case (worn
  `TID_GAME_EQUIPTRADE`, bound, in use, event / link kinds, full bank / bag `AddBankIsFull`, the purse clamp on a put,
  both `CanAdd` overflow guards, `nSlot >= 3`, the chaotic-player rule of `__S8_PK`).
- **#105 (B143), mail:** the storage fee is checked at exactly one point (10.5 days). The scratch break that moves the
  fee threshold from 168 h to 100 h stays green. Untested: `TID_GAME_LACKMONEY` on send, the seven
  `TID_GAME_CANNOT_POST` causes (worn, quest, bound, charged, in use, guild cloak, vagrant ride), `MAILBOX_FULL`,
  take with a full bag (`LACKSPACE`) or a fee above the purse. The first case ("away from a post box") asserts only
  that the purse is unchanged.
- **#107 (B144), stall and trade:** the stall never sells out (the last unit is never bought), the count clamp
  (`nNum > GetExtra()`), the buyer's `TID_GAME_LACKSPACE` and a wrong item id are untested; the register refusals
  (quest, bound, expired, fight region, housing world) likewise. The trade drives only one direction (b receives)
  and reads only a's log, so the plan's "cancelled for both" is claimed but only half asserted. A stackable
  item merging into a full bag (retail still counts it as one needed slot) is not driven.

**Could not be checked:** with `gameplay.max_pack_item` = 9999 (kept on purpose, K-B102) every stackable stacks to
9,999, so retail's own stack sizes (99) and the stack-limit branches of bank / mail / trade (`IsFull`, merge limits)
cannot be tested against retail's values in this configuration. The client's windows (not a server rule).

## Item 17: persistence round trip (`persistence.rs`, 1 test)

**Checked against:** `CDbManager::SavePlayer` / the user serialisation as the header cites it (not re-read in full: the
DB server code is out of the test's scope), `persist/snapshot.rs` (`fill_row`, `docs`), `ours-actor/src/actor.rs`
`leave` / `join`.

**What is right.** Every setup step is asserted (a re-join that compares empty with empty is caught: `exp > 0`,
a party, `/lv`, gold, skills, stats, items, worn, a pool below its maximum, the teleport, a buff, two quests). The
leave must really close the session and wait for the final save (`Actor::leave` fails otherwise). The buff's time left
is compared with a bound (no run offline). Three save breaks (quests, stat points, HP) go red at `persistence.rs:205`
with the diff naming the field. Six runs, no flake.

**Findings:**
- **#108 (B145): five persisted columns are unguarded.** Each of `row.pk_value`, `row.death_level`,
  `row.honor_title_id`, `row.marking_world_id`, `row.mode_flags` was replaced by a constant in `fill_row`; the test
  stayed green every time. Many more are never compared (PK propensity / EXP, death / angel EXP, fame, taskbar, SM
  timers, pockets, return position, attendance, rest points ...), and items compare only
  `(id, count, worn, upgrade level)`: element, piercing, awakening, the bound flag, keep time and slot order are
  lost without a red. `death_level` matters outside the save: the restate scroll reads it (#109).
- **#108, one save path in one process:** the leave is the actor's `KickAccount{GmKick}` + `flush_blocking`. No case
  restarts the server on the same database (cold load), uses a mid-session save, a socket disconnect or a crash.
  The header's own caveat (the position break stayed green) means the field position's column is not proven by this
  test either.
- Setup by GM stand-ins (`/lv`, `/skilllevelAll`, `/bq`, `/eq`, `/ci`, `/gg`, `/teleport`): asserted, so a no-op is
  caught, but quest progress counters and timers a real run creates are not in the saved state. The header calls the
  Blazing Sword an "item buff"; it is a skill buff.

**Could not be checked:** the DB server's retail save code against the Rust save column by column (the test's header
claims it; I compared only the columns I broke). Pets, mail, the bank are named in the header as not covered.

## Item 24: tax (`tax.rs`, the test of 2026-12-17)

**Checked against:** `Tax.cpp` `SetChangeNextTax` 231-262, `SetNextSecretRoomGuild` 325-338 (`bSetTaxRate` TRUE
without a guild), `GetSalesTaxRate` 111, `Tax.h` `__TAXINFO` 66-80 (a new entry starts `bSetTaxRate = TRUE`).
Upstream: `event/tax/{mod,change}.rs`, `econ/tax.rs`.

**What is right.** The header's reading of the C++ is correct: with no winner a set entry takes its next rates, which
are 0, so East and West stay `none 0/0 next none set` and shops stay untaxed; `MinTaxRate` only goes to an entry that
set nothing. Three breaks go red through the state line (`set entries get MinTaxRate`, `fresh entry not set`, `round
does not advance`): the state-line and round checks are real.

**No new finding.** The **price check of this test is vacuous**: `assert_eq!((p1, g1), (p0, g0))` compares prices that
are untaxed before and after, and a break that makes the shop's tax lookup return at least 5 % stays green (the
header says as much: "weak on its own"). That is closed by #85 (merged as #90 while this review ran): the same
break is RED against its `the_winners_set_the_tax`, so the shops' use of the tax service is proven there and the
vacuous line only remains as a harmless no-owner control. Item 24's own claim (no owner: 0 / 0, set, untaxed) is
proven by the state line.

**Could not be checked:** whether the vendor of item 24's test stands on a taxed continent (the green break allows
either reading; #85's test uses its own vendor).

## Item 31 (early part): restate scrolls, hero 129, equipment binding (`v15_rules.rs`, 3 tests)

**Checked against:** `Mover.cpp` `ReState` 1952, `ReStateOne` 1988, `MoverSkill.cpp` 1892-1948, `MoverParam.cpp`
1195-1225 / 1320-1345 / 1395-1415 (the hero cap, `m_nExp1 = nExp1[next] - 1`), `Resource/defineJob.h` 24-29
(`MAX_LEGEND_LEVEL` 129 under `#if __VER >= 15`, `MAX_LEVEL` 120), `MoverEquip.cpp` 1777 (`IP_FLAG_EQUIP_BIND`),
`MoverItem.cpp` `TradeSetItem2` 217.

**What is right.** The restate expectation is built from `expTable.inc` the way `ReState` sums it (`+1` for a master
or hero above 59, `+12` for a hero at `MAX_LEVEL`); both bonus breaks go red. The hero stops at 129 one EXP short
(`MAX_LEGEND_LEVEL` 129 is compiled in V15 and `nExp1[next] - 1` matches). The bind test refuses the worn-once copy
and accepts the unworn one in the same trade (a control); the break "equip never binds" goes red. The refusal of a
restate at 15 checks the text id and that the scroll is kept.

**Findings:**
- **#109 (B146): three breaks stay green.** `death level ignored` (retail's `nLevelFor = max( m_nLevel,
  m_nDeathLevel )`; every test character has `death_level` 0), `STA scroll takes DEX` and `INT scroll takes nothing`
  (only the STR one-stat scroll is used; STA / DEX / INT and their refusals at 15 are undriven). The full restate's
  refusal is guarded twice (`system.rs` and `points.rs`): a break of one alone stays green by design.
- **The bound flag across systems:** `__EQUIP_BIND` is checked in a trade only; retail's `IsBinds()` also refuses
  the item in the mail (`DPSrvr.cpp:7165`), the bank (`:3459`) and the stall (`:9149`): untested (see #105 / #102 /
  #107).
- The caps for a non-hero and a master at level 120 are not checked here.

**Could not be checked:** the later part of item 31 (wings, teleporter, tickets, ...) is #49, reviewed by the
review lead. Switches: all four tests start with the repack-off defaults of #57 (`common::start`, no override), so no
switch meaning changed under them; `features.only_armor_awakes` (bind rule) is off in every run.

## Findings and where they stand

| Issue | Row | What | Kind |
| --- | --- | --- | --- |
| #102 | B142 | bank: PIN stand-in hides first use; refusals untested | test gap |
| #105 | B143 | mail: fee at one point (threshold break green); refusals untested | test gap |
| #107 | B144 | stall sell-out / clamp / LACKSPACE; trade one direction, one log | test gap |
| #108 | B145 | persistence: 5 columns unguarded, shallow items, no cold restart | test gap |
| #109 | B146 | restate: death level, STA / DEX / INT scrolls (3 green breaks) | test gap |
| #111 | B155 | no break sets for items 17, 24 (old test), 31 (early part); the scratch breaks are the starting set | tooling gap |
