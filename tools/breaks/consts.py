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
    r'//[^\n]*|/\*.*?\*/|b?"(?:\\.|[^"\\])*"|b?\'(?:\\.|[^\'\\])\''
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


def imports(src, name, module):
    """Does a `use` of `src` bring `name` in from `module` (its last part)?"""
    last = module.rsplit("::", 1)[-1]
    return any(m["use"] and re.search(rf"\b{name}\b", m["use"]) and re.search(rf"\b{last}\s*::", m["use"])
               for m in TOKEN.finditer(src))


class Const:
    """One constant with the breaks that change it."""

    def __init__(self, path, name):
        self.path, self.name, self.breaks, self.files = path, name, [], []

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
    crate, module = module_of(c.path)
    defined = re.compile(rf"\bconst\s+{c.name}\s*:")
    several = sum(1 for s in files.values() if c.name in s and defined.search(s)) > 1
    for path, src in files.items():
        if c.name not in src:
            continue
        # two constants of one name (piercing's and refine's PIERCING_SIZE_COST): only files that import this one
        if several and not same(path, c.path) and not imports(src, c.name, module):
            continue
        hit = False
        for m in TOKEN.finditer(src):
            if m["const"] and re.search(rf"\b{c.name}\b", m["const"]):
                if not re.search(rf"\bconst\s+{c.name}\s*:", m["const"]):
                    return f"used in another constant ({os.path.basename(path)})"
            elif m["path"] and m["path"].rsplit("::", 1)[-1] == c.name:
                hit = True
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
        elif m["path"] and m["path"].rsplit("::", 1)[-1] == c.name:
            chain = "".join(f"if {guard(b)} {{ {prefix}::{c.twin(b)} }} else " for b in live)
            out += [text[pos:m.start()], f"({chain}{{ {m['path']} }})"]
            pos = m.end()
            lines.append(text.count("\n", 0, m.start()) + 1)
    out.append(text[pos:])
    return "".join(out), lines
