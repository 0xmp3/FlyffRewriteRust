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
filter that names no binary. A test file that is a binary of its own, as in ours-testkit and flyff-rules, has no
`<file>::` in its tests' names: such a crate runs whole with `-p`, and `--test` refuses the name.)

A run is a success only when every named package and file had a test in it. The status says how many ran, and which packages
had unit tests only.

`--self-test` checks the filters without a build (CI).

Rules:
- The working tree must be clean: the status is attached to a commit, so it must be what ran.
- The commit must be pushed: GitHub can only show a status on a commit it has.
"""

import argparse
import importlib.util
import os
import re
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
CRATES = os.path.join(os.path.dirname(os.path.dirname(HERE)), "crates")


def fast():
    """tools/test/fast.py, which owns the one build of both paths (`python -I` does not find it by itself)."""
    path = os.path.join(os.path.dirname(HERE), "test", "fast.py")
    spec = importlib.util.spec_from_file_location("fast", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


FAST = fast()
BUILD = FAST.BUILD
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


def modules(package, crates=CRATES):
    """The test files of a crate that `-t` can name: the modules of its one test binary, tests/main.rs (#34)."""
    try:
        with open(os.path.join(crates, package, "tests", "main.rs"), encoding="utf-8") as f:
            return set(re.findall(r"^mod (\w+);", f.read(), re.MULTILINE)) - {"common"}
    except OSError:
        return set()


def unit_modules(package, crates=CRATES):
    """The modules of a crate's own code: `-t` reaches the unit tests in them too (`brain::...` in ours-bots/src/brain/)."""
    out = set()
    for root in ("lib.rs", "main.rs"):
        try:
            with open(os.path.join(crates, package, "src", root), encoding="utf-8") as f:
                out |= set(re.findall(r"^(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))? )?mod (\w+)", f.read(), re.MULTILINE))
        except OSError:
            continue
    return out


def wrong_files(packages, files, crates=CRATES):
    """Why this choice of test files is refused, or None. A name counts only as a module of a named package's tests/main.rs, whose
    tests are called `<name>::...`. The filter alone would not notice another one: the unit tests in ours-bots/src/brain/ are called
    `brain::...` too (the review of PR #203), and a file that is a test binary of its own has no `<file>::` at all (PR #204)."""
    for f in files:
        if any(f in modules(p, crates) for p in packages):
            continue
        alone = [p for p in packages if f != "main" and os.path.isfile(os.path.join(crates, p, "tests", f + ".rs"))]
        if alone:
            return f"--test {f}: tests/{f}.rs is not a module of a tests/main.rs; run -p {alone[0]} without --test {f}"
        owners = [p for p in sorted(os.listdir(crates)) if f in modules(p, crates)]
        use = f"use -p {' or -p '.join(owners)}" if owners else "no crate has it"
        return f"--test {f}: {', '.join(packages)} has no such test file; {use}"
    # a package that none of the names can reach would only be noticed after the run
    for p in packages:
        if files and os.path.isdir(os.path.join(crates, p)) and not set(files) & (modules(p, crates) | unit_modules(p, crates)):
            return f"--package {p}: it has no test of --test {' '.join(files)}; leave it out, or run it on its own"
    return None


def beside_the_units(binary):
    """Is it a binary of a tests/ folder? nextest calls them `<package>::<name>`, the unit tests' `<package>` or
    `<package>::bin/<name>`."""
    return "::" in binary and "::bin/" not in binary


def what_ran(packages, files, tests):
    """(how many tests the choice takes, the named packages and files of which it takes none, the packages with unit tests only), from
    `tests`, {(binary, test)} without the ignored ones. A status must not name what did not run."""
    chosen = {
        (b, t) for b, t in tests
        if b.split("::", 1)[0] in packages and (not files or t.split("::", 1)[0] in files and "::" in t)
    }
    of = {p: {b for b, _ in chosen if b.split("::", 1)[0] == p} for p in packages}
    server = {t.split("::", 1)[0] for b, t in chosen if beside_the_units(b)}
    nothing = [f"-p {p}" for p in packages if not of[p]] + [f"-t {f}" for f in files if f not in server]
    units = [p for p in packages if of[p] and not any(beside_the_units(b) for b in of[p])]
    return len(chosen), nothing, units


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
    for f in ("no_such_file", "common", "main"):
        assert wrong_files(["ours-actor"], [f]).endswith("no crate has it"), f
    # a test binary of its own, also beside a file that is fine
    for packages, files in [(["ours-testbot", "flyff-rules"], ["weather", "ours_formulas"]), (["ours-testkit"], ["smoke"])]:
        why = wrong_files(packages, files)
        assert why and why.endswith(f"run -p {packages[-1]} without --test {files[-1]}"), why
    # a package that no name reaches, refused before the run
    why = wrong_files(["ours-actor", "ours-testkit"], ["guilds"])
    assert why and why.startswith("--package ours-testkit"), why
    assert wrong_files(["ours-actor", "ours-bots-tests"], ["guilds", "jobs"]) is None
    assert wrong_files(["ours-actor", "ours-bots-tests"], ["guilds"]).startswith("--package ours-bots-tests")
    assert "brain" in unit_modules("ours-bots")
    # what ran
    tests = {("a", "brain::unit"), ("a-tests::all", "brain::x"), ("a-tests::all", "jobs::y"), ("b::bin/b", "z"), ("c::own", "one")}
    for packages, files, want in [
        (["a-tests"], [], (2, [], [])),
        (["a-tests"], ["brain"], (1, [], [])),
        (["a", "a-tests"], ["brain"], (2, [], ["a"])),
        (["a"], [], (1, [], ["a"])),
        (["a"], ["brain"], (1, ["-t brain"], ["a"])),
        (["b"], [], (1, [], ["b"])),
        (["c"], [], (1, [], [])),
        (["a-tests", "c"], ["brain"], (1, ["-p c"], [])),
        (["a-tests", "d"], [], (2, ["-p d"], [])),
        # every test of it is ignored
        (["a-tests"], ["brain", "by_hand"], (1, ["-t by_hand"], [])),
    ]:
        assert what_ran(packages, files, tests) == want, (packages, files, what_ran(packages, files, tests))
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

    ran = ""
    if code == 0:
        try:
            count, nothing, units = what_ran(packages, args.test, FAST.listing())
        except BaseException as e:  # whatever it is, Ctrl+C too: the status must not stay on "pending"
            count, nothing, units = 0, [f"the choice (no list of the tests: {type(e).__name__})"], []
        if nothing:
            code, ran = 1, f"no test ran of {' '.join(nothing)}, "
        else:
            ran = f"{count} tests{f' (unit tests only: {chr(32).join(units)})' if units else ''}, "

    state = "success" if code == 0 else "failure"
    desc = f"{'passed' if code == 0 else 'FAILED'} in {secs}s, {ran}{scope}: {what}"
    if not args.dry_run:
        set_status(sha, state, desc)
    print(f"{state}: {desc}" + ("" if not args.dry_run else " (dry run, not reported)"))
    sys.exit(code)


if __name__ == "__main__":
    main()
