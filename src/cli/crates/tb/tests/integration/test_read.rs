use crate::docker::*;

#[test]
fn test_read_registered_pane() {
    let results = docker_tb_test(&[
        &["mark", "test-read", "--pane", "$PANE1"],
        &["read", "test-read", "--format", "json"],
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    // Level 0: content only. No `pane`, no `lines` (spec §2).
    assert!(json.get("pane").is_none(), "no pane object below level 3");
    assert!(
        json.get("lines").is_none(),
        "lines is derivable, never surfaced"
    );
    assert!(json["output"].is_string());
}

#[test]
fn test_read_level3_adds_pane_metadata() {
    let results = docker_tb_test(&[
        &["mark", "test-read-v3", "--pane", "$PANE1"],
        &["read", "test-read-v3", "-vvv", "--format", "json"],
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert!(json["output"].is_string());
    assert!(json.get("title").is_some(), "level 3 adds title");
    assert!(json.get("host").is_some(), "level 3 adds host");
    // Caller already named the pane — no name/stable_id echo even at level 3.
    assert!(json.get("name").is_none());
    assert!(json.get("stable_id").is_none());
}

/// Tranche B, task 6, verification criterion 1: no `--as` still returns the
/// full screen, plus a minted `view` name the caller can thread into a later
/// call. A first call has no stored baseline, so `delta::compute` treats it
/// as an empty one — which naturally makes the whole capture `delta=append`
/// rather than needing a special case for "first call".
#[test]
fn test_read_without_as_returns_full_screen_and_view_name() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-read1", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "view-read1", "echo VIEW_MARKER_1"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-read1", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();

    let json = results[2].json();
    let view = json["view"].as_str().expect("view name present");
    assert!(!view.is_empty(), "minted view name must not be empty");
    assert_eq!(json["delta"], "append", "first call has no baseline");
    let output = json["output"].as_str().unwrap();
    assert!(
        output.contains("VIEW_MARKER_1"),
        "first call must contain the full screen: {output}"
    );
}

/// Verification criterion 2: threading the returned `view` name into a
/// second `read` returns a non-`none` delta that reflects the new content.
///
/// This deliberately does not assert `delta == "append"` specifically:
/// against a *real* tmux pane, the captured screen always ends in whatever
/// row the cursor currently sits on, which is inherently mutable (the next
/// keystroke or line of output rewrites it) — so whether two real captures
/// land on `append` or `diff` depends on exact terminal geometry/timing the
/// test does not control, not on a bug in `delta::compute`. The exact
/// append-vs-diff *selection logic* is pinned down deterministically with
/// synthetic strings in `delta.rs`'s unit tests instead; this test's job is
/// to prove `read` wires that logic up correctly against a real capture.
#[test]
fn test_read_with_view_reflects_only_new_content() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-append", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "view-append", "echo LINE_A_TOKEN"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-append", "--as", "va1", "--format", "json"]), // [2]
        TestStep::Tcb(&["send", "view-append", "echo LINE_B_TOKEN"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-append", "--as", "va1", "--format", "json"]), // [4]
    ]);

    for r in &results {
        r.assert_success();
    }

    let first = results[2].json();
    assert!(first["output"].as_str().unwrap().contains("LINE_A_TOKEN"));

    let second = results[4].json();
    assert_eq!(second["view"], "va1");
    assert_ne!(
        second["delta"], "none",
        "the pane changed since the baseline: {second}"
    );
    let output = second["output"].as_str().unwrap();
    assert!(
        output.contains("LINE_B_TOKEN"),
        "delta must contain the new content: {output}"
    );
}

