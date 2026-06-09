use crate::docker::*;

#[test]
fn test_run_echo() {
    let results = docker_tb_test(&[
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
    assert!(json.get("before").is_none(), "before omitted by default");
    assert!(json.get("after").is_none(), "after omitted by default");
    assert!(json.get("elapsed").is_some(), "should have elapsed field");
    assert_eq!(json["exit_code"], 0, "echo succeeds -> exit_code 0");
    assert!(json.get("mode").is_none(), "should not have mode field");
    assert!(json.get("output").is_none(), "should not have output field");
}

#[test]
fn test_run_multiline_output() {
    let results = docker_tb_test(&[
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
    let results = docker_tb_test(&[
        &["run", "nonexistent-pane", "echo hi"],
    ]);

    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("not registered") || results[0].stderr.contains("not found"),
        "should reject unregistered pane, got: {}", results[0].stderr
    );
}

#[test]
fn test_run_reports_failure_exit_code() {
    let results = docker_tb_test(&[
        &["mark", "rc-fail", "--pane", "$PANE1"],
        &["run", "rc-fail", "false"],
    ]);
    results[1].assert_success(); // tb itself succeeds; the command failed
    let json = results[1].json();
    assert_eq!(json["exit_code"], 1, "`false` exits 1");
    let diff = json["diff"].as_str().unwrap();
    assert!(!diff.contains("TB_EXIT"), "sentinel must be stripped from diff, got: {diff}");
}

#[test]
fn test_run_verbose_includes_before_after() {
    let results = docker_tb_test(&[
        &["mark", "rc-verbose", "--pane", "$PANE1"],
        &["--verbose", "run", "rc-verbose", "true"],
    ]);
    results[1].assert_success();
    let json = results[1].json();
    assert!(json.get("before").is_some(), "verbose includes before");
    assert!(json.get("after").is_some(), "verbose includes after");
    assert_eq!(json["exit_code"], 0);
}
