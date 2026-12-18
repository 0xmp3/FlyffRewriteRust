//! Presets and kits: `/preset` sets a whole character in one GM line (one tick), `/kit` gives items, both from
//! `content/presets.toml`; refusals name the failing step. VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and
//! `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::{must, start};
use ours_actor::Actor;
use ours_actor::systems::{gm, items, presets};

#[test]
fn a_preset_sets_a_whole_character_in_one_line() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActPre"));
    let r = must(presets::apply(&mut a, "merc30field"));
    eprintln!(
        "merc30field: {} ticks; {}",
        r.settled.ticks,
        r.diff.to_json()
    );
    let d = must(a.detail());
    assert_eq!((d.job, d.level), (1, 30), "job / level");
    assert_eq!((d.str, d.sta, d.dex, d.int), (60, 40, 40, 15), "stats");
    assert!(
        !d.skills.is_empty() && d.skills.iter().all(|s| s.level > 0),
        "skills: {:?}",
        d.skills
    );
    assert!(
        (d.x - 6922.0).abs() < 2.0 && (d.z - 2942.0).abs() < 2.0,
        "place: {} {}",
        d.x,
        d.z
    );
    let inv = must(a.inventory());
    assert_eq!(inv.gold, 100_000, "gold");
    let remantis = must(a.define("II_CHR_FOO_COO_REMANTIS"));
    assert_eq!(
        inv.items
            .iter()
            .filter(|i| i.item_id == remantis)
            .map(|i| i.num)
            .sum::<i32>(),
        20
    );
    // the Long Sword is worn (the client knows it too)
    let long = must(a.define("II_WEA_SWO_LONG"));
    assert!(
        items::held(&a).iter().any(|h| h.item_id == long && h.worn),
        "{:?}",
        items::held(&a)
    );
    // the GM line itself ran in one tick (the settle around it is the actor's)
    assert!(r.settled.ticks <= 3, "{} ticks", r.settled.ticks);

    // a kit on top
    let r = must(presets::kit(&mut a, "refine"));
    let ori = must(a.define("II_GEN_MAT_ORICHALCUM01"));
    assert_eq!(r.diff.items.get(&ori), Some(&99), "{}", r.to_json());

    // refusals: an unknown name lists the known ones; the list without a name
    let e = presets::apply(&mut a, "nosuch").unwrap_err();
    assert!(e.why.contains("merc30"), "{e}");
    let r = must(gm::line(&mut a, "/preset"));
    eprintln!("list: {}", r.settled.data);
    assert!(
        r.settled.data.to_string().contains("merc30field"),
        "{}",
        r.settled.data
    );
}

#[test]
fn every_preset_applies_on_vs19() {
    let Some(server) = start() else { return };
    for (i, name) in presets::names().into_iter().enumerate() {
        let mut a = must(Actor::spawn(&server, &format!("ActPre{i}")));
        let r = presets::apply(&mut a, &name);
        assert!(r.is_ok(), "{name}: {}", r.unwrap_err());
        must(a.leave());
    }
}

/// The user's play test (2026-12-16): `/preset fresh` left the character with nothing worn. Now it ends as a new
/// character starts: the same gear worn and the same bag items as a character made right now.
#[test]
fn fresh_is_a_new_character_again() {
    let Some(server) = start() else { return };
    let kit = |a: &Actor<'_>| {
        let mut worn: Vec<u32> = items::held(a)
            .iter()
            .filter(|h| h.worn)
            .map(|h| h.item_id)
            .collect();
        let mut bag: Vec<(u32, i32)> = items::held(a)
            .iter()
            .filter(|h| !h.worn)
            .map(|h| (h.item_id, h.num))
            .collect();
        worn.sort_unstable();
        bag.sort_unstable();
        (worn, bag)
    };
    let new = must(Actor::spawn(&server, "ActNew"));
    let (new_worn, new_bag) = kit(&new);
    assert!(
        !new_worn.is_empty(),
        "a new character wears its starter gear"
    );

    let mut a = must(Actor::spawn(&server, "ActFresh"));
    must(presets::apply(&mut a, "merc30field"));
    must(presets::apply(&mut a, "fresh"));
    let d = must(a.detail());
    assert_eq!((d.job, d.level), (0, 1), "a level-1 Vagrant");
    let (worn, bag) = kit(&a);
    assert_eq!(
        worn, new_worn,
        "worn gear after /preset fresh vs a new character"
    );
    assert_eq!(bag, new_bag, "bag after /preset fresh vs a new character");
    // the server agrees: everything worn is in the equipment, nothing else in the bag
    let server_bag: Vec<u32> = must(a.inventory())
        .items
        .iter()
        .map(|i| i.item_id)
        .collect();
    assert_eq!(server_bag.len(), new_bag.len(), "server bag {server_bag:?}");
}
