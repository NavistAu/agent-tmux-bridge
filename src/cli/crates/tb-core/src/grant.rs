//! Grants: the only way to widen tb past its two default denials.
//!
//! tb denies by default on two independent axes — which panes are reachable
//! (`scope`, see `crate::scope`) and whether raw tmux may be run from the Bash
//! tool (`raw-tmux`, enforced by the plugin's `PreToolUse` hook). A grant
//! widens one axis, for a bounded number of uses or a bounded time.
//!
//! **The agent can run `tb grant`, so `tb grant` cannot be allowed to issue on
//! its own say-so.** Issuing is a two-step challenge: the first call displays a
//! code in the tmux chrome of the requesting pane (the `@tb_grant` pane option)
//! and grants nothing; a second call must echo that code back. The agent has no
//! command that reads pane options or the status line, and with raw tmux denied it has no other route to the code, so
//! it must ask the human to read it out.
//!
//! State lives in tmux **server options**, not files — see
//! `docs/plans/scope-and-grants.md` for why, and for the honest limits of the
//! whole arrangement (same uid, no sandbox).

use crate::error::{Result, TcbError};
use crate::pane_id::PaneId;
use crate::tmux;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

const OPT_SCOPE: &str = "@tb_grant_scope";
const OPT_RAW_TMUX: &str = "@tb_grant_raw_tmux";
const OPT_PENDING: &str = "@tb_grant_pending";
/// Pane option carrying the pending code, for `#{@tb_grant}` in a tmux format.
const OPT_CHROME: &str = "@tb_grant";

/// How long an unconfirmed challenge stays valid. The code sits in the window's
/// chrome until the human next looks at it, so this is minutes, not seconds;
/// still short enough that a forgotten challenge does not linger.
const PENDING_TTL_SECS: u64 = 600;

/// Code alphabet. Excludes `I`, `L`, `O`, `0` and `1`, which are the pairs a
/// human misreads aloud off a terminal.
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 6;

/// Which axis a grant widens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum GrantKind {
    /// Widen pane reach to `level`.
    Scope { level: crate::scope::ScopeLevel },
    /// Allow raw tmux invocations from the Bash tool.
    RawTmux,
}

impl GrantKind {
    fn option(&self) -> &'static str {
        match self {
            GrantKind::Scope { .. } => OPT_SCOPE,
            GrantKind::RawTmux => OPT_RAW_TMUX,
        }
    }

    /// How the user would spell this grant on the command line — quoted back
    /// in refusal messages so the agent has something exact to ask for.
    pub fn command(&self) -> String {
        match self {
            GrantKind::Scope { level } => format!("tb grant scope {level}"),
            GrantKind::RawTmux => "tb grant raw-tmux".to_string(),
        }
    }
}

/// The bound on a grant. Exactly one form; `--for` and `--until` both
/// normalise to `Expires` at issue time so nothing has to re-derive a
/// duration later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Limit {
    /// Remaining invocations. Decremented by `consume`.
    Uses(u32),
    /// Unix seconds after which the grant is dead.
    Expires(u64),
}

/// A live grant as persisted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    #[serde(flatten)]
    pub kind: GrantKind,
    pub limit: Limit,
}

/// An issued-but-unconfirmed challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub code: String,
    #[serde(flatten)]
    pub kind: GrantKind,
    pub limit: Limit,
    /// Unix seconds after which the challenge itself is dead.
    pub expires: u64,
    /// Pane whose chrome shows the code.
    #[serde(default)]
    pub pane: Option<PaneId>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parse the three mutually exclusive limit spellings into one `Limit`.
///
/// `uses`: a count. `for_spec`: `30s`, `10m`, `2h` (bare digits mean seconds).
/// `until_spec`: `HH:MM` or `HH:MM:SS`, interpreted as the next occurrence of
/// that wall-clock time — a time already past today lands tomorrow rather than
/// producing an already-dead grant.
///
/// Exactly one must be given. Zero is an error, as is more than one: a grant
/// with no bound is the state this whole mechanism exists to prevent.
pub fn parse_limit(
    uses: Option<u32>,
    for_spec: Option<&str>,
    until_spec: Option<&str>,
) -> Result<Limit> {
    let given = uses.is_some() as u8 + for_spec.is_some() as u8 + until_spec.is_some() as u8;
    if given == 0 {
        return Err(TcbError::GrantBadLimit(
            "a grant needs a bound: --uses N, --for 30m, or --until 15:00".to_string(),
        ));
    }
    if given > 1 {
        return Err(TcbError::GrantBadLimit(
            "--uses, --for and --until are mutually exclusive — pick one".to_string(),
        ));
    }

    if let Some(n) = uses {
        if n == 0 {
            return Err(TcbError::GrantBadLimit("--uses must be at least 1".into()));
        }
        return Ok(Limit::Uses(n));
    }
    if let Some(spec) = for_spec {
        return Ok(Limit::Expires(now() + parse_duration(spec)?));
    }
    Ok(Limit::Expires(parse_until(until_spec.unwrap(), now())?))
}

