use crate::helpers::*;
use std::process::Command;

#[test]
fn test_list_returns_json_with_panes() {
    let (session, _pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["list", "--all"])
        .output()
        .expect("tcb list failed");

    assert!(
        output.status.success(),
        "tcb list failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("invalid JSON from tcb list");

    let panes = json["panes"].as_array().expect("panes should be an array");
    assert!(
        panes
            .iter()
            .any(|p| p["id"].as_str().unwrap().starts_with(&format!("{session}:"))),
        "should find test session panes"
    );

    teardown_test_session(&session);
}

#[test]
fn test_list_plain_shows_header() {
    let (session, _pane1, _pane2) = setup_test_session();
    let tcb = tcb_bin();

    let output = Command::new(&tcb)
        .args(["list", "--plain"])
        .output()
        .expect("tcb list --plain failed");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("PANE"), "plain output should have header");

    teardown_test_session(&session);
}
