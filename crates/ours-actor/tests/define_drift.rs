//! The define-drift audit (test coverage plan, item 1).
//!
//! Upstream's code uses COMPILED define constants (`flyff_common::defs`, generated from VS22's headers;
//! the web client's `web/src/gen/defs` likewise), while a VS19 server loads VS19's headers at run time
//! (`GameData.defines`). Where a name's value differs, or VS19 does not define the name at all, code that
//! uses the compiled constant silently uses VS22's number.
//!
//! This test loads VS19, compares every compiled define with the loaded value, scans the code (every
//! `crates/flyff-*/src` and `web/src`, without the generated tables and comment lines) for the names, and
//! fails on any USED drift that is not sorted in [`SORTED`] with a verdict. A report with every hit
//! (file:line) is written to `target/define-drift/report.json`.
//!
//! Run: `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^define_drift::/)'` (both Resources).

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use flyff_common::defs;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Every used drift, sorted by hand (2026-12-16): `(name, verdict)`. A verdict starts with `harmless:`,
/// `fixed:` (the code reads the loaded value where it matters; the compiled constant stays as a fallback
/// or bound, so the scan still sees it) or `retail data:` (a K row in BUGS.md), and says why. "No VS19 id
/// collides" was checked against VS19's headers (same prefix, same value: none, except per-window WIDC
/// ids, which only matter inside their own window). "Off on VS19" = the switch in the VS19 home's config.
const SORTED: &[(&str, &str)] = &[
    // VS19 defines these with another value
    (
        "MAX_ADJPARAMARY",
        "harmless: array size of the stored DSTs; VS22's 95 holds every VS19 DST (0..=93)",
    ),
    (
        "MAX_ITEM_KIND3",
        "harmless: array size / bound of the kind3 index; every VS19 kind3 is below 149",
    ),
    (
        "MAX_MOVER_MENU",
        "harmless: array size / bound of the NPC menus; every VS19 menu id is below 170",
    ),
    ("MAX_BASE_HAIR", FIXED_CREATION),
    ("MAX_DEFAULT_HEAD", FIXED_CREATION),
    // VS19 does not define these (VS22's repack additions)
    ("APP_FASTJOBCHANGE", REPACK_WINDOW),
    ("APP_FTOOL", REPACK_WINDOW),
    ("APP_MODEL_VIEW", REPACK_WINDOW),
    ("APP_PARTY_FIND", REPACK_WINDOW),
    ("APP_PETFILTER", REPACK_WINDOW),
    ("APP_QUICK_SELL", REPACK_WINDOW),
    ("APP_RANDOMOPTIONRETRY", REPACK_WINDOW),
    ("APP_REFRESHER", REPACK_WINDOW),
    ("APP_TELE16", REPACK_WINDOW),
    ("WIDC_PF_ARMOR", REPACK_CONTROL),
    ("WIDC_PF_EGG", REPACK_CONTROL),
    ("WIDC_PF_ELECARDS", REPACK_CONTROL),
    ("WIDC_PF_FPFOOD", REPACK_CONTROL),
    ("WIDC_PF_HPFOOD", REPACK_CONTROL),
    ("WIDC_PF_JEWELRY", REPACK_CONTROL),
    ("WIDC_PF_MOONSTONE", REPACK_CONTROL),
    ("WIDC_PF_MPFOOD", REPACK_CONTROL),
    ("WIDC_PF_QUESTITEM", REPACK_CONTROL),
    ("WIDC_PF_SOCKETCARD", REPACK_CONTROL),
    ("WIDC_PF_SUNSTONE", REPACK_CONTROL),
    ("WIDC_PF_WEAPON", REPACK_CONTROL),
    ("WIDC_PICTURE1", REPACK_CONTROL),
    ("WIDC_LISTBOX", REPACK_CONTROL),
    (
        "WIDC_BUTTON_QUICK_SELL",
        "harmless: the repack Quick Sell button of the shop; VS19's shop layout has none, the window null-checks it",
    ),
    ("WIDC_BUTTON", PREFIX),
    ("WIDC_CUSTOM", PREFIX),
    (
        "WIDC_CHECK_IDIALOG",
        "harmless: the repack option `__IGNORE_NPC_DIALOGUE`, shown only with features.ignore_npc_dialogue (off on VS19)",
    ),
    (
        "DST_IGNORE_DMG",
        "harmless: repack `new_skill_attribute` (RM Blessing shield), off on VS19; no VS19 item or skill carries DST 94",
    ),
    ("II_SYS_SYS_SCR_PARTYEXPUP01_01", REPACK_ITEM),
    ("II_SYS_SYS_SCR_PARTYSKILLUP01_01", REPACK_ITEM),
    ("II_SYS_SYS_SCR_RANDOMOPTIONRTRY", REPACK_ITEM),
    (
        "IK3_GUILD_BUFF",
        "harmless: repack `guild_buffs`, off on VS19; no VS19 item has kind3 149",
    ),
    ("IK3_SMELT_ACCESSORY_MATERIAL", SMELT),
    ("IK3_SMELT_GENERAL_MATERIAL", SMELT),
    ("IK3_SMELT_ULTIMATE_MATERIAL", SMELT),
    ("SEASON_NONE", SEASON),
    ("SEASON_SPRING", SEASON),
    ("SEASON_SUMMER", SEASON),
    ("SEASON_FALL", SEASON),
    ("SEASON_WINTER", SEASON),
    ("SEASON_MAX", SEASON),
    (
        "TID_GAME_MAKEPERIN",
        "harmless: repack `auto_perin_converter`, off on VS19 (VS19's data has no such text)",
    ),
    (
        "TID_GAME_MAKEPERIN_FAILURE",
        "harmless: repack `auto_perin_converter`, off on VS19 (VS19's data has no such text)",
    ),
    ("TID_MMI_RANDOMOPTIONRETRY_ERRORTEXT03", REPACK_ITEM),
    ("TID_MMI_RANDOMOPTIONRETRY_ERRORTEXT05", REPACK_ITEM),
    ("TID_CRT_RATE", STATISTICS),
    ("TID_HIT_RATE", STATISTICS),
    ("TID_M_BLOCK", STATISTICS),
    ("TID_R_BLOCK", STATISTICS),
    ("TID_PVM_DMG", STATISTICS),
    ("TID_PVP_DMG", STATISTICS),
    ("TID_SPD_RUN", STATISTICS),
    ("TID_SPL_SPEED", STATISTICS),
    (
        "TID_GAME_TOOLTIP_PERMANENTTIME_1",
        "retail data: K-B99, retail V15's client shows it (`__BS_ITEM_UNLIMITEDTIME`) but VS19's text tables lack it: the tooltip reads \"Time : \" with nothing after it",
    ),
];
const FIXED_CREATION: &str = "fixed (71437a8): the creation ranges come from the loaded defineNeuz.h; the compiled value is only the fallback and the upper bound (the client has models up to it)";
const REPACK_WINDOW: &str =
    "harmless: a repack window; VS19's ResData has no such window and no VS19 APP id collides";
