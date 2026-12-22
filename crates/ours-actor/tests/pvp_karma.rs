//! PvP and karma (test coverage plan, item 14): pink, a player kill and its karma, what a chaotic player may not
//! do, a chaotic death, and propensity worked off by monster EXP. Every expectation is written from retail V15's
//! C++ (VS19 `Source`, quoted below) and `PKSetting.inc` read from the Resource by this test, never from upstream's
//! port (`flyff-game/src/combat/pvp/*`, `combat/death.rs`, `stats/progression.rs`).
//!
//! **The server:** VS19's `Server Files/Script/WorldServer.ini` lists the tokens `18`, `PK` and `PKCOST`
//! (`WorldServer.cpp:583-591`: `g_eLocal.SetState( EVE_18 / EVE_PK / EVE_PKCOST, 1 )`); upstream's defaults are
//! `events.pk = false`, `events.pk_cost = false` (B112). This test turns both on, named here as its one setting.
//!
//! Retail (`__S8_PK`, `__VER >= 8`):
//! - **A PK hit** (`GetHitType`, `_Common/MoverAttack.cpp:1817`): two players, neither flying, same PK/PvP region
//!   attribute and not `RA_SAFETY`, neither a Vagrant (`IsBaseJob`), with `EVE_PK` both above `LIMITE_LEVEL` ->
//!   `HITTYPE_PK`. Then (`MoverAttack.cpp:1696-1714`): not reflected, neither side chaotic, not the arena ->
//!   `if( pDefender->IsPKPink() ) SetPKPink( now + SEC(nReadyAttack) ) else SetPKPink( now + SEC(nGeneralAttack) )`
//!   and `AddPKPink( pAttacker, 1 )`. The window ends in `CUser::Process` (`User.cpp:547`: `if( IsPKPink() &&
//!   GetTickCount() > GetPKPink() ) { SetPKPink( 0 ); ... }`).
//! - **A kill** (`CMover::SubPK`, `_Common/Mover.cpp:5545`): `bAdd` when the killer is chaotic and the victim is not,
//!   or the killer is not chaotic and the victim is neither chaotic nor pink; then `TID_GAME_PK_DEFENDER` to the
//!   victim, `TID_GAME_PK_ATTACKER` to the killer, `SetPKValue( +1 )`, `SetPKPropensity( p + NextPKPropensity(
//!   value ) )` (`Mover.cpp:10420`: `60 * v * v`). Chaotic = `m_dwPKPropensity > 0` (`Mover.h:1229`).
//! - **A chaotic player's death:** `SubPK` (from `SubPVP`, `CAttackArbiter::OnDied`, `AttackArbiter.cpp:763`) first:
//!   with `EVE_PKCOST`, a chaotic victim below `AUTH_HELPER` drops `xRandom( nInvenDorpMin, nInvenDorpMax + 1 )` bag
//!   items (`DoDropItemRandom( TRUE )`, worn excluded) and `xRandom( nEquipDorpMin, nEquipDorpMax + 1 )` worn ones
//!   (`DoDropItemRandom( FALSE, .., TRUE )`), each round stopping at the first miss, by the penalty row of the
//!   propensity BEFORE the death's loss; then `AttackArbiter.cpp:799-808`: `SetPKPropensity( p - xRandom(
//!   nDiePropensityMin, nDiePropensityMax + 1 ) )`, 0 when that wrapped.
//! - **What a chaotic player may not do**, by `GetPropensityPenalty( propensity )` (`Project.h:1236`): `nShop`
//!   (`DPSrvr.cpp:2756`: the shop request is dropped), `nFly` (`MoverEquip.cpp:1546`: `TID_GAME_CHAOTIC_NOT_FLY`).
//!   Every row of VS19's `PKSetting.inc` has 0 in both.
//! - **Monster EXP works it off** (`CMover::AddExperience`, `_Common/MoverParam.cpp:1298-1320`): a chaotic player's
//!   first call for a monster adds the EXP to `m_dwPKExp`; every full `GetLevelExp( level )` (`PKSetting.inc`
//!   `LEVEL_EXP`) lowers the propensity by one, the rest stays in `m_dwPKExp`.
//!
//! Stand-ins, named: the preset `merc30field` (a Mercenary 30 in the Aibatt field with a Long Sword), `/ok`
//! (one-hit kills), `/PKParam <value> <propensity>` (retail's `TextCmd_PKParam`) to start at a stage, `/ci`.
//! `/PKParam` also stands in for the kill chain that would reach stage 3.
//!
//! The victim's EXP loss of a PK death (`m_bLastPK`) and the chaotic x0.9 are in `death_revival.rs`.
//!
//! Not covered (#99, "Later"): the arena, the bank and personal-shop refusals, guards, PK in a guild war; the PK hit
//! refusals (Vagrant, `LIMITE_LEVEL`, flying, the region); no karma for a pink victim, chaotic kills chaotic, reflect
//! and suicide, `SND_PC_CHAOS`, pink only extended, pink by helping; a chaotic death by a monster; the drop
//! exemptions (`AUTH_HELPER`, `EVE_PKCOST` off, `DoDropItemRandom`'s exclusions, the stop at the first miss) and that
//! the drop counts read the stage BEFORE the loss (one random sample against a range); propensity below the 300 loss;
//! kills beyond the first (`60 * v * v` at v = 1 only); a stage whose restriction columns are not 0 (none in VS19);
//! EXP that is not from a monster; the chaotic revival point.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^pvp_karma::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, items, presets, shop, stats, travel};

