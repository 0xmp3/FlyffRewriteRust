"""Break driver, fast mode (issue #21): build once, toggle each break at runtime.

    python -I tools/breaks/breaks.py <set> [names...] [--rebuild | --plan | --show | --check]

--rebuild  the old way for the whole set (one build per break)
--plan     which breaks run at runtime and which need a rebuild, and why (no build)
--show     --plan plus the guarded text each break becomes (no build)
--check    apply the guards and build once (compile errors drop breaks to rebuild mode), no tests

The sets live in sets/<test file>.py (SETS: name -> (test file, test filter, [(break name, path, old, new)])).

Runtime mode (the default): every break of the set is applied AT ONCE, each wrapped in a guard
`crate::ours_brk("bNN")` (true only when the env var OURS_BREAK == "bNN"); the helper is appended to the
crate root (src/lib.rs) of each touched crate and removed after. One build, then the set's test runs
once with OURS_BREAK unset (the baseline: must be GREEN and must run at least one test) and once per
break with OURS_BREAK=bNN. The actor runs the server in-process, so the env var reaches it.

How a plain break becomes a guard (automatic):
  - expression form: the changed text is widened to the enclosing expression (up to , ; = { ( [ or a
    keyword such as if / while / return / let / else) and replaced by
    `(if crate::ours_brk("bNN") { NEW } else { OLD })`;
  - statement form, when the change is not one expression (it adds or removes statements): widened to
    whole statements and replaced by `if crate::ours_brk("bNN") { NEW } else { OLD }`;
  - breaks whose widened texts overlap (same anchor, or anchors sharing lines) become one chain
    `if brk(a) { A } else if brk(b) { B } else { OLD }`.
Written runtime form (exact control): put `@BRK` in the new text, e.g.
    ("rookie declares", GW + "handlers.rs", "    if own.master() != Some(a.character) {",
     "    if !@BRK && own.master() != Some(a.character) {")
  The driver puts `crate::ours_brk("bNN")` there in runtime mode and `true` in rebuild mode.

Rebuild mode (the old way, one rebuild per break) is used for what cannot be a runtime guard: a
`const` / `static`, a file outside a Rust crate (Lua), a guard that does not compile (the build's errors
are mapped back to the break, which is dropped from the runtime build), an overlap with a written
`@BRK` break. --rebuild forces it for the whole set.

Env: FLYFF_RESOURCE_VS19 and FLYFF_RESOURCE = the two Resource folders (required to run tests, as the tests
themselves require them), BREAKS_ROOT = the checkout to break (default: the one this script sits in),
BREAKS_PROFILE = cargo profile (default fasttest).

Where it builds (issue #77): its OWN incremental target, worktrees/.breaks/<slot-N>, outside the slot
(BREAKS_TARGET=shared = the checkout's own target/ as before #77; BREAKS_INCREMENTAL=0 = non-incremental).
The checkout's own build is never dirtied, and the next PR in the same slot starts from a warm target.
--clean    remove the targets of slots that are free now (also done by itself for ones unused for 7 days,
           and for all free slots' when the drive has under 50 GB free)
Times: every run prints TIMES (cargo-nextest wall / the test's own time); BREAKS_TIMES_JSON=<file> saves them.
"""
import io, json, os, re, shutil, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor, as_completed

HERE = os.path.dirname(os.path.abspath(__file__))
NEXTEST_NO_TESTS = 4
NEXTEST_TEST_FAILED = 100
KW_LEFT = {"if", "while", "match", "return", "let", "else", "in", "break", "loop"}
KW_RIGHT = {"else"}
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


# ---------------------------------------------------------------- text scanning
def isw(c):
    return c.isalnum() or c == "_"


def skip_str_back(src, j):
    """src[j-1] is a closing quote: return the index of the opening quote."""
    k = j - 2
    while k >= 0:
        if src[k] == '"' and (k == 0 or src[k - 1] != "\\"):
            return k
        k -= 1
    return 0


