//! Tax (test coverage plan, item 24): the weekly tax change without a continent owner, and what shops charge then,
//! against retail V15's C++ (VS19 `Source`, `__TAX`, `__VER >= 12`).
//!
//! A continent's rates come from the Secret Room's winning guild (items 13 / 28, M). A new entry starts set
//! (`__TAXINFO()`: `bSetTaxRate = TRUE;`, `Tax.h:75`; an empty DB stores just that, `LoadTaxInfo` ~742), and only
//! `CTax::SetNextSecretRoomGuild` with a real winner clears it (`Tax.cpp:333`; its only caller is the Secret Room's
//! `MONSTER_WIN` branch, `SecretRoom.cpp:1236`, so its `NULL_ID` branch is never reached in V15; brief review,
//! 2026-12-17). `SetChangeNextTax` (`:231`) then gives a SET entry its next rates, zero without a winner (`nTaxRate =
//! nNextTaxRate`); `MinTaxRate` (5, `Tax.lua`) only goes to a winner who set nothing. So with no winner, retail's
//! change leaves both rates at 0 and shops untaxed (`GetPurchaseTaxRate` = `nTaxRate * 0.1f * 0.1f` = 0). Upstream
//! reaches the same state by another path (`event/tax/mod.rs`: `rate_set = guild.is_none()`).
//!
//! Checked: the change runs (GM `/TaxApplyNow`, retail's `SetApplyTaxRateNow`: the round moves on), East and West
//! stay 0 / 0 and set, and a Flaris vendor's buy and sell prices are the same before and after (weak on its own:
//! the rates were 0 before too; the state line is the real check).
//!
//! **With winners (item 28a, issue #85, `the_winners_set_the_tax`):** the Secret Room's winner of each side
//! (`SetContCloseWait` -> `CTax::SetNextSecretRoomGuild`: the next owner, `bSetTaxRate = FALSE`, next rates 0).
//! - **The rates** (`CDPSrvr::OnSetTaxRate`, `DPSrvr.cpp:11491`): only from the master of the side's next owner
//!   (`pUser->m_idGuild == pTaxInfo->dwNextId && pUser->IsGuildMaster()`; otherwise an error log, nothing else);
//!   `CTax::SetNextTaxRate` (`Tax.cpp:353`) ignores a rate outside `MinTaxRate..MaxTaxRate` (`Tax.lua`, read here);
//!   the next rates and `bSetTaxRate = TRUE`, applied at the next change only. A master who has not chosen is asked
//!   again at the login (`SendNoSetTaxRateOpenWnd`, `DPDatabaseClient.cpp:1186`).
//! - **The change** (`CheckChangeTime` at `ChangeTaxTime` `Mon 00:00`; `SetChangeNextTax`, `Tax.cpp:220`): every entry
//!   takes its next owner; a set entry its next rates, an unset one `MinTaxRate` for both; the lord's entry the lord
//!   (`QUERY_TAX_SETNEXT_LORD`). `OnTaxInfo` with `bToAllClient` (`DPDatabaseClient.cpp:3577`): `TaxAllInfo` to
//!   everybody, the caption `TID_GAME_TAX_CHANGENEXT` (with `EVE_SECRETROOM`), and the hunting ground (151) emptied
//!   to each player's marking place. A week without a winner: no owner, the set entry's next rates 0.
//! - **The prices** (`OnBuyItem`, `DPSrvr.cpp:2885`; `OnSellItem`, `:3126`): `nTax = (int)( nCost *
//!   GetPurchaseTaxRate )`, `nCost += nTax`, times the count; a sale `nTax = (int)( nGold * GetSalesTaxRate )` of
//!   `GetCost() / 4`, `nGold -= nTax`; the rate `nTaxRate * 0.1f * 0.1f` of the buyer's area; never on
//!   `II_SYS_SYS_SCR_PERIN`, `II_CHP_RED` and the awakening scrolls (`CTax::IsApplyTaxRate`). Each booking
//!   (`CTax::AddTax`, `:443`): the area's entry and the lord's each `+= (int)( nTax * GetEarningRate( nCont, kind ) )`
//!   (the BOOKING's continent: the lord's share uses `TaxSecretRoomRate`, KEEP-QUIRK).
//! - **The payout** (`CheckPayTime` at `PayTime` `00:00`; `PayTaxToPost`, `Tax.cpp:653`): for each owned entry ONE mail
//!   per kind (sales, purchase, and for the East and the lord admission), even an empty one, to the owning guild's
//!   master (the lord himself for `CONT_ALL`); the title `TID_GAME_TAX_PAY_<KIND>_TITLE( side )`;
//!   the counters start again.
//! - **The occupation shop** (`__OCCUPATION_SHOPITEM`, on in `WORLDSERVER/VersionCommon.h:168`; `Tax.lua`
//!   `AddOccupationShopItem( "II_CHP_RED" )`): only the guild that owns the buyer's area buys it
//!   (`IsOccupationGuildMember`), else `TID_GAME_SECRETROOM_STORE_BUY`. **The hunting ground**
//!   (`OnTeleportSecretRoomDungeon`, `DPSrvr.cpp:11325`): the area's owner only, else `NOENTRANCE_1`; the marking
//!   place is the spot left.
//!
//! Upstream's choice kept: the weekly change skips its payout when today's daily payout already ran and nothing was
//! booked since (`change.rs`, avoids empty duplicate mails; retail's GM `/TaxApplyNow` pays again:
//! `SetApplyTaxRateNow` -> `CheckChangeTime( FALSE, TRUE )`, `Tax.cpp:378`). Not exercised here (no forced change).
//!
//! Stand-ins, named: `SecretRoom.lua` with one monster of each kind and `Tax.lua` with the lord's two rates 5 lower
//! (an overrides folder; the run on retail's hundred is `secret_room.rs`), `server.timezone` UTC (retail's local
//! `os.date`), `/lv knight 70 1` + `/content lord` (a lord by the GM's steps), `/lv mercenary 120`,
//! `/ok` and `/ud`, `/gg`, the wall clock set by hand. Not covered: the admission (VS19 places no `MMI_HEAVEN_TOWER`
//! NPC: `MaFl_PrepaidCard` is in `character.inc`, not in `WdMadrigal.dyo`), a share of 100,000,000 or more (the
//! Perin in the mail), a change put off by the lord election's vote, `GetEarningRate`'s lord rates (unused in V15),
//! the East NPC's shop (retail's `character.inc` has `//AddMenu( MMI_TRADE )`).
//!
//! Breaks of the winners' part (`tools/breaks.py` set `tax_sr`): 21 / 21 red at their check.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^tax::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::guild::{gold, prop, set_gold, tid, tids};
use common::must;
use common::secret_room::{
    CONT_EAST, CONT_WEST, EAST, FIRST_ROOM, NORMAL_SPOT, Script, WEST, assert_spot, bid, captions,
    clear, cross, enter, ids, leave_state, line_up, mark, panel, refused, run, trio,
};
use common::siege::{Clock, TPS, guild_at, spawn, text};
use flyff_game::admin::queries::content::tax::TaxEntryRow;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{gm, items, lord, mail, secret_room, shop, travel};
use ours_testkit::TestServer;

