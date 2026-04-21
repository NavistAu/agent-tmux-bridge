use crate::error::{Result, TcbError};
use serde::{Deserialize, Serialize};

/// A stable tmux pane identifier in `%N` form.
///
/// `%N` IDs are assigned by tmux from a monotonically-increasing counter.
/// They are unique for the lifetime of a tmux server and never reused.
/// They do NOT survive tmux server restart (the counter resets).
///
/// This type is the canonical identity of a pane inside tb. All persisted
/// or cross-process pane references MUST be `PaneId`, never a
/// `session:window.pane` coordinate (which can be invalidated by window
/// renumbering, pane reordering, or move-pane).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaneId(String);

impl PaneId {
    /// Parse a string as a `%N` pane id. Returns `PaneNotFound` on invalid input.
    pub fn parse(s: &str) -> Result<Self> {
        let trimmed = s.trim();
        if !trimmed.starts_with('%')
            || trimmed.len() < 2
            || !trimmed[1..].chars().all(|c| c.is_ascii_digit())
        {
            return Err(TcbError::PaneNotFound(format!(
                "invalid pane id '{s}' — expected %N form"
            )));
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for PaneId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid() {
        assert_eq!(PaneId::parse("%0").unwrap().as_str(), "%0");
        assert_eq!(PaneId::parse("%29").unwrap().as_str(), "%29");
        assert_eq!(PaneId::parse("%12345").unwrap().as_str(), "%12345");
    }

    #[test]
    fn parse_trims_whitespace() {
        assert_eq!(PaneId::parse(" %29\n").unwrap().as_str(), "%29");
    }

    #[test]
    fn parse_rejects_missing_percent() {
        assert!(PaneId::parse("29").is_err());
        assert!(PaneId::parse("main:0.1").is_err());
    }

    #[test]
    fn parse_rejects_empty() {
        assert!(PaneId::parse("").is_err());
        assert!(PaneId::parse("%").is_err());
    }

    #[test]
    fn parse_rejects_non_digits() {
        assert!(PaneId::parse("%abc").is_err());
        assert!(PaneId::parse("%29x").is_err());
        assert!(PaneId::parse("%2.9").is_err());
    }

    #[test]
    fn serde_transparent() {
        let id = PaneId::parse("%29").unwrap();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"%29\"");
        let back: PaneId = serde_json::from_str(&json).unwrap();
        assert_eq!(back, id);
    }
}
