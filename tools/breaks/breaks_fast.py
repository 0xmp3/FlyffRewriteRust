"""Break driver, the engine (issues #21, #77, #130): ONE build for all chosen sets, each break toggled at runtime.

Command line and rules: README.md. The sets live in sets/<test file>.py (SETS: name -> (test file, test filter,
[(break name, path, old, new)])).

Every chosen break is applied AT ONCE, each behind a guard `crate::ours_brk("bNN")` (true only when the env var
OURS_BREAK == "bNN"); the helper is appended to the crate root (src/lib.rs) of each touched crate. One build, then
the source files are put back at once: the built test program holds the breaks, so the runs do not need them in the
checkout. Then each test runs once with OURS_BREAK unset (its baseline: must be GREEN) and once per break. The actor
runs the server in-process, so the env var reaches it. How many run at once follows the machine's load (load.py).

How a break becomes a guard (functions.py): the function it changes starts with

    if crate::ours_brk("bNN") { return { <the whole body, with the break's exact replacement> }; }

and goes on unchanged. The broken body is the function as a hand-made break would leave it, so any change inside one
function works (a removed `let`, a struct field, a match arm), and breaks on the same lines never meet. A changed
constant gets a twin instead, and every use of it picks one of the two (consts.py). `@BRK` in a new text (the written
guards of older sets) stands for `true`.

Rebuild mode (one build per break) is left for what is not inside a function: a file outside a Rust crate (Lua), a
table, a `const fn`. More than MAX_REBUILDS of them do not run unless --rebuild says so: they once turned 15
minutes into 2.7 hours without a word.

Where it builds (issue #77): its OWN incremental target, worktrees/.breaks/<slot-N>, outside the slot
(BREAKS_TARGET=shared = the checkout's own target/ as before #77; BREAKS_INCREMENTAL=0 = non-incremental).
The checkout's own build is never dirtied, and the next PR in the same slot starts from a warm target.
"""
import collections, io, json, os, re, shutil, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import consts, functions, load  # noqa: E402

TEST_FAILED = 101  # the test program's own exit code for a failed test
MAX_REBUILDS = 5  # more breaks than this in rebuild mode: not run without --rebuild
BUILD_TRIES = 6  # guards that do not compile leave the build; then it is tried again
HELPER_TAG = "// ours: break driver helper (tools/breaks/breaks_fast.py), removed after the run"
HELPER = (
    "\n" + HELPER_TAG + "\n"
    "#[doc(hidden)]\n"
    "#[allow(dead_code, missing_docs)]\n"
    "pub fn ours_brk(id: &str) -> bool {\n"
    "    static ON: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();\n"
    "    ON.get_or_init(|| std::env::var(\"OURS_BREAK\").ok()).as_deref() == Some(id)\n"
    "}\n"
)


def norm(path):
    return os.path.normcase(os.path.abspath(path))


def crate_root(path):
    d = os.path.dirname(path)
    while len(d) > 3:
        if os.path.isfile(os.path.join(d, "Cargo.toml")):
            lib = os.path.join(d, "src", "lib.rs").replace("\\", "/")
            return lib if os.path.isfile(lib) else None
        d = os.path.dirname(d)
    return None


def line_kind(src, pos):
    ls = src.rfind("\n", 0, pos) + 1
    line = src[ls: src.find("\n", pos) if src.find("\n", pos) >= 0 else len(src)].lstrip()
    return re.match(r"(pub(\([^)]*\))?\s+)?(const|static)\s", line) is not None


# ---------------------------------------------------------------- planning
class Brk:
    def __init__(self, idx, name, path, old, new, set_name="", test=None):
        self.idx, self.name, self.path, self.old, self.new = idx, name, path, old, new
        self.set, self.test = set_name, test  # test: (test file, test filter)
        self.id = f"b{idx:02d}"
        self.mode = None  # "body" | "const" | "rebuild"
        self.why = ""

    def rebuild(self, why):
        self.mode, self.why = "rebuild", why


