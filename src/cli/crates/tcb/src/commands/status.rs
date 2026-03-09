use tcb_core::output::{print_json, StatusResponse};
use tcb_core::pane;

pub fn run(target: &str, force: bool, plain: bool) {
    let (_, info) = match pane::resolve_target(target, force) {
        Ok(r) => r,
        Err(e) => tcb_core::output::print_error(&e.to_string()),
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
    } else {
        print_json(&StatusResponse {
            pane: info,
            screen: "normal".to_string(),
            vault_running: false,
            secrets_available: vec![],
        });
    }
}
