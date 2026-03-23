# tcb Diff-Based Output Refactor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Refactor tcb to return before/after diffs instead of extracted output, removing shell integration, markers, and pipe-pane capture.

**Architecture:** `run_command()` becomes capture-send-stabilize-capture-diff. Async commands store the before-snapshot in the handle. All output extraction, marker, and shell integration code is deleted. The `similar` crate generates unified diffs.

**Tech Stack:** Rust, `similar` crate for diffs

**Spec:** `docs/superpowers/specs/2026-03-23-tcb-diff-based-output-design.md`

**Notes:**
- Tasks 2 and 3 change tightly coupled code (Handle + capture.rs) together to keep the build green.
- Existing handle JSON files on disk from prior runs will become incompatible after the Handle struct change. `poll`/`await`/`cancel` on old handles will error. This is acceptable.
- `wait_for_stabilization` uses a simpler threshold than the old `wait_for_completion` (two consecutive identical captures at 50ms interval, vs 200ms + pane_current_command check). This is intentional — the test suite proved content stabilization alone works across all environments. For commands that produce no visible output (e.g. `sleep 5`), the caller should use `tcb start` + `tcb await` which stabilizes when content stops changing AND the timeout hasn't been reached.

---

## File Structure

```
Modified:
  src/cli/crates/tcb-core/src/capture.rs     # Rewrite — diff-based run/start/poll/await/cancel
  src/cli/crates/tcb-core/src/handle.rs      # Simplify Handle — remove marker/pipe fields, add before_snapshot
  src/cli/crates/tcb-core/src/output.rs      # Update response structs
  src/cli/crates/tcb-core/src/pane.rs        # Remove mode field from PaneInfo
  src/cli/crates/tcb-core/src/lib.rs         # Remove CaptureMode re-export
  src/cli/crates/tcb-core/Cargo.toml         # Add `similar` dependency
  src/cli/crates/tcb/src/commands/run.rs     # New response fields
  src/cli/crates/tcb/src/commands/start.rs   # Remove mode
  src/cli/crates/tcb/src/commands/poll.rs    # New response fields (stabilized, diff, pane_current_command)
  src/cli/crates/tcb/src/commands/await_cmd.rs  # diff instead of output
  src/cli/crates/tcb/src/commands/cancel.rs  # diff instead of output
  src/cli/crates/tcb/src/commands/mark.rs    # Remove init dependency and shell_init field
  src/cli/crates/tcb/src/commands/mod.rs     # Remove shell_init and init modules
  src/cli/crates/tcb/src/main.rs             # Remove shell-init, init, uninit subcommands

Deleted:
  src/cli/crates/tcb/src/commands/shell_init.rs
  src/cli/crates/tcb/src/commands/init.rs
  src/cli/crates/tcb/tests/integration/test_shell_init.rs

Kept unchanged:
  src/cli/crates/tcb/src/commands/send.rs
  src/cli/crates/tcb/src/commands/read.rs
  src/cli/crates/tcb-core/src/tmux.rs
  src/cli/crates/tcb-core/src/heuristic/
  src/cli/crates/tcb-core/src/vault.rs
```

---

### Task 1: Add `similar` crate and write diff function

**Files:**
- Modify: `src/cli/crates/tcb-core/Cargo.toml`
- Modify: `src/cli/crates/tcb-core/src/capture.rs`

- [ ] **Step 1: Add `similar` to Cargo.toml**

Add under `[dependencies]`:
```toml
similar = "2"
```

- [ ] **Step 2: Write `compute_diff` function and test**

Add to `capture.rs`:

```rust
use similar::TextDiff;

/// Compute a unified diff between before and after pane content.
pub fn compute_diff(before: &str, after: &str) -> String {
    let diff = TextDiff::from_lines(before, after);
    let mut result = String::new();
    for hunk in diff.unified_diff().context_radius(3).iter_hunks() {
        result.push_str(&hunk.to_string());
    }
    result
}
```

