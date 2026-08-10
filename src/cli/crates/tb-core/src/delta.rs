//! Screen delta selection (tranche B, task 2).
//!
//! Chooses between three representations of "what changed" between a
//! caller's stored view and a fresh capture: nothing, an appended tail, or a
//! unified diff. The rules are exact — see
//! `docs/superpowers/specs/2026-08-09-tb-wait-and-deltas-design.md` §3.

use crate::capture::compute_diff;

/// The chosen representation of what changed between `old` and `new`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    /// `new == old`. No content.
    None,
    /// `new` is `old` scrolled by some amount; this is the newly revealed
    /// tail.
    Append(String),
    /// No scroll relationship found; a unified diff between `old` and `new`.
    Diff(String),
}

/// Compute the delta from `old` (the caller's stored view) to `new` (a
/// fresh capture).
///
/// Rules, in order:
/// 1. `new == old` → `Delta::None`, checked first so the append search below
///    never gets a chance to report a misleading zero-length append at
///    `k == 0`.
/// 2. `old` empty → all of `new` is content → `Delta::Append`.
/// 3. Otherwise search `k` over `0..old.len()` (lines, half-open, exclusive
///    upper bound — `k == old.len()` would vacuously match two empty slices
///    and declare the whole screen new, so it is excluded), ascending (the
///    first match is the least scroll, retaining the most overlap). For
///    each `k`, `overlap = old.len() - k`; skip if `overlap > new.len()`
///    (the slice `new[..overlap]` would not exist) before comparing
///    `old[k..] == new[..overlap]`.
/// 4. First match → `Delta::Append(new[overlap..])`.
/// 5. No match → `Delta::Diff` via `compute_diff`.
pub fn compute(old: &str, new: &str) -> Delta {
    if new == old {
        return Delta::None;
    }
    if old.is_empty() {
        return Delta::Append(new.to_string());
    }

    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();

    for k in 0..old_lines.len() {
        let overlap = old_lines.len() - k;
        if overlap > new_lines.len() {
            continue;
        }
        if old_lines[k..] == new_lines[..overlap] {
            return Delta::Append(new_lines[overlap..].join("\n"));
        }
    }

    Delta::Diff(compute_diff(old, new))
}

impl Delta {
    /// The `delta=<label>` string and content body used across `read`,
    /// `send`, and `watch`'s responses (spec §4a): `("none", "")`,
    /// `("append", <tail>)`, or `("diff", <unified diff>)`.
    pub fn into_parts(self) -> (&'static str, String) {
        match self {
            Delta::None => ("none", String::new()),
            Delta::Append(s) => ("append", s),
            Delta::Diff(s) => ("diff", s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_screens_are_none() {
        let s = "a\nb\nc";
        assert_eq!(compute(s, s), Delta::None);
        // Specifically not a zero-length append under a misleading label.
        assert_ne!(compute(s, s), Delta::Append(String::new()));
    }

    #[test]
    fn pure_append_detected() {
        let old = "a\nb\nc";
        let new = "a\nb\nc\nd\ne";
        assert_eq!(compute(old, new), Delta::Append("d\ne".to_string()));
    }

    #[test]
    fn scroll_by_one_line_detected() {
        let old = "a\nb\nc";
        let new = "b\nc\nd";
        assert_eq!(compute(old, new), Delta::Append("d".to_string()));
    }

    #[test]
    fn scroll_by_many_lines_detected() {
        let old = "a\nb\nc\nd\ne";
        let new = "d\ne\nf\ng";
        assert_eq!(compute(old, new), Delta::Append("f\ng".to_string()));
    }

    #[test]
    fn empty_baseline_returns_all_content_as_append() {
        let new = "x\ny\nz";
        assert_eq!(compute("", new), Delta::Append(new.to_string()));
    }

    #[test]
    fn no_common_region_falls_back_to_diff() {
        let old = "a\nb\nc";
        let new = "x\ny\nz";
        assert!(matches!(compute(old, new), Delta::Diff(_)));
    }

    #[test]
    fn new_shorter_than_every_overlap_falls_back_to_diff_without_panic() {
        let old = "a\nb\nc\nd\ne";
        let new = "z";
        // Must not panic on out-of-bounds slicing.
        assert!(matches!(compute(old, new), Delta::Diff(_)));
    }

    #[test]
    fn into_parts_labels_match_variant() {
        assert_eq!(Delta::None.into_parts(), ("none", String::new()));
        assert_eq!(
            Delta::Append("x".to_string()).into_parts(),
            ("append", "x".to_string())
        );
        assert_eq!(
            Delta::Diff("x".to_string()).into_parts(),
            ("diff", "x".to_string())
        );
    }

    #[test]
    fn full_replacement_never_reports_append_of_whole_screen() {
        // Regression guard: excluding k == old.len() from the search range
        // must prevent the vacuous "two empty slices match" case that would
        // otherwise declare all of `new` a scroll-in append.
        let old = "unrelated one\nunrelated two\nunrelated three";
        let new = "totally different\ncontent here\nno overlap at all";
        match compute(old, new) {
            Delta::Diff(_) => {}
            other => panic!("full replacement must fall back to Diff, got {other:?}"),
        }
    }
}
