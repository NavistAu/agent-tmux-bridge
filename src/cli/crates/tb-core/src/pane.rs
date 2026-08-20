use crate::error::{Result, TcbError};
use crate::output::PaneInfo;
use crate::pane_id::PaneId;
use crate::pane_kind;
use crate::session;
use crate::tmux;
use std::sync::OnceLock;

const TCB_NAME_OPTION: &str = "@tb_name";
const TCB_LOCK_OPTION: &str = "@tb_lock";
const TCB_NS_OPTION: &str = "@tb_ns";

/// Number of `|`-separated fields the list-panes format string produces.
/// `title` is the last field and is parsed with `splitn` (see
/// `parse_pane_list`) so it may itself contain `|`.
const FIELD_COUNT: usize = 12;

/// Raw pane data from tmux list-panes.
#[derive(Debug)]
struct RawPane {
    /// Display coordinate: `session:window.pane`. Unstable across renumbering.
    coordinate: String,
    /// Stable tmux pane id (`%N`). Unique within server lifetime.
    pane_id: String,
    /// Stable tmux window id (`@N`) and session id (`$N`). Scope is decided on
    /// these, not on the coordinate, for the same reason `PaneId` is canonical
    /// everywhere else: coordinates shift under renumbering and `move-pane`,
    /// and a scope check that drifts is worse than none.
    window_id: String,
    session_id: String,
    cmd: String,
    cwd: String,
    #[allow(dead_code)]
    width: String,
    #[allow(dead_code)]
    height: String,
    #[allow(dead_code)]
    active: bool,
    /// `#{alternate_on}` / `#{pane_in_mode}` — the two flags
    /// `pane_kind::classify` needs beyond `cmd`, consumed in `list_panes` to
    /// populate `PaneInfo.kind` at no extra subprocess cost.
    alternate_on: bool,
    pane_in_mode: bool,
    /// Raw `#{pane_title}`. Arbitrary text, may contain `|`.
    title: String,
}

/// Parse tmux list-panes output into RawPane structs.
/// Deduplicates panes from grouped sessions (same underlying %N pane ID).
fn parse_pane_list(output: &str) -> Vec<RawPane> {
    let mut seen = std::collections::HashSet::new();
    output
        .lines()
        .filter(|l| !l.is_empty())
        .filter_map(|line| {
            // splitn, not split: `title` is the last field and pane titles
            // are arbitrary text that may itself contain `|`. splitn stops
            // splitting after FIELD_COUNT - 1 delimiters, so any `|` inside
            // the title stays part of the title instead of fragmenting the
            // row.
            let parts: Vec<&str> = line.splitn(FIELD_COUNT, '|').collect();
            if parts.len() >= FIELD_COUNT {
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
                    active: parts[5] == "*",
                    alternate_on: parts[7] == "1",
                    pane_in_mode: parts[8] == "1",
                    window_id: parts[9].to_string(),
                    session_id: parts[10].to_string(),
                    title: parts[11].to_string(),
                })
            } else {
                None
            }
        })
        .collect()
}

