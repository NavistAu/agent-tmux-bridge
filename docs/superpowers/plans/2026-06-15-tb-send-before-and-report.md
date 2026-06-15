# tb `send` pre-state + `--report` spill + pipe guard — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make `tb send` return a pre-send pane snapshot so the agent can detect unexpected pane state; add a global `--report` flag that spills bulky output to a temp file and returns a compact summary; and add a PreToolUse hook rule that denies piping/redirecting `tb` output, so the agent uses `--report` + Grep/Read instead.

**Architecture:** Two independent surfaces. (1) Rust: a new `tb_core::report` module writes spill files under `$TMPDIR/tb-reports/`; an `output::emit` helper drops bulky top-level JSON fields into that file and keeps decision scalars inline; `send` gains a `before` capture. (2) Docs: `SKILL.md` rewrite + a shipped `report-structure.json` reference so the agent knows the report shape without discovery. Plus a one-line allowlist add in the sibling `bashlog` repo so it stops truncating tb's JSON.

> **STATUS 2026-06-15: the PreToolUse hook that would *enforce* "no piping/redirecting tb" is DEFERRED (Task 6 below is parked, do not implement).** Codex review showed an accurate text-hook needs to re-implement a shell parser (false-allows on `$(…)`/wrappers; false-denies on `2>&1`), and the user's call is that the hook *and* bashlog are both symptom-patching a deeper issue — tb's enforcement/output story riding the Bash channel — that needs design first. `--report`, `send` `before`, the bashlog allowlist, and the skill docs proceed; enforcement is left to `--report` being the path of least resistance plus a soft skill note.

**Tech Stack:** Rust (clap, serde, serde_json), Python 3 (hook guard), shellspec (hook tests), Rust integration tests (docker harness).

---

## Why these decisions (carried from design discussion)

- **`before` on `send` is default-on, not gated on `--verbose`.** The whole point is forced context: the agent does not call `read` on its own, so the pre-state must arrive unbidden. A pre-send capture needs no stabilization (it is "now"), so it is a single `capture-pane` — it sidesteps the "after is undefined" reason `send` never captured.
- **`--report` keeps decision scalars inline.** `exit_code`/`status`/`handle`/`pane` stay in the small blob; only bulky text (`before`/`after`/`diff`/`output`/`screen`/`panes`/`matches`) spills. Otherwise the agent must open the file just to branch on exit code.
- **No `tb … | jq`.** When the filter is wrong the output is gone, and re-finding it means re-running `tb run` — i.e. re-executing a command in a live pane, with side effects. Persist-to-disk-then-query (what `--report` is) matters *more* for tb than for general bash. Hence a hook, not just a skill line — prose has already failed to steer this behavior. Hook is belt-and-suspenders to `--report`.
- **The bashlog change is *only* the allowlist entry,** to stop it mangling tb's JSON — not enforcement. bashlog is a separate plugin a tb user may not have; tb correctness cannot depend on it.
- **Hook-based enforcement is deferred** (see STATUS above). The agent is a habit, not an adversary, so the residual risk of an unenforced soft rule is bounded; getting hook accuracy right (or replacing the Bash channel entirely) is a separate design task.

---

## File Structure

**tmux-bridge — Rust (`src/cli/`):**
- Create `crates/tb-core/src/report.rs` — `reports_dir()`, `write_report(&Value) -> String`, `gc_reports()`. Owns the spill dir + TTL sweep.
- Modify `crates/tb-core/src/lib.rs` — add `pub mod report;`.
- Modify `crates/tb-core/src/output.rs` — add `emit<T>(&T, report: bool)`; add `before` field to `SendResponse`.
- Modify `crates/tb/src/commands/send.rs` — capture pre-send snapshot; emit with report.
- Modify `crates/tb/src/commands/{list,read,find,status,run,poll,await_cmd,cancel}.rs` — thread `report`, swap JSON branch to `output::emit`.
- Modify `crates/tb/src/main.rs` — global `--report` flag + dispatch threading.
- Tests: `crates/tb-core/src/report.rs` (unit), `crates/tb-core/src/output.rs` (unit), `crates/tb/tests/integration/test_send.rs`, `crates/tb/tests/integration/test_report.rs` (new, registered in `main.rs` test module).

**tmux-bridge — hook + docs (`plugin/`):**
- Create `plugin/hooks/lib/tb_guard.py` — shell-aware detection, emits hook decision JSON.
- Modify `plugin/hooks/block-raw-tmux.sh` — delegate to `tb_guard.py`.
- Modify `spec/block_raw_tmux_spec.sh` — add tb pipe/redirect cases.
- Create `plugin/skills/tmux-bridge/report-structure.json` — report shape reference.
- Modify `plugin/skills/tmux-bridge/SKILL.md` — `before`, `--report`, no-pipe rule, sync/async examples, `@report-structure.json` link.

**bashlog (sibling repo `~/ws/claude/bashlog/`):**
- Modify `plugin/config/defaults.sh` — append `tb` to `BASHLOG_ALLOWLIST`.
- Modify `spec/config_spec.sh` — update the exact-equality assertion.

---

## Build & test commands

- Rust: from `src/cli/` — `cargo test -p tb-core` (unit), `cargo build`. Integration tests need Docker (the `docker_tb_test` harness); run `cargo test -p tb` only where Docker is available.
- shellspec: from repo root — `shellspec spec/block_raw_tmux_spec.sh`.
- bashlog shellspec: from `~/ws/claude/bashlog/` — `shellspec spec/config_spec.sh`.

---

## Task 1: `report` module — spill dir, write, TTL sweep

**Codex-review changes folded in:** `write_report` returns `Option<String>` (BLOCKER 5 — never hand back a path the caller will point at after a failed write); `create_new` not `create+truncate` (SF5); `gc_reports` only deletes `tb-*.json` (SF6); tests use the `filetime` dev-dep, not a `touch`/`date` shell-out (SF4); genuine red phase with stub fns (NIT 1).

