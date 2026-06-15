use crate::docker::*;

#[test]
fn test_send_text_appears_in_pane() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-send", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "test-send", "echo TCB_SEND_TEST"]),
        TestStep::Sleep(500),
        TestStep::Tcb(&["read", "test-send", "--lines", "10"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["status"], "sent");
    assert!(json.get("before").is_some(), "send returns a before snapshot");
    assert!(json["before"].is_string(), "before is a string");

    results[2].assert_success();
    let json = results[2].json();
    let content = json["output"].as_str().unwrap();
    assert!(
        content.contains("TCB_SEND_TEST"),
        "sent text should appear in pane output, got: {content}"
    );
}