def plan(breaks, files):
    """Classify every break. files: path -> original text (filled here). Returns path -> [(where the guard goes, its
    text, break)] in file order."""
    out = collections.defaultdict(list)
    bodies = {}
    for b in breaks:
        if b.mode == "rebuild":
            continue
        if not b.path.endswith(".rs"):
            b.rebuild("not a Rust file")
            continue
        if b.path not in files:
            files[b.path] = io.open(b.path, encoding="utf-8", newline="").read()
            bodies[b.path] = functions.bodies(files[b.path])
        src = files[b.path]
        n = src.count(b.old)
        if n != 1:
            raise SystemExit(f"{b.set} / {b.name}: anchor found {n} times")
        if crate_root(b.path) is None:
            b.rebuild("no src/lib.rs crate root")
            continue
        a = src.index(b.old)
        if line_kind(src, a):
            b.rebuild("const / static")
            continue
        new = b.new.replace("@BRK", "true")
        found = functions.broken_body(bodies[b.path], src, a, b.old, new)
        if found is None:
            b.rebuild("not inside one function")
            continue
        b.mode = "body"
        out[b.path].append((found[0], f" if {guard(b)} {{ return {{{found[1]}}}; }}", b))
    return {p: sorted(g, key=lambda x: (x[0], x[2].idx)) for p, g in out.items()}


def guard(b):
    return f'crate::ours_brk("{b.id}")'


def build_text(src, inserts):
    """Apply the guards; return (text, [(line_from, line_to, [break])])."""
    out, spans, pos, line = [], [], 0, 1
    for at, text, b in inserts:
        out += [src[pos:at], text]
        line += src.count("\n", pos, at)
        spans.append((line, line + text.count("\n"), [b]))
        line += text.count("\n")
        pos = at
    out.append(src[pos:])
    return "".join(out), spans


# ---------------------------------------------------------------- running
MIN_FREE_GB = 50  # below this, --clean runs by itself before a build (the slots' own limit, tools/dev/slots.py)


def breaks_home(root):
    """`<...>\\worktrees\\.breaks`: the driver's targets, one per checkout folder, OUTSIDE the checkouts."""
    parent = os.path.dirname(os.path.normpath(root))
    base = parent if os.path.basename(parent).lower() == "worktrees" else os.path.join(parent, "worktrees")
    return os.path.join(base, ".breaks")


def own_target(root):
    """The driver's own target dir (issue #77), or None for the checkout's own `target/`.

    BREAKS_TARGET=own (default) | shared (the way before #77). Its own target, `worktrees\\.breaks\\<slot-N>`:
      - the guarded builds never dirty the checkout's own build (restore() puts the mtimes back);
      - incremental (BREAKS_INCREMENTAL=0 turns it off): a set's guards rebuild flyff-game in ~1 min, not 5;
      - outside the slot, so it outlives `slots.py remove`: the next PR in that slot starts warm (one slot
        folder = one session at a time, so no two runs share it). `--clean` removes the ones of slots that do
        not exist now; it runs by itself when the drive has under MIN_FREE_GB free."""
    if os.environ.get("BREAKS_TARGET", "own") == "shared":
        return None
    return os.path.join(breaks_home(root), os.path.basename(os.path.normpath(root))).replace("\\", "/")


def cargo_env(root=None):
    env = dict(os.environ)
    env.pop("OURS_BREAK", None)
    env.pop("OURS_ALLOW_SKIP", None)  # a skipped test passes: every break would read GREEN
    tgt = own_target(root) if root else None
    # said either way: left out, cargo's default and the slots' config would decide, and both are incremental (#200)
    env["CARGO_INCREMENTAL"] = "0"
    if tgt:
        env["CARGO_TARGET_DIR"] = tgt
        if os.environ.get("BREAKS_INCREMENTAL", "1") == "1":
            env["CARGO_INCREMENTAL"] = "1"
            env["SCCACHE_ALLOW_INCREMENTAL"] = "1"  # sccache refuses incremental builds without it
    return env


ORPHAN_DAYS = 7  # a target whose slot is gone and that no run used for this long is removed at the next run


def target_checkout(path, name, home):
    """The checkout a driver target belongs to: the path its `.last-run` names (any BREAKS_ROOT), else the
    folder of that name beside `.breaks` (the main checkout one level further up)."""
    stamp = os.path.join(path, ".last-run")
    if os.path.isfile(stamp):
        first = io.open(stamp, encoding="utf-8", errors="replace").read().splitlines()[:1]
        if first and first[0].startswith("checkout "):
            return first[0][len("checkout "):].strip()
    if name.lower() == "flyffrewriterust":
        return os.path.join(os.path.dirname(os.path.dirname(home)), name)
    return os.path.join(os.path.dirname(home), name)


