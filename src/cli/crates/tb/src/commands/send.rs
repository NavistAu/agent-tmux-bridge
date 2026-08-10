use tb_core::capture::{CAPTURE_DEPTH, strip_ansi};
use tb_core::delta;
use tb_core::output::{emit, OutputCtx, SendResponse};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};
use tb_core::submit::submit_pane;
use tb_core::tmux;
use tb_core::view;

/// Lines of visible-screen scrollback captured for the pre-send snapshot.
/// Matches `tb read`'s default window — enough to see a dialog/prompt.
const BEFORE_LINES: u32 = 50;

/// Delay between transmitting the literal text and the Enter that submits
/// it (tranche F). Two back-to-back `tmux send-keys` calls with no gap
/// between them read, to some TUIs' paste/burst detection, as one input
/// event — an Enter that arrives inside that burst is treated as a pasted
/// newline, not a submit keystroke. Verified live against the ratatui-based
/// OpenAI Codex CLI: the identical send left text sitting unsubmitted when
/// Enter followed immediately, but a bare Enter sent 3s later submitted it.
/// 100ms is comfortably clear of that window (well above realistic
/// burst-detection thresholds) while being imperceptible to a caller.
/// `docs/superpowers/specs/2026-08-11-tb-submit-design.md` covers why a
/// single combined `send-keys` invocation was rejected in favor of this gap.
const ENTER_DELAY_MS: u64 = 100;

/// Default settle timeout for the composed `submit` step, matching `tb
/// submit`'s own CLI default. `send` has no `--timeout` flag of its own —
/// exceeding this indicates a pane that never settles at all, worth
/// surfacing as an error the same way `tb submit`/`tb watch` do.
const SUBMIT_TIMEOUT_SECS: u64 = 60;

#[allow(clippy::too_many_arguments)]
pub fn run(
    target: &str,
    text: &str,
    no_enter: bool,
    as_name: Option<&str>,
    full: bool,
    force: bool,
    ctx: &OutputCtx,
) {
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

    // Validated before any view-store filesystem access (spec §1).
    let view_name = match as_name {
        Some(n) => {
            if let Err(e) = view::validate_name(n) {
                tb_core::output::print_error(&e.to_string());
            }
            n.to_string()
        }
        None => view::mint_name(),
    };

    // Captured before the send so it reflects the pane the text lands in.
    // `SendResponse.before` is a plain `String` (not `Option`), so it is
    // always captured regardless of format/level — `Render` decides whether
    // it is shown (`extra_bodies` only surfaces it at level >= 1).
    let before = match tmux::capture_pane(&pane_id, BEFORE_LINES) {
        Ok(c) => strip_ansi(&c),
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let stored = view::load(&pane_id, &view_name);

    // `send`'s deliberate asymmetry with `read` (spec §2): a fresh view
    // (no stored baseline) establishes the baseline but reports
    // `delta=none` with an empty body rather than dumping the pre-send
    // screen — dumping it on every first send is exactly the cost this
    // tranche removes. `--full` opts back into seeing it: it forces the
    // baseline to "" for the delta computation below (same as `read`), so
    // `delta::compute` reports the whole pre-send screen as content instead
    // of suppressing it.
    let (delta_label, output) = if stored.is_none() && !full {
        ("none", String::new())
    } else {
        let baseline = if full {
            String::new()
        } else {
            stored
                .as_ref()
                .map(|v| v.screen.clone())
                .unwrap_or_default()
        };
        delta::compute(&baseline, &before).into_parts()
    };

    if let Err(e) = tmux::send_keys(&pane_id, text, true) {
        tb_core::output::print_error(&e.to_string());
    }

    // Capture again, now that the text is sitting in the pane, and advance
    // the view to *this* screen rather than the pre-send one (tranche F) —
    // this is the baseline `submit` needs to check whether `text` is still
    // where it landed. Captured at `CAPTURE_DEPTH`, not `BEFORE_LINES`: it
    // must match the depth `submit_pane`'s own settle-loop captures use, or
    // the two screens' line indices would not refer to the same rows and
    // the positional check would compare the wrong lines.
    let after_send = match tmux::capture_pane(&pane_id, CAPTURE_DEPTH) {
        Ok(c) => strip_ansi(&c),
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };
    if let Err(e) = view::advance(
        &pane_id,
        &view_name,
        stored.as_ref(),
        &after_send,
        Some(text.to_string()),
    ) {
        tb_core::output::print_error(&e.to_string());
    }

    // `--no-enter` stops here — nothing was transmitted to submit, so there
    // is nothing yet to verify (spec: `send --no-enter` composition).
    let submit_status = if no_enter {
        None
    } else {
        std::thread::sleep(std::time::Duration::from_millis(ENTER_DELAY_MS));
        match submit_pane(
            &pane_id,
            &view_name,
            std::time::Duration::from_secs(SUBMIT_TIMEOUT_SECS),
        ) {
            Ok(outcome) => Some(outcome.status.as_str().to_string()),
            Err(e) => tb_core::output::print_error(&e.to_string()),
        }
    };

    emit(
        &SendResponse {
            status: "sent".to_string(),
            pane: info,
            before,
            view: view_name,
            delta: delta_label.to_string(),
            output,
            submit_status,
            peer,
        },
        ctx,
    );
}
