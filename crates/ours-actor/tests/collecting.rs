//! Collecting, the main path (test coverage plan, item 30, issue #104): a new collector is empty and collects nothing;
//! refused outside a collecting area; inside, the battery drains a point a pass and an item arrives; stopping ends both.
//! Every expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and from the Resource files this test
//! reads itself (`collecting.inc`, `s.txt`, `WdMadrigal.rgn`), never from upstream's port (`flyff-game/src/item/collect`).
//!
//! Retail (`#if __VER >= 11 // __SYS_COLLECTING`):
//! - **Start** (`CUser::StartCollecting`, `WORLDSERVER/User.cpp:3120`): `!IsRegionAttr( RA_COLLECTING )` ->
//!   `TID_GAME_COLLECTING_REGION`, nothing else; else `AddStartCollecting` to everybody around. The areas are the
//!   `region3` lines of the world's `.rgn` with the `RA_COLLECTING` bit (`_Common/WorldFile.cpp:457`: left, top, right,
//!   bottom).
//! - **The pass** (`CUser::ProcessCollecting`, `User.cpp:3038`), every 16 ticks (`_Common/Mover.cpp:3765`
//!   `( m_nCount & CF_SEC ) == 0`, `CF_SEC` 15): `--pCol->m_nHitPoint` and `UpdateItem( UI_HP )`; then `++m_nCollecting >=
//!   GetCool( GetAbilityOption() )` (`collecting.inc` `Cool`, seconds by the collector's level): the counter starts over,
//!   one item of `GetItem()` (`_Common/collecting.cpp:24`, the `Collecting_Item` table of `s.txt`, whose odds add up to
//!   the whole 1,000,000,000: every roll gives an item) is created and `AddRestartCollecting( dwItemId )` sent.
//! - **Stop** (`CUser::StopCollecting`, `User.cpp:3151`): the state and the counter reset, `AddStopCollecting`.
//! - **The battery item** (`CUser::DoUseItemBattery`, `User.cpp:3166`): the worn collector's `m_nHitPoint` becomes
//!   `nMaxBattery` of `collecting.inc`.
//! - **A new collector is empty:** its `dwEndurance` in `propItem.txt` is `=` (-1), which `CMover::CreateItem`
//!   (`_Common/Mover.cpp:2296`) copies into `m_nHitPoint`; the first pass makes it 0 (`if( --m_nHitPoint < 0 ) = 0`),
//!   sends it and calls `StopCollecting()` before the counter. Upstream filled it (1800) until #104 (the user's
//!   decision, 2026-12-22: as retail). Told is 0 here where retail tells -1 (its window shows both as 0,
//!   `WndCollecting.cpp:77`).
//!
//! Stand-ins, named: `/ci` (the collector, the battery), `/lv` (level 15, which the collector needs), `/teleport` (to
//! the area and out of it).
//!
//! Not covered (issue #104, "Later"):
//! - the collector's levels 1 to 5 (`Cool` 90, 75, 60, 45, 30);
//! - the battery buffs that stop the drain (silver, gold, 001), and a charged battery running down to 0;
//! - starting without a collector or with an expired one; the pass ending without a collector, when disguised or after a
//!   move or teleport; upstream's order of the start's checks (disguised, dead and flying before the area: deliberate,
//!   `collect/mod.rs`);
//! - `II_GEN_TOO_COL_NORMALBATTERY` refused without a collector or while collecting;
//! - the hourly honor count `HS_COLLECT` (`CheckHonorTime`);
//! - a stop or a missed item starting the counter over;
//! - the odds of the drop table (only that the item is one of it), and a full bag;
//! - what a second player near by sees; the event collector.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^collecting::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{collecting, gm, items};
use std::path::PathBuf;

const COLLECTOR: &str = "II_GEN_TOO_COL_NORMAL";
const BATTERY: &str = "II_GEN_TOO_COL_NORMALBATTERY";
/// `UpdateItem.param` of the battery (`UI_HP`).
const UI_HP: i32 = 1;
/// The ticks between two passes (`CF_SEC` + 1).
const PASS: u32 = 16;

