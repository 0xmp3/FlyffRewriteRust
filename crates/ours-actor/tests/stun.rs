//! A stun ends, whatever the client sent during it (B192).
//!
//! A stun has two parts: the state `OBJSTA_STUN` and the lock `MVRF_NOACTION`. The state takes the lock away once `CHS_STUN` is gone
//! (retail `_AIInterface/ActionMoverState.cpp:327`). Where something replaces the state during the stun, the lock stays for good: the
//! character stands, and takes no walk, swing or skill until it dies.
//!
//! Every stun of retail V15 is a skill's: `CMover::ApplyParam` (`_Common/MoverActEvent.cpp:263`) is the only caller of
//! `SetStun( TRUE )` and then sets `m_wStunCnt = 0`, so the stun ends with its buff, never by the count. A monster's stun (skill 227,
//! `SI_GEN_STONEHAND`, 5 % of the hits of `MI_ROCKMUSCLE1`) takes the same way. Here a buff NPC gives that skill: `character.inc` in an
//! overrides folder, everything else is retail's.
//!
//! What a client may send during a stun:
//! - a click (`DestPosReq`, `SetDestObjReq`): retail's carries no state (`CDPSrvr::OnPlayerDestPos`, `OnPlayerSetDestObj`), so the stun
//!   goes on, and the character walks when it ends;
//! - a report (`PlayerMoveState`): retail's server takes over its whole state (`OnPlayerBehavior` -> `ActionForceSet` ->
//!   `__ForceSetState( dwState )`). Only its client hides that: it is in the stun itself and sends the stun bit along. A report that was
//!   on its way when the stun began freezes a character there. Here the server keeps the stun: the owner's decision, more than retail.
//!
//! The client's half is tested on its simulation (`flyff_sim::client`, the code behind the WASM), with the two commands the TypeScript
//! (`web/src/game/combat/stun.ts`) gives it. That the TypeScript gives them is not tested: the web has no test runner.
//!
//! Not covered: a stun by a real monster's hit; two different stuns at once; a stun of a flying character; a change of world.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^stun::/)'`.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::ObjId;
use flyff_common::defs::attribute::{CHS_STUN, DST_CHRSTATE};
use flyff_common::defs::skill::SI_GEN_STONEHAND;
use flyff_common::math::Vec3;
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as ClientMsg;
use flyff_proto::pb::server_msg::Msg;
use flyff_sim::client::ClientSim;
use flyff_sim::client::commands::{AddMover, Cmd};
use flyff_sim::control::LocalOp;
use flyff_sim::types::{
    ANILOOP_LOOP, MTI_STAND, MoverKind, OBJMSG_ATK1, OBJMSG_STUN, OBJSTA_ACTION_ALL, OBJSTA_FMOVE,
    OBJSTA_JUMP_ALL, OBJSTA_STAND, OBJSTA_STUN,
};
use flyff_sim::{ActMsg, LandChunk, SimMoverParams, encode_chunk, wire};
use ours_actor::Actor;
use ours_actor::systems::{collecting, combat, gm, items, movement, travel};
use ours_testkit::TestServer;

/// The buff NPC that stuns.
const NPC: &str = "MaFl_Helper_ver12";
/// `dwSkillTime` of `SA_STONEHAND_STUN_L01`.
const STUN_MS: u32 = 3000;
/// The same in ticks (15 a second).
const STUN: u64 = 45;
/// Buffs end on a pass every 16 ticks.
const PASS: u64 = 16;

/// A server whose [`NPC`] gives a stun of 3 s, and nothing else, in place of its nine buffs. The server stops before the folder goes.
fn start() -> Option<(TestServer, tempfile::TempDir)> {
    start_with(&[])
}

