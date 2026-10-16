use crate::pane_id::PaneId;
use crate::pane_kind::PaneKind;
use crate::render::Format;
use crate::render::csv_out::CsvPayloadError;
use crate::session::Session;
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
/// scalars keep their native type (number, bool, null, array-of-strings)
/// across all three backends instead of being pre-stringified.
///
/// `List` exists so a `Vec<String>` field (e.g. `StatusResponse.
/// secrets_available`) can reach `json_out` as a real JSON array rather than
/// a comma-joined string — the same lossy-stringification `Scalar` itself
/// exists to prevent one level up, and `Table`'s `Vec<Vec<Scalar>>` cells
/// exist to prevent one level down.
#[derive(Debug, Clone, PartialEq)]
pub enum Scalar {
    Str(String),
    Int(i64),
    Bool(bool),
    Null,
    List(Vec<String>),
}

/// A tabular payload: header row plus data rows.
///
/// Cells are `Scalar`, not `String`: a cell that is genuinely absent (e.g.
/// an unregistered pane's `name`) must reach `json_out` as a real JSON
/// `null`, not the string `""` — the same reason `Scalar` exists at the
/// top-level scalar layer, recurring one layer down.
///
/// Every row must have exactly `headers.len()` cells — the CSV backend
/// would otherwise emit ragged output silently.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub headers: Vec<&'static str>,
    pub rows: Vec<Vec<Scalar>>,
}

impl Table {
    /// Build a `Table`, asserting (debug builds only) that every row has
    /// exactly `headers.len()` cells.
    pub fn new(headers: Vec<&'static str>, rows: Vec<Vec<Scalar>>) -> Self {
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

    /// Additional named bodies beyond the one `payload` slot, keyed by their
    /// JSON field name, in emission order. Exists because `payload` is
    /// deliberately singular (see `Payload`'s doc comment) but a response
    /// can still have more than one large text blob to show at higher
    /// verbosity — `run`'s `before`/`after` pane captures alongside its
    /// primary `diff`. Defaulted to empty so `ListResponse`/`FindResponse`
    /// — the two `Render` impls that predate this method — need no change.
    /// `csv_out` ignores this entirely — CSV is table-only, consistent with
    /// how it already ignores `scalars`.
    fn extra_bodies(&self, _level: u8) -> Vec<(&'static str, &str)> {
        Vec::new()
    }

    /// Absolute override for `--format text`: when this returns `Some`, the
    /// bare value is printed with no `key=value` framing and no verbosity
    /// ladder, at every level. Exists solely for `tb start` (spec §3, §5):
    /// `HANDLE=$(tb start …)` is the documented way to capture a handle, so
    /// any second line or `handle=` prefix would silently corrupt it.
    /// Defaulted to `None` so every other impl needs no change.
    ///
    /// This is a description, not a decision: the impl declares its bare
    /// value without knowing whether it will be used, because `Render` has
    /// no way to see which format is being rendered. `emit_to` — not the
    /// text backend — is what actually consults it, since it is also the
    /// one place that decides whether to spill a `--report` file, and the
    /// bare-handle exemption must pre-empt that spill too (spec §5: a bare
    /// handle has no bulky field, so there is nothing to spill).
    ///
    /// **This exists for exactly one command and one reason — do not reach
    /// for it by analogy.** It is a CLI-contract exception (a documented
    /// shell workflow, `HANDLE=$(tb start …)`, that breaks if stdout ever
    /// carries a second line), not a property of `StartResponse`'s shape or
    /// of any other response that happens to have a single "obvious"
    /// scalar. A future implementor should not override this without an
    /// equally specific, documented shell-contract reason of their own —
    /// "my response only has one field" is not that reason.
    fn bare_text(&self) -> Option<&str> {
        None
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
    /// Classified from `cmd` / `alternate_on` / `pane_in_mode` (see
    /// `pane_kind::classify`). Computed for every `PaneInfo` built from a
    /// real `list-panes` row; `Unknown` for fallback/minimal `PaneInfo`s
    /// built without those flags (e.g. `resolve_target`'s force fallback).
    pub kind: PaneKind,
}

/// Renders an `Option<String>` `PaneInfo` field (`name`, `ns`, `locked`) as a
/// table cell. `None` becomes `Scalar::Null`, not a stringified sentinel:
/// `Table` cells are typed `Scalar` precisely so each backend can render
/// absence as its own idiom — a real JSON `null` via `json_out`, and CSV's
/// only spelling for absent (an empty cell) via `csv_out` — rather than both
/// backends reinterpreting a pre-flattened string. None of these fields ever
/// legitimately hold `""` as real data (an unregistered pane has no name at
/// all, an unlocked pane has no lock reason, an unnamespaced pane has no ns
/// label), so there is no ambiguity to resolve on the way in.
fn opt_cell(v: &Option<String>) -> Scalar {
    match v {
        Some(s) => Scalar::Str(s.clone()),
        None => Scalar::Null,
    }
}

/// The six `PaneInfo` fields that become level-3 table columns wherever a
/// response's payload rides on `PaneInfo` — today `list` and `find`, and
/// (spec §4) nearly every other pane-targeting response once Tasks 8-10 add
/// their `Render` impls. Pairing `pane_metadata_headers` with
/// `pane_metadata_row` keeps column order and field selection identical at
/// every call site by construction, instead of each impl hand-typing the
/// same six names and expressions.
fn pane_metadata_headers() -> [&'static str; 6] {
    ["title", "host", "cmd", "ns", "locked", "id"]
}

fn pane_metadata_row(p: &PaneInfo) -> [Scalar; 6] {
    [
        Scalar::Str(p.title.clone()),
        Scalar::Str(p.host.clone()),
        Scalar::Str(p.cmd.clone()),
        opt_cell(&p.ns),
        opt_cell(&p.locked),
        Scalar::Str(p.id.clone()),
    ]
}

/// Appends the same six generic `PaneInfo` columns as
/// `pane_metadata_headers`/`pane_metadata_row`, but as scalar `(key,
/// value)` pairs rather than a table row — for the single-pane responses
/// (`read`, `send`, `run`, and Task 9's `start`/`cancel`) whose level-3
/// "full `PaneInfo`" surfaces as scalars, not a table. Centralised so the
/// five-plus call sites can't drift on column order or selection the way
/// hand-typing each would risk.
fn extend_pane_metadata(scalars: &mut Vec<(&'static str, Scalar)>, pane: &PaneInfo) {
    scalars.extend(
        pane_metadata_headers()
            .into_iter()
            .zip(pane_metadata_row(pane)),
    );
}

/// Seconds elapsed between `status_updated_at` (a registry `statusUpdatedAt`
/// epoch-millis timestamp) and `now_millis`, both caller-supplied so this is
/// unit-testable without depending on the real clock (tranche E). `None`
/// when `status_updated_at` is absent, or when `now_millis` doesn't postdate
/// it (clock skew, or a fixture using an already-past fake "now") — a
/// negative duration isn't a meaningful "seconds blocked", so this degrades
/// to absent rather than emitting a negative number.
fn peer_in_state_secs_at(status_updated_at: Option<u64>, now_millis: u64) -> Option<i64> {
    let updated_at = status_updated_at?;
    now_millis
        .checked_sub(updated_at)
        .map(|elapsed_ms| (elapsed_ms / 1000) as i64)
}

/// `peer_in_state_secs_at` against the real wall clock — what every
/// production call site uses; tests call `peer_in_state_secs_at` directly
/// with a fixed `now_millis` instead.
fn peer_in_state_secs(status_updated_at: Option<u64>) -> Option<i64> {
    let now_millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    peer_in_state_secs_at(status_updated_at, now_millis)
}

/// Appends `peer`/`peer_status`/`peer_waiting_for`/`peer_in_state_secs` at
/// level 0, plus `session_id`/`peer_cwd`/`peer_transcript` at level >= 1,
/// when `peer` is `Some` — spec §3's fields for a pane with a resolved
/// Claude session, extended by tranche E's heartbeat fields. Every
/// pane-targeting response that can carry a peer (`StatusResponse`
/// unconditionally; `Send`/`Read`/`Run`/`StartResponse` only when `--force`
/// bypassed the guard, per `session::guard_agent_pane`'s `Forced` case)
/// calls this rather than hand-rolling the same pushes, so the field names
/// and the level split can't drift between call sites. A `None` peer adds
/// nothing at any level — unforced commands on non-agent panes carry none of
/// these fields, per spec §3.
///
/// `peer_waiting_for` and `peer_in_state_secs` are omitted (not rendered as
/// `Scalar::Null`) when their registry source is absent — unlike
/// `peer_status`'s `opt_cell`, which always keeps the key present as
/// nullable. There is no table-row-shape reason to keep them around here:
/// these are scalars on a single-response struct, so "the registry didn't
/// report this" and "there is nothing to report" collapse to the same
/// "omit the key" choice `WatchResponse.matched` already makes.
/// `peer_transcript` is likewise omitted, not nulled, when no transcript
/// file is found.
fn extend_peer(scalars: &mut Vec<(&'static str, Scalar)>, peer: &Option<Session>, level: u8) {
    let Some(peer) = peer else { return };
    scalars.push(("peer", Scalar::Str(peer.name.clone())));
    scalars.push(("peer_status", opt_cell(&peer.status)));
    if let Some(waiting_for) = &peer.waiting_for {
        scalars.push(("peer_waiting_for", Scalar::Str(waiting_for.clone())));
    }
    if let Some(secs) = peer_in_state_secs(peer.status_updated_at) {
        scalars.push(("peer_in_state_secs", Scalar::Int(secs)));
    }
    if level >= 1 {
        scalars.push(("session_id", Scalar::Str(peer.session_id.clone())));
        scalars.push(("peer_cwd", Scalar::Str(peer.cwd.clone())));
        if let Some(transcript) = crate::session::resolve_transcript(&peer.session_id) {
            scalars.push((
                "peer_transcript",
                Scalar::Str(transcript.to_string_lossy().into_owned()),
            ));
        }
    }
}

/// Response from `tb list`.
#[derive(Debug, Serialize)]
pub struct ListResponse {
    pub panes: Vec<PaneInfo>,
}

/// Level 0: `name`, `stable_id`, `kind`, `cwd` (spec §2). Level 3 adds the
/// rest of `PaneInfo` — `title`, `host`, `cmd`, `ns`, `locked`, `id` — per
/// the generic "PaneInfo rides on a response" rule (spec §2). Levels 1/2 add
/// nothing: `list` has no per-pane screen or before/after capture for those
/// rungs to surface.
impl Render for ListResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        vec![]
    }

    fn payload(&self, level: u8) -> Payload<'_> {
        let verbose = level >= 3;
        let mut headers = vec!["name", "stable_id", "kind", "cwd"];
        if verbose {
            headers.extend(pane_metadata_headers());
        }
        let rows = self
            .panes
            .iter()
            .map(|p| {
                let mut row = vec![
                    opt_cell(&p.name),
                    Scalar::Str(p.stable_id.to_string()),
                    Scalar::Str(p.kind.as_str().to_string()),
                    Scalar::Str(p.cwd.clone()),
                ];
                if verbose {
                    row.extend(pane_metadata_row(p));
                }
                row
            })
            .collect();
        Payload::Table(Table::new(headers, rows))
    }

    fn payload_key(&self) -> &'static str {
        "panes"
    }
}

/// Response from `tb read`.
#[derive(Debug, Serialize)]
pub struct ReadResponse {
    pub pane: PaneInfo,
    /// The delta content: the whole screen when there was no baseline (a
    /// fresh view or `--full`), otherwise whatever `delta` names.
    pub output: String,
    pub lines: usize,
    /// The view slot this call read from/advanced — caller-supplied via
    /// `--as`, or minted when omitted (tranche B, spec §2). Threading this
    /// value into the next call is what gets a delta instead of a full
    /// screen next time.
    pub view: String,
    /// Which representation `output` is: `"none"`, `"append"`, or `"diff"`
    /// (spec §3/§4a).
    pub delta: String,
    /// `Some` only when `--force` bypassed the agent-pane guard (spec §3,
    /// §4 — see `SendResponse.peer`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<Session>,
}

