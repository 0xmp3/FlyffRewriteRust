//! The bank (test plan item 11): the window at a banker NPC (`MMI_BANKING`), the PIN, items and penya in and out.
//! Retail `WORLDSERVER/DPSrvr.cpp:3198-4040`; upstream `flyff-game/src/econ/bank`. Answers: `BankWindow{mode}`
//! (0 = the PIN is still "0000", 1 = asks for it), `ConfirmBankPass{ok}`, `ChangeBankPassNtf{ok}`,
//! `PutItemBank{slot, item}` (the bank's copy: its `obj_id` names it for [`get`]), `GetItemBank`,
//! `PutGoldBank{gold, bank_gold}`, `BankIsFull`. A request the server drops answers nothing: `Idle`.
//!
//! `slot` is the account slot of the bank compartment: the actor's own is its character's slot (0 for an actor).

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::exchange;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;

/// The quiet ticks after a bank request.
const QUIET: u32 = 3;

/// Opens the bank window (at a banker; `obj_id` / `item_id` 0 / `NULL_ID` = no instant-bank item).
pub fn open(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "bank.open",
        Out::OpenBankWnd(pb::OpenBankWnd {
            obj_id: u32::MAX,
            item_id: 0,
        }),
        QUIET,
    )
}

/// Types the PIN.
pub fn confirm(a: &mut Actor<'_>, pin: &str) -> Result<Report, Failure> {
    exchange(
        a,
        "bank.confirm",
        Out::ConfirmBank(pb::ConfirmBank {
            pass: pin.to_owned(),
            obj_id: u32::MAX,
            item_id: 0,
        }),
        QUIET,
    )
}

/// Changes the PIN.
pub fn change_pin(a: &mut Actor<'_>, old: &str, new: &str) -> Result<Report, Failure> {
    exchange(
        a,
        "bank.change_pin",
        Out::ChangeBankPassReq(pb::ChangeBankPassReq {
            old_pass: old.to_owned(),
            new_pass: new.to_owned(),
            obj_id: u32::MAX,
            item_id: 0,
        }),
        QUIET,
    )
}

/// Puts `num` of the held item `obj_id` (storage id) into compartment `slot`.
pub fn put(a: &mut Actor<'_>, slot: u32, obj_id: u32, num: i32) -> Result<Report, Failure> {
    exchange(
        a,
        "bank.put",
        Out::PutItemBack(pb::PutItemBack { slot, obj_id, num }),
        QUIET,
    )
}

/// Takes `num` of the bank's item `obj_id` (the bank's id, from `PutItemBank`) out of compartment `slot`.
pub fn get(a: &mut Actor<'_>, slot: u32, obj_id: u32, num: i32) -> Result<Report, Failure> {
    exchange(
        a,
        "bank.get",
        Out::GetItemBack(pb::GetItemBack { slot, obj_id, num }),
        QUIET,
    )
}

/// Puts penya into compartment `slot`.
pub fn put_gold(a: &mut Actor<'_>, slot: u32, gold: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "bank.put_gold",
        Out::PutGoldBack(pb::PutGoldBack { slot, gold }),
        QUIET,
    )
}

/// Takes penya out of compartment `slot`.
pub fn get_gold(a: &mut Actor<'_>, slot: u32, gold: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "bank.get_gold",
        Out::GetGoldBack(pb::GetGoldBack { slot, gold }),
        QUIET,
    )
}

/// Closes the bank window.
pub fn close(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "bank.close",
        Out::CloseBankWnd(pb::CloseBankWnd {}),
        QUIET,
    )
}

/// Registers the bank verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "bank.open",
        help: "opens the bank window (stand at a banker); data.events has BankWindow",
        args: &[],
        run: |a, _| open(a),
    });
    r.register(Verb {
        name: "bank.confirm",
        help: "types the bank PIN; ConfirmBankPass{ok}",
        args: const { &[Arg::req("pin", Kind::Str, "four digits")] },
        run: |a, v| {
            let pin = args::str(a, v, "bank.confirm", "pin")?.to_owned();
            confirm(a, &pin)
        },
    });
    r.register(Verb {
        name: "bank.put",
        help: "puts a held item (storage id) into the bank",
        args: const {
            &[
                Arg::req("item", Kind::Num, "storage id"),
                Arg::opt("num", Kind::Num, "how many (default 1)"),
                Arg::opt("slot", Kind::Num, "account slot (default 0)"),
            ]
        },
        run: |a, v| {
            let item = args::u32(a, v, "bank.put", "item")?;
            let num = args::u32_or(v, "num", 1) as i32;
            put(a, args::u32_or(v, "slot", 0), item, num)
        },
    });
    r.register(Verb {
        name: "bank.get",
        help: "takes an item out of the bank (the bank's id from PutItemBank)",
        args: const {
            &[
                Arg::req("item", Kind::Num, "the bank's id"),
                Arg::opt("num", Kind::Num, "how many (default 1)"),
                Arg::opt("slot", Kind::Num, "account slot (default 0)"),
            ]
        },
        run: |a, v| {
            let item = args::u32(a, v, "bank.get", "item")?;
            let num = args::u32_or(v, "num", 1) as i32;
            get(a, args::u32_or(v, "slot", 0), item, num)
        },
    });
    r.register(Verb {
        name: "bank.put_gold",
        help: "puts penya into the bank",
        args: const { &[Arg::req("gold", Kind::Num, "penya")] },
        run: |a, v| {
            let g = args::u32(a, v, "bank.put_gold", "gold")?;
            put_gold(a, 0, g)
        },
    });
    r.register(Verb {
        name: "bank.get_gold",
        help: "takes penya out of the bank",
        args: const { &[Arg::req("gold", Kind::Num, "penya")] },
        run: |a, v| {
            let g = args::u32(a, v, "bank.get_gold", "gold")?;
            get_gold(a, 0, g)
        },
    });
    r.register(Verb {
        name: "bank.close",
        help: "closes the bank window",
        args: &[],
        run: |a, _| close(a),
    });
}
