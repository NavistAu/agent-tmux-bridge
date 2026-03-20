use tcb_core::capture;
use tcb_core::handle::Handle;
use tcb_core::output::{print_json, PollResponse};

pub fn run(handle_id: &str, plain: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::poll_handle(&mut handle) {
        tcb_core::output::print_error(&e.to_string());
    }

    let (output, redacted_count) = match handle.output.take() {
        Some(raw) => {
            let (redacted, count) = capture::redact_output(&raw);
            (Some(redacted), count)
        }
        None => (None, 0),
    };

    if plain {
        println!("{}", handle.status);
        if let Some(ref out) = output {
            print!("{out}");
        }
    } else {
        let lines = output.as_ref().map(|o| o.lines().count());
        print_json(&PollResponse {
            handle: handle.id,
            status: handle.status,
            exit_code: handle.exit_code,
            output,
            lines,
            redacted: redacted_count,
            elapsed: handle.elapsed,
            mode: handle.mode,
        });
    }
}
