//! Look before you touch.
//!
//! Scope (`crate::scope`) bounds *which* panes are reachable. It says nothing
//! about whether the caller ever looked at one. Inside its own window an agent
//! could still `tb send deploy "…"` having never read that pane — which is
//! what "blind firing" means, and what this module stops.
//!
//! A write is admitted only when the caller holds an observation of the pane
//! that still describes it: a view (`crate::view`) captured under this
//! caller's own anchor, whose recorded screen equals the pane's screen right
//! now. That is compare-and-swap on the pane's screen. It turns "check the
//! pane first" from advice into a precondition.
//!
//! Two captures, ~120ms apart, do double duty: if they disagree the pane is
//! still moving and a write would land mid-render; if they agree but differ
//! from the view, the pane moved since the caller looked.
//!
//! **What this does not do.** It forces the pane's contents into the caller's
//! context immediately before the decision. It does not make the decision
//! good — a caller can look and still send the wrong thing. It removes "never
//! saw it", not "chose badly".

use crate::error::{Result, TcbError};
use crate::pane_id::PaneId;
use crate::view::{self, View};
use crate::{capture, delta, scope, tmux};
use std::time::Duration;

/// Gap between the two captures used to decide whether the pane is settled.
/// Long enough to catch a redrawing TUI or a scrolling build log, short
/// enough to sit in front of every write without being felt.
const SETTLE_GAP: Duration = Duration::from_millis(120);

/// How many lines each check captures. Matches `tb read`'s default so a
/// caller's `tb read` and the gate compare like with like — a gate reading
/// more lines than the caller did would fail on scrollback the caller was
/// never shown.
const CHECK_LINES: u32 = 50;

/// Why a write was admitted or refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The caller has looked, and nothing has changed since.
    Fresh,
    /// No view of this pane belongs to this caller.
    NeverLooked,
    /// The caller looked, but the pane has moved on. Carries the delta from
    /// what they saw to what is there now, so the refusal itself re-informs
    /// them rather than making them go and look again blind.
    Moved(String),
    /// The screen changed between two captures 120ms apart — something is
    /// still running or still drawing.
    Unstable,
}

/// Decide whether `pane` may be written to.
///
/// Captures twice around `SETTLE_GAP`, then compares against the caller's own
/// views. Never mutates anything: a refusal leaves the caller's views exactly
/// as they were, so re-reading is the only way forward.
pub fn check(pane: &PaneId) -> Result<Verdict> {
    let first = strip(tmux::capture_pane(pane, CHECK_LINES)?);
    std::thread::sleep(SETTLE_GAP);
    let second = strip(tmux::capture_pane(pane, CHECK_LINES)?);
    let settled = screens_match(&first, &second);

    // Order matters, and it is not the order the captures happen in.
    // `NeverLooked` outranks `Unstable` because `signal` deliberately admits
    // an unstable pane — reporting instability first would let a caller
    // C-c a pane it had never seen, simply because that pane happened to be
    // busy. "I have never looked at this" is true regardless of motion.
    let mine = mine_for(pane);
    if mine.is_empty() {
        return Ok(Verdict::NeverLooked);
    }

    // Below here the caller has looked at least once. A pane still in motion
    // cannot be compared against a still image, so instability is reported
    // rather than guessed at as drift.
    if !settled {
        return Ok(Verdict::Unstable);
    }

    // Exact (line-based) match first — the common case on a static layout.
    // Fall back to the reflow-tolerant compare so a pane the caller has looked
    // at, then merely resized/re-tiled under fleet churn, is still Fresh rather
    // than a false `Moved`. New output fails both, so this only forgives
    // re-layout, never new content.
    if mine
        .iter()
        .any(|v| screens_match(&v.screen, &second) || visible_content_matches(&v.screen, &second))
    {
        return Ok(Verdict::Fresh);
    }

    // `mine` is newest-first (see `view::load_all`), so this is the most
    // recent thing the caller actually saw.
    let seen = &mine[0].screen;
    Ok(Verdict::Moved(describe_move(seen, &second)))
}

