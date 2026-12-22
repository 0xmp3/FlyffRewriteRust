//! Campus (test coverage plan, item 29): a master and a pupil, against retail V15's C++ (VS19 `Source`, `__CAMPUS`).
//!
//! Retail (`WORLDSERVER/CampusHelper.cpp`, `_Common/Campus.h`):
//! - `IsMasterLevel`: `GetLevel() >= MIN_MASTER_LEVEL` (91); `IsPupilLevel`: `GetJob() < MAX_EXPERT` (a Vagrant or a
//!   first job);
//! - `IsInviteAble`, a master inviting a pupil: `if( !IsCompleteCampusQuest( pRequest ) ) .. TID_GAME_TS_NOTQUEST`
//!   (`Campus.lua`: `SetQuest( "QUEST_SCE_MDRIGALTEACHER5" )`);
//! - `IsInviteAble`'s other refusals, each to the requester, in this order: `pRequest->GetCampusPoint() < 0`
//!   `TID_GAME_TS_WANTMYTSP`; `pTarget->GetCampusPoint() < 0` `TID_GAME_TS_WANTYOURTSP`; a pupil who has a campus
//!   `TID_GAME_TS_ALREADY` with the PUPIL's name, whichever side asks; neither "a master asks a pupil" nor "a pupil
//!   asks a master" `TID_GAME_TS_NOTLEVEL`;
//! - `SetLevelUpReward` on each real level-up of the pupil: `GetReward( pUser->GetLevel() )` (`Campus.lua`
//!   `SetCampusReward( level, master, pupil )`: 15 1 1, 40 1 2, 60 1 2, 75 2 5) to the master and the pupil, and at
//!   `COMPLETE_PUPIL_LEVEL` (75) `SendRemoveCampusMember`: the pupil graduates and the campus ends.
//!
//! `Campus.lua` is read by this test. Stand-ins: `/lv` for the levels (it runs `InitLevel`: no level-up reward),
//! `/bq` + `/eq` for the master's quest, real kills of `MI_SKELWOLF` for each rewarded level-up (until the level
//! ticks over: one step), `/ucp` for the campus points (retail's `/UpdateCampusPoint`).
//!
//! Not covered (issue #101, "Later"): `TID_GAME_TS_FULLSTUDENT` and the pupil limit by points (41, 101);
//! `TID_GAME_TS_NOTQUEST` when the pupil asks; the invite checked again at the accept; the target declining
//! (`TID_GAME_TS_REFUSAL`); a removal by hand (-5 points, `TID_GAME_TS_BREAK`, the campus dissolving); the recovery
//! of negative points; the campus buffs; the death-level rule (a level lost and regained pays nothing); a master who
//! is offline when the pupil levels; that `/lv` paid nothing before level 15 (the check reads `(0, 0)`, as an unread
//! message would); a pupil who reaches 75 without the `/lv knight` stand-in; data without the campus quest
//! (`gameplay.campus_requires_quest`); a `CampusUpdate` without a campus (the actor ignores it).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^campus::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_common::rt::{Telemetry, reply_pair};
use flyff_data::GameData;
use flyff_db::PersistHandle;
use flyff_game::GameInput;
use flyff_game::input::{AdminActor, AdminCmd, OwnerVia};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{campus, combat, gm, stats};
use ours_actor::{Actor, Host};
use ours_testkit::TestServer;
use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

/// `Campus.lua`'s `SetCampusReward( level, master, pupil )` rows.
fn rewards() -> Vec<(u32, i32, i32)> {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("Campus.lua")).unwrap();
    String::from_utf8_lossy(&b)
        .lines()
        .filter_map(|l| {
            let l = l.split("--").next()?.trim();
            let args = l.strip_prefix("SetCampusReward")?.trim();
            let v: Vec<i64> = args
                .trim_matches(|c| c == '(' || c == ')')
                .split(',')
                .map(|x| x.trim().parse().unwrap())
                .collect();
            Some((v[0] as u32, v[1] as i32, v[2] as i32))
        })
        .collect()
}

/// One real level-up of `p` (from level `to - 1`): kills until the level ticks over (each kill is capped at the
/// level's `nLimitExp`, far below a level, so the step is exactly one).
fn level_up(p: &mut Actor<'_>, to: u32) -> u32 {
    assert_eq!(stats::progress(p).level, to - 1);
    let mut kills = 0;
    while stats::progress(p).level < to && kills < 400 {
        must(combat::hunt(p, "MI_SKELWOLF", 1));
        kills += 1;
    }
    must(p.wait_ticks(3));
    assert_eq!(
        stats::progress(p).level,
        to,
        "{kills} kills did not level to {to}"
    );
    kills
}

