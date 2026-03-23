use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Generate a unique test session name to avoid conflicts between parallel tests.
pub fn unique_session_name() -> String {
    let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    format!("tcb-test-{pid}-{id}")
}

/// RAII guard that kills the tmux session on drop (even on panic).
pub struct TestSession {
    pub session: String,
    pub pane1: String,
    pub pane2: String,
}

impl Drop for TestSession {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["kill-session", "-t", &self.session])
            .output();
    }
}

/// Create a test tmux session with two panes.
/// Returns a TestSession guard that auto-cleans on drop.
pub fn setup_test_session() -> TestSession {
    // Clean up any stale sessions from this PID
    let pid = std::process::id();
    let prefix = format!("tcb-test-{pid}-");
    if let Ok(output) = Command::new("tmux")
        .args(["list-sessions", "-F", "#{session_name}"])
        .output()
    {
        for session in String::from_utf8_lossy(&output.stdout).lines() {
            if session.starts_with(&prefix) {
                let _ = Command::new("tmux")
                    .args(["kill-session", "-t", session])
                    .output();
            }
        }
    }

    let session = unique_session_name();

    // Create session (detached)
    let output = Command::new("tmux")
        .args(["new-session", "-d", "-s", &session, "-x", "120", "-y", "40"])
        .output()
        .expect("failed to create test tmux session");
    assert!(
        output.status.success(),
        "new-session failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Split to create second pane
    Command::new("tmux")
        .args(["split-window", "-t", &session, "-h"])
        .output()
        .expect("failed to split test pane");

    // Get pane IDs
    let output = Command::new("tmux")
        .args([
            "list-panes",
            "-t",
            &session,
            "-F",
            "#{session_name}:#{window_index}.#{pane_index}",
        ])
        .output()
        .expect("failed to list test panes");

    let panes: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|s| s.to_string())
        .collect();

    assert!(
        panes.len() >= 2,
        "expected at least 2 panes, got {}",
        panes.len()
    );

    // Small delay for shells to initialize
    std::thread::sleep(std::time::Duration::from_millis(500));

    TestSession {
        session,
        pane1: panes[0].clone(),
        pane2: panes[1].clone(),
    }
}

/// Get the path to the tcb binary (built by cargo).
pub fn tcb_bin() -> std::path::PathBuf {
    // cargo sets this env var for integration tests
    let mut path = std::path::PathBuf::from(env!("CARGO_BIN_EXE_tcb"));
    // Fallback: look relative to manifest dir
    if !path.exists() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
        path = workspace_root.join("target/debug/tcb");
    }
    assert!(path.exists(), "tcb binary not found at {}", path.display());
    path
}
