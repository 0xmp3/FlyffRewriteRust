//! Unit tests for the retail formulas that the break sets hit (`tools/breaks/sets/`, issues #79 and #200): the fast first line
//! in front of the actor tests, which prove the same rules in the running server and stay as they are.
//!
//! Ours, not upstream's. **Every expected value comes from retail V15 (VS19): its C++, quoted with file and line, or its
//! Resource tables.** None is copied from what our code answers. Where retail calculates in `float`, the values were worked
//! out in IEEE single precision from the C++ expression, and the ones where `double` gives something else are in the tables.
//!
//! **Not covered here**, of the breaks under `crates/flyff-rules/src`: "65 takes all (unobservable, skip)" in `v15_low`. With
//! `>` instead of `>=` a stat of 65 takes the other branch of `ReStateOneLow` and gets the same answer (50 back, 15 left): no
//! test can tell them apart. ("any part (unobservable, skip)" of `v15_transy` can be seen here: no two items of the data
//! differ in it alone, but two made-up ones do.)

#![allow(clippy::unwrap_used)]

use flyff_common::defs::item::{
    II_CHP_RED, II_CHR_SYS_SCR_ITEMTRANSY_A, II_CHR_SYS_SCR_ITEMTRANSY_B, II_SYS_SYS_SCR_AWAKE,
    II_SYS_SYS_SCR_PERIN, II_SYS_SYS_SCR_PETAWAKE,
};
use flyff_common::defs::itemkind::{IK2_ARMOR, IK2_WEAPON_DIRECT, IK3_SUIT};
use flyff_common::defs::job::{
    JOB_ELEMENTOR, JOB_KNIGHT, JOB_KNIGHT_HERO, JOB_KNIGHT_MASTER, JTYPE_HERO, JTYPE_MASTER,
    JTYPE_PRO,
};
use flyff_data::exp_table::ExpCharacterRow;
use flyff_data::items_ext::ultimate::{MakeGemProb, UltimateTables};
use flyff_data::props::item::ItemProp;
use flyff_data::social::guild::GuildLevelRow;
use flyff_rules::item::{pet, piercing, price, refine, transy, ultimate, upgrade};
use flyff_rules::progression::{self, ExpInput, ProgressState, Tier};
use flyff_rules::social::{self, gc1to1, siege};
use flyff_rules::{JobRow, RulesData, skill_points};

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;
/// `NULL_ID`.
const NULL_ID: u32 = u32::MAX;

/// The tier of three jobs, and VS19's `expCharacter` (`Resource/expTable.inc`): 2 stat points for every level, and the EXP of
/// the levels 121 and 130.
fn rules() -> RulesData {
    let mut d = RulesData::default();
    for (job, job_type) in [
        (JOB_KNIGHT, JTYPE_PRO),
        (JOB_ELEMENTOR, JTYPE_PRO),
        (JOB_KNIGHT_MASTER, JTYPE_MASTER),
        (JOB_KNIGHT_HERO, JTYPE_HERO),
    ] {
        d.jobs[job as usize] = Some(JobRow {
            job_type,
            ..JobRow::default()
        });
    }
    d.exp_character = (0..=131)
        .map(|level| ExpCharacterRow {
            exp1: match level {
                121 => 22_353_256_174,
                130 => 53_401_830_076,
                _ => 1_000,
            },
            lp_point: 2,
            ..ExpCharacterRow::default()
        })
        .collect();
    d
}

// ---- campus (`WORLDSERVER/CampusHelper.cpp`) ----

/// `:321` `if( pUser->GetLevel() >= MIN_MASTER_LEVEL )`; `CampusHelper.h:17` `#define MIN_MASTER_LEVEL 91`.
#[test]
fn a_campus_master_is_91_or_more() {
    for (level, can) in [(1, false), (90, false), (91, true), (92, true), (129, true)] {
        assert_eq!(social::campus_master_capable(level), can, "level {level}");
    }
}