def clean_targets(root, force=False):
    """Removes driver targets whose checkout folder does not exist now (a slot that is free at the moment):
    with force (`--clean`, or under MIN_FREE_GB free) all of those, else those unused for ORPHAN_DAYS (the
    `.last-run` stamp, else the folder's own mtime). A live checkout's target is never touched (its session may
    be building); files in `.breaks` that are not folders are left alone. Returns (removed, kept_live)."""
    home = breaks_home(root)
    if not os.path.isdir(home):
        return [], []
    gone, live = [], []
    for name in sorted(os.listdir(home)):
        path = os.path.join(home, name)
        if not os.path.isdir(path):
            continue
        if os.path.isdir(target_checkout(path, name, home)):
            live.append(name)
            continue
        stamp = os.path.join(path, ".last-run")
        used = os.path.getmtime(stamp) if os.path.exists(stamp) else os.path.getmtime(path)
        if not force and (time.time() - used) / 86400 < ORPHAN_DAYS:
            continue
        shutil.rmtree("\\\\?\\" + os.path.abspath(path) if os.name == "nt" else path, ignore_errors=True)
        if os.path.exists(path):
            print(f"[target] could not remove {path} (in use?)", flush=True)
        else:
            gone.append(name)
    return gone, live


def prepare_target(root):
    """Before a build: clean what is due, stamp this target as used (and by which checkout)."""
    tgt = own_target(root)
    if not tgt:
        return
    low = free_gb(root) < MIN_FREE_GB
    gone, live = clean_targets(root, force=low)
    if gone:
        print(f"[target] removed driver targets of free slots{' (low disk)' if low else ''}: {', '.join(gone)}",
              flush=True)
    elif low:
        print(f"[target] under {MIN_FREE_GB} GB free, but every driver target belongs to a live checkout "
              f"({', '.join(live) or 'none'}): nothing freed here", flush=True)
    os.makedirs(tgt, exist_ok=True)
    io.open(os.path.join(tgt, ".last-run"), "w", encoding="utf-8").write(
        f"checkout {os.path.normpath(root)}\n{time.strftime('%Y-%m-%d %H:%M:%S')}\n")
    print(f"[target] {tgt} ({'incremental' if cargo_env(root).get('CARGO_INCREMENTAL') == '1' else 'non-incremental'})",
          flush=True)


def free_gb(path):
    return shutil.disk_usage(path).free / 2**30


def profile():
    return os.environ.get("BREAKS_PROFILE", "fasttest")


BUILD_TIMES = []


def build(root):
    """Builds the actor tests, with JSON diagnostics: (the test program or None, [(file, line, message)])."""
    r = subprocess.run(
        ["cargo", "test", "--no-run", "--profile", profile(), "-p", "ours-actor", "--test", "all",
         "--message-format", "json-diagnostic-short"],
        cwd=root, env=cargo_env(root), capture_output=True, text=True, encoding="utf-8", errors="replace")
    exe = None
    errs = []
    for l in r.stdout.splitlines():
        if not l.startswith("{"):
            continue
        try:
            m = json.loads(l)
        except ValueError:
            continue
        if m.get("reason") == "compiler-artifact" and m.get("executable") and m["target"]["name"] == "all":
            exe = m["executable"]
        if m.get("reason") != "compiler-message" or m["message"].get("level") != "error":
            continue
        msg = m["message"]
        spans = [s for s in msg.get("spans", []) if s.get("is_primary")] or msg.get("spans", [])
        for s in spans:
            errs.append((os.path.abspath(os.path.join(root, s["file_name"])).replace("\\", "/"), s["line_start"],
                         (msg.get("rendered") or msg.get("message", "")).strip().splitlines()[0]))
        if not spans:
            errs.append((None, 0, msg.get("message", "")))
    if r.returncode != 0 and not errs:
        errs.append((None, 0, r.stderr.strip()[-1500:]))
    if r.returncode == 0 and not exe:
        raise SystemExit("cargo built no test program named `all` (crates/ours-actor/tests/main.rs)")
    return (exe if r.returncode == 0 else None), errs


def get(path):
    with io.open(path, "rb") as f:
        return f.read()


def put(path, data):
    """Writes a file whole or not at all: an interrupted write must not leave half a source file. Windows refuses
    the swap while another program has the file open (an editor, a virus scanner): then it is written in place."""
    tmp = path + ".brktmp"
    try:
        with io.open(tmp, "wb") as f:
            f.write(data)
        for wait in (0, 0.05, 0.2, 0.5):
            time.sleep(wait)
            try:
                os.replace(tmp, path)
                return
            except PermissionError:
                pass
        with io.open(path, "wb") as f:
            f.write(data)
    finally:
        if os.path.exists(tmp):
            os.remove(tmp)


