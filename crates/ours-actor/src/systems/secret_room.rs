//! The Secret Room and its tax (test plan item 28a, issue #85): the master's bid, cancel and line-up at the side NPCs
//! (`MaFl_SecretRoom_EAST` in Flaris, `MaDa_SecretRoom_WEST` in Darkon), the entrance, the way out, the winner's
//! hunting ground and tax rates, the Heaven Tower's admission. Retail `_Common/SecretRoom.cpp` (`CSecretRoomMng`),
//! `_Common/Tax.cpp` (`CTax`), `WORLDSERVER/DPSrvr.cpp` (`OnSecretRoom*`, `OnTeleportSecretRoomDungeon`,
//! `OnSetTaxRate`, `OnTeleportToHeavenTower`); upstream `flyff-game/src/event/{secret_room,tax}`.
//!
//! Every request is one [`exchange`]: refusals come as a `DefinedText`, a silent drop as `Idle`. Reading the state:
//! [`panel`] and [`tax_panel`] (upstream's read-only admin queries, answered in the next tick).

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::exchange;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_game::admin::queries::content::secret_room::SecretRoomPanel;
use flyff_game::admin::queries::content::tax::TaxPanel;
use flyff_game::admin::queries::content::{ContentPanel, PanelBody};
use flyff_game::admin::{AdminQuery, AdminQueryResult};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;

/// The quiet ticks after a request.
const QUIET: u32 = 4;

/// `SecretRoomTenderOpenWndReq`: the master opens the bid window (`SecretRoomTenderOpenWndNtf{min_penya, my_tender}`).
pub fn tender_window(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::SecretRoomTenderOpenWndReq(pb::SecretRoomTenderOpenWndReq {});
    exchange(a, "secretroom.tender_window", m, QUIET)
}

/// `SecretRoomTender{penya}`: the master bids `penya` (the new total) on the side of the NPC he stands at.
pub fn tender(a: &mut Actor<'_>, penya: i32) -> Result<Report, Failure> {
    let m = Out::SecretRoomTender(pb::SecretRoomTender { penya });
    exchange(a, "secretroom.tender", m, QUIET)
}

/// `SecretRoomTenderCancelReturn`: the master withdraws the bid (the refund goes into the purse).
pub fn cancel(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::SecretRoomTenderCancelReturn(pb::SecretRoomTenderCancelReturn {});
    exchange(a, "secretroom.cancel", m, QUIET)
}

/// `SecretRoomTenderViewReq`: the side's ranking (`SecretRoomTenderViewNtf`), open to everybody.
pub fn tender_view(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::SecretRoomTenderViewReq(pb::SecretRoomTenderViewReq {});
    exchange(a, "secretroom.view", m, QUIET)
}

/// `SecretRoomLineUpOpenWndReq`: the master opens the line-up window (`SecretRoomLineUpOpenWndNtf`).
pub fn lineup_window(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::SecretRoomLineUpOpenWndReq(pb::SecretRoomLineUpOpenWndReq {});
    exchange(a, "secretroom.lineup_window", m, QUIET)
}

/// `SecretRoomLineUpMember{ids}`: the master submits the whole line-up (character ids).
pub fn lineup(a: &mut Actor<'_>, ids: &[u32]) -> Result<Report, Failure> {
    let m = Out::SecretRoomLineUpMember(pb::SecretRoomLineUpMember { ids: ids.to_vec() });
    exchange(a, "secretroom.lineup", m, QUIET)
}

/// `SecretRoomEntrance`: a line-up member enters the guild's room.
pub fn enter(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::SecretRoomEntrance(pb::SecretRoomEntrance {});
    exchange(a, "secretroom.enter", m, QUIET)
}

/// `SecretRoomTeleportToNpc`: leave the room for Madrigal (a master who does so gives the run up).
pub fn leave_room(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::SecretRoomTeleportToNpc(pb::SecretRoomTeleportToNpc {});
    exchange(a, "secretroom.leave", m, QUIET)
}

/// `SecretRoomTeleportToDungeon`: a member of the occupying guild enters the hunting ground (world 151) at the Darkon
/// NPC.
pub fn hunting_ground(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let m = Out::SecretRoomTeleportToDungeon(pb::SecretRoomTeleportToDungeon {});
    exchange(a, "secretroom.hunting_ground", m, QUIET)
}

/// `TaxSetTaxRate`: the master of the next occupying guild sets the rates (percent) of `continent` (15 East, 240 West)
/// from the next weekly change on. Refusals are silent.
pub fn set_tax(
    a: &mut Actor<'_>,
    continent: u32,
    sales_rate: i32,
    purchase_rate: i32,
) -> Result<Report, Failure> {
    let m = Out::TaxSetTaxRate(pb::TaxSetTaxRate {
        continent,
        sales_rate,
        purchase_rate,
    });
    exchange(a, "tax.set", m, QUIET)
}

