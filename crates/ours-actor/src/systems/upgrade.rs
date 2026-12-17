//! Upgrade, retail V15 refine (`notes\actor-messages.md` section 4): `Enchant{item, material}` with Orichalcum on an
//! unworn weapon or armour. The answer is a text (`TID_UPGRADE_SUCCEEFUL` / `_FAIL` / `_MAXOVER`, the server's
//! compiled ids from `flyff_common::defs::text`), a success also `UpdateItem{UI_AO}` with the new level, a failure
//! from +3 without protection destroys the item (`UpdateItem{UI_NUM, 0}`). Protection (`II_SYS_SYS_SCR_SMELPROT`)
//! is a buff used beforehand (`items::use_item`); the next attempt takes it.
//!
//! Attempts closer than 600 ms (`gameplay.upgrade_min_interval_ms`) are ignored silently: the module waits it out
//! in ticks. Success is chance-based: tests loop and read the outcome.
//!
//! The dice system (a later custom feature) comes as its own verbs beside these (`upgrade.dice`), behind its switch.

use crate::actor::Actor;
use crate::report::{Failure, Outcome, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_common::defs::text::{
    TID_GAME_EQUIPPUT, TID_GAME_NOTEQUALITEM, TID_UPGRADE_FAIL, TID_UPGRADE_MAXOVER,
    TID_UPGRADE_SUCCEEFUL,
};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// The pacing in ticks: 600 ms is 9 ticks of 1/15 s, counted from the tick that HANDLED the previous attempt
/// (the one after the send), plus one for rounding: 11 from the send.
pub const PACE_TICKS: u64 = 11;
/// `UpdateItem.param` for a count.
const UI_NUM: i32 = 0;

#[derive(Default)]
struct UpgradeState {
    last: Option<u64>,
    /// [`set_pace`]; `None` = [`PACE_TICKS`].
    pace: Option<u64>,
}

/// The upgrade level of held item `obj_id` as its client knows it (`items::held`: the item's own
/// `ability_option`, then `UpdateItem{UI_AO}`; 0 when not held).
pub fn level(a: &Actor<'_>, obj_id: u32) -> u32 {
    crate::systems::items::held(a)
        .iter()
        .find(|h| h.obj_id == obj_id)
        .map_or(0, |h| h.level)
}

/// One refine attempt of `item` with `material` (storage ids). `Done("success" | "failed" | "destroyed")` with
/// the level after in the data; refusals (worn, wrong material, at the cap) are failures.
pub fn refine(a: &mut Actor<'_>, item: u32, material: u32) -> Result<Report, Failure> {
    a.run("upgrade.refine", move |a| {
        let pace = a.ext::<UpgradeState>().pace.unwrap_or(PACE_TICKS);
        if let Some(last) = a.ext::<UpgradeState>().last {
            while a.now() < last + pace {
                a.tick()?;
            }
        }
        let start = a.now();
        let mark = a.log.len();
        a.send(pb::client_envelope::Msg::Enchant(pb::Enchant {
            item_obj_id: item,
            material_obj_id: material,
        }))?;
        a.ext::<UpgradeState>().last = Some(a.now());
        let s = a.settle(mark, 20, None, |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                Msg::DefinedText(t) => Some(match u32::try_from(t.tid).unwrap_or(0) {
                    TID_UPGRADE_SUCCEEFUL => "success".to_owned(),
                    TID_UPGRADE_FAIL => "failed".to_owned(),
                    TID_UPGRADE_MAXOVER => "refused: at the cap".to_owned(),
                    TID_GAME_EQUIPPUT => "refused: worn".to_owned(),
                    TID_GAME_NOTEQUALITEM => "refused: not a material for it".to_owned(),
                    // an unrelated text (a buff ending ...) is not the answer: keep waiting
                    _ => return None,
                }),
                _ => None,
            })
        })?;
        // the item's own messages come in the same tick as the text
        let gone = a.log[mark..].iter().any(|e| {
            matches!(&e.msg, Msg::UpdateItem(u) if u.obj_id == item && u.param == UI_NUM && u.value == 0)
        });
        let outcome = match s.outcome {
            Outcome::Done(w) if w == "failed" && gone => Outcome::Done("destroyed".to_owned()),
            Outcome::Done(w) if !w.starts_with("refused") => Outcome::Done(w),
            o => {
                let why = match o {
                    Outcome::Timeout => "refused silently (no answer)".to_owned(),
                    o => format!("{o:?}"),
                };
                return Err(a.failure("upgrade.refine", format!("#{item} with #{material}: {why}")));
            }
        };
        let lv = level(a, item);
        Ok(Settled::new(outcome, s.ticks, start).with(json!({"item": item, "level": lv, "destroyed": gone})))
    })
}

