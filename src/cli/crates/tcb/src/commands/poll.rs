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

    if plain {
        println!("{}", handle.status);
        if let Some(ref output) = handle.output {
            print!("{output}");
        }
    } else {
        let lines = handle.output.as_ref().map(|o| o.lines().count());
        print_json(&PollResponse {
            handle: handle.id,
            status: handle.status,
            exit_code: handle.exit_code,
            output: handle.output,
            lines,
            elapsed: handle.elapsed,
            mode: handle.mode,
        });
    }
}
