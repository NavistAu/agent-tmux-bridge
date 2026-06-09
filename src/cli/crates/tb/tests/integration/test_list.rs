use crate::docker::*;

#[test]
fn status_reports_kind_shell() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "kind-test", "--pane", "$PANE1"]),
        TestStep::Tcb(&["status", "kind-test"]),
        TestStep::Tcb(&["unmark", "kind-test"]),
    ]);
    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["kind"], "shell");
}

#[test]
fn test_list_returns_json_with_panes() {
    let results = docker_tb_test(&[
        &["list", "--all"],
    ]);

    results[0].assert_success();
    let json = results[0].json();
    let panes = json["panes"].as_array().expect("panes should be an array");
    assert!(
        panes.iter().any(|p| p["id"].as_str().unwrap().starts_with("test:")),
        "should find test session panes"
    );
}

#[test]
fn test_list_plain_shows_header() {
    let results = docker_tb_test(&[
        &["list", "--plain"],
    ]);

    results[0].assert_success();
    assert!(
        results[0].stdout.contains("PANE"),
        "plain output should have header"
    );
}
