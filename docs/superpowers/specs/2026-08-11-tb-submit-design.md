# tb — `submit` verification and the `send`/Enter race (tranche F)

Date: 2026-08-11
Status: Implemented

## The bug — verified live

`tb send` transmits literal text, then immediately sends Enter as two back-to-back tmux calls with no gap:

```rust
tmux::send_keys(&pane_id, text, true)?;   // literal text
tmux::send_enter(&pane_id)?;              // bare \r, immediately
```

Against the OpenAI Codex CLI (a ratatui/crossterm TUI), the text arrived and sat unsubmitted in the input box while `tb send` reported `status=sent`. A bare Enter sent three seconds later submitted it immediately. The likely cause is paste/burst detection: a large chunk arriving in one read is treated as a paste, and an Enter inside a paste is a newline, not a submit. The Gemini/antigravity CLI accepted the identical send fine, so this is TUI-dependent, not universal — but nothing about `tb send`'s own contract lets a caller tell which situation it is in.

**The failure shape is the worst kind: it looks successful.** A caller sends, gets `status=sent`, then polls a screen that never changes, with no signal telling it the send needs a retry — or, worse, a different remediation entirely.

## Design

One implementation of the check, in `tb-core::submit::submit_pane`. `tb submit` (the CLI command) and `tb send`'s composed Enter step both call it; neither reimplements the judgement.

```
tb submit <pane> [--timeout <secs>] [--as <view>]
    → transmit Enter, settle, capture, compare against the view baseline, report

tb send <pane> "text"
    → transmit text, capture post-send into the view, then call submit

tb send <pane> "text" --no-enter
    → transmit text, capture post-send into the view, stop
```

From a caller's perspective the default is unchanged: `tb send "text"` still submits. It now also knows whether that actually worked.

### What `send` changes

Before this tranche, `send` captured the pane **before** transmitting, computed the delta against the view from that pre-send capture, and advanced the view to it. That delta-against-pre-send behavior is unchanged — it preserves the original safety property (spot an unexpected dialog before driving further, `commit 2e15a5e`).

**New:** after transmitting the text, `send` captures again and advances the view to *that* post-send screen — the screen with the text sitting in the input box. That is the baseline `submit` needs.

**New:** the view record gains `pending_text: Option<String>` (`view.rs`). `send` sets it to `Some(text)` on that post-send `advance` call, so `submit` can check the specific position without the caller repeating the text. `read`/`watch` always pass `None` — they never have pending text.

**New:** after a ~100ms gap (see below), `send` calls `submit_pane` with the same view name, exactly as `tb submit` would. `submit_pane` transmits Enter, settles, judges, and re-advances the view itself with the settled screen and `pending_text` cleared to `None` — the pending text has now been judged one way or the other, so a later bare `tb submit` on the same view correctly reports `unclear` (nothing pending) rather than re-judging stale state. `send --no-enter` skips this entirely: nothing was transmitted, so there is nothing yet to verify.

### The delay: two invocations, not one

Before picking a number, tmux's own capability was checked (`man tmux`, not by driving a pane — reading documentation isn't covered by the pane-safety rule):

> The `-l` flag disables key name lookup and processes the keys as literal UTF-8 characters... if the string is not recognised as a key, it is sent as a series of characters... All arguments are sent sequentially from first to last.

This means tmux **can** transmit literal text and a real Enter keypress in a single `send-keys` invocation two ways:

1. `send-keys "some prose" Enter` (no `-l`): each argument is evaluated independently, so an unrecognised multi-word string is sent literally and a separate `Enter` argument is looked up as the key. But `-l` is not per-argument — it is a whole-command flag — so this only works when the literal argument is guaranteed never to coincide with a tmux key name (`Up`, `Tab`, `;`, …), which arbitrary caller-supplied text cannot guarantee. This is exactly why `send.rs` already used `-l` unconditionally before this tranche.
2. `send-keys -l "text\r"` (one `-l` argument with a literal trailing `\r`): mechanically valid — Enter's own byte is `\r`, and `-l` sends bytes verbatim — and genuinely a single invocation.

