use std::collections::HashMap;
use std::time::Instant;

use tb_core::heuristic::HeuristicScanner;

struct Secret {
    name: String,
    value: String,
    panes: Vec<String>,
    ttl_secs: Option<u64>,
    created_at: Instant,
}

/// Metadata about a secret, exposed publicly for listing. Never contains the value.
pub struct SecretMetadata {
    pub name: String,
    pub panes: Vec<String>,
    pub ttl_secs: Option<u64>,
    pub age_secs: u64,
}

/// In-memory secret store. Secrets are held only in process memory and are never
/// serialized to disk.
pub struct SecretStore {
    secrets: HashMap<String, Secret>,
    scanner: HeuristicScanner,
}

impl Default for SecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore {
    pub fn new() -> Self {
        Self {
            secrets: HashMap::new(),
            scanner: HeuristicScanner::from_defaults(),
        }
    }

    /// Store a secret, overwriting any existing secret with the same name.
    pub fn store(
        &mut self,
        name: impl Into<String>,
        value: impl Into<String>,
        panes: Vec<String>,
        ttl_secs: Option<u64>,
    ) {
        let name = name.into();
        self.secrets.insert(
            name.clone(),
            Secret {
                name,
                value: value.into(),
                panes,
                ttl_secs,
                created_at: Instant::now(),
            },
        );
    }