/// `:331` `if( pUser->GetJob() < MAX_EXPERT )`; `defineJob.h:50` `#define MAX_EXPERT 6`: the Vagrant and the first jobs.
#[test]
fn a_campus_pupil_has_no_second_job() {
    for (job, can) in [
        (0, true),   // Vagrant
        (1, true),   // Mercenary
        (4, true),   // Magician
        (5, true),   // Puppeteer
        (6, false),  // Knight
        (13, false), // Elementor
        (16, false), // the first master
    ] {
        assert_eq!(social::campus_pupil_capable(job, 6), can, "job {job}");
    }
}

// ---- death and restat (`_Common/Mover.cpp`, `_Common/MoverParam.cpp`) ----

/// `MoverParam.cpp:1545` `nDecExp = (EXPINTEGER)(prj.m_aExpCharacter[m_nLevel+1].nExp1 * fPercent )`, `fPercent` a `float`. The
/// rates are those of `DiePenalty.inc`; the second EXP is level 121's, where the `float` product is 5 off the exact one.
#[test]
fn a_death_costs_a_share_of_the_level() {
    for (exp, share, loss) in [
        (13_547_310, 0.04, 541_892),
        (13_547_310, 0.05, 677_365),
        (6_000, 0.03, 180),
        (22_353_256_174, 0.015, 335_298_848),
    ] {
        let got = progression::death_exp_loss(exp, share);
        assert_eq!(got, loss, "{share} of {exp}");
    }
}

/// `DecExperience`: `MoverParam.cpp:1504` nothing below level 2, `:1507` `m_nExp1 -= nExp`, `:1525` `m_nExp1 = 0` when it goes
/// below 0 (no level is lost: `Mover.cpp:7189`).
#[test]
fn exp_stops_at_0() {
    for (level, exp, loss, left) in [
        (60, 500, 100, 400),
        (60, 100, 100, 0),
        (60, 100, 500, 0),
        (2, 0, 7, 0),
        (1, 100, 50, 100),
    ] {
        let got = progression::exp_after_loss(level, exp, loss);
        assert_eq!(got, left, "level {level}: {exp} - {loss}");
    }
}

/// `Mover.cpp:7124-7128`: `fAddDec = (float)(100 - dwDestParam) / 100.0f; fDecExp = fDecExp - (fDecExp * fAddDec)`, only when
/// `dwDestParam != 0`.
#[test]
fn a_resurrection_gives_a_part_of_the_loss_back() {
    for (percent, left) in [(0, 0.04), (10, 0.004), (50, 0.02), (90, 0.036), (100, 0.04)] {
        let got = progression::recovery_exp_adjust(0.04, percent);
        assert!((got - left).abs() < 1e-6, "{percent}: {got}, not {left}");
    }
}

/// `ReState`, `Mover.cpp:1958-1969`: over `i = 1 .. nLevelFor - 1` the `dwLPPoint` of `i + 1` (2), one more for a master or a
/// hero while `i > 59`, and 12 for a hero at `i == MAX_LEVEL` (120); `nLevelFor` is the death level when that is higher.
#[test]
fn a_restat_gives_back_what_was_earned() {
    let d = rules();
    for (level, death_level, job, points) in [
        (1, 0, JOB_KNIGHT, 0),
        (60, 0, JOB_KNIGHT, 118),
        (60, 61, JOB_KNIGHT, 120),
        (61, 60, JOB_KNIGHT, 120),
        // i = 59 gives a master nothing more, i = 60 does
        (60, 0, JOB_KNIGHT_MASTER, 118),
        (61, 0, JOB_KNIGHT_MASTER, 121),
        (120, 0, JOB_KNIGHT_MASTER, 298),
        // the 12 come with i = 120, so from level 121 on
        (120, 0, JOB_KNIGHT_HERO, 298),
        (121, 0, JOB_KNIGHT_HERO, 313),
        (129, 0, JOB_KNIGHT_HERO, 337),
    ] {
        let got = progression::gp_total_for(&d, level, death_level, job as i32);
        assert_eq!(got, points, "level {level} / {death_level}, job {job}");
    }
}