const REPACK_CONTROL: &str =
    "harmless: a control of a repack window, looked up in its own window only";
const PREFIX: &str = "harmless: the scan sees the prefix of `WIDC_BUTTON${n}` / `WIDC_CUSTOM${i}` (names looked up in the loaded layout); the bare id is used only by the repack window WndTele16";
const REPACK_ITEM: &str =
    "harmless: a repack item and its texts; no VS19 item has that id, so the checks never match";
const SMELT: &str = "harmless: only under repack `better_safe_upgrades` (off on VS19); retail's branches use IK3_ENCHANT / IK3_PIERDICE / IK3_ELECARD, same values in both";
const SEASON: &str = "harmless: the season enum of our server and client, both compiled from the same table; VS19's data names no season (EnvironmentEffect gives SEASON_NONE)";
const STATISTICS: &str = "harmless: the repack statistics lines of the character window, drawn only with features.statistics (off on VS19)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// VS19 defines the name with another value.
    Value,
    /// VS19 does not define the name.
    Missing,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn walk(dir: &Path, ext: &[&str], skip: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if skip(&p) {
            continue;
        }
        if p.is_dir() {
            walk(&p, ext, skip, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| ext.contains(&x))
        {
            out.push(p);
        }
    }
}

/// The files to scan: every crate's `src` (upstream's `flyff-*` and our `ours-*`; not the generated `defs`)
/// and the web client (`web/src`, not `gen`). Test files are not scanned.
fn sources() -> Vec<PathBuf> {
    let root = repo();
    let mut out = Vec::new();
    let skip = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        s.ends_with("flyff-common/src/defs")
            || s.ends_with("web/src/gen")
            || s.contains("/node_modules")
    };
    for e in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with("flyff-") || name.starts_with("ours-") {
            walk(&e.path().join("src"), &["rs"], &skip, &mut out);
        }
    }
    walk(&root.join("web/src"), &["ts", "tsx"], &skip, &mut out);
    out.sort();
    out
}

