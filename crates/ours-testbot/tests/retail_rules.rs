//! Retail V15 rules on the VS19 Resource (`Documents\Flyff\notes\vs19-port-plan.md`, step 2.0): rules VS22's C++
//! changed without a switch and upstream ported, set back to retail's (VS19's C++). Each check plays the rule
//! through the real server with a bot where it can.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use flyff_proto::pb;
use ours_testbot::{Bot, post_json};
use ours_testkit::{TestServer, TestServerOptions, resource_vs19_from_env};
use serde_json::json;
use std::path::PathBuf;

const MI_AIBATT1: u32 = 20;
/// `OBJMSG_ATK1`.
const ATK1: u32 = 29;
const AF_MISS: u32 = 0x2;
const AF_CRITICAL: u32 = 0xC0;
/// `AF_BLOCKING` (`ActionMover.h`): a monster's block, 5 % of hits (`GetBlockFactor`, `xRandom(100) >= 95`),
/// damage x 0.1, so 0 for a bare hand's 2..3.
const AF_BLOCKING: u32 = 0x1000;

fn vs19() -> Option<PathBuf> {
    let r = resource_vs19_from_env();
    if r.is_none() {
        eprintln!("skipped: set FLYFF_RESOURCE_VS19 to the VS19 Resource folder to run this test");
    }
    r
}

fn start(resource: PathBuf) -> TestServer {
    TestServer::start(TestServerOptions {
        resource: Some(resource),
        ..Default::default()
    })
    .unwrap()
}

/// Runs a GM line as `character` through the admin console (loopback acts as the owner).
fn gm(server: &TestServer, character: &str, line: &str) {
    let addr = server.addr();
    let body = json!({"line": line, "as": character});
    let (status, v) = server.stepping(600, || {
        post_json(addr, "/admin/api/console", &body).unwrap()
    });
    assert_eq!(status, 200, "{line}: {v}");
    assert_eq!(v["result"], "ok", "{line}: {v}");
}

/// A fresh level-1 Vagrant in the world.
fn vagrant(server: &TestServer, account: &str, name: &str) -> Bot {
    let mut bot = Bot::connect(server, account).unwrap();
    let slot = bot.create_character(server, 0, name).unwrap();
    bot.enter_world(server, &slot).unwrap();
    bot
}

/// The object ids of the Aibatts the bot has seen spawn.
fn aibatts(bot: &Bot) -> Vec<u32> {
    bot.received
        .iter()
        .filter_map(|m| match &m.msg {
            Some(pb::server_msg::Msg::SpawnNpc(s))
                if s.obj.as_ref().is_some_and(|o| o.index == MI_AIBATT1) =>
            {
                Some(m.obj_id)
            }
            _ => None,
        })
        .collect()
}

/// The damage of every plain hit (no miss, no critical, no block) `attacker` dealt, in order.
fn plain_hits(bot: &Bot, attacker: u32) -> Vec<u32> {
    bot.received
        .iter()
        .filter_map(|m| match &m.msg {
            Some(pb::server_msg::Msg::Damage(d))
                if d.attacker == attacker
                    && d.atk_flags & (AF_MISS | AF_CRITICAL | AF_BLOCKING) == 0 =>
            {
                Some(d.damage)
            }
            _ => None,
        })
        .collect()
}

