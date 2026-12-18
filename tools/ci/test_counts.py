"""Count how many tests really ran in CI, and how many data tests only skipped (#10).

A data test without its game data skips at runtime (ours_testkit::skip_or_fail with OURS_ALLOW_SKIP=1):
it prints "skipped: <VAR> is not set (...)" to stderr and returns, so nextest counts it as passed.
This script reads nextest's JUnit report (profile `ci` in .config/nextest.toml, which keeps the
output of passing tests) and tells the two apart.

Usage:
    python3 tools/ci/test_counts.py target/nextest/ci/junit.xml

Prints the counts, and appends them to $GITHUB_STEP_SUMMARY when that is set (GitHub Actions).
Exit code: 0, also when tests failed (the test step itself fails the job); 2 when the report is missing
or unreadable.
"""

import collections
import os
import re
import sys
import xml.etree.ElementTree as ET

# The line ours_testkit::skip_or_fail (and ours-basecheck's data_dir) prints. Anchored at a line start,
# so a test that only mentions the word does not count. The variable part can be several words:
# needs_both() prints "A and B", ours-agent's hook test "A or B" (PR #30's review).
SKIP_LINE = re.compile(r"^skipped: (.+?) is not set \(", re.MULTILINE)
# Any line that looks like a skip at all. One that SKIP_LINE misses means the wording changed: warned,
# so the count can't drift to "ran" silently.
ANY_SKIP = re.compile(r"^skipped:.*$", re.MULTILINE)


def self_test():
    """The message shapes the test kit prints today (`--self-test`, run by CI before the count)."""
    cases = {
        "skipped: FLYFF_RESOURCE_VS19 is not set (OURS_ALLOW_SKIP allows the skip)": "FLYFF_RESOURCE_VS19",
        "skipped: FLYFF_RESOURCE_VS19 and FLYFF_RESOURCE is not set (OURS_ALLOW_SKIP allows the skip)":
            "FLYFF_RESOURCE_VS19 and FLYFF_RESOURCE",
        "skipped: FLYFF_RESOURCE_VS19 or FLYFF_RESOURCE is not set (OURS_ALLOW_SKIP allows the skip)":
            "FLYFF_RESOURCE_VS19 or FLYFF_RESOURCE",
        "noise\nskipped: FLYFF_RESOURCE is not set (OURS_ALLOW_SKIP allows the skip)\nmore": "FLYFF_RESOURCE",
    }
    for text, want in cases.items():
        m = SKIP_LINE.search(text)
        assert m and m.group(1) == want, (text, m and m.group(1))
    for text in ("the test skipped: FLYFF_RESOURCE is not set (", "skipped 12 game s in 0.3s"):
        assert not SKIP_LINE.search(text), text
    for (suite, test), want in {
        ("ours-actor::all", "guilds::found_and_join"): "ours-actor::all guilds",
        ("ours-actor::all", "common::batch::tests::x"): "ours-actor::all common",
        ("ours-testkit::smoke", "boots"): "ours-testkit::smoke",
    }.items():
        assert file_of(suite, test) == want, (suite, test, file_of(suite, test))
    print("test_counts self-test: ok")


def file_of(suite, test):
    """Where a test lives, for the per-file list: the binary, plus the test's first module when it has one.
    Since #34 an ours-* crate builds ONE test binary whose modules are the old files (`ours-actor::all` +
    `guilds::found_and_join` -> `ours-actor::all guilds`); a binary per file reads as before."""
    return f"{suite} {test.split('::', 1)[0]}" if "::" in test else suite


def output_of(case):
    parts = []
    for tag in ("system-out", "system-err"):
        for el in case.iter(tag):
            parts.append(el.text or "")
    # A failing test keeps its output inside <failure> / <error> in some nextest versions.
    for tag in ("failure", "error", "rerunFailure", "flakyFailure"):
        for el in case.iter(tag):
            parts.append(el.text or "")
    return "\n".join(parts)


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        return
    if len(sys.argv) != 2:
        sys.exit("usage: test_counts.py <junit.xml> | --self-test")
    path = sys.argv[1]
    try:
        root = ET.parse(path).getroot()
    except (OSError, ET.ParseError) as e:
        print(f"test_counts: cannot read {path}: {e}", file=sys.stderr)
        sys.exit(2)

    total = failed = 0
    skipped = []  # (suite, test, var)
    unparsed = []  # (suite, test, line): looks like a skip, wording unknown; counted as ran, warned
    for suite in root.iter("testsuite"):
        for case in suite.iter("testcase"):
            total += 1
            if case.find("failure") is not None or case.find("error") is not None:
                failed += 1
                continue
            out = output_of(case)
            m = SKIP_LINE.search(out)
            if m:
                skipped.append((suite.get("name", "?"), case.get("name", "?"), m.group(1)))
            elif ANY_SKIP.search(out):
                unparsed.append((suite.get("name", "?"), case.get("name", "?"), ANY_SKIP.search(out).group(0)))

    ran = total - len(skipped)
    by_var = collections.Counter(var for _, _, var in skipped)
    by_file = collections.Counter(file_of(suite, test) for suite, test, _ in skipped)

    headline = (f"{ran} tests ran ({ran - failed} passed, {failed} failed), "
                f"{len(skipped)} data tests skipped (run locally: tools/ci/data_tests.py)")
    print(headline)
    for var, n in sorted(by_var.items()):
        print(f"  skipped for {var}: {n}")
    for suite, test, line in unparsed:
        # A GitHub warning annotation: the skip message changed shape, fix SKIP_LINE.
        print(f"::warning::test_counts: {suite} {test} prints an unknown skip line, counted as ran: {line}")

    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        lines = ["### Tests without game data", "", f"**{headline}**", ""]
        if skipped:
            lines += ["Skipped because the game data is not in CI (they pass only on the developer's PC, "
                      "status `data-tests`):", ""]
            # One bucket per message: a test needing both folders is its own "A and B" bucket.
            lines += [f"- `{var}` not set: {n}" for var, n in sorted(by_var.items())]
            lines += ["", "<details><summary>Skipped per test file</summary>", ""]
            lines += [f"- `{where}`: {n}" for where, n in sorted(by_file.items())]
            lines += ["", "</details>"]
        if unparsed:
            lines += ["", f"**Warning:** {len(unparsed)} tests print a skip line `test_counts.py` does not "
                      "know, counted as ran (fix `SKIP_LINE`):", ""]
            lines += [f"- `{suite}` `{test}`: `{line}`" for suite, test, line in unparsed]
        with open(summary, "a", encoding="utf-8") as f:
            f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
