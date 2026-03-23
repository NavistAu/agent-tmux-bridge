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
        json["diff"].as_str().is_some(),
        "completed await should have a diff string, got: {json}"
    );
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("await_done"),
        "diff should contain await_done, got: {diff}"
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

    let start_output = Command::new(&tcb)
        .args(["start", "test-await-cached", "echo cached_result"])
        .output()
        .expect("tcb start failed");

    assert!(start_output.status.success());
    let start_json: serde_json::Value = serde_json::from_slice(&start_output.stdout).unwrap();
    let handle = start_json["handle"].as_str().unwrap();

    // Wait for completion (needs enough time for content stabilization)
    std::thread::sleep(std::time::Duration::from_secs(5));

    // First poll seeds the snapshot for stabilization detection
    let _ = Command::new(&tcb)
        .args(["poll", handle])
        .output()
        .expect("first poll failed");

    std::thread::sleep(std::time::Duration::from_millis(200));

    // Second poll detects completion (content stable since first poll)
    let poll_output = Command::new(&tcb)
        .args(["poll", handle])
        .output()
        .expect("tcb poll failed");
    assert!(poll_output.status.success());
    let poll_json: serde_json::Value = serde_json::from_slice(&poll_output.stdout).unwrap();
    assert_eq!(poll_json["status"], "completed");

    // Await should return immediately with cached result.
    // Note: the redaction heuristic scanner compiles ~20 regexes on first
    // invocation, which takes ~3s in debug builds. So "immediately" here
    // means well under the --timeout, not literally instant.
    let start = std::time::Instant::now();
    let await_output = Command::new(&tcb)
        .args(["await", handle, "--timeout", "10"])
        .output()
        .expect("tcb await failed");
    let elapsed = start.elapsed();

    assert!(
        await_output.status.success(),
        "tcb await failed: {}",
        String::from_utf8_lossy(&await_output.stderr)
    );
    assert!(
        elapsed.as_secs() < 8,
        "await on completed command should return quickly, took {}s",
        elapsed.as_secs()
    );

    let json: serde_json::Value = serde_json::from_slice(&await_output.stdout).unwrap();
    assert_eq!(json["status"], "completed");
    assert!(
        json["diff"].as_str().is_some(),
        "completed await should have diff, got: {json}"
    );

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
    // Cancel response should have diff field (may be null)
    assert!(cancel_json.get("diff").is_some(), "cancel should have diff field");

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
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("compat_check"),
        "diff should contain compat_check, got: {diff}"
    );
    // Verify new JSON format has expected fields, not old ones
    assert!(json.get("diff").is_some(), "should have diff field");
    assert!(json.get("before").is_some(), "should have before field");
    assert!(json.get("after").is_some(), "should have after field");
    assert!(json.get("elapsed").is_some(), "should have elapsed field");
    assert!(json.get("exit_code").is_none(), "should NOT have exit_code field");
    assert!(json.get("mode").is_none(), "should NOT have mode field");
    assert!(json.get("output").is_none(), "should NOT have output field");

    teardown_test_session(&session);
}
