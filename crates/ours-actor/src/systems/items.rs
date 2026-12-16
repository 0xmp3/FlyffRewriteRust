//! Items: equip, unequip, use, drop, pick up (`notes\actor-messages.md` section 1).
//!
//! Requests name an item by its **storage id**, which only the client knows: the server's admin view of the
//! inventory numbers items by slot. So this module keeps the client's model, replayed from the log: the
//! inventory of `SpawnSelf` (storage ids, and which are worn: the last 31 slots are the equipment), then
//! `CreateItem` (new or merged stacks), `UpdateItem` (`UI_NUM`: the count, 0 = gone) and `DoEquipNtf` (worn or
//! not). Self-only messages arrive with `obj_id` 0. The model is folded as events arrive ([`observe`]), so it
//! outlives the log's ring.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::systems::movement;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Equipment parts at the end of the inventory container (`MAX_HUMAN_PARTS`).
const EQUIP_SLOTS: usize = 31;
/// `UpdateItem.param` for a count.
const UI_NUM: i32 = 0;
/// `UpdateItem.param` for the upgrade level.
const UI_AO: i32 = 3;
/// Ticks of silence after which a request counts as refused (most refusals send nothing).
const QUIET: u32 = 8;

/// One item the actor holds, as its client knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// Storage id (what requests name).
    pub obj_id: u32,
    /// Item id.
    pub item_id: u32,
    /// Count.
    pub num: i32,
    /// Worn.
    pub worn: bool,
    /// Upgrade level (`ability_option`; `UpdateItem{UI_AO}` changes it).
    pub level: u32,
}

/// The module's state: the bag as the client knows it, by storage id.
#[derive(Default)]
struct Bag(BTreeMap<u32, Held>);

/// The actor's items as its client knows them (see the module doc).
pub fn held(a: &Actor<'_>) -> Vec<Held> {
    a.ext_ref::<Bag>()
        .map(|b| b.0.values().copied().collect())
        .unwrap_or_default()
}

/// Folds one arriving event into the bag (`systems::observe`).
pub(crate) fn observe(a: &mut Actor<'_>, e: &crate::Event) {
    let me = a.obj_id;
    if !matches!(
        e.msg,
        Msg::SpawnSelf(_) | Msg::CreateItem(_) | Msg::UpdateItem(_) | Msg::DoEquipNtf(_)
    ) {
        return;
    }
    let bag = &mut a.ext::<Bag>().0;
    {
        match &e.msg {
            Msg::SpawnSelf(s) if e.obj_id == me => {
                bag.clear();
                let Some(inv) = s.self_.as_ref().and_then(|p| p.inventory.as_ref()) else {
                    return;
                };
                let max = inv.index.len();
                for it in &inv.items {
                    let slot = inv
                        .index
                        .iter()
                        .position(|&o| o == i32::try_from(it.obj_id).unwrap_or(-1));
                    let worn = slot.is_some_and(|sl| sl + EQUIP_SLOTS >= max);
                    bag.insert(
                        it.obj_id,
                        Held {
                            obj_id: it.obj_id,
                            item_id: it.item_id,
                            num: it.num.max(1),
                            worn,
                            level: u32::try_from(it.ability_option).unwrap_or(0),
                        },
                    );
                }
            }
            Msg::CreateItem(c) if e.obj_id == 0 || e.obj_id == me => {
                let Some(it) = &c.item else { return };
                // `nums` are each entry's NEW TOTAL (`item/container.rs` `AddPlan`): a merge sets, never adds; a
                // new entry (or a storage id reused after a destroy) starts from the template
                for (i, &o) in c.obj_ids.iter().enumerate() {
                    let n = c.nums.get(i).copied().unwrap_or(1).max(1);
                    let merge = bag.get(&o).is_some_and(|h| h.item_id == it.item_id);
                    let h = bag.entry(o).or_insert(Held {
                        obj_id: o,
                        item_id: it.item_id,
                        num: 0,
                        worn: false,
                        level: 0,
                    });
                    if !merge {
                        *h = Held {
                            obj_id: o,
                            item_id: it.item_id,
                            num: 0,
                            worn: false,
                            level: u32::try_from(it.ability_option).unwrap_or(0),
                        };
                    }
                    h.num = n;
                }
            }
            Msg::UpdateItem(u) if (e.obj_id == 0 || e.obj_id == me) && u.param == UI_NUM => {
                if u.value == 0 {
                    bag.remove(&u.obj_id);
                } else if let Some(h) = bag.get_mut(&u.obj_id) {
                    h.num = i32::try_from(u.value).unwrap_or(i32::MAX);
                }
            }
            Msg::UpdateItem(u) if (e.obj_id == 0 || e.obj_id == me) && u.param == UI_AO => {
                if let Some(h) = bag.get_mut(&u.obj_id) {
                    h.level = u.value;
                }
            }
            Msg::DoEquipNtf(d) if e.obj_id == me => {
                if let Some(h) = bag.get_mut(&d.obj_id) {
                    h.worn = d.equip;
                }
            }
            _ => {}
        }
    }
}

