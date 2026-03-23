use tcb_core::output::{print_json, ModeResponse};
use tcb_core::pane;
use tcb_core::probe;

pub fn mode(target: &str, force: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let result = match probe::check_mode(&pane_id) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    print_json(&ModeResponse {
        pane: info,
        process: result.process,
        mode: result.mode,
        needs_calibration: result.needs_calibration,
        no_indicator: result.no_indicator,
    });
}
