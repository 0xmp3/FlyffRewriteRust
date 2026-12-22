"""Finds the function a break sits in (issue #130)."""
import re

TOKEN = re.compile(
    r"//[^\n]*|/\*.*?\*/"
    r'|b?r(?P<h>#*)".*?"(?P=h)|b?"(?:\\.|[^"\\])*"'
    r"|b?'(?:\\(?:u\{[^}]*\}|x..|.)|[^'\\])'"
    r"|(?P<word>[A-Za-z_]\w*)|(?P<mark>[{}()\[\];])", re.S)


def bodies(src):
    """[(start, end)] of every function body, between its braces."""
    out, stack, depth = [], [], 0
    pending = None  # the bracket depth a `fn` was seen at: its body is the next `{` there
    for m in TOKEN.finditer(src):
        if m["word"] == "fn":
            after = src[m.end():m.end() + 1]
            if after.isspace():  # not the type `fn(..)`
                pending = depth
            continue
        c = m["mark"]
        if not c:
            continue
        if c in "([":
            depth += 1
        elif c in ")]":
            depth -= 1
        elif c == ";":
            if pending == depth:
                pending = None  # a trait's method without a body
        elif c == "{":
            is_fn = pending == depth
            stack.append((m.end(), is_fn))
            if is_fn:
                pending = None
            depth += 1
        elif stack:
            start, is_fn = stack.pop()
            depth -= 1
            if is_fn:
                out.append((start, m.start()))
    return out


def broken_body(found, src, at, old, new):
    """(where the innermost body that holds the change starts, that body with the change), or None. Only what really
    changes has to be inside: a target often begins with the function's own line."""
    p = 0
    while p < min(len(old), len(new)) and old[p] == new[p]:
        p += 1
    s = 0
    while s < min(len(old), len(new)) - p and old[-1 - s] == new[-1 - s]:
        s += 1
    lo, hi = at + p, at + len(old) - s
    inside = [(a, b) for a, b in found if a <= lo and hi <= b]
    if not inside:
        return None
    start, end = max(inside, key=lambda x: x[0])
    return start, src[start:lo] + new[p:len(new) - s] + src[hi:end]