Option 2 was **rejected**. It reconstructs, exactly, the failure shape the bug report itself names: "a large chunk arriving in one read is treated as a paste, and an Enter inside a paste is a newline, not a submit." Embedding the Enter byte inside the same literal argument as the text guarantees tmux writes them in one `write()`, which a receiving app is at least as likely — arguably more likely — to read as a single burst with an embedded newline than the current two-call form is (where two separate writes *might* still land in the same read on a fast scheduler, which is the existing bug, but are not guaranteed to). A single deliberate invocation makes the burst-coalescing outcome the *only* outcome, not a race.

**Chosen fix:** keep two separate `send-keys` invocations (text, then Enter), but insert a real 100ms gap between them (`ENTER_DELAY_MS` in `send.rs`). This directly targets the mechanism the live bug report demonstrates: a bare Enter sent 3 seconds after the text submitted correctly; the immediate one did not. 100ms is comfortably above any realistic keystroke-burst detection window (a human's fastest deliberate double-tap is >30ms; paste-heuristics in terminal UIs typically key off similar or smaller windows) while being imperceptible to a caller already paying the cost of a `tb send` round trip.

### `submit_pane`: settle, then judge

```
pub fn submit_pane(pane: &PaneId, view_name: &str, timeout: Duration) -> Result<SubmitOutcome>
```

1. Load the view (`view::load`); `baseline` = its `screen` (or `""`), `pending_text` = its `pending_text` (or `None`).
2. Transmit Enter (`tmux::send_enter`).
3. **Settle**, reusing the existing `Stability`/idle mechanism (`capture::watch_pane`'s own idle branch, `stability.rs`) rather than a fixed sleep: sample every 50ms, and once the screen has been stable — ignoring lines classified volatile — for `SETTLE_IDLE_MS` (500ms, matching `tb watch`'s own `--idle` default), stop and capture. This is what catches a slowly-repainting TUI that shows no change immediately after Enter: capturing instantly would race the repaint.
4. **Judge** (`judge`, a pure function, unit-tested without tmux) — see below.
5. Persist the settled screen as the new view baseline, `pending_text` cleared to `None`, via `view::advance`. On error (timeout, dead pane) the view is left untouched, matching `tb watch`'s own timeout contract, so a retry still judges against the right baseline.

Does not auto-retry. Re-sending Enter to a TUI that did submit could fire a second, empty prompt — reporting honestly and leaving the decision to the caller is the whole point of the tri-state.

### The tri-state, and why a naive whole-screen check fails

Two failure modes, both real, verified by construction (unit tests in `submit.rs`):

- **A spinner ticking between captures is a change.** `baseline != new` by plain equality whenever *anything* animates, including something unrelated to the pending text — so plain equality would report `Submitted` on a pane that changed for entirely unrelated reasons, and would report `NotSubmitted`/miss a real submit if the animation happened to coincide with settling. Tolerance from `stability.rs`'s volatile-line classification (the same mechanism `tb watch --idle` already relies on) is threaded through: `submit_pane` seeds its `Stability` window with the baseline before sampling through the settle loop, then passes the resulting `volatile_lines()` into `judge`.
- **A slowly-repainting TUI shows no change immediately after Enter.** Handled by settling (step 3 above) rather than capturing on the tick right after Enter.

**A third failure mode was found empirically, not anticipated in the original design sketch**, while building the docker integration tests: a plain shell pane that has not yet filled its terminal viewport returns a fixed-height, blank-padded `capture-pane` buffer. Pressing Enter on a *successful* submit does not move the just-committed line at all — bash's output and the next prompt fill the already-blank lines **below** it. A check that only asks "is the pending text still at the same line index" reads every ordinary, successful shell submit as a failure, because the committed line's own index never changes.

`judge`'s actual rule, in order:

1. Locate the line in `baseline` containing `pending_text`. Not found → `Unclear` (see below).
2. If that same line index in `new` no longer contains `pending_text` → **`Submitted`**. The text was edited, cleared, or scrolled away — direct evidence.
3. If it's still there, but some line **after** it changed (ignoring `volatile_lines`) → **`Submitted`**. This is the shell case above: forward progress happened even though the committed line's own position didn't move.
4. Neither → **`NotSubmitted`**. Nothing happened anywhere at or after the pending line, once animation is discounted — the genuinely-stuck case.

This positional/directional check, not a whole-screen diff, is what makes an unrelated animated line — wherever it sits relative to the pending line — never count as evidence on its own, while still catching a real submit that a raw "did the exact line change" check misses.

### The tri-state itself

`SubmitStatus`: `Submitted` | `NotSubmitted` | `Unclear`. Never collapsed to a bool — "cannot tell" is a distinct, honest outcome from both. `Unclear` fires when:

- there is no `pending_text` at all (`None` or empty) — nothing was checked, so reporting `NotSubmitted` would falsely imply a check was performed and failed; or
- `baseline` never contained `pending_text` on any line — no position exists to check.

**Decision: nothing-pending reports `Unclear`, not `NotSubmitted`.** A bare `tb submit` with no prior `send` under that view name has genuinely nothing to verify. `NotSubmitted` is a claim about a specific check having run and found the text still in place; `Unclear`'s own definition already names "no pending_text to look for" as one of its two causes, so this is the tri-state's own rule applied literally, not a judgment call invented for this case.

## Level-0 payloads

Following `output.rs`'s `Render` conventions:

- `SubmitResponse`: level 0 = `status` (the tri-state string), `view`, `delta`, plus the `output` delta body — the same shape `WatchResponse` uses for `view`/`delta`/`output`, with `status` standing in for `matched`. Level 3 adds the usual six `PaneInfo` columns.
- `SendResponse` gains `submit_status: Option<String>` — omitted (not null) when `--no-enter` skipped verification, present with the tri-state string otherwise. Every other `SendResponse` field is unchanged: `status` still just means "the transmit call succeeded," exactly as before this tranche.

## Guarding

`tb submit` is guarded on agent panes exactly like `send`/`read`/`run`/`start`/`watch` (`session::guard_agent_pane`) — it drives a pane by sending Enter, which is precisely what the guard exists to route through `SendMessage` instead.

## Testing

- **Unit (`tb-core`, no tmux):** `judge`'s four branches — no pending text, empty pending text, pending text not found in baseline, still-at-position-and-nothing-after-changed, still-at-position-but-something-after-changed, gone-from-position — plus explicit volatile-line tolerance both before and after the pending line, and a paired "animation never changes the verdict, only real content does" test.
- **Docker integration:** a typed-but-unsubmitted real shell command reports `submitted` and actually runs; nothing pending reports `unclear`; `send` end to end still submits and now carries `submit_status`; `send --no-enter` leaves text unsubmitted (no `submit_status`) and a following `submit` submits it; the view baseline after `send` is provably the post-send screen (a following `read` on the same view sees `delta=none`, which the old pre-send baseline could not have produced); `submit` refuses on an agent pane without `--force`.
- **Not covered in docker:** a genuine `NotSubmitted` verdict against a real pane. A plain shell has no paste-detection bug to reproduce against — Enter always submits in bash — so there is no way to construct a real "Enter fired, text still sitting there" pane without a bespoke fake-TUI fixture, which was judged not worth the engineering risk for this tranche. The property itself (an animated but genuinely-stuck screen reports `NotSubmitted`) is covered deterministically by the unit tests instead.

## Mutation check

`judge` was manually mutated to unconditionally return `Submitted`, `cargo test -p tb-core submit::` run, and 6 of 8 tests failed (the 2 that already expected `Submitted` passed vacuously) — including both the `NotSubmitted` cases and both `Unclear` cases. Reverted.

## Non-goals

- Auto-retrying a failed submit. Re-sending Enter to a TUI that actually did submit risks a second, empty prompt.
- Detecting *why* a submit failed (paste heuristic, slow repaint, genuinely wrong pane) — `submit` reports the outcome, not the mechanism.
- A fourth capture depth or sampling cadence knob. `SETTLE_IDLE_MS`/`SAMPLE_MS` are implementation constants matching `tb watch`'s existing defaults, not new user-facing flags — consistent with tranche B's own "tuning is a code change with a test, not a flag" rule for `Stability`'s window/threshold.
