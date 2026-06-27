use crate::pane_id::PaneId;
use serde::Serialize;

/// Pane status info, included in every pane-targeting response.
///
/// `stable_id` is the canonical identity (`%N`, stable within the tmux server).
/// `id` is the current display coordinate (`session:window.pane`) and may
/// become stale if windows/panes renumber. Consumers doing identity work
/// should use `stable_id`; consumers rendering human-readable output use `id`.
#[derive(Debug, Clone, Serialize)]
pub struct PaneInfo {
    pub name: Option<String>,
    /// Namespace label (`@tb_ns`); `None` means the default namespace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ns: Option<String>,
    pub id: String,
    pub stable_id: PaneId,
    pub host: String,
    pub cwd: String,
    pub cmd: String,
    pub locked: Option<String>,
}

/// Response from `tb list`.
#[derive(Debug, Serialize)]
pub struct ListResponse {
    pub panes: Vec<PaneInfo>,
}

/// Response from `tb read`.
#[derive(Debug, Serialize)]
pub struct ReadResponse {
    pub pane: PaneInfo,
    pub output: String,
    pub lines: usize,
}

/// Response from `tb status`.
#[derive(Debug, Serialize)]
pub struct StatusResponse {
    pub pane: PaneInfo,
    pub screen: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_target: Option<String>,
    pub vault_running: bool,
    pub secrets_available: Vec<String>,
}

/// Response from `tb find`.
#[derive(Debug, Serialize)]
pub struct FindResponse {
    pub matches: Vec<FindMatch>,
}

#[derive(Debug, Serialize)]
pub struct FindMatch {
    pub pane: PaneInfo,
    pub matched_line: String,
}

/// Response from `tb send`.
#[derive(Debug, Serialize)]
pub struct SendResponse {
    pub status: String,
    pub pane: PaneInfo,
    /// Pane content captured immediately before the text was sent, so the
    /// caller can detect an unexpected pane state (e.g. a dialog) without a
    /// separate `tb read`. ANSI-stripped, visible-screen snapshot.
    pub before: String,
}

/// Response from `tb signal`.
#[derive(Debug, Serialize)]
pub struct SignalResponse {
    pub status: String,
    pub pane: PaneInfo,
    pub key: String,
}

/// Response from `tb mark`.
#[derive(Debug, Serialize)]
pub struct MarkResponse {
    pub status: String,
    pub name: String,
    pub pane_id: String,
}

/// Entry describing a single cleared/pruned mark.
#[derive(Debug, Serialize)]
pub struct ClearedMark {
    pub name: String,
    pub pane_id: String,
}

/// Response from `tb clear` and `tb prune`.
#[derive(Debug, Serialize)]
pub struct ClearResponse {
    pub status: String,
    pub cleared: Vec<ClearedMark>,
}

/// Response from `tb run`.
#[derive(Debug, Serialize)]
pub struct RunResponse {
    pub status: String,
    pub command: String,
    pub pane: PaneInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    pub diff: String,
    pub exit_code: Option<i32>,
    pub redacted: u32,
    pub elapsed: String,
}

/// Response from `tb start`.
#[derive(Debug, Serialize)]
pub struct StartResponse {
    pub handle: String,
    pub status: String,
    pub pane: PaneInfo,
    pub command: String,
}

/// Response from `tb poll`.
#[derive(Debug, Serialize)]
pub struct PollResponse {
    pub handle: String,
    pub status: String,
    pub stabilized: bool,
    pub diff: Option<String>,
    pub exit_code: Option<i32>,
    pub pane_current_command: String,
    pub redacted: u32,
    pub elapsed: Option<String>,
}

/// Response from `tb cancel`.
#[derive(Debug, Serialize)]
pub struct CancelResponse {
    pub handle: String,
    pub status: String,
    pub pane: PaneInfo,
    pub diff: Option<String>,
    pub exit_code: Option<i32>,
    pub elapsed: Option<String>,
}

