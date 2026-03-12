use crate::helpers::*;
use std::process::Command;

#[test]
fn test_await_blocks_until_completion() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-await-blk", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let start_output = Command::new(&tcb)
        .args(["start", "test-await-blk", "sleep 2 && echo await_done"])
        .output()
        .expect("tcb start failed");

    assert!(start_output.status.success());
    let start_json: serde_json::Value = serde_json::from_slice(&start_output.stdout).unwrap();
    let handle = start_json["handle"].as_str().unwrap();

    let start = std::time::Instant::now();
    let await_output = Command::new(&tcb)
        .args(["await", handle, "--timeout", "30"])
        .output()
        .expect("tcb await failed");

    let elapsed = start.elapsed();

    assert!(
        await_output.status.success(),
        "tcb await failed: {}",
        String::from_utf8_lossy(&await_output.stderr)
    );
    assert!(
        elapsed.as_secs() >= 1,
        "await should block for at least 1s, took {}ms",
        elapsed.as_millis()
    );

    let json: serde_json::Value = serde_json::from_slice(&await_output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert!(
        json["output"].as_str().unwrap().contains("await_done"),
        "output should contain await_done, got: {}",
        json["output"]
    );

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["cancel", handle])
        .output();
    teardown_test_session(&session);
}

#[test]
fn test_await_already_completed() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-await-cached", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let start_output = Command::new(&tcb)
        .args(["start", "test-await-cached", "echo cached_result"])
        .output()
        .expect("tcb start failed");

    assert!(start_output.status.success());
    let start_json: serde_json::Value = serde_json::from_slice(&start_output.stdout).unwrap();
    let handle = start_json["handle"].as_str().unwrap();

    // Wait for completion
    std::thread::sleep(std::time::Duration::from_secs(2));

    // Poll first to mark as completed
    let poll_output = Command::new(&tcb)
        .args(["poll", handle])
        .output()
        .expect("tcb poll failed");
    assert!(poll_output.status.success());
    let poll_json: serde_json::Value = serde_json::from_slice(&poll_output.stdout).unwrap();
    assert_eq!(poll_json["status"], "completed");

    // Await should return immediately with cached result
    let start = std::time::Instant::now();
    let await_output = Command::new(&tcb)
        .args(["await", handle, "--timeout", "5"])
        .output()
        .expect("tcb await failed");
    let elapsed = start.elapsed();

    assert!(
        await_output.status.success(),
        "tcb await failed: {}",
        String::from_utf8_lossy(&await_output.stderr)
    );
    assert!(
        elapsed.as_secs() < 3,
        "await on completed command should return quickly, took {}s",
        elapsed.as_secs()
    );

    let json: serde_json::Value = serde_json::from_slice(&await_output.stdout).unwrap();
    assert_eq!(json["status"], "completed");

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["cancel", handle])
        .output();
    teardown_test_session(&session);
}

#[test]
fn test_cancel_running_command() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-cancel-run", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let start_output = Command::new(&tcb)
        .args(["start", "test-cancel-run", "sleep 60"])
        .output()
        .expect("tcb start failed");

    assert!(start_output.status.success());
    let start_json: serde_json::Value = serde_json::from_slice(&start_output.stdout).unwrap();
    let handle = start_json["handle"].as_str().unwrap();

    // Wait a bit then cancel
    std::thread::sleep(std::time::Duration::from_millis(500));

    let cancel_output = Command::new(&tcb)
        .args(["cancel", handle])
        .output()
        .expect("tcb cancel failed");

    assert!(
        cancel_output.status.success(),
        "tcb cancel failed: {}",
        String::from_utf8_lossy(&cancel_output.stderr)
    );
    let cancel_json: serde_json::Value = serde_json::from_slice(&cancel_output.stdout).unwrap();
    assert_eq!(cancel_json["status"], "cancelled");

    // Poll same handle — should still be cancelled
    let poll_output = Command::new(&tcb)
        .args(["poll", handle])
        .output()
        .expect("tcb poll failed");

    assert!(poll_output.status.success());
    let poll_json: serde_json::Value = serde_json::from_slice(&poll_output.stdout).unwrap();
    assert_eq!(poll_json["status"], "cancelled");

    teardown_test_session(&session);
}

#[test]
fn test_cancel_nonexistent_handle() {
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["cancel", "nonexistent-handle-99999"])
        .output()
        .expect("tcb cancel failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.to_lowercase().contains("not found") || stderr.to_lowercase().contains("error"),
        "should report error for nonexistent handle, got: {stderr}"
    );
}

#[test]
fn test_run_still_works_after_refactor() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    Command::new(&tcb)
        .args(["mark", "test-run-compat", "--pane", &pane1])
        .output()
        .unwrap();

    source_shell_integration(&tcb, &pane1);

    let output = Command::new(&tcb)
        .args(["run", "test-run-compat", "echo compat_check"])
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
        json["output"].as_str().unwrap().contains("compat_check"),
        "output should contain compat_check, got: {}",
        json["output"]
    );
    // Verify JSON format has expected fields
    assert!(json.get("exit_code").is_some(), "should have exit_code field");
    assert!(json.get("mode").is_some(), "should have mode field");

    teardown_test_session(&session);
}

#[test]
fn test_await_pipe_pane_mode() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane but do NOT source shell integration
    Command::new(&tcb)
        .args(["mark", "test-await-pp", "--pane", &pane1])
        .output()
        .unwrap();

    let start_output = Command::new(&tcb)
        .args(["start", "test-await-pp", "echo pipe_await_output"])
        .output()
        .expect("tcb start failed");

    assert!(
        start_output.status.success(),
        "tcb start (pipe-pane) failed: {}",
        String::from_utf8_lossy(&start_output.stderr)
    );

    let start_json: serde_json::Value = serde_json::from_slice(&start_output.stdout).unwrap();
    let handle = start_json["handle"].as_str().unwrap();

    let await_output = Command::new(&tcb)
        .args(["await", handle, "--timeout", "10"])
        .output()
        .expect("tcb await failed");

    assert!(
        await_output.status.success(),
        "tcb await (pipe-pane) failed: {}",
        String::from_utf8_lossy(&await_output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&await_output.stdout).unwrap();
    assert_eq!(json["status"], "completed");

    // Cleanup
    let _ = Command::new(&tcb)
        .args(["cancel", handle])
        .output();
    teardown_test_session(&session);
}
