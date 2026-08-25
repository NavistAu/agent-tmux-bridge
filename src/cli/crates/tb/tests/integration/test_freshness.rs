//! Look before you touch.
//!
//! Scope stops an agent reaching a pane in another window. It does nothing
//! about firing into a pane in your *own* window that you never looked at.
//! These tests are the regression for that half.

use crate::docker::*;

/// Mark `$PANE1` as `blind` under a *different* caller's anchor.
///
/// `tb mark` shows the marking caller the pane's screen and records that they
/// saw it, so a pane we marked ourselves is one we have looked at. To reach
/// the never-looked state the pane has to be put in front of us by someone
/// else — two agents sharing a window, one of whom marked it. Produces no
/// result of its own, so it never shifts result indices.
fn marked_by_someone_else() -> TestStep<'static> {
    TestStep::Shell(
        "TMUX_PANE=$PANE2_ID /usr/local/bin/tb mark blind --pane $PANE1 > /dev/null 2>&1",
    )
}

// --- the gate refuses a pane the caller has not seen ---

#[test]
fn run_refuses_a_pane_never_read() {
    let results = docker_test(&[
        marked_by_someone_else(),
        TestStep::Tcb(&["run", "blind", "echo hello"]),
    ]);
    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("have not read pane"),
        "should refuse for not having looked: {}",
        results[0].stderr
    );
}

#[test]
fn send_refuses_a_pane_never_read() {
    let results = docker_test(&[
        marked_by_someone_else(),
        TestStep::Tcb(&["send", "blind", "echo hello"]),
    ]);
    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("have not read pane"),
        "{}",
        results[0].stderr
    );
}

#[test]
fn signal_refuses_a_pane_never_read() {
    // C-c into the wrong pane kills the wrong job, so signalling is a write
    // like any other for the purposes of this gate.
    let results = docker_test(&[
        marked_by_someone_else(),
        TestStep::Tcb(&["signal", "blind", "C-c"]),
    ]);
    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("have not read pane"),
        "{}",
        results[0].stderr
    );
}

#[test]
fn the_refusal_names_the_remedy() {
    let results = docker_test(&[
        marked_by_someone_else(),
        TestStep::Tcb(&["run", "blind", "echo hello"]),
    ]);
    assert!(
        results[0].stderr.contains("tb read blind"),
        "should tell the caller exactly what to run: {}",
        results[0].stderr
    );
}

// --- --force opens reads on an unregistered pane, never writes ---

#[test]
fn force_no_longer_writes_to_an_unregistered_pane() {
    // `--force` was specced as an admin escape hatch (docs/PLANNING.md: "with
    // `--force` to override for admin use") and shipped as a global flag any
    // caller could set on any command. An agent picking its own raw `%N`
    // target is the shape that caused the incident.
    let results = docker_tb_test(&[
        &["run", "$PANE1", "echo hello", "--force"],
        &["send", "$PANE1", "echo hello", "--force"],
        &["signal", "$PANE1", "C-c", "--force"],
    ]);
    for (i, r) in results.iter().enumerate() {
        r.assert_failure();
        assert!(
            r.stderr.contains("has no codeword"),
            "command {i} must refuse an undesignated pane: {}",
            r.stderr
        );
    }
}

#[test]
fn force_still_reads_an_unregistered_pane() {
    // Inspecting an unregistered pane is how you work out what it is, and it
    // changes nothing. Only the write side is closed.
    let results = docker_tb_test(&[
        &["read", "$PANE1", "--force"],
        &["status", "$PANE1", "--force"],
    ]);
    results[0].assert_success();
    results[1].assert_success();
}

#[test]
fn the_undesignated_refusal_distinguishes_itself_from_the_look_gate() {
    // Two different problems with two different remedies: "you never looked"
    // is fixed by reading, "no codeword" is fixed by asking the user which
    // pane they mean. Collapsing them would send callers to the wrong fix.
    let results = docker_tb_test(&[&["run", "$PANE1", "echo hello", "--force"]]);
    let stderr = &results[0].stderr;
    assert!(stderr.contains("tb mark"), "{stderr}");
    assert!(
        !stderr.contains("have not read pane"),
        "should not be reported as a look-before-touch failure: {stderr}"
    );
}

