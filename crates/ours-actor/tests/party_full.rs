//! A party in full (test coverage plan, item 12): the EXP split modes and the level-gap rules, party levels and
//! points, party skills, the item share modes. Each expectation is written from retail V15's C++ (VS19 `Source`,
//! quoted below), never from upstream's port (`flyff-rules/src/exp_share.rs`, `social/party/*`).
//!
//! **The kill EXP of a party** (`_Common/Mover.cpp`):
//! - `SubExperience` (5992): `fExpValue = nExpValue * m_fExp_Rate` (1.0);
//! - `AddExperienceKillMember` (6085): the hits of every party member on the monster are summed into one share,
//!   `fExpValuePerson = (float)( fExpValue * ( hits / allHits ) )`; then `GetPartyMemberFind`: the members within
//!   64 m of the attacker; `1 < nMemberSize` -> `AddExperienceParty`, else `AddExperienceSolo` (the solo level-gap
//!   factor 0.7 / 0.4 / 0.1 at a gap of 1-2 / 3-4 / 5+);
//! - `GetPartyMemberFind` (6049): `nTotalLevel` = the levels in range, `nMaxLevel` the highest, `nMaxLevel10 =
//!   max(0, nMaxLevel - 20)`: a member gets a share only when `nMaxLevel10 < level` (but counts in the size and
//!   the sum of squares either way);
//! - `AddExperienceParty` (6258): `fExpValue *= GetExperienceReduceFactor( monster level, nMaxLevel )` (6441: the
//!   non-KOR table `{ 0.8, 0.8, 0.6, 0.35, 0.2, 0.12, 0.08, 0.04, 0.02, 0.01 }` by `min(9, max - monster)`, 1.0 at
//!   no gap; the server is ENG); `pParty->GetPoint( nTotalLevel, nMemberSize, monster level )`; then by level, or
//!   by contribution for an advanced party (`m_nKindTroup`) with `m_nTroupsShareExp == 1`;
//! - `AddExperiencePartyLevel` (6395): `fAddExp = (float)( fExpValue * 0.2f * (nMemberSize - 1) )`, each member
//!   `(EXPINTEGER)( ( fExpValue + fAddExp ) * ( L*L / sum of L*L ) )`;
//! - `AddExperiencePartyContribution` (6297): `fAddExp = (float)( fExpValue * 0.2f * ( m_nSizeofMember - 1 ) )` (the
//!   WHOLE party's size, members out of range too), `fOptionExp = fExpValue * attackers / 100` when 2+ members in
//!   range hit, `fFullParty = fExpValue * 0.1f` at 8 in range; an attacker gets `fExpValue * min(100, hit * 100 /
//!   maxHp) / 100 + fAddExp * L*L/sum + fOptionExp + fFullParty`, a member that did not hit the last three;
//! - `AddPartyMemberExperience` (5819): capped at the level's `nLimitExp`, then `AddExperience( n, TRUE, TRUE )`
//!   (`MoverParam.cpp:1054`: `n * GetExpFactor()`, 1.0 here; the job caps) = `quests::retail_add_exp`.
//!
//! **Party EXP, levels and points** (`CParty::GetPoint`, `_Common/party.cpp:260`; `CDPCoreSrvr::OnAddPartyExp`,
//! `CORESERVER/DPCoreSrvr.cpp:744`): only when `nTotalLevel / nMemberSize - monster level < 5`; a normal party at
//! level 10 (`MAX_PARTYLEVEL`) or more gains nothing; `nAddExp = (monster level / 25 + 1) * 10` (x the party EXP
//! rate, 1.0); a normal party levels at `expParty[level].Exp` (`expTable.inc`) and gains its `Point`; an advanced
//! party levels at `((50 + level) * level / 13) * 10` and gains 15 points (`__MA_VER11_01`, defined in the core's
//! `VersionCommon.h`). At most one level per kill.
//!
//! **Advanced party, modes and skills** (`CORESERVER/DPCacheSrvr.cpp`): `OnPartyChangeTroup` (1104) needs the leader
//! and party level 10; `OnPartyChangeExpMode` (1060) the leader of an advanced party (else ignored);
//! `OnPartyChangeItemMode` (1023) the leader only, any party. `CParty::DoUsePartySkill` (`party.cpp:300`): the
//! leader of an advanced party only (else ignored); `ERROR_NOTPARTYSKILL` (206) below the skill's `dwReqDisLV`,
//! `ERROR_NOTPARTYPOINT` (205) when `point - dwExp < 0`; the mode skills go to the core's `OnPartySkillUse`
//! (`DPCoreSrvr.cpp:1015`): refused silently while the mode runs, else `m_nPoint -= cost`, the mode's time set and
//! `SetPartyMode( on, point )` sent; the worker (`party.cpp:1095`) takes 1000 ms a second and ends the mode with
//! `SetPartyMode( off )`. `propTroupeSkill.txt`: Call / Blitz / Retreat level 10 cost 0, Sphere Circle 17 / 1, Link
//! Attack 20 / 1 (20 s), Fortune Circle 25 / 5, Stretching 30 / 2, Gift Box 40 / 8.
//!
//! **Item share** (`CMover::SubLootDropMobParty`, `_Common/MoverActEvent.cpp:2320`; only items a monster dropped,
//! `DoLoot` 2575): the members within 32 m of the picker (`CMover::IsValidArea`, `Mover.cpp:6029`: the 3-D distance
//! strictly below, the same world and layer; `item_share_range_is_strict`) in party order; mode 1 (round robin) gives the member
//! after the one in `m_nGetItemPlayerId` (wrapping; the first member when it is not in range), 2 (leader) the
//! leader when it is in range (`pListMember[0]`) else the picker, 3 random, 0 (default) the picker. The cursor is set
//! to the receiver after EVERY shared pickup, in any mode; a new party starts it at the leader
//! (`CPartyMng::NewParty`, `party.cpp:912`). Another world: `another_world_gets_no_share`, for the EXP too
//! (`GetPartyMemberFind` asks `IsValidArea` with 64 m).
//!
//! **Sphere Circle** (`party.cpp:300`, `case ST_SPHERECIRCLE`): `ERROR_NOTTARGET` (207) without a monster as the
//! leader's `m_idSetTarget`; else the points are paid and each member near the leader gets `AddHdr(
//! pLeader->m_idSetTarget, SNAPSHOTTYPE_PARTYSKILL_SPHERECIRCLE )`: the TARGET's id in the header.
//!
//! **An ignored request** is read back, not only waited for: `stored` (a probe joins, and the server sends the whole
//! party), the next pickup's receiver, or the next message that carries the server's points.
//!
//! Not covered (issue #98, "Later"):
//! - the leader's `/ok` blow sends no `Damage`: its ledger entry is the HP left before it, an assumption;
//! - Link Attack's end is only checked at 18 s (on) and 21 s (off), not at the 20th worker pass;
//! - the `checks` counters are literals beside the assertions;
//! - the full-party bonus (8 members); a hit ledger with a non-party attacker or with a member over 64 m away;
//! - the range edges around 64 m, a member between 32 and 64 m, another layer of the same world;
//! - the finder mode as the default, before any mode was set (only read, no pickup); item mode 3 (random); round robin with the cursor's member out of range; party gold (`PickupGold`); items a
//!   player dropped; a pickup with a full inventory;
//! - `ERROR_NOPARTY` (202), `ERROR_DIFFERNTUSERNAME` (204), `ChangeTroup` on an advanced party, invalid mode values
//!   (VR-004);
//! - Blitz, Retreat, Stretching and Gift Box; Sphere Circle's critical, a player as its target, a member too far away
//!   for it; what Link Attack (`features.better_link_attack` too), Fortune Circle and Stretching do; skills extended
//!   by a PARTYSKILLUP buff, the lord's x4 time; the modes zeroed on a leader change or removal; the PARSKILL
//!   mode-off message on `ChangeTroup`;
//! - the party EXP modifiers (SUPERLEADERPARTY, PARTYEXPUP); contribution at or below the level floor; a normal
//!   party's levels 2 to 10 by kills and the stop at 10 by them; `/plv 1 0`'s default points;
//! - the actor's own `view` does not fold `PartyChangeName`, and `refused` compares a debug string.
//!
//! Stand-ins, named: `/lv` (levels and jobs), `/ud`, `/ok` (one-hit kills: the killer deals the monster's HP),
//! `/plv <level> <points>` (retail's `/PartyLevel`: sets level and points, keeps the EXP), `/teleport` to move a
//! member out of range or into another world. Monsters are spawned by `/cn` at the leader's feet in the Aibatt field.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set:
//! `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^party_full::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::defs::itemkind::IK1_GOLD;
use flyff_common::defs::job::{JTYPE_BASE, JTYPE_EXPERT, JTYPE_PRO};
use flyff_common::math::Vec3;
use flyff_common::{CharacterId, LayerId, ObjId, WorldId};
use flyff_db::ItemRecord;
use flyff_game::item::GroundItemMeta;
use flyff_game::social::party::share;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::stats::Progress;
use ours_actor::systems::{combat, gm, party, presets, quests, stats};

