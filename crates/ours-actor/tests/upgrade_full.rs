//! Upgrades in full (test coverage plan, item 10): the refine odds, the legacy refine to the +10 cap with the
//! smelting / protection scrolls, the safe refine (`SmeltSafetyReq`) and a wire check of its roll, element cards
//! (upgrade, change, removal), piercing (sockets, cards, removal), blessing and awakening scrolls, and ultimate
//! weapons (Shining Orichalcum, gems, the general -> unique change, gem slots, the ultimate refine).
//!
//! Every expectation is written from retail V15's C++ (VS19 `Source`, quoted below) and Resource files this test
//! reads itself (`ItemUpgrade.lua`, `Ultimate_UltimateWeapon.txt`, `Ultimate_GemAbility.txt`, `propItem.txt`),
//! never from upstream's port (`flyff-game/src/item/upgrade/*`, `item/piercing`, `item/ultimate`). Upstream's
//! LOADED tables are what the first test checks (the subject), against the files.
//!
//! Retail (`WORLDSERVER/ItemUpgrade.cpp`, `_Common/UltimateWeapon.cpp`, `WORLDSERVER/DPSrvr.cpp`):
//! - **Odds** (`GetGeneralEnchantProb`, `:1106`): `tGeneral[ao + 1]`, and "if( ::GetLanguage() != LANG_KOR &&
//!   nAbilityOption >= 3 ) nProb = (int)( (float)nProb * 0.9f )"; the cap is the table's size
//!   (`GetMaxGeneralEnchantSize`). Element `tAttribute[lv + 1].nProb` (no penalty); piercing `tSuitProb` /
//!   `tWeaponProb[size + 1]` (`GetSizeProb`). Rolls `xRandom( 10000 ) > nPercent` fail, so the chance is
//!   `(p + 1) / 10000`.
//! - **Legacy refine** (`EnchantGeneral`, `:960`): an ultimate weapon or a material other than Orichalcum01 ->
//!   `TID_GAME_NOTEQUALITEM`; at the cap -> `TID_UPGRADE_MAXOVER` (nothing used); `SMELPROT` is taken whenever
//!   present; `SMELTING` (+1000) and `SUPERSMELTING` (+10000) "if( *pAbilityOption < 7 )" only, else kept.
//! - **Safe refine** (`SmeltSafetyGeneral`, `:471`): a protection that is not `SMELPROT` -> 0 (nothing used); at
//!   the cap -> 3 (nothing used); a smelting scroll is used (+1000) only below +7; material and protection always
//!   used; 1 success, 2 failure (the level stays).
//! - **Element** (`EnchantAttribute`, `:1120`): another element -> `TID_UPGRADE_ERROR_TWOELEMENT`; at the cap
//!   (20) -> `TID_UPGRADE_MAXOVER`; success sets `UI_IR` to the card's `eItemType` and `UI_RAO` + 1.
//!   `ChangeAttribute` (`:1287`): the same element -> `TID_GAME_NOCHANGE_SAME_ATTRIBUTE`; else `UI_IR` and the
//!   scroll used. `OnRemoveAttribute` (DPSrvr `:5962`): 100,000 penya, element and level 0, `AddRemoveAttribute`.
//! - **Piercing** (`OnPiercingSize` `:119`, `OnPiercing` `:263`, `OnPiercingRemove` `:337`): a material other than
//!   Moonstone -> `TID_SBEVE_NOTUSEITEM`; 100,000 penya, Moonstone and the protection used; failure keeps a
//!   protected item (`TID_MMI_PIERCINGFAIL`); success `TID_MMI_PIERCINGSUCCESS`, size + 1. A card of the other
//!   kind -> `TID_UPGRADE_ERROR_WRONGUPLEVEL`; no free socket -> `TID_PIERCING_ERROR_NOPIERCING`. Removal: the
//!   LAST card, 1,000,000 penya, the card is lost; none -> `TID_GAME_REMOVE_PIERCING_ERROR`.
//! - **Blessing / awakening** (`OnDoUseItemTarget` `:5470`, `DoUseItemTarget_GenRandomOption` `:11578`,
//!   `GetRandomOptionKind`): cloth / cloak / fashion parts take blessing, body / weapon / shield / hand / foot /
//!   cap take awakening; a mismatch answers the call's mismatch text (blessing: `TID_GAME_USE_BLESSEDNESS_INFO`,
//!   awakening: `TID_GAME_INVALID_TARGET_ITEM`); an awakened item refuses a second awakening
//!   (`TID_GAME_AWAKE_OR_BLESSEDNESS01`), a blessing overwrites; 1..3 options (`DetermineRandomOptionSize`); the
//!   scroll is used only when it took.
//! - **Ultimate** (`UltimateWeapon.cpp`): `MakeItem` five Orichalcum + five Moonstone -> one Shining Orichalcum, a
//!   count short -> `ULTIMATE_CANCEL`; `MakeGem` the level's gem (`LEVEL_GEM`), `MAKE_GEM[ao]` odds and count
//!   (general / unique), the weapon used; `TransWeapon` a unique not at +10 -> cancel, a gem of another level ->
//!   cancel, else gem and Shining used, success = `dwReferTarget1`, failure without `SMELPROT3` = the weapon lost;
//!   `SetGem` no free slot (`upgrade - 5`) -> `TID_GAME_ULTIMATE_GEMSPACE`; the slot gets one of the gem's ability
//!   items; `RemoveGem` with Moonstone takes the last gem; `EnchantWeapon` at +10 -> `TID_UPGRADE_MAXOVER` (the
//!   Shining kept), else Shining used, a failure keeps the weapon under `SMELPROT3`.
//!
//! **Two deviations from retail, kept on purpose** (the maintainer, 2026-12-22, #116):
//! - One protection or smelting scroll covers ONE attempt, in the normal and the ultimate refine. Retail's `HasBuff` still
//!   sees a removed buff until the next buff pass (up to 16 ticks), so quick attempts shared a scroll (an exploit), and a
//!   new scroll was refused meanwhile. Here the used buff goes at once, and a new scroll works right away (#141).
//! - A general weapon changed to an ultimate with `+N` gets `N - 5` gem slots (`trans_weapon`); retail's `CreateItem`
//!   copies the item and gives none. Not tested here.
//!
//! Stand-ins, named: `/ci` (items), `/gg` (penya), `/ritem` (an item's element, element level and `+N`: the levels
//! a long run of rolls would reach). `gameplay.upgrade_min_interval_ms` 0 (upstream's own pacing, PL-076; not
//! retail) only in the tests with a wire statistic or quick attempts. The ultimate refine past +5 runs on certain odds (an
//! overrides folder, [`CERTAIN`]): retail's 0.9 % and 0.7 % are checked as a table only.
//!
//! Not covered (all of #115's remaining points; pick one up when a change touches it):
//! - **Refine:** the +1 of the roll (`(p + 1) / 10000`) is below what the statistics can see, and only the safe path at
//!   +3 is measured; the "+7 protected" case proves nothing when its roll succeeds; the unprotected destruction is
//!   `tests/upgrade.rs`'s; `SMELPROT2`.
//! - **Safe requests:** accessory (`SMELPROT4`), piercing size (`PIEPROT`), element (`SMELTING2`); how often the safe
//!   ultimate refine succeeds (only that its table row is 10 % or more).
//! - **Accessory and collector refines**, and their loaded tables against the files.
//! - **Element:** the legacy `SMELTING2` and `SUPERSMELTING` buffs, a protected failure, a failure below +3 (both keep
//!   the item), a card of the wrong level (`WRONGUPLEVEL`), the roll's `>` compare (only odds of 100 % and 2.5 % are
//!   rolled).
//! - **Piercing size:** an unprotected failure (destroys).
//! - **Weapon change:** a SUCCESSFUL general -> unique (2 %: only its failure branch is reached), an unprotected failure
//!   of the unique -> ultimate one, `dwReferTarget2`, its use of `SMELPROT3`, that the refused unique +3 uses nothing.
//! - **Gems:** a failed `MakeGem`, a full bag for `MakeItem` / `MakeGem`, a mixed group in `MakeItem`, a worn weapon.
//! - **Blessing / awakening:** other parts than a cloak and a sword, the options a part can get, the protected awakening
//!   and its cancel, `BLESSEDNESS02`, the level-down and item-transy scrolls.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^upgrade_full::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb;
use flyff_rules::item::refine::UpgradeTables;
use ours_actor::systems::{gm, items, upgrade};
use ours_actor::{Actor, Outcome, Report};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