/// [`start`] with more config keys.
fn start_with(keys: &[(&str, toml::Value)]) -> Option<(TestServer, tempfile::TempDir)> {
    let from = ours_testkit::needs_resource_vs19()?;
    let raw = std::fs::read(from.join("character.inc")).unwrap();
    assert!(
        raw.starts_with(&[0xff, 0xfe]),
        "character.inc is not UTF-16"
    );
    let units: Vec<u16> = raw[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let text = String::from_utf16(&units).unwrap();
    let at = text.find(NPC).expect("the buff NPC");
    let end = at + text[at..].find("SetImage").expect("its picture");
    let (buffs, rest): (Vec<&str>, Vec<&str>) = text[at..end]
        .split_inclusive('\n')
        .partition(|l| l.trim_start().starts_with("SetBuffSkill("));
    assert_eq!(buffs.len(), 9, "the NPC's buffs");
    let new = format!(
        "{}{}SetBuffSkill( SI_GEN_STONEHAND, 1, 1, 200, {STUN_MS} );\r\n\t\t{}",
        &text[..at],
        rest.concat(),
        &text[end..]
    );
    let bytes: Vec<u8> = std::iter::once(0xfeff)
        .chain(new.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("character.inc"), bytes).unwrap();
    let path = dir.path().display().to_string().replace('\\', "/");
    let mut all = vec![("paths.overrides_dir", toml::Value::String(path))];
    all.extend_from_slice(keys);
    let server = common::start_with(&all)?;
    Some((server, dir))
}

/// A fighter beside the NPC.
fn fighter<'a>(server: &'a TestServer, name: &str) -> Actor<'a> {
    let mut a = must(Actor::spawn(server, name));
    must(gm::line(&mut a, "/lv mercenary 60"));
    must(gm::line(&mut a, "/ci II_WEA_SWO_LONG 1"));
    must(a.wait_ticks(2));
    let sword = must(items::find(&a, "II_WEA_SWO_LONG", Some(false)));
    must(items::equip(&mut a, sword.obj_id));
    must(travel::to_npc(&mut a, NPC));
    a
}

/// The NPC stuns the actor, or makes its stun last 3 s from now; returns the tick. Only a new stun is told by `SetStun`, a renewed one
/// by its buff alone (retail `CCtrl::ApplySkill`, `_Common/Ctrl.cpp:1192`: `ApplyParam` only for a new buff).
fn stun(a: &mut Actor<'_>) -> u64 {
    let (me, mark) = (a.obj_id, a.log.len());
    must(a.send(ClientMsg::NpcBuff(pb::NpcBuff {
        character_key: NPC.to_owned(),
    })));
    must(a.wait_ticks(3));
    a.log[mark..]
        .iter()
        .find(|e| {
            matches!(&e.msg, Msg::SetSkillState(s)
                if s.target == me && s.buff_id == SI_GEN_STONEHAND && s.total_ms == STUN_MS)
        })
        .expect("no stun of 3 s from the NPC")
        .tick
}

/// Waits for the end of the stun (`ResetDestParam` of `CHS_STUN`, the end of its buff); returns the tick it was told in.
fn over(a: &mut Actor<'_>, mark: usize) -> u64 {
    let me = a.obj_id;
    for _ in 0..3 * STUN {
        must(a.tick());
        let end = a.log[mark..].iter().find(|e| {
            e.obj_id == me
                && matches!(&e.msg, Msg::ResetDestParam(r)
                    if r.dst == DST_CHRSTATE as i32 && r.adj as u32 & CHS_STUN != 0)
        });
        if let Some(e) = end {
            let tick = e.tick;
            must(a.wait_ticks(2));
            return tick;
        }
    }
    panic!("the stun never ended");
}

/// A report of the client: `state`, at the server's own position. `seq` counts up, else it is stale.
fn report(a: &mut Actor<'_>, reason: pb::MoveReason, state: u32) {
    let [x, y, z] = must(movement::position(a));
    let now = u32::try_from(a.now()).unwrap();
    must(a.send(ClientMsg::PlayerMoveState(pb::PlayerMoveState {
        reason: reason as i32,
        pos: Some(pb::Vec3 { x, y, z }),
        delta: Some(pb::Vec3::default()),
        state,
        motion: MTI_STAND,
        r#loop: ANILOOP_LOOP as i32,
        client_frame: (now + 1) * 4,
        seq: now,
        ..Default::default()
    })));
    must(a.wait_ticks(1));
}

/// The start of a click, as a client sends it that knows of no stun; `state` is what it says it is doing.
fn click_start(a: &mut Actor<'_>, state: u32) -> pb::ClientStamp {
    let [x, y, z] = must(movement::position(a));
    pb::ClientStamp {
        client_frame: u32::try_from((a.now() + 1) * 4).unwrap(),
        pos: Some(pb::Vec3 { x, y, z }),
        angle: 0.0,
        state,
        state_flags: 0,
    }
}

