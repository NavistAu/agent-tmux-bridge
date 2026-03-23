use crate::docker::*;

#[test]
fn test_read_unregistered_pane_fails() {
    let results = docker_tcb_test(&[
        &["read", "$PANE1"],
    ]);

    results[0].assert_failure();
    let stderr = &results[0].stderr;
    assert!(
        stderr.contains("not found") || stderr.contains("not registered") || stderr.contains("use `tcb mark`"),
        "should refuse unregistered pane: {stderr}"
    );
}

#[test]
fn test_read_unregistered_pane_with_force_succeeds() {
    let results = docker_tcb_test(&[
        &["read", "$PANE1", "--force"],
    ]);

    results[0].assert_success();
}

#[test]
fn test_send_unregistered_pane_fails() {
    let results = docker_tcb_test(&[
        &["send", "$PANE1", "echo hi"],
    ]);

    results[0].assert_failure();
}

#[test]
fn test_status_unregistered_pane_fails() {
    let results = docker_tcb_test(&[
        &["status", "$PANE1"],
    ]);

    results[0].assert_failure();
}