const GENERAL: &str = "II_WEA_AXE_BONEBAR";
const UNIQUE: &str = "II_WEA_AXE_SUHO";
const ULTIMATE: &str = "II_WEA_AXE_SUHOUM";
const SUIT: &str = "II_ARM_F_ELE_SUIT02";
const CLOAK: &str = "II_ARM_S_CLO_CLOCK01";
const ORI: &str = "II_GEN_MAT_ORICHALCUM01";
const SHINING: &str = "II_GEN_MAT_ORICHALCUM02";
const MOON: &str = "II_GEN_MAT_MOONSTONE";

// ---- the Resource files, read by the test ----------------------------------------------------------------------

fn res(file: &str) -> String {
    let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
    let b = std::fs::read(PathBuf::from(dir).join(file)).unwrap();
    // EUC-KR / ASCII: the numbers and names are ASCII
    String::from_utf8_lossy(&b).replace('\r', "")
}

fn no_comments(s: &str) -> String {
    s.lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn numbers(s: &str) -> Vec<i32> {
    s.split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter(|t| !t.is_empty() && *t != "-")
        .map(|t| t.parse().unwrap())
        .collect()
}

/// `ItemUpgrade.lua`: `tGeneral`, `tSuitProb`, `tWeaponProb` and `AddAttribute( n, nProb, ... )` (prob by level).
struct Lua {
    general: Vec<i32>,
    suit: Vec<i32>,
    weapon: Vec<i32>,
    attribute: BTreeMap<i32, i32>,
}

fn lua() -> Lua {
    let s = no_comments(&res("ItemUpgrade.lua"));
    let table = |name: &str| {
        let at = s
            .find(&format!("{name} ="))
            .unwrap_or_else(|| panic!("no {name}"));
        let open = at + s[at..].find('{').unwrap();
        let close = open + s[open..].find('}').unwrap();
        numbers(&s[open..close])
    };
    let mut attribute = BTreeMap::new();
    for l in s
        .lines()
        .filter(|l| l.trim_start().starts_with("AddAttribute("))
    {
        let n = numbers(l);
        attribute.insert(n[0], n[1]);
    }
    Lua {
        general: table("tGeneral"),
        suit: table("tSuitProb"),
        weapon: table("tWeaponProb"),
        attribute,
    }
}

/// `Ultimate_UltimateWeapon.txt` (`Load_UltimateWeapon`).
struct Ult {
    set_gem: i32,
    remove_gem: i32,
    gen2uni: i32,
    uni2ulti: i32,
    /// `ao -> [general prob, general num, unique prob, unique num]`
    make_gem: BTreeMap<i32, [i32; 4]>,
    enchant: BTreeMap<i32, i32>,
}

fn ult() -> Ult {
    let s = no_comments(&res("Ultimate_UltimateWeapon.txt"));
    let one = |k: &str| {
        let l = s
            .lines()
            .find(|l| l.split_whitespace().next() == Some(k))
            .unwrap();
        // the value after the key (`GENERAL2UNIQUE` has a digit in its name)
        l.split_whitespace().nth(1).unwrap().parse::<i32>().unwrap()
    };
    let block = |k: &str| -> Vec<Vec<i32>> {
        let at = s.find(k).unwrap();
        let open = at + s[at..].find('{').unwrap();
        let close = open + s[open..].find('}').unwrap();
        s[open + 1..close]
            .lines()
            .map(numbers)
            .filter(|n| !n.is_empty())
            .collect()
    };
    Ult {
        set_gem: one("SET_GEM"),
        remove_gem: one("REMOVE_GEM"),
        gen2uni: one("GENERAL2UNIQUE"),
        uni2ulti: one("UNIQUE2ULTIMATE"),
        make_gem: block("MAKE_GEM")
            .into_iter()
            .map(|r| (r[0], [r[1], r[2], r[3], r[4]]))
            .collect(),
        enchant: block("ULTIMATE_ENCHANT")
            .into_iter()
            .map(|r| (r[0], r[1]))
            .collect(),
    }
}

/// `Ultimate_GemAbility.txt`: `LEVEL_GEM` rows `(gem, min, max)` and, per gem, its ability items (`ABILITY`).
type GemLevels = Vec<(String, i32, i32)>;

fn gem_ability() -> (GemLevels, BTreeMap<String, Vec<String>>) {
    let s = no_comments(&res("Ultimate_GemAbility.txt"));
    let at = s.find("LEVEL_GEM").unwrap();
    let open = at + s[at..].find('{').unwrap();
    let close = open + s[open..].find('}').unwrap();
    let levels = s[open + 1..close]
        .lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            (t.len() == 3).then(|| {
                (
                    t[0].to_owned(),
                    t[1].parse().unwrap(),
                    t[2].parse().unwrap(),
                )
            })
        })
        .collect();
    let mut kinds: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in s[..at].lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() == 7 && t[0].starts_with("II_") && t[1].starts_with("II_") {
            kinds
                .entry(t[0].to_owned())
                .or_default()
                .push(t[1].to_owned());
        }
    }
    (levels, kinds)
}

/// `propItem.txt` column `col` of item `item` (by the header's names).
fn prop(item: &str, col: &str) -> String {
    let s = res("propItem.txt");
    let header: Vec<&str> = s
        .lines()
        .find(|l| l.contains("dwAbilityMin"))
        .unwrap()
        .split('\t')
        .collect();
    let c = header
        .iter()
        .position(|h| h.trim().trim_start_matches("//") == col)
        .unwrap_or_else(|| panic!("no column {col}"));
    let row: Vec<&str> = s
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|r| r.get(1).is_some_and(|n| n.trim() == item))
        .unwrap_or_else(|| panic!("no {item}"));
    row[c].trim().to_owned()
}

/// A `propItem.txt` value that is a number or a define name.
fn value(a: &Actor<'_>, v: &str) -> u32 {
    v.parse::<u32>().unwrap_or_else(|_| must(a.define(v)))
}

/// Retail `GetGeneralEnchantProb( ao )`.
fn general_prob(l: &Lua, ao: i32) -> i32 {
    let p = usize::try_from(ao)
        .ok()
        .and_then(|i| l.general.get(i))
        .copied()
        .unwrap_or(0);
    if ao >= 3 {
        (p as f32 * 0.9_f32) as i32
    } else {
        p
    }
}

// ---- reading the actor --------------------------------------------------------------------------------------------

fn obj(a: &Actor<'_>, name: &str) -> u32 {
    must(items::find(a, name, Some(false))).obj_id
}

fn count(a: &Actor<'_>, name: &str) -> i32 {
    let id = must(a.define(name));
    items::held(a)
        .iter()
        .filter(|h| h.item_id == id && !h.worn)
        .map(|h| h.num)
        .sum()
}

/// The server's own record of the one held item of kind `name` (admin `Containers`: element, sockets, options).
fn elem(a: &mut Actor<'_>, name: &str) -> Option<pb::ItemElem> {
    let id = must(a.define(name));
    let inv = must(a.inventory());
    let mut it = inv.items.into_iter().filter(|e| e.item_id == id);
    let e = it.next();
    assert!(it.next().is_none(), "two {name} in the bag");
    e
}

fn gold(a: &mut Actor<'_>) -> i64 {
    must(a.inventory()).gold as i64
}

fn ci(a: &mut Actor<'_>, name: &str, n: u32) {
    let before = count(a, name);
    must(gm::line(a, &format!("/ci {name} {n}")));
    assert_eq!(count(a, name), before + n as i32, "/ci {name} {n}");
}

fn ritem(a: &mut Actor<'_>, obj: u32, elem: u32, elem_lv: u32, ao: u32) {
    must(gm::line(a, &format!("/ritem {obj} {elem} {elem_lv} {ao}")));
}

fn tid(a: &Actor<'_>, name: &str) -> u64 {
    u64::from(must(a.define(name)))
}

fn texts(r: &Report) -> Vec<u64> {
    r.settled.data["texts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect()
}

fn has_text(a: &Actor<'_>, r: &Report, name: &str) -> bool {
    texts(r).contains(&tid(a, name))
}

/// The item count change of a report, by name.
fn used(a: &Actor<'_>, r: &Report, name: &str) -> i64 {
    r.diff
        .items
        .get(&must(a.define(name)))
        .copied()
        .unwrap_or(0)
}

fn smelt(r: &Report) -> u64 {
    r.settled.data["smelt"].as_u64().unwrap_or(u64::MAX)
}

fn ult_result(r: &Report) -> (i64, i64) {
    let u = &r.settled.data["ultimate"];
    (
        u["result"].as_i64().unwrap_or(-1),
        u["num"].as_i64().unwrap_or(0),
    )
}

/// The buffs on the actor now (item buffs by item id).
fn buffs(a: &mut Actor<'_>) -> Vec<u32> {
    must(a.detail()).buffs.iter().map(|b| b.buff).collect()
}

/// Retail `GetRandomOptionSize`: the options packed from bit 8 in 18-bit pieces.
fn option_count(id: i64) -> usize {
    (0..3)
        .take_while(|i| (id >> (8 + 18 * i)) & 0x3FFFF != 0)
        .count()
}

fn spawn<'h>(server: &'h ours_testkit::TestServer, name: &str) -> Actor<'h> {
    let mut a = must(Actor::spawn(server, name));
    must(gm::line(&mut a, "/lv mercenary 60"));
    a
}

