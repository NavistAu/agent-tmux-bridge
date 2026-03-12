# TCB Phase 2: Shell Integration + Clean Capture

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Add `tcb run` for executing commands in tmux panes with clean output capture, using shell-integration mode (zero-polling via `tmux wait-for`) or pipe-pane fallback (marker-based extraction with adaptive polling). Add `tcb shell-init` to output the shell integration script.

**Architecture:** Two capture modes in `tcb-core/src/capture.rs`: shell-integration (preferred, requires `__tcb_exec` sourced in pane's shell) and pipe-pane fallback (works anywhere, uses `tmux pipe-pane` with text markers). Mode detected per-pane via `@tcb_mode` tmux option, set automatically when shell integration is sourced. Shell script embedded at compile time via `include_str!`.

**Tech Stack:** Rust (2024 edition), existing deps (clap, serde, thiserror), no new crate dependencies

**Design doc:** `docs/plans/2026-03-09-tcb-v2-design.md`

**Phase 2 verification criteria (from design doc):**
- `tcb run test-pane "echo hello"` returns `{"exit_code": 0, "output": "hello\n"}` with no visible markers
- Kill shell integration — falls back to pipe-pane and still captures output

---

## Project Structure Changes

```
src/cli/
  crates/
    tcb-core/
      src/
        lib.rs              # MODIFY: add pub mod capture;
        capture.rs          # CREATE: mode detection + run logic
        tmux.rs             # MODIFY: add wait_for, pipe_pane_start/stop
        output.rs           # MODIFY: add RunResponse
        error.rs            # MODIFY: add Timeout, CaptureError
      shell/
        tcb-exec.sh         # CREATE: shell integration script (bash/zsh)
    tcb/
      src/
        main.rs             # MODIFY: add Run, ShellInit commands
        commands/
          mod.rs            # MODIFY: add pub mod run; pub mod shell_init;
          run.rs            # CREATE: run command handler
          shell_init.rs     # CREATE: shell-init command handler
      tests/
        integration/
          main.rs           # MODIFY: add mod test_run; mod test_shell_init;
          test_run.rs       # CREATE: run integration tests
          test_shell_init.rs # CREATE: shell-init tests
          helpers.rs        # MODIFY: add source_shell_integration helper
```

---

## Task 1: Shell Integration Script

**Files:**
- Create: `src/cli/crates/tcb-core/shell/tcb-exec.sh`

**Step 1: Create the shell directory**

```bash
mkdir -p src/cli/crates/tcb-core/shell
```

**Step 2: Write the shell integration script**

`src/cli/crates/tcb-core/shell/tcb-exec.sh`:
```bash
# tcb shell integration — compatible with bash and zsh
# Source via: eval "$(tcb shell-init)"

__tcb_exec() {
    local seq="$1"
    shift
    local outfile="/tmp/tcb-out-${seq}"

    # Execute command, capture stdout+stderr to file
    eval "$*" > "$outfile" 2>&1
    local rc=$?

    # Write exit code to companion file
    printf '%d' "$rc" > "${outfile}.rc"

    # Secure temp files
    chmod 600 "$outfile" "${outfile}.rc" 2>/dev/null

    # Signal completion to tcb
    tmux wait-for -S "tcb-${seq}"

    return "$rc"
}

# Register capture mode with tmux so tcb can auto-detect
if [ -n "$TMUX_PANE" ]; then
    tmux set-option -p "@tcb_mode" "shell-integration" 2>/dev/null
fi
```

**Step 3: Verify script syntax**

Run: `bash -n src/cli/crates/tcb-core/shell/tcb-exec.sh && echo OK`
Expected: `OK`

Run: `zsh -n src/cli/crates/tcb-core/shell/tcb-exec.sh && echo OK`
Expected: `OK`

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-core/shell/tcb-exec.sh
git commit -m "feat: add shell integration script for tcb output capture"
```

---

## Task 2: Error Variants + RunResponse

**Files:**
- Modify: `src/cli/crates/tcb-core/src/error.rs`
- Modify: `src/cli/crates/tcb-core/src/output.rs`

**Step 1: Add error variants**

Add to `TcbError` enum in `src/cli/crates/tcb-core/src/error.rs`:

```rust
    #[error("command timed out after {0}s")]
    Timeout(u64),

    #[error("capture failed: {0}")]
    CaptureError(String),
```

**Step 2: Add RunResponse to output.rs**

Add to `src/cli/crates/tcb-core/src/output.rs`:

```rust
/// Response from `tcb run`.
#[derive(Debug, Serialize)]
pub struct RunResponse {
    pub status: String,
    pub exit_code: Option<i32>,
    pub pane: PaneInfo,
    pub output: String,
    pub lines: usize,
    pub truncated: bool,
    pub redacted: u32,
    pub elapsed: String,
    pub mode: String,
}
```

**Step 3: Verify it compiles**

Run: `cd src/cli && cargo check`
Expected: compiles with no errors

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-core/src/error.rs src/cli/crates/tcb-core/src/output.rs
git commit -m "feat: add RunResponse type and capture error variants"
```

---

## Task 3: Tmux Helpers for Capture

**Files:**
- Modify: `src/cli/crates/tcb-core/src/tmux.rs`

**Step 1: Add imports**

Add to the top of `src/cli/crates/tcb-core/src/tmux.rs`:

```rust
use std::time::{Duration, Instant};
```

**Step 2: Add wait_for function**

Add to `src/cli/crates/tcb-core/src/tmux.rs`:

```rust
/// Block on a tmux wait-for channel with timeout.
/// Uses polling via try_wait since tmux wait-for has no built-in timeout.
pub fn wait_for(channel: &str, timeout: Duration) -> Result<()> {
    let mut child = Command::new("tmux")
        .args(["wait-for", channel])
        .spawn()
        .map_err(TcbError::Io)?;

    let start = Instant::now();
    loop {
        match child.try_wait().map_err(TcbError::Io)? {
            Some(status) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err(TcbError::TmuxCommand("wait-for failed".to_string()))
                };
            }
            None => {
                if start.elapsed() > timeout {
                    child.kill().ok();
                    child.wait().ok();
                    return Err(TcbError::Timeout(timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}
```

**Step 3: Add pipe-pane helpers**

Add to `src/cli/crates/tcb-core/src/tmux.rs`:

```rust
/// Start pipe-pane, streaming pane output to a file.
pub fn pipe_pane_start(pane_id: &str, file: &str) -> Result<()> {
    tmux_cmd(&["pipe-pane", "-t", pane_id, &format!("cat >> '{file}'")])?;
    Ok(())
}

/// Stop pipe-pane on a pane.
pub fn pipe_pane_stop(pane_id: &str) -> Result<()> {
    tmux_cmd(&["pipe-pane", "-t", pane_id])?;
    Ok(())
}
```

**Step 4: Verify it compiles**

Run: `cd src/cli && cargo check`
Expected: compiles with no errors

**Step 5: Commit**

```bash
git add src/cli/crates/tcb-core/src/tmux.rs
git commit -m "feat: add tmux wait-for and pipe-pane helpers"
```

---

## Task 4: Capture Module — Mode Detection + Shell-Integration Run

**Files:**
- Create: `src/cli/crates/tcb-core/src/capture.rs`
- Modify: `src/cli/crates/tcb-core/src/lib.rs`

**Step 1: Add module to lib.rs**

Add to `src/cli/crates/tcb-core/src/lib.rs`:

```rust
pub mod capture;
```

**Step 2: Create capture.rs with mode detection and shell-integration run**

Create `src/cli/crates/tcb-core/src/capture.rs`:

```rust
use crate::error::{Result, TcbError};
use crate::tmux;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TCB_MODE_OPTION: &str = "@tcb_mode";

/// Capture mode for a pane.
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureMode {
    ShellIntegration,
    PipePane,
    Unknown,
}

impl CaptureMode {
    pub fn as_str(&self) -> &str {
        match self {
            CaptureMode::ShellIntegration => "shell-integration",
            CaptureMode::PipePane => "pipe-pane",
            CaptureMode::Unknown => "unknown",
        }
    }
}

/// Result of running a command in a pane.
pub struct RunResult {
    pub output: String,
    pub exit_code: Option<i32>,
    pub mode: CaptureMode,
}

/// Detect capture mode for a pane by reading @tcb_mode option.
pub fn detect_mode(pane_id: &str) -> Result<CaptureMode> {
    match tmux::get_pane_option(pane_id, TCB_MODE_OPTION)? {
        Some(mode) if mode == "shell-integration" => Ok(CaptureMode::ShellIntegration),
        Some(mode) if mode == "pipe-pane" => Ok(CaptureMode::PipePane),
        _ => Ok(CaptureMode::Unknown),
    }
}

/// Run a command in a pane and capture output.
/// Auto-detects mode, preferring shell-integration over pipe-pane fallback.
pub fn run_command(pane_id: &str, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let mode = detect_mode(pane_id)?;
    match mode {
        CaptureMode::ShellIntegration => run_shell_integration(pane_id, cmd, timeout),
        _ => run_pipe_pane(pane_id, cmd, timeout),
    }
}

/// Generate a unique sequence ID for coordinating capture.
fn generate_seq_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:x}", nanos)
}

/// Escape single quotes for shell embedding: ' becomes '\''
fn escape_single_quotes(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// Run a command using shell integration (__tcb_exec + tmux wait-for).
fn run_shell_integration(pane_id: &str, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let seq = generate_seq_id();
    let outfile = format!("/tmp/tcb-out-{seq}");
    let rcfile = format!("{outfile}.rc");
    let channel = format!("tcb-{seq}");

    // Send __tcb_exec command to the pane
    let escaped_cmd = escape_single_quotes(cmd);
    let exec_line = format!("__tcb_exec '{seq}' '{escaped_cmd}'");
    tmux::send_keys(pane_id, &exec_line, true)?;
    tmux::send_enter(pane_id)?;

    // Wait for completion (shell function signals via tmux wait-for)
    tmux::wait_for(&channel, timeout)?;

    // Read output file
    let output = std::fs::read_to_string(&outfile)
        .map_err(|e| TcbError::CaptureError(format!("failed to read output file: {e}")))?;
    let exit_code = std::fs::read_to_string(&rcfile)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok());

    // Cleanup temp files
    std::fs::remove_file(&outfile).ok();
    std::fs::remove_file(&rcfile).ok();

    Ok(RunResult {
        output,
        exit_code,
        mode: CaptureMode::ShellIntegration,
    })
}

/// Marker prefix for pipe-pane capture boundaries.
const MARKER_PREFIX: &str = "__TCB_";

/// Run a command using pipe-pane fallback with text markers.
fn run_pipe_pane(pane_id: &str, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let seq = generate_seq_id();
    let pipe_file = format!("/tmp/tcb-pipe-{seq}");
    let start_marker = format!("{MARKER_PREFIX}S_{seq}");
    let end_marker = format!("{MARKER_PREFIX}E_{seq}");

    // Enable pipe-pane to capture all pane output
    tmux::pipe_pane_start(pane_id, &pipe_file)?;

    // Send command wrapped with markers.
    // The { cmd; } grouping preserves $? from the last command in cmd.
    // echo markers appear as clean lines in pipe-pane output.
    let wrapped = format!(
        "echo {start_marker}; {{ {cmd}; }}; echo {end_marker}:$?"
    );
    tmux::send_keys(pane_id, &wrapped, true)?;
    tmux::send_enter(pane_id)?;

    // Poll for end marker with adaptive backoff
    let content = poll_for_marker(&pipe_file, &end_marker, timeout)?;

    // Disable pipe-pane
    tmux::pipe_pane_stop(pane_id)?;

    // Extract output between markers
    let (output, exit_code) = extract_between_markers(&content, &start_marker, &end_marker);

    // Cleanup
    std::fs::remove_file(&pipe_file).ok();

    Ok(RunResult {
        output,
        exit_code,
        mode: CaptureMode::PipePane,
    })
}

/// Poll a file for a marker string with adaptive backoff (50ms → 2s cap).
fn poll_for_marker(file: &str, marker: &str, timeout: Duration) -> Result<String> {
    let start = Instant::now();
    let mut delay = Duration::from_millis(50);
    let max_delay = Duration::from_secs(2);

    loop {
        if start.elapsed() > timeout {
            return Err(TcbError::Timeout(timeout.as_secs()));
        }

        if let Ok(content) = std::fs::read_to_string(file) {
            if content.contains(marker) {
                // Brief pause to ensure the full marker line is flushed
                std::thread::sleep(Duration::from_millis(50));
                return std::fs::read_to_string(file)
                    .map_err(|e| TcbError::CaptureError(format!("read pipe file: {e}")));
            }
        }

        std::thread::sleep(delay);
        delay = (delay * 2).min(max_delay);
    }
}

/// Strip ANSI escape sequences and carriage returns from captured output.
fn strip_ansi(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    // CSI sequence: skip until final byte (0x40-0x7E)
                    while let Some(&ch) = chars.peek() {
                        chars.next();
                        if (0x40..=0x7E).contains(&(ch as u32)) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    // OSC sequence: skip until BEL or ST
                    while let Some(&ch) = chars.peek() {
                        chars.next();
                        if ch == '\x07' {
                            break;
                        }
                        if ch == '\x1b' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                Some('(' | ')') => {
                    chars.next();
                    chars.next(); // skip charset designator
                }
                _ => {
                    chars.next(); // skip single char after ESC
                }
            }
        } else if c == '\r' {
            continue;
        } else {
            result.push(c);
        }
    }

    result
}

/// Extract text between start and end markers from pipe-pane output.
/// Returns (output_text, exit_code).
///
/// Markers appear on their own lines in the output (from echo).
/// The input echo (typed command) contains the marker text too, but mixed
/// with other shell syntax, so anchored line matching distinguishes them.
/// End marker format: `{end_marker}:{exit_code}`
fn extract_between_markers(content: &str, start_marker: &str, end_marker: &str) -> (String, Option<i32>) {
    let cleaned = strip_ansi(content);
    let lines: Vec<&str> = cleaned.lines().collect();

    // Find start marker line (exact match after trimming)
    let start_idx = lines.iter().position(|line| line.trim() == start_marker);

    // Find end marker line (starts with end_marker, from the end to get output not input)
    let end_idx = lines.iter().rposition(|line| {
        line.trim().starts_with(end_marker)
    });

    match (start_idx, end_idx) {
        (Some(s), Some(e)) if e > s => {
            let output_lines = &lines[s + 1..e];
            let output = output_lines.join("\n");

            let end_line = lines[e].trim();
            let exit_code = end_line
                .strip_prefix(end_marker)
                .and_then(|rest| rest.strip_prefix(':'))
                .and_then(|rc_str| rc_str.parse::<i32>().ok());

            (output, exit_code)
        }
        _ => {
            // Markers not found — return everything (degraded)
            (cleaned, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_escape_single_quotes() {
        assert_eq!(escape_single_quotes("hello"), "hello");
        assert_eq!(escape_single_quotes("it's"), "it'\\''s");
        assert_eq!(escape_single_quotes("'q'"), "'\\''q'\\''");
    }

    #[test]
    fn test_strip_ansi_plain() {
        assert_eq!(strip_ansi("hello world"), "hello world");
    }

    #[test]
    fn test_strip_ansi_csi() {
        assert_eq!(strip_ansi("\x1b[32mgreen\x1b[0m"), "green");
    }

    #[test]
    fn test_strip_ansi_osc() {
        assert_eq!(strip_ansi("a\x1b]0;title\x07b"), "ab");
    }

    #[test]
    fn test_strip_ansi_cr() {
        assert_eq!(strip_ansi("line\r\n"), "line\n");
    }

    #[test]
    fn test_extract_between_markers_basic() {
        let content = "prompt$ echo ...\n__TCB_S_abc\nline1\nline2\n__TCB_E_abc:0\nprompt$";
        let (output, rc) = extract_between_markers(content, "__TCB_S_abc", "__TCB_E_abc");
        assert_eq!(output, "line1\nline2");
        assert_eq!(rc, Some(0));
    }

    #[test]
    fn test_extract_between_markers_nonzero_exit() {
        let content = "__TCB_S_x\nfail\n__TCB_E_x:127\n";
        let (output, rc) = extract_between_markers(content, "__TCB_S_x", "__TCB_E_x");
        assert_eq!(output, "fail");
        assert_eq!(rc, Some(127));
    }

    #[test]
    fn test_extract_between_markers_no_exit_code() {
        let content = "__TCB_S_x\nout\n__TCB_E_x\n";
        let (output, rc) = extract_between_markers(content, "__TCB_S_x", "__TCB_E_x");
        assert_eq!(output, "out");
        assert_eq!(rc, None);
    }

    #[test]
    fn test_extract_between_markers_missing() {
        let content = "no markers here";
        let (output, rc) = extract_between_markers(content, "__TCB_S_x", "__TCB_E_x");
        assert_eq!(output, "no markers here");
        assert_eq!(rc, None);
    }

    #[test]
    fn test_generate_seq_id_unique() {
        let id1 = generate_seq_id();
        std::thread::sleep(Duration::from_millis(2));
        let id2 = generate_seq_id();
        assert_ne!(id1, id2);
    }

    #[test]
    fn test_capture_mode_as_str() {
        assert_eq!(CaptureMode::ShellIntegration.as_str(), "shell-integration");
        assert_eq!(CaptureMode::PipePane.as_str(), "pipe-pane");
        assert_eq!(CaptureMode::Unknown.as_str(), "unknown");
    }
}
```

**Step 3: Verify it compiles and unit tests pass**

Run: `cd src/cli && cargo test -p tcb-core -- capture`
Expected: all unit tests pass

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-core/src/lib.rs src/cli/crates/tcb-core/src/capture.rs
git commit -m "feat: add capture module with mode detection, shell-integration and pipe-pane run"
```

---

## Task 5: Wire Mode Detection into Pane Info

**Files:**
- Modify: `src/cli/crates/tcb-core/src/pane.rs`

**Step 1: Import capture module**

Add to top of `src/cli/crates/tcb-core/src/pane.rs`:

```rust
use crate::capture;
```

**Step 2: Replace hardcoded mode in list_panes**

In `list_panes()`, change the `mode` field assignment from:

```rust
            mode: "unknown".to_string(), // capture mode detection is Phase 2
```

to:

```rust
            mode: capture::detect_mode(&raw.id)
                .map(|m| m.as_str().to_string())
                .unwrap_or_else(|_| "unknown".to_string()),
```

**Step 3: Verify it compiles**

Run: `cd src/cli && cargo check`
Expected: compiles with no errors

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-core/src/pane.rs
git commit -m "feat: wire capture mode detection into pane info"
```

---

## Task 6: `tcb shell-init` CLI Command

**Files:**
- Create: `src/cli/crates/tcb/src/commands/shell_init.rs`
- Modify: `src/cli/crates/tcb/src/commands/mod.rs`
- Modify: `src/cli/crates/tcb/src/main.rs`

**Step 1: Create shell_init.rs**

Create `src/cli/crates/tcb/src/commands/shell_init.rs`:

```rust
const SHELL_SCRIPT: &str = include_str!("../../../tcb-core/shell/tcb-exec.sh");

pub fn run(shell: Option<&str>) {
    let detected;
    let shell_type = match shell {
        Some(s) => s,
        None => {
            detected = std::env::var("SHELL").unwrap_or_default();
            if detected.contains("zsh") {
                "zsh"
            } else {
                "bash"
            }
        }
    };

    match shell_type {
        "bash" | "zsh" => print!("{SHELL_SCRIPT}"),
        other => {
            eprintln!("unsupported shell: {other}. Supported: bash, zsh");
            std::process::exit(1);
        }
    }
}
```

**Step 2: Add module to mod.rs**

Add to `src/cli/crates/tcb/src/commands/mod.rs`:

```rust
pub mod shell_init;
```

**Step 3: Add ShellInit subcommand to main.rs**

Add variant to `Commands` enum in `src/cli/crates/tcb/src/main.rs`:

```rust
    /// Output shell integration script for sourcing
    #[command(name = "shell-init")]
    ShellInit {
        /// Shell type (bash, zsh). Auto-detected from $SHELL if not specified.
        #[arg(long)]
        shell: Option<String>,
    },
```

Add match arm in `main()`:

```rust
        Commands::ShellInit { shell } => commands::shell_init::run(shell.as_deref()),
```

**Step 4: Verify it compiles and runs**

Run: `cd src/cli && cargo build`
Expected: compiles

Run: `cd src/cli && cargo run -- shell-init | head -5`
Expected: first 5 lines of the shell integration script

**Step 5: Commit**

```bash
git add src/cli/crates/tcb/src/commands/shell_init.rs \
        src/cli/crates/tcb/src/commands/mod.rs \
        src/cli/crates/tcb/src/main.rs
git commit -m "feat: add tcb shell-init command"
```

---

## Task 7: `tcb run` CLI Command

**Files:**
- Create: `src/cli/crates/tcb/src/commands/run.rs`
- Modify: `src/cli/crates/tcb/src/commands/mod.rs`
- Modify: `src/cli/crates/tcb/src/main.rs`

**Step 1: Create run.rs**

Create `src/cli/crates/tcb/src/commands/run.rs`:

```rust
use std::time::{Duration, Instant};
use tcb_core::capture;
use tcb_core::output::{print_json, RunResponse};
use tcb_core::pane;

pub fn run(target: &str, command: &str, timeout: u64, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let start = Instant::now();
    let result = match capture::run_command(&pane_id, command, Duration::from_secs(timeout)) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let elapsed = format!("{:.1}s", start.elapsed().as_secs_f64());
    let line_count = result.output.lines().count();

    if plain {
        print!("{}", result.output);
        if let Some(rc) = result.exit_code {
            eprintln!("[exit {}]", rc);
        }
    } else {
        print_json(&RunResponse {
            status: "completed".to_string(),
            exit_code: result.exit_code,
            pane: info,
            output: result.output,
            lines: line_count,
            truncated: false,
            redacted: 0,
            elapsed,
            mode: result.mode.as_str().to_string(),
        });
    }
}
```

**Step 2: Add module to mod.rs**

Add to `src/cli/crates/tcb/src/commands/mod.rs`:

```rust
pub mod run;
```

**Step 3: Add Run subcommand to main.rs**

Add variant to `Commands` enum in `src/cli/crates/tcb/src/main.rs`:

```rust
    /// Execute a command in a pane and capture output
    Run {
        /// Pane codeword (or raw ID with --force)
        target: String,

        /// Command to execute
        command: String,

        /// Timeout in seconds
        #[arg(long, default_value = "30")]
        timeout: u64,
    },
```

Add match arm in `main()`:

```rust
        Commands::Run {
            target,
            command,
            timeout,
        } => commands::run::run(&target, &command, timeout, cli.force, cli.plain),
```

**Step 4: Verify it compiles**

Run: `cd src/cli && cargo build`
Expected: compiles with no errors

**Step 5: Commit**

```bash
git add src/cli/crates/tcb/src/commands/run.rs \
        src/cli/crates/tcb/src/commands/mod.rs \
        src/cli/crates/tcb/src/main.rs
git commit -m "feat: add tcb run command with shell-integration and pipe-pane modes"
```

---

## Task 8: Integration Tests — shell-init

**Files:**
- Create: `src/cli/crates/tcb/tests/integration/test_shell_init.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`

**Step 1: Create test_shell_init.rs**

Create `src/cli/crates/tcb/tests/integration/test_shell_init.rs`:

```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_shell_init_outputs_script() {
    let tcb = tcb_bin();
    let output = Command::new(&tcb)
        .args(["shell-init"])
        .output()
        .expect("tcb shell-init failed");

    assert!(output.status.success());
    let script = String::from_utf8_lossy(&output.stdout);
    assert!(
        script.contains("__tcb_exec"),
        "script should define __tcb_exec function"
    );
    assert!(
        script.contains("@tcb_mode"),
        "script should set @tcb_mode pane option"
    );
    assert!(
        script.contains("wait-for"),
        "script should signal via tmux wait-for"
    );
}

#[test]
fn test_shell_init_with_shell_flag() {
    let tcb = tcb_bin();

    for shell in &["bash", "zsh"] {
        let output = Command::new(&tcb)
            .args(["shell-init", "--shell", shell])
            .output()
            .expect("tcb shell-init --shell failed");

        assert!(output.status.success(), "shell-init --shell {shell} failed");
        let script = String::from_utf8_lossy(&output.stdout);
        assert!(script.contains("__tcb_exec"));
    }
}

#[test]
fn test_shell_init_unsupported_shell() {
    let tcb = tcb_bin();
    let output = Command::new(&tcb)
        .args(["shell-init", "--shell", "fish"])
        .output()
        .expect("tcb shell-init --shell fish failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unsupported shell"));
}
```

**Step 2: Add module to main.rs**

Add to `src/cli/crates/tcb/tests/integration/main.rs`:

```rust
mod test_shell_init;
```

**Step 3: Run tests**

Run: `cd src/cli && cargo test --test integration test_shell_init -- --test-threads=1`
Expected: all 3 tests pass

**Step 4: Commit**

```bash
git add src/cli/crates/tcb/tests/integration/test_shell_init.rs \
        src/cli/crates/tcb/tests/integration/main.rs
git commit -m "test: add shell-init integration tests"
```

---

## Task 9: Integration Tests — run

**Files:**
- Create: `src/cli/crates/tcb/tests/integration/test_run.rs`
- Modify: `src/cli/crates/tcb/tests/integration/helpers.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`

**Step 1: Add source_shell_integration helper**

Add to `src/cli/crates/tcb/tests/integration/helpers.rs`:

```rust
/// Source shell integration in a test pane so __tcb_exec is available.
pub fn source_shell_integration(tcb: &std::path::Path, pane_id: &str) {
    let tcb_path = tcb.display();
    Command::new("tmux")
        .args([
            "send-keys",
            "-t",
            pane_id,
            "-l",
            &format!("eval \"$({tcb_path} shell-init)\""),
        ])
        .output()
        .unwrap();
    Command::new("tmux")
        .args(["send-keys", "-t", pane_id, "Enter"])
        .output()
        .unwrap();
    // Wait for sourcing to complete
    std::thread::sleep(std::time::Duration::from_millis(500));
}
```

**Step 2: Create test_run.rs**

Create `src/cli/crates/tcb/tests/integration/test_run.rs`:

```rust
use crate::helpers::*;
use std::process::Command;

#[test]
fn test_run_shell_integration_echo() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-run-si", "--pane", &pane1])
        .output()
        .unwrap();

    // Source shell integration
    source_shell_integration(&tcb, &pane1);

    // Run a command
    let output = Command::new(&tcb)
        .args(["run", "test-run-si", "echo hello_world"])
        .output()
        .expect("tcb run failed");

    assert!(
        output.status.success(),
        "tcb run failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert_eq!(json["exit_code"], 0);
    assert!(
        json["output"].as_str().unwrap().contains("hello_world"),
        "output should contain hello_world, got: {}",
        json["output"]
    );
    assert_eq!(json["mode"], "shell-integration");

    teardown_test_session(&session);
}

#[test]
fn test_run_shell_integration_exit_code() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-run-rc", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Run a command that fails
    let output = Command::new(&tcb)
        .args(["run", "test-run-rc", "false"])
        .output()
        .expect("tcb run failed");

    assert!(output.status.success()); // tcb itself exits 0
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["exit_code"], 1);

    teardown_test_session(&session);
}

#[test]
fn test_run_pipe_pane_fallback() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane but do NOT source shell integration
    Command::new(&tcb)
        .args(["mark", "test-run-pp", "--pane", &pane1])
        .output()
        .unwrap();

    // Run — should fall back to pipe-pane
    let output = Command::new(&tcb)
        .args(["run", "test-run-pp", "echo pipe_test_output"])
        .output()
        .expect("tcb run failed");

    assert!(
        output.status.success(),
        "tcb run (pipe-pane) failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert!(
        json["output"].as_str().unwrap().contains("pipe_test_output"),
        "output should contain pipe_test_output, got: {}",
        json["output"]
    );
    assert_eq!(json["mode"], "pipe-pane");

    teardown_test_session(&session);
}

#[test]
fn test_run_multiline_output() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-run-ml", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let output = Command::new(&tcb)
        .args(["run", "test-run-ml", "printf 'line1\\nline2\\nline3\\n'"])
        .output()
        .expect("tcb run failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let out = json["output"].as_str().unwrap();
    assert!(out.contains("line1"));
    assert!(out.contains("line2"));
    assert!(out.contains("line3"));
    assert!(json["lines"].as_u64().unwrap() >= 3);

    teardown_test_session(&session);
}

#[test]
fn test_run_refuses_unregistered_pane() {
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["run", "nonexistent-pane", "echo hi"])
        .output()
        .expect("tcb run failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not registered") || stderr.contains("not found"),
        "should reject unregistered pane, got: {stderr}"
    );
}
```

**Step 3: Add module to main.rs**

Add to `src/cli/crates/tcb/tests/integration/main.rs`:

```rust
mod test_run;
```

**Step 4: Run tests**

Run: `cd src/cli && cargo test --test integration test_run -- --test-threads=1`
Expected: all 5 tests pass

Note: `--test-threads=1` prevents parallel test execution which can cause tmux
session name collisions. The `unique_session_name()` helper prevents most
collisions, but tmux pipe-pane tests are sensitive to timing.

**Step 5: Commit**

```bash
git add src/cli/crates/tcb/tests/integration/test_run.rs \
        src/cli/crates/tcb/tests/integration/helpers.rs \
        src/cli/crates/tcb/tests/integration/main.rs
git commit -m "test: add run command integration tests (shell-integration and pipe-pane)"
```

---

## Task 10: Update SKILL.md

**Files:**
- Modify: `SKILL.md`

**Step 1: Add `run` and `shell-init` to the quick reference table**

Add to the command table in `SKILL.md`, after the `tcb signal` row:

```markdown
| `tcb run <name> <cmd>` | Execute command and capture output (JSON) |
| `tcb shell-init` | Output shell integration script for sourcing |
```

**Step 2: Add a "Running Commands" section**

Add after the "Workflow" section in `SKILL.md`:

```markdown
## Running Commands

### With shell integration (preferred)

Source the shell integration in the target pane first:
```bash
eval "$(tcb shell-init)"
```

Then use `tcb run` for clean output capture:
```bash
tcb run infra "systemctl status nginx"
```

Returns structured JSON with exit code, output, and mode.

### Without shell integration (pipe-pane fallback)

If shell integration isn't sourced, `tcb run` automatically falls back to
pipe-pane mode. Works everywhere but has slightly degraded output
(may include terminal escape sequences, timing-dependent).

### Mode detection

`tcb status <name>` shows the active capture mode (`shell-integration`,
`pipe-pane`, or `unknown`).
```

**Step 3: Commit**

```bash
git add SKILL.md
git commit -m "docs: update SKILL.md with run and shell-init commands"
```

---

## Task 11: Full Build + Smoke Test

**Step 1: Run all unit tests**

Run: `cd src/cli && cargo test -p tcb-core`
Expected: all unit tests pass

**Step 2: Run all integration tests**

Run: `cd src/cli && cargo test --test integration -- --test-threads=1`
Expected: all tests pass (existing + new)

**Step 3: Build release**

Run: `cd src/cli && cargo build --release`
Expected: clean build

**Step 4: Manual smoke test**

```bash
# In a tmux session:
bin/tcb shell-init                          # should output shell script
eval "$(bin/tcb shell-init)"                # source it
bin/tcb mark smoke --pane $(tmux display -p '#{session_name}:#{window_index}.#{pane_index}')
bin/tcb status smoke                        # mode should be "shell-integration"
bin/tcb run smoke "echo hello"              # should return JSON with output
bin/tcb run smoke "ls /nonexistent" --plain  # should show error output
bin/tcb unmark smoke
```

**Step 5: Update Cargo.lock and commit if needed**

```bash
git add src/cli/Cargo.lock
git commit -m "chore: update Cargo.lock for Phase 2"
```