/// Completes the master's campus quest.
fn campus_quest(m: &mut Actor<'_>) {
    let q = must(m.define("QUEST_SCE_MDRIGALTEACHER5"));
    must(gm::line(m, &format!("/bq {q}")));
    must(gm::line(m, &format!("/eq {q}")));
}

/// Adds `n` campus points; the balance the client is told must be `want`.
fn add_points(a: &mut Actor<'_>, n: i32, want: i32) {
    must(gm::line(a, &format!("/ucp {n}")));
    assert_eq!(campus::view(a).points, want, "/ucp {n}");
}

/// The campus invites `a` was shown so far.
fn invites(a: &mut Actor<'_>) -> usize {
    must(a.drain());
    campus::view(a).invites.len()
}

/// `from` invites `to` and is refused with exactly `text` (quoting `name`); `to` is shown no invite.
fn refused(from: &mut Actor<'_>, to: &mut Actor<'_>, text: &str, name: Option<&str>) {
    let before = invites(to);
    let args: Vec<String> = name.iter().map(|n| format!("\"{n}\"")).collect();
    let e = match campus::invite(from, to.character.0) {
        Err(e) => e,
        Ok(r) => panic!("not refused, {text} expected: {:?}", r.settled),
    };
    assert_eq!(
        e.why,
        format!("character {}: refused: {text} {args:?}", to.character.0),
        "{e}"
    );
    must(to.wait_ticks(2));
    assert_eq!(invites(to), before, "{text}: the invite went out anyway");
}

/// The control: `from` invites `to`, who is shown that invite.
fn invited(from: &mut Actor<'_>, to: &mut Actor<'_>) {
    let before = invites(to);
    must(campus::invite(from, to.character.0));
    assert_eq!(invites(to), before + 1, "no invite shown");
    assert_eq!(campus::view(to).invites[0], from.character.0);
}

#[test]
fn invite_refused_for_negative_points() {
    let Some(server) = common::start_with(&[]) else {
        return;
    };
    let mut m = must(Actor::spawn(&server, "PtsMaster"));
    let mut p = must(Actor::spawn(&server, "PtsPupil"));
    must(gm::line(&mut m, "/lv knight 95"));
    must(gm::line(&mut p, "/lv vagrant 14"));
    campus_quest(&mut m);
    invited(&mut m, &mut p);
    invited(&mut p, &mut m);

    // the master one point below zero: "my" points when he asks, "your" points when he is asked
    add_points(&mut m, -1, -1);
    refused(&mut m, &mut p, "TID_GAME_TS_WANTMYTSP", None);
    refused(&mut p, &mut m, "TID_GAME_TS_WANTYOURTSP", None);
    // both below zero: the requester's own come first
    add_points(&mut p, -1, -1);
    refused(&mut m, &mut p, "TID_GAME_TS_WANTMYTSP", None);
    // only the pupil
    add_points(&mut m, 1, 0);
    refused(&mut m, &mut p, "TID_GAME_TS_WANTYOURTSP", None);
    refused(&mut p, &mut m, "TID_GAME_TS_WANTMYTSP", None);
    // 0 is enough
    add_points(&mut p, 1, 0);
    invited(&mut m, &mut p);
    invited(&mut p, &mut m);
}

#[test]
fn invite_refused_for_a_pupil_with_a_campus() {
    let Some(server) = common::start_with(&[]) else {
        return;
    };
    let mut m = must(Actor::spawn(&server, "HasMaster"));
    let mut other = must(Actor::spawn(&server, "HasOther"));
    let mut p = must(Actor::spawn(&server, "HasPupil"));
    let mut free = must(Actor::spawn(&server, "HasFree"));
    for a in [&mut m, &mut other] {
        must(gm::line(a, "/lv knight 95"));
        campus_quest(a);
    }
    for a in [&mut p, &mut free] {
        must(gm::line(a, "/lv vagrant 14"));
    }
    // without a campus the pupil is invited, and invites
    invited(&mut other, &mut p);
    invited(&mut p, &mut other);

    invited(&mut m, &mut p);
    must(campus::accept(&mut p, m.character.0));
    let id = campus::view(&p).id;
    assert_ne!(id, 0);

    // with one: refused both ways, the text names the pupil both times
    refused(&mut other, &mut p, "TID_GAME_TS_ALREADY", Some("HasPupil"));
    refused(&mut p, &mut other, "TID_GAME_TS_ALREADY", Some("HasPupil"));
    let v = campus::view(&p);
    assert_eq!((v.id, v.master), (id, m.character.0), "the campus changed");
    // negative points are named before the campus, both ways
    add_points(&mut p, -1, -1);
    refused(&mut other, &mut p, "TID_GAME_TS_WANTYOURTSP", None);
    refused(&mut p, &mut other, "TID_GAME_TS_WANTMYTSP", None);
    // the same master with a pupil who has none, both ways
    invited(&mut other, &mut free);
    invited(&mut free, &mut other);
}

