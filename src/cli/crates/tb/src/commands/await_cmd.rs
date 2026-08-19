use regex::Regex;
use std::time::Duration;
use tb_core::capture;
use tb_core::handle::Handle;
use tb_core::output::{OutputCtx, RunResponse, emit};
use tb_core::pane;

pub fn run(handle_id: &str, until: Option<&str>, timeout: u64, ctx: &OutputCtx) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let until_re = match until {
        Some(pat) => match Regex::new(pat) {
            Ok(r) => Some(r),
            Err(e) => tb_core::output::print_error(&format!("invalid --until regex: {e}")),
        },
        None => None,
    };

    let matched =
        match capture::await_handle(&mut handle, Duration::from_secs(timeout), until_re.as_ref()) {
            Ok(m) => m,
            Err(e) => tb_core::output::print_error(&e.to_string()),
        };

    let raw_diff = handle.diff.unwrap_or_default();
    let (diff, redacted_count) = capture::redact_output(&raw_diff);

    let ec = handle.exit_code;
    let pane_info = handle
        .pane_name
        .as_deref()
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

    emit(
        &RunResponse {
            status: handle.status,
            command: handle.command,
            pane: pane_info,
            before: if ctx.level >= 2 {
                Some(handle.before_snapshot)
            } else {
                None
            },
            // after-snapshot isn't persisted in the Handle, so it's unavailable
            // on async paths even at higher verbosity.
            after: None,
            diff,
            exit_code: ec,
            redacted: redacted_count,
            elapsed: handle.elapsed.unwrap_or_default(),
            matched,
            // `tb await` is not in the guarded set (spec §4 — only send/read/
            // run/start drive or scrape a pane); it reports no peer.
            peer: None,
        },
        ctx,
    );
}
