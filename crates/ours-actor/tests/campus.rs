//! Campus (test coverage plan, item 29): a master and a pupil, against retail V15's C++ (VS19 `Source`, `__CAMPUS`).
//!
//! Retail (`WORLDSERVER/CampusHelper.cpp`, `_Common/Campus.h`):
//! - `IsMasterLevel`: `GetLevel() >= MIN_MASTER_LEVEL` (91); `IsPupilLevel`: `GetJob() < MAX_EXPERT` (a Vagrant or a
//!   first job);
//! - `IsInviteAble`, a master inviting a pupil: `if( !IsCompleteCampusQuest( pRequest ) ) .. TID_GAME_TS_NOTQUEST`
//!   (`Campus.lua`: `SetQuest( "QUEST_SCE_MDRIGALTEACHER5" )`);
//! - `SetLevelUpReward` on each real level-up of the pupil: `GetReward( pUser->GetLevel() )` (`Campus.lua`
//!   `SetCampusReward( level, master, pupil )`: 15 1 1, 40 1 2, 60 1 2, 75 2 5) to the master and the pupil, and at
//!   `COMPLETE_PUPIL_LEVEL` (75) `SendRemoveCampusMember`: the pupil graduates and the campus ends.
//!
//! `Campus.lua` is read by this test. Stand-ins: `/lv` for the levels (it runs `InitLevel`: no level-up reward),
//! `/bq` + `/eq` for the master's quest, real kills of `MI_SKELWOLF` for each rewarded level-up (until the level
//! ticks over: one step).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^campus::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use ours_actor::Actor;
use ours_actor::systems::{campus, combat, gm, stats};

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
    let notquest = must(m.define("TID_GAME_TS_NOTQUEST"));
    let e = campus::invite(&mut m, p.character.0).unwrap_err();
    // exactly that text: a substring match would let tid 123 pass for 12 (review of item 29)
    assert!(e.why.ends_with(&format!("refused: tid {notquest}")), "{e}");

    // with it: invite, accept
    let q = must(m.define("QUEST_SCE_MDRIGALTEACHER5"));
    must(gm::line(&mut m, &format!("/bq {q}")));
    must(gm::line(&mut m, &format!("/eq {q}")));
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
