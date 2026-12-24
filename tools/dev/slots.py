"""Worktree slots for parallel sessions (#17, #42): one issue = one branch = one worktree = one PR.

A slot is a reused folder NAME, `<parent of the main checkout>/worktrees/slot-N`: sccache only hits in a folder path
that was built before (tools/dev/README.md, "Why the folder name matters"). This script hands out the slots, so no
session makes up a name of its own, and warms new ones once, up front.

Usage (from the main checkout or any slot):
    python -I tools/dev/slots.py status                      # every slot: taken by which branch, prebuilt, free disk
    python -I tools/dev/slots.py add <branch> [--base REF] [--holder NAME] [--role author|review-lead]
                                                             # fetch, take the first free slot, make the branch there,
                                                             # mark the slot as this session's (.slot-owner)
    python -I tools/dev/slots.py claim <N> [--holder NAME] [--role author|review-lead] [--force]
                                                             # mark (or renew) a slot as this session's
    python -I tools/dev/slots.py prebuild [N ...]            # warm free slots never built (or the given ones)
    python -I tools/dev/slots.py remove <N> [--delete-branch] [--force] [--release-lead]
                                                             # after the merge: folder goes, name stays

`add` exit codes: 0 = done (prints the path on the last line), 1 = an error (e.g. the branch exists already),
2 = every slot is taken, 3 = too little free disk. On 2 or 3 a session does NOT make up `slot-<N+1>` and does not
poll: it asks the user (wait, free a slot, or raise the limit). `--self-test` checks the helpers, then runs the
commands against a throwaway repository (parallel `add` races included).

Slot owners (#65): `remove` refuses a slot another running session holds (exit 4, the holder named), needs `--force`
for one whose holder has ended, and never removes a slot marked `review-lead` unless the lead itself releases it
(`--release-lead`). A slot without a marker (made before #65) is removed as before. Remove only the slot you took.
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

# How many slots, and the free disk a new one needs (#42, 2026-12-18; 8 -> 16 on 2026-12-19, #65: parallel and
# nested sessions ran out of slots). A slot's target/ grows to ~10-15 GB (README, "How many slots"); on 2026-12-19 all
# worktrees together used 15.2 GB with 416 GB free, and MIN_FREE_GB still stops a new slot on a full drive. The CPU
# is the real limit: every cargo build uses all cores, and several sessions building at once slow each other down
# (README, "How many slots").
MAX_SLOTS = 16
MIN_FREE_GB = 50
WARN_FREE_GB = 100  # below it `status` and `add` say so: the owner wants to know (2026-12-24)

EXIT_ERROR = 1
EXIT_ALL_TAKEN = 2
EXIT_LOW_DISK = 3

# What a session builds, so a prebuilt slot has every library crate in sccache for its path: the server binary
# (the launcher script, `cargo xtask dev`) and every test target (CI's `nextest run --workspace`, the data tests).
# Binaries and test executables are never cached (sccache: crate-type bin): only their link remains per session.
PREBUILD = [
    ["cargo", "build", "--profile", "fasttest", "-p", "flyff-server", "--bin", "flyff"],
    ["cargo", "test", "--profile", "fasttest", "--workspace", "--no-run"],
]

SLOT_NAME = re.compile(r"^slot-(\d+)$")

# Tests only (--self-test): a throwaway repository's main checkout instead of the one this file lives in.
MAIN_ENV = "SLOTS_TEST_MAIN_CHECKOUT"
# Tests only: this many GB free instead of the real drive's (a CI runner had 83, #207).
FREE_ENV = "SLOTS_TEST_FREE_GB"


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
    if os.environ.get(FREE_ENV):
        return float(os.environ[FREE_ENV])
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
    A leftover with files in it is left to `remove N`: it may hold someone's work. That includes a held slot's
    `.slot-owner` (#65): the marker inside the folder is what keeps a live holder's folder from going here. Keep
    this an `os.rmdir` (empty folders only), never an rmtree."""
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


