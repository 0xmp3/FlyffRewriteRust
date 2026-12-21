# Tier-2 wider review: guild, lord and housing (issue #72)

Items 13 (guilds + guild house, 26 merged in), 23 (lord), 25 (housing) of `notes/test-coverage-plan.md`. Guild war and
the siege (33) are out of scope except where they meet 13 and 23. The tax (24) belongs to #70.
Reviewed on `origin/vs19-base` at 4241e95, 2026-12-21. Nothing was fixed here: each finding is an issue plus a
`BUGS.md` row (B136-B141).

## Method

- **Read:** the three test files and the actor modules (`systems/guild.rs`, `systems/lord.rs`; housing has no module of
  its own), the upstream code under `flyff-game/src/social/guild`, `event/guild_house`, `event/lord`, `event/housing`,
  against VS19's C++ (EUC-KR, `Source Code/Source`) and the Resource files the tests read. Four read-only Sonnet
  reviewers split the area (guilds, guild house, lord, housing), each given the same brief (this issue's "Hunt for"
  list) and told not to trust the test headers. Their findings were not taken as given: the one upstream bug
  (below) was re-checked in the C++ by the author; the test findings quote C++ lines that the reviewers read in both
  places, and are marked CONFIRMED only where both sides were read.
- **Run** (`FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set, `--cargo-profile fasttest`): `guilds`, `lord`, `housing`
  and `tax` once (7/7 green), then `guilds`, `lord`, `housing` as **three copies at the same time** (6/6 green in
  each copy). No flake seen. `lord::lord_events_and_skills` took 340 s in the first run and about 350 s in the
  parallel runs against ~48 s in the plan: the PC was building other slots at the time. Not reproduced on a quiet
  machine, so no issue: if it does reproduce when quiet, it is one (a test this sensitive to load can hang a run).
- **Breaks:** the sets `guild_life`, `guild_econ`, `guild_house`, `lord_el`, `lord_ev`, `housing` of
  `tools/breaks.py` were re-run in this worktree (`BREAKS_ROOT`); results below. The reviewers also read each
  replacement against the upstream text at HEAD: each sits at the code it names. Breaks for the new findings were
  not written (no fixes here).
- **Switches after #57:** the tests run the real defaults. Relied on: `gameplay.guild_rate = 1` (B104, pinned by a
  break), `events.guild_bank = true` (retail `GUILDBANK` token; not named in the guild house header),
  `features.player_lordevent = false` (the default; not pinned). No test depends on a VS22-only switch that #57
  turned off. `gameplay.guild_kill_contri` still holds a VS22 value (finding G1).

## Item 13: guilds (without the house)

**Checked:** creation at Helena (quest, 3,000,000, party of three, `IsPartyGuild`, texts 864 / 863 / 752, master power
0xFF, others 0: `NpcScript.cpp:10850-10960`, `DPCoreSrvr.cpp:1345`); invite and accept order (`DPSrvr.cpp:9801`,
`DPCacheSrvr.cpp:1245`); rank checks (`:1441`); authority (`:1527`); leave / kick texts and the two-day cooldown at 47 h
and 49 h for the leaver and the kicked (`:1357`); contributions (`expTable.inc` read at the right offset, the `&&` rule
that penya alone levels nothing, gems `(lv + 1) / 2 * count`, `guild.cpp:582`); the guild bank (distance refusal has
the window open, so distance is the cause; rookie denials have controls; penya take capped at the pool and taken off
the taker's contribution). Credible because each refusal is asserted by its text and "nothing moved", and the
refusals have a succeeding control.

**Findings**
- **G1 BUG (upstream default), #91 / B136:** `gameplay.guild_kill_contri = 25` gives 25 PXP per member kill. Retail V15
  has no kill contribution: the only sources are `OnGuildContribution` (`DPSrvr.cpp:1828` penya, `:1872` gems) and
  `CDPCoreClient::Contribute` (`DPCoreClient.cpp:2589`); VS19's WORLDSERVER has no other caller. VS22 value on B104's
  list. No test has kills in it.
- **G2 weak checks, #92 / B137:** the two `IsPartyGuild` refusals share one party member (no clean control); "one level
  per contribution" cannot fail (pool equals exactly level 2); powers are only exercised from the master's side;
  contributions only run on an **unnamed** guild, so the named-guild path and its notice are never driven.
- **G3 untested main rules, #93 / B138:** master transfer, disband (cooldown for all, cloak / house points), naming
  errors, member / rank caps, persistence, and a deliberate difference: the rejoin cooldown is written for offline
  members too (retail `if( pPlayer )`; the DB procedure is not in the source).

**Meetings with the siege / tax:** nothing in the guild code touches the siege winner as lord or the tax. Upstream's
server-side locks on leaving / dissolving during a war or siege are documented FIXes (retail enforces them in the
client, `WndGuildTabMember.cpp:645-652`); deleting a master's character dissolves the guild with no lock, as retail does
(`DPDatabaseClient.cpp:360-410`). **Not checked:** how the siege treats a bid by a guild dissolved that way; the
retail removal of guild buffs on leaving (upstream does it, no retail counterpart found).

## Item 13: the guild house (26)

**Checked:** retail V15 has the small house only (`__GUILD_HOUSE_MIDDLE` is under `__INTERNALSERVER` / `__TESTSERVER`,
`VersionCommon.h:323`, `:390`); upstream has no middle or large code. Buy order and limits (`GuildHouse.cpp:1197-1235`,
`GuildHouseDBCtrl.cpp:122-128`), both sides of level 2/3, 11/12 members and 99,999,999 / 100,000,000, with the
level-before-population order pinned; entering at the NPC or by the scroll from Madrigal (`:1370-1415`); stats to every
online member (`SetDSTFunriture :638`); upkeep arithmetic (`:486-520`), and the break "35 days" is discriminating (the
half-day offset); expiry pass drops one entry per pass then expires the house (`ProcessExpired :1467`);
`guild_house_teleporter` destinations and range from the data and `DPSrvr.cpp:12134`. The house has no tie to the
siege, lord or tax in retail or upstream.

**Findings: #94 / B139** (no upstream bug)
- the expiry `(1, 0)` check cannot tell which furniture went (both expired at that pass); the authority bits 0x20 /
  0x40 can be swapped unseen; upkeep day 34 is never tried; "every online member hears PURCHASE" checks two of twelve;
  the break "no marking at the NPC" depends on the NPC being more than 1 unit from the comeback point.
- untested: the furniture clock (the 7-day teleporter vanishes on day 7 even with upkeep paid on), upkeep on an expired
  house, disband with a house, join / kick / relog inside, rest points and rest EXP (the house's main benefit,
  `User.cpp:8696-8760`), the landing point.
- upstream differences not named in the header: `upkeep_until > now` (retail `== 0` after the DB pass), layer-aware
  `close_npc`, `in_world3` bounds on furniture.

## Item 23: the lord

**Checked:** the election calendar (`_Common/lord.cpp:184-219`, the 60 s timer), the deposit / pledge / vote order and
texts (`slord.cpp:147-215`), refunds (`tlord.cpp:394-404`, rate by rank, the `min(order, 10)` index), the lord's items
kept 14 days (`tlord.cpp:510`), event cost and tick, skill checks and cooldown reset on a new lord. Upstream's
`election.rs`, `levent.rs`, `skill.rs` match retail in check order and effect; the data parsers agree with retail's
`ReadIni`. The tie-break check is not vacuous (Ace and Bea tie, their deposits disagree with the candidacy order).
The lord comes only from the election in retail and upstream (`lord.lord` is written in `end_vote` and `load` only), so
**a siege or Secret Room winner never becomes lord**; the tax rates come from the Secret Room winner per continent
and the lord only owns the all-continents entry and its share (`Tax.cpp:206-251`; `tax/change.rs` matches on the
vote-phase pause, the lord entry, and untouched rates).

**Findings: #95 / B140** (no upstream bug)
- the refund's perin / penya split is never asserted (a pure-penya refund passes); the calendar durations are only
  checked from one side; `/content lord off` is never exercised.
- untested: Perin payment of events, the EXP / drop effects and VOTE_THANKS, skill refusals E004 / E009 / E010 and the
  E008 boundary, the 11th candidate, a Hero deposit, **restart persistence** (`LordService::load` exists and reads like
  retail's `Restore`, nothing drives it), the deposit tie-break (the one green break).
- doc: test 2's setup depends on KQ-25 (requirement 0).

## Item 25: housing

**Checked:** listing (`IsListUpAble`, `Housing.cpp:223-241`, `ADDITION_FAIL` keeps the item), keep time
`now + dwAbilityMin * 60`, install only in the own room (silent refusal, then the same piece installs: a control),
one piece per kind with the second installing once the first is off, the visit rules with the same NPC and call giving
both outcomes, sent out to (6985, 3234) Madrigal layer 0, expiry `keep_until <= now` (`:422`). Breaks sit at the
claimed spots.

**Findings: #96 / B141** (no upstream bug)
- bed B's keep time is never checked and the effect check reads only the buff key, never the STR value; "one per
  kind" only meets one kind; no visit case from far away from the NPC; the real-time `db_wait` ends on any
  `DefinedText` and the silent-refusal checks always wait its full 3 s.
- untested: relog persistence (installed state, buff re-applied once, allowance, expired rows removed at load,
  visitor thrown out when the owner logs out), the 99-piece limit, papering, friendship ending, buff removal, shop /
  blinkwing in world 209. KQ-18's `IK3_PROPS` branch cannot fire on V15 data (no `II_HOU*` row has it): the header
  should say so.

## Breaks

Run in this worktree with `BREAKS_ROOT` set (`python -I tools/breaks.py <set>`, the fast driver of #21; the machine was
busy, so a set takes 20-40 min):

| Set | Result |
| --- | --- |
| `guild_life` | 17 / 17 red at their check, baseline green |
| `guild_econ` | 9 / 9 red, baseline green |
| `guild_house` | 22 / 22 red, baseline green |
| `lord_el` | 18 red, 1 green: "later candidacy first" (`DepositCompare`'s tie-break, known unobservable, see #95); baseline green |
| `lord_ev` | 14 / 14 red, baseline green |
| `housing` | 9 / 9 red, baseline green |

89 red, 1 green (the known one), every red at the targeted check's panic line. The driver ran the baseline first in
each set, green each time. Under load a whole set took 20-40 min.
The one green break is the documented unobservable tie-break, not a new finding.

## What could not be checked

- Retail database procedures (`usp_Housing_*`, the guild house and lord procedures) are not in the source: offline-member
  cooldown, upkeep revival details, the text of the lord refund mails.
- `WorldServer.ini` of a real retail server (whether `GUILDBANK` is on); the client windows; the NPC coordinates in
  `WdMadrigal.dyo`.
- `Actor::skip` jumps both the game and the wall clock (`actor.rs:399-402`), so deadlines end, but timers counted per
  pass do not move; the tests that need per-pass time use `fast_forward`. What this means for each check was read per
  test, not re-proved.
- Persistence over a server restart for all three items: the test server cannot restart on its home.
