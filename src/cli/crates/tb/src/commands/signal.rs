use tb_core::output::{OutputCtx, SignalResponse, emit};
use tb_core::pane;
use tb_core::tmux;

pub fn run(target: &str, key: &str, force: bool, ctx: &OutputCtx) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = tmux::send_signal(&pane_id, key) {
        tb_core::output::print_error(&e.to_string());
    }

    emit(
        &SignalResponse {
            status: "sent".to_string(),
            pane: info,
            key: key.to_string(),
        },
        ctx,
    );
}