/// Sets the pacing between upgrade requests in ticks (default [`PACE_TICKS`], for the server's 600 ms). A test
/// that starts its server with `gameplay.upgrade_min_interval_ms` 0 may set 1.
pub fn set_pace(a: &mut Actor<'_>, ticks: u64) {
    a.ext::<UpgradeState>().pace = Some(ticks);
}

/// One upgrade request of any kind (`Enchant`, `SmeltSafetyReq`, piercing, element change / removal,
/// `DoUseItemTarget`, the ultimate requests): waits the pacing, sends, and collects what came back in the next
/// few ticks (the server answers in the tick that handles the request). Always `Done("answered")` or `Idle`
/// ("no answer", a silent drop); the data carries everything for the test to judge:
/// `texts` (tids), `smelt` (`SmeltSafetyNtf.result`), `ultimate` (`{op, result, num}`), `remove_attribute`
/// (bool), `updates` (`[{obj, param, value}]` of `UpdateItem` / `UpdateItemEx`), `created` (`CreateItem` item
/// ids and totals).
pub fn request(
    a: &mut Actor<'_>,
    verb: &str,
    msg: pb::client_envelope::Msg,
) -> Result<Report, Failure> {
    a.run(verb, move |a| {
        let pace = a.ext::<UpgradeState>().pace.unwrap_or(PACE_TICKS);
        if let Some(last) = a.ext::<UpgradeState>().last {
            while a.now() < last + pace {
                a.tick()?;
            }
        }
        let start = a.now();
        let mark = a.log.len();
        a.send(msg)?;
        a.ext::<UpgradeState>().last = Some(a.now());
        // three quiet ticks after the send: the answer comes in the first
        let s = a.settle(mark, 3, None, |_, _| None)?;
        let me = a.obj_id;
        let mut texts = Vec::new();
        let mut updates = Vec::new();
        let mut created = Vec::new();
        let mut smelt = Value::Null;
        let mut ultimate = Value::Null;
        let mut removed = Value::Null;
        for e in &a.log[mark..] {
            if e.obj_id != 0 && e.obj_id != me {
                continue;
            }
            match &e.msg {
                Msg::DefinedText(t) => texts.push(t.tid),
                Msg::UpdateItem(u) => {
                    updates.push(json!({"obj": u.obj_id, "param": u.param, "value": u.value}));
                }
                Msg::UpdateItemEx(u) => {
                    updates.push(json!({"obj": u.obj_id, "param": u.param, "value": u.value}));
                }
                Msg::CreateItem(c) => created.push(json!(format!("{c:?}"))),
                Msg::SmeltSafetyNtf(n) => smelt = json!(n.result),
                Msg::RemoveAttributeNtf(n) => removed = json!(n.success),
                Msg::Ultimate(u) => {
                    use pb::ultimate::Sub;
                    ultimate = match &u.sub {
                        Some(Sub::MakeItem(r)) => json!({"op": "make_item", "result": r.result}),
                        Some(Sub::TransWeapon(r)) => {
                            json!({"op": "trans_weapon", "result": r.result})
                        }
                        Some(Sub::MakeGem(r)) => {
                            json!({"op": "make_gem", "result": r.result, "num": r.num})
                        }
                        Some(Sub::SetGem(r)) => json!({"op": "set_gem", "result": r.result}),
                        Some(Sub::RemoveGem(r)) => json!({"op": "remove_gem", "result": r.result}),
                        Some(Sub::EnchantWeapon(r)) => {
                            json!({"op": "enchant_weapon", "result": r.result})
                        }
                        None => json!({"op": "none"}),
                    };
                }
                _ => {}
            }
        }
        let answered = !texts.is_empty()
            || !updates.is_empty()
            || !smelt.is_null()
            || !ultimate.is_null()
            || !removed.is_null();
        let outcome = if answered {
            Outcome::Done("answered".to_owned())
        } else {
            Outcome::Idle
        };
        Ok(Settled::new(outcome, s.ticks, start).with(json!({
            "texts": texts, "updates": updates, "created": created, "smelt": smelt,
            "ultimate": ultimate, "remove_attribute": removed,
        })))
    })
}

