use crate::helpers::*;
use std::process::Command;

#[test]
fn test_probe_returns_json() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    // Clear signature cache so this probe calibrates fresh
    let _ = std::fs::write("/tmp/tcb-signatures.json", r#"{"signatures":{}}"#);

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-probe-json", "--pane", pane1])
        .output()
        .unwrap();

    // Run probe
    let output = Command::new(&tcb)
        .args(["probe", "test-probe-json"])
        .output()
        .expect("tcb probe failed");

    assert!(
        output.status.success(),
        "tcb probe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        json.get("process").is_some(),
        "should have process field, got: {json}"
    );
    assert!(
        json.get("detected_mode").is_some(),
        "should have detected_mode field, got: {json}"
    );
    assert!(
        json.get("has_visible_indicator").is_some(),
        "should have has_visible_indicator field, got: {json}"
    );
    assert_eq!(
        json["calibrated"], true,
        "first probe should calibrate, got: {json}"
    );
}

#[test]
fn test_probe_cached() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    // Clear signature cache (don't delete — other tests may race)
    let _ = std::fs::write("/tmp/tcb-signatures.json", r#"{"signatures":{}}"#);

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-probe-cached", "--pane", pane1])
        .output()
        .unwrap();

    // First probe — should calibrate
    let output1 = Command::new(&tcb)
        .args(["probe", "test-probe-cached"])
        .output()
        .expect("tcb probe (first) failed");
    assert!(
        output1.status.success(),
        "first probe failed: {}",
        String::from_utf8_lossy(&output1.stderr)
    );
    let json1: serde_json::Value = serde_json::from_slice(&output1.stdout).unwrap();
    assert_eq!(
        json1["calibrated"], true,
        "first probe should calibrate, got: {json1}"
    );

    // Second probe — should load from cache
    let output2 = Command::new(&tcb)
        .args(["probe", "test-probe-cached"])
        .output()
        .expect("tcb probe (second) failed");
    assert!(
        output2.status.success(),
        "second probe failed: {}",
        String::from_utf8_lossy(&output2.stderr)
    );
    let json2: serde_json::Value = serde_json::from_slice(&output2.stdout).unwrap();
    assert_eq!(
        json2["calibrated"], false,
        "second probe should load from cache, got: {json2}"
    );
}

#[test]
fn test_mode_without_probe() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    // Clear signature cache (don't delete — other tests may race)
    let _ = std::fs::write("/tmp/tcb-signatures.json", r#"{"signatures":{}}"#);

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-mode-noprobe", "--pane", pane1])
        .output()
        .unwrap();

    // Run mode without prior probe
    let output = Command::new(&tcb)
        .args(["mode", "test-mode-noprobe"])
        .output()
        .expect("tcb mode failed");

    assert!(
        output.status.success(),
        "tcb mode failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["needs_calibration"], true,
        "mode without probe should need calibration, got: {json}"
    );
}

#[test]
fn test_mode_after_probe() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    // Clear signature cache (don't delete — other tests may race)
    let _ = std::fs::write("/tmp/tcb-signatures.json", r#"{"signatures":{}}"#);

    // Register pane
    Command::new(&tcb)
        .args(["mark", "test-mode-after", "--pane", pane1])
        .output()
        .unwrap();

    // Probe first
    let probe_output = Command::new(&tcb)
        .args(["probe", "test-mode-after"])
        .output()
        .expect("tcb probe failed");
    assert!(
        probe_output.status.success(),
        "probe failed: {}",
        String::from_utf8_lossy(&probe_output.stderr)
    );

    // Now check mode
    let output = Command::new(&tcb)
        .args(["mode", "test-mode-after"])
        .output()
        .expect("tcb mode failed");

    assert!(
        output.status.success(),
        "tcb mode failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        json.get("mode").is_some(),
        "mode after probe should have mode field, got: {json}"
    );
    assert_eq!(
        json["needs_calibration"], false,
        "mode after probe should not need calibration, got: {json}"
    );
}
