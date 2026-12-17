//! Stat points: `ModifyStatus` spends points on STR/STA/DEX/INT in one request (`flyff-game/src/stats/points.rs`
//! `modify_status`: applied = `SetState` to self, refused = `DefinedText`); `IncStatLevel` raises one stat by one
//! (`SetStatLevel` to the players around; a refusal is silent).

use crate::actor::Actor;
use crate::report::{Failure, Report, Settled};
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use serde_json::{Value, json};

/// What the server last told the client about its progress, folded as the messages arrive (`systems::observe`):
/// the EXACT EXP (the admin detail has only a permille), level, skill points, PK value and sex. From `SpawnSelf`,
/// `SetExperience` (every EXP / level / skill-point change, `/lv` too) and `PkRelation{PkValue}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// `GetExp1()`: the EXP inside the current level.
    pub exp: i64,
    /// The level.
    pub level: u32,
    /// The unspent skill points.
    pub skill_point: i32,
    /// `m_nSkillLevel`: every skill point ever granted (retail `AddSkillPoint` caps it per job).
    pub skill_level: i32,
    /// The PK value.
    pub pk_value: i32,
    /// 0 male, 1 female.
    pub sex: u32,
}

/// The folded [`Progress`] (default before the actor's own spawn arrived).
pub fn progress(a: &Actor<'_>) -> Progress {
    a.ext_ref::<Progress>().copied().unwrap_or_default()
}

/// Folds one arriving event into [`Progress`] (`systems::observe`).
pub(crate) fn observe(a: &mut Actor<'_>, e: &crate::Event) {
    let me = a.obj_id;
    let mine = e.obj_id == 0 || e.obj_id == me;
    match &e.msg {
        Msg::SpawnSelf(s) if e.obj_id == me => {
            let p = a.ext::<Progress>();
            if let Some(pl) = &s.player {
                p.level = pl.level;
                p.pk_value = pl.pk_value;
                p.sex = pl.sex;
            }
            if let Some(sf) = &s.self_ {
                p.exp = sf.exp;
                p.skill_point = sf.skill_point;
                p.skill_level = sf.skill_level;
            }
        }
        Msg::SetExperience(x) if mine => {
            let p = a.ext::<Progress>();
            p.exp = x.exp;
            p.level = x.level;
            p.skill_point = x.skill_point;
            p.skill_level = x.skill_level;
        }
        Msg::PkRelation(r) if mine => {
            if let Some(pb::pk_relation::Sub::PkValue(v)) = &r.sub {
                a.ext::<Progress>().pk_value = v.pk_value;
            }
        }
        _ => {}
    }
}

/// `IncStatLevel.stat_id` values.
pub const STR: i32 = 100;
/// STA.
pub const STA: i32 = 101;
/// DEX.
pub const DEX: i32 = 102;
/// INT.
pub const INT: i32 = 103;

/// Spends stat points: `[str, sta, dex, int]` added at once. Applied = `SetState` to self with the points left
/// lowered by the sum; a refusal (more than the points left, a negative value, nothing) is silent upstream
/// (`stats/points.rs` `modify_status`), so silence fails as "refused silently".
pub fn spend(a: &mut Actor<'_>, add: [i32; 4]) -> Result<Report, Failure> {
    let left = i64::from(a.detail()?.stat_points);
    let sum: i64 = add.iter().map(|&n| i64::from(n)).sum();
    a.run("stats.spend", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::ModifyStatus(pb::ModifyStatus {
            str: add[0],
            sta: add[1],
            dex: add[2],
            int: add[3],
        }))?;
        let s = a.settle(mark, 20, Some(8), |_, ev| {
            ev.iter().find_map(|e| match &e.msg {
                // this spend's own SetState: the points left went down by the sum
                Msg::SetState(st)
                    if (e.obj_id == 0 || e.obj_id == me)
                        && i64::from(st.remain_gp) == left - sum =>
                {
                    Some("applied".to_owned())
                }
                _ => None,
            })
        })?;
        if !s.done() {
            let texts = a.texts_since(mark);
            return Err(a.failure(
                "stats.spend",
                format!(
                    "{add:?} with {left} points: refused silently ({:?}); texts {texts:?}",
                    s.outcome
                ),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"add": add})))
    })
}

/// Raises one stat (`STR` .. `INT`) by one point; settles on its `SetStatLevel`, else fails (refusals are
/// silent: no points left, a bad id).
pub fn raise(a: &mut Actor<'_>, stat: i32) -> Result<Report, Failure> {
    a.run("stats.raise", move |a| {
        let start = a.now();
        let mark = a.log.len();
        let me = a.obj_id;
        a.send(pb::client_envelope::Msg::IncStatLevel(pb::IncStatLevel {
            stat_id: stat,
        }))?;
        let s = a.settle(mark, 10, None, |_, ev| {
            ev.iter()
                .any(|e| {
                    (e.obj_id == me || e.obj_id == 0)
                        && matches!(&e.msg, Msg::SetStatLevel(l) if l.stat_id == stat)
                })
                .then(|| "raised".to_owned())
        })?;
        if !s.done() {
            return Err(a.failure(
                "stats.raise",
                format!("stat {stat}: no SetStatLevel (refused)"),
            ));
        }
        Ok(Settled::new(s.outcome, s.ticks, start).with(json!({"stat": stat})))
    })
}

fn verb_spend(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let n = |k: &str| {
        v.get(k)
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(0)
    };
    spend(a, [n("str"), n("sta"), n("dex"), n("int")])
}

fn verb_raise(a: &mut Actor<'_>, v: &Value) -> Result<Report, Failure> {
    let stat = match args::str(a, v, "stats.raise", "stat")?
        .to_ascii_lowercase()
        .as_str()
    {
        "str" => STR,
        "sta" => STA,
        "dex" => DEX,
        "int" => INT,
        other => {
            return Err(a.failure(
                "stats.raise",
                format!("stat {other}: one of str, sta, dex, int"),
            ));
        }
    };
    raise(a, stat)
}

/// Registers `stats.spend` and `stats.raise`.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "stats.spend",
        help: "spend stat points on several stats at once",
        args: const {
            &[
                Arg::opt("str", Kind::Num, "points to add (default 0)"),
                Arg::opt("sta", Kind::Num, "points to add (default 0)"),
                Arg::opt("dex", Kind::Num, "points to add (default 0)"),
                Arg::opt("int", Kind::Num, "points to add (default 0)"),
            ]
        },
        run: verb_spend,
    });
    r.register(Verb {
        name: "stats.raise",
        help: "raise one stat by one point",
        args: const { &[Arg::req("stat", Kind::Str, "str | sta | dex | int")] },
        run: verb_raise,
    });
}
