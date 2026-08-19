use tb_core::output::{ClearResponse, ClearedMark, MarkResponse, OutputCtx, emit};
use tb_core::pane;
use tb_core::pane_id::PaneId;
use tb_core::tmux;

pub fn run_mark(name: &str, pane_id_arg: Option<&str>, ctx: &OutputCtx) {
    let pane = match pane_id_arg {
        Some(id) => match tmux::resolve_to_pane_id(id) {
            Ok(p) => p,
            Err(e) => tb_core::output::print_error(&e.to_string()),
        },
        None => match current_pane_id() {
            Some(p) => p,
            None => tb_core::output::print_error(
                "no --pane specified and $TMUX_PANE not set — are you inside tmux?",
            ),
        },
    };

    if let Err(e) = pane::mark_pane(&pane, name) {
        tb_core::output::print_error(&e.to_string());
    }

    // Marking is the moment the user points you at a pane, so it is the
    // moment to see what is on it. Capturing here serves two purposes at
    // once: the caller is shown the screen, and the look-before-touch gate
    // (tb_core::freshness) records that they were — which is what lets the
    // documented `mark` → act sequence proceed without an extra `tb read`.
    //
    // Best-effort. A capture failure loses the convenience, not the mark:
    // the caller is then told to read the pane before writing to it, which is
    // the correct fallback rather than an error on a mark that did succeed.
    let screen = tmux::capture_pane(&pane, 50)
        .ok()
        .map(|raw| tb_core::capture::strip_ansi(&raw));
    if let Some(s) = &screen {
        tb_core::freshness::record(&pane, s);
    }

    emit(
        &MarkResponse {
            status: "marked".to_string(),
            name: name.to_string(),
            pane_id: pane.to_string(),
            screen,
        },
        ctx,
    );
}

pub fn run_unmark(name: Option<&str>, ctx: &OutputCtx) {
    let codeword = resolve_target_or_current(name);

    // Resolve pane id before unmarking (for the response)
    let pane_id = pane::resolve_codeword(&codeword)
        .map(|p| p.to_string())
        .unwrap_or_default();

    if let Err(e) = pane::unmark_pane(&codeword) {
        tb_core::output::print_error(&e.to_string());
    }

    emit(
        &MarkResponse {
            status: "unmarked".to_string(),
            name: codeword,
            pane_id,
            // Nothing to show: the caller is giving the pane up, not taking
            // it on.
            screen: None,
        },
        ctx,
    );
}

pub fn run_clear(ns: Option<&str>, all_ns: bool, ctx: &OutputCtx) {
    let panes = match pane::list_panes() {
        Ok(p) => p,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let panes = pane::filter_by_ns(panes, ns, all_ns);

    let mut cleared = Vec::new();
    for pane_info in panes {
        let Some(name) = pane_info.name else { continue };
        if pane::unmark_pane(&name).is_ok() {
            cleared.push(ClearedMark {
                name,
                pane_id: pane_info.stable_id.to_string(),
            });
        }
    }

    emit(
        &ClearResponse {
            status: "cleared".to_string(),
            cleared,
        },
        ctx,
    );
}

pub fn run_prune(ns: Option<&str>, all_ns: bool, ctx: &OutputCtx) {
    let panes = match pane::list_panes() {
        Ok(p) => p,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let panes = pane::filter_by_ns(panes, ns, all_ns);

    let mut pruned = Vec::new();
    for pane_info in panes {
        let Some(name) = pane_info.name else { continue };
        let exists = tmux::pane_exists(&pane_info.stable_id).unwrap_or(false);
        if exists {
            continue;
        }
        if pane::unmark_pane(&name).is_ok() {
            pruned.push(ClearedMark {
                name,
                pane_id: pane_info.stable_id.to_string(),
            });
        }
    }

    emit(
        &ClearResponse {
            status: "pruned".to_string(),
            cleared: pruned,
        },
        ctx,
    );
}

/// Look up the `PaneId` of the current pane via $TMUX_PANE.
///
/// `TMUX_PANE` is always set to the `%N` form by tmux itself, so this is a
/// direct parse with no tmux round-trip.
pub(crate) fn current_pane_id() -> Option<PaneId> {
    let tmux_pane = std::env::var("TMUX_PANE").ok()?;
    PaneId::parse(&tmux_pane).ok()
}

/// Look up the codeword (@tb_name) of the current pane via $TMUX_PANE.
pub(crate) fn current_pane_codeword() -> Option<String> {
    let pane = current_pane_id()?;
    tmux::get_pane_option(&pane, "@tb_name").ok().flatten()
}

/// Resolve an optional target argument to a codeword.
/// If target is Some, uses that. If None, falls back to current pane codeword.
pub(crate) fn resolve_target_or_current(target: Option<&str>) -> String {
    match target {
        Some(t) => t.to_string(),
        None => match current_pane_codeword() {
            Some(cw) => cw,
            None => tb_core::output::print_error(
                "no target given and current pane is not registered — use `tb mark` first",
            ),
        },
    }
}

/// Resolve `tb status`'s bare (self) invocation to a `pane::resolve_target`
/// target string, plus whether resolution must be forced open.
///
/// `docs/plans/2026-08-19-status-self-check.md`'s self-check "has nothing
/// to do with which pane was targeted" — it's keyed by `$CLAUDE_PID`, not
/// by pane marking — so unlike `resolve_target_or_current` this must not
/// hard-error just because the current pane has no `@tb_name` mark yet.
/// Prefer the mark when one exists (unchanged, unforced lookup); when the
/// pane is real but unmarked, fall back to its raw stable id with
/// resolution forced open so `pane::resolve_target` still succeeds (with a
/// minimal/`Unknown`-kind `PaneInfo`) and the self-check gets to run. Still
/// exits via `print_error` when there is no current pane at all — tb not
/// running inside tmux has nothing to report either way.
pub(crate) fn resolve_self_target(force: bool) -> (String, bool) {
    match current_pane_codeword() {
        Some(cw) => (cw, force),
        None => match current_pane_id() {
            Some(pane_id) => (pane_id.as_str().to_string(), true),
            None => tb_core::output::print_error(
                "no target given and $TMUX_PANE is not set — are you inside tmux?",
            ),
        },
    }
}