Add tests:
```rust
#[test]
fn test_compute_diff_simple() {
    let before = "prompt$\n";
    let after = "prompt$ echo hello\nhello\nprompt$\n";
    let diff = compute_diff(before, after);
    assert!(diff.contains("+prompt$ echo hello"));
    assert!(diff.contains("+hello"));
}

#[test]
fn test_compute_diff_no_change() {
    let diff = compute_diff("same\n", "same\n");
    assert!(diff.is_empty());
}
```

- [ ] **Step 3: Verify tests pass**

Run: `cargo test --manifest-path src/cli/Cargo.toml -p tcb-core compute_diff`

- [ ] **Step 4: Commit**

```
git add src/cli/crates/tcb-core/Cargo.toml src/cli/crates/tcb-core/src/capture.rs
git commit -m "feat: add compute_diff using similar crate"
```

---

### Task 2: Rewrite capture.rs and Handle struct

These change together because Handle fields are referenced throughout capture.rs.

**Files:**
- Modify: `src/cli/crates/tcb-core/src/capture.rs`
- Modify: `src/cli/crates/tcb-core/src/handle.rs`

- [ ] **Step 1: Replace Handle struct**

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Handle {
    pub id: String,
    pub pane_id: String,
    pub pane_name: Option<String>,
    pub command: String,
    /// "running", "completed", "cancelled", "pane_dead"
    pub status: String,
    /// Epoch seconds as f64 string
    pub started_at: String,
    /// Pane content captured before command was sent
    pub before_snapshot: String,
    // --- Result fields (populated on completion) ---
    pub diff: Option<String>,
    pub elapsed: Option<String>,
}
```

Remove `cleanup_files()` method. Keep `save()`, `load()`, `delete()`, `list()`, `compute_elapsed()`.

- [ ] **Step 2: Replace RunResult and run_command**

Delete `CaptureMode`, `RunResult` (old), `detect_mode()`, `TCB_MODE_OPTION`. Replace with:

```rust
pub struct RunResult {
    pub command: String,
    pub before: String,
    pub after: String,
    pub diff: String,
    pub pane_current_command: String,
}

