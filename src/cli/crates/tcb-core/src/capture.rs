use crate::error::{Result, TcbError};
use crate::handle::Handle;
use crate::tmux;
use similar::TextDiff;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Compute a unified diff between before and after pane content.
pub fn compute_diff(before: &str, after: &str) -> String {
    let diff = TextDiff::from_lines(before, after);
    let mut result = String::new();
    for hunk in diff.unified_diff().context_radius(3).iter_hunks() {
        result.push_str(&hunk.to_string());
    }
    result
}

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
/// Sends the command exactly as-is (like `tcb send`), waits for completion
/// by monitoring pane_current_command, then reads the new pane output.
pub fn run_command(pane_id: &str, _pane_name: Option<&str>, cmd: &str, timeout: Duration) -> Result<RunResult> {
    // Snapshot pane content before sending
    let before = tmux::capture_pane(pane_id, 500)?;
    let _before_lines: Vec<&str> = before.lines().collect();

    // Get the shell name (what pane_current_command should return to)
    let shell_cmd = get_pane_command(pane_id)?;

    // Send command exactly as the user would type it
    tmux::send_keys(pane_id, cmd, true)?;
    tmux::send_enter(pane_id)?;

    // Wait for completion: command starts (pane_current_command changes),
    // then finishes (returns to shell)
    wait_for_completion(pane_id, &shell_cmd, timeout)?;

    // Small delay for pane content to settle
    std::thread::sleep(Duration::from_millis(50));

    // Capture new pane content and extract the diff
    let after = tmux::capture_pane(pane_id, 500)?;
    let output = extract_new_output(&before, &after, cmd);

    Ok(RunResult {
        output,
        exit_code: None, // not available without shell integration
        mode: CaptureMode::Unknown,
    })
}

/// Get the current command running in a pane.
fn get_pane_command(pane_id: &str) -> Result<String> {
    let format = "#{pane_current_command}";
    let output = tmux::tmux_cmd(&["display-message", "-t", pane_id, "-p", format])?;
    Ok(output.trim().to_string())
}