/// Ticks a second (`Actor::skip` takes ticks).
const TPS: u64 = 15;

/// The monster killed to earn EXP while chaotic: level 31, above the level-30 actor (no level-gap cut).
const EXP_MONSTER: &str = "MI_GIGGLEBOX1";

/// `PKSetting.inc` as the test reads it from the Resource.
struct PkSetting {
    general_attack: u64,
    ready_attack: u64,
    limit_level: u32,
    die_min: u32,
    die_max: u32,
    /// `ADDPENALTY step min max equipMin equipMax invenMin invenMax shop bank fly guard vendor`.
    penalties: Vec<[u32; 12]>,
    /// `ADDEXP level exp`.
    level_exp: Vec<(u32, u32)>,
}

impl PkSetting {
    fn read() -> PkSetting {
        let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
        let b = std::fs::read(std::path::Path::new(&dir).join("PKSetting.inc")).unwrap();
        let s = String::from_utf8_lossy(&b).into_owned();
        // the usage block at the top is one `/*/// ... ///*/` comment (its opening `/*/` holds a `*/` too)
        let body = &s[s.rfind("*/").unwrap() + 2..];
        let mut out = PkSetting {
            general_attack: 0,
            ready_attack: 0,
            limit_level: 0,
            die_min: 0,
            die_max: 0,
            penalties: Vec::new(),
            level_exp: Vec::new(),
        };
        for line in body.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let num = |i: usize| -> u32 { w[i].parse().unwrap() };
            match w.first().copied() {
                Some("GENERAL_ATTACK_TIME") => out.general_attack = u64::from(num(1)),
                Some("READY_ATTACK_TIME") => out.ready_attack = u64::from(num(1)),
                Some("LIMITE_LEVEL") => out.limit_level = num(1),
                Some("DIE_PROPENSITY_MIN") => out.die_min = num(1),
                Some("DIE_PROPENSITY_MAX") => out.die_max = num(1),
                Some("ADDPENALTY") => {
                    let mut r = [0_u32; 12];
                    for (i, v) in r.iter_mut().enumerate() {
                        *v = num(i + 1);
                    }
                    out.penalties.push(r);
                }
                Some("ADDEXP") => out.level_exp.push((num(1), num(2))),
                _ => {}
            }
        }
        assert!(out.general_attack > 0 && out.ready_attack > 0 && out.die_max > 0);
        assert_eq!(out.penalties.len(), 8, "eight penalty stages");
        out
    }

    /// `GetPropensityPenalty`: the first row holding the value, else step 8.
    fn row(&self, propensity: u32) -> [u32; 12] {
        *self
            .penalties
            .iter()
            .find(|r| r[1] <= propensity && propensity <= r[2])
            .or_else(|| self.penalties.iter().find(|r| r[0] == 8))
            .unwrap()
    }

    /// `GetLevelExp`: the row of `level`, else 4,400,000.
    fn level_exp(&self, level: u32) -> u32 {
        self.level_exp
            .iter()
            .find(|(l, _)| *l == level)
            .map_or(4_400_000, |(_, e)| *e)
    }
}

