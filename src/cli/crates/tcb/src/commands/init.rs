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
/// Sets @tcb_mode directly, then sends the source command to define __tcb_exec.
pub fn inject_shell_init(pane_id: &str) -> CaptureMode {
    match detect_mode(pane_id) {
        Ok(CaptureMode::ShellIntegration) => CaptureMode::ShellIntegration,
        _ => {
            // Set mode directly — no need to wait for the shell script to do it
            let _ = tmux::set_pane_option(pane_id, "@tcb_mode", "shell-integration");

            // Send the function definition to the pane's shell
            let tcb_bin = std::env::current_exe().unwrap_or_default();
            let cmd = format!(
                " eval \"$({} shell-init)\" 2>/dev/null",
                tcb_bin.display()
            );
            let _ = tmux::send_keys(pane_id, &cmd, true);
            let _ = tmux::send_keys(pane_id, "Enter", false);

            // Verify mode was set (we set it directly, so this should pass)
            std::thread::sleep(std::time::Duration::from_millis(100));
            detect_mode(pane_id).unwrap_or(CaptureMode::Unknown)
        }
    }
}

/// Remove shell integration from a pane. Idempotent — safe to call
/// even if shell integration isn't active.
pub fn remove_shell_init(pane_id: &str) {
    // Only send the unset command if shell integration is actually active
    let is_active = matches!(
        detect_mode(pane_id),
        Ok(CaptureMode::ShellIntegration)
    );

    // Clear mode option directly
    let _ = tmux::unset_pane_option(pane_id, "@tcb_mode");

    // Only send unset to the shell if the function was defined
    if is_active {
        let _ = tmux::send_keys(pane_id, " unset -f __tcb_exec 2>/dev/null", true);
        let _ = tmux::send_keys(pane_id, "Enter", false);
    }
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