def content_state(root):
    """What the tests still read from the checkout while they run: the NPC scripts in `content/`."""
    out = {}
    for d, _, fs in os.walk(os.path.join(root, "content")):
        for f in fs:
            st = os.stat(os.path.join(d, f))
            out[os.path.join(d, f)] = (st.st_size, st.st_mtime_ns)
    return out


class Files:
    """Backups of everything the build touches; restore() puts every file back byte for byte. A file that someone
    edited while the guards were in it is not lost: their text is kept beside it as `<file>.edited`.

    With the driver's own target dir (issue #77) restore() also puts back each file's mtime, so the checkout's
    own build sees nothing changed (it never built the guarded text), and deletes the driver target's cargo
    fingerprints of the touched packages, so the driver's next build there recompiles them from the restored
    text instead of trusting the old mtime.

    Unless the checkout's own target was built DURING the run (a cargo check / clippy / test in the slot while
    the guards were in the files; PR #80's review): that build holds the guarded text, and an old mtime would
    make cargo trust it. Then the files keep their new mtime (the next build in the slot recompiles them) and
    the driver says why."""

    def __init__(self, root=None):
        self.saved = {}
        self.written = {}
        self.root = root
        self.tgt = own_target(root) if root else None
        self.t0 = None  # when the first file was written

    def write(self, path, text):
        if path not in self.saved:
            if self.t0 is None:
                self.t0 = time.time()
            st = os.stat(path)
            self.saved[path] = (get(path), st.st_atime_ns, st.st_mtime_ns)
            shutil.copyfile(path, path + ".bakbrk")
        self.written[path] = text.encode("utf-8")
        put(path, self.written[path])

    def restore(self):
        pkgs = set()
        keep_mtime = bool(self.tgt and self.saved)
        if keep_mtime:
            built = checkout_built_since(self.root, self.t0)
            if built:
                keep_mtime = False
                print(f"[restore] the checkout's own target was built during this run ({built}): the restored "
                      "files keep a NEW mtime, so its next build recompiles them (do not build in the slot while "
                      "the driver runs)", flush=True)
        failed = {}
        for path, (data, atime, mtime) in self.saved.items():
            try:
                self.restore_one(path, data)
            except OSError as e:  # the other files still have to come back
                failed[path] = (data, atime, mtime)
                print(f"[restore] NOT RESTORED: {path} ({e}). It holds breaks: close what has it open and copy "
                      f"{path}.bakbrk back over it", flush=True)
                continue
            if keep_mtime:
                os.utime(path, ns=(atime, mtime))
                pkg = package_of(path)
                if pkg:
                    pkgs.add(pkg)
            if os.path.exists(path + ".bakbrk"):
                os.remove(path + ".bakbrk")
        self.saved = failed
        if self.tgt:
            dirty_packages(self.tgt, pkgs)
        if failed:
            raise SystemExit(f"[restore] {len(failed)} source files still hold breaks (above)")

    def restore_one(self, path, data):
        if os.path.exists(path) and get(path) not in (self.written.get(path), data):
            shutil.copyfile(path, path + ".edited")
            print(f"[restore] {path} was edited while the guards were in it: that text is in {path}.edited "
                  "(it holds guards too: take over only your change)", flush=True)
        put(path, data)


def checkout_built_since(root, t0):
    """A file in the checkout's own target (`CARGO_TARGET_DIR` or `<root>/target`) written since t0, in a
    profile's `.fingerprint` or `deps`: then something built there while the guards were in place. Returns a
    short description, or None. The driver's own target lives elsewhere (`.breaks`), so its builds don't count."""
    base = os.environ.get("CARGO_TARGET_DIR") or os.path.join(root, "target")
    if not os.path.isdir(base):
        return None
    for prof in os.listdir(base):
        for sub in (".fingerprint", "deps"):
            d = os.path.join(base, prof, sub)
            if not os.path.isdir(d):
                continue
            for e in os.scandir(d):
                try:
                    if e.stat().st_mtime >= t0:
                        return f"{prof}/{sub}/{e.name}"
                    if e.is_dir():
                        for f in os.scandir(e.path):
                            if f.stat().st_mtime >= t0:
                                return f"{prof}/{sub}/{e.name}/{f.name}"
                except OSError:
                    continue
    return None


def package_of(path):
    """The cargo package name of the crate holding `path` (None outside a crate)."""
    d = os.path.dirname(os.path.abspath(path))
    while len(d) > 3:
        toml = os.path.join(d, "Cargo.toml")
        if os.path.isfile(toml):
            m = re.search(r'^\[package\][^\[]*?^name\s*=\s*"([^"]+)"', io.open(toml, encoding="utf-8").read(), re.M | re.S)
            return m.group(1) if m else None
        d = os.path.dirname(d)
    return None