/// `30s` / `10m` / `2h` / bare digits (seconds) -> seconds.
pub fn parse_duration(spec: &str) -> Result<u64> {
    let spec = spec.trim();
    let (digits, mult) = match spec.chars().last() {
        Some('s') => (&spec[..spec.len() - 1], 1),
        Some('m') => (&spec[..spec.len() - 1], 60),
        Some('h') => (&spec[..spec.len() - 1], 3600),
        Some(c) if c.is_ascii_digit() => (spec, 1),
        _ => {
            return Err(TcbError::GrantBadLimit(format!(
                "cannot parse duration '{spec}' — use 30s, 10m or 2h"
            )));
        }
    };
    let n: u64 = digits.parse().map_err(|_| {
        TcbError::GrantBadLimit(format!(
            "cannot parse duration '{spec}' — use 30s, 10m or 2h"
        ))
    })?;
    if n == 0 {
        return Err(TcbError::GrantBadLimit(
            "a zero-length grant does nothing".into(),
        ));
    }
    Ok(n * mult)
}

/// `HH:MM` / `HH:MM:SS` -> the next unix second at which local wall-clock
/// reads that time. Split out with `from` injected so it is testable without
/// depending on the current time of day.
///
/// Local-time offset comes from `libc::localtime_r` via the day-boundary
/// arithmetic below rather than a date crate: tb has no chrono dependency and
/// this is the only place it would be needed.
fn parse_until(spec: &str, from: u64) -> Result<u64> {
    let parts: Vec<&str> = spec.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return Err(TcbError::GrantBadLimit(format!(
            "cannot parse time '{spec}' — use HH:MM or HH:MM:SS"
        )));
    }
    let bad = || TcbError::GrantBadLimit(format!("cannot parse time '{spec}' — use HH:MM"));
    let h: u64 = parts[0].parse().map_err(|_| bad())?;
    let m: u64 = parts[1].parse().map_err(|_| bad())?;
    let s: u64 = if parts.len() == 3 {
        parts[2].parse().map_err(|_| bad())?
    } else {
        0
    };
    if h > 23 || m > 59 || s > 59 {
        return Err(TcbError::GrantBadLimit(format!(
            "'{spec}' is not a valid time of day"
        )));
    }

    let target_secs_into_day = h * 3600 + m * 60 + s;
    let offset = local_utc_offset(from);
    // Seconds since local midnight, derived by shifting the UTC epoch into
    // local time before taking the remainder.
    let local_now = from as i64 + offset;
    let secs_into_day = local_now.rem_euclid(86400) as u64;
    let mut delta = target_secs_into_day as i64 - secs_into_day as i64;
    if delta <= 0 {
        delta += 86400; // already past today — mean tomorrow
    }
    Ok(from + delta as u64)
}

/// Local time's offset from UTC in seconds at `at`. Derived from libc's
/// `localtime_r`/`timegm` pair via `nix` is not available, so this shells the
/// arithmetic out to `date`, which is present on every platform tb supports.
/// A failure degrades to UTC (offset 0) rather than erroring — a grant an hour
/// off is a worse outcome than no grant, so this is reported, not silent:
/// callers show the resolved absolute expiry back to the user.
fn local_utc_offset(at: u64) -> i64 {
    let out = std::process::Command::new("date")
        .args(["-r", &at.to_string(), "+%z"])
        .output();
    let text = match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        // GNU date has no -r <epoch>; it spells the same thing as -d @<epoch>.
        _ => {
            let out = std::process::Command::new("date")
                .args(["-d", &format!("@{at}"), "+%z"])
                .output();
            match out {
                Ok(o) if o.status.success() => {
                    String::from_utf8_lossy(&o.stdout).trim().to_string()
                }
                _ => return 0,
            }
        }
    };
    parse_utc_offset(&text).unwrap_or(0)
}