**Files:**
- Create: `src/cli/crates/tb-core/src/report.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs:1-12` (add module)
- Modify: `src/cli/crates/tb-core/Cargo.toml` (add `filetime` dev-dependency)

- [ ] **Step 1: Add the `filetime` dev-dependency**

Edit `src/cli/crates/tb-core/Cargo.toml` — add a `[dev-dependencies]` section (there is none today):

```toml
[dev-dependencies]
filetime = "0.2"
```

- [ ] **Step 2: Write report.rs with REAL tests + STUB fns (red phase)**

Create `src/cli/crates/tb-core/src/report.rs` with the real `reports_dir`, the full test module, and `write_report`/`gc_reports` left as `unimplemented!()` stubs so the tests compile and FAIL:

```rust
use serde_json::Value;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Reports older than this are swept on each write.
const REPORT_TTL_SECS: u64 = 3600;

/// Directory for `--report` spill files. Honors `$TMPDIR` (same rationale as
/// `handle::handles_dir`): a writable per-user location, not a hardcoded /tmp.
fn reports_dir() -> PathBuf {
    std::env::temp_dir().join("tb-reports")
}

pub fn write_report(_value: &Value) -> Option<String> {
    unimplemented!("Step 4")
}

pub fn gc_reports() {
    unimplemented!("Step 4")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_write_report_roundtrip() {
        let v = json!({"status": "completed", "diff": "lots of text\nmore"});
        let path = write_report(&v).expect("write_report should succeed in a writable tmpdir");
        assert!(path.ends_with(".json"), "path should be a json file: {path}");
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back["status"], "completed");
        assert_eq!(back["diff"], "lots of text\nmore");
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn test_write_report_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let path = write_report(&json!({"a": 1})).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "report file must be 0600");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_gc_removes_old_tb_reports() {
        let dir = reports_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("tb-stale-gc-test.json");
        std::fs::write(&stale, "{}").unwrap();
        backdate(&stale, REPORT_TTL_SECS + 60);
        gc_reports();
        assert!(!stale.exists(), "stale tb- report should be swept");
    }

    #[test]
    fn test_gc_leaves_foreign_files() {
        let dir = reports_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let foreign = dir.join("not-ours-gc-test.json");
        std::fs::write(&foreign, "{}").unwrap();
        backdate(&foreign, REPORT_TTL_SECS + 60);
        gc_reports();
        assert!(foreign.exists(), "gc must not delete files it did not create");
        let _ = std::fs::remove_file(&foreign);
    }

    /// Set a file's mtime to `secs` in the past, via the `filetime` dev-dep.
    fn backdate(path: &std::path::Path, secs: u64) {
        let when = (SystemTime::now() - std::time::Duration::from_secs(secs))
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(when, 0)).unwrap();
    }
}
```

- [ ] **Step 3: Run the tests — verify they FAIL**

Run: `cd src/cli && cargo test -p tb-core report::`
Expected: tests compile, then FAIL/panic on `unimplemented!("Step 4")`.

- [ ] **Step 4: Replace the stubs with the real implementation**

In `report.rs`, replace the two `unimplemented!()` stubs with:

```rust
/// Write `value` as pretty JSON to a fresh 0600 report file and return its path.
/// Sweeps stale reports first. Returns `None` if the spill could not be written
/// — the caller MUST then fall back to emitting full output inline rather than
/// dropping it and pointing at a file that does not exist.
pub fn write_report(value: &Value) -> Option<String> {
    let dir = reports_dir();
    std::fs::create_dir_all(&dir).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    gc_reports();
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos();
    let path = dir.join(format!("tb-{:x}-{:x}.json", nanos, std::process::id()));
    let json = serde_json::to_string_pretty(value).ok()?;
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        // create_new: the nanos+pid name should be unique; a collision fails
        // (→ None → inline fallback in emit) rather than clobbering a report.
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .ok()?;
        f.write_all(json.as_bytes()).ok()?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, &json).ok()?;
    }
    Some(path.to_string_lossy().into_owned())
}

/// Remove `tb-*.json` report files older than `REPORT_TTL_SECS`. Restricted to
/// tb's own filename prefix so it never deletes anything it did not create.
/// Best-effort; ignores errors.
pub fn gc_reports() {
    let dir = reports_dir();
    let now = SystemTime::now();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = match path.file_name().and_then(|n| n.to_str()) {
                Some(n) => n,
                None => continue,
            };
            if !name.starts_with("tb-") || !name.ends_with(".json") {
                continue;
            }
            if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
                if let Ok(age) = now.duration_since(modified) {
                    if age.as_secs() > REPORT_TTL_SECS {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
    }
}
```

- [ ] **Step 5: Wire the module**

Edit `src/cli/crates/tb-core/src/lib.rs` — add the module in alphabetical position after `pane_kind`:

```rust
pub mod capture;
pub mod error;
pub mod handle;
pub mod heuristic;
pub mod output;
pub mod pane;
pub mod pane_id;
pub mod pane_kind;
pub mod probe;
pub mod report;
pub mod sentinel;
pub mod tmux;
pub mod vault;

pub use pane_id::PaneId;
```

- [ ] **Step 6: Run the tests — verify they PASS**

Run: `cd src/cli && cargo test -p tb-core report::`
Expected: `test_write_report_roundtrip`, `test_write_report_is_0600`, `test_gc_removes_old_tb_reports`, `test_gc_leaves_foreign_files` all PASS.

- [ ] **Step 7: Commit**

```bash
git add src/cli/crates/tb-core/src/report.rs src/cli/crates/tb-core/src/lib.rs src/cli/crates/tb-core/Cargo.toml
git commit -m "feat(tb-core): add report module for --report spill files"
```

---

