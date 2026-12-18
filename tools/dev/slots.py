"""Worktree slots for parallel sessions (#17, #42): one issue = one branch = one worktree = one PR.

A slot is a reused folder NAME, `<parent of the main checkout>/worktrees/slot-N`: sccache only hits in a folder path
that was built before (tools/dev/README.md, "Why the folder name matters"). This script hands out the slots, so no
session makes up a name of its own, and warms new ones once, up front.

Usage (from the main checkout or any slot):
    python -I tools/dev/slots.py status                      # every slot: taken by which branch, prebuilt, free disk
    python -I tools/dev/slots.py add <branch> [--base REF]   # fetch, take the first free slot, make the branch there
    python -I tools/dev/slots.py prebuild [N ...]            # warm free slots never built (or the given ones)
    python -I tools/dev/slots.py remove <N> [--delete-branch]  # after the merge: the folder goes, the name stays

`add` exit codes: 0 = done (prints the path on the last line), 2 = every slot is taken, 3 = too little free disk.
On 2 or 3 a session does NOT make up `slot-<N+1>` and does not poll: it asks the user (wait, free a slot, or raise
the limit). `--self-test` checks the pure helpers.
"""

import argparse
import datetime
import json
import os
import re
import shutil
import subprocess
import sys
import time

# How many slots, and the free disk a new one needs (#42, 2026-12-18). A slot's target/ grows to ~10-20 GB with
# the data tests; 8 live slots fit the PC's disk many times over. The CPU is the real limit: every cargo build
# uses all cores, and several sessions building at once slow each other down (README, "How many slots").
MAX_SLOTS = 8
MIN_FREE_GB = 50

EXIT_ALL_TAKEN = 2
EXIT_LOW_DISK = 3

# What a session builds, so a prebuilt slot has every library crate in sccache for its path: the server binary
# (`start-flyff.ps1`, `cargo xtask dev`) and every test target (CI's `nextest run --workspace`, the data tests).
# Binaries and test executables are never cached (sccache: crate-type bin): only their link remains per session.
PREBUILD = [
    ["cargo", "build", "--profile", "fasttest", "-p", "flyff-server", "--bin", "flyff"],
    ["cargo", "test", "--profile", "fasttest", "--workspace", "--no-run"],
]

SLOT_NAME = re.compile(r"^slot-(\d+)$")


def git(*args, cwd=None, check=True):
    r = subprocess.run(["git", *args], cwd=cwd, text=True, capture_output=True)
    if check and r.returncode != 0:
        sys.exit(f"git {' '.join(args)} failed:\n{r.stderr.strip()}")
    return r


def main_checkout():
    """The main checkout's folder, also when run from a slot: git's common dir is the main checkout's .git."""
    common = git("rev-parse", "--path-format=absolute", "--git-common-dir",
                 cwd=os.path.dirname(os.path.abspath(__file__))).stdout.strip()
    return os.path.dirname(os.path.normpath(common))


def worktrees_dir():
    return os.path.join(os.path.dirname(main_checkout()), "worktrees")


def norm(p):
    return os.path.normcase(os.path.normpath(p))


def parse_worktree_list(text):
    """`git worktree list --porcelain` -> [{path, branch, head, prunable}]."""
    out, cur = [], None
    for line in text.splitlines():
        if line.startswith("worktree "):
            cur = {"path": line[len("worktree "):], "branch": None, "head": None, "prunable": False}
            out.append(cur)
        elif cur is None:
            continue
        elif line.startswith("branch "):
            cur["branch"] = line[len("branch "):].removeprefix("refs/heads/")
        elif line.startswith("HEAD "):
            cur["head"] = line[len("HEAD "):]
        elif line == "detached":
            cur["branch"] = cur["branch"] or "(detached)"
        elif line.startswith("prunable"):
            cur["prunable"] = True
    return out