/// Level 0: `view`, `delta`, and the `output` body (spec §4a) — no `pane`,
/// no `lines`. `lines` is never wired into `Render` (it stays on the struct
/// for `--report` spill only): it is `output.lines().count()`, trivially
/// derivable by any caller that already has `output`, so echoing it back is
/// pure token cost with no information the caller lacks. A first call
/// against a view with no stored baseline (a fresh `--as` name, or
/// `--full`) naturally yields the whole screen here: `delta::compute`
/// treats a missing/bypassed baseline as an empty string, and an empty `old`
/// always produces `Delta::Append(new)` — the entire capture, labelled
/// `append` — so `read`'s "first call returns the full screen" behaviour
/// falls out of the general delta rule rather than needing a special case.
/// Level 3 adds the same six generic `PaneInfo` columns (`title`, `host`,
/// `cmd`, `ns`, `locked`, `id`) `list`/`find` add at level 3, per the
/// "PaneInfo rides on a response" rule (spec §2/§4). `name`/`stable_id` are
/// not added even at level 3 — unlike `list`/`find`, which enumerate panes
/// and must name each row, `read` targets the single pane the caller
/// already named in the command, so echoing its identity back is
/// redundant, the same reason `run`'s `command` echo is dropped.
impl Render for ReadResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("view", Scalar::Str(self.view.clone())),
            ("delta", Scalar::Str(self.delta.clone())),
        ];
        extend_peer(&mut scalars, &self.peer, level);
        if level >= 3 {
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }

    fn payload(&self, _level: u8) -> Payload<'_> {
        Payload::Body(&self.output)
    }
}

/// Response from `tb status`.
#[derive(Debug, Serialize)]
pub struct StatusResponse {
    pub pane: PaneInfo,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_target: Option<String>,
    pub vault_running: bool,
    pub secrets_available: Vec<String>,
    /// The pane's resolved Claude session (spec §3), `None` for a non-agent
    /// pane. Unlike `Send`/`Read`/`Run`/`StartResponse`'s `peer`, this is
    /// populated unconditionally (not gated on `--force`): `status` is not
    /// guarded (spec §4 — it's how a caller discovers the peer in the first
    /// place), so there is no bypass to gate on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<Session>,
    /// `tb status` self-check (docs/plans/2026-08-19-status-self-check.md):
    /// `"ok"` / `"unregistered"` / `"unbound"`, or `None` when the check
    /// didn't run at all — either this isn't the bare (self) `tb status`
    /// path, or `$CLAUDE_PID` wasn't set. Populated by
    /// `session::self_messaging_health`'s `MessagingHealth::as_str()`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub self_messaging: Option<String>,
    /// Operator-facing explanation, present only when `self_messaging` is
    /// one of the two unhealthy values — `MessagingHealth::warning()`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub self_warning: Option<String>,
    /// `#{pane_mode}` (`copy-mode`, `view-mode`, ...) when the pane is in a
    /// tmux mode, `None` otherwise. Writes refuse while it is set — see
    /// `TcbError::PaneInMode`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane_mode: Option<String>,
}

/// Level 0: `kind`, `host`, `cwd`, `ssh_target`, `vault_running` (spec §2).
/// `host`/`cwd` are level-0 scalars here, not gated to level 3 like every
/// other pane-targeting response's `PaneInfo` fields — `status`'s whole
/// purpose is reporting pane metadata, so hiding it behind `-vvv` would
/// defeat the command (see `pane_metadata_headers`'s doc comment and this
/// struct's own field list). `ssh_target` goes through `opt_cell`, the same
/// choice `PaneInfo`'s own optional fields and `PollResponse`/
/// `CancelResponse`'s `elapsed` make: the key is always present, rendering
/// `Scalar::Null` when there is no ssh target, so text/JSON never gain or
/// lose a key depending on pane kind.
///
/// Level 1 adds `secrets_available` as `Scalar::List` — a real JSON array,
/// not a comma-joined `Scalar::Str`: this field was already a `Vec<String>`
/// / JSON array before `Render` existed, and collapsing it to a string would
/// silently change `tb status`'s JSON contract. Text/CSV, which have no
/// array type, render the same `List` as a comma-joined cell (see
/// `render::text`/`render::csv_out`). An empty vec renders as `[]` in JSON
/// and `""` in text/CSV — both are `vault_running: false`'s natural
/// counterpart, the only state that produces it (see `status.rs`).
///
/// Level 3 adds the remaining generic `PaneInfo` columns — `title`, `cmd`,
/// `ns`, `locked`, `id` — but not via `extend_pane_metadata`: that helper
/// also emits `host`, which is already a level-0 scalar on this response, so
/// calling it as-is would insert a duplicate `host` key (a debug-time panic
/// in `json_out`, a repeated line in text). The five fields are pushed
/// directly instead. No `name`/`stable_id` even at level 3 — the caller
/// already named this pane in the command, same reasoning as `read`/`send`.
///
/// `self_messaging`/`self_warning` are level-0 scalars too, omitted (not
/// nulled) when the self-check didn't run — same "omit rather than null"
/// choice `peer_waiting_for` makes, for the same reason: there is no
/// table-row shape to keep consistent here, so "didn't run" and "nothing to
/// report" collapse to the same missing key.
impl Render for StatusResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("kind", Scalar::Str(self.kind.clone())),
            ("host", Scalar::Str(self.pane.host.clone())),
            ("cwd", Scalar::Str(self.pane.cwd.clone())),
            ("ssh_target", opt_cell(&self.ssh_target)),
            ("vault_running", Scalar::Bool(self.vault_running)),
        ];
        if let Some(mode) = &self.pane_mode {
            scalars.push(("pane_mode", Scalar::Str(mode.clone())));
        }
        if let Some(messaging) = &self.self_messaging {
            scalars.push(("self_messaging", Scalar::Str(messaging.clone())));
        }
        if let Some(warning) = &self.self_warning {
            scalars.push(("self_warning", Scalar::Str(warning.clone())));
        }
        extend_peer(&mut scalars, &self.peer, level);
        if level >= 1 {
            scalars.push((
                "secrets_available",
                Scalar::List(self.secrets_available.clone()),
            ));
        }
        if level >= 3 {
            scalars.push(("title", Scalar::Str(self.pane.title.clone())));
            scalars.push(("cmd", Scalar::Str(self.pane.cmd.clone())));
            scalars.push(("ns", opt_cell(&self.pane.ns)));
            scalars.push(("locked", opt_cell(&self.pane.locked)));
            scalars.push(("id", Scalar::Str(self.pane.id.clone())));
        }
        scalars
    }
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

/// Level 0: `name`, `stable_id`, `matched_line` (spec §2 — `find`'s row does
/// not list `kind`/`cwd`, unlike `list`'s). Level 3 adds the same six
/// generic `PaneInfo` fields `list` adds — `title`, `host`, `cmd`, `ns`,
/// `locked`, `id` — since `find` carries a `PaneInfo` too and falls under
/// the same "level 3 = full PaneInfo" rule; `kind`/`cwd` are deliberately
/// not added even at level 3, since the spec never asks for them on `find`.
impl Render for FindResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        vec![]
    }

    fn payload(&self, level: u8) -> Payload<'_> {
        let verbose = level >= 3;
        let mut headers = vec!["name", "stable_id", "matched_line"];
        if verbose {
            headers.extend(pane_metadata_headers());
        }
        let rows = self
            .matches
            .iter()
            .map(|m| {
                let mut row = vec![
                    opt_cell(&m.pane.name),
                    Scalar::Str(m.pane.stable_id.to_string()),
                    Scalar::Str(m.matched_line.clone()),
                ];
                if verbose {
                    row.extend(pane_metadata_row(&m.pane));
                }
                row
            })
            .collect();
        Payload::Table(Table::new(headers, rows))
    }

    fn payload_key(&self) -> &'static str {
        "matches"
    }
}

/// Response from `tb send`.
#[derive(Debug, Serialize)]
pub struct SendResponse {
    pub status: String,
    pub pane: PaneInfo,
    /// Pane content captured immediately before the text was sent, so the
    /// caller can detect an unexpected pane state (e.g. a dialog) without a
    /// separate `tb read`. ANSI-stripped, visible-screen snapshot. Surfaced
    /// at level >= 1 (`-v`) only — see `extra_bodies` below; this is
    /// unrelated to `output`/`delta`, which carry the new view-relative
    /// delta at level 0 (spec §4a).
    pub before: String,
    /// The view slot this call advanced (spec §2). Minted when `--as` is
    /// omitted.
    pub view: String,
    /// `"none"`, `"append"`, or `"diff"` (spec §3/§4a). `"none"` with an
    /// empty `output` on a fresh view — see `payload` below — is the
    /// deliberate asymmetry with `read`.
    pub delta: String,
    /// The delta content computed from the pre-send capture against `view`.
    /// Empty when `delta == "none"`, including on a brand-new view: `send`
    /// establishes a baseline but does not dump a screen on every first
    /// call, unlike `read` (spec §2). A caller that wants the pre-send
    /// screen regardless passes `-v` for `before`.
    pub output: String,
    /// The `tb submit` tri-state verdict for the Enter this call composed
    /// in (tranche F): `"submitted"`, `"not_submitted"`, or `"unclear"`.
    /// `None` when `--no-enter` was passed — `send` only runs the check
    /// when it actually transmits Enter, since there is nothing yet to
    /// verify otherwise. See `commands::submit` and
    /// `docs/superpowers/specs/2026-08-11-tb-submit-design.md`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submit_status: Option<String>,
    /// `Some` only when `--force` bypassed the agent-pane guard (spec §3, §4
    /// — `send` refuses outright otherwise, so this response is never even
    /// built for an unforced agent pane).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<Session>,
}

/// Level 0: `status`, `view`, `delta`, `submit_status` (when present), and
/// the `output` delta body (spec §4a) — no pre-send screen. `output`
/// occupies this response's one `Payload` slot at every level (unlike
/// before this tranche, when the slot held `before` and only appeared from
/// level 1). `before` moves to `extra_bodies`, unchanged in when it appears
/// (level >= 1, `-v`) but no longer riding `payload` — a response has
/// exactly one `Payload` slot (see `Payload`'s doc comment), and that slot
/// is `output` now, the same `extra_bodies`-for-a-second-body pattern
/// `RunResponse` uses for `before`/`after` alongside `diff`. Level 3 adds
/// the same six generic `PaneInfo` columns `read`/`run` add there;
/// `name`/`stable_id` are omitted for the same "caller already named this
/// pane" reason as `read`.
///
/// `submit_status` (tranche F) is omitted, not nulled, when absent — the
/// same "nothing to report" reasoning `WatchResponse.matched` already
/// applies to a scalar on a single-response struct, rather than `PaneInfo`'s
/// always-present-nullable table-row fields.
impl Render for SendResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("status", Scalar::Str(self.status.clone())),
            ("view", Scalar::Str(self.view.clone())),
            ("delta", Scalar::Str(self.delta.clone())),
        ];
        if let Some(s) = &self.submit_status {
            scalars.push(("submit_status", Scalar::Str(s.clone())));
        }
        extend_peer(&mut scalars, &self.peer, level);
        if level >= 3 {
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }

    fn payload(&self, _level: u8) -> Payload<'_> {
        Payload::Body(&self.output)
    }

    fn extra_bodies(&self, level: u8) -> Vec<(&'static str, &str)> {
        if level >= 1 {
            vec![("before", self.before.as_str())]
        } else {
            Vec::new()
        }
    }
}

/// Response from `tb watch` (tranche B, task 7).
#[derive(Debug, Serialize)]
pub struct WatchResponse {
    pub pane: PaneInfo,
    /// The view slot this call advanced (spec §2/§4).
    pub view: String,
    /// `"none"`, `"append"`, or `"diff"` (spec §3/§4a).
    pub delta: String,
    /// The delta content as of whichever predicate fired. A fresh view
    /// (no stored baseline) yields the whole screen here, the same
    /// `delta::compute`-on-an-empty-baseline behaviour `read` relies on —
    /// `watch` never suppresses its body the way `send` does.
    pub output: String,
    /// The screen line that matched `--until`, present only when `--until`
    /// was given and fired. `None` when `--idle` fired instead, or when
    /// `--until` was never passed.
    pub matched: Option<String>,
    /// `Some` only when `--force` bypassed the agent-pane guard (spec §3, §4
    /// — `watch` is the fifth guarded call site alongside `send`/`read`/
    /// `run`/`start`; see `SendResponse.peer`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<Session>,
}