## Task 2: `output::emit` — compact summary + spill

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs:174-177` (after `print_json`)

- [ ] **Step 1: Write the failing unit test**

Append to `src/cli/crates/tb-core/src/output.rs` a test module (none exists today):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use serde::Serialize;

    #[derive(Serialize)]
    struct Fake {
        status: String,
        exit_code: i32,
        diff: String,
        before: String,
    }

    #[test]
    fn test_build_summary_drops_bulky_keeps_scalars() {
        let f = Fake {
            status: "completed".into(),
            exit_code: 0,
            diff: "huge".into(),
            before: "screen".into(),
        };
        let full = serde_json::to_value(&f).unwrap();
        let summary = build_summary(full, "/tmp/tb-reports/x.json");
        assert_eq!(summary["status"], "completed");
        assert_eq!(summary["exit_code"], 0);
        assert_eq!(summary["report"], "/tmp/tb-reports/x.json");
        assert!(summary.get("diff").is_none(), "bulky diff dropped");
        assert!(summary.get("before").is_none(), "bulky before dropped");
    }
}
```

- [ ] **Step 2: Run it — verify it fails to compile**

Run: `cd src/cli && cargo test -p tb-core output::`
Expected: FAIL — `build_summary` not found.

- [ ] **Step 3: Implement `build_summary` + `emit`**

Insert after `print_json` (currently ends at line 177), before `print_error`:

```rust
/// Top-level JSON keys whose values are large free text / lists. Under
/// `--report` these are dropped from the inline summary and live only in the
/// spilled report file. Everything else (status, exit_code, handle, pane,
/// elapsed, redacted, …) stays inline so the caller can branch without opening
/// the file.
const BULKY_KEYS: &[&str] = &[
    "before", "after", "diff", "output", "screen", "panes", "matches",
];

/// Build the compact summary: drop bulky keys, add the `report` path.
fn build_summary(mut full: serde_json::Value, report_path: &str) -> serde_json::Value {
    if let Some(obj) = full.as_object_mut() {
        for k in BULKY_KEYS {
            obj.remove(*k);
        }
        obj.insert(
            "report".to_string(),
            serde_json::Value::String(report_path.to_string()),
        );
    }
    full
}

/// Emit a response. Default: pretty JSON to stdout (same as `print_json`).
/// With `report`: spill the full JSON to a `$TMPDIR/tb-reports/` file and print
/// only the compact summary (scalars + a `report` path to Grep/Read).
///
/// If the spill cannot be written, we DO NOT drop the bulky fields — that would
/// lose output and hand back a path to a nonexistent file (Codex BLOCKER 5).
/// Instead we fall back to printing the full JSON inline, with a stderr note.
pub fn emit<T: Serialize>(response: &T, report: bool) {
    if !report {
        print_json(response);
        return;
    }
    let full = serde_json::to_value(response).unwrap();
    match crate::report::write_report(&full) {
        Some(path) => {
            let summary = build_summary(full, &path);
            println!("{}", serde_json::to_string_pretty(&summary).unwrap());
        }
        None => {
            eprintln!("tb: --report spill failed; emitting full output inline");
            println!("{}", serde_json::to_string_pretty(&full).unwrap());
        }
    }
}
```

- [ ] **Step 4: Run it — verify pass**

Run: `cd src/cli && cargo test -p tb-core output::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs
git commit -m "feat(tb-core): add output::emit for --report compact summaries"
```

---

## Task 3: `send` captures pre-send `before`

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs:59-64` (`SendResponse`)
- Modify: `src/cli/crates/tb/src/commands/send.rs`

- [ ] **Step 1: Add `before` to `SendResponse`**

Replace the struct at `output.rs:59-64`:

```rust
/// Response from `tb send`.
#[derive(Debug, Serialize)]
pub struct SendResponse {
    pub status: String,
    pub pane: PaneInfo,
    /// Pane content captured immediately before the text was sent, so the
    /// caller can detect an unexpected pane state (e.g. a dialog) without a
    /// separate `tb read`. ANSI-stripped, visible-screen snapshot.
    pub before: String,
}
```

- [ ] **Step 2: Capture before sending; update signature to take `report`**

Replace the whole body of `src/cli/crates/tb/src/commands/send.rs`:

```rust
use tb_core::capture::strip_ansi;
use tb_core::output::{emit, SendResponse};
use tb_core::pane;
use tb_core::tmux;

/// Lines of visible-screen scrollback captured for the pre-send snapshot.
/// Matches `tb read`'s default window — enough to see a dialog/prompt.
const BEFORE_LINES: u32 = 50;

pub fn run(target: &str, text: &str, no_enter: bool, force: bool, plain: bool, report: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // Capture the pre-send screen ONLY when we will emit JSON. In --plain the
    // snapshot is unused, and capturing there would let `tb send --plain` start
    // failing before it sends (Codex SF3 — a behavior change for plain mode).
    // Captured before the send so it reflects the pane the text lands in.
    let before = if plain {
        None
    } else {
        match tmux::capture_pane(&pane_id, BEFORE_LINES) {
            Ok(c) => Some(strip_ansi(&c)),
            Err(e) => tb_core::output::print_error(&e.to_string()),
        }
    };

    if let Err(e) = tmux::send_keys(&pane_id, text, true) {
        tb_core::output::print_error(&e.to_string());
    }

    if !no_enter {
        if let Err(e) = tmux::send_enter(&pane_id) {
            tb_core::output::print_error(&e.to_string());
        }
    }

    if plain {
        println!("sent to {}", info.id);
    } else {
        // `before` is always Some on this branch (plain == false above).
        emit(
            &SendResponse {
                status: "sent".to_string(),
                pane: info,
                before: before.unwrap_or_default(),
            },
            report,
        );
    }
}
```

> `tmux::capture_pane(&PaneId, u32)` is the same call `capture.rs` uses (`capture_pane(pane, 500)`); confirm the signature in `tb-core/src/tmux.rs` and match the integer type.

- [ ] **Step 3: Update the call site in main.rs**

In `src/cli/crates/tb/src/main.rs` dispatch (currently line 236-240), change the `Send` arm to pass `cli.report` (the flag is added in Task 4; if doing this task first, temporarily pass `false` and revisit). Final form:

```rust
        Commands::Send {
            target,
            text,
            no_enter,
        } => commands::send::run(&target, &text, no_enter, cli.force, cli.plain, cli.report),