// ---- the tests ------------------------------------------------------------------------------------------------------

/// B186: the odds built into the code, which count when `ItemUpgrade.lua`, `s.txt` or one of their tables is missing, are
/// the files'.
#[test]
fn the_built_in_odds_are_retails() {
    if ours_testkit::needs_resource_vs19().is_none() {
        return;
    }
    let (built_in, l) = (UpgradeTables::default(), lua());
    assert_eq!(built_in.general, l.general, "tGeneral");
    let attribute: BTreeMap<i32, i32> = built_in.attribute.into_iter().collect();
    assert_eq!(attribute, l.attribute, "tAttribute");
    assert_eq!(built_in.piercing_suit, l.suit, "tSuitProb");
    assert_eq!(built_in.piercing_weapon, l.weapon, "tWeaponProb");
    let s = no_comments(&res("s.txt"));
    let block = |name: &str| {
        let at = s.find(name).unwrap_or_else(|| panic!("no {name}"));
        numbers(s[at..].split(['{', '}']).nth(1).unwrap())
    };
    let accessory = block("Accessory_Probability");
    assert_eq!(accessory.len(), 20);
    assert_eq!(built_in.accessory, accessory, "Accessory_Probability");
    let collector = block("Collecting_Enchant");
    assert_eq!(built_in.collector, collector, "Collecting_Enchant");
}

/// B186: with an `ItemUpgrade.lua` that cannot be run the server starts all the same, says so once in its log, and rolls
/// with retail's odds. (The other cases of the warning: `flyff-server/src/ours/upgrade_odds.rs`.)
#[test]
fn a_broken_file_starts_with_retails_odds_and_a_warning() {
    if ours_testkit::needs_resource_vs19().is_none() {
        return;
    }
    let (_dir, path) = broken_file();
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let server = tracing::subscriber::with_default(subscriber, || {
        common::start_with(&[("paths.overrides_dir", path)])
    })
    .unwrap();
    let data = server.handle().data();
    assert!(data.lua.item_upgrade.is_none(), "the file was not run");
    let t = UpgradeTables::from_data(None, &data.accessory, &data.collecting);
    let l = lua();
    for ao in 0..=11 {
        assert_eq!(t.general_prob(ao), general_prob(&l, ao), "general at +{ao}");
    }
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    let said: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("ours::upgrade_odds"))
        .collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("WARN") && said[0].contains("ItemUpgrade.lua could not be run"),
        "{said:?}"
    );
}

/// An overrides folder with an `ItemUpgrade.lua` that cannot be run (removed on drop, also when the test fails), and the
/// config value that names it.
fn broken_file() -> (tempfile::TempDir, toml::Value) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ItemUpgrade.lua"), "tGeneral = { 1, 2").unwrap();
    let path = dir.path().display().to_string().replace('\\', "/");
    (dir, toml::Value::String(path))
}

/// What the server logs while it starts.
#[derive(Clone, Default)]
struct Log(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Upstream's loaded tables (the subject) against the files: refine, element, piercing, ultimate odds, the gems.
#[test]
fn odds_and_tables_as_retail() {
    let Some(server) = common::start() else {
        return;
    };
    let a = must(Actor::spawn(&server, "UpgOdds"));
    let data = server.handle().data();
    let t = UpgradeTables::from_data(
        data.lua.item_upgrade.as_ref(),
        &data.accessory,
        &data.collecting,
    );
    let l = lua();
    assert_eq!(t.max_general(), l.general.len() as i32, "the +N cap");
    for ao in 0..=11 {
        assert_eq!(t.general_prob(ao), general_prob(&l, ao), "general at +{ao}");
    }
    assert_eq!(
        t.max_attribute(),
        l.attribute.len() as i32,
        "the element cap"
    );
    for lv in 0..=21 {
        let want = l.attribute.get(&(lv + 1)).copied().unwrap_or(0);
        assert_eq!(t.attribute_prob(lv), want, "element at {lv}");
    }
    for size in 0..=10 {
        let s = l.suit.get(size as usize).copied().unwrap_or(0);
        let w = l.weapon.get(size as usize).copied().unwrap_or(0);
        assert_eq!(t.piercing_size_prob(true, size), s, "suit socket {size}");
        assert_eq!(t.piercing_size_prob(false, size), w, "weapon socket {size}");
    }
    let u = ult();
    let d = &data.ultimate;
    assert_eq!(
        (d.set_gem, d.remove_gem, d.general2unique, d.unique2ultimate),
        (
            u.set_gem as u32,
            u.remove_gem as u32,
            u.gen2uni as u32,
            u.uni2ulti as u32
        ),
        "the ultimate odds"
    );
    let make: BTreeMap<i32, [i32; 4]> = d
        .make_gem
        .iter()
        .map(|r| {
            (
                r.ability_option,
                [
                    r.general_prob as i32,
                    r.general_num,
                    r.unique_prob as i32,
                    r.unique_num,
                ],
            )
        })
        .collect();
    assert_eq!(make, u.make_gem, "MAKE_GEM");
    let ench: BTreeMap<i32, i32> = d.enchant.iter().copied().collect();
    assert_eq!(ench, u.enchant, "ULTIMATE_ENCHANT");
    let (levels, kinds) = gem_ability();
    let loaded: Vec<(u32, i32, i32)> = d
        .level_gem
        .iter()
        .map(|g| (g.item, g.min_level, g.max_level))
        .collect();
    let want: Vec<(u32, i32, i32)> = levels
        .iter()
        .map(|(n, lo, hi)| (must(a.define(n)), *lo, *hi))
        .collect();
    assert_eq!(loaded, want, "LEVEL_GEM");
    assert!(
        kinds.len() == levels.len() && kinds.values().all(|k| k.len() >= 5),
        "ABILITY rows {kinds:?}"
    );
    eprintln!(
        "odds: general {:?} -> with the penalty {:?}; element {} levels; ultimate {:?}",
        l.general,
        (0..10).map(|ao| general_prob(&l, ao)).collect::<Vec<_>>(),
        l.attribute.len(),
        u.enchant
    );
}

/// The legacy refine: `SUPERSMELTING` makes +0..+6 certain, the smelting scrolls are kept from +7, `SMELPROT` is
/// taken whenever present, the cap and the refusals.
#[test]
fn legacy_refine_to_the_cap() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = spawn(&server, "UpgLegacy");
    ci(&mut a, GENERAL, 1);
    ci(&mut a, ULTIMATE, 1);
    ci(&mut a, ORI, 20);
    ci(&mut a, SHINING, 1);
    ci(&mut a, "II_SYS_SYS_SCR_SUPERSMELTING", 8);
    ci(&mut a, "II_SYS_SYS_SCR_SMELPROT", 2);
    ci(&mut a, "II_SYS_SYS_SCR_SMELTING", 2);
    let w = obj(&a, GENERAL);
    let super_id = must(a.define("II_SYS_SYS_SCR_SUPERSMELTING"));
    let prot_id = must(a.define("II_SYS_SYS_SCR_SMELPROT"));

    // +0 .. +7 with SUPERSMELTING: a sure thing each time, the scroll used
    let smelting_id = must(a.define("II_SYS_SYS_SCR_SMELTING"));
    for lv in 0..7 {
        let o1 = obj(&a, "II_SYS_SYS_SCR_SUPERSMELTING");
        must(items::use_item(&mut a, o1));
        if lv == 6 {
            // SMELTING at +6 is taken too ("if( *pAbilityOption < 7 )")
            let s = obj(&a, "II_SYS_SYS_SCR_SMELTING");
            must(items::use_item(&mut a, s));
        }
        assert!(
            buffs(&mut a).contains(&super_id),
            "+{lv}: no SUPERSMELTING buff"
        );
        let o2 = obj(&a, ORI);
        let r = must(upgrade::refine(&mut a, w, o2));
        assert_eq!(
            r.settled.outcome,
            Outcome::Done("success".into()),
            "+{lv} with SUPERSMELTING: {}",
            r.to_json()
        );
        assert_eq!(upgrade::level(&a, w), lv + 1);
        assert_eq!(used(&a, &r, ORI), -1, "+{lv}: one Orichalcum");
        // the used buff is gone at once: the next round puts a new scroll on without a wait (#141)
        let b = buffs(&mut a);
        assert!(!b.contains(&super_id), "+{lv}: SUPERSMELTING not taken");
        assert!(!b.contains(&smelting_id), "+{lv}: SMELTING not taken");
    }

    // at +7: SUPERSMELTING stays (only below 7), SMELPROT is taken; a protected failure keeps the item
    let o3 = obj(&a, "II_SYS_SYS_SCR_SUPERSMELTING");
    must(items::use_item(&mut a, o3));
    let o4 = obj(&a, "II_SYS_SYS_SCR_SMELPROT");
    must(items::use_item(&mut a, o4));
    let s = obj(&a, "II_SYS_SYS_SCR_SMELTING");
    must(items::use_item(&mut a, s));
    let o5 = obj(&a, ORI);
    let r = must(upgrade::refine(&mut a, w, o5));
    let b = buffs(&mut a);
    assert!(b.contains(&super_id), "+7 took the SUPERSMELTING: {b:?}");
    assert!(b.contains(&smelting_id), "+7 took the SMELTING: {b:?}");
    assert!(!b.contains(&prot_id), "+7 kept the SMELPROT: {b:?}");
    assert!(
        items::held(&a).iter().any(|h| h.obj_id == w),
        "a protected attempt lost the axe: {}",
        r.to_json()
    );
    eprintln!("+7 protected: {:?}", r.settled.outcome);

    // the cap: +10 answers MAXOVER and uses nothing
    ritem(&mut a, w, 0, 0, 10);
    assert_eq!(upgrade::level(&a, w), 10, "/ritem to +10");
    let before = count(&a, ORI);
    let o6 = obj(&a, ORI);
    let e = upgrade::refine(&mut a, w, o6).unwrap_err();
    assert!(e.why.contains("at the cap"), "{e}");
    assert_eq!(count(&a, ORI), before, "MAXOVER used Orichalcum");

    // refusals: an ultimate weapon, Shining Orichalcum as the material
    let o7 = obj(&a, ULTIMATE);
    let o8 = obj(&a, ORI);
    let r = must(upgrade::enchant(&mut a, o7, o8));
    assert!(
        has_text(&a, &r, "TID_GAME_NOTEQUALITEM"),
        "ultimate: {}",
        r.to_json()
    );
    ritem(&mut a, w, 0, 0, 2);
    let o9 = obj(&a, SHINING);
    let r = must(upgrade::enchant(&mut a, w, o9));
    assert!(
        has_text(&a, &r, "TID_GAME_NOTEQUALITEM"),
        "Shining: {}",
        r.to_json()
    );
    assert_eq!((used(&a, &r, SHINING), upgrade::level(&a, w)), (0, 2));
}

