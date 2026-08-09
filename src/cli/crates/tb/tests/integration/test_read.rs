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