#[test]
fn compiled_defines_against_vs19() {
    let Some(server) = common::start() else {
        return;
    };
    let gd = server.handle().data();
    let loaded = &gd.defines;

    // 1. every compiled define against the loaded table
    let mut drift: HashMap<&'static str, (Kind, i64, Option<i64>)> = HashMap::new();
    for (name, value) in defs::ALL {
        match loaded.get(name) {
            None => {
                drift.insert(name, (Kind::Missing, *value, None));
            }
            Some(v) if i64::from(v as u32) != *value => {
                drift.insert(name, (Kind::Value, *value, Some(i64::from(v as u32))));
            }
            Some(_) => {}
        }
    }
    // the "harmless" verdicts of the three bound drifts rest on the loaded data staying inside VS22's compiled
    // bound: checked here, so a data change cannot make them wrong unseen (tier-1 review, 2026-12-17)
    let compiled = |n: &str| {
        defs::ALL
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, v)| *v)
            .unwrap()
    };
    let max_dst = loaded
        .iter()
        .filter(|(n, v)| n.starts_with("DST_") && *v >= 0 && *v < 10_000)
        .map(|(_, v)| i64::from(v))
        .max()
        .unwrap_or(0);
    assert!(
        max_dst < compiled("MAX_ADJPARAMARY"),
        "a VS19 DST index {max_dst} is outside VS22's MAX_ADJPARAMARY: the SORTED verdict is wrong now"
    );
    let max_kind3 = gd
        .items
        .values()
        // unset kinds are NULL_ID (-1), not an index
        .filter(|p| p.item_kind3 != u32::MAX)
        .map(|p| i64::from(p.item_kind3))
        .max()
        .unwrap_or(0);
    assert!(
        max_kind3 < compiled("MAX_ITEM_KIND3"),
        "a VS19 item kind3 {max_kind3} is outside VS22's MAX_ITEM_KIND3: the SORTED verdict is wrong now"
    );
    let max_menu = gd
        .npcs
        .iter()
        .flat_map(|d| d.menus.iter().map(|m| i64::from(*m)))
        .max()
        .unwrap_or(0);
    assert!(
        max_menu < compiled("MAX_MOVER_MENU"),
        "a VS19 NPC menu {max_menu} is outside VS22's MAX_MOVER_MENU: the SORTED verdict is wrong now"
    );

    // 2. where the code uses them (identifier tokens; `//` comment lines skipped, block comments scanned:
    // a false positive is sorted by hand, a missed use is not seen at all)
    let root = repo();
    let mut uses: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let files = sources();
    assert!(
        files.len() > 1000,
        "the scan found only {} files",
        files.len()
    );
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        for (i, line) in text.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            for tok in line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                if let Some((name, _)) = drift.get_key_value(tok) {
                    uses.entry(name)
                        .or_default()
                        .push(format!("{rel}:{}", i + 1));
                }
            }
        }
    }

    // 3. report
    let sorted: HashMap<&str, &str> = SORTED.iter().copied().collect();
    let mut rows = Vec::new();
    let mut unsorted = Vec::new();
    for (name, at) in &uses {
        let (kind, compiled, vs19) = drift[name];
        let verdict = sorted.get(name).copied();
        if verdict.is_none() {
            unsorted.push(format!(
                "{name} ({kind:?}: compiled {compiled}, VS19 {}) at {}",
                vs19.map_or("-".into(), |v| v.to_string()),
                at.join(", ")
            ));
        }
        rows.push(serde_json::json!({
            "name": name, "kind": format!("{kind:?}"), "compiled": compiled, "vs19": vs19,
            "verdict": verdict, "uses": at,
        }));
    }
    let value_total = drift.values().filter(|d| d.0 == Kind::Value).count();
    let missing_total = drift.values().filter(|d| d.0 == Kind::Missing).count();
    let report = serde_json::json!({
        "compiled": defs::ALL.len(),
        "drift_value": value_total,
        "drift_missing": missing_total,
        "used": rows.len(),
        "rows": rows,
    });
    let dir = root.join("target/define-drift");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("report.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .unwrap();
    eprintln!(
        "{} compiled defines; VS19: {value_total} differ, {missing_total} missing; {} of them used in code; {} unsorted",
        defs::ALL.len(),
        rows.len(),
        unsorted.len()
    );

    for (n, v) in SORTED {
        assert!(
            ["harmless:", "fixed", "retail data:"]
                .iter()
                .any(|p| v.starts_with(p)),
            "{n}: a verdict starts with harmless: / fixed / retail data:"
        );
    }
    // a sorted name that is no longer used (or no longer drifts) is stale: drop it from SORTED
    let stale: Vec<&str> = SORTED
        .iter()
        .map(|(n, _)| *n)
        .filter(|n| !uses.contains_key(n))
        .collect();
    assert!(
        stale.is_empty(),
        "sorted but no longer a used drift: {stale:?}"
    );
    assert!(
        unsorted.is_empty(),
        "{} used drift(s) not sorted (see target/define-drift/report.json):\n{}",
        unsorted.len(),
        unsorted.join("\n")
    );
}

