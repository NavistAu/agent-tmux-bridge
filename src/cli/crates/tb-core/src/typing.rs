//! Human-typing emulation for `tb send --human`.
//!
//! Ported from the old shell tool's `human_type` (`tmux-exec`, tuned values
//! from its `config`): one keystroke per character, each followed by
//! `base + rand(0..jitter)` ms, with an extra `base / 2` ms after a space.
//! The schedule is pure; only [`type_text`] sleeps and sends keys.

use std::time::Duration;

use crate::error::Result;
use crate::pane_id::PaneId;
use crate::tmux;

/// Typing speed, calibrated for a roughly 120-180 WPM typist at `Fast`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    Fast,
    Normal,
    Slow,
}

impl Speed {
    pub fn parse(s: &str) -> Option<Speed> {
        match s {
            "fast" => Some(Speed::Fast),
            "normal" => Some(Speed::Normal),
            "slow" => Some(Speed::Slow),
            _ => None,
        }
    }

    /// `(base, jitter)` in milliseconds.
    pub fn timing(self) -> (u64, u64) {
        match self {
            Speed::Fast => (30, 40),
            Speed::Normal => (55, 50),
            Speed::Slow => (110, 100),
        }
    }
}

/// Delay after typing `ch`. `roll` is any random number; it is reduced into
/// the jitter range, so the result is in `base..base + jitter` (plus
/// `base / 2` after a space).
pub fn delay_after(ch: char, speed: Speed, roll: u64) -> Duration {
    let (base, jitter) = speed.timing();
    let mut ms = base + roll % jitter;
    if ch == ' ' {
        ms += base / 2;
    }
    Duration::from_millis(ms)
}

/// Pause between the last character and Enter: 150..350 ms.
pub fn enter_pause(roll: u64) -> Duration {
    Duration::from_millis(150 + roll % 200)
}

/// xorshift64 seeded from the clock and pid; jitter needs no quality.
pub struct Jitter(u64);

impl Jitter {
    pub fn new() -> Jitter {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        Jitter((nanos ^ ((std::process::id() as u64) << 32)) | 1)
    }

    pub fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

impl Default for Jitter {
    fn default() -> Self {
        Self::new()
    }
}

/// Type `text` into `pane` one character at a time with human-like delays.
pub fn type_text(pane: &PaneId, text: &str, speed: Speed, jitter: &mut Jitter) -> Result<()> {
    let mut buf = [0u8; 4];
    for ch in text.chars() {
        tmux::send_keys(pane, ch.encode_utf8(&mut buf), true)?;
        std::thread::sleep(delay_after(ch, speed, jitter.roll()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEEDS: [(Speed, u64, u64); 3] = [
        (Speed::Fast, 30, 40),
        (Speed::Normal, 55, 50),
        (Speed::Slow, 110, 100),
    ];

    #[test]
    fn delay_stays_within_base_and_jitter() {
        for (speed, base, jitter) in SPEEDS {
            for roll in 0..1000 {
                let ms = delay_after('a', speed, roll).as_millis() as u64;
                assert!(
                    (base..base + jitter).contains(&ms),
                    "{speed:?} roll {roll}: {ms}"
                );
            }
        }
    }

    #[test]
    fn delay_extremes_are_base_and_base_plus_jitter_minus_one() {
        for (speed, base, jitter) in SPEEDS {
            assert_eq!(delay_after('x', speed, 0), Duration::from_millis(base));
            assert_eq!(
                delay_after('x', speed, jitter - 1),
                Duration::from_millis(base + jitter - 1)
            );
        }
    }

    #[test]
    fn space_adds_half_base() {
        for (speed, base, _) in SPEEDS {
            assert_eq!(
                delay_after(' ', speed, 0),
                Duration::from_millis(base + base / 2)
            );
        }
    }

    #[test]
    fn speeds_are_ordered() {
        let d = |s| delay_after('a', s, 0);
        assert!(d(Speed::Fast) < d(Speed::Normal) && d(Speed::Normal) < d(Speed::Slow));
    }

    #[test]
    fn enter_pause_is_150_to_350_ms() {
        assert_eq!(enter_pause(0), Duration::from_millis(150));
        assert_eq!(enter_pause(199), Duration::from_millis(349));
        assert_eq!(enter_pause(200), Duration::from_millis(150));
    }

    #[test]
    fn parse_accepts_only_known_speeds() {
        assert_eq!(Speed::parse("fast"), Some(Speed::Fast));
        assert_eq!(Speed::parse("normal"), Some(Speed::Normal));
        assert_eq!(Speed::parse("slow"), Some(Speed::Slow));
        assert_eq!(Speed::parse("ludicrous"), None);
    }

    #[test]
    fn jitter_varies() {
        let mut j = Jitter::new();
        let a = j.roll();
        assert_ne!(a, j.roll());
    }
}
