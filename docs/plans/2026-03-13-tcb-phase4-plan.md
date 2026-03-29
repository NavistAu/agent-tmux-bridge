# TCB Phase 4: Secret Vault Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Add a `tcb-vault` daemon that holds secrets in memory, provides deterministic redaction, monitors pane lifetimes, and supports credential capture with echo disabled. Add `tcb vault store/capture/send/list/purge` CLI commands that communicate with the daemon over a Unix socket.

**Architecture:** A new `tcb-vault` binary crate joins the workspace. It runs as a long-lived daemon listening on a Unix socket (`/tmp/tcb-vault-<uid>.sock`, permissions 0600). Secrets are stored in an in-memory `HashMap<String, Secret>` — never serialized to disk. The daemon monitors associated pane PIDs via periodic `tmux list-panes` checks and purges secrets when all associated panes die. TTL-based expiry runs on the same tick. The `tcb` CLI gains a `vault` subcommand group that connects to the daemon socket, sends JSON-RPC-style requests, and formats responses. Credential capture works by the daemon sending a prompt to the target pane via `tmux send-keys`, disabling echo with `stty -echo`, reading one line of input, re-enabling echo, and storing the value. The existing `StatusResponse` already has `vault_running` and `secrets_available` fields — Phase 4 populates them. The existing `RunResponse` has a `redacted` counter — Phase 4 populates it via deterministic redaction against stored secrets.

**Tech Stack:** Rust (2024 edition), existing deps (clap, serde, serde_json, thiserror), new deps: `tokio` (rt, net, time, sync, signal, io, macros features) for the daemon async runtime, `nix` (features: user, term) for uid lookup and terminal control

**Design doc:** `docs/plans/2026-03-09-tcb-v2-design.md`

**Phase 4 verification criteria (from design doc):**
- `echo "s3cret" | tcb vault store pw --pane test --ttl 1h` stores the secret
- `tcb vault send pw test` sends value without context exposure
- `tcb run test-pane "echo s3cret"` returns `[REDACTED:pw]`
- Kill pane — secret purged
- `tcb vault capture become-pw --pane test --prompt "Password:"` prompts user, stores value on input, returns without exposing it

---

## Project Structure Changes

```
src/cli/
  Cargo.toml                      # MODIFY: add tcb-vault to workspace members
  crates/
    tcb-core/
      Cargo.toml                   # MODIFY: add tokio (net feature only, for UnixStream client)
      src/
        lib.rs                     # MODIFY: add pub mod vault;
        vault.rs                   # CREATE: vault client, protocol types, redaction
        capture.rs                 # MODIFY: add redaction pass to output collection
        error.rs                   # MODIFY: add VaultError variant
        output.rs                  # MODIFY: add vault response types
    tcb/
      Cargo.toml                   # (no change)
      src/
        main.rs                    # MODIFY: add Vault subcommand group
        commands/
          mod.rs                   # MODIFY: add pub mod vault;
          vault.rs                 # CREATE: vault subcommand dispatcher
          status.rs                # MODIFY: populate vault_running + secrets_available
      tests/
        integration/
          main.rs                  # MODIFY: add mod test_vault;
          test_vault.rs            # CREATE: vault integration tests
    tcb-vault/
      Cargo.toml                   # CREATE: new binary crate
      src/
        main.rs                    # CREATE: daemon entry point, socket listener
        store.rs                   # CREATE: SecretStore (HashMap + TTL + pane monitoring)
        protocol.rs                # CREATE: request/response JSON types
        capture.rs                 # CREATE: credential capture via tmux
```

---

## Task 1: Scaffold the `tcb-vault` crate

**Files:**
- Create: `src/cli/crates/tcb-vault/Cargo.toml`
- Create: `src/cli/crates/tcb-vault/src/main.rs`
- Modify: `src/cli/Cargo.toml`

**Step 1: Create Cargo.toml for tcb-vault**

Create `src/cli/crates/tcb-vault/Cargo.toml`:

```toml
[package]
name = "tcb-vault"
version.workspace = true
edition.workspace = true

[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["rt", "net", "time", "sync", "signal", "io-util", "macros"] }
nix = { version = "0.29", features = ["user", "term"] }
thiserror = "2"
```

**Step 2: Create minimal main.rs**

Create `src/cli/crates/tcb-vault/src/main.rs`:

```rust
fn main() {
    println!("tcb-vault daemon placeholder");
}
```

**Step 3: Add tcb-vault to workspace members**

In `src/cli/Cargo.toml`, add `"crates/tcb-vault"` to the `members` array.

**Step 4: Verify it compiles**

Run: `cd src/cli && cargo build`
Expected: successful compilation of all three crates

**Step 5: Commit**

```bash
git add src/cli/crates/tcb-vault/ src/cli/Cargo.toml
git commit -m "scaffold: add tcb-vault crate to workspace"
```

---

## Task 2: Define the IPC protocol types

**Files:**
- Create: `src/cli/crates/tcb-vault/src/protocol.rs`
- Modify: `src/cli/crates/tcb-vault/src/main.rs`

**Step 1: Write the protocol module**

Create `src/cli/crates/tcb-vault/src/protocol.rs`:

```rust
use serde::{Deserialize, Serialize};

/// Request from tcb CLI to tcb-vault daemon.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum Request {
    /// Store a secret value.
    #[serde(rename = "store")]
    Store {
        name: String,
        value: String,
        panes: Vec<String>,
        ttl_secs: Option<u64>,
    },

    /// Capture a credential from the user via a pane.
    #[serde(rename = "capture")]
    Capture {
        name: String,
        pane_id: String,
        pane_codeword: Option<String>,
        prompt: String,
        ttl_secs: Option<u64>,
    },

    /// Send a stored secret to a pane.
    #[serde(rename = "send")]
    Send { name: String, pane_id: String },

    /// List stored secret names and metadata (never values).
    #[serde(rename = "list")]
    List,

    /// Purge a specific secret.
    #[serde(rename = "purge")]
    Purge { name: String },

    /// Purge all secrets.
    #[serde(rename = "purge_all")]
    PurgeAll,

    /// Redact secret values from text. Returns redacted text + count.
    #[serde(rename = "redact")]
    Redact { text: String },

    /// Ping — used by client to check if daemon is alive.
    #[serde(rename = "ping")]
    Ping,

    /// Shutdown the daemon.
    #[serde(rename = "shutdown")]
    Shutdown,
}

/// Response from tcb-vault daemon to tcb CLI.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status")]
pub enum Response {
    #[serde(rename = "ok")]
    Ok {
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<ResponseData>,
    },

    #[serde(rename = "error")]
    Error { message: String },
}

/// Payload for successful responses.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ResponseData {
    SecretList {
        secrets: Vec<SecretInfo>,
    },
    Redacted {
        text: String,
        count: u32,
    },
    Captured {
        name: String,
    },
    SecretNames {
        names: Vec<String>,
    },
}

/// Metadata about a stored secret (never includes the value).
#[derive(Debug, Serialize, Deserialize)]
pub struct SecretInfo {
    pub name: String,
    pub panes: Vec<String>,
    pub ttl_secs: Option<u64>,
    pub age_secs: u64,
}

impl Response {
    pub fn ok() -> Self {
        Response::Ok { data: None }
    }

    pub fn ok_with(data: ResponseData) -> Self {
        Response::Ok { data: Some(data) }
    }

    pub fn error(msg: impl Into<String>) -> Self {
        Response::Error {
            message: msg.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_request_store_roundtrip() {
        let req = Request::Store {
            name: "pw".to_string(),
            value: "s3cret".to_string(),
            panes: vec!["infra".to_string()],
            ttl_secs: Some(3600),
        };
        let json = serde_json::to_string(&req).unwrap();
        let back: Request = serde_json::from_str(&json).unwrap();
        match back {
            Request::Store { name, value, panes, ttl_secs } => {
                assert_eq!(name, "pw");
                assert_eq!(value, "s3cret");
                assert_eq!(panes, vec!["infra"]);
                assert_eq!(ttl_secs, Some(3600));
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn test_response_ok_roundtrip() {
        let resp = Response::ok();
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains("\"status\":\"ok\""));
    }

    #[test]
    fn test_response_error_roundtrip() {
        let resp = Response::error("something broke");
        let json = serde_json::to_string(&resp).unwrap();
        let back: Response = serde_json::from_str(&json).unwrap();
        match back {
            Response::Error { message } => assert_eq!(message, "something broke"),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn test_request_ping_roundtrip() {
        let req = Request::Ping;
        let json = serde_json::to_string(&req).unwrap();
        let back: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, Request::Ping));
    }

    #[test]
    fn test_request_redact_roundtrip() {
        let req = Request::Redact {
            text: "password is s3cret".to_string(),
        };
        let json = serde_json::to_string(&req).unwrap();
        let back: Request = serde_json::from_str(&json).unwrap();
        match back {
            Request::Redact { text } => assert_eq!(text, "password is s3cret"),
            _ => panic!("wrong variant"),
        }
    }
}
```

