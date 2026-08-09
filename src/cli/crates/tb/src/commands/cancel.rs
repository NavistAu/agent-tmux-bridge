use tb_core::capture;
use tb_core::handle::Handle;
use tb_core::output::{emit, CancelResponse};
use tb_core::pane;

pub fn run(handle_id: &str, plain: bool, _verbose: bool, report: bool) {
    let mut handle = match Handle::load(handle_id) {
        Ok(h) => h,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = capture::cancel_handle(&mut handle) {
        tb_core::output::print_error(&e.to_string());
    }

    let ec = handle.exit_code;

    if plain {
        println!("{}", handle.status);
        if let Some(ref d) = handle.diff {
            print!("{d}");
        }
    } else {
        // Resolve the affected pane for the response (same fallback as await).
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
        emit(&CancelResponse {
            handle: handle.id,
            status: handle.status,
            pane: pane_info,
            diff: handle.diff,
            exit_code: ec,
            elapsed: handle.elapsed,
        }, report);
    }
}
