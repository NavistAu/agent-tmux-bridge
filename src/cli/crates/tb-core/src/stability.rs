//! Volatile-line-tolerant stability predicate (tranche B, task 3).
//!
//! Tracks a rolling window of recent screen samples and classifies lines
//! that change on their own cadence (a spinner, an elapsed-time counter) as
//! volatile, excluding only *them* from the stability comparison. Everything
//! else must be reported to a caller; hiding content is tranche C's job —
//! see `docs/superpowers/specs/2026-08-09-tb-wait-and-deltas-design.md` §5.

use std::collections::{HashMap, HashSet, VecDeque};

/// Number of most-recent samples considered when classifying a line's
/// volatility.
const WINDOW: usize = 5;

/// A line is volatile once it changed across at least this many of the
/// transitions between consecutive samples in the window.
const VOLATILE_THRESHOLD: usize = 3;

/// How many rows `curr` has scrolled up relative to `prev`, or `None` when the
/// transition is not a scroll.
///
/// A scroll moves almost every row at once, so a per-row comparison sees
/// near-total churn and mistakes it for noise. We instead look for a shift `k`
/// where the rows of `curr` reappear `k` rows higher in `prev`. Only non-blank
/// rows count as evidence (a blank screen matches any shift), the shifted match
/// must beat the in-place match (so an edit to one row of a static screen is
/// not a scroll), and it must cover at least half of the non-blank rows.
fn scroll_shift(prev: &[String], curr: &[String]) -> Option<usize> {
    let nonblank = curr.iter().filter(|l| !l.trim().is_empty()).count();
    let score = |k: usize| -> usize {
        curr.iter()
            .zip(prev.iter().skip(k))
            .filter(|(c, p)| !c.trim().is_empty() && c == p)
            .count()
    };
    let in_place = score(0);
    (1..prev.len())
        .map(|k| (k, score(k)))
        .filter(|&(_, m)| m >= 2 && m > in_place && m * 2 >= nonblank)
        .max_by_key(|&(k, m)| (m, std::cmp::Reverse(k)))
        .map(|(k, _)| k)
}

/// Rolling sample history used to judge whether a pane's screen has
/// settled.
pub struct Stability {
    samples: VecDeque<Vec<String>>,
}

impl Stability {
    pub fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(WINDOW),
        }
    }

    /// Record a new sample, dropping the oldest once the window is full.
    pub fn push(&mut self, screen: &str) {
        let lines: Vec<String> = screen.lines().map(str::to_string).collect();
        if self.samples.len() == WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back(lines);
    }

    /// Line indices that changed in at least `VOLATILE_THRESHOLD` of the
    /// transitions between consecutive samples currently in the window.
    /// `pub(crate)`: `submit.rs` reuses this after its own settle loop to
    /// tell a genuine content change (evidence of a submit) apart from
    /// churn on an unrelated animated line.
    pub(crate) fn volatile_lines(&self) -> HashSet<usize> {
        let mut change_counts: HashMap<usize, usize> = HashMap::new();
        let mut prev: Option<&Vec<String>> = None;
        for sample in &self.samples {
            if let Some(p) = prev
                && scroll_shift(p, sample).is_none()
            {
                let max_len = p.len().max(sample.len());
                for i in 0..max_len {
                    if p.get(i) != sample.get(i) {
                        *change_counts.entry(i).or_insert(0) += 1;
                    }
                }
            }
            prev = Some(sample);
        }
        change_counts
            .into_iter()
            .filter(|&(_, count)| count >= VOLATILE_THRESHOLD)
            .map(|(i, _)| i)
            .collect()
    }

    /// True once at least 2 samples exist and, ignoring volatile lines, the
    /// two most recent samples are identical and the last transition was not a
    /// scroll.
    pub fn is_stable(&self) -> bool {
        if self.samples.len() < 2 {
            return false;
        }
        let volatile = self.volatile_lines();
        let last = &self.samples[self.samples.len() - 1];
        let prev = &self.samples[self.samples.len() - 2];
        // Content that scrolled between the last two samples is a change, not
        // per-row noise; the volatile-row tolerance must not excuse it.
        if scroll_shift(prev, last).is_some() {
            return false;
        }
        let max_len = last.len().max(prev.len());
        for i in 0..max_len {
            if volatile.contains(&i) {
                continue;
            }
            if last.get(i) != prev.get(i) {
                return false;
            }
        }
        true
    }
}

impl Default for Stability {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta;

