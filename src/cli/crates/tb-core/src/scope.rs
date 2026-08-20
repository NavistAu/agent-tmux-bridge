//! Which panes tb may reach at all.
//!
//! Before this existed, `pane::list_panes` enumerated every pane on the tmux
//! server, so any pane anywhere was one `tb send` away. An agent fired commands
//! into panes it had never been pointed at, and caused real damage.
//!
//! tb now reaches **only panes in the agent's own window** unless a grant says
//! otherwise. The anchor is `$TMUX_PANE` — the pane tb's own process occupies,
//! which tmux sets in every process it spawns. It is not something the agent
//! picks, and it cannot be argued with by a flag: `--force` bypasses the
//! registration gate and the agent-pane guard, but it does **not** widen scope.
//!
//! With no `$TMUX_PANE` there is no anchor, so no pane is reachable. Failing
//! closed is the point: the alternative reading ("no anchor, so allow
//! everything") is exactly the state that caused the damage. Two callers land
//! there — Claude running outside tmux, and a `tmux run-shell` job (which is
//! how a tmux key binding invokes tb), since tmux gives such a job `$TMUX`
//! but not `$TMUX_PANE`. The second is why `TcbError::ScopeNoAnchor` names
//! the variable instead of concluding "not inside tmux": a binding supplies
//! the anchor itself with `TMUX_PANE=#{pane_id} tb …`.
//!
//! Scope gates reads as well as writes. An agent that cannot enumerate a pane
//! cannot pick one at random.

use crate::error::{Result, TcbError};
use crate::grant::{self, GrantKind};
use crate::pane_id::PaneId;
use serde::{Deserialize, Serialize};
use std::fmt;

/// How wide tb's reach is. Ordered narrow to wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScopeLevel {
    /// Panes sharing the anchor's window. The default.
    Window,
    /// Panes sharing the anchor's session.
    Session,
    /// Every pane on the server. The pre-change behaviour.
    Server,
}

impl fmt::Display for ScopeLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ScopeLevel::Window => "window",
            ScopeLevel::Session => "session",
            ScopeLevel::Server => "server",
        })
    }
}

impl std::str::FromStr for ScopeLevel {
    type Err = TcbError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "window" => Ok(ScopeLevel::Window),
            "session" => Ok(ScopeLevel::Session),
            "server" => Ok(ScopeLevel::Server),
            other => Err(TcbError::GrantBadLimit(format!(
                "unknown scope '{other}' — use window, session or server"
            ))),
        }
    }
}

/// The identity a pane must match to be in scope.
///
/// `Anchored` carries tmux's own stable ids (`@N` window, `$N` session) rather
/// than the `session:window.pane` coordinate, for the same reason `PaneId` is
/// canonical everywhere else in tb: coordinates shift under renumbering,
/// reordering and `move-pane`, and a scope check that drifts is worse than no
/// scope check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// No anchor — no pane is reachable.
    Nothing,
    Anchored {
        level: ScopeLevel,
        window_id: String,
        session_id: String,
    },
    /// Every pane.
    Everything,
}

/// The window and session a pane belongs to. Populated from the same
/// `list-panes` call that `pane::list_panes` already makes, so scope costs no
/// extra tmux invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneLocation {
    pub pane_id: String,
    pub window_id: String,
    pub session_id: String,
}

/// The anchor pane id from `$TMUX_PANE`, or `None` when tb is not running
/// inside tmux.
pub fn anchor() -> Option<String> {
    anchor_from(std::env::var("TMUX_PANE").ok())
}

/// `anchor` with the env lookup injected, so the no-anchor path is testable
/// without mutating the real process environment.
fn anchor_from(tmux_pane: Option<String>) -> Option<String> {
    tmux_pane.filter(|s| !s.trim().is_empty())
}

/// Resolve the effective scope, given the anchor and the full pane inventory.
///
/// Takes `locations` rather than calling tmux itself so that `pane::list_panes`
/// — which has the inventory in hand already — can resolve and filter in one
/// pass, and so the whole decision is unit-testable against fixtures.
pub fn resolve(anchor: Option<&str>, locations: &[PaneLocation]) -> Result<Scope> {
    let level = match grant::scope_grant()? {
        Some(g) => match g.kind {
            GrantKind::Scope { level } => level,
            // A raw-tmux grant stored under the scope option would mean the
            // option was hand-written. Treat it as no scope grant.
            GrantKind::RawTmux => ScopeLevel::Window,
        },
        None => ScopeLevel::Window,
    };
    Ok(resolve_with_level(anchor, locations, level))
}