def skip_str_fwd(src, j):
    """src[j] is an opening quote: return the index just past the closing quote."""
    k = j + 1
    while k < len(src):
        if src[k] == "\\":
            k += 2
            continue
        if src[k] == '"':
            return k + 1
        k += 1
    return len(src)


def balanced(text):
    """Brackets balanced and no top-level `;`/`,` -> (ok_brackets, has_top_semicolon, has_top_comma)."""
    depth, semi, comma, j = 0, False, False, 0
    while j < len(text):
        c = text[j]
        if c == '"':
            j = skip_str_fwd(text, j)
            continue
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth < 0:
                return False, semi, comma
        elif depth == 0 and c == ";":
            semi = True
        elif depth == 0 and c == ",":
            comma = True
        j += 1
    return depth == 0, semi, comma


def is_assign_eq(src, j):
    """src[j] == '=': true for `=` and `=>`, false for == != <= >=."""
    prev = src[j - 1] if j > 0 else " "
    nxt = src[j + 1] if j + 1 < len(src) else " "
    return prev not in "=!<>" and nxt != "="


def expr_region(src, L, R):
    """Widen [L, R) to the enclosing expression. None if that fails."""
    j, depth = L, 0
    stop_brace = False
    while j > 0:
        c = src[j - 1]
        if c == '"' and depth >= 0:
            j = skip_str_back(src, j)
            continue
        if c in ")]}":
            depth += 1
        elif c in "([{":
            if depth == 0:
                break
            depth -= 1
        elif depth == 0:
            if c in ",;":
                break
            if c == "=" and is_assign_eq(src, j - 1):
                stop_brace = True  # `if let P = expr {`, `let x = expr` (a `{` after it ends a condition)
                break
            if c == ">" and j >= 2 and src[j - 2] == "=":
                break  # match arm
            if c == "|" and src[j - 2] != "|" and (j >= len(src) or src[j] != "|"):
                break  # closure parameters
            if isw(c):
                k = j - 1
                while k > 0 and isw(src[k - 1]):
                    k -= 1
                if src[k:j] in KW_LEFT:
                    stop_brace = stop_brace or src[k:j] in ("if", "while", "match")
                    break
                j = k
                continue
        j -= 1
    start = j
    while start < len(src) and src[start] in " \t\r\n":
        start += 1
    j, depth = R, 0
    while j < len(src):
        c = src[j]
        if c == '"':
            j = skip_str_fwd(src, j)
            continue
        if c in "([":
            depth += 1
        elif c == "{":
            if depth == 0 and stop_brace:
                break
            depth += 1
        elif c in ")]}":
            if depth == 0:
                break
            depth -= 1
        elif depth == 0:
            if c in ",;":
                break
            if c == "=" and is_assign_eq(src, j):
                break
            if c == "|" and src[j + 1] != "|" and src[j - 1] != "|":
                break
            if isw(c) and (j == 0 or not isw(src[j - 1])):
                k = j
                while k < len(src) and isw(src[k]):
                    k += 1
                if src[j:k] in KW_RIGHT:
                    break
                j = k
                continue
        j += 1
    end = j
    while end > start and src[end - 1] in " \t\r\n":
        end -= 1
    start, end = min(start, L), max(end, R)
    return (start, end) if end > start else None


