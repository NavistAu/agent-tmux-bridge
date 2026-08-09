use crate::pane_id::PaneId;
use crate::render::Format;
use crate::render::csv_out::CsvPayloadError;
use serde::Serialize;
use std::io::Write;

/// Context threaded through rendering: selected format, clamped verbosity
/// level (0..=3), and whether `--report` spilling is active.
pub struct OutputCtx {
    pub format: Format,
    pub level: u8,
    pub report: bool,
}

/// A typed scalar value. JSON is built from this same description, so
/// scalars keep their native type (number, bool, null) across all three
/// backends instead of being pre-stringified.
#[derive(Debug, Clone, PartialEq)]
pub enum Scalar {
    Str(String),
    Int(i64),
    Bool(bool),
    Null,
}

/// A tabular payload: header row plus data rows.
///
/// Every row must have exactly `headers.len()` cells — the CSV backend
/// would otherwise emit ragged output silently.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub headers: Vec<&'static str>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// Build a `Table`, asserting (debug builds only) that every row has
    /// exactly `headers.len()` cells.
    pub fn new(headers: Vec<&'static str>, rows: Vec<Vec<String>>) -> Self {
        let table = Table { headers, rows };
        debug_assert!(
            table.rows.iter().all(|r| r.len() == table.headers.len()),
            "Table row width must match headers.len() ({})",
            table.headers.len()
        );
        table
    }
}

/// A response's non-scalar payload. `Body` and `Table` are mutually
/// exclusive by construction — a command emits one or the other, never
/// both, so backends never have to arbitrate.
///
/// `Body` borrows because the payload is typically a large field the
/// response already owns (`diff`, `output`), and cloning it on every
/// render would be wasteful.
#[derive(Debug, Clone, PartialEq)]
pub enum Payload<'a> {
    None,
    Body(&'a str),
    Table(Table),
}

/// A description of a response's output, decoupled from any one format.
///
/// Text, CSV, and JSON backends (Task 3) each render the same
/// `scalars`/`payload` data rather than serializing independently, so
/// level-based field omission has exactly one implementation.
///
/// `level` is already clamped to 0..=3 by the caller.
pub trait Render {
    /// Scalar fields in emission order; text renders them in that order.
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)>;

    /// Non-scalar payload, if this response has one.
    fn payload(&self, _level: u8) -> Payload<'_> {
        Payload::None
    }

    /// JSON key under which `payload` nests (`Payload::Body` or
    /// `Payload::Table`). Text and CSV ignore this — text emits the bare
    /// body, CSV emits the bare table. Defaulted to `"output"`; commands
    /// whose payload has an established name (`run`'s `diff`, `list`'s
    /// `panes`) override it.
    fn payload_key(&self) -> &'static str {
        "output"
    }
}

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
    /// Raw `#{pane_title}`. Arbitrary user/application text (e.g. the
    /// current task description for a Claude Code pane) — not a hostname.
    pub title: String,
    /// `user@host` parsed from `title` for an ssh pane, otherwise this
    /// process's local hostname.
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

/// Wraps a `Render` response to build the `--report` inline summary: drops
/// `BULKY_KEYS` scalars, blanks the payload when its `payload_key()` is
/// itself bulky, and appends a `report` scalar carrying the spill path.
///
/// This is the one place bulky-filtering and report-path injection happen.
/// Doing it as a `Render` adapter — rather than teaching each response's
/// `Render` impl or each format backend about `--report` — means the
/// filtering runs identically for every response and every format, and
/// `Render` impls stay concerned only with their own fields.
struct ReportSummary<'a, T: Render> {
    inner: &'a T,
    report_path: String,
}

impl<'a, T: Render> Render for ReportSummary<'a, T> {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars: Vec<_> = self
            .inner
            .scalars(level)
            .into_iter()
            .filter(|(k, _)| !BULKY_KEYS.contains(k))
            .collect();
        scalars.push(("report", Scalar::Str(self.report_path.clone())));
        scalars
    }

    fn payload(&self, level: u8) -> Payload<'_> {
        if BULKY_KEYS.contains(&self.inner.payload_key()) {
            Payload::None
        } else {
            self.inner.payload(level)
        }
    }

    fn payload_key(&self) -> &'static str {
        self.inner.payload_key()
    }
}

