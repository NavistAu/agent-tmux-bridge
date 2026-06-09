use crate::capture::{get_pane_command, strip_ansi};
use crate::error::Result;
use crate::pane_id::PaneId;
use crate::tmux;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

/// Path for the persisted mode signatures. Uses the system temp dir
/// (honoring `$TMPDIR`) rather than a hardcoded `/tmp`.
fn signature_path() -> std::path::PathBuf {
    std::env::temp_dir().join("tb-signatures.json")
}

/// Stored signature for a process's mode indicators.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeSignature {
    pub insert_snapshot: String,
    pub normal_snapshot: String,
    pub signature_diff: String,
    pub has_visible_indicator: bool,
    pub injected_indicator: Option<String>,
}

/// Persistent store of process -> ModeSignature mappings.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SignatureStore {
    pub signatures: HashMap<String, ModeSignature>,
}

impl SignatureStore {
    pub fn load() -> Self {
        match std::fs::read_to_string(signature_path()) {
            Ok(data) => serde_json::from_str(&data).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<()> {
        let data = serde_json::to_string_pretty(self)
            .map_err(|e| crate::error::TcbError::CaptureError(e.to_string()))?;
        std::fs::write(signature_path(), data)
            .map_err(crate::error::TcbError::Io)?;
        Ok(())
    }

    pub fn get(&self, process: &str) -> Option<&ModeSignature> {
        self.signatures.get(process)
    }

    pub fn insert(&mut self, process: String, sig: ModeSignature) {
        self.signatures.insert(process, sig);
    }
}

/// Result returned from calibration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub process: String,
    pub detected_mode: String,
    pub has_visible_indicator: bool,
    pub insert_snapshot: String,
    pub normal_snapshot: String,
    pub calibrated: bool,
    pub injected_indicator: Option<String>,
}

/// Result returned from fast mode check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeCheckResult {
    pub process: String,
    pub mode: Option<String>,
    pub needs_calibration: bool,
    pub no_indicator: bool,
}

/// Configuration for the probe.
#[derive(Debug, Clone)]
pub struct ProbeConfig {
    /// The key character to send (e.g., "A" or "i").
    pub key_char: String,
    /// Whether to end in insert mode after calibration.
    pub end_in_insert: bool,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            key_char: "A".to_string(),
            end_in_insert: false,
        }
    }
}

/// Get the last non-empty line from captured pane content.
fn last_line(capture: &str) -> String {
    capture
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_string()
}

