# Contributing

Outside contributions are welcome. This document covers the branch model, how to build and test locally, the documentation style this repo uses, and what bar a new configuration flag needs to clear.

## Branch model

- Feature branches (`feat/…`, `fix/…`, `docs/…`) start from `develop` and target `develop` in their pull request.
- `develop` → `main` is the only path to `main`.
- Every push to `main` is a release: CI builds and publishes binaries, and `plugin/.claude-plugin/plugin.json`'s version is what ships. Don't open a PR directly against `main`.

If you don't have push access, fork the repo, branch from `develop` on your fork, and open your pull request back against this repo's `develop` branch.

If the `publish` job fails after it has already pushed the release tag, every subsequent push to `main` fails the `gate` job's tag-exists check by design — that check refuses to silently re-release a version. Recover by re-running the Release workflow via `workflow_dispatch` with `force: true`, which re-tags (force) and upserts the release rather than requiring a version bump.

## Build and test

```sh
mise install     # pins rust 1.95, see mise.toml
cd src/cli
cargo build
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`cargo test` runs the unit tests plus `tb`'s integration suite, which builds real binaries and drives them against real tmux panes and (for the `tmux-assumptions` probes and most `docker_test()`-backed cases) Docker containers. Two things to know before your first run:

- Docker must be running. The `tmux-assumptions` probes (`crates/tb/tests/integration/test_tmux_assumptions.rs`) expect a set of pre-built `tb-test-*` images — build them once with:
  ```sh
  cd tests/tmux-assumptions
  docker build -q -t tb-test-base -f Dockerfile.base .
  for f in Dockerfile.*; do n="${f#Dockerfile.}"; [ "$n" = base ] && continue; docker build -q -t "tb-test-$n" -f "$f" .; done
  ```
- `test_run_against_animated_tui_completes` is a known timing flake — it asserts a 5-second stabilization budget against an animated TUI, and occasionally exceeds it on a loaded machine. A failure there in isolation is not a regression; re-run it before treating it as one.

Also run the shell test suite, which covers `tmux-exec` and the `block-raw-tmux` hook:

```sh
shellspec
```

CI runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and `shellspec` on every PR, so running them locally first catches failures before CI does.

## Documentation style: two registers

`README.md` deliberately mixes two different registers, and a PR that touches docs needs to preserve the split rather than "fixing" it toward one style:

- **Controlled, terse language** in the Terms, Requirements, Installation, Configuration reference, and Troubleshooting sections. These are reference material — a flag's default, an error string's meaning, a step in an install sequence. Precision and scannability matter more than voice here.
- **Ordinary prose** everywhere else — the opening, "why it's worth having," "when to use it," "design constraints." These sections explain motivation and trade-offs, which reads better as normal writing than as a table.

If your PR touches `README.md`, match the register of the section you're editing. Don't convert prose sections into tables, and don't loosen the terse sections into narrative. `plugin/skills/tmux-bridge/SKILL.md` is the command reference proper (what an agent reads at runtime) — README's own command summary should stay a pointer to it, not a duplicate that can drift.

## Adding configuration surface

New flags and options are not free — every one is a thing to document, test, and support indefinitely. Before adding one, have a concrete use case the existing surface can't already express (an existing flag, an existing default, or a combination of the two). "Might be useful" or "matches what other tools do" isn't sufficient by itself. Anything that widens what an agent can reach without the user's explicit action — a new implicit scope, a way around `tb grant` — needs a stronger bar still: say so plainly in the PR description, because it changes the project's core security property, not just its surface.

## CHANGELOG discipline

This project follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Add your entry to `CHANGELOG.md` as part of the same PR that makes the change — not deferred to release time. Any change to the scope/grant model, the agent-pane guard, or the look-before-you-touch enforcement is called out here explicitly regardless of how small it is — those are the changes most likely to silently change what an agent is allowed to reach or do.

## Code of conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md). Reports go to `foss+conduct@navist.com.au`.
