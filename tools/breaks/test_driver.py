"""Tests of the driver's own parts (no build, no game data): python -I tools/breaks/test_driver.py"""
import os, sys, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import breaks_fast, consts, functions, load  # noqa: E402


def broken(src, old, new):
    return functions.broken_body(functions.bodies(src), src, src.index(old), old, new)


class Functions(unittest.TestCase):
    def test_the_innermost_function(self):
        src = "fn a() { fn b() { x(1) } b() }"
        self.assertEqual(broken(src, "x(1)", "x(2)"), (src.index(" x(1)"), " x(2) "))

    def test_braces_in_text_do_not_count(self):
        src = "fn a() { let s = \"}\"; let c = '{'; // }\n /* } */ let r = r#\"}\"#; x(1) }\nfn b() {}"
        self.assertTrue(broken(src, "x(1)", "x(2)")[1].endswith("x(2) "))

    def test_a_target_that_starts_at_the_functions_line(self):
        src = "pub fn a(n: [u8; 4], f: fn(u8) -> u8) -> u8 {\n    1\n}\n"
        self.assertEqual(broken(src, src[:-3], src[:-3].replace("    1", "    2"))[1], "\n    2\n")

    def test_lifetimes_are_no_characters(self):
        src = "fn a<'x>(s: &'x str) -> &'x str { y(s) }"
        self.assertEqual(broken(src, "y(s)", "z(s)")[1], " z(s) ")

    def test_outside_a_function(self):
        src = "trait T { fn a(&self); }\nstatic X: u8 = 1;\nfn b() {}"
        self.assertIsNone(broken(src, "u8 = 1", "u8 = 2"))
        self.assertIsNone(broken("fn b(x: u8) {}", "u8", "u16"))


class Consts(unittest.TestCase):
    def setUp(self):
        self.c = consts.Const("/r/crates/flyff-game/src/m/mod.rs", "MAX")
        b = breaks_fast.Brk(7, "n", self.c.path, "", "")
        b.mode, b.const = "const", ("i32", "9")
        self.c.breaks = [b]
        consts.crate_dir, self.old = lambda p: "/r/crates/flyff-game", consts.crate_dir

    def tearDown(self):
        consts.crate_dir = self.old

    def test_uses_are_guarded_and_nothing_else(self):
        src = 'use super::MAX;\n// MAX\nfn f() { g("MAX", MAX, super::MAX, MAXIMUM) }\n'
        text, lines = consts.apply(self.c, "/r/crates/flyff-game/src/m/x.rs", src, breaks_fast.guard)
        use = '(if crate::ours_brk("b07") { crate::m::MAX_OURS_B07 } else { %s })'
        self.assertEqual(text, src.replace(', MAX, super::MAX,', f", {use % 'MAX'}, {use % 'super::MAX'},"))
        self.assertEqual(lines, [3, 3])

    def test_the_twin_adds_no_line(self):
        src = "pub const MAX: i32 = 5; // five\npub const N: [u8; 2] = [0, 1];\n"
        text, _ = consts.apply(self.c, self.c.path, src, breaks_fast.guard)
        self.assertIn("pub const MAX_OURS_B07: i32 = 9;", text.splitlines()[0])
        self.assertEqual(text.count("\n"), src.count("\n"))

    def test_a_use_in_another_constant_is_refused(self):
        files = {self.c.path: "pub const MAX: i32 = 5;\n", "/r/crates/flyff-game/src/m/x.rs": "const D: i32 = MAX * 2;\n"}
        self.assertIn("another constant", consts.find_uses(self.c, files))


class Process:
    def __init__(self, polls):
        self.polls = polls

    def poll(self):
        self.polls -= 1
        return 0 if self.polls <= 0 else None


class Queue(unittest.TestCase):
    def run_with(self, jobs, busy=None):
        os.environ["BREAKS_JOBS"] = jobs
        old = load.Gate.sample, load.STAGGER_S, load.free_mem_gb
        load.STAGGER_S, load.free_mem_gb = 0.0, lambda: 64
        if busy is not None:
            load.Gate.sample = lambda self: setattr(self, "busy", busy)
        ended = []
        try:
            most = load.run_queue(range(12), lambda i: Process(3), lambda i, *_: ended.append(i), lambda i: -i)
        finally:
            load.Gate.sample, load.STAGGER_S, load.free_mem_gb = old
            del os.environ["BREAKS_JOBS"]
        self.assertEqual(sorted(ended), list(range(12)))
        return most

    def test_a_fixed_number(self):
        self.assertEqual(self.run_with("3"), 3)

    def test_a_full_machine_keeps_the_minimum_going(self):
        self.assertEqual(self.run_with("auto", busy=100.0), load.MIN_JOBS)

    def test_a_quiet_machine_gets_more(self):
        self.assertEqual(self.run_with("auto", busy=5.0), min(load.MAX_JOBS, 12))


if __name__ == "__main__":
    unittest.main()