/// A monster as `propMover.txt` (VS19) has it: `dwLevel` (col 13), `dwExpValue` (63), `dwAddHp` (36).
#[derive(Clone, Copy)]
struct Mon {
    define: &'static str,
    level: i32,
    exp: i64,
    hp: u32,
}

/// Level 61, a ground monster with a large EXP value (the shares stay well above rounding).
const VOLT: Mon = Mon {
    define: "MI_VOLT1",
    level: 61,
    exp: 7622,
    hp: 12220,
};
/// Level 1: far below a level-50 party (the party-point gate closes, the reduce factor is 0.01).
const AIBATT: Mon = Mon {
    define: "MI_AIBATT1",
    level: 1,
    exp: 2,
    hp: 120,
};

/// `expTable.inc` `expParty` (VS19), `(Exp, Point)` by party level (row 0 unused).
const EXP_PARTY: [(i32, i32); 10] = [
    (0, 0),
    (200, 15),
    (200, 15),
    (250, 15),
    (300, 15),
    (350, 15),
    (400, 15),
    (450, 15),
    (500, 15),
    (500, 15),
];
/// `MAX_PARTYLEVEL` (`ProjectCmn.h`).
const MAX_PARTYLEVEL: i32 = 10;
/// `GetExperienceReduceFactor`'s non-KOR table.
const REDUCE: [f32; 10] = [0.8, 0.8, 0.6, 0.35, 0.2, 0.12, 0.08, 0.04, 0.02, 0.01];

/// `ERROR_NOTPARTYPOINT` / `ERROR_NOTPARTYSKILL` (`_Network/MsgHdr.h`).
const ERROR_NOTPARTYPOINT: u32 = 205;
const ERROR_NOTPARTYSKILL: u32 = 206;
/// `ERROR_NOTTARGET`: Blitz or Sphere Circle without a monster as the leader's target.
const ERROR_NOTTARGET: u32 = 207;
/// `defineSkill.h` party skills.
const ST_CALL: i32 = 1;
const ST_SPHERECIRCLE: i32 = 4;
const ST_LINKATTACK: i32 = 5;
const ST_FORTUNECIRCLE: i32 = 6;
/// `PARTY_LINKATTACK_MODE` (`party.h`).
const PARTY_LINKATTACK_MODE: i32 = 0;
/// Link Attack's `dwSkillTime` (ms) and cost (`dwExp`), `propTroupeSkill.txt`.
const LINKATTACK_MS: u32 = 20_000;
const LINKATTACK_COST: i32 = 1;
/// Sphere Circle's cost (`dwExp`), `propTroupeSkill.txt`.
const SPHERECIRCLE_COST: i32 = 1;

/// The checks each test makes, pinned: a check that stopped running must fail, not pass.
const LEVEL_EXP_CHECKS: u32 = 30;
const LEVEL_POINT_CHECKS: u32 = 30;
const ADVANCED_CHECKS: u32 = 56;
const SHARE_CHECKS: u32 = 12;

/// The ticks a kill's messages may take to arrive everywhere.
const SETTLE_TICKS: u32 = 5;
/// Far enough from the field spot to be out of every range (64 m EXP, 32 m items): 100 m east.
const FAR: &str = "/teleport 1 7022 2942";

/// The test server with retail V15's party EXP rate: VS19's `Server Files/Program/CoreServer.ini` has
/// `PartyExpRate 1` (`s_fPartyExpRate`); upstream's default `rates.party_exp` is 10, the VS22 repack's
/// `CoreServer.ini` (B109). A server setting, named here as the one difference from the clean base.
fn start_retail() -> Option<ours_testkit::TestServer> {
    common::start_with(&[("rates.party_exp", toml::Value::Float(1.0))])
}

/// `WI_WORLD_MADRIGAL` and `WI_DUNGEON_SA_TA` (`defineWorld.h`). Not Kebaras: without a ticket the server sends a
/// player from there back to Madrigal within a second.
const MADRIGAL: u32 = 1;
const OTHER_WORLD: u32 = 204;
/// (x, z) where the ground of both worlds is nearly as high (0 m and 5 m).
const SHARED_SPOT: (u32, u32) = (860, 660);

/// One party member: its actor and job type (`JTYPE_*`, for the job caps of `AddExperience`).
struct Member<'h> {
    a: Actor<'h>,
    jtype: u32,
}

/// Spawns `names[i]` in the Aibatt field at `/lv` line `lv[i]`, undying; the first leads and invites the others.
fn party_of<'h>(
    server: &'h ours_testkit::TestServer,
    specs: &[(&str, &str, u32)],
) -> Vec<Member<'h>> {
    let mut v: Vec<Member<'h>> = Vec::new();
    for (name, lv, jtype) in specs {
        let mut a = must(Actor::spawn(server, name));
        must(presets::apply(&mut a, "field"));
        must(gm::line(&mut a, lv));
        must(gm::line(&mut a, "/ud"));
        must(a.wait_ticks(2));
        v.push(Member { a, jtype: *jtype });
    }
    let lead = v[0].a.character.0;
    for i in 1..v.len() {
        let c = v[i].a.character.0;
        must(party::invite(&mut v[0].a, c));
        must(v[i].a.drain());
        must(party::accept(&mut v[i].a, lead));
    }
    must(gm::line(&mut v[0].a, "/ok"));
    settle(&mut v);
    v
}

