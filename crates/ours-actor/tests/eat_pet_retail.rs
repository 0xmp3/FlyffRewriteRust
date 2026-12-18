//! The eat pet and the teleport (issue #56, B127): retail V15 against VS22's `__REACTIVATE_EATPET` /
//! `__IMPROVED_PETS`. Expectations from VS19's C++ (`Source`), never from upstream's port
//! (`flyff-game/src/item/pets/eat/*`):
//!
//! - `CMover::Replace` (`_Common/Mover.cpp:2239`, `#if __VER >= 15 // __REACTIVATE_EATPET`): `if( HasActivatedEatPet() )
//!   InactivateEatPet();` for every accepted teleport, near or far. Nothing in VS19 summons it again: the only
//!   re-summon is `CUser::Process` (`WORLDSERVER/User.cpp:553`), which needs a pet that still exists farther than
//!   32 m (`IsValidArea( pEatPet, 32 )`), and the teleport has already removed it. So in retail a teleport ends the
//!   pet; the owner summons it again by hand.
//! - VS22 (`_Common/Mover.cpp` `Replace` under `__IMPROVED_PETS`: `SetSavedEatPetId`; `_Common/World.cpp:1682`: after
//!   the replace `DoUseItem` of the saved pet): with `features.improved_pets` the pet comes back at the new place.
//!
//! Stand-ins, named: `/ci` (the pet item), `/teleport <world> <x> <z>` (a GM `Replace`, the same path as every
//! teleport): near and far in Madrigal, and a world change into the Flaris dungeon (`WI_DUNGEON_FL_MAS`, at the
//! camera point of its `DuFlMas.wld`, 849 / 686). Not covered: the 32 m re-summon without a teleport (no verb leaves a pet 32 m behind without one), and
//! `features.reactivate_eatpet`'s VS22 extras (NPC kill, Tele16 window), whose code #56 does not change.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^eat_pet_retail::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{gm, items, movement, presets};

/// The eat pet used (VS19 `propItem.txt`: `IK3_PET`, version 6).
const PET_ITEM: &str = "II_PET_DOG1";

/// How long the test waits for a re-summon that must (or must not) come: the eat-pet pass runs every tick, the
/// replace one tick later; 20 ticks is ample.
const WAIT: u32 = 20;

/// The world change's target: `WI_DUNGEON_FL_MAS` at the camera point of `World/DuFlMas/DuFlMas.wld`.
const DUNGEON: (&str, f32, f32) = ("WI_DUNGEON_FL_MAS", 849.0, 686.0);

/// The object ids of the movers of prop `link` that spawned for the actor since `mark`.
fn pet_spawns(a: &Actor<'_>, mark: usize, link: u32) -> Vec<u32> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::SpawnNpc(s) if s.obj.as_ref().is_some_and(|o| o.index == link) => Some(e.obj_id),
            _ => None,
        })
        .collect()
}

/// Whether the server still has object `id` (the admin inspection of the live world).
fn alive(a: &mut Actor<'_>, id: u32) -> bool {
    a.inspect_object(id).is_ok()
}

/// Grants the pet item, summons it and returns `(item obj id, pet mover prop, pet mover obj id)`.
fn summon(a: &mut Actor<'_>) -> (u32, u32, u32) {
    let held = match items::find(a, PET_ITEM, Some(false)) {
        Ok(h) => h,
        Err(_) => {
            must(gm::line(a, &format!("/ci {PET_ITEM} 1")));
            must(a.wait_ticks(2));
            must(items::find(a, PET_ITEM, Some(false)))
        }
    };
    let id = must(a.define(PET_ITEM));
    let link = a.host().data().item(id).expect("the pet's prop").link_kind;
    assert_ne!(link, 0, "{PET_ITEM} names its mover (dwLinkKind)");
    let mark = a.log.len();
    must(items::use_item(a, held.obj_id));
    must(a.wait_ticks(3));
    let spawned = pet_spawns(a, mark, link);
    assert_eq!(spawned.len(), 1, "one pet mover spawns on use: {spawned:?}");
    (held.obj_id, link, spawned[0])
}

/// A GM teleport to `(x, z)` of `world` (`/teleport world x z`, `CMover::Replace`).
fn teleport(a: &mut Actor<'_>, world: u32, x: f32, z: f32) {
    must(gm::line(a, &format!("/teleport {world} {x:.0} {z:.0}")));
    must(a.wait_ticks(3));
    let d = must(a.detail());
    let at = must(movement::position(a));
    assert!(
        d.world == world && (at[0] - x).abs() < 2.0 && (at[2] - z).abs() < 2.0,
        "the teleport to world {world} ({x}, {z}) arrived in world {} at {at:?}",
        d.world
    );
}

/// The three teleports of both tests: `(what, world, x, z)`, near (10 m) and far (200 m) in Madrigal from `start`,
/// then the world change.
fn targets(a: &Actor<'_>, start: [f32; 3]) -> Vec<(&'static str, u32, f32, f32)> {
    let dungeon = must(a.define(DUNGEON.0));
    vec![
        ("a near teleport", 1, start[0] + 10.0, start[2]),
        ("a far teleport", 1, start[0] + 200.0, start[2]),
        ("a world change", dungeon, DUNGEON.1, DUNGEON.2),
    ]
}

#[test]
fn a_teleport_dismisses_the_eat_pet_for_good() {
    let Some(server) = common::start_with(&[]) else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "PetWalker"));
    must(presets::apply(&mut a, "merc30field"));
    let start = must(movement::position(&mut a));

    // 1-3. a teleport 10 m away (inside 32 m: retail dismisses in `Replace` all the same), 200 m away (before #56
    // the 32 m check brought it back) and into another world: dismissed each time, and nothing re-summons it
    for (what, world, x, z) in targets(&a, start) {
        let (_, link, pet) = summon(&mut a);
        let mark = a.log.len();
        teleport(&mut a, world, x, z);
        must(a.wait_ticks(WAIT));
        assert!(
            !alive(&mut a, pet),
            "{what} dismisses the eat pet (Mover.cpp:2239)"
        );
        let back = pet_spawns(&a, mark, link);
        assert!(
            back.is_empty(),
            "retail does not summon the pet again after {what}: {back:?}"
        );
    }

    // 4. the owner can summon it again by hand
    let (_, _, again) = summon(&mut a);
    assert!(alive(&mut a, again), "the pet summoned again by hand");
}

#[test]
fn improved_pets_brings_it_back_after_a_teleport() {
    let Some(server) =
        common::start_with(&[("features.improved_pets", toml::Value::Boolean(true))])
    else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "PetKeeper"));
    must(presets::apply(&mut a, "merc30field"));
    let start = must(movement::position(&mut a));

    // VS22's `SavedEatPetId`: the pet is dismissed in `Replace` and used again after it, at the new place
    let (_, link, mut pet) = summon(&mut a);
    for (what, world, x, z) in targets(&a, start) {
        let mark = a.log.len();
        teleport(&mut a, world, x, z);
        must(a.wait_ticks(WAIT));
        assert!(!alive(&mut a, pet), "{what}: the old pet mover is gone");
        let back = pet_spawns(&a, mark, link);
        assert_eq!(
            back.len(),
            1,
            "{what}: with improved_pets the pet comes back once: {back:?}"
        );
        let new = back[0];
        assert!(alive(&mut a, new), "{what}: the new pet lives");
        let d = must(a.inspect_object(new));
        assert!(
            (d.x - x).abs() < 10.0 && (d.z - z).abs() < 10.0,
            "{what}: the pet came back at the owner ({}, {}), not at the old place",
            d.x,
            d.z
        );
        pet = new;
    }
}
