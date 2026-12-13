//! `ours-basecheck`: says loudly at start when `Resource/` is not the base this line is built on, VS22 (the
//! author's repack, `E:\Flyff\_extracted\vs22-fresh-2026-12-13\V15 - Stable Base\Resource`).
//!
//! Ours, not upstream's. It only reads and warns, it never refuses a start and never changes data: a different
//! Resource is the user's call. Ten key files are compared by size and SHA-256 with [`VS22_KEY_FILES`]; each of
//! them also differs between VS22 and retail VS19, so a VS19 folder shows as "not VS22".
//!
//! The switch lives in `<home>/ours.toml` (upstream's `flyff.toml` rejects unknown sections):
//!
//! ```toml
//! [base]
//! check = "vs22"   # default; "off" skips the check
//! ```
//!
//! Hook: one call of [`run_at_start`] in `flyff_server::runtime::start`, after the data load.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The tracing target of everything this crate logs.
pub const TARGET: &str = "ours::basecheck";

/// Our settings file in the server home.
pub const SETTINGS_FILE: &str = "ours.toml";

/// One key file of a base: its path inside `Resource/` (any letter case), size and SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyFile {
    /// Path inside `Resource/`, `/`-separated; matched case-insensitively per component.
    pub path: &'static str,
    /// Size in bytes.
    pub size: u64,
    /// SHA-256, lower-case hex.
    pub sha256: &'static str,
}

/// The VS22 base, extracted fresh from `VS22 V15 - Stable Base.rar` (2026-12-13). Regenerate with
/// `cargo run -p ours-basecheck -- <Resource>`.
pub const VS22_KEY_FILES: &[KeyFile] = &[
    KeyFile {
        path: "define.h",
        size: 9818,
        sha256: "c6a12def4525f2b8563afc7b7c595cf5ad557412b0902b366f249e95703794eb",
    },
    KeyFile {
        path: "defineItemkind.h",
        size: 9516,
        sha256: "fb0566161a3a60064b6e0a46f31ad94b2fc0b2f42eb0be360cf30a89f0120958",
    },
    KeyFile {
        path: "defineNeuz.h",
        size: 40107,
        sha256: "3e393b7b4ec4a60be7ddcd15a5f7816db0e888ca2e07881a4f63d7b860d7bde3",
    },
    KeyFile {
        path: "propItem.txt",
        size: 2280649,
        sha256: "3590289b9e95ef6803fbc58f1bf037503b1430f372f844916f4bf6accaae88fd",
    },
    KeyFile {
        path: "propMover.txt",
        size: 311574,
        sha256: "9a9cfc3f3583ecd662383d7ad57fb5bc6773af7d84365a3530ef69c21fc54840",
    },
    KeyFile {
        path: "propSkill.txt",
        size: 219916,
        sha256: "794cb08be5ed811ac56eac3621ccdcc4cf02e970604b53c65977ebf14d8722e8",
    },
    KeyFile {
        path: "propJob.inc",
        size: 3785,
        sha256: "27c5e1b462253f9a3d7838f183ab2ae77a46997649d911308c4aa2ca07c8d466",
    },
    KeyFile {
        path: "character.inc",
        size: 260800,
        sha256: "5e65590569a88f87fa17200844d27e1d73e75887becd1f92ea5e60f3c252600b",
    },
    KeyFile {
        path: "expTable.inc",
        size: 26248,
        sha256: "6914ef06bd777418e51b47c32ddfd7a2de1d960794a8ff4e189a97ce71b534b7",
    },
    KeyFile {
        path: "World/WdMadrigal/WdMadrigal.rgn",
        size: 238812,
        sha256: "7e7c96ce1818efe68d754cc378dff888edeffe4bafaaa5c5727be4c4cc61f7f6",
    },
];

/// What the check compares against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CheckMode {
    /// Compare with [`VS22_KEY_FILES`] (default).
    #[default]
    Vs22,
    /// No check.
    Off,
}

/// `[base]` of `ours.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct BaseSection {
    check: Option<String>,
}

/// `ours.toml`; other sections belong to other `ours-` crates and are ignored here.
#[derive(Debug, Default, Deserialize)]
struct SettingsFile {
    #[serde(default)]
    base: BaseSection,
}

