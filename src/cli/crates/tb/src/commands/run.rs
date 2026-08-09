use std::time::{Duration, Instant};
use tb_core::capture;
use tb_core::output::{emit, OutputCtx, RunResponse};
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

    let start = Instant::now();
    let result = match capture::run_command(&pane_id, command, Duration::from_secs(timeout)) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let elapsed = format!("{:.1}s", start.elapsed().as_secs_f64());
    let (diff, redacted_count) = capture::redact_output(&result.diff);

    emit(&RunResponse {
        status: "completed".to_string(),
        command: result.command,
        pane: info,
        before: if ctx.level >= 2 { Some(result.before) } else { None },
        after: if ctx.level >= 2 { Some(result.after) } else { None },
        diff,
        exit_code: result.exit_code,
        redacted: redacted_count,
        elapsed,
        peer,
    }, ctx);
}
