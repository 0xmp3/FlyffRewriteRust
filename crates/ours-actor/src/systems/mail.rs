//! Mail (test plan item 11): sending at a post box (`MMI_POST`) with an item and penya, the mailbox, reading,
//! taking the attachments, deleting. Retail `WORLDSERVER/DPSrvr.cpp:7208-7593`, `_Common/post.cpp`; upstream
//! `flyff-game/src/econ/mail`. Answers: the receiver gets `PostMail{mail}`; `QueryMailBoxNtf{mails}`;
//! `RemoveMail{mail_id, kind}` (kind 0 the mail, 1 its item taken, 2 its penya taken, 3 read); refusals as texts.
//! Upstream paces sends (1 s) and box queries (3 s): [`send`] and [`mailbox`] wait those out.

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::exchange;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;
use flyff_proto::pb::server_msg::Msg;

const QUIET: u32 = 3;
/// 1 s at 15 ticks a second, plus one.
const SEND_PACE: u64 = 16;
/// 3 s, plus one.
const BOX_PACE: u64 = 46;

#[derive(Default)]
struct MailState {
    sent: Option<u64>,
    queried: Option<u64>,
}

fn wait_until(a: &mut Actor<'_>, at: Option<u64>, pace: u64) -> Result<(), Failure> {
    if let Some(t) = at {
        while a.now() < t + pace {
            a.tick()?;
        }
    }
    Ok(())
}

/// Sends a mail to `receiver` (a character name) with `num` of the held item `obj_id` (storage id; `None` = no
/// item) and `gold` penya.
pub fn send(
    a: &mut Actor<'_>,
    receiver: &str,
    item: Option<(u32, i32)>,
    gold: i32,
    title: &str,
) -> Result<Report, Failure> {
    let last = a.ext::<MailState>().sent;
    wait_until(a, last, SEND_PACE)?;
    let (obj_id, num) = item.unwrap_or((u32::MAX, 0));
    let r = exchange(
        a,
        "mail.send",
        Out::QueryPostMail(pb::QueryPostMail {
            obj_id,
            num,
            receiver: receiver.to_owned(),
            gold,
            title: title.to_owned(),
            text: "sent by an actor".to_owned(),
        }),
        QUIET,
    );
    a.ext::<MailState>().sent = Some(a.now());
    r
}

/// Asks for the mailbox; the mails are in the last `QueryMailBoxNtf` ([`last_box`]).
pub fn mailbox(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let last = a.ext::<MailState>().queried;
    wait_until(a, last, BOX_PACE)?;
    let r = exchange(
        a,
        "mail.box",
        Out::QueryMailBoxReq(pb::QueryMailBoxReq {}),
        QUIET,
    );
    a.ext::<MailState>().queried = Some(a.now());
    r
}

/// The mails of the newest `QueryMailBoxNtf` in the log.
pub fn last_box(a: &Actor<'_>) -> Option<Vec<pb::Mail>> {
    a.log.iter().rev().find_map(|e| match &e.msg {
        Msg::QueryMailBoxNtf(n) => Some(n.mails.clone()),
        _ => None,
    })
}

/// Marks mail `id` read.
pub fn read(a: &mut Actor<'_>, id: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "mail.read",
        Out::ReadMail(pb::ReadMail { mail_id: id }),
        QUIET,
    )
}

/// Takes the item of mail `id` (a storage fee after a week).
pub fn take_item(a: &mut Actor<'_>, id: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "mail.take_item",
        Out::QueryGetMailItem(pb::QueryGetMailItem { mail_id: id }),
        QUIET,
    )
}

/// Takes the penya of mail `id`.
pub fn take_gold(a: &mut Actor<'_>, id: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "mail.take_gold",
        Out::QueryGetMailGold(pb::QueryGetMailGold { mail_id: id }),
        QUIET,
    )
}

/// Deletes mail `id`.
pub fn remove(a: &mut Actor<'_>, id: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "mail.remove",
        Out::QueryRemoveMail(pb::QueryRemoveMail { mail_id: id }),
        QUIET,
    )
}

/// Registers the mail verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "mail.send",
        help: "sends a mail (stand at a post box): receiver, optional item (storage id) + num, gold",
        args: const {
            &[
                Arg::req("receiver", Kind::Str, "character name"),
                Arg::opt("item", Kind::Num, "storage id of an item to attach"),
                Arg::opt("num", Kind::Num, "how many of it (default 1)"),
                Arg::opt("gold", Kind::Num, "penya to attach"),
                Arg::opt("title", Kind::Str, "the title"),
            ]
        },
        run: |a, v| {
            let to = args::str(a, v, "mail.send", "receiver")?.to_owned();
            let item = v
                .get("item")
                .and_then(serde_json::Value::as_u64)
                .map(|i| (i as u32, args::u32_or(v, "num", 1) as i32));
            let gold = args::u32_or(v, "gold", 0) as i32;
            let title = v
                .get("title")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("mail")
                .to_owned();
            send(a, &to, item, gold, &title)
        },
    });
    r.register(Verb {
        name: "mail.box",
        help: "asks for the mailbox (QueryMailBoxNtf in data.events)",
        args: &[],
        run: |a, _| mailbox(a),
    });
    for (name, help) in [
        ("mail.read", "marks a mail read"),
        ("mail.take_item", "takes a mail's item (a fee after a week)"),
        ("mail.take_gold", "takes a mail's penya"),
        ("mail.remove", "deletes a mail"),
    ] {
        r.register(Verb {
            name,
            help,
            args: const { &[Arg::req("mail", Kind::Num, "mail id")] },
            run: match name {
                "mail.read" => |a, v| {
                    let m = args::u32(a, v, "mail.read", "mail")?;
                    read(a, m)
                },
                "mail.take_item" => |a, v| {
                    let m = args::u32(a, v, "mail.take_item", "mail")?;
                    take_item(a, m)
                },
                "mail.take_gold" => |a, v| {
                    let m = args::u32(a, v, "mail.take_gold", "mail")?;
                    take_gold(a, m)
                },
                _ => |a, v| {
                    let m = args::u32(a, v, "mail.remove", "mail")?;
                    remove(a, m)
                },
            },
        });
    }
}