/// The views of `pane` captured under this caller's anchor.
///
/// A view with no anchor (written before the field existed) belongs to nobody
/// and satisfies nothing — it degrades to "look again" rather than to a free
/// pass. Likewise, a caller with no anchor at all holds no views: it cannot
/// reach any pane under scope either, so this never costs a legitimate call.
fn mine_for(pane: &PaneId) -> Vec<View> {
    let Some(anchor) = scope::anchor() else {
        return Vec::new();
    };
    view::load_all(pane)
        .into_iter()
        .filter(|v| v.anchor.as_deref() == Some(anchor.as_str()))
        .collect()
}

/// Compare two screens ignoring trailing blank lines and per-line trailing
/// whitespace.
///
/// tmux pads captures to the pane width and height, and a pane that has done
/// nothing but move its cursor still yields byte-different captures. Treating
/// that as movement would refuse writes to an idle pane, which would make the
/// gate unusable and train callers to route around it.
fn screens_match(a: &str, b: &str) -> bool {
    normalise(a) == normalise(b)
}

/// Compare two screens ignoring *all* whitespace and line breaks, so a pure
/// re-layout of the same characters counts as unchanged.
///
/// A pane resize — a sibling pane added or removed, the window re-tiled —
/// rewraps the same text onto different lines: every line is byte-different,
/// yet no new program output has arrived and the caller who read before the
/// resize has still seen every visible character. `screens_match`, being
/// line-based, reports that as `Moved` and refuses the write, so ordinary fleet
/// layout churn trips the gate on panes the caller has genuinely looked at.
///
/// This looser compare admits the write when, and only when, the visible
/// characters are identical in order. New program output adds characters and
/// still fails it (so a fresh line, a scroll, or changed text is still
/// movement); only whitespace and wrapping may differ. It is used purely as a
/// fallback after `screens_match`, and only on an already-settled pane, so it
/// widens "has looked" from "same layout" to "same visible content" without
/// weakening the never-fire-blind guarantee.
fn visible_content_matches(a: &str, b: &str) -> bool {
    fn visible(s: &str) -> impl Iterator<Item = char> + '_ {
        s.chars().filter(|c| !c.is_whitespace())
    }
    visible(a).eq(visible(b))
}

