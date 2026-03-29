use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;

/// Result of a single tcb command executed inside Docker.
#[derive(Debug)]
pub struct CommandResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub elapsed_ms: u64,
}

impl CommandResult {
    /// Parse stdout as JSON. Panics if not valid JSON.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|e| panic!("stdout is not valid JSON: {e}\nstdout: {}", self.stdout))
    }

    /// Assert the command succeeded (exit code 0).
    pub fn assert_success(&self) {
        assert_eq!(
            self.exit_code, 0,
            "expected success, got exit code {}: stderr={}",
            self.exit_code, self.stderr
        );
    }

    /// Assert the command failed (exit code != 0).
    pub fn assert_failure(&self) {
        assert_ne!(
            self.exit_code, 0,
            "expected failure, got exit code 0: stdout={}",
            self.stdout
        );
    }
}

/// A step in a Docker test sequence.
pub enum TestStep<'a> {
    /// Run a tcb command with the given arguments.
    Tcb(&'a [&'a str]),
    /// Sleep for the given number of milliseconds.
    Sleep(u64),
    /// Run an arbitrary shell command (for setup, e.g. writing files).
    Shell(&'a str),
    /// Start the tcb-vault daemon in the background.
    StartVault,
    /// Stop the tcb-vault daemon.
    StopVault,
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

/// Directory for Linux binaries built via Docker.
fn linux_bin_dir() -> PathBuf {
    workspace_root().join("target/linux-docker")
}

/// Build tcb and tcb-vault for Linux (to run inside Docker containers).
/// Uses a Docker container with Rust to compile. Cached via Once so it
/// only runs once per test suite invocation.
static BUILD_LINUX_BINS: Once = Once::new();

fn ensure_linux_binaries() {
    BUILD_LINUX_BINS.call_once(|| {
        let ws = workspace_root();
        let out_dir = linux_bin_dir();
        std::fs::create_dir_all(&out_dir).expect("failed to create linux bin dir");

        eprintln!("Building tcb + tcb-vault for Linux (first run only)...");

        let output = Command::new("docker")
            .args([
                "run",
                "--rm",
                "-v",
                &format!("{}:/src:ro", ws.join("src/cli").display()),
                "-v",
                &format!("{}:/output", out_dir.display()),
                // Use a Rust image matching our toolchain
                "rust:1.86",
                "bash",
                "-c",
                // Build both binaries; copy to /output
                "cd /src && cargo build -p tcb -p tcb-vault --target-dir /tmp/target \
                 && cp /tmp/target/debug/tcb /tmp/target/debug/tcb-vault /output/ \
                 && chmod 755 /output/tcb /output/tcb-vault",
            ])
            .output()
            .expect("failed to run docker build");

        if !output.status.success() {
            panic!(
                "Linux binary build failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }

        let tcb = out_dir.join("tcb");
        let vault = out_dir.join("tcb-vault");
        assert!(tcb.exists(), "tcb Linux binary not found after build");
        assert!(vault.exists(), "tcb-vault Linux binary not found after build");
        eprintln!("Linux binaries built successfully.");
    });
}

/// Get the path to the Linux tcb binary (built via Docker).
fn linux_tcb_bin() -> PathBuf {
    ensure_linux_binaries();
    linux_bin_dir().join("tcb")
}

/// Get the path to the Linux tcb-vault binary (built via Docker).
fn linux_vault_bin() -> PathBuf {
    ensure_linux_binaries();
    linux_bin_dir().join("tcb-vault")
}

/// Generate a bash test script from a sequence of steps.
/// The script outputs NDJSON: one JSON object per Tcb step with fields:
/// cmd_index, stdout, stderr, exit_code, elapsed_ms
fn generate_script(steps: &[TestStep]) -> String {
    let mut script = String::from("#!/bin/bash\n");

    let mut cmd_index = 0;
    for step in steps {
        match step {
            TestStep::Tcb(args) => {
                // Build the tcb command line
                let args_str: Vec<String> = args.iter().map(|a| shell_escape(a)).collect();
                let cmd_line = format!("/usr/local/bin/tcb {}", args_str.join(" "));

                script.push_str(&format!(
                    r#"
START_NS=$(date +%s%N 2>/dev/null || echo 0)
CMD_STDOUT=$({cmd_line} 2>/tmp/_tcb_stderr_{cmd_index})
CMD_EXIT=$?
END_NS=$(date +%s%N 2>/dev/null || echo 0)
CMD_STDERR=$(cat /tmp/_tcb_stderr_{cmd_index})
ELAPSED_MS=$(( (END_NS - START_NS) / 1000000 ))
printf '{{"cmd_index":{cmd_index},"stdout":%s,"stderr":%s,"exit_code":%d,"elapsed_ms":%d}}\n' \
    "$(printf '%s' "$CMD_STDOUT" | jq -Rs .)" \
    "$(printf '%s' "$CMD_STDERR" | jq -Rs .)" \
    "$CMD_EXIT" \
    "$ELAPSED_MS"
"#
                ));
                cmd_index += 1;
            }
            TestStep::Sleep(ms) => {
                let secs = *ms as f64 / 1000.0;
                script.push_str(&format!("sleep {secs:.3}\n"));
            }
            TestStep::Shell(cmd) => {
                script.push_str(cmd);
                script.push('\n');
            }
            TestStep::StartVault => {
                script.push_str(
                    r#"
/usr/local/bin/tcb-vault &
VAULT_PID=$!
# Wait for socket to appear
for i in $(seq 1 30); do
    VAULT_SOCK="/tmp/tcb-vault-$(id -u).sock"
    [ -S "$VAULT_SOCK" ] && break
    sleep 0.1
done
"#,
                );
            }
            TestStep::StopVault => {
                script.push_str(
                    r#"
if [ -n "${VAULT_PID:-}" ]; then
    kill "$VAULT_PID" 2>/dev/null || true
    wait "$VAULT_PID" 2>/dev/null || true
fi
"#,
                );
            }
        }
    }

    script
}

/// Shell-escape a string for use in a bash command.
/// Strings like "$PANE1" are passed through unquoted to allow variable expansion.
fn shell_escape(s: &str) -> String {
    // Allow shell variable references through unquoted
    if s.starts_with('$') && s[1..].chars().all(|c| c.is_alphanumeric() || c == '_') {
        return s.to_string();
    }
    if s.chars()
        .all(|c| c.is_alphanumeric() || c == '-' || c == '_' || c == '.' || c == '/' || c == ':')
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// Run a sequence of test steps inside a Docker container.
/// Returns one CommandResult per Tcb step (Sleep/Shell/Vault steps produce no output).
pub fn docker_test(steps: &[TestStep]) -> Vec<CommandResult> {
    let script = generate_script(steps);
    let tcb = linux_tcb_bin();
    let vault = linux_vault_bin();

    // Write script to a temp file
    let script_path = std::env::temp_dir().join(format!(
        "tcb-docker-test-{}-{}.sh",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&script_path, &script).expect("failed to write test script");

    let output = Command::new("docker")
        .args([
            "run",
            "--rm",
            "-v",
            &format!("{}:/usr/local/bin/tcb:ro", tcb.display()),
            "-v",
            &format!("{}:/usr/local/bin/tcb-vault:ro", vault.display()),
            "-v",
            &format!("{}:/tmp/test-script.sh:ro", script_path.display()),
            "tcb-test-integration",
            "/tmp/test-script.sh",
        ])
        .output()
        .expect("failed to run docker");

    // Clean up temp script
    let _ = std::fs::remove_file(&script_path);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let docker_stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() && stdout.trim().is_empty() {
        panic!(
            "docker run failed with exit {}: {}",
            output.status, docker_stderr
        );
    }

    // Parse NDJSON output
    let mut results = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parsed: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => panic!("failed to parse NDJSON line: {e}\nline: {line}\nfull stdout: {stdout}\ndocker stderr: {docker_stderr}"),
        };

        let cmd_stdout = parsed["stdout"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let cmd_stderr = parsed["stderr"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let exit_code = parsed["exit_code"].as_i64().unwrap_or(-1) as i32;
        let elapsed_ms = parsed["elapsed_ms"].as_u64().unwrap_or(0);

        results.push(CommandResult {
            stdout: cmd_stdout,
            stderr: cmd_stderr,
            exit_code,
            elapsed_ms,
        });
    }

    results
}

/// Convenience: run a simple sequence of tcb commands (no sleeps).
pub fn docker_tcb_test(commands: &[&[&str]]) -> Vec<CommandResult> {
    let steps: Vec<TestStep> = commands.iter().map(|c| TestStep::Tcb(c)).collect();
    docker_test(&steps)
}