/// Wait for a command to complete in a pane.
///
/// Strategy: after sending the command, wait for the pane content to stabilize
/// AND for the process to return to the shell. We use a two-signal approach:
///
/// 1. Pane content must change (command produced output or prompt returned)
/// 2. Content must stop changing for 200ms (output is done)
/// 3. pane_current_command must be back to the shell
///
/// For builtins (echo, cd, etc.) pane_current_command never changes from the
/// shell, so we rely on content stabilization alone — once new content appears
/// and stops changing, the command is done.
fn wait_for_completion(pane_id: &str, shell_cmd: &str, timeout: Duration) -> Result<()> {
    let start = Instant::now();

    // Wait a moment for the command to start executing
    std::thread::sleep(Duration::from_millis(50));

    let mut last_content = tmux::capture_pane(pane_id, 500)?;
    let mut stable_since: Option<Instant> = None;
    let stable_threshold = Duration::from_millis(200);

    loop {
        if start.elapsed() > timeout {
            return Err(TcbError::Timeout(timeout.as_secs()));
        }

        if !tmux::pane_exists(pane_id)? {
            return Err(TcbError::CaptureError("pane died during command".to_string()));
        }

        let current_content = tmux::capture_pane(pane_id, 500)?;
        let current_cmd = get_pane_command(pane_id)?;

        if current_content != last_content {
            // Content is still changing
            last_content = current_content;
            stable_since = None;
        } else {
            // Content is stable
            if stable_since.is_none() {
                stable_since = Some(Instant::now());
            }

            if let Some(since) = stable_since {
                if since.elapsed() >= stable_threshold && current_cmd == shell_cmd {
                    // Content stable + shell prompt back = done
                    return Ok(());
                }
            }
        }

        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Extract command output by diffing before/after pane captures.
///
/// The last line of `before` is the prompt (e.g. `❯`). In `after`, we find
/// the line containing our command (which starts with the prompt + command),
/// and the same prompt line reappears at the end after the output.
/// Everything between is the command's output.
fn extract_new_output(before: &str, after: &str, cmd: &str) -> String {
    let before_clean = strip_ansi(before);
    let after_clean = strip_ansi(after);

    let before_lines: Vec<&str> = before_clean.lines().collect();
    let after_lines: Vec<&str> = after_clean.lines().collect();

    // The prompt indicator is the last non-empty line of `before`.
    // This same line (without the command text) appears at the end of `after`.
    let prompt_line = match before_lines.iter().rposition(|l| !l.trim().is_empty()) {
        Some(idx) => before_lines[idx].trim(),
        None => return String::new(),
    };

    // Find the command line in `after` (last occurrence containing cmd text)
    let cmd_idx = match after_lines.iter().rposition(|line| line.contains(cmd)) {
        Some(idx) => idx,
        None => return String::new(),
    };

    // Find the new prompt at the end of `after`: the last line that matches
    // the prompt indicator (trimmed). Search from after cmd_idx only.
    let prompt_idx = after_lines.iter()
        .enumerate()
        .rev()
        .find(|(i, line)| *i > cmd_idx && line.trim() == prompt_line)
        .map(|(i, _)| i);

    let output_end = match prompt_idx {
        Some(idx) => idx,
        None => {
            // No prompt found after command — take everything after cmd line
            after_lines.len()
        }
    };

    if output_end <= cmd_idx + 1 {
        return String::new();
    }

    // Check for multi-line prompt: lines between cmd output and prompt_idx
    // that are part of the prompt (e.g. status bar). We identify these by
    // checking if the lines just above prompt_idx in `after` match the lines
    // just above the prompt in `before` (same relative position).
    let mut adjusted_end = output_end;
    let before_prompt_idx = before_lines.iter()
        .rposition(|l| l.trim() == prompt_line)
        .unwrap_or(0);

    // Walk backwards from prompt_idx, matching against before's pre-prompt lines
    for offset in 1.. {
        let ai = match adjusted_end.checked_sub(offset) {
            Some(i) if i > cmd_idx => i,
            _ => break,
        };
        let bi = match before_prompt_idx.checked_sub(offset) {
            Some(i) => i,
            None => break,
        };
        // Only strip if the before line is NOT command output (i.e. it existed
        // before the command was sent, in the pre-prompt area)
        let before_line = before_lines[bi].trim();
        let after_line = after_lines[ai].trim();
        // Only match long lines (≥15 chars) to avoid false positives on
        // short output like "hello" or "ok" that coincidentally matches.
        // Prompt status bars are typically long (paths, git info, timestamps).
        if before_line.len() >= 15 && similar_prompt_line(before_line, after_line) {
            if before_prompt_idx - bi <= 5 {
                adjusted_end = ai;
            } else {
                break;
            }
        } else {
            break;
        }
    }

    if adjusted_end <= cmd_idx + 1 {
        return String::new();
    }

    after_lines[cmd_idx + 1..adjusted_end].join("\n")
}

/// Check if two lines are similar enough to be the same prompt element
/// (e.g. status bar where only the timestamp differs).
fn similar_prompt_line(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    // Must share a long common prefix (>70% of shorter line)
    let min_len = a.len().min(b.len());
    if min_len < 10 {
        return false; // short lines are too ambiguous
    }
    let common = a.chars().zip(b.chars()).take_while(|(ca, cb)| ca == cb).count();
    common > min_len * 7 / 10
}

// ---------------------------------------------------------------------------
// Async model (start/poll/await/cancel) — uses legacy capture modes
// These will be replaced by the event bus in a future phase.
// ---------------------------------------------------------------------------

/// Generate a unique sequence ID for coordinating capture.
fn generate_seq_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:x}-{:x}", nanos, std::process::id())
}

/// Escape single quotes for shell embedding: ' becomes '\''
#[cfg(test)]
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
fn extract_between_markers(content: &str, start_marker: &str, end_marker: &str) -> (String, Option<i32>) {
    let cleaned = strip_ansi(content);
    let lines: Vec<&str> = cleaned.lines().collect();

    let start_idx = lines.iter().position(|line| line.trim() == start_marker);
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
            (cleaned, None)
        }
    }
}

/// Start a command asynchronously. Returns a handle for tracking.
/// Uses pipe-pane mode for async commands (markers are acceptable here
/// since the user explicitly chose async execution).
pub fn start_command(pane_id: &str, pane_name: Option<&str>, cmd: &str) -> Result<Handle> {
    start_pipe_pane(pane_id, pane_name, cmd)
}

/// Timestamp as epoch seconds string (for Handle.started_at).
fn timestamp_now() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
        .to_string()
}

/// Start a command using pipe-pane — start pipe-pane, send markers, return immediately.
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

    poll_pipe_pane_handle(handle)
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

