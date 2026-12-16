//! Two actors: a party (invite, accept, a kill whose EXP both get, leave) and a trade (food for gold; a cancelled
//! one). VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use common::{must, start};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, items, party, trade};

/// `true` when `a` (drained first) received a message matching `f` since `mark`.
fn saw(a: &mut Actor<'_>, mark: usize, f: impl Fn(&ours_actor::Event) -> bool) -> bool {
    must(a.drain());
    a.log[mark..].iter().any(f)
}

#[test]
fn party_shares_a_kill() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActLead"));
    let mut b = must(Actor::spawn(&server, "ActMate"));
    // both in the field (no fights in town), side by side
    let field = must(a.find("Aibatt"))
        .into_iter()
        .find(|h| h.world == 1)
        .unwrap();
    for x in [&mut a, &mut b] {
        must(gm::line(x, &format!("/teleport 1 {} {}", field.x, field.z)));
    }
    let mb = b.log.len();
    must(party::invite(&mut a, b.character.0));
    assert!(
        saw(&mut b, mb, |e| matches!(e.msg, Msg::PartyRequest(_))),
        "b got no invite"
    );
    let ma = a.log.len();
    let r = must(party::accept(&mut b, a.character.0));
    assert!(r.diff.value("party").is_some(), "{}", r.to_json());
    assert!(
        saw(
            &mut a,
            ma,
            |e| matches!(&e.msg, Msg::PartyMember(p) if p.party.is_some())
        ),
        "a not told"
    );

    // a kills; b, near by, gets EXP from it too
    let mb = b.log.len();
    must(combat::hunt(&mut a, "MI_AIBATT1", 1));
    assert!(
        saw(&mut b, mb, |e| matches!(e.msg, Msg::SetExperience(_))),
        "b got no share of the kill"
    );

    let ma = a.log.len();
    must(party::leave(&mut b));
    assert!(
        saw(
            &mut a,
            ma,
            |e| matches!(&e.msg, Msg::PartyMember(p) if p.party.is_none())
        ),
        "the pair did not dissolve"
    );
    // leaving again: in no party
    assert!(party::leave(&mut b).is_err());
}

#[test]
fn trade_food_for_gold_and_a_cancel() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActSell"));
    let mut b = must(Actor::spawn(&server, "ActBuy"));
    must(gm::line(&mut a, "/ci II_CHR_FOO_COO_REMANTIS 2"));
    must(gm::line(&mut b, "/gg 1000"));
    let food = must(items::find(&a, "II_CHR_FOO_COO_REMANTIS", Some(false)));

    let mb = b.log.len();
    must(trade::request(&mut a, b.obj_id));
    let me = a.obj_id;
    assert!(
        saw(&mut b, mb, |e| e.obj_id == me
            && matches!(e.msg, Msg::ConfirmTradeNtf(_))),
        "b not asked"
    );
    must(trade::accept(&mut b, a.obj_id));
    must(trade::put(&mut a, 0, food.obj_id, 2));
    must(trade::put_gold(&mut b, 500));
    let first = must(trade::ok(&mut a));
    assert_eq!(
        first.settled.outcome,
        ours_actor::Outcome::Done("ok".to_owned())
    );
    let second = must(trade::ok(&mut b));
    assert_eq!(
        second.settled.outcome,
        ours_actor::Outcome::Done("both ok".to_owned())
    );
    must(trade::confirm(&mut a));
    let done = must(trade::confirm(&mut b));
    assert_eq!(
        done.settled.outcome,
        ours_actor::Outcome::Done("done".to_owned()),
        "{}",
        done.to_json()
    );
    // the server's own state on both sides
    assert_eq!(
        done.diff.items.get(&food.item_id),
        Some(&2),
        "b: {}",
        done.to_json()
    );
    assert_eq!(
        done.diff.value("gold"),
        Some((1000, 500)),
        "b: {}",
        done.to_json()
    );
    let a_gold = must(a.inventory()).gold;
    assert_eq!(a_gold, 500, "a's gold after the trade");
    assert!(
        items::find(&a, "II_CHR_FOO_COO_REMANTIS", None).is_err(),
        "a still holds the food"
    );

    // a second trade, cancelled: nothing moves
    must(trade::request(&mut b, a.obj_id));
    must(trade::accept(&mut a, b.obj_id));
    let r = must(trade::cancel(&mut a));
    assert!(
        r.diff.items.is_empty() && r.diff.value("gold").is_none(),
        "{}",
        r.to_json()
    );
    // OK with no trade running is refused
    assert!(trade::ok(&mut a).is_err());
}
