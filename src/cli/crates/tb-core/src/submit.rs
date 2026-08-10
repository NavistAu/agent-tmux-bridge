//! Submit verification (tranche F).
//!
//! `tb send` transmits literal text then Enter, but some TUIs (verified
//! live against the ratatui-based OpenAI Codex CLI) treat an Enter that
//! arrives immediately after a burst of text as a pasted newline rather
//! than a submit keystroke — the text sits unconfirmed in the input box
//! while `tb send` reports `status=sent`. `submit` closes that gap: it
//! transmits Enter, waits for the pane to settle, and checks whether the
//! text that was pending is still sitting where it was.
//!
//! See `docs/superpowers/specs/2026-08-11-tb-submit-design.md` for the full
//! design and the live bug report.
//!
//! One implementation of the check lives here. `tb submit` (`commands::
//! submit::run`) and `tb send`'s composed Enter step (`commands::send::
//! run`) both call [`submit_pane`] rather than each judging the outcome
//! themselves.

use crate::capture::{CAPTURE_DEPTH, strip_ansi};
use crate::error::{Result, TcbError};
use crate::pane_id::PaneId;
use crate::stability::Stability;
use crate::tmux;
use crate::view;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// How long the screen must hold steady (tolerating volatile/animated
/// lines — see `stability.rs`) before `submit` treats it as settled and
/// captures the screen it judges against. Matches `tb watch`'s own
/// `--idle` default: the same "quiet enough to trust" threshold already
/// exercised against an animated pane by the docker suite's `tb watch
/// --idle 500` tests.
const SETTLE_IDLE_MS: u64 = 500;

/// Sampling cadence while waiting to settle, matching
/// `capture::wait_for_stabilization`/`capture::watch_pane`.
const SAMPLE_MS: u64 = 50;

/// The tri-state outcome of a submit check. Never collapsed to a bool:
/// "cannot tell" is a real, reportable outcome distinct from both
/// `Submitted` and `NotSubmitted` — see the module doc and spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitStatus {
    /// The pending text is no longer at the position it occupied in the
    /// baseline screen.
    Submitted,
    /// The pending text is still at the same position.
    NotSubmitted,
    /// Cannot tell: there was no pending text to look for, or the baseline
    /// never contained it at a locatable position.
    Unclear,
}

impl SubmitStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SubmitStatus::Submitted => "submitted",
            SubmitStatus::NotSubmitted => "not_submitted",
            SubmitStatus::Unclear => "unclear",
        }
    }
}

/// Result of [`submit_pane`]: the judged outcome, the baseline it judged
/// against (the view's stored screen before Enter was sent — callers use
/// this to compute their own `delta`, the same way `read`/`watch` do), and
/// the settled screen captured after Enter.
pub struct SubmitOutcome {
    pub status: SubmitStatus,
    pub baseline: String,
    pub screen: String,
}

/// Sample `pane` every `SAMPLE_MS`, seeding the comparison window with
/// `seed` (whatever the pane looked like right before this call — the
/// screen before Enter, or the screen before the just-transmitted text),
/// until the screen has held steady — ignoring lines `stability.rs`
/// classifies as volatile/animated — for `SETTLE_IDLE_MS`. Returns the
/// settled capture plus the volatile-line set accumulated while waiting,
/// for callers that need to judge against it (`submit_pane`, below).
///
/// One implementation, two callers: `submit_pane` uses it to wait for a
/// pane to react to Enter, and `commands::send::run` uses it to wait for a
/// pane to finish *rendering the text it just transmitted* before capturing
/// the baseline `submit` will later judge against. Both are the same
/// problem — capturing on the instant right after a transmit races
/// whatever the pane hasn't drawn yet — so both get the same fix rather
/// than a fixed sleep in one spot and real settling in the other.
///
/// Because reaching the idle threshold requires observing continuous
/// stability for a full `SETTLE_IDLE_MS`, this unconditionally takes at
/// least that long, regardless of how quickly the pane's content actually
/// settles — which is exactly what also makes it double as the gap a
/// following Enter needs to avoid landing inside the same input burst as
/// the text (see `commands::send`'s doc comment and the design spec for why
/// a fixed `sleep` was replaced by this).
pub fn settle(pane: &PaneId, seed: &str, timeout: Duration) -> Result<(String, HashSet<usize>)> {
    let start = Instant::now();
    let mut stability = Stability::new();
    stability.push(seed);
    let mut current = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
    stability.push(&current);
    let mut stable_since: Option<Instant> = None;

    loop {
        if stability.is_stable() {
            let since = *stable_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_millis(SETTLE_IDLE_MS) {
                return Ok((current, stability.volatile_lines()));
            }
        } else {
            stable_since = None;
        }
        if start.elapsed() > timeout {
            return Err(TcbError::Timeout(timeout.as_secs()));
        }
        if !tmux::pane_exists(pane)? {
            return Err(TcbError::CaptureError("pane died while settling".into()));
        }
        std::thread::sleep(Duration::from_millis(SAMPLE_MS));
        current = strip_ansi(&tmux::capture_pane(pane, CAPTURE_DEPTH)?);
        stability.push(&current);
    }
}

