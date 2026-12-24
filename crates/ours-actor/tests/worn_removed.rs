//! A worn item that the server destroys leaves the client's bag and the server's the same (B183).
//!
//! Retail V15: `CMover::RemoveItemId` (`_Common/Mover.cpp:4764-4769`) takes a worn item off into the first free bag slot
//! (`UnEquip`, `_Common/Item.h:571-597`) and empties it there; with a full bag it goes from the equipment slot. The web client
//! does the same when it is told (`applyEquip` and `applyUpdateItem`, `web/src/features/inventory/state.ts`).
//!
//! - A guild cloak goes when its owner leaves, is kicked or the guild is gone (`RemoveItemIK3`, `Mover.cpp:2349-2381`,
//!   called in `WORLDSERVER/DPCoreClient.cpp:1810` and `:1938`). With a full bag it stays, worn, and nobody is told.
//! - `/InvenClear` removes everything, worn or not (`_Interface/FuncTextCmd.cpp:118`, `UpdateItem(UI_NUM, 0)`).
//! - A right weapon that goes hands its place to the left one, but only when it came off into the bag: with a full bag
//!   `DoEquip` returns before that (`_Common/MoverEquip.cpp:890-899`, `:954-985`).
//!
//! Not covered: the browser client itself; worn items taken by a quest, an NPC or an exchange (the same `remove_item`); PK drops
//! (taken off first).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^worn_removed::/)'`.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common;

use common::client_bag::{ClientBag, fill, give, same_bag, told};
use common::guild::{found, gm, guild_of, level_to, set_gold};
use common::{must, start};
use flyff_common::defs::neuz::{PARTS_LWEAPON, PARTS_RWEAPON};
use flyff_common::rt::reply::reply_pair;
use flyff_game::admin::actions::items::RemoveItem;
use flyff_game::admin::{AdminQuery, AdminQueryResult, ContainerLoc};
use flyff_game::input::{AdminActor, AdminCmd, GameInput, OwnerVia};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as ClientMsg;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{guild, items, travel};
use ours_testkit::TestServer;
use std::net::{IpAddr, Ipv4Addr};

const SWORD: &str = "II_WEA_SWO_LONG";
const BOW: &str = "II_WEA_BOW_BOW15";
/// The cloak of logo 1.
const CLOAK: &str = "II_ARM_S_CLO_CLO_SYSCLOAK01";
/// `GetItemGuildBank`'s power.
const PF_ITEM: u32 = 0x10;

/// New items, looked at one by one (two of a kind would hide swapped slots).
fn new_items(a: &mut Actor<'_>, n: usize) {
    for item in [SWORD, BOW].into_iter().cycle().take(n) {
        let item = must(a.define(item));
        give(a, item, 1);
        same_bag(a);
    }
}

fn is_held(a: &Actor<'_>, id: u32) -> bool {
    items::held(a).iter().any(|h| h.obj_id == id)
}

/// The master `leo` has a cloak made; `who` takes it out of the guild's bank and wears it. Its storage id.
fn cloak<'s>(server: &'s TestServer, leo: &mut Actor<'s>, who: &mut Actor<'s>) -> u32 {
    let mark = leo.log.len();
    must(leo.send(ClientMsg::CreateGuildCloak(pb::CreateGuildCloak {})));
    must(leo.wait_ticks(3));
    let made = leo.log[mark..].iter().find_map(|e| match &e.msg {
        Msg::PutItemGuildBankNtf(n) => n.item.as_ref().map(|i| i.obj_id),
        _ => None,
    });
    must(guild::bank_open(who));
    must(guild::bank_get(who, made.expect("setup: no cloak"), 1, 1));
    // the client puts it into the bag by itself (no `CreateItem`); a new login shows it here
    let name = who.name.clone();
    must(who.leave());
    *who = must(Actor::spawn(server, &name));
    let id = must(items::find(who, CLOAK, Some(false))).obj_id;
    must(items::equip(who, id));
    id
}

#[derive(Clone, Copy, PartialEq)]
enum Gone {
    Leaves,
    Kicked,
    Disbanded,
}

/// Two members wear a guild cloak, one with free slots and one with a full bag.
fn out_of_the_guild(how: Gone) {
    let Some(server) = start() else { return };
    let mut leo = must(Actor::spawn(&server, "Leo"));
    let mut ann = must(Actor::spawn(&server, "Ann"));
    let mut dee = must(Actor::spawn(&server, "Dee"));
    let g = found(&mut leo, &mut ann, &mut dee, "Cloaks");
    level_to(&mut leo, g, 2);
    must(guild::logo(&mut leo, 1));
    set_gold(&mut leo, 20_000);
    must(guild::contribute(&mut leo, 20_000, false));
    must(guild::authority(
        &mut leo,
        [0xFF, PF_ITEM, PF_ITEM, PF_ITEM, PF_ITEM],
    ));
    for a in [&mut leo, &mut ann, &mut dee] {
        must(travel::to_npc(a, "MaFl_Juria"));
    }
    let free = cloak(&server, &mut leo, &mut ann);
    let full = cloak(&server, &mut leo, &mut dee);
    let sword = must(dee.define(SWORD));
    fill(&mut dee, sword);
    for a in [&mut ann, &mut dee] {
        same_bag(a);
    }
    must(leo.drain());
    let marks = (ann.log.len(), dee.log.len(), leo.log.len());
    match how {
        Gone::Leaves => {
            for a in [&mut ann, &mut dee] {
                let me = a.character.0;
                must(guild::remove(a, me));
            }
        }
        Gone::Kicked => {
            for who in [ann.character.0, dee.character.0] {
                must(guild::remove(&mut leo, who));
            }
        }
        Gone::Disbanded => {
            must(guild::destroy(&mut leo));
        }
    }
    for a in [&mut leo, &mut ann, &mut dee] {
        must(a.drain());
    }
    for who in [ann.character.0, dee.character.0] {
        assert_eq!(guild_of(&mut leo, who), None, "out of the guild");
    }

    // a free slot: the cloak is gone
    let off = format!("{free} off");
    assert_eq!(
        told(&ann, &ann, marks.0),
        [off.clone(), format!("{free} = 0")]
    );
    assert_eq!(told(&leo, &ann, marks.2), [off], "the others");
    assert!(!is_held(&ann, free));
    same_bag(&mut ann);
    new_items(&mut ann, 3);

    // a full bag: it stays, worn
    assert!(told(&dee, &dee, marks.1).is_empty());
    let held = must(items::find(&dee, CLOAK, Some(true)));
    assert_eq!(held.obj_id, full);
    same_bag(&mut dee);
}

