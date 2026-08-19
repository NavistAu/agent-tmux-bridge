//! Maps a tmux pane to the Claude Code session running in it, via the
//! on-disk session registry Claude Code itself maintains.
//!
//! **The registry is an undocumented implementation detail.** Its path and
//! schema are not public API. Every read degrades to "no match" rather than
//! erroring: a missing directory, an unreadable file, malformed JSON, or a
//! missing required field must never panic or propagate an error — they
//! just mean this entry (or the whole scan) contributes nothing.
//!
//! Mapping is a flat scan, not a process-tree walk: each registry entry
//! carries a `tmux` field of the form `<session>:@<window>.<%pane>` — the
//! session's own record of which pane it occupies (e.g.
//! `"main:@23.%175"`). Resolving a pane is: scan
//! `<config_dir>/sessions/*.json`, find the entry whose `tmux` field's
//! `%N` component equals the target `PaneId`.
//!
//! **A registry entry alone does not mean the pane is reachable.**
//! Cross-session messaging (`SendMessage`) delivers over a per-session
//! Unix inbox socket; a session only binds one when messaging is
//! available to it. Bare-mode sessions and sessions with feature-flag
//! evaluation disabled have a registry entry but no socket. A pane is a
//! reachable peer **iff** its entry's `messagingSocketPath` is present
//! **and** that path exists on disk as a socket — this reproduces
//! Claude Code's own `ListAgents` exactly (verified 2026-08-09 across
//! five live cases; see the design spec's "Verified and unverified
//! facts"). Liveness of the owning pid is not part of the test: all five
//! verified cases had a live pid, including the two that must resolve to
//! no peer.

use crate::pane_id::PaneId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// A Claude Code session resolved from the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Session {
    pub name: String,
    pub status: Option<String>,
    pub session_id: String,
    pub kind: String,
    pub cwd: String,
    /// What the session is blocked on, e.g. `"permission prompt"` — an open
    /// string, not a closed enum (tranche E). `None` when the registry
    /// field is absent or `null`; degrades silently like every other
    /// optional field here rather than treating an unrecognised value as
    /// invalid.
    pub waiting_for: Option<String>,
    /// Epoch milliseconds when `status` last changed, per the registry's
    /// `statusUpdatedAt` (tranche E). `None` when absent or `null`.
    pub status_updated_at: Option<u64>,
}

/// Registry entry as Claude Code writes it. Only the fields tb needs are
/// deserialized; live entries also carry `pid`, `startedAt`, `procStart`,
/// `version`, `peerProtocol`, `entrypoint`, `nameSource`, and `updatedAt` —
/// none of that is declared here, so it is silently ignored rather than
/// tracked (no `deny_unknown_fields`).
#[derive(Debug, Clone, Deserialize)]
struct RegistryEntry {
    name: Option<String>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    kind: Option<String>,
    cwd: Option<String>,
    /// Open string passthrough — not a closed enum. Observed values include
    /// `idle`, `shell`, `waiting`; unrecognised values are reported as-is.
    status: Option<String>,
    /// `<session>:@<window>.<%pane>`, e.g. `"main:@23.%175"`.
    tmux: Option<String>,
    /// Path to the session's cross-session-messaging inbox socket. Absent
    /// (missing or `null`) for bare-mode sessions and sessions with
    /// messaging disabled — see the module docs for why this gates
    /// reachability rather than the entry's mere presence.
    #[serde(rename = "messagingSocketPath")]
    messaging_socket_path: Option<String>,
    /// What the session is blocked on (tranche E). Open string, may be
    /// absent from the JSON entirely (schema has already drifted once under
    /// this project — see the module docs) as well as explicitly `null`.
    /// `Option<T>` fields deserialize to `None` when the key is missing
    /// without needing `#[serde(default)]` — same as every other optional
    /// field on this struct.
    #[serde(rename = "waitingFor")]
    waiting_for: Option<String>,
    /// Epoch millis of the last `status` change (tranche E). Same
    /// absent-or-null tolerance as `waitingFor`.
    #[serde(rename = "statusUpdatedAt")]
    status_updated_at: Option<u64>,
}

/// `$CLAUDE_CONFIG_DIR` when set and non-empty, `~/.claude` otherwise.
/// Never hardcode the home-relative path — call this instead.
pub fn config_dir() -> PathBuf {
    config_dir_from(|key| std::env::var(key).ok())
}

/// `config_dir` with an injectable env lookup, so the fallback logic is
/// testable without mutating the real process environment.
fn config_dir_from(get: impl Fn(&str) -> Option<String>) -> PathBuf {
    if let Some(dir) = get("CLAUDE_CONFIG_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = get("HOME").unwrap_or_default();
    PathBuf::from(home).join(".claude")
}

/// Extract the `%N` pane component from a `tmux` field value of the form
/// `<session>:@<window>.<%pane>`. Returns `None` if the last `.`-separated
/// segment doesn't look like a pane id, rather than guessing.
fn tmux_pane_component(field: &str) -> Option<&str> {
    let last = field.rsplit('.').next()?;
    let digits = last.strip_prefix('%')?;
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        Some(last)
    } else {
        None
    }
}

/// Scan `dir` for `*.json` registry entries. Missing directory, unreadable
/// file, or malformed JSON are all skipped silently — one bad file never
/// prevents a sibling from being read.
fn scan(dir: &Path) -> Vec<RegistryEntry> {
    let mut out = Vec::new();
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return out;
    };
    for dir_entry in read_dir.flatten() {
        let path = dir_entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(entry) = serde_json::from_str::<RegistryEntry>(&text) {
            out.push(entry);
        }
    }
    out
}

