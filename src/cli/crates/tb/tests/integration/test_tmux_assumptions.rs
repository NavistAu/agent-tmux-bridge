use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// JSON record emitted by each probe script.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub probe: String,
    pub environment: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub setup: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub capture_before: String,
    #[serde(default)]
    pub capture_after: String,
    #[serde(default)]
    pub capture_before_hex: String,
    #[serde(default)]
    pub capture_after_hex: String,
    #[serde(default)]
    pub diff: String,
    #[serde(default)]
    pub expected_diff: String,
    pub assumption_holds: Option<bool>,
    #[serde(default)]
    pub pipe_pane_output: String,
    #[serde(default)]
    pub pipe_pane_output_hex: String,
    #[serde(default)]
    pub pane_current_command: String,
    #[serde(default)]
    pub tmux_options: serde_json::Value,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub wait_stable_timed_out: bool,
}

/// Resolve the workspace root (4 levels up from CARGO_MANIFEST_DIR).
fn workspace_root() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Path to the tmux-assumptions test directory.
fn assumptions_dir() -> PathBuf {
    workspace_root().join("tests/tmux-assumptions")
}

/// Path to the probe scripts directory.
fn probe_dir() -> PathBuf {
    assumptions_dir().join("probe")
}

/// Discover all probe script paths (relative names like "send-keys/01-literal-text"),
/// excluding harness.sh.
fn discover_probes() -> Vec<String> {
    let probe_root = probe_dir();
    let mut probes = Vec::new();

    for category in &["send-keys", "capture-pane", "pipe-pane", "tmux-config"] {
        let dir = probe_root.join(category);
        if !dir.is_dir() {
            continue;
        }
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("failed to read probe directory")
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.ends_with(".sh") && name != "harness.sh"
            })
            .map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let stem = name.strip_suffix(".sh").unwrap().to_string();
                format!("{category}/{stem}")
            })
            .collect();
        entries.sort();
        probes.extend(entries);
    }

    probes
}

/// Discover all environment names by reading Dockerfile.* files (excluding .base).
fn discover_environments() -> Vec<String> {
    let dir = assumptions_dir();
    let mut envs: Vec<String> = std::fs::read_dir(&dir)
        .expect("failed to read assumptions directory")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("Dockerfile.") && name != "Dockerfile.base" && name != "Dockerfile.integration" {
                Some(name.strip_prefix("Dockerfile.").unwrap().to_string())
            } else {
                None
            }
        })
        .collect();
    envs.sort();
    envs
}

/// Run a single probe in a given environment via Docker.
/// Returns a ProbeResult (with status="error" on failure).
fn run_probe(env: &str, probe: &str) -> ProbeResult {
    let probe_root = probe_dir();
    let probe_script = format!("{probe}.sh");
    let image = format!("tcb-test-{env}");

    let output = Command::new("docker")
        .args([
            "run",
            "--rm",
            "-e",
            &format!("PROBE_ENV={env}"),
            "-e",
            &format!("PROBE_NAME={probe}"),
            "-v",
            &format!("{}:/opt/probe/scripts:ro", probe_root.display()),
            &image,
            &format!("/opt/probe/scripts/{probe_script}"),
        ])
        .output();

    let output = match output {
        Ok(o) => o,
        Err(e) => {
            return make_error_result(
                probe,
                env,
                &format!("failed to spawn docker: {e}"),
            );
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return make_error_result(
            probe,
            env,
            &format!(
                "docker exited with {}: {}",
                output.status,
                stderr.chars().take(500).collect::<String>()
            ),
        );
    }

    let stdout = String::from_utf8_lossy(&output.stdout);

    match serde_json::from_str::<ProbeResult>(&stdout) {
        Ok(result) => result,
        Err(e) => make_error_result(
            probe,
            env,
            &format!(
                "bad JSON: {e}\nstdout: {}",
                stdout.chars().take(500).collect::<String>()
            ),
        ),
    }
}

/// Construct an error ProbeResult when the probe fails to run or parse.
fn make_error_result(probe: &str, env: &str, notes: &str) -> ProbeResult {
    ProbeResult {
        probe: probe.to_string(),
        environment: env.to_string(),
        description: String::new(),
        setup: String::new(),
        action: String::new(),
        capture_before: String::new(),
        capture_after: String::new(),
        capture_before_hex: String::new(),
        capture_after_hex: String::new(),
        diff: String::new(),
        expected_diff: String::new(),
        assumption_holds: None,
        pipe_pane_output: String::new(),
        pipe_pane_output_hex: String::new(),
        pane_current_command: String::new(),
        tmux_options: serde_json::Value::Null,
        notes: notes.to_string(),
        status: "error".to_string(),
        wait_stable_timed_out: false,
    }
}

/// Generate a markdown matrix table from probe results.
/// Rows are probes, columns are environments. Cells show status icons.
fn generate_matrix(results: &[ProbeResult]) -> String {
    let mut envs: Vec<String> = results.iter().map(|r| r.environment.clone()).collect();
    envs.sort();
    envs.dedup();

    let mut probes: Vec<String> = results.iter().map(|r| r.probe.clone()).collect();
    probes.sort();
    probes.dedup();

    let mut out = String::new();

    // Header
    out.push_str("| Probe |");
    for env in &envs {
        out.push_str(&format!(" {env} |"));
    }
    out.push('\n');

    // Separator
    out.push_str("|-------|");
    for _ in &envs {
        out.push_str("------|");
    }
    out.push('\n');

    // Rows
    for probe in &probes {
        out.push_str(&format!("| {probe} |"));
        for env in &envs {
            let cell = results
                .iter()
                .find(|r| r.probe == *probe && r.environment == *env)
                .map(|r| status_icon(r))
                .unwrap_or("-");
            out.push_str(&format!(" {cell} |"));
        }
        out.push('\n');
    }

    out
}

/// Map a ProbeResult to a status icon for the matrix.
fn status_icon(r: &ProbeResult) -> &'static str {
    match r.status.as_str() {
        "error" | "setup_failure" => "ERR",
        _ => match r.assumption_holds {
            Some(true) => "PASS",
            Some(false) => "FAIL",
            None => "OK",
        },
    }
}