/// Core of `resolve` with the granted level supplied directly — the half that
/// has no tmux dependency.
///
/// A server-level grant short-circuits to `Everything` **without** needing an
/// anchor: "every pane" is well defined whether or not tb sits in one. Window
/// and session levels are meaningless without an anchor, and an anchor that is
/// not in the inventory (a pane that died between the env var being set and
/// now) is treated as no anchor.
pub fn resolve_with_level(
    anchor: Option<&str>,
    locations: &[PaneLocation],
    level: ScopeLevel,
) -> Scope {
    if level == ScopeLevel::Server {
        return Scope::Everything;
    }
    let Some(anchor) = anchor else {
        return Scope::Nothing;
    };
    let Some(loc) = locations.iter().find(|l| l.pane_id == anchor) else {
        return Scope::Nothing;
    };
    Scope::Anchored {
        level,
        window_id: loc.window_id.clone(),
        session_id: loc.session_id.clone(),
    }
}

impl Scope {
    /// Whether `loc` is inside this scope.
    pub fn contains(&self, loc: &PaneLocation) -> bool {
        match self {
            Scope::Nothing => false,
            Scope::Everything => true,
            Scope::Anchored {
                level,
                window_id,
                session_id,
            } => match level {
                ScopeLevel::Window => &loc.window_id == window_id,
                ScopeLevel::Session => &loc.session_id == session_id,
                ScopeLevel::Server => true,
            },
        }
    }

    /// The level this scope represents, for reporting.
    pub fn level(&self) -> Option<ScopeLevel> {
        match self {
            Scope::Nothing => None,
            Scope::Everything => Some(ScopeLevel::Server),
            Scope::Anchored { level, .. } => Some(*level),
        }
    }

    /// The refusal for a pane outside this scope.
    ///
    /// Names the limit and the grant to ask for — never the target's window or
    /// session. Telling an agent *where* a pane it may not touch actually
    /// lives would enumerate exactly what scope exists to hide. `display_name`
    /// is the string the caller typed, which the caller already knows.
    pub fn refusal(&self, display_name: &str) -> TcbError {
        match self {
            Scope::Nothing => TcbError::ScopeNoAnchor(display_name.to_string()),
            _ => {
                let current = self
                    .level()
                    .map(|l| l.to_string())
                    .unwrap_or_else(|| "window".to_string());
                let next = match self.level() {
                    Some(ScopeLevel::Window) => "session",
                    _ => "server",
                };
                TcbError::ScopeRefused(display_name.to_string(), current, next.to_string())
            }
        }
    }
}