/// B86: a level-1 Vagrant's bare hand (`II_WEA_HAN_HAND`, `WT_MELEE_STAFF`, ability 1..2) on retail's formula
/// `(STR-10) * 0.8 + L * 1.1` = 5 (VS22's `(INT-12) * 0.8 + L * 1.2` = 3), so ATK 7..9 instead of 5..7. The bot hits
/// Aibatts until it has `PLAIN_HITS` plain hits (no miss, no critical, no block) and checks their range: 2..3 on
/// retail, 1 on VS22's. Retail's ATK is `xRandom(min, max)` = `[min, max)` (`xUtil.cpp`), two values, so 2 and 3
/// each come half the time: one of them missing from `PLAIN_HITS` = 24 hits is `2 * 0.5^24` = 1.2e-7. A swing is
/// plain at 96 % hit x 99 % no critical (`DEX / 10` = 1 %) x 95 % no block = 90 %: fewer than 24 in the at most
/// 120 swings (10 Aibatts x 12) is far below 1e-6.
#[test]
fn level1_vagrant_bare_hand_on_aibatt() {
    let Some(res) = vs19() else { return };
    let server = start(res);
    let mut bot = vagrant(&server, "retailatk", "RetailAtk");
    let me = bot.spawn_self.as_ref().unwrap().0;
    // a new Vagrant starts with a sword in the right hand (slot 168 + PARTS_RWEAPON): take it off
    let inv = bot.spawn_self.as_ref().unwrap().1.self_.as_ref().unwrap();
    let inv = inv.inventory.as_ref().unwrap();
    let weapon = inv
        .items
        .iter()
        .find(|it| {
            inv.obj_index
                .get(it.obj_id as usize)
                .is_some_and(|&slot| slot == 168 + 10)
        })
        .expect("a starting weapon")
        .obj_id;
    bot.send(pb::client_envelope::Msg::DoEquipReq(pb::DoEquipReq {
        obj_id: weapon,
        // a worn item is named with its own part
        part: 10,
    }))
    .unwrap();
    bot.wait_until(&server, 60, "the weapon taken off", |b| {
        b.received.iter().any(|m| {
            matches!(&m.msg, Some(pb::server_msg::Msg::DoEquipNtf(n)) if n.obj_id == weapon && !n.equip)
        })
    })
    .unwrap();
    gm(&server, "RetailAtk", "/cn MI_AIBATT1 10 0");
    bot.wait_until(&server, 60, "Aibatts", |b| aibatts(b).len() >= 10)
        .unwrap();
    let targets = aibatts(&bot);
    let mut swings = 0;
    'outer: for &target in &targets {
        // one Aibatt at a time until it dies (the killing blow sends no Damage) or 12 swings
        for _ in 0..12 {
            if plain_hits(&bot, me).len() >= PLAIN_HITS {
                break 'outer;
            }
            let before = bot.received.len();
            bot.send(pb::client_envelope::Msg::MeleeAttackReq(
                pb::MeleeAttackReq {
                    atk_msg: ATK1,
                    target,
                    param2: 0,
                    param3: 0,
                },
            ))
            .unwrap();
            swings += 1;
            // a swing is answered by a Damage (hit or miss), or the target dies
            let dead = std::cell::Cell::new(false);
            let r = bot.wait_until(&server, 90, "the swing's result", |b| {
                b.received[before..].iter().any(|m| match &m.msg {
                    Some(pb::server_msg::Msg::Damage(d)) => d.attacker == me,
                    Some(pb::server_msg::Msg::MoverDeath(_)) if m.obj_id == target => {
                        dead.set(true);
                        true
                    }
                    _ => false,
                })
            });
            if r.is_err() || dead.get() {
                continue 'outer;
            }
        }
    }
    let hits = plain_hits(&bot, me);
    eprintln!("{swings} swings, plain hits: {hits:?}");
    assert!(hits.len() >= PLAIN_HITS, "too few plain hits: {hits:?}");
    let max = *hits.iter().max().unwrap();
    let min = *hits.iter().min().unwrap();
    assert_eq!((min, max), (EXPECTED_MIN, EXPECTED_MAX), "hits {hits:?}");
}

/// Measured on retail's formula (fixed seed): 2..3 over 20 plain hits after Aibatt's defense. VS22's formula gives
/// 1 on every hit (2026-12-16, the fix broken on purpose). With the starting sword both formulas give the same ATK
/// at level 1 (`(15-12) * 4.5 + 1.1` vs `+ 1.2`, both 14), so the test takes it off.
const EXPECTED_MIN: u32 = 2;
const EXPECTED_MAX: u32 = 3;
/// Plain hits before judging the range (`level1_vagrant_bare_hand_on_aibatt`): both values seen but at 1.2e-7.
const PLAIN_HITS: usize = 24;

