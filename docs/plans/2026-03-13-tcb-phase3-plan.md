# TCB Phase 3: Async Model

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Add async command execution with `tcb start`, `tcb poll`, `tcb await`, and `tcb cancel`. Implement handle management for tracking async commands across CLI invocations. Rewrite `tcb run` as `start` + `await` internally.

**Architecture:** A new `handle` module in `tcb-core` stores command handles as JSON files in `/tmp/tcb-handles/`. Each handle tracks a running command's state (seq ID, temp files, capture mode, pane info). The `capture` module gains `start_command`, `poll_handle`, `await_handle`, and `cancel_handle` functions. For shell-integration mode, `await` uses `tmux wait-for` with an rc-file safety check for the start→await race condition. For pipe-pane mode, `await` polls for the end marker. `run_command` is reimplemented as `start_command` + `await_handle` + handle cleanup.

**Tech Stack:** Rust (2024 edition), existing deps (clap, serde, serde_json, thiserror), no new crate dependencies

**Design doc:** `docs/plans/2026-03-09-tcb-v2-design.md`

**Phase 3 verification criteria (from design doc):**
- `tcb start test-pane "sleep 5 && echo done"` returns handle immediately
- `tcb poll <handle>` returns `running`
- After 5s, `tcb poll` returns `completed` with output
- `tcb cancel` on running handle sends SIGINT

---

## Project Structure Changes

```
src/cli/
  crates/
    tcb-core/
      src/
        lib.rs              # MODIFY: add pub mod handle;
        handle.rs           # CREATE: Handle struct, storage, lifecycle
        error.rs            # MODIFY: add HandleNotFound variant
        output.rs           # MODIFY: add StartResponse, PollResponse, CancelResponse
        capture.rs          # MODIFY: add start_command, poll_handle, await_handle, cancel_handle; refactor run_command
    tcb/
      src/
        main.rs             # MODIFY: add Start, Poll, Await, Cancel commands
        commands/
          mod.rs            # MODIFY: add pub mod start; poll; await_cmd; cancel;
          start.rs          # CREATE: start command handler
          poll.rs           # CREATE: poll command handler
          await_cmd.rs      # CREATE: await command handler (not "await" — reserved keyword)
          cancel.rs         # CREATE: cancel command handler
          run.rs            # MODIFY: update to pass pane_name to capture::run_command
      tests/
        integration/
          main.rs           # MODIFY: add mod test_start; mod test_async;
          test_start.rs     # CREATE: start + poll integration tests
          test_async.rs     # CREATE: await + cancel integration tests
```

---

## Task 1: Handle Module — Types and File Storage

**Files:**
- Create: `src/cli/crates/tcb-core/src/handle.rs`
- Modify: `src/cli/crates/tcb-core/src/lib.rs`
- Modify: `src/cli/crates/tcb-core/src/error.rs`

**Step 1: Add HandleNotFound error variant**

In `src/cli/crates/tcb-core/src/error.rs`, add to the `TcbError` enum after `CaptureError`:

```rust
    #[error("handle '{0}' not found")]
    HandleNotFound(String),
```

**Step 2: Create handle.rs**

Create `src/cli/crates/tcb-core/src/handle.rs`:

```rust
use crate::error::{Result, TcbError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Directory for handle file storage.
fn handles_dir() -> PathBuf {
    PathBuf::from("/tmp/tcb-handles")
}

/// Async command handle — persisted as JSON in /tmp/tcb-handles/.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Handle {
    pub id: String,
    pub pane_id: String,
    pub pane_name: Option<String>,
    pub command: String,
    /// "shell-integration" or "pipe-pane"
    pub mode: String,
    pub seq_id: String,
    /// "running", "completed", "cancelled", "pane_dead"
    pub status: String,
    /// Epoch seconds as f64 string
    pub started_at: String,
    /// Output temp file path (shell-integration: /tmp/tcb-out-{seq})
    pub output_file: String,
    /// Exit code file (shell-integration only)
    pub rc_file: Option<String>,
    /// Pipe-pane capture file (pipe-pane only)
    pub pipe_file: Option<String>,
    /// Start marker (pipe-pane only)
    pub start_marker: Option<String>,
    /// End marker (pipe-pane only)
    pub end_marker: Option<String>,
    /// tmux wait-for channel (shell-integration only)
    pub channel: Option<String>,
    // --- Result fields (populated on completion) ---
    pub exit_code: Option<i32>,
    pub output: Option<String>,
    pub elapsed: Option<String>,
}

impl Handle {
    /// Save handle to disk as JSON.
    pub fn save(&self) -> Result<()> {
        let dir = handles_dir();
        std::fs::create_dir_all(&dir).map_err(TcbError::Io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok();
        }
        let path = dir.join(format!("{}.json", self.id));
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| TcbError::CaptureError(format!("serialize handle: {e}")))?;
        std::fs::write(&path, json).map_err(TcbError::Io)?;
        Ok(())
    }

    /// Load a handle from disk by ID.
    pub fn load(id: &str) -> Result<Handle> {
        let path = handles_dir().join(format!("{id}.json"));
        let json = std::fs::read_to_string(&path)
            .map_err(|_| TcbError::HandleNotFound(id.to_string()))?;
        serde_json::from_str(&json)
            .map_err(|e| TcbError::CaptureError(format!("deserialize handle: {e}")))
    }

    /// Delete handle file from disk.
    pub fn delete(&self) {
        let path = handles_dir().join(format!("{}.json", self.id));
        std::fs::remove_file(&path).ok();
    }

    /// Remove temp files (output, rc, pipe) but keep the handle file.
    pub fn cleanup_files(&self) {
        std::fs::remove_file(&self.output_file).ok();
        if let Some(ref f) = self.rc_file {
            std::fs::remove_file(f).ok();
        }
        if let Some(ref f) = self.pipe_file {
            std::fs::remove_file(f).ok();
        }
    }

    /// Compute elapsed time from started_at to now.
    pub fn compute_elapsed(&self) -> String {
        use std::time::{SystemTime, UNIX_EPOCH};
        let started: f64 = self.started_at.parse().unwrap_or(0.0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        format!("{:.1}s", now - started)
    }

    /// List all handle IDs currently stored.
    pub fn list_all() -> Result<Vec<String>> {
        let dir = handles_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut ids = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(TcbError::Io)? {
            let entry = entry.map_err(TcbError::Io)?;
            if let Some(name) = entry.path().file_stem() {
                ids.push(name.to_string_lossy().to_string());
            }
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_handle() -> Handle {
        Handle {
            id: "test-handle-123".to_string(),
            pane_id: "main:0.0".to_string(),
            pane_name: Some("infra".to_string()),
            command: "echo hello".to_string(),
            mode: "shell-integration".to_string(),
            seq_id: "abc123".to_string(),
            status: "running".to_string(),
            started_at: "1710000000.0".to_string(),
            output_file: "/tmp/tcb-out-abc123".to_string(),
            rc_file: Some("/tmp/tcb-out-abc123.rc".to_string()),
            pipe_file: None,
            start_marker: None,
            end_marker: None,
            channel: Some("tcb-abc123".to_string()),
            exit_code: None,
            output: None,
            elapsed: None,
        }
    }

    #[test]
    fn test_handle_save_load_delete() {
        let handle = test_handle();
        handle.save().unwrap();

        let loaded = Handle::load(&handle.id).unwrap();
        assert_eq!(loaded.id, handle.id);
        assert_eq!(loaded.pane_id, handle.pane_id);
        assert_eq!(loaded.command, handle.command);
        assert_eq!(loaded.status, "running");

        handle.delete();
        assert!(Handle::load(&handle.id).is_err());
    }

    #[test]
    fn test_handle_load_nonexistent() {
        let result = Handle::load("nonexistent-handle-xyz");
        assert!(result.is_err());
    }

    #[test]
    fn test_handle_list_all() {
        let h1 = Handle {
            id: "test-list-a".to_string(),
            ..test_handle()
        };
        let h2 = Handle {
            id: "test-list-b".to_string(),
            ..test_handle()
        };
        h1.save().unwrap();
        h2.save().unwrap();

        let ids = Handle::list_all().unwrap();
        assert!(ids.contains(&"test-list-a".to_string()));
        assert!(ids.contains(&"test-list-b".to_string()));

        h1.delete();
        h2.delete();
    }

    #[test]
    fn test_handle_serialization_roundtrip() {
        let handle = test_handle();
        let json = serde_json::to_string(&handle).unwrap();
        let back: Handle = serde_json::from_str(&json).unwrap();
        assert_eq!(back.id, handle.id);
        assert_eq!(back.mode, handle.mode);
        assert_eq!(back.pane_name, handle.pane_name);
    }
}
```

