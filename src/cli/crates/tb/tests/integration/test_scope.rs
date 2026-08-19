//! Scope: which panes tb may reach at all.
//!
//! The fixture (see `tests/tmux-assumptions/integration-entrypoint.sh`) anchors
//! tb in `PANE1`, with `PANE2` sharing its window, `PANE3` in a sibling window
//! of the same session, and `PANE4` in a different session entirely.
//!
//! An agent once fired commands into panes it had never been pointed at. These
//! tests are the regression: reaching outside the anchor's window must fail,
//! and no agent-supplied flag may open it.

use crate::docker::*;

// --- in scope: the anchor's own window ---

#[test]
fn same_window_pane_is_reachable() {
    let results = docker_tb_test(&[
        &["mark", "sibling", "--pane", "$PANE2"],
        &["status", "sibling"],
    ]);
    results[0].assert_success();
    results[1].assert_success();
}

#[test]
fn list_shows_panes_from_the_anchors_window() {
    let results = docker_tb_test(&[&["list", "--all"]]);
    results[0].assert_success();
    let out = &results[0].stdout;
    assert!(
        out.contains("%"),
        "the anchor's own window must still be listed: {out}"
    );
}

// --- out of scope: everything else ---

#[test]
fn sibling_window_pane_is_not_reachable_by_coordinate() {
    let results = docker_tb_test(&[&["status", "$PANE3"]]);
    results[0].assert_failure();
    let stderr = &results[0].stderr;
    assert!(
        stderr.contains("outside your window scope"),
        "should refuse on scope, not on registration: {stderr}"
    );
}

#[test]
fn other_session_pane_is_not_reachable_by_coordinate() {
    let results = docker_tb_test(&[&["status", "$PANE4"]]);
    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("outside your window scope"),
        "{}",
        results[0].stderr
    );
}

#[test]
fn sibling_window_pane_is_not_reachable_by_stable_id() {
    // The coordinate and the %N are separate resolution paths in
    // `pane::resolve_target`; both must refuse.
    let results = docker_tb_test(&[&["status", "$PANE3_ID"]]);
    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("outside your window scope"),
        "{}",
        results[0].stderr
    );
}

#[test]
fn out_of_scope_panes_are_absent_from_list() {
    let results = docker_tb_test(&[&["list", "--all"]]);
    results[0].assert_success();
    let out = &results[0].stdout;
    // Scope gates reads as well as writes: an agent that cannot enumerate a
    // pane cannot pick it at random.
    assert!(
        !out.contains("test:1.0") && !out.contains("other:0.0"),
        "out-of-scope panes must not be enumerated: {out}"
    );
}

// --- --force is not a scope escape ---

#[test]
fn force_does_not_widen_scope() {
    // `--force` steps over the registration gate and the agent-pane guard. It
    // has never been, and must not become, a way out of scope — a raw %N with
    // --force is precisely the shape that caused the incident.
    let results = docker_tb_test(&[
        &["status", "$PANE3", "--force"],
        &["read", "$PANE3", "--force"],
        &["send", "$PANE3", "echo pwned", "--force"],
    ]);
    for (i, r) in results.iter().enumerate() {
        r.assert_failure();
        assert!(
            r.stderr.contains("outside your window scope"),
            "command {i} must refuse on scope even with --force: {}",
            r.stderr
        );
    }
}

#[test]
fn marking_an_out_of_scope_pane_fails() {
    // Otherwise a codeword would launder an out-of-scope pane into reach.
    let results = docker_tb_test(&[
        &["mark", "faraway", "--pane", "$PANE3"],
        &["status", "faraway"],
    ]);
    results[0].assert_failure();
    results[1].assert_failure();
}

// --- refusals disclose nothing about the target ---

