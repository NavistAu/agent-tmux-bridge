use serde::Serialize;

/// Pane status info, included in every pane-targeting response.
#[derive(Debug, Clone, Serialize)]
pub struct PaneInfo {
    pub name: Option<String>,
    pub id: String,
    pub host: String,
    pub cwd: String,
    pub cmd: String,
    pub mode: String,
    pub locked: Option<String>,
}

/// Response from `tcb list`.
#[derive(Debug, Serialize)]
pub struct ListResponse {
    pub panes: Vec<PaneInfo>,
}

/// Response from `tcb read`.
#[derive(Debug, Serialize)]
pub struct ReadResponse {
    pub pane: PaneInfo,
    pub output: String,
    pub lines: usize,
}

/// Response from `tcb status`.
#[derive(Debug, Serialize)]
pub struct StatusResponse {
    pub pane: PaneInfo,
    pub screen: String,
    pub vault_running: bool,
    pub secrets_available: Vec<String>,
}

/// Response from `tcb find`.
#[derive(Debug, Serialize)]
pub struct FindResponse {
    pub matches: Vec<FindMatch>,
}

#[derive(Debug, Serialize)]
pub struct FindMatch {
    pub pane: PaneInfo,
    pub matched_line: String,
}

/// Response from `tcb send`.
#[derive(Debug, Serialize)]
pub struct SendResponse {
    pub status: String,
    pub pane: PaneInfo,
}

/// Response from `tcb signal`.
#[derive(Debug, Serialize)]
pub struct SignalResponse {
    pub status: String,
    pub pane: PaneInfo,
    pub key: String,
}

/// Response from `tcb mark`.
#[derive(Debug, Serialize)]
pub struct MarkResponse {
    pub status: String,
    pub name: String,
    pub pane_id: String,
    pub shell_init: bool,
}

/// Response from `tcb init` / `tcb uninit`.
#[derive(Debug, Serialize)]
pub struct InitResponse {
    pub status: String,
    pub pane_id: String,
    pub mode: String,
}

/// Response from `tcb run`.
#[derive(Debug, Serialize)]
pub struct RunResponse {
    pub status: String,
    pub exit_code: Option<i32>,
    pub pane: PaneInfo,
    pub output: String,
    pub lines: usize,
    pub truncated: bool,
    pub redacted: u32,
    pub elapsed: String,
    pub mode: String,
}

/// Response from `tcb start`.
#[derive(Debug, Serialize)]
pub struct StartResponse {
    pub handle: String,
    pub status: String,
    pub pane: PaneInfo,
    pub command: String,
    pub mode: String,
}

/// Response from `tcb poll`.
#[derive(Debug, Serialize)]
pub struct PollResponse {
    pub handle: String,
    pub status: String,
    pub exit_code: Option<i32>,
    pub output: Option<String>,
    pub lines: Option<usize>,
    pub redacted: u32,
    pub elapsed: Option<String>,
    pub mode: String,
}

/// Response from `tcb cancel`.
#[derive(Debug, Serialize)]
pub struct CancelResponse {
    pub handle: String,
    pub status: String,
    pub output: Option<String>,
    pub elapsed: Option<String>,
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