def slots(wt_dir, worktrees, max_slots=MAX_SLOTS):
    """Every slot 1..max (plus any higher one that exists), with who holds it. A slot is free only when git does
    not know it AND its folder is gone: a leftover folder (a failed remove) must be cleaned first."""
    by_path = {norm(w["path"]): w for w in worktrees if not w["prunable"]}
    names = {f"slot-{n}" for n in range(1, max_slots + 1)}
    if os.path.isdir(wt_dir):
        names |= {d for d in os.listdir(wt_dir) if SLOT_NAME.match(d)}
    for w in worktrees:
        base = os.path.basename(os.path.normpath(w["path"]))
        if SLOT_NAME.match(base) and norm(os.path.dirname(os.path.normpath(w["path"]))) == norm(wt_dir):
            names.add(base)
    rows = []
    for name in sorted(names, key=lambda s: int(SLOT_NAME.match(s).group(1))):
        n = int(SLOT_NAME.match(name).group(1))
        path = os.path.join(wt_dir, name)
        w = by_path.get(norm(path))
        exists = os.path.isdir(path)
        if w:
            state = "taken"
        elif exists:
            state = "leftover"  # a folder git no longer knows: remove it (`remove N`) before reuse
        else:
            state = "free"
        rows.append({"n": n, "name": name, "path": path, "state": state, "branch": w and w["branch"],
                     "over_limit": n > max_slots})
    return rows


def first_free(rows, max_slots=MAX_SLOTS):
    for r in rows:
        if r["state"] == "free" and r["n"] <= max_slots:
            return r
    return None


def free_gb(path):
    while not os.path.exists(path):
        path = os.path.dirname(path)
    return shutil.disk_usage(path).free / 1024 ** 3


def records_path(wt_dir):
    return os.path.join(wt_dir, ".slots.json")


