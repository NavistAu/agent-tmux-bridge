use crate::docker::*;

#[test]
fn test_start_returns_handle_immediately() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-start-imm", "--pane", "$PANE1"]),
        TestStep::Tcb(&["start", "test-start-imm", "sleep 10 && echo done"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    assert_eq!(json["status"], "running");
    assert!(json["handle"].as_str().is_some(), "should have a handle ID");
    assert!(json.get("mode").is_none(), "should not have mode field");

    assert!(
        results[1].elapsed_ms < 8000,
        "start should return immediately, took {}ms",
        results[1].elapsed_ms
    );
}

#[test]
fn test_start_poll_running() {
    // Use Shell to capture handle, then poll with Tcb
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-poll-run", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tcb start test-poll-run 'sleep 10' | jq -r .handle)"),
        TestStep::Tcb(&["poll", "$HANDLE"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let poll_json = results[1].json();
    assert_eq!(poll_json["status"], "running");
    assert!(poll_json.get("diff").is_some(), "should have diff field");
}

#[test]
fn test_start_poll_completed() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-poll-done", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tcb start test-poll-done 'echo poll_test_output' | jq -r .handle)"),
        TestStep::Sleep(5000),
        // First poll seeds the snapshot
        TestStep::Shell("/usr/local/bin/tcb poll $HANDLE > /dev/null 2>&1"),
        TestStep::Sleep(200),
        // Second poll detects completion
        TestStep::Tcb(&["poll", "$HANDLE"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let poll_json = results[1].json();
    assert_eq!(poll_json["status"], "completed");
    let diff = poll_json["diff"].as_str().expect("completed poll should have diff string");
    assert!(
        diff.contains("poll_test_output"),
        "diff should contain poll_test_output, got: {diff}"
    );
}

#[test]
fn test_start_plain_output() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-start-plain", "--pane", "$PANE1"]),
        TestStep::Tcb(&["start", "--plain", "test-start-plain", "sleep 5"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let trimmed = results[1].stdout.trim();
    assert!(
        !trimmed.starts_with('{'),
        "plain output should not be JSON, got: {trimmed}"
    );
    assert!(!trimmed.is_empty(), "plain output should contain a handle ID");
}

#[test]
fn test_poll_nonexistent_handle() {
    let results = docker_tcb_test(&[
        &["poll", "nonexistent-handle-12345"],
    ]);

    results[0].assert_failure();
    assert!(
        results[0].stderr.to_lowercase().contains("not found"),
        "should contain 'not found', got: {}", results[0].stderr
    );
}
