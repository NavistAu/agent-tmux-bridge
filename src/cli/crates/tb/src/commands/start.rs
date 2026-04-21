use tb_core::capture;
use tb_core::handle::Handle;
use tb_core::output::{print_json, StartResponse};
use tb_core::pane;

pub fn run(target: &str, command: &str, force: bool, plain: bool) {
    // Reap any handles orphaned by a prior tmux server restart. Safe to
    // ignore errors — gc is a best-effort cleanup.
    let _ = Handle::gc_stale();

    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let handle = match capture::start_command(&pane_id, info.name.as_deref(), command) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if plain {
        println!("{}", handle.id);
    } else {
        print_json(&StartResponse {
            handle: handle.id,
            status: "running".to_string(),
            pane: info,
            command: command.to_string(),
        });
    }
}
