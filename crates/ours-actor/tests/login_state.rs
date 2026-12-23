//! A character logs in without an action, whatever it was doing when it left (B175, B176).
//!
//! The save keeps the action state (`characters.act_state`): a swing, a shot or a spell under way, a resurrection, death
//! itself. Nothing ends such a state after a login, as no motion runs then, and a character in one takes no walk and no
//! attack. (A player who logged out dead came back with HP at the revival point, and was still dead for the movement.)
//!
//! Retail saves and loads the state too (`_Database/DbManagerSave.cpp:52`, `DbManagerFun.cpp:1066`), but its login then
//! clears it: `CDPDatabaseClient::OnJoin` calls `ClearState` (`WORLDSERVER/DPDatabaseClient.cpp:855`), which resets every
//! action state (`_AIInterface/Action.cpp:147`). Of the flags only the sitting one goes, when the player sat
//! (`CAction::OnEndMoveState`): who logged out sitting stands, who logged out flying still flies. A character saved with 0 HP
//! gets all of it (`DPDatabaseClient.cpp:858`), else it would walk about without any.
//!
//! Every case checks first that the database really holds the state. The leave is the actor's immediate one, as after a
//! kick. Not covered: the browser client, a server crash, the second to fourth swing of a combo, a jump.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^login_state::/)'`.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common;

use common::{must, start};
use flyff_db::CharacterRow;
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as ClientMsg;
use flyff_proto::pb::server_msg::Msg;
use flyff_sim::types::{
    MTI_STAND, OBJMSG_ATK_MAGIC1, OBJMSG_ATK_RANGE1, OBJMSG_ATK1, OBJMSG_SITDOWN, OBJSTA_ATK_ALL,
    OBJSTA_ATK_CASTING1, OBJSTA_ATK_MAGIC1, OBJSTA_ATK_MAGICSKILL, OBJSTA_ATK_RANGE1, OBJSTA_ATK1,
    OBJSTA_DEAD, OBJSTA_DMG_ALL, OBJSTA_MOVE_ALL, OBJSTA_RESURRECTION, OBJSTA_SIT, OBJSTA_STAND,
    OBJSTAF_FLY, OBJSTAF_SIT,
};
use ours_actor::systems::{combat, gm, items, movement, stats};
use ours_actor::{Actor, Event, Host};
use ours_testkit::TestServer;

/// What a fighter does to its target.
#[derive(Clone, Copy)]
enum Attack {
    Swing,
    Shot,
    Wand,
    /// A skill, by its define.
    Skill(&'static str),
}

impl Attack {
    /// The job, its level and the weapon it takes.
    fn needs(self) -> (&'static str, &'static str) {
        match self {
            Attack::Swing => ("mercenary 45", "II_WEA_SWO_LONG"),
            Attack::Shot => ("acrobat 60", "II_WEA_BOW_BOW15"),
            Attack::Wand | Attack::Skill(_) => ("magician 60", "II_WEA_WAN_WAN15"),
        }
    }

    fn ask(self, a: &mut Actor<'_>, target: u32) {
        let msg = match self {
            Attack::Swing => ClientMsg::MeleeAttackReq(pb::MeleeAttackReq {
                atk_msg: OBJMSG_ATK1,
                target,
                param2: 0,
                param3: 0,
            }),
            Attack::Shot => ClientMsg::RangeAttackReq(pb::RangeAttackReq {
                atk_msg: OBJMSG_ATK_RANGE1,
                target,
                ..Default::default()
            }),
            Attack::Wand => ClientMsg::MagicAttackReq(pb::MagicAttackReq {
                atk_msg: OBJMSG_ATK_MAGIC1,
                target,
                ..Default::default()
            }),
            Attack::Skill(skill) => {
                let id = must(a.define(skill));
                let slot = combat::skill_slots(a).iter().position(|s| *s == id);
                ClientMsg::UseSkillReq(pb::UseSkillReq {
                    slot: u32::try_from(slot.expect("the skill")).unwrap(),
                    target,
                    ..Default::default()
                })
            }
        };
        must(a.send(msg));
    }
}

/// Puts on a new `define`.
fn wear(a: &mut Actor<'_>, define: &str, count: u32) {
    must(gm::line(a, &format!("/ci {define} {count}")));
    must(a.wait_ticks(2));
    let item = must(items::find(a, define, Some(false)));
    must(items::equip(a, item.obj_id));
}

/// A new character that can do `attack`.
fn fighter<'a>(server: &'a TestServer, name: &str, attack: Attack) -> Actor<'a> {
    let (job, weapon) = attack.needs();
    let mut a = must(Actor::spawn(server, name));
    must(gm::line(&mut a, &format!("/lv {job}")));
    must(gm::line(&mut a, "/skilllevelAll"));
    must(gm::line(&mut a, "/ud"));
    wear(&mut a, weapon, 1);
    if let Attack::Shot = attack {
        wear(&mut a, "II_WEA_SEC_ACR_ARROW", 500);
    }
    must(a.wait_ticks(5));
    a
}