def stmt_region(src, L, R):
    """Widen [L, R) to whole statements of one block. None if [L, R) sits inside brackets."""
    j, depth = L, 0
    while j > 0:
        c = src[j - 1]
        if c == '"':
            j = skip_str_back(src, j)
            continue
        if c in ")]":
            depth += 1
        elif c in "([":
            if depth == 0:
                break
            depth -= 1
        elif c == "}":
            if depth == 0 and not src[j:L].lstrip().startswith("else"):
                break
            depth += 1
        elif c == "{":
            if depth == 0:
                break
            depth -= 1
        elif c == ";" and depth == 0:
            break
        j -= 1
    start = j
    while start < len(src) and src[start] in " \t\r\n":
        start += 1
    start = min(start, L)
    j, depth = R, 0
    done = src[L:R].rstrip()
    if R > L and (done.endswith(";") or done.endswith("}") and not src[R:].lstrip().startswith("else")):
        j = len(src) + 1  # the change already ends a statement: do not take in the next one
    while j < len(src):
        c = src[j]
        if c == '"':
            j = skip_str_fwd(src, j)
            continue
        if c in "([":
            depth += 1
        elif c in ")]":
            if depth == 0:
                break
            depth -= 1
        elif c == "{":
            depth += 1
        elif c == "}":
            if depth == 0:
                break
            depth -= 1
            if depth == 0:
                rest = src[j + 1:].lstrip()
                if not rest.startswith("else"):
                    j += 1
                    if rest.startswith(";"):
                        j = src.index(";", j) + 1
                    break
        elif c == ";" and depth == 0:
            j += 1
            break
        j += 1
    end = R if j > len(src) else j
    while end > start and src[end - 1] in " \t\r\n":
        end -= 1
    end = max(end, R)
    return start, end


def unmatched(text):
    """(unmatched closers, unmatched openers, top-level `,` or `;`)."""
    depth, closers, top, j = 0, 0, False, 0
    while j < len(text):
        c = text[j]
        if c == '"':
            j = skip_str_fwd(text, j)
            continue
        if c in "([{":
            depth += 1
        elif c in ")]}":
            if depth == 0:
                closers += 1
            else:
                depth -= 1
        elif depth == 0 and c in ",;":
            top = True
        elif depth == 0 and c == "|" and text[j + 1: j + 2] != "|" and text[j - 1: j] != "|":
            top = True  # a closure's parameters or an or-pattern cut in half
        j += 1
    return closers, depth, top


def widen(src, L, R, new_mid, scan, expr):
    """scan() the region, then widen by the stopping char while the old or new text is not one balanced
    piece (for an expression: also no top-level `,` / `;`)."""
    lo, hi = L, R
    for _ in range(12):
        reg = scan(src, lo, hi)
        if reg is None:
            return None
        s, e = reg
        need_l = need_r = False
        for t in (src[s:e], src[s:L] + new_mid + src[R:e]):
            if expr and (";" in t or re.match(r"\s*let\b", t)):
                return None  # statements or a binding: not an expression
            closers, openers, top = unmatched(t)
            need_l |= closers > 0
            need_r |= openers > 0
            if expr and top and closers == 0 and openers == 0:
                need_l = need_r = True  # out of the enclosing brackets (a half bracket already says which side)
        p = s - 1  # the char that stopped the scan on the left (past whitespace)
        while p >= 0 and src[p] in " \t\r\n":
            p -= 1
        q = e  # ... and on the right
        while q < len(src) and src[q] in " \t\r\n":
            q += 1
        if expr and p >= 0 and src[p] == ".":
            need_l = True  # a method name, not an expression
        if not (need_l or need_r):
            if not expr and p >= 0 and src[p] not in ";{}":
                return None  # statements start after ; { } only
            return reg
        lo, hi = (p if need_l else s), (q + 1 if need_r else e)
        if lo < 0 or hi > len(src):
            return None
    return None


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
    def __init__(self, idx, name, path, old, new):
        self.idx, self.name, self.path, self.old, self.new = idx, name, path, old, new
        self.id = f"b{idx:02d}"
        self.mode = None  # "expr" | "stmt" | "written" | "rebuild"
        self.why = ""
        self.region = None  # (start, end) in the original file
        self.delta = None  # (L, R, new_mid): the changed span in the original file

    def rebuild(self, why):
        self.mode, self.why = "rebuild", why