/// Level 0: `view`, `delta`, `matched` (only when `--until` fired), and the
/// `output` delta body (spec §4a). `matched` is omitted entirely rather than
/// emitted as `null` when absent — unlike `PaneInfo`'s optional fields
/// (`opt_cell`), which are always-present-as-nullable columns in a table
/// context, `matched` is a scalar on a single-response struct where "this
/// predicate didn't fire" and "this predicate wasn't asked for" are both
/// simply "nothing to report", so there is no table-row-shape reason to keep
/// the key around. Level 3 adds the same six generic `PaneInfo` columns
/// other single-pane responses add there; no `name`/`stable_id`, same
/// "caller already named this pane" reason as `read`/`send`.
impl Render for WatchResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("view", Scalar::Str(self.view.clone())),
            ("delta", Scalar::Str(self.delta.clone())),
        ];
        if let Some(m) = &self.matched {
            scalars.push(("matched", Scalar::Str(m.clone())));
        }
        extend_peer(&mut scalars, &self.peer, level);
        if level >= 3 {
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }

    fn payload(&self, _level: u8) -> Payload<'_> {
        Payload::Body(&self.output)
    }
}

/// Response from `tb submit` (tranche F).
#[derive(Debug, Serialize)]
pub struct SubmitResponse {
    /// The tri-state verdict: `"submitted"`, `"not_submitted"`, or
    /// `"unclear"` — see `submit::SubmitStatus` and
    /// `docs/superpowers/specs/2026-08-11-tb-submit-design.md`.
    pub status: String,
    pub pane: PaneInfo,
    /// The view slot this call judged against and advanced (spec §2/§4,
    /// extended by tranche F). Minted when `--as` is omitted, same as
    /// `read`/`send`/`watch`.
    pub view: String,
    /// `"none"`, `"append"`, or `"diff"` (spec §3/§4a) — between the view's
    /// stored baseline (the screen just before Enter was sent) and the
    /// settled screen after it.
    pub delta: String,
    pub output: String,
    /// `Some` only when `--force` bypassed the agent-pane guard (spec §3, §4
    /// — see `SendResponse.peer`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<Session>,
}

/// Level 0: `status`, `view`, `delta`, and the `output` delta body — the
/// same shape `WatchResponse` uses for its own `view`/`delta`/`output`
/// triple, with `status` (the tri-state) standing in for `matched`. Level 3
/// adds the same six generic `PaneInfo` columns other single-pane responses
/// add there; no `name`/`stable_id`, same "caller already named this pane"
/// reason as `read`/`send`/`watch`.
impl Render for SubmitResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("status", Scalar::Str(self.status.clone())),
            ("view", Scalar::Str(self.view.clone())),
            ("delta", Scalar::Str(self.delta.clone())),
        ];
        extend_peer(&mut scalars, &self.peer, level);
        if level >= 3 {
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }

    fn payload(&self, _level: u8) -> Payload<'_> {
        Payload::Body(&self.output)
    }
}

/// Response from `tb signal`.
#[derive(Debug, Serialize)]
pub struct SignalResponse {
    pub status: String,
    pub pane: PaneInfo,
    pub key: String,
}

/// `signal` is not in spec §2's table (that table predates this impl). Its
/// only decision scalar is `status` — level 0. `key` is caller-supplied to
/// `tb signal <target> <key>` and is never echoed at any level, the same
/// "caller already has it" reasoning as `run`'s dropped `command` echo and
/// `poll`/`cancel`'s dropped `handle` echo (see the status-field family
/// comment above `RunResponse`, though this is the echo case, not the
/// status-visibility case that comment addresses). Level 3 adds the same six
/// generic `PaneInfo` columns other single-pane responses add there; no
/// `name`/`stable_id`, same "caller already named this pane" reason as
/// `read`/`send`.
impl Render for SignalResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![("status", Scalar::Str(self.status.clone()))];
        if level >= 3 {
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }
}

/// Response from `tb mark`.
#[derive(Debug, Serialize)]
pub struct MarkResponse {
    pub status: String,
    pub name: String,
    pub pane_id: String,
    /// The pane's screen as of marking — `Some` for `mark`, `None` for
    /// `unmark`/`clear`/`prune`, which have no pane to show.
    ///
    /// Marking is the moment the user points you at a pane, so it is the
    /// natural moment to see what is on it. Showing it here is also what lets
    /// the look-before-touch gate (`crate::freshness`) admit the documented
    /// `mark` → act sequence without an extra round trip: the screen really
    /// was in the caller's context before it wrote. If this were demoted below
    /// level 0 the gate would be passing callers who had not seen anything,
    /// and the guarantee would be a lie.
    pub screen: Option<String>,
}

/// Level 0 (and every level — spec §2's row for this family is just
/// "`status` and the affected names", with no higher-verbosity row):
/// `status`, `name`. `pane_id` stays on the struct for `--report`'s full
/// spill but is never surfaced via `Render` — this response carries a bare
/// id string, not a `PaneInfo`, so there is no established "level-3 full
/// PaneInfo" rung for it to join.
///
/// `screen` joins them at level 0 when present — see the field's own note for
/// why it cannot be demoted.
impl Render for MarkResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("status", Scalar::Str(self.status.clone())),
            ("name", Scalar::Str(self.name.clone())),
        ];
        if let Some(screen) = &self.screen {
            scalars.push(("screen", Scalar::Str(screen.clone())));
        }
        scalars
    }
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

/// Level 0 (and only level, same reason as `MarkResponse`): `status`, plus
/// `cleared` as a real `Scalar::List` of names — spec §2's "the affected
/// names" — not the full `{name, pane_id}` objects `Serialize` produces for
/// `--report`'s spill. Per-mark `pane_id` is available there but not via
/// `Render`, same reasoning as `MarkResponse.pane_id`.
impl Render for ClearResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        vec![
            ("status", Scalar::Str(self.status.clone())),
            (
                "cleared",
                Scalar::List(self.cleared.iter().map(|c| c.name.clone()).collect()),
            ),
        ]
    }
}

// Status-like field family. `RunResponse`, `StartResponse`, `PollResponse`,
// and `CancelResponse` each carry a `status` scalar, and the four `Render`
// impls below treat its visibility differently. The rule connecting them,
// stated once here rather than reconstructed by reading all four doc
// comments in the right order:
//
// - Gate on value (e.g. `!= "completed"`) when one producer hardcodes a
//   constant while another reports genuine state — `RunResponse`, because
//   `run.rs` always sets `"completed"` while `await_cmd.rs` does not.
// - Leave unconditional when every producer reports genuine state —
//   `PollResponse`, `CancelResponse`.
// - Drop entirely when there is only one producer and it is constant —
//   `StartResponse`.
//
// Each impl's doc comment below cites which branch it follows and gives its
// own producer evidence (file/line, the literal values involved); this
// block is the one place the shape of the rule itself lives.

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
    /// The screen line that matched `tb await --until`, present only when
    /// `--until` was given and fired before the handle's own completion
    /// signal did (tranche G — mirrors `WatchResponse.matched`). Always
    /// `None` on the `tb run` path, which has no `--until`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched: Option<String>,
    /// `Some` only when `--force` bypassed the agent-pane guard (spec §3,
    /// §4 — see `SendResponse.peer`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<Session>,
}

/// Level 0: `exit_code` and the `diff` body (spec §2); `redacted`, `status`,
/// and `matched` join them conditionally, on the same pattern: emit when the
/// value carries information, stay silent when it does not. `redacted` is
/// gated on being nonzero — it is security-relevant and must stay visible
/// whenever redaction fired. `status` is gated on being anything other than
/// `"completed"` — see below for why. `matched` (tranche G) is gated on
/// being `Some` — it is `None` on every `tb run` response and on `tb await`
/// responses where `--until` was absent or never fired, so it stays silent
/// far more often than it appears, the same "omit the key" choice
/// `WatchResponse.matched` already makes. None of the three gates depend on
/// `level`; all hold at every level. No `command` echo (the caller supplied it), no
/// `pane` (the caller named it), and no `elapsed` below level 3, where it
/// joins the same six generic `PaneInfo` columns `read`/`send` add there.
/// Level 2 adds `before`/`after` via `extra_bodies`, per spec §1's ladder
/// and verification criterion 6.
///
/// **`status` follows the value-gate branch of the status-field family rule
/// above.** On the `tb run` path (`run.rs`) it is hardcoded to the constant
/// `"completed"`, because that path calls `print_error` and exits on any
/// failure before building a `RunResponse` — showing it unconditionally
/// would violate spec verification criterion 1 (`tb run … "false"` at
/// level 0 returns `exit_code` and `diff` and *nothing else*). On the `tb
/// await` path (`await_cmd.rs`) it is `Handle.status`, which `capture.rs`
/// sets to `"running"`, `"completed"`, `"cancelled"`, or `"pane_dead"`
/// depending on how the awaited command resolved — genuinely variable, and
/// exactly the kind of thing a caller needs to branch on. Gating on `!=
/// "completed"` satisfies both: `tb run` never shows it (always
/// `"completed"`), and `tb await` shows it exactly when it says something
/// `exit_code` doesn't already cover.
///
/// `before`/`after` ride `extra_bodies`, not `Payload`: `diff` already
/// occupies this response's one `Payload` slot at every level (the trait
/// allows exactly one payload per response — see `Payload`'s doc comment),
/// so a second body needs the separate channel `extra_bodies` exists for.
/// Both are `None` below level 2 (the call sites populate them only when
/// their old `verbose` flag is set — Task 5 will thread `ctx.level` through
/// instead), so `extra_bodies` reports nothing until level 2 even when
/// `level >= 2` is passed, matching "adds nothing when there is nothing to
/// add" rather than emitting an empty block.
impl Render for RunResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![(
            "exit_code",
            match self.exit_code {
                Some(code) => Scalar::Int(code as i64),
                None => Scalar::Null,
            },
        )];
        if self.redacted != 0 {
            scalars.push(("redacted", Scalar::Int(self.redacted as i64)));
        }
        if self.status != "completed" {
            scalars.push(("status", Scalar::Str(self.status.clone())));
        }
        if let Some(matched) = &self.matched {
            scalars.push(("matched", Scalar::Str(matched.clone())));
        }
        extend_peer(&mut scalars, &self.peer, level);
        if level >= 3 {
            scalars.push(("elapsed", Scalar::Str(self.elapsed.clone())));
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }

    fn payload(&self, _level: u8) -> Payload<'_> {
        Payload::Body(&self.diff)
    }

    fn payload_key(&self) -> &'static str {
        "diff"
    }

    fn extra_bodies(&self, level: u8) -> Vec<(&'static str, &str)> {
        let mut extras = Vec::new();
        if level >= 2 {
            if let Some(before) = &self.before {
                extras.push(("before", before.as_str()));
            }
            if let Some(after) = &self.after {
                extras.push(("after", after.as_str()));
            }
        }
        extras
    }
}

/// Response from `tb start`.
#[derive(Debug, Serialize)]
pub struct StartResponse {
    pub handle: String,
    pub status: String,
    pub pane: PaneInfo,
    pub command: String,
    /// `Some` only when `--force` bypassed the agent-pane guard (spec §3,
    /// §4 — see `SendResponse.peer`). **Never reaches the caller in `text`
    /// format** — `bare_text` below outranks this field entirely, per spec
    /// §3's one absolute exception: a forced `start` reports `peer` under
    /// `--format json` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<Session>,
}

/// Level 0: `handle` only (spec §2) — text format renders this and nothing
/// else via `bare_text` below, but the JSON/CSV shape follows the same
/// scalar rule independently of that exemption. No `command` echo (the
/// caller supplied it, same reasoning as `run`). `status` follows the
/// drop-entirely branch of the status-field family rule above: `start.rs`
/// has exactly one producer and it hardcodes `"running"` unconditionally
/// (there is no failure path — `capture::start_command` errors exit via
/// `print_error` before a `StartResponse` is ever built), so there is no
/// second, variable producer to gate against — the field is dropped
/// outright rather than carrying a `!= "running"` check that could never
/// fire. Level 3 adds the
/// same six generic `PaneInfo` columns `read`/`send`/`run` add; no
/// `name`/`stable_id`, for the same "caller already named this pane" reason.
impl Render for StartResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![("handle", Scalar::Str(self.handle.clone()))];
        extend_peer(&mut scalars, &self.peer, level);
        if level >= 3 {
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }

    /// `tb start`'s absolute text-format exception (spec §3, §5) — see the
    /// trait doc comment on `bare_text` and `emit_to`, which is what
    /// actually consults this.
    fn bare_text(&self) -> Option<&str> {
        Some(&self.handle)
    }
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