```

- [ ] **Step 4: Add/adjust integration test**

Edit `src/cli/crates/tb/tests/integration/test_send.rs` — extend the existing test to assert `before` is present, and add a dedicated test:

```rust
use crate::docker::*;

#[test]
fn test_send_text_appears_in_pane() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-send", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "test-send", "echo TCB_SEND_TEST"]),
        TestStep::Sleep(500),
        TestStep::Tcb(&["read", "test-send", "--lines", "10"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["status"], "sent");
    assert!(json.get("before").is_some(), "send returns a before snapshot");
    assert!(json["before"].is_string(), "before is a string");

    results[2].assert_success();
    let json = results[2].json();
    let content = json["output"].as_str().unwrap();
    assert!(
        content.contains("TCB_SEND_TEST"),
        "sent text should appear in pane output, got: {content}"
    );
}
```

- [ ] **Step 5: Build + run unit/integration**

Run: `cd src/cli && cargo build`
Expected: builds (main.rs `Send` arm wired).
Run (if Docker available): `cargo test -p tb test_send`
Expected: PASS, `before` present.

- [ ] **Step 6: Commit**

```bash
git add src/cli/crates/tb-core/src/output.rs src/cli/crates/tb/src/commands/send.rs \
        src/cli/crates/tb/src/main.rs src/cli/crates/tb/tests/integration/test_send.rs
git commit -m "feat(tb): send captures pre-send pane state as before field"
```

---

## Task 4: global `--report` flag + thread through commands

**Files:**
- Modify: `src/cli/crates/tb/src/main.rs` (Cli struct + dispatch arms)
- Modify: `src/cli/crates/tb/src/commands/{list,read,find,status,run,poll,await_cmd,cancel}.rs`

- [ ] **Step 1: Add the global flag**

In `main.rs`, add after the `verbose` global (line 19-21):

```rust
    /// Spill bulky output to a $TMPDIR/tb-reports/ file; print a compact
    /// summary with a `report` path to Read/Grep instead of a large blob.
    #[arg(long, global = true)]
    report: bool,
```

- [ ] **Step 2: Update each command's `run` signature + JSON branch**

For each file below, add a trailing `report: bool` parameter and replace its `print_json(&Resp{..})` (the `else` branch of the `plain` check) with `emit(&Resp{..}, report)`. Import `emit` (replace `print_json` in the `use` line, or add it).

`commands/list.rs` — change `pub fn run(all: bool, plain: bool)` → `pub fn run(all: bool, plain: bool, report: bool)`; swap `print_json(&ListResponse{..})` → `emit(&ListResponse{..}, report)`.

`commands/read.rs` — `run(target, lines, force, plain)` → `run(target, lines, force, plain, report)`; swap to `emit(&ReadResponse{..}, report)`.

`commands/find.rs` — `run(pattern, plain)` → `run(pattern, plain, report)`; swap to `emit(&FindResponse{..}, report)`.

`commands/status.rs` — `run(target, force, plain)` → `run(target, force, plain, report)`; swap to `emit(&StatusResponse{..}, report)`.

`commands/run.rs` — `run(target, command, timeout, force, plain, verbose)` → add `report` as the last param; swap `print_json(&RunResponse{..})` → `emit(&RunResponse{..}, report)`.

`commands/poll.rs` — add `report` last param; swap to `emit(&PollResponse{..}, report)`.

`commands/await_cmd.rs` — add `report` last param; swap to `emit(&CancelResponse{..}/PollResponse{..}, report)` (use whatever response type it currently prints).

`commands/cancel.rs` — add `report` last param; swap to `emit(&CancelResponse{..}, report)`.

Example, the full `commands/run.rs` after edit (model the others on this):

```rust
use std::time::{Duration, Instant};
use tb_core::capture;
use tb_core::output::{emit, RunResponse};
use tb_core::pane;

pub fn run(target: &str, command: &str, timeout: u64, force: bool, plain: bool, verbose: bool, report: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let start = Instant::now();
    let result = match capture::run_command(&pane_id, command, Duration::from_secs(timeout)) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let elapsed = format!("{:.1}s", start.elapsed().as_secs_f64());
    let (diff, redacted_count) = capture::redact_output(&result.diff);

    if plain {
        print!("{}", diff);
    } else {
        emit(
            &RunResponse {
                status: "completed".to_string(),
                command: result.command,
                pane: info,
                before: if verbose { Some(result.before) } else { None },
                after: if verbose { Some(result.after) } else { None },
                diff,
                exit_code: result.exit_code,
                redacted: redacted_count,
                elapsed,
            },
            report,
        );
    }
}
```

- [ ] **Step 3: Update dispatch arms in `main.rs`**

Pass `cli.report` to each updated command. The arms become:

```rust
        Commands::List { all } => commands::list::run(all, cli.plain, cli.report),
        Commands::Read { target, lines } => {
            let target = resolve_target_or_current(target.as_deref());
            commands::read::run(&target, lines, cli.force, cli.plain, cli.report)
        }
        Commands::Find { pattern } => commands::find::run(&pattern, cli.plain, cli.report),
        Commands::Status { target } => {
            let target = resolve_target_or_current(target.as_deref());
            commands::status::run(&target, cli.force, cli.plain, cli.report)
        }
        // Send: already wired in Task 3 with cli.report
        Commands::Poll { handle } => commands::poll::run(&handle, cli.plain, cli.verbose, cli.report),
        Commands::Await { handle, timeout } => commands::await_cmd::run(&handle, timeout, cli.plain, cli.verbose, cli.report),
        Commands::Cancel { handle } => commands::cancel::run(&handle, cli.plain, cli.verbose, cli.report),
        Commands::Run { target, command, timeout } =>
            commands::run::run(&target, &command, timeout, cli.force, cli.plain, cli.verbose, cli.report),
