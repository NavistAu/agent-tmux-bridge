use tb_core::error::TcbError;
use tb_core::freshness::{self, Verdict};
use tb_core::output::{OutputCtx, SignalResponse, emit};
use tb_core::pane;
use tb_core::tmux;

pub fn run(target: &str, key: &str, force: bool, ctx: &OutputCtx) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = pane::require_designated(&info, target) {
        tb_core::output::print_error(&e.to_string());
    }

    // Signalling is a write: C-c into the wrong pane kills the wrong job.
    // Unlike the other writes this deliberately admits an *unsettled* pane —
    // a pane that will not stop moving is the main reason to send C-c at all,
    // so refusing there would disarm the command exactly when it is needed.
    // "You have never looked" and "it moved since you looked" still refuse:
    // both mean you do not know what you are interrupting.
    match freshness::check(&pane_id) {
        Ok(Verdict::Fresh) | Ok(Verdict::Unstable) => {}
        Ok(Verdict::NeverLooked) => {
            tb_core::output::print_error(&TcbError::NotLooked(target.to_string()).to_string())
        }
        Ok(Verdict::Moved(delta)) => tb_core::output::print_error(
            &TcbError::ScreenMoved(target.to_string(), delta).to_string(),
        ),
        Err(e) => tb_core::output::print_error(&e.to_string()),
    }

    if let Err(e) = tmux::send_signal(&pane_id, key) {
        tb_core::output::print_error(&e.to_string());
    }

    freshness::record_current(&pane_id);

    emit(
        &SignalResponse {
            status: "sent".to_string(),
            pane: info,
            key: key.to_string(),
        },
        ctx,
    );
}
