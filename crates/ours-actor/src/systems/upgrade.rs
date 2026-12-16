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
        if let Some(last) = a.ext::<UpgradeState>().last {
            while a.now() < last + PACE_TICKS {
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
}
