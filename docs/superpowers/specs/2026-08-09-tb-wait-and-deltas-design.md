# tb — Blocking wait and cross-call screen deltas (tranche B)

Date: 2026-08-09
Status: Design / spec — approved, not implemented

## Problem

Driving a TUI through tb costs tokens in two multiplying ways: the caller reads the screen many times, and each read returns the whole screen.

**Poll amplification.** For a `tui` pane, `run_command` falls through to `wait_for_stabilization` (`capture.rs:172`), which returns only when two 500-line captures 50 ms apart are **byte-identical**. Any animated element defeats this — a spinner, an elapsed-seconds counter, a token meter. The call times out, and the caller falls back to a loop of `tb read` to watch for completion. One interaction costs N full screens.

**Duplicated content.** `tb read` returns 50 lines with no memory of what the caller was already shown (`read.rs:11`), and `tb send` returns the entire pre-send screen (`output.rs:69`). Consecutive reads of a chat-style TUI are near-identical.

`tb run` already returns a diff rather than a screen. This tranche brings `read`, `send`, and a new `watch` up to the same standard, and fixes the stabilization predicate that makes the TUI path unusable today.

## Decisions taken

- Delta state is keyed by a **caller-supplied view name** (`--as`). When the caller does not supply one, tb **mints a name, uses it, and returns it** so the caller can thread it into subsequent calls.
- The stability predicate **tolerates volatile lines**. It does not need tranche C's full region decomposition.

## Scope of changes

### 1. View store

A view is the last screen tb emitted to a particular caller for a particular pane.

**Location:** `<temp_dir>/tb-views/<server_pid>-<pane_id>-<view>.json`, using `std::env::temp_dir()` exactly as the handle store (`handle.rs:24`) and the report store (`report.rs:14`) already do.

