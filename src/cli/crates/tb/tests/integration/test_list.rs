use crate::docker::*;

#[test]
fn test_ns_filtering_hides_namespaced_panes() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "plain", "--pane", "$PANE1"]),
        TestStep::Tcb(&["mark", "fleet", "--pane", "$PANE2"]),
        TestStep::Shell("tmux set-option -p -t $PANE2 @tb_ns proj"),
        TestStep::Tcb(&["list"]),
        TestStep::Tcb(&["list", "--ns", "proj"]),
        TestStep::Tcb(&["list", "--all-ns"]),
    ]);
    let names: Vec<String> = results[2].json()["panes"].as_array().unwrap()
        .iter().map(|p| p["name"].as_str().unwrap().to_string()).collect();
    assert!(names.contains(&"plain".to_string()) && !names.contains(&"fleet".to_string()), "default ns: {names:?}");

    let names: Vec<String> = results[3].json()["panes"].as_array().unwrap()
        .iter().map(|p| p["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, vec!["fleet".to_string()], "--ns proj: {names:?}");

    assert_eq!(results[4].json()["panes"].as_array().unwrap().len(), 2, "--all-ns");
}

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
