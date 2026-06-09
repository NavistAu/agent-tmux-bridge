# tb Phase 6 — Plan 1 of 3: Core exit-code mechanism

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give `tb run`/`start`/`poll`/`await`/`cancel` a real exit code and clean output: detect the pane type, capture exit codes for shell panes via a durable pipe-pane sentinel, degrade non-shell panes to diff-only with `exit_code: null`, and stop dumping 500-line before/after scrollback by default.

**Architecture:** Add a pure `pane_kind` classifier and a pure `sentinel` module (wrapper build / exit parse / strip). `capture::run_command` and the async handle path branch on pane kind: shell/ssh → sentinel runner (pipe-pane temp file as the durable completion+exit detector, `capture-pane` diff as the output); repl/tui/unknown → existing stabilization diff with no exit code. Responses gain `exit_code`; `before`/`after` move behind a global `--verbose` flag. Shell *integration* (the invisible, no-marker path) is Plan 2 — Plan 1 uses the sentinel for all shells.

**Tech Stack:** Rust 2024, workspace at `src/cli` (crates `tb`, `tb-core`, `tb-vault`); `serde`/`serde_json`; tmux via `tb_core::tmux`; tests with `cargo test` (+ Docker integration harness already present). mise provides the toolchain (`cargo`, `rustc` on PATH).

**Spec:** `docs/superpowers/specs/2026-06-09-tb-phase6-design.md` (§1 detection, §3 sentinel, §2a handle state, §5 lean output).

---

## File structure

| File | Responsibility | Action |
|---|---|---|
| `src/cli/crates/tb-core/src/pane_kind.rs` | `PaneKind` enum, `normalize_cmd`, `classify`, `detect_full` | Create |
| `src/cli/crates/tb-core/src/sentinel.rs` | `ShellSyntax`, `build_sentinel`, `find_exit`, `strip_sentinel` | Create |
| `src/cli/crates/tb-core/src/lib.rs` | register the two new modules | Modify |
| `src/cli/crates/tb-core/src/error.rs` | add `UnsupportedCommand` variant | Modify |
| `src/cli/crates/tb-core/src/handle.rs` | `CaptureStrategy` enum + new persisted `Handle` fields | Modify |
| `src/cli/crates/tb-core/src/capture.rs` | `RunResult.exit_code`, `run_sentinel`, branch `run_command`/async on kind | Modify |
| `src/cli/crates/tb-core/src/output.rs` | `exit_code` on Run/Poll/Cancel; `before`/`after` optional | Modify |
| `src/cli/crates/tb/src/main.rs` | global `--verbose`; pass to commands | Modify |
| `src/cli/crates/tb/src/commands/{run,poll,await_cmd,cancel}.rs` | set `exit_code`; gate before/after on verbose | Modify |
| `src/cli/crates/tb/tests/integration/{test_run,test_async}.rs` | exit-code + lean-output + sentinel assertions | Modify |

---

## Task 1: PaneKind classification (pure)

**Files:**
- Create: `src/cli/crates/tb-core/src/pane_kind.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs`

- [ ] **Step 1: Create `pane_kind.rs` with the enum + pure classifier**

