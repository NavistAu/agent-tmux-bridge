use crate::docker::*;

/// Helper: build a shell command to store a secret via stdin pipe.
fn store_cmd(name: &str, pane: &str, value: &str) -> String {
    format!("echo '{value}' | /usr/local/bin/tb vault store {name} --pane {pane} > /dev/null")
}

#[test]
fn test_vault_operations() {
    let results = docker_test(&[
        // === list_when_not_running (before starting daemon) ===
        TestStep::Tcb(&["vault", "list", "--format", "json"]),
        // === Start vault daemon ===
        TestStep::StartVault,
        // === store_and_list ===
        TestStep::Tcb(&["mark", "vault-sl", "--pane", "$PANE1"]),
        TestStep::Shell(&store_cmd("my-secret", "vault-sl", "hunter2")),
        TestStep::Tcb(&["vault", "list", "--format", "json"]),
        TestStep::Tcb(&["vault", "purge", "my-secret", "--format", "json"]),
        // === store_and_redact ===
        TestStep::Tcb(&["mark", "vault-rd", "--pane", "$PANE1"]),
        TestStep::Shell(&store_cmd("api-key", "vault-rd", "SUPERSECRET42")),
        TestStep::Tcb(&["run", "vault-rd", "echo SUPERSECRET42", "--format", "json"]),
        TestStep::Shell("/usr/local/bin/tb vault purge api-key > /dev/null 2>&1"),
        // === vault_send ===
        TestStep::Tcb(&["mark", "vault-snd", "--pane", "$PANE1"]),
        TestStep::Shell(&store_cmd("send-secret", "vault-snd", "mysecretvalue")),
        TestStep::Tcb(&[
            "vault",
            "send",
            "send-secret",
            "vault-snd",
            "--format",
            "json",
        ]),
        TestStep::Shell("/usr/local/bin/tb vault purge send-secret > /dev/null 2>&1"),
        // === vault_status_shows_secrets ===
        TestStep::Tcb(&["mark", "vault-st", "--pane", "$PANE1"]),
        TestStep::Shell(&store_cmd("status-secret", "vault-st", "secretval")),
        // secrets_available is level 1+ (spec §2 / criterion 3)
        TestStep::Tcb(&["status", "vault-st", "-v", "--format", "json"]),
        TestStep::Shell("/usr/local/bin/tb vault purge status-secret > /dev/null 2>&1"),
        // === purge_all ===
        TestStep::Tcb(&["mark", "vault-pa", "--pane", "$PANE1"]),
        TestStep::Shell(&store_cmd("secret-one", "vault-pa", "val1")),
        TestStep::Shell(&store_cmd("secret-two", "vault-pa", "val2")),
        TestStep::Tcb(&["vault", "list", "--format", "json"]),
        TestStep::Tcb(&["vault", "purge", "--all", "--format", "json"]),
        TestStep::Tcb(&["vault", "list", "--format", "json"]),
        // === Stop vault daemon ===
        TestStep::StopVault,
    ]);

    // list_when_not_running
    results[0].assert_success();
    let json = results[0].json();
    assert_eq!(json["vault_running"], false, "[list_when_not_running]");
    assert!(
        json["secrets"].as_array().unwrap().is_empty(),
        "[list_when_not_running] secrets should be empty"
    );

    // store_and_list: mark=results[1], store=Shell, list=results[2], purge=results[3]
    results[1].assert_success(); // mark
    results[2].assert_success(); // vault list
    let json = results[2].json();
    assert_eq!(
        json["vault_running"], true,
        "[store_and_list] vault should be running"
    );
    let secrets = json["secrets"].as_array().unwrap();
    assert!(
        secrets.iter().any(|s| s["name"] == "my-secret"),
        "[store_and_list] secret should appear in list"
    );
    results[3].assert_success(); // purge
    let json = results[3].json();
    assert_eq!(json["status"], "purged");

    // store_and_redact: mark=results[4], store=Shell, run=results[5], purge=Shell
    results[4].assert_success(); // mark
    results[5].assert_success(); // run
    let json = results[5].json();
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("[REDACTED:api-key]"),
        "[store_and_redact] diff should contain [REDACTED:api-key], got: {diff}"
    );
    assert!(
        !diff.contains("SUPERSECRET42"),
        "[store_and_redact] diff should NOT contain the secret value"
    );

    // vault_send: mark=results[6], store=Shell, send=results[7], purge=Shell
    results[6].assert_success(); // mark
    results[7].assert_success(); // vault send
    let json = results[7].json();
    assert_eq!(json["status"], "sent");

    // vault_status: mark=results[8], store=Shell, status=results[9], purge=Shell
    results[8].assert_success(); // mark
    results[9].assert_success(); // status -v
    let json = results[9].json();
    assert_eq!(json["vault_running"], true);
    let secrets = json["secrets_available"].as_array().unwrap();
    assert!(
        secrets.iter().any(|s| s == "status-secret"),
        "[vault_status] should show secret name"
    );

    // purge_all: mark=results[10], store=Shell, store=Shell, list=results[11], purge=results[12], list=results[13]
    results[10].assert_success(); // mark
    results[11].assert_success(); // list (should have 2)
    let json = results[11].json();
    assert_eq!(
        json["secrets"].as_array().unwrap().len(),
        2,
        "[purge_all] should have 2 secrets before purge"
    );
    results[12].assert_success(); // purge --all
    let json = results[12].json();
    assert_eq!(json["status"], "purged");
    results[13].assert_success(); // list (should be empty)
    let json = results[13].json();
    assert!(
        json["secrets"].as_array().unwrap().is_empty(),
        "[purge_all] should be empty after purge --all"
    );
}

#[test]
fn test_vault_list_default_is_csv() {
    let results = docker_test(&[
        TestStep::StartVault,
        TestStep::Tcb(&["mark", "vault-csv", "--pane", "$PANE1"]),
        TestStep::Shell(&store_cmd("csv-secret", "vault-csv", "val")),
        TestStep::Tcb(&["vault", "list"]),
        TestStep::StopVault,
    ]);

    results[0].assert_success();
    let stdout = &results[1].stdout;
    let mut lines = stdout.lines();
    assert_eq!(lines.next(), Some("name,ttl,pane"));
    assert!(
        lines.any(|l| l.starts_with("csv-secret,")),
        "csv-secret row should be present: {stdout}"
    );
}