def plan(breaks, files):
    """Classify every break. files: path -> original text (filled here). Returns groups per file."""
    for b in breaks:
        if not b.path.endswith(".rs"):
            b.rebuild("not a Rust file")
            continue
        if b.path not in files:
            files[b.path] = io.open(b.path, encoding="utf-8", newline="").read()
        src = files[b.path]
        n = src.count(b.old)
        if n != 1:
            raise SystemExit(f"{b.name}: anchor found {n} times")
        if crate_root(b.path) is None:
            b.rebuild("no src/lib.rs crate root")
            continue
        a = src.index(b.old)
        if "@BRK" in b.new:
            b.mode, b.region = "written", (a, a + len(b.old))
            continue
        p = 0
        while p < min(len(b.old), len(b.new)) and b.old[p] == b.new[p]:
            p += 1
        s = 0
        while s < min(len(b.old), len(b.new)) - p and b.old[-1 - s] == b.new[-1 - s]:
            s += 1
        L, R = a + p, a + len(b.old) - s
        new_mid = b.new[p: len(b.new) - s]
        # snap to whole tokens
        while L > 0 and isw(src[L - 1]) and (L < R and isw(src[L]) or (new_mid[:1] and isw(new_mid[0]))):
            L -= 1
            new_mid = src[L] + new_mid
        while R < len(src) and isw(src[R]) and (R > L and isw(src[R - 1]) or (new_mid[-1:] and isw(new_mid[-1]))):
            new_mid = new_mid + src[R]
            R += 1
        b.delta = (L, R, new_mid)
        if line_kind(src, L):
            b.rebuild("const / static")
            continue
        reg = widen(src, L, R, new_mid, expr_region, True)
        if reg:
            b.mode, b.region = "expr", reg
            continue
        reg = widen(src, L, R, new_mid, stmt_region, False)
        if reg:
            b.mode, b.region = "stmt", reg
            continue
        b.rebuild("no expression or statement around the change")
    # group overlapping regions per file
    groups = {}
    for path in files:
        live = [b for b in breaks if b.path == path and b.mode in ("expr", "stmt", "written")]
        changed = True
        while changed:
            changed = False
            live.sort(key=lambda b: b.region)
            clusters, cur = [], []
            for b in live:
                if cur and b.region[0] < max(x.region[1] for x in cur):
                    cur.append(b)
                else:
                    if cur:
                        clusters.append(cur)
                    cur = [b]
            if cur:
                clusters.append(cur)
            for cl in clusters:
                if len(cl) == 1:
                    continue
                if any(b.mode == "written" for b in cl):
                    for b in cl:
                        if b.mode != "written" or b is not cl[0]:
                            b.rebuild("overlaps a written @BRK break")
                    live = [b for b in live if b.mode != "rebuild"]
                    changed = True
                    break
                if any(b.mode == "stmt" for b in cl) and any(b.mode == "expr" for b in cl):
                    src = files[path]
                    for b in cl:
                        if b.mode == "expr":
                            reg = stmt_region(src, b.region[0], b.region[1])
                            if reg is None:
                                b.rebuild("overlaps a statement break")
                            else:
                                b.mode, b.region = "stmt", reg
                    live = [b for b in live if b.mode != "rebuild"]
                    changed = True
                    break
                lo = min(b.region[0] for b in cl)
                hi = max(b.region[1] for b in cl)
                if any(b.region != (lo, hi) for b in cl):
                    for b in cl:
                        b.region = (lo, hi)
                    changed = True
                    break
        by_region = {}
        for b in live:
            by_region.setdefault(b.region, []).append(b)
        groups[path] = sorted(by_region.items())
    return groups


def guard(b):
    return f'crate::ours_brk("{b.id}")'


def variant(src, b, region):
    """The region's text with b's change applied."""
    L, R, new_mid = b.delta
    return src[region[0]:L] + new_mid + src[R:region[1]]


def render(src, region, members):
    old = src[region[0]:region[1]]
    if members[0].mode == "written":
        b = members[0]
        return b.new.replace("@BRK", guard(b))
    if members[0].mode == "expr":
        chain = "".join(f"if {guard(b)} {{ {variant(src, b, region)} }} else " for b in members)
        return f"({chain}{{ {old} }})"
    chain = "".join(f"if {guard(b)} {{\n{variant(src, b, region)}\n}} else " for b in members)
    return f"{chain}{{\n{old}\n}}"


