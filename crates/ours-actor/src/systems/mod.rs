//! One module per game system. Each has typed functions (what tests call) and a `register` that adds its verbs to
//! a [`Registry`]. New systems (dice upgrading ...) are new modules plus one line in
//! [`register_all`].
//!
//! Step 1 has what the Mercenary job chain needs: `gm`, `travel`, `npc`, `combat`. Step 2 adds movement, items,
//! stats, party, upgrade, shop, trade and chat (`notes\harness-basics-plan.md`).

use crate::actor::{Actor, Event};
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::Registry;
use flyff_proto::pb::client_envelope::Msg as Out;
use flyff_proto::pb::server_msg::Msg;
use serde_json::json;

pub mod bank;
pub mod campus;
pub mod chat;
pub mod collecting;
pub mod combat;
pub mod events;
pub mod friends;
pub mod gc1to1;
pub mod gm;
pub mod guild;
pub mod instance;
pub mod items;
pub mod lord;
pub mod mail;
pub mod movement;
pub mod npc;
pub mod party;
pub mod presets;
pub mod quests;
pub mod secret_room;
pub mod shop;
pub mod siege;
pub mod stats;
pub mod trade;
pub mod travel;
pub mod upgrade;
pub mod vendor;
pub mod world;

/// Folds one arriving event into the modules' own state (called by `Actor::drain` before the event enters the
/// log, which is a ring and forgets): the bag ([`items::held`]) and the skill slots ([`combat::skill_slots`]). A
/// module whose state must outlive the ring adds its line here.
pub fn observe(a: &mut Actor<'_>, e: &Event) {
    items::observe(a, e);
    combat::observe(a, e);
    stats::observe(a, e);
    party::observe(a, e);
    campus::observe(a, e);
    friends::observe(a, e);
    world::fold(a, e);
    // after the view: a speaker who spawned in the same batch is named
    chat::fold(a, e);
}

/// One request whose answers vary (the bank, mail, stalls): sends `msg` and collects what came back about the
/// actor in the next `quiet` ticks (the server answers in the tick that handles the request). `Done("answered")`
/// when anything came back, else `Idle` (a silent drop). Data: `texts` (the `DefinedText` tids) and `events` (the
/// other messages' names); a test reads the messages themselves from the log after a mark it took before.
pub fn exchange(a: &mut Actor<'_>, verb: &str, msg: Out, quiet: u32) -> Result<Report, Failure> {
    a.run(verb, move |a| {
        let start = a.now();
        let mark = a.log.len();
        a.send(msg)?;
        let s = a.settle(mark, quiet, None, |_, _| None)?;
        let me = a.obj_id;
        let mut texts = Vec::new();
        let mut events = Vec::new();
        for e in &a.log[mark..] {
            if e.obj_id != 0 && e.obj_id != me {
                continue;
            }
            match &e.msg {
                Msg::DefinedText(t) => texts.push(t.tid),
                _ => events.push(e.name()),
            }
        }
        let outcome = if texts.is_empty() && events.is_empty() {
            Outcome::Idle
        } else {
            Outcome::Done("answered".to_owned())
        };
        Ok(Settled::new(outcome, s.ticks, start).with(json!({"texts": texts, "events": events})))
    })
}

/// Registers every system's verbs.
pub fn register_all(r: &mut Registry) {
    bank::register(r);
    mail::register(r);
    vendor::register(r);
    gm::register(r);
    guild::register(r);
    instance::register(r);
    lord::register(r);
    secret_room::register(r);
    siege::register(r);
    gc1to1::register(r);
    movement::register(r);
    travel::register(r);
    npc::register(r);
    combat::register(r);
    stats::register(r);
    items::register(r);
    party::register(r);
    campus::register(r);
    events::register(r);
    friends::register(r);
    trade::register(r);
    upgrade::register(r);
    shop::register(r);
    chat::register(r);
    collecting::register(r);
    presets::register(r);
    quests::register(r);
    world::register(r);
}