/// `SmeltSafetyReq`: the safe refine (Orichalcum + protection scroll, optional smelting scroll), the safe
/// piercing size (Moonstone + `PIEPROT`), the safe element and ultimate refine; `data.smelt` is retail's answer
/// byte (0 refused, 1 success, 2 failed, 3 at the cap).
pub fn safe(
    a: &mut Actor<'_>,
    item: u32,
    material: u32,
    protection: u32,
    smelt: Option<u32>,
) -> Result<Report, Failure> {
    request(
        a,
        "upgrade.safe",
        pb::client_envelope::Msg::SmeltSafetyReq(pb::SmeltSafetyReq {
            item_obj_id: item,
            material_obj_id: material,
            protection_obj_id: protection,
            smelt_scroll_obj_id: smelt.unwrap_or(NULL_OBJ),
        }),
    )
}

/// The "no item" id of the optional slots (`NULL_ID`).
pub const NULL_OBJ: u32 = u32::MAX;

/// `Enchant` as a raw request (element cards, refusals): the texts in the data.
pub fn enchant(a: &mut Actor<'_>, item: u32, material: u32) -> Result<Report, Failure> {
    request(
        a,
        "upgrade.enchant",
        pb::client_envelope::Msg::Enchant(pb::Enchant {
            item_obj_id: item,
            material_obj_id: material,
        }),
    )
}

/// `PiercingSize`: one more socket (Moonstone, 100,000 penya, optional `PIEPROT`).
pub fn piercing_size(
    a: &mut Actor<'_>,
    item: u32,
    moonstone: u32,
    protection: Option<u32>,
) -> Result<Report, Failure> {
    request(
        a,
        "upgrade.piercing_size",
        pb::client_envelope::Msg::PiercingSize(pb::PiercingSize {
            item_obj_id: item,
            moonstone_obj_id: moonstone,
            protection_obj_id: protection.unwrap_or(NULL_OBJ),
        }),
    )
}

/// `PiercingReq`: a socket card into the first free socket.
pub fn pierce(a: &mut Actor<'_>, item: u32, card: u32) -> Result<Report, Failure> {
    request(
        a,
        "upgrade.pierce",
        pb::client_envelope::Msg::PiercingReq(pb::PiercingReq {
            item_obj_id: item,
            card_obj_id: card,
        }),
    )
}

/// `PiercingRemove`: takes the last card out (1,000,000 penya; the card is lost).
pub fn piercing_remove(a: &mut Actor<'_>, item: u32) -> Result<Report, Failure> {
    request(
        a,
        "upgrade.piercing_remove",
        pb::client_envelope::Msg::PiercingRemove(pb::PiercingRemove { item_obj_id: item }),
    )
}

/// `ChangeAttribute`: the element change scroll (`II_SYS_SYS_SCR_SOKCHANG`) to element `attribute` (1..5).
pub fn change_attribute(
    a: &mut Actor<'_>,
    item: u32,
    scroll: u32,
    attribute: i32,
) -> Result<Report, Failure> {
    request(
        a,
        "upgrade.change_attribute",
        pb::client_envelope::Msg::ChangeAttribute(pb::ChangeAttribute {
            item_obj_id: item,
            material_obj_id: scroll,
            attribute,
        }),
    )
}