/// A player in the world rebuilt by GM as a level-20 Mercenary (Vagrants cannot duel); returns the bot and its
/// player id.
fn mercenary(server: &TestServer, account: &str, name: &str) -> (Bot, u32) {
    let mut bot = Bot::connect(server, account).unwrap();
    let slot = bot.create_character(server, 0, name).unwrap();
    bot.enter_world(server, &slot).unwrap();
    gm(server, name, "/lv mercenary 20");
    (bot, slot.id_player)
}

fn duel_start_flags(bot: &Bot) -> Vec<i32> {
    bot.received
        .iter()
        .filter_map(|m| match &m.msg {
            Some(pb::server_msg::Msg::DuelStart(d)) => Some(d.flag),
            _ => None,
        })
        .collect()
}

fn died(bot: &Bot, who: u32) -> bool {
    bot.received
        .iter()
        .any(|m| m.obj_id == who && matches!(m.msg, Some(pb::server_msg::Msg::MoverDeath(_))))
}

/// B87 duels: a solo duel fought to the end never kills (VS19 `OnDied` -> `OnDiedPVP`, `DoPVPEnd` + `EndPVP`): no
/// `MoverDeath`, the loser keeps HP above 0, the winner gets the win window (`DuelStart` 3), the loser the lose
/// window (4), and both duels are over. VS22 (and upstream before the fix) ran a real death.
#[test]
fn lost_solo_duel_never_kills() {
    let Some(res) = vs19() else { return };
    let server = start(res);
    let (mut a, a_player) = mercenary(&server, "duela", "DuelA");
    let (mut b, b_player) = mercenary(&server, "duelb", "DuelB");
    let (a_obj, b_obj) = (
        a.spawn_self.as_ref().unwrap().0,
        b.spawn_self.as_ref().unwrap().0,
    );
    // B challenges A, A accepts; the countdown ends with DuelStart 1 (the fight begins)
    b.send(pb::client_envelope::Msg::DuelRequestReq(
        pb::DuelRequestReq {
            src: b_player,
            dst: a_player,
        },
    ))
    .unwrap();
    a.wait_until(&server, 60, "the duel request", |x| {
        x.received
            .iter()
            .any(|m| matches!(m.msg, Some(pb::server_msg::Msg::DuelRequestNtf(_))))
    })
    .unwrap();
    a.send(pb::client_envelope::Msg::DuelYes(pb::DuelYes {
        src: b_player,
    }))
    .unwrap();
    a.wait_until(&server, 200, "the duel's start", |x| {
        duel_start_flags(x).contains(&1)
    })
    .unwrap();
    // A hits B until the duel ends (or B dies, the bug)
    let mut swings = 0;
    while swings < 800 {
        b.poll().unwrap();
        if duel_start_flags(&a).contains(&3) || died(&a, b_obj) || died(&b, b_obj) {
            break;
        }
        let before = a.received.len();
        a.send(pb::client_envelope::Msg::MeleeAttackReq(
            pb::MeleeAttackReq {
                atk_msg: ATK1,
                target: b_obj,
                param2: 0,
                param3: 0,
            },
        ))
        .unwrap();
        swings += 1;
        let _ = a.wait_until(&server, 60, "the swing's result", |x| {
            x.received[before..].iter().any(|m| match &m.msg {
                Some(pb::server_msg::Msg::Damage(d)) => d.attacker == a_obj,
                Some(pb::server_msg::Msg::DuelStart(d)) => d.flag == 3,
                Some(pb::server_msg::Msg::MoverDeath(_)) => m.obj_id == b_obj,
                _ => false,
            })
        });
    }
    // let the end settle, then read both sides
    a.wait_until(&server, 30, "settle", |_| false).ok();
    b.poll().unwrap();
    eprintln!(
        "{swings} swings; A flags {:?}, B flags {:?}",
        duel_start_flags(&a),
        duel_start_flags(&b)
    );
    assert!(
        !died(&a, b_obj) && !died(&b, b_obj),
        "the loser died (VS22's rule)"
    );
    assert!(
        duel_start_flags(&a).contains(&3),
        "no win window for A after {swings} swings"
    );
    assert!(duel_start_flags(&b).contains(&4), "no lose window for B");
    let last_hp = b
        .received
        .iter()
        .rev()
        .find_map(|m| match &m.msg {
            Some(pb::server_msg::Msg::Damage(d)) if m.obj_id == b_obj => Some(d.hp_after),
            _ => None,
        })
        .unwrap();
    assert!(last_hp > 0, "B's HP after the last hit it saw: {last_hp}");
    // both duels are over: another hit on B is no longer a duel hit and must not land as one
    let duel_of = |bot: &Bot, who: u32| {
        bot.received.iter().rev().find_map(|m| match &m.msg {
            Some(pb::server_msg::Msg::SetDuel(s)) if s.mover_obj_id == who => Some(s.duel),
            _ => None,
        })
    };
    assert_eq!(duel_of(&a, a_obj), Some(0), "A's duel not cleared");
    assert_eq!(duel_of(&b, b_obj), Some(0), "B's duel not cleared");
}