/// `HeavenTowerTeleport{floor}`: pays the admission of floor 1..=5 at the `MMI_HEAVEN_TOWER` NPC (`MaFl_PrepaidCard`).
pub fn heaven_tower(a: &mut Actor<'_>, floor: i32) -> Result<Report, Failure> {
    let m = Out::HeavenTowerTeleport(pb::HeavenTowerTeleport { floor });
    exchange(a, "heaven.tower", m, QUIET)
}

/// One of upstream's admin content panels.
fn content(a: &mut Actor<'_>, p: ContentPanel) -> Result<PanelBody, Failure> {
    match a.query(AdminQuery::Content(p))? {
        AdminQueryResult::Content(v) => Ok(v.body),
        other => Err(a.failure("secretroom.panel", format!("{other:?}"))),
    }
}

/// Upstream's admin view of the Secret Room (manager, sides, tenders in rank order, line-ups, kills).
pub fn panel(a: &mut Actor<'_>) -> Result<SecretRoomPanel, Failure> {
    match content(a, ContentPanel::SecretRoom)? {
        PanelBody::SecretRoom(p) => Ok(p),
        other => Err(a.failure("secretroom.panel", format!("{other:?}"))),
    }
}

/// Upstream's admin view of the tax (owners, rates, counters).
pub fn tax_panel(a: &mut Actor<'_>) -> Result<TaxPanel, Failure> {
    match content(a, ContentPanel::Tax)? {
        PanelBody::Tax(p) => Ok(p),
        other => Err(a.failure("tax.panel", format!("{other:?}"))),
    }
}

/// A rate or penya argument as the wire's `i32`.
fn int(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// Registers the Secret Room and tax verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "secretroom.tender_window",
        help: "the master opens the Secret Room bid window (stand at a side NPC)",
        args: &[],
        run: |a, _| tender_window(a),
    });
    r.register(Verb {
        name: "secretroom.tender",
        help: "the master bids penya (the new total) for the Secret Room of this side",
        args: const { &[Arg::req("penya", Kind::Num, "the bid in penya")] },
        run: |a, v| {
            let p = args::u32(a, v, "secretroom.tender", "penya")?;
            tender(a, int(p))
        },
    });
    r.register(Verb {
        name: "secretroom.cancel",
        help: "the master withdraws the Secret Room bid",
        args: &[],
        run: |a, _| cancel(a),
    });
    r.register(Verb {
        name: "secretroom.view",
        help: "the Secret Room ranking of this side",
        args: &[],
        run: |a, _| tender_view(a),
    });
    r.register(Verb {
        name: "secretroom.lineup_window",
        help: "the master opens the Secret Room line-up window",
        args: &[],
        run: |a, _| lineup_window(a),
    });
    r.register(Verb {
        name: "secretroom.lineup",
        help: "the master submits the Secret Room line-up (character ids)",
        args: const {
            &[Arg::req(
                "ids",
                Kind::Str,
                "the character ids, comma separated",
            )]
        },
        run: |a, v| {
            let s = args::str(a, v, "secretroom.lineup", "ids")?;
            let mut ids = Vec::new();
            for t in s.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                match t.parse() {
                    Ok(n) => ids.push(n),
                    Err(_) => return Err(a.failure("secretroom.lineup", format!("not an id: {t}"))),
                }
            }
            lineup(a, &ids)
        },
    });
    r.register(Verb {
        name: "secretroom.enter",
        help: "enter the guild's Secret Room (line-up members, at the side NPC)",
        args: &[],
        run: |a, _| enter(a),
    });
    r.register(Verb {
        name: "secretroom.leave",
        help: "leave the Secret Room for Madrigal (a master gives the run up)",
        args: &[],
        run: |a, _| leave_room(a),
    });
    r.register(Verb {
        name: "secretroom.hunting_ground",
        help: "enter the occupying guild's hunting ground (at MaDa_SecretRoom_WEST)",
        args: &[],
        run: |a, _| hunting_ground(a),
    });
    r.register(Verb {
        name: "tax.set",
        help: "the next occupying guild's master sets the tax rates of a continent",
        args: const {
            &[
                Arg::req("continent", Kind::Num, "15 East, 240 West"),
                Arg::req("sales", Kind::Num, "the sales rate in percent"),
                Arg::req("purchase", Kind::Num, "the purchase rate in percent"),
            ]
        },
        run: |a, v| {
            let c = args::u32(a, v, "tax.set", "continent")?;
            let s = args::u32(a, v, "tax.set", "sales")?;
            let p = args::u32(a, v, "tax.set", "purchase")?;
            set_tax(a, c, int(s), int(p))
        },
    });
    r.register(Verb {
        name: "heaven.tower",
        help: "pay for and enter a Heaven Tower floor (at MaFl_PrepaidCard)",
        args: const { &[Arg::req("floor", Kind::Num, "1..5")] },
        run: |a, v| {
            let f = args::u32(a, v, "heaven.tower", "floor")?;
            heaven_tower(a, int(f))
        },
    });
}