/// A click on the ground, `dx` metres east.
fn click_ground(a: &mut Actor<'_>, dx: f32, state: u32) {
    let start = click_start(a, state);
    let p = start.pos.unwrap();
    must(a.send(ClientMsg::DestPosReq(pb::DestPosReq {
        pos: Some(pb::Vec3 {
            x: p.x + dx,
            y: p.y,
            z: p.z,
        }),
        forward: true,
        start: Some(start),
    })));
    must(a.wait_ticks(1));
}

/// How far (x, z) it is from `from`.
fn moved(a: &mut Actor<'_>, from: [f32; 3]) -> f32 {
    let at = must(movement::position(a));
    (at[0] - from[0]).hypot(at[2] - from[2])
}

/// Walks 4 m in the first direction that is free; `false` when it goes nowhere.
fn walks(a: &mut Actor<'_>) -> bool {
    [(4.0, 0.0), (-4.0, 0.0), (0.0, 4.0), (0.0, -4.0)]
        .into_iter()
        .any(|(dx, dz)| {
            let [x, _, z] = must(movement::position(a));
            movement::walk_to(a, x + dx, z + dz).is_ok()
        })
}

/// It walks, and its swing lands. (Not a kill: the NPC stands in a safe zone, where a monster lets go of its attacker and heals.)
fn acts(a: &mut Actor<'_>) {
    assert!(walks(a), "frozen: it does not walk after the stun");
    let target = must(combat::spawn(a, "MI_AIBATT1", 1, false)).0[0];
    let (me, mark) = (a.obj_id, a.log.len());
    must(a.send(ClientMsg::MeleeAttackReq(pb::MeleeAttackReq {
        atk_msg: OBJMSG_ATK1,
        target,
        param2: 0,
        param3: 0,
    })));
    must(a.wait_ticks(30));
    let lands = a.log[mark..].iter().any(|e| {
        e.obj_id == target
            && match &e.msg {
                Msg::Damage(d) => d.attacker == me,
                Msg::MoverDeath(_) => true,
                _ => false,
            }
    });
    assert!(lands, "frozen: no swing after the stun");
}

/// The stun is told, lasts its time, and then the character is free: with nothing sent, the case that always worked.
#[test]
fn a_stun_ends() {
    let Some((server, _dir)) = start() else {
        return;
    };
    let mut a = fighter(&server, "Quiet");
    acts(&mut a);
    must(travel::to_npc(&mut a, NPC));
    let mark = a.log.len();
    let t = stun(&mut a);
    let me = a.obj_id;
    let told = a.log[mark..]
        .iter()
        .any(|e| e.obj_id == me && matches!(&e.msg, Msg::SetStun(s) if s.duration_ms == STUN_MS));
    assert!(told, "the client is not told of the stun");
    let end = over(&mut a, mark);
    assert!(
        (STUN..=STUN + PASS).contains(&(end - t)),
        "a stun of {} ticks",
        end - t
    );
    acts(&mut a);
}

/// A report without the stun does not end it; what else it says counts: a walker that stopped stands when the stun is over.
#[test]
fn a_report_during_a_stun_does_not_freeze() {
    let Some((server, _dir)) = start() else {
        return;
    };
    let mut a = fighter(&server, "Reporter");
    report(&mut a, pb::MoveReason::Moved, OBJSTA_FMOVE);
    let mark = a.log.len();
    stun(&mut a);
    report(&mut a, pb::MoveReason::Behavior, OBJSTA_STAND);
    report(&mut a, pb::MoveReason::Moved, OBJSTA_STAND);
    over(&mut a, mark);
    let from = must(movement::position(&mut a));
    must(a.wait_ticks(30));
    let drift = moved(&mut a, from);
    assert!(
        drift < 0.1,
        "it walked on {drift} m after its client had stopped"
    );
    acts(&mut a);
}

/// A click on the ground neither ends the stun nor its lock: it stands until the end, then walks there.
#[test]
fn a_click_on_the_ground_during_a_stun_does_not_freeze() {
    let Some((server, _dir)) = start() else {
        return;
    };
    let mut a = fighter(&server, "Clicker");
    let mark = a.log.len();
    stun(&mut a);
    let from = must(movement::position(&mut a));
    click_ground(&mut a, 5.0, OBJSTA_STAND);
    must(a.wait_ticks(20));
    assert!(moved(&mut a, from) < 0.1, "it walked in the stun");
    over(&mut a, mark);
    must(a.wait_ticks(30));
    assert!(
        moved(&mut a, from) > 1.0,
        "the click is lost after the stun"
    );
    acts(&mut a);
}

