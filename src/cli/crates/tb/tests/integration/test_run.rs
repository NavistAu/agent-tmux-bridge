use crate::docker::*;

#[test]
fn test_run_echo() {
    let results = docker_tb_test(&[
        &["mark", "test-run-echo", "--pane", "$PANE1"],
        &[
            "run",
            "test-run-echo",
            "echo hello_world",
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
    let diff = json["diff"].as_str().expect("should have diff field");
    assert!(
        diff.contains("hello_world"),
        "diff should contain hello_world, got: {diff}"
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
    assert!(
        json.get("redacted").is_none(),
        "redacted suppressed when zero"
    );
}

#[test]
fn test_run_text_level0_is_exit_code_and_diff_only() {
    // Criterion 1, in the default (text) format: `exit_code=…` then a blank
    // line then the bare diff — nothing else.
    let results = docker_tb_test(&[
        &["mark", "test-run-text", "--pane", "$PANE1"],
        &["run", "test-run-text", "false"],
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let stdout = &results[1].stdout;
    let mut lines = stdout.lines();
    assert_eq!(lines.next(), Some("exit_code=1"));
    assert_eq!(
        lines.next(),
        Some(""),
        "blank line separates scalars from the body"
    );
    assert!(!stdout.contains("status="), "status must not appear");
    assert!(!stdout.contains("command="), "no command echo");
    assert!(!stdout.contains("elapsed="), "no elapsed below level 3");
}

#[test]
fn test_run_multiline_output() {
    let results = docker_tb_test(&[
        &["mark", "test-run-ml", "--pane", "$PANE1"],
        &[
            "run",
            "test-run-ml",
            "printf 'line1\\nline2\\nline3\\n'",
            "--format",
            "json",
        ],
    ]);

    results[1].assert_success();
    let json = results[1].json();
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("line1"),
        "diff should contain line1, got: {diff}"
    );
    assert!(
        diff.contains("line2"),
        "diff should contain line2, got: {diff}"
    );
    assert!(
        diff.contains("line3"),
        "diff should contain line3, got: {diff}"
    );
}

#[test]
fn test_run_against_animated_tui_completes() {
    // Tranche B, task 4: `run_command`'s repl/tui/unknown path
    // (`wait_for_stabilization`) must tolerate a line that changes on its
    // own cadence (spinner, elapsed-time counter) rather than waiting for
    // exact screen equality forever. Put a REPL (python3) in the pane so
    // `run_command` takes that path, then have it spawn a background
    // thread that rewrites one line in place every 30ms — everything else
    // on screen goes static almost immediately. Before this fix, `tb run`
    // here can only time out.
    let animate = "import sys,time,threading,itertools; threading.Thread(target=lambda: [(sys.stdout.write('\\rspin:%d  ' % n), sys.stdout.flush(), time.sleep(0.03)) for n in itertools.count()], daemon=True).start()";

    let results = docker_test(&[
        TestStep::Tcb(&["mark", "run-anim", "--pane", "$PANE1"]),
        // The pane changes out from under the mark, so the look-before-touch
        // gate would refuse the write below. Re-read inside this Shell step
        // rather than as a Tcb step, so no result indices shift.
        TestStep::Shell(
            "tmux send-keys -t $PANE1 'python3' Enter; sleep 0.8; /usr/local/bin/tb read run-anim > /dev/null",
        ),
        TestStep::Sleep(800),
        TestStep::Tcb(&[
            "run",
            "run-anim",
            animate,
            "--timeout",
            "5",
            "--format",
            "json",
            "-vvv",
        ]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    // Judge the response's own `elapsed` (capture + stabilize), not the wall
    // time of the whole `tb` process: that also pays for redaction, whose
    // gitleaks regex set takes ~3s to compile in a debug build.
    let json = results[1].json();
    let elapsed_s: f64 = json["elapsed"]
        .as_str()
        .and_then(|e| e.trim_end_matches('s').parse().ok())
        .expect("-vvv should report elapsed");
    assert!(
        elapsed_s < 4.0,
        "should stabilize well before the 5s timeout, took {elapsed_s}s"
    );

    let diff = json["diff"].as_str().expect("should have diff field");
    assert!(
        diff.contains("spin:"),
        "diff should contain the animated line, got: {diff}"
    );
}

#[test]
fn test_run_refuses_unregistered_pane() {
    let results = docker_tb_test(&[&["run", "nonexistent-pane", "echo hi"]]);

    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("not registered") || results[0].stderr.contains("not found"),
        "should reject unregistered pane, got: {}",
        results[0].stderr
    );
}

#[test]
fn test_run_reports_failure_exit_code() {
    let results = docker_tb_test(&[
        &["mark", "rc-fail", "--pane", "$PANE1"],
        &["run", "rc-fail", "false", "--format", "json"],
    ]);
    results[1].assert_success(); // tb itself succeeds; the command failed
    let json = results[1].json();
    assert_eq!(json["exit_code"], 1, "`false` exits 1");
    let diff = json["diff"].as_str().unwrap();
    assert!(
        !diff.contains("TB_EXIT"),
        "sentinel must be stripped from diff, got: {diff}"
    );
}

#[test]
fn test_run_verbose_includes_before_after() {
    // Criterion 6: `tb --verbose run …` (boolean form) matches level 2.
    let results = docker_tb_test(&[
        &["mark", "rc-verbose", "--pane", "$PANE1"],
        &["--verbose", "run", "rc-verbose", "true", "--format", "json"],
    ]);
    results[1].assert_success();
    let json = results[1].json();
    assert!(json.get("before").is_some(), "verbose includes before");
    assert!(json.get("after").is_some(), "verbose includes after");
    assert_eq!(json["exit_code"], 0);
}

#[test]
fn test_run_dash_vv_matches_verbose() {
    // The repeatable `-v` count form reaches the same level-2 shape as the
    // boolean `--verbose` compatibility flag.
    let results = docker_tb_test(&[
        &["mark", "rc-vv", "--pane", "$PANE1"],
        &["run", "rc-vv", "true", "-vv", "--format", "json"],
    ]);
    results[1].assert_success();
    let json = results[1].json();
    assert!(json.get("before").is_some(), "-vv includes before");
    assert!(json.get("after").is_some(), "-vv includes after");
}

#[test]
fn test_run_redacted_visible_when_nonzero() {
    // Criterion 7: a stored secret in command output still reports a nonzero
    // `redacted` at level 0.
    let results = docker_test(&[
        TestStep::StartVault,
        TestStep::Tcb(&["mark", "rc-redact", "--pane", "$PANE1"]),
        TestStep::Shell(
            "echo topsecretval | /usr/local/bin/tb vault store runsecret --pane rc-redact > /dev/null",
        ),
        TestStep::Tcb(&["run", "rc-redact", "echo topsecretval", "--format", "json"]),
        TestStep::StopVault,
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    let redacted = json["redacted"]
        .as_i64()
        .expect("redacted present and nonzero");
    assert!(redacted > 0, "redacted should be nonzero: {json}");
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("REDACTED"),
        "diff should show the redaction marker: {diff}"
    );
    assert!(
        !diff.contains("topsecretval"),
        "diff must not leak the secret: {diff}"
    );
}