**Step 2: Wire module into main.rs**

Update `src/cli/crates/tcb-vault/src/main.rs`:

```rust
mod protocol;

fn main() {
    println!("tcb-vault daemon placeholder");
}
```

**Step 3: Run tests**

Run: `cd src/cli && cargo test -p tcb-vault`
Expected: all protocol tests pass

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-vault/src/protocol.rs src/cli/crates/tcb-vault/src/main.rs
git commit -m "feat: define vault IPC protocol types with serde"
```

---

## Task 3: Implement the SecretStore

**Files:**
- Create: `src/cli/crates/tcb-vault/src/store.rs`
- Modify: `src/cli/crates/tcb-vault/src/main.rs`

**Step 1: Write the failing test — store and retrieve**

Create `src/cli/crates/tcb-vault/src/store.rs` with tests first, then implementation:

```rust
use std::collections::HashMap;
use std::time::Instant;

/// A secret held in memory.
pub struct Secret {
    pub name: String,
    pub value: String,
    /// Pane codewords associated with this secret.
    pub panes: Vec<String>,
    /// Optional TTL in seconds.
    pub ttl_secs: Option<u64>,
    /// When the secret was stored.
    pub created_at: Instant,
}

/// In-memory secret store. Never serialized to disk.
pub struct SecretStore {
    secrets: HashMap<String, Secret>,
}

impl SecretStore {
    pub fn new() -> Self {
        SecretStore {
            secrets: HashMap::new(),
        }
    }

    /// Store a secret. Overwrites if name already exists.
    pub fn store(&mut self, name: String, value: String, panes: Vec<String>, ttl_secs: Option<u64>) {
        self.secrets.insert(
            name.clone(),
            Secret {
                name,
                value,
                panes,
                ttl_secs,
                created_at: Instant::now(),
            },
        );
    }

    /// Get a secret value by name. Returns None if not found.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.secrets.get(name).map(|s| s.value.as_str())
    }

    /// Remove a secret by name. Returns true if it existed.
    pub fn purge(&mut self, name: &str) -> bool {
        self.secrets.remove(name).is_some()
    }

    /// Remove all secrets.
    pub fn purge_all(&mut self) {
        self.secrets.clear();
    }

    /// List secret metadata (never values).
    pub fn list(&self) -> Vec<SecretMetadata> {
        self.secrets
            .values()
            .map(|s| SecretMetadata {
                name: s.name.clone(),
                panes: s.panes.clone(),
                ttl_secs: s.ttl_secs,
                age_secs: s.created_at.elapsed().as_secs(),
            })
            .collect()
    }

    /// Get all secret names.
    pub fn names(&self) -> Vec<String> {
        self.secrets.keys().cloned().collect()
    }

    /// Check if the store is empty.
    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    /// Purge secrets whose TTL has expired. Returns names of purged secrets.
    pub fn purge_expired(&mut self) -> Vec<String> {
        let expired: Vec<String> = self
            .secrets
            .iter()
            .filter(|(_, s)| {
                s.ttl_secs
                    .map(|ttl| s.created_at.elapsed().as_secs() >= ttl)
                    .unwrap_or(false)
            })
            .map(|(name, _)| name.clone())
            .collect();

        for name in &expired {
            self.secrets.remove(name);
        }
        expired
    }

    /// Purge secrets whose associated panes are all dead.
    /// `live_panes` is the set of pane codewords currently alive.
    pub fn purge_dead_panes(&mut self, live_panes: &[String]) -> Vec<String> {
        let dead: Vec<String> = self
            .secrets
            .iter()
            .filter(|(_, s)| {
                !s.panes.is_empty()
                    && s.panes.iter().all(|p| !live_panes.contains(p))
            })
            .map(|(name, _)| name.clone())
            .collect();

        for name in &dead {
            self.secrets.remove(name);
        }
        dead
    }

    /// Deterministic redaction: replace exact occurrences of secret values in text.
    /// Returns (redacted_text, count_of_redactions).
    pub fn redact(&self, text: &str) -> (String, u32) {
        let mut result = text.to_string();
        let mut count = 0u32;

        // Sort secrets by value length descending so longer values are replaced first
        // (prevents partial matches when one secret is a substring of another)
        let mut secrets: Vec<&Secret> = self.secrets.values().collect();
        secrets.sort_by(|a, b| b.value.len().cmp(&a.value.len()));

        for secret in &secrets {
            if secret.value.is_empty() {
                continue;
            }
            let replacement = format!("[REDACTED:{}]", secret.name);
            let matches = result.matches(&secret.value).count() as u32;
            if matches > 0 {
                result = result.replace(&secret.value, &replacement);
                count += matches;
            }
        }
        (result, count)
    }
}

pub struct SecretMetadata {
    pub name: String,
    pub panes: Vec<String>,
    pub ttl_secs: Option<u64>,
    pub age_secs: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_store_and_get() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "s3cret".into(), vec!["infra".into()], None);
        assert_eq!(store.get("pw"), Some("s3cret"));
        assert_eq!(store.get("nope"), None);
    }

    #[test]
    fn test_store_overwrites() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "old".into(), vec![], None);
        store.store("pw".into(), "new".into(), vec![], None);
        assert_eq!(store.get("pw"), Some("new"));
    }

    #[test]
    fn test_purge() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "val".into(), vec![], None);
        assert!(store.purge("pw"));
        assert!(!store.purge("pw"));
        assert_eq!(store.get("pw"), None);
    }

    #[test]
    fn test_purge_all() {
        let mut store = SecretStore::new();
        store.store("a".into(), "1".into(), vec![], None);
        store.store("b".into(), "2".into(), vec![], None);
        store.purge_all();
        assert!(store.is_empty());
    }

    #[test]
    fn test_list_metadata() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "s3cret".into(), vec!["infra".into()], Some(3600));
        let list = store.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "pw");
        assert_eq!(list[0].panes, vec!["infra"]);
        assert_eq!(list[0].ttl_secs, Some(3600));
    }

    #[test]
    fn test_names() {
        let mut store = SecretStore::new();
        store.store("a".into(), "1".into(), vec![], None);
        store.store("b".into(), "2".into(), vec![], None);
        let mut names = store.names();
        names.sort();
        assert_eq!(names, vec!["a", "b"]);
    }

    #[test]
    fn test_redact_single() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "s3cret".into(), vec![], None);
        let (text, count) = store.redact("the password is s3cret ok");
        assert_eq!(text, "the password is [REDACTED:pw] ok");
        assert_eq!(count, 1);
    }

    #[test]
    fn test_redact_multiple_occurrences() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "abc".into(), vec![], None);
        let (text, count) = store.redact("abc and abc again");
        assert_eq!(text, "[REDACTED:pw] and [REDACTED:pw] again");
        assert_eq!(count, 2);
    }

    #[test]
    fn test_redact_multiple_secrets() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "pass".into(), vec![], None);
        store.store("token".into(), "tok123".into(), vec![], None);
        let (text, count) = store.redact("pass and tok123");
        assert!(text.contains("[REDACTED:pw]"));
        assert!(text.contains("[REDACTED:token]"));
        assert_eq!(count, 2);
    }

    #[test]
    fn test_redact_longer_first() {
        let mut store = SecretStore::new();
        store.store("short".into(), "abc".into(), vec![], None);
        store.store("long".into(), "abcdef".into(), vec![], None);
        let (text, _) = store.redact("abcdef");
        // Longer secret should be replaced first
        assert_eq!(text, "[REDACTED:long]");
    }

    #[test]
    fn test_redact_no_match() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "s3cret".into(), vec![], None);
        let (text, count) = store.redact("nothing to redact");
        assert_eq!(text, "nothing to redact");
        assert_eq!(count, 0);
    }

    #[test]
    fn test_redact_empty_value_skipped() {
        let mut store = SecretStore::new();
        store.store("empty".into(), "".into(), vec![], None);
        let (text, count) = store.redact("some text");
        assert_eq!(text, "some text");
        assert_eq!(count, 0);
    }

    #[test]
    fn test_purge_dead_panes() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "val".into(), vec!["infra".into()], None);
        store.store("token".into(), "tok".into(), vec!["logs".into()], None);

        let live = vec!["infra".to_string()];
        let purged = store.purge_dead_panes(&live);

        assert_eq!(purged, vec!["token"]);
        assert_eq!(store.get("pw"), Some("val"));
        assert_eq!(store.get("token"), None);
    }

    #[test]
    fn test_purge_dead_panes_partial_alive() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "val".into(), vec!["infra".into(), "logs".into()], None);

        // One pane still alive — secret survives
        let live = vec!["infra".to_string()];
        let purged = store.purge_dead_panes(&live);
        assert!(purged.is_empty());
        assert_eq!(store.get("pw"), Some("val"));
    }

    #[test]
    fn test_purge_dead_panes_no_panes_associated() {
        let mut store = SecretStore::new();
        store.store("pw".into(), "val".into(), vec![], None);

        let live: Vec<String> = vec![];
        let purged = store.purge_dead_panes(&live);
        // Secrets with no pane associations are not purged by dead-pane logic
        assert!(purged.is_empty());
    }
}
```

**Step 2: Wire module into main.rs**

Update `src/cli/crates/tcb-vault/src/main.rs`:

```rust
mod protocol;
mod store;

