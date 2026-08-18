# `tb await --until` — content-condition completion for async TUI handles

Status: in progress.

## Why

Tranche B (2026-08-09, see `docs/superpowers/specs/2026-08-09-tb-wait-and-deltas-design.md`)
gave `tb watch <pane>` two completion predicates — `--until <regex>` and
`--idle <ms>` — and fixed the volatility-tolerant `Stability` predicate so an
animated pane (spinner, elapsed-time counter) can settle at all. Both landed.

That tranche only touched the pane-watching path. The async handle path
(`tb start` → `tb poll`/`tb await`) still has exactly one completion signal
for a `repl`/`tui`/`unknown` pane (`CaptureStrategy::Diff`): idle
stabilization, via `wait_for_stabilization`. `Integration` and `Sentinel`
handles (shell panes) don't need more — they have an exact, nonce-keyed exit
code. `Diff` handles don't have that luxury, and idle stabilization is the
wrong predicate whenever the pane genuinely never goes idle: a build log that
keeps printing after the build itself has succeeded, a chatty dashboard, a
REPL that leaves a background thread ticking. `tb await` on such a handle can
only time out — it has no way to say "done" means "this text appeared," the
same content-condition signal `tb watch` already has.

## Model

Extend `tb await` with `--until <regex>`, matching `tb watch`'s flag name so
the two commands stay consistent (`await` a handle, `watch` a pane — same
split as tranche B settled, now with matching vocabulary for the one
predicate they share).

- **Scope: `Diff`-strategy handles only.** `Integration`/`Sentinel` handles
  already have an exact completion signal (the shell's exit code); `--until`
  has nothing to add there and is not wired into either arm. Passing it
  against such a handle is harmless — it is simply unused for that strategy,
  not an error, since a caller often doesn't know a handle's strategy without
  inspecting the pane kind first.
- **Ad hoc, not persisted.** `--until` is supplied at `await` time, not at
  `start` time. An agent frequently doesn't know what "done" looks like until
  after the command is already running (it depends on the program's own
  output), so requiring the pattern up front at `tb start` would just move
  the problem. Nothing prevents a second `tb await` with a different pattern
  against the same still-running handle.
- **Race, not replace.** When `--until` is given, completion is "regex
  matches OR the existing idle-stability predicate fires" — whichever comes
  first, the same "both predicates race" model `watch_pane` already uses for
  `--until`/`--idle`. A pane that both matches and would have stabilized
  anyway is not made to wait for the slower signal.
- **Reports the matched line.** `RunResponse` (shared by `tb run` and `tb
  await`) gains `matched: Option<String>`, mirroring `WatchResponse.matched`:
  present only when `--until` was given and fired, omitted otherwise (`tb
  run` never sets it — it has no `--until`).

## Implementation

`capture::wait_for_stabilization` becomes a thin wrapper over a new
`wait_for_condition(pane, until: Option<&Regex>, timeout)`, which is the same
50ms-cadence sampling loop with one addition: check `until` against the
current capture's lines before checking `is_stable()`. With `until: None`
this is byte-for-byte the old loop — no behavior change for `run_command`'s
repl/tui/unknown path or `cancel_handle`'s post-interrupt settle, neither of
which passes a pattern.

`await_handle` gains an `until: Option<&Regex>` parameter, threaded through
to `wait_for_condition` only in its `Diff` (`_`) arm. The `Integration` and
`Sentinel` arms are untouched.

## Non-goals

- Persisting `--until` on the handle, or accepting it on `tb start`. Ad hoc
  at `await` time covers the motivating case and keeps the change to one
  command's flag surface.
- Wiring content-condition completion into `tb poll`. `poll` only ever
  reports a snapshot of a handle already in flight; `await` is the blocking
  call this gap actually affects. If future use wants `poll` to short-circuit
  on the same pattern, that is a separate, additive change.
- Anything about `Integration`/`Sentinel` handles — they already have an
  exact completion signal and don't need a second one.

## Testing

- Unit: `wait_for_condition` returns the matched line when `until` fires
  before stabilization; returns `None` (matched) when stabilization fires
  first with no `until`; `wait_for_stabilization`'s existing behavior is
  unchanged (regression coverage via existing unit tests, no new ones needed
  since the code path is identical for `until: None`).
- Integration (docker): a REPL pane running an in-place spinner (`\r`, the
  established `animate_oneliner` shape) plus a marker printed on its own
  line shortly after — `tb await <handle> --until <marker>` returns with
  `matched` set and `status=completed`, well inside its timeout. A second
  case: `--until` given against a shell handle (`Integration`/`Sentinel`) is
  a no-op — the handle still completes on its own exit code, `matched`
  stays absent, and a pattern that never appears does not hang or fail the
  call.

  Two designs that looked obvious were tried and dropped, both for the same
  underlying reason and worth recording so they aren't retried:

  - A pane whose background thread *prints new lines* forever (a chatty
    log), rather than redrawing one line in place. `capture-pane -S -<N>`
    captures N lines back from the current bottom, so every printed line
    shifts the whole captured window — which can trip `Stability`'s
    volatile-line tolerance into excluding most of the screen from the
    comparison and reporting stable regardless of genuinely-changing
    content. This is a real, pre-existing edge case in the tranche B
    predicate (worth a follow-up on its own), not something this change
    touches or should paper over with content chosen to dodge it.
  - A "no `--until`, must time out" negative control on such a pane, for
    the same reason: whether it times out or spuriously completes depends
    on that same edge case, not on anything this change controls, so the
    assertion would be testing the wrong thing.

  The spinner-plus-marker design above sidesteps both: a single in-place
  line is exactly what `Stability` already handles correctly (tolerated,
  excluded, rest of the screen static), so it does not exercise the
  scrolling edge case at all. What it does prove is that the regex is
  actually being checked and can fire, since `wait_for_condition` checks it
  before the idle predicate on every sample — sufficient to know `--until`
  works, without staking the test on the timing of a race against
  idle-only completion (which a spinner-only pane would win on its own in
  well under a second regardless of `--until`, tranche B's fix working as
  intended).
