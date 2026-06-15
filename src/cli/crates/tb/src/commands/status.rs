use tb_core::output::{emit, StatusResponse};
use tb_core::pane;
use tb_core::pane_kind::{detect_full, PaneKind};
use tb_core::vault;

pub fn run(target: &str, force: bool, plain: bool, report: bool) {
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

    if plain {
        println!("pane: {} ({})", info.id, info.name.as_deref().unwrap_or("-"));
        println!("host: {}", info.host);
        println!("cwd:  {}", info.cwd);
        println!("cmd:  {}", info.cmd);
        println!(
            "lock: {}",
            info.locked.as_deref().unwrap_or("none")
        );
        println!("kind: {kind_str}");
        if let Some(ref t) = ssh_target {
            println!("ssh:  {t}");
        }
        println!("vault: {}", if vault_running { "running" } else { "stopped" });
        if !secrets_available.is_empty() {
            println!("secrets: {}", secrets_available.join(", "));
        }
    } else {
        emit(&StatusResponse {
            pane: info,
            screen: "normal".to_string(),
            kind: kind_str,
            ssh_target,
            vault_running,
            secrets_available,
        }, report);
    }
}
