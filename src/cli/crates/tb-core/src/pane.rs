use crate::error::{Result, TcbError};
use crate::output::PaneInfo;
use crate::pane_id::PaneId;
use crate::tmux;

const TCB_NAME_OPTION: &str = "@tb_name";
const TCB_LOCK_OPTION: &str = "@tb_lock";
const TCB_NS_OPTION: &str = "@tb_ns";

/// Raw pane data from tmux list-panes.
#[derive(Debug)]
struct RawPane {
    /// Display coordinate: `session:window.pane`. Unstable across renumbering.
    coordinate: String,
    /// Stable tmux pane id (`%N`). Unique within server lifetime.
    pane_id: String,
    cmd: String,
    cwd: String,
    #[allow(dead_code)]
    width: String,
    #[allow(dead_code)]
    height: String,
    #[allow(dead_code)]
    active: bool,
}

/// Parse tmux list-panes output into RawPane structs.
/// Deduplicates panes from grouped sessions (same underlying %N pane ID).
fn parse_pane_list(output: &str) -> Vec<RawPane> {
    let mut seen = std::collections::HashSet::new();
    output
        .lines()
        .filter(|l| !l.is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() >= 7 {
                let pane_id = parts[6].to_string();
                if !seen.insert(pane_id.clone()) {
                    return None; // duplicate from grouped session
                }
                Some(RawPane {
                    coordinate: parts[0].to_string(),
                    pane_id,
                    cmd: parts[1].to_string(),
                    cwd: parts[2].to_string(),
                    width: parts[3].to_string(),
                    height: parts[4].to_string(),
                    active: parts.get(5).is_some_and(|s| *s == "*"),
                })
            } else {
                None
            }
        })
        .collect()
}

/// List all tmux panes, enriching with TCB registration info.
pub fn list_panes() -> Result<Vec<PaneInfo>> {
    // Use | as separator — tmux 3.4 converts \t to underscore in format output
    let format = "#{session_name}:#{window_index}.#{pane_index}|#{pane_current_command}|#{pane_current_path}|#{pane_width}|#{pane_height}|#{?pane_active,*,}|#{pane_id}";
    let output = tmux::list_all_panes(format)?;
    let raw_panes = parse_pane_list(&output);

    let mut panes = Vec::new();
    for raw in raw_panes {
        let stable_id = match PaneId::parse(&raw.pane_id) {
            Ok(id) => id,
            Err(_) => continue,
        };
        // Skip panes that error (e.g. from dead sessions)
        let name = match tmux::get_pane_option(&stable_id, TCB_NAME_OPTION) {
            Ok(n) => n,
            Err(_) => continue,
        };
        let locked = tmux::get_pane_option(&stable_id, TCB_LOCK_OPTION).unwrap_or(None);
        let ns = tmux::get_pane_option(&stable_id, TCB_NS_OPTION).unwrap_or(None);

        let host = extract_hostname(&stable_id).unwrap_or_default();

        panes.push(PaneInfo {
            name,
            ns,
            id: raw.coordinate,
            stable_id,
            host,
            cwd: raw.cwd,
            cmd: raw.cmd,
            locked,
        });
    }

    Ok(panes)
}

/// Pick the single pane id whose name equals `codeword` from a pane list.
/// Errors if zero (NotFound) or more than one (Ambiguous) match.
fn select_unique<'a>(panes: &'a [PaneInfo], codeword: &str) -> Result<&'a PaneInfo> {
    let mut matches = panes.iter().filter(|p| p.name.as_deref() == Some(codeword));
    let first = matches.next().ok_or_else(|| TcbError::CodewordNotFound(codeword.to_string()))?;
    if let Some(second) = matches.next() {
        return Err(TcbError::CodewordAmbiguous(
            codeword.to_string(),
            format!("{} and {}", first.stable_id, second.stable_id),
        ));
    }
    Ok(first)
}

/// Resolve a codeword to a `PaneId`. Returns error if not found.
pub fn resolve_codeword(codeword: &str) -> Result<PaneId> {
    let panes = list_panes()?;
    Ok(select_unique(&panes, codeword)?.stable_id.clone())
}