/// The settings read from `<home>/ours.toml`, with a warning when something in it was not usable (the default
/// is used then).
pub fn read_mode(home: &Path) -> (CheckMode, Option<String>) {
    let path = home.join(SETTINGS_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (CheckMode::default(), None),
        Err(e) => {
            return (
                CheckMode::default(),
                Some(format!("{}: {e}; using check = \"vs22\"", path.display())),
            );
        }
    };
    let file: SettingsFile = match toml::from_str(&text) {
        Ok(f) => f,
        Err(e) => {
            return (
                CheckMode::default(),
                Some(format!("{}: {e}; using check = \"vs22\"", path.display())),
            );
        }
    };
    match file.base.check.as_deref() {
        None | Some("vs22") => (CheckMode::Vs22, None),
        Some("off") => (CheckMode::Off, None),
        Some(other) => (
            CheckMode::Vs22,
            Some(format!(
                "{}: [base] check = \"{other}\" is not \"vs22\" or \"off\"; using \"vs22\"",
                path.display()
            )),
        ),
    }
}

/// The outcome for one key file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileOutcome {
    /// Same size and hash.
    Match,
    /// Present, other content.
    Differs {
        /// Its size in bytes.
        size: u64,
    },
    /// Not found in `Resource/`.
    Missing,
    /// Found but not readable.
    Unreadable(String),
}

/// The result of [`check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// One row per key file, in table order.
    pub files: Vec<(&'static str, FileOutcome)>,
}

impl Report {
    /// Every key file matched.
    pub fn is_match(&self) -> bool {
        self.files.iter().all(|(_, o)| *o == FileOutcome::Match)
    }

    /// The rows that did not match.
    pub fn mismatches(&self) -> impl Iterator<Item = &(&'static str, FileOutcome)> {
        self.files.iter().filter(|(_, o)| *o != FileOutcome::Match)
    }
}

/// Finds `rel` (`/`-separated) under `root`, matching each component case-insensitively (the original data
/// mixes cases; Linux file systems do not forgive that).
pub fn find_ci(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = root.to_path_buf();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        let exact = cur.join(part);
        if exact.exists() {
            cur = exact;
            continue;
        }
        let found = fs::read_dir(&cur)
            .ok()?
            .filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part))?;
        cur = found.path();
    }
    Some(cur)
}

