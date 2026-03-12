use crate::helpers::*;
use std::process::Command;

#[test]
fn test_run_shell_integration_echo() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-run-si", "--pane", &pane1])
        .output()
        .unwrap();

    // Source shell integration
    source_shell_integration(&tcb, &pane1);

    // Run a command
    let output = Command::new(&tcb)
        .args(["run", "test-run-si", "echo hello_world"])
        .output()
        .expect("tcb run failed");

    assert!(
        output.status.success(),
        "tcb run failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert_eq!(json["exit_code"], 0);
    assert!(
        json["output"].as_str().unwrap().contains("hello_world"),
        "output should contain hello_world, got: {}",
        json["output"]
    );
    assert_eq!(json["mode"], "shell-integration");

    teardown_test_session(&session);
}

#[test]
fn test_run_shell_integration_exit_code() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-run-rc", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    // Run a command that fails
    let output = Command::new(&tcb)
        .args(["run", "test-run-rc", "false"])
        .output()
        .expect("tcb run failed");

    assert!(output.status.success()); // tcb itself exits 0
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["exit_code"], 1);

    teardown_test_session(&session);
}

#[test]
fn test_run_pipe_pane_fallback() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane but do NOT source shell integration
    Command::new(&tcb)
        .args(["mark", "test-run-pp", "--pane", &pane1])
        .output()
        .unwrap();

    // Run — should fall back to pipe-pane
    let output = Command::new(&tcb)
        .args(["run", "test-run-pp", "echo pipe_test_output"])
        .output()
        .expect("tcb run failed");

    assert!(
        output.status.success(),
        "tcb run (pipe-pane) failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert!(
        json["output"].as_str().unwrap().contains("pipe_test_output"),
        "output should contain pipe_test_output, got: {}",
        json["output"]
    );
    assert_eq!(json["mode"], "pipe-pane");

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

    source_shell_integration(&tcb, &pane1);

    let output = Command::new(&tcb)
        .args(["run", "test-run-ml", "printf 'line1\\nline2\\nline3\\n'"])
        .output()
        .expect("tcb run failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let out = json["output"].as_str().unwrap();
    assert!(out.contains("line1"));
    assert!(out.contains("line2"));
    assert!(out.contains("line3"));
    assert!(json["lines"].as_u64().unwrap() >= 3);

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
