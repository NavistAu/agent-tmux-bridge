use tb_core::capture;
use tb_core::handle::Handle;
use tb_core::output::{print_json, CancelResponse};

pub fn run(handle_id: &str, plain: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::cancel_handle(&mut handle) {
        tb_core::output::print_error(&e.to_string());
    }

    if plain {
        println!("{}", handle.status);
        if let Some(ref d) = handle.diff {
            print!("{d}");
        }
    } else {
        print_json(&CancelResponse {
            handle: handle.id,
            status: handle.status,
            diff: handle.diff,
            elapsed: handle.elapsed,
        });
    }
}
