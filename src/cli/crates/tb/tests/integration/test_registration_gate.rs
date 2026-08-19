use crate::docker::*;

#[test]
fn test_read_unregistered_pane_fails() {
    let results = docker_tb_test(&[
        &["read", "$PANE1"],
    ]);

    results[0].assert_failure();
    let stderr = &results[0].stderr;
    assert!(
        stderr.contains("not found") || stderr.contains("not registered") || stderr.contains("use `tb mark`"),
        "should refuse unregistered pane: {stderr}"
    );
}

#[test]
fn test_read_unregistered_pane_with_force_succeeds() {
    let results = docker_tb_test(&[
        &["read", "$PANE1", "--force"],
    ]);

    results[0].assert_success();
}

#[test]
fn test_send_unregistered_pane_fails() {
    let results = docker_tb_test(&[
        &["send", "$PANE1", "echo hi"],
    ]);

    results[0].assert_failure();
}

#[test]
fn test_status_unregistered_pane_fails() {
    let results = docker_tb_test(&[
        &["status", "$PANE1"],
    ]);

    results[0].assert_failure();
}

// --- bare `tb status` (no target — the self-check path): the current pane
// being unmarked must NOT gate the whole command the way an unregistered
// *explicit* target does above. See
// docs/plans/2026-08-19-status-self-check.md's Model section: the
// self-check "has nothing to do with which pane was targeted."

#[test]
fn test_status_bare_on_unmarked_current_pane_succeeds() {
    let results = docker_tb_test(&[&["status"]]);

    results[0].assert_success();
}

#[test]
fn test_status_bare_on_unmarked_current_pane_still_runs_self_check() {
    let results = docker_test(&[
        // No session registry entry exists in the container for this pid,
        // so the self-check should resolve to "unregistered" — exercising
        // is_self through to session::self_messaging_health even though
        // the current pane itself was never `tb mark`ed.
        TestStep::Shell("export CLAUDE_PID=999999"),
        TestStep::Tcb(&["status", "--format", "json"]),
    ]);

    results[0].assert_success();
    let json = results[0].json();
    assert_eq!(json["self_messaging"], "unregistered");
}
