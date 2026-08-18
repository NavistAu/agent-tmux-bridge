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

    if let Err(e) = pane::require_designated(&info, target) {
        tb_core::output::print_error(&e.to_string());
    }

    // Look before you touch (tb_core::freshness) — `start` sends keys exactly
    // as `run` does, so it is gated identically.
    if let Err(e) = tb_core::freshness::guard(&pane_id, target) {
        tb_core::output::print_error(&e.to_string());
    }

    let handle = match capture::start_command(&pane_id, info.name.as_deref(), command) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // The command is now running, so this baseline is a moving target by
    // design. Recording it anyway is what makes the *next* write report
    // "still changing" rather than "you never looked" — the accurate
    // complaint, with the remedy (`tb await <handle>`) attached.
    tb_core::freshness::record_current(&pane_id);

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
