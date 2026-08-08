# tb Watch and Screen Deltas (Tranche B) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Stop the caller reading a pane many times and stop each read returning the whole screen — collapse polling loops into one blocking call, and return only what changed since the caller last looked.

**Architecture:** A per-caller *view* records the last screen tb emitted for a pane. Subsequent reads return a delta against that view, chosen automatically between `none`, `append`, and `diff`. A new `tb watch` blocks inside tb until a predicate fires, using a stability comparator that ignores lines a spinner or clock keeps changing.

**Tech Stack:** Rust 2024, existing `similar` crate for diffs, existing `regex` crate for `--until`. No new dependencies.

**Spec:** `docs/superpowers/specs/2026-08-09-tb-wait-and-deltas-design.md` — converged against codex over 7 rounds. Read it first; the append-detection rules in particular are exact and were wrong twice before converging.

**Dependency on tranche A:** the combined level-0 payload for `read`/`send`/`watch` assumes A's `Render` trait and verbosity ladder. Build A first.

**Naming, deliberately:** the new command is `tb watch`, not `tb wait`. tb already has `tb await <handle>` (`main.rs:127`) which blocks on an async **handle**; `watch` blocks on a **pane**. Two letters apart with overlapping meaning is a trap. SKILL.md states the split in one line: *await a handle, watch a pane.*

---

## File Structure

| File | Responsibility |
|---|---|
| `src/cli/crates/tb-core/src/view.rs` | New. View record, load/save, staleness, sweep, name validation. |
| `src/cli/crates/tb-core/src/delta.rs` | New. The none/append/diff decision and append detection. |
| `src/cli/crates/tb-core/src/stability.rs` | New. Volatile-line classification and the tolerant comparator. |
| `src/cli/crates/tb-core/src/capture.rs` | Adopt the tolerant comparator; capture-depth constant. |
| `src/cli/crates/tb/src/commands/watch.rs` | New. The `tb watch` command. |
| `src/cli/crates/tb/src/commands/read.rs`, `send.rs` | `--as`, `--full`, delta payloads. |
| `src/cli/crates/tb/src/commands/poll.rs` | Tolerant `stabilized` comparison. |

`delta.rs` and `stability.rs` are separate because they answer different questions — "what changed" versus "has it stopped changing" — and only the second needs a sample history.

---

### Task 1: View store with name validation

**Files:**
- Create: `src/cli/crates/tb-core/src/view.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs`

**Interface:**

```rust
pub struct View { pub server_pid: u32, pub pane_id: PaneId, pub view: String, pub captured_at: f64, pub revision: u64, pub screen: String }
pub fn validate_name(name: &str) -> Result<()>;
pub fn mint_name() -> String;
pub fn load(pane: &PaneId, view: &str) -> Option<View>;
pub fn save(v: &View) -> Result<()>;
pub fn sweep() -> Result<()>;
```

Behaviours, from spec §1:
- Path is `<temp_dir>/tb-views/<server_pid>-<pane_id>-<view>.json`, using `std::env::temp_dir()` exactly as `handle.rs:24` and `report.rs:14` already do.
- `pane_id` is a `PaneId`, **never a coordinate** — see CLAUDE.md's pane identity invariant.
- **Name validation is a security boundary, not tidiness.** Accept only `^[A-Za-z0-9_-]{1,64}$`, rejected **before any filesystem access**. A name containing `/` or `..` would otherwise escape the view directory; `--as ../../etc/foo` would have tb writing outside it. `mint_name` draws from the same alphabet.
- Staleness follows `Handle::load`: a record whose `server_pid` does not match the running server is rejected **and deleted**, because `%N` ids reset on server restart and would alias to a different pane. A stale or missing view is not an error.
- Sweep drops views older than one hour, matching the report sweep interval.

- [ ] **Step 1: Write the failing tests**

