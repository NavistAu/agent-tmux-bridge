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

/// Tranche B, task 6, verification criterion 1 (send half) and the spec's
/// explicit asymmetry with `read`: a fresh view still yields a `view` name
/// and establishes a baseline, but `delta`/`output` at level 0 report
/// nothing — `send` never dumps a screen on a first call the way `read`
/// does.
#[test]
fn test_send_without_as_returns_view_none_delta_and_no_output() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-send1", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "send",
            "view-send1",
            "echo VIEW_SEND_TOKEN",
            "--format",
            "json",
        ]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["status"], "sent");
    let view = json["view"].as_str().expect("view name present");
    assert!(!view.is_empty());
    assert_eq!(json["delta"], "none");
    assert_eq!(json["output"], "");
}

/// A `send` against an *existing* view (established by a prior `read`)
/// reports a real delta, not the suppressed first-call `none` — the
/// suppression is specific to "no stored baseline", not to `send` in
/// general.
#[test]
fn test_send_with_existing_view_reports_real_delta() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-send2", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "view-send2", "echo SEND_BASELINE"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-send2", "--as", "vs2", "--format", "json"]), // [2]
        // Change the pane via a *different* (auto-minted) view so `vs2`'s
        // stored baseline is now stale relative to the pane — otherwise the
        // next send's pre-send capture would legitimately be identical to
        // `vs2`'s baseline and `delta=none` would be correct, not evidence
        // of suppression.
        TestStep::Tcb(&["send", "view-send2", "echo BETWEEN_TOKEN"]), // [3]
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "send",
            "view-send2",
            "echo SEND_DELTA_TOKEN",
            "--as",
            "vs2",
            "--format",
            "json",
        ]), // [4]
    ]);

    for r in &results {
        r.assert_success();
    }

    let json = results[4].json();
    assert_eq!(json["view"], "vs2");
    assert_ne!(
        json["delta"], "none",
        "an existing view must not suppress the delta: {json}"
    );
    let output = json["output"].as_str().unwrap();
    assert!(
        !output.is_empty(),
        "an existing view must not suppress the body: {json}"
    );
}

/// `two_views_advance_independently` for `read` is covered in
/// `test_read.rs`; this is the `send`-side half of verification criterion
/// 5 — two named views on the same pane, one read, one send, each keep
/// their own baseline.
#[test]
fn test_send_and_read_views_are_independent() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-mixed", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "view-mixed", "echo MIXED_BASELINE"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-mixed", "--as", "vread", "--format", "json"]), // [2]
        TestStep::Tcb(&[
            "send",
            "view-mixed",
            "echo MIXED_ONE",
            "--as",
            "vsend",
            "--format",
            "json",
        ]), // [3] fresh view for send — must still suppress
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-mixed", "--as", "vread", "--format", "json"]), // [4]
    ]);

    for r in &results {
        r.assert_success();
    }

    let send_json = results[3].json();
    assert_eq!(
        send_json["delta"], "none",
        "vsend is a fresh view; suppression applies regardless of vread's state: {send_json}"
    );

    let read_json = results[4].json();
    assert!(
        read_json["output"].as_str().unwrap().contains("MIXED_ONE"),
        "vread's delta must see the content sent via vsend: {read_json}"
    );
}

#[test]
fn test_send_human_types_slowly_and_still_submits() {
    // 20 chars at `slow` (>= 110 ms each) cannot finish in under 2 s, and
    // the text must still arrive intact and be submitted.
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-human", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "send",
            "test-human",
            "echo HUMAN_TYPED_OK",
            "--human",
            "--speed",
            "slow",
            "--format",
            "json",
        ]),
        TestStep::Sleep(500),
        TestStep::Tcb(&["read", "test-human", "--lines", "10", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    assert!(
        results[1].elapsed_ms >= 2000,
        "human typing at slow speed should take >= 2s, took {}ms",
        results[1].elapsed_ms
    );
    assert_eq!(results[1].json()["status"], "sent");

    results[2].assert_success();
    let content = results[2].json()["output"].as_str().unwrap().to_string();
    assert!(
        content.contains("HUMAN_TYPED_OK"),
        "human-typed text should appear in pane output, got: {content}"
    );
}

#[test]
fn test_send_speed_requires_human() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-speed", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "test-speed", "echo hi", "--speed", "slow"]),
    ]);

    results[0].assert_success();
    results[1].assert_failure();
}