#[test]
fn marking_a_pane_yourself_shows_you_its_screen() {
    // The reason `mark` → act needs no `tb read` between them: marking is the
    // moment the user points you at a pane, and it hands back what is on it.
    // If this ever stopped being level-0 output, the gate would be admitting
    // callers who had seen nothing.
    let results = docker_tb_test(&[
        &["mark", "seen", "--pane", "$PANE1"],
        &["run", "seen", "echo hello"],
    ]);
    results[0].assert_success();
    assert!(
        results[0].stdout.contains("screen="),
        "mark must show the pane it just took on: {}",
        results[0].stdout
    );
    results[1].assert_success();
}

// --- reading first admits the write ---

#[test]
fn read_then_run_succeeds() {
    let results = docker_tb_test(&[
        &["mark", "seer", "--pane", "$PANE1"],
        &["read", "seer"],
        &["run", "seer", "echo hello"],
    ]);
    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    assert!(results[2].stdout.contains("hello"), "{}", results[2].stdout);
}

#[test]
fn run_then_run_succeeds_without_an_intervening_read() {
    // `run` blocks to completion and returns the output, so the caller has
    // seen the pane's settled state. Demanding a separate `tb read` after
    // that would be theatre, and callers route around theatre.
    let results = docker_tb_test(&[
        &["mark", "seer", "--pane", "$PANE1"],
        &["read", "seer"],
        &["run", "seer", "echo first"],
        &["run", "seer", "echo second"],
    ]);
    results[2].assert_success();
    results[3].assert_success();
    assert!(
        results[3].stdout.contains("second"),
        "{}",
        results[3].stdout
    );
}

#[test]
fn read_then_send_then_submit_succeeds() {
    // `send --no-enter` advances its own view, so the `submit` that follows is
    // admitted with no extra read — the gate is invisible in the intended
    // sequence.
    let results = docker_tb_test(&[
        &["mark", "seer", "--pane", "$PANE1"],
        &["read", "seer"],
        &["send", "seer", "echo pending", "--no-enter"],
        &["submit", "seer"],
    ]);
    results[2].assert_success();
    results[3].assert_success();
}

// --- the pane moving between look and act ---

#[test]
fn write_refuses_when_the_pane_changed_since_the_read() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "drifter", "--pane", "$PANE1"]),
        TestStep::Tcb(&["read", "drifter"]),
        // Something else writes to the pane — the user typing, another
        // process, a log line arriving.
        TestStep::Shell("tmux send-keys -t $PANE1 'echo interloper' Enter"),
        TestStep::Sleep(700),
        TestStep::Tcb(&["run", "drifter", "echo mine"]),
    ]);
    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_failure();
    assert!(
        results[2].stderr.contains("has changed since you read it"),
        "should refuse on drift: {}",
        results[2].stderr
    );
}

#[test]
fn the_drift_refusal_carries_what_changed() {
    // The refusal re-informs rather than sending the caller back blind.
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "drifter", "--pane", "$PANE1"]),
        TestStep::Tcb(&["read", "drifter"]),
        TestStep::Shell("tmux send-keys -t $PANE1 'echo interloper' Enter"),
        TestStep::Sleep(700),
        TestStep::Tcb(&["run", "drifter", "echo mine"]),
    ]);
    assert!(
        results[2].stderr.contains("interloper"),
        "the delta must show what actually changed: {}",
        results[2].stderr
    );
}

#[test]
fn re_reading_clears_the_drift_refusal() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "drifter", "--pane", "$PANE1"]),
        TestStep::Tcb(&["read", "drifter"]),
        TestStep::Shell("tmux send-keys -t $PANE1 'echo interloper' Enter"),
        TestStep::Sleep(700),
        TestStep::Tcb(&["run", "drifter", "echo blocked"]),
        TestStep::Tcb(&["read", "drifter"]),
        TestStep::Tcb(&["run", "drifter", "echo allowed"]),
    ]);
    results[2].assert_failure();
    results[3].assert_success();
    results[4].assert_success();
    assert!(
        results[4].stdout.contains("allowed"),
        "{}",
        results[4].stdout
    );
}

