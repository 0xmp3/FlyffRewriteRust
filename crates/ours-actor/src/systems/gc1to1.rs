//! The 1:1 guild combat (test plan item 28b): the tender, its window, the ranking, the cancel and the failed tender's
//! refund, the line-up, the two teleports, and upstream's admin view. Retail `_Common/GuildCombat1to1.cpp`
//! (`CGuildCombat1to1Mng`), `WORLDSERVER/DPSrvr.cpp` (`OnGC1to1*`); upstream `flyff-game/src/social/gc1to1`.
//!
//! Every request is one [`exchange`]: refusals come as a `DefinedText` or as a `Text` (a message box, kind 2), the
//! answers as `Gc1to1*Ntf`, the states as `Gc1to1NowState` (0..=3 the event, 100..=104 the arena) and
//! `Gc1to1WarResult`. Reading the event: [`panel`] (upstream's read-only admin query, answered in the next tick).

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::exchange;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_game::admin::queries::content::gc1to1::Gc1to1Panel;
use flyff_game::admin::queries::content::{ContentPanel, PanelBody};
use flyff_game::admin::{AdminQuery, AdminQueryResult};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;

/// The quiet ticks after a request.
const QUIET: u32 = 4;

/// `Gc1to1TenderOpenWndReq`: the master opens the tender window (`Gc1to1TenderOpenWndNtf{my tender, the minimum}`).
pub fn window(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.window",
        Out::Gc1to1TenderOpenWndReq(pb::Gc1to1TenderOpenWndReq {}),
        QUIET,
    )
}

/// `Gc1to1TenderViewReq`: anybody looks at the ranking (`Gc1to1TenderViewNtf`).
pub fn view(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.view",
        Out::Gc1to1TenderViewReq(pb::Gc1to1TenderViewReq {}),
        QUIET,
    )
}

/// `Gc1to1Tender{penya}`: the master tenders `penya` (the new total) for the guild.
pub fn tender(a: &mut Actor<'_>, penya: i32) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.tender",
        Out::Gc1to1Tender(pb::Gc1to1Tender { penya }),
        QUIET,
    )
}

/// `Gc1to1TenderCancel`: the master withdraws the tender (the refund goes into the purse).
pub fn cancel(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.cancel",
        Out::Gc1to1TenderCancel(pb::Gc1to1TenderCancel {}),
        QUIET,
    )
}

/// `Gc1to1TenderFailed`: the master claims the refund of a tender that was not admitted.
pub fn claim(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.claim",
        Out::Gc1to1TenderFailed(pb::Gc1to1TenderFailed {}),
        QUIET,
    )
}

/// `Gc1to1MemberLineUpOpenWndReq`: the master or a kingpin opens the line-up window
/// (`Gc1to1MemberLineUpOpenWndNtf{level, min, max, stored ids}`).
pub fn lineup_window(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.lineup_window",
        Out::Gc1to1MemberLineUpOpenWndReq(pb::Gc1to1MemberLineUpOpenWndReq {}),
        QUIET,
    )
}

/// `Gc1to1MemberLineUp{ids}`: the master or a kingpin submits the fighters (character ids) in fight order.
pub fn lineup(a: &mut Actor<'_>, ids: &[u32]) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.lineup",
        Out::Gc1to1MemberLineUp(pb::Gc1to1MemberLineUp { ids: ids.to_vec() }),
        QUIET,
    )
}

/// `Gc1to1TeleportToNpc`: during the entrance time, to the managers in Flaris.
pub fn to_npc(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.to_npc",
        Out::Gc1to1TeleportToNpc(pb::Gc1to1TeleportToNpc {}),
        QUIET,
    )
}

/// `Gc1to1TeleportToStage`: during the entrance time, into the waiting area of the guild's arena.
pub fn to_stage(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "gc1to1.to_stage",
        Out::Gc1to1TeleportToStage(pb::Gc1to1TeleportToStage {}),
        QUIET,
    )
}

/// Upstream's admin view of the event (state, tenders in rank order, failed tenders, arenas, next opening).
pub fn panel(a: &mut Actor<'_>) -> Result<Gc1to1Panel, Failure> {
    match a.query(AdminQuery::Content(ContentPanel::Gc1to1))? {
        AdminQueryResult::Content(v) => match v.body {
            PanelBody::Gc1to1(p) => Ok(p),
            other => Err(a.failure("gc1to1.panel", format!("{other:?}"))),
        },
        other => Err(a.failure("gc1to1.panel", format!("{other:?}"))),
    }
}

/// Registers the 1:1 guild combat verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "gc1to1.window",
        help: "the master opens the 1:1 guild combat tender window",
        args: &[],
        run: |a, _| window(a),
    });
    r.register(Verb {
        name: "gc1to1.view",
        help: "the 1:1 guild combat ranking and the time to the next opening",
        args: &[],
        run: |a, _| view(a),
    });
    r.register(Verb {
        name: "gc1to1.tender",
        help: "the master tenders penya (the new total) for the 1:1 guild combat",
        args: const { &[Arg::req("penya", Kind::Num, "the tender in penya")] },
        run: |a, v| {
            let p = args::u32(a, v, "gc1to1.tender", "penya")?;
            match i32::try_from(p) {
                Ok(p) => tender(a, p),
                Err(_) => Err(a.failure("gc1to1.tender", format!("{p} is above INT_MAX"))),
            }
        },
    });
    r.register(Verb {
        name: "gc1to1.cancel",
        help: "the master withdraws the 1:1 guild combat tender",
        args: &[],
        run: |a, _| cancel(a),
    });
    r.register(Verb {
        name: "gc1to1.claim",
        help: "the master claims the refund of a tender that was not admitted",
        args: &[],
        run: |a, _| claim(a),
    });
    r.register(Verb {
        name: "gc1to1.lineup_window",
        help: "the master or a kingpin opens the 1:1 line-up window",
        args: &[],
        run: |a, _| lineup_window(a),
    });
    r.register(Verb {
        name: "gc1to1.lineup",
        help: "the master or a kingpin submits the 1:1 fighters in fight order (character ids)",
        args: const {
            &[Arg::req(
                "ids",
                Kind::Str,
                "the fighters' character ids, comma separated",
            )]
        },
        run: |a, v| {
            let s = args::str(a, v, "gc1to1.lineup", "ids")?;
            let mut ids = Vec::new();
            for t in s.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                match t.parse() {
                    Ok(n) => ids.push(n),
                    Err(_) => return Err(a.failure("gc1to1.lineup", format!("not an id: {t}"))),
                }
            }
            lineup(a, &ids)
        },
    });
    r.register(Verb {
        name: "gc1to1.to_npc",
        help: "during the entrance time: to the 1:1 guild combat managers in Flaris",
        args: &[],
        run: |a, _| to_npc(a),
    });
    r.register(Verb {
        name: "gc1to1.to_stage",
        help: "during the entrance time: a fighter enters the waiting area of his arena",
        args: &[],
        run: |a, _| to_stage(a),
    });
}
