"""The fast tests: "what did this change break?", after every change (issue #200).

    python -I tools/test/fast.py                 every unit test, and the server tests under 5 s
    python -I tools/test/fast.py --unit          only the tests that need no server and no game data
    python -I tools/test/fast.py --threads 8     more tests at once (default 4: right for several agents on one PC)

It does not look for new bugs: that is the slow path, the data tests (tools/ci/data_tests.py) and the break sets
(tools/breaks/) of the files a change touches, once before the review. README.md here has both.

It always builds the same packages, the whole workspace: naming others changes cargo's features, and everything above
the changed crate is built again. Which tests run is chosen by a filter only.

A test is fast unless `slow-tests.txt` names it, so a new test needs no entry. A name in the list that no test has any more is
an error, and so is a fast test that takes over 20 s. To make the list again, after two or more runs of ALL tests with a report (keep
the first one: every run writes the same file):

    cargo nextest run --workspace --cargo-profile fasttest --profile ci
    python -I tools/test/fast.py --rebuild-list first.xml target/nextest/ci/junit.xml

The shortest time of each test counts. One run alone says too little: on 2026-12-24 a second one, with others working on the PC,
would have called 54 more tests slow.

Exit code: 0 all green; 1 a test is red, or nothing could run; 2 wrong use or environment; 3 all green, but the list is
out of date (a stale name, or a fast test that is slow).
"""

import argparse
import contextlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
SLOW_LIST = os.path.join(HERE, "slow-tests.txt")
PROFILE = "ours-fast"
# The one build of the fast path. Never narrow it: see the module text.
BUILD = ["--workspace", "--cargo-profile", "fasttest"]
SLOW_FROM_S = 5.0  # a test that takes this long in the full run is slow
TOO_SLOW_S = 20.0  # a fast test must stay under this
HANGS_S = 120  # nextest ends a test that takes this long, red: a hang must not block whoever waits for the run
THREADS = 4
DATA_VARS = ("FLYFF_RESOURCE_VS19", "FLYFF_RESOURCE")

# Unit tests: inside the crates, and the formula tests of flyff-rules (tests/ours_formulas.rs).
UNIT = "kind(lib) + kind(bin) + kind(proc-macro) + package(=flyff-rules)"
# Unit tests that read the Resource folders all the same.
UNIT_WITH_DATA = "package(=ours-basecheck) & test(/::real_vs/)"

LIST_HEAD = """\
# The slow tests: `tools/test/fast.py` leaves them out, the slow path runs them (README.md).
# Every test that never took less than {limit:g} s in runs of all tests with 12 at once: binary, test, its shortest time in seconds.
# Made by `python -I tools/test/fast.py --rebuild-list <reports>`; a line added by hand needs no seconds.
"""


def die(text, code=2):
    print(f"fast.py: {text}", file=sys.stderr, flush=True)
    sys.exit(code)


def no_window():
    """No console window for the children when this script itself has none (an agent's background run)."""
    return {"creationflags": subprocess.CREATE_NO_WINDOW} if os.name == "nt" else {}


# ---- the list ----


def parse_list(text):
    """{(binary, test)} of the list's text."""
    out = set()
    for n, line in enumerate(text.splitlines(), 1):
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        parts = line.split()
        if len(parts) not in (2, 3):
            raise ValueError(f"line {n}: `<binary> <test> [seconds]`, not {line!r}")
        if tuple(parts[:2]) in out:
            raise ValueError(f"line {n}: {parts[1]} is there twice")
        out.add(tuple(parts[:2]))
    return out


def format_list(times):
    """The list's text from {(binary, test): seconds}: only the slow ones, the slowest first."""
    slow = sorted(((s, k) for k, s in times.items() if s >= SLOW_FROM_S), key=lambda x: (-x[0], x[1]))
    return LIST_HEAD.format(limit=SLOW_FROM_S) + "".join(f"{b} {t} {s:.0f}\n" for s, (b, t) in slow)


def read_slow():
    try:
        with open(SLOW_LIST, encoding="utf-8") as f:
            return parse_list(f.read())
    except (OSError, ValueError) as e:
        die(f"{os.path.basename(SLOW_LIST)}: {e}")


def tests_of(listing):
    """{(binary, test)} of `cargo nextest list --message-format json`, without the ignored ones."""
    return {
        (binary, name)
        for binary, suite in listing["rust-suites"].items()
        for name, case in suite["testcases"].items()
        if not case["ignored"]
    }