/// `ReStateOneLow`, `Mover.cpp:2043-2052`: from `RESTATE_LOW + 15` on it takes `RESTATE_LOW` (`Mover.h:93`: 50), else all above
/// 15. The answer is what comes back and what is left.
#[test]
fn the_cheap_restat_takes_50_at_most() {
    for (value, answer) in [
        (15, (0, 15)),
        (40, (25, 15)),
        (64, (49, 15)),
        (65, (50, 15)),
        (66, (50, 16)),
        (200, (50, 150)),
    ] {
        assert_eq!(progression::restat_one_low(value), answer, "{value}");
    }
}

/// `MoverParam.cpp:1330-1339`: a hero whose next level is above `MAX_LEGEND_LEVEL` (`defineJob.h:25`: 129) and anybody else above
/// `MAX_LEVEL` (`:32`: 120) stays, one point below the next level.
#[test]
fn the_last_level_is_120_and_129_for_a_hero() {
    let d = rules();
    for (job, top, next) in [
        (JOB_KNIGHT, 120, 22_353_256_174),
        (JOB_KNIGHT_MASTER, 120, 22_353_256_174),
        (JOB_KNIGHT_HERO, 129, 53_401_830_076),
    ] {
        let mut st = ProgressState {
            level: top,
            exp: next - 10,
            ..ProgressState::default()
        };
        let input = ExpInput {
            n: 1_000,
            first_call: true,
            multiply: false,
            factor: 1.0,
            rest_bonus: &mut |_| 0,
            angel: None,
        };
        let out = progression::level_up_math(&d, Tier::of(&d, job as i32), &mut st, input);
        assert_eq!((st.level, st.exp), (top, next - 1), "job {job}");
        assert!(out.steps.is_empty(), "job {job}: {:?}", out.steps);
    }
}

/// `AddSkillPoint`, `Mover.cpp:9203-9220`: at most 1280 points in all, 870 for a Knight; what would go over is cut.
#[test]
fn skill_points_stop_at_the_jobs_cap() {
    let d = rules();
    assert_eq!(skill_points::sp_cap(&d, JOB_KNIGHT as i32), 870);
    assert_eq!(skill_points::sp_cap(&d, JOB_ELEMENTOR as i32), 1280);
    // only `IsPro()` has a cap of its own
    assert_eq!(skill_points::sp_cap(&d, JOB_KNIGHT_MASTER as i32), 1280);
    for (total, n, given) in [
        (860, 7, 7),
        (868, 2, 2),
        (865, 10, 5),
        (869, 2, 1),
        (870, 3, 0),
    ] {
        let got = skill_points::grant(total, n, 870);
        assert_eq!(got, given, "{n} more after {total}");
    }
}

// ---- mail and taxes (`WORLDSERVER/DPSrvr.cpp`, `_Common/post.cpp`, `_Common/Tax.cpp`) ----

/// `DPSrvr.cpp:7299-7306` with `GetMailInfo` (`post.cpp:79`, `:83`) and `post.h:20-21` (15 and 7 days): from the first hour after
/// 168 on, `(15 - 7 - nDay) / (15 - 7)` of the price, `nDay = (int)( 16 - whole days )`, and nothing when that is below 0. So
/// it is still free on day 7 and 8, and an eighth more for each day from day 9 on.
#[test]
fn a_mail_costs_an_eighth_a_day_from_the_ninth_day_on() {
    for (age, fee) in [
        (0, 0),
        (7 * DAY, 0),
        // over 168 hours, but the share is -1/8
        (7 * DAY + HOUR, 0),
        (8 * DAY, 0),
        (8 * DAY + 12 * HOUR, 0),
        (9 * DAY - 1, 0),
        (9 * DAY, 125),
        (9 * DAY + 23 * HOUR, 125),
        (10 * DAY, 250),
        (11 * DAY, 375),
        (12 * DAY, 500),
        (14 * DAY, 750),
        (15 * DAY - 1, 750),
    ] {
        let got = price::mail_storage_fee(1_000, age);
        assert_eq!(got, fee, "after {age} s");
    }
    // `(int)fPay`
    assert_eq!(price::mail_storage_fee(999, 9 * DAY), 124);
}

