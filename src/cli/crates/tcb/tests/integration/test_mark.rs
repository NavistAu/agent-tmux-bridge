use crate::docker::*;

#[test]
fn test_mark_output_is_pure_json() {
    let results = docker_test(&[
        // Clean up any stale codeword
        TestStep::Shell("/usr/local/bin/tcb unmark jsontest 2>/dev/null || true"),
        TestStep::Tcb(&["mark", "jsontest", "--pane", "$PANE1"]),
        TestStep::Tcb(&["unmark", "jsontest"]),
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
        TestStep::Tcb(&["mark", "infra", "--pane", "$PANE1"]),
        TestStep::Tcb(&["list"]),
        TestStep::Tcb(&["unmark", "infra"]),
        TestStep::Tcb(&["list"]),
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
fn test_mark_duplicate_codeword_fails() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "web", "--pane", "$PANE1"]),
        TestStep::Tcb(&["mark", "web", "--pane", "$PANE2"]),
    ]);

    results[0].assert_success();
    results[1].assert_failure();
    assert!(
        results[1].stderr.contains("already in use"),
        "should mention codeword conflict: {}", results[1].stderr
    );
}
