//! What the actor sees: the objects in view by name (folded from the spawn messages, so it outlives the log's
//! ring) and [`observe`], one read of the actor's state (detail, bag, what is near) for the MCP tool of that name and
//! for errors that name what is around.

use crate::actor::{Actor, Event};
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// One object the actor saw spawn.
#[derive(Clone, Debug)]
pub struct Seen {
    /// `"player"`, `"npc"` (movers that are not players: NPCs and monsters), `"item"`.
    pub kind: &'static str,
    /// The display name (players, props), or the item's name.
    pub name: String,
    /// The NPC's `character.inc` key, empty otherwise.
    pub key: String,
    /// The mover's prop id (NPCs, monsters) or the item id; 0 for players.
    pub prop: u32,
    /// A player's character id (what `Kind::Character` arguments take as a number); 0 otherwise.
    pub character_id: u32,
    /// Where it was when it came into view (movers move: a hint, not a live position).
    pub x: f32,
    /// See `x`.
    pub z: f32,
}

/// The module's state: the objects in view, by object id.
#[derive(Default)]
struct View(BTreeMap<u32, Seen>);

/// The movers' scales as spawned (`ObjCommon.scale_x100`), the actor's own included; `None` once a `SetScale`
/// changed one (its effect on the server's scale is not modelled here).
#[derive(Default)]
struct Scales(BTreeMap<u32, Option<f32>>);

/// The scale of mover `id` (the actor's own too) as the server spawned it, `None` when unknown or changed since.
pub fn scale_of(a: &Actor<'_>, id: u32) -> Option<f32> {
    a.ext_ref::<Scales>()
        .and_then(|s| s.0.get(&id).copied().flatten())
}

fn fold_scale(a: &mut Actor<'_>, e: &Event) {
    let spawned = |o: Option<&flyff_proto::pb::ObjCommon>| {
        o.map(|o| o.scale_x100 as f32 / 100.0).filter(|s| *s > 0.0)
    };
    let me = a.obj_id;
    let s = &mut a.ext::<Scales>().0;
    match &e.msg {
        Msg::SpawnSelf(m) => {
            s.insert(e.obj_id, spawned(m.obj.as_ref()));
        }
        Msg::SpawnPlayer(m) => {
            s.insert(e.obj_id, spawned(m.obj.as_ref()));
        }
        Msg::SpawnNpc(m) => {
            s.insert(e.obj_id, spawned(m.obj.as_ref()));
        }
        // self-only messages carry obj_id 0
        Msg::SetScale(_) => {
            s.insert(if e.obj_id == 0 { me } else { e.obj_id }, None);
        }
        Msg::DelObj(_) => {
            s.remove(&e.obj_id);
        }
        Msg::Replace(_) => s.retain(|id, _| *id == me),
        _ => {}
    }
}

/// Folds one arriving event into the view (`systems::observe`).
pub(crate) fn fold(a: &mut Actor<'_>, e: &Event) {
    fold_scale(a, e);
    let seen = match &e.msg {
        Msg::SpawnPlayer(s) => {
            let p = s.obj.as_ref().and_then(|o| o.pos.as_ref());
            Seen {
                kind: "player",
                name: s
                    .player
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_default(),
                key: String::new(),
                prop: 0,
                character_id: s.player.as_ref().map_or(0, |p| p.id_player),
                x: p.map_or(0.0, |p| p.x),
                z: p.map_or(0.0, |p| p.z),
            }
        }
        Msg::SpawnNpc(s) => {
            let o = s.obj.as_ref();
            let p = o.and_then(|o| o.pos.as_ref());
            let prop = o.map_or(0, |o| o.index);
            let name = a
                .host()
                .data()
                .mover(prop)
                .map(|m| m.name.clone())
                .unwrap_or_else(|| format!("mover {prop}"));
            Seen {
                kind: "npc",
                name,
                key: s
                    .npc
                    .as_ref()
                    .map(|n| n.character_key.clone())
                    .unwrap_or_default(),
                prop,
                character_id: 0,
                x: p.map_or(0.0, |p| p.x),
                z: p.map_or(0.0, |p| p.z),
            }
        }
        Msg::SpawnItem(s) => {
            let p = s.obj.as_ref().and_then(|o| o.pos.as_ref());
            let id = s.item.as_ref().map_or(0, |i| i.item_id);
            let name = a
                .host()
                .data()
                .item(id)
                .map(|i| i.name.clone())
                .unwrap_or_else(|| format!("item {id}"));
            Seen {
                kind: "item",
                name,
                key: String::new(),
                prop: id,
                character_id: 0,
                x: p.map_or(0.0, |p| p.x),
                z: p.map_or(0.0, |p| p.z),
            }
        }
        Msg::DelObj(_) => {
            a.ext::<View>().0.remove(&e.obj_id);
            return;
        }
        Msg::Replace(_) => {
            a.ext::<View>().0.clear();
            return;
        }
        _ => return,
    };
    a.ext::<View>().0.insert(e.obj_id, seen);
}

