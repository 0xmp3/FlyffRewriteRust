"""Run the tests that need retail game data locally, and report the result to GitHub.

CI on GitHub has no game data (it never enters the repo), so the actor / sweep tests skip there.
This script runs them on the developer's PC against the commit that is checked out, and sets the
commit status "data-tests" on that commit, so the pull request shows a green or red tick.

Usage (from the repo root, both data paths set):
    python -I tools/ci/data_tests.py --test guilds --test lord
    python -I tools/ci/data_tests.py --package ours-agent
    python -I tools/ci/data_tests.py --dry-run --test guilds     # run, report nothing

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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--package", "-p", action="append", default=[],
                    help="cargo package (default: ours-actor)")
    ap.add_argument("--test", "-t", action="append", default=[],
                    help="integration test file name (repeatable); none = all of the package")
    ap.add_argument("--dry-run", action="store_true", help="run, but report nothing to GitHub")
    args = ap.parse_args()

    for var in ("FLYFF_RESOURCE_VS19", "FLYFF_RESOURCE"):
        if not os.environ.get(var):
            sys.exit(f"{var} is not set: the data tests need it")
    if os.environ.get("OURS_ALLOW_SKIP"):
        sys.exit("OURS_ALLOW_SKIP is set: data tests would skip and report a false green. Unset it.")

    if run(["git", "status", "--porcelain", "--untracked-files=no"]).stdout.strip():
        sys.exit("uncommitted changes: commit first, the status belongs to a commit")
    sha = run(["git", "rev-parse", "HEAD"]).stdout.strip()
    if not args.dry_run:
        on_remote = run(["git", "branch", "-r", "--contains", sha], check=False).stdout.strip()
        if not on_remote:
            sys.exit(f"{sha[:8]} is not pushed: push first, GitHub cannot show a status on it")

    packages = args.package or ["ours-actor"]
    cmd = ["cargo", "nextest", "run", "--cargo-profile", "fasttest"]
    for p in packages:
        cmd += ["-p", p]
    for t in args.test:
        cmd += ["--test", t]
    what = " ".join(f"-p {p}" for p in packages) + "".join(f" --test {t}" for t in args.test)

    if not args.dry_run:
        set_status(sha, "pending", f"running: {what}")
    print(f"commit {sha[:8]}: {' '.join(cmd)}", flush=True)
    start = time.time()
    code = subprocess.run(cmd).returncode
    secs = round(time.time() - start)

    state = "success" if code == 0 else "failure"
    desc = f"{'passed' if code == 0 else 'FAILED'} in {secs}s: {what}"
    if not args.dry_run:
        set_status(sha, state, desc)
    print(f"{state}: {desc}" + ("" if not args.dry_run else " (dry run, not reported)"))
    sys.exit(code)


if __name__ == "__main__":
    main()
