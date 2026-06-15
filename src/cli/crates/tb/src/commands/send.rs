use tb_core::capture::strip_ansi;
use tb_core::output::{emit, SendResponse};
use tb_core::pane;
use tb_core::tmux;

/// Lines of visible-screen scrollback captured for the pre-send snapshot.
/// Matches `tb read`'s default window — enough to see a dialog/prompt.
const BEFORE_LINES: u32 = 50;

pub fn run(target: &str, text: &str, no_enter: bool, force: bool, plain: bool, report: bool) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // Capture the pre-send screen ONLY when we will emit JSON. In --plain the
    // snapshot is unused, and capturing there would let `tb send --plain` start
    // failing before it sends (Codex SF3 — a behavior change for plain mode).
    // Captured before the send so it reflects the pane the text lands in.
    let before = if plain {
        None
    } else {
        match tmux::capture_pane(&pane_id, BEFORE_LINES) {
            Ok(c) => Some(strip_ansi(&c)),
            Err(e) => tb_core::output::print_error(&e.to_string()),
        }
    };

    if let Err(e) = tmux::send_keys(&pane_id, text, true) {
        tb_core::output::print_error(&e.to_string());
    }

    if !no_enter {
        if let Err(e) = tmux::send_enter(&pane_id) {
            tb_core::output::print_error(&e.to_string());
        }
    }

    if plain {
        println!("sent to {}", info.id);
    } else {
        // `before` is always Some on this branch (plain == false above).
        emit(
            &SendResponse {
                status: "sent".to_string(),
                pane: info,
                before: before.unwrap_or_default(),
            },
            report,
        );
    }
}