/// Verification criterion 3: a screen whose new capture shares no
/// scroll/append relationship with the stored baseline falls back to
/// `delta=diff`. Forced by using a small `--lines` capture window and
/// pushing enough new output through the pane that the old baseline is
/// entirely scrolled out of that window by the second read.
#[test]
fn test_read_with_view_returns_diff_after_repaint() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-diff", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "view-diff", "echo BASELINE_TOKEN_XYZ"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "read",
            "view-diff",
            "--as",
            "vd1",
            "--lines",
            "8",
            "--format",
            "json",
        ]), // [2]
        TestStep::Tcb(&["send", "view-diff", "seq 1 60"]),
        TestStep::Sleep(400),
        TestStep::Tcb(&[
            "read",
            "view-diff",
            "--as",
            "vd1",
            "--lines",
            "8",
            "--format",
            "json",
        ]), // [4]
    ]);

    for r in &results {
        r.assert_success();
    }

    let first = results[2].json();
    assert!(
        first["output"]
            .as_str()
            .unwrap()
            .contains("BASELINE_TOKEN_XYZ")
    );

    let second = results[4].json();
    assert_eq!(
        second["delta"], "diff",
        "no scroll relationship survives a full repaint: {second}"
    );
    let output = second["output"].as_str().unwrap();
    // A unified diff legitimately still mentions evicted content, prefixed
    // `-` (removed) — that is not a bug, it is what makes it a diff rather
    // than an append. What must hold is that the new content is present.
    assert!(
        output.contains("60"),
        "diff must contain the new content: {output}"
    );
}

/// Verification criterion 4: `--full` returns the whole current screen and
/// resets the named view — proven by a follow-up plain read against the
/// same `--as` name reporting `delta=none` (nothing changed since the
/// `--full` call re-baselined it).
#[test]
fn test_read_full_resets_view() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-reset", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "view-reset", "echo RESET_TOKEN"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-reset", "--as", "vr1", "--format", "json"]), // [2]
        TestStep::Tcb(&[
            "read",
            "view-reset",
            "--as",
            "vr1",
            "--full",
            "--format",
            "json",
        ]), // [3]
        TestStep::Tcb(&["read", "view-reset", "--as", "vr1", "--format", "json"]), // [4]
    ]);

    for r in &results {
        r.assert_success();
    }

    let full = results[3].json();
    assert!(
        full["output"].as_str().unwrap().contains("RESET_TOKEN"),
        "--full must return the whole screen"
    );

    let after = results[4].json();
    assert_eq!(
        after["delta"], "none",
        "--full must have reset the stored baseline to what it just captured: {after}"
    );
    assert_eq!(after["output"], "");
}

/// Two `--as` names on the same pane must each delta against their own
/// baseline, unaffected by the other view's advancement.
#[test]
fn test_two_views_advance_independently() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-two", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "view-two", "echo TWO_VIEW_TOKEN"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-two", "--as", "va", "--format", "json"]), // [2]
        TestStep::Tcb(&["read", "view-two", "--as", "vb", "--format", "json"]), // [3]
        TestStep::Tcb(&["send", "view-two", "echo SECOND_TOKEN"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "view-two", "--as", "va", "--format", "json"]), // [5]
        TestStep::Tcb(&["read", "view-two", "--as", "vb", "--format", "json"]), // [6]
    ]);

    for r in &results {
        r.assert_success();
    }

    let via_a = results[5].json();
    let via_b = results[6].json();
    assert_ne!(via_a["delta"], "none");
    assert_ne!(via_b["delta"], "none");
    assert!(via_a["output"].as_str().unwrap().contains("SECOND_TOKEN"));
    assert!(
        via_b["output"].as_str().unwrap().contains("SECOND_TOKEN"),
        "view b must independently see the same new content: {via_b}"
    );
}

/// Under `--report`, `view` and `delta` are decision scalars and must stay
/// inline (not dropped like `output`, which is bulky).
#[test]
fn test_read_report_keeps_view_and_delta_inline() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "view-report", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "view-report", "echo REPORT_VIEW_TOKEN"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "--report",
            "read",
            "view-report",
            "--as",
            "vrep1",
            "--format",
            "json",
        ]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();

    let json = results[2].json();
    assert_eq!(json["view"], "vrep1", "view stays inline under --report");
    assert_eq!(json["delta"], "append", "delta stays inline under --report");
    assert!(
        json.get("output").is_none(),
        "output is bulky and must spill under --report: {json}"
    );
    assert!(json.get("report").is_some());
}
