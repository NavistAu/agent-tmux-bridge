use crate::docker::*;

#[test]
fn test_list_returns_json_with_panes() {
    let results = docker_tcb_test(&[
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
    let results = docker_tcb_test(&[
        &["list", "--plain"],
    ]);

    results[0].assert_success();
    assert!(
        results[0].stdout.contains("PANE"),
        "plain output should have header"
    );
}
