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

/// `SelectPlayerGuildCombat`: the master or a kingpin opens the line-up editor (`window`, the other fields unused)
/// or submits the line-up `ids` with `defender` (answer `GC_SELECTPLAYER`; after a submission the guild gets
/// `GC_GUILDSTATUS` and `GC_WARPLAYERLIST`).
pub fn select_player(
    a: &mut Actor<'_>,
    window: bool,
    defender: u32,
    ids: &[u32],
) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.select_player",
        Out::SelectPlayerGuildCombat(pb::SelectPlayerGuildCombat {
            window,
            defender,
            ids: ids.to_vec(),
        }),
        QUIET,
    )
}

/// `SelectMapGuildCombat`: a selected player picks his entry gate (0..=3, 99 = random).
pub fn select_map(a: &mut Actor<'_>, map: i32) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.select_map",
        Out::SelectMapGuildCombat(pb::SelectMapGuildCombat { map }),
        QUIET,
    )
}

/// `JoinGuildCombat`: enter the siege world at the entry NPC (`MMI_GUILDWAR_JOIN`, `MaFl_GuildWar` in Flaris).
pub fn join(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.join",
        Out::JoinGuildCombat(pb::JoinGuildCombat {}),
        QUIET,
    )
}

/// `TeleGuildCombat`: leave the siege world for Madrigal.
pub fn tele(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.tele",
        Out::TeleGuildCombat(pb::TeleGuildCombat {}),
        QUIET,
    )
}

/// `GetPenyaGuildGuildCombat`: the master claims the guild's refund or prize (`GC_GETPENYAGUILD{result, penya}`).
pub fn claim_guild(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.claim_guild",
        Out::GetPenyaGuildGuildCombat(pb::GetPenyaGuildGuildCombat {}),
        QUIET,
    )
}

/// `GetPenyaPlayerGuildCombat`: the best player claims the prize (`GC_GETPENYAPLAYER{result, penya}`).
pub fn claim_player(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.claim_player",
        Out::GetPenyaPlayerGuildCombat(pb::GetPenyaPlayerGuildCombat {}),
        QUIET,
    )
}

/// `PlayerPointGuildCombat`: the cross-siege player ranking (`GC_PLAYERPOINT`).
pub fn player_point(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "siege.player_point",
        Out::PlayerPointGuildCombat(pb::PlayerPointGuildCombat {}),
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
    r.register(Verb {
        name: "siege.lineup_window",
        help: "the master or a kingpin opens the siege line-up editor",
        args: &[],
        run: |a, _| select_player(a, true, 0, &[]),
    });
    r.register(Verb {
        name: "siege.lineup",
        help: "the master or a kingpin submits the siege line-up: the defender, then the players (character ids)",
        args: const {
            &[
                Arg::req("defender", Kind::Num, "the defender's character id"),
                Arg::req("ids", Kind::Str, "the players' character ids, comma separated"),
            ]
        },
        run: |a, v| {
            let d = args::u32(a, v, "siege.lineup", "defender")?;
            let s = args::str(a, v, "siege.lineup", "ids")?;
            let mut ids = Vec::new();
            for t in s.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                match t.parse() {
                    Ok(n) => ids.push(n),
                    Err(_) => return Err(a.failure("siege.lineup", format!("not an id: {t}"))),
                }
            }
            select_player(a, false, d, &ids)
        },
    });
    r.register(Verb {
        name: "siege.map",
        help: "a selected player picks his siege entry gate (0..3, 99 random)",
        args: const { &[Arg::req("map", Kind::Num, "the gate")] },
        run: |a, v| {
            let m = args::u32(a, v, "siege.map", "map")?;
            select_map(a, i32::try_from(m).unwrap_or(i32::MAX))
        },
    });
    r.register(Verb {
        name: "siege.join",
        help: "enter the siege world (stand at the entry NPC MaFl_GuildWar first)",
        args: &[],
        run: |a, _| join(a),
    });
    r.register(Verb {
        name: "siege.tele",
        help: "leave the siege world for Madrigal",
        args: &[],
        run: |a, _| tele(a),
    });
    r.register(Verb {
        name: "siege.claim_guild",
        help: "the master claims the guild's siege refund or prize",
        args: &[],
        run: |a, _| claim_guild(a),
    });
    r.register(Verb {
        name: "siege.claim_player",
        help: "the best player claims the siege prize",
        args: &[],
        run: |a, _| claim_player(a),
    });
    r.register(Verb {
        name: "siege.player_point",
        help: "the cross-siege player ranking",
        args: &[],
        run: |a, _| player_point(a),
    });
}