/// Directory scans, cached per sessions-dir path for the process lifetime.
/// A `tb list` over many panes calling `resolve_peer` repeatedly therefore
/// reads the directory once, not once per pane. Keyed by path (rather than
/// a single unconditional cache) so tests using distinct fixture
/// directories don't share stale results.
static SCAN_CACHE: OnceLock<Mutex<HashMap<PathBuf, Vec<RegistryEntry>>>> = OnceLock::new();

fn cached_scan(dir: &Path) -> Vec<RegistryEntry> {
    let cache = SCAN_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(entries) = guard.get(dir) {
        return entries.clone();
    }
    let entries = scan(dir);
    guard.insert(dir.to_path_buf(), entries.clone());
    entries
}

/// True when `path` exists on disk as a Unix domain socket. A single
/// `stat`, not a connect attempt — cheap enough to call per candidate
/// entry, and it doesn't care whether anything is currently listening
/// (dropping a `UnixListener` closes the fd but leaves the socket special
/// file in place, which is still a bound inbox from `SendMessage`'s point
/// of view). A missing path, a regular file, or a directory at that path
/// all return `false` rather than erroring.
fn is_bound_socket(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.file_type().is_socket())
        .unwrap_or(false)
}

/// Find the registry entry whose `tmux` field names `pane`, within
/// `sessions_dir`. Split out from `resolve_peer` so it can be unit tested
/// against fixture directories without touching real env vars.
fn resolve_in_dir(pane: &PaneId, sessions_dir: &Path) -> Option<Session> {
    resolve_in_dir_with_socket_check(pane, sessions_dir, is_bound_socket)
}

/// Core of `resolve_in_dir`, with the socket-existence check taken as a
/// parameter (mirrors `config_dir_from`'s injectable env lookup) so unit
/// tests can assert "this path is/isn't a bound socket" without binding a
/// real one — see the `is_bound_socket`-specific test below for the case
/// that does exercise the real filesystem check.
fn resolve_in_dir_with_socket_check(
    pane: &PaneId,
    sessions_dir: &Path,
    socket_exists: impl Fn(&Path) -> bool,
) -> Option<Session> {
    let entries = cached_scan(sessions_dir);
    let target = pane.as_str();
    for entry in &entries {
        let Some(tmux_field) = entry.tmux.as_deref() else {
            continue;
        };
        let Some(pane_component) = tmux_pane_component(tmux_field) else {
            continue;
        };
        if pane_component != target {
            continue;
        }
        // This is the entry that claims `pane` — reachability and a missing
        // `name` both invalidate the match itself rather than falling
        // through to scan further entries (duplicate `tmux` claims are not
        // expected). An absent `messagingSocketPath`, or a path that isn't
        // a bound socket on disk, means this session has no inbox: not a
        // reachable peer, degrade to no match at all.
        let socket_path = entry.messaging_socket_path.as_deref()?;
        if !socket_exists(Path::new(socket_path)) {
            return None;
        }
        let name = entry.name.clone()?;
        return Some(Session {
            name,
            status: entry.status.clone(),
            session_id: entry.session_id.clone().unwrap_or_default(),
            kind: entry.kind.clone().unwrap_or_default(),
            cwd: entry.cwd.clone().unwrap_or_default(),
            waiting_for: entry.waiting_for.clone(),
            status_updated_at: entry.status_updated_at,
        });
    }
    None
}

/// True when `pane` is the pane tb itself is running in. Split out from
/// `resolve_peer` so the self-reference check is unit-testable without
/// mutating the real `$TMUX_PANE` env var.
fn is_self_pane(pane: &PaneId, tmux_pane_env: Option<&str>) -> bool {
    tmux_pane_env == Some(pane.as_str())
}

/// Resolve `pane` to the Claude Code session running in it, or `None` if no
/// registry entry claims it.
///
/// tb is frequently run from inside a Claude session against that same
/// session's own pane — a session cannot `SendMessage` itself, so that case
/// must resolve to `None` (classifying the pane `Tui`, not `Agent`) rather
/// than trapping an agent reading its own screen. Detected by comparing
/// `pane` against `$TMUX_PANE`, which tmux sets to the *running* pane's own
/// id in every process it spawns.
pub fn resolve_peer(pane: &PaneId) -> Option<Session> {
    let tmux_pane_env = std::env::var("TMUX_PANE").ok();
    if is_self_pane(pane, tmux_pane_env.as_deref()) {
        return None;
    }
    let sessions_dir = config_dir().join("sessions");
    resolve_in_dir(pane, &sessions_dir)
}

/// Locate a session's full JSONL transcript (tranche E).
///
/// Claude Code writes each session's transcript to
/// `<config_dir>/projects/<cwd-slug>/<sessionId>.jsonl`. The `<cwd-slug>`
/// mangling is lossy and undocumented (both `/` and `.` become `-`, so e.g.
/// `/home/alice/ws/example.proj` and `/home/alice/ws/example-proj` would
/// mangle to the same slug) — it cannot be reliably computed backwards from
/// `cwd`. Instead this scans `<config_dir>/projects/*/` for a file named
/// `<session_id>.jsonl`; since `session_id` is a UUID, one directory scan is
/// enough to find it unambiguously.
///
/// Returns `None` — never an error — when `config_dir()/projects` is
/// missing, unreadable, or contains no matching file, consistent with every
/// other degrade-silently rule in this module.
pub fn resolve_transcript(session_id: &str) -> Option<PathBuf> {
    resolve_transcript_in(session_id, &config_dir().join("projects"))
}

