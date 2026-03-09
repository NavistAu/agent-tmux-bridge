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

    print_json(&MarkResponse {
        status: "marked".to_string(),
        name: name.to_string(),
        pane_id,
    });
}

pub fn run_unmark(name: &str) {
    if let Err(e) = pane::unmark_pane(name) {
        tcb_core::output::print_error(&e.to_string());
    }

    print_json(&MarkResponse {
        status: "unmarked".to_string(),
        name: name.to_string(),
        pane_id: String::new(),
    });
}

/// Resolve $TMUX_PANE (%123) to session:window.pane format.
fn resolve_tmux_pane_env(tmux_pane: &str) -> Option<String> {
    let format = "#{session_name}:#{window_index}.#{pane_index}";
    tmux::tmux_cmd(&["display-message", "-t", tmux_pane, "-p", format])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
