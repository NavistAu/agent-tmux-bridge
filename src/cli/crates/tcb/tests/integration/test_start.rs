use crate::helpers::*;
use std::process::Command;

#[test]
fn test_start_returns_handle_immediately() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-start-imm", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let start = std::time::Instant::now();
    let output = Command::new(&tcb)
        .args(["start", "test-start-imm", "sleep 10 && echo done"])
        .output()
        .expect("tcb start failed");

    let elapsed = start.elapsed();

    assert!(
        output.status.success(),
        "tcb start failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        elapsed.as_secs() < 3,
        "start should return immediately, took {}s",
        elapsed.as_secs()
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "running");
    assert!(
        json["handle"].as_str().is_some(),
        "should have a handle ID, got: {json}"
    );

    let handle = json["handle"].as_str().unwrap();

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["cancel", handle])
        .output();
    teardown_test_session(&session);
}

#[test]
fn test_start_poll_running() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-poll-run", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let output = Command::new(&tcb)
        .args(["start", "test-poll-run", "sleep 10"])
        .output()
        .expect("tcb start failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle = json["handle"].as_str().unwrap();

    // Poll immediately — should still be running
    let poll_output = Command::new(&tcb)
        .args(["poll", handle])
        .output()
        .expect("tcb poll failed");

    assert!(
        poll_output.status.success(),
        "tcb poll failed: {}",
        String::from_utf8_lossy(&poll_output.stderr)
    );
    let poll_json: serde_json::Value = serde_json::from_slice(&poll_output.stdout).unwrap();
    assert_eq!(poll_json["status"], "running");

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["cancel", handle])
        .output();
    teardown_test_session(&session);
}

#[test]
fn test_start_poll_completed() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-poll-done", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let output = Command::new(&tcb)
        .args(["start", "test-poll-done", "echo poll_test_output"])
        .output()
        .expect("tcb start failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle = json["handle"].as_str().unwrap();

    // Wait for command to complete
    std::thread::sleep(std::time::Duration::from_secs(2));

    let poll_output = Command::new(&tcb)
        .args(["poll", handle])
        .output()
        .expect("tcb poll failed");

    assert!(
        poll_output.status.success(),
        "tcb poll failed: {}",
        String::from_utf8_lossy(&poll_output.stderr)
    );
    let poll_json: serde_json::Value = serde_json::from_slice(&poll_output.stdout).unwrap();
    assert_eq!(poll_json["status"], "completed");
    assert!(
        poll_json["output"]
            .as_str()
            .unwrap()
            .contains("poll_test_output"),
        "output should contain poll_test_output, got: {}",
        poll_json["output"]
    );

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["cancel", handle])
        .output();
    teardown_test_session(&session);
}

#[test]
fn test_start_plain_output() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-start-plain", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let output = Command::new(&tcb)
        .args(["start", "--plain", "test-start-plain", "sleep 5"])
        .output()
        .expect("tcb start --plain failed");

    assert!(
        output.status.success(),
        "tcb start --plain failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();

    // Plain output should be just a handle ID, not JSON
    assert!(
        !trimmed.starts_with('{'),
        "plain output should not be JSON, got: {trimmed}"
    );
    assert!(
        !trimmed.is_empty(),
        "plain output should contain a handle ID"
    );

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["cancel", trimmed])
        .output();
    teardown_test_session(&session);
}

#[test]
fn test_poll_nonexistent_handle() {
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["poll", "nonexistent-handle-12345"])
        .output()
        .expect("tcb poll failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.to_lowercase().contains("not found"),
        "should contain 'not found', got: {stderr}"
    );
}

#[test]
fn test_start_pipe_pane_mode() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane but do NOT source shell integration
    Command::new(&tcb)
        .args(["mark", "test-start-pp", "--pane", &pane1])
        .output()
        .unwrap();

    let output = Command::new(&tcb)
        .args(["start", "test-start-pp", "echo pipe_start_output"])
        .output()
        .expect("tcb start failed");

    assert!(
        output.status.success(),
        "tcb start (pipe-pane) failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let handle = json["handle"].as_str().unwrap();
    assert_eq!(json["mode"], "pipe-pane");

    // Wait for completion and poll
    std::thread::sleep(std::time::Duration::from_secs(3));

    let poll_output = Command::new(&tcb)
        .args(["poll", handle])
        .output()
        .expect("tcb poll failed");

    assert!(poll_output.status.success());
    let poll_json: serde_json::Value = serde_json::from_slice(&poll_output.stdout).unwrap();
    assert_eq!(poll_json["status"], "completed");

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["cancel", handle])
        .output();
    teardown_test_session(&session);
}
