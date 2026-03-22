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

/// Spawn a fully detached process that waits for our PID to exit, then
/// sends tmux send-keys to the target pane. Uses setsid to leave our
/// process group so the parent shell doesn't wait for us.
fn spawn_after_exit(pane_id: &str, text: &str) {
    let pid = std::process::id();
    let pane = shell_escape(pane_id);
    let text = shell_escape(text);

    // Double-fork via sh: the outer sh spawns an inner sh in background
    // and exits immediately. The inner sh is orphaned (reparented to init),
    // so our parent shell won't wait for it.
    let script = format!(
        "(while kill -0 {pid} 2>/dev/null; do :; done; \
         tmux send-keys -t {pane} -l {text}; \
         tmux send-keys -t {pane} Enter) &"
    );

    let _ = Command::new("sh")
        .args(["-c", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Set @tcb_mode and schedule the eval command to run after we exit.
pub fn send_init(pane_id: &str) {
    let _ = tmux::set_pane_option(pane_id, "@tcb_mode", "shell-integration");

    let tcb_bin = std::env::current_exe().unwrap_or_default();
    let eval_cmd = format!(
        " eval \"$({} shell-init)\" 2>/dev/null",
        tcb_bin.display()
    );

    spawn_after_exit(pane_id, &eval_cmd);
}

/// Clear @tcb_mode and schedule the unset command to run after we exit.
pub fn send_uninit(pane_id: &str) {
    let was_active = !needs_init(pane_id);
    let _ = tmux::unset_pane_option(pane_id, "@tcb_mode");

    if was_active {
        spawn_after_exit(pane_id, " unset -f __tcb_exec 2>/dev/null");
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