/// `RemoveAttributeReq`: removes the element (100,000 penya); `data.remove_attribute` is the answer.
pub fn remove_attribute(a: &mut Actor<'_>, item: u32) -> Result<Report, Failure> {
    request(
        a,
        "upgrade.remove_attribute",
        pb::client_envelope::Msg::RemoveAttributeReq(pb::RemoveAttributeReq { item_obj_id: item }),
    )
}

/// `DoUseItemTarget`: a scroll used on another item (awakening, blessing, level down ...).
pub fn use_on(a: &mut Actor<'_>, scroll: u32, target: u32) -> Result<Report, Failure> {
    request(
        a,
        "upgrade.use_on",
        pb::client_envelope::Msg::DoUseItemTarget(pb::DoUseItemTarget {
            material_obj_id: scroll,
            target_obj_id: target,
        }),
    )
}

/// The ultimate-weapon requests; `data.ultimate` is `{op, result, num}` (retail's `ULTIMATE_*` codes: 0
/// success, 1 failed, 2 cancel, 3 is ultimate, 4 inventory, 5 not ultimate).
pub enum UltimateOp {
    /// Shining Orichalcum from five Orichalcum and five Moonstone (ten storage ids).
    MakeItem(Vec<u32>),
    /// Gems from a weapon (the weapon is used up).
    MakeGem(u32),
    /// General to unique, unique +10 to ultimate: weapon, gem, Shining Orichalcum.
    TransWeapon(u32, u32, u32),
    /// The ultimate refine: weapon, Shining Orichalcum.
    EnchantWeapon(u32, u32),
    /// A gem into an ultimate weapon's free slot: weapon, gem.
    SetGem(u32, u32),
    /// The last gem out: weapon, Moonstone.
    RemoveGem(u32, u32),
}

/// One ultimate request.
pub fn ultimate(a: &mut Actor<'_>, op: UltimateOp) -> Result<Report, Failure> {
    use pb::client_envelope::Msg as C;
    let msg = match op {
        UltimateOp::MakeItem(ids) => {
            C::UltimateMakeItem(pb::UltimateMakeItem { item_obj_ids: ids })
        }
        UltimateOp::MakeGem(w) => C::UltimateMakeGem(pb::UltimateMakeGem { weapon_obj_id: w }),
        UltimateOp::TransWeapon(w, g, s) => C::UltimateTransWeapon(pb::UltimateTransWeapon {
            weapon_obj_id: w,
            gem_obj_id: g,
            shining_obj_id: s,
        }),
        UltimateOp::EnchantWeapon(w, s) => C::UltimateEnchantWeapon(pb::UltimateEnchantWeapon {
            weapon_obj_id: w,
            shining_obj_id: s,
        }),
        UltimateOp::SetGem(w, g) => C::UltimateSetGem(pb::UltimateSetGem {
            weapon_obj_id: w,
            gem_obj_id: g,
        }),
        UltimateOp::RemoveGem(w, m) => C::UltimateRemoveGem(pb::UltimateRemoveGem {
            weapon_obj_id: w,
            moonstone_obj_id: m,
        }),
    };
    request(a, "upgrade.ultimate", msg)
}

fn verb_refine(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let item = args::u32(a, v, "upgrade.refine", "item")?;
    let material = args::u32(a, v, "upgrade.refine", "material")?;
    refine(a, item, material)
}

