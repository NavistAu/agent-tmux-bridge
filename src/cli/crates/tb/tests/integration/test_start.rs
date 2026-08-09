use crate::docker::*;

#[test]
fn test_start_returns_handle_immediately() {
    // Default text format: bare handle, no framing (spec §3/§5, criterion 9).
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-start-imm", "--pane", "$PANE1"]),
        TestStep::Tcb(&["start", "test-start-imm", "sleep 10 && echo done"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let handle = results[1].stdout.trim();
    assert!(!handle.is_empty(), "should print a handle ID");
    assert!(
        !handle.contains('='),
        "bare handle must carry no key=value framing, got: {handle}"
    );
    assert!(
        !handle.contains('{'),
        "default text format must not be JSON, got: {handle}"
    );

    assert!(
        results[1].elapsed_ms < 8000,
        "start should return immediately, took {}ms",
        results[1].elapsed_ms
    );
}

#[test]
fn test_start_json_level0_is_handle_only() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-start-json", "--pane", "$PANE1"]),
        TestStep::Tcb(&["start", "test-start-json", "sleep 10", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    assert!(json["handle"].as_str().is_some(), "should have a handle ID");
    assert!(
        json.get("status").is_none(),
        "status is dropped from StartResponse"
    );
    assert!(
        json.get("command").is_none(),
        "no command echo (caller supplied it)"
    );
    assert!(json.get("pane").is_none(), "no pane object below level 3");
}

#[test]
fn test_start_poll_running() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-poll-run", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start test-poll-run 'sleep 10')"),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let poll_json = results[1].json();
    assert_eq!(poll_json["status"], "running");
    // `stabilized` means "the screen was unchanged across two 50ms-apart
    // captures", not "the command finished" — an idle `sleep` pane is
    // stabilized while still running, so only assert its type here.
    assert!(poll_json["stabilized"].is_boolean());
}

#[test]
fn test_start_poll_completed() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-poll-done", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start test-poll-done 'echo poll_test_output')"),
        TestStep::Sleep(5000),
        // First poll seeds the snapshot
        TestStep::Shell("/usr/local/bin/tb poll $HANDLE > /dev/null 2>&1"),
        TestStep::Sleep(200),
        // Second poll detects completion
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let poll_json = results[1].json();
    assert_eq!(poll_json["status"], "completed");
    let diff = poll_json["diff"]
        .as_str()
        .expect("completed poll should have diff string");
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
    assert!(
        !trimmed.is_empty(),
        "plain output should contain a handle ID"
    );
}

#[test]
fn test_poll_nonexistent_handle() {
    let results = docker_tb_test(&[&["poll", "nonexistent-handle-12345"]]);

    results[0].assert_failure();
    assert!(
        results[0].stderr.to_lowercase().contains("not found"),
        "should contain 'not found', got: {}",
        results[0].stderr
    );
}