/// The first held item of define `item` (`II_CHR_FOO_COO_BULLHAMS`), worn or not as asked (`None` = either).
pub fn find(a: &Actor<'_>, item: &str, worn: Option<bool>) -> Result<Held, Failure> {
    let id = a.define(item)?;
    held(a)
        .into_iter()
        .find(|h| h.item_id == id && worn.is_none_or(|w| h.worn == w))
        .ok_or_else(|| a.failure("items", format!("no {item} ({id}) held (worn: {worn:?})")))
}

/// Settles a request on `done` (its success event). Texts never end it (an unrelated text must not turn a success
/// into a refusal); with no success after `idle` quiet ticks (most refusals are silent) or `max`, it fails and gives
/// the texts seen as the reason. `idle` is `None` when the actor gets nothing while it works (walking to an item).
fn settle_request(
    a: &mut Actor<'_>,
    verb: &str,
    mark: usize,
    max: u32,
    idle: Option<u32>,
    done: impl Fn(&crate::Event) -> Option<String>,
) -> Result<Settled, Failure> {
    let start = a.now();
    let s = a.settle(mark, max, idle, |_, ev| ev.iter().find_map(&done))?;
    if s.done() {
        return Ok(Settled::new(s.outcome, s.ticks, start));
    }
    let texts = a.texts_since(mark);
    let why = if texts.is_empty() {
        "refused silently (nothing came back)".to_owned()
    } else {
        format!("refused: texts {texts:?}")
    };
    Err(a.failure(verb, format!("{why} ({:?})", s.outcome)))
}

/// Wears the held item `obj_id` (its part from the item); settles on `DoEquipNtf`.
pub fn equip(a: &mut Actor<'_>, obj_id: u32) -> Result<Report, Failure> {
    a.run("items.equip", move |a| {
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::DoEquipReq(pb::DoEquipReq {
            obj_id,
            part: -1,
        }))?;
        let s = settle_request(a, "items.equip", mark, 20, Some(QUIET), |e| match &e.msg {
            Msg::DoEquipNtf(d) if e.obj_id == me && d.obj_id == obj_id && d.equip => {
                Some("worn".to_owned())
            }
            _ => None,
        })?;
        Ok(s.with(json!({"obj_id": obj_id})))
    })
}

/// Takes off the worn item `obj_id` (named with its own part, from the item data); settles on `DoEquipNtf`.
pub fn unequip(a: &mut Actor<'_>, obj_id: u32) -> Result<Report, Failure> {
    let Some(h) = held(a).into_iter().find(|h| h.obj_id == obj_id && h.worn) else {
        return Err(a.failure("items.unequip", format!("#{obj_id} is not worn")));
    };
    let part = a
        .host()
        .data()
        .item(h.item_id)
        .map(|p| p.parts)
        .ok_or_else(|| a.failure("items.unequip", format!("no item data for {}", h.item_id)))?;
    a.run("items.unequip", move |a| {
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::DoEquipReq(pb::DoEquipReq {
            obj_id,
            part: i32::try_from(part).unwrap_or(-1),
        }))?;
        let s = settle_request(a, "items.unequip", mark, 20, Some(QUIET), |e| {
            match &e.msg {
                Msg::DoEquipNtf(d) if e.obj_id == me && d.obj_id == obj_id && !d.equip => {
                    Some("taken off".to_owned())
                }
                _ => None,
            }
        })?;
        Ok(s.with(json!({"obj_id": obj_id, "part": part})))
    })
}

/// Uses the held item `obj_id` (a potion, food, a scroll); settles on its count going down (`UpdateItem`).
pub fn use_item(a: &mut Actor<'_>, obj_id: u32) -> Result<Report, Failure> {
    a.run("items.use", move |a| {
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::DoUseItem(pb::DoUseItem {
            data: obj_id << 16,
            target: u32::MAX,
            part: -1,
        }))?;
        let s = settle_request(a, "items.use", mark, 20, Some(QUIET), |e| match &e.msg {
            Msg::UpdateItem(u) if u.obj_id == obj_id => Some("used".to_owned()),
            _ => None,
        })?;
        Ok(s.with(json!({"obj_id": obj_id})))
    })
}