#[test]
fn a_cloak_goes_when_its_owner_leaves() {
    out_of_the_guild(Gone::Leaves);
}

#[test]
fn a_cloak_goes_when_its_owner_is_kicked() {
    out_of_the_guild(Gone::Kicked);
}

#[test]
fn a_cloak_goes_with_the_guild() {
    out_of_the_guild(Gone::Disbanded);
}

/// A Blade with a sword in each hand: the right one's and the left one's storage id.
fn blade<'s>(server: &'s TestServer, name: &str) -> (Actor<'s>, u32, u32) {
    let mut a = must(Actor::spawn(server, name));
    gm(&mut a, "/lv blade 60");
    let sword = must(a.define(SWORD));
    // what a new character has in hand
    let bag = ClientBag::of(&a).worn();
    if let Some((_, item, _)) = bag.iter().find(|w| w.0 == PARTS_RWEAPON) {
        let mut held = items::held(&a).into_iter();
        let old = held.find(|h| h.worn && h.item_id == *item);
        must(items::unequip(&mut a, old.unwrap().obj_id));
    }
    let hands = [PARTS_RWEAPON, PARTS_LWEAPON].map(|part| {
        let id = give(&mut a, sword, 1);
        must(items::equip(&mut a, id));
        let worn = ClientBag::of(&a).worn();
        assert!(worn.contains(&(part, sword, 1)), "setup: {part}, {worn:?}");
        id
    });
    same_bag(&mut a);
    (a, hands[0], hands[1])
}

fn everything_goes(full: bool) {
    let Some(server) = start() else { return };
    let (mut a, _, _) = blade(&server, "Bea");
    if full {
        let bow = must(a.define(BOW));
        fill(&mut a, bow);
    }
    same_bag(&mut a);
    gm(&mut a, "/InvenClear");
    must(a.drain());
    assert!(items::held(&a).is_empty(), "{:?}", items::held(&a));
    same_bag(&mut a);
    new_items(&mut a, 4);
}

#[test]
fn inven_clear_with_free_slots() {
    everything_goes(false);
}

#[test]
fn inven_clear_with_a_full_bag() {
    everything_goes(true);
}

/// The admin console removes what `a` wears in `part`.
fn console_removes(a: &mut Actor<'_>, part: u32) {
    let character = a.character;
    let container = ContainerLoc::Equipment;
    let q = AdminQuery::Containers {
        character,
        container,
    };
    let AdminQueryResult::Container(worn) = must(a.query(q)) else {
        panic!("not a container")
    };
    let item = worn.items.iter().find(|i| i.obj_id == part).unwrap();
    let (reply, _rx) = reply_pair();
    let input = GameInput::Admin {
        cmd: AdminCmd::RemoveItem(RemoveItem {
            character,
            container,
            slot: part,
            serial: item.serial,
            count: 1,
        }),
        actor: AdminActor::Owner {
            via: OwnerVia::Local,
            remote: IpAddr::V4(Ipv4Addr::LOCALHOST),
        },
        reply,
    };
    a.host().game().send(input).unwrap();
    must(a.wait_ticks(3));
}

/// The right weapon of two is destroyed; the left one's part after it.
fn right_weapon_goes(full: bool, left_after: u32) {
    let Some(server) = start() else { return };
    let (mut a, right, left) = blade(&server, "Bea");
    let (sword, bow) = (must(a.define(SWORD)), must(a.define(BOW)));
    if full {
        fill(&mut a, bow);
        same_bag(&mut a);
    }
    let mark = a.log.len();
    console_removes(&mut a, PARTS_RWEAPON);
    assert_eq!(
        told(&a, &a, mark),
        [format!("{right} off"), format!("{right} = 0")]
    );
    assert!(!is_held(&a, right) && is_held(&a, left));
    same_bag(&mut a);
    let hands = |a: &Actor<'_>| -> Vec<u32> {
        let worn = ClientBag::of(a).worn().into_iter();
        worn.filter(|w| w.1 == sword).map(|w| w.0).collect()
    };
    assert_eq!(hands(&a), [left_after]);
    if !full {
        new_items(&mut a, 3);
    }
}

#[test]
fn the_left_weapon_takes_over() {
    right_weapon_goes(false, PARTS_RWEAPON);
}

#[test]
fn the_left_weapon_stays_with_a_full_bag() {
    right_weapon_goes(true, PARTS_LWEAPON);
}
