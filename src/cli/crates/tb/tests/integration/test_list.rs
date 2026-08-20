use crate::docker::*;

#[test]
fn test_ns_filtering_hides_namespaced_panes() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "plain", "--pane", "$PANE1"]),
        TestStep::Tcb(&["mark", "fleet", "--pane", "$PANE2"]),
        TestStep::Shell("tmux set-option -p -t $PANE2 @tb_ns proj"),
        TestStep::Tcb(&["list", "--format", "json"]),
        TestStep::Tcb(&["list", "--ns", "proj", "--format", "json"]),
        TestStep::Tcb(&["list", "--all-ns", "--format", "json"]),
    ]);
    let names: Vec<String> = results[2].json()["panes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect();
    assert!(
        names.contains(&"plain".to_string()) && !names.contains(&"fleet".to_string()),
        "default ns: {names:?}"
    );

    let names: Vec<String> = results[3].json()["panes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, vec!["fleet".to_string()], "--ns proj: {names:?}");

    assert_eq!(
        results[4].json()["panes"].as_array().unwrap().len(),
        2,
        "--all-ns"
    );
}

#[test]
fn status_reports_kind_shell() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "kind-test", "--pane", "$PANE1"]),
        TestStep::Tcb(&["status", "kind-test", "--format", "json"]),
        TestStep::Tcb(&["unmark", "kind-test"]),
    ]);
    results[0].assert_success();
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(json["kind"], "shell");
    // status's whole purpose is pane metadata, so host/cwd are level-0
    // scalars here (unlike every other pane-targeting response).
    assert!(json.get("host").is_some());
    assert!(json.get("cwd").is_some());
    assert!(
        json.get("screen").is_none(),
        "screen field was removed entirely"
    );
}

#[test]
fn test_list_returns_json_with_panes() {
    let results = docker_tb_test(&[&["list", "--all", "--format", "json"]]);

    results[0].assert_success();
    let json = results[0].json();
    let panes = json["panes"].as_array().expect("panes should be an array");
    assert!(
        panes
            .iter()
            .any(|p| p["stable_id"].as_str().unwrap().starts_with('%')),
        "level-0 list rows carry stable_id"
    );
    // Level 0 is name/stable_id/kind/cwd — no `id` coordinate below level 3.
    assert!(
        panes.iter().all(|p| p.get("id").is_none()),
        "id (coordinate) is a level-3 field, not level 0"
    );
}

#[test]
fn test_list_plain_shows_header() {
    // Default format for `list` is CSV, not JSON, and carries a header row
    // (spec verification criterion 4).
    let results = docker_tb_test(&[&["mark", "csv-test", "--pane", "$PANE1"], &["list"]]);

    results[0].assert_success();
    results[1].assert_success();
    let mut lines = results[1].stdout.lines();
    let header = lines.next().expect("csv output should have a header row");
    assert_eq!(header, "name,stable_id,kind,cwd");
    assert!(
        lines.any(|l| l.starts_with("csv-test,")),
        "csv-test row should be present: {}",
        results[1].stdout
    );
}

#[test]
fn test_list_json_is_compact() {
    // Criterion 5: `tb list --format json` is compact, not pretty-printed.
    let results = docker_tb_test(&[
        &["mark", "compact-test", "--pane", "$PANE1"],
        &["list", "--format", "json"],
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let stdout = results[1].stdout.trim();
    assert!(
        !stdout.contains('\n'),
        "compact JSON should be a single line: {stdout}"
    );
    assert!(
        !stdout.contains("  "),
        "compact JSON should have no indentation: {stdout}"
    );
    // Still valid, parseable JSON.
    let _ = results[1].json();
}

#[test]
fn test_list_csv_quotes_cwd_with_comma() {
    // Criterion 4: a cwd containing a comma round-trips through CSV.
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "comma-test", "--pane", "$PANE1"]),
        TestStep::Shell("mkdir -p '/home/probeuser/has,comma'"),
        TestStep::Shell("tmux send-keys -t $PANE1 \"cd '/home/probeuser/has,comma'\" Enter"),
        TestStep::Sleep(500),
        TestStep::Tcb(&["list"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let stdout = &results[1].stdout;
    let mut rdr = csv::Reader::from_reader(stdout.as_bytes());
    let mut found = false;
    for record in rdr.records() {
        let record = record.expect("csv output must parse cleanly");
        if record.get(0) == Some("comma-test") {
            assert_eq!(record.get(3), Some("/home/probeuser/has,comma"));
            found = true;
        }
    }
    assert!(found, "comma-test row should be present in CSV: {stdout}");
}

/// `--plain` is a documented alias for `--format text`, and `list`'s rows are
/// its entire answer. Text used to drop table payloads outright, so this
/// printed nothing at all.
#[test]
fn list_plain_prints_the_rows() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "plainlist", "--pane", "$PANE1"]),
        TestStep::Tcb(&["list", "--plain"]),
        TestStep::Tcb(&["unmark", "plainlist"]),
        TestStep::Tcb(&["list", "--plain"]),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    let out = &results[1].stdout;
    let mut lines = out.lines();
    assert!(
        lines.next().is_some_and(|l| l.starts_with("name")),
        "first line should be the header row: {out:?}"
    );
    assert!(
        lines.any(|l| l.contains("plainlist")),
        "should list the marked pane: {out:?}"
    );

    // Nothing registered still says so with a header row, rather than
    // printing an empty string.
    results[3].assert_success();
    assert!(
        results[3].stdout.starts_with("name"),
        "empty list should still print the header: {:?}",
        results[3].stdout
    );
}
