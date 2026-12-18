//! Shop (open a Flaris vendor, buy, sell back, an open window blocks item use, close) and chat (say, whisper,
//! shout with a listener; refusals). VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::{must, start};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{chat, items, party, presets, shop, travel};
use serde_json::json;

#[test]
fn buy_sell_and_a_blocking_window() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActShop"));
    // gold and food (preset vagrant15)
    must(presets::apply(&mut a, "vagrant15"));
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

/// `chat.read`: the listener reads what was said to it (say, whisper, party) with the speaker and text, the read
/// mark moves, a reader can wait for an answer, and a server text arrives filled in with its TID name.
#[test]
fn chat_read_follows_a_conversation() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActSpeak"));
    let mut b = must(Actor::spawn(&server, "ActRead"));
    for x in [&mut a, &mut b] {
        must(presets::apply(x, "field"));
    }
    must(party::invite(&mut a, b.character.0));
    must(b.drain());
    must(party::accept(&mut b, a.character.0));
    // b has read nothing yet: drop what the setup brought (system lines of the presets)
    must(chat::read(&mut b, &chat::ReadQuery::default()));

    must(chat::say(&mut a, "hello there"));
    must(chat::whisper(&mut a, "ActRead", "psst"));
    must(chat::party(&mut a, "party time"));
    let r = must(chat::read(&mut b, &chat::ReadQuery::default()));
    eprintln!("b read: {r}");
    let heard: Vec<(String, String, String)> = r["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["kind"] != "system")
        .map(|l| {
            (
                l["kind"].as_str().unwrap().to_owned(),
                l["from"].as_str().unwrap().to_owned(),
                l["text"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let want = |k: &str, t: &str| (k.to_owned(), "ActSpeak".to_owned(), t.to_owned());
    assert_eq!(
        heard,
        vec![
            want("say", "hello there"),
            want("whisper", "psst"),
            want("party", "party time")
        ],
        "{r}"
    );
    // the read mark moved: nothing new
    let r = must(chat::read(&mut b, &chat::ReadQuery::default()));
    assert_eq!(r["lines"], json!([]), "{r}");
    // a read by kind leaves the mark: the say it skipped comes with the next plain read
    must(chat::say(&mut a, "one more"));
    must(chat::whisper(&mut a, "ActRead", "and a secret"));
    let r = must(chat::read(
        &mut b,
        &chat::ReadQuery {
            kinds: vec!["whisper".into()],
            ..Default::default()
        },
    ));
    assert_eq!(r["lines"].as_array().unwrap().len(), 1, "{r}");
    let r = must(chat::read(&mut b, &chat::ReadQuery::default()));
    let texts: Vec<_> = r["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(texts, ["one more", "and a secret"], "{r}");

    // a whisper to a character that exists but is offline: a labelled system line, not a blank chat line
    let mut gone = must(Actor::spawn(&server, "ActGone"));
    must(gone.leave());
    drop(gone);
    assert!(chat::whisper(&mut a, "ActGone", "hello?").is_err());
    let r = must(chat::read(
        &mut a,
        &chat::ReadQuery {
            kinds: vec!["system".into()],
            ..Default::default()
        },
    ));
    assert!(
        r["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["text"] == "the player is not online"),
        "{r}"
    );
    assert!(
        r["lines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["text"] != ""),
        "a blank line: {r}"
    );
    // the speaker sees its own lines marked mine
    let r = must(chat::read(
        &mut a,
        &chat::ReadQuery {
            kinds: vec!["party".into()],
            ..Default::default()
        },
    ));
    assert_eq!(r["lines"][0]["mine"], json!(true), "{r}");

    // waiting for an answer: a's line is sent but not settled; b's wait ticks the server until it arrives
    a.send(pb::client_envelope::Msg::ChatReq(pb::ChatReq {
        text: "/p are you there".into(),
        shortcut: false,
    }))
    .unwrap();
    let r = must(chat::read(
        &mut b,
        &chat::ReadQuery {
            from: Some("actspeak".into()),
            wait_ticks: 60,
            ..Default::default()
        },
    ));
    assert_eq!(r["lines"][0]["text"], json!("are you there"), "{r}");
    assert!(r["waited_ticks"].as_u64().unwrap() > 0, "{r}");

    // a server text, filled in: the same line twice in one tick is refused (TID_GAME_CHATSAMETEXT)
    for _ in 0..2 {
        a.send(pb::client_envelope::Msg::ChatReq(pb::ChatReq {
            text: "again".into(),
            shortcut: false,
        }))
        .unwrap();
    }
    must(a.wait_ticks(3));
    let r = must(chat::read(
        &mut a,
        &chat::ReadQuery {
            kinds: vec!["system".into()],
            ..Default::default()
        },
    ));
    let same = r["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["tid_name"] == "TID_GAME_CHATSAMETEXT")
        .unwrap_or_else(|| panic!("no same-text refusal: {r}"));
    let text = same["text"].as_str().unwrap();
    assert!(!text.is_empty() && text != "error", "{r}");
}
