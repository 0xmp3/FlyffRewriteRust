//! The player stall ("private shop", test plan item 11): register goods while closed, open with a title, a
//! visitor browses and buys. Retail `WORLDSERVER/DPSrvr.cpp:8928-9325`, `_Common/MoverItem.cpp`
//! `CVTInfo::VendorSellItem`; upstream `flyff-game/src/econ/vendor`. Answers: `RegisterPVendorItemNtf`,
//! `PVendorOpenNtf` (near), `PVendorItem` (the visitor's view), `PVendorItemNum{remaining, buyer_name}`;
//! refusals as texts.

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::exchange;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;

const QUIET: u32 = 3;

/// Registers `num` of the held item `obj_id` (storage id) in stall slot `slot` at `cost` penya each.
pub fn register_item(
    a: &mut Actor<'_>,
    slot: u32,
    obj_id: u32,
    num: i32,
    cost: i32,
) -> Result<Report, Failure> {
    exchange(
        a,
        "vendor.register",
        Out::RegisterPVendorItemReq(pb::RegisterPVendorItemReq {
            slot,
            item_type: 0,
            obj_id,
            num,
            cost,
        }),
        QUIET,
    )
}

/// Opens the stall.
pub fn open(a: &mut Actor<'_>, title: &str) -> Result<Report, Failure> {
    exchange(
        a,
        "vendor.open",
        Out::PVendorOpenReq(pb::PVendorOpenReq {
            title: title.to_owned(),
        }),
        QUIET,
    )
}

/// Closes the own stall (`vendor` = the own object id).
pub fn close(a: &mut Actor<'_>) -> Result<Report, Failure> {
    let me = a.obj_id;
    exchange(
        a,
        "vendor.close",
        Out::PVendorCloseReq(pb::PVendorCloseReq { vendor: me }),
        QUIET,
    )
}

/// Browses the stall of `vendor` (object id): `PVendorItem` in the log.
pub fn browse(a: &mut Actor<'_>, vendor: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "vendor.browse",
        Out::QueryPVendorItem(pb::QueryPVendorItem { vendor }),
        QUIET,
    )
}

/// Closes the window of the stall of `vendor` that the actor browses (a second [`browse`] needs it).
pub fn stop_browsing(a: &mut Actor<'_>, vendor: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "vendor.stop_browsing",
        Out::PVendorCloseReq(pb::PVendorCloseReq { vendor }),
        QUIET,
    )
}

/// Buys `num` of stall slot `slot` (item `item_id`) of `vendor`.
pub fn buy(
    a: &mut Actor<'_>,
    vendor: u32,
    slot: u32,
    item_id: u32,
    num: i32,
) -> Result<Report, Failure> {
    exchange(
        a,
        "vendor.buy",
        Out::BuyPVendorItem(pb::BuyPVendorItem {
            vendor,
            slot,
            item_id,
            num,
        }),
        QUIET,
    )
}

/// Registers the stall verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "vendor.register",
        help: "puts a held item into the (closed) stall: slot, item (storage id), num, cost",
        args: const {
            &[
                Arg::req("slot", Kind::Num, "stall slot"),
                Arg::req("item", Kind::Num, "storage id"),
                Arg::req("num", Kind::Num, "how many"),
                Arg::req("cost", Kind::Num, "penya each"),
            ]
        },
        run: |a, v| {
            let s = args::u32(a, v, "vendor.register", "slot")?;
            let i = args::u32(a, v, "vendor.register", "item")?;
            let n = args::u32(a, v, "vendor.register", "num")? as i32;
            let c = args::u32(a, v, "vendor.register", "cost")? as i32;
            register_item(a, s, i, n, c)
        },
    });
    r.register(Verb {
        name: "vendor.open",
        help: "opens the stall with a title",
        args: const { &[Arg::req("title", Kind::Str, "the stall's title")] },
        run: |a, v| {
            let t = args::str(a, v, "vendor.open", "title")?.to_owned();
            open(a, &t)
        },
    });
    r.register(Verb {
        name: "vendor.close",
        help: "closes the own stall",
        args: &[],
        run: |a, _| close(a),
    });
    r.register(Verb {
        name: "vendor.browse",
        help: "browses another player's stall",
        args: const { &[Arg::req("vendor", Kind::Target, "the stall's owner")] },
        run: |a, v| {
            let t = args::target(a, v, "vendor.browse", "vendor")?;
            browse(a, t)
        },
    });
    r.register(Verb {
        name: "vendor.buy",
        help: "buys from another player's stall",
        args: const {
            &[
                Arg::req("vendor", Kind::Target, "the stall's owner"),
                Arg::req("slot", Kind::Num, "stall slot"),
                Arg::req("item_id", Kind::Num, "the item's id"),
                Arg::opt("num", Kind::Num, "how many (default 1)"),
            ]
        },
        run: |a, v| {
            let t = args::target(a, v, "vendor.buy", "vendor")?;
            let s = args::u32(a, v, "vendor.buy", "slot")?;
            let i = args::u32(a, v, "vendor.buy", "item_id")?;
            buy(a, t, s, i, args::u32_or(v, "num", 1) as i32)
        },
    });
}
