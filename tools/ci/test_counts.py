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

# The line ours_testkit::skip_or_fail prints. Anchored at a line start, so a test that only mentions
# the word does not count.
SKIP_LINE = re.compile(r"^skipped: (\S+) is not set \(", re.MULTILINE)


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
    if len(sys.argv) != 2:
        sys.exit("usage: test_counts.py <junit.xml>")
    path = sys.argv[1]
    try:
        root = ET.parse(path).getroot()
    except (OSError, ET.ParseError) as e:
        print(f"test_counts: cannot read {path}: {e}", file=sys.stderr)
        sys.exit(2)

    total = failed = 0
    skipped = []  # (suite, test, var)
    for suite in root.iter("testsuite"):
        for case in suite.iter("testcase"):
            total += 1
            if case.find("failure") is not None or case.find("error") is not None:
                failed += 1
                continue
            m = SKIP_LINE.search(output_of(case))
            if m:
                skipped.append((suite.get("name", "?"), case.get("name", "?"), m.group(1)))

    ran = total - len(skipped)
    by_var = collections.Counter(var for _, _, var in skipped)
    by_suite = collections.Counter(suite for suite, _, _ in skipped)

    headline = (f"{ran} tests ran ({ran - failed} passed, {failed} failed), "
                f"{len(skipped)} data tests skipped (run locally: tools/ci/data_tests.py)")
    print(headline)
    for var, n in sorted(by_var.items()):
        print(f"  skipped for {var}: {n}")

    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        lines = ["### Tests without game data", "", f"**{headline}**", ""]
        if skipped:
            lines += ["Skipped because the game data is not in CI (they pass only on the developer's PC, "
                      "status `data-tests`):", ""]
            # A test that needs both folders counts once, under the first variable it found missing.
            lines += [f"- `{var}` not set: {n}" for var, n in sorted(by_var.items())]
            lines += ["", "<details><summary>Skipped per test binary</summary>", ""]
            lines += [f"- `{suite}`: {n}" for suite, n in sorted(by_suite.items())]
            lines += ["", "</details>"]
        with open(summary, "a", encoding="utf-8") as f:
            f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