def dirty_packages(tgt, pkgs):
    """Deletes the fingerprints of `pkgs` in the driver's target: cargo then rebuilds them (incrementally where
    that is on), whatever their sources' mtimes say."""
    fp = os.path.join(tgt, profile(), ".fingerprint")
    if not os.path.isdir(fp):
        return
    for d in os.listdir(fp):
        m = re.fullmatch(r"(.+)-[0-9a-f]{16}", d)
        if m and m.group(1) in pkgs:
            shutil.rmtree(os.path.join(fp, d), ignore_errors=True)


def leftovers(root):
    left = []
    for d, _, fs in os.walk(os.path.join(root, "crates")):
        if os.sep + "target" in d:
            continue
        left += [os.path.join(d, f) for f in fs if f.endswith(".bakbrk")]
    return left


def guarded_texts(groups, constants, files):
    """path -> (text with every guard, [(line_from, line_to, breaks)])."""
    out = {}
    for path, gs in groups.items():
        if gs:
            out[path] = build_text(files[path], gs)
    for c in constants:
        for use in c.files:
            path = next((p for p in out if norm(p) == norm(use)), use)
            text, spans = out.get(path) or (io.open(path, encoding="utf-8", newline="").read(), [])
            text, lines = consts.apply(c, path, text, guard)
            # first: a guarded use inside another break's region is an error of the use, not of that break
            live = [b for b in c.breaks if b.mode == "const"]
            if lines or live and norm(use) == norm(c.path):
                out[path] = (text, [(n, n, live) for n in lines] + spans)
    return out


def shared_build(root, breaks):
    """Builds the test program with every break that can be a guard; the others are left in rebuild mode. The
    checkout's files are back when it returns. Returns the program."""
    files = {}
    groups = plan(breaks, files)
    constants = consts.plan(root, breaks)
    fs = Files(root)
    t0 = time.time()
    try:
        for attempt in range(BUILD_TRIES):
            for path in groups:
                groups[path] = [g for g in groups[path] if g[2].mode != "rebuild"]
            texts = guarded_texts(groups, constants, files)
            if not texts:  # nothing shares a build: the code as it is, for the baselines
                exe, errs = build(root)
                if not exe:
                    raise SystemExit("[build] the checkout does not build without any break:\n  "
                                     + "\n  ".join(m for _, _, m in errs[:4]))
                BUILD_TIMES.append(time.time() - t0)
                print(f"[build] done in {BUILD_TIMES[-1]:.0f} s (no break in it: each gets its own build later)", flush=True)
                return keep_program(root, exe)
            roots = set()
            for path, (text, _) in texts.items():
                fs.write(path, text)
                roots.add(crate_root(path))
            for lib in roots:
                src = io.open(lib, encoding="utf-8", newline="").read()
                if HELPER_TAG not in src:
                    fs.write(lib, src.rstrip("\n") + "\n" + HELPER)
            n = sum(b.mode != "rebuild" for b in breaks)
            print(f"[build] {attempt + 1}: {n} breaks in one build, {len(texts)} files", flush=True)
            exe, errs = build(root)
            if exe:
                BUILD_TIMES.append(time.time() - t0)
                print(f"[build] done in {BUILD_TIMES[-1]:.0f} s", flush=True)
                return keep_program(root, exe)
            fs.restore()
            if not drop_broken(texts, errs):
                raise SystemExit("[build] errors that belong to no break:\n  " + "\n  ".join(
                    f"{f}:{line}: {msg}" for f, line, msg in errs[:8]))
        raise SystemExit(f"[build] still failing after {BUILD_TRIES} tries: run --check on the sets one by one")
    finally:
        fs.restore()


def drop_broken(texts, errs):
    """Sends the breaks the build's errors point at to rebuild mode. Returns how many."""
    dropped = {}
    for f, line, msg in errs:
        spans = next((s for p, (_, s) in texts.items() if f and norm(p) == norm(f)), [])
        hit = next((m for lo, hi, m in spans if lo <= line <= hi), [])
        for b in hit:
            if b.mode != "rebuild":
                b.rebuild(f"guard did not compile: {msg}")
                dropped[b.id] = b
    if dropped:
        print("[build] guards that did not compile (out of the shared build):", flush=True)
        for b in dropped.values():
            print(f"  {b.set} / {b.name}: {b.why}", flush=True)
    return len(dropped)


