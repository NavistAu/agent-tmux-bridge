use tb_core::delta;
use tb_core::output::{OutputCtx, SubmitResponse, emit};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};
use tb_core::submit::submit_pane;
use tb_core::view;

/// `tb submit` (tranche F): transmit Enter, settle, and report whether the
/// view's pending text was actually submitted — see `commands::send`, which
/// composes this same check rather than reimplementing it, and
/// `docs/superpowers/specs/2026-08-11-tb-submit-design.md`.
pub fn run(target: &str, timeout: u64, as_name: Option<&str>, force: bool, ctx: &OutputCtx) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // The soft guard (spec §4) — same rationale as send/read/run/start/watch.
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

    // Look before you touch (tb_core::freshness). `submit` transmits Enter,
    // which is a write. In the normal flow it follows a `send --no-enter` on
    // the same pane, whose view advance already satisfies this — so the gate
    // is invisible in the intended sequence and only bites when Enter is
    // being sent to a pane the caller has not seen.
    if let Err(e) = tb_core::freshness::guard(&pane_id, target) {
        tb_core::output::print_error(&e.to_string());
    }

    // Validated before any view-store filesystem access (spec §1).
    let view_name = match as_name {
        Some(n) => {
            if let Err(e) = view::validate_name(n) {
                tb_core::output::print_error(&e.to_string());
            }
            n.to_string()
        }
        None => view::mint_name(),
    };

    let outcome = match submit_pane(
        &pane_id,
        &view_name,
        std::time::Duration::from_secs(timeout),
    ) {
        Ok(o) => o,
        // Timeout (or a dead pane) leaves the view untouched, matching
        // `watch`'s own contract — a retry still judges against the right
        // baseline.
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let (delta_label, output) = delta::compute(&outcome.baseline, &outcome.screen).into_parts();

    emit(
        &SubmitResponse {
            status: outcome.status.as_str().to_string(),
            pane: info,
            view: view_name,
            delta: delta_label.to_string(),
            output,
            peer,
        },
        ctx,
    );
}