/// Lets the messages of the last action arrive at every member.
fn settle(v: &mut [Member<'_>]) {
    must(v[0].a.wait_ticks(SETTLE_TICKS));
    for m in v.iter_mut() {
        must(m.a.drain());
    }
}

/// Swings of the member that hits before the leader's blow (contribution mode).
const HITTER_SWINGS: u32 = 3;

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

/// The damage `a` saw itself deal to `target` since `mark` (retail's ledger `m_idEnemies[..].nHit`).
fn damage_by(a: &Actor<'_>, target: u32, mark: usize) -> u32 {
    let me = a.obj_id;
    a.log[mark..]
        .iter()
        .filter(|e| e.obj_id == target)
        .filter_map(|e| match &e.msg {
            Msg::Damage(d) if d.attacker == me => Some(d.damage),
            _ => None,
        })
        .sum()
}

/// The leader spawns one `mon` and kills it with one blow, after `hitter` (a member) swung at it
/// [`HITTER_SWINGS`] times; returns the monster's object id.
fn kill(v: &mut [Member<'_>], mon: Mon, hitter: Option<usize>) -> u32 {
    let (ids, _) = must(combat::spawn(&mut v[0].a, mon.define, 1, false));
    if let Some(h) = hitter {
        must(v[h].a.drain());
        for _ in 0..HITTER_SWINGS {
            swing(&mut v[h].a, ids[0]);
        }
        must(v[0].a.drain());
    }
    must(combat::kill(&mut v[0].a, ids[0]));
    settle(v);
    ids[0]
}

/// The EXP the C++ would add to `p` (job type `jtype`) for a party grant `n` (`AddPartyMemberExperience`): capped
/// at the level's `nLimitExp`, then `AddExperience( n, TRUE, TRUE )` with a factor of 1.0.
fn party_grant(data: &flyff_data::GameData, jtype: u32, p: Progress, n: i64) -> (u32, i64) {
    let limit = data
        .exp
        .character
        .get(p.level as usize)
        .map_or(i64::MAX, |r| r.limit_exp);
    let n = n.min(limit);
    let n = ((n as f32) * 1.0_f32) as i64;
    quests::retail_add_exp(data, jtype, p.level, p.exp, n)
}

/// `AddExperienceSolo`'s EXP for a player of `level` (after the solo gap factor and the `nLimitExp` cap).
fn solo_grant(data: &flyff_data::GameData, person: f32, level: i32, mon: Mon) -> i64 {
    let mut f = f64::from(person);
    let d = level - mon.level;
    if d > 0 {
        f *= f64::from(match d {
            1 | 2 => 0.7_f32,
            3 | 4 => 0.4_f32,
            _ => 0.1_f32,
        });
    }
    let limit = data
        .exp
        .character
        .get(level as usize)
        .map_or(i64::MAX, |r| r.limit_exp);
    if f > limit as f64 {
        f = limit as f64;
    }
    ((f as i64) as f32 * 1.0_f32) as i64
}

/// `GetExperienceReduceFactor( monster, max )`.
fn reduce(mon_level: i32, max_level: i32) -> f32 {
    let d = max_level - mon_level;
    if d > 0 {
        REDUCE[d.min(9) as usize]
    } else {
        1.0
    }
}

/// `nMaxLevel10`.
fn floor10(max_level: i32) -> i32 {
    if 0 < max_level - 20 {
        max_level - 20
    } else {
        0
    }
}

/// The sum of the squared levels as the C++ adds it (`float`, member order).
fn square_sum(levels: &[i32]) -> f32 {
    levels
        .iter()
        .fold(0.0_f32, |s, &l| s + (l as f32) * (l as f32))
}

/// `AddExperiencePartyLevel`: the grant of each member in range (`None` at or below the floor).
fn level_mode(f_exp: f64, levels: &[i32]) -> Vec<Option<i64>> {
    let n = levels.len() as i32;
    let floor = floor10(*levels.iter().max().unwrap());
    let sum = square_sum(levels);
    let add = ((f_exp * f64::from(0.2_f32)) * f64::from(n - 1)) as f32;
    levels
        .iter()
        .map(|&l| {
            (floor < l).then(|| {
                ((f_exp + f64::from(add)) * f64::from(((l as f32) * (l as f32)) / sum)) as i64
            })
        })
        .collect()
}

/// `AddExperiencePartyContribution`: the grant of each member in range; `hits[i]` its damage on the monster,
/// `party_size` the whole party (`m_nSizeofMember`).
fn contribution_mode(
    f_exp: f64,
    levels: &[i32],
    hits: &[u32],
    party_size: i32,
    max_hp: u32,
) -> Vec<Option<i64>> {
    let n = levels.len();
    let floor = floor10(*levels.iter().max().unwrap());
    let sum = square_sum(levels);
    let attackers = hits.iter().filter(|&&h| h != 0).count();
    let add = ((f_exp * f64::from(0.2_f32)) * f64::from(party_size - 1)) as f32;
    let full = if n == 8 {
        (f_exp * f64::from(0.1_f32)) as f32
    } else {
        0.0
    };
    let option = if 1 < attackers {
        (f_exp * f64::from(attackers as f32) / f64::from(100.0_f32)) as f32
    } else {
        0.0
    };
    levels
        .iter()
        .zip(hits)
        .map(|(&l, &h)| {
            if floor >= l {
                return None;
            }
            let r = ((l as f32) * (l as f32)) / sum;
            if h != 0 {
                let mut c = (h as f32) * 100.0 / (max_hp as f32);
                if 100.0 < c {
                    c = 100.0;
                }
                Some(
                    (f_exp * f64::from(c / 100.0_f32)
                        + f64::from(add * r)
                        + f64::from(option)
                        + f64::from(full)) as i64,
                )
            } else {
                Some((add * r + option + full) as i64)
            }
        })
        .collect()
}

/// The party's level, EXP and points as the core keeps them (`OnAddPartyExp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PartyModel {
    advanced: bool,
    level: i32,
    exp: i32,
    point: i32,
}

impl PartyModel {
    /// One kill shared by `levels` (the members in range, 2 or more) of a monster of `mon_level`: `GetPoint`'s
    /// gate, then `OnAddPartyExp`. `true` when the core sent `SETPARTYEXP`.
    fn kill(&mut self, levels: &[i32], mon_level: i32) -> bool {
        let total: i32 = levels.iter().sum();
        if total / levels.len() as i32 - mon_level >= 5 {
            return false;
        }
        if !self.advanced && self.level >= MAX_PARTYLEVEL {
            return false;
        }
        let add = (((mon_level / 25 + 1) * 10) as f32 * 1.0_f32) as i32;
        self.exp += add;
        if self.advanced {
            let need = ((50 + self.level) * self.level / 13) * 10;
            if self.exp >= need {
                self.exp -= need;
                self.level += 1;
                self.point += 15;
            }
        } else {
            let (need, point) = EXP_PARTY[self.level as usize];
            if self.exp >= need {
                self.exp -= need;
                self.point += point;
                self.level += 1;
            }
        }
        true
    }
}

/// Whether `a` got a `SetExperience` since `mark`.
fn got_exp(a: &Actor<'_>, mark: usize) -> bool {
    let me = a.obj_id;
    a.log[mark..]
        .iter()
        .any(|e| (e.obj_id == 0 || e.obj_id == me) && matches!(e.msg, Msg::SetExperience(_)))
}

/// How many `PartyExp` messages `a` got since `mark`.
fn party_exp_msgs(a: &Actor<'_>, mark: usize) -> usize {
    a.log[mark..]
        .iter()
        .filter(|e| matches!(e.msg, Msg::PartyExp(_)))
        .count()
}

/// One kill by the leader (after `hitter`'s swings), checked: every member's EXP against the C++ (`expect(levels
/// before, each member's damage on the monster)[i]`: `None` = no grant at all, not even a message), and the party
/// model against what each member was told. Returns the checks made.
fn check_kill(
    v: &mut [Member<'_>],
    mon: Mon,
    hitter: Option<usize>,
    expect: impl Fn(&[Progress], &[u32]) -> Vec<Option<i64>>,
    model: &mut PartyModel,
    in_range: &[bool],
    what: &str,
) -> (u32, u32) {
    let data = v[0].a.host().data();
    let before: Vec<Progress> = v.iter().map(|m| stats::progress(&m.a)).collect();
    let marks: Vec<usize> = v.iter().map(|m| m.a.log.len()).collect();
    let levels: Vec<i32> = before
        .iter()
        .zip(in_range)
        .filter(|(_, r)| **r)
        .map(|(p, _)| p.level as i32)
        .collect();
    let sent = levels.len() > 1 && model.kill(&levels, mon.level);
    let target = kill(v, mon, hitter);
    // the ledger: each member's damage; the leader's one blow (`/ok` deals the HP left) comes with the death and no
    // `Damage` message, so it is the HP the last hit left (the full HP when nobody hit before)
    let seen: Vec<(u32, i32)> = v[0].a.log[marks[0]..]
        .iter()
        .filter(|e| e.obj_id == target)
        .filter_map(|e| match &e.msg {
            Msg::Damage(d) => Some((d.damage, d.hp_after)),
            _ => None,
        })
        .collect();
    if let Some((d, after)) = seen.first() {
        assert_eq!(
            d + *after as u32,
            mon.hp,
            "{what}: the first hit starts from the monster's maximum HP (propMover dwAddHp)"
        );
    }
    let left = seen.last().map_or(mon.hp, |(_, after)| *after as u32);
    let hits: Vec<u32> = v
        .iter()
        .zip(&marks)
        .enumerate()
        .map(|(i, (m, &k))| {
            if i == 0 {
                left
            } else {
                damage_by(&m.a, target, k)
            }
        })
        .collect();
    // a given hitter must really have hit (a miss is a Damage of 0): else the case it stands for (two attackers,
    // the option bonus) silently degrades to one (review of item 12)
    if let Some(h) = hitter {
        assert!(
            hits[h] > 0,
            "{what}: the hitter's swings all missed: {hits:?}"
        );
    }
    let grants = expect(&before, &hits);
    // the evidence: who was granted what, and the party after
    eprintln!(
        "{what}: {} levels {:?} damage {hits:?} -> grants {grants:?}; party {model:?} (sent {sent})",
        mon.define,
        before.iter().map(|p| p.level).collect::<Vec<_>>()
    );
    let mut exp_checks = 0;
    for (i, m) in v.iter().enumerate() {
        let after = stats::progress(&m.a);
        match grants[i] {
            Some(n) => {
                let want = party_grant(&data, m.jtype, before[i], n);
                assert_eq!(
                    (after.level, after.exp),
                    want,
                    "{what}: member {i} (level {} exp {}): retail grants {n} -> {want:?}, got level {} exp {}",
                    before[i].level,
                    before[i].exp,
                    after.level,
                    after.exp
                );
            }
            None => assert!(
                !got_exp(&m.a, marks[i]),
                "{what}: member {i} (level {}) must get no EXP at all (retail skips it), got {:?}",
                before[i].level,
                after
            ),
        }
        exp_checks += 1;
    }
    let mut point_checks = 0;
    for (i, m) in v.iter().enumerate() {
        let pv = party::view(&m.a);
        assert_eq!(
            (pv.level, pv.exp, pv.point),
            (model.level, model.exp, model.point),
            "{what}: member {i} was told party level / exp / points {:?}, retail {model:?}",
            (pv.level, pv.exp, pv.point)
        );
        assert_eq!(
            party_exp_msgs(&m.a, marks[i]),
            usize::from(sent),
            "{what}: member {i}: SETPARTYEXP {} (gate: levels {levels:?}, monster {})",
            if sent { "expected" } else { "must not come" },
            mon.level
        );
        point_checks += 1;
    }
    (exp_checks, point_checks)
}

/// The leader kills `mon` with everybody of `levels` in range, EXP by level (`AddExperienceParty` -> by level).
fn by_level(
    data_mon: Mon,
    in_range: Vec<bool>,
) -> impl Fn(&[Progress], &[u32]) -> Vec<Option<i64>> {
    move |ps: &[Progress], _: &[u32]| {
        let idx: Vec<usize> = (0..ps.len()).filter(|&i| in_range[i]).collect();
        let levels: Vec<i32> = idx.iter().map(|&i| ps[i].level as i32).collect();
        let person = data_mon.exp as f32; // one party share holds all hits: (float)( fExp * 1.0f )
        let mut out = vec![None; ps.len()];
        if levels.len() > 1 {
            let f = f64::from(person)
                * f64::from(reduce(data_mon.level, *levels.iter().max().unwrap()));
            for (k, g) in level_mode(f, &levels).into_iter().enumerate() {
                out[idx[k]] = g;
            }
        }
        out
    }
}

#[test]
fn level_split_gap_range_and_party_points() {
    let Some(server) = start_retail() else { return };
    // the floor is 64 - 20 = 44: the third member is AT it, counts in the size and the squares, gets nothing
    let mut v = party_of(
        &server,
        &[
            ("PtLead", "/lv Knight 64", JTYPE_PRO),
            ("PtMate", "/lv Mercenary 50", JTYPE_EXPERT),
            ("PtLow", "/lv Mercenary 44", JTYPE_EXPERT),
        ],
    );
    let data = v[0].a.host().data();
    // the loader agrees with the files this test quotes
    for mon in [VOLT, AIBATT] {
        let m = data.movers.get(must(v[0].a.define(mon.define))).unwrap();
        assert_eq!(
            (m.level as i32, m.exp_value, m.add_hp),
            (mon.level, mon.exp, mon.hp),
            "propMover.txt {}",
            mon.define
        );
    }
    for (l, (e, p)) in EXP_PARTY.iter().enumerate().skip(1) {
        let r = &data.exp.party[l];
        assert_eq!((r.exp as i32, r.point as i32), (*e, *p), "expParty row {l}");
    }
    let all = vec![true; 3];
    let mut model = PartyModel {
        advanced: false,
        level: 1,
        exp: 0,
        point: 0,
    };
    let (mut ec, mut pc) = (0, 0);
    let mut add = |(e, p): (u32, u32)| {
        ec += e;
        pc += p;
    };

    // 1. a monster 3 levels under the highest member: x 0.35, split by level squares; party EXP +30
    let p0 = stats::progress(&v[0].a);
    assert_eq!(p0.level, 64);
    add(check_kill(
        &mut v,
        VOLT,
        None,
        by_level(VOLT, all.clone()),
        &mut model,
        &all,
        "first kill",
    ));
    assert_eq!(
        model,
        PartyModel {
            advanced: false,
            level: 1,
            exp: 30,
            point: 0
        }
    );

    // 2. a level-1 monster: x 0.01 (gap clamped at 9), and the party-point gate closes (52 - 1 >= 5)
    add(check_kill(
        &mut v,
        AIBATT,
        None,
        by_level(AIBATT, all.clone()),
        &mut model,
        &all,
        "far below",
    ));

    // 3. kills until the party levels: 200 EXP at level 1 gives level 2 and 15 points (expParty row 1)
    for k in 0..6 {
        add(check_kill(
            &mut v,
            VOLT,
            None,
            by_level(VOLT, all.clone()),
            &mut model,
            &all,
            &format!("kill {}", k + 2),
        ));
    }
    assert_eq!(
        (model.level, model.exp, model.point),
        (2, 10, 15),
        "the party's first level"
    );

    // 4. the others out of range (100 m): the leader alone in range kills solo (the solo gap factor), the others
    // get nothing and the party nothing
    for m in v.iter_mut().skip(1) {
        must(gm::line(&mut m.a, FAR));
    }
    settle(&mut v);
    let alone = vec![true, false, false];
    add(check_kill(
        &mut v,
        VOLT,
        None,
        |ps: &[Progress], _: &[u32]| {
            // `1 < nMemberSize` fails: `AddExperienceSolo( fExpValuePerson, .., bParty = TRUE )`
            vec![
                Some(solo_grant(&data, VOLT.exp as f32, ps[0].level as i32, VOLT)),
                None,
                None,
            ]
        },
        &mut model,
        &alone,
        "alone in range",
    ));

    // 5. back together; a normal party at level 10 gains no party EXP any more, the EXP is still shared
    for m in v.iter_mut().skip(1) {
        must(presets::apply(&mut m.a, "field"));
    }
    must(gm::line(&mut v[0].a, "/plv 10 3"));
    settle(&mut v);
    model.level = 10;
    model.point = 3;
    add(check_kill(
        &mut v,
        VOLT,
        None,
        by_level(VOLT, all.clone()),
        &mut model,
        &all,
        "normal party at 10",
    ));

    eprintln!("level mode: {ec} EXP checks, {pc} party checks; party {model:?}");
    assert_eq!(
        (ec, pc),
        (LEVEL_EXP_CHECKS, LEVEL_POINT_CHECKS),
        "coverage moved"
    );
}

/// A request retail ignores: no answer at all.
fn ignored(r: Result<ours_actor::Report, ours_actor::Failure>, what: &str) {
    match r {
        Ok(rep) => panic!(
            "{what}: retail ignores it, the server answered {}",
            rep.to_json()
        ),
        Err(f) => assert!(
            f.why.starts_with("ignored"),
            "{what}: retail ignores it silently, got {f}"
        ),
    }
}

/// A request retail refuses with `ErrorParty{code}`.
fn refused(r: Result<ours_actor::Report, ours_actor::Failure>, code: u32, what: &str) {
    match r {
        Ok(rep) => panic!(
            "{what}: retail refuses it ({code}), the server answered {}",
            rep.to_json()
        ),
        Err(f) => assert!(
            f.why.contains(&format!("code: {code},")),
            "{what}: retail refuses it with ErrorParty {code}, got {f}"
        ),
    }
}

/// Every member's folded party view passes `ok`.
fn all_see(v: &[Member<'_>], what: &str, ok: impl Fn(&party::PartyView) -> bool) {
    for (i, m) in v.iter().enumerate() {
        let pv = party::view(&m.a);
        assert!(ok(&pv), "{what}: member {i} sees {pv:?}");
    }
}

/// The party as the SERVER holds it: a request that is ignored sends nothing, so the members' views cannot show a
/// value stored in silence. `probe` joins, which sends everybody the whole party (`PartyMember` with its
/// `PartyInfo`: kind, level, points, both share modes, the modes' times), and leaves again.
fn stored(v: &mut [Member<'_>], probe: &mut Actor<'_>) -> party::PartyView {
    must(party::invite(&mut v[0].a, probe.character.0));
    must(probe.drain());
    must(party::accept(probe, v[0].a.character.0));
    let pv = party::view(probe);
    assert!(pv.in_party, "setup: the probe joined");
    must(party::leave(probe));
    settle(v);
    pv
}

/// How many `PartySkillCall` the members got since `marks`.
fn calls(v: &[Member<'_>], marks: &[usize]) -> usize {
    v.iter()
        .zip(marks)
        .flat_map(|(m, &k)| m.a.log[k..].iter())
        .filter(|e| matches!(e.msg, Msg::PartySkillCall(_)))
        .count()
}

#[test]
fn advanced_party_contribution_points_and_skills() {
    let Some(server) = start_retail() else { return };
    // the fourth member stays in the party but out of range for the kills: the contribution split's bonus still
    // counts the WHOLE party's size (`m_nSizeofMember`), the squares only the members in range
    let mut v = party_of(
        &server,
        &[
            ("PtaLead", "/lv Knight 64", JTYPE_PRO),
            ("PtaHit", "/lv Mercenary 50", JTYPE_EXPERT),
            ("PtaNear", "/lv Mercenary 46", JTYPE_EXPERT),
            ("PtaFar", "/lv Mercenary 40", JTYPE_EXPERT),
        ],
    );
    let mut probe = must(Actor::spawn(&server, "PtaProbe"));
    let mut checks = 0_u32;

    // a normal party: the EXP mode and the party skills are ignored, and no advanced party below level 10
    let marks: Vec<usize> = v.iter().map(|m| m.a.log.len()).collect();
    ignored(
        party::exp_mode(&mut v[0].a, 1),
        "EXP mode in a normal party",
    );
    ignored(
        party::skill(&mut v[0].a, ST_CALL),
        "a party skill in a normal party",
    );
    ignored(
        party::change_troup(&mut v[0].a, "Troupers"),
        "advanced below party level 10",
    );
    settle(&mut v);
    assert_eq!(calls(&v, &marks), 0, "a normal party's Call reaches nobody");
    let pv = stored(&mut v, &mut probe);
    assert_eq!(
        (pv.exp_mode, pv.advanced, pv.level, pv.point),
        (0, false, 1, 0),
        "a normal party after the ignored requests: {pv:?}"
    );
    checks += 5;

    // level 10: the leader (only) makes it advanced
    must(gm::line(&mut v[0].a, "/plv 10 3"));
    settle(&mut v);
    ignored(
        party::change_troup(&mut v[1].a, "Troupers"),
        "advanced by a member",
    );
    let pv = stored(&mut v, &mut probe);
    assert_eq!(
        (pv.advanced, pv.level),
        (false, 10),
        "still a normal party after a member's request: {pv:?}"
    );
    must(party::change_troup(&mut v[0].a, "Troupers"));
    settle(&mut v);
    // the name is not checked from `PartyChangeTroup`: retail sends the OLD name there and the new one in
    // `PartyChangeName` (`DPCacheSrvr.cpp` OnPartyChangeTroup: `SendPartyChangeTroup(.., m_sParty)` before the
    // `strcpy`), upstream the new one in both (B110)
    all_see(&v, "advanced", |p| p.advanced);
    ignored(party::exp_mode(&mut v[1].a, 1), "EXP mode by a member");
    let pv = stored(&mut v, &mut probe);
    assert_eq!(
        (pv.exp_mode, pv.advanced),
        (0, true),
        "the EXP mode after a member's request: {pv:?}"
    );
    must(party::exp_mode(&mut v[0].a, 1));
    settle(&mut v);
    all_see(&v, "by contribution", |p| p.exp_mode == 1);
    checks += 6;

    // party skills: the level each needs, the points each costs, a mode while it runs, the leader only
    refused(
        party::skill(&mut v[0].a, ST_LINKATTACK),
        ERROR_NOTPARTYSKILL,
        "Link Attack (level 20) at party level 10",
    );
    must(gm::line(&mut v[0].a, "/plv 25 3"));
    settle(&mut v);
    refused(
        party::skill(&mut v[0].a, ST_FORTUNECIRCLE),
        ERROR_NOTPARTYPOINT,
        "Fortune Circle (5 points) with 3",
    );
    let marks: Vec<usize> = v.iter().map(|m| m.a.log.len()).collect();
    must(party::skill(&mut v[0].a, ST_LINKATTACK));
    settle(&mut v);
    all_see(&v, "Link Attack on", |p| {
        p.mode_on[PARTY_LINKATTACK_MODE as usize] && p.point == 3 - LINKATTACK_COST
    });
    for (m, &k) in v.iter().zip(&marks) {
        let t: Vec<u32> = m.a.log[k..]
            .iter()
            .filter_map(|e| match &e.msg {
                Msg::SetPartyMode(s) if s.mode == PARTY_LINKATTACK_MODE && s.on => Some(s.time_ms),
                _ => None,
            })
            .collect();
        assert_eq!(
            t,
            vec![LINKATTACK_MS],
            "Link Attack's time (propTroupeSkill dwSkillTime)"
        );
    }
    // the tick the mode started (the leader's `SetPartyMode` on)
    let on_tick = v[0].a.log[marks[0]..]
        .iter()
        .find(|e| matches!(&e.msg, Msg::SetPartyMode(s) if s.on))
        .map(|e| e.tick)
        .unwrap();
    // the second Link Attack must not cost a point (read after Call below, whose `PartyExp` carries the server's
    // points) nor run longer (the 21 s check below)
    ignored(
        party::skill(&mut v[0].a, ST_LINKATTACK),
        "Link Attack while it runs",
    );
    let marks: Vec<usize> = v.iter().map(|m| m.a.log.len()).collect();
    ignored(
        party::skill(&mut v[1].a, ST_CALL),
        "a party skill by a member",
    );
    settle(&mut v);
    assert_eq!(calls(&v, &marks), 0, "a member's Call reaches nobody");
    let marks: Vec<usize> = v.iter().map(|m| m.a.log.len()).collect();
    must(party::skill(&mut v[0].a, ST_CALL));
    settle(&mut v);
    for (i, (m, &k)) in v.iter().zip(&marks).enumerate() {
        assert!(
            m.a.log[k..]
                .iter()
                .any(|e| matches!(e.msg, Msg::PartySkillCall(_))),
            "Call: member {i} was not called"
        );
    }
    all_see(&v, "Call costs 0", |p| p.point == 3 - LINKATTACK_COST);
    checks += 7;
    // the mode runs 20 s: the core's worker takes 1000 ms a second (15 ticks); it ends at the 20th pass after
    // the start, between 19 and 20 s
    let to =
        |a: &Actor<'_>, s: u64| u32::try_from((on_tick + s * 15).saturating_sub(a.now())).unwrap();
    let n = to(&v[0].a, 18);
    assert!(n > 0, "the checks before took 18 s already");
    must(v[0].a.fast_forward(n));
    for m in v.iter_mut() {
        must(m.a.drain());
    }
    all_see(&v, "Link Attack after 18 s", |p| p.mode_on[0]);
    let n = to(&v[0].a, 21);
    must(v[0].a.fast_forward(n));
    settle(&mut v);
    all_see(&v, "Link Attack after 21 s", |p| !p.mode_on[0]);
    must(party::skill(&mut v[0].a, ST_LINKATTACK));
    settle(&mut v);
    all_see(&v, "Link Attack again", |p| {
        p.mode_on[0] && p.point == 3 - 2 * LINKATTACK_COST
    });
    checks += 3;

    // Sphere Circle needs a monster as the leader's target (`m_idSetTarget`, the client's `SETTARGET` with 2); its
    // message has the TARGET in the header (`AddHdr( pLeader->m_idSetTarget, .. )`), not the member
    refused(
        party::skill(&mut v[0].a, ST_SPHERECIRCLE),
        ERROR_NOTTARGET,
        "Sphere Circle without a target",
    );
    let (ids, _) = must(combat::spawn(&mut v[0].a, VOLT.define, 1, false));
    must(
        v[0].a
            .send(pb::client_envelope::Msg::SetTargetReq(pb::SetTargetReq {
                target: ids[0],
                clear: 2,
            })),
    );
    settle(&mut v);
    let marks: Vec<usize> = v.iter().map(|m| m.a.log.len()).collect();
    must(party::skill(&mut v[0].a, ST_SPHERECIRCLE));
    settle(&mut v);
    for (i, (m, &k)) in v.iter().zip(&marks).enumerate() {
        let on: Vec<u32> = m.a.log[k..]
            .iter()
            .filter(|e| matches!(e.msg, Msg::PartySkillSphereCircle(_)))
            .map(|e| e.obj_id)
            .collect();
        assert_eq!(on, vec![ids[0]], "Sphere Circle: member {i}, on the target");
    }
    all_see(&v, "Sphere Circle paid", |p| {
        p.point == 3 - 2 * LINKATTACK_COST - SPHERECIRCLE_COST
    });
    // (the monster stays alive: killing it would give the party EXP the levels below start from)
    checks += 3;

    // the advanced party's levels: ((50 + level) * level / 13) * 10 EXP, 15 points each; the kills split by
    // contribution (the hitter's damage, the leader's blow the rest)
    must(gm::line(&mut v[3].a, FAR));
    must(gm::line(&mut v[0].a, "/plv 1 1"));
    settle(&mut v);
    let pv = party::view(&v[0].a);
    let mut model = PartyModel {
        advanced: true,
        level: pv.level,
        exp: pv.exp,
        point: pv.point,
    };
    assert_eq!((model.level, model.point), (1, 1), "/plv 1 1");
    let in_range = vec![true, true, true, false];
    let r = in_range.clone();
    let by_contribution = move |ps: &[Progress], hits: &[u32]| {
        let idx: Vec<usize> = (0..ps.len()).filter(|&i| r[i]).collect();
        let levels: Vec<i32> = idx.iter().map(|&i| ps[i].level as i32).collect();
        let h: Vec<u32> = idx.iter().map(|&i| hits[i]).collect();
        let f = f64::from(VOLT.exp as f32)
            * f64::from(reduce(VOLT.level, *levels.iter().max().unwrap()));
        let mut out = vec![None; ps.len()];
        for (k, g) in contribution_mode(f, &levels, &h, ps.len() as i32, VOLT.hp)
            .into_iter()
            .enumerate()
        {
            out[idx[k]] = g;
        }
        out
    };
    let (mut ec, mut pc) = (0, 0);
    for k in 0..4 {
        // the first kill with two attackers (the option bonus), then the leader alone
        let hitter = (k == 0).then_some(1);
        let (e, p) = check_kill(
            &mut v,
            VOLT,
            hitter,
            &by_contribution,
            &mut model,
            &in_range,
            &format!("advanced kill {}", k + 1),
        );
        ec += e;
        pc += p;
    }
    assert_eq!(
        (model.level, model.exp, model.point),
        (3, 10, 31),
        "advanced: 30 -> level 2 (+15), 90 of 80 -> level 3 (+15)"
    );
    checks += ec + pc;
    eprintln!("advanced: {checks} checks; party {model:?}");
    assert_eq!(checks, ADVANCED_CHECKS, "coverage moved");
}

/// A flat, empty 512 m square in memory: exact positions, which a walk to a drop in the field cannot give.
fn flat_world() -> flyff_game::Worlds {
    use flyff_game::world::{WorldCatalog, WorldStatic};
    use flyff_sim::collision::{CollisionWorld, InitialLands, WorldDesc};
    let desc = WorldDesc {
        mpu: 4,
        lands_w: 1,
        lands_h: 1,
        fly_allowed: false,
        housing: false,
    };
    let statics = std::sync::Arc::new(WorldStatic {
        folder: "flat".to_owned(),
        settings: flyff_data::worlds::WldSettings {
            size: (1, 1),
            ..Default::default()
        },
        mpu: 4,
        lands: (1, 1),
        size_units: (128, 128),
        collision: std::sync::Arc::new(CollisionWorld::new(desc, InitialLands::Missing).unwrap()),
        regions: Vec::new(),
        structures: Vec::new(),
        respawn_defs: Vec::new(),
        dyo: flyff_formats::dyo::DyoFile {
            records: Vec::new(),
            terminator: u32::MAX,
        },
    });
    let entry = (WorldId(1), "flat".to_owned(), statics);
    flyff_game::Worlds::from_catalog(&WorldCatalog::from_statics([entry]))
}

/// `IsValidArea( pMember, 32.0f )`: `fDist < fLength * fLength`, so a member at exactly 32 m gets nothing. Upstream's
/// own function (`share::in_range_of`, what the pickup asks) over objects at exact positions; it reads only an
/// object's place, so ground items stand in for the members.
#[test]
fn item_share_range_is_strict() {
    let mut worlds = flat_world();
    let origin = Vec3::new(100.0, 50.0, 100.0);
    let mut put = |at: Vec3| {
        let id = worlds
            .spawn_ground_item(
                WorldId(1),
                LayerId(0),
                at,
                0.0,
                ItemRecord::new(0, 1, 1, 0),
                GroundItemMeta::default(),
            )
            .unwrap();
        assert_eq!(worlds.store().core(id).unwrap().pos, at, "setup: in place");
        id
    };
    let picker = put(origin);
    // (what, offset, in range)
    let cases = [
        ("the picker itself", Vec3::ZERO, true),
        ("31.9 m", Vec3::new(31.9, 0.0, 0.0), true),
        ("32.0 m", Vec3::new(32.0, 0.0, 0.0), false),
        ("32.1 m", Vec3::new(32.1, 0.0, 0.0), false),
        // the height counts: 31.9 m away on the ground, 10 m up
        ("31.9 m and 10 m up", Vec3::new(31.9, 10.0, 0.0), false),
    ];
    let members: Vec<(CharacterId, Option<ObjId>)> = (1..)
        .zip(&cases)
        .map(|(c, (_, off, _))| (CharacterId(c), Some(put(origin + *off))))
        .collect();
    let got = share::in_range_of(worlds.store(), members, picker, share::SHARE_RANGE);
    for (c, (what, _, want)) in (1..).zip(&cases) {
        assert_eq!(
            got.iter().any(|(m, _)| *m == CharacterId(c)),
            *want,
            "{what}"
        );
    }
}

/// The monster items lying in the field, from Aibatts the leader kills.
#[derive(Default)]
struct Drops {
    seen: std::collections::BTreeSet<u32>,
    queue: Vec<(u32, u32)>,
    kills: u32,
}

impl Drops {
    /// The next one as (object id, item id), in the picker's view (kills until one lies: a Twinkle Stone drops at
    /// 10 % a kill; 300 kills miss it with a chance of 0.9^300, under one in 10^13).
    fn next(&mut self, v: &mut [Member<'_>], picker: usize) -> (u32, u32) {
        let data = v[0].a.host().data();
        while self.queue.is_empty() {
            assert!(self.kills < 300, "no monster item in {} kills", self.kills);
            let mark = v[picker].a.log.len();
            kill(v, AIBATT, None);
            self.kills += 1;
            for e in &v[picker].a.log[mark..] {
                if let Msg::SpawnItem(s) = &e.msg
                    && self.seen.insert(e.obj_id)
                    && let Some(it) = &s.item
                    && data
                        .items
                        .get(it.item_id)
                        .is_some_and(|p| p.item_kind1 != IK1_GOLD)
                {
                    self.queue.push((e.obj_id, it.item_id));
                }
            }
        }
        self.queue.remove(0)
    }
}

/// The picker walks onto the drop `(ground, item)`; returns the member that got it.
fn share(v: &mut [Member<'_>], picker: usize, (ground, item): (u32, u32), what: &str) -> usize {
    let marks: Vec<usize> = v.iter().map(|m| m.a.log.len()).collect();
    must(party::loot(&mut v[picker].a, ground));
    settle(v);
    let got: Vec<usize> = v
        .iter()
        .zip(&marks)
        .enumerate()
        .filter(|(_, (m, k))| {
            let me = m.a.obj_id;
            m.a.log[**k..].iter().any(|e| {
                (e.obj_id == 0 || e.obj_id == me)
                    && matches!(&e.msg, Msg::CreateItem(c) if c.item.as_ref().is_some_and(|i| i.item_id == item))
            })
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        got.len(),
        1,
        "{what}: exactly one member gets the item, got {got:?}"
    );
    eprintln!("{what}: item {item} -> member {}", got[0]);
    got[0]
}

#[test]
fn item_share_modes() {
    let Some(server) = start_retail() else { return };
    // Vagrants at the Aibatts' level: a kill drops for sure (gap <= 1), a Twinkle Stone now and then
    let mut v = party_of(
        &server,
        &[
            ("PtsLead", "/lv vagrant 1", JTYPE_BASE),
            ("PtsMate", "/lv vagrant 1", JTYPE_BASE),
            ("PtsPick", "/lv vagrant 1", JTYPE_BASE),
        ],
    );
    let picker = 2;
    let mut drops = Drops::default();
    let mut checks = 0_u32;

    // a new party: the finder mode, and the cursor at the leader. Nothing was picked up yet, so the first round robin
    // over [leader, mate, picker] gives the mate (a cursor on nobody would give the leader)
    all_see(&v, "a new party", |p| p.item_mode == 0);
    must(party::item_mode(&mut v[0].a, 1));
    settle(&mut v);
    all_see(&v, "item mode 1", |p| p.item_mode == 1);
    let it = drops.next(&mut v, picker);
    assert_eq!(
        share(&mut v, picker, it, "round robin, a new party"),
        1,
        "the first round robin of a new party goes to the member after the leader"
    );
    checks += 3;

    // the mode is the leader's to set, in any party (a normal party here): a member's request changes nothing, the
    // next item still goes round (the leader mode would give the leader)
    ignored(
        party::item_mode(&mut v[picker].a, 2),
        "item mode by a member",
    );
    let it = drops.next(&mut v, picker);
    assert_eq!(
        share(&mut v, picker, it, "round robin after a member's request"),
        picker,
        "still round robin after a member asked for the leader mode"
    );
    // the pickup reads the members' copy of the party (`PartyLink`), so the party itself is read too
    let mut probe = must(Actor::spawn(&server, "PtsProbe"));
    let pv = stored(&mut v, &mut probe);
    assert_eq!(
        pv.item_mode, 1,
        "the item mode after a member's request: {pv:?}"
    );
    checks += 3;

    // 2: the leader; the cursor moves to it, so round robin goes on with the mate (a cursor left at the picker would
    // give the leader)
    must(party::item_mode(&mut v[0].a, 2));
    settle(&mut v);
    let it = drops.next(&mut v, picker);
    assert_eq!(
        share(&mut v, picker, it, "leader mode"),
        0,
        "leader mode gives the leader"
    );
    must(party::item_mode(&mut v[0].a, 1));
    settle(&mut v);
    let it = drops.next(&mut v, picker);
    assert_eq!(
        share(&mut v, picker, it, "round robin after leader mode"),
        1,
        "the cursor moved to the leader in leader mode"
    );
    checks += 2;

    // 0: the picker; the cursor moves to it, so round robin wraps to the leader (a cursor left at the mate would give
    // the picker)
    must(party::item_mode(&mut v[0].a, 0));
    settle(&mut v);
    let it = drops.next(&mut v, picker);
    assert_eq!(
        share(&mut v, picker, it, "mode 0"),
        picker,
        "mode 0 gives the picker"
    );
    must(party::item_mode(&mut v[0].a, 1));
    settle(&mut v);
    let it = drops.next(&mut v, picker);
    assert_eq!(
        share(&mut v, picker, it, "round robin after mode 0"),
        0,
        "the cursor moved to the picker in mode 0, and round robin wraps"
    );
    checks += 2;

    // 2 with the leader more than 32 m from the picker: the picker
    must(party::item_mode(&mut v[0].a, 2));
    settle(&mut v);
    all_see(&v, "item mode 2", |p| p.item_mode == 2);
    let it = drops.next(&mut v, picker);
    must(gm::line(&mut v[0].a, FAR));
    settle(&mut v);
    assert_eq!(
        share(&mut v, picker, it, "leader mode, leader away"),
        picker,
        "leader mode with the leader out of range gives the picker"
    );
    checks += 2;

    eprintln!("item share: {checks} checks in {} kills", drops.kills);
    assert_eq!(checks, SHARE_CHECKS, "coverage moved");
}

/// The world member `m` is in now.
fn world_of(m: &mut Member<'_>) -> u32 {
    let me = m.a.obj_id;
    must(m.a.inspect_object(me)).world
}

/// `/teleport`s member `m` to (`x`, `z`) of `world` and returns where it then stands.
fn go(m: &mut Member<'_>, world: u32, (x, z): (u32, u32)) -> Vec3 {
    must(gm::line(&mut m.a, &format!("/teleport {world} {x} {z}")));
    must(m.a.wait_ticks(3));
    let me = m.a.obj_id;
    let d = must(m.a.inspect_object(me));
    assert_eq!(d.world, world, "setup: {} in world {world}", m.a.name);
    Vec3::new(d.x, d.y, d.z)
}

/// `IsValidArea` wants the same world: a member at the SAME coordinates in another world (so only the world tells them
/// apart) gets no EXP and no item, and gets both back in the party's world.
#[test]
fn another_world_gets_no_share() {
    let Some(server) = start_retail() else { return };
    let mut v = party_of(
        &server,
        &[
            ("PtwLead", "/lv vagrant 1", JTYPE_BASE),
            ("PtwAway", "/lv vagrant 1", JTYPE_BASE),
            ("PtwPick", "/lv vagrant 1", JTYPE_BASE),
        ],
    );
    let (away, picker) = (1, 2);
    let here: Vec<Vec3> = v.iter_mut().map(|m| go(m, MADRIGAL, SHARED_SPOT)).collect();
    settle(&mut v);
    must(party::item_mode(&mut v[0].a, 1));
    settle(&mut v);
    let mut drops = Drops::default();

    // the item: the mate in a dungeon world, the party in Madrigal. Round robin from the leader (the new party's
    // cursor) skips the mate
    let away_at = |v: &mut Vec<Member<'_>>| {
        let there = go(&mut v[away], OTHER_WORLD, SHARED_SPOT);
        for p in &here {
            assert!(
                (*p - there).length() < 16.0,
                "setup: {there:?} is within both ranges of {p:?} but for the world"
            );
        }
        settle(v);
    };
    away_at(&mut v);
    let it = drops.next(&mut v, picker);
    assert_eq!(
        share(&mut v, picker, it, "round robin, the mate in another world"),
        picker,
        "the item passes over the member in another world"
    );
    assert_eq!(
        world_of(&mut v[away]),
        OTHER_WORLD,
        "the mate was still away"
    );
    // the control: back in Madrigal it is the mate's turn again after the leader's
    go(&mut v[away], MADRIGAL, SHARED_SPOT);
    settle(&mut v);
    for want in [0, away] {
        let it = drops.next(&mut v, picker);
        assert_eq!(
            share(&mut v, picker, it, "round robin, back together"),
            want,
            "round robin over all three again"
        );
    }

    // the EXP: the control in one world, then the mate in the other world again: no `SetExperience` for it, and the
    // other two split the kill as a party of two. At level 50 the shares stay far below the level's `nLimitExp`
    // (63,915; at level 1 it is 16, and a split by two or by three would end at the same cap)
    for m in v.iter_mut() {
        must(gm::line(&mut m.a, "/lv Mercenary 50"));
        m.jtype = JTYPE_EXPERT;
    }
    settle(&mut v);
    let pv = party::view(&v[0].a);
    let mut model = PartyModel {
        advanced: false,
        level: pv.level,
        exp: pv.exp,
        point: pv.point,
    };
    for (in_range, what) in [
        (vec![true; 3], "one world"),
        (vec![true, false, true], "the mate in another world"),
    ] {
        if !in_range[away] {
            away_at(&mut v);
        }
        check_kill(
            &mut v,
            VOLT,
            None,
            by_level(VOLT, in_range.clone()),
            &mut model,
            &in_range,
            what,
        );
        let want = if in_range[away] {
            MADRIGAL
        } else {
            OTHER_WORLD
        };
        assert_eq!(world_of(&mut v[away]), want, "{what}: the mate's world");
    }
}
