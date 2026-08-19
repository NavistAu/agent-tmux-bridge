use crate::error::Result;
use crate::pane_id::PaneId;
use crate::session::{self, Session};
use crate::tmux;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaneKind {
    Agent,
    Shell,
    Ssh,
    Repl,
    Tui,
    Unknown,
}

impl PaneKind {
    /// Lowercase string form, matching this type's
    /// `serde(rename_all = "lowercase")` JSON representation. `Table` cells
    /// (`output.rs`) are plain `String`s, so rendering `PaneKind` into one
    /// goes through this rather than round-tripping via `serde_json`.
    pub fn as_str(&self) -> &'static str {
        match self {
            PaneKind::Agent => "agent",
            PaneKind::Shell => "shell",
            PaneKind::Ssh => "ssh",
            PaneKind::Repl => "repl",
            PaneKind::Tui => "tui",
            PaneKind::Unknown => "unknown",
        }
    }
}

const SHELLS: &[&str] = &["zsh", "bash", "sh", "dash", "fish", "ksh"];
const SSH_CMDS: &[&str] = &["ssh", "mosh", "mosh-client", "sshd", "autossh"];
const REPLS: &[&str] = &[
    "python", "python3", "node", "irb", "ipython", "psql", "ghci", "ruby", "lua",
];

/// Normalize `pane_current_command` for matching: strip a leading `-`
/// (login shells like `-zsh`) and any trailing version suffix
/// (`python3.12` -> `python3`).
pub fn normalize_cmd(cmd: &str) -> String {
    let c = cmd.trim().trim_start_matches('-');
    // Only treat a `.` as a version separator when a digit follows it
    // (`python3.12` -> `python3`), so commands like `my.tool` are left intact.
    match c.split_once('.') {
        Some((stem, suffix)) if suffix.starts_with(|ch: char| ch.is_ascii_digit()) => {
            stem.to_string()
        }
        _ => c.to_string(),
    }
}

/// True if `cmd` (raw `#{pane_current_command}`) names an ssh-like client.
/// Unlike `classify`, this ignores `alternate_on`/`pane_in_mode` — callers
/// that need to know "is the foreground process an ssh client" (e.g. to
/// decide whether a pane's title should be parsed as `user@host`) want that
/// independent of tui-overrides-ssh classification precedence.
pub fn is_ssh_cmd(cmd: &str) -> bool {
    SSH_CMDS.contains(&normalize_cmd(cmd).as_str())
}

/// Classify a pane from its foreground command and screen flags.
/// Precedence: tui > ssh > shell > repl > unknown.
///
/// Does **not** classify `Agent` — that requires resolving the pane against
/// the Claude session registry, which is I/O (`session::resolve_peer`) and
/// therefore deliberately kept out of this function. Callers that need the
/// full `agent > tui > ssh > shell > repl > unknown` precedence apply
/// `agent_kind_from` on top of this result (see `detect_full` below).
pub fn classify(cmd: &str, alternate_on: bool, pane_in_mode: bool) -> PaneKind {
    if alternate_on || pane_in_mode {
        return PaneKind::Tui;
    }
    let n = normalize_cmd(cmd);
    if SSH_CMDS.contains(&n.as_str()) {
        return PaneKind::Ssh;
    }
    if SHELLS.contains(&n.as_str()) {
        return PaneKind::Shell;
    }
    if REPLS.contains(&n.as_str()) {
        return PaneKind::Repl;
    }
    PaneKind::Unknown
}

/// Upgrade `kind` to `Agent` when `resolved` is `Some` — i.e. when the pane
/// has a live Claude session in the registry. Never a downgrade: a pane
/// that resolves to nothing keeps whatever `classify` already gave it. Pure
/// decision logic, split from the I/O (`session::resolve_peer`) that
/// produces `resolved`, so it is unit-testable with a hand-built `Session`
/// fixture rather than real env vars or fixture files. A Claude pane may or
/// may not set `alternate_on` (so may or may not classify `Tui` first) —
/// this upgrade runs regardless of what `kind` already is, which is what
/// makes `agent` outrank every other kind, not just `tui`, in the full
/// `agent > tui > ssh > shell > repl > unknown` precedence.
pub fn agent_kind_from(kind: PaneKind, resolved: Option<&Session>) -> PaneKind {
    if resolved.is_some() {
        PaneKind::Agent
    } else {
        kind
    }
}

/// Parse the `cmd|alt|mode` line produced by `detect_full`'s tmux query.
fn parse_detect_fields(raw: &str) -> (String, bool, bool) {
    let parts: Vec<&str> = raw.trim().split('|').collect();
    let cmd = parts.first().copied().unwrap_or("").to_string();
    let alt = parts.get(1).copied().unwrap_or("0") == "1";
    let mode = parts.get(2).copied().unwrap_or("0") == "1";
    (cmd, alt, mode)
}