/// Buys one of `item` and sells it back: `(paid, got)`.
fn buy_and_sell(a: &mut Actor<'_>, item: u32) -> (i64, i64) {
    let r = must(shop::buy(a, item, 1));
    let (g0, g1) = r.diff.value("gold").expect("no gold paid");
    let bought = items::held(a)
        .into_iter()
        .rfind(|h| h.item_id == item)
        .unwrap();
    let r = must(shop::sell(a, bought.obj_id, 1));
    let (s0, s1) = r.diff.value("gold").expect("no gold back");
    (g0 - g1, s1 - s0)
}

/// The tax state line (`/content tax`).
fn state(a: &mut Actor<'_>) -> String {
    let r = must(gm::line(a, "/content tax"));
    r.settled.data["lines"][0].as_str().unwrap_or("").to_owned()
}

#[test]
fn the_change_without_an_owner_leaves_shops_untaxed() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "TaxPayer"));
    must(gm::line(&mut a, "/gg 5000000"));
    let data = server.handle().data();
    let mut vendors: Vec<_> = data
        .npcs
        .by_key
        .iter()
        .filter(|(k, n)| {
            k.to_ascii_lowercase().starts_with("mafl_")
                && n.vendor.tabs.iter().any(|t| !t.stock.is_empty())
        })
        .map(|(k, _)| k.clone())
        .collect();
    vendors.sort();
    let key = vendors.first().expect("a Flaris vendor").clone();
    let npc = travel::npc_of(&must(travel::to_npc(&mut a, &key)));
    must(shop::open(&mut a, npc));
    // the dearest ware in stock: even 1 % would show on it
    let ware = *shop::wares(&a)
        .iter()
        .filter(|w| w.num > 0)
        .max_by_key(|w| data.item(w.item_id).map_or(0, |p| p.cost))
        .expect("a ware in stock");

    let s0 = state(&mut a);
    let (p0, g0) = buy_and_sell(&mut a, ware.item_id);
    assert!(p0 >= 100, "the ware is too cheap to show a rate: {p0}");
    must(gm::line(&mut a, "/TaxApplyNow"));
    must(a.wait_ticks(3));
    let s1 = state(&mut a);
    let (p1, g1) = buy_and_sell(&mut a, ware.item_id);
    eprintln!(
        "{s0}\n{s1}\n{key} ware {}: buy {p0} -> {p1}, sell {g0} -> {g1}",
        ware.item_id
    );
    // the change ran: the round moved on
    let round = |s: &str| {
        s.split("round ")
            .nth(1)
            .and_then(|r| r.split(',').next())
            .and_then(|r| r.trim().parse::<u32>().ok())
            .unwrap_or_else(|| panic!("no round in {s:?}"))
    };
    assert_eq!(round(&s1), round(&s0) + 1, "the change did not run");
    for cont in ["East", "West"] {
        // a fresh server starts set, ownerless, 0 / 0 (else the check after the change proves less)
        assert!(
            s0.contains(&format!("{cont} none 0/0 next none set")),
            "{cont} at the start: {s0}"
        );
        assert!(
            s1.contains(&format!("{cont} none 0/0 next none set")),
            "{cont} after the change without a winner: {s1} (retail: 0 / 0, set)"
        );
    }
    assert_eq!((p1, g1), (p0, g0), "shops taxed without a continent owner");
}