pub fn run_command(pane_id: &str, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let before = strip_ansi(&tmux::capture_pane(pane_id, 500)?);

    tmux::send_keys(pane_id, cmd, true)?;
    tmux::send_enter(pane_id)?;

    let after = wait_for_stabilization(pane_id, timeout)?;
    let diff = compute_diff(&before, &after);
    let pane_cmd = get_pane_command(pane_id)?;

    Ok(RunResult {
        command: cmd.to_string(),
        before,
        after,
        diff,
        pane_current_command: pane_cmd,
    })
}
```

- [ ] **Step 3: Replace wait_for_completion with wait_for_stabilization**

```rust
/// Wait for pane content to stabilize after sending a command.
/// Returns the stabilized pane content (already ANSI-stripped).
/// Stabilized = two consecutive captures 50ms apart are identical.
fn wait_for_stabilization(pane_id: &str, timeout: Duration) -> Result<String> {
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(50));
    let mut last = strip_ansi(&tmux::capture_pane(pane_id, 500)?);

    loop {
        if start.elapsed() > timeout {
            return Err(TcbError::Timeout(timeout.as_secs()));
        }
        if !tmux::pane_exists(pane_id)? {
            return Err(TcbError::CaptureError("pane died during command".into()));
        }

        std::thread::sleep(Duration::from_millis(50));
        let current = strip_ansi(&tmux::capture_pane(pane_id, 500)?);

        if current == last {
            return Ok(current);
        }
        last = current;
    }
}
```

- [ ] **Step 4: Rewrite start_command**

```rust
pub fn start_command(pane_id: &str, pane_name: Option<&str>, cmd: &str) -> Result<Handle> {
    let before = strip_ansi(&tmux::capture_pane(pane_id, 500)?);

    tmux::send_keys(pane_id, cmd, true)?;
    tmux::send_enter(pane_id)?;

    let id = generate_seq_id();
    let handle = Handle {
        id,
        pane_id: pane_id.to_string(),
        pane_name: pane_name.map(|s| s.to_string()),
        command: cmd.to_string(),
        status: "running".to_string(),
        started_at: timestamp_now(),
        before_snapshot: before,
        diff: None,
        elapsed: None,
    };
    handle.save()?;
    Ok(handle)
}
```

- [ ] **Step 5: Rewrite poll_handle**

```rust
pub fn poll_handle(handle: &mut Handle) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

    if !tmux::pane_exists(&handle.pane_id)? {
        handle.status = "pane_dead".to_string();
        handle.diff = Some(compute_diff(&handle.before_snapshot, ""));
        handle.elapsed = Some(handle.compute_elapsed());
        handle.save()?;
        return Ok(());
    }

    let current = strip_ansi(&tmux::capture_pane(&handle.pane_id, 500)?);
    handle.diff = Some(compute_diff(&handle.before_snapshot, &current));
    handle.save()?;
    Ok(())
}
```

- [ ] **Step 6: Rewrite await_handle**

```rust
pub fn await_handle(handle: &mut Handle, timeout: Duration) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

    let after = wait_for_stabilization(&handle.pane_id, timeout)?;
    let diff = compute_diff(&handle.before_snapshot, &after);

    handle.status = "completed".to_string();
    handle.diff = Some(diff);
    handle.elapsed = Some(handle.compute_elapsed());
    handle.save()?;
    Ok(())
}
```

- [ ] **Step 7: Rewrite cancel_handle**

```rust
pub fn cancel_handle(handle: &mut Handle) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

    tmux::send_signal(&handle.pane_id, "C-c")?;

    // Short stabilization: let the interrupt land and the shell redraw
    match wait_for_stabilization(&handle.pane_id, Duration::from_secs(2)) {
        Ok(after) => {
            handle.diff = Some(compute_diff(&handle.before_snapshot, &after));
        }
        Err(_) => {
            // Timed out waiting for stabilization — capture whatever we have
            let after = strip_ansi(&tmux::capture_pane(&handle.pane_id, 500).unwrap_or_default());
            handle.diff = Some(compute_diff(&handle.before_snapshot, &after));
        }
    }

    handle.status = "cancelled".to_string();
    handle.elapsed = Some(handle.compute_elapsed());
    handle.save()?;
    Ok(())
}
```

- [ ] **Step 8: Delete dead code from capture.rs**

Remove:
- `CaptureMode` enum and impl
- `detect_mode()`, `TCB_MODE_OPTION`
- `MARKER_PREFIX`
- `extract_new_output()`, `similar_prompt_line()`
- `extract_between_markers()`
- `start_pipe_pane()`, `poll_pipe_pane_handle()`, `collect_partial_output()`
- `escape_single_quotes()`

Remove dead tests:
- `test_escape_single_quotes`
- `test_extract_between_markers` (all 3)
- `test_extract_new_output_*` (all 6)

Keep: `strip_ansi()` + its tests, `compute_diff()` + its tests, `generate_seq_id()`, `timestamp_now()`, `get_pane_command()`, `redact_output()`, `heuristic_only_redact()`.

- [ ] **Step 9: Verify tcb-core compiles and unit tests pass**

Run: `cargo test --manifest-path src/cli/Cargo.toml -p tcb-core`

- [ ] **Step 10: Commit**

```
git add src/cli/crates/tcb-core/src/capture.rs src/cli/crates/tcb-core/src/handle.rs
git commit -m "refactor: rewrite capture.rs and Handle — diff-based output, remove all marker/pipe-pane/shell-integration code"
```

---

### Task 3: Update response structs, pane.rs, and lib.rs

**Files:**
- Modify: `src/cli/crates/tcb-core/src/output.rs`
- Modify: `src/cli/crates/tcb-core/src/pane.rs`
- Modify: `src/cli/crates/tcb-core/src/lib.rs`

- [ ] **Step 1: Update RunResponse**

```rust
#[derive(Debug, Serialize)]
pub struct RunResponse {
    pub status: String,
    pub command: String,
    pub pane: PaneInfo,
    pub before: String,
    pub after: String,
    pub diff: String,
    pub redacted: u32,
    pub elapsed: String,
}
```

- [ ] **Step 2: Update StartResponse — remove `mode` field**

- [ ] **Step 3: Update PollResponse**

```rust
#[derive(Debug, Serialize)]
pub struct PollResponse {
    pub handle: String,
    pub status: String,
    pub stabilized: bool,
    pub diff: Option<String>,
    pub pane_current_command: String,
    pub redacted: u32,
    pub elapsed: Option<String>,
}
```

- [ ] **Step 4: Update CancelResponse — replace `output` with `diff`**

- [ ] **Step 5: Delete `InitResponse`**

- [ ] **Step 6: Remove `mode` field from `PaneInfo`**

Read `pane.rs`. The `PaneInfo` struct has a `mode` field populated via `detect_mode()`. Remove:
- The `mode` field from `PaneInfo`
- The `detect_mode()` call in `resolve_target()` or wherever `PaneInfo` is constructed
- Any `use crate::capture::CaptureMode` import

- [ ] **Step 7: Remove `shell_init` field from `MarkResponse`**

- [ ] **Step 8: Remove `CaptureMode` re-export from `lib.rs`** if present

- [ ] **Step 9: Verify tcb-core compiles**

Run: `cargo check --manifest-path src/cli/Cargo.toml -p tcb-core`

- [ ] **Step 10: Commit**

```
git add -u src/cli/crates/tcb-core/
git commit -m "refactor: update response structs, remove mode/CaptureMode from PaneInfo"
```

---

### Task 4: Update CLI commands and delete shell-init/init

**Files:**
- Modify: `src/cli/crates/tcb/src/commands/run.rs`
- Modify: `src/cli/crates/tcb/src/commands/start.rs`
- Modify: `src/cli/crates/tcb/src/commands/poll.rs`
- Modify: `src/cli/crates/tcb/src/commands/await_cmd.rs`
- Modify: `src/cli/crates/tcb/src/commands/cancel.rs`
- Modify: `src/cli/crates/tcb/src/commands/mark.rs`
- Modify: `src/cli/crates/tcb/src/commands/mod.rs`
- Modify: `src/cli/crates/tcb/src/main.rs`
- Delete: `src/cli/crates/tcb/src/commands/shell_init.rs`
- Delete: `src/cli/crates/tcb/src/commands/init.rs`

- [ ] **Step 1: Update run.rs**

Use new `RunResponse` fields. Remove `_pane_name` argument from `run_command` call. Apply `redact_output` to `result.diff`.

- [ ] **Step 2: Update start.rs**

Remove `mode` from `StartResponse` construction.

- [ ] **Step 3: Update poll.rs**

Use new `PollResponse` fields. The `stabilized` field: after calling `poll_handle`, do a second capture 50ms later and compare — if identical, stabilized is true. Get `pane_current_command` via `tmux::display_message` for the pane. Apply `redact_output` to `handle.diff`.

```rust
// After poll_handle updates handle.diff:
let current1 = tmux::capture_pane(&pane_id, 500).unwrap_or_default();
std::thread::sleep(Duration::from_millis(50));
let current2 = tmux::capture_pane(&pane_id, 500).unwrap_or_default();
let stabilized = current1 == current2;

