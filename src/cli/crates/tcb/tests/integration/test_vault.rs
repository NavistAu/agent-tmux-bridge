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

/// All vault tests are combined into a single test function to avoid parallel
/// execution conflicts. They all share the same socket path (`/tmp/tcb-vault-{uid}.sock`),
/// so running them concurrently causes interference (one test's start_vault removes
/// another's socket, one test's stop_vault kills another's daemon, etc.).
#[test]
fn test_vault_operations() {
    let tcb = tcb_bin();

    // === list_when_not_running (before starting daemon) ===
    {
        // Make sure vault is NOT running by removing any stale socket
        let _ = std::fs::remove_file(vault_socket_path());

        let output = Command::new(&tcb)
            .args(["vault", "list"])
            .output()
            .expect("[list_when_not_running] vault list failed");

        assert!(output.status.success(), "[list_when_not_running] list command failed");
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["vault_running"], false, "[list_when_not_running] vault should not be running");
        let secrets = json["secrets"].as_array().unwrap();
        assert!(secrets.is_empty(), "[list_when_not_running] secrets should be empty when vault not running");

        eprintln!("  [PASS] list_when_not_running");
    }

    let (session, pane1, _pane2) = setup_test_session();

    // Start ONE daemon for all remaining operations
    let vault = start_vault();

    // === store_and_list ===
    {
        Command::new(&tcb)
            .args(["mark", "vault-sl", "--pane", &pane1])
            .output()
            .unwrap();

        let output = store_secret(&tcb, "my-secret", "vault-sl", "hunter2");
        assert!(
            output.status.success(),
            "[store_and_list] store failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], "stored", "[store_and_list] store response should have status=stored");

        let output = Command::new(&tcb)
            .args(["vault", "list"])
            .output()
            .expect("[store_and_list] list failed");
        assert!(output.status.success(), "[store_and_list] list command failed");
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["vault_running"], true, "[store_and_list] vault should be running");
        let secrets = json["secrets"].as_array().unwrap();
        assert!(
            secrets.iter().any(|s| s["name"] == "my-secret"),
            "[store_and_list] secret should appear in list, got: {secrets:?}"
        );

        // Purge the secret we just stored
        let output = Command::new(&tcb)
            .args(["vault", "purge", "my-secret"])
            .output()
            .expect("[store_and_list] purge failed");
        assert!(output.status.success(), "[store_and_list] purge failed");
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], "purged", "[store_and_list] purge response should have status=purged");

        eprintln!("  [PASS] store_and_list");
    }

    // === store_and_redact ===
    {
        Command::new(&tcb)
            .args(["mark", "vault-rd", "--pane", &pane1])
            .output()
            .unwrap();

        let output = store_secret(&tcb, "api-key", "vault-rd", "SUPERSECRET42");
        assert!(
            output.status.success(),
            "[store_and_redact] store failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let output = Command::new(&tcb)
            .args(["run", "vault-rd", "echo SUPERSECRET42"])
            .output()
            .expect("[store_and_redact] tcb run failed");

        assert!(
            output.status.success(),
            "[store_and_redact] tcb run failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let diff = json["diff"].as_str().unwrap();
        assert!(
            diff.contains("[REDACTED:api-key]"),
            "[store_and_redact] diff should contain [REDACTED:api-key], got: {diff}"
        );
        assert!(
            !diff.contains("SUPERSECRET42"),
            "[store_and_redact] diff should NOT contain the secret value, got: {diff}"
        );

        // Clean up this secret
        let _ = Command::new(&tcb)
            .args(["vault", "purge", "api-key"])
            .output();

        eprintln!("  [PASS] store_and_redact");
    }

    // === vault_send ===
    {
        Command::new(&tcb)
            .args(["mark", "vault-snd", "--pane", &pane1])
            .output()
            .unwrap();

        let output = store_secret(&tcb, "send-secret", "vault-snd", "mysecretvalue");
        assert!(output.status.success(), "[vault_send] store failed");

        let output = Command::new(&tcb)
            .args(["vault", "send", "send-secret", "vault-snd"])
            .output()
            .expect("[vault_send] vault send failed");
        assert!(
            output.status.success(),
            "[vault_send] vault send failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], "sent", "[vault_send] send response should have status=sent");

        // Clean up
        let _ = Command::new(&tcb)
            .args(["vault", "purge", "send-secret"])
            .output();

        eprintln!("  [PASS] vault_send");
    }

    // === vault_status_shows_secrets ===
    {
        Command::new(&tcb)
            .args(["mark", "vault-st", "--pane", &pane1])
            .output()
            .unwrap();

        let output = store_secret(&tcb, "status-secret", "vault-st", "secretval");
        assert!(output.status.success(), "[vault_status] store failed");

        let output = Command::new(&tcb)
            .args(["status", "vault-st"])
            .output()
            .expect("[vault_status] tcb status failed");
        assert!(
            output.status.success(),
            "[vault_status] tcb status failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["vault_running"], true, "[vault_status] vault should be running");
        let secrets = json["secrets_available"].as_array().unwrap();
        assert!(
            secrets.iter().any(|s| s == "status-secret"),
            "[vault_status] status should show secret name, got: {secrets:?}"
        );

        // Clean up
        let _ = Command::new(&tcb)
            .args(["vault", "purge", "status-secret"])
            .output();

        eprintln!("  [PASS] vault_status_shows_secrets");
    }

    // === purge_all (run last since it clears everything) ===
    {
        Command::new(&tcb)
            .args(["mark", "vault-pa", "--pane", &pane1])
            .output()
            .unwrap();

        let output = store_secret(&tcb, "secret-one", "vault-pa", "val1");
        assert!(output.status.success(), "[purge_all] store secret-one failed");
        let output = store_secret(&tcb, "secret-two", "vault-pa", "val2");
        assert!(output.status.success(), "[purge_all] store secret-two failed");

        // Verify both are listed
        let output = Command::new(&tcb)
            .args(["vault", "list"])
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            json["secrets"].as_array().unwrap().len(),
            2,
            "[purge_all] should have 2 secrets before purge"
        );

        // Purge all
        let output = Command::new(&tcb)
            .args(["vault", "purge", "--all"])
            .output()
            .expect("[purge_all] purge --all failed");
        assert!(
            output.status.success(),
            "[purge_all] purge --all failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], "purged", "[purge_all] purge response should have status=purged");

        // Verify list is empty
        let output = Command::new(&tcb)
            .args(["vault", "list"])
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let secrets = json["secrets"].as_array().unwrap();
        assert!(secrets.is_empty(), "[purge_all] secrets should be empty after purge --all");

        eprintln!("  [PASS] purge_all");
    }

    // Stop daemon and clean up
    stop_vault(vault);
    teardown_test_session(&session);
}
