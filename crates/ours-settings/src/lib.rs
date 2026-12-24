//! `ours-settings`: the store behind the Play settings page of the admin console (Phase 4a,
//! `notes/phase4a-admin.md`).
//!
//! Ours, not upstream's. Two files in the server home, neither in git, neither read by tests (fresh homes):
//!
//! * **`settings.toml`**: upstream's own config keys that the page sets, one flat quoted key per line:
//!   ```toml
//!   "rates.monster_exp" = 2.0
//!   "features.no_quake" = false
//!   ```
//!   At start they become upstream's programmatic overrides (`ServerOptions::config_overrides`, source `options`), so
//!   upstream validates them like any key. They win over `flyff.toml`. A key that the environment sets
//!   (`FLYFF__SECTION__KEY`) is left out: the environment wins over the page.
//! * **`ours.toml`**: our own switches, by section (`[base] check = "off"`), read by each `ours-` crate.
//!
//! Hook: one call of [`start_overrides`] in `flyff_server::runtime::start`, before the configuration is loaded.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Upstream keys set by the page.
pub const SETTINGS_FILE: &str = "settings.toml";
/// Our own switches.
pub const OURS_FILE: &str = "ours.toml";

const SETTINGS_HEADER: &str = "# Play settings: written by the admin console (Server -> Play settings). One upstream key per line,\n\
# quoted with its section (\"rates.monster_exp\" = 2.0). They win over flyff.toml; an environment variable\n\
# FLYFF__SECTION__KEY wins over them. Edit by hand only with the server stopped.\n";

const BOM: &str = "\u{feff}";

const OURS_HEADER: &str = "# Our own switches (the ours- crates), by section. Written by the admin console (Server -> Play\n\
# settings) or by hand. The console changes only the values: comments and other keys stay.\n";

/// The keys of `settings.toml`, sorted.
pub type Settings = BTreeMap<String, toml::Value>;

/// Why a settings file could not be used.
#[derive(Debug, PartialEq)]
pub struct SettingsError(pub String);

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SettingsError {}

fn read_table(path: &Path) -> Result<Option<toml::Table>, SettingsError> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(SettingsError(format!("{}: {e}", path.display()))),
    };
    toml::from_str::<toml::Table>(&text)
        .map(Some)
        .map_err(|e| SettingsError(format!("{}: {e}", path.display())))
}

/// Writes `text` next to `path` and renames it over `path`, so a crash never leaves half a file.
fn write_atomic(path: &Path, text: &str) -> Result<(), SettingsError> {
    let tmp: PathBuf = path.with_extension("toml.tmp");
    fs::write(&tmp, text).map_err(|e| SettingsError(format!("{}: {e}", tmp.display())))?;
    fs::rename(&tmp, path).map_err(|e| SettingsError(format!("{}: {e}", path.display())))
}

/// `<home>/settings.toml` (empty when the file is missing). A nested table in it is refused: every key is one
/// quoted dotted name.
pub fn read_settings(home: &Path) -> Result<Settings, SettingsError> {
    let path = home.join(SETTINGS_FILE);
    let Some(table) = read_table(&path)? else {
        return Ok(Settings::new());
    };
    let mut out = Settings::new();
    for (k, v) in table {
        if v.is_table() || !k.contains('.') {
            return Err(SettingsError(format!(
                "{}: \"{k}\" is not a quoted \"section.key\" line",
                path.display()
            )));
        }
        out.insert(k, v);
    }
    Ok(out)
}

/// Writes `<home>/settings.toml` (removes it when `settings` is empty).
pub fn write_settings(home: &Path, settings: &Settings) -> Result<(), SettingsError> {
    let path = home.join(SETTINGS_FILE);
    if settings.is_empty() {
        return match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(SettingsError(format!("{}: {e}", path.display()))),
        };
    }
    let table: toml::Table = settings
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let body = toml::to_string(&table).map_err(|e| SettingsError(e.to_string()))?;
    write_atomic(&path, &format!("{SETTINGS_HEADER}\n{body}"))
}

/// `FLYFF__SECTION__KEY` of an upstream key (`rates.monster_exp` -> `FLYFF__RATES__MONSTER_EXP`; deeper keys join
/// with `__` too).
pub fn env_name(key: &str) -> String {
    format!("FLYFF__{}", key.replace('.', "__").to_ascii_uppercase())
}

/// The overrides `runtime::start` adds for `home`: every key of `settings.toml` that the environment does not set.
/// Missing file: none. A broken file: an error naming it (the start stops, as for a broken `flyff.toml`).
pub fn start_overrides(
    home: &Path,
    env: &[(String, String)],
) -> Result<Vec<(String, toml::Value)>, SettingsError> {
    let settings = read_settings(home)?;
    Ok(settings
        .into_iter()
        .filter(|(k, _)| {
            let name = env_name(k);
            !env.iter().any(|(e, _)| e.eq_ignore_ascii_case(&name))
        })
        .collect())
}