def keep_program(root, exe):
    """A copy of the built test program: a later build in the same target does not replace it under the runs."""
    folder = os.path.join(own_target(root) or os.path.dirname(exe), "programs")
    os.makedirs(folder, exist_ok=True)
    for old in os.listdir(folder):  # of earlier runs; one still in use stays
        try:
            os.remove(os.path.join(folder, old))
        except OSError:
            pass
    kept = os.path.join(folder, f"all-{os.getpid()}-{len(BUILD_TIMES)}{os.path.splitext(exe)[1]}")
    shutil.copy2(exe, kept)
    return kept


class Tests:
    """Runs tests of the built program."""

    def __init__(self, root, exe):
        self.exe, self.env = exe, cargo_env(root)
        self.cwd = os.path.join(root, "crates", "ours-actor")  # as cargo does
        r = subprocess.run([exe, "--list"], env=self.env, cwd=self.cwd, capture_output=True, text=True,
                           encoding="utf-8", errors="replace")
        self.names = [l[:-len(": test")] for l in r.stdout.splitlines() if l.endswith(": test")]
        if not self.names:
            raise SystemExit(f"the test program lists no tests (exit {r.returncode}): {r.stderr[-800:]}")

    def name(self, test):
        """The one test a set names: an empty or loose filter proves nothing."""
        test_file, test_filter = test
        hits = [n for n in self.names if n.startswith(test_file + "::") and test_filter in n]
        exact = [n for n in hits if n == f"{test_file}::{test_filter}"]
        if len(exact or hits) != 1:
            raise SystemExit(f"`{test_filter}` in {test_file} matches {len(hits)} tests, not one: fix the set\n  "
                             + "\n  ".join(hits))
        return (exact or hits)[0]

    def start(self, name, brk=None, deadline_s=float("inf")):
        env = dict(self.env)
        if brk:
            env["OURS_BREAK"] = brk
        out = tempfile.TemporaryFile()
        p = subprocess.Popen([self.exe, "--exact", name, "--nocapture"], env=env, cwd=self.cwd, stdout=out,
                             stderr=subprocess.STDOUT)
        p.out, p.deadline_s = out, deadline_s
        return p

    @staticmethod
    def verdict(p, timed_out):
        """(RED / GREEN / ERROR, the panic's lines)."""
        p.out.seek(0)
        text = p.out.read().decode("utf-8", "replace")
        p.out.close()
        lines = text.splitlines()
        panic = next((lines[i:i + 4] for i, l in enumerate(lines) if "panicked" in l), [])
        if timed_out:
            return "ERROR (no end: stopped)", panic or lines[-4:]
        if p.returncode == 0:
            if "1 passed" not in text:
                return "ERROR (no test ran)", lines[-4:]
            return "GREEN (not caught)", []
        if p.returncode == TEST_FAILED:
            return "RED", panic
        # the process died (an abort, a stack overflow): caught, but look at it
        return f"RED (the test program died, exit code {p.returncode})", panic or lines[-3:]


def deadline(baseline_s):
    """A break may make a test loop forever: stop it far beyond what its baseline took (or 30 min)."""
    return max(300.0, 15 * baseline_s) if baseline_s else 1800.0


def run_shared(root, exe, breaks, report):
    """Every test's baseline (also of the breaks that get their own build), and every break of the shared build.
    Returns (test name -> verdict where the baseline is not GREEN, test name -> seconds)."""
    tests = Tests(root, exe)
    live = [b for b in breaks if b.mode != "rebuild"]
    names = {t: tests.name(t) for t in {b.test for b in breaks}}
    base = {}  # test name -> (verdict, seconds)
    waiting = collections.defaultdict(list)  # results that came before their baseline
    bad = {}
    todo = [("base", n) for n in sorted(set(names.values()))] + [("break", b) for b in live]
    print(f"[run] {len(set(names.values()))} baselines + {len(live)} breaks, "
          f"{load.jobs_from_env() or f'{load.MIN_JOBS} to {load.MAX_JOBS} by load'} at once", flush=True)
    done, t0 = [0], time.time()

    def order(item):  # baselines first; then the longest tests, so none is left alone at the end
        kind, x = item
        return (0, 0.0) if kind == "base" else (1, -base.get(names[x.test], ("", 0.0))[1])

    def start(item):
        kind, x = item
        if kind == "base":
            return tests.start(x, None, deadline(None))
        n = names[x.test]
        if n in bad:
            report(x, "NOT RUN (its baseline is not GREEN)", [], 0.0)
            return None
        return tests.start(n, x.id, deadline(base[n][1] if n in base else None))

    def finish(item, p, secs, late):
        kind, x = item
        v, panic = tests.verdict(p, late)
        if kind == "break":
            n = names[x.test]
            if n not in base:
                waiting[n].append((x, v, panic, secs))
            elif n in bad:
                report(x, "NOT RUN (its baseline is not GREEN)", [], 0.0)
            else:
                report(x, v, panic, secs)
        else:
            base[x] = (v, secs)
            if not v.startswith("GREEN"):
                bad[x] = v
                print(f"[run] BASELINE NOT GREEN: {x}: {v}: the test or a guard is wrong", *panic, sep="\n  ", flush=True)
            for b, bv, bp, bs in waiting.pop(x, []):
                report(b, "NOT RUN (its baseline is not GREEN)" if x in bad else bv, [] if x in bad else bp, bs)
        done[0] += 1
        if done[0] % 50 == 0:
            print(f"[run] {done[0]} of {len(todo)} after {time.time() - t0:.0f} s", flush=True)

    most = load.run_queue(todo, start, finish, order)
    print(f"[run] {len(todo)} runs in {time.time() - t0:.0f} s, up to {most} at once", flush=True)
    return {t for t, n in names.items() if n in bad}, {n: s for n, (_, s) in base.items()}


