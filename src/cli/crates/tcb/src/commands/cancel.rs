use tcb_core::capture;
use tcb_core::handle::Handle;
use tcb_core::output::{print_json, CancelResponse};

pub fn run(handle_id: &str, plain: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::cancel_handle(&mut handle) {
        tcb_core::output::print_error(&e.to_string());
    }

    if plain {
        println!("{}", handle.status);
        if let Some(ref output) = handle.output {
            print!("{output}");
        }
    } else {
        print_json(&CancelResponse {
            handle: handle.id,
            status: handle.status,
            output: handle.output,
            elapsed: handle.elapsed,
        });
    }
}
