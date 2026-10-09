use crate::error::{Result, TcbError};
use crate::pane_id::PaneId;
use std::process::Command;
use std::time::{Duration, Instant};

/// Run a tmux command and return stdout as a string.
/// Returns TmuxNotRunning if tmux server isn't running.
/// Returns TmuxCommand error on non-zero exit.
pub fn tmux_cmd(args: &[&str]) -> Result<String> {
    let output = Command::new("tmux").args(args).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            TcbError::TmuxNotRunning
        } else {
            TcbError::Io(e)
        }
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("no server running")
            || stderr.contains("no current client")
            || stderr.contains("server not found")
        {
            return Err(TcbError::TmuxNotRunning);
        }
        return Err(TcbError::TmuxCommand(stderr.trim().to_string()));
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Resolve an arbitrary tmux pane target (coordinate, %N, or any form tmux
/// accepts as `-t`) to a canonical `PaneId`.
///
/// Use this at every user-input boundary (CLI args, env vars that may not
/// already be `%N`). Inside tb, prefer working with `PaneId` directly.
pub fn resolve_to_pane_id(target: &str) -> Result<PaneId> {
    let out = tmux_cmd(&["display-message", "-t", target, "-p", "#{pane_id}"])?;
    PaneId::parse(out.trim())
}

/// Get the PID of the running tmux server. Stable for the life of the server,
/// changes across server restarts — useful for detecting stale persisted state.
pub fn server_pid() -> Result<String> {
    let out = tmux_cmd(&["display-message", "-p", "#{pid}"])?;
    Ok(out.trim().to_string())
}

/// Check if a pane still exists in tmux.
pub fn pane_exists(pane: &PaneId) -> Result<bool> {
    match tmux_cmd(&["list-panes", "-t", pane.as_str(), "-F", "#{pane_id}"]) {
        Ok(_) => Ok(true),
        Err(TcbError::TmuxCommand(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Capture pane content. `lines` is how many lines of scrollback to include.
pub fn capture_pane(pane: &PaneId, lines: u32) -> Result<String> {
    tmux_cmd(&[
        "capture-pane",
        "-t",
        pane.as_str(),
        "-p",
        "-S",
        &format!("-{lines}"),
    ])
}

/// Send keys to a pane. If `literal` is true, uses -l flag (literal text).
pub fn send_keys(pane: &PaneId, keys: &str, literal: bool) -> Result<()> {
    let mut args = vec!["send-keys", "-t", pane.as_str()];
    if literal {
        args.push("-l");
    }
    args.push(keys);
    tmux_cmd(&args)?;
    Ok(())
}

/// Send Enter key to a pane.
pub fn send_enter(pane: &PaneId) -> Result<()> {
    tmux_cmd(&["send-keys", "-t", pane.as_str(), "Enter"])?;
    Ok(())
}

/// Send a signal key (C-c, C-d, Escape, etc.) to a pane.
pub fn send_signal(pane: &PaneId, key: &str) -> Result<()> {
    tmux_cmd(&["send-keys", "-t", pane.as_str(), key])?;
    Ok(())
}

/// Get a tmux option from a pane. Returns None if option is not set.
pub fn get_pane_option(pane: &PaneId, option: &str) -> Result<Option<String>> {
    match tmux_cmd(&["show-options", "-p", "-t", pane.as_str(), "-v", option]) {
        Ok(val) => {
            let trimmed = val.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(TcbError::TmuxCommand(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Set a tmux user option on a pane.
pub fn set_pane_option(pane: &PaneId, option: &str, value: &str) -> Result<()> {
    tmux_cmd(&["set-option", "-p", "-t", pane.as_str(), option, value])?;
    Ok(())
}

/// Unset a tmux user option on a pane.
pub fn unset_pane_option(pane: &PaneId, option: &str) -> Result<()> {
    tmux_cmd(&["set-option", "-p", "-t", pane.as_str(), "-u", option])?;
    Ok(())
}

/// List all panes across all sessions. Returns raw tmux format output.
pub fn list_all_panes(format: &str) -> Result<String> {
    tmux_cmd(&["list-panes", "-a", "-F", format])
}

/// Get a **server**-level tmux user option. Returns None if unset.
///
/// Grants live here rather than in a file on purpose (see
/// `docs/plans/scope-and-grants.md`): a file is forged with one `echo`, a
/// server option is forged only with raw tmux — which is the permission the
/// grant exists to hand out.
pub fn get_server_option(option: &str) -> Result<Option<String>> {
    match tmux_cmd(&["show-options", "-s", "-q", "-v", option]) {
        Ok(val) => {
            let trimmed = val.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(TcbError::TmuxCommand(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Set a server-level tmux user option.
pub fn set_server_option(option: &str, value: &str) -> Result<()> {
    tmux_cmd(&["set-option", "-s", option, value])?;
    Ok(())
}

/// Unset a server-level tmux user option. A already-unset option is not an
/// error — revoking a grant that was never issued is a no-op, not a failure.
pub fn unset_server_option(option: &str) -> Result<()> {
    match tmux_cmd(&["set-option", "-s", "-u", option]) {
        Ok(_) => Ok(()),
        Err(TcbError::TmuxCommand(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// True when at least one tmux client is attached to the server.
///
/// The grant challenge is delivered to an attached client's screen. With no
/// client there is nowhere to deliver it, so `tb grant` refuses rather than
/// falling back to issuing unchallenged.
pub fn has_attached_client() -> Result<bool> {
    match tmux_cmd(&["list-clients", "-F", "#{client_name}"]) {
        Ok(out) => Ok(!out.trim().is_empty()),
        Err(TcbError::TmuxCommand(_)) => Ok(false),
        Err(TcbError::TmuxNotRunning) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Ask the tmux server to unset `option` on `pane` after `secs`, but only if it
/// still holds `value` (a newer challenge on the same pane is left alone).
/// Runs inside the server via `run-shell -b`, so it outlives this process.
pub fn unset_pane_option_later(pane: &PaneId, option: &str, value: &str, secs: u64) -> Result<()> {
    let cond = format!("#{{==:#{{{option}}},{value}}}");
    let cond = shell_quote(&cond);
    let script = format!(
        "sleep {secs}; tmux if-shell -t {pane} -F {cond} 'set-option -p -u -t {pane} {option}'"
    );
    tmux_cmd(&["run-shell", "-b", &script])?;
    Ok(())
}

/// Wrap `s` in single quotes for safe inclusion in an `sh -c` string.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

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

/// Send raw tmux key names (without -l flag) to a pane.
/// Unlike `send_keys`, this does not use the -l flag, so key names like
/// "BSpace", "Escape", "Enter" are interpreted as tmux key names.
pub fn send_keys_raw(pane: &PaneId, keys: &[&str]) -> Result<()> {
    let mut args = vec!["send-keys", "-t", pane.as_str()];
    args.extend_from_slice(keys);
    tmux_cmd(&args)?;
    Ok(())
}

/// Start pipe-pane, streaming pane output to a file.
pub fn pipe_pane_start(pane: &PaneId, file: &str) -> Result<()> {
    tmux_cmd(&[
        "pipe-pane",
        "-t",
        pane.as_str(),
        &format!("cat >> '{file}'"),
    ])?;
    Ok(())
}

/// Stop pipe-pane on a pane.
pub fn pipe_pane_stop(pane: &PaneId) -> Result<()> {
    tmux_cmd(&["pipe-pane", "-t", pane.as_str()])?;
    Ok(())
}
