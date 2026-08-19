use crate::error::{Result, TcbError};
use crate::handle::{CaptureStrategy, Handle};
use crate::pane_id::PaneId;
use crate::sentinel::{self, ShellSyntax};
use crate::stability::Stability;
use crate::tmux;
use regex::Regex;
use similar::TextDiff;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Default `capture-pane` history depth for diff and stabilization paths.
/// A judgement call, not a measured optimum: well beyond a typical screen
/// height, while cutting the diff base substantially versus the prior
/// hardcoded 500. Does not apply to `probe.rs` (calibration captures need
/// to see the same region twice) or `find.rs` (its own, smaller, deliberately
/// chosen search window).
pub const CAPTURE_DEPTH: u32 = 200;

/// Cap on `Handle::poll_samples`, matching `Stability`'s rolling window
/// (see `stability.rs`'s `WINDOW`) — no point persisting more history than
/// the predicate ever looks at.
const POLL_STABILITY_WINDOW: usize = 5;

/// Compute a unified diff between before and after pane content.
pub fn compute_diff(before: &str, after: &str) -> String {
    let diff = TextDiff::from_lines(before, after);
    let mut result = String::new();
    for hunk in diff.unified_diff().context_radius(3).iter_hunks() {
        result.push_str(&hunk.to_string());
    }
    result
}

/// Result of running a command in a pane.
///
/// Invariant: `diff` is the cleaned output presented to the caller. On the
/// sentinel path `after` is a raw capture that may still contain the sentinel
/// line (the integration path leaves no marker); callers should prefer `diff`.
pub struct RunResult {
    pub command: String,
    pub before: String,
    pub after: String,
    pub diff: String,
    pub pane_current_command: String,
    pub exit_code: Option<i32>,
}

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
    let pipe_file = std::env::temp_dir()
        .join(format!("tb-pipe-{nonce}"))
        .to_string_lossy()
        .into_owned();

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

    // If the pipe never starts, remove the file we just created (the teardown
    // below only runs after the closure, which we don't reach on this error).
    tmux::pipe_pane_start(pane, &pipe_file).inspect_err(|_e| {
        let _ = std::fs::remove_file(Path::new(&pipe_file));
    })?;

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
                let after = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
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