/// The test server with retail's `WorldServer.ini` PK tokens (B112).
fn start_retail() -> Option<ours_testkit::TestServer> {
    common::start_with(&[
        ("events.pk", toml::Value::Boolean(true)),
        ("events.pk_cost", toml::Value::Boolean(true)),
    ])
}

/// A Mercenary 30 in the Aibatt field.
fn fighter<'h>(server: &'h ours_testkit::TestServer, name: &str) -> Actor<'h> {
    let mut a = must(Actor::spawn(server, name));
    must(presets::apply(&mut a, "merc30field"));
    must(a.wait_ticks(2));
    a
}

/// Whether an event is about `of` as `a` sees it (self-only messages carry 0).
fn about(a: &Actor<'_>, e: &ours_actor::Event, of: u32) -> bool {
    e.obj_id == of || (of == a.obj_id && e.obj_id == 0)
}

/// The pink states (1 / 0) `a` was told about `of` since `mark`.
fn pinks(a: &Actor<'_>, of: u32, mark: usize) -> Vec<u32> {
    a.log[mark..]
        .iter()
        .filter(|e| about(a, e, of))
        .filter_map(|e| match &e.msg {
            Msg::PkRelation(pb::PkRelation {
                sub: Some(pb::pk_relation::Sub::Pink(p)),
            }) => Some(p.pink),
            _ => None,
        })
        .collect()
}

/// The tick of the last pink state `on` (1 / 0) `a` was told about `of` since `mark`.
fn pink_tick(a: &Actor<'_>, of: u32, mark: usize, on: u32) -> u64 {
    a.log[mark..]
        .iter()
        .rev()
        .filter(|e| about(a, e, of))
        .find(|e| {
            matches!(&e.msg, Msg::PkRelation(pb::PkRelation {
                sub: Some(pb::pk_relation::Sub::Pink(p)),
            }) if p.pink == on)
        })
        .unwrap_or_else(|| panic!("{}: no pink {on} about #{of}", a.name))
        .tick
}

/// `a`, pink since the hit logged after `mark`, stays pink for `secs` to the tick: retail ends the window at the first
/// `Process` with `GetTickCount() > GetPKPink()`. `secs` whole seconds are `secs * TPS` ticks exactly, so on that tick
/// the clock EQUALS the deadline (still pink), and the next one is past it.
fn pink_for(a: &mut Actor<'_>, mark: usize, secs: u64, what: &str) {
    let me = a.obj_id;
    let deadline = pink_tick(a, me, mark, 1) + secs * TPS;
    // a skip jumps and then runs one tick: stop on the deadline's own tick
    must(a.skip(deadline - a.now() - 1));
    assert_eq!(a.now(), deadline, "{what}: on the deadline's tick");
    assert_eq!(
        pinks(a, me, mark),
        vec![1],
        "{what}: still pink {secs} s after the hit"
    );
    must(a.tick());
    assert_eq!(
        pinks(a, me, mark),
        vec![1, 0],
        "{what}: white one tick past {secs} s"
    );
    assert_eq!(pink_tick(a, me, mark, 0), deadline + 1, "{what}: that tick");
}

/// The last propensity `a` was told about `of` since `mark`.
fn propensity(a: &Actor<'_>, of: u32, mark: usize) -> Option<u32> {
    a.log[mark..]
        .iter()
        .filter(|e| about(a, e, of))
        .filter_map(|e| match &e.msg {
            Msg::PkRelation(pb::PkRelation {
                sub: Some(pb::pk_relation::Sub::Propensity(p)),
            }) => Some(p.propensity),
            _ => None,
        })
        .last()
}

/// The defined texts `a` got since `mark`, as `(tid, args)`.
fn texts(a: &Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some((t.tid as u32, t.args.clone())),
            _ => None,
        })
        .collect()
}

