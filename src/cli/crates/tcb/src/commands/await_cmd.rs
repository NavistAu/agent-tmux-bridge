use std::time::Duration;
use tcb_core::capture;
use tcb_core::handle::Handle;
use tcb_core::output::{print_json, RunResponse};
use tcb_core::pane;

pub fn run(handle_id: &str, timeout: u64, plain: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::await_handle(&mut handle, Duration::from_secs(timeout)) {
        tcb_core::output::print_error(&e.to_string());
    }

    let raw_output = handle.output.unwrap_or_default();
    let (output, redacted_count) = capture::redact_output(&raw_output);
    let line_count = output.lines().count();

    if plain {
        print!("{output}");
        if let Some(rc) = handle.exit_code {
            eprintln!("[exit {rc}]");
        }
    } else {
        let pane_info = handle.pane_name.as_deref()
            .and_then(|name| pane::get_pane_info(name).ok())
            .unwrap_or_else(|| tcb_core::output::PaneInfo {
                name: handle.pane_name.clone(),
                id: handle.pane_id.clone(),
                host: "unknown".to_string(),
                cwd: String::new(),
                cmd: String::new(),
                mode: handle.mode.clone(),
                locked: None,
            });

        print_json(&RunResponse {
            status: handle.status,
            exit_code: handle.exit_code,
            pane: pane_info,
            output,
            lines: line_count,
            truncated: false,
            redacted: redacted_count,
            elapsed: handle.elapsed.unwrap_or_default(),
            mode: handle.mode,
        });
    }
}
