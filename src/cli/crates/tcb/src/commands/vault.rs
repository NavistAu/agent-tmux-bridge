use std::io::Read;

use tcb_core::output::{print_error, print_json};
use tcb_core::pane;
use tcb_core::vault;

/// Parse a TTL string into seconds.
///
/// Supports: plain seconds ("3600"), units ("1h", "30m", "90s"),
/// and combinations ("1h30m", "2h30m15s").
pub fn parse_ttl(s: &str) -> Result<u64, String> {
    if s.is_empty() {
        return Err("empty TTL string".into());
    }

    // Plain number = seconds
    if let Ok(n) = s.parse::<u64>() {
        if n == 0 {
            return Err("TTL must be greater than zero".into());
        }
        return Ok(n);
    }

    let mut total: u64 = 0;
    let mut current_num = String::new();
    let mut found_unit = false;

    for ch in s.chars() {
        if ch.is_ascii_digit() {
            current_num.push(ch);
        } else {
            let n: u64 = current_num
                .parse()
                .map_err(|_| format!("invalid TTL: {s}"))?;
            current_num.clear();
            found_unit = true;
            match ch {
                'h' => total += n * 3600,
                'm' => total += n * 60,
                's' => total += n,
                _ => return Err(format!("unknown TTL unit '{ch}' in: {s}")),
            }
        }
    }

    // Trailing number with no unit = seconds
    if !current_num.is_empty() {
        let n: u64 = current_num
            .parse()
            .map_err(|_| format!("invalid TTL: {s}"))?;
        if !found_unit {
            // Should have been caught by the plain parse above, but handle anyway
            return Ok(n);
        }
        total += n;
    }

    if total == 0 {
        return Err(format!("TTL must be greater than zero: {s}"));
    }

    Ok(total)
}

pub fn run_store(name: &str, panes: &[String], ttl: Option<&str>, plain: bool) {
    let ttl_secs = ttl.map(|t| match parse_ttl(t) {
        Ok(n) => n,
        Err(e) => print_error(&e),
    });

    // Read secret from stdin
    let mut value = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut value) {
        print_error(&format!("failed to read from stdin: {e}"));
    }
    // Trim trailing newline only
    if value.ends_with('\n') {
        value.pop();
        if value.ends_with('\r') {
            value.pop();
        }
    }
    if value.is_empty() {
        print_error("secret value is empty");
    }

    // Resolve each pane codeword to verify they exist
    let mut pane_codewords = Vec::new();
    for p in panes {
        match pane::resolve_target(p, false) {
            Ok(_) => pane_codewords.push(p.clone()),
            Err(e) => print_error(&e.to_string()),
        }
    }

    if let Err(e) = vault::ensure_running() {
        print_error(&e.to_string());
    }

    let mut client = match vault::VaultClient::connect() {
        Ok(c) => c,
        Err(e) => print_error(&e.to_string()),
    };

    if let Err(e) = client.store(
        name.to_string(),
        value,
        pane_codewords.clone(),
        ttl_secs,
    ) {
        print_error(&e.to_string());
    }

    if plain {
        println!("stored: {name}");
    } else {
        print_json(&serde_json::json!({
            "status": "stored",
            "name": name,
            "panes": pane_codewords,
            "ttl_secs": ttl_secs,
        }));
    }
}

pub fn run_capture(
    name: &str,
    pane_target: &str,
    prompt: &str,
    ttl: Option<&str>,
    force: bool,
    plain: bool,
) {
    let ttl_secs = ttl.map(|t| match parse_ttl(t) {
        Ok(n) => n,
        Err(e) => print_error(&e),
    });

    let (pane_id, info) = match pane::resolve_target(pane_target, force) {
        Ok(r) => r,
        Err(e) => print_error(&e.to_string()),
    };

    if let Err(e) = vault::ensure_running() {
        print_error(&e.to_string());
    }

    let mut client = match vault::VaultClient::connect() {
        Ok(c) => c,
        Err(e) => print_error(&e.to_string()),
    };

    let pane_codeword = info.name.clone();

    if let Err(e) = client.capture(
        name.to_string(),
        pane_id,
        pane_codeword,
        prompt.to_string(),
        ttl_secs,
    ) {
        print_error(&e.to_string());
    }

    if plain {
        println!("captured: {name}");
    } else {
        print_json(&serde_json::json!({
            "status": "captured",
            "name": name,
        }));
    }
}