**Step 3: Add module to lib.rs**

Add to `src/cli/crates/tcb-core/src/lib.rs`:

```rust
pub mod handle;
```

**Step 4: Verify it compiles and tests pass**

Run: `cd src/cli && cargo test -p tcb-core -- handle`
Expected: all unit tests pass

**Step 5: Commit**

```bash
git add src/cli/crates/tcb-core/src/handle.rs \
        src/cli/crates/tcb-core/src/lib.rs \
        src/cli/crates/tcb-core/src/error.rs
git commit -m "feat: add handle module for async command tracking"
```

---

## Task 2: Response Types for Async Commands

**Files:**
- Modify: `src/cli/crates/tcb-core/src/output.rs`

**Step 1: Add StartResponse**

Add to `src/cli/crates/tcb-core/src/output.rs`:

```rust
/// Response from `tcb start`.
#[derive(Debug, Serialize)]
pub struct StartResponse {
    pub handle: String,
    pub status: String,
    pub pane: PaneInfo,
    pub command: String,
    pub mode: String,
}
```

**Step 2: Add PollResponse**

Add to `src/cli/crates/tcb-core/src/output.rs`:

```rust
/// Response from `tcb poll`.
#[derive(Debug, Serialize)]
pub struct PollResponse {
    pub handle: String,
    pub status: String,
    pub exit_code: Option<i32>,
    pub output: Option<String>,
    pub lines: Option<usize>,
    pub elapsed: Option<String>,
    pub mode: String,
}
```

**Step 3: Add CancelResponse**

Add to `src/cli/crates/tcb-core/src/output.rs`:

```rust
/// Response from `tcb cancel`.
#[derive(Debug, Serialize)]
pub struct CancelResponse {
    pub handle: String,
    pub status: String,
    pub output: Option<String>,
    pub elapsed: Option<String>,
}
```

**Step 4: Verify it compiles**

Run: `cd src/cli && cargo check`
Expected: compiles with no errors

**Step 5: Commit**

```bash
git add src/cli/crates/tcb-core/src/output.rs
git commit -m "feat: add StartResponse, PollResponse, CancelResponse types"
```

---

## Task 3: Async Start Functions in Capture Module

**Files:**
- Modify: `src/cli/crates/tcb-core/src/capture.rs`

This task adds `start_command`, which fires a command in a pane and returns a Handle without blocking.

**Step 1: Add imports**

Add to the top of `src/cli/crates/tcb-core/src/capture.rs`:

```rust
use crate::handle::Handle;
use std::path::Path;
```

**Step 2: Add start_command function**

Add to `src/cli/crates/tcb-core/src/capture.rs`:

```rust
/// Start a command asynchronously. Returns a handle for tracking.
/// The command is sent to the pane but we don't block for completion.
pub fn start_command(pane_id: &str, pane_name: Option<&str>, cmd: &str) -> Result<Handle> {
    let mode = detect_mode(pane_id)?;
    match mode {
        CaptureMode::ShellIntegration => start_shell_integration(pane_id, pane_name, cmd),
        _ => start_pipe_pane(pane_id, pane_name, cmd),
    }
}

/// Timestamp as epoch seconds string (for Handle.started_at).
fn timestamp_now() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
        .to_string()
}

/// Start a command using shell integration — send __tcb_exec, return immediately.
fn start_shell_integration(pane_id: &str, pane_name: Option<&str>, cmd: &str) -> Result<Handle> {
    let seq = generate_seq_id();
    let outfile = format!("/tmp/tcb-out-{seq}");
    let rcfile = format!("{outfile}.rc");
    let channel = format!("tcb-{seq}");

    let escaped_cmd = escape_single_quotes(cmd);
    let exec_line = format!("__tcb_exec '{seq}' '{escaped_cmd}'");
    tmux::send_keys(pane_id, &exec_line, true)?;
    tmux::send_enter(pane_id)?;

    let handle = Handle {
        id: seq.clone(),
        pane_id: pane_id.to_string(),
        pane_name: pane_name.map(|s| s.to_string()),
        command: cmd.to_string(),
        mode: "shell-integration".to_string(),
        seq_id: seq,
        status: "running".to_string(),
        started_at: timestamp_now(),
        output_file: outfile,
        rc_file: Some(rcfile),
        pipe_file: None,
        start_marker: None,
        end_marker: None,
        channel: Some(channel),
        exit_code: None,
        output: None,
        elapsed: None,
    };
    handle.save()?;
    Ok(handle)
}

/// Start a command using pipe-pane fallback — start pipe-pane, send markers, return immediately.
fn start_pipe_pane(pane_id: &str, pane_name: Option<&str>, cmd: &str) -> Result<Handle> {
    let seq = generate_seq_id();
    let pipe_file = format!("/tmp/tcb-pipe-{seq}");
    let start_marker = format!("{MARKER_PREFIX}S_{seq}");
    let end_marker = format!("{MARKER_PREFIX}E_{seq}");

    // Enable pipe-pane
    tmux::pipe_pane_start(pane_id, &pipe_file)?;

    // Send command wrapped with markers
    let wrapped = format!(
        "echo {start_marker}; {{ {cmd}; }}; echo {end_marker}:$?"
    );
    tmux::send_keys(pane_id, &wrapped, true)?;
    tmux::send_enter(pane_id)?;

    let handle = Handle {
        id: seq.clone(),
        pane_id: pane_id.to_string(),
        pane_name: pane_name.map(|s| s.to_string()),
        command: cmd.to_string(),
        mode: "pipe-pane".to_string(),
        seq_id: seq,
        status: "running".to_string(),
        started_at: timestamp_now(),
        output_file: String::new(),
        rc_file: None,
        pipe_file: Some(pipe_file),
        start_marker: Some(start_marker),
        end_marker: Some(end_marker),
        channel: None,
        exit_code: None,
        output: None,
        elapsed: None,
    };
    handle.save()?;
    Ok(handle)
}
```

**Step 3: Verify it compiles**

Run: `cd src/cli && cargo check`
Expected: compiles with no errors (functions are not yet called from CLI)

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-core/src/capture.rs
git commit -m "feat: add start_command for async command execution"
```

---

## Task 4: Poll Logic

**Files:**
- Modify: `src/cli/crates/tcb-core/src/capture.rs`

**Step 1: Add poll_handle function**

Add to `src/cli/crates/tcb-core/src/capture.rs`:

```rust
/// Check the status of an async command. Updates the handle in-place and on disk.
/// If the command has completed, reads output and caches it in the handle.
pub fn poll_handle(handle: &mut Handle) -> Result<()> {
    if handle.status != "running" {
        return Ok(()); // already terminal
    }

    // Check if pane is dead
    if !tmux::pane_exists(&handle.pane_id)? {
        handle.status = "pane_dead".to_string();
        collect_partial_output(handle);
        handle.elapsed = Some(handle.compute_elapsed());
        handle.cleanup_files();
        handle.save()?;
        return Ok(());
    }

    match handle.mode.as_str() {
        "shell-integration" => poll_shell_integration(handle),
        "pipe-pane" => poll_pipe_pane_handle(handle),
        _ => Err(TcbError::CaptureError("unknown capture mode in handle".to_string())),
    }
}

/// Poll shell-integration: check if rc file exists (written after output, before wait-for signal).
fn poll_shell_integration(handle: &mut Handle) -> Result<()> {
    let rcfile = match handle.rc_file {
        Some(ref f) => f.clone(),
        None => return Err(TcbError::CaptureError("no rc_file in handle".to_string())),
    };

    if Path::new(&rcfile).exists() {
        complete_shell_integration_handle(handle)?;
    }
    Ok(())
}

/// Poll pipe-pane: check if end marker has appeared in the pipe file.
fn poll_pipe_pane_handle(handle: &mut Handle) -> Result<()> {
    let pipe_file = match handle.pipe_file {
        Some(ref f) => f.clone(),
        None => return Err(TcbError::CaptureError("no pipe_file in handle".to_string())),
    };
    let end_marker = match handle.end_marker {
        Some(ref m) => m.clone(),
        None => return Err(TcbError::CaptureError("no end_marker in handle".to_string())),
    };

    if let Ok(content) = std::fs::read_to_string(&pipe_file) {
        if content.contains(&end_marker) {
            // Brief pause for full line flush
            std::thread::sleep(Duration::from_millis(50));
            let content = std::fs::read_to_string(&pipe_file)
                .map_err(|e| TcbError::CaptureError(format!("read pipe file: {e}")))?;

            tmux::pipe_pane_stop(&handle.pane_id).ok();

            let start_marker = handle.start_marker.as_deref().unwrap_or("");
            let (output, exit_code) = extract_between_markers(&content, start_marker, &end_marker);

            handle.status = "completed".to_string();
            handle.output = Some(output);
            handle.exit_code = exit_code;
            handle.elapsed = Some(handle.compute_elapsed());
            handle.cleanup_files();
            handle.save()?;
        }
    }
    Ok(())
}

