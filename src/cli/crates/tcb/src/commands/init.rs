use tcb_core::capture::{CaptureMode, detect_mode};
use tcb_core::output::{print_json, InitResponse};
use tcb_core::tmux;

/// Resolve target to a pane ID. Accepts a codeword, raw pane ID, or
/// falls back to the current pane via $TMUX_PANE.
fn resolve_pane_id(target: Option<&str>) -> String {
    if let Some(t) = target {
        // Try as codeword or raw pane ID
        match tcb_core::pane::resolve_target(t, false) {
            Ok((id, _)) => return id,
            Err(_) => {}
        }
        return t.to_string();
    }
    // Fall back to current pane
    match std::env::var("TMUX_PANE") {
        Ok(p) => {
            let format = "#{session_name}:#{window_index}.#{pane_index}";
            match tmux::tmux_cmd(&["display-message", "-t", &p, "-p", format]) {
                Ok(id) => {
                    let trimmed = id.trim().to_string();
                    if !trimmed.is_empty() {
                        return trimmed;
                    }
                    tcb_core::output::print_error("could not resolve current pane")
                }
                Err(_) => tcb_core::output::print_error("could not resolve current pane"),
            }
        }
        Err(_) => tcb_core::output::print_error(
            "no target given and $TMUX_PANE not set — are you inside tmux?",
        ),
    }
}

/// Source shell integration in a pane. Idempotent — skips if already active.
pub fn inject_shell_init(pane_id: &str) -> CaptureMode {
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

/// Remove shell integration from a pane.
pub fn remove_shell_init(pane_id: &str) {
    let _ = tmux::unset_pane_option(pane_id, "@tcb_mode");
    // Clear line, undefine function, hidden from history
    let _ = tmux::send_keys(pane_id, "C-a", false);
    let _ = tmux::send_keys(pane_id, "C-k", false);
    let _ = tmux::send_keys(pane_id, " unset -f __tcb_exec 2>/dev/null", true);
    let _ = tmux::send_keys(pane_id, "Enter", false);
}

pub fn run_init(target: Option<&str>) {
    let pane_id = resolve_pane_id(target);
    let mode = inject_shell_init(&pane_id);

    print_json(&InitResponse {
        status: if mode == CaptureMode::ShellIntegration {
            "initialized".to_string()
        } else {
            "failed".to_string()
        },
        pane_id,
        mode: mode.as_str().to_string(),
    });
}

pub fn run_uninit(target: Option<&str>) {
    let pane_id = resolve_pane_id(target);
    remove_shell_init(&pane_id);

    print_json(&InitResponse {
        status: "uninitialized".to_string(),
        pane_id,
        mode: "unknown".to_string(),
    });
}
