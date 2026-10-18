use tb_core::capture::strip_ansi;
use tb_core::delta;
use tb_core::output::{OutputCtx, SendResponse, emit};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};
use tb_core::submit::{settle, submit_pane};
use tb_core::tmux;
use tb_core::typing::{self, Jitter, Speed};
use tb_core::view;

/// Lines of visible-screen scrollback captured for the pre-send snapshot.
/// Matches `tb read`'s default window — enough to see a dialog/prompt.
const BEFORE_LINES: u32 = 50;

/// Default settle/verify timeout, matching `tb submit`'s own CLI default.
/// `send` has no `--timeout` flag of its own — exceeding this indicates a
/// pane that never settles at all, worth surfacing as an error the same way
/// `tb submit`/`tb watch` do. Bounds both the post-text settle wait below
/// and the composed `submit_pane` call.
const SETTLE_TIMEOUT_SECS: u64 = 60;

#[allow(clippy::too_many_arguments)]
pub fn run(
    target: &str,
    text: &str,
    no_enter: bool,
    as_name: Option<&str>,
    full: bool,
    human: Option<Speed>,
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

    if let Err(e) = pane::require_designated(&info, target) {
        tb_core::output::print_error(&e.to_string());
    }

    // Look before you touch (tb_core::freshness). After the agent-pane guard
    // so a pane that should be reached by SendMessage says so first. `send`
    // needs no matching `record` — it already advances its own view with the
    // post-send screen further down.
    if let Err(e) = tb_core::freshness::guard(&pane_id, target) {
        tb_core::output::print_error(&e.to_string());
    }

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

    let mut jitter = Jitter::new();
    let typed = match human {
        Some(speed) => typing::type_text(&pane_id, text, speed, &mut jitter),
        None => tmux::send_keys(&pane_id, text, true),
    };
    if let Err(e) = typed {
        tb_core::output::print_error(&e.to_string());
    }

    // Wait for the pane to actually render the text before capturing the
    // baseline `submit` will judge against (tranche F). Capturing on the
    // instant right after `send_keys` returns races the pane's own render
    // cycle — a TUI slower than instant to paint (verified live against
    // the ratatui-based OpenAI Codex CLI) can still show the pre-send
    // screen at that point, so `text` isn't in the baseline at all and the
    // later `submit` call can only report `unclear` ("no position to
    // check"), even though the send/submit genuinely worked. `settle`
    // (shared with `submit_pane`'s own post-Enter wait) fixes this and, as
    // a side effect of requiring continuous stability for a full
    // `SETTLE_IDLE_MS`, also guarantees a real gap before the Enter sent
    // below — the fix for the *other* bug this tranche closes: a burst of
    // text immediately followed by Enter reads as a paste to some TUIs, and
    // an Enter inside a paste is a newline, not a submit. One wait serves
    // both purposes; a fixed sleep here would only have served the second,
    // and was replaced for exactly that reason.
    let (after_send, _) = match settle(
        &pane_id,
        &before,
        std::time::Duration::from_secs(SETTLE_TIMEOUT_SECS),
    ) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // Advance the view to *this* post-send screen rather than the pre-send
    // one (tranche F) — this is the baseline `submit` needs.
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
        if human.is_some() {
            std::thread::sleep(typing::enter_pause(jitter.roll()));
        }
        match submit_pane(
            &pane_id,
            &view_name,
            std::time::Duration::from_secs(SETTLE_TIMEOUT_SECS),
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
