use crate::docker::*;

/// Test A: integrated run reports exit_code AND the visible pane output
/// contains no TB_EXIT sentinel marker.
///
/// The integration path sends the command verbatim (no wrapper), so the
/// TB_EXIT sentinel that the non-integrated sentinel path injects must never
/// appear in the pane or in tb's diff output.
///
/// Step indices (Tcb only; Sleep/Shell produce no results):
///   0 = mark
///   1 = send (source integration) — results[1] is the `tb send` JSON
///   2 = run false
///   3 = read
#[test]
fn test_integration_run_exit_code_no_sentinel() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "integ-run", "--pane", "$PANE1"]),
        TestStep::Tcb(&[
            "send",
            "integ-run",
            "source <(/usr/local/bin/tb init --bash)",
        ]),
        TestStep::Sleep(500),
        TestStep::Tcb(&["run", "integ-run", "false", "--format", "json"]),
        TestStep::Tcb(&["read", "integ-run", "--lines", "50", "--format", "json"]),
    ]);

    // mark
    results[0].assert_success();
    // send (tb send itself succeeds)
    results[1].assert_success();
    // run false — tb itself succeeds; the pane command failed
    results[2].assert_success();
    let run_json = results[2].json();
    // `run`'s status is hidden — hardcoded "completed" and gated out (spec
    // verification criterion 1).
    assert!(
        run_json.get("status").is_none(),
        "status hidden (always completed)"
    );
    assert_eq!(
        run_json["exit_code"], 1,
        "`false` exits 1, got: {:?}",
        run_json["exit_code"]
    );
    let diff = run_json["diff"].as_str().unwrap_or("");
    assert!(
        !diff.contains("TB_EXIT"),
        "integration path must not inject TB_EXIT into diff, got: {diff}"
    );

    // read — check visible pane content has no TB_EXIT marker
    results[3].assert_success();
    let read_json = results[3].json();
    let output = read_json["output"].as_str().unwrap_or("");
    assert!(
        !output.contains("TB_EXIT"),
        "TB_EXIT sentinel must not be visible in pane, got: {output}"
    );
}

/// Test B: sourcing the integration snippet preserves a pre-existing
/// PROMPT_COMMAND.  The user's hook must still fire after the integration
/// hook is prepended.
///
/// tb-integration.bash prepends `_tb_precmd` but keeps the original via:
///   PROMPT_COMMAND="_tb_precmd${PROMPT_COMMAND:+; $PROMPT_COMMAND}"
/// so any existing PROMPT_COMMAND value is run as a trailing sub-expression.
///
/// Step indices (Tcb only):
///   0 = mark
///   1 = send (export PROMPT_COMMAND)
///   2 = send (source integration)
///   3 = run true
///   4 = read
#[test]
fn test_integration_prompt_command_coexistence() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "integ-coex", "--pane", "$PANE1"]),
        // Install a PROMPT_COMMAND before sourcing integration
        TestStep::Tcb(&[
            "send",
            "integ-coex",
            "export PROMPT_COMMAND='echo PRE_EXISTING_MARK'",
        ]),
        TestStep::Sleep(200),
        // Now source the integration — it should prepend, not replace
        TestStep::Tcb(&[
            "send",
            "integ-coex",
            "source <(/usr/local/bin/tb init --bash)",
        ]),
        TestStep::Sleep(500),
        // Run a command — PROMPT_COMMAND fires after the command completes
        // (at the next prompt), so both _tb_precmd and the user's echo fire
        TestStep::Tcb(&["run", "integ-coex", "true", "--format", "json"]),
        // Read pane — should contain PRE_EXISTING_MARK from user's PROMPT_COMMAND
        TestStep::Tcb(&["read", "integ-coex", "--lines", "50", "--format", "json"]),
    ]);

    // mark
    results[0].assert_success();
    // send PROMPT_COMMAND export
    results[1].assert_success();
    // send source
    results[2].assert_success();
    // run true
    results[3].assert_success();
    let run_json = results[3].json();
    assert_eq!(run_json["exit_code"], 0, "`true` exits 0");

    // read
    results[4].assert_success();
    let read_json = results[4].json();
    let output = read_json["output"].as_str().unwrap_or("");
    assert!(
        output.contains("PRE_EXISTING_MARK"),
        "user's PROMPT_COMMAND must still fire after integration is installed, \
         pane output: {output}"
    );
}

/// Test C: integrated async — completion before await still resolves.
///
/// `false` finishes instantly.  By the time `tb await` is called, the
/// pane's _tb_precmd hook has already published @tb_done_<nonce>.
/// `await_integration` must not miss this (it polls the pane option first,
/// then uses `wait-for` only as a wake hint) so the already-completed handle
/// is resolved with exit_code == 1.
///
/// Step indices (Tcb only; Shell steps produce no results):
///   0 = mark
///   1 = send (source integration)
///                   [Shell: HANDLE=... produces no result]
///   2 = await $HANDLE
#[test]
fn test_integration_async_missed_edge() {
    let results = docker_test(&[
        TestStep::Tcb(&["mark", "iasync", "--pane", "$PANE1"]),
        TestStep::Tcb(&["send", "iasync", "source <(/usr/local/bin/tb init --bash)"]),
        TestStep::Sleep(500),
        // Capture handle: tb start's text output is the bare handle (spec §3).
        TestStep::Shell("HANDLE=$(/usr/local/bin/tb start iasync 'false')"),
        // `false` completes nearly instantly — give the pane's precmd hook a
        // moment to publish @tb_done_<nonce> before await is called.
        TestStep::Sleep(500),
        TestStep::Tcb(&["await", "$HANDLE", "--timeout", "30", "--format", "json"]),
    ]);

    // mark
    results[0].assert_success();
    // send (source integration)
    results[1].assert_success();
    // await result
    results[2].assert_success();
    let json = results[2].json();
    // status is hidden here too — the completed run hides it (spec's
    // run-family gate); exit_code is the branch-worthy field.
    assert!(json.get("status").is_none(), "status hidden when completed");
    assert!(
        json.get("exit_code").is_some(),
        "await on integrated command must include exit_code"
    );
    assert_ne!(
        json["exit_code"], 0,
        "`false` exits non-zero, got exit_code: {:?}",
        json["exit_code"]
    );
}