```

Leave `start`, `signal`, `mark`/`unmark`/`clear`/`prune`, `vault`, `probe`, `mode`, `init` unchanged — their responses carry no bulky field, so `--report` is a no-op for them (the global flag simply has no effect there, which is fine).

- [ ] **Step 4: Build**

Run: `cd src/cli && cargo build`
Expected: clean build, no unused-variable warnings for `report`.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb/src/main.rs src/cli/crates/tb/src/commands/
git commit -m "feat(tb): add global --report flag, thread through output commands"
```

---

## Task 5: integration test — `--report` spills and stays branchable

**Files:**
- Create: `src/cli/crates/tb/tests/integration/test_report.rs`
- Modify: `src/cli/crates/tb/tests/integration/main.rs` (register module)

- [ ] **Step 1: Write the failing integration test**

Create `test_report.rs`:

```rust
use crate::docker::*;

#[test]
fn test_run_report_spills_diff_keeps_exit_code() {
    let results = docker_tb_test(&[
        &["mark", "test-report", "--pane", "$PANE1"],
        &["--report", "run", "test-report", "echo REPORT_BODY_MARKER"],
    ]);
    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    // Scalars stay inline.
    assert_eq!(json["status"], "completed");
    assert_eq!(json["exit_code"], 0);
    // Bulky diff is gone from the inline blob. NOTE: this also proves the spill
    // actually succeeded — if write_report had failed, emit falls back to full
    // inline JSON (Codex BLOCKER 5 fix), so `diff` and the marker would reappear
    // here and fail these very assertions.
    assert!(json.get("diff").is_none(), "diff must spill under --report");
    assert!(
        !results[1].stdout.contains("REPORT_BODY_MARKER"),
        "command output must not be inline under --report"
    );
    // A report pointer is present, under the tb-reports dir with the tb- prefix.
    let report = json["report"].as_str().expect("report path present");
    assert!(report.ends_with(".json"), "report points at a json file: {report}");
    assert!(report.contains("tb-reports/tb-"), "report under tb-reports dir: {report}");
}
```

> File-level verification (the report file exists, contains the spilled `diff`, and is `0600`) is covered by the Task 1 unit tests `test_write_report_roundtrip` and `test_write_report_is_0600` — those run without Docker. This integration test covers the *wiring* (emit spills under `--report`; scalars stay inline; the spill path is taken). The `docker_test` harness's `Shell` step produces no capturable output and the report filename is per-run dynamic, so reading the file back inside the container isn't available — hence the split. Together they satisfy Codex SF7.

- [ ] **Step 2: Register the module**

In `src/cli/crates/tb/tests/integration/main.rs`, add alongside the other `mod test_*;` lines:

```rust
mod test_report;
```

- [ ] **Step 3: Run it (Docker required)**

Run: `cd src/cli && cargo test -p tb test_run_report_spills`
Expected: PASS. (If Docker is unavailable on the host, mark this task blocked and note it — do not delete the test.)

- [ ] **Step 4: Commit**

```bash
git add src/cli/crates/tb/tests/integration/test_report.rs src/cli/crates/tb/tests/integration/main.rs
git commit -m "test(tb): --report spills bulky output, keeps exit_code inline"
```

---

## Task 6: hook guard — DEFERRED, DO NOT IMPLEMENT

> **Parked 2026-06-15.** Skip this entire task. An accurate text hook needs to re-implement a shell parser (Codex found false-allows on `$(…)`/`time tb …`/`(tb …)` and false-denies on `tb … 2>&1`), which is disproportionate for a belt-and-suspenders guard against a non-adversarial agent. The deeper call: hook + bashlog are both symptom-patching tb's reliance on the Bash channel for output/enforcement — design that first. The detailed implementation below is retained as reference for that future work; **do not build it now.** Proceed directly to Task 7.

<details><summary>Deferred reference implementation (do not implement)</summary>

**Files:**
- Create: `src/cli/../../plugin/hooks/lib/tb_guard.py` → exact path `plugin/hooks/lib/tb_guard.py`
- Modify: `plugin/hooks/block-raw-tmux.sh`
- Modify: `spec/block_raw_tmux_spec.sh`

- [ ] **Step 1: Write the failing shellspec cases**

Append to `spec/block_raw_tmux_spec.sh` inside the existing `Describe`, before the final `End`:

```sh
  It 'denies tb output piped to a filter'
    json='{"tool_input":{"command":"tb run infra \"systemctl status nginx\" | grep active"}}'
    When call call_hook "$json"
    The output should include 'deny'
  End

  It 'denies tb output redirected to a file'
    json='{"tool_input":{"command":"tb read infra > /tmp/out.txt"}}'
    When call call_hook "$json"
    The output should include 'deny'
  End

  It 'allows the sanctioned tb start command substitution'
    json='{"tool_input":{"command":"HANDLE=$(tb start build \"cargo build\" --plain)"}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'allows sequenced tb commands'
    json='{"tool_input":{"command":"tb status infra && tb run infra \"true\""}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'allows a pipe that is inside a quoted tb argument'
    json='{"tool_input":{"command":"tb run infra \"echo a | b\""}}'
    When call call_hook "$json"
    The output should equal ''
  End

  It 'allows a redirect inside a quoted tb argument'
    json='{"tool_input":{"command":"tb run infra \"echo hi > /tmp/remote\""}}'
    When call call_hook "$json"
    The output should equal ''
  End
```

- [ ] **Step 2: Run shellspec — verify the new cases fail**

Run: `shellspec spec/block_raw_tmux_spec.sh`
Expected: the four "allows quoted/substitution/sequence" cases may already pass (current hook only matches `tmux`), but the two "denies tb pipe/redirect" cases FAIL (current hook never denies tb).

- [ ] **Step 3: Write the Python guard**

Create `plugin/hooks/lib/tb_guard.py`:

