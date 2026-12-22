"""Break driver: python -I tools/breaks/breaks.py <set or test file>... [break names...] [options], or --all.

One build for everything chosen, then every break as its own run of the built tests, as many at once as the machine
has room for. The sets live in sets/<test file>.py, the engine is breaks_fast.py, how to use it README.md.
"""
import os, runpy, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from paths import HERE, ROOT  # noqa: E402


def load_sets():
    """set name -> (test file, test filter, [(break name, path, old, new)]), from every sets/*.py."""
    sets = {}
    folder = os.path.join(HERE, "sets")
    for name in sorted(os.listdir(folder)):
        if not name.endswith(".py"):
            continue
        for key, value in runpy.run_path(os.path.join(folder, name))["SETS"].items():
            if key in sets:
                raise SystemExit(f"set {key} is defined twice (again in sets/{name})")
            if value[0] != name[:-3]:
                raise SystemExit(f"set {key} tests {value[0]}: it belongs in sets/{value[0]}.py, not sets/{name}")
            sets[key] = value
    return sets


SETS = load_sets()

if __name__ == "__main__":
    if "--list" in sys.argv[1:]:
        for key, (test_file, test_filter, entries) in SETS.items():
            print(f"{key:16} {len(entries):3} breaks  {test_file}::{test_filter}")
        print(f"{len(SETS)} sets, {sum(len(v[2]) for v in SETS.values())} breaks")
        sys.exit(0)
    import breaks_fast

    sys.exit(breaks_fast.main(SETS, ROOT, sys.argv[1:]))
