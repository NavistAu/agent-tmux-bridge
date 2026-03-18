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
    let result = match capture::run_command(&pane_id, info.name.as_deref(), command, Duration::from_secs(timeout)) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let elapsed = format!("{:.1}s", start.elapsed().as_secs_f64());
    let (output, redacted_count) = capture::redact_output(&result.output);
    let line_count = output.lines().count();

    if plain {
        print!("{}", output);
        if let Some(rc) = result.exit_code {
            eprintln!("[exit {}]", rc);
        }
    } else {
        print_json(&RunResponse {
            status: "completed".to_string(),
            exit_code: result.exit_code,
            pane: info,
            output,
            lines: line_count,
            truncated: false,
            redacted: redacted_count,
            elapsed,
            mode: result.mode.as_str().to_string(),
        });
    }
}