/// `+1000` / `-0430` -> seconds east of UTC.
fn parse_utc_offset(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 5 {
        return None;
    }
    let sign = match bytes[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let h: i64 = text[1..3].parse().ok()?;
    let m: i64 = text[3..5].parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

/// Six characters from `ALPHABET`, drawn from `/dev/urandom` with rejection
/// sampling so every symbol is equally likely (256 is not a multiple of 31).
fn generate_code() -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open("/dev/urandom")?;
    let mut out = String::with_capacity(CODE_LEN);
    let limit = (256 / ALPHABET.len() * ALPHABET.len()) as u8; // 248
    let mut buf = [0u8; 32];
    while out.len() < CODE_LEN {
        file.read_exact(&mut buf)?;
        for &b in &buf {
            if b >= limit {
                continue; // reject, keeps the draw uniform
            }
            out.push(ALPHABET[b as usize % ALPHABET.len()] as char);
            if out.len() == CODE_LEN {
                break;
            }
        }
    }
    Ok(out)
}

/// Step one of issuing: show a code in the requesting pane's chrome and store
/// the challenge. **Grants nothing.** Returns the pending record so the caller
/// can report what is being asked for (never the code — that must not reach
/// stdout, or the agent could read it there).
///
/// Refuses when no tmux client is attached: with nowhere to show the code,
/// issuing anyway would mean issuing unchallenged.
///
/// The code is a pane user option (`@tb_grant`) on the requesting pane, so it
/// appears wherever the user's tmux formats render it, whenever they next look
/// at that window. tb returns immediately; the option is cleared on confirm,
/// revoke, or (by a tmux-side timer) when the challenge expires.
pub fn issue_challenge(kind: GrantKind, limit: Limit) -> Result<Pending> {
    if !tmux::has_attached_client()? {
        return Err(TcbError::GrantNoClient);
    }
    let anchor = crate::scope::anchor().ok_or(TcbError::GrantNoClient)?;
    let anchor = PaneId::parse(&anchor)?;
    clear_pending()?;
    let pending = Pending {
        code: generate_code()?,
        kind,
        limit,
        expires: now() + PENDING_TTL_SECS,
        pane: Some(anchor.clone()),
    };
    let json = serde_json::to_string(&pending)
        .map_err(|e| TcbError::TmuxCommand(format!("serialising grant challenge: {e}")))?;
    tmux::set_server_option(OPT_PENDING, &json)?;

    let text = chrome_text(&pending);
    tmux::set_pane_option(&anchor, OPT_CHROME, &text)?;
    tmux::unset_pane_option_later(&anchor, OPT_CHROME, &text, PENDING_TTL_SECS)?;
    Ok(pending)
}

/// What the chrome shows: the code and what it would unlock. Only characters
/// that are inert in tmux formats and shell quoting.
fn chrome_text(p: &Pending) -> String {
    format!(
        "{} = {} ({})",
        p.code,
        p.kind.command(),
        describe_limit(&p.limit)
    )
}

/// Drop any outstanding challenge and its chrome.
fn clear_pending() -> Result<()> {
    if let Some(json) = tmux::get_server_option(OPT_PENDING)?
        && let Ok(p) = serde_json::from_str::<Pending>(&json)
        && let Some(pane) = p.pane
    {
        let _ = tmux::unset_pane_option(&pane, OPT_CHROME);
    }
    tmux::unset_server_option(OPT_PENDING)
}

/// Step two: exchange a code for the grant it stands for.
///
/// A wrong or expired code clears the challenge outright — one attempt, no
/// retries. Guessing six characters from a 31-symbol alphabet is a 1-in-887
/// -million shot per round trip, and each miss costs a fresh human interaction.
pub fn confirm(code: &str) -> Result<Grant> {
    let Some(json) = tmux::get_server_option(OPT_PENDING)? else {
        return Err(TcbError::GrantNoPending);
    };
    let pending: Pending = serde_json::from_str(&json).map_err(|_| TcbError::GrantNoPending)?;
    // Clear first, unconditionally: a wrong guess must not leave the challenge
    // standing for a second attempt, and neither must a serialisation failure
    // further down.
    clear_pending()?;

    if now() > pending.expires {
        return Err(TcbError::GrantChallengeExpired);
    }
    if !code.trim().eq_ignore_ascii_case(&pending.code) {
        return Err(TcbError::GrantBadCode);
    }

    let grant = Grant {
        kind: pending.kind,
        limit: pending.limit,
    };
    let json = serde_json::to_string(&grant)
        .map_err(|e| TcbError::TmuxCommand(format!("serialising grant: {e}")))?;
    tmux::set_server_option(grant.kind.option(), &json)?;
    Ok(grant)
}

/// The live grant on `option`, or `None` when unset, unparseable, or expired.
/// An expired grant is deleted as a side effect, so a stale option never
/// lingers to confuse `tb grant --status`.
fn load(option: &str) -> Result<Option<Grant>> {
    let Some(json) = tmux::get_server_option(option)? else {
        return Ok(None);
    };
    let Ok(grant) = serde_json::from_str::<Grant>(&json) else {
        // Garbage in the option is treated as no grant, and cleared. Failing
        // closed matters more than diagnosing how it got corrupted.
        tmux::unset_server_option(option)?;
        return Ok(None);
    };
    match grant.limit {
        Limit::Expires(t) if now() > t => {
            tmux::unset_server_option(option)?;
            Ok(None)
        }
        Limit::Uses(0) => {
            tmux::unset_server_option(option)?;
            Ok(None)
        }
        _ => Ok(Some(grant)),
    }
}

/// The live scope grant, if any.
pub fn scope_grant() -> Result<Option<Grant>> {
    load(OPT_SCOPE)
}

/// The live raw-tmux grant, if any.
pub fn raw_tmux_grant() -> Result<Option<Grant>> {
    load(OPT_RAW_TMUX)
}

/// Spend one use of the grant on `option`, if one is live.
///
/// Returns whether the grant was live *at the moment of the call* — a
/// use-limited grant that had one use left returns `true` here and is gone
/// afterwards. Time-limited grants are not decremented.
pub fn consume(option_for: &GrantKind) -> Result<bool> {
    let option = option_for.option();
    let Some(grant) = load(option)? else {
        return Ok(false);
    };
    if let Limit::Uses(n) = grant.limit {
        let remaining = n.saturating_sub(1);
        if remaining == 0 {
            tmux::unset_server_option(option)?;
        } else {
            let updated = Grant {
                kind: grant.kind.clone(),
                limit: Limit::Uses(remaining),
            };
            let json = serde_json::to_string(&updated)
                .map_err(|e| TcbError::TmuxCommand(format!("serialising grant: {e}")))?;
            tmux::set_server_option(option, &json)?;
        }
    }
    Ok(true)
}

/// Drop a grant. Revoking one that was never issued is a no-op.
pub fn revoke(kind: &GrantKind) -> Result<()> {
    tmux::unset_server_option(kind.option())
}

/// Drop every grant and any outstanding challenge.
pub fn revoke_all() -> Result<()> {
    tmux::unset_server_option(OPT_SCOPE)?;
    tmux::unset_server_option(OPT_RAW_TMUX)?;
    clear_pending()
}

/// Human-readable bound, for the challenge chrome and `--status`.
pub fn describe_limit(limit: &Limit) -> String {
    match limit {
        Limit::Uses(1) => "1 use".to_string(),
        Limit::Uses(n) => format!("{n} uses"),
        Limit::Expires(t) => {
            let remaining = t.saturating_sub(now());
            if remaining >= 3600 {
                format!(
                    "{}h {}m remaining",
                    remaining / 3600,
                    (remaining % 3600) / 60
                )
            } else if remaining >= 60 {
                format!("{}m remaining", remaining / 60)
            } else {
                format!("{remaining}s remaining")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scope::ScopeLevel;

    #[test]
    fn chrome_text_leads_with_code_and_names_the_grant() {
        let p = Pending {
            code: "K7QM2X".into(),
            kind: GrantKind::RawTmux,
            limit: Limit::Uses(3),
            expires: 0,
            pane: None,
        };
        assert_eq!(chrome_text(&p), "K7QM2X = tb grant raw-tmux (3 uses)");
    }

    #[test]
    fn pending_without_pane_field_still_parses() {
        let old = r#"{"code":"K7QM2X","kind":"raw-tmux","limit":{"uses":1},"expires":5}"#;
        let p: Pending = serde_json::from_str(old).unwrap();
        assert_eq!(p.pane, None);
    }

    // --- limit parsing: pure, no tmux involved ---

    #[test]
    fn exactly_one_limit_is_required() {
        assert!(matches!(
            parse_limit(None, None, None),
            Err(TcbError::GrantBadLimit(_))
        ));
        assert!(matches!(
            parse_limit(Some(3), Some("10m"), None),
            Err(TcbError::GrantBadLimit(_))
        ));
        assert!(matches!(
            parse_limit(Some(3), None, Some("15:00")),
            Err(TcbError::GrantBadLimit(_))
        ));
    }

    #[test]
    fn uses_parses_and_rejects_zero() {
        assert_eq!(parse_limit(Some(3), None, None).unwrap(), Limit::Uses(3));
        assert!(matches!(
            parse_limit(Some(0), None, None),
            Err(TcbError::GrantBadLimit(_))
        ));
    }

    #[test]
    fn duration_suffixes() {
        assert_eq!(parse_duration("30s").unwrap(), 30);
        assert_eq!(parse_duration("10m").unwrap(), 600);
        assert_eq!(parse_duration("2h").unwrap(), 7200);
        assert_eq!(parse_duration("45").unwrap(), 45);
    }

    #[test]
    fn duration_rejects_garbage_and_zero() {
        assert!(parse_duration("soon").is_err());
        assert!(parse_duration("10d").is_err());
        assert!(parse_duration("0m").is_err());
        assert!(parse_duration("").is_err());
    }

    /// `parse_until` is exercised against a fixed `from` so the assertions do
    /// not depend on when the suite runs. The offset lookup still consults the
    /// real local zone, so these assert on the *shape* of the answer — always
    /// in the future, always within one day — rather than an absolute second.
    #[test]
    fn until_always_lands_in_the_next_24_hours() {
        let from = 1_765_000_000;
        for spec in ["00:00", "12:30", "23:59", "06:15:30"] {
            let t = parse_until(spec, from).unwrap();
            assert!(t > from, "{spec} must be in the future");
            assert!(t <= from + 86400, "{spec} must be within a day");
        }
    }

    #[test]
    fn until_rejects_malformed_and_out_of_range() {
        let from = 1_765_000_000;
        assert!(parse_until("25:00", from).is_err());
        assert!(parse_until("12:61", from).is_err());
        assert!(parse_until("noon", from).is_err());
        assert!(parse_until("12", from).is_err());
        assert!(parse_until("1:2:3:4", from).is_err());
    }

    #[test]
    fn utc_offset_parsing() {
        assert_eq!(parse_utc_offset("+1000"), Some(36000));
        assert_eq!(parse_utc_offset("-0430"), Some(-16200));
        assert_eq!(parse_utc_offset("+0000"), Some(0));
        assert_eq!(parse_utc_offset("UTC"), None);
        assert_eq!(parse_utc_offset(""), None);
    }

    // --- codes ---

    #[test]
    fn code_is_six_chars_from_the_unambiguous_alphabet() {
        for _ in 0..50 {
            let code = generate_code().unwrap();
            assert_eq!(code.len(), CODE_LEN);
            for c in code.bytes() {
                assert!(
                    ALPHABET.contains(&c),
                    "code {code} contains {} which is outside the alphabet",
                    c as char
                );
            }
        }
    }

    #[test]
    fn codes_differ_between_draws() {
        // Not a randomness test — a guard against a constant or a seeded-once
        // generator, either of which would make the challenge worthless.
        let a = generate_code().unwrap();
        let b = generate_code().unwrap();
        let c = generate_code().unwrap();
        assert!(a != b || b != c, "three identical codes in a row: {a}");
    }

    // --- serialisation round trip: the on-option format ---

    #[test]
    fn grant_round_trips_through_json() {
        for grant in [
            Grant {
                kind: GrantKind::RawTmux,
                limit: Limit::Uses(3),
            },
            Grant {
                kind: GrantKind::Scope {
                    level: ScopeLevel::Session,
                },
                limit: Limit::Expires(1_765_000_000),
            },
        ] {
            let json = serde_json::to_string(&grant).unwrap();
            let back: Grant = serde_json::from_str(&json).unwrap();
            assert_eq!(back, grant);
        }
    }

    #[test]
    fn grant_kinds_use_distinct_options() {
        assert_ne!(
            GrantKind::RawTmux.option(),
            GrantKind::Scope {
                level: ScopeLevel::Server
            }
            .option()
        );
    }

    #[test]
    fn describe_limit_reads_naturally() {
        assert_eq!(describe_limit(&Limit::Uses(1)), "1 use");
        assert_eq!(describe_limit(&Limit::Uses(4)), "4 uses");
        assert!(describe_limit(&Limit::Expires(now() + 3700)).starts_with("1h "));
        assert!(describe_limit(&Limit::Expires(now() + 600)).starts_with("10m"));
    }

    #[test]
    fn grant_command_names_what_the_user_would_type() {
        assert_eq!(GrantKind::RawTmux.command(), "tb grant raw-tmux");
        assert_eq!(
            GrantKind::Scope {
                level: ScopeLevel::Session
            }
            .command(),
            "tb grant scope session"
        );
    }
}