/// Transmit Enter to `pane`, wait for the screen to settle, and judge
/// whether the view's stored `pending_text` was submitted.
///
/// Loads `view_name`'s stored `View` (if any) for `pane`: its `screen` is
/// the baseline judged against, and its `pending_text` is what to look
/// for — both `None` when the view has never been established (a bare `tb
/// submit` with no prior `send`), which judges to `SubmitStatus::Unclear`
/// (spec: "no pending_text to look for" is one of the two enumerated
/// `Unclear` causes).
///
/// On success, persists the settled screen as the view's new baseline via
/// `view::advance`, with `pending_text` cleared to `None` — the pending
/// text has now been judged one way or the other, so there is nothing left
/// pending for a later `submit` call to re-check. On error (timeout, dead
/// pane), the view is left untouched, matching `watch`'s own timeout
/// contract, so a retry still judges against the right baseline.
///
/// Does not auto-retry: this sends Enter exactly once. Re-sending it to a
/// TUI that did submit could fire a second, empty prompt.
pub fn submit_pane(pane: &PaneId, view_name: &str, timeout: Duration) -> Result<SubmitOutcome> {
    let stored = view::load(pane, view_name);
    let baseline = stored
        .as_ref()
        .map(|v| v.screen.clone())
        .unwrap_or_default();
    let pending_text = stored.as_ref().and_then(|v| v.pending_text.clone());

    tmux::send_enter(pane)?;
    let (current, volatile_lines) = settle(pane, &baseline, timeout)?;

    let status = judge(
        &baseline,
        pending_text.as_deref(),
        &current,
        &volatile_lines,
    );

    view::advance(pane, view_name, stored.as_ref(), &current, None)?;

    Ok(SubmitOutcome {
        status,
        baseline,
        screen: current,
    })
}

