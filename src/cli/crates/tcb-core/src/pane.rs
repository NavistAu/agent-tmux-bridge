use crate::error::{Result, TcbError};
use crate::output::PaneInfo;
use crate::tmux;

const TCB_NAME_OPTION: &str = "@tcb_name";
const TCB_LOCK_OPTION: &str = "@tcb_lock";

/// Raw pane data from tmux list-panes.
#[derive(Debug)]
struct RawPane {
    id: String,
    /// The underlying tmux pane ID (%XX format), used for deduplication
    /// across grouped sessions that share the same panes.
    #[allow(dead_code)]
    unique_id: String,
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
/// Deduplicates panes from grouped sessions (same underlying %XX pane ID).
fn parse_pane_list(output: &str) -> Vec<RawPane> {
    let mut seen = std::collections::HashSet::new();
    output
        .lines()
        .filter(|l| !l.is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() >= 7 {
                let unique_id = parts[6].to_string();
                if !seen.insert(unique_id.clone()) {
                    return None; // duplicate from grouped session
                }
                Some(RawPane {
                    id: parts[0].to_string(),
                    unique_id,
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
        // Skip panes that error (e.g. from dead sessions)
        let name = match tmux::get_pane_option(&raw.id, TCB_NAME_OPTION) {
            Ok(n) => n,
            Err(_) => continue,
        };
        let locked = tmux::get_pane_option(&raw.id, TCB_LOCK_OPTION).unwrap_or(None);

        let host = extract_hostname(&raw.id).unwrap_or_default();

        panes.push(PaneInfo {
            name,
            id: raw.id,
            host,
            cwd: raw.cwd,
            cmd: raw.cmd,
            locked,
        });
    }

    Ok(panes)
}

/// Resolve a codeword to a pane ID. Returns error if not found.
pub fn resolve_codeword(codeword: &str) -> Result<String> {
    let panes = list_panes()?;
    for pane in &panes {
        if pane.name.as_deref() == Some(codeword) {
            return Ok(pane.id.clone());
        }
    }
    Err(TcbError::CodewordNotFound(codeword.to_string()))
}

/// Resolve a pane target: tries as codeword first, then as raw tmux pane ID.
/// When `force` is false, raw pane IDs only resolve if the pane is registered
/// (has a codeword). Use `--force` to operate on unregistered panes.
/// Returns (pane_id, PaneInfo).
pub fn resolve_target(target: &str, force: bool) -> Result<(String, PaneInfo)> {
    let panes = list_panes()?;

    // First try as codeword
    for pane in &panes {
        if pane.name.as_deref() == Some(target) {
            return Ok((pane.id.clone(), pane.clone()));
        }
    }

    // Try as raw pane ID
    for pane in &panes {
        if pane.id == target {
            if !force && pane.name.is_none() {
                return Err(TcbError::PaneNotRegistered(target.to_string()));
            }
            return Ok((pane.id.clone(), pane.clone()));
        }
    }

    // Pane might exist but wasn't in list (shouldn't happen, but check)
    if tmux::pane_exists(target)? {
        if !force {
            return Err(TcbError::PaneNotRegistered(target.to_string()));
        }
        return Err(TcbError::PaneNotFound(target.to_string()));
    }

    Err(TcbError::PaneNotFound(target.to_string()))
}

/// Register a pane with a codeword.
pub fn mark_pane(pane_id: &str, codeword: &str) -> Result<()> {
    if !tmux::pane_exists(pane_id)? {
        return Err(TcbError::PaneNotFound(pane_id.to_string()));
    }

    // Check codeword isn't already taken by another pane
    let panes = list_panes()?;
    for pane in &panes {
        if pane.name.as_deref() == Some(codeword) && pane.id != pane_id {
            return Err(TcbError::CodewordTaken(
                codeword.to_string(),
                pane.id.clone(),
            ));
        }
    }

    tmux::set_pane_option(pane_id, TCB_NAME_OPTION, codeword)?;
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

/// Extract hostname from pane. Uses tmux pane_title or falls back.
fn extract_hostname(pane_id: &str) -> Option<String> {
    tmux::tmux_cmd(&["display-message", "-t", pane_id, "-p", "#{pane_title}"])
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

    #[test]
    fn test_parse_pane_list_basic() {
        let input = "main:0.0\tbash\t/home/user\t120\t40\t*\t%0\nmain:0.1\tvim\t/home/user/src\t120\t40\t\t%1\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 2);
        assert_eq!(panes[0].id, "main:0.0");
        assert_eq!(panes[0].cmd, "bash");
        assert!(panes[0].active);
        assert_eq!(panes[1].id, "main:0.1");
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
            "main:0.0\tbash\t/home\t120\t40\t*\t%0\nbad line\nmain:0.1\tvim\t/src\t80\t24\t\t%1\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 2);
    }
}