def load_records(wt_dir):
    try:
        with open(records_path(wt_dir), encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def save_records(wt_dir, rec):
    os.makedirs(wt_dir, exist_ok=True)
    with open(records_path(wt_dir), "w", encoding="utf-8", newline="") as f:
        json.dump(rec, f, indent=2, sort_keys=True)
        f.write("\n")


def remove_folder(path):
    """`git worktree remove` fails on Windows once web/node_modules holds paths over 260 characters: delete the
    folder through the long-path prefix instead (README), then git prunes its record."""
    if not os.path.exists(path):
        return
    target = path
    if os.name == "nt":
        target = "\\\\?\\" + os.path.abspath(path)

    def onerror(func, p, _exc):
        os.chmod(p, 0o700)  # read-only files (git objects) refuse deletion on Windows
        func(p)

    shutil.rmtree(target, onexc=onerror) if sys.version_info >= (3, 12) else shutil.rmtree(target, onerror=onerror)


def remove_slot(main, path):
    r = git("worktree", "remove", "--force", path, cwd=main, check=False)
    if r.returncode != 0:
        remove_folder(path)
    git("worktree", "prune", cwd=main)


def scan(main, wt):
    return slots(wt, parse_worktree_list(git("worktree", "list", "--porcelain", cwd=main).stdout))


def take(main, wt, slot, add_args):
    """`git worktree add <slot> ...`. Another session may take the same slot between our look and this call
    (2026-12-18: one took slot-7 while `prebuild` was still building slot-6): then git refuses, the slot is no
    longer free, and this returns False. Any other failure stops."""
    r = git("worktree", "add", slot["path"], *add_args, cwd=main, check=False)
    if r.returncode == 0:
        return True
    now = next((x for x in scan(main, wt) if x["name"] == slot["name"]), None)
    if now and now["state"] != "free":
        return False
    sys.exit(f"git worktree add {slot['path']} failed:\n{r.stderr.strip()}")


# ------------------------------------------------------------------ commands
def cmd_status(_args):
    main, wt = main_checkout(), worktrees_dir()
    rows = scan(main, wt)
    rec = load_records(wt)
    print(f"slots in {wt} (limit {MAX_SLOTS}; a new one needs {MIN_FREE_GB} GB free, {free_gb(wt):.0f} GB free now)")
    for r in rows:
        pre = rec.get(r["name"])
        warm = f"prebuilt {pre['date']} ({pre['seconds']} s)" if pre else ""
        who = r["branch"] or ""
        flag = "  OVER THE LIMIT" if r["over_limit"] else ""
        print(f"  {r['name']:<8} {r['state']:<9} {who:<40} {warm}{flag}")
    free = first_free(rows)
    print(f"next: {free['name'] if free else 'none free: ask the user (never make up slot-N+1)'}")


def cmd_add(args):
    main, wt = main_checkout(), worktrees_dir()
    git("fetch", "origin", cwd=main)
    rows = scan(main, wt)
    slot = first_free(rows)
    while slot:
        gb = free_gb(wt)
        if gb < MIN_FREE_GB:
            print(f"only {gb:.0f} GB free on the worktrees' drive (a slot needs {MIN_FREE_GB} GB): ask the user, "
                  f"and check for slots left over after a merge (`status`).", file=sys.stderr)
            sys.exit(EXIT_LOW_DISK)
        if take(main, wt, slot, ["-b", args.branch, args.base]):
            break
        print(f"{slot['name']} was just taken by another session: trying the next", file=sys.stderr)
        rows = scan(main, wt)
        slot = first_free(rows)
    if not slot:
        taken = ", ".join(f"{r['name']} ({r['branch'] or r['state']})" for r in rows if r["state"] != "free")
        print(f"every slot is taken ({taken}). Do not make up slot-{MAX_SLOTS + 1} and do not poll: ask the user "
              f"(wait for a merge, free a slot, or raise MAX_SLOTS in tools/dev/slots.py).", file=sys.stderr)
        sys.exit(EXIT_ALL_TAKEN)
    if slot["name"] not in load_records(wt):
        print(f"note: {slot['name']} was never prebuilt here: its first build is slow once (~5-7 min)")
    print(slot["path"])


def cmd_prebuild(args):
    main, wt = main_checkout(), worktrees_dir()
    git("fetch", "origin", cwd=main)
    rows = scan(main, wt)
    rec = load_records(wt)
    if args.slots:
        want = [r for r in rows if r["n"] in set(args.slots)]
        missing = set(args.slots) - {r["n"] for r in want}
        if missing or any(n > MAX_SLOTS for n in args.slots):
            sys.exit(f"no such slot within the limit {MAX_SLOTS}: {sorted(set(args.slots))}")
    else:
        want = [r for r in rows if r["n"] <= MAX_SLOTS and r["name"] not in rec]
    busy = [r["name"] for r in want if r["state"] != "free"]
    want = [r for r in want if r["state"] == "free"]
    if busy:
        print(f"skipped (in use or a leftover folder): {', '.join(busy)}")
    if not want:
        print("nothing to prebuild")
        return
    env = dict(os.environ)
    env.pop("CARGO_TARGET_DIR", None)  # the slot's own target/, as a session builds it
    for r in want:
        if not take(main, wt, r, ["--detach", args.base]):
            print(f"{r['name']}: taken by another session meanwhile, skipped (prebuild it once it is free)")
            continue
        print(f"{r['name']}: worktree at {args.base}, building ...", flush=True)
        t0 = time.time()
        ok = True
        try:
            for cmd in PREBUILD:
                code = subprocess.run(cmd, cwd=r["path"], env=env).returncode
                if code != 0:
                    print(f"{r['name']}: {' '.join(cmd)} failed (exit {code})", file=sys.stderr)
                    ok = False
                    break
        finally:
            secs = round(time.time() - t0)
            remove_slot(main, r["path"])  # the build lives on in sccache, keyed by this path; target/ goes
        if ok:
            head = git("rev-parse", "--short", args.base, cwd=main).stdout.strip()
            rec = load_records(wt)  # another prebuild may have written meanwhile
            rec[r["name"]] = {"date": datetime.date.today().isoformat(), "seconds": secs, "commit": head}
            save_records(wt, rec)
        print(f"{r['name']}: {'prebuilt' if ok else 'FAILED'} in {secs} s", flush=True)


def cmd_remove(args):
    main, wt = main_checkout(), worktrees_dir()
    rows = scan(main, wt)
    r = next((r for r in rows if r["n"] == args.slot), None)
    if not r or r["state"] == "free":
        sys.exit(f"slot-{args.slot} is not in use")
    if (norm(os.getcwd()) + os.sep).startswith(norm(r["path"]) + os.sep):
        sys.exit("run this from outside the slot (the main checkout): a shell inside it holds the folder")
    if r["state"] == "taken":
        dirty = git("status", "--porcelain", cwd=r["path"]).stdout.strip()
        if dirty and not args.force:
            sys.exit(f"{r['name']} has uncommitted changes (--force throws them away):\n{dirty}")
    remove_slot(main, r["path"])
    print(f"{r['name']} removed ({r['branch'] or r['state']})")
    if args.delete_branch and r["branch"] and r["branch"] != "(detached)":
        print(git("branch", "-D", r["branch"], cwd=main).stdout.strip())


def self_test():
    text = ("worktree C:/x/FlyffRewriteRust\nHEAD aaa\nbranch refs/heads/vs19-base\n\n"
            "worktree C:/x/worktrees/slot-1\nHEAD bbb\nbranch refs/heads/fix/1-a\n\n"
            "worktree C:/x/worktrees/slot-3\nHEAD ccc\ndetached\n\n"
            "worktree C:/x/worktrees/slot-9\nHEAD ddd\nbranch refs/heads/fix/9-b\n\n"
            "worktree C:/x/worktrees/slot-2\nHEAD eee\nbranch refs/heads/old\nprunable gitdir file points to "
            "non-existent location\n")
    wts = parse_worktree_list(text)
    assert [w["branch"] for w in wts] == ["vs19-base", "fix/1-a", "(detached)", "fix/9-b", "old"], wts
    assert wts[4]["prunable"] and not wts[1]["prunable"]
    rows = slots("C:/x/worktrees", wts, max_slots=4)  # the folder does not exist here: only git's view
    got = {r["name"]: (r["state"], r["over_limit"]) for r in rows}
    assert got == {"slot-1": ("taken", False), "slot-2": ("free", False), "slot-3": ("taken", False),
                   "slot-4": ("free", False), "slot-9": ("taken", True)}, got
    assert first_free(rows, 4)["name"] == "slot-2"
    full = [dict(r, state="taken") for r in rows]
    assert first_free(full, 4) is None
    # a free slot above the limit is never handed out
    assert first_free([{"n": 5, "name": "slot-5", "state": "free"}], 4) is None
    print("slots self-test: ok")


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        return
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("status").set_defaults(fn=cmd_status)
    a = sub.add_parser("add")
    a.add_argument("branch")
    a.add_argument("--base", default="origin/vs19-base")
    a.set_defaults(fn=cmd_add)
    p = sub.add_parser("prebuild")
    p.add_argument("slots", nargs="*", type=int, help="slot numbers (default: every free slot never prebuilt)")
    p.add_argument("--base", default="origin/vs19-base")
    p.set_defaults(fn=cmd_prebuild)
    r = sub.add_parser("remove")
    r.add_argument("slot", type=int)
    r.add_argument("--delete-branch", action="store_true", help="also delete the slot's local branch (git branch -D)")
    r.add_argument("--force", action="store_true", help="remove even with uncommitted changes")
    r.set_defaults(fn=cmd_remove)
    args = ap.parse_args()
    args.fn(args)


if __name__ == "__main__":
    main()
