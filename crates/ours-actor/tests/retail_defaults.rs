//! The `[features]` defaults are retail V15's (issue #53; the user, 2026-12-19, DECISIONS.md).
//!
//! Every `[features]` row names its VS22 define in its legacy column (`"ServerCommon.h:21 __BUFF_PANG_UPDATE"`).
//! A define that appears nowhere in VS19's retail C++ is a repack addition of VS22's `ServerCommon.h`: its switch
//! defaults to `false`, so the server is retail out of the box and a home on VS22 data opts in with its own
//! `[features]` block. A define that VS19 does know is sorted by hand in [`IN_RETAIL`], with the retail value and the
//! evidence.
//!
//! Two tests:
//! - `repack_switches_default_off` (no data, runs in CI): every row's default against the rule above.
//! - `retail_list_matches_vs19_source` (needs VS19's C++): scans every `.h` / `.cpp` / `.inl` of VS19's `Source`
//!   for each row's define (as a whole word, comments included: VS19 folds finished features into `#if __VER` with
//!   the define's name left as a comment) and fails unless the defines it finds are exactly [`IN_RETAIL`]. So the
//!   VS22-only list is derived from the defines, never written by hand.
//!
//! The VS19 C++ is `FLYFF_SOURCE_VS19` (the `Source` folder), else the one beside `FLYFF_RESOURCE_VS19`
//! (`<vs19>\Flyff Source, Server,Client,db,tools V15 VS2019\Source Code\Source`).
//!
//! Run: `cargo nextest run --cargo-profile fasttest -p ours-actor -E 'test(/^retail_defaults::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use flyff_common::config::{Features, KEY_REGISTRY, KeyMeta};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The `[features]` defines that VS19's retail C++ knows: `(define, retail default, evidence)`.
const IN_RETAIL: &[(&str, bool, &str)] = &[(
    "__REACTIVATE_EATPET",
    false,
    "VS19 WORLDSERVER/VersionCommon.h:218 has the define commented out; its retail code runs under `#if __VER >= 15 \
     // __REACTIVATE_EATPET` (WORLDSERVER/User.cpp:553, the 32 m re-summon; _Common/Mover.cpp:2239, the dismissal \
     on Replace) and is plain code since #56 (`eat_pet_retail.rs`). The switch keeps only VS22's additions \
     (_Common/Mover.cpp:5376 the NPC-kill dismissal, DPSrvr.cpp:13244 the Tele16 dismissal; World.cpp:1623 the \
     world-change dismissal, which VS19 keeps for `__VER < 15` only): retail V15 has them off",
)];

/// The environment variable that names VS19's C++ `Source` folder.
const SOURCE_VS19_ENV: &str = "FLYFF_SOURCE_VS19";

/// The `[features]` bool rows with their define (the legacy column's `__NAME`).
fn rows() -> Vec<(&'static KeyMeta, &'static str)> {
    KEY_REGISTRY
        .iter()
        .filter(|k| k.section == "features" && k.ty == "bool")
        .map(|k| {
            let define = k
                .legacy
                .split_whitespace()
                .find(|w| w.starts_with("__"))
                .unwrap_or_else(|| {
                    panic!("{}: no define in its legacy column `{}`", k.key, k.legacy)
                });
            (k, define)
        })
        .collect()
}

#[test]
fn repack_switches_default_off() {
    let defaults = toml::Value::try_from(Features::default()).unwrap();
    let rows = rows();
    assert!(
        rows.len() >= 100,
        "only {} [features] rows found",
        rows.len()
    );
    let mut wrong = Vec::new();
    for (k, define) in &rows {
        let value = defaults
            .get(k.name)
            .and_then(toml::Value::as_bool)
            .unwrap_or_else(|| panic!("{}: no bool default", k.key));
        let want = IN_RETAIL
            .iter()
            .find(|(d, _, _)| d == define)
            .is_some_and(|(_, v, _)| *v);
        if value != want {
            let why = if IN_RETAIL.iter().any(|(d, _, _)| d == define) {
                "retail V15 has this value (IN_RETAIL)"
            } else {
                "VS22-only define: a repack switch defaults to off (#53)"
            };
            wrong.push(format!(
                "{} ({define}) = {value}, want {want}: {why}",
                k.key
            ));
        }
    }
    for (d, _, _) in IN_RETAIL {
        assert!(
            rows.iter().any(|(_, define)| define == d),
            "IN_RETAIL names {d}, which no [features] row has"
        );
    }
    assert!(
        wrong.is_empty(),
        "{} [features] default(s) are not retail V15's:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// VS19's C++ `Source` folder, or [`ours_testkit::skip_or_fail`].
fn source_vs19() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(SOURCE_VS19_ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let res = ours_testkit::resource_vs19_from_env().or_else(|| {
        ours_testkit::skip_or_fail(&format!("{SOURCE_VS19_ENV} (or FLYFF_RESOURCE_VS19)"))
    })?;
    let beside = res
        .parent()
        .unwrap()
        .join("Flyff Source, Server,Client,db,tools V15 VS2019")
        .join("Source Code")
        .join("Source");
    assert!(
        beside.is_dir(),
        "VS19's C++ is not at {} (set {SOURCE_VS19_ENV})",
        beside.display()
    );
    Some(beside)
}

fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            collect_sources(&p, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| matches!(x.to_ascii_lowercase().as_str(), "h" | "cpp" | "inl" | "c"))
        {
            out.push(p);
        }
    }
}

/// `true` when `word` occurs in `hay` as a whole C identifier.
fn has_word(hay: &[u8], word: &[u8]) -> bool {
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    hay.windows(word.len()).enumerate().any(|(i, w)| {
        w == word
            && (i == 0 || !ident(hay[i - 1]))
            && hay.get(i + word.len()).is_none_or(|&b| !ident(b))
    })
}

#[test]
fn retail_list_matches_vs19_source() {
    let Some(src) = source_vs19() else { return };
    let mut files = Vec::new();
    collect_sources(&src, &mut files);
    assert!(
        files.len() > 500,
        "only {} C++ files under {}",
        files.len(),
        src.display()
    );
    let texts: Vec<(PathBuf, Vec<u8>)> = files
        .into_iter()
        .map(|p| {
            let b = std::fs::read(&p).unwrap();
            (p, b)
        })
        .collect();
    let mut found = BTreeSet::new();
    for (_, define) in rows() {
        if let Some((p, _)) = texts.iter().find(|(_, t)| has_word(t, define.as_bytes())) {
            eprintln!("{define}: in VS19 ({})", p.display());
            found.insert(define);
        }
    }
    let listed: BTreeSet<&str> = IN_RETAIL.iter().map(|(d, _, _)| *d).collect();
    assert_eq!(
        found, listed,
        "the [features] defines VS19's C++ knows (left) differ from IN_RETAIL (right): sort each new one by hand \
         with its retail value and evidence; one that VS19 no longer has goes out of IN_RETAIL"
    );
}