/// The name of object `id` in view (a player's or a mover's), if the actor saw it spawn.
pub fn name_of(a: &Actor<'_>, id: u32) -> Option<String> {
    a.ext_ref::<View>()
        .and_then(|v| v.0.get(&id))
        .map(|s| s.name.clone())
}

/// The objects in view, by object id.
pub fn in_view(a: &Actor<'_>) -> Vec<(u32, Seen)> {
    a.ext_ref::<View>()
        .map(|v| v.0.iter().map(|(k, s)| (*k, s.clone())).collect())
        .unwrap_or_default()
}

/// Up to `n` objects in view nearest `at` (the actor's position now: `detail()` x / z), as `kind name [key] #id
/// (distance)` lines: what an error names so the caller can correct itself. Other movers' positions are where they
/// came into view.
pub fn near_names(a: &Actor<'_>, at: (f32, f32), n: usize) -> Vec<String> {
    near(a, at, n)
        .into_iter()
        .map(|(id, s, d)| {
            let key = if s.key.is_empty() {
                String::new()
            } else {
                format!(" [{}]", s.key)
            };
            format!("{} {}{key} #{id} ({d:.0} away)", s.kind, s.name)
        })
        .collect()
}

/// Up to `n` objects in view with their distance from `at`, nearest first.
fn near(a: &Actor<'_>, at: (f32, f32), n: usize) -> Vec<(u32, Seen, f32)> {
    let (mx, mz) = at;
    let mut v: Vec<(u32, Seen, f32)> = in_view(a)
        .into_iter()
        .filter(|(id, _)| *id != a.obj_id)
        .map(|(id, s)| {
            let d = ((s.x - mx).powi(2) + (s.z - mz).powi(2)).sqrt();
            (id, s, d)
        })
        .collect();
    v.sort_by(|x, y| x.2.total_cmp(&y.2));
    v.truncate(n);
    v
}

/// One read of the actor (two ticks: the queries are answered in one): its detail (level, job, stats, HP/MP/FP,
/// position, party, buffs, quests), its bag with storage ids (what item verbs name), gold, and up to `near` objects
/// in view nearest first.
pub fn observe(a: &mut Actor<'_>, near_n: usize) -> Result<Value, Failure> {
    let snap = a.snapshot()?;
    let d = &snap.detail;
    let pos = (d.x, d.z);
    let data = a.host().data();
    let bag: Vec<Value> = crate::systems::items::held(a)
        .into_iter()
        .map(|h| {
            let name = data.item(h.item_id).map(|i| i.name.clone()).unwrap_or_default();
            json!({"obj_id": h.obj_id, "item_id": h.item_id, "name": name, "num": h.num, "worn": h.worn, "level": h.level})
        })
        .collect();
    let near: Vec<Value> = near(a, pos, near_n)
        .into_iter()
        .map(|(id, s, dist)| {
            json!({"obj_id": id, "kind": s.kind, "name": s.name, "key": s.key, "prop": s.prop, "character_id": s.character_id, "x": s.x, "z": s.z, "dist": (dist * 10.0).round() / 10.0})
        })
        .collect();
    Ok(json!({
        "name": d.name,
        "obj_id": a.obj_id,
        "character_id": d.character_id,
        "tick": a.now(),
        "level": d.level,
        "job": d.job,
        "exp_permille": d.exp_permille,
        "stats": {"str": d.str, "sta": d.sta, "dex": d.dex, "int": d.int, "points": d.stat_points},
        "hp": [d.hp, d.hp_max],
        "mp": [d.mp, d.mp_max],
        "fp": [d.fp, d.fp_max],
        "world": d.world,
        "pos": [d.x, d.z],
        "party_id": d.party_id,
        "buffs": d.buffs.len(),
        "quests": d.quests.iter().map(|q| json!([q.quest, q.state])).collect::<Vec<_>>(),
        "gold": snap.inventory.gold,
        "bag": bag,
        "near": near,
        "in_view": in_view(a).len(),
    }))
}

fn verb_observe(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let n = args::u32_or(v, "near", 15) as usize;
    let start = a.now();
    let o = observe(a, n)?;
    Ok(Report::new(
        "world.observe",
        Settled::new(Outcome::Done("observed".to_owned()), 0, start).with(o),
        crate::diff::Diff::default(),
    ))
}

/// Registers `world.observe`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "world.observe",
        help: "the actor now: level, job, stats, HP/MP/FP, position, party, quests, bag (storage ids), gold, what is near",
        args: const { &[Arg::opt("near", Kind::Num, "how many objects in view to list, nearest first (default 15)")] },
        run: verb_observe,
    });
}