/// `Tax.cpp:111`, `:131`: `static_cast<float>(nTaxRate) * 0.1f * 0.1f`.
fn rate(percent: i32) -> f32 {
    percent as f32 * 0.1_f32 * 0.1_f32
}

/// `DPSrvr.cpp:2888` `nTax = (int)( nCost * GetPurchaseTaxRate( pUser ) )`.
#[test]
fn the_tax_on_a_purchase_is_rounded_down() {
    for (cost, percent, tax) in [
        (1, 5, 0),
        (99, 5, 4),
        (100, 5, 5),
        (1_999, 10, 199),
        (3_333, 15, 499),
    ] {
        let got = price::buy_unit_price(cost, None, 1.0, false, Some(rate(percent)));
        assert_eq!((got.unit, got.tax), (cost, tax), "{percent} % of {cost}");
    }
    let free = price::buy_unit_price(100, None, 1.0, false, None);
    assert_eq!((free.unit, free.tax), (100, 0));
}

/// `DPSrvr.cpp:3121-3130`: a quarter of the price, at least 1, less `(int)( nGold * GetSalesTaxRate( pUser ) )`.
#[test]
fn the_tax_on_a_sale_is_rounded_down() {
    for (cost, percent, unit, tax) in [
        (396, 5, 95, 4),
        (400, 5, 95, 5),
        (3, 15, 1, 0),
        (7_996, 10, 1_800, 199),
    ] {
        let got = price::sell_unit_price(cost, 1.0, Some(rate(percent)));
        assert_eq!(
            (got.unit, got.tax),
            (unit, tax),
            "{percent} % of {cost} / 4"
        );
    }
}

/// `Tax.cpp:150-157`.
#[test]
fn four_items_are_not_taxed() {
    for item in [
        II_SYS_SYS_SCR_PERIN,
        II_CHP_RED,
        II_SYS_SYS_SCR_AWAKE,
        II_SYS_SYS_SCR_PETAWAKE,
    ] {
        assert!(!price::is_taxable_item(item), "{item} is taxed");
    }
    assert!(price::is_taxable_item(II_CHR_SYS_SCR_ITEMTRANSY_A));
}

// ---- guild combat, siege and war (`_Common/GuildCombat1to1.cpp`, `eveschool.cpp`, `guildwar.cpp`) ----

/// `GuildCombat1to1.cpp:1392`, `:1445`: `(int)( nPenya * ( (float)rate / 100 ) )`, in `float`; the rates are those of
/// `GuildCombat1TO1.lua` (80 and 98). In `double` the third, fourth and last row would be 196000002, 799999999, 2104533974.
#[test]
fn a_tender_comes_back_in_single_precision() {
    for (penya, percent, back) in [
        (110_000_001, 80, 88_000_000),
        (110_000_001, 98, 107_800_000),
        (200_000_003, 98, 196_000_000),
        (999_999_999, 80, 800_000_000),
        (3, 80, 2),
        (i32::MAX, 98, 2_104_534_016),
    ] {
        assert_eq!(
            gc1to1::refund(penya, percent),
            back,
            "{percent} % of {penya}"
        );
    }
}

/// `GuildCombat1to1.cpp:251` `(int)` of the script's `WinChipNum`, `:274-275` at least 1.
#[test]
fn a_won_round_gives_the_scripts_chips() {
    for (script, chips) in [(90.0, 90), (90.9, 90), (1.0, 1), (0.4, 1), (0.0, 1)] {
        assert_eq!(gc1to1::win_chips(script), chips, "{script}");
    }
}

/// `eveschool.cpp:3409` 2 points, `:3512-3519` one more for the attacking master, for the defender killed and on the last life.
/// (`:3509`, another guild than the last time, never comes true: `uKillidGuild` is only ever set to 0.)
#[test]
fn a_siege_kill_gives_2_to_5_points() {
    for (master, defender, last_life, points) in [
        (false, false, false, 2),
        (true, false, false, 3),
        (false, true, false, 3),
        (false, false, true, 3),
        (true, true, false, 4),
        (true, true, true, 5),
    ] {
        let got = siege::kill_points(master, defender, last_life, false);
        assert_eq!(got, points, "{master} {defender} {last_life}");
    }
}