// ---- item 28a (issue #85): the Secret Room's winners and their tax ----

/// `CTax::GetSalesTaxRate` / `GetPurchaseTaxRate` / `GetEarningRate`: `nRate * 0.1f * 0.1f`.
fn factor(rate: i32) -> f32 {
    rate as f32 * 0.1_f32 * 0.1_f32
}

/// One booking's share of an entry: `taxDetail->nTaxGold += (int)( (float)nTax * GetEarningRate( .. ) )`.
fn share(tax: i64, earning: i32) -> i64 {
    (tax as f32 * factor(earning)) as i64
}

/// A `Tax.lua` text, read here: (MinTaxRate, MaxTaxRate, TaxSecretRoomRate, TaxLordRate, AdmissionSecretRoomRate,
/// AdmissionLordRate, the occupation items).
fn tax_lua(s: &str) -> (i32, i32, i32, i32, i32, i32, Vec<String>) {
    let lines: Vec<&str> = s
        .lines()
        .map(|l| l.split("--").next().unwrap().trim())
        .collect();
    let num = |k: &str| -> i32 {
        lines
            .iter()
            .find_map(|l| l.split_once('=').filter(|(n, _)| n.trim() == k))
            .unwrap_or_else(|| panic!("Tax.lua: no {k}"))
            .1
            .trim()
            .parse()
            .unwrap()
    };
    let items = lines
        .iter()
        .filter_map(|l| l.strip_prefix("AddOccupationShopItem("))
        .map(|l| l.trim_end_matches(')').trim().trim_matches('"').to_owned())
        .collect();
    (
        num("MinTaxRate"),
        num("MaxTaxRate"),
        num("TaxSecretRoomRate"),
        num("TaxLordRate"),
        num("AdmissionSecretRoomRate"),
        num("AdmissionLordRate"),
        items,
    )
}

