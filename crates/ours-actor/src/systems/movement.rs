//! Movement without a client sim. Player movement is client-authoritative upstream (`flyff-game/src/movement/
//! player.rs`): a click-to-move (`DestPosReq`, `SetDestObjReq`) is an intent the server's own copy then walks out
//! frame by frame, so the actor sends the intent and watches the server's position (`InspectObject`) each tick.
//! Key-driven poses (`PlayerMoveState`: jump, flight steering) are relayed to observers; the actor reports them
//! as an observer sees them.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_common::math::Vec3;
use flyff_game::admin::map::EntityKind;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use flyff_sim::mover::SimMoverParams;
use flyff_sim::types::MoverKind;
use serde_json::{Value, json};

/// Sim frames per tick (60 Hz frames, 15 Hz ticks).
const FRAMES_PER_TICK: u64 = 4;
/// `OBJSTA_STAND`.
pub const OBJSTA_STAND: u32 = 0x0000_0001;
/// `OBJSTA_SJUMP1`: the take-off of a standing jump.
pub const OBJSTA_SJUMP1: u32 = 0x0000_5000;
/// How close (x/z) counts as arrived.
const ARRIVED_WITHIN: f32 = 0.5;
/// Ticks without moving that count as stopped.
const STILL_TICKS: u32 = 3;

/// The actor's position on the server, height included.
pub fn position(a: &mut Actor<'_>) -> Result<[f32; 3], Failure> {
    let me = a.obj_id;
    let d = a.inspect_object(me)?;
    Ok([d.x, d.y, d.z])
}

/// A client stamp for a message the game handles in the next tick: the actor's position now, and a frame at or past
/// the handling tick's first frame. Upstream clamps the stamp into `[now - 37, now]` (`convert_stamp`), so this
/// always lands on `now`: "the client did this right now", which is what an actor means. (A session clock offset
/// would shift it; actors have none.)
fn stamp(a: &Actor<'_>, at: [f32; 3]) -> pb::ClientStamp {
    let frame = (a.now() + 1) * FRAMES_PER_TICK;
    pb::ClientStamp {
        client_frame: u32::try_from(frame).unwrap_or(u32::MAX),
        pos: Some(pb::Vec3 {
            x: at[0],
            y: at[1],
            z: at[2],
        }),
        angle: 0.0,
        state: OBJSTA_STAND,
        state_flags: 0,
    }
}

