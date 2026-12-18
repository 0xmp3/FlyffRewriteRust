//! Instance dungeons (test plan item 27; v14 `__INSTANCE_DUNGEON`, v15 `__15TH_INSTANCE_DUNGEON`). Retail has no
//! request for them: a player enters by walking into a portal region of Madrigal whose `.rgn` tele world is a dungeon
//! world (`_Common/Mover.cpp` `CMover::ProcessRegion` -> `CInstanceDungeonHelper::EnteranceDungeon`), and leaves by
//! any replace out of it. Upstream `flyff-game/src/event/instance`.
//!
//! [`step_on`] puts the actor on a spot of its world with `/goto` (which moves it like a step: the region pass runs)
//! and settles on a replace into another world or a few quiet ticks. The state is read from upstream's read-only
//! admin instance panel ([`panel`]): the running dungeons, their party, state, kills and counted players.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_game::admin::queries::content::instances::InstancesPanel;
use flyff_game::admin::queries::content::{ContentPanel, PanelBody};
use flyff_game::admin::{AdminQuery, AdminQueryResult};
use flyff_proto::pb::server_msg::Msg;
use serde_json::json;

/// Ticks a portal step may take: the region pass runs after the move, the replace in the next tick (upstream's
/// `_replace`), the answer one tick later.
const STEP_TICKS: u32 = 12;

/// Puts the actor at `(x, z)` of its own world with `/goto` and waits for what the region pass does: `Done("replaced
/// into <world>")` when a `Replace` into another world came, else `Done("stayed")` after [`STEP_TICKS`]. Data:
/// `texts` (the `DefinedText` tids), `world` (the replace's world, 0 when none).
pub fn step_on(a: &mut Actor<'_>, x: f32, z: f32) -> Result<Report, Failure> {
    a.run("instance.step_on", move |a| {
        let start = a.now();
        let here = a.detail()?.world;
        let mark = a.log.len();
        a.gm(&format!("/goto {x} {z}"))?;
        let me = a.obj_id;
        let into = move |ev: &[crate::Event]| -> Option<u32> {
            ev.iter().find_map(|e| match &e.msg {
                Msg::Replace(r) if (e.obj_id == 0 || e.obj_id == me) && r.world_id != here => {
                    Some(r.world_id)
                }
                _ => None,
            })
        };
        let s = a.settle(mark, STEP_TICKS, None, |_, ev| {
            into(ev).map(|w| format!("replaced into {w}"))
        })?;
        let world = into(&a.log[mark..]).unwrap_or(0);
        let texts: Vec<i32> = a.log[mark..]
            .iter()
            .filter(|e| e.obj_id == 0 || e.obj_id == me)
            .filter_map(|e| match &e.msg {
                Msg::DefinedText(t) => Some(t.tid),
                _ => None,
            })
            .collect();
        let outcome = if world == 0 {
            Outcome::Done("stayed".to_owned())
        } else {
            s.outcome
        };
        Ok(Settled::new(outcome, s.ticks, start).with(json!({"texts": texts, "world": world})))
    })
}

/// Upstream's admin instance panel.
pub fn panel(a: &mut Actor<'_>) -> Result<InstancesPanel, Failure> {
    match a.query(AdminQuery::Content(ContentPanel::Instances))? {
        AdminQueryResult::Content(v) => match v.body {
            PanelBody::Instances(p) => Ok(p),
            other => Err(a.failure("instance.panel", format!("{other:?}"))),
        },
        other => Err(a.failure("instance.panel", format!("{other:?}"))),
    }
}

/// Registers the instance verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "instance.step_on",
        help: "steps onto a spot of the actor's world (a portal: a dungeon entrance or exit) and reports where it went",
        args: const {
            &[
                Arg::req("x", Kind::Num, "x of the spot"),
                Arg::req("z", Kind::Num, "z of the spot"),
            ]
        },
        run: |a, v| {
            let x = args::u32(a, v, "instance.step_on", "x")?;
            let z = args::u32(a, v, "instance.step_on", "z")?;
            #[allow(clippy::cast_precision_loss)]
            step_on(a, x as f32, z as f32)
        },
    });
}
