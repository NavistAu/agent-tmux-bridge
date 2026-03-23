use crate::helpers::*;
use std::process::Command;

#[test]
fn test_run_echo() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-run-echo", "--pane", &pane1])
        .output()
        .unwrap();

    // Run a command
    let output = Command::new(&tcb)
        .args(["run", "test-run-echo", "echo hello_world"])
        .output()
        .expect("tcb run failed");

    assert!(
        output.status.success(),
        "tcb run failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert!(
        json["diff"].as_str().is_some(),
        "response should have a diff field, got: {json}"
    );
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("hello_world"),
        "diff should contain hello_world, got: {diff}"
    );
    // Verify new fields exist, old fields do not
    assert!(json.get("before").is_some(), "should have before field");
    assert!(json.get("after").is_some(), "should have after field");
    assert!(json.get("elapsed").is_some(), "should have elapsed field");
    assert!(json.get("exit_code").is_none(), "should not have exit_code field");
    assert!(json.get("mode").is_none(), "should not have mode field");
    assert!(json.get("output").is_none(), "should not have output field");

    teardown_test_session(&session);
}

#[test]
fn test_run_multiline_output() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-run-ml", "--pane", &pane1])
        .output()
        .unwrap();

    let output = Command::new(&tcb)
        .args(["run", "test-run-ml", "printf 'line1\\nline2\\nline3\\n'"])
        .output()
        .expect("tcb run failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let diff = json["diff"].as_str().unwrap();
    assert!(diff.contains("line1"), "diff should contain line1, got: {diff}");
    assert!(diff.contains("line2"), "diff should contain line2, got: {diff}");
    assert!(diff.contains("line3"), "diff should contain line3, got: {diff}");

    teardown_test_session(&session);
}

#[test]
fn test_run_refuses_unregistered_pane() {
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["run", "nonexistent-pane", "echo hi"])
        .output()
        .expect("tcb run failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not registered") || stderr.contains("not found"),
        "should reject unregistered pane, got: {stderr}"
    );
}