- `validate_name_accepts_plain_names` and `validate_name_rejects_traversal` — covering `../escape`, `a/b`, `""`, and a 65-character name.
- `validate_name_rejects_before_touching_disk` — assert no file is created for a rejected name.
- `stale_server_pid_is_rejected_and_deleted` — write a view with a wrong `server_pid`, assert `load` returns `None` **and** the file is gone.
- `missing_view_returns_none`.
- `sweep_removes_views_older_than_one_hour` — use the `filetime` dev-dependency already in `tb-core`.
- `mint_name_passes_validation`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core --lib view`
Expected: FAIL — module not found.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core --lib view`
Expected: PASS, 6 tests.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/view.rs src/cli/crates/tb-core/src/lib.rs
git commit -m "feat(tb-core): add view store with validated names and staleness"
```

---

### Task 2: Delta selection

**Files:**
- Create: `src/cli/crates/tb-core/src/delta.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs`

**Interface:**

```rust
pub enum Delta { None, Append(String), Diff(String) }
pub fn compute(old: &str, new: &str) -> Delta;
```

The selection rules are exact, from spec §3. Two earlier drafts got them wrong — one returned the whole screen as new content on every call, the other indexed out of bounds. Implement them literally:

1. **`none` is checked first**, before any other analysis. If `new == old`, return `Delta::None`. Without this precheck the append path matches at `k == 0` and returns a zero-length append, which is the same fact under a misleading label. This is also the most common outcome when polling a settled pane.
2. If `old` is empty, all of `new` is content — `Delta::Append(new)`.
3. Otherwise search `k` over the **half-open** range `0..old.len()` in **ascending** order, over *lines* not bytes. For each candidate let `overlap = old.len() - k`.
   - **Skip the candidate when `overlap > new.len()`.** The slice `new[..overlap]` does not exist and indexing it panics. This guard comes **before** the comparison, not after.
   - Otherwise compare `old[k..] == new[..overlap]`. Take the **first** match.
4. On a match, `new[overlap..]` is the new content — `Delta::Append`.
5. If every candidate is skipped or fails, `Delta::Diff` via the existing `compute_diff` (`capture.rs:11`).

Two properties to preserve deliberately: the bound is exclusive so `k == old.len()` (two empty slices, vacuously equal, whole screen declared new) is **unreachable**, and ascending order means the first match is the least scroll, retaining the most overlap.

- [ ] **Step 1: Write the failing tests**

- `identical_screens_are_none` — and explicitly **not** a zero-length append.
- `pure_append_detected` (`k == 0`).
- `scroll_by_one_line_detected`.
- `scroll_by_many_lines_detected`.
- `empty_baseline_returns_all_content_as_append`.
- `no_common_region_falls_back_to_diff`.
- `new_shorter_than_every_overlap_falls_back_to_diff_without_panic`.
- `full_replacement_never_reports_append_of_whole_screen` — the regression guard for the original bug.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core --lib delta`
Expected: FAIL — module not found.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core --lib delta`
Expected: PASS, 8 tests.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/delta.rs src/cli/crates/tb-core/src/lib.rs
git commit -m "feat(tb-core): add none/append/diff delta selection"
```

---

### Task 3: Volatile-line tolerance

**Files:**
- Create: `src/cli/crates/tb-core/src/stability.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs`

**Interface:**

```rust
pub struct Stability { /* rolling sample history */ }
impl Stability {
    pub fn new() -> Self;
    pub fn push(&mut self, screen: &str);
    pub fn is_stable(&self) -> bool;
}
```

Behaviours, from spec §5:
- Track, per line index, how often that line changed across recent samples.
- A line that changed in **at least 3 of the last 5 samples** is volatile and excluded from the stability comparison.
- 3 and 5 are implementation constants, not flags. Tuning them is a code change with a test.
- **This affects only the predicate.** Volatile lines are never withheld from the caller; the delta still contains everything that changed. Hiding content is tranche C's job and carries risks this tranche does not take.
- `is_stable` is false until at least 2 samples exist.

- [ ] **Step 1: Write the failing tests**

- `spinner_line_is_classified_volatile` — five samples where one line index changes each time and the rest are static; assert stable.
- `real_content_change_is_not_stable` — a static line changes once; assert not stable.
- `all_static_is_stable`.
- `insufficient_samples_is_not_stable`.
- `volatile_line_still_appears_in_delta` — a cross-check against `delta::compute` proving exclusion is predicate-only.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb-core --lib stability`
Expected: FAIL — module not found.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb-core --lib stability`
Expected: PASS, 5 tests.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/stability.rs src/cli/crates/tb-core/src/lib.rs
git commit -m "feat(tb-core): add volatile-line-tolerant stability predicate"
```

---

### Task 4: Adopt the tolerant comparator in all three exact-equality sites

**Files:**
- Modify: `src/cli/crates/tb-core/src/capture.rs:172-193` (`wait_for_stabilization`)
- Modify: `src/cli/crates/tb-core/src/capture.rs:453-464` (`poll_handle` diff strategy)
- Modify: `src/cli/crates/tb/src/commands/poll.rs:16-29` (`stabilized` field)

Exact-equality screen comparison exists in **three** places, not one. Fixing only the first leaves async polling — the path a caller uses for long-running work — as broken as it is today. From spec §6:

1. `wait_for_stabilization` — used by `run_command` for `repl`/`tui`/`unknown` panes and by `cancel_handle`.
2. `poll_handle`'s diff strategy — compares `current` against `last_poll_snapshot` for exact equality. An animated pane never satisfies it, so a `CaptureStrategy::Diff` handle stays `running` forever.
3. `poll.rs`'s `stabilized` — captures twice 50 ms apart and reports `a == b`. On an animated pane this reports `false` permanently, and it is the signal a caller polls on.

This is a bug fix falling out of the tranche: `tb run` against a TUI with any animated element currently cannot succeed, only time out.

- [ ] **Step 1: Write the failing tests**

In `tests/integration/test_async.rs` and `test_run.rs`:
- `run_on_animated_tui_completes` — a pane running something that prints a changing counter; assert `tb run` returns rather than hitting `TcbError::Timeout`.
- `poll_on_animated_pane_reaches_completed` — a `Diff`-strategy handle reaches `completed`.
- `poll_reports_stabilized_true_once_content_settles`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration animated`
Expected: FAIL — timeouts.