fn collect_partial_output(handle: &mut Handle) {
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

/// Block until an async command completes (or timeout).
pub fn await_handle(handle: &mut Handle, timeout: Duration) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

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

    tmux::pipe_pane_stop(&handle.pane_id).ok();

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
    fn test_extract_between_markers() {
        let content = "some stuff\n__TCB_S_abc\nline1\nline2\n__TCB_E_abc:0\nmore stuff\n";
        let (output, exit_code) = extract_between_markers(content, "__TCB_S_abc", "__TCB_E_abc");
        assert_eq!(output, "line1\nline2");
        assert_eq!(exit_code, Some(0));
    }

    #[test]
    fn test_extract_between_markers_no_markers() {
        let content = "just plain text\n";
        let (output, exit_code) = extract_between_markers(content, "__TCB_S_xyz", "__TCB_E_xyz");
        // strip_ansi doesn't trim trailing newlines, so the cleaned output retains it
        assert_eq!(output.trim(), "just plain text");
        assert_eq!(exit_code, None);
    }

    #[test]
    fn test_extract_between_markers_nonzero_exit() {
        let content = "__TCB_S_foo\nerror output\n__TCB_E_foo:127\n";
        let (output, exit_code) = extract_between_markers(content, "__TCB_S_foo", "__TCB_E_foo");
        assert_eq!(output, "error output");
        assert_eq!(exit_code, Some(127));
    }

    #[test]
    fn test_extract_new_output_simple_prompt() {
        let before = "old stuff\n❯";
        let after = "old stuff\n❯ echo hello\nhello\n❯";
        let output = extract_new_output(before, after, "echo hello");
        assert_eq!(output, "hello");
    }

    #[test]
    fn test_extract_new_output_multiline_prompt() {
        // Two-line prompt: status line + prompt char (matches real user's prompt)
        let before = "old stuff\n~/.claude/skills/tmux-claude-bridge phase5 ?4                    21:14:11\n❯";
        let after = "old stuff\n~/.claude/skills/tmux-claude-bridge phase5 ?4                    21:14:11\n❯ echo hello\nhello\n~/.claude/skills/tmux-claude-bridge phase5 ?4                    21:14:12\n❯";
        let output = extract_new_output(before, after, "echo hello");
        assert_eq!(output, "hello");
    }

    #[test]
    fn test_extract_new_output_no_output() {
        let before = "old stuff\n❯";
        let after = "old stuff\n❯ true\n❯";
        let output = extract_new_output(before, after, "true");
        assert_eq!(output, "");
    }

    #[test]
    fn test_extract_new_output_multiline_output() {
        let before = "old stuff\n❯";
        let after = "old stuff\n❯ ls\nfile1\nfile2\nfile3\n❯";
        let output = extract_new_output(before, after, "ls");
        assert_eq!(output, "file1\nfile2\nfile3");
    }

    #[test]
    fn test_extract_new_output_real_capture_data() {
        // Actual data from tmux capture-pane -p (from real testing)
        let before = concat!(
            "❯ echo this is run\n",
            "this is run\n",
            "❯ echo test_capture_output_12345\n",
            "test_capture_output_12345\n",
            "~/.claude/skills/tmux-claude-bridge phase5-heuristic-redaction ?4                    21:19:56\n",
            "❯",
        );
        let after = concat!(
            "❯ echo test_capture_output_12345\n",
            "test_capture_output_12345\n",
            "❯ echo test_capture_12345\n",
            "test_capture_12345\n",
            "~/.claude/skills/tmux-claude-bridge phase5-heuristic-redaction ?4                    21:20:09\n",
            "❯",
        );
        let output = extract_new_output(before, after, "echo test_capture_12345");
        assert_eq!(output, "test_capture_12345");
    }

    #[test]
    fn test_extract_new_output_repeated_command() {
        // Same command run multiple times — should extract the last occurrence's output
        let before = "❯ echo hello\nhello\n❯ echo hello\nhello\n❯";
        let after = "❯ echo hello\nhello\n❯ echo hello\nhello\n❯ echo hello\nhello\n❯";
        let output = extract_new_output(before, after, "echo hello");
        assert_eq!(output, "hello");
    }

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

    #[test]
    fn test_redact_output_heuristic_fallback() {
        let text = "key is AKIAIOSFODNN7EXAMPLE";
        let (redacted, count) = redact_output(text);
        assert!(
            !redacted.contains("AKIAIOSFODNN7EXAMPLE"),
            "AWS key should be redacted even without vault"
        );
        assert!(count > 0);
    }
}