/// The safe refine: what is used when, the answer bytes, and the server's roll at +3 against the file's odds.
#[test]
fn safe_refine_and_its_odds() {
    let Some(server) =
        common::start_with(&[("gameplay.upgrade_min_interval_ms", toml::Value::Integer(0))])
    else {
        return;
    };
    let mut a = spawn(&server, "UpgSafe");
    upgrade::set_pace(&mut a, 1);
    // 4,000 rolls: 3.5 sd (0.0275) around retail's 0.4501 leaves out the no-penalty 0.5001 (review of item 10)
    const N: u32 = 4000;
    ci(&mut a, GENERAL, 1);
    ci(&mut a, ORI, N + 20);
    ci(&mut a, "II_SYS_SYS_SCR_SMELPROT", N + 20);
    ci(&mut a, "II_SYS_SYS_SCR_SMELTING", 2);
    ci(&mut a, "II_SYS_SYS_SCR_PIEPROT", 1);
    let w = obj(&a, GENERAL);
    let prot = |a: &Actor<'_>| obj(a, "II_SYS_SYS_SCR_SMELPROT");

    // the wrong protection: 0, nothing used
    let o10 = obj(&a, ORI);
    let o11 = obj(&a, "II_SYS_SYS_SCR_PIEPROT");
    let r = must(upgrade::safe(&mut a, w, o10, o11, None));
    assert_eq!(smelt(&r), 0, "{}", r.to_json());
    assert!(
        r.diff.items.is_empty(),
        "a refused safe refine used {:?}",
        r.diff.items
    );

    // +0 with a smelting scroll: sure, all three used
    let o12 = obj(&a, ORI);
    let o13 = prot(&a);
    let o14 = obj(&a, "II_SYS_SYS_SCR_SMELTING");
    let r = must(upgrade::safe(&mut a, w, o12, o13, Some(o14)));
    assert_eq!(smelt(&r), 1, "{}", r.to_json());
    assert_eq!(
        (
            used(&a, &r, ORI),
            used(&a, &r, "II_SYS_SYS_SCR_SMELPROT"),
            used(&a, &r, "II_SYS_SYS_SCR_SMELTING")
        ),
        (-1, -1, -1)
    );
    assert_eq!(upgrade::level(&a, w), 1);

    // +7 with a smelting scroll: the scroll is kept (only below 7), the rest used
    ritem(&mut a, w, 0, 0, 7);
    let o15 = obj(&a, ORI);
    let o16 = prot(&a);
    let o17 = obj(&a, "II_SYS_SYS_SCR_SMELTING");
    let r = must(upgrade::safe(&mut a, w, o15, o16, Some(o17)));
    assert!(matches!(smelt(&r), 1 | 2), "{}", r.to_json());
    assert_eq!(
        (
            used(&a, &r, ORI),
            used(&a, &r, "II_SYS_SYS_SCR_SMELPROT"),
            used(&a, &r, "II_SYS_SYS_SCR_SMELTING")
        ),
        (-1, -1, 0),
        "{}",
        r.to_json()
    );

    // the cap: 3, nothing used
    ritem(&mut a, w, 0, 0, 10);
    let o18 = obj(&a, ORI);
    let o19 = prot(&a);
    let r = must(upgrade::safe(&mut a, w, o18, o19, None));
    assert_eq!(smelt(&r), 3, "{}", r.to_json());
    assert!(
        r.diff.items.is_empty(),
        "at the cap used {:?}",
        r.diff.items
    );

    // the roll: N attempts at +3, a failure keeps the level
    let l = lua();
    let p = general_prob(&l, 3);
    let chance = f64::from(p + 1) / 10_000.0;
    ritem(&mut a, w, 0, 0, 3);
    let mut wins = 0_u32;
    for i in 0..N {
        let o20 = obj(&a, ORI);
        let o21 = prot(&a);
        let r = must(upgrade::safe(&mut a, w, o20, o21, None));
        match smelt(&r) {
            1 => {
                wins += 1;
                assert_eq!(upgrade::level(&a, w), 4, "attempt {i}");
                ritem(&mut a, w, 0, 0, 3);
            }
            2 => assert_eq!(
                upgrade::level(&a, w),
                3,
                "a safe failure changed the level ({i})"
            ),
            o => panic!("attempt {i}: answer {o} {}", r.to_json()),
        }
    }
    let rate = f64::from(wins) / f64::from(N);
    let sd = (chance * (1.0 - chance) / f64::from(N)).sqrt();
    eprintln!(
        "safe +3 -> +4: {wins} / {N} = {rate:.3}; the file's p {p} -> {chance:.4} (3.5 sd = {:.3})",
        3.5 * sd
    );
    assert!(
        (rate - chance).abs() < 3.5 * sd,
        "+3 succeeded {rate:.3}, retail's odds {chance:.4} (p {p})"
    );
}