let pane_cmd = tmux::tmux_cmd(&["display-message", "-t", &pane_id, "-p", "#{pane_current_command}"])
    .unwrap_or_default().trim().to_string();
```

- [ ] **Step 4: Update await_cmd.rs**

Use `handle.diff` instead of `handle.output`. Apply `redact_output` to diff. Construct response with new fields (no `exit_code`, `mode`, or `output`).

- [ ] **Step 5: Update cancel.rs**

Use `handle.diff` instead of `handle.output`.

- [ ] **Step 6: Update mark.rs**

Read `mark.rs`. It imports `super::init` and calls `init::needs_init()` and `init::send_init()`. Remove:
- `use super::init;` import
- The `needs_init()` / `send_init()` calls
- The `shell_init` field from `MarkResponse` construction

The mark command should just register the pane (set `@tcb_name`) without trying to initialize shell integration.

- [ ] **Step 7: Delete shell_init.rs and init.rs**

```
rm src/cli/crates/tcb/src/commands/shell_init.rs
rm src/cli/crates/tcb/src/commands/init.rs
```

- [ ] **Step 8: Update mod.rs**

Remove: `pub mod shell_init;`, `pub mod init;`

- [ ] **Step 9: Update main.rs**

Remove `shell-init`, `init`, `uninit` subcommands from clap definition and match block.

- [ ] **Step 10: Verify it compiles**

Run: `cargo check --manifest-path src/cli/Cargo.toml -p tcb`

- [ ] **Step 11: Commit**

```
git add -u src/cli/crates/tcb/
git commit -m "refactor: update CLI commands for diff-based output, delete shell-init and init"
```

---

### Task 5: Update integration tests

**Files:**
- Modify: `src/cli/crates/tcb/tests/integration/test_run.rs`
- Modify: `src/cli/crates/tcb/tests/integration/test_start.rs`
- Modify: `src/cli/crates/tcb/tests/integration/test_async.rs`
- Modify: `src/cli/crates/tcb/tests/integration/helpers.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`
- Delete: `src/cli/crates/tcb/tests/integration/test_shell_init.rs`

- [ ] **Step 1: Update helpers.rs**

Remove `source_shell_integration()` helper.

- [ ] **Step 2: Update test_run.rs**

Assert on new JSON: `status`, `command`, `before`, `after`, `diff`. Assert `diff` contains expected output lines (e.g. `+hello`). Remove exit_code, mode, output assertions. Rename shell-integration tests. Remove `test_run_shell_integration_exit_code` (no exit codes). Remove `test_run_pipe_pane_fallback` (no modes).

- [ ] **Step 3: Update test_start.rs**

Remove mode assertions. Remove `test_start_pipe_pane_mode`. Assert on `diff` field in poll/completed results.

- [ ] **Step 4: Update test_async.rs**

Remove `test_await_pipe_pane_mode`. Assert on `diff` in await/cancel results. Remove exit_code assertions.

- [ ] **Step 5: Delete test_shell_init.rs**

Remove the file and `mod test_shell_init;` from `main.rs`.

- [ ] **Step 6: Run all integration tests**

Run: `cargo test --manifest-path src/cli/Cargo.toml -p tcb --test integration`

- [ ] **Step 7: Commit**

```
git add -u src/cli/crates/tcb/tests/
git commit -m "test: update integration tests for diff-based output"
```

---

### Task 6: Regenerate axioms from clean dataset

**Files:**
- Modify: `tests/tmux-assumptions/results/AXIOMS.md`

- [ ] **Step 1: Re-analyze matrix.json**

Read `results/matrix.json` (clean dataset with fixed p10k). Key corrections:
- p10k works the same as other shells once initialized — scrollback stable, diff extraction works
- Remove "p10k is the most problematic environment" axiom
- Update nonprinting chars with nuanced per-environment breakdown (works in REPLs, fails in readline/ZLE)
- Add explicit axiom: "diff-based extraction works in all prompt-based environments"

- [ ] **Step 2: Commit**

```
git add tests/tmux-assumptions/results/AXIOMS.md
git commit -m "docs: regenerate axioms from clean dataset with fixed p10k data"
```

---

### Task 7: Final verification

- [ ] **Step 1: Run all tests**

Run: `cargo test --manifest-path src/cli/Cargo.toml`

- [ ] **Step 2: Run tmux assumption quick tests**

Run: `cargo test --manifest-path src/cli/Cargo.toml -p tcb --test integration test_bash_literal_text`

- [ ] **Step 3: Verify removed commands error**

`tcb shell-init` and `tcb init` should produce "unknown subcommand" errors.

- [ ] **Step 4: Commit any fixes**

```
git commit -m "fix: address issues found in final verification"
```
