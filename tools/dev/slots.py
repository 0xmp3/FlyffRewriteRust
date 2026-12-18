"""Worktree slots for parallel sessions (#17, #42): one issue = one branch = one worktree = one PR.

A slot is a reused folder NAME, `<parent of the main checkout>/worktrees/slot-N`: sccache only hits in a folder path
that was built before (tools/dev/README.md, "Why the folder name matters"). This script hands out the slots, so no
session makes up a name of its own, and warms new ones once, up front.

Usage (from the main checkout or any slot):
    python -I tools/dev/slots.py status                      # every slot: taken by which branch, prebuilt, free disk
    python -I tools/dev/slots.py add <branch> [--base REF]   # fetch, take the first free slot, make the branch there
    python -I tools/dev/slots.py prebuild [N ...]            # warm free slots never built (or the given ones)
    python -I tools/dev/slots.py remove <N> [--delete-branch] [--force]  # after the merge: folder goes, name stays

`add` exit codes: 0 = done (prints the path on the last line), 1 = an error (e.g. the branch exists already),
2 = every slot is taken, 3 = too little free disk. On 2 or 3 a session does NOT make up `slot-<N+1>` and does not
poll: it asks the user (wait, free a slot, or raise the limit). `--self-test` checks the helpers, then runs the
commands against a throwaway repository (parallel `add` races included).
"""

import argparse
import contextlib
import datetime
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

if os.name == "nt":
    import msvcrt
else:
    import fcntl

# How many slots, and the free disk a new one needs (#42, 2026-12-18). A slot's target/ grows to ~10-20 GB with
# the data tests; 8 live slots fit the PC's disk many times over. The CPU is the real limit: every cargo build
# uses all cores, and several sessions building at once slow each other down (README, "How many slots").
MAX_SLOTS = 8
MIN_FREE_GB = 50

EXIT_ERROR = 1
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

# Tests only (--self-test): a throwaway repository's main checkout instead of the one this file lives in.
MAIN_ENV = "SLOTS_TEST_MAIN_CHECKOUT"


def git(*args, cwd=None, check=True):
    r = subprocess.run(["git", *args], cwd=cwd, text=True, capture_output=True)
    if check and r.returncode != 0:
        sys.exit(f"git {' '.join(args)} failed:\n{r.stderr.strip()}")
    return r


# `git worktree list` / `prune` read every worktree's admin folder (.git/worktrees/slot-N). While another session
# is inside `git worktree add` for a slot, that folder is half made: its `locked` file exists while git sets it
# up and is then deleted, so a concurrent reader can see it and fail to read it ("fatal: failed to read
# '.git/worktrees/slot-1/locked': No such file or directory", #62, CI run 50350922888). And `git worktree prune`
# deletes .git/worktrees itself when it is empty, so an `add` creating the first entry in it at that moment fails
# ("fatal: could not create directory of '.git/worktrees/slot-1'", 1 run in 1000 of the race loop on Windows,
# #62). Likewise a `list` while the last worktree goes and git deletes .git/worktrees: "fatal: Invalid path
# '.git/worktrees': No such file or directory". All transient: retry. A stress test (a `list` loop while another
# process adds and removes a worktree, 60 s on Linux) failed 252 of 55045 lists with plain git, among them #62's
# "locked" error 9 times.
TRANSIENT_GIT = ("failed to read", "could not create directory", "Invalid path")
GIT_RETRIES = 5


def transient(stderr):
    return any(t in stderr for t in TRANSIENT_GIT)


def git_retry(*args, cwd=None):
    """`git` for the commands that read every worktree, retried while another session's `add` is mid-way (#62)."""
    for attempt in range(GIT_RETRIES):
        r = git(*args, cwd=cwd, check=False)
        if r.returncode == 0 or not transient(r.stderr) or attempt == GIT_RETRIES - 1:
            break
        time.sleep(0.1 * (attempt + 1))
    if r.returncode != 0:
        sys.exit(f"git {' '.join(args)} failed:\n{r.stderr.strip()}")
    return r


LOCK_WAIT_S = 120


