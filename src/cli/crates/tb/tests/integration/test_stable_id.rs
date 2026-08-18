use crate::docker::*;

/// `tb list` should expose both `id` (coordinate, for display) and
/// `stable_id` (%N form, for identity). `id` is a level-3 field now, so it
/// must be requested with `-vvv`.
#[test]
fn test_list_exposes_stable_id() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "lister", "--pane", "$PANE1"]),
        TestStep::Tcb(&["list", "-vvv", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    let panes = json["panes"].as_array().unwrap();
    let marked = panes
        .iter()
        .find(|p| p["name"] == "lister")
        .expect("marked pane should be in list");

    let stable_id = marked["stable_id"]
        .as_str()
        .expect("stable_id field must be present");
    assert!(
        stable_id.starts_with('%'),
        "stable_id should be %N form, got: {stable_id}"
    );
    assert!(
        stable_id[1..].chars().all(|c| c.is_ascii_digit()),
        "stable_id should be %<digits>, got: {stable_id}"
    );

    let coord = marked["id"].as_str().unwrap();
    assert!(
        coord.contains(':') && coord.contains('.'),
        "id should be coordinate form, got: {coord}"
    );
}

/// `tb mark` should report the `%N` pane id, not the coordinate — scripts
/// get a stable handle they can replay. `pane_id` is never surfaced by
/// `MarkResponse::Render` at any level (spec: level 0 is `status`/`name`
/// only, and there is no level-3 rung for this response), so it is only
/// reachable via `--report`'s full spill.
#[test]
fn test_mark_response_uses_stable_id() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "marker", "--pane", "$PANE1", "--format", "json"]),
        // Confirm pane_id is absent from the ordinary Render'd response.
        TestStep::Tcb(&["unmark", "marker"]),
        TestStep::Tcb(&[
            "--report", "mark", "marker", "--pane", "$PANE1", "--format", "json",
        ]),
        TestStep::Shell(
            r#"REPORT=$(/usr/local/bin/tb --report --format json mark marker2 --pane "$PANE2" | jq -r .report)
printf '{"cmd_index":996,"stdout":%s,"stderr":"","exit_code":0,"elapsed_ms":0}\n' "$(cat "$REPORT" | jq -Rs .)""#,
        ),
    ]);

    results[0].assert_success();
    let json = results[0].json();
    assert!(
        json.get("pane_id").is_none(),
        "pane_id never surfaces via Render"
    );

    results[2].assert_success();
    let inline = results[2].json();
    assert!(
        inline.get("pane_id").is_none(),
        "pane_id stays out of the inline --report summary too"
    );

    let spilled = results[3].json();
    let pane_id = spilled["pane_id"].as_str().unwrap();
    assert!(
        pane_id.starts_with('%'),
        "spilled mark response pane_id should be %N form, got: {pane_id}"
    );
}