/// `eveschool.cpp:1089-1098` the most points, and among those with equal ones `:1147-1156` the most lives.
#[test]
fn the_siege_goes_to_points_and_then_to_lives() {
    let score = |points, lives| siege::GuildScore {
        points,
        lives,
        avg_level: 80.0,
    };
    for (scores, winner) in [
        ([score(10, 9), score(12, 1), score(11, 5)], 1),
        ([score(12, 1), score(12, 3), score(11, 9)], 1),
        ([score(12, 1), score(12, 2), score(12, 3)], 2),
        ([score(12, 3), score(12, 1), score(12, 2)], 0),
    ] {
        assert_eq!(siege::pick_winner(&scores), Some(winner), "{scores:?}");
    }
}

/// `eveschool.cpp:1570-1583`: `m_nJoinPanya * size * 0.9f * 0.00001f * 0.1f`, times 0.7f, 0.2f or 0.1f, as `int`; the entry is
/// `GuildCombat.txt`'s 100,000,000. (From 25 guilds on `double` would give one chip more.)
#[test]
fn the_siege_chips_of_the_first_three() {
    for (guilds, chips) in [
        (2, [126, 36, 18]),
        (8, [504, 144, 72]),
        (24, [1512, 432, 216]),
        (25, [1574, 449, 224]),
    ] {
        let got = [0, 1, 2].map(|rank| siege::siege_chips(100_000_000, guilds, rank));
        assert_eq!(got, chips, "{guilds} guilds");
    }
}

/// `WORLDSERVER/DPDatabaseClient.cpp:466` and `:526`: `(int)( dwPenya * ( 98 / 100.0f ) )`, in `float`. (In `double` the last row
/// would be 2104533974.)
#[test]
fn a_bid_that_was_not_admitted_comes_back() {
    for (bid, back) in [
        (100_000_000, 98_000_000),
        (100_000_001, 98_000_000),
        (2_147_483_647, 2_104_534_016),
    ] {
        assert_eq!(siege::not_admitted_refund(bid, 98), back, "{bid}");
    }
}

/// `CORESERVER/DPCacheSrvr.cpp:2312`, `:2328`: `( nSurrender * 100 ) / nSize > 70`, whole numbers.
#[test]
fn a_war_ends_above_70_percent() {
    for (gave_up, size, ends) in [
        (6, 10, false),
        (7, 10, false),
        (8, 11, true),
        // 70.9 %
        (39, 55, false),
        (71, 100, true),
        (1, 1, true),
    ] {
        let got = social::surrender_ends_war(gave_up, size);
        assert_eq!(got, ends, "{gave_up} of {size}");
    }
}

/// `guildwar.cpp:199`, before the cap of `:200`: `(int)( W + ( (float)( 10 + W ) / (float)( ( (float)( W + 4 ) / (float)( L + 1 ) )
/// * 0.05 ) ) + 1 )`.
#[test]
fn what_a_war_would_give_without_the_cap() {
    for (winner, loser, raw) in [
        (0, 0, 51),
        (100, 0, 122),
        (30, 3, 125),
        (0, 100, 5_051),
        (1_000, 100, 3_033),
    ] {
        let got = social::war_gain_raw(winner, loser);
        assert_eq!(got, raw, "{winner} against {loser}");
    }
}

/// `guildwar.cpp:200-215`: the winner gets `(int)( ( 10 + W * 0.05 ) * 5 )` at most, the loser pays `(int)( 10 + L * 0.02 )` and
/// stops at 0.
#[test]
fn the_points_after_a_war() {
    for (winner, loser, after) in [
        (0, 0, (50, 0)),
        (100, 100, (175, 88)),
        (400, 50, (550, 39)),
        (1_000, 5, (1_300, 0)),
        (500, 1_000, (675, 970)),
    ] {
        let got = social::war_points(winner, loser);
        assert_eq!((got.winner, got.loser), after, "{winner} against {loser}");
    }
}