/// Error from `emit_to`. Both variants are user-facing (a bad flag
/// combination, or a response shape that can't render as CSV) rather than
/// bugs — `emit` turns whichever occurs into a `print_error` call at the
/// process boundary.
#[derive(Debug, thiserror::Error)]
enum EmitError {
    /// `--format csv` was combined with `--report`. Rejected unconditionally
    /// (not just when the payload happens to be bulky): CSV has no scalar
    /// channel — `csv_out` ignores scalars by design (spec §3) — so there is
    /// no field to carry the `report` path regardless of which command this
    /// is. A combination that works for some commands (whichever don't use
    /// a bulky `payload_key`) and hard-crashes for others (e.g. `list`,
    /// whose table payload is always bulky) is a worse trap than one that
    /// never works, so this is checked before any rendering is attempted.
    #[error(
        "--report cannot be combined with --format csv: CSV output has no field to carry the report path"
    )]
    ReportCsvUnsupported,
    #[error(transparent)]
    Csv(#[from] CsvPayloadError),
}

/// Render `response` through the backend selected by `format`, at `level`,
/// writing to `out`.
///
/// `Format::Csv` is the only backend that can fail: `csv_out` errors when
/// the response's payload isn't `Payload::Table` (e.g. a scalar-only
/// response rendered with `--format csv`). The error is propagated rather
/// than resolved here — resolving it (`print_error`, which exits the
/// process) would make this function untestable except through a process
/// boundary, including when called from a test running concurrently with
/// others in the same test binary.
fn write_rendered<W: Write>(
    response: &dyn Render,
    format: Format,
    level: u8,
    out: &mut W,
) -> Result<(), CsvPayloadError> {
    match format {
        Format::Text => {
            writeln!(out, "{}", crate::render::text::text(response, level)).unwrap();
        }
        Format::Json => {
            writeln!(
                out,
                "{}",
                crate::render::json_out::json_out(response, level)
            )
            .unwrap();
        }
        Format::Csv => {
            let s = crate::render::csv_out::csv_out(response, level)?;
            write!(out, "{s}").unwrap();
        }
    }
    Ok(())
}

/// Emit a response through `ctx`: no `--report` renders `response` via
/// `ctx.format` at `ctx.level` and writes it to `out`. With `--report`, the
/// **full** response (via `Serialize`, not `Render`: `Render` at any level
/// is a hand-maintained subset, `Serialize` is structurally complete) is
/// spilled to `$TMPDIR/tb-reports/` first, then the inline summary
/// (`ctx.format` at `ctx.level`, bulky fields dropped, `report` path added)
/// is written.
///
/// If the spill fails, we do not drop the bulky fields and hand back a path
/// to a nonexistent file (Codex BLOCKER 5) — we fall back to the full JSON
/// inline, with a stderr note.
fn emit_to<T, W>(response: &T, ctx: &OutputCtx, out: &mut W) -> Result<(), EmitError>
where
    T: Render + Serialize,
    W: Write,
{
    if ctx.report && ctx.format == Format::Csv {
        return Err(EmitError::ReportCsvUnsupported);
    }

    if !ctx.report {
        write_rendered(response, ctx.format, ctx.level, out)?;
        return Ok(());
    }

    let full = serde_json::to_value(response).unwrap();
    match crate::report::write_report(&full) {
        Some(path) => {
            let summary = ReportSummary {
                inner: response,
                report_path: path,
            };
            write_rendered(&summary, ctx.format, ctx.level, out)?;
        }
        None => {
            eprintln!("tb: --report spill failed; emitting full output inline");
            writeln!(out, "{}", serde_json::to_string_pretty(&full).unwrap()).unwrap();
        }
    }
    Ok(())
}