/// The hit rate of `GenRandomOptItem` for a level-`level` monster of rank `class` over `n` rolls, and the rate the
/// data predicts: the average over the eligible entries of `p / 3e9` (retail data) or `(p + 1) / 100` (VS22's
/// percent data; `<=`), times 5 for a midboss on retail data.
fn random_opt_rates(data: &flyff_data::GameData, level: i32, class: u32, n: u32) -> (f64, f64) {
    use flyff_common::rng::Pcg32Rng;
    use flyff_game::item::drop::RandomOptItemGen;
    let generator = RandomOptItemGen::from_tables(&data.item_etc);
    let hand = data
        .item(flyff_common::defs::item::II_WEA_HAN_HAND)
        .unwrap();
    let mut rng = Pcg32Rng::new(7, 7);
    let hits = (0..n)
        .filter(|_| generator.gen_random_opt_item(level, 1.0, hand, class, &mut rng) != 0)
        .count();
    // the generator reads the index at `level` (KEEP-QUIRK), i.e. `index_for_level(level + 1)`
    let last = generator.index_for_level(level + 1).unwrap();
    let eligible = &generator.items()[..=usize::try_from(last).unwrap()];
    let retail = generator.items().iter().any(|it| it.prob > 100);
    let midboss = class == flyff_common::defs::attribute::RANK_MIDBOSS;
    let expected = eligible
        .iter()
        .map(|it| {
            if retail {
                (f64::from(it.prob) / 3e9 * if midboss { 5.0 } else { 1.0 }).min(1.0)
            } else {
                ((f64::from(it.prob) + 1.0) / 100.0).min(1.0)
            }
        })
        .sum::<f64>()
        / eligible.len() as f64;
    (hits as f64 / f64::from(n), expected)
}

/// B87 random-stat drops: on VS19 retail's roll (`xRandom(3000000000) < p`, a midboss's roll / 5): about 3 % for
/// retail's level-10..60 entries (VS22's roll on this data hit every time: `xRandom(100) <= 90000000`). VS22's
/// percent data keeps VS22's roll (about 11 %).
#[test]
fn random_stat_drop_odds_follow_the_data() {
    let Some((vs19, vs22)) = (|| Some((vs19()?, ours_testkit::resource_from_env()?)))() else {
        eprintln!("skipped: needs FLYFF_RESOURCE_VS19 and FLYFF_RESOURCE");
        return;
    };
    use flyff_common::defs::attribute::{RANK_LOW, RANK_MIDBOSS};
    let n = 200_000;
    for (name, res, classes) in [
        ("VS19", vs19, &[RANK_LOW, RANK_MIDBOSS][..]),
        ("VS22", vs22, &[RANK_LOW, RANK_MIDBOSS][..]),
    ] {
        let server = start(res);
        let data = server.handle().data();
        for &class in classes {
            let (got, want) = random_opt_rates(&data, 60, class, n);
            eprintln!("{name} class {class}: {got:.4} (data predicts {want:.4})");
            assert!(
                (got - want).abs() <= want * 0.1 + 0.002,
                "{name} class {class}: rate {got:.4}, data predicts {want:.4}"
            );
            assert!(
                got < 0.5,
                "{name} class {class}: almost every drop rolls a stat ({got:.4})"
            );
        }
    }
}