/// The same for a click on somebody.
#[test]
fn a_click_on_a_player_during_a_stun_does_not_freeze() {
    let Some((server, _dir)) = start() else {
        return;
    };
    let mut b = fighter(&server, "Target");
    assert!(walks(&mut b) && walks(&mut b), "the target stands apart");
    let mut a = fighter(&server, "Follower");
    let mark = a.log.len();
    stun(&mut a);
    let from = must(movement::position(&mut a));
    let start = click_start(&mut a, OBJSTA_STAND);
    must(a.send(ClientMsg::SetDestObjReq(pb::SetDestObjReq {
        target_obj_id: b.obj_id,
        range: 0.0,
        start: Some(start),
    })));
    must(a.wait_ticks(20));
    assert!(moved(&mut a, from) < 0.1, "it walked in the stun");
    over(&mut a, mark);
    must(a.wait_ticks(30));
    assert!(
        moved(&mut a, from) > 1.0,
        "the click is lost after the stun"
    );
    acts(&mut a);
}

/// A second stun before the first is over: held until the second ends, then free.
#[test]
fn a_renewed_stun_ends_once() {
    let Some((server, _dir)) = start() else {
        return;
    };
    let mut a = fighter(&server, "Twice");
    let mark = a.log.len();
    stun(&mut a);
    report(&mut a, pb::MoveReason::Moved, OBJSTA_STAND);
    must(a.wait_ticks(30));
    let second = stun(&mut a);
    report(&mut a, pb::MoveReason::Moved, OBJSTA_STAND);
    let end = over(&mut a, mark);
    assert!(
        end >= second + STUN,
        "it ended {} ticks after the second stun",
        end.saturating_sub(second)
    );
    acts(&mut a);
}

/// Death ends a stun, with a report before it too.
#[test]
fn death_ends_a_stun() {
    let Some((server, _dir)) = start() else {
        return;
    };
    let mut a = fighter(&server, "Mortal");
    stun(&mut a);
    report(&mut a, pb::MoveReason::Moved, OBJSTA_STAND);
    must(combat::die(&mut a));
    must(combat::revive_lodestar(&mut a));
    // nobody hits and is hit for 5 s after a revival
    must(a.wait_ticks(80));
    acts(&mut a);
}

/// A stun that is over does not come back with a late report, and that report does not touch a collecting begun since: its stop is
/// answered and the character walks after it, and until then it stands. (Two rounds: a click ends a collecting without its lock, B193.)
#[test]
fn a_late_report_does_not_free_a_collector() {
    let Some((server, _dir)) = start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "Digger"));
    must(gm::line(&mut a, "/lv vagrant 15"));
    for item in ["II_GEN_TOO_COL_NORMAL", "II_GEN_TOO_COL_NORMALBATTERY"] {
        must(gm::line(&mut a, &format!("/ci {item} 1")));
    }
    must(a.wait_ticks(2));
    let collector = must(items::find(&a, "II_GEN_TOO_COL_NORMAL", Some(false)));
    must(items::equip(&mut a, collector.obj_id));
    let battery = must(items::find(&a, "II_GEN_TOO_COL_NORMALBATTERY", Some(false)));
    must(items::use_item(&mut a, battery.obj_id));
    let ra = must(a.define("RA_COLLECTING"));
    let [left, top, right, bottom] = super::collecting::areas(ra)[0];
    let (x, z) = (f32::midpoint(left, right), f32::midpoint(top, bottom));
    must(gm::line(&mut a, &format!("/teleport 1 {x} {z}")));
    must(a.wait_ticks(5));

    must(collecting::start(&mut a));
    report(&mut a, pb::MoveReason::Moved, OBJSTA_STAND | OBJSTA_STUN);
    must(a.wait_ticks(2));
    must(collecting::stop(&mut a));
    assert!(walks(&mut a), "locked after the collecting");

    must(collecting::start(&mut a));
    let from = must(movement::position(&mut a));
    report(&mut a, pb::MoveReason::Moved, OBJSTA_STAND | OBJSTA_STUN);
    must(a.wait_ticks(2));
    click_ground(&mut a, 5.0, OBJSTA_STAND);
    must(a.wait_ticks(20));
    assert!(
        moved(&mut a, from) < 0.1,
        "a late report freed the collector"
    );
}