def read_report(path):
    """[(binary, test, seconds, red)] of a JUnit report of nextest."""
    out = []
    for suite in ET.parse(path).getroot().iter("testsuite"):
        for case in suite.iter("testcase"):
            red = case.find("failure") is not None or case.find("error") is not None
            out.append((suite.get("name"), case.get("name"), float(case.get("time", 0)), red))
    return out


def skipped_in(path):
    """The tests of a report that only skipped: they pass in milliseconds, and as the shortest time counts, one such report (CI's, or
    any run with OURS_ALLOW_SKIP) would make every slow test a fast one. The line is ours_testkit::skip_or_fail's, as in
    tools/ci/test_counts.py; the `ci` profile keeps it."""
    line = re.compile(r"^skipped: .+ is not set \(", re.MULTILINE)
    return [c.get("name") for c in ET.parse(path).getroot().iter("testcase") if line.search("".join(c.itertext()))]


# ---- the filter ----


def quote(name):
    """A name for nextest's `=` matcher: its special characters escaped."""
    return re.sub(r"([\\/()\[\],])", r"\\\1", name)


def filter_of(slow, unit):
    """What the run takes, as a nextest filter. (It goes into a config file: with the whole list it could get too long for
    a command line.)"""
    by_binary = {}
    for binary, test in sorted(slow):
        by_binary.setdefault(binary, []).append(f"test(={quote(test)})")
    left_out = [f"(binary_id(={quote(b)}) & ({' + '.join(t)}))" for b, t in by_binary.items()]
    if unit:
        left_out.append(f"({UNIT_WITH_DATA})")
    take = f"({UNIT})" if unit else "all()"
    return take if not left_out else f"{take} - ({' + '.join(left_out)})"


def config_of(repo_config, expr):
    """The repo's nextest settings plus the profile of this run."""
    if "'''" in expr:
        raise ValueError("a test name with ''' in it")
    return (
        repo_config
        + f"\n[profile.{PROFILE}]\nfail-fast = false\ndefault-filter = '''{expr}'''\n"
        + f'slow-timeout = {{ period = "{HANGS_S // 4}s", terminate-after = 4 }}\n'
        + f"\n[profile.{PROFILE}.junit]\npath = \"junit.xml\"\n"
    )


# ---- the ending ----


def file_of(binary, test):
    """Where a test is, as in tools/ci/test_counts.py: the binary and the test's first module."""
    return f"{binary} {test.split('::', 1)[0]}" if "::" in test else binary


def alone(binary, test):
    """The command that runs one test, in PowerShell and in a Unix shell alike, with the same build."""
    return f"cargo nextest run {' '.join(BUILD)} --no-capture -E 'binary_id(={quote(binary)}) & test(={quote(test)})'"


def is_unit(binary):
    """The binaries of `UNIT`, by nextest's names: `<package>`, `<package>::bin/<name>`, and those of flyff-rules."""
    return "::" not in binary or "::bin/" in binary or binary.startswith("flyff-rules::")


def untouched(results, left_out):
    """The test files of which nothing ran because all their tests are slow, on one line: `<binary>: <file> <file> ...`."""
    ran = {file_of(b, t) for b, t, _, _ in results}
    by_binary = {}
    for b, t in left_out:
        if file_of(b, t) not in ran:
            by_binary.setdefault(b, set()).add(t.split("::", 1)[0] if "::" in t else "(all)")
    return "; ".join(f"{b}: {' '.join(sorted(files))}" for b, files in sorted(by_binary.items()))