**Contents:** `server_pid`, `pane_id` (a `PaneId`, never a coordinate — see CLAUDE.md's pane identity invariant), `view` name, `captured_at`, `revision` (monotonic per view), and the ANSI-stripped screen text.

**View names are path components and must be validated.** A name is accepted only if it matches `^[A-Za-z0-9_-]{1,64}$`. Anything else is rejected with an error before any filesystem access. Without this, a name containing `/` or `..` escapes the view directory — `--as ../../etc/foo` would have tb writing outside `<temp_dir>/tb-views/`. Minted names (§2) are drawn from the same alphabet.

**Staleness:** the same rule `Handle::load` applies — a record whose `server_pid` does not match the running tmux server is rejected and deleted, because `%N` ids reset on server restart and would otherwise alias to a different pane. A stale or missing view is not an error; it degrades to returning the full screen and starting a new view.

**Sweeping:** views older than one hour are swept, matching the existing report sweep interval.

### 2. View naming

New flag `--as <name>`, accepted by `read`, `send`, and `watch`.

- **Supplied:** tb reads the view of that name, returns the delta since it, and updates it.
- **Omitted:** tb mints a name, uses it, and includes `view=<name>` in the response. The caller threads that value into later calls to get deltas.

What the first call *returns* differs by command, because their purposes differ:

- **`read` and `watch`** return the full screen. Content is what they are for; a first call with nothing to compare against has no smaller honest answer.
- **`send`** returns `delta=none` and an empty `output`. It captures the pre-send screen and stores it as the new view's baseline, but does **not** print it. `send` is not a read command, and dumping a screen on every first send is precisely the cost tranche A removes. A caller that wants that screen passes `-v`.

This keeps tranche A's rule intact — level-0 `send` never carries a pane screen — while still establishing a baseline the next `read` or `watch` can delta against.

The trade-off is explicit and must be documented in SKILL.md: **a caller that ignores the returned `view` name never gets deltas.** The mechanism is correct under concurrency — two agents driving the same pane hold separate views and neither steals the other's baseline — but adoption is a skill-instruction problem, not something the binary can enforce.

`--full` returns the whole screen and resets the named view to it.

### 3. Delta shape

tb chooses between three representations automatically and labels which it used.

**none** — checked **first**, before any append or diff analysis. If `new == old`, the answer is `delta=none` with an empty `output`. Without this precheck the append path would match at `k == 0` and return a zero-length append, which is the same information under a misleading label. This is also the most common outcome when polling a settled pane, so it is the cheapest path as well as the correct one.

**append** — when the new screen is a scroll of the old one, return only the lines that are new.

Detection, stated exactly:

- If `old` is empty, there is no baseline to scroll. Everything in `new` is new content, `delta=append`.
- Otherwise search `k` over the **half-open** range `0..old.len()`, ascending. For each candidate let `overlap = old.len() - k`.
  - **Skip the candidate if `overlap > new.len()`.** The slice `new[..overlap]` does not exist and indexing it would panic. This guard comes before the comparison, not after.
  - Otherwise compare `old[k..] == new[..overlap]`. Take the **first** `k` that matches.
- On a match, `k` is how far the screen scrolled and `new[overlap..]` is the new content.
- If every candidate is skipped or fails to match, fall through to `diff`.

Two properties this pins down:

- **The bound is exclusive on purpose.** `k == old.len()` would compare two empty slices, succeed vacuously, and declare the whole screen new. Excluding it from the range is what prevents that, so the vacuous case is never reachable rather than merely disfavoured.
- **Ascending order is required, not an optimisation.** The first match is the least scroll, which retains the most overlap and claims the least content as new.

`k == 0` means no scroll — pure append below unchanged content. A `new` shorter than every candidate overlap leaves no viable `k`, and the result is `diff`.

On a ~50-line screen this is trivially cheap. It is the common case for chat TUIs and log tails, and by far the cheapest representation.

**diff** — otherwise, a unified diff via the existing `compute_diff` (`capture.rs:11`), which already backs `tb run`.

The response carries `delta=none`, `delta=append`, or `delta=diff` so the caller knows how to read it, plus the `view` name.

A full redraw (a TUI repainting every cell) legitimately produces a diff the size of the screen. That is no worse than today's behaviour, which always returns the full screen.

### 4. `tb watch`

```
tb watch <pane> [--until <regex>] [--idle <ms>] [--timeout <secs>] [--as <view>]
```

Blocks inside tb and returns once a predicate fires, so one tool call replaces a polling loop.

**`watch`, not `wait`.** tb already has `tb await <handle>` (`main.rs:127`), which blocks on an async *handle* until a command completes. This new command blocks on a *pane* until its screen satisfies a predicate. Different object, different stop condition. Naming it `wait` would put `tb wait` and `tb await` two letters apart with overlapping meanings, which an agent will get wrong. SKILL.md must state the split in one line: **`await` a handle, `watch` a pane.**

- `--until <regex>` — returns when the regex matches the captured screen. The response includes the matched line.
- `--idle <ms>` — returns when the screen has been stable for that long, ignoring volatile lines (§5).
- Both may be given; whichever fires first wins.
- Neither given: defaults to `--idle 500`.
- `--timeout` defaults to 60 seconds. Exhausting it is an error, consistent with the existing `TcbError::Timeout`, and leaves the view untouched so a retry still deltas against the right baseline.

The return payload is the delta since the view, using the same machinery as `read`.

### 4a. Combined payload shape with tranche A

Tranche A defines level-0 `read` as content only and level-0 `send` as `status` only. This tranche adds two fields that must survive at level 0, because a caller that cannot see them cannot thread the view or interpret the payload:

| Command | Level-0 fields after both tranches |
|---|---|
| `read` | `view`, `delta`, `output` |
| `send` | `status`, `view`, `delta`, `output` |
| `watch` | `view`, `delta`, `matched` when `--until` fired, `output` |

`delta` names the representation (`append`, `diff`, or `none` when nothing changed). `output` carries the delta content, reusing the field name `ReadResponse` already uses (`output.rs:34`). When `delta` is `none`, `output` is empty — the cheapest possible answer, and the common one.

In `text` format the scalars are `key=value` header lines followed by `output`, matching tranche A's shape. In `json` they are top-level fields. Under `--report`, `view`, `delta`, and `matched` are decision scalars and stay **inline**; only `output` spills, so `delta` must not be added to `BULKY_KEYS`.

**`send` capture timing.** `send` captures the pane immediately **before** transmitting the text, exactly where `SendResponse.before` is captured today. The delta is that pre-send capture against the caller's view, and the view advances to the pre-send capture. `send` never waits for or reports the post-send screen; a caller that wants the effect of what it sent follows with `watch` or `read`.

This preserves the safety property `before` was added for (`commit 2e15a5e` — notice an unexpected dialog before driving further) at a fraction of the cost: an unchanged pane costs `delta=none` and an empty body instead of a full screen.

### 5. Volatile-line tolerance

While waiting, tb samples the screen on the existing 50 ms cadence and tracks, per line index, how often that line changed across the most recent samples. A line that changed in **at least 3 of the last 5 samples** is classed volatile and excluded from the stability comparison.

Both numbers are implementation constants, not user-facing options — if they need tuning, that is a code change with a test, not a flag.

This affects **only the predicate**. Volatile lines are never withheld from the caller; the delta returned still contains everything that changed. The distinction matters: hiding content would be tranche C's job and carries risks this tranche does not take on.

### 6. Fix `wait_for_stabilization`

Exact-equality screen comparison appears in **three** places, not one. All three must adopt the volatility-tolerant comparator from §5, or an animated pane still fails on whichever path is missed.

1. **`wait_for_stabilization`** (`capture.rs:172`) — used by `run_command` for `repl`/`tui`/`unknown` panes and by `cancel_handle`.
2. **`poll_handle`'s diff strategy** (`capture.rs:455`) — compares `current` against `last_poll_snapshot` for exact equality to decide completion. An animated pane never satisfies it, so a `CaptureStrategy::Diff` handle stays `running` forever.
3. **`poll.rs`'s `stabilized` field** (`poll.rs:16-29`) — captures the pane twice 50 ms apart and reports `a == b`. On any animated pane this reports `stabilized: false` permanently, which is the signal a caller polls on.

Fixing only the first would leave async polling — the path a caller uses for long-running work — just as broken as it is today.

This is a bug fix that falls out of the tranche: `tb run` against a TUI with an animated element currently cannot succeed, it can only time out.

Callers whose behaviour changes, all improvements: `run_command` starts returning for animated TUIs; `cancel_handle`'s two-second post-interrupt settle stops being defeated by a spinner; `tb poll` starts reporting completion and a truthful `stabilized`.

### 7. Capture depth

`capture_pane(pane, 500)` is hardcoded at nine sites in `capture.rs` (lines 84, 99, 175, 186, 238, 325, 415, 509, 562) and at further sites outside it: `commands/poll.rs:18` and `:21`, and seven in `probe.rs` (108, 110, 141, 148, 169, 178, 251). `commands/find.rs:13` uses 100.

For an alternate-screen TUI there is no scrollback to capture, so the depth is inert; for a shell pane it makes every diff base 500 lines deep.

Introduce a single `tb-core` constant for the default depth and set it to **200**. This is a judgement call, not a measured optimum: it stays well beyond a typical screen height while cutting the diff base substantially.

**Scope of the constant**, so this is not left to the implementer:

- **Adopt it:** all nine `capture.rs` sites and both `poll.rs` sites. These feed diffs and stabilization, which is what the depth costs tokens on.
- **Leave alone:** `probe.rs`. Its captures are calibration comparisons whose correctness depends on seeing the same region twice, and changing depth there risks the mode-detection work for no token saving — probe output is not returned to the caller.
- **Leave alone:** `find.rs`'s 100. It is a search window, already smaller than the new default, and deliberately chosen.

## Testing

- **Append detection** — unit tests for: pure append (`k == 0`), scroll by one line, scroll by many, no common region (falls back to `diff`), an empty baseline (all of `new` is content), and a `new` shorter than every candidate overlap (falls back to `diff`, no panic). Assert explicitly that a full replacement never reports `append` with the whole screen as new content.
- **Identical-screen precheck** — `new == old` reports `delta=none` with empty `output`, and never `append` with a zero-length body.
- **First-call behaviour by command** — `read` and `watch` with no `--as` return the full screen; `send` with no `--as` returns `delta=none` with empty `output` and still establishes the view.
- **Volatile-line classification** — unit test with a synthetic sample series where one line index changes every sample and others are static; assert the changing line is excluded and the screen is judged stable.
- **View staleness** — a view whose `server_pid` does not match is rejected and deleted, and the call returns a full screen rather than erroring.
- **View isolation** — two views on the same pane advance independently.
- **Minted name round-trip** — a call without `--as` returns a `view` name; passing that name to the next call returns a delta.
- **View name validation** — `--as ../escape`, `--as a/b`, `--as ""`, and a 65-character name are all rejected before any filesystem access; no file is created outside `<temp_dir>/tb-views/`.
- **Async polling on an animated pane** — a `CaptureStrategy::Diff` handle against a pane with a spinner reaches `completed`, and `tb poll` reports `stabilized: true` once the non-volatile content settles.
- **Integration (docker)** — `tb watch --until` against a pane that prints a known string after a delay; `tb watch --idle` against a pane running an animated spinner, asserting it returns rather than timing out.

## Verification criteria

1. `tb read <pane>` with no `--as` returns the full screen plus a `view` name; `tb send <pane> "x"` with no `--as` returns a `view` name, `delta=none`, and no screen.
2. Passing that `view` name to a second `tb read` after the pane scrolls returns only the new lines, labelled `delta=append`.
3. A pane that repaints its whole screen returns `delta=diff` for the same sequence.
4. `tb read --as x --full` returns the whole screen and resets view `x`.
5. Two views on one pane, advanced alternately, each return correct deltas relative to their own baseline.
6. `tb watch <pane> --until "Finished"` returns once that string appears, and not before.
7. `tb watch <pane> --idle 500` against a pane running a spinner returns within a few seconds instead of timing out.
8. `tb run <tui pane> "<cmd>"` against a pane with an animated element now completes instead of hitting `TcbError::Timeout`.
8a. `tb start` then `tb poll` against the same animated pane reaches `completed` with `stabilized: true`, rather than polling `running` forever.
8b. `tb read --as "../escape"` is rejected with an error and creates no file.
9. A view file whose `server_pid` no longer matches the running server is deleted, and the call succeeds with a full screen.
10. View files older than one hour are swept.

## Non-goals

- Decomposing the screen into named regions, or masking chrome. That is tranche C, deferred.
- Any awareness of what program occupies the pane. `tb watch` works the same on vim, a log tail, and a shell.
- Replacing `tb run`'s diff mechanism, which already works.
- Making deltas mandatory. A caller that never passes `--as` gets today's behaviour, one full screen per call.