/// Emit a response to stdout, dispatched through `ctx`. This is the process
/// boundary: `emit_to` does the actual dispatch and returns any failure as
/// `Err`, and this is the one place that turns it into a `print_error` call
/// (JSON to stderr, exit 1). Keeping the exit here — rather than inside
/// `write_rendered`/`emit_to` — is what lets those be exercised against an
/// in-memory buffer in tests instead of killing the test process.
pub fn emit<T: Render + Serialize>(response: &T, ctx: &OutputCtx) {
    if let Err(e) = emit_to(response, ctx, &mut std::io::stdout()) {
        print_error(&e.to_string());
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

    struct Minimal;

    impl Render for Minimal {
        fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
            vec![("status", Scalar::Str("ok".to_string()))]
        }
    }

    #[test]
    fn render_trait_defaults() {
        let m = Minimal;
        assert_eq!(m.payload(0), Payload::None);
    }

    /// Test double for `emit`/`emit_to`. `status` is always in `scalars`.
    /// `diff` is a bulky field (it's in `BULKY_KEYS`) always in `scalars`,
    /// standing in for what `ReportSummary` must drop from the inline
    /// summary. `secret` only appears in `scalars` at level 3+ (simulating
    /// a verbose-only field) but, like every field here, is always present
    /// via `#[derive(Serialize)]` — so it stands in for "a field the full
    /// response has that a given verbosity level's `Render` wouldn't
    /// surface".
    #[derive(Serialize)]
    struct ReportDouble {
        status: String,
        diff: String,
        secret: String,
    }

    impl Render for ReportDouble {
        fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
            let mut s = vec![
                ("status", Scalar::Str(self.status.clone())),
                ("diff", Scalar::Str(self.diff.clone())),
            ];
            if level >= 3 {
                s.push(("secret", Scalar::Str(self.secret.clone())));
            }
            s
        }
    }

    #[test]
    fn emit_report_adds_report_scalar() {
        let d = ReportDouble {
            status: "ok".to_string(),
            diff: "huge diff text".to_string(),
            secret: "deep-field".to_string(),
        };
        let ctx = OutputCtx {
            format: Format::Json,
            level: 0,
            report: true,
        };
        let mut buf = Vec::new();
        emit_to(&d, &ctx, &mut buf).unwrap();
        let inline: serde_json::Value = serde_json::from_slice(&buf).unwrap();

        let report_path = inline["report"]
            .as_str()
            .expect("inline summary should carry a `report` scalar with the spilled path");
        assert!(
            std::path::Path::new(report_path).is_file(),
            "report scalar should point at a real spilled file"
        );
        assert_eq!(inline["status"], "ok", "non-bulky scalars stay inline");
        assert!(
            inline.get("diff").is_none(),
            "bulky scalar (`diff`, in BULKY_KEYS) must be dropped from the inline summary"
        );

        let _ = std::fs::remove_file(report_path);
    }

    #[test]
    fn emit_report_spills_full_level_regardless_of_ctx_level() {
        let d = ReportDouble {
            status: "ok".to_string(),
            diff: "huge diff text".to_string(),
            secret: "deep-field".to_string(),
        };
        // level 0: Render::scalars(0) would NOT include "secret", and
        // ReportSummary drops "diff" from the inline summary regardless of
        // level. Neither restriction should reach the spilled file.
        let ctx = OutputCtx {
            format: Format::Json,
            level: 0,
            report: true,
        };
        let mut buf = Vec::new();
        emit_to(&d, &ctx, &mut buf).unwrap();
        let inline: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        let report_path = inline["report"].as_str().unwrap().to_string();

        let spilled: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&report_path).unwrap()).unwrap();
        assert_eq!(
            spilled["secret"], "deep-field",
            "spilled report must contain the full response, not the level-0 Render subset"
        );
        assert_eq!(
            spilled["diff"], "huge diff text",
            "spilled report must contain bulky fields the inline summary drops"
        );

        let _ = std::fs::remove_file(&report_path);
    }

    #[test]
    fn emit_rejects_report_with_csv_format() {
        let d = ReportDouble {
            status: "ok".to_string(),
            diff: "huge diff text".to_string(),
            secret: "deep-field".to_string(),
        };
        let ctx = OutputCtx {
            format: Format::Csv,
            level: 0,
            report: true,
        };
        let mut buf = Vec::new();
        let err =
            emit_to(&d, &ctx, &mut buf).expect_err("--report + --format csv must be rejected");
        let msg = err.to_string();
        assert!(
            msg.contains("--report") && msg.contains("csv"),
            "error should name both flags so the user can see the cause: {msg}"
        );
        assert!(buf.is_empty(), "rejected combination should write nothing");
    }
}