// ---- guilds (`CORESERVER/DPCacheSrvr.cpp`, `_Common/guild.cpp`) ----

/// `DPCacheSrvr.cpp:1234`, `:1422`: `m_tGuildMember += CTimeSpan( 2, 0, 0, 0 )`.
#[test]
fn two_days_without_a_guild() {
    assert_eq!(social::GUILD_REJOIN_COOLDOWN_S, 2 * DAY);
}

/// `guild.cpp:597-603`: both the points and the penya of level `m_nLevel + 1` (`:211`: row `nLevel - 1`), which are taken away.
#[test]
fn a_guild_pays_points_and_penya_for_a_level() {
    let row = |pxp_count, penya| GuildLevelRow {
        pxp_count,
        penya,
        max_member: 30,
    };
    let table = [row(0, 0), row(20, 5_000), row(90, 40_000)];
    for (level, pxp, gold, left) in [
        (1, 20, 5_000, Some((0, 0))),
        (1, 27, 6_000, Some((7, 1_000))),
        (1, 19, 6_000, None),
        (1, 27, 4_999, None),
        // one level at a time
        (1, 200, 90_000, Some((180, 85_000))),
        (2, 89, 90_000, None),
        (2, 90, 90_000, Some((0, 50_000))),
    ] {
        let got = social::guild_level_up(level, pxp, gold, &table);
        assert_eq!(got, left, "level {level} with {pxp} and {gold}");
    }
}

// ---- pets (`WORLDSERVER/DPSrvr.cpp`, `_Common/pet.h`) ----

/// `DPSrvr.cpp:10089-10100`: an egg takes what it lacks of 50,000 EXP (`pet.h:86`), a pet half of the energy it lacks, rounded down.
#[test]
fn how_much_a_pet_eats() {
    for (level, exp, energy, max, need) in [
        (pet::PL_EGG, 0, 0, 0, 50_000),
        (pet::PL_EGG, 49_950, 0, 0, 50),
        (pet::PL_EGG, 50_000, 0, 0, 0),
        (pet::PL_D, 0, 90, 100, 5),
        (pet::PL_D, 0, 95, 100, 2),
        (pet::PL_S, 0, 99, 100, 0),
    ] {
        let got = pet::feed_need(level, exp, energy, max);
        assert_eq!(got, need, "level {level}, {exp} EXP, {energy} of {max}");
    }
}

/// `DPSrvr.cpp:10111` `SetEnergy( GetEnergy() + nNum * 2 )`, `pet.cpp:347` never above the maximum.
#[test]
fn a_piece_of_feed_gives_2_energy() {
    for (energy, pieces, after) in [(10, 1, 12), (10, 3, 16), (0, 50, 100), (99, 1, 100)] {
        let got = pet::energy_after_feed(energy, pieces, 100);
        assert_eq!(got, after, "{pieces} pieces at {energy}");
    }
}

// ---- upgrades (`WORLDSERVER/ItemUpgrade.cpp`, the tables of VS19's `Resource/ItemUpgrade.lua`) ----

const GENERAL: [i32; 10] = [
    10_000, 10_000, 7_000, 5_000, 4_000, 3_000, 2_000, 1_000, 500, 200,
];
const SUIT: [i32; 4] = [8_000, 5_000, 2_000, 500];
const WEAPON: [i32; 10] = [5_000, 2_500, 1_250, 625, 313, 156, 78, 39, 20, 10];

/// `:1110-1115`: the row of `+N + 1`, and from +3 on `(int)( (float)nProb * 0.9f )` outside Korea.
#[test]
fn the_odds_of_a_refine() {
    let odds = [
        10_000, 10_000, 7_000, 4_500, 3_600, 2_700, 1_800, 900, 450, 180,
    ];
    for (ao, want) in (0..).zip(odds) {
        let got = upgrade::general_refine_prob(&GENERAL, ao);
        assert_eq!(got, Some(want), "from +{ao}");
    }
    // `:488`: +10 is the end
    assert_eq!(upgrade::general_refine_prob(&GENERAL, 10), None);
}