/// Read shell-integration output files and mark handle as completed.
fn complete_shell_integration_handle(handle: &mut Handle) -> Result<()> {
    let output = std::fs::read_to_string(&handle.output_file)
        .map_err(|e| TcbError::CaptureError(format!("failed to read output file: {e}")))?;
    let exit_code = handle.rc_file.as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| s.trim().parse::<i32>().ok());

    handle.status = "completed".to_string();
    handle.output = Some(output);
    handle.exit_code = exit_code;
    handle.elapsed = Some(handle.compute_elapsed());
    handle.cleanup_files();
    handle.save()?;
    Ok(())
}

/// Try to read whatever partial output is available (for pane_dead / cancel).
fn collect_partial_output(handle: &mut Handle) {
    match handle.mode.as_str() {
        "shell-integration" => {
            handle.output = std::fs::read_to_string(&handle.output_file).ok();
            handle.exit_code = handle.rc_file.as_ref()
                .and_then(|f| std::fs::read_to_string(f).ok())
                .and_then(|s| s.trim().parse().ok());
        }
        "pipe-pane" => {
            if let (Some(ref pf), Some(ref sm), Some(ref em)) =
                (&handle.pipe_file, &handle.start_marker, &handle.end_marker)
            {
                if let Ok(content) = std::fs::read_to_string(pf) {
                    let (output, exit_code) = extract_between_markers(&content, sm, em);
                    handle.output = Some(output);
                    handle.exit_code = exit_code;
                }
            }
        }
        _ => {}
    }
}
```

**Step 2: Verify it compiles**

Run: `cd src/cli && cargo check`
Expected: compiles with no errors

**Step 3: Commit**

```bash
git add src/cli/crates/tcb-core/src/capture.rs
git commit -m "feat: add poll_handle for checking async command status"
```

---

## Task 5: Await and Cancel Logic

**Files:**
- Modify: `src/cli/crates/tcb-core/src/capture.rs`

**Step 1: Add await_handle function**

Add to `src/cli/crates/tcb-core/src/capture.rs`:

```rust
/// Block until an async command completes (or timeout).
/// For shell-integration: uses tmux wait-for with rc-file safety checks.
/// For pipe-pane: polls for end marker with adaptive backoff.
pub fn await_handle(handle: &mut Handle, timeout: Duration) -> Result<()> {
    if handle.status != "running" {
        return Ok(()); // already terminal, cached result available
    }

    match handle.mode.as_str() {
        "shell-integration" => await_shell_integration_handle(handle, timeout),
        "pipe-pane" => await_pipe_pane_handle(handle, timeout),
        _ => Err(TcbError::CaptureError("unknown capture mode in handle".to_string())),
    }
}

