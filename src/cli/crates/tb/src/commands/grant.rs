//! `tb grant` — the only way to widen tb past its two defaults.
//!
//! Issuing is deliberately a two-step round trip through a human. See
//! `tb_core::grant` for the mechanism and `docs/plans/scope-and-grants.md` for
//! why, including the limits of the arrangement.

use tb_core::grant::{self, GrantKind, Limit};
use tb_core::output::{GrantResponse, OutputCtx, emit};
use tb_core::scope::ScopeLevel;

/// Ask for a grant. Displays a code on the user's screen; grants nothing.
/// Blocks up to `wait_secs` for the user to be viewing this window first.
pub fn request(kind: GrantKind, limit: Limit, wait_secs: u64, ctx: &OutputCtx) {
    let pending = match grant::issue_challenge(kind, limit, wait_secs) {
        Ok(p) => p,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };
    emit(
        &GrantResponse {
            status: "awaiting-confirmation".to_string(),
            grant: Some(pending.kind.command()),
            limit: Some(grant::describe_limit(&pending.limit)),
            // The code itself never appears here. If it reached stdout the
            // agent would simply read it back to itself and the round trip
            // would prove nothing.
            note: Some(
                "A confirmation code is on the user's screen. Ask them to read it out, then run `tb grant --confirm <CODE>`. Do not proceed without it."
                    .to_string(),
            ),
        },
        ctx,
    );
}

/// Exchange a code for the grant it stands for.
pub fn confirm(code: &str, ctx: &OutputCtx) {
    let granted = match grant::confirm(code) {
        Ok(g) => g,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };
    emit(
        &GrantResponse {
            status: "granted".to_string(),
            grant: Some(granted.kind.command()),
            limit: Some(grant::describe_limit(&granted.limit)),
            note: None,
        },
        ctx,
    );
}

/// Report what is currently granted. Never fails on "nothing" — an empty
/// answer is the expected steady state.
pub fn status(ctx: &OutputCtx) {
    let scope = grant::scope_grant().ok().flatten();
    let raw = grant::raw_tmux_grant().ok().flatten();

    let mut parts = Vec::new();
    if let Some(g) = &scope {
        parts.push(format!(
            "{} ({})",
            g.kind.command(),
            grant::describe_limit(&g.limit)
        ));
    }
    if let Some(g) = &raw {
        parts.push(format!(
            "{} ({})",
            g.kind.command(),
            grant::describe_limit(&g.limit)
        ));
    }

    emit(
        &GrantResponse {
            status: if parts.is_empty() {
                "none".to_string()
            } else {
                "active".to_string()
            },
            grant: if parts.is_empty() {
                None
            } else {
                Some(parts.join("; "))
            },
            limit: None,
            note: if parts.is_empty() {
                Some("default: window scope, raw tmux denied".to_string())
            } else {
                None
            },
        },
        ctx,
    );
}

/// Drop grants. `kind` of `None` drops every one.
pub fn revoke(kind: Option<GrantKind>, ctx: &OutputCtx) {
    let result = match &kind {
        Some(k) => grant::revoke(k),
        None => grant::revoke_all(),
    };
    if let Err(e) = result {
        tb_core::output::print_error(&e.to_string());
    }
    emit(
        &GrantResponse {
            status: "revoked".to_string(),
            grant: kind.map(|k| k.command()),
            limit: None,
            note: None,
        },
        ctx,
    );
}

/// Spend one raw-tmux use, for the `PreToolUse` hook.
///
/// Exit status is the whole interface — 0 when a grant was live (and has now
/// been decremented if use-limited), 1 otherwise. The hook is a bash script
/// checking `$?`; it does not parse output.
pub fn consume_raw_tmux() -> ! {
    let live = grant::consume(&GrantKind::RawTmux).unwrap_or(false);
    std::process::exit(if live { 0 } else { 1 });
}

/// Build the `GrantKind` for a scope grant.
pub fn scope_kind(level: ScopeLevel) -> GrantKind {
    GrantKind::Scope { level }
}
