use tb_core::capture::strip_ansi;
use tb_core::output::{emit, OutputCtx, SendResponse};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};
use tb_core::tmux;

/// Lines of visible-screen scrollback captured for the pre-send snapshot.
/// Matches `tb read`'s default window — enough to see a dialog/prompt.
const BEFORE_LINES: u32 = 50;

pub fn run(target: &str, text: &str, no_enter: bool, force: bool, ctx: &OutputCtx) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // The soft guard (spec §4): refuse a pane with a resolved Claude peer
    // unless --force was passed. --force is overloaded (spec §4) — it
    // already means "operate on unregistered panes" via resolve_target
    // above, and here it additionally means "drive this agent pane
    // directly instead of using SendMessage".
    let peer = match session::guard_agent_pane(target, &pane_id, force) {
        Ok(GuardOutcome::NoPeer) => None,
        Ok(GuardOutcome::Forced(session)) => Some(session),
        Err(boxed) => {
            let (e, session) = *boxed;
            tb_core::output::print_agent_guard_error(&e.to_string(), &session, ctx.level)
        }
    };

    // Captured before the send so it reflects the pane the text lands in.
    // `SendResponse.before` is a plain `String` (not `Option`), so it is
    // always captured regardless of format/level — `Render` decides whether
    // it is shown (`payload` only surfaces it at level >= 1).
    let before = match tmux::capture_pane(&pane_id, BEFORE_LINES) {
        Ok(c) => strip_ansi(&c),
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    if let Err(e) = tmux::send_keys(&pane_id, text, true) {
        tb_core::output::print_error(&e.to_string());
    }

    if !no_enter {
        if let Err(e) = tmux::send_enter(&pane_id) {
            tb_core::output::print_error(&e.to_string());
        }
    }

    emit(
        &SendResponse {
            status: "sent".to_string(),
            pane: info,
            before,
            peer,
        },
        ctx,
    );
}