# ------------------------------------------------------------------ slot owners (#65)
# Who holds a slot. `add` writes OWNER_FILE into the slot (git-ignored): the holder's name and role, the pid of the
# session's own long-lived process (the nearest `claude` ancestor: a session's shell and this script come and go per
# command), that process's start time (so a reused pid does not count as the holder) and timestamps. `remove` reads
# it: a slot held by another running session is refused, a dead holder's slot needs --force, and a slot marked
# `review-lead` is never removed by anyone but the lead itself (`--release-lead`), --force or not. On 2026-12-18 an
# author session removed the lead's slot after promising not to; a rule in prose was not enough (#65).
OWNER_FILE = ".slot-owner"
LEAD = "review-lead"
ROLES = ("author", LEAD)
# Tests, or a session run outside Claude: the pid that holds the slot ("none" = no pid; liveness by timestamp).
SESSION_PID_ENV = "SLOTS_SESSION_PID"
SESSION_EXES = {"claude.exe", "claude"}
# A marker without a pid (no `claude` ancestor found) counts as live this long after it was written or renewed.
PIDLESS_HOURS = 12
EXIT_HELD = 4


def process_table():
    """{pid: (parent pid, executable name)} of every process, or {} where it cannot be read."""
    table = {}
    if os.name == "nt":
        import ctypes
        import ctypes.wintypes as w

        class Entry(ctypes.Structure):
            _fields_ = [("dwSize", w.DWORD), ("cntUsage", w.DWORD), ("th32ProcessID", w.DWORD),
                        ("th32DefaultHeapID", ctypes.c_size_t), ("th32ModuleID", w.DWORD), ("cntThreads", w.DWORD),
                        ("th32ParentProcessID", w.DWORD), ("pcPriClassBase", ctypes.c_long), ("dwFlags", w.DWORD),
                        ("szExeFile", ctypes.c_wchar * 260)]

        k = ctypes.WinDLL("kernel32", use_last_error=True)
        k.CreateToolhelp32Snapshot.restype = w.HANDLE
        snap = k.CreateToolhelp32Snapshot(2, 0)  # TH32CS_SNAPPROCESS
        if not snap or snap == w.HANDLE(-1).value:
            return table
        try:
            e = Entry()
            e.dwSize = ctypes.sizeof(Entry)
            ok = k.Process32FirstW(snap, ctypes.byref(e))
            while ok:
                table[e.th32ProcessID] = (e.th32ParentProcessID, e.szExeFile)
                ok = k.Process32NextW(snap, ctypes.byref(e))
        finally:
            k.CloseHandle(snap)
        return table
    with contextlib.suppress(OSError):
        for d in os.listdir("/proc"):
            if not d.isdigit():
                continue
            with contextlib.suppress(OSError, ValueError, IndexError):
                with open(f"/proc/{d}/stat", encoding="utf-8", errors="replace") as f:
                    stat = f.read()
                name = stat[stat.index("(") + 1:stat.rindex(")")]
                table[int(d)] = (int(stat[stat.rindex(")") + 2:].split()[1]), name)
    return table


def process_started(pid):
    """(running, start time or None). Start time: an opaque number that differs when the pid is reused."""
    if not pid or pid <= 0:
        return False, None
    if os.name == "nt":
        import ctypes
        import ctypes.wintypes as w
        k = ctypes.WinDLL("kernel32", use_last_error=True)
        k.OpenProcess.restype = w.HANDLE
        h = k.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not h:
            # 5 = access denied: it exists (another user's or an elevated process); anything else: gone
            return ctypes.get_last_error() == 5, None
        try:
            code = w.DWORD()
            if k.GetExitCodeProcess(h, ctypes.byref(code)) and code.value != 259:  # STILL_ACTIVE
                return False, None
            c, x, kt, u = w.FILETIME(), w.FILETIME(), w.FILETIME(), w.FILETIME()
            if k.GetProcessTimes(h, ctypes.byref(c), ctypes.byref(x), ctypes.byref(kt), ctypes.byref(u)):
                return True, (c.dwHighDateTime << 32) | c.dwLowDateTime
            return True, None
        finally:
            k.CloseHandle(h)
    try:
        with open(f"/proc/{pid}/stat", encoding="utf-8", errors="replace") as f:
            stat = f.read()
        return True, int(stat[stat.rindex(")") + 2:].split()[19])  # field 22: starttime
    except (OSError, ValueError, IndexError):
        pass
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False, None
    except PermissionError:
        return True, None
    except OSError:
        return False, None
    return True, None