/// Pure judgement, unit-testable without tmux.
///
/// Locates the line in `baseline` that contains `pending`. Two ways that
/// can resolve to `Submitted`, and one way it resolves to `NotSubmitted`:
///
/// 1. `new` no longer has `pending` on that same line at all — it was
///    edited, cleared, or scrolled away. Immediate `Submitted`: the text is
///    definitively gone from where it was.
/// 2. `pending`'s line is unchanged, but some line *after* it changed
///    (ignoring `volatile_lines`) — `Submitted`. This is the common shell
///    case: a `capture-pane` buffer for a pane that hasn't filled its
///    viewport is blank-padded to a fixed height, and pressing Enter does
///    not move the just-committed line at all — the command's output and
///    the next prompt fill the *already-blank lines below it* in place.
///    The committed line's own position is therefore never evidence by
///    itself; forward progress happening below it is.
/// 3. Neither: `pending`'s line is unchanged and nothing after it changed
///    either (apart from `volatile_lines`, which — the same as before
///    `pending`'s own line — is deliberately not evidence either way,
///    since a spinner ticking is a change but not a submit). `NotSubmitted`
///    — a stuck TUI input box redraws with the text unchanged and nothing
///    new appears anywhere past it, which is exactly this case.
///
/// `Unclear`: no `pending_text` at all, an empty string (both mean "nothing
/// to look for"), or `baseline` never contained it on any line (no position
/// to check).
fn judge(
    baseline: &str,
    pending_text: Option<&str>,
    new: &str,
    volatile_lines: &HashSet<usize>,
) -> SubmitStatus {
    let Some(pending) = pending_text else {
        return SubmitStatus::Unclear;
    };
    if pending.is_empty() {
        return SubmitStatus::Unclear;
    }
    let baseline_lines: Vec<&str> = baseline.lines().collect();
    let Some(pos) = baseline_lines.iter().position(|l| l.contains(pending)) else {
        return SubmitStatus::Unclear;
    };

    let new_lines: Vec<&str> = new.lines().collect();
    let still_at_pos = new_lines.get(pos).is_some_and(|l| l.contains(pending));
    if !still_at_pos {
        return SubmitStatus::Submitted;
    }

    let max_len = baseline_lines.len().max(new_lines.len());
    for i in (pos + 1)..max_len {
        if volatile_lines.contains(&i) {
            continue;
        }
        if baseline_lines.get(i) != new_lines.get(i) {
            return SubmitStatus::Submitted;
        }
    }

    SubmitStatus::NotSubmitted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_volatile() -> HashSet<usize> {
        HashSet::new()
    }

    #[test]
    fn no_pending_text_is_unclear() {
        assert_eq!(
            judge("$ echo hi", None, "$ echo hi\nhi", &no_volatile()),
            SubmitStatus::Unclear
        );
    }

    #[test]
    fn empty_pending_text_is_unclear() {
        assert_eq!(
            judge("$ echo hi", Some(""), "$ echo hi\nhi", &no_volatile()),
            SubmitStatus::Unclear
        );
    }

    #[test]
    fn pending_text_not_found_in_baseline_is_unclear() {
        assert_eq!(
            judge("$ ", Some("echo hi"), "$ echo hi\nhi", &no_volatile()),
            SubmitStatus::Unclear
        );
    }

    /// Nothing at all changed (aside from an animated line strictly
    /// *before* the pending line, which must never count as evidence
    /// either way) — the genuinely-stuck case: `NotSubmitted`.
    #[test]
    fn nothing_changed_is_not_submitted() {
        let baseline = "spin 0\n$ echo hi\n\n\n";
        let new = "spin 7\n$ echo hi\n\n\n";
        assert_eq!(
            judge(baseline, Some("echo hi"), new, &no_volatile()),
            SubmitStatus::NotSubmitted,
            "an animated line elsewhere must not be mistaken for a submit"
        );
    }

    /// The real shape a shell pane produces (reproduced live in the docker
    /// suite): `capture-pane` returns a fixed-height, blank-padded buffer.
    /// Pressing Enter does not move the just-committed line at all — the
    /// command's output and the next prompt fill the already-blank lines
    /// *below* it. The committed line's own position is never evidence by
    /// itself; forward progress below it is.
    #[test]
    fn unchanged_pending_line_but_new_content_below_is_submitted() {
        let baseline = "$ echo hi\n\n\n";
        let new = "$ echo hi\nhi\n$ \n";
        assert_eq!(
            judge(baseline, Some("echo hi"), new, &no_volatile()),
            SubmitStatus::Submitted,
            "new content appearing below the committed line is a real submit, \
             even though the committed line itself never moved"
        );
    }

    /// A volatile line *after* the pending line (a status bar/spinner below
    /// an input box) must not by itself read as forward progress.
    #[test]
    fn volatile_change_after_pending_line_is_not_submitted() {
        let baseline = "$ echo hi\nspin 0\n";
        let new = "$ echo hi\nspin 7\n";
        let mut volatile = HashSet::new();
        volatile.insert(1); // the spinner's line index
        assert_eq!(
            judge(baseline, Some("echo hi"), new, &volatile),
            SubmitStatus::NotSubmitted,
            "a volatile line changing below the pending line is not forward \
             progress by itself"
        );
    }

    #[test]
    fn text_gone_from_its_position_is_submitted() {
        let baseline = "spin 0\n$ echo hi";
        let new = "spin 7\n$ hi\nhi";
        assert_eq!(
            judge(baseline, Some("echo hi"), new, &no_volatile()),
            SubmitStatus::Submitted,
            "the pending line itself changing is direct evidence of a submit"
        );
    }

    /// The two tests above (`nothing_changed_is_not_submitted` and
    /// `unchanged_pending_line_but_new_content_below_is_submitted`) share
    /// an identical, unrelated animated line before the pending text and
    /// differ only in whether real content appeared afterward — directly
    /// proving the judge distinguishes a genuinely failed submit from a
    /// genuine one regardless of unrelated animation.
    #[test]
    fn animation_before_pending_line_never_changes_the_verdict() {
        let baseline = "spin 42\n$ echo TOKEN\n\n";
        let still_pending = "spin 99\n$ echo TOKEN\n\n";
        let submitted = "spin 99\n$ echo TOKEN\nTOKEN\n";

        assert_eq!(
            judge(baseline, Some("echo TOKEN"), still_pending, &no_volatile()),
            SubmitStatus::NotSubmitted
        );
        assert_eq!(
            judge(baseline, Some("echo TOKEN"), submitted, &no_volatile()),
            SubmitStatus::Submitted
        );
    }
}