/// `MI_AIBATT4`, the giant Aibatt: `RANK_BOSS` in VS19's `propMover.txt`.
const MI_AIBATT4: &str = "MI_AIBATT4";
/// `AF_FLYING`: the hit knocked the victim up.
const AF_FLYING: u32 = 0x1000_0000;

/// B87 boss knockback: retail's `CanFlyByAttack` refuses only `SUPER`, `MATERIAL` and `MIDBOSS`, so a critical can
/// knock a `RANK_BOSS` up (VS22 added `BOSS` to the list). A level-20 Mercenary with DEX 400 hits giant Aibatts
/// until one hit comes back with `AF_FLYING`.
///
/// Retail's odds for this attacker (VS19 `MoverAttack.cpp`), which size the bounds below:
/// - hit: `GetAttackResult`, player vs monster, `HR = DEX` = 400 against the giant Aibatt's `dwER` 9 and level 5
///   (`propMover.txt`): `(400 * 1.6 / 409) * 1.5 * (20 * 1.2 / 25) * 100` = 225, capped at 96 %;
/// - critical: `IsCriticalAttack` (one roll per generic hit, in `GetHitPower`): `xRandom(100) < GetCriticalProb()`,
///   `DEX / 10 * fCritical` = 40 * 1.0 (`propJob.inc`, `JOB_MERCENARY`) = 40 %; so 38.4 % of swings;
/// - knock-up: `GetHitPower` under `__FLYBYATTACK0608` (V15): a critical flies at `xRandom(100) < 15` when the
///   victim `CanFlyByAttack()` (not while already flying: the loop stops at the first knock-up, so every critical
///   before it was on a grounded boss).
///
/// Bounds (each chance failure under 1e-6): no knock-up in `KNOCKUP_CRITS` criticals is `0.85^200` = 7.7e-15 on
/// retail's 15 %, and still 5e-7 at 7 %: upstream measured lower than retail here (2026-12-18, fixed seed, 399
/// swings: 167 criticals = 41.9 %, 12 knock-ups = 7.2 % of them; 9 % of the criticals at least 10 swings after a
/// knock-up; 5 runs' first knock-up after 13, 4, 3, 45, 14 criticals), filed as a lead, not settled. VS22's rule never
/// knocks a boss up: the test fails there. Fewer than `KNOCKUP_CRITS` criticals in `MAX_SWINGS` swings is
/// `P(Binomial(800, 0.384) < 200)` = 3.6e-16, so hitting `MAX_SWINGS` means the critical chance changed.
/// Not covered: the knock-up odds themselves (one knock-up is the claim), `MIDBOSS` / `SUPER` refusing.
#[test]
fn bosses_can_be_knocked_back() {
    let Some(res) = vs19() else { return };
    let server = start(res);
    let (mut bot, _) = mercenary(&server, "knockback", "Knockback");
    let me = bot.spawn_self.as_ref().unwrap().0;
    gm(&server, "Knockback", "/stat dex 400");
    gm(&server, "Knockback", "/ud");
    gm(&server, "Knockback", &format!("/cn {MI_AIBATT4} 3 0"));
    let bosses = |b: &Bot| -> Vec<u32> {
        b.received
            .iter()
            .filter_map(|m| match &m.msg {
                Some(pb::server_msg::Msg::SpawnNpc(s))
                    if s.obj.as_ref().is_some_and(|o| o.index == 23) =>
                {
                    Some(m.obj_id)
                }
                _ => None,
            })
            .collect()
    };
    bot.wait_until(&server, 60, "giant Aibatts", |b| bosses(b).len() >= 3)
        .unwrap();
    let flying = |b: &Bot| {
        b.received
            .iter()
            .filter(|m| {
                matches!(&m.msg, Some(pb::server_msg::Msg::Damage(d))
                    if d.attacker == me && d.atk_flags & AF_FLYING != 0)
            })
            .count()
    };
    let crits = |b: &Bot| {
        b.received
            .iter()
            .filter(|m| {
                matches!(&m.msg, Some(pb::server_msg::Msg::Damage(d))
                    if d.attacker == me && d.atk_flags & AF_CRITICAL != 0)
            })
            .count()
    };
    // bosses left behind: killed (the killing blow sends no Damage) or a swing that got no answer
    let mut done = std::collections::HashSet::new();
    let (mut swings, mut hits) = (0, 0);
    while flying(&bot) == 0 && crits(&bot) < KNOCKUP_CRITS {
        assert!(
            swings < MAX_SWINGS,
            "only {} criticals in {swings} swings ({hits} answered): retail's chance is 38.4 % a swing, \
             fewer than {KNOCKUP_CRITS} in {MAX_SWINGS} is 4e-16",
            crits(&bot)
        );
        let Some(target) = bosses(&bot).into_iter().find(|t| !done.contains(t)) else {
            // all spawned bosses are done: spawn more (bounded by `MAX_SWINGS` above)
            let seen = bosses(&bot).len();
            gm(&server, "Knockback", &format!("/cn {MI_AIBATT4} 3 0"));
            bot.wait_until(&server, 60, "more giant Aibatts", |b| {
                bosses(b).len() >= seen + 3
            })
            .unwrap();
            continue;
        };
        let before = bot.received.len();
        bot.send(pb::client_envelope::Msg::MeleeAttackReq(
            pb::MeleeAttackReq {
                atk_msg: ATK1,
                target,
                param2: 0,
                param3: 0,
            },
        ))
        .unwrap();
        swings += 1;
        let dead = std::cell::Cell::new(false);
        let r = bot.wait_until(&server, 90, "the swing's result", |b| {
            b.received[before..].iter().any(|m| match &m.msg {
                Some(pb::server_msg::Msg::Damage(d)) => d.attacker == me,
                Some(pb::server_msg::Msg::MoverDeath(_)) if m.obj_id == target => {
                    dead.set(true);
                    true
                }
                _ => false,
            })
        });
        if r.is_ok() && !dead.get() {
            hits += 1;
        }
        if r.is_err() || dead.get() {
            done.insert(target);
        }
    }
    let crits = crits(&bot);
    eprintln!(
        "{swings} swings, {hits} answered, {crits} criticals, {} knock-ups, {} bosses done",
        flying(&bot),
        done.len()
    );
    assert!(
        flying(&bot) >= 1,
        "no knock-up in {crits} criticals on a RANK_BOSS (retail: 15 % each, none in {KNOCKUP_CRITS} is 8e-15)"
    );
}