def session_pid():
    """The pid of this session's own long-lived process: SLOTS_SESSION_PID if set, else the nearest `claude`
    ancestor of this process, else None."""
    env = os.environ.get(SESSION_PID_ENV)
    if env is not None:
        # a test hook: it decides who the caller is, so it also passes the owner check. Never set it in a session
        if env.strip().lower() in ("", "none"):
            return None
        try:
            pid = int(env)
        except ValueError:
            pid = 0
        if pid <= 0:
            sys.exit(f"{SESSION_PID_ENV}={env!r} is not a pid (a positive number, or `none`)")
        return pid
    table = process_table()
    pid, seen = os.getpid(), set()
    while pid in table and pid not in seen:
        seen.add(pid)
        parent, name = table[pid]
        if pid != os.getpid() and name.lower() in SESSION_EXES:
            return pid
        pid = parent
    return None


def now_iso():
    return datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0).isoformat()


def owner_path(slot_path):
    return os.path.join(slot_path, OWNER_FILE)


def read_owner(slot_path):
    """The slot's marker, None when it has none. An unreadable marker still counts as held (by an unknown,
    ended holder): it needs --force, and --force never passes one that mentions the lead."""
    try:
        with open(owner_path(slot_path), encoding="utf-8") as f:
            raw = f.read()
    except FileNotFoundError:
        return None
    except OSError as e:
        raw = str(e)
    try:
        m = json.loads(raw)
        if isinstance(m, dict) and isinstance(m.get("holder"), str):
            return m
    except ValueError:
        pass
    return {"holder": "(unreadable marker)", "role": LEAD if LEAD in raw else "author", "pid": None,
            "started": None, "renewed": None}


def write_owner(slot_path, holder, role, pid, branch):
    old = read_owner(slot_path) or {}
    running, started = process_started(pid) if pid else (False, None)
    m = {"holder": holder, "role": role, "pid": pid, "started": started if running else None, "branch": branch,
         "since": old.get("since") if old.get("pid") == pid and old.get("since") else now_iso(),
         "renewed": now_iso()}
    tmp = owner_path(slot_path) + ".tmp"
    with open(tmp, "w", encoding="utf-8", newline="") as f:
        json.dump(m, f, indent=2, sort_keys=True)
        f.write("\n")
    os.replace(tmp, owner_path(slot_path))
    return m


def holder_alive(m, now=None):
    """A marker with a pid: alive while that process runs (and is the same process: start time). Without a pid:
    alive for PIDLESS_HOURS after it was written or last renewed (`claim`). When either start time is unknown
    (not readable, e.g. another user's process) a running pid counts as alive: the safe side, but then a reused
    pid is not told apart from the holder (PR #76's review)."""
    if m.get("pid"):
        running, started = process_started(m["pid"])
        return running and (m.get("started") is None or started is None or started == m["started"])
    try:
        renewed = datetime.datetime.fromisoformat(m.get("renewed") or "")
    except (TypeError, ValueError):
        return False
    now = now or datetime.datetime.now(datetime.timezone.utc)
    return now - renewed < datetime.timedelta(hours=PIDLESS_HOURS)


def is_mine(m, holder=None):
    """Whether the caller holds the slot: the same session process; for a marker without a pid, the same holder
    name (`--holder`)."""
    if m.get("pid"):
        me = session_pid()
        return me == m["pid"] and holder_alive(m)
    return holder is not None and holder == m.get("holder")


def describe(m):
    alive = holder_alive(m)
    pid = f"pid {m['pid']} {'running' if alive else 'ended'}" if m.get("pid") else \
        f"no pid, {'renewed recently' if alive else 'not renewed for ' + str(PIDLESS_HOURS) + ' h'}"
    return f"{m.get('holder')} ({m.get('role') or 'author'}, {pid}, since {m.get('since') or '?'})"


