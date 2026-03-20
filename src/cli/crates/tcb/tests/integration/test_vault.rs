use crate::helpers::*;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// Find the tcb-vault binary next to the tcb binary.
fn vault_bin() -> PathBuf {
    let tcb = tcb_bin();
    let dir = tcb.parent().unwrap();
    let vault = dir.join("tcb-vault");
    assert!(
        vault.exists(),
        "tcb-vault binary not found at {}",
        vault.display()
    );
    vault
}

/// Socket path used by tcb-vault.
fn vault_socket_path() -> PathBuf {
    let uid = nix::unistd::getuid();
    PathBuf::from(format!("/tmp/tcb-vault-{}.sock", uid))
}

/// Start the vault daemon, wait for socket to appear (up to 3s).
fn start_vault() -> Child {
    // Clean up any stale socket
    let sock = vault_socket_path();
    let _ = std::fs::remove_file(&sock);

    let child = Command::new(vault_bin())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("failed to start tcb-vault");

    // Wait for socket to appear
    for _ in 0..30 {
        if sock.exists() {
            return child;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!(
        "vault socket did not appear at {} within 3s",
        sock.display()
    );
}

/// Stop the vault daemon and clean up socket.
fn stop_vault(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(vault_socket_path());
}

/// Helper: store a secret via stdin pipe.
fn store_secret(tcb: &PathBuf, name: &str, pane: &str, value: &str) -> std::process::Output {
    Command::new(tcb)
        .args(["vault", "store", name, "--pane", pane])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(format!("{value}\n").as_bytes())
                .unwrap();
            child.wait_with_output()
        })
        .expect("store failed")
}

#[test]
fn test_vault_store_and_list() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Mark pane
    Command::new(&tcb)
        .args(["mark", "vault-sl", "--pane", &pane1])
        .output()
        .unwrap();

    let vault = start_vault();

    // Store a secret
    let output = store_secret(&tcb, "my-secret", "vault-sl", "hunter2");
    assert!(
        output.status.success(),
        "store failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "stored");

    // List secrets
    let output = Command::new(&tcb)
        .args(["vault", "list"])
        .output()
        .expect("list failed");
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["vault_running"], true);
    let secrets = json["secrets"].as_array().unwrap();
    assert!(
        secrets.iter().any(|s| s["name"] == "my-secret"),
        "secret should appear in list, got: {secrets:?}"
    );

    // Purge it
    let output = Command::new(&tcb)
        .args(["vault", "purge", "my-secret"])
        .output()
        .expect("purge failed");
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "purged");

    stop_vault(vault);
    teardown_test_session(&session);
}

#[test]
fn test_vault_store_and_redact() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Mark and source shell integration
    Command::new(&tcb)
        .args(["mark", "vault-rd", "--pane", &pane1])
        .output()
        .unwrap();
    source_shell_integration(&tcb, &pane1);

    let vault = start_vault();

    // Store a secret
    let output = store_secret(&tcb, "api-key", "vault-rd", "SUPERSECRET42");
    assert!(
        output.status.success(),
        "store failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Run a command that echoes the secret value
    let output = Command::new(&tcb)
        .args(["run", "vault-rd", "echo SUPERSECRET42"])
        .output()
        .expect("tcb run failed");

    assert!(
        output.status.success(),
        "tcb run failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let out = json["output"].as_str().unwrap();
    assert!(
        out.contains("[REDACTED:api-key]"),
        "output should contain [REDACTED:api-key], got: {out}"
    );
    assert!(
        !out.contains("SUPERSECRET42"),
        "output should NOT contain the secret value, got: {out}"
    );

    stop_vault(vault);
    teardown_test_session(&session);
}

#[test]
fn test_vault_send() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Mark pane
    Command::new(&tcb)
        .args(["mark", "vault-snd", "--pane", &pane1])
        .output()
        .unwrap();

    let vault = start_vault();

    // Store a secret
    let output = store_secret(&tcb, "send-secret", "vault-snd", "mysecretvalue");
    assert!(output.status.success());

    // Send the secret to the pane
    let output = Command::new(&tcb)
        .args(["vault", "send", "send-secret", "vault-snd"])
        .output()
        .expect("vault send failed");
    assert!(
        output.status.success(),
        "vault send failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "sent");

    stop_vault(vault);
    teardown_test_session(&session);
}

#[test]
fn test_vault_list_when_not_running() {
    let tcb = tcb_bin();

    // Make sure vault is NOT running by removing any stale socket
    let _ = std::fs::remove_file(vault_socket_path());

    let output = Command::new(&tcb)
        .args(["vault", "list"])
        .output()
        .expect("vault list failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["vault_running"], false);
    let secrets = json["secrets"].as_array().unwrap();
    assert!(secrets.is_empty(), "secrets should be empty when vault not running");
}

#[test]
fn test_vault_purge_all() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "vault-pa", "--pane", &pane1])
        .output()
        .unwrap();

    let vault = start_vault();

    // Store two secrets
    let output = store_secret(&tcb, "secret-one", "vault-pa", "val1");
    assert!(output.status.success());
    let output = store_secret(&tcb, "secret-two", "vault-pa", "val2");
    assert!(output.status.success());

    // Verify both are listed
    let output = Command::new(&tcb)
        .args(["vault", "list"])
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["secrets"].as_array().unwrap().len(), 2);

    // Purge all
    let output = Command::new(&tcb)
        .args(["vault", "purge", "--all"])
        .output()
        .expect("purge --all failed");
    assert!(
        output.status.success(),
        "purge --all failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "purged");

    // Verify list is empty
    let output = Command::new(&tcb)
        .args(["vault", "list"])
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let secrets = json["secrets"].as_array().unwrap();
    assert!(secrets.is_empty(), "secrets should be empty after purge --all");

    stop_vault(vault);
    teardown_test_session(&session);
}

#[test]
fn test_vault_status_shows_secrets() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "vault-st", "--pane", &pane1])
        .output()
        .unwrap();

    let vault = start_vault();

    // Store a secret
    let output = store_secret(&tcb, "status-secret", "vault-st", "secretval");
    assert!(output.status.success());

    // Check status
    let output = Command::new(&tcb)
        .args(["status", "vault-st"])
        .output()
        .expect("tcb status failed");
    assert!(
        output.status.success(),
        "tcb status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["vault_running"], true);
    let secrets = json["secrets_available"].as_array().unwrap();
    assert!(
        secrets.iter().any(|s| s == "status-secret"),
        "status should show secret name, got: {secrets:?}"
    );

    stop_vault(vault);
    teardown_test_session(&session);
}