/// Level 0: `status`, `stabilized`, `exit_code`, plus the `diff` body when
/// present, plus `redacted` when nonzero (spec §2, and the same
/// suppress-when-zero rule §2's notes apply to every response that carries
/// it, not just `run`'s). No `handle` echo — the caller supplied it to `tb
/// poll <handle>`, same reasoning as `run`'s dropped `command`.
/// `pane_current_command` moves to level 1 per spec §2's table row for
/// `poll`. `elapsed` joins at level 3, the generic "timings" rung — there is
/// no `pane: PaneInfo` on this response for the usual level-3 metadata
/// columns to extend, since `poll` never resolves one.
///
/// **`status` follows the unconditional branch of the status-field family
/// rule above.** `capture::poll_handle` (`capture.rs:402`) sets it to
/// `"running"`, `"completed"`, or `"pane_dead"` depending on genuine,
/// unpredictable pane state — every producer reports real state, and any
/// of those three is information a caller polling in a loop needs to see,
/// so there is no constant-producer case to gate against.
impl Render for PollResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("status", Scalar::Str(self.status.clone())),
            ("stabilized", Scalar::Bool(self.stabilized)),
            (
                "exit_code",
                match self.exit_code {
                    Some(code) => Scalar::Int(code as i64),
                    None => Scalar::Null,
                },
            ),
        ];
        if self.redacted != 0 {
            scalars.push(("redacted", Scalar::Int(self.redacted as i64)));
        }
        if level >= 1 {
            scalars.push((
                "pane_current_command",
                Scalar::Str(self.pane_current_command.clone()),
            ));
        }
        if level >= 3 {
            scalars.push(("elapsed", opt_cell(&self.elapsed)));
        }
        scalars
    }

    fn payload(&self, _level: u8) -> Payload<'_> {
        match self.diff.as_deref() {
            Some(d) => Payload::Body(d),
            None => Payload::None,
        }
    }

    fn payload_key(&self) -> &'static str {
        "diff"
    }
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

/// Level 0: `status`, `exit_code`, plus the `diff` body when present (spec
/// §2). No `handle` echo, same reasoning as `poll`. Level 3 adds `elapsed`
/// and the same six generic `PaneInfo` columns `read`/`send`/`run` add;
/// no `name`/`stable_id`, same "caller already named this pane" reason.
///
/// **`status` follows the unconditional branch of the status-field family
/// rule above, for the same reason as `PollResponse`'s.** `capture::
/// cancel_handle` (`capture.rs:534`) early-returns without touching
/// `status` when the handle was no longer `"running"` by the time
/// cancellation ran (already `"completed"` or `"pane_dead"`), so
/// `CancelResponse.status` is not reliably `"cancelled"` — it genuinely
/// varies with the race between the cancel request and the command
/// finishing on its own, and that variation is exactly what a caller
/// issuing `tb cancel` needs to know.
impl Render for CancelResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("status", Scalar::Str(self.status.clone())),
            (
                "exit_code",
                match self.exit_code {
                    Some(code) => Scalar::Int(code as i64),
                    None => Scalar::Null,
                },
            ),
        ];
        if level >= 3 {
            scalars.push(("elapsed", opt_cell(&self.elapsed)));
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }

    fn payload(&self, _level: u8) -> Payload<'_> {
        match self.diff.as_deref() {
            Some(d) => Payload::Body(d),
            None => Payload::None,
        }
    }

    fn payload_key(&self) -> &'static str {
        "diff"
    }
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

/// `probe`/`mode` predate spec §2's table and are not in it. Both follow the
/// same "decision scalars at level 0, diagnostic detail higher" principle
/// the rest of the ladder uses — applied fresh here, since both commands are
/// themselves diagnostic tools, so their level-0 set is deliberately still
/// their core outcome rather than stripped to nothing.
///
/// Level 0: `calibrated`, `detected_mode`, `has_visible_indicator` — the
/// three outcomes a caller scripting around `tb probe` branches on: did
/// calibration succeed, what mode did the pane end in, and can mode be
/// detected visually at all going forward. Level 1 adds `process` (which
/// process's signature this calibrated) and `injected_indicator` (what, if
/// anything, `tb` injected to force a visible cue) — identifying detail not
/// needed for the immediate decision but wanted when debugging a
/// calibration. Level 3 adds the raw `insert_signature`/`normal_signature`
/// snapshots the calibration diffed (single-line captures — `probe::
/// calibrate` takes `last_line` of each capture, not a full screen — so
/// these are cheap enough to be scalars, not a `Payload::Body`) plus the
/// same six generic `PaneInfo` columns other single-pane responses add
/// there; no `name`/`stable_id`, same "caller already named this pane"
/// reason as `read`/`send`.
impl Render for ProbeResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("calibrated", Scalar::Bool(self.calibrated)),
            ("detected_mode", Scalar::Str(self.detected_mode.clone())),
            (
                "has_visible_indicator",
                Scalar::Bool(self.has_visible_indicator),
            ),
        ];
        if level >= 1 {
            scalars.push(("process", Scalar::Str(self.process.clone())));
            scalars.push(("injected_indicator", opt_cell(&self.injected_indicator)));
        }
        if level >= 3 {
            scalars.push((
                "insert_signature",
                Scalar::Str(self.insert_signature.clone()),
            ));
            scalars.push((
                "normal_signature",
                Scalar::Str(self.normal_signature.clone()),
            ));
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }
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

/// Level 0: `mode`, `needs_calibration`, `no_indicator` — the outcome of
/// checking vi mode plus the two flags explaining why `mode` might be
/// `null` (no prior `tb probe`, or the process has no visible mode
/// indicator at all), all of which a caller branches on immediately. Level
/// 1 adds `process`. Level 3 adds the same six generic `PaneInfo` columns
/// other single-pane responses add there; no `name`/`stable_id`, same
/// reason as `read`/`send`/`probe`.
impl Render for ModeResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("mode", opt_cell(&self.mode)),
            ("needs_calibration", Scalar::Bool(self.needs_calibration)),
            ("no_indicator", Scalar::Bool(self.no_indicator)),
        ];
        if level >= 1 {
            scalars.push(("process", Scalar::Str(self.process.clone())));
        }
        if level >= 3 {
            extend_pane_metadata(&mut scalars, &self.pane);
        }
        scalars
    }
}

/// Response from every `tb grant` form.
///
/// Note what is **not** here: the confirmation code. It goes to the attached
/// tmux client's screen and nowhere else — putting it on stdout would let the
/// agent read its own challenge back and the round trip would prove nothing.
#[derive(Debug, Serialize)]
pub struct GrantResponse {
    /// `awaiting-confirmation`, `granted`, `revoked`, `active` or `none`.
    pub status: String,
    /// The grant in the spelling the user would type, e.g.
    /// `tb grant scope session`.
    pub grant: Option<String>,
    pub limit: Option<String>,
    /// What the caller must do next, when that is not obvious from `status`.
    pub note: Option<String>,
}

/// Level 0 carries everything: a grant response is four short fields and the
/// caller needs all of them to know what to do next. Higher levels add
/// nothing.
impl Render for GrantResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        vec![
            ("status", Scalar::Str(self.status.clone())),
            ("grant", opt_cell(&self.grant)),
            ("limit", opt_cell(&self.limit)),
            ("note", opt_cell(&self.note)),
        ]
    }
}

/// Response from `tb vault store`.
#[derive(Debug, Serialize)]
pub struct VaultStoreResponse {
    pub status: String,
    pub name: String,
    pub panes: Vec<String>,
    pub ttl_secs: Option<u64>,
}

/// Level 0: `status`, `name`. `panes` is caller-supplied (`--pane` args to
/// `tb vault store`) and, like `signal`'s `key`, is never echoed. `ttl_secs`
/// is not caller-supplied verbatim — it is `tb`'s own parse of the `--ttl`
/// string (`vault::parse_ttl`) into seconds — so unlike `panes` it joins at
/// level 3 as confirmation of that computation rather than being dropped
/// outright.
impl Render for VaultStoreResponse {
    fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
        let mut scalars = vec![
            ("status", Scalar::Str(self.status.clone())),
            ("name", Scalar::Str(self.name.clone())),
        ];
        if level >= 3 {
            scalars.push(("panes", Scalar::List(self.panes.clone())));
            scalars.push((
                "ttl_secs",
                match self.ttl_secs {
                    Some(t) => Scalar::Int(t as i64),
                    None => Scalar::Null,
                },
            ));
        }
        scalars
    }
}

/// Response from `tb vault capture`.
#[derive(Debug, Serialize)]
pub struct VaultCaptureResponse {
    pub status: String,
    pub name: String,
}

/// Level 0 (and only level — the struct carries nothing else): `status`,
/// `name`.
impl Render for VaultCaptureResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        vec![
            ("status", Scalar::Str(self.status.clone())),
            ("name", Scalar::Str(self.name.clone())),
        ]
    }
}

/// Response from `tb vault send`.
#[derive(Debug, Serialize)]
pub struct VaultSendResponse {
    pub status: String,
    pub name: String,
    pub pane: String,
}

/// Level 0 (and only level): `status`, `name`, `pane` — unlike `signal`'s
/// caller-supplied `key`, the resolved target pane is this command's whole
/// point (which pane actually received the secret), so it is not dropped.
impl Render for VaultSendResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        vec![
            ("status", Scalar::Str(self.status.clone())),
            ("name", Scalar::Str(self.name.clone())),
            ("pane", Scalar::Str(self.pane.clone())),
        ]
    }
}

/// Response from `tb vault list`.
#[derive(Debug, Serialize)]
pub struct VaultListResponse {
    pub secrets: Vec<crate::vault::SecretInfo>,
    pub vault_running: bool,
}

/// Level 0: `vault_running` scalar, plus a tabular `name`/`ttl`/`pane`
/// payload (spec §2). `pane` is `Scalar::List`, not a comma-joined string —
/// a secret can be associated with more than one pane (`SecretInfo.panes`),
/// so it goes through the same typed-list channel `StatusResponse.
/// secrets_available` does. `ttl` renders `Scalar::Null` for a secret with
/// no TTL, not the string `"no-ttl"` the old ad-hoc plain branch printed —
/// text/CSV's own idiom for absence, per `opt_cell`'s doc comment, applied
/// here to a numeric field the same way. Level 3 adds an `age_secs` column.
impl Render for VaultListResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        vec![("vault_running", Scalar::Bool(self.vault_running))]
    }

    fn payload(&self, level: u8) -> Payload<'_> {
        let verbose = level >= 3;
        let mut headers = vec!["name", "ttl", "pane"];
        if verbose {
            headers.push("age_secs");
        }
        let rows = self
            .secrets
            .iter()
            .map(|s| {
                let mut row = vec![
                    Scalar::Str(s.name.clone()),
                    match s.ttl_secs {
                        Some(t) => Scalar::Int(t as i64),
                        None => Scalar::Null,
                    },
                    Scalar::List(s.panes.clone()),
                ];
                if verbose {
                    row.push(Scalar::Int(s.age_secs as i64));
                }
                row
            })
            .collect();
        Payload::Table(Table::new(headers, rows))
    }

    fn payload_key(&self) -> &'static str {
        "secrets"
    }
}

/// Response from `tb vault purge`.
#[derive(Debug, Serialize)]
pub struct VaultPurgeResponse {
    pub status: String,
    pub target: String,
}

/// Level 0 (and only level): `status`, `target`. `target` unifies the two
/// ad-hoc JSON shapes `run_purge` used to print (`"target": "all"` for
/// `--all`, `"name": n` for a single secret) into one field, since both
/// answer the same question ("what did this purge apply to") and a caller
/// branching on the response should not have to check which of two keys is
/// present.
impl Render for VaultPurgeResponse {
    fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
        vec![
            ("status", Scalar::Str(self.status.clone())),
            ("target", Scalar::Str(self.target.clone())),
        ]
    }
}

