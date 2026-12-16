//! The items module: unequip and equip the starter sword, use food (HP back after a lodestar revival), drop on
//! the ground and pick it up again, and silent refusals. VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and
//! `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use common::{must, start};
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, items};

#[test]
fn equip_use_drop_and_pick_up() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActItem"));
    let held = items::held(&a);
    eprintln!("a new Vagrant holds {held:?}");
    let sword = *held
        .iter()
        .find(|h| h.worn)
        .expect("the starter sword is worn");

    let r = must(items::unequip(&mut a, sword.obj_id));
    assert!(
        !items::held(&a)
            .iter()
            .any(|h| h.worn && h.obj_id == sword.obj_id),
        "{}",
        r.to_json()
    );
    // unequipping it again: not worn any more
    assert!(items::unequip(&mut a, sword.obj_id).is_err());
    must(items::equip(&mut a, sword.obj_id));
    assert!(
        items::held(&a)
            .iter()
            .any(|h| h.worn && h.obj_id == sword.obj_id)
    );

    // food that heals (Remantis: DST_HP; Bullhams is a max-HP buff on VS19): HP back after a lodestar revival
    must(gm::line(&mut a, "/ci II_CHR_FOO_COO_REMANTIS 3"));
    let food = must(items::find(&a, "II_CHR_FOO_COO_REMANTIS", Some(false)));
    assert_eq!(food.num, 3, "{food:?}");
    must(combat::die(&mut a));
    must(combat::revive_lodestar(&mut a));
    let r = must(items::use_item(&mut a, food.obj_id));
    let (h0, h1) = r
        .diff
        .value("hp")
        .unwrap_or_else(|| panic!("food changed no HP: {}", r.to_json()));
    assert!(h1 > h0, "{}", r.to_json());
    assert_eq!(
        r.diff.items.get(&food.item_id),
        Some(&-1),
        "{}",
        r.to_json()
    );

    // drop needs `drop_item_remove` off (upstream's default destroys the item)
    let r = must(items::drop(&mut a, food.obj_id, 1));
    assert_eq!(
        r.settled.outcome,
        ours_actor::Outcome::Done("destroyed".to_owned()),
        "{}",
        r.to_json()
    );
    must(gm::line(&mut a, "/le 16 0"));
    let r = must(items::drop(&mut a, food.obj_id, 1));
    let ground = u32::try_from(r.settled.data["ground"].as_u64().expect("no ground item")).unwrap();
    assert!(
        items::find(&a, "II_CHR_FOO_COO_REMANTIS", None).is_err(),
        "the last one is gone from the bag"
    );
    let r = must(items::pick_up(&mut a, ground));
    assert_eq!(r.diff.items.get(&food.item_id), Some(&1), "{}", r.to_json());
    assert!(!a.in_view.contains(&ground), "still on the ground");
}