/// Wait for pane content to stabilize with a short interval (two captures 50ms apart).
fn wait_stable_short(pane: &PaneId) -> Result<()> {
    std::thread::sleep(Duration::from_millis(50));
    let first = tmux::capture_pane(pane, 500)?;
    std::thread::sleep(Duration::from_millis(50));
    let second = tmux::capture_pane(pane, 500)?;
    if first != second {
        // One more round
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Run the calibration probe on a pane to detect vi mode and capture signatures.
///
/// Sends `{key_char}123` to the pane, examines the diff to detect whether the
/// pane is in insert mode (all chars appear) or normal mode (key_char was
/// interpreted as a vi command).
pub fn calibrate(pane: &PaneId, config: &ProbeConfig) -> Result<ProbeResult> {
    let process = get_pane_command(pane)?;

    // Check cache first
    let store = SignatureStore::load();
    if let Some(sig) = store.get(&process) {
        return Ok(ProbeResult {
            process,
            detected_mode: "unknown".to_string(),
            has_visible_indicator: sig.has_visible_indicator,
            insert_snapshot: sig.insert_snapshot.clone(),
            normal_snapshot: sig.normal_snapshot.clone(),
            calibrated: false,
            injected_indicator: sig.injected_indicator.clone(),
        });
    }

    // Capture before state
    let before = strip_ansi(&tmux::capture_pane(pane, 500)?);

    // Send the probe sequence: key_char + "123"
    tmux::send_keys(pane, &format!("{}123", config.key_char), true)?;
    wait_stable_short(pane)?;

    // Capture after state and compute diff
    let after = strip_ansi(&tmux::capture_pane(pane, 500)?);
    let diff = crate::capture::compute_diff(&before, &after);

    // Detect mode from the diff
    let probe_text = format!("{}123", config.key_char);
    let detected_mode = if diff.contains(&probe_text) {
        "insert".to_string()
    } else if diff.contains("123") {
        "normal".to_string()
    } else {
        "unknown".to_string()
    };

    // Clean up: backspace to remove injected characters
    let bs_count = if detected_mode == "insert" { 4 } else { 3 };
    for _ in 0..bs_count {
        tmux::send_keys_raw(pane, &["BSpace"])?;
    }
    wait_stable_short(pane)?;

    // Capture insert mode signature (current state after cleanup)
    let insert_capture = strip_ansi(&tmux::capture_pane(pane, 500)?);
    let insert_snapshot = last_line(&insert_capture);

    // Switch to normal mode and capture
    tmux::send_keys_raw(pane, &["Escape"])?;
    // Wait 800ms for tmux escape-time to elapse
    std::thread::sleep(Duration::from_millis(800));
    wait_stable_short(pane)?;

    let normal_capture = strip_ansi(&tmux::capture_pane(pane, 500)?);
    let normal_snapshot = last_line(&normal_capture);

    // Compute signature diff between insert and normal snapshots
    let signature_diff = if insert_snapshot != normal_snapshot {
        format!(
            "insert: {}\nnormal: {}",
            insert_snapshot, normal_snapshot
        )
    } else {
        String::new()
    };

    let has_visible_indicator = insert_snapshot != normal_snapshot;

    // If end_in_insert, send key_char to return to insert mode
    if config.end_in_insert {
        tmux::send_keys(pane, &config.key_char, true)?;
        wait_stable_short(pane)?;
    }

    // Store the signature
    let sig = ModeSignature {
        insert_snapshot: insert_snapshot.clone(),
        normal_snapshot: normal_snapshot.clone(),
        signature_diff: signature_diff.clone(),
        has_visible_indicator,
        injected_indicator: None,
    };
    let mut store = SignatureStore::load();
    store.insert(process.clone(), sig);
    store.save()?;

    Ok(ProbeResult {
        process,
        detected_mode,
        has_visible_indicator,
        insert_snapshot,
        normal_snapshot,
        calibrated: true,
        injected_indicator: None,
    })
}

/// Fast read-only mode check using stored signatures.
///
/// Compares the current last line of the pane against stored insert/normal
/// snapshots to determine the current mode without injecting any keystrokes.
pub fn check_mode(pane: &PaneId) -> Result<ModeCheckResult> {
    let process = get_pane_command(pane)?;

    let store = SignatureStore::load();
    let sig = match store.get(&process) {
        Some(s) => s,
        None => {
            return Ok(ModeCheckResult {
                process,
                mode: None,
                needs_calibration: true,
                no_indicator: false,
            });
        }
    };

    if !sig.has_visible_indicator {
        return Ok(ModeCheckResult {
            process,
            mode: None,
            needs_calibration: false,
            no_indicator: true,
        });
    }

    let capture = strip_ansi(&tmux::capture_pane(pane, 500)?);
    let current = last_line(&capture);

    let mode = if current == sig.insert_snapshot {
        Some("insert".to_string())
    } else if current == sig.normal_snapshot {
        Some("normal".to_string())
    } else {
        None
    };

    Ok(ModeCheckResult {
        process,
        mode,
        needs_calibration: false,
        no_indicator: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_last_line_basic() {
        assert_eq!(last_line("foo\nbar\nbaz\n"), "baz");
    }

    #[test]
    fn test_last_line_trailing_blanks() {
        assert_eq!(last_line("foo\nbar\n  \n\n"), "bar");
    }

    #[test]
    fn test_last_line_empty() {
        assert_eq!(last_line(""), "");
    }

    #[test]
    fn test_signature_store_roundtrip() {
        let mut store = SignatureStore::default();
        store.insert(
            "vim".to_string(),
            ModeSignature {
                insert_snapshot: "-- INSERT --".to_string(),
                normal_snapshot: "".to_string(),
                signature_diff: "insert: -- INSERT --\nnormal: ".to_string(),
                has_visible_indicator: true,
                injected_indicator: None,
            },
        );
        assert!(store.get("vim").is_some());
        assert!(store.get("nano").is_none());
    }
}