/// Read the pane's foreground command + screen flags and classify.
/// Returns `(kind, normalized_command)` — the command is needed by callers
/// to pick shell syntax (fish vs POSIX).
///
/// Applies the `Agent` upgrade (`agent_kind_from`) on top of `classify`'s
/// result: `session::resolve_peer`'s directory scan is cached for the
/// process (see `session.rs`), so this costs at most one extra registry
/// read across a whole `tb` invocation, not one per call.
pub fn detect_full(pane: &PaneId) -> Result<(PaneKind, String)> {
    let raw = tmux::tmux_cmd(&[
        "display-message",
        "-t",
        pane.as_str(),
        "-p",
        "#{pane_current_command}|#{alternate_on}|#{pane_in_mode}",
    ])?;
    let (cmd, alt, mode) = parse_detect_fields(&raw);
    let kind = classify(&cmd, alt, mode);
    let kind = agent_kind_from(kind, session::resolve_peer(pane).as_ref());
    Ok((kind, normalize_cmd(&cmd)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tui_beats_ssh() {
        assert_eq!(classify("ssh", true, false), PaneKind::Tui);
        assert_eq!(classify("bash", false, true), PaneKind::Tui);
    }

    #[test]
    fn ssh_then_shell_then_repl() {
        assert_eq!(classify("ssh", false, false), PaneKind::Ssh);
        assert_eq!(classify("bash", false, false), PaneKind::Shell);
        assert_eq!(classify("python", false, false), PaneKind::Repl);
    }

    #[test]
    fn login_shell_normalizes() {
        assert_eq!(classify("-zsh", false, false), PaneKind::Shell);
    }

    #[test]
    fn versioned_repl_normalizes() {
        assert_eq!(normalize_cmd("python3.12"), "python3");
        assert_eq!(classify("python3.12", false, false), PaneKind::Repl);
    }

    #[test]
    fn non_numeric_dot_is_not_stripped() {
        // Only digit-led suffixes are version separators.
        assert_eq!(normalize_cmd("my.tool"), "my.tool");
        assert_eq!(normalize_cmd("a.out"), "a.out");
    }

    #[test]
    fn unknown_for_wrappers() {
        assert_eq!(classify("sudo", false, false), PaneKind::Unknown);
        assert_eq!(classify("script", false, false), PaneKind::Unknown);
    }

    #[test]
    fn as_str_matches_serde_rename() {
        for k in [
            PaneKind::Agent,
            PaneKind::Shell,
            PaneKind::Ssh,
            PaneKind::Repl,
            PaneKind::Tui,
            PaneKind::Unknown,
        ] {
            let json = serde_json::to_value(k).unwrap();
            assert_eq!(json, serde_json::Value::String(k.as_str().to_string()));
        }
    }

    #[test]
    fn parse_fields_handles_missing() {
        assert_eq!(
            parse_detect_fields("bash|1|0"),
            ("bash".into(), true, false)
        );
        assert_eq!(parse_detect_fields("bash"), ("bash".into(), false, false));
    }

    // --- agent_kind_from: pure decision logic, no I/O involved ---

    fn sample_session() -> Session {
        Session {
            name: "peer-1".to_string(),
            status: Some("idle".to_string()),
            session_id: "sid-1".to_string(),
            kind: "interactive".to_string(),
            cwd: "/home/u".to_string(),
            waiting_for: None,
            status_updated_at: None,
        }
    }

    #[test]
    fn agent_requires_resolved_session() {
        let session = sample_session();
        assert_eq!(
            agent_kind_from(PaneKind::Tui, Some(&session)),
            PaneKind::Agent
        );
    }

    #[test]
    fn unresolved_keeps_prior_kind() {
        assert_eq!(agent_kind_from(PaneKind::Tui, None), PaneKind::Tui);
        assert_eq!(agent_kind_from(PaneKind::Shell, None), PaneKind::Shell);
        assert_eq!(agent_kind_from(PaneKind::Unknown, None), PaneKind::Unknown);
    }

    #[test]
    fn agent_upgrade_outranks_every_kind_not_just_tui() {
        // A Claude pane may not set alternate_on, so a resolved session must
        // upgrade to Agent regardless of what classify already produced —
        // this is what makes the full precedence `agent > tui > ssh > shell
        // > repl > unknown`, not just `agent > tui`.
        let session = sample_session();
        for kind in [
            PaneKind::Ssh,
            PaneKind::Shell,
            PaneKind::Repl,
            PaneKind::Unknown,
        ] {
            assert_eq!(agent_kind_from(kind, Some(&session)), PaneKind::Agent);
        }
    }

    #[test]
    fn classify_stays_pure_and_unaffected_by_agent_upgrade() {
        // classify() itself takes no Session/PaneId and cannot see the
        // registry — re-run its existing precedence tests as a guard
        // against the agent step leaking into it.
        assert_eq!(classify("ssh", true, false), PaneKind::Tui);
        assert_eq!(classify("bash", false, false), PaneKind::Shell);
        assert_eq!(classify("python", false, false), PaneKind::Repl);
        assert_eq!(classify("sudo", false, false), PaneKind::Unknown);
    }
}