/// Applies a change: `set` keys get their values, `unset` keys are removed.
pub fn apply(settings: &mut Settings, set: &Settings, unset: &[String]) {
    for k in unset {
        settings.remove(k);
    }
    for (k, v) in set {
        settings.insert(k.clone(), v.clone());
    }
}

/// `<home>/ours.toml` as a table (empty when missing).
pub fn read_ours(home: &Path) -> Result<toml::Table, SettingsError> {
    Ok(read_table(&home.join(OURS_FILE))?.unwrap_or_default())
}

/// Changes settings in `<home>/ours.toml` (`section.key`; `None` removes one) and leaves everything else in it as it is:
/// comments, other keys, their order. A missing file is made.
///
/// Nothing is written when the file is broken, or written in a way this cannot change (a section as `bots = { ... }`).
pub fn change_ours(
    home: &Path,
    changes: &[(String, Option<toml::Value>)],
) -> Result<(), SettingsError> {
    if changes.is_empty() {
        return Ok(());
    }
    let path = home.join(OURS_FILE);
    let mut wanted = read_ours(home)?;
    let mut text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => OURS_HEADER.to_owned(),
        Err(e) => return Err(SettingsError(format!("{}: {e}", path.display()))),
    };
    // Windows PowerShell writes one: it stays, and is no part of the first line
    let bom = if text.starts_with(BOM) { BOM } else { "" };
    text = text.trim_start_matches(BOM).to_owned();
    for (key, value) in changes {
        set_ours(&mut wanted, key, value.clone())?;
        text = edit_line(&text, key, value.as_ref())?;
    }
    // the lines are changed without understanding all of TOML: so see what came of it
    let tidy = |mut t: toml::Table| {
        t.retain(|_, v| v.as_table().is_none_or(|t| !t.is_empty()));
        t
    };
    let got = toml::from_str::<toml::Table>(&text).map(tidy);
    if got.ok() != Some(tidy(wanted)) {
        return Err(SettingsError(format!(
            "{} is written in a way that cannot be changed here without losing something: please change it by hand",
            path.display()
        )));
    }
    write_atomic(&path, &format!("{bom}{text}"))
}

/// `text` with one setting changed: only its value is replaced. A new one goes below the last of its section, and a new
/// section to the end.
fn edit_line(
    text: &str,
    dotted: &str,
    value: Option<&toml::Value>,
) -> Result<String, SettingsError> {
    let Some((section, key)) = dotted.split_once('.') else {
        return Err(SettingsError(format!(
            "\"{dotted}\" is not \"section.key\""
        )));
    };
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    let code = |line: &str| {
        line.get(..comment_at(line))
            .unwrap_or(line)
            .trim()
            .to_owned()
    };
    let header = lines.iter().position(|l| {
        let inner = code(l);
        let inner = inner.strip_prefix('[').and_then(|l| l.strip_suffix(']'));
        inner.is_some_and(|name| name.trim() == section)
    });
    let Some(header) = header else {
        let Some(value) = value else {
            return Ok(text.to_owned());
        };
        let mut text = text.to_owned();
        if !text.is_empty() {
            if !text.ends_with('\n') {
                text.push_str(newline);
            }
            text.push_str(newline);
        }
        return Ok(format!(
            "{text}[{section}]{newline}{key} = {value}{newline}"
        ));
    };
    let mut last = header;
    for at in header + 1..lines.len() {
        let Some(line) = lines.get_mut(at) else {
            break;
        };
        let bare = code(line);
        if bare.starts_with('[') {
            break;
        }
        if !bare.is_empty() {
            last = at;
        }
        let Some((name, _)) = bare.split_once('=') else {
            continue;
        };
        if name.trim().trim_matches('"') != key {
            continue;
        }
        let (old, comment) = line.split_at(comment_at(line));
        let after = old.split_once('=').map_or("", |(_, v)| v);
        let gap = after.len() - after.trim_start_matches([' ', '\t']).len();
        let begin = old.len() - after.len() + gap;
        let end = old.trim_end().len();
        *line = match value {
            Some(v) => format!(
                "{}{v}{}{comment}",
                old.get(..begin).unwrap_or_default(),
                old.get(end..).unwrap_or_default()
            ),
            // what was said about it stays
            None => comment.trim_start_matches(['\r', '\n']).to_owned(),
        };
        return Ok(lines.concat());
    }
    if let Some(v) = value {
        if let Some(line) = lines.get_mut(last)
            && !line.ends_with('\n')
        {
            line.push_str(newline);
        }
        lines.insert(last + 1, format!("{key} = {v}{newline}"));
    }
    Ok(lines.concat())
}

