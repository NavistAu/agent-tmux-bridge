use crate::helpers::*;
use std::process::Command;

#[test]
fn test_send_text_appears_in_pane() {
    let (session, pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-send", "--pane", &pane1])
        .output()
        .unwrap();

    // Send a command
    let output = Command::new(&tcb)
        .args(["send", "test-send", "echo TCB_SEND_TEST"])
        .output()
        .expect("tcb send failed");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "sent");

    // Wait for command to execute
    std::thread::sleep(std::time::Duration::from_millis(500));

    // Read pane and verify text appeared
    let output = Command::new(&tcb)
        .args(["read", "test-send", "--lines", "10"])
        .output()
        .expect("tcb read failed");

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let content = json["output"].as_str().unwrap();
    assert!(
        content.contains("TCB_SEND_TEST"),
        "sent text should appear in pane output, got: {content}"
    );

    teardown_test_session(&session);
}
