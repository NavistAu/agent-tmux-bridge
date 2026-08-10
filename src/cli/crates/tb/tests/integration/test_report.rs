use crate::docker::*;

#[test]
fn test_run_report_spills_diff_keeps_exit_code() {
    // The command's OUTPUT token (`SPILLED_OUTPUT_4F2A`) is deliberately NOT a
    // contiguous substring of the command TEXT: `printf` joins `SPILLED_` and
    // `OUTPUT_4F2A` at runtime. This matters because the inline summary could
    // otherwise coincidentally contain the marker via an echoed command text.
    let results = docker_tb_test(&[
        &["mark", "test-report", "--pane", "$PANE1"],
        &[
            "--report",
            "run",
            "test-report",
            "printf 'SPILLED_%s\\n' OUTPUT_4F2A",
            "--format",
            "json",
        ],
    ]);
    results[0].assert_success();
    results[1].assert_success();

    let json = results[1].json();
    // Scalars stay inline.
    assert_eq!(json["exit_code"], 0);
    // `status` was never inline in the first place (run's status is hidden
    // when "completed" — spec verification criterion 1), so its absence here
    // is not evidence of report-spilling; only `diff`'s absence is.
    // Bulky diff is gone from the inline blob. NOTE: this also proves the spill
    // actually succeeded — if write_report had failed, emit falls back to full
    // inline JSON (Codex BLOCKER 5 fix), so `diff` would reappear here and fail.
    assert!(json.get("diff").is_none(), "diff must spill under --report");
    // The command's runtime OUTPUT must be spilled, not inline.
    assert!(
        !results[1].stdout.contains("SPILLED_OUTPUT_4F2A"),
        "command output must spill, not appear inline under --report"
    );
    // A report pointer is present, under the tb-reports dir with the tb- prefix.
    let report = json["report"].as_str().expect("report path present");
    assert!(
        report.ends_with(".json"),
        "report points at a json file: {report}"
    );
    assert!(
        report.contains("tb-reports/tb-"),
        "report under tb-reports dir: {report}"
    );
}

/// Criterion 8: `tb read --report` prints the report path in the caller's
/// chosen format (text by default — read is not a tabular command), and the
/// spilled JSON file contains the full response, including the screen that
/// `Render` drops from `read`'s level-0 payload.
///
/// Tranche B added `view`/`delta` as level-0 scalars on `ReadResponse`
/// (spec §4a), and they are decision scalars that must stay inline under
/// `--report` — so this is no longer a *bare* single-line response the way
/// it was before that tranche (when `read` had no level-0 scalars at all).
/// What must still hold: `output` (bulky) is gone from the inline text, and
/// a `report=<path>` line is present alongside `view=`/`delta=`.
#[test]
fn test_read_report_text_is_view_delta_and_report_path() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-report-read", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "test-report-read", "echo REPORT_SCREEN_MARKER"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["--report", "read", "test-report-read"]),
        // Spill the report file's content back through stdout via a marker
        // pair, since Shell steps aren't NDJSON-wrapped — this deliberately
        // breaks NDJSON parsing so the panic message shows us the raw file.
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();

    let text = results[2].stdout.trim();
    assert!(
        text.contains("view="),
        "view is a decision scalar and must stay inline under --report: {text}"
    );
    assert!(
        text.contains("delta="),
        "delta is a decision scalar and must stay inline under --report: {text}"
    );
    assert!(
        !text.contains("output="),
        "output is bulky and must not appear inline under --report: {text}"
    );
    let report_line = text
        .lines()
        .find(|l| l.starts_with("report="))
        .expect("a report=<path> line must be present");
    let path = report_line.strip_prefix("report=").unwrap();
    assert!(
        path.ends_with(".json"),
        "report path should be a json file: {path}"
    );
}

#[test]
fn test_read_report_json_has_full_screen_in_spill_file() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "test-report-read2", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "test-report-read2", "echo REPORT_SCREEN_MARKER2"]),
        TestStep::Sleep(300),
        TestStep::Tcb(&["--report", "read", "test-report-read2", "--format", "json"]),
        // Re-run and cat the spilled file's content back out as a hand-built
        // NDJSON line (matching the schema `docker.rs` expects), so it lands
        // in `results` as an ordinary `CommandResult` instead of corrupting
        // the parse. `jq -Rs .` JSON-string-encodes the raw file bytes.
        TestStep::Shell(
            r#"REPORT=$(/usr/local/bin/tb --report --format json read test-report-read2 | jq -r .report)
printf '{"cmd_index":999,"stdout":%s,"stderr":"","exit_code":0,"elapsed_ms":0}\n' "$(cat "$REPORT" | jq -Rs .)""#,
        ),
    ]);

    results[0].assert_success();
    results[1].assert_success();
    results[2].assert_success();

    let json = results[2].json();
    assert!(
        json.get("output").is_none(),
        "output is bulky, dropped from inline summary"
    );
    let report = json["report"].as_str().expect("report path present");
    assert!(report.contains("tb-reports/tb-"));

    // results[3] is the hand-crafted line carrying the spilled file's content.
    let spilled = results[3].json();
    let output = spilled["output"]
        .as_str()
        .expect("spill has the full `output` field");
    assert!(
        output.contains("REPORT_SCREEN_MARKER2"),
        "spilled screen should contain the marker: {output}"
    );
    assert!(
        spilled["pane"]["name"] == "test-report-read2",
        "spill has the full pane object"
    );
}