def owner_refusal(m, *, holder=None, force=False, release_lead=False):
    """Why the caller may not remove (or take over) a slot with this marker, or None when it may."""
    if m is None:
        return None  # older slots, no marker: today's behaviour
    mine = is_mine(m, holder)
    if m.get("role") == LEAD:
        if mine and release_lead:
            return None
        if mine:
            return (f"this is your own review-lead slot ({describe(m)}): release it with --release-lead")
        return (f"this is the review lead's slot ({describe(m)}): no other session removes it, not even with "
                f"--force. Only the lead releases it (`remove N --release-lead` from its own session); if the lead "
                f"is gone for good, the user deletes {OWNER_FILE} in the slot by hand.")
    if mine:
        return None
    if holder_alive(m):
        return (f"held by a running session: {describe(m)}. Remove only the slot you took yourself; "
                f"ask the user if this one must go.")
    if not force:
        return (f"held by {describe(m)}, whose session has ended. --force removes it (check first that its "
                f"branch is pushed or merged).")
    return None


# ------------------------------------------------------------------ commands
def disk_warning(gb):
    """The line for a drive that gets full, or None."""
    if gb >= WARN_FREE_GB:
        return None
    return (f"NOTE: only {gb:.0f} GB free on the worktrees' drive (under {WARN_FREE_GB}): tell the user. A slot takes 10 to 15 GB, "
            f"and up to 11 more under .breaks if it runs break sets")


def cmd_status(_args):
    main = main_checkout()
    wt = worktrees_dir(main)
    rows = scan(main, wt)
    rec = load_records(wt)
    print(f"slots in {wt} (limit {MAX_SLOTS}; a new one needs {MIN_FREE_GB} GB free, {free_gb(wt):.0f} GB free now)")
    if disk_warning(free_gb(wt)):
        print(disk_warning(free_gb(wt)))
    for r in rows:
        pre = rec.get(r["name"])
        warm = f"prebuilt {pre['date']} ({pre['seconds']} s)" if pre else ""
        who = r["branch"] or ""
        flag = "  OVER THE LIMIT" if r["over_limit"] else ""
        m = read_owner(r["path"]) if r["state"] in ("taken", "leftover") else None
        holder = f"held by {describe(m)}" if m else ("no owner marker" if r["state"] == "taken" else "")
        print(f"  {r['name']:<8} {r['state']:<9} {who:<40} {warm}{flag}")
        if holder:
            print(f"           {holder}")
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
            if got:  # marked inside the lock: `remove` checks under it too, so it never sees the slot unmarked
                owner = write_owner(slot["path"], args.holder or args.branch, args.role, session_pid(), args.branch)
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
    if not owner["pid"]:
        print(f"note: no session process found (no `claude` ancestor, {SESSION_PID_ENV} unset): the slot counts as "
              f"held for {PIDLESS_HOURS} h; renew it with `claim {slot['n']} --holder {owner['holder']}`")
    if slot["name"] not in load_records(wt):
        print(f"note: {slot['name']} was never prebuilt here: its first build is slow once (~5-7 min)")
    if disk_warning(gb):
        print(disk_warning(gb))
    print(slot["path"])  # always the last line, on stdout like the notes: callers take it from there


