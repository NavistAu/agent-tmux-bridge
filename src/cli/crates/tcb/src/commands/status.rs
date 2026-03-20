use tcb_core::output::{print_json, StatusResponse};
use tcb_core::pane;
use tcb_core::vault;

pub fn run(target: &str, force: bool, plain: bool) {
    let (_, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
    };

    let (vault_running, secrets_available) = match vault::VaultClient::connect() {
        Ok(mut client) => {
            let names = client.secret_names().unwrap_or_default();
            (true, names)
        }
        Err(_) => (false, vec![]),
    };

    if plain {
        println!("pane: {} ({})", info.id, info.name.as_deref().unwrap_or("-"));
        println!("host: {}", info.host);
        println!("cwd:  {}", info.cwd);
        println!("cmd:  {}", info.cmd);
        println!("mode: {}", info.mode);
        println!(
            "lock: {}",
            info.locked.as_deref().unwrap_or("none")
        );
        println!("vault: {}", if vault_running { "running" } else { "stopped" });
        if !secrets_available.is_empty() {
            println!("secrets: {}", secrets_available.join(", "));
        }
    } else {
        print_json(&StatusResponse {
            pane: info,
            screen: "normal".to_string(),
            vault_running,
            secrets_available,
        });
    }
}