#[test]
fn a_resize_between_look_and_act_is_not_drift() {
    // A pane resize — a sibling pane added or removed, the window re-tiled —
    // rewraps the same text onto different lines: every line is byte-different,
    // yet no new program output has arrived and the caller who read before the
    // resize has still seen every visible character. The write must be admitted,
    // not refused as drift. Fleet layout churn hits this constantly (`td`
    // adding or removing panes resizes their siblings), which would otherwise
    // trip the gate on every pane after each topology change.
    let long = "X".repeat(80);
    let send_long = format!("tmux send-keys -t $PANE1 'printf \"%s\\n\" {long}' Enter");
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "resizer", "--pane", "$PANE1"]),
        // One long line: wraps at PANE1's width (~59), rewraps when it narrows.
        TestStep::Shell(&send_long),
        TestStep::Sleep(700),
        TestStep::Tcb(&["read", "resizer"]),
        // Narrow PANE1 so the long line rewraps onto a different row count.
        TestStep::Shell("tmux resize-pane -t $PANE1 -x 30"),
        TestStep::Sleep(700),
        TestStep::Tcb(&["run", "resizer", "echo mine"]),
    ]);
    results[0].assert_success(); // mark
    results[1].assert_success(); // read
    results[2].assert_success(); // run — admitted despite the reflow
    assert!(
        results[2].stdout.contains("mine"),
        "a pure resize must not refuse the write: {}",
        results[2].stderr
    );
}

// --- a busy pane ---

#[test]
fn write_refuses_a_pane_that_is_still_moving() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "busy", "--pane", "$PANE1"]),
        TestStep::Tcb(&["read", "busy"]),
        // A pane redrawing continuously: two captures 120ms apart disagree.
        TestStep::Shell(
            "tmux send-keys -t $PANE1 'while true; do date +%s%N; sleep 0.05; done' Enter",
        ),
        TestStep::Sleep(700),
        TestStep::Tcb(&["run", "busy", "echo mine"]),
        TestStep::Shell("tmux send-keys -t $PANE1 C-c"),
    ]);
    results[2].assert_failure();
    let stderr = &results[2].stderr;
    assert!(
        stderr.contains("still changing") || stderr.contains("has changed since you read it"),
        "a moving pane must refuse a write: {stderr}"
    );
}

#[test]
fn signal_is_admitted_on_a_moving_pane() {
    // The one deliberate exception. A pane that will not stop moving is the
    // main reason to send C-c, so refusing there would disarm the command
    // exactly when it is needed.
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "busy", "--pane", "$PANE1"]),
        TestStep::Tcb(&["read", "busy"]),
        TestStep::Shell(
            "tmux send-keys -t $PANE1 'while true; do date +%s%N; sleep 0.05; done' Enter",
        ),
        TestStep::Sleep(700),
        TestStep::Tcb(&["signal", "busy", "C-c"]),
    ]);
    results[2].assert_success();
}

// --- one caller's look does not satisfy another's ---

#[test]
fn another_callers_read_does_not_count_as_yours() {
    // View files are keyed by tmux server and pane, not by caller. Without
    // the recorded anchor, agent A reading a pane would discharge agent B's
    // obligation to look — and B would fire into a pane it had never seen,
    // which is the entire failure being prevented.
    let results = docker_test(&[
        // A different caller (a different anchor pane in the same window)
        // marks and reads it. Its exit code is emitted as hand-built NDJSON so
        // the harness can assert the other caller genuinely succeeded — a
        // silently failed read would make this test pass for the wrong reason.
        TestStep::Shell(
            r#"TMUX_PANE=$PANE2_ID /usr/local/bin/tb mark shared --pane $PANE1 > /dev/null 2>&1
TMUX_PANE=$PANE2_ID /usr/local/bin/tb read shared > /dev/null 2>&1
printf '{"cmd_index":994,"stdout":"%s","stderr":"","exit_code":0,"elapsed_ms":0}\n' "$?""#,
        ),
        // We have still not looked.
        TestStep::Tcb(&["run", "shared", "echo mine"]),
    ]);
    assert_eq!(
        results[0].stdout.trim(),
        "0",
        "the other caller's read should itself have succeeded"
    );
    results[1].assert_failure();
    assert!(
        results[1].stderr.contains("have not read pane"),
        "another caller's view must not discharge yours: {}",
        results[1].stderr
    );
}
