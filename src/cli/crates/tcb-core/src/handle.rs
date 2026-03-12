use crate::error::{Result, TcbError};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Directory for handle file storage.
fn handles_dir() -> PathBuf {
    PathBuf::from("/tmp/tcb-handles")
}

/// Async command handle — persisted as JSON in /tmp/tcb-handles/.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Handle {
    pub id: String,
    pub pane_id: String,
    pub pane_name: Option<String>,
    pub command: String,
    /// "shell-integration" or "pipe-pane"
    pub mode: String,
    pub seq_id: String,
    /// "running", "completed", "cancelled", "pane_dead"
    pub status: String,
    /// Epoch seconds as f64 string
    pub started_at: String,
    /// Output temp file path (shell-integration: /tmp/tcb-out-{seq})
    pub output_file: String,
    /// Exit code file (shell-integration only)
    pub rc_file: Option<String>,
    /// Pipe-pane capture file (pipe-pane only)
    pub pipe_file: Option<String>,
    /// Start marker (pipe-pane only)
    pub start_marker: Option<String>,
    /// End marker (pipe-pane only)
    pub end_marker: Option<String>,
    /// tmux wait-for channel (shell-integration only)
    pub channel: Option<String>,
    // --- Result fields (populated on completion) ---
    pub exit_code: Option<i32>,
    pub output: Option<String>,
    pub elapsed: Option<String>,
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
    pub fn load(id: &str) -> Result<Handle> {
        let path = handles_dir().join(format!("{id}.json"));
        let json = std::fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                TcbError::HandleNotFound(id.to_string())
            } else {
                TcbError::Io(e)
            }
        })?;
        serde_json::from_str(&json)
            .map_err(|e| TcbError::CaptureError(format!("deserialize handle: {e}")))
    }

    /// Delete handle file from disk.
    pub fn delete(&self) {
        let path = handles_dir().join(format!("{}.json", self.id));
        std::fs::remove_file(&path).ok();
    }

    /// Remove temp files (output, rc, pipe) but keep the handle file.
    pub fn cleanup_files(&self) {
        std::fs::remove_file(&self.output_file).ok();
        if let Some(ref f) = self.rc_file {
            std::fs::remove_file(f).ok();
        }
        if let Some(ref f) = self.pipe_file {
            std::fs::remove_file(f).ok();
        }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_handle() -> Handle {
        Handle {
            id: "test-handle-123".to_string(),
            pane_id: "main:0.0".to_string(),
            pane_name: Some("infra".to_string()),
            command: "echo hello".to_string(),
            mode: "shell-integration".to_string(),
            seq_id: "abc123".to_string(),
            status: "running".to_string(),
            started_at: "1710000000.0".to_string(),
            output_file: "/tmp/tcb-out-abc123".to_string(),
            rc_file: Some("/tmp/tcb-out-abc123.rc".to_string()),
            pipe_file: None,
            start_marker: None,
            end_marker: None,
            channel: Some("tcb-abc123".to_string()),
            exit_code: None,
            output: None,
            elapsed: None,
        }
    }

    #[test]
    fn test_handle_save_load_delete() {
        let handle = test_handle();
        handle.save().unwrap();

        let loaded = Handle::load(&handle.id).unwrap();
        assert_eq!(loaded.id, handle.id);
        assert_eq!(loaded.pane_id, handle.pane_id);
        assert_eq!(loaded.command, handle.command);
        assert_eq!(loaded.status, "running");

        handle.delete();
        assert!(Handle::load(&handle.id).is_err());
    }

    #[test]
    fn test_handle_load_nonexistent() {
        let result = Handle::load("nonexistent-handle-xyz");
        assert!(result.is_err());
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
        let handle = test_handle();
        let json = serde_json::to_string(&handle).unwrap();
        let back: Handle = serde_json::from_str(&json).unwrap();
        assert_eq!(back.id, handle.id);
        assert_eq!(back.mode, handle.mode);
        assert_eq!(back.pane_name, handle.pane_name);
    }
}