def rebuild_one(root, b, report):
    fs = Files(root)
    try:
        src = io.open(b.path, encoding="utf-8", newline="").read()
        n = src.count(b.old)
        if n != 1:
            raise SystemExit(f"{b.set} / {b.name}: anchor found {n} times")
        fs.write(b.path, src.replace(b.old, b.new.replace("@BRK", "true")))
        t0 = time.time()
        exe, errs = build(root)
        if not exe:
            report(b, "ERROR (does not build)", [m for _, _, m in errs[:4]], time.time() - t0)
            return
        tests = Tests(root, exe)
        p = tests.start(tests.name(b.test))  # the files stay broken for the run: a Lua break is read at start
        try:
            p.wait(timeout=deadline(None))
            v = tests.verdict(p, False)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
            v = tests.verdict(p, True)
        report(b, *v, time.time() - t0)
    finally:
        fs.restore()


def require_resources():
    """The tests read both Resource folders; without them there is nothing to prove."""
    for var in ("FLYFF_RESOURCE_VS19", "FLYFF_RESOURCE"):
        path = os.environ.get(var)
        if not path:
            raise SystemExit(f"{var} is not set: set it to the Resource folder the tests use (tools/breaks/README.md)")
        if not os.path.isdir(path):
            raise SystemExit(f"{var} is not a folder: {path}")


def choose(sets, args):
    """The command line's sets -> [Brk]: set names, test file names (all its sets), or `<set> "<break name>"...`."""
    by_file = collections.defaultdict(list)
    for k, (test_file, _, _) in sets.items():
        by_file[test_file].append(k)
    chosen, only = [], []
    for a in args:
        if a in sets:
            chosen.append(a)
        elif a in by_file:
            chosen += by_file[a]
        else:
            only.append(a)
    chosen = list(dict.fromkeys(chosen))
    if not chosen:
        raise SystemExit(f"no set or test file named {', '.join(args)} (--list names them)")
    known = {e[0] for k in chosen for e in sets[k][2]}
    if set(only) - known:
        raise SystemExit(f"no set, test file or break of the chosen sets: {', '.join(sorted(set(only) - known))}")
    out = []
    for k in chosen:
        test_file, test_filter, entries = sets[k]
        if not test_filter.strip():
            raise SystemExit(f"set {k}: empty test filter")
        for e in entries:
            if not only or e[0] in only:
                out.append(Brk(len(out), *e, set_name=k, test=(test_file, test_filter)))
    return out


def summary(results, sets_order, seconds, base, path):
    """Per set the counts, then every break that is not RED; `path`: the same as JSON."""
    print("\nSUMMARY")
    by_set = collections.defaultdict(list)
    for b, v, panic, secs in results:
        by_set[b.set].append((b, v))
    for k in sets_order:
        c = collections.Counter(v.split(" ")[0] for _, v in by_set[k])
        print(f"  {k:16} " + "  ".join(f"{n} {v}" for v, n in sorted(c.items(), reverse=True)))
        for b, v in by_set[k]:
            if v != "RED":
                print(f"      {v}: {b.name}")
    c = collections.Counter(v.split(" ")[0] for _, v, _, _ in results)
    print(f"\n{len(results)} breaks in {seconds:.0f} s (build {sum(BUILD_TIMES):.0f} s): "
          + ", ".join(f"{n} {v}" for v, n in sorted(c.items(), reverse=True)))
    if path:
        with io.open(path, "w", encoding="utf-8", newline="") as f:
            json.dump({"seconds": seconds, "build": BUILD_TIMES, "baselines": base, "breaks": [
                {"set": b.set, "name": b.name, "verdict": v, "seconds": round(secs, 1), "mode": b.mode, "panic": panic}
                for b, v, panic, secs in results]}, f, indent=1)