/// Drops `num` of the held item `obj_id` at the actor's feet; settles on the ground item (`SpawnItem`; its id is
/// the report's `ground`) or, with the `drop_item_remove` event on (upstream's default), on the item's removal.
pub fn drop(a: &mut Actor<'_>, obj_id: u32, num: i32) -> Result<Report, Failure> {
    let at = movement::position(a)?;
    a.run("items.drop", move |a| {
        let mark = a.log.len();
        let before = a.in_view.clone();
        a.send(pb::client_envelope::Msg::DropItem(pb::DropItem {
            item_type: 0,
            obj_id,
            num,
            pos: Some(pb::Vec3 {
                x: at[0],
                y: at[1],
                z: at[2],
            }),
        }))?;
        let s = settle_request(a, "items.drop", mark, 20, Some(QUIET), |e| match &e.msg {
            Msg::SpawnItem(_) if !before.contains(&e.obj_id) => Some("on the ground".to_owned()),
            _ => None,
        });
        let s = match s {
            Ok(s) => s,
            // destroyed instead (`events.drop_item_remove`): the count changed, nothing on the ground
            Err(f)
                if a.log[mark..].iter().any(|e| {
                    matches!(&e.msg, Msg::UpdateItem(u) if u.obj_id == obj_id && u.param == UI_NUM)
                }) =>
            {
                return Ok(Settled::new(Outcome::Done("destroyed".to_owned()), 0, f.tick)
                    .with(json!({"obj_id": obj_id})));
            }
            Err(f) => return Err(f),
        };
        let ground = a.log[mark..]
            .iter()
            .find(|e| matches!(e.msg, Msg::SpawnItem(_)) && !before.contains(&e.obj_id))
            .map(|e| e.obj_id);
        Ok(s.with(json!({"obj_id": obj_id, "ground": ground})))
    })
}

/// Picks up ground item `ground` (walks to it: pick-up is the arrival, `SetDestObjReq`); settles on its
/// `DelObj` plus our `CreateItem` / gold.
pub fn pick_up(a: &mut Actor<'_>, ground: u32) -> Result<Report, Failure> {
    let at = movement::position(a)?;
    a.run("items.pickup", move |a| {
        let mark = a.log.len();
        let frame = (a.now() + 1) * 4;
        a.send(pb::client_envelope::Msg::SetDestObjReq(pb::SetDestObjReq {
            target_obj_id: ground,
            range: 0.0,
            start: Some(pb::ClientStamp {
                client_frame: u32::try_from(frame).unwrap_or(u32::MAX),
                pos: Some(pb::Vec3 {
                    x: at[0],
                    y: at[1],
                    z: at[2],
                }),
                angle: 0.0,
                state: movement::OBJSTA_STAND,
                state_flags: 0,
            }),
        }))?;
        let me = a.obj_id;
        // no idle rule: the walker gets nothing while it walks (the move relay excludes the mover)
        let s = settle_request(a, "items.pickup", mark, 90, None, |e| match &e.msg {
            Msg::CreateItem(_) if e.obj_id == 0 || e.obj_id == me => Some("picked up".to_owned()),
            Msg::SetPointParam(p) if p.dst == 10000 && e.obj_id == me => {
                Some("picked up gold".to_owned())
            }
            _ => None,
        })?;
        // and the ground item's `DelObj` (it may come a tick later)
        for _ in 0..5 {
            if !a.in_view.contains(&ground) {
                break;
            }
            a.tick()?;
        }
        Ok(s.with(json!({"ground": ground})))
    })
}

fn verb_equip(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let item = args::str(a, v, "items.equip", "item")?.to_owned();
    let h = find(a, &item, Some(false))?;
    equip(a, h.obj_id)
}

fn verb_unequip(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let item = args::str(a, v, "items.unequip", "item")?.to_owned();
    let h = find(a, &item, Some(true))?;
    unequip(a, h.obj_id)
}

fn verb_use(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let item = args::str(a, v, "items.use", "item")?.to_owned();
    let h = find(a, &item, Some(false))?;
    use_item(a, h.obj_id)
}

fn verb_drop(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let item = args::str(a, v, "items.drop", "item")?.to_owned();
    let h = find(a, &item, Some(false))?;
    let n = i32::try_from(args::u32_or(v, "num", 1)).unwrap_or(1);
    drop(a, h.obj_id, n)
}

fn verb_pickup(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let g = args::u32(a, v, "items.pickup", "ground")?;
    pick_up(a, g)
}

/// Registers `items.equip`, `items.unequip`, `items.use`, `items.drop`, `items.pickup`.
pub fn register(r: &mut Registry) {
    const ITEM: &[Arg] = &[Arg::req(
        "item",
        Kind::Str,
        "a define (II_CHR_FOO_COO_BULLHAMS)",
    )];
    r.register(Verb {
        name: "items.equip",
        help: "wear a held item",
        args: ITEM,
        run: verb_equip,
    });
    r.register(Verb {
        name: "items.unequip",
        help: "take off a worn item",
        args: ITEM,
        run: verb_unequip,
    });
    r.register(Verb {
        name: "items.use",
        help: "use a held item (potion, food, scroll)",
        args: ITEM,
        run: verb_use,
    });
    r.register(Verb {
        name: "items.drop",
        help: "drop a held item at the actor's feet (the ground id is in the result)",
        args: const {
            &[
                Arg::req("item", Kind::Str, "a define"),
                Arg::opt("num", Kind::Num, "how many (default 1)"),
            ]
        },
        run: verb_drop,
    });
    r.register(Verb {
        name: "items.pickup",
        help: "walk to a ground item and pick it up",
        args: const {
            &[Arg::req(
                "ground",
                Kind::Num,
                "the ground item's object id (world.observe lists them)",
            )]
        },
        run: verb_pickup,
    });
}
