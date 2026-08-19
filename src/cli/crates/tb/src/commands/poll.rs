use tb_core::capture;
use tb_core::handle::Handle;
use tb_core::output::{OutputCtx, PollResponse, emit};
use tb_core::pane_id::PaneId;
use tb_core::stability::Stability;

/// Samples taken to judge live stabilization, 50ms apart — matches
/// `Stability`'s rolling window so a spinner/counter line has enough
/// transitions within this one poll call to be classified volatile and
/// excluded, rather than a plain two-sample equality check that an animated
/// pane can never satisfy (see stability.rs).
const STABILITY_SAMPLES: u32 = 5;

/// Self-contained stabilization check: samples the pane `STABILITY_SAMPLES`
/// times, independent of `poll_handle`'s own bookkeeping, so it produces a
/// meaningful answer for every capture strategy (`poll_handle` only
/// accumulates cross-call history for the `Diff` strategy).
fn sample_stabilized(pane: &PaneId) -> bool {
    let mut stability = Stability::new();
    for i in 0..STABILITY_SAMPLES {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        match tb_core::tmux::capture_pane(pane, capture::CAPTURE_DEPTH) {
            Ok(raw) => stability.push(&capture::strip_ansi(&raw)),
            Err(_) => return false,
        }
    }
    stability.is_stable()
}

pub fn run(handle_id: &str, ctx: &OutputCtx) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::poll_handle(&mut handle) {
        tb_core::output::print_error(&e.to_string());
    }

    let stabilized = if handle.status == "running" {
        sample_stabilized(&handle.pane_id)
    } else {
        true
    };

    // Get current command running in pane
    let pane_current_command = capture::get_pane_command(&handle.pane_id).unwrap_or_default();

    let ec = handle.exit_code;

    let (diff, redacted_count) = match handle.diff.take() {
        Some(raw) => {
            let (redacted, count) = capture::redact_output(&raw);
            (Some(redacted), count)
        }
        None => (None, 0),
    };

    emit(
        &PollResponse {
            handle: handle.id,
            status: handle.status,
            stabilized,
            diff,
            exit_code: ec,
            pane_current_command,
            redacted: redacted_count,
            elapsed: handle.elapsed,
        },
        ctx,
    );
}