/// Element cards, the element change and removal; sockets, cards and their removal.
#[test]
fn element_and_piercing() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = spawn(&server, "UpgElem");
    must(gm::line(&mut a, "/gg 30000000"));
    ci(&mut a, GENERAL, 1);
    ci(&mut a, "II_GEN_MAT_ELE_FLAME", 9);
    ci(&mut a, "II_GEN_MAT_ELE_RIVER", 1);
    ci(&mut a, "II_SYS_SYS_SCR_SOKCHANG", 3);
    let w = obj(&a, GENERAL);
    let fire = value(&a, &prop("II_GEN_MAT_ELE_FLAME", "eItemType"));
    let water = value(&a, &prop("II_GEN_MAT_ELE_RIVER", "eItemType"));
    assert!(
        fire != 0 && water != 0 && fire != water,
        "eItemType {fire} {water}"
    );
    let l = lua();
    assert_eq!(
        (l.attribute[&1], l.attribute[&2]),
        (10_000, 10_000),
        "the first two element levels are sure"
    );

    // the change scroll on an item without an element: TID_GAME_NOTELEMENT, the scroll kept
    let sc = obj(&a, "II_SYS_SYS_SCR_SOKCHANG");
    let r = must(upgrade::change_attribute(&mut a, w, sc, water as i32));
    assert!(has_text(&a, &r, "TID_GAME_NOTELEMENT"), "{}", r.to_json());
    assert_eq!(used(&a, &r, "II_SYS_SYS_SCR_SOKCHANG"), 0);

    // two sure levels of fire
    for lv in 0..2 {
        let o22 = obj(&a, "II_GEN_MAT_ELE_FLAME");
        let r = must(upgrade::enchant(&mut a, w, o22));
        assert!(
            has_text(&a, &r, "TID_UPGRADE_SUCCEEFUL"),
            "fire {lv}: {}",
            r.to_json()
        );
        assert_eq!(used(&a, &r, "II_GEN_MAT_ELE_FLAME"), -1);
        let e = elem(&mut a, GENERAL).unwrap();
        assert_eq!((e.item_resist, e.resist_ability_option), (fire, lv + 1));
    }
    // another element: refused, the card kept
    let o23 = obj(&a, "II_GEN_MAT_ELE_RIVER");
    let r = must(upgrade::enchant(&mut a, w, o23));
    assert!(
        has_text(&a, &r, "TID_UPGRADE_ERROR_TWOELEMENT"),
        "{}",
        r.to_json()
    );
    assert_eq!(used(&a, &r, "II_GEN_MAT_ELE_RIVER"), 0);

    // the change scroll: to water (used), to water again (refused, kept)
    let o24 = obj(&a, "II_SYS_SYS_SCR_SOKCHANG");
    let r = must(upgrade::change_attribute(&mut a, w, o24, water as i32));
    assert_eq!(
        used(&a, &r, "II_SYS_SYS_SCR_SOKCHANG"),
        -1,
        "{}",
        r.to_json()
    );
    let e = elem(&mut a, GENERAL).unwrap();
    assert_eq!(
        (e.item_resist, e.resist_ability_option),
        (water, 2),
        "changed, level kept"
    );
    let o25 = obj(&a, "II_SYS_SYS_SCR_SOKCHANG");
    let r = must(upgrade::change_attribute(&mut a, w, o25, water as i32));
    assert!(
        has_text(&a, &r, "TID_GAME_NOCHANGE_SAME_ATTRIBUTE"),
        "{}",
        r.to_json()
    );
    assert_eq!(used(&a, &r, "II_SYS_SYS_SCR_SOKCHANG"), 0);

    // removal: 100,000 penya, element and level 0
    let g = gold(&mut a);
    let r = must(upgrade::remove_attribute(&mut a, w));
    assert_eq!(
        r.settled.data["remove_attribute"],
        Value::Bool(true),
        "{}",
        r.to_json()
    );
    assert_eq!(gold(&mut a), g - 100_000);
    let e = elem(&mut a, GENERAL).unwrap();
    assert_eq!((e.item_resist, e.resist_ability_option), (0, 0));

    // the element cap: 20 answers MAXOVER, the card kept
    ritem(&mut a, w, fire, l.attribute.len() as u32, 0);
    let o26 = obj(&a, "II_GEN_MAT_ELE_FLAME");
    let r = must(upgrade::enchant(&mut a, w, o26));
    assert!(has_text(&a, &r, "TID_UPGRADE_MAXOVER"), "{}", r.to_json());
    assert_eq!(used(&a, &r, "II_GEN_MAT_ELE_FLAME"), 0);

    // an unprotected failure from level 3 destroys the item ("if( *pAbilityOption >= 3 ) ... RemoveItem"):
    // at level 15 the chance is (tAttribute[16] + 1) / 10000, so five tries all succeeding is < 1e-6
    const SPARE: &str = "II_WEA_AXE_EXHOUST";
    assert!(
        l.attribute[&16] <= 1_000,
        "tAttribute[16] {}",
        l.attribute[&16]
    );
    let mut seen = Vec::new();
    ci(&mut a, SPARE, 1);
    let x = obj(&a, SPARE);
    loop {
        // back to level 15 after a success
        ritem(&mut a, x, fire, 15, 0);
        let card = obj(&a, "II_GEN_MAT_ELE_FLAME");
        let r = must(upgrade::enchant(&mut a, x, card));
        assert_eq!(used(&a, &r, "II_GEN_MAT_ELE_FLAME"), -1, "{}", r.to_json());
        if has_text(&a, &r, "TID_UPGRADE_FAIL") {
            assert_eq!(
                count(&a, SPARE),
                0,
                "an unprotected failure at 15 kept the item"
            );
            seen.push("destroyed");
            break;
        }
        assert!(has_text(&a, &r, "TID_UPGRADE_SUCCEEFUL"), "{}", r.to_json());
        seen.push("success");
        assert!(seen.len() < 5, "{seen:?}");
    }
    eprintln!("element at 15 unprotected: {seen:?}");

    // ---- piercing a suit
    const SUIT_CARD: &str = "II_GEN_MAT_ELE_MAGMA"; // IK3_SOCKETCARD
    const WEAPON_CARD: &str = "II_GEN_MAT_ELE_CANDLEA"; // IK3_SOCKETCARD2
    assert_eq!(prop(SUIT_CARD, "dwItemKind3"), "IK3_SOCKETCARD");
    assert_eq!(prop(WEAPON_CARD, "dwItemKind3"), "IK3_SOCKETCARD2");
    ci(&mut a, SUIT, 1);
    ci(&mut a, MOON, 12);
    ci(&mut a, "II_SYS_SYS_SCR_PIEPROT", 12);
    ci(&mut a, ORI, 1);
    ci(&mut a, SUIT_CARD, 2);
    ci(&mut a, WEAPON_CARD, 1);
    let s = obj(&a, SUIT);
    // not a Moonstone: refused, nothing taken
    let g = gold(&mut a);
    let o27 = obj(&a, ORI);
    let o28 = obj(&a, "II_SYS_SYS_SCR_PIEPROT");
    let r = must(upgrade::piercing_size(&mut a, s, o27, Some(o28)));
    assert!(has_text(&a, &r, "TID_SBEVE_NOTUSEITEM"), "{}", r.to_json());
    assert!(
        r.diff.items.is_empty() && gold(&mut a) == g,
        "{}",
        r.to_json()
    );
    // protected attempts until two sockets (tSuitProb[1] 8000, [2] 5000: 30 tries all short of two < 1e-6)
    assert!(
        l.suit[0] >= 7_900 && l.suit[1] >= 4_900,
        "tSuitProb {:?}",
        l.suit
    );
    let mut tries = Vec::new();
    let mut have = 0;
    while have < 2 {
        let g = gold(&mut a);
        let o29 = obj(&a, MOON);
        let o30 = obj(&a, "II_SYS_SYS_SCR_PIEPROT");
        let r = must(upgrade::piercing_size(&mut a, s, o29, Some(o30)));
        assert_eq!(gold(&mut a), g - 100_000, "the socket's penya");
        assert_eq!(
            (used(&a, &r, MOON), used(&a, &r, "II_SYS_SYS_SCR_PIEPROT")),
            (-1, -1),
            "{}",
            r.to_json()
        );
        let size = elem(&mut a, SUIT)
            .expect("a protected suit was lost")
            .piercing
            .unwrap_or_default()
            .card_item_ids
            .len();
        if has_text(&a, &r, "TID_MMI_PIERCINGSUCCESS") {
            have += 1;
            assert_eq!(size, have);
            tries.push("success");
        } else {
            assert!(has_text(&a, &r, "TID_MMI_PIERCINGFAIL"), "{}", r.to_json());
            assert_eq!(size, have, "a protected failure changed the sockets");
            tries.push("failed");
        }
        assert!(tries.len() < 30, "{tries:?}");
    }
    eprintln!("two sockets: {tries:?}");
    // a weapon card into a suit: refused; two suit cards go in; a third finds no free socket; removal takes the
    // LAST card (retail loops from `GetPiercingSize() - 1` down)
    const SUIT_CARD2: &str = "II_GEN_MAT_ELE_VOLCANO"; // IK3_SOCKETCARD too
    assert_eq!(prop(SUIT_CARD2, "dwItemKind3"), "IK3_SOCKETCARD");
    ci(&mut a, SUIT_CARD2, 1);
    let o31 = obj(&a, WEAPON_CARD);
    let r = must(upgrade::pierce(&mut a, s, o31));
    assert!(
        has_text(&a, &r, "TID_UPGRADE_ERROR_WRONGUPLEVEL"),
        "{}",
        r.to_json()
    );
    let o32 = obj(&a, SUIT_CARD);
    let r = must(upgrade::pierce(&mut a, s, o32));
    assert_eq!(used(&a, &r, SUIT_CARD), -1, "{}", r.to_json());
    let cards = elem(&mut a, SUIT)
        .unwrap()
        .piercing
        .unwrap_or_default()
        .card_item_ids;
    assert_eq!(cards, vec![must(a.define(SUIT_CARD)), 0]);
    let c2 = obj(&a, SUIT_CARD2);
    let r = must(upgrade::pierce(&mut a, s, c2));
    assert_eq!(used(&a, &r, SUIT_CARD2), -1, "{}", r.to_json());
    let o33 = obj(&a, SUIT_CARD);
    let r = must(upgrade::pierce(&mut a, s, o33));
    assert!(
        has_text(&a, &r, "TID_PIERCING_ERROR_NOPIERCING"),
        "{}",
        r.to_json()
    );
    assert_eq!(used(&a, &r, SUIT_CARD), 0);
    // removal: 1,000,000 penya, the card is lost, the socket stays
    let g = gold(&mut a);
    let r = must(upgrade::piercing_remove(&mut a, s));
    assert!(
        has_text(&a, &r, "TID_GAME_REMOVE_PIERCING_SUCCESS"),
        "{}",
        r.to_json()
    );
    assert_eq!(gold(&mut a), g - 1_000_000);
    assert_eq!(used(&a, &r, SUIT_CARD), 0, "the card came back");
    let cards = elem(&mut a, SUIT)
        .unwrap()
        .piercing
        .unwrap_or_default()
        .card_item_ids;
    assert_eq!(
        cards,
        vec![must(a.define(SUIT_CARD)), 0],
        "the last card goes, the first stays"
    );
    let r = must(upgrade::piercing_remove(&mut a, s));
    assert!(
        has_text(&a, &r, "TID_GAME_REMOVE_PIERCING_SUCCESS"),
        "{}",
        r.to_json()
    );
    let r = must(upgrade::piercing_remove(&mut a, s));
    assert!(
        has_text(&a, &r, "TID_GAME_REMOVE_PIERCING_ERROR"),
        "{}",
        r.to_json()
    );
}

