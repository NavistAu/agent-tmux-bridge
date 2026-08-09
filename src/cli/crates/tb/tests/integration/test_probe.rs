use crate::docker::*;

#[test]
fn test_probe_and_mode_operations() {
    let results = docker_test(&[
        // Clear signature cache
        TestStep::Shell("echo '{\"signatures\":{}}' > /tmp/tb-signatures.json"),
        // Mark pane
        TestStep::Tcb(&["mark", "test-probe-ops", "--pane", "$PANE1"]),
        // Mode without probe — needs calibration
        TestStep::Tcb(&["mode", "test-probe-ops", "--format", "json"]),
        // Probe — returns fields and calibrates (level 1 for `process`)
        TestStep::Tcb(&["probe", "test-probe-ops", "-v", "--format", "json"]),
        // Second probe — loads from cache
        TestStep::Tcb(&["probe", "test-probe-ops", "-v", "--format", "json"]),
        // Mode after probe — returns result
        TestStep::Tcb(&["mode", "test-probe-ops", "--format", "json"]),
    ]);

    results[0].assert_success(); // mark

    // mode without probe
    results[1].assert_success();
    let json = results[1].json();
    assert_eq!(
        json["needs_calibration"], true,
        "[mode_without_probe] should need calibration"
    );

    // probe returns fields
    results[2].assert_success();
    let json = results[2].json();
    assert!(
        json.get("process").is_some(),
        "[probe] -v should have process field"
    );
    assert!(
        json.get("detected_mode").is_some(),
        "[probe] should have detected_mode field"
    );
    assert!(
        json.get("has_visible_indicator").is_some(),
        "[probe] should have has_visible_indicator"
    );
    assert_eq!(
        json["calibrated"], true,
        "[probe] first probe should calibrate"
    );

    // second probe loads from cache
    results[3].assert_success();
    let json = results[3].json();
    assert_eq!(
        json["calibrated"], false,
        "[probe_cached] second probe should load from cache"
    );

    // mode after probe
    results[4].assert_success();
    let json = results[4].json();
    assert!(
        json.get("mode").is_some(),
        "[mode_after_probe] should have mode field"
    );
    assert_eq!(
        json["needs_calibration"], false,
        "[mode_after_probe] should not need calibration"
    );
}
