use crate::error::{Result, TcbError};
use crate::pane_id::PaneId;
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

/// Push text onto the tmux paste-buffer stack, so the human can paste it with
/// their paste-buffer binding. Deliberately NOT the system clipboard (no
/// `-w`/OSC52): the system clipboard is agent-readable via `pbpaste`, which
/// would let an agent read a grant code back; tmux buffers are only reachable
/// via raw tmux, which the hook denies.
pub fn set_buffer(text: &str) -> Result<()> {
    tmux_cmd(&["set-buffer", text])?;
    Ok(())
}

/// The user's actual paste key, phrased for a popup ("prefix + p"). Queries
/// the live prefix key table rather than assuming tmux's default `]` — config
/// frameworks (e.g. oh-my-tmux) rebind paste-buffer routinely. Falls back to
/// naming the command when no prefix-table binding is found.
pub fn paste_binding_hint() -> String {
    if let Ok(keys) = tmux_cmd(&["list-keys", "-T", "prefix"]) {
        for line in keys.lines() {
            // e.g. `bind-key -T prefix p paste-buffer -p`
            let mut words = line.split_whitespace();
            if words.next() != Some("bind-key") {
                continue;
            }
            let rest: Vec<&str> = words.collect();
            if let Some(pos) = rest.iter().position(|w| *w == "paste-buffer")
                && pos >= 1
                && rest.get(pos.wrapping_sub(2)).copied() == Some("prefix")
            {
                return format!("paste with prefix + {}", rest[pos - 1]);
            }
        }
    }
    "paste it with your tmux paste-buffer binding".to_string()
}

/// Names of the attached clients currently displaying the window that
/// contains `pane`. Empty when the user is looking elsewhere — a popup shown
/// then would be a contextless interrupt, so callers should refuse instead.
///
/// A tmux client always displays its session's active window, so matching
/// that window's id against the pane's window id answers "can the user see
/// the pane asking?".
pub fn clients_showing_pane(pane: &str) -> Result<Vec<String>> {
    let win = tmux_cmd(&["display-message", "-t", pane, "-p", "#{window_id}"])?;
    let win = win.trim().to_string();
    let clients = tmux_cmd(&["list-clients", "-F", "#{client_name}\t#{window_id}"])?;
    Ok(clients
        .lines()
        .filter_map(|l| {
            let (name, w) = l.split_once('\t')?;
            (w == win && !name.is_empty()).then(|| name.to_string())
        })
        .collect())
}

/// Show `text` in a popup on a specific client, where the agent cannot read
/// it back — tb exposes no command that captures a popup.
///
/// The popup is spawned and NOT waited on: `display-popup` blocks until the
/// popup is dismissed, and tb must return (the requesting agent's turn would
/// otherwise wedge until a human notices). Requires tmux >= 3.2; on older
/// tmux the spawned command fails silently inside the server and nothing is
/// shown.
pub fn display_popup_on_client(client: &str, title: &str, text: &str) -> Result<()> {
    let body = format!("printf '%s\\n' {}; read _", shell_quote(text));
    Command::new("tmux")
        .args([
            "display-popup",
            "-c",
            client,
            "-w",
            "56",
            "-h",
            "12",
            "-T",
            title,
            "-E",
            "sh",
            "-c",
            &body,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(TcbError::Io)?;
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
    tmux_cmd(&["pipe-pane", "-t", pane.as_str(), &format!("cat >> '{file}'")])?;
    Ok(())
}

/// Stop pipe-pane on a pane.
pub fn pipe_pane_stop(pane: &PaneId) -> Result<()> {
    tmux_cmd(&["pipe-pane", "-t", pane.as_str()])?;
    Ok(())
}