/// Blessing and awakening scrolls; the ultimate weapon's requests.
#[test]
fn blessing_and_ultimate() {
    let Some(server) = common::start() else {
        return;
    };
    let mut a = spawn(&server, "UpgUlti");
    const BLESS: &str = "II_SYS_SYS_SCR_BLESSEDNESS";
    const AWAKE: &str = "II_SYS_SYS_SCR_AWAKE";
    ci(&mut a, CLOAK, 1);
    ci(&mut a, "II_WEA_SWO_WOODEN", 1);
    ci(&mut a, BLESS, 3);
    ci(&mut a, AWAKE, 3);
    let cloak = obj(&a, CLOAK);
    let sword = obj(&a, "II_WEA_SWO_WOODEN");
    let options = |a: &mut Actor<'_>, item: u32| {
        let id = must(a.define(if item == cloak {
            CLOAK
        } else {
            "II_WEA_SWO_WOODEN"
        }));
        must(a.inventory())
            .items
            .into_iter()
            .filter(|e| e.item_id == id)
            .map(|e| e.random_opt_item_id)
            .max_by_key(|o| option_count(*o))
            .unwrap()
    };
    // blessing on a weapon: the mismatch text, the scroll kept
    let o34 = obj(&a, BLESS);
    let r = must(upgrade::use_on(&mut a, o34, sword));
    assert!(
        has_text(&a, &r, "TID_GAME_USE_BLESSEDNESS_INFO"),
        "{}",
        r.to_json()
    );
    assert_eq!(used(&a, &r, BLESS), 0);
    // on the cloak: 1..3 options, used; again: overwritten (a blessing needs no cancel)
    for n in 0..2 {
        let o35 = obj(&a, BLESS);
        let r = must(upgrade::use_on(&mut a, o35, cloak));
        assert_eq!(used(&a, &r, BLESS), -1, "blessing {n}: {}", r.to_json());
        let o = options(&mut a, cloak);
        assert!((1..=3).contains(&option_count(o)), "blessing {n}: {o:#x}");
    }
    // awakening on the cloak: the mismatch text; on the sword: 1..3 options; a second one refused
    let o36 = obj(&a, AWAKE);
    let r = must(upgrade::use_on(&mut a, o36, cloak));
    assert!(
        has_text(&a, &r, "TID_GAME_INVALID_TARGET_ITEM"),
        "{}",
        r.to_json()
    );
    assert_eq!(used(&a, &r, AWAKE), 0);
    let o37 = obj(&a, AWAKE);
    let r = must(upgrade::use_on(&mut a, o37, sword));
    assert_eq!(used(&a, &r, AWAKE), -1, "{}", r.to_json());
    let o = options(&mut a, sword);
    assert!((1..=3).contains(&option_count(o)), "awakening {o:#x}");
    let o38 = obj(&a, AWAKE);
    let r = must(upgrade::use_on(&mut a, o38, sword));
    assert!(
        has_text(&a, &r, "TID_GAME_AWAKE_OR_BLESSEDNESS01"),
        "{}",
        r.to_json()
    );
    assert_eq!(
        (used(&a, &r, AWAKE), options(&mut a, sword)),
        (0, o),
        "a second awakening changed it"
    );

    // ---- ultimate
    let u = ult();
    let (levels, kinds) = gem_ability();
    let gem_of = |lv: i32| {
        levels
            .iter()
            .find(|(_, lo, hi)| (*lo..=*hi).contains(&lv))
            .map(|g| g.0.clone())
            .unwrap()
    };
    // Shining Orichalcum: five Moonstone named while four are held is a cancel, five and five make one
    ci(&mut a, ORI, 5);
    ci(&mut a, MOON, 4);
    let (o, m) = (obj(&a, ORI), obj(&a, MOON));
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::MakeItem(vec![o, o, o, o, o, m, m, m, m, m]),
    ));
    assert_eq!(ult_result(&r).0, 2, "{}", r.to_json());
    assert!(r.diff.items.is_empty());
    ci(&mut a, MOON, 1);
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::MakeItem(vec![o, o, o, o, o, m, m, m, m, m]),
    ));
    assert_eq!(ult_result(&r).0, 0, "{}", r.to_json());
    assert_eq!(
        (used(&a, &r, ORI), used(&a, &r, MOON), used(&a, &r, SHINING)),
        (-5, -5, 1)
    );

    // gems: a general weapon at +6 and a unique at +5 are certain (MAKE_GEM's 1,000,000), the weapon used
    let general_lv: i32 = prop(GENERAL, "dwLimitLevel1").parse().unwrap();
    let unique_lv: i32 = prop(UNIQUE, "dwLimitLevel1").parse().unwrap();
    let ultimate_lv: i32 = prop(ULTIMATE, "dwLimitLevel1").parse().unwrap();
    for (weapon, ao, row) in [(GENERAL, 6, 0), (UNIQUE, 5, 2)] {
        let [prob, num] = [u.make_gem[&ao][row], u.make_gem[&ao][row + 1]];
        assert_eq!(prob, 1_000_000, "MAKE_GEM {ao}");
        ci(&mut a, weapon, 1);
        let w = obj(&a, weapon);
        ritem(&mut a, w, 0, 0, ao as u32);
        let lv = if weapon == GENERAL {
            general_lv
        } else {
            unique_lv
        };
        let gem = gem_of(lv);
        let r = must(upgrade::ultimate(&mut a, upgrade::UltimateOp::MakeGem(w)));
        assert_eq!(
            ult_result(&r),
            (0, i64::from(num)),
            "{weapon} +{ao}: {}",
            r.to_json()
        );
        assert_eq!(
            (used(&a, &r, weapon), used(&a, &r, &gem)),
            (-1, i64::from(num)),
            "{}",
            r.to_json()
        );
    }

    // the change: a unique not at +10, a gem of another level: cancel, nothing used
    let gem = gem_of(general_lv);
    let other = levels
        .iter()
        .map(|g| g.0.clone())
        .find(|g| *g != gem)
        .unwrap();
    ci(&mut a, UNIQUE, 1);
    ci(&mut a, &other, 1);
    ci(&mut a, GENERAL, 1);
    let (uw, gw) = (obj(&a, UNIQUE), obj(&a, GENERAL));
    ritem(&mut a, uw, 0, 0, 3);
    let o39 = obj(&a, &gem_of(unique_lv));
    let o40 = obj(&a, SHINING);
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::TransWeapon(uw, o39, o40),
    ));
    assert_eq!(ult_result(&r).0, 2, "unique +3: {}", r.to_json());
    let o41 = obj(&a, &other);
    let o42 = obj(&a, SHINING);
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::TransWeapon(gw, o41, o42),
    ));
    assert_eq!(ult_result(&r).0, 2, "a {other}: {}", r.to_json());
    assert!(r.diff.items.is_empty(), "{}", r.to_json());
    // a real try: gem and Shining used; success = the unique (`dwReferTarget1`), failure = the axe lost
    let target = value(&a, &prop(GENERAL, "dwReferTarget1"));
    assert_eq!(target, must(a.define(UNIQUE)), "BONEBAR -> SUHO");
    let uniques = count(&a, UNIQUE);
    let o43 = obj(&a, &gem);
    let o44 = obj(&a, SHINING);
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::TransWeapon(gw, o43, o44),
    ));
    assert_eq!(
        (
            used(&a, &r, &gem),
            used(&a, &r, SHINING),
            used(&a, &r, GENERAL)
        ),
        (-1, -1, -1),
        "{}",
        r.to_json()
    );
    match ult_result(&r).0 {
        0 => assert_eq!(count(&a, UNIQUE), uniques + 1, "success without the unique"),
        1 => assert_eq!(count(&a, UNIQUE), uniques, "failure made a unique"),
        o => panic!("trans weapon answered {o}"),
    }

    // gem slots of the ultimate: none at +0, two at +7 (`upgrade - 5`); a set takes one of the gem's abilities
    let ugem = gem_of(ultimate_lv);
    ci(&mut a, ULTIMATE, 1);
    ci(&mut a, &ugem, 14);
    let uw = obj(&a, ULTIMATE);
    let o45 = obj(&a, &ugem);
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::SetGem(uw, o45),
    ));
    assert!(
        has_text(&a, &r, "TID_GAME_ULTIMATE_GEMSPACE"),
        "{}",
        r.to_json()
    );
    assert_eq!((ult_result(&r).0, used(&a, &r, &ugem)), (2, 0));
    ritem(&mut a, uw, 0, 0, 7);
    let abilities: Vec<u32> = kinds[&ugem].iter().map(|k| must(a.define(k))).collect();
    let mut tries = 0;
    let mut set = 0;
    while set < 2 {
        // SET_GEM 900,000 of 1,000,000: fewer than 2 in 12 tries < 1e-9
        tries += 1;
        let o46 = obj(&a, &ugem);
        let r = must(upgrade::ultimate(
            &mut a,
            upgrade::UltimateOp::SetGem(uw, o46),
        ));
        assert_eq!(used(&a, &r, &ugem), -1, "{}", r.to_json());
        let slots = elem(&mut a, ULTIMATE)
            .unwrap()
            .piercing
            .unwrap_or_default()
            .ultimate_gem_ids;
        assert_eq!(slots.len(), 2, "slots at +7: {slots:?}");
        if ult_result(&r).0 == 0 {
            assert!(
                abilities.contains(&slots[set]),
                "{slots:?} not one of {ugem}'s {abilities:?}"
            );
            set += 1;
        } else {
            assert_eq!(ult_result(&r).0, 1);
        }
        assert!(tries < 12, "set gem took {set} in {tries}");
    }
    let before = elem(&mut a, ULTIMATE)
        .unwrap()
        .piercing
        .unwrap_or_default()
        .ultimate_gem_ids;
    // removal with a Moonstone (REMOVE_GEM 1,000,000): the LAST gem out, the first stays
    assert_eq!(u.remove_gem, 1_000_000);
    ci(&mut a, MOON, 1);
    let o47 = obj(&a, MOON);
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::RemoveGem(uw, o47),
    ));
    assert_eq!(
        (ult_result(&r).0, used(&a, &r, MOON)),
        (0, -1),
        "{}",
        r.to_json()
    );
    let slots = elem(&mut a, ULTIMATE)
        .unwrap()
        .piercing
        .unwrap_or_default()
        .ultimate_gem_ids;
    assert_eq!(slots, vec![before[0], 0], "removed from {before:?}");

    // the safe ultimate refine (`SmeltSafetyUltimate`, SMELPROT3 as an item): at +0 the chance is
    // ULTIMATE_ENCHANT[1] / 1e6 (11.1 %); 120 failures in a row < 1e-6. A failure keeps the weapon and its +N.
    ritem(&mut a, uw, 0, 0, 0);
    let p1 = u.enchant[&1];
    assert!(p1 >= 100_000, "ULTIMATE_ENCHANT 1 = {p1}");
    ci(&mut a, SHINING, 120);
    ci(&mut a, "II_SYS_SYS_SCR_SMELPROT3", 120);
    let mut tries = 0;
    loop {
        tries += 1;
        let (sh, pr) = (obj(&a, SHINING), obj(&a, "II_SYS_SYS_SCR_SMELPROT3"));
        let r = must(upgrade::safe(&mut a, uw, sh, pr, None));
        assert_eq!(
            (
                used(&a, &r, SHINING),
                used(&a, &r, "II_SYS_SYS_SCR_SMELPROT3")
            ),
            (-1, -1),
            "{}",
            r.to_json()
        );
        match smelt(&r) {
            1 => {
                assert_eq!(upgrade::level(&a, uw), 1, "a safe ultimate success");
                break;
            }
            2 => assert_eq!(upgrade::level(&a, uw), 0, "a safe ultimate failure"),
            o => panic!("answer {o}: {}", r.to_json()),
        }
        assert!(tries < 120, "no success in {tries}");
    }
    eprintln!("safe ultimate +0 -> +1 after {tries}");

    // the ultimate refine: under SMELPROT3 the weapon stays; at +10 MAXOVER, the Shining kept
    ci(&mut a, SHINING, 2);
    ci(&mut a, "II_SYS_SYS_SCR_SMELPROT3", 1);
    let o48 = obj(&a, "II_SYS_SYS_SCR_SMELPROT3");
    must(items::use_item(&mut a, o48));
    let o49 = obj(&a, SHINING);
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::EnchantWeapon(uw, o49),
    ));
    assert_eq!(used(&a, &r, SHINING), -1, "{}", r.to_json());
    assert!(matches!(ult_result(&r).0, 0 | 1), "{}", r.to_json());
    assert!(
        elem(&mut a, ULTIMATE).is_some(),
        "the ultimate was lost under SMELPROT3"
    );
    ritem(&mut a, uw, 0, 0, 10);
    let o50 = obj(&a, SHINING);
    let r = must(upgrade::ultimate(
        &mut a,
        upgrade::UltimateOp::EnchantWeapon(uw, o50),
    ));
    assert!(has_text(&a, &r, "TID_UPGRADE_MAXOVER"), "{}", r.to_json());
    assert_eq!((ult_result(&r).0, used(&a, &r, SHINING)), (2, 0));
}

