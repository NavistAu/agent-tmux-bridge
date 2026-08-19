# `tb status` self-check — detecting a broken-for-messaging session

Status: in progress.

## Why

A live investigation (2026-08-09, see `tb-core::session`'s module docs and
its `resolve_in_dir` reachability tests) found Claude Code sessions can end
up broken for cross-session messaging two ways, both invisible from inside
the session itself and both fixed only by a restart:

- **Registered but unbound.** `~/.claude/sessions/<pid>.json` exists, but
  `messagingSocketPath` is missing or does not name a bound Unix socket on
  disk. The session can `SendMessage` out, but nothing can reach it —
  it never shows up in a peer's `ListAgents`, and any reply sent to it
  vanishes silently.
- **Not registered at all.** No `<pid>.json` for a live `claude` process.
  Same symptom, more total: the session is invisible to `ListAgents`
  outright. 13 such live processes were found on this machine in the
  investigation that motivated this feature.

The root cause is upstream in Claude Code's own session bootstrap — tb has
no fix for either. What tb *can* do is tell the operator their session is
broken before they spend time wondering why a peer never answers. That is
the entire scope here: detection, not repair.

## Model

`tb status` already reports a *peer's* messaging reachability (`peer` /
`peer_status`, gated on `resolve_peer`'s socket check). This is the
opposite direction: is the session tb is running *inside*, right now,
itself reachable? `resolve_peer`'s existing self-pane check (comparing a
target against `$TMUX_PANE`) answers "is this pane mine", a different
question from "is my session healthy" — a pane can be mine and still be
running a session with no working inbox.