fn main() {
    println!("tcb-vault daemon placeholder");
}
```

**Step 3: Run tests**

Run: `cd src/cli && cargo test -p tcb-vault`
Expected: all store tests pass

**Step 4: Commit**

```bash
git add src/cli/crates/tcb-vault/src/store.rs src/cli/crates/tcb-vault/src/main.rs
git commit -m "feat: implement SecretStore with redaction, TTL, and pane monitoring"
```

---

## Task 4: Implement the vault daemon (socket listener + request handler)

**Files:**
- Modify: `src/cli/crates/tcb-vault/src/main.rs`

This is the core daemon. It listens on a Unix socket, accepts connections, reads newline-delimited JSON requests, dispatches to the store, and sends JSON responses. A background task runs every 10 seconds to purge expired secrets and check for dead panes.

**Step 1: Write the daemon main.rs**

Replace `src/cli/crates/tcb-vault/src/main.rs`:

```rust
mod protocol;
mod store;

use protocol::{Request, Response, ResponseData, SecretInfo};
use store::SecretStore;
use std::process::Command;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::Mutex;

/// Socket path: /tmp/tcb-vault-<uid>.sock
fn socket_path() -> String {
    let uid = nix::unistd::getuid().as_raw();
    format!("/tmp/tcb-vault-{uid}.sock")
}

/// Get live pane codewords by running tmux list-panes and checking @tcb_name options.
fn get_live_pane_codewords() -> Vec<String> {
    let output = Command::new("tmux")
        .args(["list-panes", "-a", "-F", "#{session_name}:#{window_index}.#{pane_index}"])
        .output();

    let pane_ids: Vec<String> = match output {
        Ok(o) if o.status.success() => {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.is_empty())
                .map(|s| s.to_string())
                .collect()
        }
        _ => return vec![],
    };

    let mut codewords = Vec::new();
    for pane_id in &pane_ids {
        let name_output = Command::new("tmux")
            .args(["show-options", "-p", "-t", pane_id, "-v", "@tcb_name"])
            .output();
        if let Ok(o) = name_output {
            if o.status.success() {
                let name = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !name.is_empty() {
                    codewords.push(name);
                }
            }
        }
    }
    codewords
}

/// Send a secret value to a pane via tmux send-keys (literal).
fn send_secret_to_pane(value: &str, pane_id: &str) -> Result<(), String> {
    let status = Command::new("tmux")
        .args(["send-keys", "-t", pane_id, "-l", value])
        .status()
        .map_err(|e| format!("failed to run tmux: {e}"))?;

    if !status.success() {
        return Err(format!("tmux send-keys failed for pane {pane_id}"));
    }
    Ok(())
}

async fn handle_request(
    req: Request,
    store: &Arc<Mutex<SecretStore>>,
) -> Response {
    match req {
        Request::Ping => Response::ok(),

        Request::Store { name, value, panes, ttl_secs } => {
            let mut s = store.lock().await;
            s.store(name, value, panes, ttl_secs);
            Response::ok()
        }

        Request::List => {
            let s = store.lock().await;
            let secrets = s.list().into_iter().map(|m| SecretInfo {
                name: m.name,
                panes: m.panes,
                ttl_secs: m.ttl_secs,
                age_secs: m.age_secs,
            }).collect();
            Response::ok_with(ResponseData::SecretList { secrets })
        }

        Request::Purge { name } => {
            let mut s = store.lock().await;
            if s.purge(&name) {
                Response::ok()
            } else {
                Response::error(format!("secret '{name}' not found"))
            }
        }

        Request::PurgeAll => {
            let mut s = store.lock().await;
            s.purge_all();
            Response::ok()
        }

        Request::Redact { text } => {
            let s = store.lock().await;
            let (redacted, count) = s.redact(&text);
            Response::ok_with(ResponseData::Redacted { text: redacted, count })
        }

        Request::Send { name, pane_id } => {
            let s = store.lock().await;
            match s.get(&name) {
                Some(value) => {
                    let val = value.to_string();
                    drop(s);
                    match send_secret_to_pane(&val, &pane_id) {
                        Ok(()) => Response::ok(),
                        Err(e) => Response::error(e),
                    }
                }
                None => Response::error(format!("secret '{name}' not found")),
            }
        }

        Request::Capture { name, pane_id, pane_codeword, prompt, ttl_secs } => {
            // Credential capture: prompt user, disable echo, read input, store
            let panes = match pane_codeword {
                Some(cw) => vec![cw],
                None => vec![],
            };

            // Send prompt to pane
            let prompt_cmd = format!("printf '\\n{}' ", prompt.replace('\'', "'\\''"));
            let send_result = Command::new("tmux")
                .args(["send-keys", "-t", &pane_id, "-l", &prompt_cmd])
                .status();
            if send_result.is_err() || !send_result.unwrap().success() {
                return Response::error("failed to send prompt to pane");
            }
            let _ = Command::new("tmux")
                .args(["send-keys", "-t", &pane_id, "Enter"])
                .status();

            // Disable echo, read one line, re-enable echo via shell command
            let capture_seq = format!(
                "stty -echo; read __tcb_cap_val; stty echo; \
                 printf '%s' \"$__tcb_cap_val\" > /tmp/tcb-capture-{name}; \
                 unset __tcb_cap_val; echo"
            );
            let _ = Command::new("tmux")
                .args(["send-keys", "-t", &pane_id, "-l", &capture_seq])
                .status();
            let _ = Command::new("tmux")
                .args(["send-keys", "-t", &pane_id, "Enter"])
                .status();

            // Wait for the capture file to appear (user needs to type + enter)
            let capture_file = format!("/tmp/tcb-capture-{name}");
            let timeout = tokio::time::Duration::from_secs(120);
            let start = tokio::time::Instant::now();
            loop {
                if std::path::Path::new(&capture_file).exists() {
                    // Small delay to ensure write is flushed
                    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
                    break;
                }
                if start.elapsed() > timeout {
                    return Response::error("capture timed out after 120s");
                }
                tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;
            }

            // Read and immediately delete the capture file
            let value = match std::fs::read_to_string(&capture_file) {
                Ok(v) => v,
                Err(e) => return Response::error(format!("failed to read capture file: {e}")),
            };
            let _ = std::fs::remove_file(&capture_file);

            let mut s = store.lock().await;
            s.store(name.clone(), value, panes, ttl_secs);
            Response::ok_with(ResponseData::Captured { name })
        }

        Request::Shutdown => {
            // Signal handled by the listener loop
            Response::ok()
        }
    }
}

