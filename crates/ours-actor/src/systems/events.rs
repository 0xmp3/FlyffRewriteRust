//! The event system as a player sees it (test plan item 32): the Event.lua descriptions the client is told
//! (`EventLuaDesc`: 1 started, 0 ended, 2 at login), the attendance bits (`CallTheRoll`), and upstream's admin
//! events panel (the script families, the Lua events, the running list, the cached modifiers).

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Settled};
use crate::verbs::{Registry, Verb};
use flyff_game::admin::queries::content::{ContentPanel, PanelBody, events::EventsPanel};
use flyff_game::admin::queries::{AdminQuery, AdminQueryResult};
use flyff_proto::pb::server_msg::Msg;
use serde_json::json;

/// Upstream's admin events panel.
pub fn panel(a: &mut Actor<'_>) -> Result<EventsPanel, Failure> {
    match a.query(AdminQuery::Content(ContentPanel::Events))? {
        AdminQueryResult::Content(v) => match v.body {
            PanelBody::Events(p) => Ok(p),
            other => Err(a.failure("events.panel", format!("{other:?}"))),
        },
        other => Err(a.failure("events.panel", format!("{other:?}"))),
    }
}

/// The `EventLuaDesc` messages since `mark`, as `(state, description)` in arrival order.
pub fn descs_since(a: &Actor<'_>, mark: usize) -> Vec<(i32, String)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::EventLuaDesc(d) => Some((d.state, d.description.clone())),
            _ => None,
        })
        .collect()
}

/// The attendance bit words (`CallTheRoll`) since `mark`, in arrival order.
pub fn roll_bits_since(a: &Actor<'_>, mark: usize) -> Vec<i64> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::CallTheRoll(c) => Some(c.attendance_bits),
            _ => None,
        })
        .collect()
}

/// Registers the event verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "events.panel",
        help: "the Event.lua events, the running ones and the cached modifiers (upstream's admin panel)",
        args: const { &[] },
        run: |a, _| {
            a.run("events.panel", |a| {
                let start = a.now();
                let p = panel(a)?;
                Ok(Settled::new(Outcome::Done("read".to_owned()), 0, start).with(json!({
                    "events": p.events,
                    "running": p.running,
                    "modifiers": p.modifiers,
                })))
            })
        },
    });
}
