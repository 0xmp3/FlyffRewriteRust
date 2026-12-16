//! Shop (open a Flaris vendor, buy, sell back, an open window blocks item use, close) and chat (say, whisper,
//! shout with a listener; refusals). VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use common::{must, start};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{chat, gm, items, shop, travel};

#[test]
fn buy_sell_and_a_blocking_window() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActShop"));
    must(gm::line(&mut a, "/gg 100000"));
    must(gm::line(&mut a, "/ci II_CHR_FOO_COO_REMANTIS 1"));
    // a Flaris vendor from the loaded data (the first by key that has wares)
    let data = server.handle().data();
    let mut vendors: Vec<_> = data
        .npcs
        .by_key
        .iter()
        .filter(|(k, n)| {
            k.to_ascii_lowercase().starts_with("mafl_")
                && n.vendor
                    .tabs
                    .iter()
                    .any(|t| !t.shop_items.is_empty() || !t.stock.is_empty())
        })
        .map(|(k, _)| k.clone())
        .collect();
    vendors.sort();
    let key = vendors.first().expect("a Flaris vendor").clone();
    let npc = travel::npc_of(&must(travel::to_npc(&mut a, &key)));
    let r = must(shop::open(&mut a, npc));
    eprintln!("{key}: {}", r.settled.data);
    let ware = *shop::wares(&a)
        .iter()
        .find(|w| w.num > 0)
        .expect("a ware in stock");

    let r = must(shop::buy(&mut a, ware.item_id, 1));
    assert_eq!(r.diff.items.get(&ware.item_id), Some(&1), "{}", r.to_json());
    let (g0, g1) = r.diff.value("gold").expect("no gold paid");
    assert!(g1 < g0, "{}", r.to_json());
    let bought = items::held(&a)
        .into_iter()
        .rfind(|h| h.item_id == ware.item_id)
        .unwrap();
    let r = must(shop::sell(&mut a, bought.obj_id, 1));
    let (s0, s1) = r.diff.value("gold").expect("no gold back");
    assert!(
        s1 > s0 && s1 < g0,
        "sold for more than it cost? {}",
        r.to_json()
    );

    // an open window blocks item use (TID_GAME_TRADELIMITUSING)
    let food = must(items::find(&a, "II_CHR_FOO_COO_REMANTIS", None)).obj_id;
    let e = items::use_item(&mut a, food).unwrap_err();
    assert!(e.why.contains("refused"), "{e}");
    must(shop::close(&mut a));
    must(items::use_item(&mut a, food));
    // closed: no window, no wares; buying is refused before anything is sent
    assert!(shop::wares(&a).is_empty(), "wares of a closed window");
    let e = shop::buy(&mut a, ware.item_id, 1).unwrap_err();
    assert!(e.why.contains("is one open"), "{e}");
}

#[test]
fn say_whisper_shout() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActTalk"));
    let mut b = must(Actor::spawn(&server, "ActHear"));
    let me = a.obj_id;

    let mb = b.log.len();
    must(chat::say(&mut a, "hello there"));
    must(b.drain());
    assert!(
        b.log[mb..].iter().any(|e| e.obj_id == me
            && matches!(&e.msg, Msg::ChatNtf(c) if c.text.contains("hello there"))),
        "b did not hear"
    );

    let mb = b.log.len();
    must(chat::whisper(&mut a, "ActHear", "psst"));
    must(b.drain());
    assert!(
        b.log[mb..]
            .iter()
            .any(|e| matches!(&e.msg, Msg::Whisper(w) if w.text == "psst" && w.from == "ActTalk")),
        "no whisper"
    );
    let e = chat::whisper(&mut a, "NobodyHere", "psst").unwrap_err();
    assert!(e.why.contains("ReturnSay"), "{e}");

    let e = chat::party(&mut a, "anyone?").unwrap_err();
    assert!(e.why.contains("ErrorParty"), "no party: {e}");

    // three paced lines in a row, and the same text again: none is dropped, no flood ban (two lines 700..1000 ms
    // apart would ban for 180 s)
    for line in ["one", "two", "three", "three"] {
        must(chat::say(&mut a, line));
    }
    let mb = b.log.len();
    must(chat::shout(&mut a, "sale at the fountain"));
    must(b.drain());
    assert!(
        b.log[mb..]
            .iter()
            .any(|e| matches!(&e.msg, Msg::Shout(s) if s.text.contains("sale at the fountain"))),
        "no shout"
    );
}
