//! Says in the log when upgrades roll with the odds built into the code (`flyff_rules::item::refine::UpgradeTables`)
//! because `ItemUpgrade.lua` or `s.txt` did not give them (B186). It only warns: the server starts either way.
//!
//! Hook: one call of [`warn`] in `runtime::start`, after the data load. Not in `UpgradeTables::from_data`, which runs on
//! every upgrade.

use flyff_data::GameData;
use flyff_vfs::Vfs;

/// The tracing target.
pub const TARGET: &str = "ours::upgrade_odds";

const FILE: &str = "ItemUpgrade.lua";
/// The accessory and collector odds.
const S_TXT: &str = "s.txt";
/// Which odds are used instead.
const INSTEAD: &str = "use the odds built into the server (retail V15's)";

/// Logs one warning per file that did not give all its tables.
pub fn warn(vfs: &Vfs, data: &GameData) {
    for text in [problem(vfs, data), s_txt_problem(vfs, data)]
        .into_iter()
        .flatten()
    {
        tracing::warn!(target: TARGET, "{text}");
    }
}

/// What is wrong with the file, or `None` when all four tables were loaded.
fn problem(vfs: &Vfs, data: &GameData) -> Option<String> {
    let Some(cfg) = &data.lua.item_upgrade else {
        let why = if vfs.exists(FILE) {
            "could not be run (the error is in data-load.jsonl)"
        } else {
            "is missing"
        };
        return Some(format!(
            "{FILE} {why}: refining, elements and sockets {INSTEAD}"
        ));
    };
    absent(
        FILE,
        &[
            ("tGeneral", cfg.general.is_empty()),
            ("tAttribute", cfg.attribute.is_empty()),
            ("tSuitProb", cfg.suit_prob.is_empty()),
            ("tWeaponProb", cfg.weapon_prob.is_empty()),
        ],
    )
}

/// The same for `s.txt`. Upstream's parser refuses nothing, so a broken file shows as a table without a number.
fn s_txt_problem(vfs: &Vfs, data: &GameData) -> Option<String> {
    let tables = [
        // the test of `UpgradeTables::from_data`
        (
            "Accessory_Probability",
            data.accessory.probability.iter().all(|&p| p == 0),
        ),
        ("Collecting_Enchant", data.collecting.enchant.is_empty()),
    ];
    if tables.iter().all(|t| t.1) && !vfs.exists(S_TXT) {
        return Some(format!(
            "{S_TXT} is missing: accessory and collector upgrades {INSTEAD}"
        ));
    }
    absent(S_TXT, &tables)
}

/// The text for the tables `(name, is it absent)` of a file that was read.
fn absent(file: &str, tables: &[(&str, bool)]) -> Option<String> {
    let names: Vec<&str> = tables.iter().filter(|t| t.1).map(|t| t.0).collect();
    (!names.is_empty()).then(|| {
        format!(
            "{file} has no {} (missing or empty): these upgrades {INSTEAD}",
            names.join(", ")
        )
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use flyff_data::load::steps::{ext::load_server_script, lua::load_lua_configs};
    use flyff_data::{DataOptions, LoadCtx};
    use flyff_vfs::VfsConfig;
    use std::sync::atomic::{AtomicU32, Ordering};

    const WHOLE: &str = "tSuitProb = { 8000 }\ntWeaponProb = { 5000 }\ntGeneral = { 10000 }\n\
                         tAttribute = {}\ntAttribute[1] = { nProb = 10000 }\n";

    /// [`problem`] with this `ItemUpgrade.lua`.
    fn problem_with(lua: Option<&str>) -> Option<String> {
        check(FILE, lua, problem)
    }

    /// `f` after upstream's own loaders read a Resource folder with only this file, or an empty one.
    fn check(
        file: &str,
        text: Option<&str>,
        f: fn(&Vfs, &GameData) -> Option<String>,
    ) -> Option<String> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ours-upgrade-odds-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(text) = text {
            std::fs::write(dir.join(file), text).unwrap();
        }
        let vfs = Vfs::open_lenient(&VfsConfig::new(&dir)).unwrap();
        let opts = DataOptions::default();
        let mut cx = LoadCtx::new(&vfs, &opts);
        load_lua_configs(&mut cx);
        load_server_script(&mut cx);
        let found = f(&vfs, &cx.gd);
        std::fs::remove_dir_all(&dir).unwrap();
        found
    }

    #[test]
    fn a_whole_file_is_no_problem() {
        assert_eq!(problem_with(Some(WHOLE)), None);
    }

    #[test]
    fn a_missing_file() {
        let text = problem_with(None).unwrap();
        assert!(text.starts_with("ItemUpgrade.lua is missing: "), "{text}");
        assert!(text.contains("built into the server (retail V15's)"));
    }

    /// A syntax error, an error while it runs, and a table of the wrong kind.
    #[test]
    fn a_file_that_cannot_be_run() {
        let wrong_kind = WHOLE.replace("{ 10000 }", "\"x\"");
        for lua in ["tGeneral = {", "error( 'no' )", wrong_kind.as_str()] {
            let text = problem_with(Some(lua)).unwrap();
            assert!(
                text.starts_with("ItemUpgrade.lua could not be run "),
                "{lua}: {text}"
            );
            assert!(text.contains("built into the server (retail V15's)"));
        }
    }

    /// Each table by its name, missing and empty, and nothing about the others.
    #[test]
    fn a_missing_or_empty_table() {
        let tables = ["tGeneral", "tAttribute", "tSuitProb", "tWeaponProb"];
        for name in tables {
            for end in [format!("{name} = nil"), format!("{name} = {{}}")] {
                let text = problem_with(Some(&format!("{WHOLE}{end}\n"))).unwrap();
                let named: Vec<&str> = tables.into_iter().filter(|t| text.contains(t)).collect();
                assert_eq!(named, [name], "{end}: {text}");
                assert!(text.starts_with("ItemUpgrade.lua has no "), "{text}");
                assert!(text.contains("built into the server (retail V15's)"));
            }
        }
        let text = problem_with(Some("x = 1")).unwrap();
        assert!(
            text.contains("no tGeneral, tAttribute, tSuitProb, tWeaponProb ("),
            "{text}"
        );
    }

    #[test]
    fn s_txt() {
        let (jewelry, collector) = (
            "Accessory_Probability\n{\n10000\n}\n",
            "Collecting_Enchant\n{\n100\n}\n",
        );
        let whole = format!("{jewelry}{collector}");
        let with = |text| check(S_TXT, text, s_txt_problem);
        assert_eq!(with(Some(whole.as_str())), None);
        let missing = with(None).unwrap();
        assert!(missing.starts_with("s.txt is missing: "), "{missing}");
        for (text, names) in [
            (jewelry, "Collecting_Enchant"),
            (collector, "Accessory_Probability"),
            (
                "Accessory_Probability\n{\n}\nCollecting_Enchant\n{\n}\n",
                "Accessory_Probability, Collecting_Enchant",
            ),
            ("nonsense", "Accessory_Probability, Collecting_Enchant"),
        ] {
            let said = with(Some(text)).unwrap();
            let want = format!("s.txt has no {names} (missing or empty): ");
            assert!(said.starts_with(&want), "{text}: {said}");
            assert!(said.ends_with(INSTEAD), "{said}");
        }
    }
}
