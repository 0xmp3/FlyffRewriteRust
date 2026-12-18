//! ours: the repo's git hooks (`tools/hooks`, issue #7).
//!
//! Git never runs hooks from a repository by itself, so a fresh clone has the pre-commit hook off
//! until `core.hooksPath` points at `tools/hooks`. `tools install` sets it when it is unset and
//! never overwrites another value; `doctor` reports the state. Worktrees share the clone's
//! `.git/config`, so a worktree of a configured clone already has it.

// CLI output is this module's job.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use crate::proc::{Ctx, Run};
use anyhow::{Result, bail};
use std::path::Path;

/// The value `core.hooksPath` gets: relative to the work tree, so it holds in every worktree.
pub const HOOKS_DIR: &str = "tools/hooks";

/// The command that switches the hooks on by hand.
pub const SET_COMMAND: &str = "git config core.hooksPath tools/hooks";

/// Where `core.hooksPath` points.
#[derive(Debug, PartialEq, Eq)]
pub enum HooksPath {
    /// Not set (or set to an empty value): git uses `.git/hooks`, our hook is off.
    Unset,
    /// Points at the repo's `tools/hooks` (relative, or the absolute path of this checkout's).
    Ours,
    /// Points somewhere else: someone's own choice, never overwritten.
    Elsewhere(String),
}

/// Classifies the value of `git config --get core.hooksPath` (`None` when unset). `root` is the
/// work tree, for an absolute value that names this checkout's `tools/hooks`.
pub fn classify(value: Option<&str>, root: &Path) -> HooksPath {
    let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return HooksPath::Unset;
    };
    let norm = raw.replace('\\', "/");
    let rel = norm
        .strip_prefix("./")
        .unwrap_or(&norm)
        .trim_end_matches('/');
    if rel == HOOKS_DIR {
        return HooksPath::Ours;
    }
    let path = Path::new(raw);
    if path.is_absolute() && path == root.join(HOOKS_DIR) {
        return HooksPath::Ours;
    }
    HooksPath::Elsewhere(raw.to_owned())
}

/// Reads `core.hooksPath` (`None` when unset; `git config --get` exits 1 then).
fn read(ctx: &Ctx) -> Result<Option<String>> {
    let (ok, stdout, stderr) = Run::new(ctx, "git")
        .args(["config", "--get", "core.hooksPath"])
        .capture()?;
    if ok {
        return Ok(Some(stdout.trim().to_owned()));
    }
    if stderr.trim().is_empty() {
        Ok(None)
    } else {
        bail!("git config --get core.hooksPath: {}", stderr.trim())
    }
}

/// The current state.
pub fn state(ctx: &Ctx) -> Result<HooksPath> {
    Ok(classify(read(ctx)?.as_deref(), &ctx.root))
}

/// `tools install`: switches the hooks on when `core.hooksPath` is unset; leaves any other value
/// with a warning.
pub fn install(ctx: &Ctx) -> Result<()> {
    match state(ctx)? {
        HooksPath::Ours => println!("git hooks: on (core.hooksPath = {HOOKS_DIR})"),
        HooksPath::Unset => {
            Run::new(ctx, "git")
                .args(["config", "core.hooksPath", HOOKS_DIR])
                .run()?;
            println!(
                "git hooks: switched on (core.hooksPath = {HOOKS_DIR}, tools/hooks/README.md)"
            );
        }
        HooksPath::Elsewhere(other) => println!(
            "WARNING git hooks: core.hooksPath is `{other}`, not {HOOKS_DIR}; left as it is, so the \
             repo's pre-commit hook does not run. To use it: {SET_COMMAND}"
        ),
    }
    Ok(())
}

/// `doctor`: one line on the hooks' state (informational, never fails the doctor).
pub fn report(ctx: &Ctx) {
    match state(ctx) {
        Ok(HooksPath::Ours) => println!("git hooks        on (core.hooksPath = {HOOKS_DIR})"),
        Ok(HooksPath::Unset) => println!(
            "git hooks        OFF: core.hooksPath unset (fix: cargo xtask tools install, or {SET_COMMAND})"
        ),
        Ok(HooksPath::Elsewhere(other)) => println!(
            "git hooks        points elsewhere: core.hooksPath = {other} (the repo's: {SET_COMMAND})"
        ),
        Err(e) => println!("git hooks        unknown: {e:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn root() -> PathBuf {
        std::env::temp_dir().join("checkout")
    }

    #[test]
    fn unset_or_empty_is_unset() {
        assert_eq!(classify(None, &root()), HooksPath::Unset);
        assert_eq!(classify(Some(""), &root()), HooksPath::Unset);
        assert_eq!(classify(Some("  \n"), &root()), HooksPath::Unset);
    }

    #[test]
    fn relative_spellings_of_ours() {
        for v in [
            "tools/hooks",
            "tools/hooks/",
            "./tools/hooks",
            "tools\\hooks",
            "tools/hooks\n",
        ] {
            assert_eq!(classify(Some(v), &root()), HooksPath::Ours, "{v:?}");
        }
    }

    #[test]
    fn absolute_path_of_this_checkout_is_ours() {
        let abs = root().join("tools").join("hooks");
        let v = abs.to_string_lossy();
        assert_eq!(classify(Some(&v), &root()), HooksPath::Ours);
    }

    #[test]
    fn anything_else_is_elsewhere() {
        for v in [
            ".githooks",
            "tools/hooks-old",
            "../other/tools/hooks",
            "hooks",
        ] {
            assert_eq!(
                classify(Some(v), &root()),
                HooksPath::Elsewhere(v.to_owned()),
                "{v:?}"
            );
        }
        let other = std::env::temp_dir()
            .join("elsewhere")
            .join("tools")
            .join("hooks");
        let v = other.to_string_lossy();
        assert_eq!(
            classify(Some(&v), &root()),
            HooksPath::Elsewhere(v.clone().into_owned())
        );
    }
}