#[test]
fn invite_refused_by_level_and_job() {
    let Some(server) = common::start_with(&[]) else {
        return;
    };
    let mut m = must(Actor::spawn(&server, "LvMaster"));
    let mut p = must(Actor::spawn(&server, "LvPupil"));
    must(gm::line(&mut m, "/lv knight 91"));
    must(gm::line(&mut p, "/lv vagrant 14"));
    campus_quest(&mut m);
    invited(&mut m, &mut p);

    // MIN_MASTER_LEVEL is 91
    must(gm::line(&mut m, "/lv knight 90"));
    refused(&mut m, &mut p, "TID_GAME_TS_NOTLEVEL", None);
    refused(&mut p, &mut m, "TID_GAME_TS_NOTLEVEL", None);
    // negative points are named before the level, both ways
    add_points(&mut p, -1, -1);
    refused(&mut m, &mut p, "TID_GAME_TS_WANTYOURTSP", None);
    refused(&mut p, &mut m, "TID_GAME_TS_WANTMYTSP", None);
    add_points(&mut p, 1, 0);
    must(gm::line(&mut m, "/lv knight 91"));
    invited(&mut m, &mut p);
    invited(&mut p, &mut m);

    // a pupil's job is below MAX_EXPERT: a Mercenary and a Magician (the last first job in play) are, a Knight is not
    must(gm::line(&mut p, "/lv knight 60"));
    refused(&mut m, &mut p, "TID_GAME_TS_NOTLEVEL", None);
    refused(&mut p, &mut m, "TID_GAME_TS_NOTLEVEL", None);
    for job in ["mercenary", "magician"] {
        must(gm::line(&mut p, &format!("/lv {job} 60")));
        invited(&mut m, &mut p);
        invited(&mut p, &mut m);
    }
}

/// The test server, but while `on` every message sent to the game has another one queued in front of it: the
/// character `who` types `/campusinvite Nobody`, whose answer (`TID_DIAG_0060`) has nothing to do with the rules of
/// an invite. So that text comes before the answer to the message, in the same tick.
struct Chatty<'s> {
    server: &'s TestServer,
    who: &'static str,
    on: Cell<bool>,
}

impl Host for Chatty<'_> {
    fn game(&self) -> flume::Sender<GameInput> {
        let game = self.server.game();
        if self.on.get() {
            let (reply, _) = reply_pair();
            game.send(GameInput::Admin {
                cmd: AdminCmd::RunLine {
                    line: "/campusinvite Nobody".to_owned(),
                    as_character: Some(self.who.to_owned()),
                },
                actor: AdminActor::Owner {
                    via: OwnerVia::Local,
                    remote: IpAddr::V4(Ipv4Addr::LOCALHOST),
                },
                reply,
            })
            .unwrap();
        }
        game
    }

    fn persist(&self) -> PersistHandle {
        self.server.persist()
    }

    fn data(&self) -> Arc<GameData> {
        self.server.data()
    }

    fn telemetry(&self) -> Arc<Telemetry> {
        self.server.telemetry()
    }

    fn tick(&self) -> Result<u64, String> {
        Host::tick(self.server)
    }
}

