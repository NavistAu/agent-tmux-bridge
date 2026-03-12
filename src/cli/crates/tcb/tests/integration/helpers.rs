use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Generate a unique test session name to avoid conflicts between parallel tests.
pub fn unique_session_name() -> String {
    let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    format!("tcb-test-{pid}-{id}")
}

/// Create a test tmux session with two panes.
/// Returns (session_name, pane1_id, pane2_id).
pub fn setup_test_session() -> (String, String, String) {
    let session = unique_session_name();

    // Kill any leftover session with this name
    let _ = Command::new("tmux")
        .args(["kill-session", "-t", &session])
        .output();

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

    (session, panes[0].clone(), panes[1].clone())
}

/// Tear down a test tmux session.
pub fn teardown_test_session(session: &str) {
    let _ = Command::new("tmux")
        .args(["kill-session", "-t", session])
        .output();
}

/// Source shell integration in a test pane so __tcb_exec is available.
pub fn source_shell_integration(tcb: &std::path::Path, pane_id: &str) {
    let tcb_path = tcb.display();
    Command::new("tmux")
        .args([
            "send-keys",
            "-t",
            pane_id,
            "-l",
            &format!("eval \"$({tcb_path} shell-init)\""),
        ])
        .output()
        .unwrap();
    Command::new("tmux")
        .args(["send-keys", "-t", pane_id, "Enter"])
        .output()
        .unwrap();
    // Wait for sourcing to complete
    std::thread::sleep(std::time::Duration::from_millis(1500));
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
