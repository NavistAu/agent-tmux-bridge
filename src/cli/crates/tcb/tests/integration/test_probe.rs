use crate::helpers::*;
use std::process::Command;

#[test]
fn test_probe_and_mode_operations() {
    let ts = setup_test_session();
    let pane1 = &ts.pane1;
    let tcb = tcb_bin();

    // Clear signature cache
    let _ = std::fs::write("/tmp/tcb-signatures.json", r#"{"signatures":{}}"#);

    // --- Section 1: mode without probe needs calibration ---
    Command::new(&tcb)
        .args(["mark", "test-probe-ops", "--pane", pane1])
        .output()
        .unwrap();

    let output = Command::new(&tcb)
        .args(["mode", "test-probe-ops"])
        .output()
        .expect("tcb mode failed");
    assert!(output.status.success(), "tcb mode failed: {}", String::from_utf8_lossy(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["needs_calibration"], true, "[mode_without_probe] should need calibration, got: {json}");
    eprintln!("  [PASS] mode_without_probe");

    // --- Section 2: probe returns expected fields ---
    let output = Command::new(&tcb)
        .args(["probe", "test-probe-ops"])
        .output()
        .expect("tcb probe failed");
    assert!(output.status.success(), "tcb probe failed: {}", String::from_utf8_lossy(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json.get("process").is_some(), "[probe_returns_json] should have process field, got: {json}");
    assert!(json.get("detected_mode").is_some(), "[probe_returns_json] should have detected_mode field, got: {json}");
    assert!(json.get("has_visible_indicator").is_some(), "[probe_returns_json] should have has_visible_indicator, got: {json}");
    assert_eq!(json["calibrated"], true, "[probe_returns_json] first probe should calibrate, got: {json}");
    eprintln!("  [PASS] probe_returns_json");

    // --- Section 3: second probe loads from cache ---
    let output = Command::new(&tcb)
        .args(["probe", "test-probe-ops"])
        .output()
        .expect("tcb probe (cached) failed");
    assert!(output.status.success(), "second probe failed: {}", String::from_utf8_lossy(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["calibrated"], false, "[probe_cached] second probe should load from cache, got: {json}");
    eprintln!("  [PASS] probe_cached");

    // --- Section 4: mode after probe returns a result ---
    let output = Command::new(&tcb)
        .args(["mode", "test-probe-ops"])
        .output()
        .expect("tcb mode failed");
    assert!(output.status.success(), "tcb mode failed: {}", String::from_utf8_lossy(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json.get("mode").is_some(), "[mode_after_probe] should have mode field, got: {json}");
    assert_eq!(json["needs_calibration"], false, "[mode_after_probe] should not need calibration, got: {json}");
    eprintln!("  [PASS] mode_after_probe");
}