/// Run a command synchronously: capture, send, stabilize, capture, diff.
pub fn run_command(pane: &PaneId, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let before = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
    let (kind, norm_cmd) = crate::pane_kind::detect_full(pane)?;

    let (after, exit_code) = match kind {
        crate::pane_kind::PaneKind::Shell if is_integrated(pane) => {
            let nonce = safe_nonce();
            tmux::set_pane_option(pane, "@tb_pending", &nonce)?;
            tmux::send_keys(pane, cmd, true)?; // verbatim — no wrapper
            tmux::send_enter(pane)?;
            let (code, after) = match await_integration(pane, &nonce, timeout) {
                Ok(r) => r,
                Err(e) => {
                    // On timeout/error, clear @tb_pending so a stale nonce can't
                    // be mis-consumed by a later command's preexec, and drop the
                    // nonce-keyed options rather than leaking them.
                    let _ = tmux::unset_pane_option(pane, "@tb_pending");
                    let _ = tmux::unset_pane_option(pane, &format!("@tb_done_{nonce}"));
                    let _ = tmux::unset_pane_option(pane, &format!("@tb_exit_{nonce}"));
                    return Err(e);
                }
            };
            let diff = compute_diff(&before, &after); // no sentinel to strip
            return Ok(RunResult {
                command: cmd.to_string(),
                before,
                after,
                diff,
                pane_current_command: get_pane_command(pane)?,
                exit_code: code,
            });
        }
        crate::pane_kind::PaneKind::Shell | crate::pane_kind::PaneKind::Ssh => {
            // ssh: remote shell unknown -> POSIX. local: fish gets fish syntax.
            let syntax = if matches!(kind, crate::pane_kind::PaneKind::Shell) && norm_cmd == "fish"
            {
                ShellSyntax::Fish
            } else {
                ShellSyntax::Posix
            };
            let nonce = generate_seq_id();
            let (code, after_raw) = run_sentinel(pane, cmd, syntax, &nonce, timeout)?;
            let diff_raw = compute_diff(&before, &after_raw);
            let after_clean = sentinel::strip_sentinel(&diff_raw, &nonce);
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
            let after = wait_for_stabilization(pane, &before, timeout)?;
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

/// Wait for pane content to stabilize after sending a command.
/// Returns the stabilized pane content (already ANSI-stripped).
///
/// "Stable" is judged by the volatility-tolerant comparator (`Stability`):
/// a line that keeps changing on its own cadence (a spinner, an elapsed-time
/// counter) is excluded from the comparison rather than defeating it forever.
fn wait_for_stabilization(pane: &PaneId, before: &str, timeout: Duration) -> Result<String> {
    wait_for_condition(pane, before, None, timeout).map(|(content, _)| content)
}

/// Lines present in `after` that were not present in `before`, in `after`'s
/// order — i.e. content the awaited command actually produced, not whatever
/// was already on screen (up to `CAPTURE_DEPTH` lines of scrollback) when it
/// started. A line-level diff rather than set subtraction so a line that
/// merely scrolled up unchanged is not misread as newly produced.
fn new_lines(before: &str, after: &str) -> Vec<String> {
    use similar::ChangeTag;
    TextDiff::from_lines(before, after)
        .iter_all_changes()
        .filter(|c| c.tag() == ChangeTag::Insert)
        .map(|c| {
            c.as_str()
                .unwrap_or_default()
                .trim_end_matches('\n')
                .to_string()
        })
        .collect()
}

/// Block until pane content matches `until` (if given) or has stabilized
/// (`Stability::is_stable`, tolerating a spinner/clock line), or `timeout`
/// elapses. Shared implementation behind `wait_for_stabilization` (no
/// content condition — `run_command`'s repl/tui/unknown path,
/// `cancel_handle`'s post-interrupt settle) and `await_handle`'s
/// `Diff`-strategy arm (`--until`, tranche G): a `Diff` handle otherwise has
/// only the idle predicate as a completion signal, which can only time out
/// against a pane that legitimately never goes idle (a build log that keeps
/// printing after success, a chatty dashboard).
///
/// `until` is matched only against `new_lines(before, current)` — content
/// produced since `before` was captured — never against the raw current
/// capture. Without this, `--until` fires on stale scrollback already on
/// screen when the awaited command started (a leftover status line, a REPL
/// prompt), reporting completion before the command has produced anything.
///
/// With `until: None` the regex check is a no-op branch each iteration
/// (`new_lines` is not even computed), so `run_command`/`cancel_handle` see
/// no behavior change from pre-tranche-G `wait_for_stabilization`.
///
/// Returns `(final_content, matched_line)`: `matched_line` is `Some` only
/// when `until` fired before stabilization did.
fn wait_for_condition(
    pane: &PaneId,
    before: &str,
    until: Option<&Regex>,
    timeout: Duration,
) -> Result<(String, Option<String>)> {
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(50));
    let mut stability = Stability::new();
    let mut current = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
    stability.push(&current);

    loop {
        if let Some(re) = until {
            let matched = new_lines(before, &current)
                .into_iter()
                .find(|l| re.is_match(l));
            if let Some(line) = matched {
                return Ok((current, Some(line)));
            }
        }

        if start.elapsed() > timeout {
            return Err(TcbError::Timeout(timeout.as_secs()));
        }
        if !tmux::pane_exists(pane)? {
            return Err(TcbError::CaptureError("pane died during command".into()));
        }

        std::thread::sleep(Duration::from_millis(50));
        current = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
        stability.push(&current);

        if stability.is_stable() {
            return Ok((current, None));
        }
    }
}

/// Block until `pane`'s screen matches `until` (if given), has been stable
/// (per `Stability`, which tolerates a spinner/clock line — spec §5) for at
/// least `idle_ms` (if given), or `timeout` elapses — whichever predicate
/// fires first (tranche B, task 7, spec §4). Neither predicate is given by
/// `tb watch`'s CLI layer when both `until`/`idle_ms` are `None`; the
/// `--idle 500` default is applied by the caller before this is reached.
///
/// Returns `(final_content, matched_line)`: `matched_line` is `Some` only
/// when `until` fired. On timeout or a dead pane, returns `Err` — the
/// caller must not persist a new view baseline in that case (spec §4: a
/// timeout leaves the view untouched so a retry still deltas correctly).
///
/// Samples on the same 50ms cadence `wait_for_stabilization` uses. The idle
/// predicate fires once `Stability::is_stable()` has held continuously for
/// `idle_ms`, tracked via `stable_since`: reset to `None` the moment
/// stability breaks, so a spinner settling and then changing again cannot
/// be mistaken for having been stable since the earlier window.
pub fn watch_pane(
    pane: &PaneId,
    until: Option<&Regex>,
    idle_ms: Option<u64>,
    timeout: Duration,
) -> Result<(String, Option<String>)> {
    let start = Instant::now();
    let mut stability = Stability::new();
    let mut stable_since: Option<Instant> = None;

    loop {
        if start.elapsed() > timeout {
            return Err(TcbError::Timeout(timeout.as_secs()));
        }
        if !tmux::pane_exists(pane)? {
            return Err(TcbError::CaptureError("pane died while watching".into()));
        }

        let content = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
        stability.push(&content);

        if let Some(re) = until {
            let matched = content.lines().find(|l| re.is_match(l)).map(str::to_string);
            if let Some(line) = matched {
                return Ok((content, Some(line)));
            }
        }

        if let Some(ms) = idle_ms {
            if stability.is_stable() {
                let since = *stable_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_millis(ms) {
                    return Ok((content, None));
                }
            } else {
                stable_since = None;
            }
        }

        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Get the current command running in a pane.
pub fn get_pane_command(pane: &PaneId) -> Result<String> {
    let format = "#{pane_current_command}";
    let output = tmux::tmux_cmd(&["display-message", "-t", pane.as_str(), "-p", format])?;
    Ok(output.trim().to_string())
}

/// True if the pane has shell integration active (set by `tb init`).
fn is_integrated(pane: &PaneId) -> bool {
    matches!(tmux::get_pane_option(pane, "@tb_integrated"), Ok(Some(_)))
}

/// Generate a nonce safe for tmux option/channel names ([A-Za-z0-9_]).
fn safe_nonce() -> String {
    generate_seq_id().replace('-', "_")
}

/// Block until the integration hooks publish completion for `nonce`, or
/// timeout. Source of truth is the persisted `@tb_done_<nonce>` option;
/// `wait-for` is only a wake hint (so a completion that landed before we
/// started waiting is never missed). Returns (exit_code, after_capture).
fn await_integration(
    pane: &PaneId,
    nonce: &str,
    timeout: Duration,
) -> Result<(Option<i32>, String)> {
    let done_opt = format!("@tb_done_{nonce}");
    let exit_opt = format!("@tb_exit_{nonce}");
    let channel = format!("tb_done_{nonce}");
    let start = Instant::now();
    loop {
        if matches!(tmux::get_pane_option(pane, &done_opt), Ok(Some(_))) {
            let code = tmux::get_pane_option(pane, &exit_opt)
                .ok()
                .flatten()
                .and_then(|s| s.trim().parse::<i32>().ok());
            // Clear all three options BEFORE capturing — if capture errors we
            // still don't leak them. `@tb_pending` is normally cleared by the
            // shell's preexec hook, but clear it defensively so a stale nonce
            // can never be mis-consumed by the next command's preexec.
            let _ = tmux::unset_pane_option(pane, &done_opt);
            let _ = tmux::unset_pane_option(pane, &exit_opt);
            let _ = tmux::unset_pane_option(pane, "@tb_pending");
            let after = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
            return Ok((code, after));
        }
        if start.elapsed() > timeout {
            return Err(TcbError::Timeout(timeout.as_secs()));
        }
        if !tmux::pane_exists(pane)? {
            return Err(TcbError::CaptureError("pane died during command".into()));
        }
        // Wake hint: returns on signal or its own short timeout; we re-check
        // the option either way.
        let _ = tmux::wait_for(&channel, Duration::from_millis(500));
    }
}

/// Generate a unique sequence ID for coordinating capture.
fn generate_seq_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:x}-{:x}", nanos, std::process::id())
}

/// Timestamp as epoch seconds string (for Handle.started_at).
fn timestamp_now() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
        .to_string()
}

/// Strip ANSI escape sequences and carriage returns from captured output.
pub fn strip_ansi(s: &str) -> String {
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

/// Start a command asynchronously. Returns a handle for tracking.
pub fn start_command(pane: &PaneId, pane_name: Option<&str>, cmd: &str) -> Result<Handle> {
    let before = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
    let (kind, norm_cmd) = crate::pane_kind::detect_full(pane)?;
    let id = generate_seq_id();
    let server_pid = tmux::server_pid()?;

    let (strategy, nonce, pipe_file) = match kind {
        crate::pane_kind::PaneKind::Shell if is_integrated(pane) => {
            let nonce = safe_nonce();
            tmux::set_pane_option(pane, "@tb_pending", &nonce)?;
            tmux::send_keys(pane, cmd, true)?;
            tmux::send_enter(pane)?;
            (CaptureStrategy::Integration, Some(nonce), None)
        }
        crate::pane_kind::PaneKind::Shell | crate::pane_kind::PaneKind::Ssh => {
            let syntax = if matches!(kind, crate::pane_kind::PaneKind::Shell) && norm_cmd == "fish"
            {
                ShellSyntax::Fish
            } else {
                ShellSyntax::Posix
            };
            let nonce = generate_seq_id();
            let pipe_file = std::env::temp_dir()
                .join(format!("tb-pipe-{nonce}"))
                .to_string_lossy()
                .into_owned();
            {
                use std::os::unix::fs::OpenOptionsExt;
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .truncate(true)
                    .write(true)
                    .mode(0o600)
                    .open(&pipe_file);
            }
            // Build the wrapped command first so a malformed command (e.g.
            // trailing `&`) fails before we attach the pipe.
            let wrapped = sentinel::build_sentinel(cmd, syntax, &nonce)?;
            // On pipe failure remove the temp file and propagate, so we never
            // persist a Sentinel handle pointing at a pipe that never started.
            tmux::pipe_pane_start(pane, &pipe_file).inspect_err(|_e| {
                let _ = std::fs::remove_file(Path::new(&pipe_file));
            })?;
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
        poll_samples: Vec::new(),
        pane_kind: Some(kind),
        capture_strategy: strategy,
        nonce,
        pipe_file,
        exit_code: None,
    };
    handle.save()?;
    Ok(handle)
}

/// Check the status of an async command.
/// Detects completion by comparing current pane content against the previous
/// poll snapshot. If the content hasn't changed since the last poll AND
/// differs from the before-snapshot, the command is considered completed.
/// This requires at least two polls to detect completion.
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

    let current = strip_ansi(&tmux::capture_pane(&handle.pane_id, CAPTURE_DEPTH)?);

    match handle.capture_strategy {
        CaptureStrategy::Integration => {
            let nonce = handle.nonce.clone().unwrap_or_default();
            let done_opt = format!("@tb_done_{nonce}");
            let exit_opt = format!("@tb_exit_{nonce}");
            if matches!(
                tmux::get_pane_option(&handle.pane_id, &done_opt),
                Ok(Some(_))
            ) {
                handle.exit_code = tmux::get_pane_option(&handle.pane_id, &exit_opt)
                    .ok()
                    .flatten()
                    .and_then(|s| s.trim().parse::<i32>().ok());
                handle.diff = Some(compute_diff(&handle.before_snapshot, &current));
                handle.status = "completed".to_string();
                handle.elapsed = Some(handle.compute_elapsed());
                let _ = tmux::unset_pane_option(&handle.pane_id, &done_opt);
                let _ = tmux::unset_pane_option(&handle.pane_id, &exit_opt);
            } else {
                handle.diff = Some(compute_diff(&handle.before_snapshot, &current));
            }
        }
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
            handle.diff = Some(compute_diff(&handle.before_snapshot, &current));
            if current != handle.before_snapshot {
                // Replay the persisted rolling window (populated by earlier
                // polls) plus this sample through the volatility-tolerant
                // predicate. A single exact-equality comparison against the
                // previous poll (the old behaviour) never settles on an
                // animated pane; accumulating history across polls lets the
                // predicate eventually classify the animated line as
                // volatile and exclude it.
                let mut stability = Stability::new();
                for sample in &handle.poll_samples {
                    stability.push(sample);
                }
                stability.push(&current);
                if stability.is_stable() {
                    handle.status = "completed".to_string();
                    handle.elapsed = Some(handle.compute_elapsed());
                }
            }
            handle.poll_samples.push(current);
            if handle.poll_samples.len() > POLL_STABILITY_WINDOW {
                handle.poll_samples.remove(0);
            }
        }
    }

    handle.save()?;
    Ok(())
}

/// Block until an async command completes (content stabilizes) or timeout.
///
/// `until`, when given, is raced against the handle's own completion signal
/// in its `Diff`-strategy arm only (tranche G — see
/// `docs/plans/2026-08-19-await-until.md`): `Integration`/`Sentinel`
/// handles already have an exact exit-code-based signal and ignore it.
/// Returns the line that matched `until`, if it fired before the handle's
/// own signal did; `None` otherwise (including when `until` is absent).
pub fn await_handle(
    handle: &mut Handle,
    timeout: Duration,
    until: Option<&Regex>,
) -> Result<Option<String>> {
    if handle.status != "running" {
        return Ok(None);
    }

    let mut matched = None;
    match handle.capture_strategy {
        CaptureStrategy::Integration => {
            let nonce = handle.nonce.clone().unwrap_or_default();
            match await_integration(&handle.pane_id, &nonce, timeout) {
                Ok((code, after)) => {
                    handle.exit_code = code;
                    handle.diff = Some(compute_diff(&handle.before_snapshot, &after));
                    handle.status = "completed".to_string();
                }
                Err(TcbError::CaptureError(_)) => {
                    handle.status = "pane_dead".to_string();
                }
                Err(e) => return Err(e),
            }
        }
        CaptureStrategy::Sentinel => {
            let nonce = handle.nonce.clone().unwrap_or_default();
            let pipe = handle.pipe_file.clone().unwrap_or_default();
            let start = Instant::now();
            loop {
                if start.elapsed() > timeout {
                    // The command is still running — leave the pipe attached and
                    // the handle "running" so a later poll/await can still detect
                    // completion. Do NOT tear down here.
                    return Err(TcbError::Timeout(timeout.as_secs()));
                }
                if !tmux::pane_exists(&handle.pane_id)? {
                    handle.status = "pane_dead".to_string();
                    break;
                }
                let content = std::fs::read_to_string(&pipe).unwrap_or_default();
                if let Some(code) = crate::sentinel::find_exit(&content, &nonce) {
                    let after = strip_ansi(&tmux::capture_pane(&handle.pane_id, CAPTURE_DEPTH)?);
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
            let (after, m) =
                wait_for_condition(&handle.pane_id, &handle.before_snapshot, until, timeout)?;
            handle.diff = Some(compute_diff(&handle.before_snapshot, &after));
            handle.status = "completed".to_string();
            matched = m;
        }
    }

    handle.elapsed = Some(handle.compute_elapsed());
    handle.save()?;
    Ok(matched)
}

/// Cancel a running async command.
pub fn cancel_handle(handle: &mut Handle) -> Result<()> {
    if handle.status != "running" {
        return Ok(());
    }

    if handle.capture_strategy == CaptureStrategy::Integration
        && let Some(ref nonce) = handle.nonce
    {
        let _ = tmux::unset_pane_option(&handle.pane_id, &format!("@tb_done_{nonce}"));
        let _ = tmux::unset_pane_option(&handle.pane_id, &format!("@tb_exit_{nonce}"));
        let _ = tmux::unset_pane_option(&handle.pane_id, "@tb_pending");
    }

    if handle.capture_strategy == CaptureStrategy::Sentinel {
        let _ = tmux::pipe_pane_stop(&handle.pane_id);
        if let Some(ref pipe) = handle.pipe_file {
            let _ = std::fs::remove_file(pipe);
        }
    }

    tmux::send_signal(&handle.pane_id, "C-c")?;

    // Short stabilization to let the interrupt land
    match wait_for_stabilization(
        &handle.pane_id,
        &handle.before_snapshot,
        Duration::from_secs(2),
    ) {
        Ok(after) => {
            handle.diff = Some(compute_diff(&handle.before_snapshot, &after));
        }
        Err(_) => {
            let after =
                strip_ansi(&tmux::capture_pane(&handle.pane_id, CAPTURE_DEPTH).unwrap_or_default());
            handle.diff = Some(compute_diff(&handle.before_snapshot, &after));
        }
    }

    handle.status = "cancelled".to_string();
    handle.elapsed = Some(handle.compute_elapsed());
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
                Ok((redacted, det_count, heur_count)) => (redacted, det_count + heur_count),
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
        LazyLock::new(crate::heuristic::HeuristicScanner::from_defaults);
    SCANNER.redact(text)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    // Regression for the `--until` false-positive fix: `new_lines` is what
    // scopes `wait_for_condition`'s regex match to content the awaited
    // command actually produced, excluding whatever was already on screen
    // (up to `CAPTURE_DEPTH` lines of scrollback) when `before` was
    // captured. Exercised directly rather than through a docker integration
    // test because the realistic end-to-end scenario — a `Diff`-strategy
    // pane that goes idle before genuinely new content appears — is won by
    // `wait_for_condition`'s own idle-stability predicate as fast as or
    // faster than a delayed reappearance of the marker can be engineered to
    // fire, making elapsed-time-based assertions unable to distinguish
    // "matched the stale line" from "matched the new one" reliably.

    #[test]
    fn test_new_lines_excludes_content_present_before() {
        // The finding's exact failure scenario: a build's success line (or
        // a REPL prompt) already on screen when `before` was captured, and
        // the command hasn't produced anything new yet (`after == before`).
        let before = "$ old-build\nBUILD SUCCEEDED\n$ \n";
        let after = before;
        assert!(
            new_lines(before, after).is_empty(),
            "nothing new was produced — no line should be eligible to match"
        );
    }

    #[test]
    fn test_new_lines_includes_genuinely_new_content() {
        // The awaited command's own output includes a second, real
        // occurrence of text that also appeared before it started.
        let before = "$ old-build\nBUILD SUCCEEDED\n$ \n";
        let after = "$ old-build\nBUILD SUCCEEDED\n$ new-build\ncompiling...\nBUILD SUCCEEDED\n";
        assert_eq!(
            new_lines(before, after),
            vec!["$ new-build", "compiling...", "BUILD SUCCEEDED"]
        );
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
