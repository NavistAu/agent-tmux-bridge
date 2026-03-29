use std::time::{Duration, Instant};
use tcb_core::capture;
use tcb_core::output::{print_json, RunResponse};
use tcb_core::pane;

pub fn run(target: &str, command: &str, timeout: u64, force: bool, plain: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let start = Instant::now();
    let result = match capture::run_command(&pane_id, command, Duration::from_secs(timeout)) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let elapsed = format!("{:.1}s", start.elapsed().as_secs_f64());
    let (diff, redacted_count) = capture::redact_output(&result.diff);

    if plain {
        print!("{}", diff);
    } else {
        print_json(&RunResponse {
            status: "completed".to_string(),
            command: result.command,
            pane: info,
            before: result.before,
            after: result.after,
            diff,
            redacted: redacted_count,
            elapsed,
        });
    }
}
