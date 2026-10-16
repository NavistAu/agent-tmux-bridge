use tb_core::output::{OutputCtx, StatusResponse, emit};
use tb_core::pane;
use tb_core::pane_kind::{PaneKind, detect_full};
use tb_core::vault;

pub fn run(target: &str, force: bool, is_self: bool, ctx: &OutputCtx) {
    let (pane_id, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tb_core::output::print_error(&e.to_string()),
    };

    let (vault_running, secrets_available) = match vault::VaultClient::connect() {
        Ok(mut client) => {
            let names = client.secret_names().unwrap_or_default();
            (true, names)
        }
        Err(_) => (false, vec![]),
    };

    let kind = detect_full(&pane_id)
        .map(|(k, _)| k)
        .unwrap_or(PaneKind::Unknown);
    let kind_str = serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_else(|| "unknown".to_string());
    let ssh_target = if kind == PaneKind::Ssh {
        tb_core::tmux::tmux_cmd(&[
            "display-message",
            "-t",
            pane_id.as_str(),
            "-p",
            "#{pane_title}",
        ])
        .ok()
        .and_then(|title| pane::parse_ssh_target(&title))
    } else {
        None
    };

    let pane_mode = tb_core::tmux::tmux_cmd(&[
        "display-message",
        "-t",
        pane_id.as_str(),
        "-p",
        "#{pane_mode}",
    ])
    .ok()
    .map(|m| m.trim().to_string())
    .filter(|m| !m.is_empty());

    // status is not guarded (spec §4 — it's how a caller discovers the
    // peer in the first place), so it reports peer unconditionally rather
    // than going through session::guard_agent_pane.
    let peer = tb_core::session::resolve_peer(&pane_id);

    // Self-check (docs/plans/2026-08-19-status-self-check.md): only on the
    // bare `tb status` path — `is_self` — and only when `$CLAUDE_PID`
    // resolves at all (tb outside a Claude Code session has no self to
    // check).
    let self_health = if is_self {
        tb_core::session::self_pid().map(|pid| tb_core::session::self_messaging_health(&pid))
    } else {
        None
    };

    emit(
        &StatusResponse {
            pane: info,
            kind: kind_str,
            ssh_target,
            vault_running,
            secrets_available,
            peer,
            self_messaging: self_health.map(|h| h.as_str().to_string()),
            self_warning: self_health.and_then(|h| h.warning().map(str::to_string)),
            pane_mode,
        },
        ctx,
    );
}