/// Core of `resolve_transcript`, with the projects directory taken as a
/// parameter so it is unit-testable against a fixture directory without
/// touching `$CLAUDE_CONFIG_DIR`.
fn resolve_transcript_in(session_id: &str, projects_dir: &Path) -> Option<PathBuf> {
    let filename = format!("{session_id}.jsonl");
    let read_dir = std::fs::read_dir(projects_dir).ok()?;
    for dir_entry in read_dir.flatten() {
        let path = dir_entry.path();
        if !path.is_dir() {
            continue;
        }
        let candidate = path.join(&filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Cross-session-messaging health of the calling Claude Code session's own
/// registry entry — `tb status`'s self-check (see
/// `docs/plans/2026-08-19-status-self-check.md`):
///
/// - `Unregistered`: no `<pid>.json` for this session's own pid at all — the
///   session is invisible to peers' `ListAgents`/`SendMessage`. Always a
///   bug; restarting `claude` fixes it.
/// - `Unbound`: the entry exists but its `messagingSocketPath` is missing,
///   or doesn't name a bound socket on disk — the session can send but
///   never receive. **Not necessarily a bug**: per the module docs,
///   bare-mode sessions and sessions with messaging feature-flag evaluation
///   disabled land here too, by design — the registry gives no way to tell
///   that apart from an actually-broken bootstrap, so `warning()` hedges
///   rather than asserting breakage or promising a restart will help.
///
/// This is a different question from `resolve_peer`'s reachability check:
/// that answers "can I reach *this pane*", scanning by the `tmux` field;
/// this answers "is *my own* session healthy", looked up by pid. A session
/// with no working inbox may also have no `tmux` field a pane-keyed scan
/// could ever match, so the two checks can't be unified into one lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessagingHealth {
    Ok,
    Unregistered,
    Unbound,
}

impl MessagingHealth {
    /// The scalar value `tb status` reports as `self_messaging`.
    pub fn as_str(&self) -> &'static str {
        match self {
            MessagingHealth::Ok => "ok",
            MessagingHealth::Unregistered => "unregistered",
            MessagingHealth::Unbound => "unbound",
        }
    }

    /// Operator-facing explanation for `self_warning`. `None` for `Ok` —
    /// health is reported via `self_messaging` alone; there is nothing to
    /// warn about.
    pub fn warning(&self) -> Option<&'static str> {
        match self {
            MessagingHealth::Ok => None,
            MessagingHealth::Unregistered => Some(
                "this session has no entry in the Claude Code session registry — \
                 it is invisible to peers' ListAgents/SendMessage; restarting claude fixes it",
            ),
            MessagingHealth::Unbound => Some(
                "this session is registered but has no bound messaging socket, so it \
                 can send but never receive cross-session messages — expected if it's \
                 running in bare mode or with the messaging feature flag disabled; \
                 otherwise this is the known messaging-bootstrap bug, and restarting \
                 claude fixes it",
            ),
        }
    }
}

/// `$CLAUDE_PID` when set and non-empty — the pid Claude Code sets in every
/// subprocess environment for the session that spawned it, the same
/// category of affordance `$TMUX_PANE`/`$CLAUDE_CONFIG_DIR` already are
/// elsewhere in this module. `None` means either tb isn't running inside a
/// Claude Code session at all, or the running version predates this env
/// var — either way there is no self to check, so callers should skip the
/// self-check entirely rather than reporting it broken.
pub fn self_pid() -> Option<String> {
    self_pid_from(|key| std::env::var(key).ok())
}

/// Core of `self_pid`, with the env lookup injectable — mirrors
/// `config_dir_from`.
fn self_pid_from(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    get("CLAUDE_PID").filter(|s| !s.is_empty())
}

/// Check `pid`'s own registry entry under the real `$CLAUDE_CONFIG_DIR`/
/// `~/.claude` sessions directory.
pub fn self_messaging_health(pid: &str) -> MessagingHealth {
    self_messaging_health_in(pid, &config_dir().join("sessions"), is_bound_socket)
}

/// Core of `self_messaging_health`, with the sessions directory and socket
/// check both injectable (mirrors `resolve_in_dir`/
/// `resolve_in_dir_with_socket_check`) so it is unit-testable against
/// fixture directories without touching the real filesystem or env.
fn self_messaging_health_in(
    pid: &str,
    sessions_dir: &Path,
    socket_exists: impl Fn(&Path) -> bool,
) -> MessagingHealth {
    let Ok(text) = std::fs::read_to_string(sessions_dir.join(format!("{pid}.json"))) else {
        return MessagingHealth::Unregistered;
    };
    // The file exists, so this is a registration problem at worst, never
    // "unregistered" — malformed JSON or a missing `messagingSocketPath`
    // both mean the socket can't be confirmed, i.e. unbound.
    let socket_path = serde_json::from_str::<RegistryEntry>(&text)
        .ok()
        .and_then(|entry| entry.messaging_socket_path);
    match socket_path {
        Some(path) if socket_exists(Path::new(&path)) => MessagingHealth::Ok,
        _ => MessagingHealth::Unbound,
    }
}

/// Outcome of `guard_agent_pane` when it does not refuse: either no peer was
/// resolved at all (command proceeds exactly as before this tranche), or a
/// peer resolved but `--force` bypassed the guard (command proceeds, and
/// per spec §3 must keep reporting `peer`/`peer_status` on its response so
/// the caller is reminded it is hand-driving an agent pane).
#[derive(Debug)]
pub enum GuardOutcome {
    NoPeer,
    Forced(Session),
}