/// Await shell-integration: use tmux wait-for with rc-file safety checks for the
/// start→await race condition (signal sent before wait-for is registered).
fn await_shell_integration_handle(handle: &mut Handle, timeout: Duration) -> Result<()> {
    let rcfile = handle.rc_file.as_ref()
        .ok_or_else(|| TcbError::CaptureError("no rc_file in handle".to_string()))?
        .clone();
    let channel = handle.channel.as_ref()
        .ok_or_else(|| TcbError::CaptureError("no channel in handle".to_string()))?
        .clone();

    // Quick check — command may have completed between start and await
    if Path::new(&rcfile).exists() {
        return complete_shell_integration_handle(handle);
    }

    // Spawn tmux wait-for and poll with rc-file safety checks.
    // The race window: signal sent after our exists() check but before wait-for
    // is registered with the tmux server. We close this by checking rc-file
    // periodically during the try_wait loop.
    let mut child = std::process::Command::new("tmux")
        .args(["wait-for", &channel])
        .spawn()
        .map_err(TcbError::Io)?;

    let start = Instant::now();
    loop {
        match child.try_wait().map_err(TcbError::Io)? {
            Some(status) => {
                if !status.success() {
                    // wait-for failed — check if rc file appeared anyway
                    if Path::new(&rcfile).exists() {
                        return complete_shell_integration_handle(handle);
                    }
                    return Err(TcbError::TmuxCommand("wait-for failed".to_string()));
                }
                return complete_shell_integration_handle(handle);
            }
            None => {
                // Safety check: rc file may exist if signal was lost
                if Path::new(&rcfile).exists() {
                    child.kill().ok();
                    child.wait().ok();
                    return complete_shell_integration_handle(handle);
                }

                // Check pane liveness
                if !tmux::pane_exists(&handle.pane_id)? {
                    child.kill().ok();
                    child.wait().ok();
                    handle.status = "pane_dead".to_string();
                    collect_partial_output(handle);
                    handle.elapsed = Some(handle.compute_elapsed());
                    handle.cleanup_files();
                    handle.save()?;
                    return Ok(());
                }

                if start.elapsed() > timeout {
                    child.kill().ok();
                    child.wait().ok();
                    // Last-chance check
                    if Path::new(&rcfile).exists() {
                        return complete_shell_integration_handle(handle);
                    }
                    return Err(TcbError::Timeout(timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Await pipe-pane: poll for end marker with adaptive backoff.
fn await_pipe_pane_handle(handle: &mut Handle, timeout: Duration) -> Result<()> {
    let pipe_file = handle.pipe_file.as_ref()
        .ok_or_else(|| TcbError::CaptureError("no pipe_file in handle".to_string()))?
        .clone();
    let end_marker = handle.end_marker.as_ref()
        .ok_or_else(|| TcbError::CaptureError("no end_marker in handle".to_string()))?
        .clone();

    let start = Instant::now();
    let mut delay = Duration::from_millis(50);
    let max_delay = Duration::from_secs(2);

    loop {
        // Check for completion
        if let Ok(content) = std::fs::read_to_string(&pipe_file) {
            if content.contains(&end_marker) {
                // Brief pause for full line flush
                std::thread::sleep(Duration::from_millis(50));
                let content = std::fs::read_to_string(&pipe_file)
                    .map_err(|e| TcbError::CaptureError(format!("read pipe file: {e}")))?;

                tmux::pipe_pane_stop(&handle.pane_id).ok();

                let start_marker = handle.start_marker.as_deref().unwrap_or("");
                let (output, exit_code) = extract_between_markers(&content, start_marker, &end_marker);

                handle.status = "completed".to_string();
                handle.output = Some(output);
                handle.exit_code = exit_code;
                handle.elapsed = Some(handle.compute_elapsed());
                handle.cleanup_files();
                handle.save()?;
                return Ok(());
            }
        }

        // Check pane liveness
        if !tmux::pane_exists(&handle.pane_id)? {
            tmux::pipe_pane_stop(&handle.pane_id).ok();
            handle.status = "pane_dead".to_string();
            collect_partial_output(handle);
            handle.elapsed = Some(handle.compute_elapsed());
            handle.cleanup_files();
            handle.save()?;
            return Ok(());
        }

        if start.elapsed() > timeout {
            tmux::pipe_pane_stop(&handle.pane_id).ok();
            handle.cleanup_files();
            return Err(TcbError::Timeout(timeout.as_secs()));
        }

        std::thread::sleep(delay);
        delay = (delay * 2).min(max_delay);
    }
}
```

**Step 2: Add cancel_handle function**

Add to `src/cli/crates/tcb-core/src/capture.rs`:

```rust
/// Cancel a running async command. Sends C-c to the pane, collects partial output.
pub fn cancel_handle(handle: &mut Handle) -> Result<()> {
    if handle.status != "running" {
        return Ok(()); // already terminal
    }

    // Send interrupt
    tmux::send_signal(&handle.pane_id, "C-c")?;

    // Brief wait for the command to die and output to flush
    std::thread::sleep(Duration::from_millis(300));

    // Stop pipe-pane if active
    if handle.mode == "pipe-pane" {
        tmux::pipe_pane_stop(&handle.pane_id).ok();
    }

    // For shell-integration: signal the wait-for channel so any blocked
    // `await` process gets unblocked
    if let Some(ref channel) = handle.channel {
        let _ = tmux::tmux_cmd(&["wait-for", "-S", channel]);
    }

    // Collect whatever output is available
    collect_partial_output(handle);

    handle.status = "cancelled".to_string();
    handle.elapsed = Some(handle.compute_elapsed());
    handle.cleanup_files();
    handle.save()?;
    Ok(())
}
```

**Step 3: Verify it compiles**

Run: `cd src/cli && cargo check`
Expected: compiles with no errors

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-core/src/capture.rs
git commit -m "feat: add await_handle and cancel_handle for async command lifecycle"
```

---

## Task 6: Rewrite run_command as start + await

**Files:**
- Modify: `src/cli/crates/tcb-core/src/capture.rs`
- Modify: `src/cli/crates/tcb/src/commands/run.rs`

**Step 1: Replace run_command implementation**

In `src/cli/crates/tcb-core/src/capture.rs`, replace the existing `run_command` function with:

```rust
/// Run a command in a pane and capture output (synchronous).
/// Internally uses start_command + await_handle, then cleans up the handle.
pub fn run_command(pane_id: &str, pane_name: Option<&str>, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let mut handle = start_command(pane_id, pane_name, cmd)?;
    if let Err(e) = await_handle(&mut handle, timeout) {
        handle.delete();
        return Err(e);
    }

    let result = RunResult {
        output: handle.output.unwrap_or_default(),
        exit_code: handle.exit_code,
        mode: if handle.mode == "shell-integration" {
            CaptureMode::ShellIntegration
        } else {
            CaptureMode::PipePane
        },
    };

    // Clean up handle file — run is a one-shot operation
    handle.delete();

    Ok(result)
}
```

Also remove the old `run_shell_integration` and `run_pipe_pane` private functions (they are replaced by the `start_*` + `await_*` functions):

Delete:
- `fn run_shell_integration(pane_id: &str, cmd: &str, timeout: Duration) -> Result<RunResult>`
- `fn run_pipe_pane(pane_id: &str, cmd: &str, timeout: Duration) -> Result<RunResult>`

**Step 2: Update run.rs to pass new parameters**

In `src/cli/crates/tcb/src/commands/run.rs`, update the `run_command` call to pass `pane_name`:

Replace:
```rust
    let result = match capture::run_command(&pane_id, command, Duration::from_secs(timeout)) {
```

With:
```rust
    let result = match capture::run_command(&pane_id, info.name.as_deref(), command, Duration::from_secs(timeout)) {
```

**Step 3: Verify it compiles and existing tests still pass**

Run: `cd src/cli && cargo test -p tcb-core`
Expected: all unit tests pass

Run: `cd src/cli && cargo test --test integration test_run -- --test-threads=1`
Expected: all existing run tests pass (behavior unchanged)

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-core/src/capture.rs \
        src/cli/crates/tcb/src/commands/run.rs
git commit -m "refactor: rewrite run_command as start + await internally"
```

---

## Task 7: CLI Commands — start and poll

**Files:**
- Create: `src/cli/crates/tcb/src/commands/start.rs`
- Create: `src/cli/crates/tcb/src/commands/poll.rs`
- Modify: `src/cli/crates/tcb/src/commands/mod.rs`
- Modify: `src/cli/crates/tcb/src/main.rs`

**Step 1: Create start.rs**

Create `src/cli/crates/tcb/src/commands/start.rs`:

```rust
use tcb_core::capture;
use tcb_core::output::{print_json, StartResponse};
use tcb_core::pane;

pub fn run(target: &str, command: &str, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let handle = match capture::start_command(&pane_id, info.name.as_deref(), command) {
        Ok(h) => h,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if plain {
        println!("{}", handle.id);
    } else {
        print_json(&StartResponse {
            handle: handle.id,
            status: "running".to_string(),
            pane: info,
            command: command.to_string(),
            mode: handle.mode,
        });
    }
}
```

**Step 2: Create poll.rs**

Create `src/cli/crates/tcb/src/commands/poll.rs`:

```rust
use tcb_core::capture;
use tcb_core::handle::Handle;
use tcb_core::output::{print_json, PollResponse};

pub fn run(handle_id: &str, plain: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::poll_handle(&mut handle) {
        tcb_core::output::print_error(&e.to_string());
    }

    if plain {
        println!("{}", handle.status);
        if let Some(ref output) = handle.output {
            print!("{output}");
        }
    } else {
        let lines = handle.output.as_ref().map(|o| o.lines().count());
        print_json(&PollResponse {
            handle: handle.id,
            status: handle.status,
            exit_code: handle.exit_code,
            output: handle.output,
            lines,
            elapsed: handle.elapsed,
            mode: handle.mode,
        });
    }
}
```

**Step 3: Add modules to mod.rs**

Add to `src/cli/crates/tcb/src/commands/mod.rs`:

```rust
pub mod start;
pub mod poll;
```

**Step 4: Add subcommands to main.rs**

Add variants to `Commands` enum in `src/cli/crates/tcb/src/main.rs`:

```rust
    /// Start a command asynchronously, return a handle
    Start {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Command to execute
        command: String,
    },

    /// Check status of an async command
    Poll {
        /// Handle ID from tcb start
        handle: String,
    },
```

Add match arms in `main()`:

```rust
        Commands::Start { target, command } => {
            commands::start::run(&target, &command, cli.force, cli.plain)
        }
        Commands::Poll { handle } => commands::poll::run(&handle, cli.plain),
```

**Step 5: Verify it compiles**

Run: `cd src/cli && cargo build`
Expected: compiles with no errors

**Step 6: Commit**

```bash
git add src/cli/crates/tcb/src/commands/start.rs \
        src/cli/crates/tcb/src/commands/poll.rs \
        src/cli/crates/tcb/src/commands/mod.rs \
        src/cli/crates/tcb/src/main.rs
git commit -m "feat: add tcb start and tcb poll CLI commands"
```

---

## Task 8: CLI Commands — await and cancel

**Files:**
- Create: `src/cli/crates/tcb/src/commands/await_cmd.rs`
- Create: `src/cli/crates/tcb/src/commands/cancel.rs`
- Modify: `src/cli/crates/tcb/src/commands/mod.rs`
- Modify: `src/cli/crates/tcb/src/main.rs`

**Step 1: Create await_cmd.rs**

Create `src/cli/crates/tcb/src/commands/await_cmd.rs`:

```rust
use std::time::Duration;
use tcb_core::capture;
use tcb_core::handle::Handle;
use tcb_core::output::{print_json, RunResponse};
use tcb_core::pane;

pub fn run(handle_id: &str, timeout: u64, plain: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::await_handle(&mut handle, Duration::from_secs(timeout)) {
        tcb_core::output::print_error(&e.to_string());
    }

    let output = handle.output.unwrap_or_default();
    let line_count = output.lines().count();

    if plain {
        print!("{output}");
        if let Some(rc) = handle.exit_code {
            eprintln!("[exit {rc}]");
        }
    } else {
        // Try to get current pane info; fall back to minimal info from handle
        let pane_info = handle.pane_name.as_deref()
            .and_then(|name| pane::get_pane_info(name).ok())
            .unwrap_or_else(|| tcb_core::output::PaneInfo {
                name: handle.pane_name.clone(),
                id: handle.pane_id.clone(),
                host: "unknown".to_string(),
                cwd: String::new(),
                cmd: String::new(),
                mode: handle.mode.clone(),
                locked: None,
            });

        print_json(&RunResponse {
            status: handle.status,
            exit_code: handle.exit_code,
            pane: pane_info,
            output,
            lines: line_count,
            truncated: false,
            redacted: 0,
            elapsed: handle.elapsed.unwrap_or_default(),
            mode: handle.mode,
        });
    }
}
```

**Step 2: Create cancel.rs**

Create `src/cli/crates/tcb/src/commands/cancel.rs`:

```rust
use tcb_core::capture;
use tcb_core::handle::Handle;
use tcb_core::output::{print_json, CancelResponse};

pub fn run(handle_id: &str, plain: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::cancel_handle(&mut handle) {
        tcb_core::output::print_error(&e.to_string());
    }

    if plain {
        println!("{}", handle.status);
        if let Some(ref output) = handle.output {
            print!("{output}");
        }
    } else {
        print_json(&CancelResponse {
            handle: handle.id,
            status: handle.status,
            output: handle.output,
            elapsed: handle.elapsed,
        });
    }
}
```

**Step 3: Add modules to mod.rs**

Add to `src/cli/crates/tcb/src/commands/mod.rs`:

```rust
pub mod await_cmd;
pub mod cancel;
```

**Step 4: Add subcommands to main.rs**

Add variants to `Commands` enum in `src/cli/crates/tcb/src/main.rs`:

```rust
    /// Block until an async command completes
    Await {
        /// Handle ID from tcb start
        handle: String,

        /// Timeout in seconds
        #[arg(long, default_value = "30")]
        timeout: u64,
    },

    /// Cancel a running async command
    Cancel {
        /// Handle ID from tcb start
        handle: String,
    },
```

Add match arms in `main()`:

```rust
        Commands::Await { handle, timeout } => commands::await_cmd::run(&handle, timeout, cli.plain),
        Commands::Cancel { handle } => commands::cancel::run(&handle, cli.plain),
```

**Step 5: Verify it compiles**

Run: `cd src/cli && cargo build`
Expected: compiles with no errors

**Step 6: Commit**

```bash
git add src/cli/crates/tcb/src/commands/await_cmd.rs \
        src/cli/crates/tcb/src/commands/cancel.rs \
        src/cli/crates/tcb/src/commands/mod.rs \
        src/cli/crates/tcb/src/main.rs
git commit -m "feat: add tcb await and tcb cancel CLI commands"
```

---

## Task 9: Integration Tests — start + poll

**Files:**
- Create: `src/cli/crates/tcb/tests/integration/test_start.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`

**Step 1: Create test_start.rs**

Create `src/cli/crates/tcb/tests/integration/test_start.rs`:

```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_start_returns_handle_immediately() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-start-imm", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Start a slow command — should return immediately
    let start = std::time::Instant::now();
    let output = Command::new(&tcb)
        .args(["start", "test-start-imm", "sleep 10 && echo done"])
        .output()
        .expect("tcb start failed");

    assert!(
        output.status.success(),
        "tcb start failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Should return in well under 10 seconds
    assert!(
        start.elapsed().as_secs() < 3,
        "start should return immediately, took {:?}",
        start.elapsed()
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "running");
    assert!(json["handle"].as_str().is_some(), "should return a handle ID");
    assert_eq!(json["mode"], "shell-integration");

    // Clean up — cancel the running command
    let handle_id = json["handle"].as_str().unwrap();
    Command::new(&tcb)
        .args(["cancel", handle_id])
        .output()
        .ok();

    teardown_test_session(&session);
}

#[test]
fn test_start_poll_running() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-poll-run", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Start a command that takes a while
    let output = Command::new(&tcb)
        .args(["start", "test-poll-run", "sleep 10"])
        .output()
        .unwrap();
    let start_json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle_id = start_json["handle"].as_str().unwrap();

    // Poll immediately — should be running
    let output = Command::new(&tcb)
        .args(["poll", handle_id])
        .output()
        .expect("tcb poll failed");
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "running");
    assert!(json["output"].is_null(), "running command should have no output yet");

    // Clean up
    Command::new(&tcb)
        .args(["cancel", handle_id])
        .output()
        .ok();

    teardown_test_session(&session);
}

#[test]
fn test_start_poll_completed() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-poll-done", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Start a fast command
    let output = Command::new(&tcb)
        .args(["start", "test-poll-done", "echo poll_test_output"])
        .output()
        .unwrap();
    let start_json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle_id = start_json["handle"].as_str().unwrap();

    // Wait for command to complete
    std::thread::sleep(std::time::Duration::from_secs(2));

    // Poll — should be completed with output
    let output = Command::new(&tcb)
        .args(["poll", handle_id])
        .output()
        .expect("tcb poll failed");
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert_eq!(json["exit_code"], 0);
    assert!(
        json["output"].as_str().unwrap().contains("poll_test_output"),
        "output should contain poll_test_output, got: {}",
        json["output"]
    );

    teardown_test_session(&session);
}

#[test]
fn test_start_plain_output() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-start-plain", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let output = Command::new(&tcb)
        .args(["start", "test-start-plain", "--plain", "echo hi"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    // Plain output is just the handle ID
    assert!(!stdout.is_empty(), "plain output should be the handle ID");
    assert!(
        !stdout.contains("{"),
        "plain output should not be JSON"
    );

    // Clean up
    let handle_id = stdout.trim();
    Command::new(&tcb)
        .args(["cancel", handle_id])
        .output()
        .ok();

    teardown_test_session(&session);
}

#[test]
fn test_poll_nonexistent_handle() {
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["poll", "nonexistent-handle-xyz"])
        .output()
        .expect("tcb poll failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not found"),
        "should report handle not found, got: {stderr}"
    );
}

#[test]
fn test_start_pipe_pane_mode() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register but do NOT source shell integration
    Command::new(&tcb)
        .args(["mark", "test-start-pp", "--pane", &pane1])
        .output()
        .unwrap();

    let output = Command::new(&tcb)
        .args(["start", "test-start-pp", "echo pp_start_test"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "running");
    assert_eq!(json["mode"], "pipe-pane");

    let handle_id = json["handle"].as_str().unwrap();

    // Wait and poll
    std::thread::sleep(std::time::Duration::from_secs(2));

    let output = Command::new(&tcb)
        .args(["poll", handle_id])
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert!(
        json["output"].as_str().unwrap().contains("pp_start_test"),
        "output should contain pp_start_test, got: {}",
        json["output"]
    );

    teardown_test_session(&session);
}
```

**Step 2: Add module to main.rs**

Add to `src/cli/crates/tcb/tests/integration/main.rs`:

```rust
mod test_start;
```

**Step 3: Run tests**

Run: `cd src/cli && cargo test --test integration test_start -- --test-threads=1`
Expected: all 6 tests pass

**Step 4: Commit**

```bash
git add src/cli/crates/tcb/tests/integration/test_start.rs \
        src/cli/crates/tcb/tests/integration/main.rs
git commit -m "test: add integration tests for start and poll commands"
```

---

## Task 10: Integration Tests — await and cancel

**Files:**
- Create: `src/cli/crates/tcb/tests/integration/test_async.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`

**Step 1: Create test_async.rs**

Create `src/cli/crates/tcb/tests/integration/test_async.rs`:

```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_await_blocks_until_completion() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-await-block", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Start a command that takes ~2 seconds
    let output = Command::new(&tcb)
        .args(["start", "test-await-block", "sleep 2 && echo await_done"])
        .output()
        .unwrap();
    let start_json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle_id = start_json["handle"].as_str().unwrap();

    // Await — should block and return completed result
    let start = std::time::Instant::now();
    let output = Command::new(&tcb)
        .args(["await", handle_id, "--timeout", "30"])
        .output()
        .expect("tcb await failed");

    assert!(
        output.status.success(),
        "tcb await failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Should have taken at least ~2s
    assert!(
        start.elapsed().as_secs() >= 1,
        "await should have blocked, only took {:?}",
        start.elapsed()
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert_eq!(json["exit_code"], 0);
    assert!(
        json["output"].as_str().unwrap().contains("await_done"),
        "output should contain await_done, got: {}",
        json["output"]
    );

    teardown_test_session(&session);
}

#[test]
fn test_await_already_completed() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-await-done", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Start a fast command
    let output = Command::new(&tcb)
        .args(["start", "test-await-done", "echo fast"])
        .output()
        .unwrap();
    let start_json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle_id = start_json["handle"].as_str().unwrap();

    // Wait for it to complete
    std::thread::sleep(std::time::Duration::from_secs(2));

    // Poll first to mark as completed
    Command::new(&tcb)
        .args(["poll", handle_id])
        .output()
        .unwrap();

    // Await on already-completed handle — should return immediately
    let start = std::time::Instant::now();
    let output = Command::new(&tcb)
        .args(["await", handle_id])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(
        start.elapsed().as_secs() < 2,
        "await on completed handle should return immediately"
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert!(json["output"].as_str().unwrap().contains("fast"));

    teardown_test_session(&session);
}

#[test]
fn test_cancel_running_command() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-cancel-run", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Start a long-running command
    let output = Command::new(&tcb)
        .args(["start", "test-cancel-run", "sleep 60"])
        .output()
        .unwrap();
    let start_json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle_id = start_json["handle"].as_str().unwrap();

    // Brief wait then cancel
    std::thread::sleep(std::time::Duration::from_millis(500));

    let output = Command::new(&tcb)
        .args(["cancel", handle_id])
        .output()
        .expect("tcb cancel failed");
    assert!(
        output.status.success(),
        "tcb cancel failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "cancelled");

    // Poll after cancel should still show cancelled
    let output = Command::new(&tcb)
        .args(["poll", handle_id])
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "cancelled");

    teardown_test_session(&session);
}

#[test]
fn test_cancel_nonexistent_handle() {
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["cancel", "nonexistent-cancel-xyz"])
        .output()
        .expect("tcb cancel failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not found"),
        "should report handle not found, got: {stderr}"
    );
}

#[test]
fn test_run_still_works_after_refactor() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-run-compat", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Existing run command should still work identically
    let output = Command::new(&tcb)
        .args(["run", "test-run-compat", "echo compat_check"])
        .output()
        .expect("tcb run failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert_eq!(json["exit_code"], 0);
    assert!(
        json["output"].as_str().unwrap().contains("compat_check"),
        "output should contain compat_check"
    );
    assert_eq!(json["mode"], "shell-integration");

    teardown_test_session(&session);
}

#[test]
fn test_await_pipe_pane_mode() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // No shell integration — pipe-pane mode
    Command::new(&tcb)
        .args(["mark", "test-await-pp", "--pane", &pane1])
        .output()
        .unwrap();

    let output = Command::new(&tcb)
        .args(["start", "test-await-pp", "echo pp_await_test"])
        .output()
        .unwrap();
    let start_json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle_id = start_json["handle"].as_str().unwrap();

    let output = Command::new(&tcb)
        .args(["await", handle_id, "--timeout", "10"])
        .output()
        .expect("tcb await failed");
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert!(
        json["output"].as_str().unwrap().contains("pp_await_test"),
        "output should contain pp_await_test, got: {}",
        json["output"]
    );

    teardown_test_session(&session);
}
```

**Step 2: Add module to main.rs**

Add to `src/cli/crates/tcb/tests/integration/main.rs`:

```rust
mod test_async;
```

**Step 3: Run tests**

Run: `cd src/cli && cargo test --test integration test_async -- --test-threads=1`
Expected: all 6 tests pass

Run: `cd src/cli && cargo test --test integration -- --test-threads=1`
Expected: ALL tests pass (existing + new)

**Step 4: Commit**

```bash
git add src/cli/crates/tcb/tests/integration/test_async.rs \
        src/cli/crates/tcb/tests/integration/main.rs
git commit -m "test: add integration tests for await, cancel, and run-after-refactor"
```

---

## Task 11: Update SKILL.md

**Files:**
- Modify: `SKILL.md`

**Step 1: Add async commands to the quick reference table**

Add to the command table in `SKILL.md`, after the `tcb run` row:

```markdown
| `tcb start <name> <cmd>` | Start command asynchronously, return handle |
| `tcb poll <handle>` | Check async command status |
| `tcb await <handle> [--timeout N]` | Block until async command completes |
| `tcb cancel <handle>` | Cancel a running async command |
```

**Step 2: Add "Async Commands" section**

Add after the "Running Commands" section (after step 3 and before step 4) in `SKILL.md`:

```markdown
### 3a. Async commands (long-running operations)

For commands that may take a while, use the async model:

```bash
# Start — returns immediately with a handle
tcb start infra "apt upgrade -y"

# Poll — check status without blocking
tcb poll <handle>

# Await — block until completion (with timeout)
tcb await <handle> --timeout 300

# Cancel — interrupt a running command
tcb cancel <handle>
```

Use `start` + `poll` for non-blocking monitoring. Use `start` + `await` when
you want to wait for the result. `tcb run` is equivalent to `start` + `await`.

Poll statuses: `running`, `completed`, `cancelled`, `pane_dead`.
```

**Step 3: Commit**

```bash
git add SKILL.md
git commit -m "docs: update SKILL.md with async commands (start, poll, await, cancel)"
```

---

## Task 12: Full Build + Smoke Test

**Step 1: Run all unit tests**

Run: `cd src/cli && cargo test -p tcb-core`
Expected: all unit tests pass

**Step 2: Run all integration tests**

Run: `cd src/cli && cargo test --test integration -- --test-threads=1`
Expected: all tests pass (existing Phase 1/2 + new Phase 3)

**Step 3: Build release**

Run: `cd src/cli && cargo build --release`
Expected: clean build

**Step 4: Manual smoke test**

```bash
# In a tmux session:
bin/tcb mark smoke --pane $(tmux display -p '#{session_name}:#{window_index}.#{pane_index}')
eval "$(bin/tcb shell-init)"

# Test async flow
bin/tcb start smoke "sleep 3 && echo async_done"
# Note the handle ID from output

bin/tcb poll <handle>                     # should show "running"
# Wait 3+ seconds
bin/tcb poll <handle>                     # should show "completed" with output

# Test await
bin/tcb start smoke "sleep 2 && echo await_test"
bin/tcb await <handle> --timeout 10       # should block ~2s then return

# Test cancel
bin/tcb start smoke "sleep 60"
bin/tcb cancel <handle>                   # should return "cancelled"

# Test that run still works
bin/tcb run smoke "echo hello"            # should work as before

bin/tcb unmark smoke
```

**Step 5: Update Cargo.lock and commit if needed**

```bash
git add src/cli/Cargo.lock
git commit -m "chore: update Cargo.lock for Phase 3"
```