    #[test]
    fn spinner_line_is_classified_volatile() {
        let mut s = Stability::new();
        // Line 0 changes every sample (spinner); line 1 is static.
        s.push("spin 0\nsteady");
        s.push("spin 1\nsteady");
        s.push("spin 2\nsteady");
        s.push("spin 3\nsteady");
        s.push("spin 4\nsteady");
        assert!(
            s.is_stable(),
            "spinner line must be excluded from the predicate"
        );
    }

    /// A `rows`-high window onto numbered output, starting at line `top`:
    /// what capture-pane returns while a command streams lines.
    fn window(top: usize, rows: usize) -> String {
        (top..top + rows)
            .map(|n| format!("output line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn continuously_scrolling_pane_is_not_stable() {
        let mut s = Stability::new();
        // One new line per sample: every row shifts up by one each time.
        for top in 0..8 {
            s.push(&window(top, 10));
        }
        assert!(
            !s.is_stable(),
            "a pane whose content scrolls every sample is busy, not settled"
        );
    }

    #[test]
    fn fast_scroll_of_several_lines_per_sample_is_not_stable() {
        let mut s = Stability::new();
        for top in (0..40).step_by(3) {
            s.push(&window(top, 12));
        }
        assert!(!s.is_stable(), "a 3-line scroll step is still a change");
    }

    #[test]
    fn scroll_that_has_stopped_is_stable() {
        let mut s = Stability::new();
        for top in 0..4 {
            s.push(&window(top, 10));
        }
        s.push(&window(3, 10));
        s.push(&window(3, 10));
        assert!(
            s.is_stable(),
            "once output stops scrolling and the screen holds still it is settled"
        );
    }

    #[test]
    fn scroll_does_not_poison_volatility_of_unrelated_lines() {
        let mut s = Stability::new();
        for top in 0..5 {
            s.push(&window(top, 10));
        }
        // Scroll transitions are changes in their own right; they must not be
        // counted as per-line churn that later hides a real edit.
        assert!(
            s.volatile_lines().is_empty(),
            "pure scroll must not mark rows volatile: {:?}",
            s.volatile_lines()
        );
    }

    #[test]
    fn spinner_on_a_mostly_blank_screen_is_not_mistaken_for_a_scroll() {
        let mut s = Stability::new();
        for n in 0..6 {
            s.push(&format!("$ build\nspin {n}\n\n\n\n\n"));
        }
        assert!(s.is_stable(), "a spinner is tolerated, not read as scroll");
    }

    #[test]
    fn single_row_edit_on_a_repetitive_screen_is_not_a_scroll() {
        let a = "--\n--\n--\nstatus: running\n--\n--";
        let b = "--\n--\n--\nstatus: failed\n--\n--";
        assert_eq!(scroll_shift(&lines(a), &lines(b)), None);
    }

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    #[test]
    fn real_content_change_is_not_stable() {
        let mut s = Stability::new();
        s.push("line one\nline two");
        s.push("line one\nline TWO CHANGED");
        assert!(
            !s.is_stable(),
            "a one-off change to a static line must not be stable"
        );
    }

    #[test]
    fn all_static_is_stable() {
        let mut s = Stability::new();
        s.push("same\ncontent");
        s.push("same\ncontent");
        s.push("same\ncontent");
        assert!(s.is_stable());
    }

    #[test]
    fn insufficient_samples_is_not_stable() {
        let mut s = Stability::new();
        assert!(!s.is_stable(), "zero samples must not be stable");
        s.push("only one sample");
        assert!(!s.is_stable(), "one sample must not be stable");
    }

    #[test]
    fn volatile_line_still_appears_in_delta() {
        let mut s = Stability::new();
        let samples = [
            "spin 0\nsteady",
            "spin 1\nsteady",
            "spin 2\nsteady",
            "spin 3\nsteady",
            "spin 4\nsteady",
        ];
        for sample in samples {
            s.push(sample);
        }
        assert!(
            s.is_stable(),
            "predicate must classify the spinner as stable"
        );

        // The predicate excludes the spinner line only from *its own*
        // comparison. The delta the caller actually receives must still
        // contain that line's changed content.
        let old = samples[0];
        let new = samples[samples.len() - 1];
        let output = match delta::compute(old, new) {
            delta::Delta::Append(s) => s,
            delta::Delta::Diff(s) => s,
            delta::Delta::None => panic!("spinner line differs; delta must not be None"),
        };
        assert!(
            output.contains("spin 4"),
            "volatile line's new content must survive into the delta: {output}"
        );
    }
}
