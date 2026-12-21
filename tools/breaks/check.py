"""The cheap check CI runs: python -I tools/breaks/check.py (no build, no game data).

Every break's target text is found exactly once in its file, so a set cannot drift from the code unnoticed; and
every set names a test that exists (a filter matching no test proves nothing).
"""
import io, os, re, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import breaks  # noqa: E402

TESTS = breaks.ROOT + "crates/ours-actor/tests/"


def read(path, cache={}):
    if path not in cache:
        # the driver reads with newline="": no translation, so an anchor must match the bytes on disk
        cache[path] = io.open(path, encoding="utf-8", newline="").read() if os.path.isfile(path) else None
    return cache[path]


def problems(sets):
    out = []
    for key, (test_file, test_filter, entries) in sets.items():
        src = read(TESTS + test_file + ".rs")
        if src is None:
            out.append(f"{key}: no test file crates/ours-actor/tests/{test_file}.rs")
        elif not test_filter.strip() or not re.search(rf"\bfn \w*{re.escape(test_filter)}\w*\s*\(", src):
            out.append(f"{key}: no test matches `{test_filter}` in {test_file}.rs")
        names = [e[0] for e in entries]
        out += [f"{key}: break name used twice: {n}" for n in sorted({n for n in names if names.count(n) > 1})]
        for name, path, old, new in entries:
            text = read(path)
            rel = os.path.relpath(path, breaks.ROOT).replace("\\", "/")
            if text is None:
                out.append(f"{key} / {name}: no file {rel}")
            elif text.count(old) != 1:
                out.append(f"{key} / {name}: target found {text.count(old)} times in {rel}")
            elif old == new:
                out.append(f"{key} / {name}: the break changes nothing")
    return out


if __name__ == "__main__":
    found = problems(breaks.SETS)
    for line in found:
        print(line)
    total = sum(len(v[2]) for v in breaks.SETS.values())
    print(f"{len(breaks.SETS)} sets, {total} breaks: " + (f"{len(found)} problems" if found else "all targets found once"))
    sys.exit(1 if found else 0)
