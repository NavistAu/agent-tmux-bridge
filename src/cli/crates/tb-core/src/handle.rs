use crate::error::{Result, TcbError};
use crate::pane_id::PaneId;
use crate::tmux;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How an async handle detects completion and exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CaptureStrategy {
    /// Shell integration: nonce-keyed pane options (Plan 2).
    Integration,
    /// Break-glass sentinel via pipe-pane temp file.
    Sentinel,
    /// No exit code; stabilization diff (non-shell panes).
    #[default]
    Diff,
}

/// Directory for handle file storage. Uses the system temp dir (honoring
/// `$TMPDIR`) so it lands in a writable, per-user location rather than a
/// hardcoded `/tmp`. Resolved consistently across all tb invocations of the
/// same user/session, so handles written by `tb start` are found by `tb poll`.
fn handles_dir() -> PathBuf {
    std::env::temp_dir().join("tb-handles")
}

/// Async command handle — persisted as JSON in the temp handles dir (see
/// `handles_dir`, honoring `$TMPDIR`).
///
/// `pane_id` is the stable `%N` id; `server_pid` tags the tmux server that
/// issued that id. If the tmux server restarts, `%N` is reassigned, so we
/// use `server_pid` to detect stale handles and reject them on load.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Handle {
    pub id: String,
    pub pane_id: PaneId,
    /// tmux server PID at handle creation. Used to invalidate the handle
    /// if the server has since restarted (which resets all `%N` ids).
    pub server_pid: String,
    pub pane_name: Option<String>,
    pub command: String,
    /// "running", "completed", "cancelled", "pane_dead"
    pub status: String,
    /// Epoch seconds as f64 string
    pub started_at: String,
    /// Pane content captured before command was sent
    pub before_snapshot: String,
    // --- Result fields (populated on completion) ---
    #[serde(default)]
    pub diff: Option<String>,
    #[serde(default)]
    pub elapsed: Option<String>,
    /// Rolling window of recent poll captures, oldest first, capped at the
    /// stability predicate's window size (`stability::Stability`'s 5
    /// samples — see `capture::poll_handle`). Persisted across `tb poll`
    /// invocations so the volatility-tolerant comparator has enough history
    /// to classify an animated line even though each poll only takes one
    /// sample. Not included in output responses — internal bookkeeping only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub poll_samples: Vec<String>,
    /// Detected pane type at command start (drives the capture strategy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane_kind: Option<crate::pane_kind::PaneKind>,
    /// How completion + exit code are detected. Always serialized (meaningful
    /// when inspecting a handle); defaults to `Diff` for pre-Phase-6 handles.
    #[serde(default)]
    pub capture_strategy: CaptureStrategy,
    /// Correlation nonce for sentinel/integration strategies. The integration
    /// wait-for channel is derived from it as `tb_done_<nonce>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
    /// pipe-pane temp file path (sentinel strategy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipe_file: Option<String>,
    /// Exit code, populated on completion (None = unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