def build_text(src, groups):
    """Apply the groups; return (text, [(line_from, line_to, members)])."""
    out, spans, pos = [], [], 0
    for region, members in groups:
        out.append(src[pos:region[0]])
        before = "".join(out)
        first = before.count("\n") + 1
        text = render(src, region, members)
        out.append(text)
        spans.append((first, first + text.count("\n"), members))
        pos = region[1]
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


def one_binary(root):
    """Since issue #34 ours-actor builds ONE test binary (`all`, tests/main.rs; the files are its modules).
    A checkout from before (no tests/main.rs) still has one binary per file: both work."""
    return os.path.exists(os.path.join(root, "crates", "ours-actor", "tests", "main.rs"))


def target_args(root, test_file):
    """cargo's --test for the binary that holds tests/<test_file>.rs."""
    return ["--test", "all" if one_binary(root) else test_file]


# (label, wall seconds of the whole cargo-nextest call, seconds nextest reports for the test itself) per run;
# the gap is cargo's and nextest's own start (issue #77)
TIMES = []
BUILD_TIMES = []


def run_test(root, test_file, test_filter, brk_id=None, label=None):
    env = cargo_env(root)
    if brk_id:
        env["OURS_BREAK"] = brk_id
    expr = f"test(/^{test_file}::/) and test({test_filter})" if one_binary(root) else f"test({test_filter})"
    t0 = time.time()
    r = subprocess.run(
        ["cargo", "nextest", "run", "--cargo-profile", profile(), "-p", "ours-actor", *target_args(root, test_file),
         "--no-capture", "-E", expr],
        cwd=root, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
    out = r.stdout + r.stderr
    lines = out.splitlines()
    m = re.findall(r"\b(?:PASS|FAIL|SIGABRT|SIGSEGV|ABORT|TIMEOUT)\s*\[\s*([\d.]+)s\]", out)
    # one test per run; nextest prints a failure's line twice (progress + summary): the max is the test's time
    TIMES.append((label or brk_id or "baseline", time.time() - t0, max(float(x) for x in m) if m else None))
    if r.returncode == NEXTEST_NO_TESTS or re.search(r"Starting 0 tests", out):
        raise SystemExit(f"the filter test({test_filter}) in {test_file} matches no test: fix the set\n{out[-2000:]}")
    panic = []
    for i, l in enumerate(lines):
        if "panicked" in l:
            panic = lines[i:i + 4]
            break
    if r.returncode == 0:
        verdict = "GREEN (not caught)"
    elif r.returncode == NEXTEST_TEST_FAILED:
        verdict = "RED"
    else:
        verdict = f"ERROR (exit {r.returncode})"
        panic = panic or [l for l in lines if "error" in l.lower()][:6] or lines[-6:]
    return verdict, panic


def build(root, test_file):
    """cargo test --no-run with JSON diagnostics: returns (ok, [(file, line, message)])."""
    r = subprocess.run(
        ["cargo", "test", "--no-run", "--profile", profile(), "-p", "ours-actor", *target_args(root, test_file),
         "--message-format", "json-diagnostic-short"],
        cwd=root, env=cargo_env(root), capture_output=True, text=True, encoding="utf-8", errors="replace")
    errs = []
    for l in r.stdout.splitlines():
        if not l.startswith("{"):
            continue
        try:
            m = json.loads(l)
        except ValueError:
            continue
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
    return r.returncode == 0, errs


class Files:
    """Backups of everything the run touches; restore() puts every file back byte for byte.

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
        self.root = root
        self.tgt = own_target(root) if root else None
        self.t0 = None  # when the first file was written

    def write(self, path, text):
        if path not in self.saved:
            if self.t0 is None:
                self.t0 = time.time()
            st = os.stat(path)
            self.saved[path] = (io.open(path, "rb").read(), st.st_atime_ns, st.st_mtime_ns)
            shutil.copyfile(path, path + ".bakbrk")
        io.open(path, "w", encoding="utf-8", newline="").write(text)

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
        for path, (data, atime, mtime) in self.saved.items():
            io.open(path, "wb").write(data)
            if keep_mtime:
                os.utime(path, ns=(atime, mtime))
                pkg = package_of(path)
                if pkg:
                    pkgs.add(pkg)
            if os.path.exists(path + ".bakbrk"):
                os.remove(path + ".bakbrk")
        self.saved = {}
        if self.tgt:
            dirty_packages(self.tgt, pkgs)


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


def runtime_phase(root, set_name, test_file, test_filter, breaks, report, check=False):
    files = {}
    groups = plan(breaks, files)
    t0 = time.time()
    fs = Files(root)
    try:
        for attempt in range(4):
            live = [(p, g) for p, gs in groups.items() for g in gs]
            if not live:
                return
            spans_by_file = {}
            roots = set()
            for path, gs in groups.items():
                if not gs:
                    continue
                text, spans = build_text(files[path], gs)
                fs.write(path, text)
                spans_by_file[norm(path)] = spans
                roots.add(crate_root(path))
            for lib in roots:
                src = io.open(lib, encoding="utf-8", newline="").read()
                if HELPER_TAG not in src:
                    fs.write(lib, src.rstrip("\n") + "\n" + HELPER)
            print(f"[runtime] build {attempt + 1}: {sum(len(m) for _, gs in groups.items() for _, m in gs)} breaks guarded",
                  flush=True)
            ok, errs = build(root, test_file)
            if ok:
                break
            dropped, unmapped = set(), []
            for f, line, msg in errs:
                spans = spans_by_file.get(norm(f) if f else None, [])
                hit = next((m for lo, hi, m in spans if lo <= line <= hi), None)
                if hit is None:
                    hit = next((m for lo, hi, m in spans if lo - 1 <= line <= hi + 1), None)
                if hit:
                    for b in hit:
                        if b.mode != "rebuild":
                            b.rebuild(f"guard did not compile: {msg}")
                            dropped.add(b.name)
                else:
                    unmapped.append(f"{f}:{line}: {msg}")
            fs.restore()
            if unmapped:
                print("[runtime] build errors outside the guards; the whole set falls back to rebuild mode:",
                      *unmapped[:8], sep="\n  ", flush=True)
                for b in breaks:
                    if b.mode != "rebuild":
                        b.rebuild("runtime build failed outside the guards")
                return
            print("[runtime] guards that did not compile (to rebuild mode):", *sorted(dropped), sep="\n  ", flush=True)
            for path in groups:
                groups[path] = [(r, [b for b in m if b.mode != "rebuild"]) for r, m in groups[path]]
                groups[path] = [(r, m) for r, m in groups[path] if m]
        else:
            raise SystemExit("[runtime] the guarded build kept failing")
        t_build = time.time() - t0
        BUILD_TIMES.append(t_build)
        print(f"[runtime] built in {t_build:.0f} s", flush=True)
        if check:
            return
        # the baseline and every break in parallel: separate processes, one shared build
        jobs = max(1, int(os.environ.get("BREAKS_JOBS", "4")))
        todo = sorted((b for b in breaks if b.mode != "rebuild"), key=lambda b: b.idx)
        print(f"[runtime] baseline + {len(todo)} breaks, {jobs} at a time", flush=True)
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            base = pool.submit(run_test, root, test_file, test_filter)
            futs = {pool.submit(run_test, root, test_file, test_filter, b.id): b for b in todo}
            v, panic = base.result()
            if v != "GREEN (not caught)":
                for f in futs:
                    f.cancel()
                raise SystemExit(f"[runtime] baseline (no break set) is {v}, not GREEN: the test or a guard is wrong"
                                 "\n  " + "\n  ".join(panic))
            print("[runtime] baseline GREEN", flush=True)
            for f in as_completed(futs):
                v, panic = f.result()
                report(futs[f], v, panic)
    finally:
        fs.restore()
    print(f"[runtime] phase took {time.time() - t0:.0f} s", flush=True)


def rebuild_one(root, test_file, test_filter, b, report):
    fs = Files(root)
    try:
        src = io.open(b.path, encoding="utf-8", newline="").read()
        n = src.count(b.old)
        if n != 1:
            raise SystemExit(f"{b.name}: anchor found {n} times")
        fs.write(b.path, src.replace(b.old, b.new.replace("@BRK", "true")))
        v, panic = run_test(root, test_file, test_filter, label=f"{b.id}*")  # * = rebuild mode: includes its build
        report(b, v, panic)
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


def main(sets, root, argv):
    flags = {a for a in argv if a.startswith("--")}
    args = [a for a in argv if not a.startswith("--")]
    if "--clean" in flags:
        gone, live = clean_targets(root, force=True)
        print("removed:", ", ".join(gone) if gone else "nothing", f"(kept, their checkouts exist: {', '.join(live) or 'none'})")
        return
    if not args:
        raise SystemExit(__doc__)
    set_name, only = args[0], args[1:]
    test_file, test_filter, entries = sets[set_name]
    if not test_filter.strip():
        raise SystemExit(f"set {set_name}: empty test filter")
    left = leftovers(root)
    if left:
        raise SystemExit("leftover .bakbrk files from a crashed run (restore them first):\n  " + "\n  ".join(left))
    breaks = [Brk(i, *e) for i, e in enumerate(entries) if not only or e[0] in only]
    if only and len(breaks) != len(set(only)):
        raise SystemExit(f"unknown break names: {set(only) - {b.name for b in breaks}}")
    t0 = time.time()
    results = {}

    def report(b, v, panic):
        results[b.idx] = (b, v, panic)
        print(b.name, v, *panic, sep="\n  ", flush=True)

    if "--plan" in flags or "--show" in flags:
        files = {}
        groups = plan(breaks, files)
        if "--show" in flags:
            for path, gs in groups.items():
                for region, members in gs:
                    print(f"--- {os.path.relpath(path, root)}  [{', '.join(b.id for b in members)}]")
                    print(render(files[path], region, members))
        for b in breaks:
            print(f"{b.id} {b.mode:8} {b.name}" + (f"   ({b.why})" if b.why else ""))
        print(f"\n{sum(b.mode != 'rebuild' for b in breaks)} runtime, {sum(b.mode == 'rebuild' for b in breaks)} rebuild")
        return
    if "--check" not in flags:
        require_resources()
    prepare_target(root)
    if "--rebuild" in flags:
        for b in breaks:
            b.rebuild("--rebuild")
    else:
        runtime_phase(root, set_name, test_file, test_filter, breaks, report, "--check" in flags)
    if "--check" in flags:
        for b in breaks:
            print(f"{b.id} {b.mode:8} {b.name}" + (f"   ({b.why})" if b.why else ""))
        return
    rest = [b for b in breaks if b.mode == "rebuild"]
    if rest:
        print(f"[rebuild] {len(rest)} breaks, one build each", flush=True)
        for b in rest:
            if b.why and b.why != "--rebuild":
                print(f"  ({b.name}: {b.why})", flush=True)
        for b in rest:
            rebuild_one(root, test_file, test_filter, b, report)
    print("\nSUMMARY")
    for idx in sorted(results):
        b, v, _ = results[idx]
        print(f"{v:20} {b.name}" + ("   [rebuild]" if b.mode == "rebuild" else ""))
    print(f"\n{len(results)} breaks in {time.time() - t0:.0f} s")
    if TIMES:
        print("\nTIMES (wall of the cargo-nextest call / the test's own time as nextest reports it)")
        for label, wall, own in TIMES:
            print(f"  {label:10} {wall:6.1f} s / " + (f"{own:6.1f} s" if own is not None else "   n/a"))
    out = os.environ.get("BREAKS_TIMES_JSON")
    if out:
        io.open(out, "w", encoding="utf-8").write(json.dumps({
            "set": set_name, "total": time.time() - t0, "build": BUILD_TIMES, "runs": TIMES}))


if __name__ == "__main__":
    sys.path.insert(0, HERE)
    import breaks

    main(breaks.SETS, breaks.ROOT, sys.argv[1:])
