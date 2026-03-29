use tcb_core::output::{print_json, SignalResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run(target: &str, key: &str, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = tmux::send_signal(&pane_id, key) {
        tcb_core::output::print_error(&e.to_string());
    }

    if plain {
        println!("sent {} to {}", key, info.id);
    } else {
        print_json(&SignalResponse {
            status: "sent".to_string(),
            pane: info,
            key: key.to_string(),
        });
    }
}
