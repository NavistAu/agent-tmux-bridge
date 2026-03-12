use tcb_core::capture;
use tcb_core::output::{print_json, StartResponse};
use tcb_core::pane;

pub fn run(target: &str, command: &str, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let handle = match capture::start_command(&pane_id, info.name.as_deref(), command) {
        Ok(h) => h,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if plain {
        println!("{}", handle.id);
    } else {
        print_json(&StartResponse {
            handle: handle.id,
            status: "running".to_string(),
            pane: info,
            command: command.to_string(),
            mode: handle.mode,
        });
    }
}
