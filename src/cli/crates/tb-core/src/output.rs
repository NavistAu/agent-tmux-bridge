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