```rust
use crate::error::Result;
use crate::pane_id::PaneId;
use crate::tmux;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaneKind {
    Shell,
    Ssh,
    Repl,
    Tui,
    Unknown,
}

const SHELLS: &[&str] = &["zsh", "bash", "sh", "dash", "fish", "ksh"];
const SSH_CMDS: &[&str] = &["ssh", "mosh", "mosh-client", "sshd", "autossh"];
const REPLS: &[&str] = &[
    "python", "python3", "node", "irb", "ipython", "psql", "ghci", "ruby", "lua",
];

/// Normalize `pane_current_command` for matching: strip a leading `-`
/// (login shells like `-zsh`) and any trailing version suffix
/// (`python3.12` -> `python3`).
pub fn normalize_cmd(cmd: &str) -> String {
    let c = cmd.trim().trim_start_matches('-');
    match c.split_once('.') {
        Some((stem, _)) => stem.to_string(),
        None => c.to_string(),
    }
}

/// Classify a pane from its foreground command and screen flags.
/// Precedence: tui > ssh > shell > repl > unknown.
pub fn classify(cmd: &str, alternate_on: bool, pane_in_mode: bool) -> PaneKind {
    if alternate_on || pane_in_mode {
        return PaneKind::Tui;
    }
    let n = normalize_cmd(cmd);
    if SSH_CMDS.contains(&n.as_str()) {
        return PaneKind::Ssh;
    }
    if SHELLS.contains(&n.as_str()) {
        return PaneKind::Shell;
    }
    if REPLS.contains(&n.as_str()) {
        return PaneKind::Repl;
    }
    PaneKind::Unknown
}

/// Parse the `cmd|alt|mode` line produced by `detect_full`'s tmux query.
fn parse_detect_fields(raw: &str) -> (String, bool, bool) {
    let parts: Vec<&str> = raw.trim().split('|').collect();
    let cmd = parts.first().copied().unwrap_or("").to_string();
    let alt = parts.get(1).copied().unwrap_or("0") == "1";
    let mode = parts.get(2).copied().unwrap_or("0") == "1";
    (cmd, alt, mode)
}

/// Read the pane's foreground command + screen flags and classify.
/// Returns `(kind, normalized_command)` — the command is needed by callers
/// to pick shell syntax (fish vs POSIX).
pub fn detect_full(pane: &PaneId) -> Result<(PaneKind, String)> {
    let raw = tmux::tmux_cmd(&[
        "display-message",
        "-t",
        pane.as_str(),
        "-p",
        "#{pane_current_command}|#{alternate_on}|#{pane_in_mode}",
    ])?;
    let (cmd, alt, mode) = parse_detect_fields(&raw);
    Ok((classify(&cmd, alt, mode), normalize_cmd(&cmd)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tui_beats_ssh() {
        assert_eq!(classify("ssh", true, false), PaneKind::Tui);
        assert_eq!(classify("bash", false, true), PaneKind::Tui);
    }

    #[test]
    fn ssh_then_shell_then_repl() {
        assert_eq!(classify("ssh", false, false), PaneKind::Ssh);
        assert_eq!(classify("bash", false, false), PaneKind::Shell);
        assert_eq!(classify("python", false, false), PaneKind::Repl);
    }

    #[test]
    fn login_shell_normalizes() {
        assert_eq!(classify("-zsh", false, false), PaneKind::Shell);
    }

    #[test]
    fn versioned_repl_normalizes() {
        assert_eq!(normalize_cmd("python3.12"), "python3");
        assert_eq!(classify("python3.12", false, false), PaneKind::Repl);
    }

    #[test]
    fn unknown_for_wrappers() {
        assert_eq!(classify("sudo", false, false), PaneKind::Unknown);
        assert_eq!(classify("script", false, false), PaneKind::Unknown);
    }

    #[test]
    fn parse_fields_handles_missing() {
        assert_eq!(parse_detect_fields("bash|1|0"), ("bash".into(), true, false));
        assert_eq!(parse_detect_fields("bash"), ("bash".into(), false, false));
    }
}
```

- [ ] **Step 2: Register the module in `lib.rs`**

Add alongside the other `pub mod` lines in `src/cli/crates/tb-core/src/lib.rs`:

```rust
pub mod pane_kind;
```

- [ ] **Step 3: Run the unit tests, expect PASS**

Run: `cargo test -p tb-core pane_kind`
Expected: the 6 `pane_kind::tests` pass.

- [ ] **Step 4: Commit**

```bash
git add src/cli/crates/tb-core/src/pane_kind.rs src/cli/crates/tb-core/src/lib.rs
git commit -m "feat(tb-core): pane-type classification (tui>ssh>shell>repl>unknown)"
```

---

## Task 2: Sentinel module (pure)

**Files:**
- Create: `src/cli/crates/tb-core/src/sentinel.rs`
- Modify: `src/cli/crates/tb-core/src/lib.rs`
- Modify: `src/cli/crates/tb-core/src/error.rs`

- [ ] **Step 1: Add the `UnsupportedCommand` error variant**

In `src/cli/crates/tb-core/src/error.rs`, add to the `TcbError` enum (match the existing `#[error(...)]` style):

```rust
    #[error("unsupported command form: {0}")]
    UnsupportedCommand(String),
```

- [ ] **Step 2: Create `sentinel.rs`**