```python
#!/usr/bin/env python3
"""PreToolUse(Bash) guard for tmux-bridge.

Reads the hook payload on stdin. Emits a single-line hookSpecificOutput JSON
with permissionDecision=deny when the command either:
  (a) drives raw `tmux` directly, or
  (b) pipes or redirects the output of a top-level `tb` command.

Allows `$(tb ...)` substitution and `tb ... ; tb ...` / `&&` sequencing, and
ignores pipes/redirects that occur inside a quoted `tb` argument.
Prints nothing (exit 0) when the command is fine.
"""
import json
import re
import sys

RAW_TMUX = re.compile(r'(^|[;&|]|&&|\|\|)[[:space:]]*tmux([[:space:]]|$)'.replace('[[:space:]]', r'\s'))


def deny(reason):
    sys.stdout.write(json.dumps({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }
    }))


def mask(s):
    """Return s with quoted spans and $(...) / `...` substitutions replaced by
    'X', preserving length and indices, so only top-level shell operators stay
    visible."""
    out = list(s)
    i, n = 0, len(s)
    sq = dq = bt = False
    subst = 0
    while i < n:
        c = s[i]
        if sq:
            if c == "'":
                sq = False
            else:
                out[i] = 'X'
        elif dq:
            if c == '\\' and i + 1 < n:
                out[i] = out[i + 1] = 'X'
                i += 2
                continue
            if c == '"':
                dq = False
            else:
                out[i] = 'X'
        elif bt or subst > 0:
            if c == '`' and bt:
                bt = False
            elif c == ')' and subst > 0:
                subst -= 1
            elif c == '$' and i + 1 < n and s[i + 1] == '(':
                subst += 1
                out[i] = out[i + 1] = 'X'
                i += 2
                continue
            out[i] = 'X'
        else:
            if c == "'":
                sq = True
            elif c == '"':
                dq = True
            elif c == '`':
                bt = True
                out[i] = 'X'
            elif c == '$' and i + 1 < n and s[i + 1] == '(':
                subst += 1
                out[i] = out[i + 1] = 'X'
                i += 2
                continue
        i += 1
    return ''.join(out)


def first_word(text):
    toks = text.strip().split()
    while toks and re.match(r'^[A-Za-z_][A-Za-z0-9_]*=', toks[0]):
        toks.pop(0)
    return toks[0] if toks else ''


def tb_violation(cmd):
    """Return a reason string if a top-level tb command has its output piped or
    redirected, else ''."""
    masked = mask(cmd)
    # Split into top-level commands by ; && || & and newline.
    sep = re.compile(r'\|\||&&|;|&|\n')
    pos = 0
    spans = []
    for m in sep.finditer(masked):
        spans.append((pos, m.start()))
        pos = m.end()
    spans.append((pos, len(masked)))
    for a, b in spans:
        # Stages: split the command on single top-level pipes.
        stage_bounds = []
        p = a
        for m in re.finditer(r'\|', masked[a:b]):
            stage_bounds.append((p, a + m.start()))
            p = a + m.start() + 1
        stage_bounds.append((p, b))
        first_stage = cmd[stage_bounds[0][0]:stage_bounds[0][1]]
        if first_word(first_stage) != 'tb':
            continue
        if len(stage_bounds) > 1:
            return ("Don't pipe tb output — a wrong filter loses it and forces "
                    "re-running the command in a live pane. Use `tb ... --report` "
                    "and Read/Grep the report file.")
        # Redirect within the tb stage (top level only — quoted > is masked).
        s0, s1 = stage_bounds[0]
        if re.search(r'>>?', masked[s0:s1]):
            return ("Don't redirect tb output to a file. Use `tb ... --report`, "
                    "which spills to a temp file and returns its path.")
    return ''


def main():
    try:
        data = json.load(sys.stdin)
    except Exception:
        return 0
    cmd = (data.get("tool_input", {}) or {}).get("command", "") or ""
    if RAW_TMUX.search(cmd):
        deny("Don't drive tmux directly — raw pane titles and ids are "
             "unreliable. Use the tb CLI (tb list / tb status / tb send / tb "
             "start) per the claude-tmux-bridge skill.")
        return 0
    reason = tb_violation(cmd)
    if reason:
        deny(reason)
    return 0


if __name__ == "__main__":
    sys.exit(main())
```

> Note: the raw-tmux deny message intentionally drops `tb run` from its examples (it was re-suggesting a command we are de-emphasizing) and lists `tb send`/`tb start` instead. The Python `RAW_TMUX` regex replaces `[[:space:]]` (a POSIX class `grep` understands but Python `re` does not) with `\s`.

- [ ] **Step 4: Rewrite the hook to delegate**

Replace `plugin/hooks/block-raw-tmux.sh` entirely:

```bash
#!/bin/bash
# PreToolUse(Bash) hook: deny raw `tmux`, and deny piping/redirecting `tb`
# output. Detection lives in lib/tb_guard.py (shell-quote aware).
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
input="$(cat)"
printf '%s' "$input" | python3 "$DIR/lib/tb_guard.py"
exit 0
```

- [ ] **Step 5: Run shellspec — all cases pass**

Run: `shellspec spec/block_raw_tmux_spec.sh`
Expected: all existing cases + 6 new cases PASS.

- [ ] **Step 6: Commit**

```bash
git add plugin/hooks/lib/tb_guard.py plugin/hooks/block-raw-tmux.sh spec/block_raw_tmux_spec.sh
git commit -m "feat(plugin): hook denies tb pipes/redirects, allows \$(tb start) substitution"
```

</details>

---

## Task 7: bashlog allowlist — stop munging tb's JSON

**Files (sibling repo `~/ws/claude/bashlog/`):**
- Modify: `plugin/config/defaults.sh:14`
- Modify: `spec/config_spec.sh:104`

- [ ] **Step 1: Update the failing assertion first (TDD)**

Edit `~/ws/claude/bashlog/spec/config_spec.sh` line 104:

```sh
      The value "$BASHLOG_ALLOWLIST" should equal "ls git gh jq tree diff head tail mise op kubectl talosctl tb"