/// One swing of `a` at `target`, settled on its `Damage` (a miss is a `Damage` of 0).
fn swing(a: &mut Actor<'_>, target: u32) {
    let me = a.obj_id;
    let mark = a.log.len();
    must(a.send(pb::client_envelope::Msg::MeleeAttackReq(
        pb::MeleeAttackReq {
            atk_msg: combat::ATK1,
            target,
            param2: 0,
            param3: 0,
        },
    )));
    let s = must(a.settle(mark, 60, None, |_, ev| {
        ev.iter()
            .any(|e| e.obj_id == target && matches!(&e.msg, Msg::Damage(d) if d.attacker == me))
            .then(|| "hit".to_owned())
    }));
    assert!(s.done(), "a swing at #{target} never landed");
}

/// Lets `ticks` pass and takes what both actors were sent.
fn wait(a: &mut Actor<'_>, b: &mut Actor<'_>, ticks: u32) {
    must(a.wait_ticks(ticks));
    must(b.drain());
}

/// Pink: a PK hit makes the attacker pink for `GENERAL_ATTACK_TIME`, a hit on a pink player for
/// `READY_ATTACK_TIME`; then a kill of a white player makes the killer chaotic with retail's numbers.
#[test]
fn pink_windows_and_a_pk_kill() {
    let Some(server) = start_retail() else { return };
    let pk = PkSetting::read();
    let mut a = fighter(&server, "PkAtt");
    let mut b = fighter(&server, "PkVic");
    assert!(stats::progress(&a).level > pk.limit_level);
    let (ia, ib) = (a.obj_id, b.obj_id);
    must(b.drain());
    let mut checks = 0_u32;

    // 1. A hits white B: A is pink for GENERAL_ATTACK_TIME
    let mark = a.log.len();
    swing(&mut a, ib);
    wait(&mut a, &mut b, 2);
    assert_eq!(pinks(&a, ia, mark), vec![1], "A pink after a PK hit");
    checks += 1;
    pink_for(&mut a, mark, pk.general_attack, "A, GENERAL_ATTACK_TIME");
    wait(&mut a, &mut b, 2);
    checks += 2;

    // 2. A hits B again (pink again); B hits pink A: B is pink for READY_ATTACK_TIME only
    swing(&mut a, ib);
    must(b.drain());
    let mark_b = b.log.len();
    swing(&mut b, ia);
    wait(&mut b, &mut a, 2);
    assert_eq!(
        pinks(&b, ib, mark_b),
        vec![1],
        "B pink after hitting a pink A"
    );
    assert!(pk.ready_attack < pk.general_attack, "two different windows");
    pink_for(&mut b, mark_b, pk.ready_attack, "B, READY_ATTACK_TIME");
    wait(&mut b, &mut a, 2);
    checks += 3;

    // 3. A kills white B: A chaotic, value 1, propensity 60 * 1 * 1; the two texts
    must(gm::line(&mut a, "/ok"));
    must(b.drain());
    let (ma, mb) = (a.log.len(), b.log.len());
    must(combat::kill(&mut a, ib));
    wait(&mut a, &mut b, 3);
    assert_eq!(stats::progress(&a).pk_value, 1, "A's PK value");
    assert_eq!(
        propensity(&a, ia, ma),
        Some(60),
        "A's propensity: NextPKPropensity(1)"
    );
    assert_eq!(
        propensity(&b, ia, mb),
        Some(60),
        "B was told A's propensity (near)"
    );
    let tid_att = must(a.define("TID_GAME_PK_ATTACKER"));
    let tid_def = must(a.define("TID_GAME_PK_DEFENDER"));
    assert!(
        texts(&a, ma)
            .iter()
            .any(|(t, args)| *t == tid_att && args.iter().any(|s| s.contains("PkVic"))),
        "A told TID_GAME_PK_ATTACKER with B's name: {:?}",
        texts(&a, ma)
    );
    assert!(
        texts(&b, mb)
            .iter()
            .any(|(t, args)| *t == tid_def && args.iter().any(|s| s.contains("PkAtt"))),
        "B told TID_GAME_PK_DEFENDER with A's name: {:?}",
        texts(&b, mb)
    );
    assert_eq!(stats::progress(&b).pk_value, 0, "the victim's PK value");
    checks += 5;
    eprintln!(
        "pink windows {} / {} s, PK kill: value 1, propensity 60",
        pk.general_attack, pk.ready_attack
    );
    assert_eq!(checks, 11, "checks made");
}