/// Generic error response for JSON output.
#[derive(Debug, Serialize)]
pub struct ErrorResponse {
    pub error: String,
}

/// Top-level JSON keys whose values are large free text / lists. Under
/// `--report` these are dropped from the inline summary and live only in the
/// spilled report file. Everything else (status, exit_code, handle, pane,
/// elapsed, redacted, …) stays inline so the caller can branch without opening
/// the file.
const BULKY_KEYS: &[&str] = &["before", "after", "diff", "output", "panes", "matches"];

/// Wraps a `Render` response to build the `--report` inline summary: drops
/// `BULKY_KEYS` scalars, blanks the payload when its `payload_key()` is
/// itself bulky, and appends `report` (the spill path) and `tokens_est` (an
/// approximate token count for the spilled text — see `crate::tokens`;
/// named `tokens_est`, not `tokens`, because it's an estimate, not an exact
/// count).
///
/// This is the one place bulky-filtering and report-path injection happen.
/// Doing it as a `Render` adapter — rather than teaching each response's
/// `Render` impl or each format backend about `--report` — means the
/// filtering runs identically for every response and every format, and
/// `Render` impls stay concerned only with their own fields.
struct ReportSummary<'a, T: Render> {
    inner: &'a T,
    report_path: String,
    tokens_est: u64,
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
        scalars.push(("tokens_est", Scalar::Int(self.tokens_est as i64)));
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
/// (`ctx.format` at `ctx.level`, bulky fields dropped, `report` path and
/// `tokens_est` — an approximate token count for the spilled text, see
/// `crate::tokens` — added) is written.
///
/// If the spill fails, we do not drop the bulky fields and hand back a path
/// to a nonexistent file (Codex BLOCKER 5) — we fall back to the full JSON
/// inline, with a stderr note.
///
/// This is also where `tb start`'s bare-handle exemption (spec §3, §5) is
/// enforced: checked first, before the CSV/`--report` combination is even
/// considered, because it outranks every other rule in these specs
/// (including a `--report` spill — a bare handle has no bulky field, so
/// there is nothing to spill, and spilling anyway would create a report
/// file the inline output never points at).
fn emit_to<T, W>(response: &T, ctx: &OutputCtx, out: &mut W) -> Result<(), EmitError>
where
    T: Render + Serialize,
    W: Write,
{
    if ctx.format == Format::Text
        && let Some(bare) = response.bare_text()
    {
        writeln!(out, "{bare}").unwrap();
        return Ok(());
    }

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
            // Same text that landed in the spilled file (write_report
            // pretty-prints the same `full` value) — the estimate should
            // describe what the caller would actually read there.
            let spilled_text = serde_json::to_string_pretty(&full).unwrap();
            let summary = ReportSummary {
                inner: response,
                report_path: path,
                tokens_est: crate::tokens::estimate_tokens(&spilled_text),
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

/// Error response for the agent-pane guard (`TcbError::AgentPaneGuarded`,
/// `error.rs`; raised by `session::guard_agent_pane`). A generic
/// `ErrorResponse` carries only `error`; spec §3 also wants `peer`/
/// `peer_status` "inside the guard error" — structured fields, not just
/// text embedded in the message — so a caller scripting against `--format
/// json` can branch on the peer the same way a forced response reports it,
/// without parsing the message string. `session_id`/`peer_cwd` join at
/// level >= 1, the same ladder every other response's peer fields follow
/// (see `extend_peer`).
#[derive(Debug, Serialize)]
struct AgentGuardErrorResponse {
    error: String,
    peer: String,
    peer_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peer_waiting_for: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peer_in_state_secs: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peer_cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peer_transcript: Option<String>,
}

/// Builds the pretty-printed JSON body for the agent-pane guard's error.
/// Split from `print_agent_guard_error` (which calls `std::process::exit`,
/// same reason `emit`/`emit_to` are split) so the shape is testable without
/// killing the test process.
fn agent_guard_error_json(error: &str, session: &Session, level: u8) -> String {
    let body = AgentGuardErrorResponse {
        error: error.to_string(),
        peer: session.name.clone(),
        peer_status: session.status.clone(),
        peer_waiting_for: session.waiting_for.clone(),
        peer_in_state_secs: peer_in_state_secs(session.status_updated_at),
        session_id: (level >= 1).then(|| session.session_id.clone()),
        peer_cwd: (level >= 1).then(|| session.cwd.clone()),
        peer_transcript: (level >= 1)
            .then(|| crate::session::resolve_transcript(&session.session_id))
            .flatten()
            .map(|p| p.to_string_lossy().into_owned()),
    };
    serde_json::to_string_pretty(&body).unwrap()
}

/// Print the agent-pane guard's error to stderr as JSON and exit 1 — see
/// `AgentGuardErrorResponse`. Always JSON, matching `print_error`'s
/// existing convention of not consulting `ctx.format` for error output.
pub fn print_agent_guard_error(error: &str, session: &Session, level: u8) -> ! {
    eprintln!("{}", agent_guard_error_json(error, session, level));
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
        assert!(
            inline["tokens_est"].as_u64().is_some_and(|n| n > 0),
            "tokens_est should be a positive estimate alongside report: {inline}"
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

    /// Builds a `PaneInfo` with distinct, greppable values in every field so
    /// a test can assert on any of them without ambiguity.
    fn sample_pane(id: &str) -> PaneInfo {
        PaneInfo {
            name: Some(format!("codeword-{id}")),
            ns: Some("proj".to_string()),
            id: format!("main:0.{id}"),
            stable_id: PaneId::parse(&format!("%{id}")).unwrap(),
            title: "my task title".to_string(),
            host: "dev-host".to_string(),
            cwd: "/home/user/work".to_string(),
            cmd: "zsh".to_string(),
            locked: Some("busy".to_string()),
            kind: PaneKind::Shell,
        }
    }

    #[test]
    fn list_level0_emits_four_csv_columns() {
        let resp = ListResponse {
            panes: vec![sample_pane("1")],
        };
        let csv = crate::render::csv_out::csv_out(&resp, 0).unwrap();
        let header = csv.lines().next().unwrap();
        assert_eq!(header, "name,stable_id,kind,cwd");
    }

    #[test]
    fn list_level3_adds_metadata_columns() {
        let resp = ListResponse {
            panes: vec![sample_pane("1")],
        };
        let csv = crate::render::csv_out::csv_out(&resp, 3).unwrap();
        let header = csv.lines().next().unwrap();
        assert_eq!(
            header,
            "name,stable_id,kind,cwd,title,host,cmd,ns,locked,id"
        );
        assert!(csv.contains("my task title"), "title value missing: {csv}");
        assert!(csv.contains("dev-host"), "host value missing: {csv}");
    }

    #[test]
    fn list_csv_quotes_cwd_with_comma() {
        let mut pane = sample_pane("1");
        pane.cwd = "/home/user, work".to_string();
        let resp = ListResponse { panes: vec![pane] };
        let csv = crate::render::csv_out::csv_out(&resp, 0).unwrap();

        let mut reader = csv::Reader::from_reader(csv.as_bytes());
        let headers = reader.headers().unwrap().clone();
        let cwd_idx = headers.iter().position(|h| h == "cwd").unwrap();
        let record = reader.records().next().unwrap().unwrap();
        assert_eq!(&record[cwd_idx], "/home/user, work");
    }

    #[test]
    fn list_json_uses_panes_key_and_kind_string() {
        let resp = ListResponse {
            panes: vec![sample_pane("1")],
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let panes = value["panes"].as_array().expect("panes is a JSON array");
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0]["kind"], serde_json::json!("shell"));
        assert_eq!(panes[0]["name"], serde_json::json!("codeword-1"));
        assert!(value.get("output").is_none());
    }

    #[test]
    fn list_opt_fields_render_as_empty_cell_when_none() {
        let mut pane = sample_pane("1");
        pane.name = None;
        let resp = ListResponse { panes: vec![pane] };
        let csv = crate::render::csv_out::csv_out(&resp, 0).unwrap();
        let mut reader = csv::Reader::from_reader(csv.as_bytes());
        let record = reader.records().next().unwrap().unwrap();
        assert_eq!(&record[0], "", "None name should render as an empty cell");
    }

    #[test]
    fn list_json_renders_none_name_as_real_null_not_empty_string() {
        let mut pane = sample_pane("1");
        pane.name = None;
        let resp = ListResponse { panes: vec![pane] };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let name = &value["panes"][0]["name"];
        assert!(
            name.is_null(),
            "None name must serialize as JSON null, not \"\": got {name:?}"
        );
    }

    #[test]
    fn find_level0_emits_three_csv_columns() {
        let resp = FindResponse {
            matches: vec![FindMatch {
                pane: sample_pane("1"),
                matched_line: "found this".to_string(),
            }],
        };
        let csv = crate::render::csv_out::csv_out(&resp, 0).unwrap();
        let header = csv.lines().next().unwrap();
        assert_eq!(header, "name,stable_id,matched_line");
        assert!(csv.contains("found this"));
        assert!(
            !csv.contains("kind") && !csv.contains("cwd"),
            "find level 0 must not carry list's kind/cwd columns: {csv}"
        );
    }

    #[test]
    fn find_level3_adds_metadata_columns_but_not_kind_or_cwd() {
        let resp = FindResponse {
            matches: vec![FindMatch {
                pane: sample_pane("1"),
                matched_line: "found this".to_string(),
            }],
        };
        let csv = crate::render::csv_out::csv_out(&resp, 3).unwrap();
        let header = csv.lines().next().unwrap();
        assert_eq!(
            header,
            "name,stable_id,matched_line,title,host,cmd,ns,locked,id"
        );
    }

    #[test]
    fn find_json_uses_matches_key() {
        let resp = FindResponse {
            matches: vec![FindMatch {
                pane: sample_pane("1"),
                matched_line: "found this".to_string(),
            }],
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let matches = value["matches"]
            .as_array()
            .expect("matches is a JSON array");
        assert_eq!(matches[0]["matched_line"], serde_json::json!("found this"));
        assert!(value.get("output").is_none());
    }

    #[test]
    fn read_level0_has_view_delta_and_content() {
        let resp = ReadResponse {
            pane: sample_pane("1"),
            output: "line one\nline two".to_string(),
            lines: 2,
            view: "myview".to_string(),
            delta: "append".to_string(),
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["output"], "line one\nline two");
        assert_eq!(value["view"], "myview");
        assert_eq!(value["delta"], "append");
        assert!(
            value.get("pane").is_none(),
            "level 0 must not carry pane: {value}"
        );
        assert!(
            value.get("lines").is_none(),
            "level 0 must not carry lines: {value}"
        );
    }

    #[test]
    fn read_level3_adds_pane_metadata_not_identity() {
        let resp = ReadResponse {
            pane: sample_pane("1"),
            output: "content".to_string(),
            lines: 1,
            view: "myview".to_string(),
            delta: "diff".to_string(),
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["title"], "my task title");
        assert_eq!(value["host"], "dev-host");
        assert!(
            value.get("name").is_none() && value.get("stable_id").is_none(),
            "read never echoes pane identity, even at level 3: {value}"
        );
    }

    #[test]
    fn send_level0_omits_pre_send_screen_but_has_view_and_delta() {
        let resp = SendResponse {
            status: "sent".to_string(),
            pane: sample_pane("1"),
            before: "pre-send screen contents".to_string(),
            view: "myview".to_string(),
            delta: "none".to_string(),
            output: String::new(),
            submit_status: None,
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "sent");
        assert_eq!(value["view"], "myview");
        assert_eq!(value["delta"], "none");
        assert_eq!(value["output"], "");
        assert!(
            value.get("before").is_none(),
            "level 0 must not carry the pre-send screen: {value}"
        );
        assert!(
            value.get("submit_status").is_none(),
            "submit_status must be omitted, not null, when --no-enter skipped verification: {value}"
        );
    }

    #[test]
    fn send_level0_includes_submit_status_when_present() {
        let resp = SendResponse {
            status: "sent".to_string(),
            pane: sample_pane("1"),
            before: "pre-send screen contents".to_string(),
            view: "myview".to_string(),
            delta: "none".to_string(),
            output: String::new(),
            submit_status: Some("not_submitted".to_string()),
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["submit_status"], "not_submitted");
    }

    #[test]
    fn send_level1_includes_pre_send_screen() {
        let resp = SendResponse {
            status: "sent".to_string(),
            pane: sample_pane("1"),
            before: "pre-send screen contents".to_string(),
            view: "myview".to_string(),
            delta: "none".to_string(),
            output: String::new(),
            submit_status: None,
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "sent");
        assert_eq!(value["before"], "pre-send screen contents");
    }

    #[test]
    fn run_level0_has_exit_code_and_diff_only() {
        let resp = RunResponse {
            status: "completed".to_string(),
            command: "false".to_string(),
            pane: sample_pane("1"),
            before: None,
            after: None,
            diff: "some diff output".to_string(),
            exit_code: Some(1),
            redacted: 0,
            elapsed: "0.3s".to_string(),
            matched: None,
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["exit_code"], 1);
        assert_eq!(value["diff"], "some diff output");
        assert!(value.get("command").is_none(), "no command echo: {value}");
        assert!(value.get("pane").is_none(), "no pane at level 0: {value}");
        assert!(
            value.get("elapsed").is_none(),
            "no elapsed below level 3: {value}"
        );
        assert!(
            value.get("before").is_none() && value.get("after").is_none(),
            "before/after must not appear below level 2: {value}"
        );
        assert!(
            value.get("status").is_none(),
            "status is omitted when \"completed\" — verification criterion 1: {value}"
        );
    }

    #[test]
    fn run_level0_omits_status_when_completed() {
        let resp = RunResponse {
            status: "completed".to_string(),
            command: "true".to_string(),
            pane: sample_pane("1"),
            before: None,
            after: None,
            diff: String::new(),
            exit_code: Some(0),
            redacted: 0,
            elapsed: "0.1s".to_string(),
            matched: None,
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("status").is_none(),
            "status must be omitted when \"completed\": {value}"
        );
    }

    #[test]
    fn run_level0_includes_status_when_not_completed() {
        let resp = RunResponse {
            status: "cancelled".to_string(),
            command: "sleep 100".to_string(),
            pane: sample_pane("1"),
            before: None,
            after: None,
            diff: String::new(),
            exit_code: None,
            redacted: 0,
            elapsed: "0.1s".to_string(),
            matched: None,
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "cancelled");
    }

    #[test]
    fn run_omits_redacted_when_zero() {
        let resp = RunResponse {
            status: "completed".to_string(),
            command: "true".to_string(),
            pane: sample_pane("1"),
            before: None,
            after: None,
            diff: String::new(),
            exit_code: Some(0),
            redacted: 0,
            elapsed: "0.1s".to_string(),
            matched: None,
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("redacted").is_none(),
            "redacted must be omitted when zero: {value}"
        );
    }

    #[test]
    fn run_includes_redacted_when_nonzero() {
        let resp = RunResponse {
            status: "completed".to_string(),
            command: "echo secret".to_string(),
            pane: sample_pane("1"),
            before: None,
            after: None,
            diff: "***REDACTED***".to_string(),
            exit_code: Some(0),
            redacted: 2,
            elapsed: "0.1s".to_string(),
            matched: None,
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["redacted"], 2);
    }

    #[test]
    fn run_level3_adds_elapsed_and_pane_metadata() {
        let resp = RunResponse {
            status: "completed".to_string(),
            command: "true".to_string(),
            pane: sample_pane("1"),
            before: None,
            after: None,
            diff: String::new(),
            exit_code: Some(0),
            redacted: 0,
            elapsed: "0.4s".to_string(),
            matched: None,
            peer: None,
        };
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["elapsed"], "0.4s");
        assert_eq!(value["title"], "my task title");
        assert!(
            value.get("name").is_none() && value.get("stable_id").is_none(),
            "run never echoes pane identity: {value}"
        );
    }

    fn run_with_before_after() -> RunResponse {
        RunResponse {
            status: "completed".to_string(),
            command: "true".to_string(),
            pane: sample_pane("1"),
            before: Some("pane before the run".to_string()),
            after: Some("pane after the run".to_string()),
            diff: "the diff".to_string(),
            exit_code: Some(0),
            redacted: 0,
            elapsed: "0.2s".to_string(),
            matched: None,
            peer: None,
        }
    }

    #[test]
    fn run_level2_includes_before_and_after() {
        let resp = run_with_before_after();

        for level in [0u8, 1] {
            let json = crate::render::json_out::json_out(&resp, level);
            let value: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert!(
                value.get("before").is_none() && value.get("after").is_none(),
                "before/after must not appear at level {level}: {value}"
            );
        }

        let json = crate::render::json_out::json_out(&resp, 2);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["before"], "pane before the run");
        assert_eq!(value["after"], "pane after the run");
    }

    #[test]
    fn run_level2_json_has_separate_keys() {
        let resp = run_with_before_after();
        let json = crate::render::json_out::json_out(&resp, 2);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["diff"], "the diff");
        assert_eq!(value["before"], "pane before the run");
        assert_eq!(value["after"], "pane after the run");
        assert_ne!(value["diff"], value["before"]);
        assert_ne!(value["before"], value["after"]);
    }

    /// Pins the text backend's extra-body delimiter (`--- {key} ---`, set
    /// off by a blank line on each side) so it cannot drift silently.
    #[test]
    fn run_level2_text_delimits_before_and_after() {
        let resp = run_with_before_after();
        let out = crate::render::text::text(&resp, 2);
        assert_eq!(
            out,
            "exit_code=0\n\nthe diff\n\n--- before ---\npane before the run\n\n--- after ---\npane after the run"
        );
    }

    fn sample_start() -> StartResponse {
        StartResponse {
            handle: "h-abc123".to_string(),
            status: "running".to_string(),
            pane: sample_pane("1"),
            command: "cargo build".to_string(),
            peer: None,
        }
    }

    #[test]
    fn start_level0_json_is_handle_only() {
        let resp = sample_start();
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["handle"], "h-abc123");
        assert!(
            value.get("status").is_none(),
            "start never echoes its constant status: {value}"
        );
        assert!(value.get("pane").is_none(), "no pane at level 0: {value}");
        assert!(value.get("command").is_none(), "no command echo: {value}");
    }

    #[test]
    fn start_level3_json_adds_pane_metadata_not_identity() {
        let resp = sample_start();
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["title"], "my task title");
        assert_eq!(value["host"], "dev-host");
        assert!(
            value.get("name").is_none() && value.get("stable_id").is_none(),
            "start never echoes pane identity: {value}"
        );
    }

    /// The absolute exception (spec §3/§5): `tb start` in text format is a
    /// bare handle with no `key=value` framing, at every verbosity level.
    #[test]
    fn start_text_format_is_bare_handle_at_every_level() {
        for level in 0u8..=3 {
            let resp = sample_start();
            let ctx = OutputCtx {
                format: Format::Text,
                level,
                report: false,
            };
            let mut buf = Vec::new();
            emit_to(&resp, &ctx, &mut buf).unwrap();
            assert_eq!(
                String::from_utf8(buf).unwrap(),
                "h-abc123\n",
                "level {level} must render as a bare handle"
            );
        }
    }

    /// `--report` must not break the bare-handle exemption: no `report=`
    /// line, and (per spec §5) nothing to spill in the first place.
    #[test]
    fn start_text_format_bare_handle_survives_report() {
        let resp = sample_start();
        let ctx = OutputCtx {
            format: Format::Text,
            level: 0,
            report: true,
        };
        let mut buf = Vec::new();
        emit_to(&resp, &ctx, &mut buf).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap(), "h-abc123\n");
    }

    /// Under `--format json`, `start` behaves like every other response —
    /// the bare-handle exemption is text-only.
    #[test]
    fn start_json_format_is_not_bare() {
        let resp = sample_start();
        let ctx = OutputCtx {
            format: Format::Json,
            level: 0,
            report: false,
        };
        let mut buf = Vec::new();
        emit_to(&resp, &ctx, &mut buf).unwrap();
        let value: serde_json::Value =
            serde_json::from_slice(&buf).expect("json format is not the bare handle");
        assert_eq!(value["handle"], "h-abc123");
    }

    fn sample_poll(status: &str, diff: Option<&str>, redacted: u32) -> PollResponse {
        PollResponse {
            handle: "h-abc123".to_string(),
            status: status.to_string(),
            stabilized: true,
            diff: diff.map(|s| s.to_string()),
            exit_code: Some(0),
            pane_current_command: "cargo".to_string(),
            redacted,
            elapsed: Some("0.5s".to_string()),
        }
    }

    #[test]
    fn poll_level0_has_status_stabilized_diff_exit_code() {
        let resp = sample_poll("completed", Some("some diff"), 0);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "completed");
        assert_eq!(value["stabilized"], serde_json::json!(true));
        assert!(
            value["stabilized"].is_boolean(),
            "stabilized must be a real bool: {value}"
        );
        assert_eq!(value["diff"], "some diff");
        assert_eq!(value["exit_code"], 0);
        assert!(
            value.get("handle").is_none(),
            "no handle echo, caller supplied it: {value}"
        );
        assert!(
            value.get("pane_current_command").is_none(),
            "pane_current_command moves to level 1: {value}"
        );
        assert!(
            value.get("elapsed").is_none(),
            "elapsed is level-3 only: {value}"
        );
    }

    #[test]
    fn poll_status_shown_unconditionally_even_when_completed() {
        // Unlike RunResponse, PollResponse has no producer that hardcodes
        // "completed" — status is genuine handle state and always shown.
        let resp = sample_poll("completed", None, 0);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "completed");
    }

    #[test]
    fn poll_diff_absent_when_none() {
        let resp = sample_poll("running", None, 0);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("diff").is_none(),
            "no diff key when handle.diff is None: {value}"
        );
    }

    #[test]
    fn poll_level1_adds_pane_current_command() {
        let resp = sample_poll("running", None, 0);
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["pane_current_command"], "cargo");
    }

    #[test]
    fn poll_level3_adds_elapsed() {
        let resp = sample_poll("running", None, 0);
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["elapsed"], "0.5s");
    }

    #[test]
    fn poll_omits_redacted_when_zero_includes_when_nonzero() {
        let clean = sample_poll("completed", Some("d"), 0);
        let json = crate::render::json_out::json_out(&clean, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("redacted").is_none());

        let dirty = sample_poll("completed", Some("***REDACTED***"), 3);
        let json = crate::render::json_out::json_out(&dirty, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["redacted"], 3);
    }

    fn sample_cancel(status: &str, diff: Option<&str>) -> CancelResponse {
        CancelResponse {
            handle: "h-abc123".to_string(),
            status: status.to_string(),
            pane: sample_pane("1"),
            diff: diff.map(|s| s.to_string()),
            exit_code: Some(130),
            elapsed: Some("1.2s".to_string()),
        }
    }

    #[test]
    fn cancel_level0_has_status_diff_exit_code() {
        let resp = sample_cancel("cancelled", Some("some diff"));
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "cancelled");
        assert_eq!(value["diff"], "some diff");
        assert_eq!(value["exit_code"], 130);
        assert!(value.get("handle").is_none(), "no handle echo: {value}");
        assert!(value.get("pane").is_none(), "no pane at level 0: {value}");
        assert!(
            value.get("elapsed").is_none(),
            "elapsed is level-3 only: {value}"
        );
    }

    #[test]
    fn cancel_status_shown_unconditionally_even_when_completed() {
        // cancel_handle early-returns without overwriting status when the
        // handle was already "completed"/"pane_dead" — genuinely variable,
        // so it is never gated the way RunResponse's status is.
        let resp = sample_cancel("completed", None);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "completed");
    }

    #[test]
    fn cancel_diff_absent_when_none() {
        let resp = sample_cancel("cancelled", None);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("diff").is_none());
    }

    #[test]
    fn cancel_level3_adds_elapsed_and_pane_metadata_not_identity() {
        let resp = sample_cancel("cancelled", None);
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["elapsed"], "1.2s");
        assert_eq!(value["title"], "my task title");
        assert_eq!(value["host"], "dev-host");
        assert!(
            value.get("name").is_none() && value.get("stable_id").is_none(),
            "cancel never echoes pane identity: {value}"
        );
    }

    fn sample_status(
        ssh_target: Option<&str>,
        secrets: &[&str],
        vault_running: bool,
    ) -> StatusResponse {
        StatusResponse {
            pane: sample_pane("1"),
            kind: "shell".to_string(),
            ssh_target: ssh_target.map(|s| s.to_string()),
            vault_running,
            secrets_available: secrets.iter().map(|s| s.to_string()).collect(),
            peer: None,
            self_messaging: None,
            self_warning: None,
            pane_mode: None,
        }
    }

    #[test]
    fn status_reports_pane_mode_only_when_set() {
        let mut resp = sample_status(None, &[], true);
        let json = crate::render::json_out::json_out(&resp, 0);
        assert!(!json.contains("pane_mode"), "{json}");
        resp.pane_mode = Some("view-mode".to_string());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["pane_mode"], "view-mode");
    }

    #[test]
    fn status_has_no_screen_field_at_any_level() {
        let resp = sample_status(None, &["vault-token"], true);
        for level in 0..=3 {
            let json = crate::render::json_out::json_out(&resp, level);
            let value: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert!(
                value.get("screen").is_none(),
                "status must never carry a screen field, level {level}: {value}"
            );
            let text = crate::render::text::text(&resp, level);
            assert!(
                !text.lines().any(|l| l.starts_with("screen=")),
                "status text must never carry a screen= line, level {level}: {text}"
            );
        }
    }

    #[test]
    fn status_level0_has_vault_running_not_secrets() {
        let resp = sample_status(None, &["vault-token"], true);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["vault_running"], true);
        assert!(
            value["vault_running"].is_boolean(),
            "vault_running must render as a JSON boolean, not a string: {value}"
        );
        assert!(
            value.get("secrets_available").is_none(),
            "secrets_available is level-1, must be absent at level 0: {value}"
        );
        assert_eq!(value["kind"], "shell");
        assert_eq!(value["host"], "dev-host");
        assert_eq!(value["cwd"], "/home/user/work");
    }

    #[test]
    fn status_level1_adds_secrets_available() {
        let resp = sample_status(None, &["vault-token", "ssh-key"], true);
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("secrets_available").is_some());
    }

    #[test]
    fn status_secrets_available_is_json_array_not_string() {
        let resp = sample_status(None, &["vault-token", "ssh-key"], true);
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let arr = value["secrets_available"]
            .as_array()
            .expect("secrets_available must be a real JSON array, not a comma-joined string");
        assert_eq!(
            arr,
            &vec![
                serde_json::Value::String("vault-token".to_string()),
                serde_json::Value::String("ssh-key".to_string()),
            ]
        );
    }

    #[test]
    fn status_secrets_available_empty_is_empty_array_not_null_or_string() {
        let resp = sample_status(None, &[], false);
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["secrets_available"], serde_json::json!([]));
    }

    #[test]
    fn status_ssh_target_absent_renders_null_not_omitted() {
        let resp = sample_status(None, &[], false);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("ssh_target").is_some_and(|v| v.is_null()),
            "absent ssh_target must be a present null key, not an omitted one: {value}"
        );
    }

    #[test]
    fn status_level3_adds_pane_metadata_without_duplicate_host() {
        let resp = sample_status(Some("user@host"), &[], true);
        // json_out debug_asserts on any duplicate scalar key; a naive
        // extend_pane_metadata call here would collide on `host`, which is
        // already a level-0 scalar. This test would panic on that collision
        // in addition to checking the values below.
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["title"], "my task title");
        assert_eq!(value["cmd"], "zsh");
        assert_eq!(value["host"], "dev-host");
        assert_eq!(value["ssh_target"], "user@host");
        assert!(
            value.get("name").is_none() && value.get("stable_id").is_none(),
            "status never echoes pane identity: {value}"
        );
    }

    #[test]
    fn status_self_check_absent_when_not_run() {
        let mut resp = sample_status(None, &[], false);
        resp.self_messaging = None;
        resp.self_warning = None;
        for level in 0..=3 {
            let json = crate::render::json_out::json_out(&resp, level);
            let value: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert!(
                value.get("self_messaging").is_none() && value.get("self_warning").is_none(),
                "self-check fields must be absent, not null, when the check didn't run, level {level}: {value}"
            );
        }
    }

    #[test]
    fn status_self_check_ok_has_no_warning() {
        let mut resp = sample_status(None, &[], false);
        resp.self_messaging = Some("ok".to_string());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["self_messaging"], "ok");
        assert!(
            value.get("self_warning").is_none(),
            "a healthy self-check must not carry a warning: {value}"
        );
    }

    #[test]
    fn status_self_check_unregistered_carries_warning_at_level0() {
        let mut resp = sample_status(None, &[], false);
        resp.self_messaging = Some("unregistered".to_string());
        resp.self_warning = Some("this session has no entry".to_string());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["self_messaging"], "unregistered");
        assert_eq!(value["self_warning"], "this session has no entry");
    }

    #[test]
    fn status_self_check_unbound_carries_warning_at_level0() {
        let mut resp = sample_status(None, &[], false);
        resp.self_messaging = Some("unbound".to_string());
        resp.self_warning = Some("registered but its messaging socket is missing".to_string());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["self_messaging"], "unbound");
        assert_eq!(
            value["self_warning"],
            "registered but its messaging socket is missing"
        );
    }

    #[test]
    fn signal_level0_has_status_only_no_key_echo() {
        let resp = SignalResponse {
            status: "sent".to_string(),
            pane: sample_pane("1"),
            key: "C-c".to_string(),
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "sent");
        assert!(value.get("key").is_none(), "key is never echoed: {value}");
        assert!(value.get("pane").is_none(), "no pane at level 0: {value}");
    }

    #[test]
    fn signal_level3_adds_pane_metadata_but_never_key() {
        let resp = SignalResponse {
            status: "sent".to_string(),
            pane: sample_pane("1"),
            key: "C-c".to_string(),
        };
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["title"], "my task title");
        assert!(
            value.get("key").is_none(),
            "key is never echoed, even at level 3: {value}"
        );
        assert!(
            value.get("name").is_none() && value.get("stable_id").is_none(),
            "signal never echoes pane identity: {value}"
        );
    }

    #[test]
    fn mark_has_status_and_name_no_pane_id_at_any_level() {
        let resp = MarkResponse {
            status: "marked".to_string(),
            name: "build".to_string(),
            pane_id: "%7".to_string(),
            // The unmark/clear shape, which carries no screen. The
            // screen-bearing shape is asserted separately below.
            screen: None,
        };
        for level in 0u8..=3 {
            let json = crate::render::json_out::json_out(&resp, level);
            let value: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(value["status"], "marked");
            assert_eq!(value["name"], "build");
            assert!(
                value.get("pane_id").is_none(),
                "pane_id must never surface via Render, level {level}: {value}"
            );
        }
    }

    /// `mark` returns the pane's screen at **level 0**, and the level matters:
    /// it is what lets the look-before-touch gate (`crate::freshness`) admit
    /// the documented mark-then-act sequence. Demoted below level 0, the
    /// caller would not see the screen and the gate would be passing callers
    /// who had observed nothing.
    #[test]
    fn mark_surfaces_the_screen_at_every_level_including_zero() {
        let resp = MarkResponse {
            status: "marked".to_string(),
            name: "build".to_string(),
            pane_id: "%7".to_string(),
            screen: Some("$ ls\nfoo bar\n".to_string()),
        };
        for level in 0u8..=3 {
            let json = crate::render::json_out::json_out(&resp, level);
            let value: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(
                value["screen"], "$ ls\nfoo bar\n",
                "screen must be present at level {level}: {value}"
            );
        }
    }

    #[test]
    fn clear_reports_status_and_names_as_real_array_not_objects() {
        let resp = ClearResponse {
            status: "cleared".to_string(),
            cleared: vec![
                ClearedMark {
                    name: "build".to_string(),
                    pane_id: "%1".to_string(),
                },
                ClearedMark {
                    name: "deploy".to_string(),
                    pane_id: "%2".to_string(),
                },
            ],
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "cleared");
        let names = value["cleared"]
            .as_array()
            .expect("cleared must be a real JSON array");
        assert_eq!(
            names,
            &vec![
                serde_json::Value::String("build".to_string()),
                serde_json::Value::String("deploy".to_string()),
            ]
        );
    }

    #[test]
    fn clear_never_leaks_pane_id() {
        let resp = ClearResponse {
            status: "pruned".to_string(),
            cleared: vec![ClearedMark {
                name: "build".to_string(),
                pane_id: "%1".to_string(),
            }],
        };
        for level in 0u8..=3 {
            let json = crate::render::json_out::json_out(&resp, level);
            assert!(
                !json.contains("%1"),
                "pane_id must never surface via Render, level {level}: {json}"
            );
        }
    }

    fn sample_probe(injected: Option<&str>) -> ProbeResponse {
        ProbeResponse {
            pane: sample_pane("1"),
            process: "nvim".to_string(),
            detected_mode: "insert".to_string(),
            has_visible_indicator: true,
            insert_signature: "-- INSERT --".to_string(),
            normal_signature: "".to_string(),
            calibrated: true,
            injected_indicator: injected.map(|s| s.to_string()),
        }
    }

    #[test]
    fn probe_level0_has_core_outcome_only() {
        let resp = sample_probe(None);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["calibrated"], true);
        assert_eq!(value["detected_mode"], "insert");
        assert_eq!(value["has_visible_indicator"], true);
        assert!(
            value.get("process").is_none(),
            "process is level 1: {value}"
        );
        assert!(
            value.get("insert_signature").is_none(),
            "insert_signature is level 3: {value}"
        );
    }

    #[test]
    fn probe_level1_adds_process_and_injected_indicator() {
        let resp = sample_probe(Some("~"));
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["process"], "nvim");
        assert_eq!(value["injected_indicator"], "~");
    }

    #[test]
    fn probe_level3_adds_signatures_and_pane_metadata_not_identity() {
        let resp = sample_probe(None);
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["insert_signature"], "-- INSERT --");
        assert_eq!(value["normal_signature"], "");
        assert_eq!(value["title"], "my task title");
        assert!(
            value.get("name").is_none() && value.get("stable_id").is_none(),
            "probe never echoes pane identity: {value}"
        );
    }

    fn sample_mode(mode: Option<&str>) -> ModeResponse {
        ModeResponse {
            pane: sample_pane("1"),
            process: "nvim".to_string(),
            mode: mode.map(|s| s.to_string()),
            needs_calibration: mode.is_none(),
            no_indicator: false,
        }
    }

    #[test]
    fn mode_level0_has_core_fields_not_process() {
        let resp = sample_mode(Some("insert"));
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["mode"], "insert");
        assert_eq!(value["needs_calibration"], false);
        assert_eq!(value["no_indicator"], false);
        assert!(
            value.get("process").is_none(),
            "process is level 1: {value}"
        );
    }

    #[test]
    fn mode_null_mode_renders_as_real_null() {
        let resp = sample_mode(None);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value["mode"].is_null(), "absent mode must be null: {value}");
        assert_eq!(value["needs_calibration"], true);
    }

    #[test]
    fn mode_level1_adds_process() {
        let resp = sample_mode(Some("normal"));
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["process"], "nvim");
    }

    #[test]
    fn mode_level3_adds_pane_metadata_not_identity() {
        let resp = sample_mode(Some("normal"));
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["title"], "my task title");
        assert!(
            value.get("name").is_none() && value.get("stable_id").is_none(),
            "mode never echoes pane identity: {value}"
        );
    }

    #[test]
    fn vault_store_level0_has_status_name_no_panes_no_ttl() {
        let resp = VaultStoreResponse {
            status: "stored".to_string(),
            name: "api-key".to_string(),
            panes: vec!["build".to_string()],
            ttl_secs: Some(3600),
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "stored");
        assert_eq!(value["name"], "api-key");
        assert!(value.get("panes").is_none(), "panes is level 3: {value}");
        assert!(
            value.get("ttl_secs").is_none(),
            "ttl_secs is level 3: {value}"
        );
    }

    #[test]
    fn vault_store_level3_adds_panes_list_and_ttl_secs() {
        let resp = VaultStoreResponse {
            status: "stored".to_string(),
            name: "api-key".to_string(),
            panes: vec!["build".to_string(), "deploy".to_string()],
            ttl_secs: Some(3600),
        };
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let panes = value["panes"].as_array().expect("panes is a real array");
        assert_eq!(
            panes,
            &vec![
                serde_json::Value::String("build".to_string()),
                serde_json::Value::String("deploy".to_string()),
            ]
        );
        assert_eq!(value["ttl_secs"], 3600);
    }

    #[test]
    fn vault_store_ttl_secs_null_when_none() {
        let resp = VaultStoreResponse {
            status: "stored".to_string(),
            name: "api-key".to_string(),
            panes: vec![],
            ttl_secs: None,
        };
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value["ttl_secs"].is_null());
    }

    #[test]
    fn vault_capture_has_status_and_name_only() {
        let resp = VaultCaptureResponse {
            status: "captured".to_string(),
            name: "api-key".to_string(),
        };
        let json = crate::render::json_out::json_out(&resp, 3);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "captured");
        assert_eq!(value["name"], "api-key");
    }

    #[test]
    fn vault_send_has_status_name_and_pane() {
        let resp = VaultSendResponse {
            status: "sent".to_string(),
            name: "api-key".to_string(),
            pane: "%3".to_string(),
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["status"], "sent");
        assert_eq!(value["name"], "api-key");
        assert_eq!(value["pane"], "%3");
    }

    fn sample_secret(
        name: &str,
        ttl_secs: Option<u64>,
        panes: &[&str],
    ) -> crate::vault::SecretInfo {
        crate::vault::SecretInfo {
            name: name.to_string(),
            panes: panes.iter().map(|s| s.to_string()).collect(),
            ttl_secs,
            age_secs: 42,
        }
    }

    #[test]
    fn vault_list_level0_emits_name_ttl_pane_csv_columns() {
        let resp = VaultListResponse {
            secrets: vec![sample_secret("api-key", Some(3600), &["build"])],
            vault_running: true,
        };
        let csv = crate::render::csv_out::csv_out(&resp, 0).unwrap();
        let header = csv.lines().next().unwrap();
        assert_eq!(header, "name,ttl,pane");
    }

    #[test]
    fn vault_list_pane_is_json_array_not_comma_string() {
        let resp = VaultListResponse {
            secrets: vec![sample_secret("api-key", Some(3600), &["build", "deploy"])],
            vault_running: true,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let pane = value["secrets"][0]["pane"]
            .as_array()
            .expect("pane must be a real JSON array, not a comma-joined string");
        assert_eq!(
            pane,
            &vec![
                serde_json::Value::String("build".to_string()),
                serde_json::Value::String("deploy".to_string()),
            ]
        );
        assert_eq!(value["vault_running"], true);
    }

    #[test]
    fn vault_list_ttl_null_when_absent() {
        let resp = VaultListResponse {
            secrets: vec![sample_secret("api-key", None, &["build"])],
            vault_running: true,
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value["secrets"][0]["ttl"].is_null());
    }

    #[test]
    fn vault_list_level3_adds_age_secs_column() {
        let resp = VaultListResponse {
            secrets: vec![sample_secret("api-key", Some(3600), &["build"])],
            vault_running: true,
        };
        let csv = crate::render::csv_out::csv_out(&resp, 3).unwrap();
        let header = csv.lines().next().unwrap();
        assert_eq!(header, "name,ttl,pane,age_secs");
        assert!(csv.contains("42"), "age_secs value missing: {csv}");
    }

    #[test]
    fn vault_purge_unifies_all_and_name_into_target() {
        let all = VaultPurgeResponse {
            status: "purged".to_string(),
            target: "all".to_string(),
        };
        let json = crate::render::json_out::json_out(&all, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["target"], "all");

        let one = VaultPurgeResponse {
            status: "purged".to_string(),
            target: "api-key".to_string(),
        };
        let json = crate::render::json_out::json_out(&one, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["target"], "api-key");
        assert!(value.get("name").is_none(), "unified into target: {value}");
    }

    // --- peer/peer_status fields (spec §3) ---

    fn sample_peer() -> Session {
        Session {
            name: "skilleval-c0".to_string(),
            status: Some("idle".to_string()),
            session_id: "sid-42".to_string(),
            kind: "interactive".to_string(),
            cwd: "/home/u/agent-work".to_string(),
            waiting_for: None,
            status_updated_at: None,
        }
    }

    #[test]
    fn status_reports_peer_and_peer_status_at_level0() {
        let mut resp = sample_status(None, &[], false);
        resp.peer = Some(sample_peer());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["peer"], "skilleval-c0");
        assert_eq!(value["peer_status"], "idle");
        assert!(
            value.get("session_id").is_none(),
            "session_id is level >= 1: {value}"
        );
        assert!(
            value.get("peer_cwd").is_none(),
            "peer_cwd is level >= 1: {value}"
        );
    }

    #[test]
    fn status_level1_adds_session_id_and_peer_cwd() {
        let mut resp = sample_status(None, &[], false);
        resp.peer = Some(sample_peer());
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["session_id"], "sid-42");
        assert_eq!(value["peer_cwd"], "/home/u/agent-work");
    }

    #[test]
    fn status_omits_peer_fields_when_no_peer() {
        let resp = sample_status(None, &[], false);
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("peer").is_none(), "no peer: {value}");
        assert!(value.get("peer_status").is_none(), "no peer: {value}");
        assert!(value.get("session_id").is_none(), "no peer: {value}");
        assert!(value.get("peer_cwd").is_none(), "no peer: {value}");
    }

    #[test]
    fn status_peer_status_null_when_registry_status_null() {
        let mut resp = sample_status(None, &[], false);
        let mut peer = sample_peer();
        peer.status = None;
        resp.peer = Some(peer);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("peer_status").is_some_and(|v| v.is_null()),
            "absent registry status renders as a present null, not omitted: {value}"
        );
    }

    #[test]
    fn send_forced_response_includes_peer() {
        let mut resp = SendResponse {
            status: "sent".to_string(),
            pane: sample_pane("1"),
            before: "screen".to_string(),
            view: "myview".to_string(),
            delta: "none".to_string(),
            output: String::new(),
            submit_status: None,
            peer: Some(sample_peer()),
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["peer"], "skilleval-c0");
        assert_eq!(value["peer_status"], "idle");

        resp.peer = None;
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("peer").is_none(),
            "unforced/non-agent send carries no peer: {value}"
        );
    }

    #[test]
    fn read_forced_response_includes_peer_even_at_level0() {
        // ReadResponse's only other level-0 scalars are `view`/`delta` —
        // peer must still surface alongside them.
        let resp = ReadResponse {
            pane: sample_pane("1"),
            output: "content".to_string(),
            lines: 1,
            view: "myview".to_string(),
            delta: "append".to_string(),
            peer: Some(sample_peer()),
        };
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["peer"], "skilleval-c0");
    }

    #[test]
    fn run_forced_response_includes_peer() {
        let mut resp = run_with_before_after();
        resp.peer = Some(sample_peer());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["peer"], "skilleval-c0");
        assert_eq!(value["peer_status"], "idle");
    }

    #[test]
    fn start_forced_json_includes_peer() {
        let mut resp = sample_start();
        resp.peer = Some(sample_peer());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["peer"], "skilleval-c0");
        assert_eq!(value["peer_status"], "idle");
    }

    /// Spec §3's one absolute exception: even a forced `tb start` with a
    /// peer stays a bare handle in text format at every level — `bare_text`
    /// outranks the peer fields entirely.
    #[test]
    fn start_forced_text_format_is_still_bare_handle() {
        let mut resp = sample_start();
        resp.peer = Some(sample_peer());
        for level in 0u8..=3 {
            let ctx = OutputCtx {
                format: Format::Text,
                level,
                report: false,
            };
            let mut buf = Vec::new();
            emit_to(&resp, &ctx, &mut buf).unwrap();
            let out = String::from_utf8(buf).unwrap();
            assert_eq!(out, "h-abc123\n", "level {level} must still be bare: {out}");
            assert!(
                !out.contains("skilleval-c0"),
                "peer must never leak into bare text: {out}"
            );
        }
    }

    #[test]
    fn agent_guard_error_json_carries_structured_peer_fields() {
        let session = sample_peer();
        let json = agent_guard_error_json(
            "pane 'worker' is Claude session 'skilleval-c0' (idle)",
            &session,
            0,
        );
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["peer"], "skilleval-c0");
        assert_eq!(value["peer_status"], "idle");
        assert!(
            value.get("session_id").is_none(),
            "session_id is level >= 1: {value}"
        );
        assert!(value["error"].as_str().unwrap().contains("skilleval-c0"));
    }

    #[test]
    fn agent_guard_error_json_level1_adds_session_id_and_peer_cwd() {
        let session = sample_peer();
        let json = agent_guard_error_json("guarded", &session, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["session_id"], "sid-42");
        assert_eq!(value["peer_cwd"], "/home/u/agent-work");
    }

    #[test]
    fn agent_guard_error_json_null_status_renders_as_null_not_omitted() {
        let mut session = sample_peer();
        session.status = None;
        let json = agent_guard_error_json("guarded", &session, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("peer_status").is_some_and(|v| v.is_null()));
    }

    // --- peer heartbeat fields: peer_waiting_for / peer_in_state_secs (tranche E) ---

    #[test]
    fn peer_in_state_secs_at_computes_elapsed_seconds() {
        // 91_000 ms elapsed = 91 seconds.
        assert_eq!(peer_in_state_secs_at(Some(1_000_000), 1_091_000), Some(91));
    }

    #[test]
    fn peer_in_state_secs_at_none_when_source_absent() {
        assert_eq!(peer_in_state_secs_at(None, 1_091_000), None);
    }

    #[test]
    fn peer_in_state_secs_at_none_when_now_precedes_timestamp() {
        // Clock skew / stale fixture "now" — must degrade to None, not a
        // negative or wrapped-around number.
        assert_eq!(peer_in_state_secs_at(Some(1_000_000), 500_000), None);
    }

    #[test]
    fn status_reports_peer_waiting_for_and_in_state_secs_at_level0() {
        let mut peer = sample_peer();
        peer.waiting_for = Some("permission prompt".to_string());
        peer.status_updated_at = Some(1_000_000);
        let mut resp = sample_status(None, &[], false);
        resp.peer = Some(peer);
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["peer_waiting_for"], "permission prompt");
        assert!(
            value["peer_in_state_secs"].is_number(),
            "peer_in_state_secs must be a JSON number, not a string: {value}"
        );
    }

    #[test]
    fn status_omits_peer_waiting_for_and_in_state_secs_when_absent() {
        // sample_peer() carries no waiting_for/status_updated_at by default.
        let mut resp = sample_status(None, &[], false);
        resp.peer = Some(sample_peer());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("peer_waiting_for").is_none(),
            "no waiting_for on the session: {value}"
        );
        assert!(
            value.get("peer_in_state_secs").is_none(),
            "no status_updated_at on the session: {value}"
        );
    }

    #[test]
    fn agent_guard_error_json_carries_waiting_for_and_in_state_secs() {
        let mut session = sample_peer();
        session.waiting_for = Some("permission prompt".to_string());
        session.status_updated_at = Some(1_000_000);
        let json = agent_guard_error_json("guarded", &session, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["peer_waiting_for"], "permission prompt");
        assert!(value["peer_in_state_secs"].is_number());
    }

    // --- peer_transcript (tranche E, level 1) ---

    #[test]
    fn status_omits_peer_transcript_at_level0() {
        let mut resp = sample_status(None, &[], false);
        resp.peer = Some(sample_peer());
        let json = crate::render::json_out::json_out(&resp, 0);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("peer_transcript").is_none(),
            "peer_transcript is level >= 1: {value}"
        );
    }

    #[test]
    fn status_omits_peer_transcript_at_level1_when_not_found() {
        // sample_peer()'s session_id ("sid-42") has no matching transcript
        // anywhere on the real filesystem tests run against.
        let mut resp = sample_status(None, &[], false);
        resp.peer = Some(sample_peer());
        let json = crate::render::json_out::json_out(&resp, 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            value.get("peer_transcript").is_none(),
            "no transcript file exists for this fixture session_id: {value}"
        );
    }
}