/// B98: GM `/item <search>` finds an item by a define name that only the LOADED data has (a pack, another
/// Resource), not only by the compiled VS22 names. VS19 has no such name today, so the test adds one to a
/// copy of the loaded data, pointing at the Wooden Sword.
#[test]
fn item_search_reads_the_loaded_defines() {
    let Some(server) = common::start() else {
        return;
    };
    let mut gd = (*server.handle().data()).clone();
    let sword = defs::item::II_WEA_SWO_WOODEN;
    assert!(gd.item(sword).is_some(), "VS19 has the Wooden Sword");
    assert!(defs::lookup("II_OURS_PACK_BLADE").is_none());
    std::sync::Arc::make_mut(&mut gd.defines).insert(
        "II_OURS_PACK_BLADE",
        i32::try_from(sword).unwrap(),
        "test",
        1,
    );
    let hits = flyff_game::gm::lookup::search_items(&gd, "ours_pack");
    eprintln!("search 'ours_pack': {hits:?}");
    assert_eq!(
        hits.len(),
        1,
        "one hit by the data-only define name: {hits:?}"
    );
    assert_eq!(hits[0].0, sword);
    // the compiled names still work as before (same values in the loaded VS19 table)
    let hits = flyff_game::gm::lookup::search_items(&gd, "swo_wooden");
    assert!(hits.iter().any(|(id, _)| *id == sword), "{hits:?}");
}
