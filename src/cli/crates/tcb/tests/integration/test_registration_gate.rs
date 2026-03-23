use crate::helpers::*;
use std::process::Command;

#[test]
fn test_read_unregistered_pane_fails() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    // Try to read without registering — should fail
    let output = Command::new(&tcb)
        .args(["read", pane1])
        .output()
        .expect("tcb read failed");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not found") || stderr.contains("not registered") || stderr.contains("use `tcb mark`"),
        "should refuse unregistered pane: {stderr}"
    );
}

#[test]
fn test_read_unregistered_pane_with_force_succeeds() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    // Try with --force — should work with raw pane ID
    let output = Command::new(&tcb)
        .args(["read", pane1, "--force"])
        .output()
        .expect("tcb read --force failed");

    assert!(
        output.status.success(),
        "should succeed with --force: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_send_unregistered_pane_fails() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["send", pane1, "echo hi"])
        .output()
        .expect("tcb send failed");

    assert!(!output.status.success());
}

#[test]
fn test_status_unregistered_pane_fails() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["status", pane1])
        .output()
        .expect("tcb status failed");

    assert!(!output.status.success());
}
