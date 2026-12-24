"""Tests of the driver's own parts (no build, no game data): python -I tools/breaks/test_driver.py"""
import contextlib, io, os, shutil, sys, tempfile, unittest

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

    def test_a_raw_string_hides_nothing(self):
        src = 'fn f() { g(r#"a " MAX"#, MAX); g("x") }\n'
        text, lines = consts.apply(self.c, "/r/crates/flyff-game/src/m/x.rs", src, breaks_fast.guard)
        self.assertEqual((lines, text.count("OURS_B07")), ([1], 1))
        self.assertIn('r#"a " MAX"#, (if', text)

    def test_the_twin_adds_no_line(self):
        src = "pub const MAX: i32 = 5; // five\npub const N: [u8; 2] = [0, 1];\n"
        text, _ = consts.apply(self.c, self.c.path, src, breaks_fast.guard)
        self.assertIn("pub const MAX_OURS_B07: i32 = 9;", text.splitlines()[0])
        self.assertEqual(text.count("\n"), src.count("\n"))

    def test_a_use_in_another_constant_is_refused(self):
        for use in ("const D: i32 = MAX * 2;\n", "pub(crate) static D: [u8; MAX] = [0; 5];\n", "const D: [u8; super::MAX] = X;\n"):
            files = {self.c.path: "pub const MAX: i32 = 5;\n", "/r/crates/flyff-game/src/m/x.rs": use}
            self.assertIn("another constant", consts.find_uses(self.c, files), use)


    def two(self, text):
        """The same name in m and in o, and a file that uses it."""
        game = "/r/crates/flyff-game/src/"
        files = {self.c.path: "pub const MAX: i32 = 5;\n", game + "o.rs": "pub const MAX: i32 = 7;\n", game + "x.rs": text,
                 game + "passes_m.rs": "pub use crate::m::MAX;\n", game + "passes_o.rs": "pub use crate::o::MAX;\n"}
        why = consts.find_uses(self.c, files)
        return why, consts.apply(self.c, game + "x.rs", text, breaks_fast.guard)[1]

    def test_two_constants_of_one_name(self):
        self.assertEqual(self.two("use crate::{m::{A, MAX}, o::B};\nfn f() { MAX }\n"), ("", [2]))
        self.assertEqual(self.two("use crate::{m::A, o::{B, MAX}};\nfn f() { MAX }\n"), ("", []))
        self.assertEqual(self.two("use crate::o::MAX;\nfn f() { MAX + crate::m::MAX }\n"), ("", [2]))
        self.assertEqual(self.two("fn f() { crate::passes_m::MAX + crate::passes_o::MAX;\n MAXI }\n"), ("", [1]))
        for unclear in ("use crate::m::*;\nfn f() { MAX }\n", "use crate::MAX;\nfn f() { MAX }\n"):
            self.assertIn("does not say which", self.two(unclear)[0])


class SourceFiles(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.path = os.path.join(self.dir.name, "a.rs")
        with open(self.path, "wb") as f:
            f.write(b"old\r\n")

    def tearDown(self):
        self.dir.cleanup()

    def read(self, more=""):
        with open(self.path + more, "rb") as f:
            return f.read()

    def test_an_interrupted_write(self):
        files, replace = breaks_fast.Files(), os.replace

        def interrupted(*_):
            raise KeyboardInterrupt
        os.replace = interrupted
        try:
            self.assertRaises(KeyboardInterrupt, files.write, self.path, "new")
        finally:
            os.replace = replace
        self.assertEqual(self.read(), b"old\r\n")
        files.restore()
        self.assertEqual(self.read(), b"old\r\n")
        self.assertFalse(os.path.exists(self.path + ".bakbrk"))

    def refuse(self, name, paths):
        """os.replace or io.open refuses these paths, as Windows does for a file another program holds."""
        module = os if name == "replace" else breaks_fast.io
        real = getattr(module, name)

        def call(*args, **kw):
            target = args[1] if name == "replace" else args[0]
            if target in paths and (name == "replace" or "w" in args[1]):
                raise PermissionError(13, "in use", target)
            return real(*args, **kw)
        setattr(module, name, call)
        self.addCleanup(setattr, module, name, real)

    def test_a_file_that_is_open_elsewhere(self):
        files = breaks_fast.Files()
        files.write(self.path, "new")
        self.refuse("replace", {self.path})
        files.restore()
        self.assertEqual(self.read(), b"old\r\n")
        self.assertFalse(os.path.exists(self.path + ".brktmp"))

    def test_one_locked_file_does_not_stop_the_others(self):
        other = os.path.join(self.dir.name, "b.rs")
        shutil.copyfile(self.path, other)
        files = breaks_fast.Files()
        files.write(self.path, "new")
        files.write(other, "new")
        self.refuse("replace", {self.path})
        self.refuse("open", {self.path})
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            self.assertRaises(SystemExit, files.restore)
        self.assertIn("NOT RESTORED", said.getvalue())
        self.assertEqual(breaks_fast.get(other), b"old\r\n")
        self.assertEqual((self.read(), self.read(".bakbrk")), (b"new", b"old\r\n"))

    def test_an_edit_meanwhile_is_kept(self):
        files = breaks_fast.Files()
        files.write(self.path, "new")
        with open(self.path, "ab") as f:
            f.write(b" mine")
        with contextlib.redirect_stdout(io.StringIO()):
            files.restore()
        self.assertEqual((self.read(), self.read(".edited")), (b"old\r\n", b"new mine"))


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


class CargoEnv(unittest.TestCase):
    """Which builds are incremental is always said, never left to cargo's default or a config file (#200)."""

    def env(self, **given):
        names = ("BREAKS_TARGET", "BREAKS_INCREMENTAL", "CARGO_INCREMENTAL")
        old = {n: os.environ.pop(n, None) for n in names}
        os.environ.update(given)
        try:
            return breaks_fast.cargo_env("C:/w/slot-1")
        finally:
            for n in names:
                os.environ.pop(n, None)
                if old[n] is not None:
                    os.environ[n] = old[n]

    def test_its_own_target_is_incremental(self):
        env = self.env()
        self.assertEqual((env["CARGO_INCREMENTAL"], env["SCCACHE_ALLOW_INCREMENTAL"]), ("1", "1"))
        self.assertIn(".breaks", env["CARGO_TARGET_DIR"])

    def test_switched_off(self):
        self.assertEqual(self.env(BREAKS_INCREMENTAL="0")["CARGO_INCREMENTAL"], "0")
        self.assertEqual(self.env(BREAKS_INCREMENTAL="0", CARGO_INCREMENTAL="1")["CARGO_INCREMENTAL"], "0")

    def test_the_shared_target(self):
        self.assertEqual(self.env(BREAKS_TARGET="shared")["CARGO_INCREMENTAL"], "0")


if __name__ == "__main__":
    unittest.main()