def ending(results, seconds, stale, left_out=(), unit=False):
    """(the lines to print at the end, the exit code). `left_out`: the slow tests that exist and did not run."""
    if unit:
        left_out = [(b, t) for b, t in left_out if is_unit(b)]
    red = [(b, t) for b, t, _, bad in results if bad]
    # nextest ended these: whatever hangs is a bug, and a place in the list would only hide it
    hung = sorted((b, t) for b, t, s, bad in results if bad and s >= HANGS_S)
    slow = sorted(((s, b, t) for b, t, s, _ in results if s > TOO_SLOW_S and (b, t) not in hung), reverse=True)
    lines = []
    files = {}
    for b, t in red:
        files.setdefault(file_of(b, t), []).append((b, t))
    for name, tests in sorted(files.items()):
        lines.append(f"  RED in {name}: " + ", ".join(t.split("::", 1)[-1] for _, t in tests))
    if red:
        lines += ["one of them alone, with its output:", "  " + alone(*red[0])]
    if hung:
        lines.append(f"ended after {HANGS_S} s, find out why it hangs (not a case for the slow list):")
        lines += [f"  {b} {t}" for b, t in hung]
    if slow:
        lines.append(f"over {TOO_SLOW_S:.0f} s, too slow for the fast path:")
        lines += [f"  {b} {t} {s:.0f}" for s, b, t in slow]
        lines.append("add these lines to tools/test/slow-tests.txt (first run them alone if the PC was very busy)")
    if stale:
        lines.append("no such test any more, take it out of tools/test/slow-tests.txt or correct its name:")
        lines += [f"  {b} {t}" for b, t in sorted(stale)]
    nothing_of = untouched(results, left_out)
    if nothing_of:
        lines.append(f"no test ran of {nothing_of}")
    # the last line stands for the run: it also says what it does not cover
    what = "unit tests" if unit else "tests"
    lines.append(
        f"{len(results)} {what} in {seconds:.0f} s: "
        + (f"{len(red)} RED" if red else "all green")
        + (f"; {len(left_out)} slow ones left out" if left_out else "")
        + ("; no server tests" if unit else "")
    )
    return lines, 1 if red else 3 if slow or stale else 0


def check_env(env, unit):
    """What is wrong with the environment, or None."""
    if env.get("OURS_ALLOW_SKIP"):
        return "OURS_ALLOW_SKIP is set: tests without their data would skip and count as green. Unset it."
    missing = [v for v in DATA_VARS if not env.get(v)]
    if missing and not unit:
        return f"{' and '.join(missing)} not set: the server tests need the game data (--unit runs without it)"
    return None


# ---- running ----


def listing():
    """Builds everything, and nextest's list of the tests. The build's own output is shown."""
    cmd = ["cargo", "nextest", "list", *BUILD, "--message-format", "json"]
    p = subprocess.Popen(cmd, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, **no_window())
    # the build speaks on stderr, line by line; the list comes on stdout and is read by a thread of its own
    got = []
    reader = threading.Thread(target=lambda: got.append(p.stdout.read()))
    reader.start()
    for line in p.stderr:
        print(line.decode("utf-8", "replace").rstrip(), flush=True)
    reader.join()
    if p.wait() != 0:
        die("the build failed", 1)
    return tests_of(json.loads(got[0]))


def run(args):
    wrong = check_env(os.environ, args.unit)
    if wrong:
        die(wrong)
    slow = read_slow()
    start = time.time()
    tests = listing()
    stale = slow - tests
    built = time.time() - start

    with open(os.path.join(ROOT, ".config", "nextest.toml"), encoding="utf-8") as f:
        config = config_of(f.read(), filter_of(slow - stale, args.unit))
    report = os.path.join(ROOT, "target", "nextest", PROFILE, "junit.xml")
    if os.path.exists(report):
        os.remove(report)  # never read an older run's
    with tempfile.TemporaryDirectory(prefix="ours-fast-") as tmp:
        path = os.path.join(tmp, "nextest.toml")
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(config)
        cmd = ["cargo", "nextest", "run", *BUILD, "--config-file", path, "--profile", PROFILE]
        cmd += ["--test-threads", str(args.threads), "--status-level", "fail", "--final-status-level", "none"]
        print(f"built in {built:.0f} s; running, {args.threads} at once", flush=True)
        start = time.time()
        # through a pipe: a child without a window has no console to write to
        p = subprocess.Popen(cmd, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, **no_window())
        for line in p.stdout:
            print(line.decode("utf-8", "replace").rstrip(), flush=True)
        code = p.wait()
    seconds = time.time() - start
    if not os.path.exists(report):
        die(f"no test ran (nextest ended with {code})", 1)
    lines, end = ending(read_report(report), seconds, stale, slow & tests, args.unit)
    print("\n" + "\n".join(lines), flush=True)
    if code != 0 and end != 1:
        die(f"nextest ended with {code}, yet no test is red in its report", 1)
    return end


def shortest(reports):
    """{(binary, test): seconds}: the shortest time of each test in the reports, `read_report`'s lists. A test needs to be in one of
    them only (it may be newer than the others)."""
    times = {}
    for results in reports:
        for b, t, s, _ in results:
            times[b, t] = min(s, times.get((b, t), s))
    return times


