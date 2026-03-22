use tcb_core::capture::{CaptureMode, detect_mode};
use tcb_core::output::{print_json, MarkResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run_mark(name: &str, pane_id_arg: Option<&str>) {
    let pane_id = match pane_id_arg {
        Some(id) => id.to_string(),
        None => match std::env::var("TMUX_PANE") {
            Ok(p) => match resolve_tmux_pane_env(&p) {
                Some(id) => id,
                None => tcb_core::output::print_error(
                    "could not detect current pane — provide --pane explicitly",
                ),
            },
            Err(_) => tcb_core::output::print_error(
                "no --pane specified and $TMUX_PANE not set — are you inside tmux?",
            ),
        },
    };

    if let Err(e) = pane::mark_pane(&pane_id, name) {
        tcb_core::output::print_error(&e.to_string());
    }

    // Auto-source shell integration if not already active
    let mode = inject_shell_init(&pane_id);

    print_json(&MarkResponse {
        status: "marked".to_string(),
        name: name.to_string(),
        pane_id,
        shell_init: mode == CaptureMode::ShellIntegration,
    });
}

/// If shell integration is not already active in the pane, inject it.
/// Uses tmux send-keys to source the shell-init script, preceded by
/// a clear-line (C-a C-k) so it doesn't interfere with any partial input,
/// and a leading space so most shells skip history.
/// Returns the resulting capture mode.
fn inject_shell_init(pane_id: &str) -> CaptureMode {
    match detect_mode(pane_id) {
        Ok(CaptureMode::ShellIntegration) => CaptureMode::ShellIntegration,
        _ => {
            let tcb_bin = std::env::current_exe().unwrap_or_default();
            // Clear any partial input on the line first
            let _ = tmux::send_keys(pane_id, "C-a", false);
            let _ = tmux::send_keys(pane_id, "C-k", false);
            // Send eval command with leading space (no history) and Enter
            let cmd = format!(" eval \"$({} shell-init)\"", tcb_bin.display());
            if tmux::send_keys(pane_id, &cmd, true).is_ok() {
                let _ = tmux::send_keys(pane_id, "Enter", false);
                // Wait for shell to process and set @tcb_mode
                for _ in 0..10 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    if let Ok(CaptureMode::ShellIntegration) = detect_mode(pane_id) {
                        return CaptureMode::ShellIntegration;
                    }
                }
                detect_mode(pane_id).unwrap_or(CaptureMode::Unknown)
            } else {
                CaptureMode::Unknown
            }
        }
    }
}

pub fn run_unmark(name: Option<&str>) {
    let codeword = resolve_target_or_current(name);

    if let Err(e) = pane::unmark_pane(&codeword) {
        tcb_core::output::print_error(&e.to_string());
    }

    print_json(&MarkResponse {
        status: "unmarked".to_string(),
        name: codeword,
        pane_id: String::new(),
        shell_init: false,
    });
}

/// Look up the codeword (@tcb_name) of the current pane via $TMUX_PANE.
pub(crate) fn current_pane_codeword() -> Option<String> {
    let tmux_pane = std::env::var("TMUX_PANE").ok()?;
    let pane_id = resolve_tmux_pane_env(&tmux_pane)?;
    tmux::get_pane_option(&pane_id, "@tcb_name").ok().flatten()
}

/// Resolve an optional target argument to a codeword.
/// If target is Some, uses that. If None, falls back to current pane codeword.
pub(crate) fn resolve_target_or_current(target: Option<&str>) -> String {
    match target {
        Some(t) => t.to_string(),
        None => match current_pane_codeword() {
            Some(cw) => cw,
            None => tcb_core::output::print_error(
                "no target given and current pane is not registered — use `tcb mark` first",
            ),
        },
    }
}

/// Resolve $TMUX_PANE (%123) to session:window.pane format.
fn resolve_tmux_pane_env(tmux_pane: &str) -> Option<String> {
    let format = "#{session_name}:#{window_index}.#{pane_index}";
    tmux::tmux_cmd(&["display-message", "-t", tmux_pane, "-p", format])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