pub fn run_send(name: &str, pane_target: &str, force: bool, plain: bool) {
    let (pane_id, _info) = match pane::resolve_target(pane_target, force) {
        Ok(r) => r,
        Err(e) => print_error(&e.to_string()),
    };

    // No ensure_running — vault must already be running
    let mut client = match vault::VaultClient::connect() {
        Ok(c) => c,
        Err(e) => print_error(&e.to_string()),
    };

    if let Err(e) = client.send_secret(name.to_string(), pane_id.clone()) {
        print_error(&e.to_string());
    }

    if plain {
        println!("sent: {name}");
    } else {
        print_json(&serde_json::json!({
            "status": "sent",
            "name": name,
            "pane": pane_id,
        }));
    }
}

pub fn run_list(plain: bool) {
    // Try to connect — if vault not running, return empty list
    let result = vault::VaultClient::connect().and_then(|mut c| c.list());

    match result {
        Ok(secrets) => {
            if plain {
                if secrets.is_empty() {
                    println!("(no secrets stored)");
                } else {
                    for s in &secrets {
                        let ttl = s
                            .ttl_secs
                            .map(|t| format!("ttl={}s", t))
                            .unwrap_or_else(|| "no-ttl".to_string());
                        println!(
                            "{} panes=[{}] {} age={}s",
                            s.name,
                            s.panes.join(","),
                            ttl,
                            s.age_secs,
                        );
                    }
                }
            } else {
                print_json(&serde_json::json!({
                    "secrets": secrets,
                    "vault_running": true,
                }));
            }
        }
        Err(_) => {
            if plain {
                println!("(vault not running)");
            } else {
                print_json(&serde_json::json!({
                    "secrets": [],
                    "vault_running": false,
                }));
            }
        }
    }
}

pub fn run_purge(name: Option<&str>, all: bool, plain: bool) {
    // Connect — error if not running
    let mut client = match vault::VaultClient::connect() {
        Ok(c) => c,
        Err(e) => print_error(&e.to_string()),
    };

    if all {
        if let Err(e) = client.purge_all() {
            print_error(&e.to_string());
        }
        if plain {
            println!("purged all secrets");
        } else {
            print_json(&serde_json::json!({
                "status": "purged",
                "target": "all",
            }));
        }
    } else if let Some(n) = name {
        if let Err(e) = client.purge(n.to_string()) {
            print_error(&e.to_string());
        }
        if plain {
            println!("purged: {n}");
        } else {
            print_json(&serde_json::json!({
                "status": "purged",
                "name": n,
            }));
        }
    } else {
        print_error("specify a secret name or --all");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ttl_plain_seconds() {
        assert_eq!(parse_ttl("3600").unwrap(), 3600);
        assert!(parse_ttl("0").is_err());
        assert_eq!(parse_ttl("1").unwrap(), 1);
    }

    #[test]
    fn test_parse_ttl_hours() {
        assert_eq!(parse_ttl("1h").unwrap(), 3600);
        assert_eq!(parse_ttl("2h").unwrap(), 7200);
    }

    #[test]
    fn test_parse_ttl_minutes() {
        assert_eq!(parse_ttl("30m").unwrap(), 1800);
        assert_eq!(parse_ttl("1m").unwrap(), 60);
    }

    #[test]
    fn test_parse_ttl_seconds_unit() {
        assert_eq!(parse_ttl("90s").unwrap(), 90);
    }

    #[test]
    fn test_parse_ttl_combined() {
        assert_eq!(parse_ttl("1h30m").unwrap(), 5400);
        assert_eq!(parse_ttl("2h30m15s").unwrap(), 9015);
    }

    #[test]
    fn test_parse_ttl_trailing_number() {
        // e.g. "1h30" -> 1h + 30s = 3630
        assert_eq!(parse_ttl("1h30").unwrap(), 3630);
    }

    #[test]
    fn test_parse_ttl_empty() {
        assert!(parse_ttl("").is_err());
    }

    #[test]
    fn test_parse_ttl_invalid_unit() {
        assert!(parse_ttl("5x").is_err());
    }

    #[test]
    fn test_parse_ttl_invalid_string() {
        assert!(parse_ttl("abc").is_err());
    }
}