/// Resolve a pane target to `(PaneId, PaneInfo)`.
///
/// `target` may be a codeword, a `session:window.pane` coordinate, or a raw
/// `%N` pane id. When `force` is false, raw targets only resolve if the pane
/// is registered (has a codeword). Use `--force` to operate on unregistered
/// panes.
pub fn resolve_target(target: &str, force: bool) -> Result<(PaneId, PaneInfo)> {
    let panes = list_panes()?;

    // First try as codeword (fail closed on duplicates).
    match select_unique(&panes, target) {
        Ok(p) => return Ok((p.stable_id.clone(), p.clone())),
        Err(TcbError::CodewordAmbiguous(a, b)) => return Err(TcbError::CodewordAmbiguous(a, b)),
        Err(TcbError::CodewordNotFound(_)) => {} // fall through to id/coordinate resolution
        Err(e) => return Err(e),
    }

    // Try as stable_id (%N) or coordinate
    for pane in &panes {
        if pane.stable_id.as_str() == target || pane.id == target {
            if !force && pane.name.is_none() {
                return Err(TcbError::PaneNotRegistered(target.to_string()));
            }
            return Ok((pane.stable_id.clone(), pane.clone()));
        }
    }

    // Fallback: target might be a form tmux understands (e.g. a raw %N not in
    // our list, or a partial/ambiguous coordinate). Try resolving through
    // tmux to get the canonical %N.
    if let Ok(stable_id) = tmux::resolve_to_pane_id(target) {
        if tmux::pane_exists(&stable_id)? {
            if !force {
                return Err(TcbError::PaneNotRegistered(target.to_string()));
            }
            // Force: return a minimal PaneInfo for the resolved pane
            let info = PaneInfo {
                name: None,
                ns: None,
                id: target.to_string(),
                stable_id: stable_id.clone(),
                host: String::new(),
                cwd: String::new(),
                cmd: String::new(),
                locked: None,
            };
            return Ok((stable_id, info));
        }
    }

    Err(TcbError::PaneNotFound(target.to_string()))
}

/// Register a pane with a codeword.
pub fn mark_pane(pane: &PaneId, codeword: &str) -> Result<()> {
    if !tmux::pane_exists(pane)? {
        return Err(TcbError::PaneNotFound(pane.to_string()));
    }

    // Check codeword isn't already taken by another pane
    let panes = list_panes()?;
    for p in &panes {
        if p.name.as_deref() == Some(codeword) && &p.stable_id != pane {
            return Err(TcbError::CodewordTaken(
                codeword.to_string(),
                p.stable_id.to_string(),
            ));
        }
    }

    tmux::set_pane_option(pane, TCB_NAME_OPTION, codeword)?;
    Ok(())
}

/// Unregister a pane by codeword. Clears name and lock.
/// Shell integration cleanup (uninit) is handled by the caller after
/// JSON output is printed, to avoid interleaving send_keys with output.
pub fn unmark_pane(codeword: &str) -> Result<()> {
    let pane_id = resolve_codeword(codeword)?;
    tmux::unset_pane_option(&pane_id, TCB_NAME_OPTION)?;
    let _ = tmux::unset_pane_option(&pane_id, TCB_LOCK_OPTION);
    Ok(())
}

/// Get PaneInfo for a registered pane by codeword.
pub fn get_pane_info(codeword: &str) -> Result<PaneInfo> {
    let (_, info) = resolve_target(codeword, false)?;
    Ok(info)
}

/// Filter panes by namespace. `None` = default namespace only (panes with no
/// `@tb_ns`); `Some(ns)` = only that namespace; `all = true` = no filtering.
pub fn filter_by_ns(panes: Vec<PaneInfo>, ns: Option<&str>, all: bool) -> Vec<PaneInfo> {
    if all {
        return panes;
    }
    panes
        .into_iter()
        .filter(|p| p.ns.as_deref() == ns)
        .collect()
}

/// Best-effort parse of `user@host` from a pane title. SSH sessions commonly
/// set the title to "user@host: cwd" or "user@host". Returns None if no
/// `user@host` token is present.
pub fn parse_ssh_target(title: &str) -> Option<String> {
    let t = title.trim();
    let at = t.find('@')?;
    let user_start = t[..at]
        .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-')))
        .map(|i| i + 1)
        .unwrap_or(0);
    let user = &t[user_start..at];
    let after = &t[at + 1..];
    let host_end = after
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-')))
        .unwrap_or(after.len());
    let host = &after[..host_end];
    if user.is_empty() || host.is_empty() {
        return None;
    }
    Some(format!("{user}@{host}"))
}

