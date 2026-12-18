# Git hooks

`pre-commit` checks the formatting of what is being committed, with the same rules as CI
(`.github/workflows/ci.yml`), so a PR never goes red on formatting:

- **Rust:** `rustfmt --edition 2024` on staged `.rs` files under `crates/ours-*` only. Upstream's files keep their
  own formatting (never `cargo fmt`).
- **Web:** prettier on staged files under `web/` (`web/.prettierignore` applies).

It checks the **staged** content (what the commit will hold), changes nothing, and prints the command that fixes it.
It runs for every commit in the checkout, whoever makes it (a person or an agent session).

Switch it on once per checkout:

```sh
git config core.hooksPath tools/hooks
```

Bypass in an emergency: `git commit --no-verify`. CI still checks the PR, so a bypass only moves the failure there.

Not in the hook: clippy and tests (minutes, not seconds). CI runs those; data tests run with
`tools/ci/data_tests.py`.