```rust
use crate::error::{Result, TcbError};

/// Shell syntax for the sentinel wrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellSyntax {
    /// bash / zsh / sh / dash / ksh — `$?`
    Posix,
    /// fish — `$status`
    Fish,
}

/// Reject command forms the sentinel cannot wrap correctly.
fn reject_unsupported(cmd: &str) -> Result<()> {
    let t = cmd.trim();
    // Trailing single `&` backgrounds the command; printf would run with the
    // wrong (immediate) status. `&&` is fine.
    if t.ends_with('&') && !t.ends_with("&&") {
        return Err(TcbError::UnsupportedCommand(
            "background commands ending in '&' are not supported by run; use start or send"
                .to_string(),
        ));
    }
    // `exec` replaces the shell process; the sentinel would never print.
    let first = t.split_whitespace().next().unwrap_or("");
    if first == "exec" {
        return Err(TcbError::UnsupportedCommand(
            "'exec' replaces the shell; the exit sentinel cannot run after it".to_string(),
        ));
    }
    Ok(())
}

/// Build the sentinel-wrapped command line. The command runs, its status is
/// captured immediately, then a printable-ASCII `TB_EXIT:<rc>:<nonce>` line is
/// printed for tb to find. `nonce` correlates this command's sentinel.
pub fn build_sentinel(cmd: &str, syntax: ShellSyntax, nonce: &str) -> Result<String> {
    reject_unsupported(cmd)?;
    Ok(match syntax {
        ShellSyntax::Posix => format!(
            "{{ {cmd} ; }} ; __tb_rc=$? ; printf '\\nTB_EXIT:%d:{nonce}\\n' \"$__tb_rc\""
        ),
        ShellSyntax::Fish => format!(
            "begin; {cmd}; end; set __tb_rc $status; printf '\\nTB_EXIT:%d:{nonce}\\n' $__tb_rc"
        ),
    })
}

/// Find the exit code from a captured blob, matching only our nonce.
pub fn find_exit(blob: &str, nonce: &str) -> Option<i32> {
    for line in blob.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("TB_EXIT:") {
            let mut it = rest.splitn(2, ':');
            let code = it.next()?;
            let n = it.next()?;
            if n == nonce {
                if let Ok(c) = code.parse::<i32>() {
                    return Some(c);
                }
            }
        }
    }
    None
}

/// Remove sentinel noise from a diff: any line mentioning the nonce — that is
/// both the echoed wrapper command (contains the format string `...:{nonce}`)
/// and the printed `TB_EXIT:<rc>:{nonce}` output line.
pub fn strip_sentinel(diff: &str, nonce: &str) -> String {
    diff.lines()
        .filter(|l| !l.contains(nonce))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_wrapper_shape() {
        let w = build_sentinel("ls -l", ShellSyntax::Posix, "abc").unwrap();
        assert!(w.starts_with("{ ls -l ; } ; __tb_rc=$?"));
        assert!(w.contains("TB_EXIT:%d:abc"));
        assert!(w.contains("\"$__tb_rc\""));
    }

    #[test]
    fn fish_wrapper_uses_status() {
        let w = build_sentinel("ls", ShellSyntax::Fish, "xy").unwrap();
        assert!(w.contains("set __tb_rc $status"));
        assert!(w.contains("$__tb_rc"));
    }

    #[test]
    fn refuses_background_and_exec() {
        assert!(build_sentinel("sleep 5 &", ShellSyntax::Posix, "n").is_err());
        assert!(build_sentinel("exec bash", ShellSyntax::Posix, "n").is_err());
        // && is allowed
        assert!(build_sentinel("a && b", ShellSyntax::Posix, "n").is_ok());
    }

    #[test]
    fn find_exit_matches_nonce_only() {
        let blob = "some output\nTB_EXIT:1:other\nTB_EXIT:7:mine\n";
        assert_eq!(find_exit(blob, "mine"), Some(7));
        assert_eq!(find_exit(blob, "missing"), None);
    }

    #[test]
    fn strip_removes_nonce_lines() {
        let diff = "+real output\n+{ ls ; } ; printf 'TB_EXIT:%d:zz'\n+TB_EXIT:0:zz";
        let out = strip_sentinel(diff, "zz");
        assert_eq!(out, "+real output");
    }
}
```

- [ ] **Step 3: Register the module in `lib.rs`**

Add to `src/cli/crates/tb-core/src/lib.rs`:

```rust
pub mod sentinel;
```

- [ ] **Step 4: Run tests, expect PASS**

Run: `cargo test -p tb-core sentinel`
Expected: 5 `sentinel::tests` pass.

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/sentinel.rs src/cli/crates/tb-core/src/lib.rs src/cli/crates/tb-core/src/error.rs
git commit -m "feat(tb-core): sentinel wrapper build/parse/strip with form refusal"
```

---

## Task 3: CaptureStrategy enum + Handle fields

**Files:**
- Modify: `src/cli/crates/tb-core/src/handle.rs`

- [ ] **Step 1: Add a back-compat serialization test (failing)**

Add to the `tests` module in `handle.rs`:

```rust
    #[test]
    fn test_handle_loads_old_json_without_new_fields() {
        // Old handle JSON (pre-Phase-6) must still deserialize, with new
        // fields defaulting to None/Diff.
        let old = r#"{
            "id":"h1","pane_id":"%0","server_pid":"1","pane_name":null,
            "command":"echo hi","status":"running","started_at":"1.0",
            "before_snapshot":"","diff":null,"elapsed":null
        }"#;
        let h: Handle = serde_json::from_str(old).unwrap();
        assert_eq!(h.capture_strategy, CaptureStrategy::Diff);
        assert_eq!(h.exit_code, None);
        assert_eq!(h.nonce, None);
    }
