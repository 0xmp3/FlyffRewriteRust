# Git hooks

`pre-commit` checks the formatting of what is being committed, with the same rules as CI
(`.github/workflows/ci.yml`), so a PR never goes red on formatting:

- **Rust:** `rustfmt --edition 2024` on staged `.rs` files under `crates/ours-*` only. Upstream's files keep their
  own formatting (never `cargo fmt`).
- **Web:** prettier on staged files under `web/` (`web/.prettierignore` applies).

It checks the **staged** content (what the commit will hold), changes nothing, and prints the command that fixes it.
It runs for every commit in the checkout, whoever makes it (a person or an agent session).

Switch it on once per clone (git never runs a repository's hooks by itself):

```sh
cargo xtask tools install
```

It sets `core.hooksPath` to `tools/hooks` when it is unset. When it already points somewhere else, it leaves that
value alone and prints a warning with the command below. `cargo xtask doctor` shows the state (on / off /
points elsewhere). The manual way, as a fallback:

```sh
git config core.hooksPath tools/hooks
```

Worktrees share the clone's `.git/config`, so a worktree (`git worktree add`) of a clone that has it is already on;
only a fresh clone needs the step.

**Setting up a new PC** for parallel sessions (sccache, worktree slots, non-incremental worktree builds): see
[`tools/dev/README.md`](../dev/README.md).

Bypass in an emergency: `git commit --no-verify`. CI still checks the PR, so a bypass only moves the failure there.

After changing the hook, run its cases (clean tree needed; every probe is restored):

```sh
sh tools/hooks/test-pre-commit.sh
```

It stages probe files (mis-formatted, unparsable, missing / extra final newline, upstream vs ours, unknown file types,
partial staging, no node on PATH) and checks pass / stop for each.

Not in the hook: clippy and tests (minutes, not seconds). CI runs those; data tests run with
`tools/ci/data_tests.py`.
