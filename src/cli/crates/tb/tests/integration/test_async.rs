use crate::docker::*;

#[test]
fn test_await_blocks_until_completion() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-await-blk", "--pane", "$PANE1"]),
        TestStep::Shell(
            "HANDLE=$(/usr/local/bin/tb start test-await-blk 'sleep 2 && echo await_done')",
        ),
        TestStep::Tcb(&["await", "$HANDLE", "--timeout", "30", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    assert!(
        results[1].elapsed_ms >= 1000,
        "await should block for at least 1s, took {}ms",
        results[1].elapsed_ms
    );

    // RunResponse's status is suppressed when it equals "completed" (spec's
    // run-family gate — see output.rs's status-field-family comment), so a
    // normal completion carries no status field; exit_code/diff are what a
    // caller branches on.
    let json = results[1].json();
    assert!(json.get("status").is_none(), "status hidden when completed");
    assert_eq!(json["exit_code"], 0);
    let diff = json["diff"]
        .as_str()
        .expect("completed await should have diff");
    assert!(
        diff.contains("await_done"),
        "diff should contain await_done, got: {diff}"
    );
}

#[test]
fn test_await_already_completed() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-await-cached", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start test-await-cached 'echo cached_result')"),
        // Wait for completion
        TestStep::Sleep(5000),
        // First poll seeds snapshot
        TestStep::Shell("/usr/local/bin/tb poll $HANDLE > /dev/null 2>&1"),
        TestStep::Sleep(200),
        // Second poll detects completion
        TestStep::Shell("/usr/local/bin/tb poll $HANDLE > /dev/null 2>&1"),
        // Await should return quickly with cached result
        TestStep::Tcb(&["await", "$HANDLE", "--timeout", "30", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    assert_eq!(json["exit_code"], 0);
    assert!(
        json["diff"].as_str().is_some(),
        "completed await should have diff"
    );

    assert!(
        results[1].elapsed_ms < 25000,
        "await on completed command should return quickly, took {}ms",
        results[1].elapsed_ms
    );
}

/// Python one-liner: spawns a daemon thread that rewrites one line in
/// place every 30ms (a spinner), independent of the REPL prompt. Shared by
/// the animated-pane poll tests below (tranche B, task 4).
fn animate_oneliner() -> &'static str {
    "import sys,time,threading,itertools; threading.Thread(target=lambda: [(sys.stdout.write('\\rspin:%d  ' % n), sys.stdout.flush(), time.sleep(0.03)) for n in itertools.count()], daemon=True).start()"
}

#[test]
fn test_poll_on_animated_pane_reaches_completed() {
    // Tranche B, task 4: `poll_handle`'s `Diff`-strategy arm used to compare
    // `current` against `last_poll_snapshot` for exact equality, so an
    // animated pane's spinner line kept it "running" forever. Put a REPL
    // (python3) in the pane so `tb start` picks the `Diff` strategy (no
    // exit-code detector), start a background spinner, then poll repeatedly
    // — each poll contributes one sample to `Handle::poll_samples`, and once
    // enough history accumulates the spinner line is classified volatile
    // and excluded, so the (static) rest of the screen reads as stable.
    let start_cmd = format!(
        "HANDLE=$(/usr/local/bin/tb start poll-anim \"{}\")",
        animate_oneliner()
    );

    let results = docker_test(&[
        TestStep::Tcb(&["mark", "poll-anim", "--pane", "$PANE1"]),
        // Re-read after the pane changes, or the look-before-touch gate
        // refuses the `tb start` below and `$HANDLE` comes back empty.
        TestStep::Shell(
            "tmux send-keys -t $PANE1 'python3' Enter; sleep 0.8; /usr/local/bin/tb read poll-anim > /dev/null",
        ),
        TestStep::Sleep(800),
        TestStep::Shell(&start_cmd),
        TestStep::Sleep(300),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
        TestStep::Sleep(100),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
        TestStep::Sleep(100),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
        TestStep::Sleep(100),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
        TestStep::Sleep(100),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
        TestStep::Sleep(100),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
    ]);

    results[0].assert_success();
    for r in &results[1..] {
        r.assert_success();
    }

    let last = results.last().unwrap().json();
    assert_eq!(
        last["status"], "completed",
        "Diff-strategy handle against an animated pane must eventually reach \
         completed rather than staying running forever: {last}"
    );
    assert_eq!(last["stabilized"], true);
}