/// The odds of one more socket as the player's own request rolls them (`OnPiercingSize`, `GetSizeProb`): a suit's
/// second socket (`tSuitProb[2]`) and a weapon's first (`tWeaponProb[1]`), protected, against the file.
#[test]
fn piercing_size_odds_of_the_request() {
    let Some(server) =
        common::start_with(&[("gameplay.upgrade_min_interval_ms", toml::Value::Integer(0))])
    else {
        return;
    };
    // 600 tries a kind: 4.5 sd around 0.5001 is 0.092; the other kind's table is 0.25 or more off, a 2000-point shift 0.2
    roll_sockets(&mut spawn(&server, "UpgPierce"), 600);
}

/// B186: the same with an `ItemUpgrade.lua` that cannot be run: the request rolls with the built-in odds, which are
/// retail's (it read only the file, so every socket failed and an unprotected item was lost).
#[test]
fn a_broken_file_leaves_sockets_their_odds() {
    if ours_testkit::needs_resource_vs19().is_none() {
        return;
    }
    let (_dir, path) = broken_file();
    let server = common::start_with(&[
        ("paths.overrides_dir", path),
        ("gameplay.upgrade_min_interval_ms", toml::Value::Integer(0)),
    ])
    .unwrap();
    assert!(
        server.handle().data().lua.item_upgrade.is_none(),
        "the file was not run"
    );
    // 200 tries a kind: 4.5 sd around 0.5001 is 0.16
    roll_sockets(&mut spawn(&server, "UpgSockets"), 200);
}