```

- [ ] **Step 2: Run it, expect FAIL**

Run: `cargo test -p tb-core test_handle_loads_old_json_without_new_fields`
Expected: FAIL — `capture_strategy`/`exit_code`/`nonce` not found on `Handle`.

- [ ] **Step 3: Add the enum and fields**

In `handle.rs`, add the enum near the top (after imports):

```rust
/// How an async handle detects completion and exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CaptureStrategy {
    /// Shell integration: nonce-keyed pane options (Plan 2).
    Integration,
    /// Break-glass sentinel via pipe-pane temp file.
    Sentinel,
    /// No exit code; stabilization diff (non-shell panes).
    #[default]
    Diff,
}
```

Add these fields to the `Handle` struct (after `last_poll_snapshot`), each defaulted for back-compat:

```rust
    #[serde(default)]
    pub pane_kind: Option<crate::pane_kind::PaneKind>,
    #[serde(default)]
    pub capture_strategy: CaptureStrategy,
    /// Correlation nonce for sentinel/integration strategies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
    /// wait-for channel name (integration strategy, Plan 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_channel: Option<String>,
    /// pipe-pane temp file path (sentinel strategy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipe_file: Option<String>,
    /// Exit code, populated on completion (None = unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
```

- [ ] **Step 4: Update the existing `test_handle()` helper**

In the `tests` module, the `test_handle()` constructor must set the new fields. Append to its struct literal (before the closing `}`):

```rust
            pane_kind: None,
            capture_strategy: CaptureStrategy::Diff,
            nonce: None,
            wait_channel: None,
            pipe_file: None,
            exit_code: None,
```

- [ ] **Step 5: Run tests, expect PASS**

Run: `cargo test -p tb-core handle`
Expected: all `handle::tests` pass, including the new back-compat test.

- [ ] **Step 6: Commit**

```bash
git add src/cli/crates/tb-core/src/handle.rs
git commit -m "feat(tb-core): CaptureStrategy + persisted Phase 6 handle fields"
```

---

## Task 4: `RunResult.exit_code` + the pipe-pane sentinel runner

**Files:**
- Modify: `src/cli/crates/tb-core/src/capture.rs`

- [ ] **Step 1: Add `exit_code` to `RunResult`**

In `capture.rs`, add to the `RunResult` struct:

```rust
    pub exit_code: Option<i32>,