def cmd_claim(args):
    """Mark a slot as this session's, or renew its marker: the lead marking the slot it runs from, a session
    whose slot predates #65, or a holder without a pid renewing. Another session's marker is not taken over while
    its holder runs; an ended holder's only with --force; a review lead's only by a new review lead (--role
    review-lead --force)."""
    main = main_checkout()
    wt = worktrees_dir(main)
    r = next((r for r in scan(main, wt) if r["n"] == args.slot), None)
    if not r or r["state"] != "taken":
        sys.exit(f"slot-{args.slot} is not a worktree in use (`status`): only a taken slot can be claimed")
    with slots_lock(wt):
        m = read_owner(r["path"])
        if m and not is_mine(m, args.holder):
            if m.get("role") == LEAD and not (args.role == LEAD and args.force and not holder_alive(m)):
                print(f"refused: slot-{args.slot} is the review lead's slot ({describe(m)}). Only a new review "
                      f"lead takes over an ended lead's slot (--role {LEAD} --force).", file=sys.stderr)
                sys.exit(EXIT_HELD)
            if m.get("role") != LEAD and holder_alive(m):
                print(f"refused: slot-{args.slot} is held by a running session: {describe(m)}", file=sys.stderr)
                sys.exit(EXIT_HELD)
            if m.get("role") != LEAD and not args.force:
                print(f"refused: slot-{args.slot} is held by {describe(m)}, whose session has ended: --force takes "
                      f"it over", file=sys.stderr)
                sys.exit(EXIT_HELD)
        holder = args.holder or (m["holder"] if m and is_mine(m, args.holder) else r["branch"])
        m = write_owner(r["path"], holder, args.role, session_pid(), r["branch"])
    print(f"slot-{args.slot} held by {describe(m)}")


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
    # the branch does not depend on the folder: whatever happens to the folder, the branch is still deleted (#63).
    # Only a folder error is caught: a lock timeout or a failing git stops here (PR #68's review, point 3)
    failed = None
    try:
        with slots_lock(wt):
            # #65: who holds it, under the same lock as `add` writing its marker (PR #76's review), before
            # anything is touched; a slot without a marker (older slots) goes as before
            m = read_owner(r["path"]) if r["state"] in ("taken", "leftover") else None
            why = owner_refusal(m, holder=getattr(args, "holder", None), force=args.force,
                                release_lead=getattr(args, "release_lead", False))
            if why:
                print(f"refused: {r['name']} ({r['branch'] or r['state']}) is not removed: {why}", file=sys.stderr)
                sys.exit(EXIT_HELD)
            if r["state"] == "taken":
                dirty = "\n".join(line for line in git("status", "--porcelain", cwd=r["path"]).stdout.splitlines()
                                  if line[3:].strip('"') not in (OWNER_FILE, OWNER_FILE + ".tmp")).strip()
                if dirty and not args.force:
                    sys.exit(f"{r['name']} has uncommitted changes (--force throws them away):\n{dirty}")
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
    assert disk_warning(WARN_FREE_GB) is None and "only 99 GB free" in disk_warning(99.4)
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
    # the limit (#65, 2026-12-19: 8 -> 16; README "How many slots")
    assert MAX_SLOTS == 16, MAX_SLOTS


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
    # every command below runs as one session (this process), unless a case says otherwise (run_as)
    env = dict(os.environ, **{MAIN_ENV: main, SESSION_PID_ENV: str(os.getpid()), FREE_ENV: "500"})

    def run_as(pid, *args):
        """The script as another session (pid: its session process) would run it."""
        r = subprocess.run([sys.executable, "-I", me, *args], cwd=tmp, env=dict(env, **{SESSION_PID_ENV: str(pid)}),
                           text=True, capture_output=True)
        return r.returncode, r.stdout + r.stderr

    def sleeper():
        """A stand-in for another session's process: alive until killed."""
        return subprocess.Popen([sys.executable, "-I", "-c", "import time; time.sleep(600)"])

    def end(p):
        p.kill()
        p.wait()

    def g(*args, cwd=main):
        return git("-c", "user.name=t", "-c", "user.email=t@t", *args, cwd=cwd)

    def run(*args, cwd=tmp, free="500"):
        """The script itself, as a session runs it: (exit code, stdout + stderr). `free`: GB free on the drive (never the real
        one: a CI runner with 83 GB failed here, #207)."""
        r = subprocess.run([sys.executable, "-I", me, *args], cwd=cwd, env=dict(env, **{FREE_ENV: free}), text=True,
                           capture_output=True)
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
        limit = re.compile(r"\nMAX_SLOTS = \d+\n")
        assert len(limit.findall(src)) == 1, limit.findall(src)
        me = os.path.join(tmp, "slots3.py")
        io.open(me, "w", encoding="utf-8", newline="").write(limit.sub("\nMAX_SLOTS = 3\n", src))
        os.environ[MAIN_ENV] = main  # scan() below runs in this process
        old_pid_env = os.environ.get(SESSION_PID_ENV)
        os.environ[SESSION_PID_ENV] = str(os.getpid())  # and so does cmd_remove through call()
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
            # the free disk: a note under 100 GB in `status` and `add`, whose last line stays the path; none under 50 GB
            for free, note in (("101", False), ("99", True)):
                code, out = run("status", free=free)
                assert code == 0 and ("NOTE: only 99 GB free" in out) == note and f"{free} GB free now" in out, (code, out)
                code, out = run("add", f"d/{free}", "--base", "base", free=free)
                assert code == 0 and ("NOTE: only 99 GB free" in out) == note, (code, out)
                path = out.strip().splitlines()[-1]
                assert os.path.isdir(path) and os.path.basename(path).startswith("slot-"), out
                code, out = run("remove", os.path.basename(path)[5:], "--delete-branch")
                assert code == 0, (code, out)
            code, out = run("add", "d/49", "--base", "base", free="49")
            assert code == EXIT_LOW_DISK and "only 49 GB free" in out and "d/49" not in branches(), (code, out)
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
            self_test_owners(run, run_as, sleeper, end, state, branches, wt)
        finally:
            os.environ.pop(MAIN_ENV, None)
            if old_pid_env is None:
                os.environ.pop(SESSION_PID_ENV, None)
            else:
                os.environ[SESSION_PID_ENV] = old_pid_env
    finally:
        with contextlib.suppress(OSError):
            shutil.rmtree(tmp, onexc=lambda f, p, e: (os.chmod(p, 0o700), f(p))) if sys.version_info >= (3, 12) \
                else shutil.rmtree(tmp, onerror=lambda f, p, e: (os.chmod(p, 0o700), f(p)))