**Identifying "self."** The registry keys each entry by the session's own
pid (`<pid>.json` — confirmed against this machine's real
`~/.claude/sessions/`, not just the fixture names in tb's tests). Claude
Code sets `$CLAUDE_PID` in every subprocess environment, tb included — the
same category of affordance `$TMUX_PANE`/`$CLAUDE_CONFIG_DIR` already are
for `resolve_peer`/`config_dir`, so this reuses that pattern rather than
inventing process-tree-walking. `$CLAUDE_PID` absent (tb invoked outside a
Claude Code session, or an older Claude Code build predating the var) means
self-check has no question to answer — it is skipped, not reported as
broken, the same way `resolve_peer` skips rather than errors when
`$TMUX_PANE` doesn't apply.

**Two checks, matching the two failure modes exactly:**

1. Does `<config_dir>/sessions/<pid>.json` exist? If not: `unregistered`.
2. If it exists, does its `messagingSocketPath` name a file that `stat`s as
   `S_ISSOCK`? If not (field absent, or path missing/not-a-socket on disk):
   `unbound`.
3. Otherwise: `ok`.

A third, narrower case — the file exists but isn't valid JSON, or is valid
JSON with no readable `messagingSocketPath` — folds into `unbound` rather
than `unregistered`: the file's presence already answers check 1, so
whatever is wrong with its contents is a reachability problem, not a
registration problem. This mirrors `RegistryEntry`'s existing
degrade-silently rule (malformed input never invents a distinction the data
doesn't actually support).

**Health is reported, not just breakage.** The spec calls this out
explicitly: a silent absence of warnings reads the same whether messaging
is fine or the check never ran. `self_messaging` is always present (`ok` /
`unregistered` / `unbound`) whenever `$CLAUDE_PID` resolved at all;
`self_warning` carries the operator-facing sentence and is present only for
the two unhealthy states.

**Where it surfaces.** `tb status` is per-pane (`target: Option<String>`,
defaulting to the current pane). The self-check has nothing to do with
*which* pane was targeted — it's about the calling process's own session —
so it is not folded into the peer-reachability fields `StatusResponse`
already carries for the targeted pane. It rides on the same response as an
independent pair of fields, populated only on the bare `tb status` (no
explicit target) path: that is the "self" invocation by construction
(explicitly naming a different pane's codeword is asking about that pane,
not this session), and it means the check doesn't run — and can't produce a
misleading `self_messaging` about *this* session — when the command is
being used to inspect someone else's pane.

Both new fields are level-0 scalars, next to `kind`/`host`/`cwd`: this is
the same "don't hide the point of the command behind `-vvv`" reasoning
`StatusResponse`'s doc comment already gives for why its `PaneInfo` fields
are level-0 instead of the level-3 default every other response uses.

## Non-goals

- Fixing either failure mode. Both are upstream Claude Code bootstrap bugs;
  restarting `claude` is the only remedy, and the warning text says so.
- Checking a *peer's* pid this way. `resolve_peer`'s pane-keyed scan
  already answers reachability for a target pane; this feature answers a
  different question (the caller's own session) that pane-keyed scanning
  can't reach, since a session with no working inbox may also have no
  `tmux` field a scan could ever match in the first place.
- A standalone `tb selfcheck` (or similar) command. The spec asks for this
  surfaced through `tb status`; a dedicated command is a larger surface for
  a check that's cheap enough to run on every bare `tb status` already.

## Implementation

`tb-core::session` gains:

- `MessagingHealth` (`Ok` / `Unregistered` / `Unbound`), with `as_str()` for
  the scalar value and `warning()` for the operator-facing message (`None`
  for `Ok`).
- `self_pid()` — reads `$CLAUDE_PID`, via the same injectable-lookup split
  (`self_pid_from`) `config_dir`/`config_dir_from` already establish, so the
  env dependency is unit-testable without mutating the real process env.
- `self_messaging_health(pid, sessions_dir)` — the two-check logic above,
  built on the existing `RegistryEntry` deserialization and `is_bound_socket`
  rather than a parallel implementation; a `socket_exists` predicate is
  injectable the same way `resolve_in_dir_with_socket_check` already
  separates the matching logic from the real filesystem check.

`commands::status::run` gains an `is_self: bool` parameter. `main.rs`
computes it from `target.is_none()` *before* resolving a target.

**Revised** (post-review): the no-target case originally still went through
`resolve_target_or_current`, which hard-errors when the current pane has no
`@tb_name` mark — gating the self-check behind pane marking, which directly
contradicts the Model section above. Fixed via `mark::resolve_self_target`:
prefer the mark when one exists (unchanged), but when the current pane is
real and simply unmarked, fall back to its raw stable id with
`pane::resolve_target` forced open rather than erroring, so the self-check
still runs. Only "no current pane at all" (tb not running inside tmux)
still hard-errors — there is truly nothing to report either way. When
`is_self`, `status::run` calls `session::self_pid()` and, if it resolves,
`session::self_messaging_health`, and carries the result into
`StatusResponse`'s two new optional fields.

## Testing

- Unit (`tb-core::session`): `self_messaging_health` against fixture
  sessions dirs, following the existing `resolve_in_dir_with_socket_check`
  fixture-naming convention (`tb-session-test-<tag>-…`):
  - no `<pid>.json` at all → `Unregistered`.
  - `<pid>.json` present, no `messagingSocketPath` field → `Unbound`.
  - `<pid>.json` present, `messagingSocketPath` set but missing on disk →
    `Unbound` (mirrors `messaging_socket_path_present_but_missing_on_disk_yields_none`).
  - `<pid>.json` present, `messagingSocketPath` a real bound socket → `Ok`.
  - `<pid>.json` present but malformed JSON → `Unbound`, not `Unregistered`.
  - `self_pid_from`: present/absent/empty `$CLAUDE_PID`, mirroring
    `config_dir_from`'s three env-fallback tests.
- Unit (`tb-core::output`): `StatusResponse` renders `self_messaging`
  omitted when `None`, present at level 0 as `"ok"`/`"unregistered"`/
  `"unbound"` when `Some`, and `self_warning` present only for the two
  unhealthy values — mirroring the existing `status_level0_*` tests'
  level/omission style.
