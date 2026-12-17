//! The lord system (test plan item 23; v12 `__LORD`): the candidacy deposit, the pledge, the vote, the lord events
//! and the lord skills. Retail `WORLDSERVER/slord.cpp` (the world-side requirements), `WORLDSERVER/DPSrvr.cpp`
//! (`OnElection*`, `OnLEventCreate`, `OnLordSkillUse`), `databaseserver/tlord.cpp` (the calendar, refunds, lord
//! items, the minute timer); upstream `flyff-game/src/event/lord`.
//!
//! Every request is one [`exchange`] (`texts` = the refusals, `events` = what came back). The state is read from
//! upstream's read-only admin lord panel ([`panel`]): the lord, the election with its candidates, the running events,
//! the skill cooldowns.

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::exchange;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_game::admin::queries::content::lord::LordPanel;
use flyff_game::admin::queries::content::{ContentPanel, PanelBody};
use flyff_game::admin::{AdminQuery, AdminQueryResult};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;

/// The quiet ticks after a lord request (the deposit, vote and event go through the database in retail: upstream
/// answers in the tick).
const QUIET: u32 = 4;

/// `ElectionAddDepositReq{total}`: raises the actor's deposit to `total` penya (at an `MMI_LORD_TENDER` NPC).
pub fn deposit(a: &mut Actor<'_>, total: i64) -> Result<Report, Failure> {
    exchange(
        a,
        "lord.deposit",
        Out::ElectionAddDepositReq(pb::ElectionAddDepositReq { total }),
        QUIET,
    )
}

/// `ElectionSetPledgeReq{pledge}`.
pub fn pledge(a: &mut Actor<'_>, text: &str) -> Result<Report, Failure> {
    exchange(
        a,
        "lord.pledge",
        Out::ElectionSetPledgeReq(pb::ElectionSetPledgeReq {
            pledge: text.to_owned(),
        }),
        QUIET,
    )
}

/// `ElectionIncVoteReq{candidate}`: votes for the character `candidate` (at an `MMI_LORD_VOTE` NPC).
pub fn vote(a: &mut Actor<'_>, candidate: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "lord.vote",
        Out::ElectionIncVoteReq(pb::ElectionIncVoteReq { candidate }),
        QUIET,
    )
}

/// `LEventCreateReq{e_index, i_index}`: a lord event with the EXP row `e` and the drop row `i` of `lordevent.inc`
/// (at an `MMI_LORD_EVENT` NPC).
pub fn event(a: &mut Actor<'_>, e: i32, i: i32) -> Result<Report, Failure> {
    exchange(
        a,
        "lord.event",
        Out::LEventCreateReq(pb::LEventCreateReq {
            e_index: e,
            i_index: i,
        }),
        QUIET,
    )
}

/// `LordSkillUseReq{skill, target_name}` (`target` = a character name, empty for a self skill).
pub fn skill(a: &mut Actor<'_>, skill: i32, target: &str) -> Result<Report, Failure> {
    exchange(
        a,
        "lord.skill",
        Out::LordSkillUseReq(pb::LordSkillUseReq {
            skill,
            target_name: target.to_owned(),
        }),
        QUIET,
    )
}

/// Upstream's admin lord panel.
pub fn panel(a: &mut Actor<'_>) -> Result<LordPanel, Failure> {
    match a.query(AdminQuery::Content(ContentPanel::Lord))? {
        AdminQueryResult::Content(v) => match v.body {
            PanelBody::Lord(p) => Ok(p),
            other => Err(a.failure("lord.panel", format!("{other:?}"))),
        },
        other => Err(a.failure("lord.panel", format!("{other:?}"))),
    }
}

/// Registers the lord verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "lord.deposit",
        help: "raises the candidacy deposit to a total (at the lord's aide)",
        args: const { &[Arg::req("total", Kind::Num, "the new total in penya")] },
        run: |a, v| {
            let t = args::u32(a, v, "lord.deposit", "total")?;
            deposit(a, i64::from(t))
        },
    });
    r.register(Verb {
        name: "lord.pledge",
        help: "sets the candidate's pledge (the vote phase; a second costs 1,000,000)",
        args: const { &[Arg::req("pledge", Kind::Str, "the pledge text")] },
        run: |a, v| {
            let t = args::str(a, v, "lord.pledge", "pledge")?.to_owned();
            pledge(a, &t)
        },
    });
    r.register(Verb {
        name: "lord.event",
        help: "the lord starts a lord event (rows of lordevent.inc; at the lord's aide)",
        args: const {
            &[
                Arg::req("exp", Kind::Num, "the EXP row"),
                Arg::req("item", Kind::Num, "the drop row"),
            ]
        },
        run: |a, v| {
            let e = args::u32(a, v, "lord.event", "exp")?;
            let i = args::u32(a, v, "lord.event", "item")?;
            event(
                a,
                i32::try_from(e).unwrap_or(i32::MAX),
                i32::try_from(i).unwrap_or(i32::MAX),
            )
        },
    });
    r.register(Verb {
        name: "lord.vote",
        help: "votes for a candidate (a character id; at the lord's aide)",
        args: const {
            &[Arg::req(
                "candidate",
                Kind::Num,
                "the candidate's character id",
            )]
        },
        run: |a, v| {
            let c = args::u32(a, v, "lord.vote", "candidate")?;
            vote(a, c)
        },
    });
    r.register(Verb {
        name: "lord.skill",
        help: "uses a lord skill on a character by name (empty for self)",
        args: const {
            &[
                Arg::req("skill", Kind::Num, "the skill id (LI_*)"),
                Arg::opt("target", Kind::Str, "a character name"),
            ]
        },
        run: |a, v| {
            let s = args::u32(a, v, "lord.skill", "skill")?;
            let t = v
                .get("target")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            skill(a, i32::try_from(s).unwrap_or(i32::MAX), &t)
        },
    });
}
