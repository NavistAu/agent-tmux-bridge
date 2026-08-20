use crate::docker::*;

#[test]
fn test_mark_output_is_pure_json() {
    let results = docker_test(&[
        // Clean up any stale codeword
        TestStep::Shell("/usr/local/bin/tb unmark jsontest 2>/dev/null || true"),
        TestStep::Tcb(&["mark", "jsontest", "--pane", "$PANE1", "--format", "json"]),
        TestStep::Tcb(&["unmark", "jsontest", "--format", "json"]),
    ]);

    // Mark
    results[0].assert_success();
    let stdout = &results[0].stdout;
    let trimmed = stdout.trim();
    let parsed: serde_json::Value = serde_json::from_str(trimmed)
        .unwrap_or_else(|e| panic!("mark stdout is not pure JSON: {e}\nGot: {stdout}"));
    assert_eq!(parsed["status"], "marked");
    assert!(
        trimmed.starts_with('{') && trimmed.ends_with('}'),
        "mark stdout has content outside JSON object:\n{stdout}"
    );

    // Unmark
    results[1].assert_success();
    let stdout = &results[1].stdout;
    let _: serde_json::Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("unmark stdout is not pure JSON: {e}\nGot: {stdout}"));
}

#[test]
fn test_mark_and_unmark() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "infra", "--pane", "$PANE1", "--format", "json"]),
        TestStep::Tcb(&["list", "--format", "json"]),
        TestStep::Tcb(&["unmark", "infra"]),
        TestStep::Tcb(&["list", "--format", "json"]),
    ]);

    // Mark
    results[0].assert_success();
    let json = results[0].json();
    assert_eq!(json["status"], "marked");
    assert_eq!(json["name"], "infra");

    // List should contain "infra"
    results[1].assert_success();
    let json = results[1].json();
    let panes = json["panes"].as_array().unwrap();
    assert!(
        panes.iter().any(|p| p["name"] == "infra"),
        "should find 'infra' in pane list"
    );

    // Unmark
    results[2].assert_success();

    // List should not contain "infra"
    results[3].assert_success();
    let json = results[3].json();
    let panes = json["panes"].as_array().unwrap();
    assert!(
        !panes.iter().any(|p| p["name"] == "infra"),
        "should not find 'infra' after unmark"
    );
}

#[test]
fn test_unmark_without_name_uses_current_pane() {
    let results = docker_test(&[
        // The docker test harness runs `tb` from the container's outer shell,
        // not from inside a tmux pane, so $TMUX_PANE is never set by tmux
        // itself here. Export it to PANE1's real %N id (tmux always uses the
        // %N form for $TMUX_PANE) so `mark`/`unmark` with no --pane/target can
        // resolve "current pane" the way they would inside a real tmux client.
        TestStep::Shell("export TMUX_PANE=$(tmux display-message -p -t $PANE1 '#{pane_id}')"),
        // Mark current pane (relies on the exported $TMUX_PANE above)
        TestStep::Tcb(&["mark", "self-test"]),
        // Unmark with no argument — should fall back to current pane
        TestStep::Tcb(&["unmark", "--format", "json"]),
        TestStep::Tcb(&["list", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["status"], "unmarked");
    assert_eq!(json["name"], "self-test");

    results[2].assert_success();
    let list = results[2].json();
    let panes = list["panes"].as_array().unwrap();
    assert!(
        !panes.iter().any(|p| p["name"] == "self-test"),
        "should not find 'self-test' after unmark"
    );
}

#[test]
fn test_clear_removes_all_marks() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "one", "--pane", "$PANE1"]),
        TestStep::Tcb(&["mark", "two", "--pane", "$PANE2"]),
        TestStep::Tcb(&["clear", "--format", "json"]),
        TestStep::Tcb(&["list", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();
    let json = results[2].json();
    assert_eq!(json["status"], "cleared");
    let cleared = json["cleared"].as_array().unwrap();
    assert_eq!(cleared.len(), 2);

    results[3].assert_success();
    let list = results[3].json();
    let panes = list["panes"].as_array().unwrap();
    assert!(
        panes.is_empty(),
        "list should be empty after clear: {panes:?}"
    );
}

#[test]
fn test_prune_is_noop_when_all_panes_live() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "alive", "--pane", "$PANE1"]),
        TestStep::Tcb(&["prune", "--format", "json"]),
        TestStep::Tcb(&["list", "--format", "json"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["status"], "pruned");
    assert!(
        json["cleared"].as_array().unwrap().is_empty(),
        "prune should remove nothing when all panes exist"
    );

    results[2].assert_success();
    let list = results[2].json();
    let panes = list["panes"].as_array().unwrap();
    assert!(panes.iter().any(|p| p["name"] == "alive"));
}

#[test]
fn test_mark_duplicate_codeword_fails() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "web", "--pane", "$PANE1"]),
        TestStep::Tcb(&["mark", "web", "--pane", "$PANE2"]),
    ]);

    results[0].assert_success();
    results[1].assert_failure();
    assert!(
        results[1].stderr.contains("already in use"),
        "should mention codeword conflict: {}",
        results[1].stderr
    );
}

/// An empty codeword used to be accepted, setting `@tb_name` to the empty
/// string — which tb reads back as "unregistered". The pane ended up marked
/// in tmux and invisible to tb, and no tb command could undo it. The M-b
/// tmux binding sends exactly this when the codeword prompt is submitted
/// empty, so the CLI has to refuse it, not just the library.
#[test]
fn test_mark_empty_codeword_fails_and_leaves_pane_unregistered() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "", "--pane", "$PANE1"]),
        TestStep::Tcb(&["list", "--all", "--format", "json"]),
    ]);

    results[0].assert_failure();
    assert!(
        results[0].stderr.contains("must not be empty"),
        "should say the codeword is empty: {}",
        results[0].stderr
    );

    results[1].assert_success();
    let panes = results[1].json();
    let panes = panes["panes"].as_array().unwrap();
    assert!(
        panes.iter().all(|p| p["name"].is_null()),
        "no pane should have been marked: {panes:?}"
    );
}