- [ ] **Step 3: Implement**

Replace the comparator at all three sites. Keep the 50 ms cadence.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration animated poll_`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/capture.rs src/cli/crates/tb/src/commands/poll.rs
git commit -m "fix(tb): tolerate animated panes in all three stability checks"
```

---

### Task 5: Capture-depth constant

**Files:**
- Modify: `src/cli/crates/tb-core/src/capture.rs` (nine sites: lines 84, 99, 175, 186, 238, 325, 415, 509, 562)
- Modify: `src/cli/crates/tb/src/commands/poll.rs:18,21`

From spec §7. Introduce one `tb-core` constant, default **200**. A judgement call, not a measured optimum — well beyond a typical screen height while cutting the diff base substantially.

**Scope is specified so it is not left to judgement:**
- **Adopt:** all nine `capture.rs` sites and both `poll.rs` sites. These feed diffs and stabilization, which is where the depth costs tokens.
- **Leave alone:** `probe.rs`'s seven sites (108, 110, 141, 148, 169, 178, 251). Its captures are calibration comparisons whose correctness depends on seeing the same region twice, and probe output never reaches the caller — changing depth risks the mode-detection work for no saving.
- **Leave alone:** `find.rs:13`'s 100. It is a deliberately chosen search window, already smaller than the new default.

- [ ] **Step 1: Make the change**

- [ ] **Step 2: Verify probe and find were not touched**

Run: `grep -n "capture_pane(pane, 500)\|capture_pane(&pane_info.stable_id, 100)" src/cli/crates/tb-core/src/probe.rs src/cli/crates/tb/src/commands/find.rs`
Expected: probe's seven sites and find's one still present.

- [ ] **Step 3: Run the suite**

Run: `cd src/cli && cargo test`
Expected: all pass.

- [ ] **Step 4: Commit**

```bash
git add src/cli/crates/tb-core/src/capture.rs src/cli/crates/tb/src/commands/poll.rs
git commit -m "perf(tb): default capture depth to 200 for diff and stability paths"
```

---

### Task 6: `--as` and deltas on `read` and `send`

**Files:**
- Modify: `src/cli/crates/tb/src/commands/read.rs`, `send.rs`
- Modify: `src/cli/crates/tb/src/main.rs` (flags)
- Modify: `src/cli/crates/tb-core/src/output.rs` (`ReadResponse`, `SendResponse`)

From spec §2 and §4a:
- `--as <name>` selects the view slot. Omitted, tb mints a name, uses it, and returns `view=<name>`.
- `--full` returns the whole screen and resets the named view.

**What the first call returns differs by command, and this is the subtle part:**
- **`read`** returns the full screen. Content is what it is for; a first call with no baseline has no smaller honest answer.
- **`send`** returns `delta=none` with an **empty** body. It captures the pre-send screen and stores it as the baseline but does **not** print it. `send` is not a read command, and dumping a screen on every first send is exactly the cost tranche A removes. A caller wanting it passes `-v`.

**`send` capture timing:** capture immediately **before** transmitting, exactly where `SendResponse.before` is captured today. The delta is that pre-send capture against the view; the view advances to it. `send` never waits for or reports the post-send screen. This preserves the unexpected-dialog safety property of the old `before` field at `delta=none` cost when nothing changed.

Level-0 fields: `read` → `view`, `delta`, `output`. `send` → `status`, `view`, `delta`, `output`. Under `--report`, `view` and `delta` are decision scalars and stay **inline** — do not add `delta` to `BULKY_KEYS`.

- [ ] **Step 1: Write the failing tests**