fn monster(a: &mut Actor<'_>) -> u32 {
    must(combat::spawn(a, "MI_AIBATT1", 1, false)).0[0]
}

/// `attack` lands on a new monster.
fn attacks(a: &mut Actor<'_>, attack: Attack) {
    let target = monster(a);
    let (me, mark) = (a.obj_id, a.log.len());
    attack.ask(a, target);
    let lands = |e: &Event| {
        e.obj_id == target
            && match &e.msg {
                Msg::Damage(d) => d.attacker == me,
                Msg::MoverDeath(_) => true,
                _ => false,
            }
    };
    for _ in 0..90 {
        must(a.tick());
        if a.log[mark..].iter().any(lands) {
            return;
        }
    }
    panic!("the attack never landed");
}

fn walks(a: &mut Actor<'_>) {
    let [x, _, z] = must(movement::position(a));
    must(movement::walk_to(a, x + 5.0, z));
}

/// The character in the database.
fn saved(server: &TestServer, a: &Actor<'_>) -> CharacterRow {
    let (account, character) = (a.account, a.character);
    let load = move |c: &_| flyff_db::queries::load_character(c, account, character);
    server.persist().read_blocking(load).unwrap().row
}

/// Leaves, with `state` saved in the group of states `mask`, and comes back.
fn relog<'a>(server: &'a TestServer, mut a: Actor<'a>, mask: u32, state: u32) -> Actor<'a> {
    let name = a.name.clone();
    must(a.leave());
    let row = saved(server, &a);
    assert_eq!(row.act_state & mask, state, "saved: {:#x}", row.act_state);
    drop(a);
    let a = must(Actor::spawn(server, &name));
    assert!(a.rejoined);
    a
}

/// Leaves `ticks` ticks into `attack`, when the save holds `state`; then it walks and attacks as before.
fn left_in(attack: Attack, ticks: u32, state: u32) {
    let Some(server) = start() else { return };
    let into = |a: &mut Actor<'_>| {
        let target = monster(a);
        attack.ask(a, target);
        must(a.wait_ticks(ticks));
    };
    let mut a = fighter(&server, "Walker", attack);
    // it can do it at all
    attacks(&mut a, attack);
    must(a.wait_ticks(60));
    into(&mut a);
    let mut a = relog(&server, a, OBJSTA_ATK_ALL, state);
    walks(&mut a);
    must(a.wait_ticks(60));
    attacks(&mut a, attack);
    must(a.leave());
    // and without a step before it
    let mut b = fighter(&server, "Standing", attack);
    into(&mut b);
    let mut b = relog(&server, b, OBJSTA_ATK_ALL, state);
    must(b.wait_ticks(60));
    attacks(&mut b, attack);
}

#[test]
fn it_left_in_a_swing() {
    left_in(Attack::Swing, 4, OBJSTA_ATK1);
}

#[test]
fn it_left_in_a_bow_shot() {
    left_in(Attack::Shot, 1, OBJSTA_ATK_RANGE1);
}

#[test]
fn it_left_in_a_wand_attack() {
    left_in(Attack::Wand, 1, OBJSTA_ATK_MAGIC1);
}

