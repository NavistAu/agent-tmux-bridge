//! Per-caller screen views (tranche B, task 1).
//!
//! A view is the last screen tb emitted to a particular caller for a
//! particular pane, keyed by pane + caller-supplied name. `delta::compute`
//! uses the stored screen as the baseline for the next call.

use crate::error::{Result, TcbError};
use crate::pane_id::PaneId;
use crate::tmux;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// Views older than this are swept, matching `report::REPORT_TTL_SECS`.
const VIEW_TTL_SECS: u64 = 3600;

/// Directory for view file storage. Uses the system temp dir (honoring
/// `$TMPDIR`), exactly as `handle::handles_dir` and `report::reports_dir`.
fn views_dir() -> PathBuf {
    std::env::temp_dir().join("tb-views")
}

fn name_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_-]{1,64}$").expect("valid regex"))
}

/// A view is the last screen tb emitted to a particular caller for a
/// particular pane.
///
/// `pane_id` is the stable `%N` id — never a coordinate, per the pane
/// identity invariant in CLAUDE.md. `server_pid` tags the tmux server that
/// produced `screen`, so a restarted server (whose `%N` ids have been
/// reassigned) can be detected the same way `Handle` detects it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct View {
    pub server_pid: u32,
    pub pane_id: PaneId,
    pub view: String,
    /// Epoch seconds.
    pub captured_at: f64,
    /// Monotonic per view; the caller bumps this on each save.
    pub revision: u64,
    /// ANSI-stripped screen text as of `captured_at`.
    pub screen: String,
    /// Text `tb send` transmitted immediately before `screen` was captured,
    /// still sitting unconfirmed in the pane (tranche F). `tb submit` reads
    /// this to check whether that text is still at the position it occupied
    /// in `screen` without the caller repeating it. Cleared (`None`) once
    /// `submit` has judged it one way or the other, and always `None` for a
    /// baseline written by `read`/`watch`, which never have pending text.
    /// `#[serde(default)]` so a view file written before this field existed
    /// deserializes as `None` rather than failing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_text: Option<String>,
    /// The `$TMUX_PANE` of whoever captured this view — the same anchor
    /// `crate::scope` decides reach from.
    ///
    /// Recorded so the look-before-touch gate (`crate::freshness`) can tell
    /// *your* observation from someone else's. View files are keyed by server
    /// and pane only, so without this, agent A reading a pane would satisfy
    /// agent B's obligation to look at it — and B would fire into a pane it
    /// had never seen, which is the whole failure being prevented.
    ///
    /// `#[serde(default)]` so a view written before this field existed loads
    /// as `None`. `None` never satisfies the gate, so old views degrade to
    /// "look again" rather than to a false pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}

/// Validate a caller-supplied view name before any filesystem access.
///
/// Names become path components (`<server_pid>-<pane_id>-<name>.json`). A
/// name is accepted only if it matches `^[A-Za-z0-9_-]{1,64}$` — anything
/// else (`../../etc/foo`, `a/b`, empty, or too long) is rejected here, before
/// any file is opened or created, because an unvalidated name could escape
/// `tb-views/`.
pub fn validate_name(name: &str) -> Result<()> {
    if name_pattern().is_match(name) {
        Ok(())
    } else {
        Err(TcbError::CaptureError(format!(
            "invalid view name '{name}': must match ^[A-Za-z0-9_-]{{1,64}}$"
        )))
    }
}

/// Mint a fresh view name drawn from the same alphabet `validate_name`
/// accepts, for callers that omit `--as`.
pub fn mint_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:x}-{:x}", nanos, std::process::id())
}

/// Suffix shared by every view file for a given pane + name, independent of
/// which server epoch wrote it. Used to find a view without already knowing
/// the server_pid that was current when it was saved.
fn view_suffix(pane: &PaneId, view: &str) -> String {
    format!("-{}-{view}.json", pane.as_str())
}

fn view_filename(server_pid: u32, pane: &PaneId, view: &str) -> String {
    format!("{server_pid}{}", view_suffix(pane, view))
}

/// Load the view named `view` for `pane`, if one exists and is current.
///
/// A record whose `server_pid` does not match the running tmux server is
/// stale — its `%N` may since have been reassigned to a different pane by a
/// server restart — and is deleted rather than returned, mirroring
/// `Handle::load`. A missing or stale view is not an error: it degrades to
/// `None`, and the caller falls back to a fresh capture.
pub fn load(pane: &PaneId, view: &str) -> Option<View> {
    let dir = views_dir();
    let suffix = view_suffix(pane, view);
    let current = tmux::server_pid()
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());

    let entries = std::fs::read_dir(&dir).ok()?;
    let mut found = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n,
            None => continue,
        };
        if !name.ends_with(&suffix) {
            continue;
        }
        let json = match std::fs::read_to_string(&path) {
            Ok(j) => j,
            Err(_) => continue,
        };
        let v: View = match serde_json::from_str(&json) {
            Ok(v) => v,
            Err(_) => {
                let _ = std::fs::remove_file(&path);
                continue;
            }
        };
        if current == Some(v.server_pid) {
            found = Some(v);
        } else {
            // Stale (written by a since-restarted server) or unverifiable
            // (no live tmux to confirm against) — do not hand back state
            // that may alias a different pane.
            let _ = std::fs::remove_file(&path);
        }
    }
    found
}

