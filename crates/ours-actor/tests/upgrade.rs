//! The upgrade module (retail refine): refusals (worn, wrong material), refining to +3, then without protection a
//! failure destroys the sword, with a protection scroll a failure keeps it. Odds are the data's; the fixed seed
//! makes a run repeatable. VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use common::{must, start};
use ours_actor::systems::{gm, items, upgrade};
use ours_actor::{Actor, Outcome};

fn material(a: &Actor<'_>) -> u32 {
    must(items::find(a, "II_GEN_MAT_ORICHALCUM01", Some(false))).obj_id
}

/// Refines `sword` until it is +`to` (failures below +3 keep it).
fn refine_to(a: &mut Actor<'_>, sword: u32, to: u32) {
    for _ in 0..40 {
        if upgrade::level(a, sword) >= to {
            return;
        }
        let m = material(a);
        must(upgrade::refine(a, sword, m));
    }
    panic!("#{sword} not +{to} after 40 attempts");
}

#[test]
fn refine_protect_and_destroy() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActSmith"));
    // one line per sword (a count on a weapon gives one entry)
    must(gm::line(&mut a, "/ci II_WEA_SWO_WOODEN 1"));
    must(gm::line(&mut a, "/ci II_WEA_SWO_WOODEN 1"));
    must(gm::line(&mut a, "/ci II_GEN_MAT_ORICHALCUM01 99"));
    must(gm::line(&mut a, "/ci II_SYS_SYS_SCR_SMELPROT 20"));
    must(gm::line(&mut a, "/ci II_CHR_FOO_COO_REMANTIS 1"));
    let sword_id = must(a.define("II_WEA_SWO_WOODEN"));
    let held = items::held(&a);
    let worn = held
        .iter()
        .find(|h| h.worn && h.item_id == sword_id)
        .unwrap()
        .obj_id;
    let spare: Vec<u32> = held
        .iter()
        .filter(|h| !h.worn && h.item_id == sword_id)
        .map(|h| h.obj_id)
        .collect();
    assert_eq!(spare.len(), 2, "{held:?}");

    // refusals
    let e = {
        let m = material(&a);
        upgrade::refine(&mut a, worn, m)
    }
    .unwrap_err();
    assert!(e.why.contains("worn"), "{e}");
    let food = must(items::find(&a, "II_CHR_FOO_COO_REMANTIS", None)).obj_id;
    let e = upgrade::refine(&mut a, spare[0], food).unwrap_err();
    // a non-Orichalcum material on a weapon goes to the accessory/collector branch, which ignores a weapon:
    // silent (`item/upgrade/mod.rs` `enchant`)
    assert!(e.why.contains("refused silently"), "{e}");

    // one attempt: the material is used whatever the outcome
    let r = must({
        let m = material(&a);
        upgrade::refine(&mut a, spare[0], m)
    });
    let ori = must(a.define("II_GEN_MAT_ORICHALCUM01"));
    assert_eq!(r.diff.items.get(&ori), Some(&-1), "{}", r.to_json());

    // without protection: from +3 a failure destroys the sword
    refine_to(&mut a, spare[0], 3);
    let mut seen = Vec::new();
    loop {
        let r = must({
            let m = material(&a);
            upgrade::refine(&mut a, spare[0], m)
        });
        let Outcome::Done(w) = &r.settled.outcome else {
            unreachable!()
        };
        seen.push(w.clone());
        if w == "destroyed" {
            assert!(
                !items::held(&a).iter().any(|h| h.obj_id == spare[0]),
                "destroyed but still held"
            );
            break;
        }
        assert_eq!(
            w, "success",
            "a failure from +3 without protection must destroy: {seen:?}"
        );
        assert!(seen.len() < 12, "never failed: {seen:?}");
    }
    eprintln!("unprotected from +3: {seen:?}");

    // with protection: a failure keeps the sword and its level
    refine_to(&mut a, spare[1], 3);
    let mut seen = Vec::new();
    loop {
        let scroll = must(items::find(&a, "II_SYS_SYS_SCR_SMELPROT", Some(false))).obj_id;
        must(items::use_item(&mut a, scroll));
        let before = upgrade::level(&a, spare[1]);
        let r = must({
            let m = material(&a);
            upgrade::refine(&mut a, spare[1], m)
        });
        let Outcome::Done(w) = &r.settled.outcome else {
            unreachable!()
        };
        seen.push(format!("+{before} {w}"));
        if w == "failed" {
            assert_eq!(
                upgrade::level(&a, spare[1]),
                before,
                "a protected failure changed the level"
            );
            assert!(
                items::held(&a).iter().any(|h| h.obj_id == spare[1]),
                "protected but gone"
            );
            break;
        }
        assert_eq!(w, "success", "{seen:?}");
        assert!(seen.len() < 12, "never failed: {seen:?}");
        // the used protection buff is erased by the next buff pass (every 16 ticks, retail's
        // `(m_nCount & 15) == 0`); a new scroll before that is refused as an identical buff (TID_GAME_LIMITED_USE)
        must(a.wait_ticks(16));
    }
    eprintln!("protected from +3: {seen:?}");
}