#[test]
fn refusal_names_the_grant_but_not_the_targets_location() {
    // Addressed by %N, so the caller has supplied no location. The refusal
    // must not fill one in: telling an agent which window a pane it may not
    // touch lives in enumerates exactly what scope exists to hide. (A caller
    // who types a coordinate obviously sees it echoed back — that discloses
    // nothing it did not already have.)
    let results = docker_tb_test(&[&["status", "$PANE3_ID"]]);
    let stderr = &results[0].stderr;
    assert!(
        stderr.contains("tb grant scope session"),
        "should name the grant to ask for: {stderr}"
    );
    assert!(
        !stderr.contains("test:1") && !stderr.contains("other:"),
        "must not disclose where the target actually lives: {stderr}"
    );
}

// --- grants cannot be self-issued ---

#[test]
fn grant_status_reports_the_locked_default() {
    let results = docker_tb_test(&[&["grant", "--status"]]);
    results[0].assert_success();
    let out = &results[0].stdout;
    assert!(out.contains("none"), "{out}");
    assert!(
        out.contains("window scope") && out.contains("raw tmux denied"),
        "should state both defaults: {out}"
    );
}

#[test]
fn requesting_a_grant_grants_nothing_on_its_own() {
    // The container has no attached tmux client, so there is nowhere to show a
    // confirmation code — and with nowhere to show it, tb must refuse rather
    // than issue unchallenged.
    let results = docker_tb_test(&[
        &["grant", "scope", "server", "--for", "10m"],
        &["status", "$PANE4"],
    ]);
    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("no tmux client is attached"),
        "{}",
        results[0].stderr
    );
    results[1].assert_failure();
}

#[test]
fn confirming_without_a_pending_challenge_fails() {
    let results = docker_tb_test(&[&["grant", "--confirm", "AAAAAA"]]);
    results[0].assert_failure();
    assert!(
        results[0]
            .stderr
            .contains("no grant is awaiting confirmation"),
        "{}",
        results[0].stderr
    );
}

#[test]
fn a_grant_needs_a_bound() {
    let results = docker_tb_test(&[
        &["grant", "scope", "session"],
        &["grant", "scope", "session", "--uses", "3", "--for", "10m"],
        &["grant", "scope", "everywhere", "--for", "10m"],
    ]);
    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("--uses"),
        "{}",
        results[0].stderr
    );
    results[1].assert_failure();
    assert!(
        results[1].stderr.contains("mutually exclusive"),
        "{}",
        results[1].stderr
    );
    results[2].assert_failure();
    assert!(
        results[2].stderr.contains("unknown scope"),
        "{}",
        results[2].stderr
    );
}

#[test]
fn consume_raw_tmux_exits_nonzero_with_no_grant() {
    // The PreToolUse hook's entire interface. Exit 1 means "stay denied".
    let results = docker_tb_test(&[&["grant", "--consume-raw-tmux"]]);
    results[0].assert_failure();
}

#[test]
fn server_options_round_trip() {
    // Grants persist as tmux *server* options rather than files, so that
    // forging one requires raw tmux — the very thing a raw-tmux grant hands
    // out. That only holds if `set-option -s @name` actually works, and no
    // other test reaches it: `issue_challenge` refuses before writing anything
    // when no client is attached, which is always the case in this container.
    //
    // Asserted with raw tmux inside the container (where no PreToolUse hook
    // applies) because the point is to check tmux's own behaviour, not tb's
    // reading of it.
    let results = docker_test(&[TestStep::Shell(
        r#"tmux set-option -s @tb_probe 'round-trip'
GOT=$(tmux show-options -s -q -v @tb_probe)
tmux set-option -s -u @tb_probe
AFTER=$(tmux show-options -s -q -v @tb_probe)
printf '{"cmd_index":995,"stdout":"%s|%s","stderr":"","exit_code":0,"elapsed_ms":0}\n' "$GOT" "$AFTER""#,
    )]);

    let out = results[0].stdout.trim();
    assert_eq!(
        out, "round-trip|",
        "server user options must set, read back, and unset: got {out}"
    );
}