def main(sets, root, argv):
    out = None
    if "--json" in argv:
        i = argv.index("--json")
        if i + 1 >= len(argv):
            raise SystemExit("--json needs a file")
        out, argv = argv[i + 1], argv[:i] + argv[i + 2:]
    flags = {a for a in argv if a.startswith("--")}
    args = [a for a in argv if not a.startswith("--")]
    unknown = flags - {"--all", "--clean", "--plan", "--show", "--check", "--rebuild"}
    if unknown:
        raise SystemExit(f"unknown option {', '.join(sorted(unknown))} (README.md)")
    if "--clean" in flags:
        gone, live = clean_targets(root, force=True)
        print("removed:", ", ".join(gone) if gone else "nothing", f"(kept, their checkouts exist: {', '.join(live) or 'none'})")
        return 0
    if "--all" in flags:
        args = list(sets)
    if not args:
        raise SystemExit("name a set or a test file (README.md): --list shows them, --all runs every set")
    left = leftovers(root)
    if left:
        raise SystemExit("leftover .bakbrk files from a crashed run (restore them first):\n  " + "\n  ".join(left))
    breaks = choose(sets, args)
    order = list(dict.fromkeys(b.set for b in breaks))
    t0 = time.time()

    def modes(only_odd=False):
        for b in breaks:
            if not only_odd or b.mode == "rebuild":
                print(f"{b.id} {b.mode:8} {b.set} / {b.name}" + (f"   ({b.why})" if b.why else ""))
        n = sum(b.mode == "rebuild" for b in breaks)
        print(f"\n{len(breaks) - n} in the shared build, {n} with a build of their own")

    if "--plan" in flags or "--show" in flags:
        files = {}
        groups = plan(breaks, files)
        constants = consts.plan(root, breaks)
        if "--show" in flags:
            for path, gs in groups.items():
                for _, text, b in gs:
                    print(f"--- {os.path.relpath(path, root)}  [{b.id}]\n{text}")
            for c in constants:
                print(f"--- {c.name}  [{', '.join(b.id for b in c.breaks)}]: every use in "
                      + ", ".join(os.path.relpath(p, root) for p in c.files))
        modes()
        return 0
    if "--check" not in flags:
        require_resources()
    prepare_target(root)
    if "--rebuild" in flags and len(order) == 1 and "--check" not in flags:
        for b in breaks:
            b.rebuild("--rebuild")
    exe = shared_build(root, breaks)
    if "--check" in flags:
        modes(only_odd=True)
        return 0
    results = []

    def report(b, v, panic, secs):
        results.append((b, v, panic, secs))
        print(f"{b.set} / {b.name}", v, *panic, sep="\n  ", flush=True)

    before = content_state(root)
    bad, base = run_shared(root, exe, breaks, report)
    moved = content_state(root) != before
    if moved:
        print("[run] CHANGED WHILE THE TESTS RAN: files in content/ (an edit, or another branch). The tests read them: "
              "these verdicts prove nothing, run again", flush=True)
    rest = [b for b in breaks if b.mode == "rebuild"]
    if len(rest) > MAX_REBUILDS and "--rebuild" not in flags:
        print(f"[rebuild] {len(rest)} breaks need a build each: not run (rewrite them, or add --rebuild)", flush=True)
        for b in rest:
            report(b, f"NOT RUN ({b.why})", [], 0.0)
    else:
        for b in rest:
            if b.test in bad:
                report(b, "NOT RUN (its baseline is not GREEN)", [], 0.0)
                continue
            print(f"[rebuild] {b.set} / {b.name}: {b.why}", flush=True)
            rebuild_one(root, b, report)
    results.sort(key=lambda r: r[0].idx)
    summary(results, order, time.time() - t0, base, out)
    return 1 if bad or moved or any(not v.startswith(("RED", "GREEN")) for _, v, _, _ in results) else 0


if __name__ == "__main__":
    import breaks

    sys.exit(main(breaks.SETS, breaks.ROOT, sys.argv[1:]))