fn dist_xz(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// Polls the server position each tick until `arrived(pos)`, or it stops moving for [`STILL_TICKS`], or `max`.
fn track(
    a: &mut Actor<'_>,
    max: u32,
    mut arrived: impl FnMut(&mut Actor<'_>, [f32; 3]) -> Result<bool, Failure>,
) -> Result<(Outcome, u32, [f32; 3]), Failure> {
    // ticks are counted on the game clock: each position query costs one, and `arrived` may query too
    let t0 = a.now();
    let mut last = position(a)?;
    let mut still = 0;
    let mut ticks = 0;
    while ticks < max {
        let p = position(a)?;
        ticks = u32::try_from(a.now() - t0).unwrap_or(u32::MAX);
        if arrived(a, p)? {
            return Ok((Outcome::Done("arrived".to_owned()), ticks, p));
        }
        still = if dist_xz(p, last) < 0.01 {
            still + 1
        } else {
            0
        };
        last = p;
        if still >= STILL_TICKS {
            return Ok((Outcome::Idle, ticks, p));
        }
    }
    Ok((Outcome::Timeout, ticks, last))
}

/// Walks (click-to-move) to `(x, z)` and settles on arrival; a walk that stops short is a failure that says
/// where it stopped.
pub fn walk_to(a: &mut Actor<'_>, x: f32, z: f32) -> Result<Report, Failure> {
    a.run("move.walk", move |a| {
        let start = a.now();
        let from = position(a)?;
        let dest = [x, from[1], z];
        let st = stamp(a, from);
        a.send(pb::client_envelope::Msg::DestPosReq(pb::DestPosReq {
            pos: Some(pb::Vec3 { x, y: from[1], z }),
            forward: true,
            start: Some(st),
        }))?;
        let max = budget(dist_xz(from, dest));
        let (outcome, ticks, at) = track(a, max, |_, p| Ok(dist_xz(p, dest) <= ARRIVED_WITHIN))?;
        if outcome != Outcome::Done("arrived".to_owned()) {
            return Err(a.failure(
                "move.walk",
                format!(
                    "stopped at {at:?}, {:.1} short of ({x}, {z}) ({outcome:?})",
                    dist_xz(at, dest)
                ),
            ));
        }
        Ok(Settled::new(outcome, ticks, start).with(json!({"from": from, "to": at})))
    })
}

/// Ticks a walk of `dist` may take: walking speed is ~2.5 ticks a metre (measured live 2026-12-16: 15 m in 38
/// ticks, 40 m in 99), so 4 a metre plus the start. A walker that stops ends `track` early anyway.
fn budget(dist: f32) -> u32 {
    (dist * 4.0) as u32 + 60
}

/// The body radius upstream's range rule gives a player of `scale`: players keep the default box of
/// `SimMoverParams::default_for` (only prop movers get their model's bounds, `movement/pipeline.rs` `init_mover`),
/// times the mover's scale (`construct.rs`: the character's saved scale).
fn player_radius(scale: f32) -> f32 {
    let p = SimMoverParams::default_for(MoverKind::Player);
    flyff_sim::bounds::radius(&p.bounds, scale)
}

/// The largest body radius assumed for a monster or NPC (whose model radius the actor cannot read): a walker that
/// stopped farther than `range` + 0.8 x (its own radius + this) did not arrive (it was blocked, or never walked).
pub const MOVER_RADIUS_CAP: f32 = 6.0;

/// Walks to object `target` (`SetDestObjReq`, stop distance `range`) and settles where the server stops it.
///
/// The server's own rule (`IsRangeObj`, `flyff_sim::bounds::is_range_obj`): the walker stops once the 3-D distance
/// is below `range` (0 counts as 1) + 0.8 x both bodies' radii; a retail follow then keeps tracking the target. For
/// a player target both radii are known (the default player box times each one's spawn scale: two players of scale
/// 1 stop at `range` + ~1.01), so arrival is that rule exactly. Monsters and NPCs take their radius from model bounds
/// the actor cannot read (and a scale changed by `SetScale` is not modelled): for them the walker standing still is
/// the server's arrival if it stands within the rule with [`MOVER_RADIUS_CAP`] for the target ("stopped near",
/// with the distance); farther away it was blocked or never walked: a failure.
/// Upstream drops a request for the target already followed (`__TRAFIC_1222`): following the same target again
/// while still following it sends nothing; the walker stays where it is.
pub fn follow(a: &mut Actor<'_>, target: u32, range: f32) -> Result<Report, Failure> {
    a.run("move.follow", move |a| {
        let start = a.now();
        let from = position(a)?;
        let st = stamp(a, from);
        a.send(pb::client_envelope::Msg::SetDestObjReq(pb::SetDestObjReq {
            target_obj_id: target,
            range,
            start: Some(st),
        }))?;
        let t = a.inspect_object(target)?;
        let goal = [t.x, t.y, t.z];
        let max = budget(dist_xz(from, goal));
        let me = a.obj_id;
        let is_player = t.kind == EntityKind::Player;
        // both radii known: the server's rule exactly. Read as it goes: a target out of view at the start (no
        // spawn seen yet, so no scale) comes into view on the way
        let radii = move |a: &Actor<'_>| {
            let mine = crate::systems::world::scale_of(a, me).map(player_radius);
            let theirs = is_player
                .then(|| crate::systems::world::scale_of(a, target).map(player_radius))
                .flatten();
            mine.zip(theirs)
        };
        let v = |p: [f32; 3]| Vec3::new(p[0], p[1], p[2]);
        let (outcome, ticks, at) = track(a, max, |a, p| {
            let Some((rs, rt)) = radii(a) else {
                return Ok(false);
            };
            let t = a.inspect_object(target)?;
            Ok(flyff_sim::bounds::is_range_obj(
                v([t.x, t.y, t.z]),
                rt,
                v(p),
                rs,
                range,
            ))
        })?;
        let t = a.inspect_object(target)?;
        let dist = v([t.x, t.y, t.z]).distance(v(at));
        let arrived = outcome == Outcome::Done("arrived".to_owned());
        let mine = crate::systems::world::scale_of(a, me).map_or(player_radius(1.0), player_radius);
        let near = 0.8 * (mine + MOVER_RADIUS_CAP) + if range == 0.0 { 1.0 } else { range };
        if !arrived && (radii(a).is_some() || outcome != Outcome::Idle || dist >= near) {
            return Err(a.failure(
                "move.follow",
                format!("stopped at {at:?}, {dist:.2} from #{target} ({outcome:?})"),
            ));
        }
        let outcome = if arrived {
            outcome
        } else {
            Outcome::Done("stopped near".to_owned())
        };
        Ok(Settled::new(outcome, ticks, start)
            .with(json!({"target": target, "to": at, "distance": (dist * 100.0).round() / 100.0})))
    })
}

/// Jumps on the spot (a `BEHAVIOR` pose with `OBJSTA_SJUMP1`). The server relays it to the players around;
/// `observer` (another actor near by) settles on seeing it, so the report is the observer's view.
pub fn jump(a: &mut Actor<'_>, observer: &mut Actor<'_>) -> Result<Report, Failure> {
    let me = a.obj_id;
    let at = position(a)?;
    // sent inside the observer's frame (after its before-snapshot tick), so the mark is taken before the relay
    observer.run("move.jump", move |o| {
        let start = o.now();
        let mark = o.log.len();
        let frame = (a.now() + 1) * FRAMES_PER_TICK;
        a.send(pb::client_envelope::Msg::PlayerMoveState(
            pb::PlayerMoveState {
                reason: pb::MoveReason::Behavior as i32,
                pos: Some(pb::Vec3 {
                    x: at[0],
                    y: at[1],
                    z: at[2],
                }),
                delta: Some(pb::Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                }),
                state: OBJSTA_STAND | OBJSTA_SJUMP1,
                client_frame: u32::try_from(frame).unwrap_or(u32::MAX),
                ..Default::default()
            },
        ))?;
        let s = o.settle(mark, 30, None, |_, ev| {
            ev.iter()
                .any(|e| {
                    e.obj_id == me
                        && matches!(&e.msg, Msg::MoverStateNtf(n)
                            if n.state & OBJSTA_SJUMP1 == OBJSTA_SJUMP1)
                })
                .then(|| "seen jumping".to_owned())
        })?;
        if !s.done() {
            return Err(o.failure(
                "move.jump",
                format!("#{me}'s jump never reached the observer"),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"jumper": me})))
    })
}

