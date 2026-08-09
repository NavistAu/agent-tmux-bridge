use std::time::Duration;
use tb_core::capture;
use tb_core::handle::Handle;
use tb_core::output::{emit, RunResponse};
use tb_core::pane;

pub fn run(handle_id: &str, timeout: u64, plain: bool, verbose: bool, report: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::await_handle(&mut handle, Duration::from_secs(timeout)) {
        tb_core::output::print_error(&e.to_string());
    }

    let raw_diff = handle.diff.unwrap_or_default();
    let (diff, redacted_count) = capture::redact_output(&raw_diff);

    if plain {
        print!("{diff}");
    } else {
        let ec = handle.exit_code;
        let pane_info = handle.pane_name.as_deref()
            .and_then(|name| pane::get_pane_info(name).ok())
            .unwrap_or_else(|| tb_core::output::PaneInfo {
                name: handle.pane_name.clone(),
                ns: None,
                id: handle.pane_id.to_string(),
                stable_id: handle.pane_id.clone(),
                title: String::new(),
                host: "unknown".to_string(),
                cwd: String::new(),
                cmd: String::new(),
                locked: None,
                kind: tb_core::pane_kind::PaneKind::Unknown,
            });

        emit(&RunResponse {
            status: handle.status,
            command: handle.command,
            pane: pane_info,
            before: if verbose { Some(handle.before_snapshot) } else { None },
            // after-snapshot isn't persisted in the Handle, so it's unavailable
            // on async paths even under --verbose.
            after: None,
            diff,
            exit_code: ec,
            redacted: redacted_count,
            elapsed: handle.elapsed.unwrap_or_default(),
        }, report);
    }
}