```

- [ ] **Step 2: Run it — verify it fails**

Run: `cd ~/ws/claude/bashlog && shellspec spec/config_spec.sh`
Expected: FAIL — defaults still emit the list without `tb`.

- [ ] **Step 3: Add `tb` to the default allowlist**

Edit `~/ws/claude/bashlog/plugin/config/defaults.sh` line 14:

```sh
BASHLOG_ALLOWLIST="ls git gh jq tree diff head tail mise op kubectl talosctl tb"
```

- [ ] **Step 4: Run it — verify pass**

Run: `cd ~/ws/claude/bashlog && shellspec spec/config_spec.sh`
Expected: PASS.

- [ ] **Step 5: Commit (in the bashlog repo)**

```bash
cd ~/ws/claude/bashlog
git add plugin/config/defaults.sh spec/config_spec.sh
git commit -m "feat: allowlist tb so its JSON output is not truncated"
```

> This only stops bashlog truncating tb's JSON. It does NOT affect bashlog's filter-pipe stripping (which is unconditional). With the enforcement hook deferred (Task 6), bashlog's existing unconditional stripping of `| grep/tail/head/wc` remains the only mechanical brake on tb pipes; `| jq` and redirects pass through. Accepted for now — see STATUS at top.

---

## Task 8: SKILL.md rewrite + report-structure reference

**Files:**
- Create: `plugin/skills/tmux-bridge/report-structure.json`
- Modify: `plugin/skills/tmux-bridge/SKILL.md`

- [ ] **Step 1: Create the report-structure reference**

Create `plugin/skills/tmux-bridge/report-structure.json`:

```json
{
  "_doc": "Shapes you get from tb. Read this so you never have to discover the format by trial jq.",
  "default_json": {
    "_when": "No --report flag. Full response inline.",
    "run": {
      "status": "completed",
      "command": "echo hi",
      "pane": { "name": "infra", "id": "0:1.0", "stable_id": "%3", "host": "prod-01", "cwd": "/srv", "cmd": "bash", "locked": null },
      "diff": "+hi",
      "exit_code": 0,
      "redacted": 0,
      "elapsed": "0.2s"
    },
    "send": {
      "status": "sent",
      "pane": { "name": "repl", "id": "0:1.1", "stable_id": "%4", "host": "local", "cwd": "/home", "cmd": "python", "locked": null },
      "before": "<ANSI-stripped snapshot of the pane just before the text was sent>"
    }
  },
  "with_report": {
    "_when": "--report flag set. Bulky fields (before, after, diff, output, screen, panes, matches) are removed and written to the file at `report`; scalars stay inline.",
    "inline_summary": {
      "status": "completed",
      "command": "echo hi",
      "pane": { "name": "infra", "stable_id": "%3" },
      "exit_code": 0,
      "redacted": 0,
      "elapsed": "0.2s",
      "report": "/tmp/tb-reports/tb-<nonce>.json"
    },
    "report_file": {
      "_doc": "Read or Grep this path for the full payload, including the bulky fields the summary dropped. Files older than 1h are swept.",
      "contains": "the exact default_json object for that command"
    }
  }
}
```

- [ ] **Step 2: Rewrite SKILL.md**

Apply these edits to `plugin/skills/tmux-bridge/SKILL.md`:

**(a)** Replace the `tb run` situational row (line 19) and `tb send`/`tb read` rows to stop centering `run`, and add the report flag note. In the "Choosing a command" table, change the run row and add a report row:

```markdown
| Run a shell command and capture output + exit code | `tb run <name> "<cmd>"` (sync) or `tb start`/`tb await` (long) |
| Send a keystroke/line to a REPL/TUI/prompt (returns the pre-send screen) | `tb send <name> "<text>"` |
| Keep a large result out of context | add `--report` to any command, then Read/Grep the `report` path |
```

**(b)** In the Command reference table, replace the `tb send` and `tb read` rows:

```markdown
| `tb send <name> "<text>"` | Send literal text, no command-capture. Returns `before`: the ANSI-stripped pane screen captured *immediately before* the text was sent — check it to confirm the pane is in the state you expect (no surprise dialog) before driving further. For REPLs/TUIs/interactive prompts. |
| `tb read <name> [--lines N]` | Read current pane contents on demand. `tb run` returns command output already; `tb send` now returns the pre-send screen — reach for `read` when you need the *current* screen after interaction. |
```

**(c)** Add a new subsection after the Command reference table:

```markdown
## Keeping results out of context: `--report`

Any output-bearing command (`run`, `read`, `find`, `status`, `list`, `send`, `poll`, `await`, `cancel`) accepts `--report`. With it, tb writes the full JSON to a `$TMPDIR/tb-reports/*.json` file and returns a compact summary: decision scalars (`status`, `exit_code`, `handle`, `pane`, `elapsed`) stay inline, and a `report` field gives the file path. Read or Grep that file for the bulky parts (`diff`, `before`, `output`, …).

The report format is documented in @report-structure.json — read it once so you never jq-probe to discover field names.

Reports older than 1 hour are swept automatically.
```

**(d)** Add one rule to "Core rules" (after rule 5):

```markdown
6. **Prefer `--report` over piping/redirecting tb.** Don't reach for `tb … | grep/jq` or `tb … > file`: a wrong filter loses the output and forces re-running the command **in a live pane** (side effects!). Use `--report`, then Read/Grep the report file. (Capturing an async handle — `HANDLE=$(tb start … --plain)` — is fine; it's piping a command's *output* that's the trap.)
```

(Renumber the existing rules 6–8 to 7–9.) This is guidance, not enforced — the enforcement hook is deferred (see STATUS at top).

**(e)** Replace the "Workflows" section's opening examples with explicit **sync vs async** guidance, including the sudo case:

```markdown
## Sync vs async: pick by whether you must wait on something external

**Sync (`tb run`)** — the command runs to completion on its own. You block, you get `diff` + `exit_code`.

```bash
tb status infra                       # kind: shell
tb run infra "systemctl is-active nginx"   # → {"diff":"active","exit_code":0}
```

**Async (`tb start` → `tb await`/`tb poll`)** — use when completion depends on something you don't control inline: a long build, OR a human action in the pane.

Long build:

```bash
HANDLE=$(tb start build "cargo build --release" --plain)
# … you are notified on completion …
tb await "$HANDLE"                    # → {"diff":"…Finished","exit_code":0}
```