/// Response from `tb probe`.
#[derive(Debug, Serialize)]
pub struct ProbeResponse {
    pub pane: PaneInfo,
    pub process: String,
    pub detected_mode: String,
    pub has_visible_indicator: bool,
    pub insert_signature: String,
    pub normal_signature: String,
    pub calibrated: bool,
    pub injected_indicator: Option<String>,
}

/// Response from `tb mode`.
#[derive(Debug, Serialize)]
pub struct ModeResponse {
    pub pane: PaneInfo,
    pub process: String,
    pub mode: Option<String>,
    pub needs_calibration: bool,
    pub no_indicator: bool,
}

/// Generic error response for JSON output.
#[derive(Debug, Serialize)]
pub struct ErrorResponse {
    pub error: String,
}

/// Print a JSON response to stdout and exit 0.
pub fn print_json<T: Serialize>(response: &T) {
    println!("{}", serde_json::to_string_pretty(response).unwrap());
}

/// Top-level JSON keys whose values are large free text / lists. Under
/// `--report` these are dropped from the inline summary and live only in the
/// spilled report file. Everything else (status, exit_code, handle, pane,
/// elapsed, redacted, …) stays inline so the caller can branch without opening
/// the file.
const BULKY_KEYS: &[&str] = &[
    "before", "after", "diff", "output", "screen", "panes", "matches",
];

/// Build the compact summary: drop bulky keys, add the `report` path.
fn build_summary(mut full: serde_json::Value, report_path: &str) -> serde_json::Value {
    if let Some(obj) = full.as_object_mut() {
        for k in BULKY_KEYS {
            obj.remove(*k);
        }
        obj.insert(
            "report".to_string(),
            serde_json::Value::String(report_path.to_string()),
        );
    }
    full
}

/// Emit a response. Default: pretty JSON to stdout (same as `print_json`).
/// With `report`: spill the full JSON to a `$TMPDIR/tb-reports/` file and print
/// only the compact summary (scalars + a `report` path to Grep/Read).
///
/// If the spill cannot be written, we DO NOT drop the bulky fields — that would
/// lose output and hand back a path to a nonexistent file (Codex BLOCKER 5).
/// Instead we fall back to printing the full JSON inline, with a stderr note.
pub fn emit<T: Serialize>(response: &T, report: bool) {
    if !report {
        print_json(response);
        return;
    }
    let full = serde_json::to_value(response).unwrap();
    match crate::report::write_report(&full) {
        Some(path) => {
            let summary = build_summary(full, &path);
            println!("{}", serde_json::to_string_pretty(&summary).unwrap());
        }
        None => {
            eprintln!("tb: --report spill failed; emitting full output inline");
            println!("{}", serde_json::to_string_pretty(&full).unwrap());
        }
    }
}

/// Print a JSON error to stderr and exit with code.
pub fn print_error(error: &str) -> ! {
    eprintln!(
        "{}",
        serde_json::to_string_pretty(&ErrorResponse {
            error: error.to_string(),
        })
        .unwrap()
    );
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Serialize;

    #[derive(Serialize)]
    struct Fake {
        status: String,
        exit_code: i32,
        diff: String,
        before: String,
    }

    #[test]
    fn test_build_summary_drops_bulky_keeps_scalars() {
        let f = Fake {
            status: "completed".into(),
            exit_code: 0,
            diff: "huge".into(),
            before: "screen".into(),
        };
        let full = serde_json::to_value(&f).unwrap();
        let summary = build_summary(full, "/tmp/tb-reports/x.json");
        assert_eq!(summary["status"], "completed");
        assert_eq!(summary["exit_code"], 0);
        assert_eq!(summary["report"], "/tmp/tb-reports/x.json");
        assert!(summary.get("diff").is_none(), "bulky diff dropped");
        assert!(summary.get("before").is_none(), "bulky before dropped");
    }
}
