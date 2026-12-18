//! The combat module beyond melee: a job skill on a monster, death, revival at the lodestar. VS19 data; run with
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::{must, start};
use ours_actor::Actor;
use ours_actor::systems::{combat, presets};

/// B97: GM `/cn` by a mixed-case define (`MI_Toadrin01`, mover 1050 on VS19) spawns it: the GM lookup reads the
/// loaded data's defines (it upper-cased the token for the compiled VS22 table and spawned nothing, silently).
#[test]
fn cn_by_a_mixed_case_define() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActCnDef"));
    let id = must(a.define("MI_Toadrin01"));
    for line in ["/cn MI_Toadrin01 1 0", "/cn mi_toadrin01 1 0"] {
        let mark = a.log.len();
        must(a.gm(line));
        must(a.wait_ticks(5));
        let shown = a.log[mark..].iter().any(|e| {
            matches!(&e.msg, flyff_proto::pb::server_msg::Msg::SpawnNpc(s)
                if s.obj.as_ref().is_some_and(|o| o.index == id))
        });
        assert!(shown, "{line}: no mover {id} spawned");
    }
}

#[test]
fn skill_death_and_revive() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActSkill"));
    // a Mercenary 30 with every skill, in the field (the town's peace zone refuses attacks)
    must(presets::apply(&mut a, "merc30field"));
    let (ids, _) = must(combat::spawn(&mut a, "MI_AIBATT1", 1, false));
    let r = must(combat::use_skill(&mut a, "SI_MER_ONE_SPLMASH", ids[0]));
    eprintln!("skill: {} in {} ticks", r.settled.data, r.settled.ticks);
    assert!(
        r.settled.data["cast_seen"].as_bool().unwrap(),
        "{}",
        r.to_json()
    );
    let mp = r.diff.value("mp").or(r.diff.value("fp"));
    assert!(
        mp.is_some_and(|(b, a)| a < b),
        "the skill cost nothing: {}",
        r.to_json()
    );

    // a cast the server refuses (an attack skill at the caster itself) comes back as a refusal, not a timeout
    let me = a.obj_id;
    let e = combat::use_skill(&mut a, "SI_MER_ONE_SPLMASH", me).unwrap_err();
    assert!(e.why.contains("refused"), "{e}");

    // a skill the job does not have is refused before anything is sent
    let e = combat::use_skill(&mut a, "SI_MAG_FIRE_BOOMERANG", ids[0]).unwrap_err();
    assert!(e.why.contains("not in the job skills"), "{e}");

    let r = must(combat::die(&mut a));
    assert_eq!(
        r.diff.value("hp").map(|(_, h)| h),
        Some(0),
        "{}",
        r.to_json()
    );
    let r = must(combat::revive_lodestar(&mut a));
    eprintln!("revive: {}", r.diff.to_json());
    let hp = r.diff.value("hp").map(|(_, h)| h).unwrap_or(0);
    assert!(hp > 0, "no HP after the revival: {}", r.to_json());
    assert!(
        r.diff.moved.is_some(),
        "not moved to the lodestar: {}",
        r.to_json()
    );
}