fn verb_walk(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let x = v.get("x").and_then(Value::as_f64);
    let z = v.get("z").and_then(Value::as_f64);
    match (x, z) {
        (Some(x), Some(z)) => walk_to(a, x as f32, z as f32),
        _ => Err(a.failure(
            "move.walk",
            "arguments x and z (numbers) are missing".to_owned(),
        )),
    }
}

fn verb_follow(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = args::target(a, v, "move.follow", "target")?;
    let range = v.get("range").and_then(Value::as_f64).unwrap_or(1.0) as f32;
    follow(a, t, range)
}

/// Registers `move.walk` and `move.follow` (`move::jump` needs two actors: typed only).
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "move.walk",
        help: "walk (click-to-move) to a point in the actor's world",
        args: const {
            &[
                Arg::req("x", Kind::Real, "world x"),
                Arg::req("z", Kind::Real, "world z"),
            ]
        },
        run: verb_walk,
    });
    r.register(Verb {
        name: "move.follow",
        help: "walk to an object (player, monster, NPC) and stop near it",
        args: const {
            &[
                Arg::req("target", Kind::Target, "object id, or a name (the nearest)"),
                Arg::opt("range", Kind::Real, "stop distance (default 1)"),
            ]
        },
        run: verb_follow,
    });
}
