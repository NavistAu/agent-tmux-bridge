use crate::error::{Result, TcbError};
use crate::handle::Handle;
use crate::tmux;
use std::path::Path;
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

/// Run a command in a pane and capture output (synchronous).
/// Internally uses start_command + await_handle, then cleans up the handle.
pub fn run_command(pane_id: &str, pane_name: Option<&str>, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let mut handle = start_command(pane_id, pane_name, cmd)?;
    if let Err(e) = await_handle(&mut handle, timeout) {
        handle.delete();
        return Err(e);
    }

    let result = RunResult {
        output: handle.output.clone().unwrap_or_default(),
        exit_code: handle.exit_code,
        mode: if handle.mode == "shell-integration" {
            CaptureMode::ShellIntegration
        } else {
            CaptureMode::PipePane
        },
    };

    handle.delete();
    Ok(result)
}

/// Generate a unique sequence ID for coordinating capture.
fn generate_seq_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:x}-{:x}", nanos, std::process::id())
}

/// Escape single quotes for shell embedding: ' becomes '\''
fn escape_single_quotes(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// Marker prefix for pipe-pane capture boundaries.
const MARKER_PREFIX: &str = "__TCB_";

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

/// Start a command asynchronously. Returns a handle for tracking.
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

    tmux::pipe_pane_start(pane_id, &pipe_file)?;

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

/// Check the status of an async command. Updates the handle in-place and on disk.
pub fn poll_handle(handle: &mut Handle) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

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

fn collect_partial_output(handle: &mut Handle) {
    match handle.mode.as_str() {
        "shell-integration" => {
            handle.output = std::fs::read_to_string(&handle.output_file).ok();
            handle.exit_code = handle.rc_file.as_ref()
                .and_then(|f| std::fs::read_to_string(f).ok())
                .and_then(|s| s.trim().parse().ok());
        }
        "pipe-pane" => {
            if let (Some(pf), Some(sm), Some(em)) =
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

/// Block until an async command completes (or timeout).
pub fn await_handle(handle: &mut Handle, timeout: Duration) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

    match handle.mode.as_str() {
        "shell-integration" => await_shell_integration_handle(handle, timeout),
        "pipe-pane" => await_pipe_pane_handle(handle, timeout),
        _ => Err(TcbError::CaptureError("unknown capture mode in handle".to_string())),
    }
}

/// Await shell-integration: use tmux wait-for with rc-file safety checks for the
/// start->await race condition (signal sent before wait-for is registered).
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
    let mut child = std::process::Command::new("tmux")
        .args(["wait-for", &channel])
        .spawn()
        .map_err(TcbError::Io)?;

    let start = Instant::now();
    loop {
        match child.try_wait().map_err(TcbError::Io)? {
            Some(status) => {
                if !status.success() {
                    if Path::new(&rcfile).exists() {
                        return complete_shell_integration_handle(handle);
                    }
                    return Err(TcbError::TmuxCommand("wait-for failed".to_string()));
                }
                return complete_shell_integration_handle(handle);
            }
            None => {
                if Path::new(&rcfile).exists() {
                    child.kill().ok();
                    child.wait().ok();
                    return complete_shell_integration_handle(handle);
                }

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
        if let Ok(content) = std::fs::read_to_string(&pipe_file) {
            if content.contains(&end_marker) {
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

/// Cancel a running async command. Sends C-c to the pane, collects partial output.
pub fn cancel_handle(handle: &mut Handle) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

    tmux::send_signal(&handle.pane_id, "C-c")?;
    std::thread::sleep(Duration::from_millis(300));

    if handle.mode == "pipe-pane" {
        tmux::pipe_pane_stop(&handle.pane_id).ok();
    }

    if let Some(ref channel) = handle.channel {
        let _ = tmux::tmux_cmd(&["wait-for", "-S", channel]);
    }

    collect_partial_output(handle);

    handle.status = "cancelled".to_string();
    handle.elapsed = Some(handle.compute_elapsed());
    handle.cleanup_files();
    handle.save()?;
    Ok(())
}

/// Apply redaction to captured output.
/// When vault is running: deterministic (exact match) first, then heuristic (pattern + entropy).
/// When vault is not running: heuristic-only fallback.
/// Returns the redacted text and total count of replacements.
pub fn redact_output(text: &str) -> (String, u32) {
    // Try vault-based combined redaction first
    match crate::vault::VaultClient::connect() {
        Ok(mut client) => {
            match client.redact(text.to_string()) {
                Ok((redacted, det_count, heur_count)) => {
                    (redacted, det_count + heur_count)
                }
                Err(_) => {
                    // Vault connection succeeded but redact failed — fall back to heuristic
                    heuristic_only_redact(text)
                }
            }
        }
        Err(_) => {
            // No vault running — heuristic-only fallback
            heuristic_only_redact(text)
        }
    }
}

/// Heuristic-only redaction using compiled-in gitleaks rules.
/// Scanner is cached via LazyLock to avoid recompiling regexes on every call.
fn heuristic_only_redact(text: &str) -> (String, u32) {
    use std::sync::LazyLock;
    static SCANNER: LazyLock<crate::heuristic::HeuristicScanner> =
        LazyLock::new(|| crate::heuristic::HeuristicScanner::from_defaults());
    SCANNER.redact(text)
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

    #[test]
    fn test_redact_output_heuristic_fallback() {
        // When vault is not running, heuristic should still catch AWS keys
        // (This test doesn't require a running vault)
        let text = "key is AKIAIOSFODNN7EXAMPLE";
        let (redacted, count) = redact_output(text);
        // Heuristic should catch it even without vault
        assert!(
            !redacted.contains("AKIAIOSFODNN7EXAMPLE"),
            "AWS key should be redacted even without vault"
        );
        assert!(count > 0);
    }
}