def rebuild(paths):
    reports = []
    for path in paths:
        try:
            reports.append(read_report(path))
            skipped = skipped_in(path)
        except (OSError, ET.ParseError) as e:
            die(f"{path}: {e}")
        if skipped:
            die(f"{path}: {len(skipped)} tests skipped for want of game data, their times say nothing: {', '.join(skipped[:5])}")
        red = [t for _, t, _, bad in reports[-1] if bad]
        if red:
            die(f"{path}: {len(red)} tests are red, their times say nothing: {', '.join(red[:5])}")
    times = shortest(reports)
    # a report of a part would silently make every other slow test a fast one
    tests = listing()
    missing = tests - set(times)
    if missing:
        some = ", ".join(t for _, t in sorted(missing)[:5])
        die(f"not a run of all tests: {len(missing)} are in no report ({some}, ...)")
    times = {k: s for k, s in times.items() if k in tests}  # an older report may name tests that are gone
    with open(SLOW_LIST, "w", encoding="utf-8", newline="\n") as f:
        f.write(format_list(times))
    print(f"{SLOW_LIST}: {len(read_slow())} of {len(times)} tests are slow")
    return 0


# ---- the self-test ----


def names_without_a_function(slow):
    """The list's tests that no source file has, found without a build: the last part of the name must stand in a file of the
    crate. (A build finds the rest: a test that moved to another file.)"""
    texts, out = {}, []
    for binary, test in sorted(slow):
        crate = binary.split("::", 1)[0]
        if crate not in texts:
            text = ""
            for folder, _, files in os.walk(os.path.join(ROOT, "crates", crate)):
                for name in files:
                    if name.endswith(".rs"):
                        with open(os.path.join(folder, name), encoding="utf-8") as f:
                            text += f.read()
            texts[crate] = set(re.findall(r"\w+", text))
        if test.rsplit("::", 1)[-1] not in texts[crate]:
            out.append(f"{binary} {test}")
    return out