/// Guard an already-resolved `PaneId` that did not come from the filtered
/// inventory — the `resolve_to_pane_id` fallback in `pane::resolve_target` is
/// the only such path. Everything else is bounded by `list_panes` filtering
/// and needs no second check.
pub fn check(
    scope: &Scope,
    pane: &PaneId,
    locations: &[PaneLocation],
    display: &str,
) -> Result<()> {
    match locations.iter().find(|l| l.pane_id == pane.as_str()) {
        Some(loc) if scope.contains(loc) => Ok(()),
        // Not in the inventory at all: it is not in any scope we can vouch
        // for, so refuse rather than assume.
        _ => Err(scope.refusal(display)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc(pane: &str, window: &str, session: &str) -> PaneLocation {
        PaneLocation {
            pane_id: pane.into(),
            window_id: window.into(),
            session_id: session.into(),
        }
    }

    fn inventory() -> Vec<PaneLocation> {
        vec![
            loc("%1", "@1", "$0"), // anchor's own pane
            loc("%2", "@1", "$0"), // same window
            loc("%3", "@2", "$0"), // same session, other window
            loc("%4", "@9", "$1"), // other session entirely
        ]
    }

    // --- the default: window only ---

    #[test]
    fn window_scope_admits_only_the_anchors_window() {
        let scope = resolve_with_level(Some("%1"), &inventory(), ScopeLevel::Window);
        assert!(scope.contains(&loc("%2", "@1", "$0")));
        assert!(!scope.contains(&loc("%3", "@2", "$0")));
        assert!(!scope.contains(&loc("%4", "@9", "$1")));
    }

    #[test]
    fn session_scope_admits_sibling_windows_but_not_other_sessions() {
        let scope = resolve_with_level(Some("%1"), &inventory(), ScopeLevel::Session);
        assert!(scope.contains(&loc("%2", "@1", "$0")));
        assert!(scope.contains(&loc("%3", "@2", "$0")));
        assert!(!scope.contains(&loc("%4", "@9", "$1")));
    }

    #[test]
    fn server_scope_admits_everything() {
        let scope = resolve_with_level(Some("%1"), &inventory(), ScopeLevel::Server);
        assert_eq!(scope, Scope::Everything);
        assert!(scope.contains(&loc("%4", "@9", "$1")));
    }

    // --- failing closed ---

    #[test]
    fn no_anchor_reaches_nothing() {
        let scope = resolve_with_level(None, &inventory(), ScopeLevel::Window);
        assert_eq!(scope, Scope::Nothing);
        for l in inventory() {
            assert!(!scope.contains(&l), "{l:?} must not be reachable");
        }
    }

    #[test]
    fn no_anchor_still_reaches_nothing_at_session_level() {
        // A session grant does not rescue a missing anchor: there is no
        // session to widen *to*.
        let scope = resolve_with_level(None, &inventory(), ScopeLevel::Session);
        assert_eq!(scope, Scope::Nothing);
    }

    #[test]
    fn server_grant_works_without_an_anchor() {
        // "Every pane" is well defined with or without an anchor — this is the
        // one level that does not need one.
        let scope = resolve_with_level(None, &inventory(), ScopeLevel::Server);
        assert_eq!(scope, Scope::Everything);
    }

    #[test]
    fn anchor_absent_from_inventory_reaches_nothing() {
        // $TMUX_PANE names a pane that has since died.
        let scope = resolve_with_level(Some("%404"), &inventory(), ScopeLevel::Window);
        assert_eq!(scope, Scope::Nothing);
    }

    #[test]
    fn empty_and_whitespace_tmux_pane_are_no_anchor() {
        assert_eq!(anchor_from(None), None);
        assert_eq!(anchor_from(Some(String::new())), None);
        assert_eq!(anchor_from(Some("   ".into())), None);
        assert_eq!(anchor_from(Some("%7".into())), Some("%7".to_string()));
    }

    // --- check(): the one path that bypasses list filtering ---

    #[test]
    fn check_admits_in_scope_and_refuses_out_of_scope() {
        let inv = inventory();
        let scope = resolve_with_level(Some("%1"), &inv, ScopeLevel::Window);
        assert!(check(&scope, &PaneId::parse("%2").unwrap(), &inv, "%2").is_ok());
        assert!(check(&scope, &PaneId::parse("%3").unwrap(), &inv, "%3").is_err());
    }

    #[test]
    fn check_refuses_a_pane_missing_from_the_inventory() {
        // Even under a server grant: if we cannot locate it, we cannot vouch
        // for it.
        let inv = inventory();
        let scope = Scope::Everything;
        assert!(check(&scope, &PaneId::parse("%404").unwrap(), &inv, "%404").is_err());
    }

    // --- refusals leak nothing about the target ---

    #[test]
    fn refusal_names_the_limit_and_the_grant_not_the_target_location() {
        let scope = resolve_with_level(Some("%1"), &inventory(), ScopeLevel::Window);
        let msg = scope.refusal("deploy").to_string();
        assert!(
            msg.contains("deploy"),
            "should name what was asked for: {msg}"
        );
        assert!(
            msg.contains("window"),
            "should name the current limit: {msg}"
        );
        assert!(
            msg.contains("tb grant scope session"),
            "should name the grant to ask for: {msg}"
        );
        assert!(
            !msg.contains("@2") && !msg.contains("$1"),
            "must not disclose the target's window or session: {msg}"
        );
    }

    #[test]
    fn session_scope_refusal_escalates_to_server() {
        let scope = resolve_with_level(Some("%1"), &inventory(), ScopeLevel::Session);
        let msg = scope.refusal("deploy").to_string();
        assert!(msg.contains("tb grant scope server"), "{msg}");
    }

    /// The refusal must name `$TMUX_PANE`, not conclude "not inside tmux".
    /// A `tmux run-shell` job — which is how a key binding calls tb — has
    /// `$TMUX` set but never `$TMUX_PANE`, so the old wording sent anyone
    /// debugging a binding looking for a tmux that was right there.
    #[test]
    fn no_anchor_refusal_names_the_missing_env_var() {
        let msg = Scope::Nothing.refusal("deploy").to_string();
        assert!(msg.contains("deploy"), "{msg}");
        assert!(
            msg.contains("TMUX_PANE"),
            "should name the variable that is missing: {msg}"
        );
        assert!(
            !msg.contains("not running inside tmux"),
            "must not claim tb is outside tmux — run-shell jobs are inside it: {msg}"
        );
    }

    // --- level parsing ---

    #[test]
    fn scope_level_parses_case_insensitively_and_rejects_junk() {
        use std::str::FromStr;
        assert_eq!(ScopeLevel::from_str("window").unwrap(), ScopeLevel::Window);
        assert_eq!(
            ScopeLevel::from_str(" Session ").unwrap(),
            ScopeLevel::Session
        );
        assert_eq!(ScopeLevel::from_str("SERVER").unwrap(), ScopeLevel::Server);
        assert!(ScopeLevel::from_str("everything").is_err());
    }

    #[test]
    fn scope_levels_order_narrow_to_wide() {
        assert!(ScopeLevel::Window < ScopeLevel::Session);
        assert!(ScopeLevel::Session < ScopeLevel::Server);
    }
}
