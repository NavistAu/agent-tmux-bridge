use crate::error::{Result, TcbError};
use std::process::Command;
use std::time::{Duration, Instant};

/// Run a tmux command and return stdout as a string.
/// Returns TmuxNotRunning if tmux server isn't running.
/// Returns TmuxCommand error on non-zero exit.
pub fn tmux_cmd(args: &[&str]) -> Result<String> {
    let output = Command::new("tmux")
        .args(args)
        .output()
        .map_err(|e| {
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

/// Check if a raw pane ID exists in tmux.
pub fn pane_exists(pane_id: &str) -> Result<bool> {
    match tmux_cmd(&["list-panes", "-t", pane_id, "-F", "#{pane_id}"]) {
        Ok(_) => Ok(true),
        Err(TcbError::TmuxCommand(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Capture pane content. `lines` is how many lines of scrollback to include.
pub fn capture_pane(pane_id: &str, lines: u32) -> Result<String> {
    tmux_cmd(&[
        "capture-pane",
        "-t",
        pane_id,
        "-p",
        "-S",
        &format!("-{lines}"),
    ])
}

/// Send keys to a pane. If `literal` is true, uses -l flag (literal text).
pub fn send_keys(pane_id: &str, keys: &str, literal: bool) -> Result<()> {
    let mut args = vec!["send-keys", "-t", pane_id];
    if literal {
        args.push("-l");
    }
    args.push(keys);
    tmux_cmd(&args)?;
    Ok(())
}

/// Send Enter key to a pane.
pub fn send_enter(pane_id: &str) -> Result<()> {
    tmux_cmd(&["send-keys", "-t", pane_id, "Enter"])?;
    Ok(())
}

/// Send a signal key (C-c, C-d, Escape, etc.) to a pane.
pub fn send_signal(pane_id: &str, key: &str) -> Result<()> {
    tmux_cmd(&["send-keys", "-t", pane_id, key])?;
    Ok(())
}

/// Get a tmux option from a pane. Returns None if option is not set.
pub fn get_pane_option(pane_id: &str, option: &str) -> Result<Option<String>> {
    match tmux_cmd(&["show-options", "-p", "-t", pane_id, "-v", option]) {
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
pub fn set_pane_option(pane_id: &str, option: &str, value: &str) -> Result<()> {
    tmux_cmd(&["set-option", "-p", "-t", pane_id, option, value])?;
    Ok(())
}

/// Unset a tmux user option on a pane.
pub fn unset_pane_option(pane_id: &str, option: &str) -> Result<()> {
    tmux_cmd(&["set-option", "-p", "-t", pane_id, "-u", option])?;
    Ok(())
}

/// List all panes across all sessions. Returns raw tmux format output.
pub fn list_all_panes(format: &str) -> Result<String> {
    tmux_cmd(&["list-panes", "-a", "-F", format])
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
pub fn send_keys_raw(pane_id: &str, keys: &[&str]) -> Result<()> {
    let mut args = vec!["send-keys", "-t", pane_id];
    args.extend_from_slice(keys);
    tmux_cmd(&args)?;
    Ok(())
}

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
