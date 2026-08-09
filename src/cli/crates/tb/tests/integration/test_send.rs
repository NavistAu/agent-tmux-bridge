use crate::docker::*;

#[test]
fn test_send_text_appears_in_pane() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-send", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "send",
            "test-send",
            "echo TCB_SEND_TEST",
            "--format",
            "json",
        ]),
        TestStep::Sleep(500),
        TestStep::Tcb(&["read", "test-send", "--lines", "10", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["status"], "sent");
    // Criterion 2: no pane screen at level 0.
    assert!(
        json.get("before").is_none(),
        "no pre-send screen at level 0"
    );

    results[2].assert_success();
    let json = results[2].json();
    let content = json["output"].as_str().unwrap();
    assert!(
        content.contains("TCB_SEND_TEST"),
        "sent text should appear in pane output, got: {content}"
    );
}

#[test]
fn test_send_dash_v_includes_pre_send_screen() {
    // Criterion 2: `tb send -v` includes the pre-send screen — it *is* this
    // command's "current pane screen" on the ladder (spec §2's note on
    // `send`), not a before/after pair.
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-send-v", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "send",
            "test-send-v",
            "echo hello",
            "-v",
            "--format",
            "json",
        ]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["status"], "sent");
    let before = json["before"]
        .as_str()
        .expect("-v should include the pre-send screen");
    assert!(!before.is_empty());
}