/// Where the comment of a line begins, or its line break, or its end: a `#` in quotes is none.
fn comment_at(line: &str) -> usize {
    let mut quote = None;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        match (quote, c) {
            (_, '\r' | '\n') | (None, '#') => return at,
            _ if escaped => escaped = false,
            (Some('"'), '\\') => escaped = true,
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if q == c => quote = None,
            _ => {}
        }
    }
    line.len()
}

/// Sets `section.key` in an `ours.toml` table (`None` removes it, and the section when it becomes empty).
fn set_ours(
    table: &mut toml::Table,
    dotted: &str,
    value: Option<toml::Value>,
) -> Result<(), SettingsError> {
    let Some((section, key)) = dotted.split_once('.') else {
        return Err(SettingsError(format!(
            "\"{dotted}\" is not \"section.key\""
        )));
    };
    match value {
        Some(v) => {
            let sec = table
                .entry(section.to_owned())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            let Some(sec) = sec.as_table_mut() else {
                return Err(SettingsError(format!(
                    "[{section}] in ours.toml is not a table"
                )));
            };
            sec.insert(key.to_owned(), v);
        }
        None => {
            if let Some(sec) = table.get_mut(section).and_then(toml::Value::as_table_mut) {
                sec.remove(key);
                if sec.is_empty() {
                    table.remove(section);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn v(x: i64) -> toml::Value {
        toml::Value::Integer(x)
    }

    #[test]
    fn missing_file_is_empty_and_gives_no_overrides() {
        let home = tempfile::tempdir().unwrap();
        assert!(read_settings(home.path()).unwrap().is_empty());
        assert!(start_overrides(home.path(), &[]).unwrap().is_empty());
    }

    #[test]
    fn round_trip_with_header() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Settings::new();
        s.insert("rates.monster_exp".into(), toml::Value::Float(2.0));
        s.insert("features.no_quake".into(), toml::Value::Boolean(false));
        write_settings(home.path(), &s).unwrap();
        let text = fs::read_to_string(home.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.starts_with("# Play settings"));
        assert!(text.contains("\"rates.monster_exp\" = 2.0"), "{text}");
        assert_eq!(read_settings(home.path()).unwrap(), s);
    }

    #[test]
    fn empty_settings_remove_the_file() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Settings::new();
        s.insert("rates.monster_exp".into(), v(3));
        write_settings(home.path(), &s).unwrap();
        write_settings(home.path(), &Settings::new()).unwrap();
        assert!(!home.path().join(SETTINGS_FILE).exists());
    }

    #[test]
    fn the_environment_wins() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Settings::new();
        s.insert("rates.monster_exp".into(), v(3));
        s.insert("rates.drop".into(), v(2));
        write_settings(home.path(), &s).unwrap();
        let env = vec![("FLYFF__RATES__MONSTER_EXP".to_owned(), "5".to_owned())];
        let o = start_overrides(home.path(), &env).unwrap();
        assert_eq!(o, vec![("rates.drop".to_owned(), v(2))]);
    }

    /// The first bots needed `features.exp_stop`, and switched it on over everybody's head.
    #[test]
    fn the_bots_change_no_setting_of_the_server() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(OURS_FILE), "[bots]\non = true\n").unwrap();
        assert_eq!(start_overrides(home.path(), &[]).unwrap(), []);
        let off = "\"features.exp_stop\" = false\n";
        fs::write(home.path().join(SETTINGS_FILE), off).unwrap();
        let key = "features.exp_stop".to_owned();
        assert_eq!(
            start_overrides(home.path(), &[]).unwrap(),
            [(key, toml::Value::Boolean(false))]
        );
    }

    #[test]
    fn a_section_table_is_refused() {
        let home = tempfile::tempdir().unwrap();
        fs::write(
            home.path().join(SETTINGS_FILE),
            "[rates]\nmonster_exp = 2.0\n",
        )
        .unwrap();
        let e = read_settings(home.path()).unwrap_err();
        assert!(e.0.contains("quoted"), "{e}");
    }

    #[test]
    fn broken_toml_is_an_error_naming_the_file() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(SETTINGS_FILE), "\"rates.x\" = \n").unwrap();
        assert!(
            start_overrides(home.path(), &[])
                .unwrap_err()
                .0
                .contains(SETTINGS_FILE)
        );
    }

    #[test]
    fn apply_sets_and_unsets() {
        let mut s = Settings::new();
        s.insert("a.b".into(), v(1));
        s.insert("a.c".into(), v(2));
        let mut set = Settings::new();
        set.insert("a.d".into(), v(4));
        apply(&mut s, &set, &["a.b".to_owned()]);
        assert_eq!(s.keys().collect::<Vec<_>>(), vec!["a.c", "a.d"]);
    }

    fn change(text: Option<&str>, changes: &[(&str, Option<toml::Value>)]) -> String {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(OURS_FILE);
        if let Some(text) = text {
            fs::write(&path, text).unwrap();
        }
        let changes: Vec<_> = changes
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        let done = change_ours(home.path(), &changes);
        let after = fs::read_to_string(&path).unwrap_or_default();
        if let Err(e) = done {
            assert_eq!(after, text.unwrap_or_default(), "written all the same: {e}");
            return format!("error: {e}");
        }
        after
    }

    #[test]
    fn a_change_leaves_comments_and_other_keys_alone() {
        let text = "# by hand\n[base]\ncheck = \"vs19\"\n\n[bots]\non = true             # false: no bots\n\
                    count = 100           # 1 to 1000. Bots keep their level\nmine = \"a # b\" # c\n# the end\n\n[view]\nrange = \"far\"\n";
        let after = change(
            Some(text),
            &[
                ("bots.count", Some(v(50))),
                ("bots.max_online", Some(v(20))),
                ("base.check", Some(toml::Value::String("off".into()))),
            ],
        );
        let expected = text
            .replace("count = 100 ", "count = 50 ")
            .replace("# c\n", "# c\nmax_online = 20\n")
            .replace("\"vs19\"", "\"off\"");
        assert_eq!(after, expected);
        // the value with a # in it
        let after = change(Some(text), &[("bots.mine", Some(v(1)))]);
        assert_eq!(after, text.replace("\"a # b\"", "1"));
        // Windows line ends stay
        let dos = text.replace('\n', "\r\n");
        let after = change(
            Some(&dos),
            &[("bots.count", Some(v(5))), ("bots.new", Some(v(6)))],
        );
        let expected = dos
            .replace("count = 100 ", "count = 5 ")
            .replace("# c\r\n", "# c\r\nnew = 6\r\n");
        assert_eq!(after, expected);
    }

    #[test]
    fn a_removed_setting_leaves_what_was_said_about_it() {
        let text = "[bots]\non = true  # the switch\ncount = 3\n[view]\nrange = \"far\"\n";
        assert_eq!(
            change(Some(text), &[("bots.on", None), ("bots.count", None)]),
            "[bots]\n# the switch\n[view]\nrange = \"far\"\n"
        );
        for nothing in ["bots.other", "other.on"] {
            assert_eq!(change(Some(text), &[(nothing, None)]), text);
        }
    }

    #[test]
    fn a_missing_file_or_section_is_made() {
        let off = || Some(toml::Value::String("off".into()));
        let after = change(None, &[("base.check", off()), ("bots.count", Some(v(5)))]);
        assert!(after.starts_with("# Our own switches"), "{after}");
        let end = "\n\n[base]\ncheck = \"off\"\n\n[bots]\ncount = 5\n";
        assert!(after.ends_with(end), "{after}");
        // no line break at the end of the file
        let after = change(
            Some("[base]\ncheck = \"vs22\""),
            &[("base.new", Some(v(1)))],
        );
        assert_eq!(after, "[base]\ncheck = \"vs22\"\nnew = 1\n");
        let after = change(Some("[base]\nx = 1"), &[("bots.on", Some(v(1)))]);
        assert_eq!(after, "[base]\nx = 1\n\n[bots]\non = 1\n");
    }

    #[test]
    fn a_byte_order_mark_stays() {
        let text = "\u{feff}[base]\ncheck = \"vs22\"\n";
        let after = change(
            Some(text),
            &[("base.check", Some(v(1))), ("bots.on", Some(v(2)))],
        );
        assert_eq!(after, "\u{feff}[base]\ncheck = 1\n\n[bots]\non = 2\n");
    }

    /// Without its first line it is no TOML at all, and without the setting nothing is to be left of it.
    #[test]
    fn a_value_over_several_lines_is_not_cut_in_two() {
        let text = "[view]\nrange = \"\"\"\nfar\"\"\"\n";
        let after = change(Some(text), &[("view.range", None)]);
        assert!(after.starts_with("error: "), "{after}");
    }

    /// Rather nothing than a file that says something else.
    #[test]
    fn what_it_cannot_change_safely_it_leaves() {
        for text in [
            "bots = { on = true }\n",
            "bots.on = true\n",
            "[bots]\nnames = \"\"\"\non = true\n\"\"\"\non = true\n",
            "[bots\n",
        ] {
            let after = change(
                Some(text),
                &[("bots.on", Some(toml::Value::Boolean(false)))],
            );
            assert!(after.starts_with("error: "), "{text}: {after}");
        }
        assert!(change(None, &[("nodot", Some(v(1)))]).starts_with("error: "));
    }

    #[test]
    fn env_names() {
        assert_eq!(env_name("rates.monster_exp"), "FLYFF__RATES__MONSTER_EXP");
        assert_eq!(env_name("net.tls.cert"), "FLYFF__NET__TLS__CERT");
    }
}
