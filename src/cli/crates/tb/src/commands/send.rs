use tcb_core::output::{print_json, SendResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run(target: &str, text: &str, no_enter: bool, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = tmux::send_keys(&pane_id, text, true) {
        tcb_core::output::print_error(&e.to_string());
    }

    if !no_enter {
        if let Err(e) = tmux::send_enter(&pane_id) {
            tcb_core::output::print_error(&e.to_string());
        }
    }

    if plain {
        println!("sent to {}", info.id);
    } else {
        print_json(&SendResponse {
            status: "sent".to_string(),
            pane: info,
        });
    }
}