/// Save `v` to disk as JSON, creating `tb-views/` if needed.
pub fn save(v: &View) -> Result<()> {
    validate_name(&v.view)?;
    let dir = views_dir();
    std::fs::create_dir_all(&dir).map_err(TcbError::Io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok();
    }
    let path = dir.join(view_filename(v.server_pid, &v.pane_id, &v.view));
    let json = serde_json::to_string_pretty(v)
        .map_err(|e| TcbError::CaptureError(format!("serialize view: {e}")))?;
    std::fs::write(&path, json).map_err(TcbError::Io)?;
    Ok(())
}

/// Persist `screen` as the new baseline for `view` on `pane`, bumping
/// `revision` from `prior` (or starting at 1 if `prior` is `None`).
///
/// Used by `read`/`send`/`watch`/`submit` (tranche B, task 6/7; tranche F)
/// after each has already decided what the caller's new baseline should
/// be — the delta computation itself (which may deliberately ignore `prior`
/// when `--full` is given) happens in the caller, not here. `prior` is taken
/// by reference purely so callers that already loaded a `View` for delta
/// purposes don't have to clone or re-load it just to read `.revision`.
///
/// `pending_text` becomes the new `View.pending_text`: `Some(text)` when
/// `send` just transmitted `text` and is handing this baseline to `submit`
/// to check; `None` for every other caller (`read`, `watch`, and `submit`
/// itself once it has judged the outcome one way or the other).
pub fn advance(
    pane: &PaneId,
    view: &str,
    prior: Option<&View>,
    screen: &str,
    pending_text: Option<String>,
) -> Result<()> {
    let server_pid = tmux::server_pid()?
        .trim()
        .parse::<u32>()
        .map_err(|e| TcbError::CaptureError(format!("parse server pid: {e}")))?;
    let revision = prior.map(|v| v.revision + 1).unwrap_or(1);
    let captured_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    save(&View {
        server_pid,
        pane_id: pane.clone(),
        view: view.to_string(),
        captured_at,
        revision,
        screen: screen.to_string(),
        pending_text,
        anchor: crate::scope::anchor(),
    })
}

