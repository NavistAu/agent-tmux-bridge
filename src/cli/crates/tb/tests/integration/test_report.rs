use crate::docker::*;

#[test]
fn test_run_report_spills_diff_keeps_exit_code() {
    // The command's OUTPUT token (`SPILLED_OUTPUT_4F2A`) is deliberately NOT a
    // contiguous substring of the command TEXT: `printf` joins `SPILLED_` and
    // `OUTPUT_4F2A` at runtime. This matters because `RunResponse.command` is a
    // scalar that legitimately stays inline under --report — if the marker also
    // appeared in the command text (e.g. `echo MARKER`), it would show up inline
    // via the command field and we could not tell it apart from un-spilled output.
    let results = docker_tb_test(&[
        &["mark", "test-report", "--pane", "$PANE1"],
        &["--report", "run", "test-report", "printf 'SPILLED_%s\\n' OUTPUT_4F2A"],
    ]);
    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    // Scalars stay inline.
    assert_eq!(json["status"], "completed");
    assert_eq!(json["exit_code"], 0);
    // Bulky diff is gone from the inline blob. NOTE: this also proves the spill
    // actually succeeded — if write_report had failed, emit falls back to full
    // inline JSON (Codex BLOCKER 5 fix), so `diff` would reappear here and fail.
    assert!(json.get("diff").is_none(), "diff must spill under --report");
    // The command's runtime OUTPUT must be spilled, not inline. The contiguous
    // token only exists in the produced output (hence in the spilled diff), never
    // in the inline command-text scalar.
    assert!(
        !results[1].stdout.contains("SPILLED_OUTPUT_4F2A"),
        "command output must spill, not appear inline under --report"
    );
    // A report pointer is present, under the tb-reports dir with the tb- prefix.
    let report = json["report"].as_str().expect("report path present");
    assert!(report.ends_with(".json"), "report points at a json file: {report}");
    assert!(report.contains("tb-reports/tb-"), "report under tb-reports dir: {report}");
}
