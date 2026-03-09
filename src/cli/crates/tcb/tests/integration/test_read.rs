use crate::helpers::*;
use std::process::Command;

#[test]
fn test_read_registered_pane() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-read", "--pane", &pane1])
        .output()
        .unwrap();

    // Read it
    let output = Command::new(&tcb)
        .args(["read", "test-read"])
        .output()
        .expect("tcb read failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["pane"]["name"], "test-read");
    assert!(json["output"].is_string());
    assert!(json["lines"].is_number());

    teardown_test_session(&session);
}