/// The verb `campus.invite`: another text in its window is not a refusal, and does not hide one.
#[test]
fn invite_verb_tells_a_refusal_from_another_text() {
    let Some(server) = common::start_with(&[]) else {
        return;
    };
    let host = Chatty {
        server: &server,
        who: "TxtMaster",
        on: Cell::new(false),
    };
    let mut m = must(Actor::spawn(&host, "TxtMaster"));
    let mut p = must(Actor::spawn(&server, "TxtPupil"));
    must(gm::line(&mut m, "/lv knight 95"));
    must(gm::line(&mut p, "/lv vagrant 14"));
    campus_quest(&mut m);
    let other = must(m.define("TID_DIAG_0060"));
    let shown = format!("tid {other} ");

    let before = invites(&mut p);
    host.on.set(true);
    let r = must(campus::invite(&mut m, p.character.0));
    host.on.set(false);
    // the other text really came while the verb waited
    let texts = r.settled.data["texts"].as_array().unwrap();
    assert!(
        texts
            .iter()
            .any(|t| t.as_str().is_some_and(|t| t.starts_with(&shown))),
        "{texts:?}"
    );
    assert_eq!(invites(&mut p), before + 1, "no invite shown");

    add_points(&mut p, -1, -1);
    host.on.set(true);
    refused(&mut m, &mut p, "TID_GAME_TS_WANTYOURTSP", None);
    host.on.set(false);
    // the refusal was the last text, and the other one came right before it, in the same tick
    let refusal = must(m.define("TID_GAME_TS_WANTYOURTSP"));
    let texts: Vec<(u64, u32)> = m
        .log
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some((e.tick, t.tid as u32)),
            _ => None,
        })
        .collect();
    let (tick, last) = *texts.last().unwrap();
    assert_eq!(last, refusal, "{texts:?}");
    assert_eq!(texts[texts.len() - 2], (tick, other), "{texts:?}");
}

#[test]
fn master_pupil_rewards_and_graduation() {
    let Some(server) = common::start_with(&[]) else {
        return;
    };
    let mut m = must(Actor::spawn(&server, "CampMaster"));
    let mut p = must(Actor::spawn(&server, "CampPupil"));
    must(gm::line(&mut m, "/lv knight 95"));
    must(gm::line(&mut p, "/lv vagrant 14"));
    must(gm::line(&mut p, "/ok"));
    let table = rewards();
    assert_eq!(table.len(), 4, "{table:?}");

    // without the campus quest the master is refused (TID_GAME_TS_NOTQUEST)
    refused(&mut m, &mut p, "TID_GAME_TS_NOTQUEST", Some("CampMaster"));

    // with it: invite, accept
    campus_quest(&mut m);
    must(campus::invite(&mut m, p.character.0));
    must(p.drain());
    assert_eq!(
        campus::view(&p).invites.first(),
        Some(&m.character.0),
        "no invite"
    );
    must(campus::accept(&mut p, m.character.0));
    must(m.drain());
    let (vm, vp) = (campus::view(&m), campus::view(&p));
    assert!(vm.id != 0 && vm.id == vp.id, "{vm:?} {vp:?}");
    assert_eq!(vm.master, m.character.0);

    // each rewarded level, reached by a real level-up (the levels between by /lv, which pays nothing)
    let (mut want_m, mut want_p) = (0, 0);
    for &(level, rm, rp) in &table {
        match level {
            15 => {}
            40 | 60 => {
                must(gm::line(&mut p, &format!("/lv mercenary {}", level - 1)));
            }
            _ => {
                must(gm::line(&mut p, &format!("/lv knight {}", level - 1)));
            }
        }
        must(p.drain());
        must(m.drain());
        let (bm, bp) = (campus::view(&m).points, campus::view(&p).points);
        assert_eq!(
            (bm, bp),
            (want_m, want_p),
            "/lv paid campus points before {level}"
        );
        let kills = level_up(&mut p, level);
        must(m.drain());
        want_m += rm;
        want_p += rp;
        let (am, ap) = (campus::view(&m).points, campus::view(&p).points);
        eprintln!(
            "pupil level {level} ({kills} kills): master {bm} -> {am} (retail {want_m}), pupil {bp} -> {ap} (retail {want_p})"
        );
        assert_eq!((am, ap), (want_m, want_p), "the rewards of level {level}");
    }
    // graduation at 75: the campus ends for both
    must(p.drain());
    must(m.drain());
    assert_eq!(campus::view(&p).id, 0, "the pupil did not graduate at 75");
    assert_eq!(campus::view(&m).id, 0, "the master's campus did not end");
    // graduation charges nothing (retail's REMOVE_CAMPUS_POINT is only for a removal by hand)
    assert_eq!(
        (campus::view(&m).points, campus::view(&p).points),
        (want_m, want_p),
        "points changed by the graduation"
    );
}