#[tokio::main]
async fn main() {
    let sock_path = socket_path();

    // Remove stale socket file
    let _ = std::fs::remove_file(&sock_path);

    let listener = UnixListener::bind(&sock_path).unwrap_or_else(|e| {
        eprintln!("failed to bind {sock_path}: {e}");
        std::process::exit(1);
    });

    // Set socket permissions to 0600
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600)).ok();
    }

    eprintln!("tcb-vault listening on {sock_path}");

    let store = Arc::new(Mutex::new(SecretStore::new()));
    let shutdown = Arc::new(tokio::sync::Notify::new());

    // Background task: purge expired secrets and dead panes every 10s
    let bg_store = Arc::clone(&store);
    let bg_shutdown = Arc::clone(&shutdown);
    tokio::spawn(async move {
        let mut idle_since: Option<tokio::time::Instant> = None;
        loop {
            tokio::select! {
                _ = tokio::time::sleep(tokio::time::Duration::from_secs(10)) => {}
                _ = bg_shutdown.notified() => break,
            }

            let mut s = bg_store.lock().await;
            let expired = s.purge_expired();
            for name in &expired {
                eprintln!("purged expired secret: {name}");
            }

            let live = get_live_pane_codewords();
            let dead = s.purge_dead_panes(&live);
            for name in &dead {
                eprintln!("purged secret (dead panes): {name}");
            }

            // Auto-shutdown when empty and idle for 60s
            if s.is_empty() {
                match idle_since {
                    None => idle_since = Some(tokio::time::Instant::now()),
                    Some(since) if since.elapsed() >= tokio::time::Duration::from_secs(60) => {
                        eprintln!("idle timeout — shutting down");
                        bg_shutdown.notify_waiters();
                        break;
                    }
                    _ => {}
                }
            } else {
                idle_since = None;
            }
        }
    });

    // Accept connections
    let accept_shutdown = Arc::clone(&shutdown);
    loop {
        tokio::select! {
            result = listener.accept() => {
                match result {
                    Ok((stream, _)) => {
                        let store = Arc::clone(&store);
                        let shutdown = Arc::clone(&shutdown);
                        tokio::spawn(async move {
                            let (reader, mut writer) = stream.into_split();
                            let mut lines = BufReader::new(reader).lines();
                            while let Ok(Some(line)) = lines.next_line().await {
                                let req: Request = match serde_json::from_str(&line) {
                                    Ok(r) => r,
                                    Err(e) => {
                                        let resp = Response::error(format!("invalid request: {e}"));
                                        let json = serde_json::to_string(&resp).unwrap();
                                        let _ = writer.write_all(format!("{json}\n").as_bytes()).await;
                                        continue;
                                    }
                                };

                                let is_shutdown = matches!(req, Request::Shutdown);
                                let resp = handle_request(req, &store).await;
                                let json = serde_json::to_string(&resp).unwrap();
                                let _ = writer.write_all(format!("{json}\n").as_bytes()).await;

                                if is_shutdown {
                                    shutdown.notify_waiters();
                                    return;
                                }
                            }
                        });
                    }
                    Err(e) => {
                        eprintln!("accept error: {e}");
                    }
                }
            }
            _ = accept_shutdown.notified() => {
                eprintln!("shutting down");
                break;
            }
        }
    }

    // Cleanup
    let _ = std::fs::remove_file(&sock_path);
}
```

**Step 2: Verify it compiles**

Run: `cd src/cli && cargo build -p tcb-vault`
Expected: successful compilation

**Step 3: Commit**

```bash
git add src/cli/crates/tcb-vault/src/main.rs
git commit -m "feat: implement tcb-vault daemon with socket listener and request handling"
```

---

## Task 5: Implement the vault client in tcb-core

**Files:**
- Create: `src/cli/crates/tcb-core/src/vault.rs`
- Modify: `src/cli/crates/tcb-core/src/lib.rs`
- Modify: `src/cli/crates/tcb-core/src/error.rs`
- Modify: `src/cli/crates/tcb-core/Cargo.toml`

**Step 1: Add dependencies to tcb-core Cargo.toml**

No new dependencies needed — the vault client uses `std::os::unix::net::UnixStream` (synchronous, no tokio needed in the client).

**Step 2: Add VaultError variant**

In `src/cli/crates/tcb-core/src/error.rs`, add a new variant:

```rust
    #[error("vault error: {0}")]
    VaultError(String),
```

Add it after the `HandleNotFound` variant.

**Step 3: Write the vault client module**

Create `src/cli/crates/tcb-core/src/vault.rs`:

```rust
use crate::error::{Result, TcbError};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

/// Socket path: /tmp/tcb-vault-<uid>.sock
fn socket_path() -> String {
    // Use nix-independent uid detection
    let uid = unsafe { libc::getuid() };
    format!("/tmp/tcb-vault-{uid}.sock")
}

/// Check if the vault daemon is running (socket exists and responds to ping).
pub fn is_running() -> bool {
    if let Ok(mut client) = VaultClient::connect() {
        client.ping().is_ok()
    } else {
        false
    }
}

/// Start the vault daemon in the background if not already running.
/// Returns Ok(()) if the daemon is now running.
pub fn ensure_running() -> Result<()> {
    if is_running() {
        return Ok(());
    }

    // Find tcb-vault binary — same directory as tcb
    let vault_bin = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("tcb-vault")))
        .unwrap_or_else(|| std::path::PathBuf::from("tcb-vault"));

    std::process::Command::new(&vault_bin)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| TcbError::VaultError(format!(
            "failed to start tcb-vault at {}: {e}", vault_bin.display()
        )))?;

    // Wait for daemon to be ready (up to 3s)
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if is_running() {
            return Ok(());
        }
    }

    Err(TcbError::VaultError("vault daemon failed to start".into()))
}

/// Synchronous client for talking to tcb-vault over Unix socket.
pub struct VaultClient {
    stream: BufReader<UnixStream>,
}