/// Starting a handle on a pane, then killing another pane so that the
/// target's `session:window.pane` coordinate shifts, must still let
/// `tb await` target the original pane. Proves the handle is keyed on
/// the stable `%N` id.
#[test]
fn test_handle_survives_pane_index_shift() {
    let results = docker_test(&[
        // Add a third pane so killing pane 0 shifts the others.
        TestStep::Shell("tmux split-window -t test:0 -h"),
        TestStep::Sleep(500),
        // Mark the middle pane (test:0.1) and start a command on it.
        TestStep::Tcb(&["mark", "shifter", "--pane", "$PANE2"]),
        // tb start's text output is the bare handle (spec §3) — no `jq` needed.
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start shifter 'sleep 3 && echo survived')"),
        // Kill pane 0 — now the command's pane shifts from test:0.1 to test:0.0.
        TestStep::Shell("tmux kill-pane -t test:0.0"),
        TestStep::Sleep(500),
        // Await uses the stable %N — should still find the pane.
        TestStep::Tcb(&["await", "$HANDLE", "--timeout", "10", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    // run-family status is hidden when "completed" (spec's status-gate).
    assert!(json.get("status").is_none(), "status hidden when completed");
    let diff = json["diff"].as_str().unwrap();
    assert!(
        diff.contains("survived"),
        "diff should contain 'survived': {diff}"
    );
}

/// Killing the tmux server resets all `%N` ids. Any handle persisted on
/// disk becomes meaningless. Loading such a handle must fail cleanly
/// (not silently hit the wrong pane) and the stale file must be purged.
#[test]
fn test_handle_invalidated_by_server_restart() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "restart-target", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start restart-target 'sleep 60')"),
        // Kill the tmux server and start a new one. New server => fresh %N counter.
        TestStep::Shell("tmux kill-server 2>/dev/null || true"),
        TestStep::Sleep(500),
        TestStep::Shell("tmux new-session -d -s test -x 120 -y 40"),
        TestStep::Sleep(500),
        // Poll the old handle — must report HandleNotFound, not hit a new pane.
        TestStep::Tcb(&["poll", "$HANDLE"]),
        // Handle file should be gone after the failed load. Emitted as a
        // hand-built NDJSON line (see docker.rs) so raw `ls` output doesn't
        // corrupt the harness's NDJSON stream.
        TestStep::Shell(
            r#"COUNT=$(ls /tmp/tb-handles/ 2>/dev/null | wc -l | tr -d ' ')
printf '{"cmd_index":998,"stdout":"%s","stderr":"","exit_code":0,"elapsed_ms":0}\n' "$COUNT""#,
        ),
    ]);

    results[0].assert_success();
    // poll should fail with "not found"
    results[1].assert_failure();
    let stderr = results[1].stderr.to_lowercase();
    assert!(
        stderr.contains("not found"),
        "poll on stale handle should say not found, got stderr: {}",
        results[1].stderr
    );

    // The stale handle file was purged by the failed load.
    let count: u32 = results[2]
        .stdout
        .trim()
        .parse()
        .expect("handle count should be numeric");
    assert_eq!(count, 0, "stale handle file should have been removed");
}

/// `tb start` runs `Handle::gc_stale()` at entry. Orphaned handle files
/// (from a previous tmux server) should be cleaned up.
#[test]
fn test_start_gcs_orphaned_handles() {
    let results = docker_test(&[
        // Create a legitimate handle on the current server.
        TestStep::Tcb(&["mark", "gc-target", "--pane", "$PANE1"]),
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start gc-target 'sleep 60')"),
        // Verify handle file exists — suppressed so raw `ls` output doesn't
        // land in the NDJSON stream (docker.rs parses every stdout line).
        TestStep::Shell("ls /tmp/tb-handles/${HANDLE}.json > /dev/null"),
        // Kill + restart the server; old handle's server_pid is now stale.
        TestStep::Shell("tmux kill-server 2>/dev/null || true"),
        TestStep::Sleep(300),
        TestStep::Shell("tmux new-session -d -s test -x 120 -y 40"),
        TestStep::Sleep(300),
        // `tb start` should GC the stale handle.
        TestStep::Shell("tmux split-window -t test:0 -h"),
        TestStep::Sleep(300),
        // Re-anchor. `%N` ids reset when the server restarts, so the
        // entrypoint's `$TMUX_PANE` now names a pane that no longer exists —
        // which is no anchor at all, and tb correctly reaches nothing. A real
        // caller surviving a server restart is in the same position.
        TestStep::Shell(
            "export TMUX_PANE=$(tmux display-message -t test:0.0 -p '#{pane_id}')",
        ),
        TestStep::Tcb(&["mark", "gc-probe", "--pane", "test:0.0"]),
        TestStep::Shell("/usr/local/bin/tb start gc-probe 'echo gc' > /dev/null 2>&1 || true"),
        // Orphaned handle should be gone; emitted as a hand-built NDJSON line
        // so the (expected-empty) `ls` output is a real, assertable result
        // instead of a stray line that corrupts the parser.
        TestStep::Shell(
            r#"LEFT=$(ls /tmp/tb-handles/${HANDLE}.json 2>/dev/null | wc -l | tr -d ' ')
printf '{"cmd_index":997,"stdout":"%s","stderr":"","exit_code":0,"elapsed_ms":0}\n' "$LEFT""#,
        ),
    ]);

    results[0].assert_success(); // mark gc-target
    results[1].assert_success(); // mark gc-probe

    let left: u32 = results[2]
        .stdout
        .trim()
        .parse()
        .expect("orphan count should be numeric");
    assert_eq!(left, 0, "orphaned handle file should be gc'd by `tb start`");
}
