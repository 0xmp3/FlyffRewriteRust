"""Run the tests that need retail game data locally, and report the result to GitHub.

CI on GitHub has no game data (it never enters the repo), so the actor / sweep tests skip there.
This script runs them on the developer's PC against the commit that is checked out, and sets the
commit status "data-tests" on that commit, so the pull request shows a green or red tick.

Usage (from the repo root, both data paths set):
    python -I tools/ci/data_tests.py --test guilds --test lord
    python -I tools/ci/data_tests.py --package ours-agent
    python -I tools/ci/data_tests.py --dry-run --test guilds     # run, report nothing

It builds what the fast path builds (tools/test/fast.py: the whole workspace, #200), so that a change is not built a second time
with other features, and picks the tests by a filter: `--package <p>` is `package(=p)`.

`--test <file>` names a test FILE (`tests/guilds.rs` -> `guilds`). Since #34 each ours-* crate builds ONE
test binary (`tests/main.rs`, the files are its modules), so the file is a nextest filter, not cargo's
`--test`: `test(/^guilds::/)`. (No `binary(=x)` half for a crate with one binary per file: nextest refuses a
filter that names no binary. ours-testkit, the one crate left with a single file, runs whole with `-p`.)

`--self-test` checks the filters without a build (CI).

Rules:
- The working tree must be clean: the status is attached to a commit, so it must be what ran.
- The commit must be pushed: GitHub can only show a status on a commit it has.
"""

import argparse
import importlib.util
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def fast():
    """tools/test/fast.py, which owns the one build of both paths (`python -I` does not find it by itself)."""
    path = os.path.join(os.path.dirname(HERE), "test", "fast.py")
    spec = importlib.util.spec_from_file_location("fast", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


BUILD = fast().BUILD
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


def wrong_files(packages, files, crates=os.path.join(os.path.dirname(os.path.dirname(HERE)), "crates")):
    """Why this choice of test files is refused, or None: a name that none of `packages` has as tests/<name>.rs. The filter alone
    would not notice: the unit tests in ours-bots/src/brain/ are called `brain::...` too, so `-p ours-bots -t brain` would report
    a success without a single test on a server (the review of PR #203)."""
    def has(package, name):
        return os.path.isfile(os.path.join(crates, package, "tests", name + ".rs"))

    for f in files:
        if any(has(p, f) for p in packages):
            continue
        owners = [p for p in sorted(os.listdir(crates)) if has(p, f)]
        where = " or ".join(f"-p {p}" for p in owners)
        return (f"--test {f}: no tests/{f}.rs in {', '.join(packages)}" + (f"; use {where}" if owners else ", nor in any other crate"))
    return None


def command(packages, files):
    """The nextest command: all of `packages`, or only their test files `files`. nextest refuses a package that does not exist,
    as `cargo -p` does."""
    for p in packages:
        if not p.replace("-", "_").isidentifier():
            sys.exit(f"--package {p!r}: a cargo package name")
    chosen = " or ".join(f"package(={p})" for p in packages)
    if files:
        chosen = f"({chosen}) and ({test_filter(files)})"
    return ["cargo", "nextest", "run", *BUILD, "-E", chosen]


def self_test():
    head = ["cargo", "nextest", "run", "--workspace", "--cargo-profile", "fasttest", "-E"]
    for packages, files, want in [
        (["ours-actor"], [], "package(=ours-actor)"),
        (["ours-bots"], ["brain"], "(package(=ours-bots)) and (test(/^brain::/))"),
        (["ours-actor", "ours-bots"], ["a", "b"],
         "(package(=ours-actor) or package(=ours-bots)) and (test(/^a::/) or test(/^b::/))"),
    ]:
        assert command(packages, files) == [*head, want], command(packages, files)
    for packages, files in [(["ours-bots)"], []), (["ours-bots"], ["brain::x"]), (["ours-bots"], [""])]:
        try:
            command(packages, files)
        except SystemExit:
            continue
        raise AssertionError(f"accepted: {packages} {files}")
    # against the crates as they are
    assert wrong_files(["ours-bots-tests"], ["brain", "host"]) is None
    assert wrong_files(["ours-bots", "ours-bots-tests"], ["brain"]) is None
    assert wrong_files(["ours-actor"], []) is None
    for f in ("brain", "body", "host", "roster"):
        why = wrong_files(["ours-bots"], [f])
        assert why and why.endswith("use -p ours-bots-tests"), why
    assert "nor in any other crate" in wrong_files(["ours-actor"], ["no_such_file"])
    print("data_tests self-test: ok")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--package", "-p", action="append", default=[],
                    help="cargo package (default: ours-actor)")
    ap.add_argument("--test", "-t", action="append", default=[],
                    help="test file name, e.g. guilds for tests/guilds.rs (repeatable); none = all of the package")
    ap.add_argument("--dry-run", action="store_true", help="run, but report nothing to GitHub")
    ap.add_argument("--self-test", action="store_true", help="check the filters, run nothing (CI)")
    args = ap.parse_args()
    if args.self_test:
        return self_test()

    packages = args.package or ["ours-actor"]
    wrong = wrong_files(packages, args.test)
    if wrong:
        sys.exit(wrong)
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

    cmd = command(packages, args.test)
    if args.test:
        # ours-testkit keeps one binary per file (smoke.rs alone), so its tests carry no `<file>::` prefix: a
        # `-t` filter selects none of them, and the run still passes on the other packages (PR #37's review).
        if "ours-testkit" in packages:
            print("warning: -t filters by test file module (`<file>::`); ours-testkit's tests have none, so none "
                  "of them run here. Run it without -t.", file=sys.stderr, flush=True)
    what = " ".join(f"-p {p}" for p in packages) + "".join(f" -t {t}" for t in args.test)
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