/// Extract hostname from pane. Uses tmux pane_title or falls back.
fn extract_hostname(pane: &PaneId) -> Option<String> {
    tmux::tmux_cmd(&["display-message", "-t", pane.as_str(), "-p", "#{pane_title}"])
        .ok()
        .map(|s| {
            let trimmed = s.trim().to_string();
            if let Some(at_pos) = trimmed.find('@') {
                if let Some(colon_pos) = trimmed[at_pos..].find(':') {
                    trimmed[at_pos + 1..at_pos + colon_pos].to_string()
                } else {
                    trimmed[at_pos + 1..].to_string()
                }
            } else {
                trimmed
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(name: &str, id: &str) -> PaneInfo {
        PaneInfo {
            name: Some(name.into()),
            ns: None,
            id: id.into(),
            stable_id: PaneId::parse(id).unwrap(),
            host: String::new(),
            cwd: String::new(),
            cmd: String::new(),
            locked: None,
        }
    }

    #[test]
    fn select_unique_errors_on_duplicate() {
        let panes = vec![pane("dup", "%1"), pane("dup", "%2")];
        assert!(matches!(
            super::select_unique(&panes, "dup"),
            Err(TcbError::CodewordAmbiguous(_, _))
        ));
    }

    #[test]
    fn select_unique_ok_on_single_and_notfound_on_zero() {
        let panes = vec![pane("a", "%1"), pane("b", "%2")];
        assert_eq!(super::select_unique(&panes, "a").unwrap().stable_id.as_str(), "%1");
        assert!(matches!(
            super::select_unique(&panes, "z"),
            Err(TcbError::CodewordNotFound(_))
        ));
    }

    #[test]
    fn test_parse_ssh_target() {
        assert_eq!(parse_ssh_target("deploy@web01: ~/app"), Some("deploy@web01".into()));
        assert_eq!(parse_ssh_target("root@203.0.113.10"), Some("root@203.0.113.10".into()));
        assert_eq!(parse_ssh_target("just a title"), None);
        assert_eq!(parse_ssh_target(""), None);
    }

    #[test]
    fn test_parse_pane_list_basic() {
        let input = "main:0.0|bash|/home/user|120|40|*|%0\nmain:0.1|vim|/home/user/src|120|40||%1\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 2);
        assert_eq!(panes[0].coordinate, "main:0.0");
        assert_eq!(panes[0].pane_id, "%0");
        assert_eq!(panes[0].cmd, "bash");
        assert!(panes[0].active);
        assert_eq!(panes[1].coordinate, "main:0.1");
        assert_eq!(panes[1].pane_id, "%1");
        assert_eq!(panes[1].cmd, "vim");
        assert!(!panes[1].active);
    }

    #[test]
    fn test_parse_pane_list_empty() {
        let panes = parse_pane_list("");
        assert!(panes.is_empty());
    }

    #[test]
    fn test_parse_pane_list_malformed_lines_skipped() {
        let input =
            "main:0.0|bash|/home|120|40|*|%0\nbad line\nmain:0.1|vim|/src|80|24||%1\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 2);
    }

    #[test]
    fn test_parse_pane_list_dedups_grouped_sessions() {
        // Same %0 appears in two sessions (grouped) — should dedup to one entry
        let input = "main:0.0|bash|/home|120|40|*|%0\nmain-2:0.0|bash|/home|120|40|*|%0\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 1);
        // First-seen coordinate wins
        assert_eq!(panes[0].coordinate, "main:0.0");
    }

    #[test]
    fn filter_by_ns_default_excludes_namespaced() {
        let a = pane("a", "%1");
        let mut b = pane("b", "%2"); b.ns = Some("proj".into());
        let out = super::filter_by_ns(vec![a, b], None, false);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name.as_deref(), Some("a"));
    }

    #[test]
    fn filter_by_ns_named_and_all() {
        let a = pane("a", "%1");
        let mut b = pane("b", "%2"); b.ns = Some("proj".into());
        assert_eq!(super::filter_by_ns(vec![a.clone(), b.clone()], Some("proj"), false).len(), 1);
        assert_eq!(super::filter_by_ns(vec![a, b], None, true).len(), 2);
    }
}
