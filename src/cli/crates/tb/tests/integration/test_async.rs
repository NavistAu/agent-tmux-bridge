use crate::docker::*;

#[test]
fn test_await_blocks_until_completion() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-await-blk", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tcb start test-await-blk 'sleep 2 && echo await_done' | jq -r .handle)"),
        TestStep::Tcb(&["await", "$HANDLE", "--timeout", "30"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    assert!(
        results[1].elapsed_ms >= 1000,
        "await should block for at least 1s, took {}ms",
        results[1].elapsed_ms
    );

    let json = results[1].json();
    assert_eq!(json["status"], "completed");
    let diff = json["diff"].as_str().expect("completed await should have diff");
    assert!(
        diff.contains("await_done"),
        "diff should contain await_done, got: {diff}"
    );
}

#[test]
fn test_await_already_completed() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-await-cached", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tcb start test-await-cached 'echo cached_result' | jq -r .handle)"),
        // Wait for completion
        TestStep::Sleep(5000),
        // First poll seeds snapshot
        TestStep::Shell("/usr/local/bin/tcb poll $HANDLE > /dev/null 2>&1"),
        TestStep::Sleep(200),
        // Second poll detects completion
        TestStep::Shell("/usr/local/bin/tcb poll $HANDLE > /dev/null 2>&1"),
        // Await should return quickly with cached result
        TestStep::Tcb(&["await", "$HANDLE", "--timeout", "30"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    assert_eq!(json["status"], "completed");
    assert!(json["diff"].as_str().is_some(), "completed await should have diff");

    assert!(
        results[1].elapsed_ms < 25000,
        "await on completed command should return quickly, took {}ms",
        results[1].elapsed_ms
    );
}

#[test]
fn test_cancel_running_command() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-cancel-run", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tcb start test-cancel-run 'sleep 60' | jq -r .handle)"),
        TestStep::Sleep(500),
        TestStep::Tcb(&["cancel", "$HANDLE"]),
        TestStep::Tcb(&["poll", "$HANDLE"]),
    ]);

    results[0].assert_success();
    // cancel
    results[1].assert_success();
    let cancel_json = results[1].json();
    assert_eq!(cancel_json["status"], "cancelled");
    assert!(cancel_json.get("diff").is_some(), "cancel should have diff field");

    // poll after cancel
    results[2].assert_success();
    let poll_json = results[2].json();
    assert_eq!(poll_json["status"], "cancelled");
}

#[test]
fn test_cancel_nonexistent_handle() {
    let results = docker_tcb_test(&[
        &["cancel", "nonexistent-handle-99999"],
    ]);

    results[0].assert_failure();
    let stderr = &results[0].stderr;
    assert!(
        stderr.to_lowercase().contains("not found") || stderr.to_lowercase().contains("error"),
        "should report error for nonexistent handle, got: {stderr}"
    );
}

#[test]
fn test_run_still_works_after_refactor() {
    let results = docker_tcb_test(&[
        &["mark", "test-run-compat", "--pane", "$PANE1"],
        &["run", "test-run-compat", "echo compat_check"],
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    assert_eq!(json["status"], "completed");
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("compat_check"),
        "diff should contain compat_check, got: {diff}"
    );
    assert!(json.get("diff").is_some(), "should have diff field");
    assert!(json.get("before").is_some(), "should have before field");
    assert!(json.get("after").is_some(), "should have after field");
    assert!(json.get("elapsed").is_some(), "should have elapsed field");
    assert!(json.get("exit_code").is_none(), "should NOT have exit_code field");
    assert!(json.get("mode").is_none(), "should NOT have mode field");
    assert!(json.get("output").is_none(), "should NOT have output field");
}
