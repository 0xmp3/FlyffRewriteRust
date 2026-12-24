# The two ways to test

| | The fast path | The slow path |
| --- | --- | --- |
| Asks | What did this change break? | Is the rule right, and would a test notice if it were not? |
| When | after every change | once before the review, and again for a fix that touches the same files |
| Runs | every unit test, and the server tests under 5 s | the data tests and the break sets of the files the change touches |
| Command | `python -I tools/test/fast.py` | `python -I tools/ci/data_tests.py --test <file>`, `python -I tools/breaks/breaks.py <file>` |

The fast path does not look for new bugs, and a green one replaces nothing of the slow path.

## The fast path

```powershell
$env:FLYFF_RESOURCE_VS19 = '<VS19 Resource folder>'
$env:FLYFF_RESOURCE = '<VS22 Resource folder>'
python -I tools/test/fast.py
```

- `--unit`: only the tests that need no server and no game data. The formula tests of `flyff-rules`
  (`crates/flyff-rules/tests/ours_formulas.rs`) are among them.
- `--threads <n>`: tests at once, 4 by default. Measured on 2026-12-24 (12 threads): three runs side by side with 4 each were as
  fast as with 12 each, and only with 12 did a test fail for want of CPU time. Alone on the PC, 12 is faster.
- **Use this command and no other for it.** It always builds the whole workspace: naming single packages changes cargo's
  features, and the next build starts nearly from the beginning (about 5 minutes). `data_tests.py` builds the same, so a change is
  built once for both. (The break driver has a target folder of its own.)
- **Working on `ours-bots` only?** `cargo nextest run --cargo-profile fasttest -p ours-bots` builds and runs its unit tests without the
  server, in well under a minute. Its tests on a server are `ours-bots-tests`.
- At the end it names the test files with a red test, and the command that runs one of them alone. The last line also says how
  many slow tests were left out, and the line before it the files of which nothing ran, for example `guild_war` and `lord`:
  a change there needs their data tests before anybody can say that nothing broke.
- A test that takes 120 s is ended and red, so a hang does not block the run.

**A new test is fast unless `slow-tests.txt` names it.** The script ends with an error (exit code 3) when a fast test took over
20 s: make it shorter or add its line. The same when a listed test does not exist any more: correct or remove its line. To make
the list again from a run of all tests, see the head of `fast.py`.

CI runs `fast.py --self-test`, which also checks that the listed names still stand in the code.
