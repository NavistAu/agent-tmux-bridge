use tb_core::output::{emit, OutputCtx, StatusResponse};
use tb_core::pane;
use tb_core::pane_kind::{detect_full, PaneKind};
use tb_core::vault;

pub fn run(target: &str, force: bool, ctx: &OutputCtx) {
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

    let kind = detect_full(&pane_id).map(|(k, _)| k).unwrap_or(PaneKind::Unknown);
    let kind_str = serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_else(|| "unknown".to_string());
    let ssh_target = if kind == PaneKind::Ssh {
        tb_core::tmux::tmux_cmd(&["display-message", "-t", pane_id.as_str(), "-p", "#{pane_title}"])
            .ok()
            .and_then(|title| pane::parse_ssh_target(&title))
    } else {
        None
    };

    // status is not guarded (spec §4 — it's how a caller discovers the
    // peer in the first place), so it reports peer unconditionally rather
    // than going through session::guard_agent_pane.
    let peer = tb_core::session::resolve_peer(&pane_id);

    emit(&StatusResponse {
        pane: info,
        kind: kind_str,
        ssh_target,
        vault_running,
        secrets_available,
        peer,
    }, ctx);
}