fn normalise(s: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = s.lines().map(|l| l.trim_end()).collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// ANSI-strip a capture so it is comparable with a stored view, which is
/// always stored stripped.
fn strip(s: String) -> String {
    capture::strip_ansi(&s)
}

/// Render what changed between the screen the caller saw and the screen now.
/// Prefers the structured `delta` summary and falls back to a line diff when
/// the delta carries no detail.
fn describe_move(seen: &str, now: &str) -> String {
    let (kind, body) = delta::compute(seen, now).into_parts();
    if body.trim().is_empty() {
        capture::compute_diff(seen, now)
    } else {
        format!("{kind}: {body}")
    }
}

/// Turn a `Verdict` into the refusal a command should print, or `Ok(())` when
/// the write may proceed.
///
/// `display_name` is what the caller typed, so the message names the target
/// the way they addressed it.
pub fn guard(pane: &PaneId, display_name: &str) -> Result<()> {
    // Checked before freshness: a pane in a mode is unwritable however
    // recently the caller looked at it.
    let mode = tmux::tmux_cmd(&["display-message", "-t", pane.as_str(), "-p", "#{pane_mode}"])?;
    let mode = mode.trim();
    if !mode.is_empty() {
        return Err(TcbError::PaneInMode(
            display_name.to_string(),
            mode.to_string(),
        ));
    }
    match check(pane)? {
        Verdict::Fresh => Ok(()),
        Verdict::NeverLooked => Err(TcbError::NotLooked(display_name.to_string())),
        Verdict::Moved(delta) => Err(TcbError::ScreenMoved(display_name.to_string(), delta)),
        Verdict::Unstable => Err(TcbError::PaneUnsettled(display_name.to_string())),
    }
}

/// The view name commands maintain on the caller's behalf.
///
/// `read`/`send`/`watch` mint or take a `--as` name; `run`/`start`/`submit`/
/// `signal` take none, so without this a caller could `tb run` once and be
/// refused the second time for not having looked — when the first `run`
/// showed them the pane's final state in its own output. That refusal would
/// be theatre, and callers route around theatre.
const AUTO_VIEW: &str = "auto";

/// Record `screen` as an observation of `pane` by this caller.
///
/// Called after a write completes, with the screen that write left behind, so
/// the caller's next act is judged against what they were actually shown.
/// Best-effort: a failure here costs a redundant `tb read` later, so it must
/// never turn a successful write into an error.
pub fn record(pane: &PaneId, screen: &str) {
    let prior = view::load(pane, AUTO_VIEW);
    let _ = view::advance(pane, AUTO_VIEW, prior.as_ref(), screen, None);
}

/// Capture `pane` and record it. For writes whose own machinery does not
/// already hand back a final screen.
pub fn record_current(pane: &PaneId) {
    if let Ok(raw) = tmux::capture_pane(pane, CHECK_LINES) {
        record(pane, &strip(raw));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_screens_match() {
        assert!(screens_match("a\nb\n", "a\nb\n"));
    }

    #[test]
    fn trailing_blank_lines_are_not_movement() {
        // tmux pads a capture to the pane height. A shorter pane and a taller
        // one showing the same content must compare equal.
        assert!(screens_match("$ ls\nfoo\n", "$ ls\nfoo\n\n\n\n"));
    }

    #[test]
    fn trailing_whitespace_is_not_movement() {
        // tmux pads each line to the pane width.
        assert!(screens_match("$ ls   \nfoo  \n", "$ ls\nfoo\n"));
    }

    #[test]
    fn a_new_line_of_output_is_movement() {
        assert!(!screens_match("$ ls\n", "$ ls\nfoo\n"));
    }

    #[test]
    fn changed_text_is_movement() {
        assert!(!screens_match("$ deploy staging\n", "$ deploy prod\n"));
    }

    #[test]
    fn leading_blank_lines_are_movement() {
        // Only *trailing* padding is tmux's doing. A blank line appearing at
        // the top means the screen scrolled.
        assert!(!screens_match("a\nb\n", "\na\nb\n"));
    }

    #[test]
    fn resize_reflow_is_not_movement() {
        // A width change rewraps the same characters onto different lines.
        // Every line is byte-different, yet no new program output arrived and
        // the caller who read before the resize has still seen every visible
        // character — so the reflow-tolerant compare must treat it as
        // unchanged. `screens_match` (line-based) correctly does not.
        let before = "the quick brown fox jumps\nover the lazy dog\n";
        let after_narrow = "the quick brown\nfox jumps over\nthe lazy dog\n";
        assert!(!screens_match(before, after_narrow));
        assert!(visible_content_matches(before, after_narrow));
    }

    #[test]
    fn new_output_is_movement_even_under_reflow_compare() {
        // Reflow tolerance must not swallow genuinely new content: a new line
        // adds visible characters, so it is still movement.
        let before = "the quick brown fox\n";
        let after = "the quick\nbrown fox\nDONE\n";
        assert!(!visible_content_matches(before, after));
    }

    #[test]
    fn scrolling_is_movement_under_reflow_compare() {
        // A pane that scrolled by a line drops characters off the top and
        // gains them at the bottom — different visible content, still movement.
        let before = "line1\nline2\nline3\n";
        let after = "line2\nline3\nline4\n";
        assert!(!visible_content_matches(before, after));
    }

    #[test]
    fn describe_move_is_never_empty() {
        // The refusal re-informs the caller, so it must always carry
        // something to read — an empty delta would send them back blind.
        let out = describe_move("$ ls\n", "$ ls\nfoo\nbar\n");
        assert!(!out.trim().is_empty(), "got: {out:?}");
        assert!(out.contains("foo") || out.contains("bar"), "got: {out:?}");
    }

    #[test]
    fn verdicts_are_distinguishable() {
        // Each maps to a different refusal with a different remedy, so they
        // must not collapse into one another.
        assert_ne!(Verdict::Fresh, Verdict::NeverLooked);
        assert_ne!(Verdict::NeverLooked, Verdict::Unstable);
        assert_ne!(Verdict::Moved(String::new()), Verdict::Unstable);
    }
}
