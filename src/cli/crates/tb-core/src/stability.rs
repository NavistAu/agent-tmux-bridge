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
            if let Some(p) = prev {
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
    /// two most recent samples are identical.
    pub fn is_stable(&self) -> bool {
        if self.samples.len() < 2 {
            return false;
        }
        let volatile = self.volatile_lines();
        let last = &self.samples[self.samples.len() - 1];
        let prev = &self.samples[self.samples.len() - 2];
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