```

- [ ] **Step 2: Add the sentinel runner**

Add to `capture.rs` (imports: `use crate::sentinel::{self, ShellSyntax};`, `use std::path::Path;`):

```rust
/// Run a command in a shell pane via the durable sentinel: pipe-pane the pane
/// to a temp file, send the wrapped command, poll the file for the nonce'd
/// exit line. Returns (exit_code, after_capture). Output/diff is computed by
/// the caller from a `capture-pane` before/after; the pipe file is only the
/// completion + exit detector (survives clear/scroll).
fn run_sentinel(
    pane: &PaneId,
    cmd: &str,
    syntax: ShellSyntax,
    nonce: &str,
    timeout: Duration,
) -> Result<(Option<i32>, String)> {
    let wrapped = sentinel::build_sentinel(cmd, syntax, nonce)?;
    let pipe_file = format!("/tmp/tb-pipe-{nonce}");

    // 0600 so transient pre-redaction output isn't world-readable.
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&pipe_file);
    }

    tmux::pipe_pane_start(pane, &pipe_file)?;

    let result = (|| {
        tmux::send_keys(pane, &wrapped, true)?;
        tmux::send_enter(pane)?;

        let start = Instant::now();
        loop {
            if start.elapsed() > timeout {
                return Err(TcbError::Timeout(timeout.as_secs()));
            }
            if !tmux::pane_exists(pane)? {
                return Err(TcbError::CaptureError("pane died during command".into()));
            }
            let content = std::fs::read_to_string(&pipe_file).unwrap_or_default();
            if let Some(code) = sentinel::find_exit(&content, nonce) {
                let after = strip_ansi(&tmux::capture_pane(pane, 500)?);
                return Ok((Some(code), after));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    })();

    // Always tear down the pipe + temp file.
    let _ = tmux::pipe_pane_stop(pane);
    let _ = std::fs::remove_file(Path::new(&pipe_file));
    result
}
```

- [ ] **Step 3: Branch `run_command` on pane kind**

Replace the body of `run_command` with kind-based branching (keep the existing stabilization path for non-shell):

```rust
pub fn run_command(pane: &PaneId, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let before = strip_ansi(&tmux::capture_pane(pane, 500)?);
    let (kind, norm_cmd) = crate::pane_kind::detect_full(pane)?;

    let (after, exit_code) = match kind {
        crate::pane_kind::PaneKind::Shell | crate::pane_kind::PaneKind::Ssh => {
            // ssh: remote shell unknown -> POSIX. local: fish gets fish syntax.
            let syntax = if matches!(kind, crate::pane_kind::PaneKind::Shell) && norm_cmd == "fish" {
                ShellSyntax::Fish
            } else {
                ShellSyntax::Posix
            };
            let nonce = generate_seq_id();
            let (code, after_raw) = run_sentinel(pane, cmd, syntax, &nonce, timeout)?;
            let diff_raw = compute_diff(&before, &after_raw);
            let after_clean = sentinel::strip_sentinel(&diff_raw, &nonce);
            // We return the (stripped) diff via `after` recomputation below;
            // stash the stripped diff directly.
            return Ok(RunResult {
                command: cmd.to_string(),
                before,
                after: after_raw,
                diff: after_clean,
                pane_current_command: get_pane_command(pane)?,
                exit_code: code,
            });
        }
        _ => {
            // repl / tui / unknown: send verbatim, stabilize, no exit code.
            tmux::send_keys(pane, cmd, true)?;
            tmux::send_enter(pane)?;
            let after = wait_for_stabilization(pane, timeout)?;
            (after, None)
        }
    };

    let diff = compute_diff(&before, &after);
    Ok(RunResult {
        command: cmd.to_string(),
        before,
        after,
        diff,
        pane_current_command: get_pane_command(pane)?,
        exit_code,
    })
}
```

- [ ] **Step 4: Build, expect compile success**

Run: `cargo build -p tb-core`
Expected: compiles. Fix any `RunResult` construction sites the compiler flags (e.g. `start_command` if it builds a `RunResult` — it does not; it builds a `Handle`).

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tb-core/src/capture.rs
git commit -m "feat(tb-core): pipe-pane sentinel runner; run_command branches on pane kind"
```

---

## Task 5: Async handle — sentinel strategy in start/poll/await/cancel

**Files:**
- Modify: `src/cli/crates/tb-core/src/capture.rs`

- [ ] **Step 1: Set strategy + start the pipe in `start_command`**

Replace `start_command` so shell/ssh panes use the sentinel (pipe-pane + wrapped command) and persist the new fields:

```rust
pub fn start_command(pane: &PaneId, pane_name: Option<&str>, cmd: &str) -> Result<Handle> {
    let before = strip_ansi(&tmux::capture_pane(pane, 500)?);
    let (kind, norm_cmd) = crate::pane_kind::detect_full(pane)?;
    let id = generate_seq_id();
    let server_pid = tmux::server_pid()?;

    let (strategy, nonce, pipe_file) = match kind {
        crate::pane_kind::PaneKind::Shell | crate::pane_kind::PaneKind::Ssh => {
            let syntax = if matches!(kind, crate::pane_kind::PaneKind::Shell) && norm_cmd == "fish" {
                ShellSyntax::Fish
            } else {
                ShellSyntax::Posix
            };
            let nonce = generate_seq_id();
            let pipe_file = format!("/tmp/tb-pipe-{nonce}");
            {
                use std::os::unix::fs::OpenOptionsExt;
                let _ = std::fs::OpenOptions::new()
                    .create(true).truncate(true).write(true).mode(0o600)
                    .open(&pipe_file);
            }
            tmux::pipe_pane_start(pane, &pipe_file)?;
            let wrapped = sentinel::build_sentinel(cmd, syntax, &nonce)?;
            tmux::send_keys(pane, &wrapped, true)?;
            tmux::send_enter(pane)?;
            (CaptureStrategy::Sentinel, Some(nonce), Some(pipe_file))
        }
        _ => {
            tmux::send_keys(pane, cmd, true)?;
            tmux::send_enter(pane)?;
            (CaptureStrategy::Diff, None, None)
        }
    };

    let handle = Handle {
        id,
        pane_id: pane.clone(),
        server_pid,
        pane_name: pane_name.map(|s| s.to_string()),
        command: cmd.to_string(),
        status: "running".to_string(),
        started_at: timestamp_now(),
        before_snapshot: before,
        diff: None,
        elapsed: None,
        last_poll_snapshot: None,
        pane_kind: Some(kind),
        capture_strategy: strategy,
        nonce,
        wait_channel: None,
        pipe_file,
        exit_code: None,
    };
    handle.save()?;
    Ok(handle)
}
```

Add `use crate::handle::CaptureStrategy;` to the imports if not present.

- [ ] **Step 2: Branch `poll_handle` on strategy**

In `poll_handle`, after the `pane_exists` dead-pane check, replace the single capture/diff body with:

```rust
    let current = strip_ansi(&tmux::capture_pane(&handle.pane_id, 500)?);

    match handle.capture_strategy {
        CaptureStrategy::Sentinel => {
            let nonce = handle.nonce.clone().unwrap_or_default();
            let pipe = handle.pipe_file.clone().unwrap_or_default();
            let content = std::fs::read_to_string(&pipe).unwrap_or_default();
            if let Some(code) = crate::sentinel::find_exit(&content, &nonce) {
                let diff_raw = compute_diff(&handle.before_snapshot, &current);
                handle.diff = Some(crate::sentinel::strip_sentinel(&diff_raw, &nonce));
                handle.exit_code = Some(code);
                handle.status = "completed".to_string();
                handle.elapsed = Some(handle.compute_elapsed());
                let _ = tmux::pipe_pane_stop(&handle.pane_id);
                let _ = std::fs::remove_file(&pipe);
            } else {
                handle.diff = Some(crate::sentinel::strip_sentinel(
                    &compute_diff(&handle.before_snapshot, &current),
                    &nonce,
                ));
            }
        }
        _ => {
            // Diff strategy: existing stabilization logic, no exit code.
            handle.diff = Some(compute_diff(&handle.before_snapshot, &current));
            if current != handle.before_snapshot {
                if let Some(ref last) = handle.last_poll_snapshot {
                    if &current == last {
                        handle.status = "completed".to_string();
                        handle.elapsed = Some(handle.compute_elapsed());
                    }
                }
            }
            handle.last_poll_snapshot = Some(current);
        }
    }

    handle.save()?;
    Ok(())
```

- [ ] **Step 3: Branch `await_handle` on strategy**

Replace `await_handle` body:

```rust
pub fn await_handle(handle: &mut Handle, timeout: Duration) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

    match handle.capture_strategy {
        CaptureStrategy::Sentinel => {
            let nonce = handle.nonce.clone().unwrap_or_default();
            let pipe = handle.pipe_file.clone().unwrap_or_default();
            let start = Instant::now();
            loop {
                if start.elapsed() > timeout {
                    let _ = tmux::pipe_pane_stop(&handle.pane_id);
                    return Err(TcbError::Timeout(timeout.as_secs()));
                }
                if !tmux::pane_exists(&handle.pane_id)? {
                    handle.status = "pane_dead".to_string();
                    break;
                }
                let content = std::fs::read_to_string(&pipe).unwrap_or_default();
                if let Some(code) = crate::sentinel::find_exit(&content, &nonce) {
                    let after = strip_ansi(&tmux::capture_pane(&handle.pane_id, 500)?);
                    let diff_raw = compute_diff(&handle.before_snapshot, &after);
                    handle.diff = Some(crate::sentinel::strip_sentinel(&diff_raw, &nonce));
                    handle.exit_code = Some(code);
                    handle.status = "completed".to_string();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = tmux::pipe_pane_stop(&handle.pane_id);
            let _ = std::fs::remove_file(&pipe);
        }
        _ => {
            let after = wait_for_stabilization(&handle.pane_id, timeout)?;
            handle.diff = Some(compute_diff(&handle.before_snapshot, &after));
            handle.status = "completed".to_string();
        }
    }

    handle.elapsed = Some(handle.compute_elapsed());
    handle.save()?;
    Ok(())
}
```

- [ ] **Step 4: Clean up the pipe in `cancel_handle`**

At the start of `cancel_handle` (after the `status != "running"` guard), add sentinel teardown:

```rust
    if handle.capture_strategy == CaptureStrategy::Sentinel {
        let _ = tmux::pipe_pane_stop(&handle.pane_id);
        if let Some(ref pipe) = handle.pipe_file {
            let _ = std::fs::remove_file(pipe);
        }
    }
```

- [ ] **Step 5: Build, expect success**

Run: `cargo build -p tb-core`
Expected: compiles.

- [ ] **Step 6: Commit**

```bash
git add src/cli/crates/tb-core/src/capture.rs
git commit -m "feat(tb-core): async sentinel strategy in start/poll/await/cancel"
```

---

## Task 6: Response shapes — `exit_code` + optional before/after

**Files:**
- Modify: `src/cli/crates/tb-core/src/output.rs`

- [ ] **Step 1: Make `RunResponse` carry exit_code and optional capture**

In `output.rs`, change `RunResponse` to:

```rust
#[derive(Debug, Serialize)]
pub struct RunResponse {
    pub status: String,
    pub command: String,
    pub pane: PaneInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    pub diff: String,
    pub exit_code: Option<i32>,
    pub redacted: u32,
    pub elapsed: String,
}
```

- [ ] **Step 2: Add `exit_code` to `PollResponse` and `CancelResponse`**

`PollResponse` — add `pub exit_code: Option<i32>,` (after `diff`). `CancelResponse` — add `pub exit_code: Option<i32>,` (after `diff`).

- [ ] **Step 3: Build (will fail at call sites — expected)**

Run: `cargo build -p tb`
Expected: FAIL — `run.rs`/`await_cmd.rs`/`poll.rs`/`cancel.rs` construct these structs without the new fields and still pass `before`/`after` as `String`. Fixed in Task 7.

- [ ] **Step 4: Commit the struct change**

```bash
git add src/cli/crates/tb-core/src/output.rs
git commit -m "feat(tb-core): exit_code on Run/Poll/Cancel responses; optional before/after"
```

---

## Task 7: CLI wiring — `--verbose` and exit_code at the command layer

**Files:**
- Modify: `src/cli/crates/tb/src/main.rs`
- Modify: `src/cli/crates/tb/src/commands/run.rs`
- Modify: `src/cli/crates/tb/src/commands/await_cmd.rs`
- Modify: `src/cli/crates/tb/src/commands/poll.rs`
- Modify: `src/cli/crates/tb/src/commands/cancel.rs`

- [ ] **Step 1: Add the global `--verbose` flag**

In `main.rs`, add to the `Cli` struct (next to `plain`/`force`):

```rust
    /// Include full before/after pane capture + mechanism detail (debugging)
    #[arg(long, global = true)]
    verbose: bool,
```

- [ ] **Step 2: Thread `verbose` into the run/poll/await/cancel dispatch**

In `main.rs`'s `match cli.command`, update the four arms to pass `cli.verbose`:

```rust
        Commands::Run { target, command, timeout } =>
            commands::run::run(&target, &command, timeout, cli.force, cli.plain, cli.verbose),
        Commands::Poll { handle } => commands::poll::run(&handle, cli.plain, cli.verbose),
        Commands::Await { handle, timeout } =>
            commands::await_cmd::run(&handle, timeout, cli.plain, cli.verbose),
        Commands::Cancel { handle } => commands::cancel::run(&handle, cli.plain, cli.verbose),
```

- [ ] **Step 3: Update `run.rs`**

Replace the body of `commands/run.rs`:

```rust
use std::time::{Duration, Instant};
use tb_core::capture;
use tb_core::output::{print_json, RunResponse};
use tb_core::pane;

pub fn run(target: &str, command: &str, timeout: u64, force: bool, plain: bool, verbose: bool) {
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
        print_json(&RunResponse {
            status: "completed".to_string(),
            command: result.command,
            pane: info,
            before: if verbose { Some(result.before) } else { None },
            after: if verbose { Some(result.after) } else { None },
            diff,
            exit_code: result.exit_code,
            redacted: redacted_count,
            elapsed,
        });
    }
}
```

- [ ] **Step 4: Update `await_cmd.rs`**

Change the signature to `pub fn run(handle_id: &str, timeout: u64, plain: bool, verbose: bool)` and the `RunResponse` construction:

```rust
        print_json(&RunResponse {
            status: handle.status,
            command: handle.command,
            pane: pane_info,
            before: if verbose { Some(handle.before_snapshot) } else { None },
            after: None,
            diff,
            exit_code: handle.exit_code,
            redacted: redacted_count,
            elapsed: handle.elapsed.unwrap_or_default(),
        });
```

(Note: `handle.before_snapshot` is moved into `before` only in the verbose branch; in the non-verbose branch it is dropped. If the borrow checker complains because `handle.command`/`handle.exit_code` are read after, read `exit_code` into a local `let ec = handle.exit_code;` before constructing.)

- [ ] **Step 5: Update `poll.rs`**

Change signature to `pub fn run(handle_id: &str, plain: bool, verbose: bool)`. In the `PollResponse` construction add `exit_code: handle.exit_code,` after `diff`. (`verbose` is accepted for interface symmetry; poll has no before/after to gate, so it is unused for now — prefix `_verbose` to silence the warning, or omit from poll if you prefer; keep the signature change so `main.rs` compiles.)

To keep it simple, accept and ignore: `pub fn run(handle_id: &str, plain: bool, _verbose: bool)`.

- [ ] **Step 6: Update `cancel.rs`**

Change signature to `pub fn run(handle_id: &str, plain: bool, _verbose: bool)`. In the `CancelResponse` construction add `exit_code: handle.exit_code,` after `diff`.

- [ ] **Step 7: Build, expect success**

Run: `cargo build -p tb`
Expected: compiles cleanly.

- [ ] **Step 8: Commit**

```bash
git add src/cli/crates/tb/src/main.rs src/cli/crates/tb/src/commands/
git commit -m "feat(tb): --verbose flag; exit_code surfaced; before/after gated to verbose"
```

---

## Task 8: Integration tests — exit codes, lean output, non-shell fallback

**Files:**
- Modify: `src/cli/crates/tb/tests/integration/test_run.rs`
- Modify: `src/cli/crates/tb/tests/integration/test_async.rs`

> These run against a real tmux (the existing integration harness). Follow the existing helper patterns in each file (pane setup, JSON parse). Add the cases below.

- [ ] **Step 1: `tb run "false"` returns exit_code 1, lean output**

Add to `test_run.rs` (mirror the existing test's pane-setup boilerplate):

```rust
#[test]
fn run_reports_exit_code_and_omits_before_after() {
    let pane = setup_marked_bash_pane("rc_test"); // existing-style helper
    let out = run_tb(&["run", "rc_test", "false"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["exit_code"], 1);
    assert!(v.get("before").is_none(), "before must be absent by default");
    assert!(v.get("after").is_none(), "after must be absent by default");
    assert!(v["diff"].as_str().unwrap().find("TB_EXIT").is_none(),
        "sentinel must be stripped from diff");
    teardown(pane);
}

#[test]
fn run_verbose_includes_before_after() {
    let pane = setup_marked_bash_pane("rc_v");
    let out = run_tb(&["--verbose", "run", "rc_v", "true"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(v.get("before").is_some());
    assert!(v.get("after").is_some());
    teardown(pane);
}
```

- [ ] **Step 2: non-shell pane → exit_code null**

```rust
#[test]
fn run_on_repl_pane_has_null_exit_code() {
    let pane = setup_marked_python_pane("repl_test"); // launches python3 in the pane
    let out = run_tb(&["run", "repl_test", "1 + 1"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(v["exit_code"].is_null());
    teardown(pane);
}
```

- [ ] **Step 3: async exit code + missed-edge durability**

Add to `test_async.rs`:

```rust
#[test]
fn start_await_reports_exit_code() {
    let pane = setup_marked_bash_pane("async_rc");
    let handle = run_tb(&["start", "async_rc", "false"]).trim().to_string();
    // Let it finish BEFORE awaiting — proves pipe-file durability, not a race.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let out = run_tb(&["await", &handle]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["exit_code"], 1);
    teardown(pane);
}
```

- [ ] **Step 4: Run the integration suite**

Run: `cargo test -p tb --test integration -- run_reports_exit_code run_verbose run_on_repl start_await`
Expected: PASS (requires tmux available; the harness provides it).

- [ ] **Step 5: Full test sweep + commit**

Run: `cargo test --workspace`
Expected: all green.

```bash
git add src/cli/crates/tb/tests/integration/
git commit -m "test(tb): exit-code, lean-output, non-shell, and async-durability integration tests"
```

---

## Self-review (run before handing off)

- **Spec coverage:** §1 detection → Task 1; §3 sentinel + pipe-pane durability → Tasks 2,4,5; §2a handle state → Task 3,5; §5 lean per-command output → Tasks 6,7. (Integration path §2 / `tb init` §4 / status §6 / SKILL §7 / hook §8 are Plans 2–3.)
- **Types consistent:** `PaneKind`, `CaptureStrategy`, `ShellSyntax`, `RunResult.exit_code`, `find_exit`/`strip_sentinel`/`build_sentinel` names match across Tasks 1–8.
- **No placeholders:** all steps carry real code or exact commands.
- **Known follow-up:** Plan 1 uses the sentinel for *all* shells (local + ssh). Plan 2 adds the integration path and makes it preferred for local shells where `@tb_integrated` is set.
