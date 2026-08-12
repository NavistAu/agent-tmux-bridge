use crate::docker::*;
use crate::test_agent_pane::write_agent_fixture_for_pane1;

/// Python one-liner spawning a daemon thread that rewrites one line in
/// place every 30ms (a spinner) — the case exact-equality stability checks
/// cannot handle. Mirrors `test_async.rs`'s `animate_oneliner`.
fn animate_oneliner() -> &'static str {
    "import sys,time,threading,itertools; threading.Thread(target=lambda: [(sys.stdout.write('\\rspin:%d  ' % n), sys.stdout.flush(), time.sleep(0.03)) for n in itertools.count()], daemon=True).start()"
}

/// Verification criterion 6: `--until` returns once the pattern appears,
/// and the `elapsed_ms` lower bound proves it did not return before.
///
/// The marker is deliberately split across two adjacent shell-quoted
/// strings (`printf 'Fini''shed\n'`) so the literal text "Finished" never
/// appears in the *typed/echoed command line itself* — only in the actual
/// `printf` output a second later. Without this split, the regex would
/// match the echoed command instantly, defeating the "not before" check.
#[test]
fn test_watch_until_returns_when_pattern_appears_and_not_before() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "until-pane", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "until-pane", "sleep 1 && printf 'Fini''shed\\n'"]),
        TestStep::Tcb(&[
            "watch",
            "until-pane",
            "--until",
            "Finished",
            "--timeout",
            "5",
            "--format",
            "json",
        ]), // [2]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    // Tranche F: `send` now composes `submit` (transmit Enter, then block
    // until the pane settles) before it returns, so part of the `sleep 1`
    // may already have elapsed *inside* the `send` call itself, not only
    // during the following `watch` call. Checking `watch`'s own
    // `elapsed_ms` in isolation would then flake — check the combined
    // wall-clock time across both calls instead, which is what actually
    // proves the pattern could not have appeared before ~1s regardless of
    // how that time split between the two.
    let total_elapsed = results[1].elapsed_ms + results[2].elapsed_ms;
    assert!(
        total_elapsed >= 800,
        "must not return before the pattern actually appears (~1s later), took {}ms total (send={}ms, watch={}ms)",
        total_elapsed,
        results[1].elapsed_ms,
        results[2].elapsed_ms
    );
    assert!(
        results[2].elapsed_ms < 4500,
        "must return once the pattern fires, well before the 5s timeout, took {}ms",
        results[2].elapsed_ms
    );

    let json = results[2].json();
    assert_eq!(json["matched"], "Finished");
}

/// The matched line is reported verbatim. Same split-marker trick as above
/// so the matched line is the `printf` output, not the echoed command.
#[test]
fn test_watch_until_reports_matched_line() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "matched-pane", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "matched-pane", "printf 'WATCH_MATCH_''TOKEN\\n'"]),
        TestStep::Tcb(&[
            "watch",
            "matched-pane",
            "--until",
            "WATCH_MATCH_TOKEN",
            "--timeout",
            "5",
            "--format",
            "json",
        ]), // [2]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    let json = results[2].json();
    assert_eq!(json["matched"], "WATCH_MATCH_TOKEN");
}

/// Verification criterion 7: `--idle` on an animated pane returns instead
/// of timing out — the case exact-equality comparison cannot handle.
#[test]
fn test_watch_idle_returns_on_animated_pane() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "idle-pane", "--pane", "$PANE1"]),
        // Re-read after the pane changes, or the look-before-touch gate
        // refuses the `send` below. Folded into the Shell step so no result
        // indices shift.
        TestStep::Shell(
            "tmux send-keys -t $PANE1 'python3' Enter; sleep 0.8; /usr/local/bin/tb read idle-pane > /dev/null",
        ),
        TestStep::Sleep(800),
        TestStep::Tcb(&["send", "idle-pane", animate_oneliner()]),
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "watch",
            "idle-pane",
            "--idle",
            "500",
            "--timeout",
            "5",
            "--format",
            "json",
        ]), // [2]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    assert!(
        results[2].elapsed_ms < 4500,
        "must return via the idle predicate rather than timing out, took {}ms",
        results[2].elapsed_ms
    );

    let json = results[2].json();
    let output = json["output"].as_str().unwrap();
    assert!(
        output.contains("spin"),
        "the volatile spinner line must still appear in the delta — only the \
         predicate ignores it, not the reported content: {output}"
    );
}