/// Registers `upgrade.refine`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "upgrade.refine",
        help: "one retail refine attempt (+1) of an unworn weapon or armour with Orichalcum",
        args: const {
            &[
                Arg::req(
                    "item",
                    Kind::Num,
                    "storage id of the item (world.observe bag)",
                ),
                Arg::req("material", Kind::Num, "storage id of the material"),
            ]
        },
        run: verb_refine,
    });
    r.register(Verb {
        name: "upgrade.safe",
        help: "SmeltSafetyReq: safe refine / piercing size / element / ultimate with a protection scroll; data.smelt 0 refused, 1 success, 2 failed, 3 at the cap",
        args: const {
            &[
                Arg::req("item", Kind::Num, "storage id of the item"),
                Arg::req("material", Kind::Num, "storage id of the material"),
                Arg::req("protection", Kind::Num, "storage id of the protection scroll"),
                Arg::opt("smelt", Kind::Num, "storage id of a smelting scroll"),
            ]
        },
        run: |a, v| {
            let item = args::u32(a, v, "upgrade.safe", "item")?;
            let material = args::u32(a, v, "upgrade.safe", "material")?;
            let protection = args::u32(a, v, "upgrade.safe", "protection")?;
            let smelt = v.get("smelt").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
            safe(a, item, material, protection, smelt)
        },
    });
    const PAIR: &[Arg] = &[
        Arg::req(
            "item",
            Kind::Num,
            "storage id of the item (for use_on: the scroll)",
        ),
        Arg::req(
            "material",
            Kind::Num,
            "storage id of the material / card (for use_on: the target)",
        ),
    ];
    r.register(Verb {
        name: "upgrade.enchant",
        help: "a raw Enchant (element cards, refusals); data.texts",
        args: PAIR,
        run: |a, v| {
            let i = args::u32(a, v, "upgrade.enchant", "item")?;
            let m = args::u32(a, v, "upgrade.enchant", "material")?;
            enchant(a, i, m)
        },
    });
    r.register(Verb {
        name: "upgrade.pierce",
        help: "a socket card into the first free socket",
        args: PAIR,
        run: |a, v| {
            let i = args::u32(a, v, "upgrade.pierce", "item")?;
            let m = args::u32(a, v, "upgrade.pierce", "material")?;
            pierce(a, i, m)
        },
    });
    r.register(Verb {
        name: "upgrade.use_on",
        help: "a scroll used on another item (awakening, blessing ...)",
        args: PAIR,
        run: |a, v| {
            let i = args::u32(a, v, "upgrade.use_on", "item")?;
            let m = args::u32(a, v, "upgrade.use_on", "material")?;
            use_on(a, i, m)
        },
    });
    r.register(Verb {
        name: "upgrade.piercing_size",
        help: "one more socket: Moonstone + 100,000 penya, optional PIEPROT",
        args: const {
            &[
                Arg::req("item", Kind::Num, "storage id of the item"),
                Arg::req("material", Kind::Num, "storage id of the Moonstone"),
                Arg::opt(
                    "protection",
                    Kind::Num,
                    "storage id of the piercing protection",
                ),
            ]
        },
        run: |a, v| {
            let i = args::u32(a, v, "upgrade.piercing_size", "item")?;
            let m = args::u32(a, v, "upgrade.piercing_size", "material")?;
            let p = v
                .get("protection")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok());
            piercing_size(a, i, m, p)
        },
    });
    r.register(Verb {
        name: "upgrade.piercing_remove",
        help: "the last socket card out (1,000,000 penya; the card is lost)",
        args: const { &[Arg::req("item", Kind::Num, "storage id of the item")] },
        run: |a, v| {
            let i = args::u32(a, v, "upgrade.piercing_remove", "item")?;
            piercing_remove(a, i)
        },
    });
    r.register(Verb {
        name: "upgrade.remove_attribute",
        help: "removes the element (100,000 penya)",
        args: const { &[Arg::req("item", Kind::Num, "storage id of the item")] },
        run: |a, v| {
            let i = args::u32(a, v, "upgrade.remove_attribute", "item")?;
            remove_attribute(a, i)
        },
    });
    r.register(Verb {
        name: "upgrade.change_attribute",
        help: "the element change scroll (II_SYS_SYS_SCR_SOKCHANG) to element 1..5",
        args: const {
            &[
                Arg::req("item", Kind::Num, "storage id of the item"),
                Arg::req("scroll", Kind::Num, "storage id of the change scroll"),
                Arg::req("attribute", Kind::Num, "the new element (1..5)"),
            ]
        },
        run: |a, v| {
            let i = args::u32(a, v, "upgrade.change_attribute", "item")?;
            let s = args::u32(a, v, "upgrade.change_attribute", "scroll")?;
            let e = args::u32(a, v, "upgrade.change_attribute", "attribute")?;
            change_attribute(a, i, s, e as i32)
        },
    });
}
