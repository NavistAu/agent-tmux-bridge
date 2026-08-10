use regex::Regex;
use std::time::Duration;
use tb_core::capture;
use tb_core::delta;
use tb_core::output::{emit, OutputCtx, WatchResponse};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};
use tb_core::view;

#[allow(clippy::too_many_arguments)]
pub fn run(
    target: &str,
    until: Option<&str>,
    idle: Option<u64>,
    timeout: u64,
    as_name: Option<&str>,
    force: bool,
    ctx: &OutputCtx,
) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // The soft guard (spec §4) — `watch` is the fifth guarded call site
    // alongside send/read/run/start: it exists to watch a pane's screen,
    // exactly what an agent pane should route through SendMessage for
    // instead. See send.rs for the full rationale.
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

    let until_re = match until {
        Some(pat) => match Regex::new(pat) {
            Ok(r) => Some(r),
            Err(e) => tb_core::output::print_error(&format!("invalid --until regex: {e}")),
        },
        None => None,
    };
    // Neither predicate given: default to --idle 500 (spec §4).
    let idle_ms = idle.or_else(|| if until_re.is_none() { Some(500) } else { None });

    // Snapshot the baseline before blocking, so the delta reflects "what
    // changed while we waited", not just the final tick.
    let stored = view::load(&pane_id, &view_name);

    let (content, matched) = match capture::watch_pane(
        &pane_id,
        until_re.as_ref(),
        idle_ms,
        Duration::from_secs(timeout),
    ) {
        Ok(r) => r,
        // Timeout (or a dead pane) leaves the view untouched — no
        // `view::advance` call on this path — so a retry still deltas
        // against the right baseline (spec §4).
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let baseline = stored
        .as_ref()
        .map(|v| v.screen.clone())
        .unwrap_or_default();
    let (delta_label, output) = delta::compute(&baseline, &content).into_parts();

    if let Err(e) = view::advance(&pane_id, &view_name, stored.as_ref(), &content, None) {
        tb_core::output::print_error(&e.to_string());
    }

    emit(
        &WatchResponse {
            pane: info,
            view: view_name,
            delta: delta_label.to_string(),
            output,
            matched,
            peer,
        },
        ctx,
    );
}
