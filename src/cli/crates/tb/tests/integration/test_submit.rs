use crate::docker::*;
use crate::test_agent_pane::write_agent_fixture_for_pane1;

/// A typed-but-unsubmitted command reports `submitted` once `tb submit`
/// fires the Enter, and the command actually runs (its output shows up on
/// a follow-up read).
#[test]
fn test_submit_typed_but_unsubmitted_reports_submitted_and_command_runs() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "submit-basic", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "send",
            "submit-basic",
            "echo SUBMIT_BASIC_TOKEN",
            "--no-enter",
            "--as",
            "sb1",
            "--format",
            "json",
        ]), // [1]
        TestStep::Tcb(&["submit", "submit-basic", "--as", "sb1", "--format", "json"]), // [2]
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "submit-basic", "--lines", "10", "--format", "json"]), // [3]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    results[3].assert_success();

    let send_json = results[1].json();
    assert_eq!(send_json["status"], "sent");
    assert!(
        send_json.get("submit_status").is_none(),
        "--no-enter must not run the submit check: {send_json}"
    );

    let submit_json = results[2].json();
    assert_eq!(submit_json["status"], "submitted");

    let read_json = results[3].json();
    let output = read_json["output"].as_str().unwrap();
    assert!(
        output.contains("SUBMIT_BASIC_TOKEN"),
        "the command must have actually run: {output}"
    );
}

/// `tb submit` with nothing pending — a fresh view with no prior `send`
/// under it — reports `unclear`, not `not_submitted`. The tri-state's own
/// definition names "no pending_text to look for" as an `unclear` cause;
/// reporting `not_submitted` would falsely imply a check was actually
/// performed and failed, when nothing was checked at all.
#[test]
fn test_submit_with_nothing_pending_reports_unclear() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "submit-empty", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "submit",
            "submit-empty",
            "--as",
            "empty1",
            "--format",
            "json",
        ]), // [1]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["status"], "unclear");
}

/// `tb send` end to end (no `--no-enter`) still submits on a normal shell
/// pane, and now also reports the composed submit verdict.
#[test]
fn test_send_end_to_end_still_submits() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "submit-e2e", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "send",
            "submit-e2e",
            "echo SUBMIT_E2E_TOKEN",
            "--format",
            "json",
        ]), // [1]
        TestStep::Sleep(300),
        TestStep::Tcb(&["read", "submit-e2e", "--lines", "10", "--format", "json"]), // [2]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();

    let send_json = results[1].json();
    assert_eq!(send_json["status"], "sent");
    assert_eq!(send_json["submit_status"], "submitted");

    let read_json = results[2].json();
    assert!(
        read_json["output"]
            .as_str()
            .unwrap()
            .contains("SUBMIT_E2E_TOKEN")
    );
}

/// `tb send --no-enter` leaves text unsubmitted (no `submit_status`, and the
/// command has not run yet); a following `tb submit` on the same view then
/// submits it, and only then does the command's output appear.
#[test]
fn test_send_no_enter_then_submit_submits() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "submit-noenter", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "send",
            "submit-noenter",
            "echo NOENTER_TOKEN",
            "--no-enter",
            "--as",
            "ne1",
            "--format",
            "json",
        ]), // [1]
        TestStep::Tcb(&[
            "read",
            "submit-noenter",
            "--lines",
            "10",
            "--format",
            "json",
        ]), // [2] — command must not have run yet
        TestStep::Tcb(&[
            "submit",
            "submit-noenter",
            "--as",
            "ne1",
            "--format",
            "json",
        ]), // [3]
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "read",
            "submit-noenter",
            "--lines",
            "10",
            "--format",
            "json",
        ]), // [4] — command has now run
    ]);

    for r in &results {
        r.assert_success();
    }

    let send_json = results[1].json();
    assert!(send_json.get("submit_status").is_none());

    // The typed text sits on the prompt line, but `echo`'s own bare output
    // line ("NOENTER_TOKEN" with no "echo " prefix) does not exist yet.
    let before_output = results[2].json();
    let before_text = before_output["output"].as_str().unwrap();
    assert!(
        !before_text.contains("\nNOENTER_TOKEN\n") && !before_text.ends_with("NOENTER_TOKEN"),
        "the command must not have run before submit: {before_text}"
    );

    let submit_json = results[3].json();
    assert_eq!(submit_json["status"], "submitted");

    let after_output = results[4].json();
    assert!(
        after_output["output"]
            .as_str()
            .unwrap()
            .contains("NOENTER_TOKEN"),
        "the command must have run after submit: {after_output}"
    );
}

/// The view baseline `send` leaves behind is the post-send screen (text
/// already sitting in the pane), not the pre-send one — proven indirectly:
/// a `read` against the same view immediately after a `send --no-enter`
/// sees `delta=none`, because nothing changed the pane between `send`'s own
/// post-send capture and this read (no Enter fired yet). Against the old
/// pre-send baseline, this read would have seen the typed text itself as a
/// new (non-`none`) delta.
#[test]
fn test_view_baseline_after_send_is_post_send_screen() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "postsend-view", "--pane", "$PANE1"]),
        TestStep::Tcb(&["read", "postsend-view", "--as", "pv1", "--format", "json"]), // [1]
        TestStep::Tcb(&[
            "send",
            "postsend-view",
            "echo POSTSEND_VIEW_TOKEN",
            "--no-enter",
            "--as",
            "pv1",
            "--format",
            "json",
        ]), // [2]
        TestStep::Tcb(&["read", "postsend-view", "--as", "pv1", "--format", "json"]), // [3]
    ]);

    for r in &results {
        r.assert_success();
    }

    let json = results[3].json();
    assert_eq!(
        json["delta"], "none",
        "the view's baseline after send must already be the post-send \
         screen (the typed text included) — a `none` delta here proves it, \
         since nothing has changed the pane since: {json}"
    );
    assert_eq!(json["output"], "");
}

/// `submit` is guarded on agent panes, same as `send`/`read`/`run`/
/// `start`/`watch`.
#[test]
fn test_submit_refuses_on_agent_pane_without_force() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "submit-agent-pane", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&["submit", "submit-agent-pane", "--timeout", "2"]), // [1]
    ]);

    results[0].assert_success();
    results[1].assert_failure();
    let stderr = &results[1].stderr;
    assert!(stderr.contains("peer-1"), "{stderr}");
    assert!(stderr.contains("--force"), "{stderr}");
}
