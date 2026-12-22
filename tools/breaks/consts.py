"""Breaks of a constant without a build of their own (issue #130).

`("price one less", path, "pub const BUY_PENYA: i64 = 100;", "pub const BUY_PENYA: i64 = 99;")` cannot sit behind a
runtime guard: a constant's value is fixed when the code is compiled. So the driver leaves the constant alone, puts
a twin with the broken value beside it, and turns every USE into
`(if crate::ours_brk("b07") { <module>::BUY_PENYA_OURS_B07 } else { BUY_PENYA })`.

A use the guard cannot reach (inside another constant) sends the break to rebuild mode, with the reason. A use that
does not compile that way (a match pattern, a `const fn`) does the same through the build's errors.
"""
import io, os, re

DEF = re.compile(r"(?:pub(?:\([^)]*\))?\s+)?const\s+([A-Z_][A-Z0-9_]*)\s*:\s*(.+?)\s*=\s*(.+);\s*$", re.S)
# in this order: what is skipped whole, then paths (`a::b::NAME`)
TOKEN = re.compile(
    r'//[^\n]*|/\*.*?\*/|b?r(?P<h>#*)".*?"(?P=h)|b?"(?:\\.|[^"\\])*"|b?\'(?:\\.|[^\'\\])\''
    r"|(?P<use>(?:pub(?:\([^)]*\))?\s+)?\buse\s[^;]*;)"
    r"|(?P<const>(?:pub(?:\([^)]*\))?\s+)?\b(?:const|static)\s+[A-Z_][A-Z0-9_]*\s*:.*?;[ \t]*(?=//|\r?\n))"
    r"|(?P<path>\b[A-Za-z_]\w*(?:::[A-Za-z_]\w*)*)", re.S)
NOT_BUILT = {"flyff-wasm"}  # not part of the actor tests' build


def crate_dir(path):
    d = os.path.dirname(os.path.abspath(path))
    while len(d) > 3 and not os.path.isfile(os.path.join(d, "Cargo.toml")):
        d = os.path.dirname(d)
    return d


def module_of(path):
    """(crate name as in code, module path inside it): crates/flyff-game/src/a/mod.rs -> (flyff_game, a)."""
    d = crate_dir(path)
    parts = os.path.relpath(os.path.abspath(path), os.path.join(d, "src")).replace("\\", "/")[:-3].split("/")
    if parts[-1] in ("mod", "lib"):
        parts.pop()
    return os.path.basename(d).replace("-", "_"), "::".join(parts)


def sources(root, cache={}):
    """path -> text of every upstream source file."""
    if root not in cache:
        cache[root] = {}
        base = os.path.join(root, "crates").replace("\\", "/")
        for crate in sorted(os.listdir(base)):
            if not crate.startswith("flyff-") or crate in NOT_BUILT:
                continue
            for d, _, fs in os.walk(f"{base}/{crate}/src"):
                for f in fs:
                    if f.endswith(".rs"):
                        p = os.path.join(d, f).replace("\\", "/")
                        cache[root][p] = io.open(p, encoding="utf-8", newline="").read()
    return cache[root]


def same(a, b):
    return os.path.normcase(os.path.abspath(a)) == os.path.normcase(os.path.abspath(b))


def use_paths(text):
    """`use a::{b::X, c::{Y, self}};` -> [a::b::X, a::c::Y, a::c::self]"""
    text = re.sub(r"//[^\n]*|/\*.*?\*/", "", text, flags=re.S)
    text = re.sub(r"\s+as\s+\w+", "", text[text.index("use") + 3:].rstrip().rstrip(";"))
    out, stack, cur = [], [""], ""
    for c in re.sub(r"\s", "", text) + ",":
        if c == "{":
            stack.append(stack[-1] + cur)
            cur = ""
        elif c in ",}":
            if cur:
                out.append(stack[-1] + cur)
            cur = ""
            if c == "}":
                stack.pop()
        else:
            cur += c
    return out


def means(c, path, src, used):
    """Is `used` (a path ending in the constant's name) this constant? True, False, or None: cannot tell. Only asked
    when several constants share the name."""
    last = lambda p: p.split("::")[-2] if "::" in p else ""
    module = module_of(c.path)[1].rsplit("::", 1)[-1]
    others = {module_of(p)[1].rsplit("::", 1)[-1] for p in c.defined if not same(p, c.path)}
    if "::" not in used:
        if any(same(p, path) for p in c.defined):
            return same(path, c.path)
        found = [p for m in TOKEN.finditer(src) if m["use"] for p in use_paths(m["use"])
                 if p.rsplit("::", 1)[-1] == c.name]
        if len(found) != 1:
            return None  # a glob import, or two
        used = found[0]
    if last(used) == module and module not in others:
        return True
    if last(used) in others and last(used) != module:
        return False
    # a module that only passes the name on (`pub use other::NAME;`)
    via = [(p, s) for p, s in c.sources.items() if last(used) and not same(p, path)
           and module_of(p)[1].rsplit("::", 1)[-1] == last(used)]
    return means(c, *via[0], c.name) if len(via) == 1 else None