/// Criticals after which "no knock-up" fails: `0.85^200` = 7.7e-15 on retail's 15 %, 5e-7 at the 7 % measured
/// upstream (`bosses_can_be_knocked_back`).
const KNOCKUP_CRITS: usize = 200;
/// Swings after which "too few criticals" fails: `P(Binomial(800, 0.384) < 200)` = 3.6e-16 on retail's 38.4 %.
const MAX_SWINGS: u32 = 800;

/// B87 `InitLevel` (GM `/level`, job changes, fast job change): retail's master-skill bands 60..=71 -> 1, 72..=83
/// -> 2, 84..=95 -> 3, 96..=107 -> 4, 108..=119 -> 5, else 1 (VS22: overlapping bands, 72 / 84 / 96 / 108 one tier
/// lower), and no +12 stat points past level 120 (VS22 added them). Run on VS19's own data.
#[test]
fn init_level_master_tiers_and_gp() {
    let Some(res) = vs19() else { return };
    use flyff_common::defs::job::{JOB_BLADE_HERO, JOB_BLADE_MASTER, JTYPE_MASTER};
    use flyff_rules::jobs::{SkillSource, init_level_plan};
    let server = start(res);
    let data = server.handle().data();
    let rules = flyff_rules::RulesData::from_game_data(&data);
    let src = SkillSource {
        skills: &data.skills,
        job_skills: &data.job_skills,
    };
    let master_levels = |level: i32| -> Vec<u32> {
        init_level_plan(&rules, &src, JOB_BLADE_MASTER as i32, level, false)
            .skills
            .iter()
            .filter(|s| {
                src.skills
                    .get(s.skill_id)
                    .is_some_and(|p| p.item_kind1 == JTYPE_MASTER)
            })
            .map(|s| s.level)
            .collect()
    };
    for (level, tier) in [
        (60, 1),
        (71, 1),
        (72, 2),
        (83, 2),
        (84, 3),
        (96, 4),
        (108, 5),
        (119, 5),
        (120, 1),
    ] {
        let got = master_levels(level);
        assert!(!got.is_empty(), "no master skills at level {level}");
        assert!(
            got.iter().all(|&l| l == tier),
            "Blade Master level {level}: master skills at {got:?}, retail gives {tier}"
        );
    }
    // a hero from 120 to 125: each level adds its lp_point and 1 (above 59, master / hero tier), nothing more
    let gp =
        |level: i32| init_level_plan(&rules, &src, JOB_BLADE_HERO as i32, level, false).stat_points;
    let want: i32 = (121..=125)
        .map(|l| rules.exp_row(l).map_or(0, |r| r.lp_point as i32) + 1)
        .sum();
    assert_eq!(gp(125) - gp(120), want, "stat points from 120 to 125");
}