Command that will pause for a sudo/password prompt — async is smarter than `run` here. `tb start` fires it and returns; the user types the password in their own pane; your `await` returns once the command actually finishes:

```bash
tb status remote                      # kind: ssh, ssh: deploy@web01
HANDLE=$(tb start remote "sudo systemctl restart nginx" --plain)
# The user sees the sudo prompt in the pane and types their password.
tb await "$HANDLE" --timeout 120      # returns when the command completes
```

If you have the password in the vault, send it instead of waiting on the human:

```bash
HANDLE=$(tb start remote "sudo systemctl restart nginx" --plain)
tb read remote --lines 5              # confirm the password prompt is showing
tb vault send sudo-pw remote          # pipe the stored secret to the prompt
tb await "$HANDLE"
```
```

- [ ] **Step 3: Verify the skill references resolve**

Run: `ls plugin/skills/tmux-bridge/report-structure.json`
Expected: file exists (the `@report-structure.json` link resolves relative to SKILL.md).

Manually re-read SKILL.md top-to-bottom: confirm no remaining row sells `tb run` as the universal default, the two new rules are present, and rule numbering is sequential.

- [ ] **Step 4: Commit**

```bash
git add plugin/skills/tmux-bridge/SKILL.md plugin/skills/tmux-bridge/report-structure.json
git commit -m "docs(skill): document send before, --report + report-structure, no-pipe rule, sync/async examples"
```

---

## Task 9: bump plugin version + final build/test sweep

**Files:**
- Modify: `plugin/.claude-plugin/plugin.json:3` (version)

- [ ] **Step 1: Bump the version**

The binary ships via GitHub Releases keyed on `plugin.json` version (see `hooks/ensure-binary.sh`). Bump minor:

```json
  "version": "2.1.0",
```

- [ ] **Step 2: Full test sweep**

Run: `cd src/cli && cargo test -p tb-core`
Expected: PASS (report + output unit tests).
Run: `shellspec spec/block_raw_tmux_spec.sh`
Expected: PASS.
Run: `cd ~/ws/claude/bashlog && shellspec spec/config_spec.sh`
Expected: PASS.
Run (Docker host): `cd src/cli && cargo test -p tb test_send test_report`
Expected: PASS.

- [ ] **Step 3: Commit**

```bash
git add plugin/.claude-plugin/plugin.json
git commit -m "chore(plugin): bump to 2.1.0 for send-before + --report"
```

---

## Self-Review

**Spec coverage:**
- "send captures pre-send state, returned in output" → Task 3 (`before`, default-on). ✓
- "--report writes to temp file, returns small json with report field to grep" → Tasks 1, 2, 4, 5. ✓
- "agent understands report format beforehand via @report-structure.json" → Task 8 Step 1 + link. ✓
- "bashlog ignore list so it doesn't munge tb" → Task 7 (allowlist only). ✓
- "skill: discourage pipes/redirects around tb" → Task 8 rule 6 (soft guidance; hook enforcement DEFERRED — see STATUS). ✓
- "skill: sync and async examples incl. sudo prompt async" → Task 8 Step 2(e). ✓
- "enforce no-pipe/redirect as a hook" → DEFERRED (Task 6 parked; needs design — hook + bashlog are symptom-patching the Bash-channel issue). ◻
- Decision scalars stay inline under --report → Task 2 `BULKY_KEYS` denylist + Task 5 assertion. ✓
- Report file in `$TMPDIR` + gc → Task 1 (`reports_dir` via `temp_dir`, TTL sweep). ✓

**Placeholder scan:** No TBD/"handle edge cases"/"similar to". The earlier `touch`/`date` mtime hack is gone — Task 1 now uses the `filetime` dev-dep directly (Codex SF4). ✓

**Codex review incorporated:** BLOCKER 5 (write-failure → inline fallback, Tasks 1+2); SF3 (capture `before` only on JSON path, Task 3); SF4 (`filetime`, Task 1); SF5 (`create_new`, Task 1); SF6 (gc only `tb-*.json`, Task 1); SF7 (file-level checks in Task 1 unit tests + wiring/fallback note in Task 5). Hook blockers 1–4 → Task 6 DEFERRED. Confirmations (emit compiles, serde keys match `BULKY_KEYS`, `capture_pane(&PaneId, u32)` signature) needed no change. Declined: NIT 2 (non-object fallback — all responses are structs), NIT 3 (`list --report` inline counts — defer).

**Type consistency:**
- `output::emit<T: Serialize>(&T, bool)` — signature identical across all call sites. ✓
- `BULKY_KEYS` strings (`before/after/diff/output/screen/panes/matches`) match the actual serde field names in `output.rs` structs (`ReadResponse.output`, `StatusResponse.screen`, `ListResponse.panes`, `FindResponse.matches`, `RunResponse.diff/before/after`, `SendResponse.before`). ✓
- `commands::*::run` each gain exactly one trailing `report: bool`; dispatch passes `cli.report`. ✓
- `SendResponse.before: String` (non-optional, always serialized) — matches Task 3 test `json["before"].is_string()`. ✓

**Deferred enforcement logged:** the no-pipe/redirect *enforcement* hook is parked (Task 6). With it gone, the no-pipe rule is documentation only; the sole mechanical brake is bashlog's unconditional stripping of `| grep/tail/head/wc`. The open design question — should tb's output/enforcement ride the Bash channel at all, or move to a structured tool channel — is the "needs more thought" item this plan explicitly does not resolve.

---

## Execution Handoff

Plan complete. Two execution options:

1. **Subagent-Driven (recommended)** — fresh subagent per task, review between tasks.
2. **Inline Execution** — execute tasks in this session with checkpoints.

Note: Task 6 (enforcement hook) is DEFERRED — skip it. Tasks 5 and the `test_send`/`test_report` integration steps require a Docker host (the `docker_tb_test` harness). Unit tests (Tasks 1–2) and the bashlog shellspec (Task 7) run without Docker.
