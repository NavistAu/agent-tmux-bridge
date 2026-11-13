# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Any change to the scope/grant model, the agent-pane guard, or the
look-before-you-touch write enforcement is called out here regardless of
size — those are the changes most likely to silently change what an agent is
allowed to reach or do.

## [Unreleased]

### Fixed

- `ensure-binary.sh` no longer leaves `tb/tb-receipt.json` and
  `tb-vault/tb-vault-receipt.json` in `~/.config`. The installer's receipt now
  lands in `$CLAUDE_PLUGIN_DATA` beside the binaries; nothing reads it. Receipts
  already in `~/.config/tb` and `~/.config/tb-vault` can be deleted.

- The grant-code expiry timer compared the badge against its own value when the
  timer was created instead of when it fired, so an expired `@tb_grant` badge
  could linger and a stale timer could clear a newer code. The comparison now
  runs at fire time.
- `tb-vault --help` (and `-h`, `--version`, `-V`) print and exit instead of
  binding the socket and starting the daemon; unknown arguments are refused
  with exit status 2.
- Stability no longer reads a continuously scrolling pane as settled. A screen
  whose rows moved up between samples is now detected as a scroll and counted
  as a change (not as per-row noise), so `tb run` and `tb await` keep waiting
  while output streams. Scroll transitions also no longer mark rows volatile.
- The raw-tmux hook no longer refuses a command just because it holds an
  interpreter word (even inside a quoted grep pattern or a later `&&` segment)
  next to a tmux token that only a tool which cannot run commands (grep/rg/ag,
  cat/head/tail/ls, jq, plain sed) carries as data. The hook now tokenizes the
  command quote-aware; anything it cannot tokenize keeps the old, stricter
  verdict.
- Raw-tmux hook (security): closed forms that reached tmux without a refusal:
  `env FOO=1 tmux`, `FOO=1 tmux`, `xargs [opts] tmux`, `find -exec tmux`,
  `sed` with the `e` command or `s///e` flag, `rg --pre`, `eval`, and tmux text
  piped into an interpreter, xargs or `sed e`. The scope/grant model is
  unchanged; only the hook's coverage grew.
- Stale pre-rename names: the raw-tmux hook's refusal text, the README title,
  intro and install line, and the skill's frontmatter `name` (was
  `tmux-claude-bridge`, so the skill loaded as `tmux-bridge:tmux-claude-bridge`)
  now say `tmux-bridge`.

## [2.1.1] - 2026-10-20

### Added

- `ensure-binary.sh` uses a local cargo build when the install's data dir has
  a `dev-target` file naming a release dir (e.g. a checkout's
  `src/cli/target/release`), so the develop branch can be dogfooded without a
  release.

## [2.1.0] - 2026-10-18

### Added

- `tb send <name> "<text>" --human [--speed fast|normal|slow]`: type the text
  a character at a time with randomised human-like delays, then submit and
  verify as usual. Ported from the old `tmux-exec` shell tool's human mode,
  using its tuned timings: per character `base + rand(0..jitter)` ms of
  30+40 (`fast`, the default), 55+50 (`normal`) or 110+100 (`slow`), an extra
  half-base after a space, and a 150-350 ms pause before Enter. `--speed`
  requires `--human`. Without `--human`, `send` is unchanged; look-before-
  you-touch, scope, the agent-pane guard and redaction all still apply.

### Changed

- **Write enforcement**: `send`, `run`, `start` and `submit` now refuse on a
  pane in a tmux mode (`copy-mode`, `view-mode`, ...). Keys sent to such a
  pane run as that mode's key bindings, not as program input, and some of
  those bindings (`t`, `f`, `/`) open blocking prompts that capture the
  user's whole client. A `run-shell` binding that prints output (e.g. a
  `tb mark` key binding) leaves the pane in view-mode, so this was reachable
  without the user ever scrolling. `tb status` reports the mode as
  `pane_mode` when one is active. `signal` is unchanged.

- **Grants**: the confirmation code is no longer shown in a `display-popup`
  that blocked on the user viewing the window and timed out unseen. `tb grant`
  now sets the pane option `@tb_grant` on the requesting pane (e.g.
  `K7QM2X = tb grant scope session (10m remaining)`) and returns immediately.
  Render it in your tmux config, e.g. add
  `#{?@tb_grant,#[fg=#080808]#[bg=#ffaf00]#[bold] #{@tb_grant} #[none],}` to
  `pane-border-format` (or `window-status-format`/`status-right`). The challenge now stays valid
  **10 minutes** (was 2) and the option is cleared on confirm, wrong code,
  `--revoke-all` or expiry. The code is still never printed to the agent.
  The `--timeout` flag on `tb grant` is removed (nothing waits any more).

## [2.0.3] - 2026-10-07

### Fixed

- The plugin is now named `tmux-bridge` (it was `claude-tmux-bridge`). Claude Code reserves the
  `claude-` prefix for its own plugins and refuses it in a third party's
  manifest. Existing installs: uninstall `claude-tmux-bridge@navistau`, then install
  `tmux-bridge@navistau`.