/// A Hero Knight that casts Drawing (`SI_KNT_HERO_DRAWING`, a cast of 22 s) on a monster and is stunned in it. A damage motion and
/// letting go of the target both end this cast, with `ClearState()`, which takes the stun state too and leaves the lock: retail's
/// `CMover::SetDamagedMotion` (`_Common/MoverAttack.cpp:2033`) and `CDPSrvr::OnSetTarget` (`WORLDSERVER/DPSrvr.cpp:4317`).
fn drawing(a: &mut Actor<'_>) -> u32 {
    must(gm::line(a, "/lv knight 129 2"));
    must(gm::line(a, "/skilllevelAll"));
    let skill = must(a.define("SI_KNT_HERO_DRAWING"));
    must(gm::line(a, &format!("/skilllevel {skill} 1")));
    must(a.wait_ticks(5));
    let target = must(combat::spawn(a, "MI_AIBATT1", 1, false)).0[0];
    let cast = must(combat::cast(a, skill, target, 10));
    assert_eq!(cast.settled.data["cast_seen"], true, "{}", cast.to_json());
    target
}

/// Monsters hit nobody in the NPC's safe zone (north of it ends at z 3184): the NPC stuns from farther away than retail's 32 m here.
#[test]
fn a_hit_in_the_cast_of_drawing_does_not_freeze() {
    let far = ("gameplay.npc_menu_range", toml::Value::Float(200.0));
    let Some((server, _dir)) = start_with(&[far]) else {
        return;
    };
    let mut a = fighter(&server, "Drawer");
    must(gm::line(&mut a, "/teleport 1 6971 3150"));
    must(a.wait_ticks(5));
    drawing(&mut a);
    // stunned before the monsters come, and again every second: the first hit falls into a stun and into the cast
    let me = a.obj_id;
    let (mark, from) = (a.log.len(), a.now());
    let hit = |a: &Actor<'_>| {
        a.log[mark..]
            .iter()
            .any(|e| e.obj_id == me && matches!(e.msg, Msg::Damage(_)))
    };
    stun(&mut a);
    must(combat::spawn(&mut a, "MI_ASURA01", 3, true));
    while !hit(&a) {
        assert!(a.now() - from < 18 * 15, "no hit during the cast");
        must(a.wait_ticks(12));
        if !hit(&a) {
            stun(&mut a);
        }
    }
    let mark = a.log.len();
    // it shall live to walk
    must(gm::line(&mut a, "/ud"));
    over(&mut a, mark);
    acts(&mut a);
}

#[test]
fn letting_go_in_the_cast_of_drawing_does_not_freeze() {
    let Some((server, _dir)) = start() else {
        return;
    };
    let mut a = fighter(&server, "LetsGo");
    let target = drawing(&mut a);
    let set = |a: &mut Actor<'_>, clear: u32| {
        must(a.send(ClientMsg::SetTargetReq(pb::SetTargetReq { target, clear })));
        must(a.wait_ticks(1));
    };
    set(&mut a, 0);
    let mark = a.log.len();
    stun(&mut a);
    set(&mut a, 1);
    over(&mut a, mark);
    acts(&mut a);
}

// ---- the client's simulation -------------------------------------------------------------------------------------------------------

const ME: ObjId = ObjId(7);

/// The browser's simulation: an empty flat land and the own character on it.
struct Client {
    sim: ClientSim,
    params: SimMoverParams,
}

impl Client {
    fn new() -> Self {
        let params = SimMoverParams::default_for(MoverKind::Player);
        let mut sim = ClientSim::new(&[0, 0, 1, 20]).unwrap();
        sim.set_world(&[1.0, 4.0, 1.0, 1.0, 0.0, 0.0]).unwrap();
        let land = LandChunk::empty(0, 0, 1, 1, 4, true);
        sim.load_chunk(0, 0, &encode_chunk(&land)).unwrap();
        let bounds =
            flyff_sim::bounds::ModelBounds::new(vec![("me.o3d".to_owned(), params.bounds)]);
        sim.load_model_bounds(&bounds.unwrap().encode()).unwrap();
        let me = AddMover {
            id: ME,
            kind: wire::KIND_PLAYER,
            is_active: true,
            mover_index: params.mover_index,
            model: (params.model_key.ot, params.model_key.index),
            skel_id: 0,
            pos: Vec3::new(256.0, 0.0, 256.0),
            angle: 0.0,
            angle_x: 0.0,
            state: 0,
            state_flags: 0,
            motion: u32::MAX,
            scale: 1.0,
        };
        assert!(sim.submit(Cmd::AddMover(me)).unwrap());
        assert!(sim.submit(Cmd::SetActive(ME)).unwrap());
        let mut c = Client { sim, params };
        c.keys(0, 30);
        c
    }

