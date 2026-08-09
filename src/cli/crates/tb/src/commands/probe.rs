use tb_core::output::{OutputCtx, ProbeResponse, emit};
use tb_core::pane;
use tb_core::probe::{self, ProbeConfig};

pub fn probe(target: &str, force: bool, key_char: Option<String>, normal: bool, ctx: &OutputCtx) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let config = ProbeConfig {
        key_char: key_char.unwrap_or_else(|| "A".to_string()),
        end_in_insert: !normal,
    };

    let result = match probe::calibrate(&pane_id, &config) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    emit(
        &ProbeResponse {
            pane: info,
            process: result.process,
            detected_mode: result.detected_mode,
            has_visible_indicator: result.has_visible_indicator,
            insert_signature: result.insert_snapshot,
            normal_signature: result.normal_snapshot,
            calibrated: result.calibrated,
            injected_indicator: result.injected_indicator,
        },
        ctx,
    );
}
