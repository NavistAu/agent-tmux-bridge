use tb_core::output::{ModeResponse, OutputCtx, emit};
use tb_core::pane;
use tb_core::probe;

pub fn mode(target: &str, force: bool, ctx: &OutputCtx) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let result = match probe::check_mode(&pane_id) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    emit(
        &ModeResponse {
            pane: info,
            process: result.process,
            mode: result.mode,
            needs_calibration: result.needs_calibration,
            no_indicator: result.no_indicator,
        },
        ctx,
    );
}