#[test]
fn it_left_while_it_cast_a_spell() {
    let spell = Attack::Skill("SI_MAG_FIRE_BOOMERANG");
    left_in(spell, 1, OBJSTA_ATK_CASTING1);
}

#[test]
fn it_left_while_its_spell_went_off() {
    let spell = Attack::Skill("SI_MAG_FIRE_BOOMERANG");
    left_in(spell, 9, OBJSTA_ATK_MAGICSKILL);
}

/// Dead: the logout itself gives HP back and chooses the revival point, as in retail; the player comes back alive there.
#[test]
fn it_left_dead() {
    let Some(server) = start() else { return };
    let mut a = fighter(&server, "Deadone", Attack::Swing);
    must(gm::line(&mut a, "/noud"));
    let full = must(a.detail()).hp_max;
    must(combat::die(&mut a));
    must(a.wait_ticks(60));
    let mut a = relog(&server, a, OBJSTA_DMG_ALL, OBJSTA_DEAD);
    let row = saved(&server, &a);
    let d = must(a.detail());
    assert_eq!(d.hp, u32::try_from(row.hp).unwrap(), "HP as saved");
    // `SubDieDecExp`: 30 to 80 % of it
    assert!(
        (full * 3 / 10 - 1..=full * 8 / 10).contains(&d.hp),
        "{} of {full}",
        d.hp
    );
    walks(&mut a);
    attacks(&mut a, Attack::Swing);
}

#[test]
fn it_left_while_it_was_resurrected() {
    let Some(server) = start() else { return };
    let mut healer = must(Actor::spawn(&server, "Healer"));
    must(gm::line(&mut healer, "/lv assist 60"));
    must(gm::line(&mut healer, "/skilllevelAll"));
    wear(&mut healer, "II_WEA_CHEE_PLIM", 1);
    must(healer.wait_ticks(5));
    let mut a = fighter(&server, "Raised", Attack::Swing);
    must(gm::line(&mut a, "/noud"));
    must(combat::die(&mut a));
    let (mark, id) = (a.log.len(), a.obj_id);
    let skill = must(healer.define("SI_ASS_HEAL_RESURRECTION"));
    must(combat::cast(&mut healer, skill, id, 60));
    must(a.drain());
    let offered = |a: &Actor<'_>| {
        let offer = |e: &Event| matches!(e.msg, Msg::ResurrectionMessage(_));
        a.log[mark..].iter().any(offer)
    };
    for _ in 0..90 {
        if offered(&a) {
            break;
        }
        must(a.tick());
    }
    assert!(offered(&a), "no resurrection offered");
    must(a.send(ClientMsg::ResurrectionOk(pb::ResurrectionOk {})));
    must(a.wait_ticks(5));
    let mut a = relog(&server, a, OBJSTA_DMG_ALL, OBJSTA_RESURRECTION);
    assert!(must(a.detail()).hp > 0);
    walks(&mut a);
    attacks(&mut a, Attack::Swing);
}

/// Sitting: it stands after the login, as in retail, and walks at once.
#[test]
fn it_left_sitting() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "Sitter"));
    must(a.send(ClientMsg::MotionReq(pb::MotionReq {
        obj_msg: OBJMSG_SITDOWN,
    })));
    must(a.wait_ticks(60));
    // it came back and did nothing: it stands
    let mut a = relog(&server, a, OBJSTA_MOVE_ALL, OBJSTA_SIT);
    must(a.wait_ticks(30));
    must(a.leave());
    let row = saved(&server, &a);
    assert_ne!(row.act_state & OBJSTA_MOVE_ALL, OBJSTA_SIT, "still sitting");
    assert_eq!(row.act_state_flags & OBJSTAF_SIT, 0, "the flag");
    // from sitting to a walk at once
    let mut b = must(Actor::spawn(&server, "Walkoff"));
    must(b.send(ClientMsg::MotionReq(pb::MotionReq {
        obj_msg: OBJMSG_SITDOWN,
    })));
    must(b.wait_ticks(60));
    let mut b = relog(&server, b, OBJSTA_MOVE_ALL, OBJSTA_SIT);
    walks(&mut b);
}

