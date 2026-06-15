use std::time::{Duration, Instant};
use tb_core::capture;
use tb_core::output::{emit, RunResponse};
use tb_core::pane;

pub fn run(target: &str, command: &str, timeout: u64, force: bool, plain: bool, verbose: bool, report: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let start = Instant::now();
    let result = match capture::run_command(&pane_id, command, Duration::from_secs(timeout)) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let elapsed = format!("{:.1}s", start.elapsed().as_secs_f64());
    let (diff, redacted_count) = capture::redact_output(&result.diff);

    if plain {
        print!("{}", diff);
    } else {
        emit(&RunResponse {
            status: "completed".to_string(),
            command: result.command,
            pane: info,
            before: if verbose { Some(result.before) } else { None },
            after: if verbose { Some(result.after) } else { None },
            diff,
            exit_code: result.exit_code,
            redacted: redacted_count,
            elapsed,
        }, report);
    }
}