impl Handle {
    /// Save handle to disk as JSON.
    pub fn save(&self) -> Result<()> {
        let dir = handles_dir();
        std::fs::create_dir_all(&dir).map_err(TcbError::Io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok();
        }
        let path = dir.join(format!("{}.json", self.id));
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| TcbError::CaptureError(format!("serialize handle: {e}")))?;
        std::fs::write(&path, json).map_err(TcbError::Io)?;
        Ok(())
    }

    /// Load a handle from disk by ID.
    ///
    /// Validates that the handle's `server_pid` matches the current tmux
    /// server. If the server has restarted (or is gone), the handle file is
    /// deleted and `HandleNotFound` is returned — a stale `%N` cannot be
    /// meaningfully acted on.
    pub fn load(id: &str) -> Result<Handle> {
        let path = handles_dir().join(format!("{id}.json"));
        let json = std::fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                TcbError::HandleNotFound(id.to_string())
            } else {
                TcbError::Io(e)
            }
        })?;
        let handle: Handle = serde_json::from_str(&json).map_err(|_| {
            // Corrupt or incompatible file — remove it and report not-found.
            let _ = std::fs::remove_file(&path);
            TcbError::HandleNotFound(id.to_string())
        })?;

        match tmux::server_pid() {
            Ok(pid) if pid == handle.server_pid => Ok(handle),
            _ => {
                // Server gone or restarted — handle refers to a dead %N.
                let _ = std::fs::remove_file(&path);
                Err(TcbError::HandleNotFound(id.to_string()))
            }
        }
    }

    /// Delete handle file from disk.
    pub fn delete(&self) {
        let path = handles_dir().join(format!("{}.json", self.id));
        std::fs::remove_file(&path).ok();
    }

    /// Compute elapsed time from started_at to now.
    pub fn compute_elapsed(&self) -> String {
        use std::time::{SystemTime, UNIX_EPOCH};
        let started: f64 = self.started_at.parse().unwrap_or(0.0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        format!("{:.1}s", now - started)
    }

    /// List all handle IDs currently stored.
    pub fn list_all() -> Result<Vec<String>> {
        let dir = handles_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut ids = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(TcbError::Io)? {
            let entry = entry.map_err(TcbError::Io)?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                if let Some(name) = path.file_stem() {
                    ids.push(name.to_string_lossy().to_string());
                }
            }
        }
        Ok(ids)
    }

    /// Remove handle files whose `server_pid` does not match the current
    /// tmux server (or whose files are corrupt). Returns the number of
    /// files deleted.
    ///
    /// Called at the top of `tb start` to keep the handles dir from
    /// accumulating orphaned state after tmux server restarts.
    pub fn gc_stale() -> Result<u32> {
        let dir = handles_dir();
        if !dir.exists() {
            return Ok(0);
        }
        let current_pid = tmux::server_pid().ok();
        let mut removed = 0u32;
        for entry in std::fs::read_dir(&dir).map_err(TcbError::Io)? {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let json = match std::fs::read_to_string(&path) {
                Ok(j) => j,
                Err(_) => continue,
            };
            let handle: Handle = match serde_json::from_str(&json) {
                Ok(h) => h,
                Err(_) => {
                    // Corrupt or old-format file — remove.
                    if std::fs::remove_file(&path).is_ok() {
                        removed += 1;
                    }
                    continue;
                }
            };
            let stale = match &current_pid {
                Some(pid) => *pid != handle.server_pid,
                None => true, // server gone entirely
            };
            if stale && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_handle() -> Handle {
        Handle {
            id: "test-handle-123".to_string(),
            pane_id: PaneId::parse("%0").unwrap(),
            server_pid: "99999".to_string(),
            pane_name: Some("infra".to_string()),
            command: "echo hello".to_string(),
            status: "running".to_string(),
            started_at: "1710000000.0".to_string(),
            before_snapshot: "old content\nprompt$".to_string(),
            diff: None,
            elapsed: None,
            poll_samples: Vec::new(),
            pane_kind: None,
            capture_strategy: CaptureStrategy::Diff,
            nonce: None,
            pipe_file: None,
            exit_code: None,
        }
    }

    #[test]
    fn test_handle_save_and_delete() {
        let handle = test_handle();
        handle.save().unwrap();
        // Don't call load() — it validates server_pid which won't match in a
        // test env. Just verify save wrote something and delete cleans up.
        let path = handles_dir().join(format!("{}.json", handle.id));
        assert!(path.exists());
        handle.delete();
        assert!(!path.exists());
    }

    #[test]
    fn test_handle_load_nonexistent() {
        let result = Handle::load("nonexistent-handle-xyz");
        assert!(matches!(result, Err(TcbError::HandleNotFound(_))));
    }

    #[test]
    fn test_handle_list_all() {
        let h1 = Handle {
            id: "test-list-a".to_string(),
            ..test_handle()
        };
        let h2 = Handle {
            id: "test-list-b".to_string(),
            ..test_handle()
        };
        h1.save().unwrap();
        h2.save().unwrap();

        let ids = Handle::list_all().unwrap();
        assert!(ids.contains(&"test-list-a".to_string()));
        assert!(ids.contains(&"test-list-b".to_string()));

        h1.delete();
        h2.delete();
    }

    #[test]
    fn test_handle_serialization_roundtrip() {
        let mut handle = test_handle();
        // Non-default Phase 6 state must survive a round-trip.
        handle.capture_strategy = CaptureStrategy::Sentinel;
        handle.nonce = Some("abc_123".to_string());
        handle.pipe_file = Some("/tmp/tb-pipe-abc_123".to_string());
        handle.exit_code = Some(1);
        let json = serde_json::to_string(&handle).unwrap();
        let back: Handle = serde_json::from_str(&json).unwrap();
        assert_eq!(back.id, handle.id);
        assert_eq!(back.pane_name, handle.pane_name);
        assert_eq!(back.pane_id, handle.pane_id);
        assert_eq!(back.server_pid, handle.server_pid);
        assert_eq!(back.capture_strategy, CaptureStrategy::Sentinel);
        assert_eq!(back.nonce.as_deref(), Some("abc_123"));
        assert_eq!(back.pipe_file.as_deref(), Some("/tmp/tb-pipe-abc_123"));
        assert_eq!(back.exit_code, Some(1));
    }

    #[test]
    fn test_handle_loads_old_json_without_new_fields() {
        // Old handle JSON (pre-Phase-6) must still deserialize, with new
        // fields defaulting to None/Diff.
        let old = r#"{
            "id":"h1","pane_id":"%0","server_pid":"1","pane_name":null,
            "command":"echo hi","status":"running","started_at":"1.0",
            "before_snapshot":"","diff":null,"elapsed":null
        }"#;
        let h: Handle = serde_json::from_str(old).unwrap();
        assert_eq!(h.capture_strategy, CaptureStrategy::Diff);
        assert_eq!(h.exit_code, None);
        assert_eq!(h.nonce, None);
    }

    #[test]
    fn test_gc_stale_removes_corrupt_files() {
        let dir = handles_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let corrupt_path = dir.join("gc-corrupt-test.json");
        std::fs::write(&corrupt_path, "{not valid json").unwrap();
        let removed = Handle::gc_stale().unwrap();
        assert!(removed >= 1);
        assert!(!corrupt_path.exists());
    }
}