/// Verification criterion 9 (docker half): a timeout is an error, and the
/// view it was reading is left untouched — proven by having the pane change
/// again *during* the timed-out wait, then confirming a follow-up `read`
/// against the same `--as` name still sees that change as new (i.e. the
/// timed-out `watch` never advanced the baseline past it).
#[test]
fn test_watch_timeout_errors_and_leaves_view_untouched() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "timeout-pane", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "timeout-pane", "echo TIMEOUT_BASELINE"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "read",
            "timeout-pane",
            "--as",
            "vtimeout",
            "--format",
            "json",
        ]), // [2]
        TestStep::Tcb(&["send", "timeout-pane", "(sleep 1; echo MID_WATCH_CHANGE) &"]),
        TestStep::Sleep(200),
        TestStep::Tcb(&[
            "watch",
            "timeout-pane",
            "--as",
            "vtimeout",
            "--until",
            "NEVER_APPEARS_XYZ_TOKEN",
            "--timeout",
            "3",
        ]), // [4] — expected to time out (error)
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "read",
            "timeout-pane",
            "--as",
            "vtimeout",
            "--format",
            "json",
        ]), // [5]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    results[3].assert_success();
    results[4].assert_failure();

    results[5].assert_success();
    let json = results[5].json();
    let output = json["output"].as_str().unwrap();
    assert!(
        output.contains("MID_WATCH_CHANGE"),
        "the timed-out watch must not have advanced the view past the mid-wait \
         change — a retry should still see it as new: {output}"
    );
}

/// Verification criterion (default): neither `--until` nor `--idle` given
/// defaults to `--idle 500`.
#[test]
fn test_watch_defaults_to_idle_500_when_no_predicate() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "default-pane", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "default-pane", "echo DEFAULT_IDLE_TOKEN"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "watch",
            "default-pane",
            "--timeout",
            "5",
            "--format",
            "json",
        ]), // [2]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    assert!(
        results[2].elapsed_ms < 4500,
        "a static pane should settle well before the 5s timeout via the \
         default idle predicate, took {}ms",
        results[2].elapsed_ms
    );

    let json = results[2].json();
    assert!(
        json["output"]
            .as_str()
            .unwrap()
            .contains("DEFAULT_IDLE_TOKEN")
    );
}

/// `watch` returns a delta against an existing view, not a full re-dump of
/// the screen. Does not assert the old baseline content is entirely absent
/// from the delta — a `diff`-labelled result legitimately still mentions
/// evicted content as removed/context lines (see `test_read.rs`'s
/// `test_read_with_view_reflects_only_new_content` for the full rationale);
/// what must hold is that the new content is present.
#[test]
fn test_watch_returns_delta_not_full_screen_with_existing_view() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "watch-delta-pane", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "watch-delta-pane", "echo WATCH_DELTA_BASELINE"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "read",
            "watch-delta-pane",
            "--as",
            "vwd",
            "--format",
            "json",
        ]), // [2]
        TestStep::Tcb(&["send", "watch-delta-pane", "echo WATCH_DELTA_NEW"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&[
            "watch",
            "watch-delta-pane",
            "--as",
            "vwd",
            "--timeout",
            "5",
            "--format",
            "json",
        ]), // [4]
    ]);

    for r in &results {
        r.assert_success();
    }

    let json = results[4].json();
    assert_ne!(json["delta"], "none");
    let output = json["output"].as_str().unwrap();
    assert!(output.contains("WATCH_DELTA_NEW"), "{output}");
}

/// `watch` is the fifth guarded call site (spec: send/read/run/start/watch)
/// — refused on an agent pane without `--force`.
#[test]
fn test_watch_refuses_on_agent_pane_without_force() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&["watch", "agent-pane", "--timeout", "2"]), // [1]
    ]);

    results[0].assert_success();
    results[1].assert_failure();
    let stderr = &results[1].stderr;
    assert!(stderr.contains("peer-1"), "{stderr}");
    assert!(stderr.contains("SendMessage"), "{stderr}");
    assert!(stderr.contains("--force"), "{stderr}");
}

/// `--force` bypasses the guard on `watch` the same as the other four
/// guarded commands.
#[test]
fn test_watch_force_bypasses_guard() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "agent-pane2", "--pane", "$PANE1"]), // [0]
        write_agent_fixture_for_pane1(),
        TestStep::Tcb(&[
            "watch",
            "agent-pane2",
            "--idle",
            "500",
            "--timeout",
            "5",
            "--force",
            "--format",
            "json",
        ]), // [1]
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["peer"], "peer-1");
}