/// Generate the discoveries markdown section: notable findings per probe/env.
fn generate_discoveries(results: &[ProbeResult]) -> String {
    let mut out = String::from("# Discoveries\n\n");

    // Group failures and errors
    let issues: Vec<&ProbeResult> = results
        .iter()
        .filter(|r| {
            r.status == "error"
                || r.status == "setup_failure"
                || r.assumption_holds == Some(false)
                || r.wait_stable_timed_out
        })
        .collect();

    if issues.is_empty() {
        out.push_str("No issues found. All probes passed or returned neutral results.\n");
        return out;
    }

    out.push_str(&format!("{} notable results:\n\n", issues.len()));

    for r in &issues {
        out.push_str(&format!("## {} / {}\n\n", r.probe, r.environment));
        out.push_str(&format!("- **Status:** {}\n", r.status));
        if let Some(holds) = r.assumption_holds {
            out.push_str(&format!("- **Assumption holds:** {holds}\n"));
        }
        if r.wait_stable_timed_out {
            out.push_str("- **Wait stable timed out:** true\n");
        }
        if !r.notes.is_empty() {
            out.push_str(&format!("- **Notes:** {}\n", r.notes));
        }
        if !r.diff.is_empty() {
            out.push_str(&format!(
                "\n<details><summary>Diff</summary>\n\n```\n{}\n```\n\n</details>\n",
                r.diff
            ));
        }
        out.push('\n');
    }

    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// Run all probes across all environments.
/// This takes ~10 minutes, so it is ignored by default.
#[test]
#[ignore]
fn test_run_all_probes() {
    let envs = discover_environments();
    let probes = discover_probes();

    eprintln!(
        "Running {} probes x {} environments = {} combinations",
        probes.len(),
        envs.len(),
        probes.len() * envs.len()
    );

    let mut results = Vec::new();
    let total = probes.len() * envs.len();
    let mut done = 0;

    for env in &envs {
        for probe in &probes {
            done += 1;
            eprintln!("[{done}/{total}] {env} / {probe}");
            let result = run_probe(env, probe);
            eprintln!(
                "  -> status={} assumption_holds={:?}",
                result.status, result.assumption_holds
            );
            results.push(result);
        }
    }

    // Write results
    let results_dir = assumptions_dir().join("results");
    std::fs::create_dir_all(&results_dir).expect("failed to create results directory");

    // matrix.json
    let json = serde_json::to_string_pretty(&results).expect("failed to serialize results");
    std::fs::write(results_dir.join("matrix.json"), &json).expect("failed to write matrix.json");

    // matrix.md
    let matrix_md = generate_matrix(&results);
    std::fs::write(results_dir.join("matrix.md"), &matrix_md).expect("failed to write matrix.md");

    // discoveries.md
    let discoveries_md = generate_discoveries(&results);
    std::fs::write(results_dir.join("discoveries.md"), &discoveries_md)
        .expect("failed to write discoveries.md");

    // Summary
    let ok_count = results.iter().filter(|r| r.status == "ok").count();
    let err_count = results
        .iter()
        .filter(|r| r.status == "error" || r.status == "setup_failure")
        .count();
    let pass_count = results
        .iter()
        .filter(|r| r.assumption_holds == Some(true))
        .count();
    let fail_count = results
        .iter()
        .filter(|r| r.assumption_holds == Some(false))
        .count();

    eprintln!("\n=== Summary ===");
    eprintln!("Total:  {}", results.len());
    eprintln!("OK:     {ok_count}");
    eprintln!("PASS:   {pass_count}");
    eprintln!("FAIL:   {fail_count}");
    eprintln!("ERROR:  {err_count}");
    eprintln!("\nResults written to {}", results_dir.display());

    // The full matrix test does not assert — it is observational.
    // Individual tests below assert specific probes.
}

#[test]
fn test_bash_literal_text() {
    let result = run_probe("bash", "send-keys/01-literal-text");
    assert_eq!(
        result.status, "ok",
        "probe failed: {}",
        result.notes
    );
}

#[test]
fn test_zsh_vi_escape_sequences() {
    let result = run_probe("zsh-vi", "send-keys/03-escape-sequences");
    assert_eq!(
        result.status, "ok",
        "probe failed: {}",
        result.notes
    );
}