// Re-export protocol types for the CLI to use
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum Request {
    #[serde(rename = "store")]
    Store {
        name: String,
        value: String,
        panes: Vec<String>,
        ttl_secs: Option<u64>,
    },
    #[serde(rename = "capture")]
    Capture {
        name: String,
        pane_id: String,
        pane_codeword: Option<String>,
        prompt: String,
        ttl_secs: Option<u64>,
    },
    #[serde(rename = "send")]
    Send { name: String, pane_id: String },
    #[serde(rename = "list")]
    List,
    #[serde(rename = "purge")]
    Purge { name: String },
    #[serde(rename = "purge_all")]
    PurgeAll,
    #[serde(rename = "redact")]
    Redact { text: String },
    #[serde(rename = "ping")]
    Ping,
    #[serde(rename = "shutdown")]
    Shutdown,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status")]
pub enum Response {
    #[serde(rename = "ok")]
    Ok {
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<ResponseData>,
    },
    #[serde(rename = "error")]
    Error { message: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ResponseData {
    SecretList { secrets: Vec<SecretInfo> },
    Redacted { text: String, count: u32 },
    Captured { name: String },
    SecretNames { names: Vec<String> },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SecretInfo {
    pub name: String,
    pub panes: Vec<String>,
    pub ttl_secs: Option<u64>,
    pub age_secs: u64,
}

impl VaultClient {
    /// Connect to the vault daemon.
    pub fn connect() -> Result<Self> {
        let path = socket_path();
        let stream = UnixStream::connect(&path)
            .map_err(|e| TcbError::VaultError(format!("cannot connect to vault at {path}: {e}")))?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(130)))
            .ok();
        Ok(VaultClient {
            stream: BufReader::new(stream),
        })
    }

    /// Send a request and read the response.
    fn call(&mut self, req: &Request) -> Result<Response> {
        let mut json = serde_json::to_string(req)
            .map_err(|e| TcbError::VaultError(format!("serialize: {e}")))?;
        json.push('\n');

        self.stream
            .get_mut()
            .write_all(json.as_bytes())
            .map_err(|e| TcbError::VaultError(format!("write: {e}")))?;

        let mut line = String::new();
        self.stream
            .read_line(&mut line)
            .map_err(|e| TcbError::VaultError(format!("read: {e}")))?;

        serde_json::from_str(&line)
            .map_err(|e| TcbError::VaultError(format!("deserialize response: {e}")))
    }

    pub fn ping(&mut self) -> Result<()> {
        match self.call(&Request::Ping)? {
            Response::Ok { .. } => Ok(()),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    pub fn store(&mut self, name: &str, value: &str, panes: &[String], ttl_secs: Option<u64>) -> Result<()> {
        match self.call(&Request::Store {
            name: name.to_string(),
            value: value.to_string(),
            panes: panes.to_vec(),
            ttl_secs,
        })? {
            Response::Ok { .. } => Ok(()),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    pub fn capture(&mut self, name: &str, pane_id: &str, pane_codeword: Option<&str>, prompt: &str, ttl_secs: Option<u64>) -> Result<()> {
        match self.call(&Request::Capture {
            name: name.to_string(),
            pane_id: pane_id.to_string(),
            pane_codeword: pane_codeword.map(|s| s.to_string()),
            prompt: prompt.to_string(),
            ttl_secs,
        })? {
            Response::Ok { .. } => Ok(()),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    pub fn send_secret(&mut self, name: &str, pane_id: &str) -> Result<()> {
        match self.call(&Request::Send {
            name: name.to_string(),
            pane_id: pane_id.to_string(),
        })? {
            Response::Ok { .. } => Ok(()),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    pub fn list(&mut self) -> Result<Vec<SecretInfo>> {
        match self.call(&Request::List)? {
            Response::Ok { data: Some(ResponseData::SecretList { secrets }) } => Ok(secrets),
            Response::Ok { .. } => Ok(vec![]),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    pub fn purge(&mut self, name: &str) -> Result<()> {
        match self.call(&Request::Purge { name: name.to_string() })? {
            Response::Ok { .. } => Ok(()),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    pub fn purge_all(&mut self) -> Result<()> {
        match self.call(&Request::PurgeAll)? {
            Response::Ok { .. } => Ok(()),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    /// Redact secret values from text. Returns (redacted_text, count).
    pub fn redact(&mut self, text: &str) -> Result<(String, u32)> {
        match self.call(&Request::Redact { text: text.to_string() })? {
            Response::Ok { data: Some(ResponseData::Redacted { text, count }) } => Ok((text, count)),
            Response::Ok { .. } => Ok((text.to_string(), 0)),
            Response::Error { message } => Err(TcbError::VaultError(message)),
        }
    }

    /// Get secret names available for a status check.
    pub fn secret_names(&mut self) -> Result<Vec<String>> {
        let secrets = self.list()?;
        Ok(secrets.into_iter().map(|s| s.name).collect())
    }
}

// Need libc for getuid — add as a minimal dependency-free approach
extern crate libc;
```

Wait — `libc` is not in the dependencies. Let me adjust the approach: use `std::process::Command` to get the uid, or use the `nix` crate. Actually, the simplest approach is to just read `/proc/self/status` on Linux or use `id -u` via Command. But even simpler: on Unix, `std::os::unix` exists but doesn't expose uid directly. Let me use a `libc` dependency or `nix`.

Actually, looking more carefully, the cleanest approach is to add `nix` to tcb-core as well, just for `getuid`. Or better: just use `libc` which is already an implicit dependency of `std` on Unix.

Let me revise — use the `users` module approach. Actually the simplest is to just shell out to `id -u` or use the same path computation. Let me just add `nix` with minimal features to tcb-core.

**Revised Step 1: Add nix to tcb-core Cargo.toml**

In `src/cli/crates/tcb-core/Cargo.toml`, add:

```toml
nix = { version = "0.29", features = ["user"] }
```

And in vault.rs, replace the `extern crate libc` and `unsafe` uid code with:

```rust
fn socket_path() -> String {
    let uid = nix::unistd::getuid().as_raw();
    format!("/tmp/tcb-vault-{uid}.sock")
}
```

(Remove the `extern crate libc;` line at the bottom.)

**Step 4: Add pub mod vault to lib.rs**

In `src/cli/crates/tcb-core/src/lib.rs`, add:

```rust
pub mod vault;
```

**Step 5: Verify it compiles**

Run: `cd src/cli && cargo build`
Expected: successful compilation

**Step 6: Commit**

```bash
git add src/cli/crates/tcb-core/Cargo.toml src/cli/crates/tcb-core/src/lib.rs \
        src/cli/crates/tcb-core/src/vault.rs src/cli/crates/tcb-core/src/error.rs
git commit -m "feat: add vault client to tcb-core with VaultClient and protocol types"
```

---

## Task 6: Add `tcb vault` CLI subcommands

**Files:**
- Create: `src/cli/crates/tcb/src/commands/vault.rs`
- Modify: `src/cli/crates/tcb/src/commands/mod.rs`
- Modify: `src/cli/crates/tcb/src/main.rs`

**Step 1: Create the vault command module**

Create `src/cli/crates/tcb/src/commands/vault.rs`:

```rust
use std::io::Read;
use tcb_core::output::{print_error, print_json};
use tcb_core::pane;
use tcb_core::vault;

/// Parse a TTL string like "1h", "30m", "3600", "1h30m" into seconds.
fn parse_ttl(s: &str) -> Result<u64, String> {
    let s = s.trim();
    if let Ok(secs) = s.parse::<u64>() {
        return Ok(secs);
    }

    let mut total: u64 = 0;
    let mut num_buf = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num_buf.push(c);
        } else {
            let n: u64 = num_buf.parse().map_err(|_| format!("invalid TTL: {s}"))?;
            num_buf.clear();
            match c {
                'h' => total += n * 3600,
                'm' => total += n * 60,
                's' => total += n,
                _ => return Err(format!("invalid TTL unit '{c}' in {s}")),
            }
        }
    }
    if !num_buf.is_empty() {
        // Trailing number with no unit = seconds
        let n: u64 = num_buf.parse().map_err(|_| format!("invalid TTL: {s}"))?;
        total += n;
    }
    if total == 0 {
        return Err(format!("invalid TTL: {s}"));
    }
    Ok(total)
}

pub fn run_store(name: &str, panes: &[String], ttl: Option<&str>, plain: bool) {
    let ttl_secs = ttl.map(|t| match parse_ttl(t) {
        Ok(s) => s,
        Err(e) => print_error(&e),
    });

    // Read secret value from stdin
    let mut value = String::new();
    std::io::stdin().read_to_string(&mut value).unwrap_or_else(|e| {
        print_error(&format!("failed to read stdin: {e}"));
    });
    let value = value.trim_end_matches('\n').to_string();

    if value.is_empty() {
        print_error("no secret value provided on stdin");
    }

    // Resolve pane codewords to verify they exist
    for p in panes {
        if let Err(e) = pane::resolve_codeword(p) {
            print_error(&format!("pane '{p}': {e}"));
        }
    }

    vault::ensure_running().unwrap_or_else(|e| print_error(&e.to_string()));

    let mut client = vault::VaultClient::connect()
        .unwrap_or_else(|e| print_error(&e.to_string()));

    client.store(name, &value, panes, ttl_secs)
        .unwrap_or_else(|e| print_error(&e.to_string()));

    if plain {
        println!("stored: {name}");
    } else {
        print_json(&serde_json::json!({
            "status": "stored",
            "name": name,
            "panes": panes,
            "ttl_secs": ttl_secs,
        }));
    }
}

pub fn run_capture(name: &str, pane_target: &str, prompt: &str, ttl: Option<&str>, force: bool, plain: bool) {
    let ttl_secs = ttl.map(|t| match parse_ttl(t) {
        Ok(s) => s,
        Err(e) => print_error(&e),
    });

    let (pane_id, info) = match pane::resolve_target(pane_target, force) {
        Ok(r) => r,
        Err(e) => print_error(&e.to_string()),
    };

    vault::ensure_running().unwrap_or_else(|e| print_error(&e.to_string()));

    let mut client = vault::VaultClient::connect()
        .unwrap_or_else(|e| print_error(&e.to_string()));

    client.capture(name, &pane_id, info.name.as_deref(), prompt, ttl_secs)
        .unwrap_or_else(|e| print_error(&e.to_string()));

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

    let mut client = vault::VaultClient::connect()
        .unwrap_or_else(|e| print_error(&format!("vault not running: {e}")));

    client.send_secret(name, &pane_id)
        .unwrap_or_else(|e| print_error(&e.to_string()));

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
    let mut client = match vault::VaultClient::connect() {
        Ok(c) => c,
        Err(_) => {
            // Vault not running = no secrets
            if plain {
                println!("(vault not running)");
            } else {
                print_json(&serde_json::json!({
                    "secrets": [],
                    "vault_running": false,
                }));
            }
            return;
        }
    };

    let secrets = client.list()
        .unwrap_or_else(|e| print_error(&e.to_string()));

    if plain {
        if secrets.is_empty() {
            println!("(no secrets stored)");
        } else {
            for s in &secrets {
                let ttl_str = s.ttl_secs.map(|t| format!(" ttl={t}s")).unwrap_or_default();
                let panes_str = s.panes.join(",");
                println!("{}: panes=[{}] age={}s{}", s.name, panes_str, s.age_secs, ttl_str);
            }
        }
    } else {
        print_json(&serde_json::json!({
            "secrets": secrets,
            "vault_running": true,
        }));
    }
}

pub fn run_purge(name: Option<&str>, all: bool, plain: bool) {
    let mut client = vault::VaultClient::connect()
        .unwrap_or_else(|e| print_error(&format!("vault not running: {e}")));

    if all {
        client.purge_all()
            .unwrap_or_else(|e| print_error(&e.to_string()));
        if plain {
            println!("purged all secrets");
        } else {
            print_json(&serde_json::json!({ "status": "purged_all" }));
        }
    } else if let Some(name) = name {
        client.purge(name)
            .unwrap_or_else(|e| print_error(&e.to_string()));
        if plain {
            println!("purged: {name}");
        } else {
            print_json(&serde_json::json!({ "status": "purged", "name": name }));
        }
    } else {
        print_error("specify a secret name or --all");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ttl_seconds() {
        assert_eq!(parse_ttl("3600").unwrap(), 3600);
    }

    #[test]
    fn test_parse_ttl_hours() {
        assert_eq!(parse_ttl("1h").unwrap(), 3600);
    }

    #[test]
    fn test_parse_ttl_minutes() {
        assert_eq!(parse_ttl("30m").unwrap(), 1800);
    }

    #[test]
    fn test_parse_ttl_combined() {
        assert_eq!(parse_ttl("1h30m").unwrap(), 5400);
    }

    #[test]
    fn test_parse_ttl_with_seconds_unit() {
        assert_eq!(parse_ttl("90s").unwrap(), 90);
    }

    #[test]
    fn test_parse_ttl_invalid() {
        assert!(parse_ttl("abc").is_err());
    }
}
```

**Step 2: Add vault to commands/mod.rs**

In `src/cli/crates/tcb/src/commands/mod.rs`, add:

```rust
pub mod vault;
```

**Step 3: Add Vault subcommand group to main.rs**

In `src/cli/crates/tcb/src/main.rs`, add the `Vault` variant to the `Commands` enum:

```rust
    /// Manage secrets via the vault daemon
    Vault {
        #[command(subcommand)]
        action: VaultAction,
    },
```

Add the `VaultAction` enum after the `Commands` enum:

```rust
#[derive(clap::Subcommand)]
enum VaultAction {
    /// Store a secret from stdin
    Store {
        /// Secret name
        name: String,
        /// Associated pane codewords
        #[arg(long, required = true, num_args = 1..)]
        pane: Vec<String>,
        /// Time-to-live (e.g. "1h", "30m", "3600")
        #[arg(long)]
        ttl: Option<String>,
    },
    /// Capture a credential from the user via a pane prompt
    Capture {
        /// Secret name
        name: String,
        /// Pane to prompt in
        #[arg(long)]
        pane: String,
        /// Prompt text to show the user
        #[arg(long, default_value = "Enter secret:")]
        prompt: String,
        /// Time-to-live
        #[arg(long)]
        ttl: Option<String>,
    },
    /// Send a stored secret to a pane
    Send {
        /// Secret name
        name: String,
        /// Target pane codeword
        pane: String,
    },
    /// List stored secrets (names and metadata only)
    List,
    /// Delete a secret or all secrets
    Purge {
        /// Secret name to purge (omit for --all)
        name: Option<String>,
        /// Purge all secrets
        #[arg(long)]
        all: bool,
    },
}
```

Add the match arm in `main()`:

```rust
        Commands::Vault { action } => match action {
            VaultAction::Store { name, pane, ttl } => {
                commands::vault::run_store(&name, &pane, ttl.as_deref(), cli.plain)
            }
            VaultAction::Capture { name, pane, prompt, ttl } => {
                commands::vault::run_capture(&name, &pane, &prompt, ttl.as_deref(), cli.force, cli.plain)
            }
            VaultAction::Send { name, pane } => {
                commands::vault::run_send(&name, &pane, cli.force, cli.plain)
            }
            VaultAction::List => commands::vault::run_list(cli.plain),
            VaultAction::Purge { name, all } => {
                commands::vault::run_purge(name.as_deref(), all, cli.plain)
            }
        },
```

**Step 4: Verify it compiles**

Run: `cd src/cli && cargo build`
Expected: successful compilation

**Step 5: Run unit tests**

Run: `cd src/cli && cargo test -p tcb`
Expected: TTL parsing tests pass

**Step 6: Commit**

```bash
git add src/cli/crates/tcb/src/commands/vault.rs src/cli/crates/tcb/src/commands/mod.rs \
        src/cli/crates/tcb/src/main.rs
git commit -m "feat: add tcb vault store/capture/send/list/purge CLI commands"
```

---

## Task 7: Wire redaction into capture output

**Files:**
- Modify: `src/cli/crates/tcb-core/src/capture.rs`

When the vault is running and has secrets, output from `run_command`, `poll_handle`, and `await_handle` should be redacted before being returned.

**Step 1: Add redaction helper function**

Add this function to `src/cli/crates/tcb-core/src/capture.rs`:

```rust
/// Apply deterministic redaction via the vault daemon.
/// If the vault is not running, returns the text unmodified with count=0.
fn redact_output(text: &str) -> (String, u32) {
    match crate::vault::VaultClient::connect() {
        Ok(mut client) => {
            client.redact(text).unwrap_or_else(|_| (text.to_string(), 0))
        }
        Err(_) => (text.to_string(), 0),
    }
}
```

**Step 2: Apply redaction in complete_shell_integration_handle**

In the `complete_shell_integration_handle` function, after reading the output file and before setting `handle.output`, add redaction:

Change:
```rust
    handle.output = Some(output);
```

To:
```rust
    let (redacted, _count) = redact_output(&output);
    handle.output = Some(redacted);
```

**Step 3: Apply redaction in poll_pipe_pane_handle**

In `poll_pipe_pane_handle`, after `extract_between_markers`, change:

```rust
    handle.output = Some(output);
```

To:
```rust
    let (redacted, _count) = redact_output(&output);
    handle.output = Some(redacted);
```

**Step 4: Apply redaction in await_pipe_pane_handle**

Same change in `await_pipe_pane_handle` — after `extract_between_markers`:

```rust
    let (redacted, _count) = redact_output(&output);
    handle.output = Some(redacted);
```

**Step 5: Apply redaction in collect_partial_output**

In the `collect_partial_output` function, for both the shell-integration and pipe-pane branches, wrap the output assignment:

For shell-integration:
```rust
    handle.output = std::fs::read_to_string(&handle.output_file)
        .ok()
        .map(|o| redact_output(&o).0);
```

For pipe-pane (after extract_between_markers):
```rust
    let (redacted, _) = redact_output(&output);
    handle.output = Some(redacted);
```

**Step 6: Update RunResponse to track redaction count**

In `src/cli/crates/tcb/src/commands/run.rs`, the `redacted: 0` field is already there. To populate it, we need to track the count. The simplest approach: after `run_command` returns, redact the output again at the CLI level to get the count (the output is already redacted by the library, but we need the count for the response).

Actually, a better approach: make `run_command` return the redaction count. Add a `redacted` field to `RunResult`:

In `src/cli/crates/tcb-core/src/capture.rs`, change `RunResult`:

```rust
pub struct RunResult {
    pub output: String,
    pub exit_code: Option<i32>,
    pub mode: CaptureMode,
    pub redacted: u32,
}
```

And in `run_command`, after `await_handle` completes, extract the redaction count by redacting the output there:

```rust
pub fn run_command(pane_id: &str, pane_name: Option<&str>, cmd: &str, timeout: Duration) -> Result<RunResult> {
    let mut handle = start_command(pane_id, pane_name, cmd)?;
    if let Err(e) = await_handle(&mut handle, timeout) {
        handle.delete();
        return Err(e);
    }

    let raw_output = handle.output.clone().unwrap_or_default();
    let (output, redacted) = redact_output(&raw_output);

    let result = RunResult {
        output,
        exit_code: handle.exit_code,
        mode: if handle.mode == "shell-integration" {
            CaptureMode::ShellIntegration
        } else {
            CaptureMode::PipePane
        },
        redacted,
    };

    handle.delete();
    Ok(result)
}
```

Wait — the output from `await_handle` is already redacted (from step 2-5 above). That means we'd be double-redacting. Let me reconsider.

Better approach: **Don't** redact inside the handle completion functions. Instead, redact only at the CLI output boundary. This is simpler and avoids double-redaction. Remove the changes from steps 2-5, and instead:

**Revised approach — redact at the CLI boundary only:**

The handle stores raw output. Redaction happens when the CLI formats the response. This is cleaner because:
1. `poll` and `await` return redacted output to the CLI
2. No double-redaction risk
3. The `RunResult.redacted` count is accurate

**Step 2 (revised): Add redact_output as a public function**

In `src/cli/crates/tcb-core/src/capture.rs`, add as a public function:

```rust
/// Apply deterministic redaction via the vault daemon.
/// If the vault is not running, returns the text unmodified with count=0.
pub fn redact_output(text: &str) -> (String, u32) {
    match crate::vault::VaultClient::connect() {
        Ok(mut client) => {
            client.redact(text).unwrap_or_else(|_| (text.to_string(), 0))
        }
        Err(_) => (text.to_string(), 0),
    }
}
```

**Step 3 (revised): Use redaction in the run command handler**

In `src/cli/crates/tcb/src/commands/run.rs`, after getting the result:

```rust
    let (output, redacted_count) = tcb_core::capture::redact_output(&result.output);
```

And use `output` and `redacted_count` in the RunResponse.

**Step 4 (revised): Use redaction in the poll command handler**

In `src/cli/crates/tcb/src/commands/poll.rs`, after getting poll result, if output is present, redact it.

**Step 5 (revised): Use redaction in the await command handler**

Same for `src/cli/crates/tcb/src/commands/await_cmd.rs`.

**Step 6: Verify it compiles**

Run: `cd src/cli && cargo build`
Expected: successful compilation

**Step 7: Run unit tests**

Run: `cd src/cli && cargo test`
Expected: all existing tests still pass

**Step 8: Commit**

```bash
git add src/cli/crates/tcb-core/src/capture.rs \
        src/cli/crates/tcb/src/commands/run.rs \
        src/cli/crates/tcb/src/commands/poll.rs \
        src/cli/crates/tcb/src/commands/await_cmd.rs
git commit -m "feat: wire vault redaction into command output (run, poll, await)"
```

---

## Task 8: Populate vault info in `tcb status`

**Files:**
- Modify: `src/cli/crates/tcb/src/commands/status.rs`

The `StatusResponse` already has `vault_running: bool` and `secrets_available: Vec<String>` fields. Populate them.

**Step 1: Update the status command**

In `src/cli/crates/tcb/src/commands/status.rs`, replace the hardcoded `vault_running: false` and `secrets_available: vec![]`:

```rust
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
```

**Step 2: Verify it compiles**

Run: `cd src/cli && cargo build`
Expected: successful compilation

**Step 3: Commit**

```bash
git add src/cli/crates/tcb/src/commands/status.rs
git commit -m "feat: populate vault_running and secrets_available in tcb status"
```

---

## Task 9: Integration tests for vault commands

**Files:**
- Create: `src/cli/crates/tcb/tests/integration/test_vault.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`

These tests require a real tmux session and a running vault daemon. The test helper starts the vault, runs commands, and cleans up.

**Step 1: Create test_vault.rs**

Create `src/cli/crates/tcb/tests/integration/test_vault.rs`:

```rust
use crate::helpers::*;
use std::process::Command;

/// Helper: find the tcb-vault binary next to tcb.
fn vault_bin() -> std::path::PathBuf {
    let tcb = tcb_bin();
    tcb.parent().unwrap().join("tcb-vault")
}

/// Helper: start the vault daemon and wait for it to be ready.
fn start_vault() -> std::process::Child {
    let child = Command::new(vault_bin())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("failed to start tcb-vault");

    // Wait for socket to appear
    let uid = nix::unistd::getuid().as_raw();
    let sock = format!("/tmp/tcb-vault-{uid}.sock");
    for _ in 0..30 {
        if std::path::Path::new(&sock).exists() {
            std::thread::sleep(std::time::Duration::from_millis(100));
            return child;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("vault daemon did not start in time");
}

/// Helper: stop the vault daemon.
fn stop_vault(mut child: std::process::Child) {
    child.kill().ok();
    child.wait().ok();
    let uid = nix::unistd::getuid().as_raw();
    let sock = format!("/tmp/tcb-vault-{uid}.sock");
    std::fs::remove_file(&sock).ok();
}

#[test]
fn test_vault_store_and_list() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();
    let vault = start_vault();

    Command::new(&tcb)
        .args(["mark", "test-vault-sl", "--pane", &pane1])
        .output()
        .unwrap();

    // Store a secret via stdin pipe
    let output = Command::new(&tcb)
        .args(["vault", "store", "test-pw", "--pane", "test-vault-sl"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(b"s3cret\n").unwrap();
            child.wait_with_output()
        })
        .expect("store failed");

    assert!(
        output.status.success(),
        "vault store failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "stored");
    assert_eq!(json["name"], "test-pw");

    // List secrets
    let list_output = Command::new(&tcb)
        .args(["vault", "list"])
        .output()
        .expect("vault list failed");

    assert!(list_output.status.success());
    let list_json: serde_json::Value = serde_json::from_slice(&list_output.stdout).unwrap();
    assert_eq!(list_json["vault_running"], true);
    let secrets = list_json["secrets"].as_array().unwrap();
    assert!(secrets.iter().any(|s| s["name"] == "test-pw"));

    // Purge
    let purge_output = Command::new(&tcb)
        .args(["vault", "purge", "test-pw"])
        .output()
        .expect("vault purge failed");
    assert!(purge_output.status.success());

    stop_vault(vault);
    teardown_test_session(&session);
}

#[test]
fn test_vault_store_and_redact() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();
    let vault = start_vault();

    Command::new(&tcb)
        .args(["mark", "test-vault-rd", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Store secret
    let store = Command::new(&tcb)
        .args(["vault", "store", "my-secret", "--pane", "test-vault-rd"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(b"s3cret_value\n").unwrap();
            child.wait_with_output()
        })
        .unwrap();
    assert!(store.status.success());

    // Run a command that echoes the secret
    let run_output = Command::new(&tcb)
        .args(["run", "test-vault-rd", "echo s3cret_value"])
        .output()
        .expect("tcb run failed");

    assert!(
        run_output.status.success(),
        "tcb run failed: {}",
        String::from_utf8_lossy(&run_output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&run_output.stdout).unwrap();
    let output_text = json["output"].as_str().unwrap();
    assert!(
        output_text.contains("[REDACTED:my-secret]"),
        "expected redaction, got: {output_text}"
    );
    assert!(
        !output_text.contains("s3cret_value"),
        "secret value should be redacted, got: {output_text}"
    );

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["vault", "purge", "--all"])
        .output();
    stop_vault(vault);
    teardown_test_session(&session);
}

#[test]
fn test_vault_send() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();
    let vault = start_vault();

    Command::new(&tcb)
        .args(["mark", "test-vault-send", "--pane", &pane1])
        .output()
        .unwrap();

    // Store secret
    let store = Command::new(&tcb)
        .args(["vault", "store", "send-pw", "--pane", "test-vault-send"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(b"my_password\n").unwrap();
            child.wait_with_output()
        })
        .unwrap();
    assert!(store.status.success());

    // Send secret to pane
    let send_output = Command::new(&tcb)
        .args(["vault", "send", "send-pw", "test-vault-send"])
        .output()
        .expect("vault send failed");

    assert!(
        send_output.status.success(),
        "vault send failed: {}",
        String::from_utf8_lossy(&send_output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&send_output.stdout).unwrap();
    assert_eq!(json["status"], "sent");

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["vault", "purge", "--all"])
        .output();
    stop_vault(vault);
    teardown_test_session(&session);
}

#[test]
fn test_vault_list_when_not_running() {
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["vault", "list"])
        .output()
        .expect("vault list failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["vault_running"], false);
    assert_eq!(json["secrets"].as_array().unwrap().len(), 0);
}

#[test]
fn test_vault_purge_all() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();
    let vault = start_vault();

    Command::new(&tcb)
        .args(["mark", "test-vault-pa", "--pane", &pane1])
        .output()
        .unwrap();

    // Store two secrets
    for name in &["secret-a", "secret-b"] {
        let _ = Command::new(&tcb)
            .args(["vault", "store", name, "--pane", "test-vault-pa"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child.stdin.take().unwrap().write_all(b"val\n").unwrap();
                child.wait_with_output()
            })
            .unwrap();
    }

    // Purge all
    let output = Command::new(&tcb)
        .args(["vault", "purge", "--all"])
        .output()
        .expect("purge all failed");
    assert!(output.status.success());

    // List should be empty
    let list = Command::new(&tcb)
        .args(["vault", "list"])
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
    assert_eq!(json["secrets"].as_array().unwrap().len(), 0);

    stop_vault(vault);
    teardown_test_session(&session);
}

#[test]
fn test_vault_status_shows_secrets() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();
    let vault = start_vault();

    Command::new(&tcb)
        .args(["mark", "test-vault-st", "--pane", &pane1])
        .output()
        .unwrap();

    // Store a secret
    let _ = Command::new(&tcb)
        .args(["vault", "store", "status-pw", "--pane", "test-vault-st"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(b"val\n").unwrap();
            child.wait_with_output()
        })
        .unwrap();

    // Check status
    let output = Command::new(&tcb)
        .args(["status", "test-vault-st"])
        .output()
        .expect("status failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["vault_running"], true);
    let secrets = json["secrets_available"].as_array().unwrap();
    assert!(secrets.iter().any(|s| s.as_str() == Some("status-pw")));

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["vault", "purge", "--all"])
        .output();
    stop_vault(vault);
    teardown_test_session(&session);
}
```

Note: This test file uses `nix` for `getuid`. Add `nix` as a dev-dependency of the tcb crate:

In `src/cli/crates/tcb/Cargo.toml`, add to `[dev-dependencies]`:

```toml
nix = { version = "0.29", features = ["user"] }
```

**Step 2: Add test_vault to main.rs**

In `src/cli/crates/tcb/tests/integration/main.rs`, add:

```rust
mod test_vault;
```

**Step 3: Run tests**

Run: `cd src/cli && cargo test -p tcb --test integration -- test_vault`
Expected: all vault integration tests pass

**Step 4: Commit**

```bash
git add src/cli/crates/tcb/tests/integration/test_vault.rs \
        src/cli/crates/tcb/tests/integration/main.rs \
        src/cli/crates/tcb/Cargo.toml
git commit -m "test: add integration tests for vault store, send, list, purge, redaction, status"
```

---

## Task 10: Update SKILL.md with vault commands

**Files:**
- Modify: `SKILL.md`

**Step 1: Add vault commands to the quick reference table**

Add these rows to the command table in SKILL.md, after the `tcb shell-init` row:

```markdown
| `tcb vault store <name> --pane <panes> [--ttl T]` | Store secret from stdin |
| `tcb vault capture <name> --pane <pane> [--prompt "text"] [--ttl T]` | Prompt user for credential |
| `tcb vault send <name> <pane>` | Pipe stored secret to pane |
| `tcb vault list` | Show secret names and metadata (never values) |
| `tcb vault purge <name>` | Delete a secret |
| `tcb vault purge --all` | Delete all secrets |
```

**Step 2: Add vault workflow section**

Add a new section after the "5. Signal if needed" section:

```markdown
### 6. Managing secrets

Store a secret for use in panes:
```bash
echo "password123" | tcb vault store db-pw --pane infra --ttl 1h
```

Prompt the user to enter a credential (echo disabled):
```bash
tcb vault capture become-pw --pane infra --prompt "Enter sudo password:"
```

Send a stored secret to a pane (e.g. at a password prompt):
```bash
tcb vault send become-pw infra
```

Check what secrets are available:
```bash
tcb vault list
```

Secrets are automatically redacted from command output:
```bash
tcb run infra "echo password123"
# Output shows: [REDACTED:db-pw]
```

Clean up when done:
```bash
tcb vault purge db-pw
tcb vault purge --all
```
```

**Step 3: Add vault rules to Mandatory Rules**

Add to the Mandatory Rules section:

```markdown
5. **Use `tcb vault send` for password prompts** — never type secrets as literal text via `tcb send`.
6. **Use `tcb vault capture` to request credentials** from the user. Never ask the user to type a password where it would be visible.
```

**Step 4: Commit**

```bash
git add SKILL.md
git commit -m "docs: update SKILL.md with vault commands and secret management workflow"
```

---

## Task 11: Final verification

**Step 1: Run the full test suite**

Run: `cd src/cli && cargo test`
Expected: all tests pass (unit + integration)

**Step 2: Build in release mode**

Run: `cd src/cli && cargo build --release`
Expected: successful release build

**Step 3: Verify CLI help**

Run: `cd src/cli && cargo run -- vault --help`
Expected: shows store, capture, send, list, purge subcommands

**Step 4: Commit (if any fixups needed)**

Only if issues were found in steps 1-3.

---

## Dependency Summary

**New crate:** `tcb-vault` (binary, tokio + nix)
**tcb-core changes:** adds `nix` (user feature), new `vault` module
**tcb changes:** adds `nix` to dev-deps, new `vault` command module

## Task Dependency Graph

```
Task 1 (scaffold)
  └── Task 2 (protocol types)
       └── Task 3 (secret store)
            └── Task 4 (daemon)
                 └── Task 5 (vault client in tcb-core)
                      ├── Task 6 (CLI commands)
                      ├── Task 7 (redaction wiring)
                      └── Task 8 (status integration)
                           └── Task 9 (integration tests)
                                └── Task 10 (SKILL.md)
                                     └── Task 11 (final verification)
```

Tasks 6, 7, and 8 are independent of each other and can be done in parallel after Task 5.
