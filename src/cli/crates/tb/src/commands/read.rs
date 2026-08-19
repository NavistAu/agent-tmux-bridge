use tb_core::delta;
use tb_core::output::{OutputCtx, ReadResponse, emit};
use tb_core::pane;
use tb_core::session::{self, GuardOutcome};
use tb_core::tmux;
use tb_core::view;

pub fn run(
    target: &str,
    lines: u32,
    as_name: Option<&str>,
    full: bool,
    force: bool,
    ctx: &OutputCtx,
) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // The soft guard (spec §4) — see send.rs for the full rationale.
    let peer = match session::guard_agent_pane(target, &pane_id, force) {
        Ok(GuardOutcome::NoPeer) => None,
        Ok(GuardOutcome::Forced(session)) => Some(session),
        Err(boxed) => {
            let (e, session) = *boxed;
            tb_core::output::print_agent_guard_error(&e.to_string(), &session, ctx.level)
        }
    };

    // Validated before any view-store filesystem access (spec §1) — a name
    // containing `/` or `..` must be rejected outright, not just tolerated
    // by the store's own defenses.
    let view_name = match as_name {
        Some(n) => {
            if let Err(e) = view::validate_name(n) {
                tb_core::output::print_error(&e.to_string());
            }
            n.to_string()
        }
        None => view::mint_name(),
    };

    let content = match tmux::capture_pane(&pane_id, lines) {
        Ok(c) => c,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    // `--full` bypasses the stored baseline for the delta itself, but
    // `stored` (used for revision continuity below) is still the real
    // lookup either way. A missing/stale/bypassed baseline is treated as
    // "", which is exactly what makes an empty-baseline delta the whole
    // screen (spec §3) — read's "first call returns everything" behaviour
    // needs no special case.
    let stored = view::load(&pane_id, &view_name);
    let baseline = if full {
        String::new()
    } else {
        stored
            .as_ref()
            .map(|v| v.screen.clone())
            .unwrap_or_default()
    };
    let (delta_label, output) = delta::compute(&baseline, &content).into_parts();

    if let Err(e) = view::advance(&pane_id, &view_name, stored.as_ref(), &content, None) {
        tb_core::output::print_error(&e.to_string());
    }

    let line_count = content.lines().count();
    emit(
        &ReadResponse {
            pane: info,
            output,
            lines: line_count,
            view: view_name,
            delta: delta_label.to_string(),
            peer,
        },
        ctx,
    );
}
