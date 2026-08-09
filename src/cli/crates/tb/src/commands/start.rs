use tb_core::capture;
use tb_core::handle::Handle;
use tb_core::output::{OutputCtx, StartResponse, emit};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};

pub fn run(target: &str, command: &str, force: bool, ctx: &OutputCtx) {
    // Reap any handles orphaned by a prior tmux server restart. Safe to
    // ignore errors — gc is a best-effort cleanup.
    let _ = Handle::gc_stale();

    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // The soft guard (spec §4) — see send.rs for the full rationale.
    // `start` is `run`'s async twin and sends keys identically, so it is
    // guarded the same way despite its bare-handle text exception below.
    let peer = match session::guard_agent_pane(target, &pane_id, force) {
        Ok(GuardOutcome::NoPeer) => None,
        Ok(GuardOutcome::Forced(session)) => Some(session),
        Err(boxed) => {
            let (e, session) = *boxed;
            tb_core::output::print_agent_guard_error(&e.to_string(), &session, ctx.level)
        }
    };

    let handle = match capture::start_command(&pane_id, info.name.as_deref(), command) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    emit(
        &StartResponse {
            handle: handle.id,
            status: "running".to_string(),
            pane: info,
            command: command.to_string(),
            peer,
        },
        ctx,
    );
}
