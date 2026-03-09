use crate::helpers::*;
use std::process::Command;

#[test]
fn test_mark_and_unmark() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Mark pane1 as "infra"
    let output = Command::new(&tcb)
        .args(["mark", "infra", "--pane", &pane1])
        .output()
        .expect("tcb mark failed");
    assert!(
        output.status.success(),
        "mark failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "marked");
    assert_eq!(json["name"], "infra");

    // Verify it shows up in list
    let output = Command::new(&tcb).args(["list"]).output().unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let panes = json["panes"].as_array().unwrap();
    assert!(
        panes.iter().any(|p| p["name"] == "infra"),
        "should find 'infra' in pane list"
    );

    // Unmark
    let output = Command::new(&tcb)
        .args(["unmark", "infra"])
        .output()
        .expect("tcb unmark failed");
    assert!(output.status.success());

    // Verify it's gone
    let output = Command::new(&tcb).args(["list"]).output().unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let panes = json["panes"].as_array().unwrap();
    assert!(
        !panes.iter().any(|p| p["name"] == "infra"),
        "should not find 'infra' after unmark"
    );

    teardown_test_session(&session);
}

#[test]
fn test_mark_duplicate_codeword_fails() {
    let (session, pane1, pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Mark pane1 as "web"
    Command::new(&tcb)
        .args(["mark", "web", "--pane", &pane1])
        .output()
        .expect("first mark failed");

    // Try to mark pane2 with same codeword
    let output = Command::new(&tcb)
        .args(["mark", "web", "--pane", &pane2])
        .output()
        .expect("second mark failed");

    assert!(!output.status.success(), "duplicate codeword should fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("already in use"),
        "should mention codeword conflict: {stderr}"
    );

    teardown_test_session(&session);
}