def self_test_owner_helpers():
    """#65: liveness and refusals on markers made by hand."""
    now = datetime.datetime.now(datetime.timezone.utc)
    hours = datetime.timedelta(hours=PIDLESS_HOURS)
    # without a pid: alive while renewed recently
    assert holder_alive({"pid": None, "renewed": now.isoformat()})
    assert not holder_alive({"pid": None, "renewed": (now - hours - hours / 10).isoformat()})
    assert not holder_alive({"pid": None, "renewed": None})
    # with a pid: alive while that very process runs; a reused pid (another start time) is not the holder
    running, started = process_started(os.getpid())
    assert running, "this process does not look alive"
    assert holder_alive({"pid": os.getpid(), "started": started})
    if started is not None:
        assert not holder_alive({"pid": os.getpid(), "started": started + 1})
    p = subprocess.Popen([sys.executable, "-I", "-c", "pass"])
    p.wait()
    assert not process_started(p.pid)[0] or p.pid == os.getpid(), "an ended process looks alive"
    # the session pid comes from SLOTS_SESSION_PID when set ("none": no pid)
    old = os.environ.get(SESSION_PID_ENV)
    try:
        os.environ[SESSION_PID_ENV] = "1234"
        assert session_pid() == 1234
        os.environ[SESSION_PID_ENV] = "none"
        assert session_pid() is None
        for bad in ("abc", "-3", "0"):  # a clear stop, no traceback, no pid made up
            os.environ[SESSION_PID_ENV] = bad
            try:
                session_pid()
                raise AssertionError(f"{SESSION_PID_ENV}={bad!r} was accepted")
            except SystemExit as e:
                assert "is not a pid" in str(e), e
    finally:
        os.environ.pop(SESSION_PID_ENV, None) if old is None else os.environ.__setitem__(SESSION_PID_ENV, old)
    # an unreadable marker still holds the slot: --force for an ordinary one, never for one naming the lead
    tmp = tempfile.mkdtemp(prefix="slots-owner-")
    try:
        with open(owner_path(tmp), "w", encoding="utf-8") as f:
            f.write("{not json")
        m = read_owner(tmp)
        assert m["role"] == "author" and owner_refusal(m) and owner_refusal(m, force=True) is None, m
        with open(owner_path(tmp), "w", encoding="utf-8") as f:
            f.write('{"role": "review-lead", broken')
        m = read_owner(tmp)
        assert m["role"] == LEAD and owner_refusal(m, force=True, release_lead=True), m
        assert read_owner(os.path.join(tmp, "nowhere")) is None
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def self_test_owners(run, run_as, sleeper, end, state, branches, wt):
    """#65 against the throwaway repository: who may remove (or claim) a slot."""
    def slot_of(out):
        path = out.strip().splitlines()[-1]
        return path, os.path.basename(path)[5:]

    for name in list(state()):  # start with no slot in use
        run("remove", name[5:], "--force")
    assert state() == {}, state()
    other, lead, bystander = sleeper(), sleeper(), sleeper()
    try:
        # `add` writes the marker: holder, role, the session's pid and its start time
        code, out = run_as(other.pid, "add", "o/1", "--base", "base", "--holder", "author-of-o1")
        assert code == 0, (code, out)
        path, n = slot_of(out)
        m = read_owner(path)
        assert (m["holder"], m["role"], m["pid"], m["branch"]) == ("author-of-o1", "author", other.pid, "o/1"), m
        assert m["started"] is not None or os.name != "nt", m
        # `status` names the holder
        code, out = run("status")
        assert code == 0 and f"held by author-of-o1 (author, pid {other.pid} running" in out, out
        # a running holder: refused for another session, --force or not; the holder is named, nothing is touched
        for extra in ([], ["--force"]):
            code, out = run("remove", n, "--delete-branch", *extra)
            assert code == EXIT_HELD and "author-of-o1" in out and "running" in out, (extra, code, out)
            assert state()[f"slot-{n}"] == ("taken", "o/1") and "o/1" in branches(), state()
        code, out = run("claim", n, "--force")
        assert code == EXIT_HELD and "running" in out, (code, out)
        # the holder removes its own slot (its marker is not "uncommitted work": no --force needed)
        code, out = run_as(other.pid, "remove", n, "--delete-branch")
        assert code == 0 and f"slot-{n}" not in state() and "o/1" not in branches(), (code, out)
        # an ended holder: refused without --force, removed with it
        code, out = run_as(other.pid, "add", "o/2", "--base", "base")
        path, n = slot_of(out)
        end(other)
        code, out = run("remove", n, "--delete-branch")
        assert code == EXIT_HELD and "ended" in out and "--force" in out, (code, out)
        assert state()[f"slot-{n}"] == ("taken", "o/2"), state()
        code, out = run("remove", n, "--force", "--delete-branch")
        assert code == 0 and f"slot-{n}" not in state() and "o/2" not in branches(), (code, out)
        # the review lead's slot: refused for every other session, running or ended, whatever the flags
        code, out = run_as(lead.pid, "add", "l/1", "--base", "base", "--holder", "lead", "--role", LEAD)
        assert code == 0, (code, out)
        path, n = slot_of(out)
        for extra in ([], ["--force"], ["--release-lead"], ["--force", "--release-lead"]):
            code, out = run("remove", n, *extra)
            assert code == EXIT_HELD and "review lead's slot" in out, (extra, code, out)
        # the lead itself: only with --release-lead
        code, out = run_as(lead.pid, "remove", n)
        assert code == EXIT_HELD and "--release-lead" in out, (code, out)
        end(lead)
        for extra in ([], ["--force"], ["--force", "--release-lead"]):
            code, out = run("remove", n, *extra)
            assert code == EXIT_HELD and "review lead's slot" in out, (extra, code, out)
        assert state()[f"slot-{n}"] == ("taken", "l/1"), state()
        # an ended lead's slot: not taken over as an author, nor by a lead without --force; a new lead with it
        for extra in (["--force"], ["--role", LEAD]):
            code, out = run("claim", n, *extra)
            assert code == EXIT_HELD and "review lead's slot" in out, (extra, code, out)
        code, out = run("claim", n, "--role", LEAD, "--force", "--holder", "lead-2")
        assert code == 0 and "lead-2" in out, (code, out)
        code, out = run("remove", n, "--release-lead", "--delete-branch")
        assert code == 0 and f"slot-{n}" not in state(), (code, out)
        # a slot without a marker (made before #65): today's behaviour, also for another session
        code, out = run("add", "o/3", "--base", "base")
        path, n = slot_of(out)
        os.remove(owner_path(path))
        code, out = run("status")
        assert "no owner marker" in out, out
        code, out = run_as(bystander.pid, "remove", n, "--delete-branch")
        assert code == 0 and f"slot-{n}" not in state(), (code, out)
        # a marker without a pid (no session process found): held while renewed, released by its holder name
        code, out = run_as("none", "add", "o/4", "--base", "base", "--holder", "human")
        assert code == 0 and "no session process found" in out, (code, out)
        path, n = slot_of(out)
        code, out = run("remove", n)
        assert code == EXIT_HELD and "renewed recently" in out, (code, out)
        code, out = run_as("none", "claim", n, "--holder", "human")
        assert code == 0 and "human" in out, (code, out)
        code, out = run_as("none", "remove", n, "--holder", "human", "--delete-branch")
        assert code == 0 and f"slot-{n}" not in state(), (code, out)
        # a leftover (a folder git no longer knows) holding a live holder's marker: the empty-leftover cleanup of
        # `add` and `remove` keeps it (the marker makes it non-empty), and `remove N` of it is refused (PR #76's
        # review, point 1)
        left = os.path.join(wt, "slot-3")
        os.makedirs(left)
        bystander_m = None
        os.environ[SESSION_PID_ENV] = str(bystander.pid)
        try:
            bystander_m = write_owner(left, "lost-but-alive", "author", session_pid(), "gone/1")
        finally:
            os.environ[SESSION_PID_ENV] = str(os.getpid())
        assert state()["slot-3"] == ("leftover", None) and bystander_m["pid"] == bystander.pid, state()
        code, out = run("add", "o/5", "--base", "base")
        assert code == 0 and not out.strip().endswith("slot-3"), (code, out)
        _, n5 = slot_of(out)
        code, out = run("remove", n5, "--delete-branch")
        assert code == 0, (code, out)
        assert os.path.isfile(owner_path(left)) and state()["slot-3"] == ("leftover", None), state()
        code, out = run("remove", "3")
        assert code == EXIT_HELD and "lost-but-alive" in out and os.path.isfile(owner_path(left)), (code, out)
        code, out = run_as(bystander.pid, "remove", "3")
        assert code == 0 and "slot-3" not in state() and not os.path.exists(left), (code, out, state())
    finally:
        for p in (other, lead, bystander):
            if p.poll() is None:
                end(p)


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
    self_test_owner_helpers()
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
    a.add_argument("--holder", help="who holds the slot (default: the branch name)")
    a.add_argument("--role", choices=ROLES, default="author")
    a.set_defaults(fn=cmd_add)
    c = sub.add_parser("claim")
    c.add_argument("slot", type=int)
    c.add_argument("--holder", help="who holds the slot (default: the current holder if it is you, else the branch)")
    c.add_argument("--role", choices=ROLES, default="author")
    c.add_argument("--force", action="store_true", help="take over a slot whose holder's session has ended")
    c.set_defaults(fn=cmd_claim)
    p = sub.add_parser("prebuild")
    p.add_argument("slots", nargs="*", type=int, help="slot numbers (default: every free slot never prebuilt)")
    p.add_argument("--base", default="origin/vs19-base")
    p.set_defaults(fn=cmd_prebuild)
    r = sub.add_parser("remove")
    r.add_argument("slot", type=int)
    r.add_argument("--delete-branch", action="store_true",
                   help="also delete the slot's local branch, if merged or on a remote (else it is kept, exit 1)")
    r.add_argument("--force", action="store_true",
                   help="remove even with uncommitted changes, or a slot whose holder's session has ended (never a "
                        "running holder's, never the review lead's)")
    r.add_argument("--release-lead", action="store_true",
                   help="the review lead releasing its own slot (only from the lead's own session)")
    r.add_argument("--holder", help="your holder name, for a marker without a pid (see `status`)")
    r.set_defaults(fn=cmd_remove)
    args = ap.parse_args()
    args.fn(args)


if __name__ == "__main__":
    main()
