use tb_core::output::{emit, ReadResponse};
use tb_core::pane;
use tb_core::tmux;

pub fn run(target: &str, lines: u32, force: bool, plain: bool, report: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let content = match tmux::capture_pane(&pane_id, lines) {
        Ok(c) => c,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if plain {
        print!("{content}");
    } else {
        let line_count = content.lines().count();
        emit(&ReadResponse {
            pane: info,
            output: content,
            lines: line_count,
        }, report);
    }
}