## [2.0.2] - 2026-08-26

### Fixed

- **Look-before-you-touch**: a pane *resize* between the read and the write is
  no longer mistaken for drift. Re-tiling a window (a sibling pane added or
  removed — ordinary `td` fleet churn) rewraps the same text onto different
  lines, which the line-based freshness check read as `Moved` and refused, so
  every pane went un-writable after each layout change until re-read. The gate
  now falls back to a reflow-tolerant compare: a write is admitted when the
  caller has seen the same *visible characters*, in order, even if wrapping
  moved. New program output adds characters and is still refused, so the
  never-fire-blind guarantee is unchanged — only pure re-layout is forgiven.
- `ensure-binary.sh` now symlinks the installed `tb`/`tb-vault` into
  `~/.local/bin` so the bare `tb` the skill invokes actually resolves. The
  installer runs with `NO_MODIFY_PATH`, so the binaries land in
  `$CLAUDE_PLUGIN_DATA/bin` — off PATH — and were reachable only by full path.
  Best-effort and assumes `~/.local/bin` is on PATH; a failure never fails
  session start.

## [2.0.1] - 2026-08-23

### Fixed

- `tb mark` refuses an empty (or all-whitespace) codeword instead of storing
  it. tmux reads an empty `@tb_name` back as "no name", so such a pane was
  marked in tmux and unregistered in tb at once, and neither `tb unmark` nor
  `tb unmark ""` could clear it.
- `--plain` (`--format text`) prints table rows. `tb list --plain` printed
  nothing at all, and `tb find --plain` dropped every match, because the text
  backend rendered scalars only. Rows now print as aligned columns, headers
  included — an empty table still shows its header row.
- **Scope**: the no-anchor refusal names `$TMUX_PANE` instead of concluding
  "tb is not running inside tmux", and points a `tmux run-shell` caller at
  `TMUX_PANE=#{pane_id} tb ...`. tmux gives a run-shell job — how a key
  binding invokes tb — `$TMUX` but not `$TMUX_PANE`, so every such binding
  hit this refusal and the old wording sent the reader hunting for a tmux
  that was right there. What is reachable is unchanged.

## [2.0.0] - 2026-08-19

First public release.

### Added

- `tb mark`/`tb list`/`tb status`: register a tmux pane by name and inspect
  its kind (`shell`/`ssh`/`repl`/`tui`/`agent`/`unknown`), host, cwd, and
  (for an `agent` pane) the live Claude Code peer to message instead of
  driving directly.
- `tb run`/`tb send`/`tb read`/`tb submit`/`tb signal`: drive a marked pane —
  synchronous shell commands with exit codes, literal text with submit
  verification, screen reads with delta support, and signal keys.
- `tb start`/`tb poll`/`tb await`/`tb watch`: asynchronous completion —
  a long-running command handle, or a block on a pane's screen reaching a
  regex match or an idle state, instead of a polling loop.
- **Look-before-you-touch enforcement**: `send`/`run`/`start`/`submit`/`signal`
  refuse on a pane that hasn't been read, or that changed since it was last
  read, closing the gap where an agent acts blind on stale screen state.
- **Scope and grants**: an agent reaches only the panes in its own tmux
  window by default. Widening that (`tb grant scope window|session|server`)
  or unblocking raw `tmux` (`tb grant raw-tmux`) requires the user to confirm
  a one-time code shown on their own screen — the agent cannot grant itself
  anything.
- **Agent-pane guard**: `send`/`read`/`run`/`start`/`watch`/`submit` refuse on
  a pane resolved to another live Claude Code session, naming its peer for
  `SendMessage` instead — screen-scraping or driving another agent's pane is
  blocked by default, not just discouraged.
- **Peer heartbeat**: `tb status` on an agent pane reports `peer_status`,
  `peer_waiting_for`, and `peer_in_state_secs`, so a blocked peer can be told
  apart from a silent one without guessing.
- `block-raw-tmux.sh`: a `PreToolUse(Bash)` hook that blocks raw `tmux`
  invocations (including path-qualified, wrapped, and interpreter-based
  attempts to route around it) from the agent's own Bash tool.
- `tb vault store`/`capture`/`send`/`list`/`purge`: an in-memory secret store
  scoped to the `tb-vault` daemon's own process, so a password or token
  passes from the user directly into a pane's prompt without ever appearing
  in the agent's transcript or a shell's history.
- Heuristic + deterministic secret redaction on captured pane output.
- `--report`: write a large result to a file instead of returning it inline,
  for a caller to `Read`/`Grep` deliberately.
- A verbosity ladder (`-v`/`-vv`/`-vvv`, `--format json`) that keeps default
  output lean — CSV for `tb list`/`tb find`/`tb vault list`, `key=value` text
  otherwise.
- `tb init`: shell integration for invisible exit-code capture in a local
  shell, with no marker left in command history.