/// A server whose `SecretRoom.lua` is retail's with one monster of each kind (an overrides folder): the whole run
/// on retail's hundred is `secret_room.rs`; here only its winner matters. Its `Tax.lua` is retail's with the lord's
/// two rates 5 lower (VS19 has every earning rate at 45: the lord's share would not show which rate it took). Returns
/// the `Tax.lua` text in force.
fn start_short() -> Option<(TestServer, Script, String)> {
    ours_testkit::needs_resource_vs19()?;
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("SecretRoom.lua")).unwrap();
    let retail = String::from_utf8_lossy(&b).into_owned();
    let full = Script::parse(&retail);
    let mut lua: String = retail
        .lines()
        .filter(|l| !l.trim_start().starts_with("AddMonster"))
        .map(|l| format!("{l}\n"))
        .collect();
    for kind in ["NORMAL", "MIDBOSS", "BOSS"] {
        let r = &full.rows(kind)[0];
        let [x1, z1, x2, z2] = r.rect;
        lua.push_str(&format!(
            "AddMonster( MONSTER_{kind}, \"{}\", 1, {}, {x1}, {z1}, {x2}, {z2}, 100 )\n",
            r.id, r.red
        ));
    }
    let short = Script::parse(&lua);
    let out = std::env::temp_dir().join(format!("ours-tax-sr-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("SecretRoom.lua"), lua).unwrap();
    let b = std::fs::read(std::path::Path::new(&dir).join("Tax.lua")).unwrap();
    let retail_tax = String::from_utf8_lossy(&b).into_owned();
    let (.., lord, _, adm_lord, _) = tax_lua(&retail_tax);
    let tax: String = retail_tax
        .lines()
        .map(|l| match l.split('=').next().map(str::trim) {
            Some("TaxLordRate") => format!("TaxLordRate = {}\n", lord - 5),
            Some("AdmissionLordRate") => format!("AdmissionLordRate = {}\n", adm_lord - 5),
            _ => format!("{l}\n"),
        })
        .collect();
    std::fs::write(out.join("Tax.lua"), &tax).unwrap();
    let path = out.display().to_string().replace('\\', "/");
    let server = common::start_with(&[
        ("server.timezone", toml::Value::String("UTC".to_owned())),
        ("paths.overrides_dir", toml::Value::String(path)),
    ])?;
    Some((server, short, tax))
}

/// The entry of `area` (`east`, `west`, `all`) in upstream's tax panel.
fn entry(a: &mut Actor<'_>, area: &str) -> TaxEntryRow {
    must(secret_room::tax_panel(a))
        .entries
        .into_iter()
        .find(|e| e.area == area)
        .unwrap()
}

/// (rate, next rate, count, gold) of `kind` of `area`.
fn kind(a: &mut Actor<'_>, area: &str, kind: &str) -> (i32, i32, i32, i32) {
    let e = entry(a, area);
    let k = e.kinds.iter().find(|k| k.kind == kind).unwrap();
    (k.rate, k.next_rate, k.count, k.gold)
}

/// The `TaxAllInfo` `a` got last since `mark`: (continent, owner, [rates]).
fn all_info(a: &mut Actor<'_>, mark: usize) -> Vec<(u32, u32, Vec<i32>)> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .rev()
        .find_map(|e| match &e.msg {
            Msg::TaxAllInfo(t) => Some(
                t.continents
                    .iter()
                    .map(|c| {
                        (
                            c.continent,
                            c.owner_id,
                            c.rates.iter().map(|r| r.rate).collect(),
                        )
                    })
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{}: no TaxAllInfo", a.name))
}

/// The continents `a` was asked to set the rates of since `mark`.
fn asked(a: &mut Actor<'_>, mark: usize) -> Vec<u32> {
    must(a.drain());
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::TaxSetTaxRateOpenWnd(w) => Some(w.continent),
            _ => None,
        })
        .collect()
}

/// The mails `a` has: (title, gold), oldest first.
fn mails(a: &mut Actor<'_>) -> Vec<(String, u32)> {
    must(mail::mailbox(a));
    mail::last_box(a)
        .unwrap_or_default()
        .iter()
        .map(|m| (m.title.clone(), m.gold))
        .collect()
}

/// A title as it lands (the tax titles are 21-24 bytes, under `MAX_MAILTITLE` 32: kept whole; the cut is only a guard).
fn titled(a: &Actor<'_>, name: &str, cont: &str) -> String {
    let c = text(a, cont, &[]);
    text(a, name, &[&c]).chars().take(31).collect()
}

/// Buys `n` of `item` at the open window and sells one back: (paid, got).
fn trade(a: &mut Actor<'_>, item: u32, n: i32) -> (i64, i64) {
    let r = must(shop::buy(a, item, n));
    let (g0, g1) = r.diff.value("gold").expect("no gold paid");
    let held = items::held(a)
        .into_iter()
        .rfind(|h| h.item_id == item)
        .unwrap();
    let r = must(shop::sell(a, held.obj_id, 1));
    let (s0, s1) = r.diff.value("gold").expect("no gold back");
    (g0 - g1, s1 - s0)
}

/// `propItem.txt`'s `dwCost` of the item with id `id` (the row's define name resolved by the loaded defines).
fn cost_of(a: &Actor<'_>, id: u32) -> i32 {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(std::path::Path::new(&dir).join("propItem.txt")).unwrap();
    let s = String::from_utf8_lossy(&b).into_owned();
    let row = s
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|r| {
            r.get(1)
                .is_some_and(|n| a.define(n.trim()).is_ok_and(|v| v == id))
        })
        .unwrap_or_else(|| panic!("no propItem row of {id}"));
    prop(row[1].trim(), "dwCost").parse().unwrap()
}

/// A vendor whose key starts with `prefix` and its dearest stackable ware (several pieces in one purchase), one whose
/// cost is no multiple of 100 and whose quarter is odd first (the truncated taxes and the integer division show):
/// (key, item, `propItem.txt`'s cost).
fn vendor(a: &mut Actor<'_>, server: &TestServer, prefix: &str) -> (String, u32, i32) {
    let data = server.handle().data();
    let mut best: Option<((bool, bool), u32, String, u32)> = None;
    for (k, n) in &data.npcs.by_key {
        if !k.to_ascii_lowercase().starts_with(prefix) {
            continue;
        }
        for t in &n.vendor.tabs {
            for e in &t.stock {
                let Some(p) = data.item(e.item) else { continue };
                if p.pack_max <= 1 {
                    continue;
                }
                let odd = (p.cost % 100 != 0, p.cost % 8 != 0);
                let c = (odd, p.cost, k.clone(), e.item);
                if best.as_ref().is_none_or(|b| (c.0, c.1) > (b.0, b.1)) {
                    best = Some(c);
                }
            }
        }
    }
    let (_, _, key, item) = best.expect("a stackable ware");
    let npc = travel::npc_of(&must(travel::to_npc(a, &key)));
    must(shop::open(a, npc));
    assert!(
        shop::wares(a)
            .iter()
            .any(|w| w.item_id == item && w.num > 3)
    );
    (key, item, cost_of(a, item))
}

/// Two guilds win a side each; the East's master sets the rates, the West's sets none; the weekly change applies them
/// (MinTaxRate for the West); shops buy and sell at the taxed price; the
/// guilds' and the lord's shares are paid by mail; the occupation shop and the hunting ground serve the occupying
/// guild only; a week without a winner leaves both sides untaxed and empties the hunting ground.
#[test]
fn the_winners_set_the_tax() {
    let Some((server, sr, tax)) = start_short() else {
        return;
    };
    let (min_rate, max_rate, guild_rate, lord_rate, adm_rate, adm_lord, occupation) = tax_lua(&tax);
    assert!(
        lord_rate != guild_rate && adm_lord != adm_rate,
        "setup: the lord's rates differ"
    );
    assert_eq!(occupation, vec!["II_CHP_RED".to_owned()]);
    let mut clock = Clock::freeze(&server);
    let mut east = trio(&server, "Eas");
    let mut west = trio(&server, "Wes");
    let mut pat = spawn(&server, "Pat");
    let mut kim = spawn(&server, "Kim");
    let lv = sr.min_guild_level;
    let eg = guild_at(&mut east, "Eastern", lv);
    let wg = guild_at(&mut west, "Western", lv);

    // ---- a lord by the GM's forward steps (the lord's own test is lord.rs) ----
    must(kim.gm("/lv knight 70 1"));
    must(travel::to_npc(&mut kim, "MaFl_KINGAIDE"));
    must(kim.gm("/content lord off"));
    let state = |a: &mut Actor<'_>| must(lord::panel(a)).election.state;
    for _ in 0..4 {
        if state(&mut kim) == "Candidacy" {
            break;
        }
        must(kim.gm("/content lord next"));
    }
    set_gold(&mut kim, 100_000_000);
    must(lord::deposit(&mut kim, 100_000_000));
    assert_eq!(gold(&mut kim), 0, "setup: a candidate");
    for _ in 0..4 {
        if must(lord::panel(&mut kim)).lord.is_some() {
            break;
        }
        must(kim.gm("/content lord next"));
    }
    let lord = must(lord::panel(&mut kim)).lord.map(|l| l.id);
    assert_eq!(lord, Some(kim.character.0), "setup: Kim is lord");

    // ---- both sides won (the run itself: secret_room.rs) ----
    must(travel::to_npc(&mut east[0], EAST));
    must(travel::to_npc(&mut west[0], WEST));
    for v in [&mut east, &mut west] {
        set_gold(&mut v[0], u64::try_from(sr.min_penya).unwrap());
        bid(&mut v[0], sr.min_penya, sr.min_penya);
    }
    cross(&mut clock, &mut pat, sr.open);
    // that week's Monday 00:00 change made the lord the owner of the lord's share
    assert_eq!(entry(&mut pat, "all").owner.map(|o| o.id), lord);
    must(pat.wait_ticks(20));
    let (east_ids, west_ids) = (ids(&east), ids(&west));
    line_up(&mut east[0], &east_ids);
    line_up(&mut west[0], &west_ids);
    leave_state(&mut clock, &mut pat, "LineUp", sr.line_up);
    leave_state(&mut clock, &mut pat, "Entrance", sr.entrance);
    let west_room = FIRST_ROOM + u32::try_from(sr.max_guilds).unwrap();
    enter(&mut east[0], EAST, FIRST_ROOM, NORMAL_SPOT);
    enter(&mut west[0], WEST, west_room, NORMAL_SPOT);
    leave_state(&mut clock, &mut pat, "WarWait", sr.war_wait);
    run(&clock);
    let (me, mw) = (mark(&mut east[0]), mark(&mut west[0]));
    for (a, room) in [(&mut east[0], FIRST_ROOM), (&mut west[0], west_room)] {
        must(a.gm("/lv mercenary 120"));
        must(a.gm("/ok"));
        must(a.gm("/ud"));
        for kind in ["NORMAL", "MIDBOSS", "BOSS"] {
            clear(a, room, &sr.rows(kind), sr.total(kind));
        }
    }
    must(pat.wait_ticks(5));
    assert_eq!(asked(&mut east[0], me), vec![CONT_EAST], "the window");
    assert_eq!(asked(&mut west[0], mw), vec![CONT_WEST], "the window");
    let p = panel(&mut pat);
    assert!(
        p.sides.iter().all(|s| s.state == "CloseWait"),
        "both sides won: {:?}",
        p.sides
    );
    clock.skip(&mut pat, (sr.close_wait - 2) * TPS);
    must(pat.wait_ticks(u32::try_from(4 * TPS).unwrap()));
    assert_eq!(panel(&mut pat).state, "Close");
    let e = entry(&mut pat, "east");
    assert_eq!(
        (e.owner, e.next_owner.map(|o| o.id), e.rate_set),
        (None, Some(eg.0), false),
        "SetNextSecretRoomGuild: the next owner, rates not set"
    );

    // ---- the rates: the next owner's master only, within MinTaxRate..MaxTaxRate ----
    let unchanged = |a: &mut Actor<'_>| {
        let e = entry(a, "east");
        assert!(!e.rate_set, "ignored");
        assert_eq!(kind(a, "east", "sales").1, 0, "ignored");
    };
    must(secret_room::set_tax(&mut east[1], CONT_EAST, 12, 17));
    unchanged(&mut pat);
    must(secret_room::set_tax(&mut west[0], CONT_EAST, 12, 17));
    unchanged(&mut pat);
    must(secret_room::set_tax(
        &mut east[0],
        CONT_EAST,
        min_rate - 1,
        17,
    ));
    unchanged(&mut pat);
    must(secret_room::set_tax(
        &mut east[0],
        CONT_EAST,
        12,
        max_rate + 1,
    ));
    unchanged(&mut pat);
    // `SetNextTaxRate`'s other two bounds
    must(secret_room::set_tax(
        &mut east[0],
        CONT_EAST,
        max_rate + 1,
        17,
    ));
    unchanged(&mut pat);
    must(secret_room::set_tax(
        &mut east[0],
        CONT_EAST,
        12,
        min_rate - 1,
    ));
    unchanged(&mut pat);
    must(secret_room::set_tax(&mut east[0], CONT_WEST, 12, 17));
    assert!(!entry(&mut pat, "west").rate_set, "not its side");
    must(secret_room::set_tax(&mut east[0], 0xff, 12, 17));
    unchanged(&mut pat);
    // the bounds themselves are allowed; the last choice counts
    must(secret_room::set_tax(
        &mut east[0],
        CONT_EAST,
        min_rate,
        max_rate,
    ));
    assert_eq!(kind(&mut pat, "east", "purchase").1, max_rate);
    must(secret_room::set_tax(&mut east[0], CONT_EAST, 12, 17));
    let e = entry(&mut pat, "east");
    assert!(e.rate_set);
    assert_eq!(kind(&mut pat, "east", "sales"), (0, 12, 0, 0), "next only");
    assert_eq!(kind(&mut pat, "east", "purchase"), (0, 17, 0, 0));

    // ---- the login asks a master who has not chosen, not one who has ----
    for (west_side, i, want) in [
        (true, 0, vec![CONT_WEST]),
        (true, 2, vec![]),
        (false, 0, vec![]),
    ] {
        let v = if west_side { &mut west } else { &mut east };
        let name = v[i].name.clone();
        must(v[i].leave());
        v[i] = must(Actor::spawn(&server, &name));
        assert_eq!(
            asked(&mut v[i], 0),
            want,
            "{name} at the login (a member is never asked)"
        );
    }

    // ---- before the change: no tax, no occupation ----
    let (fkey, fitem, fcost) = vendor(&mut pat, &server, "mafl_");
    set_gold(&mut pat, 100_000_000);
    let (paid, got) = trade(&mut pat, fitem, 3);
    assert_eq!((paid, got), (3 * i64::from(fcost), i64::from(fcost / 4)));
    must(shop::close(&mut pat));
    let chip = must(pat.define("II_CHP_RED"));
    let chip_cost: i32 = prop("II_CHP_RED", "dwCost").parse().unwrap();
    let store = tid(&pat, "TID_GAME_SECRETROOM_STORE_BUY");
    let try_chip = |a: &mut Actor<'_>| -> Vec<u32> {
        let npc = travel::npc_of(&must(travel::to_npc(a, WEST)));
        must(shop::open(a, npc));
        set_gold(a, 1_000_000);
        let m = mark(a);
        let _ = shop::buy(a, chip, 1);
        must(shop::close(a));
        tids(a, m)
    };
    assert!(try_chip(&mut west[1]).contains(&store), "not yet the owner");
    let no_ground = "TID_GAME_SECRETROOM_NOENTRANCE_1";
    refused(&mut west[1], no_ground, &[], secret_room::hunting_ground);

    // ---- the weekly change ----
    let mk = mark(&mut pat);
    cross(&mut clock, &mut pat, (2, 0, 0));
    let line = text(&pat, "TID_GAME_TAX_CHANGENEXT", &[]);
    assert!(captions(&mut pat, mk).contains(&line), "the caption");
    let lord_id = kim.character.0;
    assert_eq!(
        all_info(&mut pat, mk),
        vec![
            (CONT_EAST, eg.0, vec![12, 17, 0]),
            (CONT_WEST, wg.0, vec![min_rate, min_rate]),
            (0xff, lord_id, vec![0, 0, 0])
        ],
        "the owners; the West chose nothing: MinTaxRate"
    );

    // ---- taxed prices: `nCost + (int)( nCost * rate )`, `nGold - (int)( nGold * rate )` per piece ----
    let book = |unit: i32, rate: i32| (unit as f32 * factor(rate)) as i32;
    must(travel::to_npc(&mut pat, &fkey));
    let npc = travel::npc_of(&must(travel::to_npc(&mut pat, &fkey)));
    must(shop::open(&mut pat, npc));
    let (paid, got) = trade(&mut pat, fitem, 3);
    let (bt, st) = (book(fcost, 17), book(fcost / 4, 12));
    let frac = |v: i32, r: i32| (v as f32 * factor(r)).fract() != 0.0;
    assert!(
        frac(fcost, 17) && frac(fcost / 4, 12),
        "setup: {fcost}'s taxes show the truncation"
    );
    assert_eq!(
        (paid, got),
        (3 * i64::from(fcost + bt), i64::from(fcost / 4 - st)),
        "Flaris, 17 % / 12 %"
    );
    must(shop::close(&mut pat));
    let (dkey, ditem, dcost) = vendor(&mut pat, &server, "mada_");
    let (paid, got) = trade(&mut pat, ditem, 2);
    let (dbt, dst) = (book(dcost, min_rate), book(dcost / 4, min_rate));
    assert_eq!(
        (paid, got),
        (2 * i64::from(dcost + dbt), i64::from(dcost / 4 - dst)),
        "{dkey}: the West's MinTaxRate"
    );
    must(shop::close(&mut pat));

    // ---- the counters: each booking times the earning rate, the owner's and the lord's ----
    let (ep, es) = (i64::from(bt) * 3, i64::from(st));
    let (wp, ws) = (i64::from(dbt) * 2, i64::from(dst));
    let g = |v: i64| i32::try_from(v).unwrap();
    let want = |p: i64, s: i64, r: i32| (g(share(s, r)), g(share(p, r)));
    let got =
        |a: &mut Actor<'_>, area: &str| (kind(a, area, "sales").3, kind(a, area, "purchase").3);
    assert_eq!(got(&mut kim, "east"), want(ep, es, guild_rate), "East");
    assert_eq!(got(&mut kim, "west"), want(wp, ws, guild_rate), "West");
    // `GetEarningRate( nCont, .. )` takes the booking's continent: the lord's share uses the guild rates (KEEP-QUIRK)
    let lord_sales = share(es, guild_rate) + share(ws, guild_rate);
    let lord_purchase = share(ep, guild_rate) + share(wp, guild_rate);
    assert_eq!(
        got(&mut kim, "all"),
        (g(lord_sales), g(lord_purchase)),
        "the lord's share of both sides (TaxLordRate {lord_rate} unused)"
    );
    // VS19 places no `MMI_HEAVEN_TOWER` NPC: nothing books an admission
    assert_eq!(kind(&mut kim, "east", "admission").2, 0);
    let _ = (adm_rate, adm_lord);
    assert_eq!(kind(&mut kim, "east", "purchase").2, 1, "one booking");

    // ---- the occupation shop: the West's owner, standing in the West, pays the untaxed price ----
    let before = gold(&mut west[1]);
    let m = mark(&mut west[1]);
    let npc = travel::npc_of(&must(travel::to_npc(&mut west[1], WEST)));
    must(shop::open(&mut west[1], npc));
    set_gold(&mut west[1], 1_000_000);
    must(shop::buy(&mut west[1], chip, 1));
    must(shop::close(&mut west[1]));
    let _ = (before, m);
    assert_eq!(
        gold(&mut west[1]),
        1_000_000 - u64::try_from(chip_cost).unwrap(),
        "IsApplyTaxRate: no tax on II_CHP_RED"
    );
    assert!(
        try_chip(&mut east[1]).contains(&store),
        "the East's guild in the West"
    );
    assert!(try_chip(&mut pat).contains(&store), "no guild");

    // ---- the hunting ground: the West's owner ----
    refused(&mut east[1], no_ground, &[], secret_room::hunting_ground);
    must(travel::to_npc(&mut west[1], WEST));
    let mark_at = must(west[1].detail());
    must(secret_room::hunting_ground(&mut west[1]));
    must(west[1].wait_ticks(5));
    assert_spot(&mut west[1], 151, NORMAL_SPOT, "the hunting ground");

    // ---- the payout at PayTime: every kind of every paid entry, by mail ----
    let before: Vec<usize> = [&mut east[0], &mut west[0], &mut kim]
        .into_iter()
        .map(|a| mails(a).len())
        .collect();
    cross(&mut clock, &mut pat, (3, 0, 0));
    let paid = |a: &mut Actor<'_>, from: usize| mails(a)[from..].to_vec();
    let sales = "TID_GAME_TAX_PAY_SALES_TITLE";
    let purchase = "TID_GAME_TAX_PAY_PURCHASE_TITLE";
    let admission = "TID_GAME_TAX_PAY_ADMISSION_TITLE";
    let u = |v: i64| u32::try_from(v).unwrap();
    let e = |n: &str| titled(&pat, n, "TID_GAME_CONT_EAST");
    let w = |n: &str| titled(&pat, n, "TID_GAME_CONT_WEST");
    let al = |n: &str| titled(&pat, n, "TID_GAME_CONT_ALL");
    assert_eq!(
        paid(&mut east[0], before[0]),
        vec![
            (e(sales), u(share(es, guild_rate))),
            (e(purchase), u(share(ep, guild_rate))),
            (e(admission), 0)
        ],
        "the East's master"
    );
    assert_eq!(
        paid(&mut west[0], before[1]),
        vec![
            (w(sales), u(share(ws, guild_rate))),
            (w(purchase), u(share(wp, guild_rate)))
        ],
        "the West's master (no admission)"
    );
    assert_eq!(
        paid(&mut kim, before[2]),
        vec![
            (al(sales), u(lord_sales)),
            (al(purchase), u(lord_purchase)),
            (al(admission), 0)
        ],
        "the lord"
    );
    assert_eq!(
        kind(&mut kim, "east", "sales").2,
        0,
        "the counters start again"
    );

    // ---- a week without a winner: both sides untaxed, the hunting ground emptied ----
    let mk = mark(&mut pat);
    cross(&mut clock, &mut pat, (2, 0, 0));
    assert_eq!(
        all_info(&mut pat, mk)[..2].to_vec(),
        vec![
            (CONT_EAST, u32::MAX, vec![0, 0, 0]),
            (CONT_WEST, u32::MAX, vec![0, 0])
        ],
        "no owner, rates 0 (retail: a set entry takes next rates of 0)"
    );
    must(west[1].wait_ticks(5));
    let d = must(west[1].detail());
    assert_eq!(d.world, mark_at.world, "back where he left (the marking)");
    assert!((d.x - mark_at.x).abs() < 1.0 && (d.z - mark_at.z).abs() < 1.0);
    assert!(
        try_chip(&mut west[1]).contains(&store),
        "no longer the owner"
    );
}