    /// `CHS_STUN` on or off, as `MoverParamsManager.setStunned` writes it.
    fn chr_state(&mut self, bits: u32) {
        self.params.chr_state = bits;
        let words = wire::params_to_words(&self.params, &[0]).unwrap().to_vec();
        assert!(self.sim.submit(Cmd::SetParams { id: ME, words }).unwrap());
    }

    /// `SetStun` of the server, `lag` frames old.
    fn stun(&mut self, lag: u64) {
        self.chr_state(CHS_STUN);
        let act = Cmd::Act {
            id: ME,
            frame: self.sim.frame() - lag,
            msg: ActMsg::new(OBJMSG_STUN),
            queue_if_busy: false,
        };
        assert!(self.sim.submit(act).unwrap());
    }

    /// Holds `buttons` for `n` frames; returns the state of every report it would send.
    fn keys(&mut self, buttons: u32, n: u32) -> Vec<u32> {
        let mut sent = Vec::new();
        for _ in 0..n {
            self.sim.local_input(&[buttons.cast_signed(), 0, 0, 1, 0]);
            self.sim.step(1);
            let r = self.sim.control().report;
            if r.bits != 0 {
                sent.push(r.state);
            }
        }
        sent
    }

    fn at(&self) -> Vec3 {
        self.sim.mover(ME).unwrap().sim.pos
    }

    fn state(&self) -> u32 {
        self.sim.mover(ME).unwrap().sim.act.state.bits()
    }

    fn walked(&self, from: Vec3) -> f32 {
        let at = self.at();
        (at.x - from.x).hypot(at.z - from.z)
    }

    /// Forward for a second.
    fn assert_walks(&mut self) {
        let from = self.at();
        self.keys(wire::input::UP, 60);
        assert!(self.walked(from) > 1.0, "the own character is frozen");
    }
}

/// `true` when every report says "stunned".
fn all_stunned(sent: &[u32]) -> bool {
    sent.iter().all(|s| s & OBJSTA_ACTION_ALL == OBJSTA_STUN)
}

/// The own character in a stun takes no key and no swing, and whatever it reports says so. The end frees it, and a click made
/// meanwhile is walked then. The stun arrives late, as over a real connection.
#[test]
fn the_client_holds_its_own_character() {
    use wire::input::{JUMP, LEFT, UP};
    let mut c = Client::new();
    c.assert_walks();
    // still running when the stun arrives
    c.stun(5);
    let from = c.at();
    let sent = c.keys(UP | LEFT | JUMP, 60);
    assert!(c.walked(from) < 0.1, "it walked {} m", c.walked(from));
    assert!(all_stunned(&sent), "reports without the stun: {sent:x?}");
    assert!(
        c.sim.local_act(OBJMSG_ATK1, [9, 0, 0, 0, 0]) <= 0,
        "a swing"
    );
    let dest = Vec3::new(from.x + 5.0, 0.0, from.z);
    let click = LocalOp::DestPos {
        pos: dest,
        forward: true,
    };
    assert!(c.sim.submit(Cmd::Local(click)).unwrap());
    let sent = c.keys(0, 30);
    assert!(all_stunned(&sent), "reports without the stun: {sent:x?}");
    assert!(c.walked(from) < 0.1, "the click walked in the stun");

    c.chr_state(0);
    c.keys(0, 60);
    assert_eq!(c.state() & OBJSTA_ACTION_ALL, 0, "still stunned");
    assert!(c.walked(from) > 1.0, "the click is lost");
    c.assert_walks();
}

/// A stun in the middle of a jump: the character lands and is free after it.
#[test]
fn a_stun_in_a_jump_ends() {
    let mut c = Client::new();
    c.keys(wire::input::JUMP, 1);
    c.keys(0, 5);
    assert_ne!(c.state() & OBJSTA_JUMP_ALL, 0, "not in a jump");
    c.stun(0);
    c.keys(wire::input::UP, 60);
    assert_eq!(c.state() & OBJSTA_ACTION_ALL, OBJSTA_STUN);
    c.chr_state(0);
    c.keys(0, 120);
    assert_eq!(
        c.state() & (OBJSTA_ACTION_ALL | OBJSTA_JUMP_ALL),
        0,
        "state {:#x}",
        c.state()
    );
    c.assert_walks();
}