def self_test():
    a, b, c = ("x::all", "f::one"), ("x::all", "f::two"), ("y", "tests::three")
    # the list, there and back
    text = format_list({a: 5.0, b: 4.99, c: 61.6})
    assert text.splitlines()[-2:] == ["y tests::three 62", "x::all f::one 5"], text
    assert parse_list(text) == {a, c}
    assert parse_list("# a\n\nx::all f::one  # why\n") == {a}
    for bad in ("x::all", "x::all f::one 5 6", "x::all f::one 5\nx::all f::one"):
        try:
            parse_list(bad)
        except ValueError:
            continue
        raise AssertionError(f"accepted: {bad!r}")
    # the filter
    assert filter_of(set(), False) == "all()"
    want = "all() - ((binary_id(=x::all) & (test(=f::one) + test(=f::two))) + (binary_id(=y) & (test(=tests::three))))"
    assert filter_of({a, b, c}, False) == want, filter_of({a, b, c}, False)
    unit = filter_of({a}, True)
    assert unit.startswith(f"({UNIT}) - (") and UNIT_WITH_DATA in unit and "test(=f::one)" in unit
    assert quote("a(b)/c") == r"a\(b\)\/c"
    config = config_of("[profile.default]\n", want)
    assert config.startswith("[profile.default]\n") and f"default-filter = '''{want}'''" in config
    assert 'slow-timeout = { period = "30s", terminate-after = 4 }' in config, config
    # nextest's list
    case = {"ignored": False}
    suites = {"x::all": {"testcases": {"f::one": case, "f::by_hand": {"ignored": True}}}}
    assert tests_of({"rust-suites": suites}) == {a}
    # a report
    with tempfile.TemporaryDirectory() as tmp:
        path = os.path.join(tmp, "junit.xml")
        with open(path, "w", encoding="utf-8") as f:
            f.write(
                '<testsuites><testsuite name="x::all"><testcase name="f::one" time="1.5"/>'
                '<testcase name="f::two" time="21"><failure/></testcase></testsuite></testsuites>'
            )
        results = read_report(path)
        assert skipped_in(path) == []
        with open(path, "w", encoding="utf-8") as f:
            f.write(
                '<testsuites><testsuite name="x::all"><testcase name="f::one" time="0.1"><system-err>noise\n'
                "skipped: FLYFF_RESOURCE_VS19 is not set (OURS_ALLOW_SKIP allows the skip)\n</system-err></testcase>"
                '<testcase name="f::two" time="9"><system-err>it skipped: nothing is not set (</system-err></testcase>'
                "</testsuite></testsuites>"
            )
        assert skipped_in(path) == ["f::one"], skipped_in(path)
        # and the command refuses it, before it builds anything
        try:
            with contextlib.redirect_stderr(io.StringIO()) as said:
                rebuild([path])
            raise AssertionError("a report with skipped tests was taken")
        except SystemExit:
            assert "1 tests skipped" in said.getvalue(), said.getvalue()
    assert results == [(*a, 1.5, False), (*b, 21.0, True)], results
    # the ending
    lines, code = ending(results, 30, set())
    text = "\n".join(lines)
    assert code == 1 and "2 tests in 30 s: 1 RED" in text and "RED in x::all f: two" in text, text
    assert "'binary_id(=x::all) & test(=f::two)'" in text and "x::all f::two 21" in text, text
    assert ending([(*a, 1.0, False)], 1, set()) == (["1 tests in 1 s: all green"], 0)
    # a test that nextest ended is red, and not one for the list
    lines, code = ending([(*a, HANGS_S + 0.1, True), (*b, 21.0, False)], 130, set())
    text = "\n".join(lines)
    assert code == 1 and "ended after 120 s" in text and "x::all f::two 21" in text and "f::one 120" not in text, text
    # the list from several reports: the shortest time, and a test that only one of them has
    assert shortest([[(*a, 9.0, False), (*b, 4.0, False)], [(*a, 6.0, False), (*c, 7.0, False)]]) == {a: 6.0, b: 4.0, c: 7.0}
    # what was left out: one of two in a file is not worth a line, a file without any is; f::two is in the file of f::one
    green, other = [(*a, 1.0, False)], ("x::all", "g::four")
    assert ending(green, 1, set(), {b}) == (["1 tests in 1 s: all green; 1 slow ones left out"], 0)
    lines, code = ending(green, 1, set(), {b, other, ("x::all", "h::five"), ("z::own", "six")})
    assert code == 0 and lines == [
        "no test ran of x::all: g h; z::own: (all)", "1 tests in 1 s: all green; 4 slow ones left out"], lines
    # --unit: only slow unit tests count, as when all of flyff-rules' formula tests were in the list
    formula = ("flyff-rules::ours_formulas", "one")
    lines, code = ending([(*c, 1.0, False)], 1, set(), {b, formula}, unit=True)
    assert lines == ["no test ran of flyff-rules::ours_formulas: (all)",
                     "1 unit tests in 1 s: all green; 1 slow ones left out; no server tests"], lines
    assert is_unit("y") and is_unit("xtask::bin/xtask") and is_unit(formula[0]) and not is_unit("x::all")
    assert ending([(*a, 20.5, False)], 1, set())[1] == 3
    lines, code = ending([(*a, 1.0, False)], 1, {c})
    assert code == 3 and "  y tests::three" in lines, lines
    # the environment
    both = {v: "x" for v in DATA_VARS}
    assert check_env(both, False) is None and check_env({}, True) is None
    assert "FLYFF_RESOURCE_VS19" in check_env({"FLYFF_RESOURCE": "x"}, False)
    assert "OURS_ALLOW_SKIP" in check_env({**both, "OURS_ALLOW_SKIP": "1"}, False)
    assert "OURS_ALLOW_SKIP" in check_env({"OURS_ALLOW_SKIP": "1"}, True)
    # the real list
    slow = read_slow()
    assert slow, "the list is empty"
    gone = names_without_a_function(slow)
    assert not gone, f"slow-tests.txt names tests that no file has: {gone}"
    assert names_without_a_function({("ours-actor::all", "f::no_such_test_anywhere")})
    print(f"fast.py self-test: ok ({len(slow)} slow tests)")


def main():
    # nextest draws lines: Windows' own encoding, which Python takes for a file or a pipe, has no such characters
    for out in (sys.stdout, sys.stderr):
        out.reconfigure(encoding="utf-8", errors="replace")
    ap = argparse.ArgumentParser(description="The fast tests: what did this change break? (README.md here)")
    ap.add_argument("--unit", action="store_true", help="only the tests that need no server and no game data")
    ap.add_argument("--threads", type=int, default=THREADS, help=f"tests at once (default {THREADS})")
    ap.add_argument("--rebuild-list", metavar="REPORT", nargs="+",
                    help="make slow-tests.txt from the JUnit reports of runs of all tests (two or more: the shortest time counts)")
    ap.add_argument("--self-test", action="store_true", help="check this script itself, without a build (CI)")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if args.rebuild_list:
        return rebuild(args.rebuild_list)
    if args.threads < 1:
        die("--threads: 1 or more")
    return run(args)


if __name__ == "__main__":
    sys.exit(main())
