use std::time::{Duration, Instant};
use tb_core::capture;
use tb_core::output::{OutputCtx, RunResponse, emit};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};

pub fn run(target: &str, command: &str, timeout: u64, force: bool, ctx: &OutputCtx) {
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

    if let Err(e) = pane::require_designated(&info, target) {
        tb_core::output::print_error(&e.to_string());
    }

    // Look before you touch (tb_core::freshness). Runs after the agent-pane
    // guard so a pane that should be reached by SendMessage says so first —
    // "read it before you drive it" is the wrong advice for a pane you should
    // not be driving at all.
    if let Err(e) = tb_core::freshness::guard(&pane_id, target) {
        tb_core::output::print_error(&e.to_string());
    }

    let start = Instant::now();
    let result = match capture::run_command(&pane_id, command, Duration::from_secs(timeout)) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // `run` blocks to completion, so `after` is the pane's settled state —
    // record it, or the caller's next `run` is refused for not having looked
    // at output this very command just showed them.
    tb_core::freshness::record(&pane_id, &result.after);

    let elapsed = format!("{:.1}s", start.elapsed().as_secs_f64());
    let (diff, redacted_count) = capture::redact_output(&result.diff);

    emit(
        &RunResponse {
            status: "completed".to_string(),
            command: result.command,
            pane: info,
            before: if ctx.level >= 2 {
                Some(result.before)
            } else {
                None
            },
            after: if ctx.level >= 2 {
                Some(result.after)
            } else {
                None
            },
            diff,
            exit_code: result.exit_code,
            redacted: redacted_count,
            elapsed,
            matched: None,
            peer,
        },
        ctx,
    );
}
