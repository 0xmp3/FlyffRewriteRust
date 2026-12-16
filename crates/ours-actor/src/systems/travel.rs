//! Travel by name: find the NPC on the server (`AdminQuery::Find`, `InspectObject` for its height), go there, and
//! settle when it is in view. Walking with a client sim comes with the movement module (step 2). `travel.player`
//! does the same next to a player (another actor, or a real player: the live harness puts an actor beside the
//! user's character).

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_game::admin::map::EntityKind;
use serde_json::{Value, json};

/// Most ticks a trip may take to bring the target into view.
const TRIP_TICKS: u32 = 150;
/// How close (x/z, world units) counts as standing at the NPC: `/goto` lands up to ~1.3 off (ground and
/// collision), well inside the 32 m dialog range (`npc/engine.rs`).
const ARRIVED_WITHIN: f32 = 3.0;

/// Goes to the NPC with `character.inc` key (or name) `key` in the actor's world and stands where it stands, height
/// included (the dialog range is 3D). The report's data holds `{"npc": obj_id}`.
pub fn to_npc(a: &mut Actor<'_>, key: &str) -> Result<Report, Failure> {
    let world = a.detail()?.world;
    let hits = a.find(key)?;
    let Some(hit) = hits
        .iter()
        .filter(|h| h.kind == EntityKind::Npc)
        .find(|h| h.world == world)
        .or_else(|| hits.iter().find(|h| h.kind == EntityKind::Npc))
    else {
        let seen: Vec<_> = hits.iter().map(|h| h.name.as_str()).collect();
        return Err(a.failure("travel.npc", format!("no NPC {key}; found: {seen:?}")));
    };
    let npc = hit.obj_id;
    let d = a.inspect_object(npc)?;
    let k = key.to_owned();
    a.run("travel.npc", move |a| {
        let mark = a.log.len();
        let start = a.now();
        if d.world != world {
            a.gm(&format!("/teleport {} {} {}", d.world, d.x, d.z))?;
        }
        a.gm(&format!("/goto {} {} {}", d.x, d.y, d.z))?;
        let s = a.settle(mark, TRIP_TICKS, None, |a, _| {
            a.in_view.contains(&npc).then(|| "arrived".to_owned())
        })?;
        if s.outcome != Outcome::Done("arrived".to_owned()) {
            return Err(a.failure("travel.npc", format!("{k} (#{npc}) never came into view")));
        }
        // in view is not arrival (it may have been in view before): the server's own position decides
        // against where the NPC is NOW (it may wander), and in its world
        let me = a.detail()?;
        let d = a.inspect_object(npc)?;
        let off = (me.x - d.x).hypot(me.z - d.z);
        if me.world != d.world || off > ARRIVED_WITHIN {
            return Err(a.failure(
                "travel.npc",
                format!(
                    "{k} (#{npc}): still {off:.1} away (world {} vs {})",
                    me.world, d.world
                ),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start)
            .with(json!({"npc": npc, "at": [d.x, d.y, d.z], "world": d.world})))
    })
}

/// How far beside the player [`to_player`] stands (x, world units).
const BESIDE: f32 = 1.5;

/// Goes next to the online player named `name` (an actor or a real player; GM `/teleport` to another world, then
/// `/goto` beside them, height included) and settles when they are in view and the server puts the actor within
/// [`ARRIVED_WITHIN`] of the spot. The report's data holds `{"player": obj_id, "character": id}`.
pub fn to_player(a: &mut Actor<'_>, name: &str) -> Result<Report, Failure> {
    let hit = args::nearest(a, "travel.player", "player", name, true)?;
    let who = hit.obj_id;
    let d = a.inspect_object(who)?;
    let world = a.detail()?.world;
    let n = name.to_owned();
    a.run("travel.player", move |a| {
        let mark = a.log.len();
        let start = a.now();
        if d.world != world {
            a.gm(&format!("/teleport {} {} {}", d.world, d.x + BESIDE, d.z))?;
        }
        a.gm(&format!("/goto {} {} {}", d.x + BESIDE, d.y, d.z))?;
        let s = a.settle(mark, TRIP_TICKS, None, |a, _| {
            a.in_view.contains(&who).then(|| "arrived".to_owned())
        })?;
        if s.outcome != Outcome::Done("arrived".to_owned()) {
            return Err(a.failure("travel.player", format!("{n} (#{who}) never came into view")));
        }
        let me = a.detail()?;
        let off = (me.x - (d.x + BESIDE)).hypot(me.z - d.z);
        if me.world != d.world || off > ARRIVED_WITHIN {
            return Err(a.failure(
                "travel.player",
                format!("{n} (#{who}): still {off:.1} off the spot (world {} vs {})", me.world, d.world),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(
            json!({"player": who, "character": hit.character_id, "at": [me.x, me.z], "world": me.world}),
        ))
    })
}

/// The NPC object id a [`to_npc`] report found.
pub fn npc_of(r: &Report) -> u32 {
    r.settled
        .data
        .get("npc")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

fn verb_npc(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let key = args::str(a, v, "travel.npc", "npc")?.to_owned();
    to_npc(a, &key)
}

fn verb_player(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let name = args::str(a, v, "travel.player", "player")?.to_owned();
    to_player(a, &name)
}

/// Registers `travel.npc`, `travel.player`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "travel.player",
        help: "go next to an online player (an actor or a real player) by name, any world",
        args: const { &[Arg::req("player", Kind::Str, "the character name")] },
        run: verb_player,
    });
    r.register(Verb {
        name: "travel.npc",
        help: "go to an NPC by its character.inc key (MaFl_Mustang) and stand at it",
        args: const { &[Arg::req("npc", Kind::Str, "the character.inc key or name")] },
        run: verb_npc,
    });
}
