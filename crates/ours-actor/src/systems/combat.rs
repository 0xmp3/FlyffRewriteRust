//! Melee fights: swing at a target until it dies, settling on each swing's own result (our `Damage`, or the
//! target's `MoverDeath`), never on a fixed wait.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// `OBJMSG_ATK1`.
pub const ATK1: u32 = 29;
/// Most ticks one swing may take to land.
const SWING_TICKS: u32 = 60;
/// Most swings at one target.
const MAX_SWINGS: u32 = 40;
/// Most ticks GM-spawned monsters may take to show.
const SPAWN_TICKS: u32 = 60;

fn dead(a: &Actor<'_>, target: u32, from: usize) -> bool {
    a.log[from..]
        .iter()
        .any(|e| e.obj_id == target && matches!(e.msg, Msg::MoverDeath(_)))
}

/// Swings at `target` until it dies (inside one verb frame); fails if it outlives [`MAX_SWINGS`]. `mark`: the
/// verb's start in the log, so a death seen before this call (or one that arrives after a swing settled on our
/// `Damage`) counts.
fn swing_until_dead(a: &mut Actor<'_>, target: u32, mark: usize) -> Result<(u32, u32), Failure> {
    let (mut swings, mut ticks) = (0, 0);
    while !dead(a, target, mark) {
        if swings == MAX_SWINGS {
            return Err(a.failure(
                "combat.kill",
                format!("#{target} alive after {MAX_SWINGS} swings"),
            ));
        }
        let me = a.obj_id;
        let before = a.log.len();
        a.send(pb::client_envelope::Msg::MeleeAttackReq(
            pb::MeleeAttackReq {
                atk_msg: ATK1,
                target,
                param2: 0,
                param3: 0,
            },
        ))?;
        swings += 1;
        let s = a.settle(before, SWING_TICKS, None, |_, ev| {
            ev.iter()
                .any(|e| match &e.msg {
                    Msg::Damage(d) => d.attacker == me && e.obj_id == target,
                    Msg::MoverDeath(_) => e.obj_id == target,
                    _ => false,
                })
                .then(|| "hit".to_owned())
        })?;
        ticks += s.ticks;
        if s.outcome == Outcome::Timeout && !dead(a, target, mark) {
            return Err(a.failure(
                "combat.kill",
                format!("swing {swings} at #{target} never landed"),
            ));
        }
    }
    Ok((swings, ticks))
}

/// Kills `target` with melee swings.
pub fn kill(a: &mut Actor<'_>, target: u32) -> Result<Report, Failure> {
    a.run("combat.kill", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let (swings, ticks) = swing_until_dead(a, target, mark)?;
        Ok(
            Settled::new(Outcome::Done("target dead".to_owned()), ticks, start)
                .with(json!({"target": target, "swings": swings})),
        )
    })
}

/// Spawns `count` monsters `mover` (a define: `MI_AIBATT1`) at the actor's feet with `/cn` and kills them all.
pub fn hunt(a: &mut Actor<'_>, mover: &str, count: u32) -> Result<Report, Failure> {
    let prop = a.define(mover)?;
    let mover = mover.to_owned();
    a.run("combat.hunt", move |a| {
        let start = a.now();
        let mark = a.log.len();
        // only objects that were not in view before the `/cn`, each once (a monster of the same kind walking
        // into view, or one leaving and coming back, is not ours twice)
        let before = a.in_view.clone();
        a.gm(&format!("/cn {mover} {count} 0"))?;
        let want = usize::try_from(count).unwrap_or(usize::MAX);
        let spawned = |ev: &[crate::Event]| -> Vec<u32> {
            let mut ids: Vec<u32> = Vec::new();
            for e in ev {
                if let Msg::SpawnNpc(s) = &e.msg
                    && s.obj.as_ref().is_some_and(|o| o.index == prop)
                    && !before.contains(&e.obj_id)
                    && !ids.contains(&e.obj_id)
                {
                    ids.push(e.obj_id);
                }
            }
            ids
        };
        let s = a.settle(mark, SPAWN_TICKS, None, |_, ev| {
            (spawned(ev).len() >= want).then(|| "spawned".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure("combat.hunt", format!("{count} {mover} never showed")));
        }
        let mut targets = spawned(&a.log[mark..]);
        targets.truncate(want);
        let mut ticks = s.ticks;
        for &t in &targets {
            ticks += swing_until_dead(a, t, mark)?.1;
        }
        Ok(
            Settled::new(Outcome::Done("all dead".to_owned()), ticks, start)
                .with(json!({"killed": targets})),
        )
    })
}

fn verb_kill(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let t = args::u32(a, v, "combat.kill", "target")?;
    kill(a, t)
}

fn verb_hunt(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let m = args::str(a, v, "combat.hunt", "monster")?.to_owned();
    hunt(a, &m, args::u32_or(v, "count", 1))
}

/// Registers `combat.kill` and `combat.hunt`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "combat.kill",
        help: "melee a target until it dies",
        args: "target: object id",
        run: verb_kill,
    });
    r.register(Verb {
        name: "combat.hunt",
        help: "spawn monsters at the actor's feet (GM /cn) and kill them all",
        args: "monster: a define (MI_AIBATT1); count (default 1)",
        run: verb_hunt,
    });
}
