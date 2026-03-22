use tcb_core::output::{print_json, MarkResponse};
use tcb_core::pane;
use tcb_core::tmux;

use super::init;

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

    let will_init = init::needs_init(&pane_id);

    // Print JSON first — all output must come before send_keys
    print_json(&MarkResponse {
        status: "marked".to_string(),
        name: name.to_string(),
        pane_id: pane_id.clone(),
        shell_init: will_init,
    });

    // Send init after JSON output — tmux buffers until we exit
    if will_init {
        init::send_init(&pane_id);
    }
}

pub fn run_unmark(name: Option<&str>) {
    let codeword = resolve_target_or_current(name);

    // Resolve pane ID before unmarking (need it for uninit)
    let pane_id = pane::resolve_codeword(&codeword)
        .unwrap_or_default();

    if let Err(e) = pane::unmark_pane(&codeword) {
        tcb_core::output::print_error(&e.to_string());
    }

    // Print JSON first
    print_json(&MarkResponse {
        status: "unmarked".to_string(),
        name: codeword,
        pane_id: pane_id.clone(),
        shell_init: false,
    });

    // Clean up shell integration after JSON output
    if !pane_id.is_empty() {
        init::send_uninit(&pane_id);
    }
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