/// The soft guard (spec §4): refuse `pane` for a driving/scraping command
/// when it has a resolved Claude peer, unless `force` is set.
///
/// - `Ok(GuardOutcome::NoPeer)` — no peer resolved; command proceeds
///   unguarded, exactly as before this tranche.
/// - `Ok(GuardOutcome::Forced(session))` — peer resolved but `force`
///   bypassed the guard; caller reports `peer`/`peer_status` from `session`.
/// - `Err(Box::new((TcbError::AgentPaneGuarded, session)))` — peer
///   resolved, not forced: refuse. The `Session` rides alongside the error
///   (rather than inside the `TcbError` variant itself, which carries only
///   display strings — see `error.rs`) so the caller can hand it to
///   `output::print_agent_guard_error` for the structured `peer`/
///   `peer_status` fields, without a second call to `resolve_peer`. Boxed
///   because the bare tuple trips clippy's `result_large_err` (a `Session`
///   is several owned `String`s) — this is the error path only, so the
///   extra indirection is free in practice.
///
/// `display_name` is what the error names as "pane '{name}'" — the target
/// string the caller typed, not necessarily the same as `session.name`.
pub fn guard_agent_pane(
    display_name: &str,
    pane: &PaneId,
    force: bool,
) -> std::result::Result<GuardOutcome, Box<(crate::error::TcbError, Session)>> {
    let Some(session) = resolve_peer(pane) else {
        return Ok(GuardOutcome::NoPeer);
    };
    if force {
        return Ok(GuardOutcome::Forced(session));
    }
    let status_display = session
        .status
        .clone()
        .unwrap_or_else(|| "unknown".to_string());
    let err = crate::error::TcbError::AgentPaneGuarded(
        display_name.to_string(),
        session.name.clone(),
        status_display,
    );
    Err(Box::new((err, session)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Serializes the handful of tests that mutate real process env vars
    /// (`CLAUDE_CONFIG_DIR`, `TMUX_PANE`), since `std::env::set_var` affects
    /// the whole process and cargo runs tests on multiple threads.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn unique_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "tb-session-test-{tag}-{:x}-{:x}-{:x}",
            std::process::id(),
            nanos,
            seq
        ))
    }

    fn write_entry(sessions_dir: &Path, filename: &str, contents: &str) {
        std::fs::create_dir_all(sessions_dir).unwrap();
        std::fs::write(sessions_dir.join(filename), contents).unwrap();
    }

    fn pane(s: &str) -> PaneId {
        PaneId::parse(s).unwrap()
    }

    /// Binds a real Unix domain socket at a short, uniquely named path and
    /// returns the path. For tests that exercise `resolve_in_dir` itself
    /// (the production `is_bound_socket` filesystem check), as opposed to
    /// `resolve_in_dir_with_socket_check` tests below which inject a fake
    /// predicate instead. Binding and immediately dropping the listener is
    /// enough — POSIX doesn't unlink a Unix socket's path on `close()`, so
    /// the special file stays on disk exactly as `is_bound_socket` expects.
    /// Deliberately NOT placed under a fixture dir from `unique_dir`: a
    /// `sockaddr_un` path is capped at ~104-108 bytes depending on
    /// platform, and `unique_dir`'s tag+timestamp names nested under a
    /// second directory can get close to that.
    fn bind_test_socket() -> String {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("tb-t-{}-{seq:x}.sock", std::process::id()));
        std::os::unix::net::UnixListener::bind(&path).unwrap();
        path.to_string_lossy().into_owned()
    }

    // --- resolve_in_dir: the core matching logic, no env vars involved ---

    #[test]
    fn resolves_well_formed_entry_by_pane_id() {
        let dir = unique_dir("wellformed");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "12345.json",
            &format!(
                r#"{{"name":"pa-91","sessionId":"sid-1","kind":"interactive","cwd":"/home/u/work","status":"idle","tmux":"main:@23.%175","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%175"), &dir).expect("should resolve");
        assert_eq!(session.name, "pa-91");
        assert_eq!(session.session_id, "sid-1");
        assert_eq!(session.kind, "interactive");
        assert_eq!(session.cwd, "/home/u/work");
        assert_eq!(session.status.as_deref(), Some("idle"));
    }

    #[test]
    fn short_pane_does_not_false_match_longer_pane() {
        let dir = unique_dir("prefix");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "99826.json",
            &format!(
                r#"{{"name":"pa-91","sessionId":"sid-1","tmux":"main:@23.%175","messagingSocketPath":"{sock}"}}"#
            ),
        );
        // %17 must not match an entry recorded against %175.
        assert!(resolve_in_dir(&pane("%17"), &dir).is_none());
        // The real pane it was written for still resolves.
        assert!(resolve_in_dir(&pane("%175"), &dir).is_some());
    }

    #[test]
    fn returns_none_for_pane_with_no_entry() {
        let dir = unique_dir("noentry");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "1.json",
            &format!(
                r#"{{"name":"other","sessionId":"sid","tmux":"main:@1.%1","messagingSocketPath":"{sock}"}}"#
            ),
        );
        assert!(resolve_in_dir(&pane("%999"), &dir).is_none());
    }

    #[test]
    fn entry_missing_name_yields_none() {
        let dir = unique_dir("noname");
        let sock = bind_test_socket();
        // Carries a valid, bound socket so this test isolates "missing
        // name" as the reason for `None`, rather than conflating it with
        // the socket check added by the reachability fix.
        write_entry(
            &dir,
            "2.json",
            &format!(
                r#"{{"sessionId":"sid","tmux":"main:@1.%42","messagingSocketPath":"{sock}"}}"#
            ),
        );
        assert!(resolve_in_dir(&pane("%42"), &dir).is_none());
    }

    #[test]
    fn malformed_json_does_not_block_sibling_entry() {
        let dir = unique_dir("malformed");
        let sock = bind_test_socket();
        write_entry(&dir, "bad.json", "{ this is not json");
        write_entry(
            &dir,
            "good.json",
            &format!(
                r#"{{"name":"sibling","sessionId":"sid","tmux":"main:@1.%7","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%7"), &dir).expect("sibling should still resolve");
        assert_eq!(session.name, "sibling");
    }

    // --- waitingFor / statusUpdatedAt (tranche E) ---

    #[test]
    fn waiting_for_and_status_updated_at_resolve_when_present() {
        let dir = unique_dir("heartbeat-present");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "1.json",
            &format!(
                r#"{{"name":"example-proj-9a","sessionId":"sid","status":"waiting","waitingFor":"permission prompt","statusUpdatedAt":1234567890000,"tmux":"main:@1.%300","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%300"), &dir).unwrap();
        assert_eq!(session.waiting_for.as_deref(), Some("permission prompt"));
        assert_eq!(session.status_updated_at, Some(1234567890000));
    }

    #[test]
    fn waiting_for_and_status_updated_at_absent_resolve_to_none() {
        let dir = unique_dir("heartbeat-absent");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "1.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","tmux":"main:@1.%301","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%301"), &dir).unwrap();
        assert_eq!(session.waiting_for, None);
        assert_eq!(session.status_updated_at, None);
    }

    #[test]
    fn waiting_for_and_status_updated_at_null_resolve_to_none() {
        let dir = unique_dir("heartbeat-null");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "1.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","waitingFor":null,"statusUpdatedAt":null,"tmux":"main:@1.%302","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%302"), &dir).unwrap();
        assert_eq!(session.waiting_for, None);
        assert_eq!(session.status_updated_at, None);
    }

    #[test]
    fn unrecognised_waiting_for_still_resolves_verbatim() {
        let dir = unique_dir("heartbeat-unknown");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "1.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","waitingFor":"some-new-blocker","tmux":"main:@1.%303","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%303"), &dir).unwrap();
        assert_eq!(session.waiting_for.as_deref(), Some("some-new-blocker"));
    }

    // --- resolve_transcript_in (tranche E) ---

    #[test]
    fn resolve_transcript_finds_fixture_nested_under_a_project_dir() {
        let dir = unique_dir("transcript-found");
        let project_dir = dir.join("-home-alice-ws-example-proj");
        std::fs::create_dir_all(&project_dir).unwrap();
        let transcript_path = project_dir.join("11111111-2222-3333-4444-555555555555.jsonl");
        std::fs::write(&transcript_path, "{}\n").unwrap();

        let found = resolve_transcript_in("11111111-2222-3333-4444-555555555555", &dir).unwrap();
        assert_eq!(found, transcript_path);
    }

    #[test]
    fn resolve_transcript_returns_none_when_absent() {
        let dir = unique_dir("transcript-absent");
        let project_dir = dir.join("-home-alice-ws-example-proj");
        std::fs::create_dir_all(&project_dir).unwrap();
        std::fs::write(project_dir.join("other-session.jsonl"), "{}\n").unwrap();

        assert!(resolve_transcript_in("11111111-2222-3333-4444-555555555555", &dir).is_none());
    }

    #[test]
    fn resolve_transcript_returns_none_for_missing_projects_dir() {
        let dir = unique_dir("transcript-missing-dir"); // never created
        assert!(resolve_transcript_in("any-session-id", &dir).is_none());
    }

    #[test]
    fn unrecognised_status_still_resolves_verbatim() {
        let dir = unique_dir("unkstatus");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "3.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","status":"something-new","tmux":"main:@1.%9","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%9"), &dir).unwrap();
        assert_eq!(session.status.as_deref(), Some("something-new"));
    }

    #[test]
    fn null_status_resolves_with_none() {
        let dir = unique_dir("nullstatus");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "4.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","status":null,"tmux":"main:@1.%10","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%10"), &dir).unwrap();
        assert_eq!(session.status, None);
    }

    #[test]
    fn absent_status_resolves_with_none() {
        let dir = unique_dir("absentstatus");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "5.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","tmux":"main:@1.%11","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%11"), &dir).unwrap();
        assert_eq!(session.status, None);
    }

    #[test]
    fn missing_sessions_dir_yields_none_without_error() {
        let dir = unique_dir("missingdir"); // never created
        assert!(resolve_in_dir(&pane("%1"), &dir).is_none());
    }

    /// Distinct from `missing_sessions_dir_yields_none_without_error`: this
    /// directory exists (as it would right after Claude Code creates
    /// `~/.claude/` for other purposes but has never written a session
    /// entry) and contains zero files, rather than not existing at all.
    /// `read_dir` succeeds and the iteration loop simply never runs.
    #[test]
    fn empty_existing_sessions_dir_yields_none_without_error() {
        let dir = unique_dir("emptydir");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(resolve_in_dir(&pane("%1"), &dir).is_none());
    }

    /// A registry directory where *every* file is unusable in some way
    /// (invalid JSON, valid JSON missing `name`, valid JSON missing `tmux`
    /// entirely, and a non-`.json` file that isn't even scanned) yields no
    /// peer for any pane queried against it, and — the point of the test —
    /// does not panic or error while getting there. No file here targets
    /// `%1` at all, well-formed or not, so a `Some` result would mean a
    /// garbage entry falsely resolved.
    /// `malformed_json_does_not_block_sibling_entry` already covers "one
    /// bad file doesn't block a good sibling"; this covers "no good sibling
    /// exists at all".
    #[test]
    fn directory_of_only_garbage_yields_no_peers_and_no_errors() {
        let dir = unique_dir("allgarbage");
        write_entry(&dir, "bad.json", "{ not json at all");
        write_entry(&dir, "notmux.json", r#"{"name":"n","sessionId":"sid"}"#);
        write_entry(
            &dir,
            "noname.json",
            r#"{"sessionId":"sid","tmux":"main:@1.%1"}"#,
        );
        write_entry(&dir, "readme.txt", "not even json, and wrong extension");
        assert!(resolve_in_dir(&pane("%1"), &dir).is_none());
    }

    #[test]
    fn bg_kind_resolves_like_interactive() {
        let dir = unique_dir("bgkind");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "6.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","kind":"bg","tmux":"main:@1.%12","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let session = resolve_in_dir(&pane("%12"), &dir).unwrap();
        assert_eq!(session.kind, "bg");
    }

    // --- reachability: a registry entry alone is not enough (this fix) ---
    //
    // Reproduces the five live cases from the design spec's "Verified and
    // unverified facts": an entry with a socket that exists resolves; an
    // entry with no `messagingSocketPath` at all (`demo-sh-8f`) does not; a
    // pid with no registry entry at all (the two bare pids) already can't
    // reach this code (no `tmux`-matching entry exists), covered by
    // `returns_none_for_pane_with_no_entry` above.
    //
    // These use `resolve_in_dir_with_socket_check` with an injected
    // predicate rather than `bind_test_socket`, so "exists" / "doesn't
    // exist" is asserted without depending on real socket I/O at all.

    #[test]
    fn socket_present_and_existing_resolves() {
        let dir = unique_dir("sock-present");
        write_entry(
            &dir,
            "1.json",
            r#"{"name":"example-proj-9a","sessionId":"sid","status":"waiting","tmux":"main:@1.%188","messagingSocketPath":"/run/claude/9a.sock"}"#,
        );
        let session = resolve_in_dir_with_socket_check(&pane("%188"), &dir, |_path| true).unwrap();
        assert_eq!(session.name, "example-proj-9a");
    }

    #[test]
    fn messaging_socket_path_absent_yields_none() {
        // Mirrors `demo-sh-8f`: a registry entry with no `messagingSocketPath`
        // field at all.
        let dir = unique_dir("sock-absent-field");
        write_entry(
            &dir,
            "1.json",
            r#"{"name":"demo-sh-8f","sessionId":"sid","tmux":"main:@1.%200"}"#,
        );
        // The predicate would say "yes" to anything asked — proves the
        // `None` comes from the missing field, not a `false` from the check.
        assert!(resolve_in_dir_with_socket_check(&pane("%200"), &dir, |_path| true).is_none());
    }

    #[test]
    fn messaging_socket_path_present_but_missing_on_disk_yields_none() {
        let dir = unique_dir("sock-missing-on-disk");
        write_entry(
            &dir,
            "1.json",
            r#"{"name":"stale","sessionId":"sid","tmux":"main:@1.%201","messagingSocketPath":"/run/claude/gone.sock"}"#,
        );
        assert!(resolve_in_dir_with_socket_check(&pane("%201"), &dir, |_path| false).is_none());
    }

    #[test]
    fn only_socket_bound_entry_resolves_among_mixed_entries() {
        let dir = unique_dir("sock-mixed");
        write_entry(
            &dir,
            "bound.json",
            r#"{"name":"pa-91","sessionId":"sid-1","tmux":"main:@1.%210","messagingSocketPath":"/run/claude/bound.sock"}"#,
        );
        write_entry(
            &dir,
            "nofield.json",
            r#"{"name":"demo-sh-8f","sessionId":"sid-2","tmux":"main:@1.%211"}"#,
        );
        write_entry(
            &dir,
            "stale.json",
            r#"{"name":"stale","sessionId":"sid-3","tmux":"main:@1.%212","messagingSocketPath":"/run/claude/stale.sock"}"#,
        );
        // Only `/run/claude/bound.sock` "exists"; the other two entries'
        // sockets (or absent field) must not resolve.
        let socket_exists = |path: &Path| path == Path::new("/run/claude/bound.sock");

        assert_eq!(
            resolve_in_dir_with_socket_check(&pane("%210"), &dir, socket_exists).map(|s| s.name),
            Some("pa-91".to_string())
        );
        assert!(resolve_in_dir_with_socket_check(&pane("%211"), &dir, socket_exists).is_none());
        assert!(resolve_in_dir_with_socket_check(&pane("%212"), &dir, socket_exists).is_none());
    }

    // --- is_bound_socket: the real filesystem check, exercised directly ---

    #[test]
    fn is_bound_socket_true_for_a_real_bound_socket() {
        let sock = bind_test_socket();
        assert!(is_bound_socket(Path::new(&sock)));
    }

    #[test]
    fn is_bound_socket_false_for_nonexistent_path() {
        let dir = unique_dir("no-such-socket");
        assert!(!is_bound_socket(&dir.join("nope.sock")));
    }

    #[test]
    fn is_bound_socket_false_for_a_regular_file() {
        let dir = unique_dir("regular-file-not-socket");
        write_entry(&dir, "plain.txt", "not a socket");
        assert!(!is_bound_socket(&dir.join("plain.txt")));
    }

    // --- config_dir: env fallback logic, injectable so no real env mutation is needed ---

    #[test]
    fn config_dir_honours_env_var_over_home() {
        let got = config_dir_from(|key| match key {
            "CLAUDE_CONFIG_DIR" => Some("/fixture/config".to_string()),
            "HOME" => Some("/home/someone".to_string()),
            _ => None,
        });
        assert_eq!(got, PathBuf::from("/fixture/config"));
    }

    #[test]
    fn config_dir_falls_back_to_home_dot_claude() {
        let got = config_dir_from(|key| match key {
            "HOME" => Some("/home/someone".to_string()),
            _ => None,
        });
        assert_eq!(got, PathBuf::from("/home/someone/.claude"));
    }

    #[test]
    fn config_dir_ignores_empty_env_var() {
        let got = config_dir_from(|key| match key {
            "CLAUDE_CONFIG_DIR" => Some(String::new()),
            "HOME" => Some("/home/someone".to_string()),
            _ => None,
        });
        assert_eq!(got, PathBuf::from("/home/someone/.claude"));
    }

    // --- self-reference: unit-tested directly, no env mutation needed ---

    #[test]
    fn self_pane_matches_tmux_pane_env() {
        assert!(is_self_pane(&pane("%42"), Some("%42")));
    }

    #[test]
    fn self_pane_does_not_match_different_pane() {
        assert!(!is_self_pane(&pane("%42"), Some("%43")));
    }

    #[test]
    fn self_pane_does_not_match_absent_env() {
        assert!(!is_self_pane(&pane("%42"), None));
    }

    // --- resolve_peer: end-to-end through the public API, real env vars ---

    #[test]
    fn resolve_peer_end_to_end_resolves_and_honours_config_dir_env() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir = unique_dir("e2e");
        let sock = bind_test_socket();
        write_entry(
            &dir.join("sessions"),
            "7.json",
            &format!(
                r#"{{"name":"e2e-session","sessionId":"sid","tmux":"main:@1.%55","messagingSocketPath":"{sock}"}}"#
            ),
        );
        let prior_config = std::env::var("CLAUDE_CONFIG_DIR").ok();
        let prior_tmux_pane = std::env::var("TMUX_PANE").ok();
        unsafe {
            std::env::set_var("CLAUDE_CONFIG_DIR", &dir);
            std::env::remove_var("TMUX_PANE");
        }

        let result = resolve_peer(&pane("%55"));

        unsafe {
            match &prior_config {
                Some(v) => std::env::set_var("CLAUDE_CONFIG_DIR", v),
                None => std::env::remove_var("CLAUDE_CONFIG_DIR"),
            }
            match &prior_tmux_pane {
                Some(v) => std::env::set_var("TMUX_PANE", v),
                None => std::env::remove_var("TMUX_PANE"),
            }
        }

        assert_eq!(result.map(|s| s.name), Some("e2e-session".to_string()));
    }

    #[test]
    fn resolve_peer_returns_none_for_self_reference() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let dir = unique_dir("selfref");
        write_entry(
            &dir.join("sessions"),
            "8.json",
            r#"{"name":"me","sessionId":"sid","tmux":"main:@1.%66"}"#,
        );
        let prior_config = std::env::var("CLAUDE_CONFIG_DIR").ok();
        let prior_tmux_pane = std::env::var("TMUX_PANE").ok();
        unsafe {
            std::env::set_var("CLAUDE_CONFIG_DIR", &dir);
            std::env::set_var("TMUX_PANE", "%66");
        }

        // Without the self-reference check this would resolve — the entry is
        // well-formed and matches. It must not, because %66 is "our own" pane.
        let result = resolve_peer(&pane("%66"));

        unsafe {
            match &prior_config {
                Some(v) => std::env::set_var("CLAUDE_CONFIG_DIR", v),
                None => std::env::remove_var("CLAUDE_CONFIG_DIR"),
            }
            match &prior_tmux_pane {
                Some(v) => std::env::set_var("TMUX_PANE", v),
                None => std::env::remove_var("TMUX_PANE"),
            }
        }

        assert!(result.is_none());
    }

    // --- guard_agent_pane: the soft guard (spec §4) ---

    /// Points `$CLAUDE_CONFIG_DIR` at `dir` and clears `$TMUX_PANE` (unless
    /// `tmux_pane` is given) for the duration of `f`, restoring both
    /// afterward. Centralises the save/set/restore dance the `resolve_peer`
    /// e2e tests above repeat by hand, since `guard_agent_pane`'s tests need
    /// it several more times.
    fn with_env<R>(dir: &Path, tmux_pane: Option<&str>, f: impl FnOnce() -> R) -> R {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let prior_config = std::env::var("CLAUDE_CONFIG_DIR").ok();
        let prior_tmux_pane = std::env::var("TMUX_PANE").ok();
        unsafe {
            std::env::set_var("CLAUDE_CONFIG_DIR", dir);
            match tmux_pane {
                Some(v) => std::env::set_var("TMUX_PANE", v),
                None => std::env::remove_var("TMUX_PANE"),
            }
        }

        let result = f();

        unsafe {
            match &prior_config {
                Some(v) => std::env::set_var("CLAUDE_CONFIG_DIR", v),
                None => std::env::remove_var("CLAUDE_CONFIG_DIR"),
            }
            match &prior_tmux_pane {
                Some(v) => std::env::set_var("TMUX_PANE", v),
                None => std::env::remove_var("TMUX_PANE"),
            }
        }
        result
    }

    #[test]
    fn guard_returns_no_peer_when_unresolved() {
        let dir = unique_dir("guard-nopeer");
        with_env(&dir, None, || {
            let outcome = guard_agent_pane("worker", &pane("%1"), false);
            assert!(matches!(outcome, Ok(GuardOutcome::NoPeer)));
        });
    }

    #[test]
    fn guard_refuses_resolved_peer_without_force() {
        let dir = unique_dir("guard-refuse");
        let sock = bind_test_socket();
        write_entry(
            &dir.join("sessions"),
            "1.json",
            &format!(
                r#"{{"name":"skilleval-c0","sessionId":"sid","status":"idle","tmux":"main:@1.%20","messagingSocketPath":"{sock}"}}"#
            ),
        );
        with_env(&dir, None, || {
            let boxed = guard_agent_pane("worker", &pane("%20"), false)
                .expect_err("resolved peer without --force must refuse");
            let (tcb_err, session) = *boxed;
            assert_eq!(session.name, "skilleval-c0");
            let msg = tcb_err.to_string();
            assert!(msg.contains("worker"), "message should name the target: {msg}");
            assert!(
                msg.contains("skilleval-c0"),
                "message should name the peer: {msg}"
            );
            assert!(
                msg.contains("idle"),
                "message should carry peer status: {msg}"
            );
            assert!(
                msg.contains("SendMessage"),
                "message should point at SendMessage: {msg}"
            );
            assert!(
                msg.contains("--force"),
                "message should point at --force: {msg}"
            );
        });
    }

    #[test]
    fn guard_uses_unknown_for_null_status() {
        let dir = unique_dir("guard-nullstatus");
        let sock = bind_test_socket();
        write_entry(
            &dir.join("sessions"),
            "1.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","status":null,"tmux":"main:@1.%21","messagingSocketPath":"{sock}"}}"#
            ),
        );
        with_env(&dir, None, || {
            let (tcb_err, _) = *guard_agent_pane("worker", &pane("%21"), false).unwrap_err();
            assert!(tcb_err.to_string().contains("unknown"));
        });
    }

    #[test]
    fn guard_force_bypasses_and_returns_session() {
        let dir = unique_dir("guard-forced");
        let sock = bind_test_socket();
        write_entry(
            &dir.join("sessions"),
            "1.json",
            &format!(
                r#"{{"name":"skilleval-c0","sessionId":"sid","status":"idle","tmux":"main:@1.%22","messagingSocketPath":"{sock}"}}"#
            ),
        );
        with_env(&dir, None, || {
            let outcome = guard_agent_pane("worker", &pane("%22"), true).unwrap();
            match outcome {
                GuardOutcome::Forced(session) => assert_eq!(session.name, "skilleval-c0"),
                GuardOutcome::NoPeer => panic!("force on a resolved peer must return Forced"),
            }
        });
    }

    // --- self_messaging_health: the self-check (docs/plans/2026-08-19-status-self-check.md) ---

    #[test]
    fn self_check_missing_pid_file_is_unregistered() {
        let dir = unique_dir("self-check-unregistered");
        assert_eq!(
            self_messaging_health_in("12345", &dir, |_| true),
            MessagingHealth::Unregistered
        );
    }

    #[test]
    fn self_check_missing_sessions_dir_is_unregistered() {
        let dir = unique_dir("self-check-nodir"); // never created
        assert_eq!(
            self_messaging_health_in("12345", &dir, |_| true),
            MessagingHealth::Unregistered
        );
    }

    #[test]
    fn self_check_no_messaging_socket_path_field_is_unbound() {
        let dir = unique_dir("self-check-no-field");
        write_entry(&dir, "12345.json", r#"{"name":"n","sessionId":"sid"}"#);
        assert_eq!(
            self_messaging_health_in("12345", &dir, |_| true),
            MessagingHealth::Unbound
        );
    }

    #[test]
    fn self_check_socket_missing_on_disk_is_unbound() {
        let dir = unique_dir("self-check-sock-missing-on-disk");
        write_entry(
            &dir,
            "12345.json",
            r#"{"name":"n","sessionId":"sid","messagingSocketPath":"/run/claude/gone.sock"}"#,
        );
        assert_eq!(
            self_messaging_health_in("12345", &dir, |_| false),
            MessagingHealth::Unbound
        );
    }

    #[test]
    fn self_check_malformed_json_is_unbound_not_unregistered() {
        // The file exists — that already answers "registered"; whatever is
        // wrong with its contents is a reachability problem, not a
        // registration one.
        let dir = unique_dir("self-check-malformed");
        write_entry(&dir, "12345.json", "{ not json at all");
        assert_eq!(
            self_messaging_health_in("12345", &dir, |_| true),
            MessagingHealth::Unbound
        );
    }

    #[test]
    fn self_check_bound_socket_is_ok() {
        let dir = unique_dir("self-check-ok");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "12345.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","messagingSocketPath":"{sock}"}}"#
            ),
        );
        assert_eq!(
            self_messaging_health_in("12345", &dir, is_bound_socket),
            MessagingHealth::Ok
        );
    }

    #[test]
    fn self_check_only_matches_its_own_pid_file() {
        // A sibling entry for a different pid must not satisfy the lookup
        // for `12345` — this is a filename lookup, not a directory scan.
        let dir = unique_dir("self-check-other-pid");
        let sock = bind_test_socket();
        write_entry(
            &dir,
            "99999.json",
            &format!(
                r#"{{"name":"n","sessionId":"sid","messagingSocketPath":"{sock}"}}"#
            ),
        );
        assert_eq!(
            self_messaging_health_in("12345", &dir, is_bound_socket),
            MessagingHealth::Unregistered
        );
    }

    #[test]
    fn messaging_health_warning_present_only_for_unhealthy_states() {
        assert!(MessagingHealth::Ok.warning().is_none());
        assert!(MessagingHealth::Unregistered.warning().is_some());
        assert!(MessagingHealth::Unbound.warning().is_some());
    }

    #[test]
    fn messaging_health_as_str() {
        assert_eq!(MessagingHealth::Ok.as_str(), "ok");
        assert_eq!(MessagingHealth::Unregistered.as_str(), "unregistered");
        assert_eq!(MessagingHealth::Unbound.as_str(), "unbound");
    }

    // --- self_pid: env fallback, injectable so no real env mutation is needed ---

    #[test]
    fn self_pid_reads_claude_pid() {
        let got = self_pid_from(|key| match key {
            "CLAUDE_PID" => Some("4242".to_string()),
            _ => None,
        });
        assert_eq!(got, Some("4242".to_string()));
    }

    #[test]
    fn self_pid_absent_when_unset() {
        let got = self_pid_from(|_| None);
        assert_eq!(got, None);
    }

    #[test]
    fn self_pid_absent_when_empty() {
        let got = self_pid_from(|key| match key {
            "CLAUDE_PID" => Some(String::new()),
            _ => None,
        });
        assert_eq!(got, None);
    }

    #[test]
    fn guard_self_reference_is_not_guarded_even_without_force() {
        let dir = unique_dir("guard-selfref");
        write_entry(
            &dir.join("sessions"),
            "1.json",
            r#"{"name":"me","sessionId":"sid","tmux":"main:@1.%23"}"#,
        );
        with_env(&dir, Some("%23"), || {
            let outcome = guard_agent_pane("worker", &pane("%23"), false).unwrap();
            assert!(matches!(outcome, GuardOutcome::NoPeer));
        });
    }
}
