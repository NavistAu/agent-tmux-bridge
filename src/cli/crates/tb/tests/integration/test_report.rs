use crate::docker::*;

#[test]
fn test_run_report_spills_diff_keeps_exit_code() {
    let results = docker_tb_test(&[
        &["mark", "test-report", "--pane", "$PANE1"],
        &["--report", "run", "test-report", "echo REPORT_BODY_MARKER"],
    ]);
    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    // Scalars stay inline.
    assert_eq!(json["status"], "completed");
    assert_eq!(json["exit_code"], 0);
    // Bulky diff is gone from the inline blob. NOTE: this also proves the spill
    // actually succeeded — if write_report had failed, emit falls back to full
    // inline JSON (Codex BLOCKER 5 fix), so `diff` and the marker would reappear
    // here and fail these very assertions.
    assert!(json.get("diff").is_none(), "diff must spill under --report");
    assert!(
        !results[1].stdout.contains("REPORT_BODY_MARKER"),
        "command output must not be inline under --report"
    );
    // A report pointer is present, under the tb-reports dir with the tb- prefix.
    let report = json["report"].as_str().expect("report path present");
    assert!(report.ends_with(".json"), "report points at a json file: {report}");
    assert!(report.contains("tb-reports/tb-"), "report under tb-reports dir: {report}");
}
