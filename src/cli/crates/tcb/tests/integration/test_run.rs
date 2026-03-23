use crate::docker::*;

#[test]
fn test_run_echo() {
    let results = docker_tcb_test(&[
        &["mark", "test-run-echo", "--pane", "$PANE1"],
        &["run", "test-run-echo", "echo hello_world"],
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    assert_eq!(json["status"], "completed");
    let diff = json["diff"].as_str().expect("should have diff field");
    assert!(
        diff.contains("hello_world"),
        "diff should contain hello_world, got: {diff}"
    );
    assert!(json.get("before").is_some(), "should have before field");
    assert!(json.get("after").is_some(), "should have after field");
    assert!(json.get("elapsed").is_some(), "should have elapsed field");
    assert!(json.get("exit_code").is_none(), "should not have exit_code field");
    assert!(json.get("mode").is_none(), "should not have mode field");
    assert!(json.get("output").is_none(), "should not have output field");
}

#[test]
fn test_run_multiline_output() {
    let results = docker_tcb_test(&[
        &["mark", "test-run-ml", "--pane", "$PANE1"],
        &["run", "test-run-ml", "printf 'line1\\nline2\\nline3\\n'"],
    ]);

    results[1].assert_success();
    let json = results[1].json();
    let diff = json["diff"].as_str().unwrap();
    assert!(diff.contains("line1"), "diff should contain line1, got: {diff}");
    assert!(diff.contains("line2"), "diff should contain line2, got: {diff}");
    assert!(diff.contains("line3"), "diff should contain line3, got: {diff}");
}

#[test]
fn test_run_refuses_unregistered_pane() {
    let results = docker_tcb_test(&[
        &["run", "nonexistent-pane", "echo hi"],
    ]);

    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("not registered") || results[0].stderr.contains("not found"),
        "should reject unregistered pane, got: {}", results[0].stderr
    );
}
