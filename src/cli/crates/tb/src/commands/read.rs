use tcb_core::output::{print_json, ReadResponse};
use tcb_core::pane;
use tcb_core::tmux;

pub fn run(target: &str, lines: u32, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let content = match tmux::capture_pane(&pane_id, lines) {
        Ok(c) => c,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if plain {
        print!("{content}");
    } else {
        let line_count = content.lines().count();
        print_json(&ReadResponse {
            pane: info,
            output: content,
            lines: line_count,
        });
    }
}
