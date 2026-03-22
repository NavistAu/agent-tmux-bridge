use tcb_core::capture::{CaptureMode, detect_mode};
use tcb_core::output::{print_json, InitResponse};
use tcb_core::tmux;

/// Resolve target to a pane ID. Accepts a codeword, raw pane ID, or
/// falls back to the current pane via $TMUX_PANE.
fn resolve_pane_id(target: Option<&str>) -> String {
    if let Some(t) = target {
        match tcb_core::pane::resolve_target(t, false) {
            Ok((id, _)) => return id,
            Err(_) => {}
        }
        return t.to_string();
    }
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

/// Check if a pane needs shell init. Returns true if not already initialized.
pub fn needs_init(pane_id: &str) -> bool {
    !matches!(detect_mode(pane_id), Ok(CaptureMode::ShellIntegration))
}

/// Set @tcb_mode and send the eval command to define __tcb_exec.
/// Call this AFTER printing any JSON output — the send_keys will be
/// buffered by tmux and execute after our process exits.
pub fn send_init(pane_id: &str) {
    let _ = tmux::set_pane_option(pane_id, "@tcb_mode", "shell-integration");
    let tcb_bin = std::env::current_exe().unwrap_or_default();
    let cmd = format!(
        " eval \"$({} shell-init)\" 2>/dev/null",
        tcb_bin.display()
    );
    let _ = tmux::send_keys(pane_id, &cmd, true);
    let _ = tmux::send_keys(pane_id, "Enter", false);
}

/// Clear @tcb_mode and send unset command if shell-init was active.
/// Call this AFTER printing any JSON output.
pub fn send_uninit(pane_id: &str) {
    let was_active = !needs_init(pane_id);
    let _ = tmux::unset_pane_option(pane_id, "@tcb_mode");
    if was_active {
        let _ = tmux::send_keys(pane_id, " unset -f __tcb_exec 2>/dev/null", true);
        let _ = tmux::send_keys(pane_id, "Enter", false);
    }
}

pub fn run_init(target: Option<&str>) {
    let pane_id = resolve_pane_id(target);
    let will_init = needs_init(&pane_id);

    // Print JSON first — send_keys must come after all output
    print_json(&InitResponse {
        status: "initialized".to_string(),
        pane_id: pane_id.clone(),
        mode: "shell-integration".to_string(),
    });

    // Now send the init command — tmux buffers it until we exit
    if will_init {
        send_init(&pane_id);
    }
}

pub fn run_uninit(target: Option<&str>) {
    let pane_id = resolve_pane_id(target);

    // Print JSON first
    print_json(&InitResponse {
        status: "uninitialized".to_string(),
        pane_id: pane_id.clone(),
        mode: "unknown".to_string(),
    });

    // Now send uninit — tmux buffers it until we exit
    send_uninit(&pane_id);
}