/// Every live view of `pane`, newest first.
///
/// `load` finds one view by name; the look-before-touch gate needs all of
/// them, because a write does not carry the name of the read that justified
/// it. Stale records (written by a since-restarted tmux server, whose `%N`
/// may now name a different pane) are deleted rather than returned, exactly
/// as `load` does.
pub fn load_all(pane: &PaneId) -> Vec<View> {
    let dir = views_dir();
    // Matches `view_suffix`'s shape exactly, `%` and all: filenames are
    // `<server_pid>-<%N>-<name>.json`. Stripping the `%` here looked
    // harmless and matched nothing at all.
    let pane_infix = format!("-{}-", pane.as_str());
    let current = tmux::server_pid()
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());

    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.contains(&pane_infix) || !name.ends_with(".json") {
            continue;
        }
        let Ok(json) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<View>(&json) else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        // Re-check the pane id from the record rather than trusting the
        // filename match: `-1-` is a substring of `-11-`.
        if &v.pane_id != pane {
            continue;
        }
        if current == Some(v.server_pid) {
            found.push(v);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    found.sort_by(|a, b| {
        b.captured_at
            .partial_cmp(&a.captured_at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    found
}

/// Remove view files older than `VIEW_TTL_SECS`, matching the report
/// sweep interval. Best-effort; ignores individual file errors.
pub fn sweep() -> Result<()> {
    let dir = views_dir();
    if !dir.exists() {
        return Ok(());
    }
    let now = SystemTime::now();
    for entry in std::fs::read_dir(&dir).map_err(TcbError::Io)? {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
            if let Ok(age) = now.duration_since(modified) {
                if age.as_secs() > VIEW_TTL_SECS {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_view(pane: &str, name: &str) -> View {
        View {
            server_pid: 12345,
            pane_id: PaneId::parse(pane).unwrap(),
            view: name.to_string(),
            captured_at: 1_000_000.0,
            revision: 1,
            screen: "line one\nline two".to_string(),
            pending_text: None,
            anchor: None,
        }
    }

    fn backdate(path: &std::path::Path, secs: u64) {
        let when = (SystemTime::now() - std::time::Duration::from_secs(secs))
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(when, 0)).unwrap();
    }

    #[test]
    fn validate_name_accepts_plain_names() {
        assert!(validate_name("myview").is_ok());
        assert!(validate_name("my-view_1").is_ok());
        assert!(validate_name(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn validate_name_rejects_traversal_and_bad_shapes() {
        assert!(validate_name("../escape").is_err());
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("").is_err());
        assert!(validate_name(&"a".repeat(65)).is_err());
    }

    #[test]
    fn validate_name_rejects_before_touching_disk() {
        // Other tests in this module write concurrently to the shared
        // `tb-views/` dir, so a before/after directory snapshot would be
        // racy. Instead assert no file bearing this test's unique marker
        // exists — nothing else in the suite could produce that name.
        let marker = "escape-marker-only-this-test-creates";
        assert!(validate_name(&format!("../{marker}")).is_err());
        let dir = views_dir();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                assert!(
                    !name.to_string_lossy().contains(marker),
                    "rejected name must create no file, found {name:?}"
                );
            }
        }
    }

    #[test]
    fn stale_server_pid_is_rejected_and_deleted() {
        let pane = PaneId::parse("%9001").unwrap();
        let v = View {
            server_pid: 999_999,
            ..test_view("%9001", "stale-test-view")
        };
        save(&v).unwrap();
        let path = views_dir().join(view_filename(999_999, &pane, "stale-test-view"));
        assert!(path.exists());

        // No live tmux server in the test harness (or a mismatched one),
        // so this must be treated as stale and deleted.
        let loaded = load(&pane, "stale-test-view");
        assert!(loaded.is_none());
        assert!(!path.exists(), "stale view file must be deleted on load");
    }

    #[test]
    fn missing_view_returns_none() {
        let pane = PaneId::parse("%9002").unwrap();
        assert!(load(&pane, "never-saved-view").is_none());
    }

    #[test]
    fn sweep_removes_views_older_than_one_hour() {
        let dir = views_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let v = test_view("%9003", "sweep-test-view");
        save(&v).unwrap();
        let path = dir.join(view_filename(v.server_pid, &v.pane_id, &v.view));
        assert!(path.exists());
        backdate(&path, VIEW_TTL_SECS + 60);
        sweep().unwrap();
        assert!(!path.exists(), "view older than one hour must be swept");
    }

    #[test]
    fn sweep_leaves_fresh_views() {
        let v = test_view("%9004", "fresh-test-view");
        save(&v).unwrap();
        let path = views_dir().join(view_filename(v.server_pid, &v.pane_id, &v.view));
        sweep().unwrap();
        assert!(path.exists(), "fresh view must survive a sweep");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn mint_name_passes_validation() {
        let name = mint_name();
        assert!(
            validate_name(&name).is_ok(),
            "minted name '{name}' must validate"
        );
    }

    #[test]
    fn two_views_on_one_pane_are_independent_files() {
        let pane = PaneId::parse("%9005").unwrap();
        let v1 = View {
            revision: 1,
            ..test_view("%9005", "view-a")
        };
        let v2 = View {
            revision: 7,
            ..test_view("%9005", "view-b")
        };
        save(&v1).unwrap();
        save(&v2).unwrap();
        let p1 = views_dir().join(view_filename(v1.server_pid, &pane, "view-a"));
        let p2 = views_dir().join(view_filename(v2.server_pid, &pane, "view-b"));
        assert!(p1.exists());
        assert!(p2.exists());
        let raw1: View = serde_json::from_str(&std::fs::read_to_string(&p1).unwrap()).unwrap();
        let raw2: View = serde_json::from_str(&std::fs::read_to_string(&p2).unwrap()).unwrap();
        assert_eq!(raw1.revision, 1);
        assert_eq!(raw2.revision, 7);
        let _ = std::fs::remove_file(&p1);
        let _ = std::fs::remove_file(&p2);
    }

    #[test]
    fn pending_text_round_trips_through_save_and_load_json() {
        let v = View {
            pending_text: Some("echo hello".to_string()),
            ..test_view("%9006", "pending-text-view")
        };
        save(&v).unwrap();
        let path = views_dir().join(view_filename(v.server_pid, &v.pane_id, &v.view));
        let raw: View = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw.pending_text.as_deref(), Some("echo hello"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_pending_text_field_deserializes_to_none() {
        // A view file written before tranche F has no `pending_text` key at
        // all; `#[serde(default)]` must degrade that to `None` rather than
        // failing to parse.
        let json = r#"{
            "server_pid": 12345,
            "pane_id": "%9007",
            "view": "pre-tranche-f-view",
            "captured_at": 1000000.0,
            "revision": 1,
            "screen": "line one"
        }"#;
        let v: View = serde_json::from_str(json).unwrap();
        assert_eq!(v.pending_text, None);
    }
}