/// `:1355-1357`: the row of `nAbilityOption + 1`.
#[test]
fn the_odds_of_an_element() {
    let rows = [
        (1, 10_000),
        (2, 10_000),
        (3, 9_200),
        (4, 7_000),
        (5, 5_300),
        (6, 4_000),
    ];
    let tables = refine::UpgradeTables {
        attribute: rows.to_vec(),
        ..refine::UpgradeTables::default()
    };
    for (level, odds) in rows {
        assert_eq!(upgrade::element_refine_prob(&rows, level), Some(odds));
        assert_eq!(tables.attribute_prob(level - 1), odds, "from {}", level - 1);
    }
    assert_eq!(tables.attribute_prob(6), 0);
}

/// `:243-258`: a suit reads `tSuitProb`, a weapon `tWeaponProb`, each in the row of the sockets it has, plus 1.
#[test]
fn the_odds_of_a_socket() {
    let tables = refine::UpgradeTables {
        piercing_suit: SUIT.to_vec(),
        piercing_weapon: WEAPON.to_vec(),
        ..refine::UpgradeTables::default()
    };
    let suit = ItemProp {
        item_kind3: IK3_SUIT,
        ..ItemProp::default()
    };
    let weapon = ItemProp {
        item_kind2: IK2_WEAPON_DIRECT,
        ..ItemProp::default()
    };
    for (item, is_suit, table) in [(&suit, true, &SUIT[..]), (&weapon, false, &WEAPON[..])] {
        for (size, odds) in table.iter().enumerate() {
            let window = tables.piercing_size_prob(is_suit, i32::try_from(size).unwrap());
            let handler = piercing::size_prob(item, size, &SUIT, &WEAPON);
            assert_eq!((window, handler), (*odds, *odds), "suit {is_suit}, {size}");
        }
    }
}

/// `:193`: it fails when `nPersent < (int)( xRandom( 10000 ) )`.
#[test]
fn a_socket_fails_above_its_odds() {
    for (odds, roll, fails) in [
        (5_000, 0, false),
        (5_000, 5_000, false),
        (5_000, 5_001, true),
        (5_000, 9_999, true),
        (0, 0, false),
        (0, 1, true),
    ] {
        let got = piercing::size_roll_fails(odds, roll);
        assert_eq!(got, fails, "{roll} at {odds}");
    }
}

/// `:504-506`, `:1017-1019`, `:1038-1040`: +1000 and +10000, both only below +7.
#[test]
fn the_scrolls_help_below_7() {
    for (ao, scroll, super_scroll, bonus) in [
        (0, false, false, 0),
        (0, true, false, 1_000),
        (6, true, false, 1_000),
        (6, false, true, 10_000),
        (6, true, true, 11_000),
        (7, true, false, 0),
        (7, false, true, 0),
        (9, true, true, 0),
    ] {
        let got = refine::general_bonus(ao, scroll, super_scroll);
        assert_eq!(got, bonus, "+{ao}, {scroll} {super_scroll}");
    }
}

/// `ItemUpgrade.cpp:162`, `:666` one more socket, `:353` a card taken out, `DPSrvr.cpp:5964` an element taken off.
#[test]
fn what_the_smith_costs() {
    assert_eq!(piercing::PIERCING_SIZE_COST, 100_000);
    assert_eq!(refine::PIERCING_SIZE_COST, 100_000);
    assert_eq!(piercing::PIERCING_REMOVE_COST, 1_000_000);
    assert_eq!(refine::REMOVE_ELEMENT_COST, 100_000);
}