class Const:
    """One constant with the breaks that change it."""

    def __init__(self, path, name):
        self.path, self.name, self.breaks, self.files = path, name, [], []
        self.defined = [path]  # every file with a constant of this name
        self.sources = {}

    def is_use(self, path, src, m):
        """Is this token a use of the constant? None: cannot tell."""
        if not m["path"] or m["path"].rsplit("::", 1)[-1] != self.name:
            return False
        return True if len(self.defined) == 1 else means(self, path, src, m["path"])

    def twin(self, b):
        return f"{self.name}_OURS_{b.id.upper()}"


def parse(b, src):
    """The changed definition as (name, type, new value), or None."""
    at = src.index(b.old)
    start = src.rfind("\n", 0, at) + 1
    end = src.find("\n", at + len(b.old))
    end = len(src) if end < 0 else end
    line = (src[start:at] + b.new + src[at + len(b.old):end]).strip()
    line = re.sub(r"\s*//[^\n]*$", "", line)
    m = DEF.fullmatch(line)
    return m.groups() if m else None


def plan(root, breaks):
    """Takes the breaks in mode `rebuild` that change a constant and finds every use. Returns [Const]."""
    out = {}
    for b in breaks:
        if b.mode != "rebuild" or b.why != "const / static":
            continue
        files = sources(root)
        path = next((p for p in files if same(p, b.path)), None)
        d = parse(b, files[path]) if path else None
        if not d:
            b.why = "a constant this driver cannot read"
            continue
        c = out.get((path, d[0]))
        if c is None:
            c = Const(path, d[0])
            c.why = find_uses(c, files)
            out[(path, d[0])] = c
        if c.why:
            b.why = c.why
            continue
        b.mode, b.why, b.const = "const", "", (d[1], d[2])
        c.breaks.append(b)
    return [c for c in out.values() if c.breaks]


def find_uses(c, files):
    """Fills c.files with the files that use the constant; returns why that is not possible, or ""."""
    defined = re.compile(rf"\bconst\s+{c.name}\s*:")
    c.sources = files
    c.defined = [p for p, s in files.items() if c.name in s and defined.search(s)]
    for path, src in files.items():
        if c.name not in src:
            continue
        hit = False
        for m in TOKEN.finditer(src):
            if m["const"]:
                rest = m["const"].split(":", 1)[-1]  # its type (`[u8; MAX]`) and its value
                for u in TOKEN.finditer(rest):
                    if c.is_use(path, src, u) is not False:
                        return f"used in another constant ({os.path.basename(path)})"
                continue
            use = c.is_use(path, src, m)
            if use is None:
                return f"several constants have this name, and {os.path.basename(path)} does not say which it uses"
            hit = hit or use
        if hit or same(path, c.path):
            c.files.append(path)
    return ""


def apply(c, path, text, guard):
    """The text of `path` with the twins (in the defining file) and every use guarded. Adds no line, so the line
    numbers of the build's errors stay right. Returns (text, [line of each guarded use])."""
    live = [b for b in c.breaks if b.mode == "const"]
    if not live:
        return text, []
    crate, module = module_of(c.path)
    here = module_of(path)[0]
    prefix = "::".join(x for x in ("crate" if here == crate else crate, module) if x)
    out, pos, lines = [], 0, []
    for m in TOKEN.finditer(text):
        if m["const"] and same(path, c.path) and re.search(rf"\bconst\s+{c.name}\s*:", m["const"]):
            twins = "".join(f" #[doc(hidden)] #[allow(missing_docs, dead_code)] pub const {c.twin(b)}: {b.const[0]} = "
                            f"{b.const[1]};" for b in live)
            out += [text[pos:m.end()].rstrip(" \t"), twins, " "]
            pos = m.end()
        elif c.is_use(path, text, m):
            chain = "".join(f"if {guard(b)} {{ {prefix}::{c.twin(b)} }} else " for b in live)
            out += [text[pos:m.start()], f"({chain}{{ {m['path']} }})"]
            pos = m.end()
            lines.append(text.count("\n", 0, m.start()) + 1)
    out.append(text[pos:])
    return "".join(out), lines
