use tb_core::capture;
use tb_core::handle::Handle;
use tb_core::output::{emit, PollResponse};

pub fn run(handle_id: &str, plain: bool, _verbose: bool, report: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::poll_handle(&mut handle) {
        tb_core::output::print_error(&e.to_string());
    }

    // Detect stabilization: capture pane twice 50ms apart, compare
    let stabilized = if handle.status == "running" {
        match (
            tb_core::tmux::capture_pane(&handle.pane_id, 500),
            {
                std::thread::sleep(std::time::Duration::from_millis(50));
                tb_core::tmux::capture_pane(&handle.pane_id, 500)
            },
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    } else {
        true
    };

    // Get current command running in pane
    let pane_current_command = capture::get_pane_command(&handle.pane_id)
        .unwrap_or_default();

    let ec = handle.exit_code;

    let (diff, redacted_count) = match handle.diff.take() {
        Some(raw) => {
            let (redacted, count) = capture::redact_output(&raw);
            (Some(redacted), count)
        }
        None => (None, 0),
    };

    if plain {
        println!("{}", handle.status);
        if let Some(ref d) = diff {
            print!("{d}");
        }
    } else {
        emit(&PollResponse {
            handle: handle.id,
            status: handle.status,
            stabilized,
            diff,
            exit_code: ec,
            pane_current_command,
            redacted: redacted_count,
            elapsed: handle.elapsed,
        }, report);
    }
}