/// Dead with 0 HP: a death in the guild war world is saved so, as its logout gives no HP back (`CUserMng::DestroyPlayer`);
/// a server that crashes while a dead player lies there leaves the same. Retail's login fills the HP
/// (`DPDatabaseClient.cpp:858`), and nothing is paid for that death.
#[test]
fn it_left_dead_with_no_hp() {
    let Some(server) = start() else { return };
    let mut a = fighter(&server, "Fallen", Attack::Swing);
    must(gm::line(&mut a, "/ok"));
    // some EXP to lose
    must(combat::hunt(&mut a, "MI_SKELWOLF", 3));
    must(a.wait_ticks(5));
    must(gm::line(&mut a, "/noud"));
    must(gm::line(&mut a, "/teleport 202 1405 1350"));
    must(a.wait_ticks(10));
    let before = saved_exp(&mut a);
    assert!(before.1 > 0, "no EXP: {before:?}");
    must(combat::die(&mut a));
    must(a.wait_ticks(30));
    let name = a.name.clone();
    must(a.leave());
    let row = saved(&server, &a);
    assert_eq!(row.hp, 0, "the logout gave HP back");
    assert_eq!(row.act_state & OBJSTA_DMG_ALL, OBJSTA_DEAD);
    drop(a);
    let mut a = must(Actor::spawn(&server, &name));
    let d = must(a.detail());
    assert_eq!(d.hp, d.hp_max, "full HP");
    assert_eq!(saved_exp(&mut a), before, "the EXP");
    walks(&mut a);
    attacks(&mut a, Attack::Swing);
}

/// Level and EXP.
fn saved_exp(a: &mut Actor<'_>) -> (u32, i64) {
    let p = stats::progress(a);
    (p.level, p.exp)
}

/// Flying: the flag stays, so it still flies at its height, and it can land.
#[test]
fn it_left_flying() {
    let Some(server) = start() else { return };
    let mut a = fighter(&server, "Flyer", Attack::Swing);
    must(gm::line(&mut a, "/ci II_RID_RID_STI_MAGIC 1"));
    must(a.wait_ticks(2));
    let ride = must(items::find(&a, "II_RID_RID_STI_MAGIC", Some(false)));
    // a ride is put on after its cast time
    must(a.send(ClientMsg::DoUseItem(pb::DoUseItem {
        data: ride.obj_id << 16,
        target: u32::MAX,
        part: -1,
    })));
    must(a.wait_ticks(120));
    // 60 m up, where the client says it is
    let [x, y, z] = must(movement::position(&mut a));
    let frame = u32::try_from(a.now() * 4).unwrap();
    must(a.send(ClientMsg::PlayerMoveState(pb::PlayerMoveState {
        reason: pb::MoveReason::Corr as i32,
        pos: Some(pb::Vec3 { x, y: y + 60.0, z }),
        delta: Some(pb::Vec3::default()),
        state: OBJSTA_STAND,
        state_flags: OBJSTAF_FLY,
        motion: MTI_STAND,
        motion_ex: -1,
        client_frame: frame,
        fly: Some(pb::FlyState::default()),
        seq: 1_000,
        ..Default::default()
    })));
    must(a.wait_ticks(5));
    let name = a.name.clone();
    must(a.leave());
    let row = saved(&server, &a);
    assert_ne!(row.act_state_flags & OBJSTAF_FLY, 0, "it never flew");
    assert!(row.pos[1] > y + 50.0, "it never went up: {}", row.pos[1]);
    drop(a);
    // The ride it wears lets it take off again at every tick, so the flag alone shows nothing. The height does: who
    // comes without the flag falls until then
    let mut a = must(Actor::spawn(&server, &name));
    must(a.wait_ticks(90));
    let [_, height, _] = must(movement::position(&mut a));
    assert!((height - row.pos[1]).abs() < 0.01, "it fell to {height}");
    let ride = must(items::find(&a, "II_RID_RID_STI_MAGIC", Some(true)));
    must(items::unequip(&mut a, ride.obj_id));
    must(a.wait_ticks(60));
    walks(&mut a);
    must(a.leave());
    let row = saved(&server, &a);
    assert_eq!(row.act_state_flags & OBJSTAF_FLY, 0, "it never landed");
}