/// SHA-256 of a file, lower-case hex.
pub fn sha256_hex(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    let digest = Sha256::digest(&bytes);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Compares `resource` with `table`.
pub fn check(resource: &Path, table: &[KeyFile]) -> Report {
    let files = table
        .iter()
        .map(|k| {
            let outcome = match find_ci(resource, k.path) {
                None => FileOutcome::Missing,
                Some(p) => match fs::metadata(&p).and_then(|m| Ok((m.len(), sha256_hex(&p)?))) {
                    Err(e) => FileOutcome::Unreadable(e.to_string()),
                    Ok((size, hash)) if size == k.size && hash == k.sha256 => FileOutcome::Match,
                    Ok((size, _)) => FileOutcome::Differs { size },
                },
            };
            (k.path, outcome)
        })
        .collect();
    Report { files }
}

/// The start-up hook: reads the switch from `home`, checks `resource` and logs the result under [`TARGET`].
/// Never fails: the server starts either way.
pub fn run_at_start(home: &Path, resource: &Path) -> Option<Report> {
    let (mode, warning) = read_mode(home);
    if let Some(w) = warning {
        tracing::warn!(target: TARGET, "{w}");
    }
    if mode == CheckMode::Off {
        tracing::info!(target: TARGET, "base check off ({SETTINGS_FILE}: [base] check = \"off\")");
        return None;
    }
    let report = check(resource, VS22_KEY_FILES);
    log_report(&report, resource);
    Some(report)
}

/// Logs a report: one info line when it matches, else one warning per file and a summary.
pub fn log_report(report: &Report, resource: &Path) {
    if report.is_match() {
        tracing::info!(target: TARGET, files = report.files.len(), "base check: Resource is the VS22 base");
        return;
    }
    for (path, outcome) in report.mismatches() {
        match outcome {
            FileOutcome::Missing => {
                tracing::warn!(target: TARGET, file = path, "base check: key file missing")
            }
            FileOutcome::Differs { size } => {
                tracing::warn!(target: TARGET, file = path, size, "base check: key file differs from VS22")
            }
            FileOutcome::Unreadable(e) => {
                tracing::warn!(target: TARGET, file = path, error = %e, "base check: key file unreadable")
            }
            FileOutcome::Match => {}
        }
    }
    let n = report.mismatches().count();
    tracing::warn!(
        target: TARGET,
        resource = %resource.display(),
        "base check: Resource is NOT the VS22 base ({n} of {} key files differ); this line is built and tested on VS22. \
         Set [base] check = \"off\" in <home>/{SETTINGS_FILE} to silence this",
        report.files.len()
    );
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const TABLE: &[KeyFile] = &[
        // sha256("abc")
        KeyFile {
            path: "Prop/A.txt",
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        },
        // sha256("")
        KeyFile {
            path: "b.inc",
            size: 0,
            sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        },
    ];

    fn resource(a: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("prop")).unwrap();
        fs::write(dir.path().join("prop").join("a.TXT"), a).unwrap();
        fs::write(dir.path().join("B.inc"), b"").unwrap();
        dir
    }

    #[test]
    fn matching_files_any_case() {
        let dir = resource(b"abc");
        assert!(check(dir.path(), TABLE).is_match());
    }

    #[test]
    fn changed_file_is_named() {
        let dir = resource(b"abd!");
        let r = check(dir.path(), TABLE);
        assert!(!r.is_match());
        let bad: Vec<_> = r.mismatches().cloned().collect();
        assert_eq!(bad, vec![("Prop/A.txt", FileOutcome::Differs { size: 4 })]);
    }

    #[test]
    fn same_size_other_content_differs() {
        let dir = resource(b"abd");
        let bad: Vec<_> = check(dir.path(), TABLE).mismatches().cloned().collect();
        assert_eq!(bad, vec![("Prop/A.txt", FileOutcome::Differs { size: 3 })]);
    }

    #[test]
    fn missing_file() {
        let dir = resource(b"abc");
        fs::remove_file(dir.path().join("B.inc")).unwrap();
        let bad: Vec<_> = check(dir.path(), TABLE).mismatches().cloned().collect();
        assert_eq!(bad, vec![("b.inc", FileOutcome::Missing)]);
    }

    #[test]
    fn settings_default_when_absent() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(read_mode(home.path()), (CheckMode::Vs22, None));
    }

    #[test]
    fn settings_off_and_other_sections() {
        let home = tempfile::tempdir().unwrap();
        fs::write(
            home.path().join(SETTINGS_FILE),
            "[base]\ncheck = \"off\"\n\n[other]\nx = 1\n",
        )
        .unwrap();
        assert_eq!(read_mode(home.path()), (CheckMode::Off, None));
        assert_eq!(
            run_at_start(home.path(), Path::new("does-not-matter")),
            None
        );
    }

    #[test]
    fn settings_bad_value_warns_and_checks() {
        let home = tempfile::tempdir().unwrap();
        fs::write(
            home.path().join(SETTINGS_FILE),
            "[base]\ncheck = \"vs19\"\n",
        )
        .unwrap();
        let (mode, warning) = read_mode(home.path());
        assert_eq!(mode, CheckMode::Vs22);
        assert!(warning.unwrap().contains("vs19"));
    }

    #[test]
    fn settings_broken_toml_warns() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(SETTINGS_FILE), "[base\n").unwrap();
        let (mode, warning) = read_mode(home.path());
        assert_eq!(mode, CheckMode::Vs22);
        assert!(warning.is_some());
    }

    /// The real base: runs only with `FLYFF_RESOURCE` set (the VS22 Resource folder).
    #[test]
    fn real_vs22_resource_matches() {
        let Some(dir) = std::env::var_os("FLYFF_RESOURCE") else {
            return;
        };
        let report = check(Path::new(&dir), VS22_KEY_FILES);
        assert!(
            report.is_match(),
            "{:?}",
            report.mismatches().collect::<Vec<_>>()
        );
    }

    /// The retail VS19 folder must show as "not VS22": runs only with `OURS_VS19_RESOURCE` set.
    #[test]
    fn real_vs19_resource_is_not_vs22() {
        let Some(dir) = std::env::var_os("OURS_VS19_RESOURCE") else {
            return;
        };
        let report = check(Path::new(&dir), VS22_KEY_FILES);
        assert_eq!(report.mismatches().count(), VS22_KEY_FILES.len());
    }
}