@contextlib.contextmanager
def slots_lock(wt):
    """One slots.py at a time changes worktrees (prune, take a slot, remove one), across sessions (#62).
    Without it, git's own cleanup of a failed `git worktree add` (it deletes the folder it was given) let another
    session claim that folder, and the first session's retry then deleted the other's claim: two sessions in one
    slot, one worktree gone (1 run in 300 of the race loop on Linux once adds were retried). An OS file lock
    (`.slots.lock` beside the slots): the OS releases it when a process dies, so it never goes stale. Reads
    (`git worktree list`) stay outside it and retry instead (git_retry)."""
    os.makedirs(wt, exist_ok=True)
    f = open(os.path.join(wt, ".slots.lock"), "a+")
    deadline = time.time() + LOCK_WAIT_S
    try:
        while True:
            try:
                if os.name == "nt":
                    f.seek(0)
                    msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except OSError:
                if time.time() > deadline:
                    sys.exit(f"another slots.py has held {f.name} for {LOCK_WAIT_S} s: ask the user")
                time.sleep(0.05)
        try:
            yield
        finally:
            if os.name == "nt":
                f.seek(0)
                msvcrt.locking(f.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                fcntl.flock(f, fcntl.LOCK_UN)
    finally:
        f.close()


def main_checkout():
    """The main checkout's folder, also when run from a slot: git's common dir is the main checkout's .git."""
    if os.environ.get(MAIN_ENV):
        return os.environ[MAIN_ENV]
    common = git("rev-parse", "--path-format=absolute", "--git-common-dir",
                 cwd=os.path.dirname(os.path.abspath(__file__))).stdout.strip()
    return os.path.dirname(os.path.normpath(common))


def worktrees_dir(main):
    return os.path.join(os.path.dirname(main), "worktrees")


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


def slots(wt_dir, worktrees, max_slots=None):
    """Every slot 1..max (plus any higher one that exists), with who holds it:
    taken    git knows it and its folder is there
    stale    git still knows it, its folder is gone (deleted by hand): `git worktree prune` frees it (`add` does)
    leftover a folder git no longer knows (a failed remove): `add` / `remove` delete an EMPTY one silently once
             nothing holds it (#63); one with files in it only `remove N` cleans
    free     neither"""
    max_slots = MAX_SLOTS if max_slots is None else max_slots
    by_path = {norm(w["path"]): w for w in worktrees}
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
        if w and w["prunable"]:
            state = "stale"
        elif w:
            state = "taken"
        elif exists:
            state = "leftover"
        else:
            state = "free"
        rows.append({"n": n, "name": name, "path": path, "state": state, "branch": w and w["branch"],
                     "over_limit": n > max_slots})
    return rows


def first_free(rows, max_slots=None):
    max_slots = MAX_SLOTS if max_slots is None else max_slots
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
    folder through the long-path prefix instead (README), then git prunes its record.
    Returns False when everything inside is gone but the EMPTY folder itself is held by another process (#63:
    WinError 32, a Code session whose working directory is still the slot). Any other failure raises."""
    if not os.path.exists(path):
        return True
    target = path
    if os.name == "nt":
        target = "\\\\?\\" + os.path.abspath(path)

    def onerror(func, p, _exc):
        os.chmod(p, 0o700)  # read-only files (git objects) refuse deletion on Windows
        func(p)

    try:
        if sys.version_info >= (3, 12):
            shutil.rmtree(target, onexc=onerror)
        else:
            shutil.rmtree(target, onerror=onerror)
    except PermissionError:
        if os.path.isdir(path) and not os.listdir(path):
            return False
        raise
    return True


def held_note(path):
    return (f"note: the worktree is removed, but its empty folder {path} is still held by another process (a "
            f"session's working directory?) and stays as a `leftover`; a later `add` or `remove` deletes it once "
            f"it is free (docs/pr-author.md, \"WinError 32\")")


def remove_slot(main, path):
    """The worktree and its folder. Returns False when only the empty folder is left, held by another process."""
    r = git("worktree", "remove", "--force", path, cwd=main, check=False)
    try:
        gone = r.returncode == 0 or remove_folder(path)
    finally:
        git_retry("worktree", "prune", cwd=main)  # unregister it even when the folder could not be deleted
    return gone


def clean_empty_leftovers(rows):
    """Empty `leftover` slot folders (a remove whose folder was held, #63) go silently once nothing holds them.
    A leftover with files in it is left to `remove N`: it may hold someone's work."""
    for r in rows:
        if r["state"] == "leftover":
            with contextlib.suppress(OSError):  # still held, or not empty: os.rmdir only takes an empty folder
                os.rmdir(r["path"])


def scan(main, wt):
    return slots(wt, parse_worktree_list(git_retry("worktree", "list", "--porcelain", cwd=main).stdout))


def take(main, wt, slot, base):
    """`git worktree add --detach <slot> <base>`. Another session may take the same slot between our look and
    this call (2026-12-18: one took slot-7 while `prebuild` was still building slot-6): then git refuses, the slot
    is no longer free, and this returns False. Detached on purpose: a branch made here (`-b`) would be created
    even when the slot is lost, and the retry on the next slot would then find it taken (PR #47's review, F1).
    The slot is claimed by creating its folder first (`os.mkdir` is atomic): git alone is not enough, because
    `git worktree add` also accepts an EMPTY existing folder, so two sessions racing for one path could both
    "succeed" in it (seen in this script's own race test). Git itself can also trip over a worktree another
    session is adding at that moment ("failed to read .git/worktrees/slot-1/commondir", 1 run in 15 of the race
    test), or a `prune` removing an empty .git/worktrees under it (#62): that is retried, GIT_RETRIES times.
    Any other failure gives the folder back and stops."""
    os.makedirs(wt, exist_ok=True)
    for attempt in range(GIT_RETRIES):
        try:
            os.mkdir(slot["path"])
        except FileExistsError:
            return False
        r = git("worktree", "add", "--detach", slot["path"], base, cwd=main, check=False)
        if r.returncode == 0:
            return True
        remove_folder(slot["path"])
        git("worktree", "prune", cwd=main, check=False)
        if not transient(r.stderr) or attempt == GIT_RETRIES - 1:
            sys.exit(f"git worktree add {slot['path']} failed:\n{r.stderr.strip()}")
        time.sleep(0.5 * (attempt + 1))
    return False


def branch_exists(main, branch):
    return git("rev-parse", "--verify", "--quiet", f"refs/heads/{branch}", cwd=main, check=False).returncode == 0


# ------------------------------------------------------------------ commands
def cmd_status(_args):
    main = main_checkout()
    wt = worktrees_dir(main)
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
    main = main_checkout()
    wt = worktrees_dir(main)
    if args.base.startswith("origin/"):
        git("fetch", "origin", cwd=main)
    if branch_exists(main, args.branch):
        sys.exit(f"a branch named {args.branch} exists already (its slot: `status`): pick another name, or remove "
                 f"the old slot first (`remove N --delete-branch`)")
    with slots_lock(wt):
        git_retry("worktree", "prune", cwd=main)  # a slot folder deleted by hand is still registered: free it (F2)
        clean_empty_leftovers(scan(main, wt))
    rows = scan(main, wt)
    slot = first_free(rows)
    while slot:
        gb = free_gb(wt)
        if gb < MIN_FREE_GB:
            print(f"only {gb:.0f} GB free on the worktrees' drive (a slot needs {MIN_FREE_GB} GB): ask the user, "
                  f"and check for slots left over after a merge (`status`).", file=sys.stderr)
            sys.exit(EXIT_LOW_DISK)
        with slots_lock(wt):
            got = take(main, wt, slot, args.base)
        if got:
            break
        print(f"{slot['name']} was just taken by another session: trying the next", file=sys.stderr)
        rows = scan(main, wt)
        slot = first_free(rows)
    if not slot:
        taken = ", ".join(f"{r['name']} ({r['branch'] or r['state']})" for r in rows if r["state"] != "free")
        print(f"every slot is taken ({taken}). Do not make up slot-{MAX_SLOTS + 1} and do not poll: ask the user "
              f"(wait for a merge, free a slot, or raise MAX_SLOTS in tools/dev/slots.py).", file=sys.stderr)
        sys.exit(EXIT_ALL_TAKEN)
    # the branch only now, inside the slot we hold: a session racing us with the SAME name loses here, and gives
    # its slot back instead of keeping a worktree without its branch
    r = git("switch", "-c", args.branch, cwd=slot["path"], check=False)
    if r.returncode != 0:
        with slots_lock(wt):
            remove_slot(main, slot["path"])
        sys.exit(f"could not create branch {args.branch} in {slot['name']} (slot given back):\n{r.stderr.strip()}")
    if slot["name"] not in load_records(wt):
        print(f"note: {slot['name']} was never prebuilt here: its first build is slow once (~5-7 min)")
    print(slot["path"])


def cmd_prebuild(args):
    main = main_checkout()
    wt = worktrees_dir(main)
    if args.base.startswith("origin/"):
        git("fetch", "origin", cwd=main)
    with slots_lock(wt):
        git_retry("worktree", "prune", cwd=main)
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
        with slots_lock(wt):
            got = take(main, wt, r, args.base)
        if not got:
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
            with slots_lock(wt):
                remove_slot(main, r["path"])  # the build lives on in sccache, keyed by this path; target/ goes
        if ok:
            head = git("rev-parse", "--short", args.base, cwd=main).stdout.strip()
            rec = load_records(wt)  # another prebuild may have written meanwhile
            rec[r["name"]] = {"date": datetime.date.today().isoformat(), "seconds": secs, "commit": head}
            save_records(wt, rec)
        print(f"{r['name']}: {'prebuilt' if ok else 'FAILED'} in {secs} s", flush=True)


def delete_branch(main, branch):
    """`git branch -d` when git calls it merged. Otherwise only when its tip is on a remote branch (a PR merged by
    squash or merge commit leaves the local branch "unmerged", yet the work is on GitHub). A branch with commits
    nowhere else is kept (PR #47's review, F3). Returns whether it was deleted."""
    if git("branch", "-d", branch, cwd=main, check=False).returncode == 0:
        print(f"deleted branch {branch} (merged)")
        return True
    remotes = git("branch", "-r", "--contains", f"refs/heads/{branch}", cwd=main, check=False).stdout.split()
    if remotes:
        git("branch", "-D", branch, cwd=main)
        print(f"deleted branch {branch} (its tip is on {', '.join(remotes)})")
        return True
    print(f"KEPT branch {branch}: it has commits that are neither merged nor pushed. Push it, or delete it by hand "
          f"(`git branch -D {branch}`) if they are not needed.", file=sys.stderr)
    return False


def cmd_remove(args):
    main = main_checkout()
    wt = worktrees_dir(main)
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
    # the branch does not depend on the folder: whatever happens to the folder, the branch is still deleted (#63).
    # Only a folder error is caught: a lock timeout or a failing git stops here (PR #68's review, point 3)
    failed = None
    try:
        with slots_lock(wt):
            gone = remove_slot(main, r["path"])
    except OSError as e:
        gone, failed = False, e
    if failed is None:
        print(f"{r['name']} removed ({r['branch'] or r['state']})")
        if not gone:
            print(held_note(r["path"]), file=sys.stderr)
    kept = False
    if args.delete_branch and r["branch"] and r["branch"] != "(detached)":
        kept = not delete_branch(main, r["branch"])
    with slots_lock(wt):
        clean_empty_leftovers(scan(main, wt))
    if failed is not None:
        sys.exit(f"could not remove {r['name']} ({r['path']}): {failed}")
    if kept:
        sys.exit(EXIT_ERROR)


# ------------------------------------------------------------------ tests
def self_test_helpers():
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
    assert got == {"slot-1": ("taken", False), "slot-2": ("stale", False), "slot-3": ("taken", False),
                   "slot-4": ("free", False), "slot-9": ("taken", True)}, got
    assert first_free(rows, 4)["name"] == "slot-4"
    full = [dict(r, state="taken") for r in rows]
    assert first_free(full, 4) is None
    # a free slot above the limit is never handed out
    assert first_free([{"n": 5, "name": "slot-5", "state": "free"}], 4) is None


@contextlib.contextmanager
def held_folder(path):
    """Tests only (#63): `path` behaves as if another process held it, like a Code session's working directory on
    Windows. `git worktree remove` fails, and the rmdir of the (by then empty) folder raises WinError 32."""
    real_git, real_rmdir = globals()["git"], os.rmdir

    def fake_git(*args, **kw):
        if args[:2] == ("worktree", "remove"):
            return subprocess.CompletedProcess(["git", *args], 1, "", f"error: failed to delete '{path}': "
                                               "Permission denied")
        return real_git(*args, **kw)

    def fake_rmdir(p, *args, **kw):
        if not kw.get("dir_fd") and norm(str(p).removeprefix("\\\\?\\")) == norm(path):
            raise PermissionError(13, "The process cannot access the file because it is being used by another "
                                      "process", str(p), 32)
        return real_rmdir(p, *args, **kw)

    globals()["git"], os.rmdir = fake_git, fake_rmdir
    try:
        yield
    finally:
        globals()["git"], os.rmdir = real_git, real_rmdir


def call(fn, args):
    """A command in this process: (exit code, stdout + stderr)."""
    buf = io.StringIO()
    code = 0
    with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
        try:
            fn(args)
        except SystemExit as e:
            code = e.code if isinstance(e.code, int) else 1
            if not isinstance(e.code, int) and e.code is not None:
                print(e.code, file=buf)
    return code, buf.getvalue()


def self_test_repo():
    """The commands against a throwaway repository: <tmp>/main (the main checkout) and <tmp>/worktrees."""
    me = os.path.abspath(__file__)
    tmp = tempfile.mkdtemp(prefix="slots-test-")
    main = os.path.join(tmp, "main")
    wt = os.path.join(tmp, "worktrees")
    env = dict(os.environ, **{MAIN_ENV: main})

    def g(*args, cwd=main):
        return git("-c", "user.name=t", "-c", "user.email=t@t", *args, cwd=cwd)

    def run(*args, cwd=tmp):
        """The script itself, as a session runs it: (exit code, stdout + stderr)."""
        r = subprocess.run([sys.executable, "-I", me, *args], cwd=cwd, env=env, text=True, capture_output=True)
        return r.returncode, r.stdout + r.stderr

    def state():
        """The slots in use (this process's limit is the real one: free rows are left out)."""
        return {r["name"]: (r["state"], r["branch"]) for r in scan(main, wt) if r["state"] != "free"}

    def parallel(*arg_lists):
        procs = [subprocess.Popen([sys.executable, "-I", me, *a], cwd=tmp, env=env, text=True,
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT) for a in arg_lists]
        return [(p.wait(), p.stdout.read()) for p in procs]

    def branches():
        return set(g("branch", "--format=%(refname:short)").stdout.split())

    try:
        os.makedirs(main)
        g("init", "-q", "-b", "base")
        with open(os.path.join(main, "f.txt"), "w", encoding="utf-8") as f:
            f.write("x\n")
        g("add", "f.txt")
        g("commit", "-q", "-m", "first")
        # the slot limit for this test: 3 (the script reads MAX_SLOTS from its own file, so pass it through a copy)
        src = io.open(me, encoding="utf-8").read()
        assert "\nMAX_SLOTS = 8\n" in src
        me = os.path.join(tmp, "slots3.py")
        io.open(me, "w", encoding="utf-8", newline="").write(src.replace("\nMAX_SLOTS = 8\n", "\nMAX_SLOTS = 3\n"))
        os.environ[MAIN_ENV] = main  # scan() below runs in this process
        try:
            # F1: three sessions race for the slots at once: all three get one, no branch left over
            res = parallel(["add", "r/1", "--base", "base"], ["add", "r/2", "--base", "base"],
                           ["add", "r/3", "--base", "base"])
            assert all(code == 0 for code, _ in res), res
            assert sorted(state().values()) == [("taken", "r/1"), ("taken", "r/2"), ("taken", "r/3")], state()
            # all taken: exit 2, no slot-4, no branch made
            code, out = run("add", "r/4", "--base", "base")
            assert code == EXIT_ALL_TAKEN and "ask the user" in out, (code, out)
            assert "slot-4" not in state() and "r/4" not in branches(), (state(), branches())
            # slots freed by remove (merged branches: -d works) are reused; which branch got which slot is random
            held = {name: b for name, (_, b) in state().items()}
            for n in (2, 3):
                code, out = run("remove", str(n), "--delete-branch")
                assert code == 0 and held[f"slot-{n}"] not in branches(), (code, out)
            b1 = held["slot-1"]
            # two sessions race with the SAME branch name: one wins, the loser gives its slot back
            res = parallel(["add", "same", "--base", "base"], ["add", "same", "--base", "base"])
            assert sorted(code for code, _ in res) == [0, 1], res
            assert [v for v in state().values() if v[1] == "same"] == [("taken", "same")], state()
            assert len(state()) == 2, state()  # slot-1's branch + same: the loser's slot is free again
            # the branch exists already: refused before any slot is touched
            before = state()
            code, out = run("add", b1, "--base", "base")
            assert code == 1 and "exists already" in out and state() == before, (code, out, state())
            # F2: a slot folder deleted by hand (git still lists it): `stale`, and `add` frees and reuses it
            slot1 = os.path.join(wt, "slot-1")
            remove_folder(slot1)
            assert state()["slot-1"][0] == "stale", state()
            code, out = run("add", "s/1", "--base", "base")
            assert code == 0 and out.strip().endswith("slot-1"), (code, out)
            # a leftover folder with files in it (git does not know it) is skipped, and `remove` cleans it (an
            # EMPTY leftover is cleaned by `add` itself: the #63 case below)
            run("remove", "1", "--force")
            os.makedirs(slot1)
            with open(os.path.join(slot1, "left.txt"), "w", encoding="utf-8") as f:
                f.write("z\n")
            assert state()["slot-1"] == ("leftover", None), state()
            code, out = run("add", "s/2", "--base", "base")
            assert code == 0 and not out.strip().endswith("slot-1"), (code, out)
            s2 = out.strip().splitlines()[-1]
            code, out = run("remove", "1")
            assert code == 0 and not os.path.exists(slot1), (code, out)
            # F3: an unpushed, unmerged commit keeps its branch (exit 1); the slot itself goes
            with open(os.path.join(s2, "g.txt"), "w", encoding="utf-8") as f:
                f.write("y\n")
            g("add", "g.txt", cwd=s2)
            g("commit", "-q", "-m", "work", cwd=s2)
            n2 = os.path.basename(s2).removeprefix("slot-")
            code, out = run("remove", n2, "--delete-branch")
            assert code == 1 and "KEPT branch s/2" in out and "s/2" in branches(), (code, out)
            assert os.path.basename(s2) not in state(), state()
            # #63: another process holds the slot folder (a session's working directory, WinError 32): git cannot
            # remove the worktree, its contents go, the final rmdir of the empty folder fails. The worktree is
            # still unregistered, the branch still deleted, the empty folder stays as a `leftover`, and the next
            # `add` deletes it silently (and may reuse the slot)
            code, out = run("add", "h/1", "--base", "base")
            assert code == 0, (code, out)
            held = out.strip().splitlines()[-1]
            with held_folder(held):
                code, out = call(cmd_remove, argparse.Namespace(slot=int(os.path.basename(held)[5:]),
                                                                delete_branch=True, force=False))
            name = os.path.basename(held)
            assert code == 0 and "still held by another process" in out and "deleted branch h/1" in out, (code, out)
            assert "h/1" not in branches(), branches()
            assert os.path.isdir(held) and not os.listdir(held) and state()[name] == ("leftover", None), state()
            code, out = run("add", "h/2", "--base", "base")
            assert code == 0 and state()[name] == ("taken", "h/2") and out.strip().endswith(name), (code, out)
            # #63: any other failure of the folder removal stops `remove` (exit 1, said why), but the branch
            # does not depend on the folder: it is still deleted
            real_remove_folder = globals()["remove_folder"]

            def broken_remove_folder(path):  # got part of the way (the worktree's .git file), then failed on a file
                os.remove(os.path.join(path, ".git"))
                raise OSError(5, "Access is denied (test)")

            globals()["remove_folder"] = broken_remove_folder
            try:
                with held_folder(held):
                    code, out = call(cmd_remove, argparse.Namespace(slot=int(name[5:]), delete_branch=True,
                                                                    force=False))
            finally:
                globals()["remove_folder"] = real_remove_folder
            assert code == 1 and "could not remove" in out and "deleted branch h/2" in out, (code, out)
            assert "h/2" not in branches(), branches()
            run("remove", name[5:], "--force")
            # #63: a PermissionError on a folder that is NOT empty (a held file inside) is no "empty folder
            # held": it stops `remove` with exit 1 and the reason, nothing swallowed (PR #68's review, point 2)
            code, out = run("add", "h/3", "--base", "base")
            assert code == 0, (code, out)
            held = out.strip().splitlines()[-1]
            real_rmtree = shutil.rmtree

            def held_file_rmtree(*_a, **_kw):  # stops at once: everything stays, as with a file held open
                raise PermissionError(13, "The process cannot access the file (test)", held)

            shutil.rmtree = held_file_rmtree
            try:
                with held_folder(held):
                    code, out = call(cmd_remove, argparse.Namespace(slot=int(os.path.basename(held)[5:]),
                                                                    delete_branch=True, force=False))
            finally:
                shutil.rmtree = real_rmtree
            assert code == 1 and "could not remove" in out and "still held" not in out, (code, out)
            assert os.listdir(held), held
            run("remove", os.path.basename(held)[5:], "--force", "--delete-branch")
        finally:
            os.environ.pop(MAIN_ENV, None)
    finally:
        with contextlib.suppress(OSError):
            shutil.rmtree(tmp, onexc=lambda f, p, e: (os.chmod(p, 0o700), f(p))) if sys.version_info >= (3, 12) \
                else shutil.rmtree(tmp, onerror=lambda f, p, e: (os.chmod(p, 0o700), f(p)))


def self_test_retry_lock():
    """#62, deterministic (PR #68's review, point 1): git_retry against a fake git, and slots_lock held by another
    process. The race loops show the same in numbers, but no single run of them can fail reliably."""
    real_git, real_sleep = globals()["git"], time.sleep
    calls = []

    def fake_git(*args, cwd=None, check=True):
        calls.append(args)
        err = errors.pop(0) if errors else ""
        return subprocess.CompletedProcess(["git", *args], 1 if err else 0, "ok", err)

    globals()["git"], time.sleep = fake_git, lambda _s: None
    try:
        # transient errors, fewer than GIT_RETRIES: retried until git answers
        errors = ["fatal: failed to read '.git/worktrees/slot-1/locked': No such file or directory",
                  "fatal: Invalid path '/x/.git/worktrees': No such file or directory",
                  "fatal: could not create directory of '.git/worktrees/slot-1'"]
        r = git_retry("worktree", "list")
        assert r.returncode == 0 and r.stdout == "ok" and len(calls) == 4, (r, calls)
        # a transient error that never goes away: surfaced after GIT_RETRIES tries, not swallowed
        calls.clear()
        errors = ["fatal: failed to read '.git/worktrees/slot-1/locked': No such file or directory"] * 99
        try:
            git_retry("worktree", "list")
            raise AssertionError("a persistent error was swallowed")
        except SystemExit as e:
            assert "locked" in str(e) and len(calls) == GIT_RETRIES, (e, calls)
        # any other error: no retry at all
        calls.clear()
        errors = ["fatal: not a git repository"]
        try:
            git_retry("worktree", "list")
            raise AssertionError("an error was swallowed")
        except SystemExit:
            assert len(calls) == 1, calls
    finally:
        globals()["git"], time.sleep = real_git, real_sleep

    # the lock: held by another process, slots_lock waits until it is released
    me = os.path.abspath(__file__)
    tmp = tempfile.mkdtemp(prefix="slots-lock-")
    try:
        holder = subprocess.Popen(
            [sys.executable, "-I", "-c",
             "import importlib.util, sys, time\n"
             f"spec = importlib.util.spec_from_file_location('slots_holder', {me!r})\n"
             "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)\n"
             f"with m.slots_lock({tmp!r}):\n"
             "    print('held', flush=True); time.sleep(1.5)\n"],
            stdout=subprocess.PIPE, text=True)
        assert holder.stdout.readline().strip() == "held"
        t0 = time.time()
        with slots_lock(tmp):
            waited = time.time() - t0
        holder.wait()
        assert waited >= 1.0, f"slots_lock did not wait for the other process ({waited:.2f} s)"
        # and once the holder is gone, it is free at once
        t0 = time.time()
        with slots_lock(tmp):
            pass
        assert time.time() - t0 < 0.5
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def self_test():
    self_test_helpers()
    self_test_retry_lock()
    self_test_repo()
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
    r.add_argument("--delete-branch", action="store_true",
                   help="also delete the slot's local branch, if merged or on a remote (else it is kept, exit 1)")
    r.add_argument("--force", action="store_true", help="remove even with uncommitted changes")
    r.set_defaults(fn=cmd_remove)
    args = ap.parse_args()
    args.fn(args)


if __name__ == "__main__":
    main()
