//! The guild siege (Guild Combat, test plan item 33b): the master's bid and cancel, the bid window, the request
//! status, and upstream's admin view of the siege. Retail `_Common/eveschool.cpp` (`CGuildCombat::
//! GuildCombatRequest`, `GuildCombatCancel`, `SetRequestRanking`, `GuildCombatOpen`, `Process`), `WORLDSERVER/
//! DPSrvr.cpp` (`OnGCApp`, `OnGCRequestStatus`); upstream `flyff-game/src/social/siege`.
//!
//! Every request is one [`exchange`]: refusals come as `Text` (a message box, kind 2, or a chat line, kind 1) with the
//! text already filled in, or as a `DefinedText`; the answers as `GuildCombat{..}` subs. Reading the siege: [`panel`]
//! (upstream's read-only admin query, answered in the next tick).

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::exchange;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_game::admin::queries::content::siege::SiegePanel;
use flyff_game::admin::queries::content::{ContentPanel, PanelBody};
use flyff_game::admin::{AdminQuery, AdminQueryResult};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;

/// The quiet ticks after a siege request.
const QUIET: u32 = 4;

/// `InGuildCombat{GC_IN_APP{penya}}`: the master bids `penya` (the new total) for the guild.
pub fn bid(a: &mut Actor<'_>, penya: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.bid",
        Out::InGuildCombat(pb::InGuildCombat {
            sub: Some(pb::in_guild_combat::Sub::GcInApp(
                pb::in_guild_combat::GcInApp { penya },
            )),
        }),
        QUIET,
    )
}

/// `InGuildCombat{GC_IN_WINDOW}`: the master opens the bid window (`GC_IN_WINDOW{prize, my bid, min bid}`).
pub fn window(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.window",
        Out::InGuildCombat(pb::InGuildCombat {
            sub: Some(pb::in_guild_combat::Sub::GcInWindow(
                pb::in_guild_combat::GcInWindow {},
            )),
        }),
        QUIET,
    )
}

/// `OutGuildCombat`: the master withdraws the bid (the refund comes by mail).
pub fn cancel(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.cancel",
        Out::OutGuildCombat(pb::OutGuildCombat {}),
        QUIET,
    )
}

/// `RequestStatus`: the ranking as the client's window shows it (`GC_REQUEST_STATUS`).
pub fn request_status(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.request_status",
        Out::RequestStatus(pb::RequestStatus {}),
        QUIET,
    )
}

/// Upstream's admin view of the siege (state, bidders with rank and admission, next opening).
pub fn panel(a: &mut Actor<'_>) -> Result<SiegePanel, Failure> {
    match a.query(AdminQuery::Content(ContentPanel::GuildSiege))? {
        AdminQueryResult::Content(v) => match v.body {
            PanelBody::GuildSiege(p) => Ok(p),
            other => Err(a.failure("siege.panel", format!("{other:?}"))),
        },
        other => Err(a.failure("siege.panel", format!("{other:?}"))),
    }
}

/// Registers the siege verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "siege.bid",
        help: "the master bids penya (the new total) for the guild siege",
        args: const { &[Arg::req("penya", Kind::Num, "the bid in penya")] },
        run: |a, v| {
            let p = args::u32(a, v, "siege.bid", "penya")?;
            bid(a, p)
        },
    });
    r.register(Verb {
        name: "siege.window",
        help: "the master opens the siege bid window",
        args: &[],
        run: |a, _| window(a),
    });
    r.register(Verb {
        name: "siege.cancel",
        help: "the master withdraws the siege bid",
        args: &[],
        run: |a, _| cancel(a),
    });
    r.register(Verb {
        name: "siege.request_status",
        help: "the siege ranking as the bid window shows it",
        args: &[],
        run: |a, _| request_status(a),
    });
}
