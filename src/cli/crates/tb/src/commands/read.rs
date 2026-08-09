use tb_core::output::{emit, OutputCtx, ReadResponse};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};
use tb_core::tmux;

pub fn run(target: &str, lines: u32, force: bool, ctx: &OutputCtx) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // The soft guard (spec §4) — see send.rs for the full rationale.
    let peer = match session::guard_agent_pane(target, &pane_id, force) {
        Ok(GuardOutcome::NoPeer) => None,
        Ok(GuardOutcome::Forced(session)) => Some(session),
        Err(boxed) => {
            let (e, session) = *boxed;
            tb_core::output::print_agent_guard_error(&e.to_string(), &session, ctx.level)
        }
    };

    let content = match tmux::capture_pane(&pane_id, lines) {
        Ok(c) => c,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let line_count = content.lines().count();
    emit(&ReadResponse {
        pane: info,
        output: content,
        lines: line_count,
        peer,
    }, ctx);
}