/// A chaotic player: refused at a shop and on a broomstick, propensity worked off by monster EXP, and its death
/// by a white player's hand: items dropped by its stage, propensity lost, the killer unchanged.
#[test]
fn a_chaotic_player() {
    let Some(server) = start_retail() else { return };
    let pk = PkSetting::read();
    let mut a = fighter(&server, "Chao");
    let mut b = fighter(&server, "White");
    let (ia, ib) = (a.obj_id, b.obj_id);
    let mut checks = 0_u32;

    // stage 3 of `PKSetting.inc` (6001-24000): equip 1-2, bag 4-8
    let start = 6200_u32;
    let row = pk.row(start);
    assert_eq!(row[0], 3, "6200 is stage 3");
    let mark = a.log.len();
    must(gm::line(&mut a, &format!("/PKParam 4 {start}")));
    must(a.wait_ticks(2));
    assert_eq!(propensity(&a, ia, mark), Some(start), "/PKParam set");

    // 1. no shop (every row's nShop is 0); a white player opens the same shop
    assert_eq!(row[7], 0, "stage 3 forbids shops");
    let data = a.host().data();
    let mut vendors: Vec<String> = data
        .npcs
        .by_key
        .iter()
        .filter(|(k, n)| {
            k.to_ascii_lowercase().starts_with("mafl_")
                && n.vendor
                    .tabs
                    .iter()
                    .any(|t| !t.shop_items.is_empty() || !t.stock.is_empty())
        })
        .map(|(k, _)| k.clone())
        .collect();
    vendors.sort();
    let key = vendors.first().expect("a Flaris vendor").clone();
    let npc = travel::npc_of(&must(travel::to_npc(&mut a, &key)));
    let mark = a.log.len();
    let refused = shop::open(&mut a, npc);
    assert!(refused.is_err(), "a chaotic player opened {key}");
    assert!(
        texts(&a, mark).is_empty(),
        "the refusal is silent: {:?}",
        texts(&a, mark)
    );
    must(travel::to_npc(&mut b, &key));
    must(shop::open(&mut b, npc));
    must(shop::close(&mut b));
    checks += 3;

    // 2. no broomstick (nFly 0): TID_GAME_CHAOTIC_NOT_FLY
    assert_eq!(row[9], 0, "stage 3 forbids flying");
    must(presets::apply(&mut a, "merc30field"));
    must(presets::apply(&mut b, "merc30field"));
    must(gm::line(&mut a, "/ci II_RID_RID_STI_MAGIC 1"));
    must(a.wait_ticks(2));
    let stick = must(items::find(&a, "II_RID_RID_STI_MAGIC", Some(false)));
    let no_fly = must(a.define("TID_GAME_CHAOTIC_NOT_FLY"));
    // a ride is used through its cast time (`IsItemRedyTime`), the equip rules run when the cast ends: send the
    // request and wait for its end (the text, or the ride worn)
    let mark = a.log.len();
    let me = a.obj_id;
    must(a.send(pb::client_envelope::Msg::DoEquipReq(pb::DoEquipReq {
        obj_id: stick.obj_id,
        part: -1,
    })));
    let s = must(a.settle(mark, 20 * TPS as u32, None, |_, ev| {
        ev.iter().find_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some(format!("tid {}", t.tid)),
            Msg::DoEquipNtf(d) if e.obj_id == me && d.equip => Some("worn".to_owned()),
            _ => None,
        })
    }));
    assert!(
        s.done(),
        "no answer to the broomstick: {:?}",
        a.texts_since(mark)
    );
    assert!(
        texts(&a, mark).iter().any(|(t, _)| *t == no_fly),
        "refused with TID_GAME_CHAOTIC_NOT_FLY: {:?} / {:?}",
        s.outcome,
        a.texts_since(mark)
    );
    assert!(
        !items::held(&a)
            .iter()
            .any(|h| h.obj_id == stick.obj_id && h.worn),
        "the broomstick is worn"
    );
    checks += 1;

    // 3. monster EXP lowers the propensity by EXP / LEVEL_EXP(level), the rest kept
    let level = stats::progress(&a).level;
    let per = pk.level_exp(level);
    let mut earned: i64 = 0;
    let mut expect = start;
    must(gm::line(&mut a, "/ok"));
    for _ in 0..3 {
        let before = stats::progress(&a);
        let mark = a.log.len();
        must(combat::hunt(&mut a, EXP_MONSTER, 1));
        must(a.wait_ticks(3));
        let after = stats::progress(&a);
        assert_eq!(after.level, before.level, "no level-up inside the check");
        earned += after.exp - before.exp;
        let lowered = u32::try_from(earned / i64::from(per)).unwrap();
        if lowered > 0 {
            expect -= lowered;
            earned %= i64::from(per);
            assert_eq!(
                propensity(&a, ia, mark),
                Some(expect),
                "propensity after {} EXP at LEVEL_EXP {per}",
                after.exp - before.exp
            );
        } else {
            assert_eq!(propensity(&a, ia, mark), None, "no change below LEVEL_EXP");
        }
        checks += 1;
    }
    assert!(expect < start, "the kills lowered the propensity at all");
    eprintln!("propensity {start} -> {expect} by monster EXP (LEVEL_EXP({level}) = {per})");

    // 4. B (white) kills chaotic A: A drops by its stage BEFORE the death's loss, then loses 300-500
    must(presets::apply(&mut a, "merc30field"));
    must(presets::apply(&mut b, "merc30field"));
    for _ in 0..10 {
        must(gm::line(&mut a, "/ci II_WEA_SWO_WOODEN 1"));
    }
    for item in [
        "II_ARM_M_VAG_SUIT01",
        "II_ARM_M_VAG_GAUNTLET01",
        "II_ARM_M_VAG_BOOTS01",
    ] {
        must(gm::line(&mut a, &format!("/ci {item} 1")));
        must(a.wait_ticks(2));
        let h = must(items::find(&a, item, Some(false)));
        must(items::equip(&mut a, h.obj_id));
    }
    must(a.wait_ticks(2));
    let held_before = items::held(&a);
    let worn_before = held_before.iter().filter(|h| h.worn).count();
    let bag_before = held_before.len() - worn_before;
    let row = pk.row(expect);
    let (equip_min, equip_max, inven_min, inven_max) = (row[3], row[4], row[5], row[6]);
    assert!(
        bag_before >= inven_max as usize && worn_before >= equip_max as usize,
        "enough to drop"
    );
    must(gm::line(&mut b, "/ok"));
    // A dies fighting back, mid-swing: retail's `DoEquip` / `IsUnEquipAble` have no attack gate (review of item 14)
    must(gm::line(&mut a, "/noonekill"));
    must(a.drain());
    let (ma, mb) = (a.log.len(), b.log.len());
    must(a.send(pb::client_envelope::Msg::MeleeAttackReq(
        pb::MeleeAttackReq {
            atk_msg: combat::ATK1,
            target: ib,
            param2: 0,
            param3: 0,
        },
    )));
    must(combat::kill(&mut b, ia));
    wait(&mut b, &mut a, 5);
    let after = items::held(&a);
    let gone: Vec<_> = held_before
        .iter()
        .filter(|h| !after.iter().any(|x| x.obj_id == h.obj_id))
        .collect();
    let gone_worn = gone.iter().filter(|h| h.worn).count() as u32;
    let gone_bag = gone.len() as u32 - gone_worn;
    eprintln!(
        "chaotic death at {expect} (stage {}): {gone_bag} bag + {gone_worn} worn dropped",
        row[0]
    );
    assert!(
        (inven_min..=inven_max).contains(&gone_bag),
        "bag drops {gone_bag}, stage {} says {inven_min}-{inven_max}",
        row[0]
    );
    assert!(
        (equip_min..=equip_max).contains(&gone_worn),
        "worn drops {gone_worn}, stage {} says {equip_min}-{equip_max}",
        row[0]
    );
    let left = propensity(&a, ia, ma).expect("A told its new propensity");
    assert!(
        (expect - pk.die_max..=expect - pk.die_min).contains(&left),
        "propensity {expect} -> {left}, DIE_PROPENSITY {}-{}",
        pk.die_min,
        pk.die_max
    );
    // the killer of a chaotic player: no PK value, no pink (`bAdd` false, no pink on a chaotic defender)
    assert_eq!(stats::progress(&b).pk_value, 0, "B's PK value");
    assert!(
        pinks(&b, ib, mb).is_empty(),
        "B pink for hitting a chaotic player"
    );
    checks += 5;
    assert_eq!(checks, 12, "checks made");
}