#[test]
fn test_poll_reports_stabilized_true_before_completion() {
    // Tranche B, task 4: `poll.rs`'s `stabilized` field used to capture the
    // pane twice 50ms apart and report `a == b`, which an animated pane
    // never satisfies. This is a *separate* self-contained check from
    // `poll_handle`'s cross-call completion detection above, so it can
    // report `stabilized: true` on the very first poll (its own burst has
    // enough samples to classify the spinner volatile) even while `status`
    // is still "running" (cross-call history hasn't accumulated yet).
    let start_cmd = format!(
        "HANDLE=$(/usr/local/bin/tb start poll-stab \"{}\")",
        animate_oneliner()
    );

    let results = docker_test(&[
        TestStep::Tcb(&["mark", "poll-stab", "--pane", "$PANE1"]),
        // Re-read after the pane changes, or the look-before-touch gate
        // refuses the `tb start` below and `$HANDLE` comes back empty.
        TestStep::Shell(
            "tmux send-keys -t $PANE1 'python3' Enter; sleep 0.8; /usr/local/bin/tb read poll-stab > /dev/null",
        ),
        TestStep::Sleep(800),
        TestStep::Shell(&start_cmd),
        TestStep::Sleep(300),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    assert_eq!(
        json["stabilized"], true,
        "stabilized should reflect the static rest of the screen even \
         though the spinner line is still changing: {json}"
    );
}

#[test]
fn test_cancel_running_command() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-cancel-run", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start test-cancel-run 'sleep 60')"),
        TestStep::Sleep(500),
        TestStep::Tcb(&["cancel", "$HANDLE", "--format", "json"]),
        TestStep::Tcb(&["poll", "$HANDLE", "--format", "json"]),
    ]);

    results[0].assert_success();
    // cancel — CancelResponse reports status unconditionally (every producer
    // is genuine state, unlike run/await's constant-vs-variable split).
    results[1].assert_success();
    let cancel_json = results[1].json();
    assert_eq!(cancel_json["status"], "cancelled");
    assert!(
        cancel_json.get("diff").is_some(),
        "cancel should have diff field"
    );

    // poll after cancel — PollResponse also reports status unconditionally.
    results[2].assert_success();
    let poll_json = results[2].json();
    assert_eq!(poll_json["status"], "cancelled");
}

#[test]
fn test_async_reports_exit_code() {
    // Verify that await on a failed command surfaces exit_code in the response.
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "async-rc", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start async-rc 'false')"),
        TestStep::Tcb(&["await", "$HANDLE", "--timeout", "30", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    assert!(
        json.get("exit_code").is_some(),
        "await result should include exit_code"
    );
    assert_ne!(json["exit_code"], 0, "`false` exits non-zero");
}

#[test]
fn test_cancel_nonexistent_handle() {
    let results = docker_tb_test(&[&["cancel", "nonexistent-handle-99999"]]);

    results[0].assert_failure();
    let stderr = &results[0].stderr;
    assert!(
        stderr.to_lowercase().contains("not found") || stderr.to_lowercase().contains("error"),
        "should report error for nonexistent handle, got: {stderr}"
    );
}

#[test]
fn test_run_still_works_after_refactor() {
    let results = docker_tb_test(&[
        &["mark", "test-run-compat", "--pane", "$PANE1"],
        &[
            "run",
            "test-run-compat",
            "echo compat_check",
            "--format",
            "json",
        ],
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    // `run`'s status is hardcoded "completed" and hidden by the value-gate
    // (spec verification criterion 1: level 0 is exit_code + diff only).
    assert!(
        json.get("status").is_none(),
        "status hidden (always completed)"
    );
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("compat_check"),
        "diff should contain compat_check, got: {diff}"
    );
    assert!(json.get("before").is_none(), "before omitted by default");
    assert!(json.get("after").is_none(), "after omitted by default");
    assert!(json.get("elapsed").is_none(), "elapsed is level-3 only");
    assert_eq!(json["exit_code"], 0, "echo succeeds -> exit_code 0");
    assert!(
        json.get("command").is_none(),
        "no command echo (caller supplied it)"
    );
    assert!(json.get("pane").is_none(), "no pane object below level 3");
}