/// This process's local hostname, resolved once and cached. Cheap to call
/// repeatedly (`list_panes` calls it once per non-ssh pane) since the
/// syscall only happens on first use.
fn local_hostname() -> String {
    static HOSTNAME: OnceLock<String> = OnceLock::new();
    HOSTNAME
        .get_or_init(|| {
            nix::unistd::gethostname()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .clone()
}

/// Resolve `PaneInfo.host`: the `user@host` parsed from `title` when `cmd`
/// names an ssh-like client, otherwise this process's local hostname. `cmd`
/// is `#{pane_current_command}`, already in hand from the list-panes format
/// string, so this needs no extra tmux call.
///
/// When the pane is ssh but `title` doesn't parse to a `user@host` (e.g. the
/// title hasn't updated yet), falls back to `"unknown"` — the same sentinel
/// `cancel.rs`/`await_cmd.rs` already use for an unresolved `PaneInfo.host`,
/// so callers see one spelling of "couldn't determine this" rather than two.
fn resolve_host(cmd: &str, title: &str) -> String {
    if pane_kind::is_ssh_cmd(cmd) {
        parse_ssh_target(title).unwrap_or_else(|| "unknown".to_string())
    } else {
        local_hostname()
    }
}

/// List the panes tb may reach, enriching with TCB registration info.
///
/// **This is where scope is enforced.** Every pane-targeting path in tb funnels
/// through here, so filtering the inventory bounds reads and writes alike with
/// one check — an agent cannot drive a pane it cannot enumerate. The single
/// path that does not funnel through here is `resolve_target`'s
/// `tmux::resolve_to_pane_id` fallback, which calls `scope::check` explicitly.
///
/// See `crate::scope` for the default (the agent's own window) and why a
/// missing `$TMUX_PANE` reaches nothing rather than everything.
pub fn list_panes() -> Result<Vec<PaneInfo>> {
    let (panes, _, _) = list_panes_scoped()?;
    Ok(panes)
}

/// `list_panes` plus the scope it was filtered by and the full unfiltered
/// location inventory. Only `resolve_target` needs the extra two — it has to
/// scope-check a pane that, by construction, is not in the filtered list.
fn list_panes_scoped() -> Result<(
    Vec<PaneInfo>,
    crate::scope::Scope,
    Vec<crate::scope::PaneLocation>,
)> {
    // Use | as separator — tmux 3.4 converts \t to underscore in format
    // output. `pane_title` is last (see parse_pane_list's use of splitn),
    // which protects against a literal `|` inside the title. It does NOT
    // protect against a literal newline in the title: `list_all_panes`
    // output is split into rows by `\n` before splitn ever runs, so a title
    // containing one still corrupts row boundaries. The affected row then
    // fails the FIELD_COUNT guard and is silently dropped from `tb list`
    // rather than reported — accepted as a rare, tolerable failure mode.
    //
    // Note: for a Claude Code pane, #{pane_current_command} is Claude
    // Code's own version string (e.g. "2.1.220"), not "claude" — it must
    // never be treated as authoritative for kind classification.
    // `pane_kind::classify` already avoids this: `alternate_on`/
    // `pane_in_mode` take precedence over `cmd`, so such panes still
    // classify as Tui.
    let format = "#{session_name}:#{window_index}.#{pane_index}|#{pane_current_command}|#{pane_current_path}|#{pane_width}|#{pane_height}|#{?pane_active,*,}|#{pane_id}|#{alternate_on}|#{pane_in_mode}|#{window_id}|#{session_id}|#{pane_title}";
    let output = tmux::list_all_panes(format)?;
    let raw_panes = parse_pane_list(&output);

    // Resolve scope against the *unfiltered* inventory — the anchor pane has
    // to be locatable even when it is the thing bounding what stays.
    let locations: Vec<crate::scope::PaneLocation> = raw_panes
        .iter()
        .map(|r| crate::scope::PaneLocation {
            pane_id: r.pane_id.clone(),
            window_id: r.window_id.clone(),
            session_id: r.session_id.clone(),
        })
        .collect();
    let anchor = crate::scope::anchor();
    let scope = crate::scope::resolve(anchor.as_deref(), &locations)?;

    let mut panes = Vec::new();
    for raw in raw_panes {
        let location = crate::scope::PaneLocation {
            pane_id: raw.pane_id.clone(),
            window_id: raw.window_id.clone(),
            session_id: raw.session_id.clone(),
        };
        if !scope.contains(&location) {
            continue;
        }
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

        let host = resolve_host(&raw.cmd, &raw.title);
        // `session::resolve_peer`'s directory scan is cached for the
        // process (see `session.rs`), so upgrading every listed pane here
        // costs at most one registry read for the whole `tb list`, not one
        // per pane — the same cost story as the `list-panes` format string
        // itself already gives `classify`'s inputs "at no extra subprocess
        // cost" (see the comment on `list_panes` above).
        let kind = pane_kind::classify(&raw.cmd, raw.alternate_on, raw.pane_in_mode);
        let kind = pane_kind::agent_kind_from(kind, session::resolve_peer(&stable_id).as_ref());

        panes.push(PaneInfo {
            name,
            ns,
            id: raw.coordinate,
            stable_id,
            title: raw.title,
            host,
            cwd: raw.cwd,
            cmd: raw.cmd,
            locked,
            kind,
        });
    }

    Ok((panes, scope, locations))
}

/// Pick the single pane id whose name equals `codeword` from a pane list.
/// Errors if zero (NotFound) or more than one (Ambiguous) match.
fn select_unique<'a>(panes: &'a [PaneInfo], codeword: &str) -> Result<&'a PaneInfo> {
    let mut matches = panes.iter().filter(|p| p.name.as_deref() == Some(codeword));
    let first = matches
        .next()
        .ok_or_else(|| TcbError::CodewordNotFound(codeword.to_string()))?;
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
///
/// **`--force` does not widen scope.** It steps over the registration gate and
/// the agent-pane guard; an out-of-scope pane stays refused either way. The
/// scope check is what stops a raw `%N` reaching a pane the agent was never
/// pointed at, which is precisely how the incident this guard exists for
/// happened — so it is the one gate no agent-supplied flag may open.
pub fn resolve_target(target: &str, force: bool) -> Result<(PaneId, PaneInfo)> {
    let (panes, scope, locations) = list_panes_scoped()?;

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
    //
    // This is the one path that reaches a pane without going through the
    // scope-filtered inventory above, so it carries the scope check itself.
    // The check runs *before* the `force` branch: `--force` is not a scope
    // escape.
    if let Ok(stable_id) = tmux::resolve_to_pane_id(target) {
        crate::scope::check(&scope, &stable_id, &locations, target)?;
        if tmux::pane_exists(&stable_id)? {
            if !force {
                return Err(TcbError::PaneNotRegistered(target.to_string()));
            }
            // Force: return a minimal PaneInfo for the resolved pane. No
            // cmd/alternate_on/pane_in_mode were fetched for this fallback
            // path, so `kind` can't be classified — Unknown is the honest
            // answer, matching `classify`'s own fallback for an
            // unrecognized command.
            let info = PaneInfo {
                name: None,
                ns: None,
                id: target.to_string(),
                stable_id: stable_id.clone(),
                title: String::new(),
                host: String::new(),
                cwd: String::new(),
                cmd: String::new(),
                locked: None,
                kind: pane_kind::PaneKind::Unknown,
            };
            return Ok((stable_id, info));
        }
    }

    Err(TcbError::PaneNotFound(target.to_string()))
}

/// Refuse a write to a pane the user never designated.
///
/// `--force` lets a caller address an unregistered pane by raw `%N`. That was
/// specced as an admin escape hatch — `docs/PLANNING.md`: "commands refuse to
/// operate on unmarked panes (with `--force` to override **for admin use**)"
/// — but it landed as a global flag on every command, available to every
/// caller, and the qualifier reached neither the code nor the skill. An agent
/// choosing its own raw `%N` target is the shape that caused the incident.
///
/// So `--force` keeps its read side: inspecting an unregistered pane is how
/// you work out what it is. Writes require a codeword, which only `tb mark`
/// creates and which the user is the one to point at.
pub fn require_designated(info: &PaneInfo, display_name: &str) -> Result<()> {
    if info.name.is_none() {
        return Err(TcbError::PaneNotDesignated(display_name.to_string()));
    }
    Ok(())
}

/// Register a pane with a codeword.
///
/// Scope-checked like every other targeting path. `tb mark --pane <raw>`
/// resolves through `tmux::resolve_to_pane_id`, which does not go via the
/// filtered inventory — without this check a codeword would launder an
/// out-of-scope pane into a name the rest of tb would then honour.
pub fn mark_pane(pane: &PaneId, codeword: &str) -> Result<()> {
    // Before anything touches tmux: an empty codeword sets `@tb_name` to the
    // empty string, and `tmux::get_pane_option` maps that back to `None`. The
    // pane would be marked in tmux and unregistered in tb at the same time —
    // a state no tb command can undo. See `TcbError::CodewordEmpty`.
    if codeword.trim().is_empty() {
        return Err(TcbError::CodewordEmpty);
    }

    if !tmux::pane_exists(pane)? {
        return Err(TcbError::PaneNotFound(pane.to_string()));
    }

    // Check codeword isn't already taken by another pane
    let (panes, scope, locations) = list_panes_scoped()?;
    crate::scope::check(&scope, pane, &locations, pane.as_str())?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty codeword used to be accepted: it set `@tb_name` to the empty
    /// string, which `tmux::get_pane_option` reads back as `None`. The pane
    /// was then marked as far as tmux was concerned and unregistered as far
    /// as tb was concerned, so neither `tb unmark ""` nor `tb unmark` could
    /// clear it — only a raw `tmux set -pu @tb_name`. Refusing up front is
    /// what keeps that state unreachable. The guard runs before any tmux
    /// call, which is why this is a unit test and not a docker one.
    #[test]
    fn mark_rejects_an_empty_or_whitespace_codeword() {
        let pane = PaneId::parse("%1").unwrap();
        for codeword in ["", "   ", "\t"] {
            let err = mark_pane(&pane, codeword).expect_err("{codeword:?} must be refused");
            assert!(
                matches!(err, TcbError::CodewordEmpty),
                "{codeword:?} gave {err:?}"
            );
        }
    }

    fn pane(name: &str, id: &str) -> PaneInfo {
        PaneInfo {
            name: Some(name.into()),
            ns: None,
            id: id.into(),
            stable_id: PaneId::parse(id).unwrap(),
            title: String::new(),
            host: String::new(),
            cwd: String::new(),
            cmd: String::new(),
            locked: None,
            kind: pane_kind::PaneKind::Unknown,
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
        assert_eq!(
            super::select_unique(&panes, "a")
                .unwrap()
                .stable_id
                .as_str(),
            "%1"
        );
        assert!(matches!(
            super::select_unique(&panes, "z"),
            Err(TcbError::CodewordNotFound(_))
        ));
    }

    #[test]
    fn test_parse_ssh_target() {
        assert_eq!(
            parse_ssh_target("deploy@web01: ~/app"),
            Some("deploy@web01".into())
        );
        assert_eq!(
            parse_ssh_target("root@203.0.113.10"),
            Some("root@203.0.113.10".into())
        );
        assert_eq!(parse_ssh_target("just a title"), None);
        assert_eq!(parse_ssh_target(""), None);
    }

    #[test]
    fn test_parse_pane_list_basic() {
        let input = "main:0.0|bash|/home/user|120|40|*|%0|0|0|@0|$0|bash\nmain:0.1|vim|/home/user/src|120|40||%1|0|0|@0|$0|vim\n";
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
        let input = "main:0.0|bash|/home|120|40|*|%0|0|0|@0|$0|bash\nbad line\nmain:0.1|vim|/src|80|24||%1|0|0|@0|$0|vim\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 2);
    }

    #[test]
    fn test_parse_pane_list_dedups_grouped_sessions() {
        // Same %0 appears in two sessions (grouped) — should dedup to one entry
        let input = "main:0.0|bash|/home|120|40|*|%0|0|0|@0|$0|bash\nmain-2:0.0|bash|/home|120|40|*|%0|0|0|@0|$0|bash\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 1);
        // First-seen coordinate wins
        assert_eq!(panes[0].coordinate, "main:0.0");
    }

    #[test]
    fn filter_by_ns_default_excludes_namespaced() {
        let a = pane("a", "%1");
        let mut b = pane("b", "%2");
        b.ns = Some("proj".into());
        let out = super::filter_by_ns(vec![a, b], None, false);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name.as_deref(), Some("a"));
    }

    #[test]
    fn parse_pane_list_reads_extended_format() {
        let input = "main:0.0|ssh|/home/user|120|40|*|%0|1|0|@0|$0|deploy@web01: ~/app\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 1);
        let p = &panes[0];
        assert_eq!(p.coordinate, "main:0.0");
        assert_eq!(p.pane_id, "%0");
        assert_eq!(p.cmd, "ssh");
        assert_eq!(p.cwd, "/home/user");
        assert!(p.active);
        assert!(p.alternate_on);
        assert!(!p.pane_in_mode);
        assert_eq!(p.title, "deploy@web01: ~/app");
    }

    #[test]
    fn parse_pane_list_title_containing_pipe_is_preserved() {
        // Pane titles are arbitrary user text and may contain the `|`
        // separator itself. Title is the last field, parsed with splitn, so
        // embedded `|` must stay part of the title rather than shifting the
        // field count.
        let input = "main:0.0|bash|/home|120|40||%0|0|0|@0|$0|left | right\n";
        let panes = parse_pane_list(input);
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0].title, "left | right");
    }

    #[test]
    fn parse_pane_list_rejects_short_line() {
        // Missing the alternate_on/pane_in_mode/title fields entirely.
        let input = "main:0.0|bash|/home|120|40|*|%0\n";
        let panes = parse_pane_list(input);
        assert!(panes.is_empty());
    }

    #[test]
    fn host_is_local_hostname_for_non_ssh() {
        let title = "\u{2733} Execute phase 6 backup plane implementation plan";
        let host = resolve_host("zsh", title);
        assert_eq!(host, local_hostname());
        assert_ne!(host, title);
    }

    #[test]
    fn host_is_ssh_target_for_ssh_pane_with_parseable_title() {
        let host = resolve_host("ssh", "user@host: /path");
        assert_eq!(host, "user@host");
        assert_ne!(host, local_hostname());
    }

    #[test]
    fn host_is_unknown_for_ssh_pane_with_unparseable_title() {
        let host = resolve_host("ssh", "just a title with no at-sign");
        assert_eq!(host, "unknown");
    }

    #[test]
    fn filter_by_ns_named_and_all() {
        let a = pane("a", "%1");
        let mut b = pane("b", "%2");
        b.ns = Some("proj".into());
        assert_eq!(
            super::filter_by_ns(vec![a.clone(), b.clone()], Some("proj"), false).len(),
            1
        );
        assert_eq!(super::filter_by_ns(vec![a, b], None, true).len(), 2);
    }
}