/// `n` protected tries for a suit's second socket and as many for a weapon's first, against the odds of retail's file.
fn roll_sockets(a: &mut Actor<'_>, n: u32) {
    upgrade::set_pace(a, 1);
    const PROT: &str = "II_SYS_SYS_SCR_PIEPROT";
    ci(a, SUIT, 1);
    ci(a, GENERAL, 1);
    ci(a, MOON, 2 * n);
    ci(a, PROT, 2 * n);
    must(gm::line(a, "/gg 200000000"));
    let l = lua();
    for (name, from, p, other) in [
        (SUIT, 1, l.suit[1], l.weapon[1]),
        (GENERAL, 0, l.weapon[0], l.suit[0]),
    ] {
        assert!((p - other).abs() >= 2_000, "setup: the tables differ");
        let w = obj(a, name);
        let sockets = |a: &mut Actor<'_>| {
            let e = elem(a, name).expect("a protected failure keeps the item");
            e.piercing.unwrap_or_default().card_item_ids.len()
        };
        must(gm::line(a, &format!("/pier {w} {from}")));
        assert_eq!(sockets(a), from, "/pier {name}");
        let mut wins = 0_u32;
        for i in 0..n {
            let (moon, prot) = (obj(a, MOON), obj(a, PROT));
            let r = must(upgrade::piercing_size(a, w, moon, Some(prot)));
            if has_text(a, &r, "TID_MMI_PIERCINGSUCCESS") {
                wins += 1;
                assert_eq!(sockets(a), from + 1, "{name} attempt {i}");
                must(gm::line(a, &format!("/pier {w} {from}")));
            } else {
                assert!(has_text(a, &r, "TID_MMI_PIERCINGFAIL"), "{}", r.to_json());
            }
        }
        assert_eq!(sockets(a), from, "{name}: a failure adds no socket");
        let chance = f64::from(p + 1) / 10_000.0;
        let got = f64::from(wins) / f64::from(n);
        let sd = (chance * (1.0 - chance) / f64::from(n)).sqrt();
        eprintln!("{name} from {from}: {got:.4}, retail {chance:.4} (sd {sd:.4})");
        assert!(
            (got - chance).abs() < 4.5 * sd,
            "{name}: {wins} of {n} = {got:.4}, retail {chance:.4}"
        );
    }
    assert_eq!((count(a, MOON), count(a, PROT)), (0, 0), "all used");
}

/// Outcomes without chance for [`start_certain`], `(file, retail's text, ours)`: the ultimate refine always fails at +0 and
/// always succeeds at +5 and +6; the normal refine at +9 has 0 left (it still succeeds once in 10,000: `xRandom( 10000 ) >
/// 0` fails).
const CERTAIN: &[(&str, &str, &str)] = &[
    ("Ultimate_UltimateWeapon.txt", "\t1\t111000", "\t1\t0"),
    ("Ultimate_UltimateWeapon.txt", "\t6\t  9000", "\t6\t1000000"),
    ("Ultimate_UltimateWeapon.txt", "\t7\t  7000", "\t7\t1000000"),
    ("ItemUpgrade.lua", "1000, 500, 200 }", "1000, 500, 0 }"),
];

/// A server on retail's data with [`CERTAIN`] in an overrides folder and no pause between upgrades.
fn start_certain(tag: &str) -> Option<ours_testkit::TestServer> {
    // no game data: skip (or fail) before reading any Resource file
    ours_testkit::needs_resource_vs19()?;
    let dir = std::env::temp_dir().join(format!("ours-upgrade-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let from = PathBuf::from(std::env::var("FLYFF_RESOURCE_VS19").unwrap());
    let mut files: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    for (file, a, b) in CERTAIN {
        let text = files
            .entry(file)
            .or_insert_with(|| std::fs::read(from.join(file)).unwrap());
        // bytes, not text: the comments are EUC-KR
        let at: Vec<usize> = (0..text.len())
            .filter(|&i| text[i..].starts_with(a.as_bytes()))
            .collect();
        assert_eq!(at.len(), 1, "{file}: {a:?} once");
        text.splice(at[0]..at[0] + a.len(), b.bytes());
    }
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let path = dir.display().to_string().replace('\\', "/");
    common::start_with(&[
        ("paths.overrides_dir", toml::Value::String(path)),
        ("gameplay.upgrade_min_interval_ms", toml::Value::Integer(0)),
    ])
}

/// The ultimate refine itself (`EnchantWeapon`): +5 -> +6 -> +7 open one gem slot each, a failure without `SMELPROT3`
/// destroys the weapon.
#[test]
fn ultimate_refine_opens_slots_and_destroys() {
    let Some(server) = start_certain("slots") else {
        return;
    };
    let mut a = spawn(&server, "UpgSlots");
    upgrade::set_pace(&mut a, 1);
    ci(&mut a, ULTIMATE, 1);
    ci(&mut a, SHINING, 3);
    let w = obj(&a, ULTIMATE);
    let slots = |a: &mut Actor<'_>| {
        let e = elem(a, ULTIMATE).expect("the ultimate");
        e.piercing.unwrap_or_default().ultimate_gem_ids
    };
    let enchant = |a: &mut Actor<'_>| {
        let shining = obj(a, SHINING);
        let r = must(upgrade::ultimate(
            a,
            upgrade::UltimateOp::EnchantWeapon(w, shining),
        ));
        assert_eq!(used(a, &r, SHINING), -1, "{}", r.to_json());
        ult_result(&r).0
    };
    ritem(&mut a, w, 0, 0, 5);
    assert_eq!(slots(&mut a), Vec::<u32>::new(), "no slot at +5");
    for (ao, open) in [(6, vec![0]), (7, vec![0, 0])] {
        assert_eq!(enchant(&mut a), 0, "to +{ao}: ULTIMATE_SUCCESS");
        assert_eq!(upgrade::level(&a, w), ao);
        assert_eq!(slots(&mut a), open, "gem slots at +{ao}");
    }
    ritem(&mut a, w, 0, 0, 0);
    assert_eq!(enchant(&mut a), 1, "ULTIMATE_FAILED");
    assert_eq!(count(&a, ULTIMATE), 0, "an unprotected failure destroys");
}

/// One protection scroll covers one attempt (#116), and a new one works right after it (#141), also when all of it happens
/// within one 16-tick buff pass: two failures with a scroll each keep the weapon, the third without one destroys it. The
/// normal and the ultimate refine.
#[test]
fn one_scroll_covers_one_quick_attempt_and_a_new_one_works_at_once() {
    let Some(server) = start_certain("quick") else {
        return;
    };
    let mut a = spawn(&server, "UpgQuick");
    upgrade::set_pace(&mut a, 1);
    for (weapon, ao, material, scroll) in [
        (GENERAL, 9, ORI, "II_SYS_SYS_SCR_SMELPROT"),
        (ULTIMATE, 0, SHINING, "II_SYS_SYS_SCR_SMELPROT3"),
    ] {
        let id = must(a.define(scroll));
        // the pass comes every 16 ticks and would clear a used buff too, so a round with the pass between two steps proves
        // nothing about them. The steps are some 5 ticks apart and the rounds start 4 ticks apart in that cycle: at least
        // two of the four have no pass between any two given steps.
        for round in 0..4 {
            ci(&mut a, weapon, 1);
            ci(&mut a, material, 3);
            ci(&mut a, scroll, 2);
            let w = obj(&a, weapon);
            ritem(&mut a, w, 0, 0, ao);
            let s = obj(&a, scroll);
            must(items::use_item(&mut a, s));
            assert!(buffs(&mut a).contains(&id), "setup: {scroll} on");
            let attempt = |a: &mut Actor<'_>| {
                let m = obj(a, material);
                let r = if weapon == ULTIMATE {
                    must(upgrade::ultimate(
                        a,
                        upgrade::UltimateOp::EnchantWeapon(w, m),
                    ))
                } else {
                    must(upgrade::enchant(a, w, m))
                };
                assert!(has_text(a, &r, "TID_UPGRADE_FAIL"), "{}", r.to_json());
            };
            while a.now() % 16 != 4 * round {
                must(a.tick());
            }
            let first = a.now();
            attempt(&mut a);
            assert_eq!(count(&a, weapon), 1, "{weapon}: the first is protected");
            // a new scroll at once
            assert!(a.now() - first <= 6, "setup: quick");
            let s = obj(&a, scroll);
            must(items::use_item(&mut a, s));
            assert_eq!(
                count(&a, scroll),
                0,
                "{weapon} round {round}: the new scroll was refused"
            );
            let first = a.now();
            attempt(&mut a);
            assert_eq!(
                count(&a, weapon),
                1,
                "{weapon} round {round}: the new scroll protects"
            );
            assert!(a.now() - first <= 6, "setup: a quick second attempt");
            attempt(&mut a);
            assert_eq!(
                count(&a, weapon),
                0,
                "{weapon} round {round}: no scroll, no protection"
            );
        }
    }
}