/// B87 (second pass): retail ties only Asmodeus to the knuckle (VS19 `CBuffSkill::IsInvalid`,
/// `CSkillInfluence::Process`); VS22 also ended Baraqijalesna when the Billposter took the knuckle off. A pure rule:
/// no data needed.
#[test]
fn baraqijalesna_stays_without_a_knuckle() {
    use flyff_common::defs::attribute::{WT_MELEE_KNUCKLE, WT_MELEE_SWD};
    use flyff_common::defs::skill::{SI_BIL_PST_ASMODEUS, SI_BIL_PST_BARAQIJALESNA};
    use flyff_rules::buff::{HandView, skill_buff_invalid};
    let with = |weapon_type| HandView {
        weapon_type,
        ..HandView::BARE
    };
    for hand in [HandView::BARE, with(WT_MELEE_SWD)] {
        assert!(
            !skill_buff_invalid(SI_BIL_PST_BARAQIJALESNA, &hand, false),
            "Baraqijalesna ends without a knuckle (VS22's rule)"
        );
        assert!(skill_buff_invalid(SI_BIL_PST_ASMODEUS, &hand, false));
    }
    let knuckle = with(WT_MELEE_KNUCKLE);
    assert!(!skill_buff_invalid(
        SI_BIL_PST_BARAQIJALESNA,
        &knuckle,
        false
    ));
    assert!(!skill_buff_invalid(SI_BIL_PST_ASMODEUS, &knuckle, false));
}