/// A Resource file as text (UTF-16 with a BOM, else bytes; the names and numbers read here are ASCII), comments cut.
fn read(path: &str) -> String {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(PathBuf::from(dir).join(path)).unwrap();
    let s = if b.starts_with(&[0xff, 0xfe]) {
        let u: Vec<u16> = b[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(&b).into_owned()
    };
    s.lines()
        .map(|l| l.split("//").next().unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The words of the block `name { ... }`.
fn block(s: &str, name: &str) -> Vec<String> {
    let at = s.find(name).unwrap_or_else(|| panic!("no {name}"));
    let body = &s[at..];
    let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
    body.split_whitespace().map(str::to_owned).collect()
}

/// The collecting areas of Madrigal: left, top, right, bottom.
pub fn areas(ra_collecting: u32) -> Vec<[f32; 4]> {
    read("World/WdMadrigal/WdMadrigal.rgn")
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .filter(|w| w.first() == Some(&"region3"))
        .filter(|w| {
            let attr = w[6].strip_prefix("0x").expect("a hex attribute");
            u32::from_str_radix(attr, 16).unwrap() & ra_collecting != 0
        })
        .map(|w| [15, 16, 17, 18].map(|i| w[i].parse().unwrap()))
        .collect()
}

/// What a run of passes told the collector.
#[derive(Default, Debug)]
struct Seen {
    /// `UpdateItem{UI_HP}` of the collector: tick, battery.
    battery: Vec<(u64, u32)>,
    /// `RestartCollecting`: tick, item.
    collected: Vec<(u64, u32)>,
    /// `CreateItem`: tick, item.
    created: Vec<(u64, u32)>,
    /// `StopCollecting`: tick.
    stopped: Vec<u64>,
}

fn seen(a: &Actor<'_>, mark: usize, collector: u32) -> Seen {
    let mut s = Seen::default();
    for e in &a.log[mark..] {
        if e.obj_id != 0 && e.obj_id != a.obj_id {
            continue;
        }
        match &e.msg {
            Msg::UpdateItem(u) if u.obj_id == collector && u.param == UI_HP => {
                s.battery.push((e.tick, u.value));
            }
            Msg::StopCollecting(_) => s.stopped.push(e.tick),
            Msg::RestartCollecting(r) => s.collected.push((e.tick, r.item_id)),
            Msg::CreateItem(c) => s
                .created
                .push((e.tick, c.item.as_ref().map_or(0, |i| i.item_id))),
            _ => {}
        }
    }
    s
}

/// `/teleport` to (`x`, `z`) in Madrigal, and the region's attributes with it.
fn go(a: &mut Actor<'_>, x: f32, z: f32) {
    must(gm::line(a, &format!("/teleport 1 {x} {z}")));
    must(a.wait_ticks(5));
}

#[test]
fn collecting_drains_the_battery_and_finds_an_item() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "Collector"));

    let inc = read("collecting.inc");
    let cool: u32 = block(&inc, "Cool")[0].parse().unwrap();
    let full: u32 = inc
        .lines()
        .find_map(|l| l.trim().strip_prefix("nMaxBattery"))
        .and_then(|l| l.trim().strip_prefix('='))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let table = block(&read("s.txt"), "Collecting_Item");
    let odds: u32 = table.chunks(2).map(|c| c[1].parse::<u32>().unwrap()).sum();
    assert_eq!(odds, 1_000_000_000, "every roll gives an item");
    let loot: Vec<u32> = table.chunks(2).map(|c| must(a.define(&c[0]))).collect();
    let areas = areas(must(a.define("RA_COLLECTING")));
    let [left, top, right, bottom] = areas[0];
    let z = f32::midpoint(top, bottom);
    let (inside, outside) = (f32::midpoint(left, right), left - 20.0);
    assert!(
        !areas
            .iter()
            .any(|r| (r[0]..=r[2]).contains(&outside) && (r[1]..=r[3]).contains(&z)),
        "({outside}, {z}) is in no collecting area"
    );
    eprintln!(
        "cool {cool}, battery {full}, {} items, areas {areas:?}",
        loot.len()
    );

    // 1. a new collector, inside the area: the first pass tells an empty battery and stops, no item
    //    (`propItem.txt`: the collector's `dwLimitLevel1` is 15)
    must(gm::line(&mut a, "/lv vagrant 15"));
    must(gm::line(&mut a, &format!("/ci {COLLECTOR} 1")));
    must(gm::line(&mut a, &format!("/ci {BATTERY} 1")));
    must(a.wait_ticks(2));
    let col = must(items::find(&a, COLLECTOR, Some(false))).obj_id;
    must(items::equip(&mut a, col));
    go(&mut a, inside, z);
    let mark = a.log.len();
    must(collecting::start(&mut a));
    must(a.fast_forward(3 * PASS));
    let s = seen(&a, mark, col);
    let told: Vec<u32> = s.battery.iter().map(|b| b.1).collect();
    assert_eq!(told, [0], "a new collector: one pass, the battery empty");
    assert_eq!(s.stopped, [s.battery[0].0], "and that pass stops");
    assert!(s.created.is_empty(), "no item: {:?}", s.created);

    // a Battery fills it
    let bat = must(items::find(&a, BATTERY, Some(false))).obj_id;
    must(items::use_item(&mut a, bat));
    let full_i = i32::try_from(full).unwrap();
    assert_eq!(
        must(collecting::battery(&mut a)),
        full_i,
        "a Battery fills the collector"
    );

    // 2. outside the area: refused with the area's text, and no pass follows
    go(&mut a, outside, z);
    let region = must(a.define("TID_GAME_COLLECTING_REGION"));
    let mark = a.log.len();
    let refused = collecting::start(&mut a).expect_err("collecting outside the area");
    must(a.fast_forward(3 * PASS));
    let texts: Vec<u32> = a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => u32::try_from(t.tid).ok(),
            _ => None,
        })
        .collect();
    assert_eq!(texts, [region], "TID_GAME_COLLECTING_REGION: {refused}");
    assert_eq!(
        must(collecting::battery(&mut a)),
        full_i,
        "no pass outside the area"
    );

    // 3. inside: a point of battery every 16 ticks; with pass `cool` one item of the table, told and in the bag
    go(&mut a, inside, z);
    let mark = a.log.len();
    must(collecting::start(&mut a));
    must(a.fast_forward(cool * PASS + PASS / 2));
    let s = seen(&a, mark, col);
    let passes = u32::try_from(s.battery.len()).unwrap();
    assert!(
        passes == cool || passes == cool + 1,
        "{cool} passes, or one more by the phase: {passes}"
    );
    assert!(
        s.battery
            .windows(2)
            .all(|w| w[1].0 - w[0].0 == u64::from(PASS)),
        "a pass every {PASS} ticks: {:?}",
        s.battery
    );
    let told: Vec<u32> = s.battery.iter().map(|b| b.1).collect();
    let want: Vec<u32> = (1..=passes).map(|n| full - n).collect();
    assert_eq!(told, want, "a point a pass");
    let at = s.battery[cool as usize - 1].0;
    assert_eq!(s.collected.len(), 1, "one item: {:?}", s.collected);
    let (tick, item) = s.collected[0];
    assert_eq!(tick, at, "the item comes with pass {cool}");
    assert!(loot.contains(&item), "{item} is in Collecting_Item");
    assert_eq!(s.created, [(tick, item)], "created with it");
    let bag = must(a.inventory()).items;
    let n: i32 = bag
        .iter()
        .filter(|i| i.item_id == item)
        .map(|i| i.num)
        .sum();
    assert_eq!(n, 1, "one {item} in the bag");

    // 4. stop: no pass follows
    must(collecting::stop(&mut a));
    let left = must(collecting::battery(&mut a));
    assert!(
        left < full_i - i32::try_from(cool).unwrap() + 1,
        "the server's own battery drained: {left}"
    );
    must(a.fast_forward(3 * PASS));
    assert_eq!(
        must(collecting::battery(&mut a)),
        left,
        "no pass after the stop"
    );
}