- `read_without_as_returns_full_screen_and_view_name`.
- `read_with_view_returns_append_after_scroll` — assert `delta=append`.
- `read_with_view_returns_diff_after_repaint`.
- `read_full_resets_view`.
- `send_without_as_returns_none_and_no_screen` — the asymmetry with `read`.
- `two_views_advance_independently`.
- `report_keeps_view_and_delta_inline`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration view_ read_with delta`
Expected: FAIL

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration view_ read_ send_`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb/src/commands/read.rs src/cli/crates/tb/src/commands/send.rs src/cli/crates/tb/src/main.rs src/cli/crates/tb-core/src/output.rs
git commit -m "feat(tb): return screen deltas from read and send via named views"
```

---

### Task 7: `tb watch`

**Files:**
- Create: `src/cli/crates/tb/src/commands/watch.rs`
- Modify: `src/cli/crates/tb/src/main.rs`, `src/cli/crates/tb/src/commands/mod.rs`
- Modify: `src/cli/crates/tb-core/src/output.rs` (`WatchResponse`)

```
tb watch <pane> [--until <regex>] [--idle <ms>] [--timeout <secs>] [--as <view>]
```

From spec §4:
- `--until <regex>` — returns when the regex matches the captured screen; the response includes the matched line.
- `--idle <ms>` — returns when the screen has been stable that long, ignoring volatile lines via `stability.rs`.
- Both may be given; whichever fires first wins.
- Neither given: `--idle 500`.
- `--timeout` defaults to **60 seconds**. Exhausting it is an error consistent with `TcbError::Timeout`, and **leaves the view untouched** so a retry still deltas against the right baseline.

Level-0 fields: `view`, `delta`, `output`, and `matched` when `--until` fired.

- [ ] **Step 1: Write the failing tests**

In a new `tests/integration/test_watch.rs`, registered in the test crate's `main.rs`:
- `watch_until_returns_when_pattern_appears` — and not before.
- `watch_until_reports_matched_line`.
- `watch_idle_returns_on_animated_pane` — the case exact equality cannot handle.
- `watch_timeout_errors_and_leaves_view_untouched` — assert the view file's `revision` is unchanged after a timeout.
- `watch_defaults_to_idle_500_when_no_predicate`.
- `watch_returns_delta_not_full_screen_with_existing_view`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tb --test integration watch_`
Expected: FAIL — no `watch` subcommand.

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tb --test integration watch_`
Expected: PASS, 6 tests.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb/src/commands/watch.rs src/cli/crates/tb/src/commands/mod.rs src/cli/crates/tb/src/main.rs src/cli/crates/tb-core/src/output.rs
git commit -m "feat(tb): add tb watch to block on a pane predicate"
```

---

### Task 8: SKILL.md

**Files:**
- Modify: `plugin/skills/tmux-bridge/SKILL.md`

Four additions:

- **`tb watch` in the command table**, with the one-line split from the naming decision: *await a handle, watch a pane.* Both commands must appear so the distinction is visible at the point of choosing.
- **The `--as` threading rule.** State plainly that a caller ignoring the returned `view` name never gets deltas. The mechanism is correct under concurrency — two agents on one pane hold separate views — but adoption is a skill-instruction problem the binary cannot enforce.
- **Replace the polling guidance.** The current rule 4 says never `sleep` to wait and points at `tb run` / `tb start` / `tb await`. Add `tb watch` as the answer for a pane that is not running a shell command.
- The `send` asymmetry: it returns a delta, not a screen, and `-v` is how you get the screen.

- [ ] **Step 1: Make the edits**

- [ ] **Step 2: Verify**

Run: `grep -n "tb watch\|tb await\|--as" plugin/skills/tmux-bridge/SKILL.md`
Expected: both commands documented, the distinction stated, `--as` explained.

- [ ] **Step 3: Commit**

```bash
git add plugin/skills/tmux-bridge/SKILL.md
git commit -m "docs(skill): document tb watch, view threading, and the send delta"
```

---

## Verification Criteria

From the spec — the tranche is done when all pass:

1. `tb read` with no `--as` returns the full screen plus a `view` name; `tb send` with no `--as` returns a `view` name, `delta=none`, and no screen.
2. That `view` name passed to a second `tb read` after a scroll returns only new lines, labelled `delta=append`.
3. A pane repainting its whole screen returns `delta=diff` for the same sequence.
4. `tb read --as x --full` returns the whole screen and resets view `x`.
5. Two views on one pane, advanced alternately, each delta against their own baseline.
6. `tb watch <pane> --until "Finished"` returns once that string appears, and not before.
7. `tb watch <pane> --idle 500` on a spinner pane returns instead of timing out.
8. `tb run <tui pane>` with an animated element completes instead of hitting `TcbError::Timeout`.
9. `tb start` then `tb poll` on the same animated pane reaches `completed` with `stabilized: true`.
10. `tb read --as "../escape"` is rejected and creates no file.
11. A view whose `server_pid` no longer matches is deleted and the call succeeds with a full screen.
12. Views older than one hour are swept.

## Out of Scope

- **Decomposing the screen into named regions, or masking chrome.** That is tranche C, deferred pending evidence that non-Claude TUIs actually cost tokens.
- **Any awareness of what program occupies the pane.** `tb watch` works identically on vim, a log tail, and a shell.
- **Replacing `tb run`'s diff mechanism**, which already works.
- **Making deltas mandatory.** A caller that never passes `--as` gets today's behaviour, one full screen per call.