/// The texts of every `DialogOps` the bot received, in order (`Say` pages and key words).
fn dialog_texts(bot: &Bot) -> Vec<String> {
    let mut out = Vec::new();
    for m in &bot.received {
        if let Some(pb::server_msg::Msg::DialogOps(d)) = &m.msg {
            for op in &d.ops {
                match &op.op {
                    Some(pb::dialog_op::Op::Say(t)) => out.push(t.text.clone()),
                    Some(pb::dialog_op::Op::AddKey(k)) | Some(pb::dialog_op::Op::AddAnswer(k)) => {
                        out.push(format!("[{}]", k.word));
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// What Helena says at `#init` to a fresh level-20 Mercenary with 3,000,000 penya, no party, no guild quest.
fn helena_init(res: PathBuf, account: &str, name: &str) -> Vec<String> {
    // the NPC dialogs of the repo (`content/npc`), as the real homes have them (`paths.npc_scripts_dir`)
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let server = TestServer::start(
        TestServerOptions {
            resource: Some(res),
            ..Default::default()
        }
        .with("paths.npc_scripts_dir", npc),
    )
    .unwrap();
    let (mut bot, _) = mercenary(&server, account, name);
    gm(&server, name, "/gg 3000000");
    let addr = server.addr();
    let (status, found) = server.stepping(600, || {
        ours_testbot::get_json(addr, "/admin/api/world/find?q=MaSa_Helena").unwrap()
    });
    assert_eq!(status, 200, "{found}");
    let pos = found["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|h| Some((h.get("x")?.as_f64()?, h.get("z")?.as_f64()?)))
        .unwrap_or_else(|| panic!("Helena not found: {found}"));
    gm(&server, name, &format!("/teleport 1 {} {}", pos.0, pos.1));
    let helena = |b: &Bot| {
        b.received.iter().find_map(|m| match &m.msg {
            Some(pb::server_msg::Msg::SpawnNpc(s))
                if s.npc
                    .as_ref()
                    .is_some_and(|n| n.character_key.eq_ignore_ascii_case("MaSa_Helena")) =>
            {
                Some(m.obj_id)
            }
            _ => None,
        })
    };
    bot.wait_until(&server, 150, "Helena in view", |b| helena(b).is_some())
        .unwrap();
    let npc = helena(&bot).unwrap();
    // stand where she stands, height included (the menu range is 3D and she may be on a floor above the ground)
    let at = bot
        .received
        .iter()
        .find_map(|m| match &m.msg {
            Some(pb::server_msg::Msg::SpawnNpc(s)) if m.obj_id == npc => s.obj.as_ref()?.pos,
            _ => None,
        })
        .unwrap();
    gm(&server, name, &format!("/goto {} {} {}", at.x, at.y, at.z));
    bot.wait_until(&server, 30, "settle", |_| false).ok();
    let before = bot.received.len();
    bot.send(pb::client_envelope::Msg::ScriptDlg(pb::ScriptDlg {
        npc_obj_id: npc,
        key: String::new(),
        param: 0,
        quest_id: 0,
    }))
    .unwrap();
    bot.wait_until(&server, 60, "Helena's answer", |b| {
        b.received[before..]
            .iter()
            .any(|m| matches!(m.msg, Some(pb::server_msg::Msg::DialogOps(_))))
    })
    .unwrap_or_else(|e| {
        let names: Vec<String> = bot
            .received_names()
            .into_iter()
            .filter(|n| n != "DelObj" && n != "MoverKeyframe")
            .collect();
        panic!(
            "{e:?}; last messages: {:?}",
            &names[names.len().saturating_sub(40)..]
        )
    });
    dialog_texts(&bot)
}

/// Step 2.1: guild creation needs `QUEST_CREGUILD` as in retail when the data has it (VS19), whatever
/// `guild.create_requires_quest` says (it only matters for data without quests: VS22 keeps upstream's shim). With
/// 3,000,000 penya and no party the shim answers "not the party leader" (the quest counts as done); with the quest
/// required Helena launches her quest instead.
#[test]
fn guild_creation_needs_its_quest_on_retail_data() {
    let Some((vs19, vs22)) = (|| Some((vs19()?, ours_testkit::resource_from_env()?)))() else {
        eprintln!("skipped: needs FLYFF_RESOURCE_VS19 and FLYFF_RESOURCE");
        return;
    };
    let leader = |t: &[String]| t.iter().any(|s| s.contains("party leader"));
    let on19 = helena_init(vs19, "guild19", "GuildNineteen");
    eprintln!("VS19: {on19:?}");
    assert!(
        !leader(&on19),
        "VS19: the guild quest was skipped (shim): {on19:?}"
    );
    let on22 = helena_init(vs22, "guild22", "GuildTwentyTwo");
    eprintln!("VS22: {on22:?}");
    assert!(leader(&on22), "VS22: upstream's shim changed: {on22:?}");
}
