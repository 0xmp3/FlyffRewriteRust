"""Run the tests that need retail game data locally, and report the result to GitHub.

CI on GitHub has no game data (it never enters the repo), so the actor / sweep tests skip there.
This script runs them on the developer's PC against the commit that is checked out, and sets the
commit status "data-tests" on that commit, so the pull request shows a green or red tick.

Usage (from the repo root, both data paths set):
    python -I tools/ci/data_tests.py --test guilds --test lord
    python -I tools/ci/data_tests.py --package ours-agent
    python -I tools/ci/data_tests.py --dry-run --test guilds     # run, report nothing

`--test <file>` names a test FILE (`tests/guilds.rs` -> `guilds`). Since #34 each ours-* crate builds ONE
test binary (`tests/main.rs`, the files are its modules), so the file is a nextest filter, not cargo's
`--test`: `test(/^guilds::/)`. (No `binary(=x)` half for a crate with one binary per file: nextest refuses a
filter that names no binary. ours-testkit, the one crate left with a single file, runs whole with `-p`.)

Rules:
- The working tree must be clean: the status is attached to a commit, so it must be what ran.
- The commit must be pushed: GitHub can only show a status on a commit it has.
"""

import argparse
import os
import subprocess
import sys
import time

CONTEXT = "data-tests"
REPO = "0xmp3/FlyffRewriteRust"


def run(cmd, check=True, capture=True):
    return subprocess.run(cmd, check=check, text=True, capture_output=capture)


def set_status(sha, state, description):
    # GitHub caps the description at 140 characters.
    run([
        "gh", "api", "-X", "POST", f"repos/{REPO}/statuses/{sha}",
        "-f", f"state={state}",
        "-f", f"context={CONTEXT}",
        "-f", f"description={description[:140]}",
    ])


def test_filter(files):
    """The nextest filter for these test files: modules of the crate's one test binary (`guilds::...`, #34).
    A name that matches nothing fails the run (nextest: no tests to run), so a typo cannot pass green."""
    for f in files:
        if not f.isidentifier():
            sys.exit(f"--test {f!r}: a test file name (tests/<name>.rs), letters, digits and _ only")
    return " or ".join(f"test(/^{f}::/)" for f in files)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--package", "-p", action="append", default=[],
                    help="cargo package (default: ours-actor)")
    ap.add_argument("--test", "-t", action="append", default=[],
                    help="test file name, e.g. guilds for tests/guilds.rs (repeatable); none = all of the package")
    ap.add_argument("--dry-run", action="store_true", help="run, but report nothing to GitHub")
    args = ap.parse_args()

    for var in ("FLYFF_RESOURCE_VS19", "FLYFF_RESOURCE"):
        if not os.environ.get(var):
            sys.exit(f"{var} is not set: the data tests need it")
    if os.environ.get("OURS_ALLOW_SKIP"):
        sys.exit("OURS_ALLOW_SKIP is set: data tests would skip and report a false green. Unset it.")

    # Untracked files count too: cargo runs every tests/*.rs and the test server reads content/ from disk,
    # so a file that is not committed would take part in a run whose tick goes on a commit without it.
    # (Gitignored files are left out by --porcelain already.)
    dirty = run(["git", "status", "--porcelain"]).stdout.strip()
    if dirty:
        sys.exit("uncommitted or untracked files: commit (or remove) them first, the status belongs to a "
                 "commit:\n" + dirty)
    sha = run(["git", "rev-parse", "HEAD"]).stdout.strip()
    if not args.dry_run:
        on_remote = run(["git", "branch", "-r", "--contains", sha], check=False).stdout.strip()
        if not on_remote:
            sys.exit(f"{sha[:8]} is not pushed: push first, GitHub cannot show a status on it")

    packages = args.package or ["ours-actor"]
    cmd = ["cargo", "nextest", "run", "--cargo-profile", "fasttest"]
    for p in packages:
        cmd += ["-p", p]
    if args.test:
        cmd += ["-E", test_filter(args.test)]
        # ours-testkit keeps one binary per file (smoke.rs alone), so its tests carry no `<file>::` prefix: a
        # `-t` filter selects none of them, and the run still passes on the other packages (PR #37's review).
        if "ours-testkit" in packages:
            print("warning: -t filters by test file module (`<file>::`); ours-testkit's tests have none, so none "
                  "of them run here. Run it without -t.", file=sys.stderr, flush=True)
    what = " ".join(f"-p {p}" for p in packages) + "".join(f" --test {t}" for t in args.test)
    # A narrowed run says so in the status, so a reviewer sees what the tick covers (PR #1's review).
    scope = "SUBSET" if args.test else "ALL"

    if not args.dry_run:
        set_status(sha, "pending", f"running {scope}: {what}")
    print(f"commit {sha[:8]}: {' '.join(cmd)}", flush=True)
    start = time.time()
    code = None
    try:
        code = subprocess.run(cmd).returncode
    finally:
        # Never leave the status on "pending": a crash or Ctrl+C reports "error".
        if code is None and not args.dry_run:
            set_status(sha, "error", f"interrupted: {what}")
    secs = round(time.time() - start)

    state = "success" if code == 0 else "failure"
    desc = f"{'passed' if code == 0 else 'FAILED'} in {secs}s, {scope}: {what}"
    if not args.dry_run:
        set_status(sha, state, desc)
    print(f"{state}: {desc}" + ("" if not args.dry_run else " (dry run, not reported)"))
    sys.exit(code)


if __name__ == "__main__":
    main()