    /// Get the value of a secret by name.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.secrets.get(name).map(|s| s.value.as_str())
    }

    /// Remove a secret by name. Returns true if it existed.
    pub fn purge(&mut self, name: &str) -> bool {
        self.secrets.remove(name).is_some()
    }

    /// Remove all secrets.
    pub fn purge_all(&mut self) {
        self.secrets.clear();
    }

    /// List metadata for all secrets. Values are never included.
    pub fn list(&self) -> Vec<SecretMetadata> {
        let now = Instant::now();
        self.secrets
            .values()
            .map(|s| SecretMetadata {
                name: s.name.clone(),
                panes: s.panes.clone(),
                ttl_secs: s.ttl_secs,
                age_secs: now.duration_since(s.created_at).as_secs(),
            })
            .collect()
    }

    /// Return the names of all stored secrets.
    pub fn names(&self) -> Vec<String> {
        self.secrets.keys().cloned().collect()
    }

    /// Whether the store contains no secrets.
    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    /// Remove secrets whose TTL has expired. Returns the names of purged secrets.
    pub fn purge_expired(&mut self) -> Vec<String> {
        let now = Instant::now();
        let expired: Vec<String> = self
            .secrets
            .iter()
            .filter_map(|(name, secret)| {
                if let Some(ttl) = secret.ttl_secs {
                    let age = now.duration_since(secret.created_at).as_secs();
                    if age >= ttl {
                        return Some(name.clone());
                    }
                }
                None
            })
            .collect();

        for name in &expired {
            self.secrets.remove(name);
        }
        expired
    }

    /// Remove secrets whose ALL associated panes are dead (not present in
    /// `live_panes`). Secrets with an empty panes list are NOT purged.
    /// Returns the names of purged secrets.
    pub fn purge_dead_panes(&mut self, live_panes: &[String]) -> Vec<String> {
        let dead: Vec<String> = self
            .secrets
            .iter()
            .filter_map(|(name, secret)| {
                if secret.panes.is_empty() {
                    return None; // never purge secrets with no pane associations
                }
                let all_dead = secret
                    .panes
                    .iter()
                    .all(|p| !live_panes.contains(p));
                if all_dead {
                    Some(name.clone())
                } else {
                    None
                }
            })
            .collect();

        for name in &dead {
            self.secrets.remove(name);
        }
        dead
    }

    /// Replace exact occurrences of secret values in `text` with
    /// `[REDACTED:<name>]`. Longer values are replaced first so that a shorter
    /// substring doesn't mask a longer match. Empty values are skipped.
    /// Returns the redacted text and the total number of replacements made.
    pub fn redact(&self, text: &str) -> (String, u32) {
        // Collect (value, name) pairs, sorted by value length descending so
        // longer values are replaced first.
        let mut pairs: Vec<(&str, &str)> = self
            .secrets
            .values()
            .filter(|s| !s.value.is_empty())
            .map(|s| (s.value.as_str(), s.name.as_str()))
            .collect();
        pairs.sort_by_key(|b| std::cmp::Reverse(b.0.len()));

        let mut result = text.to_string();
        let mut count: u32 = 0;

        for (value, name) in &pairs {
            let replacement = format!("[REDACTED:{}]", name);
            let occurrences = result.matches(value).count() as u32;
            if occurrences > 0 {
                result = result.replace(value, &replacement);
                count += occurrences;
            }
        }

        (result, count)
    }

    /// Combined redaction: deterministic first, then heuristic.
    /// Returns (redacted_text, deterministic_count, heuristic_count).
    pub fn redact_combined(&self, text: &str) -> (String, u32, u32) {
        // Phase 1: deterministic (exact match against vault)
        let (after_det, det_count) = self.redact(text);

        // Phase 2: heuristic (pattern + entropy) using cached scanner
        let (after_heur, heur_count) = self.scanner.redact(&after_det);

        (after_heur, det_count, heur_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn store_and_get() {
        let mut store = SecretStore::new();
        store.store("api_key", "secret123", vec![], None);
        assert_eq!(store.get("api_key"), Some("secret123"));
    }

    #[test]
    fn store_overwrites() {
        let mut store = SecretStore::new();
        store.store("key", "old", vec![], None);
        store.store("key", "new", vec![], None);
        assert_eq!(store.get("key"), Some("new"));
    }

    #[test]
    fn purge() {
        let mut store = SecretStore::new();
        store.store("key", "val", vec![], None);
        assert!(store.purge("key"));
        assert!(!store.purge("key"));
        assert_eq!(store.get("key"), None);
    }

    #[test]
    fn purge_all() {
        let mut store = SecretStore::new();
        store.store("a", "1", vec![], None);
        store.store("b", "2", vec![], None);
        store.purge_all();
        assert!(store.is_empty());
    }

    #[test]
    fn list_metadata() {
        let mut store = SecretStore::new();
        store.store(
            "db_pass",
            "hunter2",
            vec!["pane1".into(), "pane2".into()],
            Some(300),
        );
        let list = store.list();
        assert_eq!(list.len(), 1);
        let meta = &list[0];
        assert_eq!(meta.name, "db_pass");
        assert_eq!(meta.panes, vec!["pane1", "pane2"]);
        assert_eq!(meta.ttl_secs, Some(300));
        // age_secs should be 0 (just created)
        assert!(meta.age_secs < 2);
    }

    #[test]
    fn names() {
        let mut store = SecretStore::new();
        store.store("alpha", "a", vec![], None);
        store.store("beta", "b", vec![], None);
        let mut names = store.names();
        names.sort();
        assert_eq!(names, vec!["alpha", "beta"]);
    }

    #[test]
    fn redact_single() {
        let mut store = SecretStore::new();
        store.store("token", "abc123", vec![], None);
        let (redacted, count) = store.redact("my token is abc123");
        assert_eq!(redacted, "my token is [REDACTED:token]");
        assert_eq!(count, 1);
    }

    #[test]
    fn redact_multiple_occurrences() {
        let mut store = SecretStore::new();
        store.store("pw", "secret", vec![], None);
        let (redacted, count) = store.redact("secret and secret again");
        assert_eq!(redacted, "[REDACTED:pw] and [REDACTED:pw] again");
        assert_eq!(count, 2);
    }

    #[test]
    fn redact_multiple_secrets() {
        let mut store = SecretStore::new();
        store.store("a", "aaa", vec![], None);
        store.store("b", "bbb", vec![], None);
        let (redacted, count) = store.redact("aaa and bbb");
        assert_eq!(redacted, "[REDACTED:a] and [REDACTED:b]");
        assert_eq!(count, 2);
    }

    #[test]
    fn redact_longer_first() {
        let mut store = SecretStore::new();
        store.store("short", "abc", vec![], None);
        store.store("long", "abcdef", vec![], None);
        let (redacted, count) = store.redact("value is abcdef");
        // "abcdef" should be replaced as a whole, not "abc" first
        assert_eq!(redacted, "value is [REDACTED:long]");
        assert_eq!(count, 1);
    }

    #[test]
    fn redact_no_match() {
        let mut store = SecretStore::new();
        store.store("key", "nothere", vec![], None);
        let (redacted, count) = store.redact("nothing to see");
        assert_eq!(redacted, "nothing to see");
        assert_eq!(count, 0);
    }

    #[test]
    fn redact_empty_value_skipped() {
        let mut store = SecretStore::new();
        store.store("empty", "", vec![], None);
        store.store("real", "val", vec![], None);
        let (redacted, count) = store.redact("the val here");
        assert_eq!(redacted, "the [REDACTED:real] here");
        assert_eq!(count, 1);
    }

    #[test]
    fn purge_dead_panes() {
        let mut store = SecretStore::new();
        store.store("alive", "v1", vec!["pane_a".into()], None);
        store.store("dead", "v2", vec!["pane_z".into()], None);
        let live = vec!["pane_a".into()];
        let purged = store.purge_dead_panes(&live);
        assert_eq!(purged, vec!["dead"]);
        assert!(store.get("alive").is_some());
        assert!(store.get("dead").is_none());
    }

    #[test]
    fn purge_dead_panes_partial_alive() {
        let mut store = SecretStore::new();
        store.store(
            "mixed",
            "v",
            vec!["dead_pane".into(), "live_pane".into()],
            None,
        );
        let live = vec!["live_pane".into()];
        let purged = store.purge_dead_panes(&live);
        assert!(purged.is_empty());
        assert!(store.get("mixed").is_some());
    }

    #[test]
    fn purge_dead_panes_no_panes_associated() {
        let mut store = SecretStore::new();
        store.store("no_panes", "v", vec![], None);
        let live: Vec<String> = vec![];
        let purged = store.purge_dead_panes(&live);
        assert!(purged.is_empty());
        assert!(store.get("no_panes").is_some());
    }

    #[test]
    fn purge_expired_removes_old() {
        let mut store = SecretStore::new();
        // Insert a secret with a 0-second TTL so it's immediately expired
        store.store("ephemeral", "gone", vec![], Some(0));
        // Small sleep to ensure the instant has passed
        thread::sleep(Duration::from_millis(10));
        let purged = store.purge_expired();
        assert_eq!(purged, vec!["ephemeral"]);
        assert!(store.get("ephemeral").is_none());
    }

    #[test]
    fn purge_expired_keeps_fresh() {
        let mut store = SecretStore::new();
        store.store("fresh", "still_here", vec![], Some(3600));
        let purged = store.purge_expired();
        assert!(purged.is_empty());
        assert!(store.get("fresh").is_some());
    }

    #[test]
    fn purge_expired_ignores_no_ttl() {
        let mut store = SecretStore::new();
        store.store("forever", "stays", vec![], None);
        thread::sleep(Duration::from_millis(10));
        let purged = store.purge_expired();
        assert!(purged.is_empty());
        assert!(store.get("forever").is_some());
    }

    #[test]
    fn redact_combined_deterministic_first() {
        let mut store = SecretStore::new();
        store.store("my-aws-key", "AKIAIOSFODNN7EXAMPLE", vec![], None);
        let (redacted, det_count, heur_count) =
            store.redact_combined("found AKIAIOSFODNN7EXAMPLE here");
        assert_eq!(redacted, "found [REDACTED:my-aws-key] here");
        assert_eq!(det_count, 1);
        assert_eq!(heur_count, 0);
    }

    #[test]
    fn redact_combined_heuristic_catches_unknown() {
        let store = SecretStore::new();
        let (redacted, det_count, heur_count) =
            store.redact_combined("found AKIAIOSFODNN7EXAMPLE here");
        assert_eq!(det_count, 0);
        assert!(heur_count > 0);
        assert!(redacted.contains("[REDACTED:detected-"));
        assert!(!redacted.contains("AKIAIOSFODNN7EXAMPLE"));
    }

    #[test]
    fn redact_combined_both_layers() {
        let mut store = SecretStore::new();
        store.store("db-pw", "hunter2", vec![], None);
        let text = "pw=hunter2 key=AKIAIOSFODNN7EXAMPLE";
        let (redacted, det_count, heur_count) = store.redact_combined(text);
        assert!(redacted.contains("[REDACTED:db-pw]"));
        assert!(redacted.contains("[REDACTED:detected-"));
        assert_eq!(det_count, 1);
        assert!(heur_count > 0);
    }
}
