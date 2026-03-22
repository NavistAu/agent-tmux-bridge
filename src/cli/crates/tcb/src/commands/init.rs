use std::process::{Command, Stdio};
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

/// Spawn a detached background process that sends the init commands to the
/// pane after our process exits. This keeps our stdout clean.
pub fn send_init(pane_id: &str) {
    let _ = tmux::set_pane_option(pane_id, "@tcb_mode", "shell-integration");

    let tcb_bin = std::env::current_exe().unwrap_or_default();
    let eval_cmd = format!(
        " eval \"$({} shell-init)\" 2>/dev/null",
        tcb_bin.display()
    );

    // Spawn detached: sleep briefly so our process exits first and the
    // shell gets its prompt back, then send_keys types into a clean prompt.
    let _ = Command::new("sh")
        .args([
            "-c",
            &format!(
                "sleep 0.1; tmux send-keys -t {} -l {} ; tmux send-keys -t {} Enter",
                shell_escape(pane_id),
                shell_escape(&eval_cmd),
                shell_escape(pane_id),
            ),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Spawn a detached background process that sends the uninit commands.
pub fn send_uninit(pane_id: &str) {
    let was_active = !needs_init(pane_id);
    let _ = tmux::unset_pane_option(pane_id, "@tcb_mode");

    if was_active {
        let _ = Command::new("sh")
            .args([
                "-c",
                &format!(
                    "sleep 0.1; tmux send-keys -t {} -l ' unset -f __tcb_exec 2>/dev/null' ; tmux send-keys -t {} Enter",
                    shell_escape(pane_id),
                    shell_escape(pane_id),
                ),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Escape a string for use as a shell argument.
fn shell_escape(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn run_init(target: Option<&str>) {
    let pane_id = resolve_pane_id(target);
    let will_init = needs_init(&pane_id);

    print_json(&InitResponse {
        status: "initialized".to_string(),
        pane_id: pane_id.clone(),
        mode: "shell-integration".to_string(),
    });

    if will_init {
        send_init(&pane_id);
    }
}

pub fn run_uninit(target: Option<&str>) {
    let pane_id = resolve_pane_id(target);

    print_json(&InitResponse {
        status: "uninitialized".to_string(),
        pane_id: pane_id.clone(),
        mode: "unknown".to_string(),
    });

    send_uninit(&pane_id);
}