/// `_Common/UltimateWeapon.cpp:222-234`: the row of the weapon's `+N`, its general or its unique half; the rows are `MAKE_GEM`'s of
/// `Ultimate_UltimateWeapon.txt`.
#[test]
fn the_gems_of_a_weapon() {
    let row = |(ability_option, general_prob, general_num, unique_prob, unique_num)| MakeGemProb {
        ability_option,
        general_prob,
        general_num,
        unique_prob,
        unique_num,
    };
    let rows = [
        (0, 50_000, 1, 100_000, 1),
        (5, 1_000_000, 1, 1_000_000, 2),
        (10, 1_000_000, 20, 1_000_000, 40),
    ];
    let tables = UltimateTables {
        make_gem: rows.map(row).to_vec(),
        ..UltimateTables::default()
    };
    let gems = |class, ao| ultimate::make_gem_yield(&tables, class, ao);
    for (ao, general, general_n, unique, unique_n) in rows {
        let got = gems(ultimate::WeaponClass::General, ao);
        assert_eq!(got, Some((general, general_n)), "general +{ao}");
        let got = gems(ultimate::WeaponClass::Unique, ao);
        assert_eq!(got, Some((unique, unique_n)), "unique +{ao}");
        assert_eq!(gems(ultimate::WeaponClass::Ultimate, ao), None);
    }
    assert_eq!(gems(ultimate::WeaponClass::General, 11), None);
}

// ---- transy (`WORLDSERVER/ItemUpgrade.cpp`) ----

/// `:1446-1455`: the A scroll refuses `dwLimitLevel1 > 60`, the B scroll `< 61`; the level is a `DWORD`, so none at all
/// (`NULL_ID`) is a high one.
#[test]
fn which_transy_scroll_fits() {
    for (limit, a) in [
        (1, true),
        (59, true),
        (60, true),
        (61, false),
        (120, false),
        (NULL_ID, false),
    ] {
        let fits = |scroll| transy::scroll_fits(scroll, limit);
        assert_eq!(fits(II_CHR_SYS_SCR_ITEMTRANSY_A), a, "A at {limit}");
        assert_eq!(fits(II_CHR_SYS_SCR_ITEMTRANSY_B), !a, "B at {limit}");
        assert!(!fits(II_CHP_RED), "another item at {limit}");
    }
}

/// `RunItemTransy`, `:1495-1505`: another item, both armour for a sex, not the same one, and all the rest equal.
#[test]
fn what_a_transy_can_become() {
    use flyff_common::defs::define::{SEX_FEMALE, SEX_MALE, SEX_SEXLESS};
    let man = ItemProp {
        id: 1,
        item_kind1: 2,
        item_kind2: IK2_ARMOR,
        item_kind3: IK3_SUIT,
        item_job: 1,
        item_sex: SEX_MALE,
        handed: 1,
        parts: 3,
        item_lv: 40,
        ability_min: 10,
        ability_max: 12,
        attack_speed: 0.5,
        ..ItemProp::default()
    };
    let woman = ItemProp {
        id: 2,
        item_sex: SEX_FEMALE,
        ..man.clone()
    };
    assert!(transy::can_transy(&man, &woman) && transy::can_transy(&woman, &man));
    type Change = fn(&mut ItemProp);
    let changes: [(&str, Change); 13] = [
        ("the same item", |p| p.id = 1),
        ("the same sex", |p| p.item_sex = SEX_MALE),
        ("for no sex", |p| p.item_sex = SEX_SEXLESS),
        ("another kind 1", |p| p.item_kind1 = 9),
        ("another kind 3", |p| p.item_kind3 = 9),
        ("another job", |p| p.item_job = 9),
        ("other hands", |p| p.handed = 2),
        ("another part", |p| p.parts = 9),
        ("another level", |p| p.item_lv = 41),
        ("another minimum", |p| p.ability_min = 9),
        ("another maximum", |p| p.ability_max = 13),
        ("another speed", |p| p.attack_speed = 0.6),
        ("no armour", |p| p.item_kind2 = IK2_WEAPON_DIRECT),
    ];
    for (what, change) in changes {
        let mut to = woman.clone();
        change(&mut to);
        assert!(!transy::can_transy(&man, &to), "{what}");
    }
    // neither of them armour: everything is equal, and still no
    let [mut a, mut b] = [man, woman];
    (a.item_kind2, b.item_kind2) = (IK2_WEAPON_DIRECT, IK2_WEAPON_DIRECT);
    assert!(!transy::can_transy(&a, &b), "two weapons");
}
